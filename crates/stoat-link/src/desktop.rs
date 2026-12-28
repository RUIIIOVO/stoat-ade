//! Desktop authorization is independent of the network transport. Every command
//! checks both the TLS peer key and the current live connection for that key.
mod bridge;
pub mod models;
mod vault;
use crate::{
    Entry, LinkStatus, RelayStatus,
    relay::{MAX_CONFIG, Profile, automatic::Automatic},
    transport::*,
};
use iroh::{
    Endpoint, SecretKey, Watcher,
    endpoint::{Connection, presets},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::oneshot;

const EXPIRY: Duration = Duration::from_secs(120);
const CAPACITY: usize = 8;
pub type History = Box<dyn FnMut(&stoat_herdr::Terminal, bool) -> Option<Vec<Entry>> + Send>;
type NewHistory = Arc<dyn Fn() -> History + Send + Sync>;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub online: bool,
    #[serde(skip)]
    pub link: LinkStatus,
    // A persisted timestamp may predate a crash. Only show observations
    // from this process instead of presenting pairing time as last activity.
    #[serde(skip)]
    pub last_seen: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccessMode {
    #[default]
    Local,
    Internet,
    Private,
}

#[derive(Default, Clone)]
pub struct View {
    pub failed_start: Option<AccessMode>,
    pub enabled: bool,
    pub relay: bool,
    pub relay_status: RelayStatus,
    /// The paired phone can try an advertised local address even if no relay is ready.
    pub local_available: bool,
    pub relay_expired: bool,
    pub busy: bool,
    pub code: Option<String>,
    pub expires_in: u64,
    pub pending: Option<Device>,
    pub devices: Vec<Device>,
    pub error: Option<String>,
    pub custom: bool,
    pub custom_host: Option<String>,
    pub unsaved_revocations: Vec<String>,
}

struct Invite {
    code: String,
    nonce: String,
    expires: Instant,
}
struct Pending {
    device: Device,
    expires: Instant,
    reply: oneshot::Sender<bool>,
}
struct Link {
    connection: Connection,
    core: Arc<Mutex<Option<stoat_herdr::Client>>>,
}
impl Link {
    fn disconnect(&self) {
        if let Some(client) = self.core.lock().unwrap().take() {
            client.disconnect();
        }
        self.connection.close(1u32.into(), b"session ended");
    }
}

struct State {
    loopback: bool,
    vault: Option<vault::Vault>,
    owner: Option<std::fs::File>,
    generation: u64,
    alive: bool,
    relay: bool,
    automatic: Option<Automatic>,
    custom: bool,
    profile: Option<Profile>,
    connections: HashMap<String, Link>,
    unsaved: HashMap<String, Device>,
    invite: Option<Invite>,
    pending: Option<Pending>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl State {
    fn reload(&mut self) -> Result<Option<std::fs::File>, String> {
        if self.loopback {
            self.vault.get_or_insert_with(vault::Vault::default);
            return Ok(None);
        }
        let lease = vault::exclusive()?;
        let mut current = vault::Vault::load()?;
        current
            .devices
            .retain(|d| !self.unsaved.contains_key(&d.id));
        self.vault = Some(current);
        Ok(Some(lease))
    }

    fn save(&self) -> Result<(), String> {
        if self.loopback {
            return Ok(());
        }
        self.vault
            .as_ref()
            .ok_or("Credential store unavailable")?
            .save()
    }
    fn active(&self) -> bool {
        self.alive && (!self.custom || self.profile.as_ref().is_some_and(|p| !p.expired()))
    }
    fn authorized(&self, id: &str) -> bool {
        self.active()
            && self
                .vault
                .as_ref()
                .is_some_and(|vault| vault.devices.iter().any(|d| d.id == id))
    }
    fn can_request(&self, id: &str, conn: &Connection) -> bool {
        self.authorized(id)
            && self
                .connections
                .get(id)
                .is_some_and(|link| link.connection.stable_id() == conn.stable_id())
    }
    fn remove(&mut self, id: &str, close: bool) -> Result<(), String> {
        if let Some(link) = self.connections.remove(id)
            && close
        {
            link.disconnect();
        }
        let vault = self.vault.as_mut().ok_or("Credential store unavailable")?;
        if let Some(index) = vault.devices.iter().position(|d| d.id == id) {
            self.unsaved
                .insert(id.to_owned(), vault.devices.remove(index));
        }
        if self.save().is_err() {
            if self.unsaved.contains_key(id) && vault::block(id).is_ok() {
                return Err("Access blocked locally. Retry revocation to update the system credential store.".into());
            }
            return Err(
                "Access ended, but revocation could not be saved. Retry before restarting Stoat."
                    .into(),
            );
        }
        self.unsaved.clear();
        Ok(())
    }
    fn end_connections(&mut self) {
        let seen = now();
        if let Some(vault) = &mut self.vault {
            for device in &mut vault.devices {
                if self.connections.contains_key(&device.id) {
                    device.last_seen = seen;
                }
            }
        }
        for (_, link) in self.connections.drain() {
            link.disconnect();
        }
    }
    fn cancel(&mut self) {
        self.invite = None;
        if let Some(pending) = self.pending.take() {
            let _ = pending.reply.send(false);
        }
    }
    fn view(&self) -> View {
        let instant = Instant::now();
        let active = self.active();
        let code = self
            .invite
            .as_ref()
            .filter(|v| active && v.expires > instant);
        let pending = self
            .pending
            .as_ref()
            .filter(|v| active && v.expires > instant);
        let mut devices = self
            .vault
            .as_ref()
            .map(|v| v.devices.clone())
            .unwrap_or_default();
        devices.extend(self.unsaved.values().cloned());
        for device in &mut devices {
            if active && let Some(link) = self.connections.get(&device.id) {
                device.online = link.connection.close_reason().is_none();
                device.link = LinkStatus::observe(&link.connection, self.custom);
            }
        }
        View {
            enabled: active,
            relay_expired: self.custom && self.profile.as_ref().is_some_and(Profile::expired),
            relay: self.relay,
            custom: self.custom,
            custom_host: self.profile.as_ref().map(|p| p.url.clone()),
            unsaved_revocations: self.unsaved.keys().cloned().collect(),
            code: code.map(|v| v.code.clone()),
            expires_in: code
                .map(|v| v.expires)
                .or_else(|| pending.map(|v| v.expires))
                .map_or(0, |exp| {
                    exp.saturating_duration_since(instant).as_secs() + 1
                }),
            pending: pending.map(|p| p.device.clone()),
            devices,
            ..Default::default()
        }
    }
}

/// Only the metadata may leave the desktop. The actual SSH target is
/// used locally to detect a stale or reassigned Herdr machine name.
pub struct HostBinding {
    pub target: String,
    pub metadata: crate::Host,
}

struct Shared {
    state: Mutex<State>,
    notify: Arc<dyn Fn() + Send + Sync>,
    history: NewHistory,
    remotes: Mutex<HashMap<String, HostBinding>>,
}

pub struct Server {
    shared: Arc<Shared>,
    endpoint: Mutex<Option<Endpoint>>,
}

fn invitation_addresses(ep: &Endpoint) -> impl Iterator<Item = std::net::SocketAddr> {
    ep.bound_sockets().into_iter().filter(|socket| {
        matches!(socket.ip(), std::net::IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() || ip.is_link_local())
    }).take(4)
}

impl Server {
    /// In-memory identities and loopback-only sockets, even if relay was requested.
    pub fn loopback() -> Self {
        Self::new(true, || {}, || Box::new(|_, _| Some(Vec::new())))
    }
    pub fn new(
        loopback: bool,
        notify: impl Fn() + Send + Sync + 'static,
        history: impl Fn() -> History + Send + Sync + 'static,
    ) -> Self {
        let state = State {
            loopback,
            vault: None,
            owner: None,
            generation: 0,
            alive: false,
            relay: false,
            automatic: None,
            custom: false,
            profile: None,
            connections: HashMap::new(),
            unsaved: HashMap::new(),
            invite: None,
            pending: None,
        };
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                notify: Arc::new(notify),
                history: Arc::new(history),
                remotes: Mutex::default(),
            }),
            endpoint: Mutex::new(None),
        }
    }
    pub fn set_hosts(&self, hosts: HashMap<String, HostBinding>) {
        *self.shared.remotes.lock().unwrap() = hosts;
    }
    pub fn view(&self) -> View {
        let state = self.shared.state.lock().unwrap();
        let mut view = state.view();
        if view.enabled
            && let Some(ep) = self.endpoint.lock().unwrap().as_ref()
        {
            view.local_available = !state.custom && invitation_addresses(ep).next().is_some();
            if state.relay {
                view.relay_status = RelayStatus::observe(
                    ep,
                    state.custom,
                    state.automatic.as_ref().is_some_and(Automatic::unavailable),
                );
            }
        }
        view
    }

    pub fn load_devices(&self) -> Result<(), String> {
        let mut state = self.shared.state.lock().unwrap();
        if !state.alive {
            let _lease = state.reload()?;
        }
        Ok(())
    }

    /// Load a user-selected file only. It is kept in memory for this desktop run.
    pub fn import_relay(&self, path: &std::path::Path) -> Result<(), String> {
        use std::io::Read;
        let invalid = "Cannot read the private relay configuration";
        let mut content = zeroize::Zeroizing::new(String::new());
        let file = std::fs::File::open(path).map_err(|_| invalid)?;
        if !file.metadata().map_err(|_| invalid)?.is_file() {
            return Err(invalid.into());
        }
        file.take(MAX_CONFIG as u64 + 1)
            .read_to_string(&mut content)
            .map_err(|_| invalid)?;
        self.set_relay(&content)
    }
    pub fn set_relay(&self, content: &str) -> Result<(), String> {
        let profile = Profile::parse(content)?;
        let mut state = self.shared.state.lock().unwrap();
        if state.alive {
            return Err("Stop mobile access before changing relay".into());
        }
        if state.loopback && crate::relay::url(&profile.url)?.host_str() != Some("127.0.0.1") {
            return Err("Loopback test requires 127.0.0.1".into());
        }
        state.profile = Some(profile);
        Ok(())
    }
    pub fn clear_relay(&self) -> Result<(), String> {
        if self.shared.state.lock().unwrap().custom {
            self.stop()?;
        }
        self.shared.state.lock().unwrap().profile = None;
        Ok(())
    }
    pub fn start_custom(&self) -> Result<(), String> {
        self.begin(true, true)
    }
    pub fn start(&self, relay: bool) -> Result<(), String> {
        self.begin(relay, false)
    }
    fn begin(&self, relay: bool, custom: bool) -> Result<(), String> {
        self.stop()?;
        let (loopback, key, port, generation, lease) = {
            let mut state = self.shared.state.lock().unwrap();
            let lease = state.reload()?;
            let vault = state.vault.as_ref().unwrap();
            (
                state.loopback,
                SecretKey::from_bytes(&vault.secret),
                vault.port,
                state.generation,
                lease,
            )
        };
        let profile = if custom {
            Some(
                self.shared
                    .state
                    .lock()
                    .unwrap()
                    .profile
                    .clone()
                    .ok_or("Import a relay configuration first")?,
            )
        } else {
            None
        };
        let relay = custom || (relay && !loopback);
        let (ep, automatic) = runtime()?.block_on(bind(
            loopback,
            relay,
            key,
            port,
            profile.as_ref(),
            self.shared.notify.clone(),
        ))?;
        let mut state = self.shared.state.lock().unwrap();
        if state.generation != generation {
            return Err("Link start was cancelled".into());
        }
        if profile.as_ref().is_some_and(Profile::expired) {
            return Err("expired: private relay credentials expired".into());
        }
        // A reconnect using an unchanged port needs read access only. Avoid
        // asking the keychain to authorize a second, redundant write.
        let vault = state.vault.as_mut().unwrap();
        let port = ep.bound_sockets().first().map_or(vault.port, |a| a.port());
        let changed = !vault.saved || vault.port != port;
        vault.port = port;
        if changed || !state.unsaved.is_empty() {
            state.save()?;
            state.unsaved.clear();
        }
        state.owner = lease;
        state.relay = relay;
        state.automatic = automatic;
        state.custom = custom;
        state.alive = true;
        if let Some(expiry) = profile.as_ref().and_then(|p| p.expires_at) {
            let shared = Arc::downgrade(&self.shared);
            let endpoint = ep.clone();
            runtime()?.spawn(async move {
                // Re-evaluate wall time after clock adjustments and laptop sleep.
                while now()<expiry {
                    let remaining=Duration::from_secs(expiry.saturating_sub(now()).min(30));
                    tokio::select! { _=tokio::time::sleep(remaining)=>{}, _=endpoint.closed()=>return }
                }
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                {
                    let mut state = shared.state.lock().unwrap();
                    if state.generation != generation {
                        return;
                    }
                    state.alive = false;
                    state.owner = None;
                    state.cancel();
                    state.end_connections();
                }
                (shared.notify)();
                endpoint.close().await;
            });
        }
        if relay {
            let mut status = ep.home_relay_status();
            let notify = self.shared.notify.clone();
            runtime()?.spawn(ep.closed().run_until(async move {
                while status.updated().await.is_ok() {
                    notify();
                }
            }));
        }
        *self.endpoint.lock().unwrap() = Some(ep.clone());
        runtime()?.spawn(bridge::listen(self.shared.clone(), ep, generation));
        Ok(())
    }

    pub fn stop(&self) -> Result<(), String> {
        {
            let mut state = self.shared.state.lock().unwrap();
            state.generation += 1;
            state.alive = false;
            state.owner = None;
            state.automatic = None;
            state.relay = false;
            state.custom = false;
            state.cancel();
            state.end_connections();
        }
        if let Some(ep) = self.endpoint.lock().unwrap().take() {
            runtime()?.block_on(ep.close());
        }
        Ok(())
    }
    pub fn invite(&self) -> Result<(), String> {
        let mut state = self.shared.state.lock().unwrap();
        let ep = self.endpoint.lock().unwrap();
        let ep = ep
            .as_ref()
            .filter(|_| state.active())
            .ok_or("Turn on mobile access first")?;
        if state.vault.as_ref().unwrap().devices.len() >= CAPACITY {
            return Err("Revoke a device before adding another".into());
        }
        let mut bytes = [0; 24];
        getrandom::fill(&mut bytes).map_err(|_| "Unable to create invitation")?;
        use base64::Engine;
        let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let route = Route {
            id: ep.id(),
            ips: invitation_addresses(ep).collect(),
            relay: state.relay,
            custom: state
                .profile
                .as_ref()
                .filter(|_| state.custom)
                .map(|p| p.url.clone()),
        };
        route.target()?;
        let code = format!(
            "{PREFIX}{}",
            encode(&Ticket {
                route,
                nonce: nonce.clone()
            })
        );
        state.cancel();
        state.invite = Some(Invite {
            code,
            nonce,
            expires: Instant::now() + EXPIRY,
        });
        Ok(())
    }
    pub fn cancel(&self) {
        self.shared.state.lock().unwrap().cancel();
    }
    pub fn approve(&self, id: &str) -> Result<(), String> {
        self.decide(id, true)
    }
    pub fn reject(&self, id: &str) -> Result<(), String> {
        self.decide(id, false)
    }
    fn decide(&self, id: &str, allow: bool) -> Result<(), String> {
        let mut state = self.shared.state.lock().unwrap();
        if state.pending.as_ref().is_none_or(|p| p.device.id != id) {
            return Err("Pairing request no longer active".into());
        }
        let pending = state.pending.take().unwrap();
        if !allow {
            let _ = pending.reply.send(false);
            return Ok(());
        }
        if !state.active() || pending.expires <= Instant::now() || pending.reply.is_closed() {
            return Err("Pairing request expired".into());
        }
        let vault = state.vault.as_mut().unwrap();
        if vault.devices.len() >= CAPACITY {
            return Err("Device limit reached".into());
        }
        vault.devices.push(pending.device);
        if let Err(error) = state.save() {
            state.vault.as_mut().unwrap().devices.pop();
            return Err(error);
        }
        if !state.active() || pending.expires <= Instant::now() || pending.reply.send(true).is_err()
        {
            state.remove(id, true)?;
            return Err("Phone disconnected before approval".into());
        }
        Ok(())
    }
    pub fn revoke(&self, id: &str) -> Result<(), String> {
        let mut state = self.shared.state.lock().unwrap();
        let _lease = if !state.alive { state.reload()? } else { None };
        state.remove(id, true)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

async fn bind(
    loopback: bool,
    relay: bool,
    key: SecretKey,
    port: u16,
    profile: Option<&Profile>,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> Result<(Endpoint, Option<Automatic>), String> {
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports();
    if let Some(profile) = profile {
        builder = profile.configure(builder)?;
    } else {
        let mut ips = if loopback {
            vec![Ipv4Addr::LOCALHOST]
        } else {
            let mut interfaces = netdev::get_interfaces();
            interfaces.sort_by_key(|i| {
                (
                    i.is_tun() || i.is_point_to_point(),
                    !i.is_physical(),
                    !i.default,
                )
            });
            interfaces
                .into_iter()
                .filter(|i| i.is_up() && !i.is_loopback())
                .flat_map(|i| i.ipv4_addrs())
                .filter(|ip| ip.is_private() || ip.is_link_local())
                .collect()
        };
        ips.sort_by_key(|ip| ip.is_link_local());
        ips.dedup();
        if ips.is_empty() && !relay {
            return Err("No private IPv4 network available".into());
        }
        if let Some(ip) = ips.first() {
            builder = builder
                .bind_addr((*ip, port))
                .map_err(|_| "Unable to bind the selected network")?;
        }
        if relay {
            // A private UDP path can accept a phone immediately. Never block
            // it on the public Internet. Keep relay registration alive until stop.
            let (ep, auto) = Automatic::bind(builder, None, Some(notify)).await?;
            return Ok((ep, Some(auto)));
        }
    }
    let ep = builder
        .bind()
        .await
        .map_err(|_| "Cannot open the Stoat link on this network")?;
    if relay
        && tokio::time::timeout(Duration::from_secs(15), ep.online())
            .await
            .is_err()
    {
        ep.close().await;
        return Err("Cannot reach relay. Try the local network instead.".into());
    }
    Ok((ep, None))
}

#[cfg(test)]
mod tests;
