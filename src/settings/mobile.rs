//! Desktop-side pairing. The UI never saves an invitation or device credential.
//! A QR code only opens a request; the user must check the phone fingerprint.
mod issue;
mod relay;
use super::{Dialog as SettingsDialog, Settings, controls::*};
use crate::spacing as sp;
use crate::{
    app::App,
    phone::{Device, Phone, View},
    visual::{icon, palette},
};
use egui::{
    Align2, Color32, ColorImage, Context, FontId, Rect, TextureHandle, TextureOptions, Ui, pos2,
    vec2,
};
use issue::{can_refresh_devices, error_text, problem};
use qrcode::{Color, QrCode};
pub(crate) use relay::RelayForm;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use stoat_link::{LinkPath, RelayNode, RelayState};

pub(super) use crate::phone::AccessMode as Mode;

pub(super) enum Dialog {
    Relay {
        mode: Mode,
        pair: bool,
        custom_host: Option<String>,
    },
    Pair(Invitation),
    Revoke {
        id: String,
        name: String,
    },
}

#[derive(Default)]
pub(super) struct Invitation {
    requested: bool,
    shown: bool,
    since: Option<Instant>,
    image: Option<CodeImage>,
    copied: bool,
    observed: bool,
}

struct CodeImage {
    code: String,
    texture: TextureHandle,
}

fn qr_image(code: &str) -> Option<ColorImage> {
    let qr = QrCode::new(code.as_bytes()).ok()?;
    let width = qr.width();
    // Four white modules are needed on every edge even under the dark theme.
    let size = width + 8;
    let mut pixels = vec![Color32::WHITE; size * size];
    for (i, module) in qr.into_colors().into_iter().enumerate() {
        if module == Color::Dark {
            pixels[(4 + i / width) * size + 4 + i % width] = Color32::from_rgb(32, 42, 57);
        }
    }
    Some(ColorImage::new([size, size], pixels))
}

impl CodeImage {
    fn new(ctx: &Context, code: &str) -> Option<Self> {
        let image = qr_image(code)?;
        Some(Self {
            code: code.to_owned(),
            texture: ctx.load_texture("pairing-qr", image, TextureOptions::NEAREST),
        })
    }
    fn paint(&self, ui: &mut Ui) {
        // Scale by whole physical pixels, independent of the window's backing scale.
        let density = ui.ctx().pixels_per_point();
        let modules = self.texture.size()[0] as f32;
        let wanted = (ui.ctx().content_rect().height() - 208.).clamp(176., 248.);
        let factor = (wanted * density / modules).floor().max(1.);
        let side = modules * factor / density;
        let area = row_rect(ui, side.max(184.));
        let origin =
            ((area.center() - vec2(side, side) * 0.5).to_vec2() * density).round() / density;
        let rect = Rect::from_min_size(origin.to_pos2(), vec2(side, side));
        ui.painter().image(
            self.texture.id(),
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

fn suffix(id: &str) -> String {
    let start = id.char_indices().rev().nth(7).map_or(0, |(i, _)| i);
    id[start..].to_ascii_lowercase()
}

fn display_name(value: &str, s: &Settings) -> String {
    let name: String = value
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(ch,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(64)
        .collect();
    if name.trim().is_empty() {
        s.t("未命名设备", "Unnamed device").to_owned()
    } else {
        name.trim().to_owned()
    }
}

fn node_name(node: Option<RelayNode>, s: &Settings) -> &'static str {
    match node {
        Some(RelayNode::Us) => s.t("美国中继", "US relay"),
        Some(RelayNode::Beijing) => s.t("北京中继", "Beijing relay"),
        Some(RelayNode::Private) => s.t("自定义中继", "Custom relay"),
        Some(RelayNode::Operator) => s.t("指定中继", "Operator relay"),
        None => s.t("中继", "Relay"),
    }
}

fn device_status(device: &Device, s: &Settings) -> String {
    if device.online {
        // Only the selected peer path says how this phone is connected.
        let path = match device.link.path {
            LinkPath::Direct => s.t("直连", "Direct"),
            LinkPath::Relay => node_name(device.link.node, s),
            LinkPath::Reconnecting => return s.t("重新连接中", "Reconnecting").into(),
            _ => return s.t("已连接", "Connected").into(),
        };
        return match device.link.rtt_ms {
            Some(ms) => format!("{path} · {ms} ms"),
            None => path.to_owned(),
        };
    }
    if device.last_seen == 0 {
        return s.t("离线", "Offline").to_owned();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let minutes = now.saturating_sub(device.last_seen) / 60;
    let (n, zh, en) = if minutes >= 1440 {
        (minutes / 1440, "天", "d")
    } else if minutes >= 60 {
        (minutes / 60, "小时", "h")
    } else {
        (minutes, "分钟", "m")
    };
    if minutes == 0 {
        s.t("刚刚离线", "Just now").to_owned()
    } else if s.zh() {
        format!("{n} {zh}前在线")
    } else {
        format!("Seen {n}{en} ago")
    }
}

fn paragraph(ui: &mut Ui, value: &str, color: Color32) {
    let mut job = egui::text::LayoutJob::simple(
        value.to_owned(),
        FontId::proportional(14.),
        color,
        ui.available_width(),
    );
    for section in &mut job.sections {
        section.format.line_height = Some(21.);
    }
    ui.add(egui::Label::new(job).wrap());
}

fn device_row(ui: &mut Ui, device: &Device, s: &Settings, index: usize, view: &View) -> bool {
    let p = palette(ui.ctx());
    let r = row_rect(ui, 64.);
    if index > 0 {
        rule(ui, r, 32.);
    }
    icon(
        ui.painter(),
        r.left_center() + vec2(10., 0.),
        "smartphone",
        20.,
        if device.online { p.accent } else { p.muted },
    );
    let remove = right_box(r, 88.);
    let pending = view.unsaved_revocations.contains(&device.id);
    let label = if pending {
        s.t("重试撤销", "Retry")
    } else {
        s.t("撤销授权", "Revoke")
    };
    let clicked = if view.busy {
        text(
            ui,
            remove.center(),
            Align2::CENTER_CENTER,
            label,
            14.,
            p.subtle,
        );
        false
    } else {
        button(ui, remove, ("revoke", &device.id), label, false).clicked()
    };
    let status = if pending {
        s.t("尚未保存", "Not saved").to_owned()
    } else {
        device_status(device, s)
    };
    let status_text = text(
        ui,
        remove.left_center() - vec2(16., 0.),
        Align2::RIGHT_CENTER,
        &status,
        12.,
        if pending {
            p.negative
        } else if device.online {
            p.positive
        } else {
            p.muted
        },
    );
    if device.online && device.link.rtt_ms.is_some() {
        ui.interact(
            status_text,
            ui.id().with(("device-path", &device.id)),
            egui::Sense::hover(),
        )
        .on_hover_text(s.t(
            "当前连接路径和到手机的往返延迟",
            "Current path and round-trip time to this phone",
        ));
    }
    let bounds = Rect::from_min_max(
        r.min + vec2(32., 0.),
        pos2(status_text.left() - 12., r.bottom()),
    );
    let fingerprint = suffix(&device.id);
    title_detail(
        ui,
        bounds,
        &display_name(&device.name, s),
        &format!("{}  {fingerprint}", s.t("配对核对码", "Pairing ID")),
    );
    clicked
}

fn internet_hint(s: &Settings) -> &'static str {
    if stoat_link::STOAT_RELAY.is_some() {
        s.t("优先直连。此版本指定的中继可见设备公开标识、IP 地址和流量大小，无法读取加密内容。",
            "Direct when possible. Configured relays can see public device IDs, IP addresses and traffic volume, but cannot read encrypted content.")
    } else {
        s.t(
            "开启时会向美国节点登记设备公开标识。优先直连。中继可见 IP 地址和流量大小，无法读取加密内容。",
            "Enabling this mode registers public device IDs with the US relay. Direct connections are preferred. The relay sees IP addresses and traffic volume, but cannot read encrypted content.",
        )
    }
}

fn active_mode(view: &View) -> Mode {
    if view.custom {
        Mode::Private
    } else if view.relay {
        Mode::Internet
    } else {
        Mode::Local
    }
}

fn mode_name(mode: Mode, s: &Settings) -> &'static str {
    match mode {
        Mode::Local => s.t("仅局域网", "LAN only"),
        Mode::Internet => s.t("自动（允许跨网）", "Auto · Internet"),
        Mode::Private => s.t("自定义中继", "Custom relay"),
    }
}

fn access_detail(view: &View, s: &Settings) -> String {
    if !view.enabled {
        return s
            .t(
                "开启后，已授权的手机可重新连接",
                "Paired phones can reconnect when enabled",
            )
            .into();
    }
    let lan = view.local_available;
    match view.relay_status.state {
        RelayState::Disabled => s
            .t(
                "仅允许同一局域网内的设备连接",
                "Devices on this network only",
            )
            .into(),
        RelayState::Ready => {
            let relay = node_name(view.relay_status.node, s);
            if s.zh() {
                format!("{relay}已就绪")
            } else {
                format!("{relay} ready")
            }
        }
        RelayState::Connecting if lan => s
            .t(
                "局域网可用，正在连接中继",
                "LAN available · Connecting to relay",
            )
            .into(),
        RelayState::Connecting => s.t("正在连接中继…", "Connecting to relay…").into(),
        RelayState::Degraded if lan => s
            .t(
                "仅局域网可用，中继重连中",
                "LAN only · Reconnecting to relay",
            )
            .into(),
        RelayState::Degraded => s
            .t("中继暂不可用，正在重连", "Relay unavailable · Reconnecting")
            .into(),
    }
}

fn can_pair(view: &View) -> bool {
    view.enabled && (view.local_available || view.relay_status.state == RelayState::Ready)
}

// Read the requested mode independently from the active listener. Editing a
// private profile or declining the privacy dialog never changes the switch.
fn access_controls(ui: &mut Ui, view: &View, mode: &mut Mode, s: &Settings) -> bool {
    let p = palette(ui.ctx());
    let mut power = false;
    group(ui, s.t("远程访问", "Remote access"), |ui| {
        let label = s.t("允许手机连接", "Allow mobile access");
        let r = row(ui, label, true);
        if view.busy {
            ui.place(
                right_box(r, 40.),
                egui::Spinner::new().size(18.).color(p.accent),
            );
        } else {
            power = switch(ui, r, "mobile-access", label, view.enabled).clicked();
        }
        let r = row(ui, s.t("连接方式", "Connection"), false);
        ui.add_enabled_ui(!view.busy, |ui| {
            choose(
                ui,
                right_box(r, 188.),
                "mobile-mode",
                mode,
                &[Mode::Local, Mode::Internet, Mode::Private].map(|m| (m, mode_name(m, s))),
            )
        });
        let hint = match mode {
            Mode::Local => s.t(
                "手机和电脑需在同一局域网。扫码配对无需登录 Stoat 账号。",
                "Use the same local network on both devices. No Stoat account is required.",
            ),
            Mode::Internet => internet_hint(s),
            Mode::Private => s.t(
                "仅通过指定的中继连接。两端使用同一地址，建议各用一个令牌。",
                "Only this relay will be used. Use the same address and a separate token on each device.",
            ),
        };
        paragraph(ui, hint, p.muted);
        ui.add_space(sp::SETTINGS_INSET);
    });
    power
}

fn access_action(ui: &mut Ui, view: &View, changed: bool, s: &Settings) -> bool {
    let p = palette(ui.ctx());
    let mut clicked = false;
    card(ui, |ui| {
        let r = row_rect(ui, sp::SETTINGS_ROW + sp::ITEM_GAP);
        let action = right_box(r, if view.enabled { 152. } else { 168. });
        let area = Rect::from_min_max(r.min, pos2(action.left() - sp::ITEM_GAP, r.bottom()));
        if view.busy {
            text(
                ui,
                r.left_center(),
                Align2::LEFT_CENTER,
                s.t("正在更新连接状态…", "Updating mobile access…"),
                14.,
                p.muted,
            );
            return;
        }
        let title = if view.enabled {
            format!(
                "{} · {}",
                s.t("当前", "Active"),
                mode_name(active_mode(view), s)
            )
        } else {
            s.t("手机连接已关闭", "Mobile access is off").into()
        };
        let detail = access_detail(view, s);
        let dot = area.left_center() + vec2(4., 0.);
        let color = if !view.enabled {
            p.subtle
        } else if view.relay_status.state == RelayState::Degraded || !can_pair(view) {
            p.waiting
        } else {
            p.positive
        };
        ui.painter().circle_filled(dot, 4., color);
        title_detail(
            ui,
            Rect::from_min_max(area.min + vec2(sp::BLOCK_GAP, 0.), area.max),
            &title,
            &detail,
        );
        let (id, label) = if !view.enabled {
            ("pair-now", s.t("开启并配对手机", "Enable and pair"))
        } else if changed {
            ("apply-mode", s.t("应用并连接", "Apply & connect"))
        } else if can_pair(view) {
            ("mobile-code", s.t("显示配对码", "Show code"))
        } else {
            text(
                ui,
                action.center(),
                Align2::CENTER_CENTER,
                s.t("等待网络", "Waiting for network"),
                13.,
                p.muted,
            );
            return;
        };
        clicked = button(ui, action, id, label, true).clicked();
    });
    clicked
}

fn start(app: &mut App, mode: Mode, pair: bool, switching: bool) {
    if mode == Mode::Local && !switching {
        app.phone.start(false);
        if pair {
            app.settings_ui.dialog =
                Some(SettingsDialog::Mobile(Dialog::Pair(Invitation::default())));
        }
        return;
    }
    let custom_host = if mode == Mode::Private {
        match app.phone.form.validated(&app.state.settings) {
            Ok((url, _)) => Some(url),
            Err(e) => {
                app.phone.form.error = Some(e);
                return;
            }
        }
    } else {
        None
    };
    app.settings_ui.dialog = Some(SettingsDialog::Mobile(Dialog::Relay {
        mode,
        pair,
        custom_host,
    }));
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let s = &app.state.settings;
    let view = app.phone.settings_view(ui.ctx());
    let state = &mut app.settings_ui;
    let active = active_mode(&view);
    let mut selected = state.relay.or(view.failed_start).unwrap_or(active);
    let prior = selected;
    let power = access_controls(ui, &view, &mut selected, s);
    state.relay = Some(selected);
    if power && view.enabled {
        state.manage_devices = false;
        app.phone.stop();
        return;
    }
    if selected != prior && view.failed_start.is_some() {
        app.phone.clear_error();
    }
    if selected == Mode::Private {
        let clear = ui
            .add_enabled_ui(!view.busy, |ui| {
                relay::editor(ui, &mut app.phone.form, s, !view.enabled || !view.custom)
            })
            .inner;
        if clear {
            app.phone.clear_relay();
            return;
        }
    }
    let changed = selected != active || (active == Mode::Private && app.phone.form.dirty);
    let requested = access_action(ui, &view, changed, s);
    if power || requested {
        if view.enabled && !changed {
            state.dialog = Some(SettingsDialog::Mobile(Dialog::Pair(Invitation::default())));
        } else {
            start(app, selected, requested && !view.enabled, view.enabled);
        }
        return;
    }
    if let Some(error) = &view.error {
        if problem(ui, s, &view, &app.phone, error) {
            start(app, selected, false, view.enabled);
            return;
        }
    } else if view.relay_expired
        && selected == Mode::Private
        && !app.phone.form.dirty
        && app.phone.form.error.is_none()
    {
        let p = palette(ui.ctx());
        card(ui, |ui| {
            ui.add_space(sp::ITEM_GAP);
            paragraph(
                ui,
                error_text("expired: private relay credentials expired", s),
                p.negative,
            );
            ui.add_space(sp::ITEM_GAP);
        });
    }
    if !view.enabled && view.unsaved_revocations.is_empty() {
        let title = if state.manage_devices {
            s.t("收起授权管理", "Hide device access")
        } else {
            s.t("管理设备授权", "Manage device access")
        };
        if ui
            .add_enabled_ui(!view.busy, |ui| ui.link(title))
            .inner
            .clicked()
        {
            state.manage_devices = !state.manage_devices;
            if state.manage_devices {
                app.phone.load_devices();
            }
        }
        if !state.manage_devices {
            return;
        }
        ui.add_space(sp::BLOCK_GAP);
    }
    let mut revoke = None;
    group(ui, s.t("已授权的设备", "Authorized devices"), |ui| {
        if view.devices.is_empty() {
            let r = row_rect(ui, sp::SETTINGS_ROW);
            let label = if view.busy {
                s.t("正在读取设备…", "Loading devices…")
            } else if view.error.as_deref().is_some_and(can_refresh_devices) {
                s.t("未能读取授权设备", "Unable to load devices")
            } else {
                s.t("暂无已授权的设备", "No authorized devices")
            };
            text(
                ui,
                r.left_center(),
                Align2::LEFT_CENTER,
                label,
                14.,
                palette(ui.ctx()).muted,
            );
        }
        for (i, device) in view.devices.iter().enumerate() {
            if device_row(ui, device, s, i, &view) {
                if view.unsaved_revocations.contains(&device.id) {
                    app.phone.revoke(&device.id);
                } else {
                    revoke = Some(Dialog::Revoke {
                        id: device.id.clone(),
                        name: display_name(&device.name, s),
                    });
                }
            }
        }
    });
    if let Some(d) = revoke {
        state.dialog = Some(SettingsDialog::Mobile(d));
    }
}

pub(super) fn dialog(ctx: &Context, app: &mut App, dialog: &mut Dialog) -> bool {
    let s = &app.state.settings;
    let phone = &app.phone;
    let close = s.t("关闭", "Close");
    match dialog {
        Dialog::Relay {
            mode,
            custom_host,
            pair,
        } => {
            let mut allow = false;
            let done = modal(
                ctx,
                "mobile-relay",
                match mode {
                    Mode::Internet => s.t("允许跨网连接？", "Allow internet access?"),
                    Mode::Private => s.t("使用自定义中继？", "Use this custom relay?"),
                    Mode::Local => s.t("切换为仅局域网？", "Switch to LAN only?"),
                },
                close,
                |ui| {
                    egui::ScrollArea::vertical()
                        .max_height((ctx.content_rect().height() - 176.).max(100.))
                        .show(ui, |ui| {
                            if let Some(host) = custom_host {
                                paragraph(ui, host, palette(ctx).accent);
                                ui.add_space(sp::ITEM_GAP);
                                let note = s.t(
                                    "请确认你信任这个中继。两端只通过该节点连接。节点可见设备公开标识、IP 地址和流量大小，无法读取加密内容。",
                                    "Only use a relay you trust. All traffic will pass through this node. It sees public device IDs, IP addresses and traffic volume, but cannot read encrypted content.",
                                );
                                paragraph(ui, note, palette(ctx).ink);
                            } else if *mode == Mode::Internet {
                                paragraph(ui, internet_hint(s), palette(ctx).ink);
                            }
                            if phone.view().enabled {
                                ui.add_space(sp::CONTROL_GAP);
                                let note = s.t(
                                    "切换会断开当前连接。手机使用新方式时可能需要重新配对。",
                                    "Changing methods disconnects current devices. You may need to pair again.",
                                );
                                paragraph(ui, note, palette(ctx).muted);
                            }
                        });
                    let confirm = if *pair {
                        s.t("开启并配对手机", "Enable and pair")
                    } else {
                        s.t("连接", "Connect")
                    };
                    let result = actions(ui, s.t("取消", "Cancel"), confirm);
                    allow = result == Some(true);
                    result.is_some()
                },
            );
            if allow {
                if *mode == Mode::Private {
                    match phone.form.validated(s) {
                        Ok((url, config)) if custom_host.as_ref() == Some(&url) => {
                            phone.start_custom(config);
                            app.phone.form.dirty = false;
                        }
                        Ok(_) => {
                            app.phone.form.error = Some(s.t(
                                "中继地址已更改，请重新核对。",
                                "The relay URL changed. Check the address again.",
                            ));
                            return true;
                        }
                        Err(error) => {
                            app.phone.form.error = Some(error);
                            return true;
                        }
                    }
                } else {
                    phone.start(*mode == Mode::Internet);
                }
                if *pair {
                    app.settings_ui.dialog =
                        Some(SettingsDialog::Mobile(Dialog::Pair(Invitation::default())));
                }
            }
            done
        }
        Dialog::Pair(state) => pairing(ctx, s, phone, state),
        Dialog::Revoke { id, name } => {
            let mut revoke = false;
            let done = modal(
                ctx,
                "revoke-mobile",
                s.t("撤销设备授权？", "Revoke device access?"),
                close,
                |ui| {
                    paragraph(ui, &format!("{} · {}", name, suffix(id)), palette(ctx).ink);
                    ui.add_space(sp::CONTROL_GAP);
                    paragraph(
                        ui,
                        s.t(
                            "这台手机会立即断开，再次连接需要重新配对。电脑上的任务会继续运行。如使用自定义中继，请另行停用这台设备的令牌。",
                            "This phone will disconnect and must pair again. Tasks will keep running. If you use a custom relay, revoke this device’s relay token separately.",
                        ),
                        palette(ctx).muted,
                    );
                    let result = actions(ui, s.t("取消", "Cancel"), s.t("撤销", "Revoke"));
                    revoke = result == Some(true);
                    result.is_some()
                },
            );
            if revoke {
                phone.revoke(id);
            }
            done
        }
    }
}

fn pairing(ctx: &Context, s: &Settings, phone: &Phone, state: &mut Invitation) -> bool {
    let v = phone.view();
    if !v.enabled && !v.busy {
        // Show the startup error next to its retry action on the settings page.
        ctx.request_repaint();
        return true;
    }
    let mut accept = false;
    let title = if v.pending.is_some() {
        s.t("手机配对核对码", "Phone pairing code")
    } else {
        s.t("手机配对", "Pair phone")
    };
    // A click that began on Copy must never finish on Allow after a scan.
    let id = v.pending.as_ref().map_or_else(
        || "mobile-pair".to_owned(),
        |d| format!("mobile-check-{}", d.id),
    );
    let done = modal(ctx, &id, title, s.t("关闭", "Close"), |ui| {
        if let Some(device) = &v.pending {
            state.image = None;
            state.observed = true;
            let p = palette(ctx);
            let header = row_rect(ui, sp::FORM_HEIGHT);
            icon(
                ui.painter(),
                header.left_center() + vec2(12., 0.),
                "smartphone",
                24.,
                p.accent,
            );
            let timer = text(
                ui,
                header.right_center(),
                Align2::RIGHT_CENTER,
                &remaining(&v),
                14.,
                p.muted,
            );
            let bounds = Rect::from_min_max(
                header.min + vec2(40., 0.),
                pos2(timer.left() - sp::ITEM_GAP, header.bottom()),
            );
            title_detail(ui, bounds, &display_name(&device.name, s), "");
            let code = row_rect(ui, sp::SETTINGS_ROW);
            ui.painter().rect_filled(code, 12, p.soft);
            ui.painter().text(
                code.center(),
                Align2::CENTER_CENTER,
                suffix(&device.id),
                FontId::monospace(24.),
                p.ink,
            );
            ui.add_space(sp::ITEM_GAP);
            let details = s.t(
                "请核对手机上的 8 位字符。授权后，这台手机可查看和操作本机及已连接 SSH 主机上的所有 Stoat 终端。",
                "Match these 8 characters on the phone. It will be able to view and control all Stoat terminals on this computer and its connected SSH hosts.",
            );
            paragraph(ui, details, p.ink);
            let result = actions(ui, s.t("拒绝", "Deny"), s.t("授权", "Allow"));
            accept = result == Some(true);
            result.is_some()
        } else if let Some(error) = &v.error
            && !v.busy
        {
            state.image = None;
            paragraph(ui, error_text(error, s), palette(ctx).negative);
            match actions(ui, s.t("取消", "Cancel"), s.t("重试", "Retry")) {
                Some(true) => {
                    phone.clear_error();
                    *state = Invitation::default();
                    false
                }
                Some(false) => true,
                None => false,
            }
        } else if state.observed {
            paragraph(
                ui,
                s.t(
                    "配对请求已失效，请重新扫码。",
                    "This request expired. Scan the new code to pair.",
                ),
                palette(ctx).muted,
            );
            let result = actions(ui, s.t("关闭", "Close"), s.t("重新配对", "Pair again"));
            if result == Some(true) {
                *state = Invitation::default();
            }
            result == Some(false)
        } else {
            show_code(ui, s, phone, state, &v)
        }
    });
    if done {
        if let Some(device) = &v.pending {
            if accept {
                phone.approve(&device.id);
            } else {
                phone.reject(&device.id);
            }
        } else {
            phone.cancel();
        }
    }
    done
}

fn remaining(v: &View) -> String {
    format!("{:02}:{:02}", v.expires_in / 60, v.expires_in % 60)
}

fn show_code(ui: &mut Ui, s: &Settings, phone: &Phone, state: &mut Invitation, v: &View) -> bool {
    let p = palette(ui.ctx());
    let Some(code) = v.code.as_deref().filter(|_| v.expires_in > 0) else {
        state.image = None;
        if !state.requested && !state.shown && can_pair(v) && !v.busy {
            state.requested = true;
            phone.invite();
        }
        if !v.busy && state.shown {
            paragraph(ui, s.t("配对码已过期。", "The code expired."), p.muted);
            let result = actions(ui, s.t("关闭", "Close"), s.t("生成新码", "New code"));
            if result == Some(true) {
                *state = Invitation::default();
            }
            return result == Some(false);
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        let elapsed = state.since.get_or_insert_with(Instant::now).elapsed();
        if elapsed >= Duration::from_secs(20) {
            paragraph(
                ui,
                s.t(
                    "连接超时，请检查网络后重试。",
                    "Connection timed out. Check your network and try again.",
                ),
                p.negative,
            );
            ui.add_space(sp::BLOCK_GAP);
            let r = row_rect(ui, 32.);
            return button(
                ui,
                right_box(r, 88.),
                "timeout-close",
                s.t("关闭", "Close"),
                false,
            )
            .clicked();
        }
        let rect = row_rect(ui, 72.);
        ui.place(
            Rect::from_center_size(rect.center(), vec2(24., 24.)),
            egui::Spinner::new().color(p.accent),
        );
        if v.enabled && !can_pair(v) {
            paragraph(ui, &access_detail(v, s), p.muted);
        }
        return false;
    };
    state.shown = true;
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    if state.image.as_ref().is_none_or(|i| i.code != code) {
        state.image = CodeImage::new(ui.ctx(), code);
    }
    if let Some(image) = &state.image {
        image.paint(ui);
    } else {
        paragraph(
            ui,
            s.t(
                "二维码内容过长，请复制配对码到手机。",
                "Copy the code to the phone. It is too long for a QR code.",
            ),
            p.negative,
        );
    }
    ui.add_space(sp::ITEM_GAP);
    let timer = remaining(v);
    let label = if s.zh() {
        format!("用 Stoat 手机端扫码 · {timer}")
    } else {
        format!("Scan in Stoat on your phone · {timer}")
    };
    let caption = row_rect(ui, 20.);
    text(
        ui,
        caption.center(),
        Align2::CENTER_CENTER,
        &label,
        14.,
        p.muted,
    );
    let warning = row_rect(ui, 20.);
    text(
        ui,
        warning.center(),
        Align2::CENTER_CENTER,
        s.t(
            "仅供本人扫码，请勿公开或转发。",
            "Keep this one-time pairing code private.",
        ),
        12.,
        p.muted,
    );
    let copy = if state.copied {
        s.t("已复制", "Copied")
    } else {
        s.t("复制配对码", "Copy code")
    };
    match actions(ui, s.t("取消", "Cancel"), copy) {
        Some(true) => {
            ui.ctx().copy_text(code.to_owned());
            state.copied = true;
            false
        }
        Some(false) => true,
        None => false,
    }
}

#[cfg(test)]
mod tests;
