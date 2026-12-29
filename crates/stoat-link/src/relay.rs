//! Explicitly imported private relay configuration. Invitations include only the
//! normalized HTTPS origin. The token and trust anchor never travel in the QR.
use crate::transport::{PREFIX, Ticket, decode};
use base64::{Engine, engine::general_purpose::STANDARD};
use iroh::{RelayConfig, RelayMap, RelayMode, RelayUrl, endpoint::Builder, tls::CaTlsConfig};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroize;

// Public infrastructure is chosen by the distributor, never by an untrusted
// pairing invitation. Ship the same setting on phone and desktop.
const US: &str = "https://relay-us.stoatade.com/";
pub const STOAT_RELAY: Option<&str> = option_env!("STOAT_RELAY_URL");

// Each relay has a distinct identity. Never use geographic DNS to route two
// peers that dial the same relay URL to different, independent servers.
pub(crate) fn nodes() -> Result<Vec<RelayUrl>, String> {
    let mut nodes = Vec::new();
    for item in STOAT_RELAY.unwrap_or(US).split(',') {
        let address = url(item.trim())?;
        if !nodes.contains(&address) {
            nodes.push(address);
        }
        if nodes.len() > 4 {
            return Err(BAD.into());
        }
    }
    Ok(nodes)
}
pub(crate) mod automatic;

pub(crate) const MAX_CONFIG: usize = 8192;
const BAD: &str = "invalid: invalid private relay configuration";
const EXPIRED: &str = "expired: private relay credentials expired";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub url: String,
    token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ca_der: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}
impl Drop for Profile {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

pub(crate) fn url(value: &str) -> Result<RelayUrl, String> {
    let parsed = value.parse::<RelayUrl>().map_err(|_| BAD)?;
    if value.len() > 320
        || !value.starts_with("https://")
        || value.contains(['@', '\\'])
        || value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        || parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || parsed.port() == Some(0)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(BAD.into());
    }
    Ok(parsed)
}

impl Profile {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_CONFIG {
            return Err(BAD.into());
        }
        let mut profile: Self = serde_json::from_str(text).map_err(|_| BAD)?;
        profile.url = url(&profile.url)?.signature_canonical().ok_or(BAD)?;
        profile.validate()?;
        Ok(profile)
    }
    /// An update changes the token on this origin only. A pasted token alone
    /// keeps the existing CA. Rotating a private CA requires explicitly
    /// supplying the replacement root, as with the original import.
    pub(crate) fn replacement(&self, text: &str) -> Result<Self, String> {
        let mut next = Self::parse(text)?;
        if next.url != self.url || next.token == self.token {
            return Err("invalid: expected a new token for this private relay".into());
        }
        if next.ca_der.is_none() {
            next.ca_der.clone_from(&self.ca_der);
        }
        next.validate()?;
        Ok(next)
    }
    pub fn expired(&self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.expires_at.is_some_and(|expires| expires <= now)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.expired() {
            return Err(EXPIRED.into());
        }
        url(&self.url)?;
        if !(32..=256).contains(&self.token.len())
            || !self
                .token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(BAD.into());
        }
        self.trust()?;
        Ok(())
    }
    fn trust(&self) -> Result<CaTlsConfig, String> {
        if let Some(encoded) = &self.ca_der {
            let bytes = STANDARD.decode(encoded).map_err(|_| BAD)?;
            let cert = rustls::pki_types::CertificateDer::from(bytes);
            // Parse the trust anchor at import. At connection time rustls still
            // verifies the chain, host/IP SAN, signature and validity period.
            rustls::RootCertStore::empty()
                .add(cert.clone())
                .map_err(|_| BAD)?;
            Ok(CaTlsConfig::custom_roots([cert]))
        } else {
            Ok(CaTlsConfig::embedded())
        }
    }
    pub fn configure(&self, builder: Builder) -> Result<Builder, String> {
        self.validate()?;
        let relay = RelayConfig::new(url(&self.url)?, None).with_auth_token(self.token.clone());
        let map: RelayMap = relay.into();
        let mut probes = iroh::endpoint::NetReportConfig::default();
        probes.captive_portal_check = false;
        Ok(builder
            .net_report_config(probes)
            .clear_ip_transports()
            .clear_address_lookup()
            .ca_tls_config(self.trust()?)
            .relay_mode(RelayMode::Custom(map)))
    }
}

pub fn check_relay_config(config: &str) -> Result<String, String> {
    Profile::parse(config).map(|p| p.url.clone())
}

/// Only inspect the invitation. No network operation or credential access.
pub fn relay_host(code: &str) -> Result<Option<String>, String> {
    let ticket: Ticket = decode(
        code.trim()
            .strip_prefix(PREFIX)
            .ok_or("invalid: expected Stoat pairing code")?,
    )?;
    ticket.route.target()?;
    Ok(ticket.route.custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rejects_plaintext_url_credentials_and_untrusted_certificate_bytes() {
        for address in [
            "http://127.0.0.1:443",
            "https://user:pass@example.test",
            "https://host/a",
            "https://host/?token=a",
            "https://host/#secret",
            "https://host:0/",
        ] {
            assert!(url(address).is_err());
        }
        let mut config = json!({"url":"https://example.test:8443","token":"x".repeat(43)});
        assert_eq!(
            check_relay_config(&config.to_string()).unwrap(),
            "https://example.test:8443/"
        );
        config["ca_der"] = json!("AQID");
        assert!(check_relay_config(&config.to_string()).is_err());
        config["ca_der"] = json!(null);
        config["expires_at"] = json!(1);
        assert!(check_relay_config(&config.to_string()).is_err());
    }
}

#[cfg(test)]
mod deployed {
    use super::*;
    use iroh::{Endpoint, EndpointAddr, SecretKey, endpoint::presets};
    use std::time::Duration;
    const ALPN: &[u8] = b"stoat/check/1";

    async fn endpoint(
        key: SecretKey,
        peer: Option<iroh::EndpointId>,
    ) -> (Endpoint, automatic::Automatic) {
        let mut builder = Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .clear_address_lookup()
            .secret_key(key)
            .alpns(vec![ALPN.to_vec()]);
        if let Ok(ns) = std::env::var("STOAT_TEST_DNS") {
            builder =
                builder.dns_resolver(iroh::dns::DnsResolver::with_nameserver(ns.parse().unwrap()));
        }
        let (ep, auto) = automatic::Automatic::bind(builder, peer, None)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(15), ep.online())
            .await
            .expect("relay handshake");
        (ep, auto)
    }

    #[test]
    #[ignore = "contacts the deployed Stoat relay with temporary endpoint IDs"]
    fn official_relay_only_round_trip() {
        crate::transport::runtime().unwrap().block_on(async {
            tokio::time::timeout(Duration::from_secs(45), async {
                let key = SecretKey::generate();
                let id = key.public();
                let ((a, _auto_a), (b, _auto_b)) = tokio::join!(
                    endpoint(SecretKey::generate(), Some(id)),
                    endpoint(key, None)
                );
                let target = EndpointAddr::new(id);
                let client = async {
                    let conn = a.connect(target, ALPN).await.unwrap();
                    let (mut out, mut input) = conn.open_bi().await.unwrap();
                    out.write_all(b"ping").await.unwrap();
                    out.finish().unwrap();
                    assert_eq!(input.read_to_end(32).await.unwrap(), b"pong");
                };
                let server = async {
                    let conn = b.accept().await.unwrap().await.unwrap();
                    let (mut out, mut input) = conn.accept_bi().await.unwrap();
                    assert_eq!(input.read_to_end(32).await.unwrap(), b"ping");
                    out.write_all(b"pong").await.unwrap();
                    out.finish().unwrap();
                    let _ = out.stopped().await;
                };
                tokio::join!(client, server);
                tokio::join!(a.close(), b.close());
            })
            .await
            .unwrap();
        });
    }
}
