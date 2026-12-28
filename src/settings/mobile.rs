//! Desktop-side pairing. The UI never saves an invitation or device credential.
//! A QR code only opens a request; the user must check the phone fingerprint.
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
use qrcode::{Color, QrCode};
pub(crate) use relay::RelayForm;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

fn can_refresh_devices(error: &str) -> bool {
    error.starts_with("Keychain ")
        || matches!(
            error,
            "Login keychain unavailable"
                | "Cannot access Stoat device files"
                | "Cannot access the system credential store"
                | "Credential store unavailable"
                | "Another Stoat window is managing mobile access"
        )
}

fn error_text<'a>(error: &'a str, s: &Settings) -> &'a str {
    match error{
        "Keychain access cancelled"=>return s.t("已取消钥匙串授权。重试时，请在系统提示中允许 Stoat 访问配对记录。","Keychain access was cancelled. Allow Stoat to access the pairing record when you retry."),
        "Keychain authorization failed"=>return s.t("钥匙串未授权当前版本读取配对记录。请重试并在系统提示中允许访问。","Keychain did not authorize this build. Retry and allow access in the system prompt."),
        "Keychain interaction required"=>return s.t("请解锁 Mac 并将 Stoat 切到前台，再重试钥匙串授权。","Unlock your Mac and bring Stoat to the foreground, then retry."),
        "Login keychain unavailable"=>return s.t("登录钥匙串不可用。请在“钥匙串访问”中检查默认钥匙串。","Check your default login keychain in Keychain Access."),
        "Keychain is read-only"=>return s.t("钥匙串为只读，无法保存设备授权。","Keychain is read-only. Device authorization could not be saved."),
        "Keychain entitlement missing"=>return s.t("当前应用签名无法访问钥匙串，请使用正确签名的 Stoat。","This build lacks Keychain access. Use a signed build of Stoat."),
        "Cannot access Stoat device files"=>return s.t("无法读写 ~/.stoat 下的设备文件。请检查目录权限。","Check file permissions for the device files in ~/.stoat."),
        "Device record exceeds credential store limit"=>return s.t("设备记录过大，请移除不再使用的设备。","Device record too large. Remove unused devices."),
        _=>{}
    }
    if !s.zh() {
        return match error {
            "Cannot access the system credential store" | "Credential store unavailable" => {
                "Check access to your credential store and try again."
            }
            _ => error,
        };
    }
    match error {
        "Cannot read the private relay configuration" => {
            "无法读取自建中继配置。请检查文件和访问权限。"
        }
        "invalid: invalid private relay configuration" => "请检查中继地址、访问令牌和证书。",
        "expired: private relay credentials expired" => "中继令牌已过期，请更换令牌并更新有效期。",
        "Import a relay configuration first" => "请填写中继地址和访问令牌。",
        "Stop mobile access before changing relay" => "请先关闭手机连接，再更换中继。",
        "Another Stoat window is managing mobile access" => "其他 Stoat 窗口正在管理手机连接。",
        "Cannot access the system credential store" | "Credential store unavailable" => {
            "无法访问系统凭据库。如果凭据库已锁定，请解锁后重试。"
        }
        "Invalid Stoat credential record" => "无法识别系统凭据库里的 Stoat 记录。",
        "No private IPv4 network available" => {
            "未检测到可用的局域网 IPv4 地址。请连接局域网后重试。"
        }
        "Cannot open the Stoat link on this network" | "Unable to bind the selected network" => {
            "无法在当前网络开启手机连接。请检查网络后重试。"
        }
        "Revoke a device before adding another" | "Device limit reached" => {
            "授权设备已达上限。请先撤销一台设备的授权。"
        }
        "Pairing request no longer active" | "Pairing request expired" => {
            "配对请求已失效。请重新扫码。"
        }
        "Phone disconnected before approval" => "授权前手机已断开。请重新扫码。",
        "Cannot reach relay. Try the local network instead." => "无法连接中继。请尝试局域网直连。",
        "Unable to create invitation" => "无法生成配对码，请重试。",
        "Turn on mobile access first" => "请先开启手机连接。",
        "Mobile access unavailable" => "手机连接不可用。",
        err if err.starts_with("Access blocked locally.") => {
            "已在本机阻止此设备。请重试撤销授权，以更新系统凭据库。"
        }
        err if err.starts_with("Access ended,") => {
            "设备已断开，撤销授权的结果未能保存。重启 Stoat 前请重试撤销。"
        }
        other => other,
    }
}

fn device_status(device: &Device, s: &Settings) -> String {
    if device.online {
        return s.t("在线", "Online").to_owned();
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
    let bounds = Rect::from_min_max(
        r.min + vec2(32., 0.),
        pos2(status_text.left() - 12., r.bottom()),
    );
    let fingerprint = suffix(&device.id);
    title_detail(
        ui,
        bounds,
        &display_name(&device.name, s),
        &format!("{}  {fingerprint}", s.t("核对码", "Device ID")),
    );
    clicked
}

fn internet_hint(s: &Settings) -> &'static str {
    if stoat_link::STOAT_RELAY.is_some() {
        s.t("优先直连，必要时通过此版本指定的中继转发加密数据。中继可见设备标识、IP 地址和流量大小。","Connect directly when possible. The configured relay sees device IDs, IP addresses and traffic volume, not content.")
    } else {
        s.t("无需登录。优先直连，必要时由美国节点转发端到端加密的数据。节点可见设备标识、IP 地址和流量大小。","No sign-in required. Direct when possible, otherwise via the US relay. It sees device IDs, IP addresses and traffic volume, not content.")
    }
}

pub(super) fn show(ui: &mut Ui, app: &mut App) {
    let s = &app.state.settings;
    let p = palette(ui.ctx());
    let view = app.phone.view();
    let active = if view.custom {
        Mode::Private
    } else if view.relay {
        Mode::Internet
    } else {
        Mode::Local
    };
    let state = &mut app.settings_ui;
    if !state.mobile_initialized {
        state.mobile_initialized = true;
        state.mobile_setup = view.enabled;
        state.relay = if view.enabled { active } else { Mode::Local };
    }
    let access_failed = !view.enabled
        && view
            .error
            .as_deref()
            .is_some_and(|e| can_refresh_devices(e) || e == "Invalid Stoat credential record");
    if access_failed && !view.busy {
        state.mobile_setup = false;
    }
    let mut enabled = state.mobile_setup || view.enabled;
    let was = enabled;
    let mut invite = false;
    let mut apply = false;
    let mut revoke = None;
    let choices = [
        (Mode::Local, s.t("仅局域网", "LAN only")),
        (Mode::Internet, s.t("自动（允许跨网）", "Auto · Internet")),
        (Mode::Private, s.t("自定义中继", "Custom relay")),
    ];
    group(ui, s.t("远程访问", "Remote access"), |ui| {
        let label = s.t("允许手机连接", "Allow mobile access");
        let r = row(ui, label, true);
        if view.busy {
            ui.place(
                right_box(r, 40.),
                egui::Spinner::new().size(18.).color(p.accent),
            );
        } else {
            toggle(ui, r, "mobile-access", label, &mut enabled);
        }
        let r = row(ui, s.t("连接方式", "Connection"), false);
        ui.add_enabled_ui(!view.busy, |ui| {
            choose(
                ui,
                right_box(r, 188.),
                "mobile-mode",
                &mut state.relay,
                &choices,
            )
        });
        let hint=match state.relay {
            Mode::Local=>s.t("手机和电脑连接同一局域网，数据直接在两台设备之间传输。","Connect both devices to the same local network. Traffic stays between them."),
            Mode::Internet=>internet_hint(s),
            Mode::Private=>s.t("使用自己的 Iroh 中继。电脑和手机需填写同一个中继地址，可分别使用不同的令牌。","Use your own Iroh relay. Enter the same address on both devices. Each device may use a separate token."),
        };
        paragraph(ui, hint, p.muted);
        if !enabled && !view.busy && !access_failed && state.relay != Mode::Private {
            ui.add_space(sp::CONTROL_GAP);
            let action = row_rect(ui, sp::SETTINGS_ROW);
            if button(
                ui,
                right_box(action, 176.),
                "pair-now",
                s.t("开启并配对手机", "Enable and pair"),
                true,
            )
            .clicked()
            {
                enabled = true;
                invite = true;
            }
        }
        ui.add_space(sp::SETTINGS_INSET);
    });
    if enabled != was {
        if !enabled {
            state.mobile_setup = false;
            app.phone.stop();
            state.manage_devices = false;
        } else if state.relay == Mode::Internet {
            state.dialog = Some(SettingsDialog::Mobile(Dialog::Relay {
                mode: Mode::Internet,
                custom_host: None,
                pair: invite,
            }));
        } else {
            state.mobile_setup = true;
            if state.relay == Mode::Local {
                app.phone.start(false);
                if invite {
                    state.dialog =
                        Some(SettingsDialog::Mobile(Dialog::Pair(Invitation::default())));
                }
            }
        }
        return;
    }
    if enabled {
        if state.relay == Mode::Private {
            let clear = ui
                .add_enabled_ui(!view.busy, |ui| {
                    relay::editor(ui, &mut app.phone.form, s, !view.custom)
                })
                .inner;
            if clear {
                app.phone.clear_relay();
                return;
            }
        }
        let pending = !view.enabled
            || state.relay != active
            || (active == Mode::Private && app.phone.form.dirty);
        card(ui, |ui| {
            let r = row_rect(ui, sp::SETTINGS_ROW);
            let status = if view.enabled {
                format!("{} · {}", s.t("当前", "Active"), choices[active as usize].1)
            } else {
                s.t("尚未连接", "Not connected").to_owned()
            };
            let action = right_box(r, 152.);
            title_detail(
                ui,
                Rect::from_min_max(r.min, pos2(action.left() - 8., r.bottom())),
                &status,
                "",
            );
            if view.busy {
                return;
            }
            if pending {
                apply = button(
                    ui,
                    action,
                    "apply-mode",
                    s.t("应用并连接", "Apply & connect"),
                    true,
                )
                .clicked();
            } else {
                invite = button(
                    ui,
                    action,
                    "mobile-code",
                    s.t("显示配对码", "Show code"),
                    false,
                )
                .clicked();
            }
        });
    }
    if let Some(error) = &view.error {
        let retry_load = !view.enabled && can_refresh_devices(error) && view.failed_start.is_none();
        let retry_revoke = view.unsaved_revocations.first();
        let retry_start = view.failed_start.filter(|_| access_failed);
        let mut retry = false;
        card(ui, |ui| {
            ui.add_space(sp::ITEM_GAP);
            let r = row_rect(ui, 32.);
            let title = if retry_revoke.is_some() {
                s.t("设备授权未保存", "Device changes not saved")
            } else if view.failed_start.is_some() {
                s.t("手机连接未开启", "Mobile access is off")
            } else if retry_load {
                s.t("无法读取授权设备", "Could not load devices")
            } else {
                s.t("手机连接遇到问题", "Mobile access issue")
            };
            icon(
                ui.painter(),
                r.left_center() + vec2(10., 0.),
                "circle-alert",
                18.,
                p.negative,
            );
            text(
                ui,
                r.left_center() + vec2(28., 0.),
                Align2::LEFT_CENTER,
                title,
                14.,
                p.ink,
            );
            if retry_start.is_some() || retry_load || retry_revoke.is_some() {
                let label = if retry_revoke.is_some() {
                    s.t("重试撤销", "Retry revoke")
                } else if retry_start.is_some() {
                    s.t("重新开启", "Try again")
                } else {
                    s.t("重新读取", "Reload")
                };
                retry = ui
                    .add_enabled_ui(!view.busy, |ui| {
                        button(ui, right_box(r, 112.), "retry-phone", label, false)
                    })
                    .inner
                    .clicked();
            } else if icon_button(
                ui,
                right_box(r, 32.),
                "dismiss-phone-error",
                "x",
                s.t("忽略提示", "Dismiss"),
                !view.busy,
            )
            .clicked()
            {
                app.phone.clear_error();
            }
            ui.add_space(sp::DETAIL_GAP);
            ui.horizontal_top(|ui| {
                ui.add_space(sp::TREE_ICON);
                ui.vertical(|ui| {
                    if s.zh()
                        && let Some(code) = error.strip_prefix("Keychain error ")
                    {
                        paragraph(
                            ui,
                            &format!(
                                "钥匙串访问失败 {code}。请检查登录钥匙串和 Stoat 的访问权限。"
                            ),
                            p.muted,
                        );
                    } else {
                        paragraph(ui, error_text(error, s), p.muted);
                    }
                });
            });
            ui.add_space(sp::SETTINGS_INSET);
        });
        if retry {
            if let Some(id) = retry_revoke {
                app.phone.revoke(id);
            } else if let Some(mode) = retry_start {
                state.relay = mode;
                state.mobile_setup = true;
                if mode == Mode::Private {
                    if let Ok((_, config)) = app.phone.form.validated(s) {
                        app.phone.start_custom(config);
                    } else {
                        app.phone.clear_error();
                    }
                } else {
                    app.phone.start(mode == Mode::Internet);
                }
            } else {
                app.phone.load_devices();
            }
        }
        if access_failed && retry_revoke.is_none() {
            return;
        }
    }
    if !enabled && view.unsaved_revocations.is_empty() {
        let title = if state.manage_devices {
            s.t("收起授权管理", "Hide device access")
        } else {
            s.t("管理设备授权", "Manage device access")
        };
        if ui.link(title).clicked() {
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
    group(ui, s.t("已授权的设备", "Authorized devices"), |ui| {
        if view.devices.is_empty() {
            let r = row_rect(ui, sp::SETTINGS_ROW);
            text(
                ui,
                r.left_center(),
                Align2::LEFT_CENTER,
                if view.busy {
                    s.t("正在读取设备…", "Loading devices…")
                } else if view.error.as_deref().is_some_and(|e| {
                    can_refresh_devices(e) || e == "Invalid Stoat credential record"
                }) {
                    s.t("未能读取授权设备。", "Unable to load devices.")
                } else {
                    s.t("暂无已授权的设备", "No authorized devices")
                },
                14.,
                p.muted,
            );
        }
        for (i, device) in view.devices.iter().enumerate() {
            if device_row(ui, device, s, i, &view) {
                if view.unsaved_revocations.contains(&device.id) {
                    app.phone.clear_error();
                    app.phone.revoke(&device.id);
                    continue;
                }
                revoke = Some(Dialog::Revoke {
                    id: device.id.clone(),
                    name: display_name(&device.name, s),
                });
            }
        }
    });
    if let Some(d) = revoke {
        app.settings_ui.dialog = Some(SettingsDialog::Mobile(d));
    } else if apply {
        let mode = app.settings_ui.relay;
        let custom_host = if mode == Mode::Private {
            match app.phone.form.validated(s) {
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
            custom_host,
            pair: false,
        }));
    } else if invite {
        app.settings_ui.dialog = Some(SettingsDialog::Mobile(Dialog::Pair(Invitation::default())));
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
                s.t("应用连接方式？", "Apply connection method?"),
                close,
                |ui| {
                    if let Some(host) = custom_host {
                        paragraph(ui, host, palette(ctx).accent);
                        ui.add_space(sp::ITEM_GAP);
                        paragraph(ui,s.t("请确认你信任这个中继。中继无法读取加密内容，但可见 IP 地址和流量大小。","Confirm you trust this relay. It cannot read encrypted content but sees IP addresses and traffic volume."),palette(ctx).ink);
                    } else if *mode == Mode::Internet {
                        paragraph(ui, internet_hint(s), palette(ctx).ink);
                    }
                    if phone.view().enabled {
                        ui.add_space(sp::CONTROL_GAP);
                        paragraph(ui,s.t("切换会断开当前连接。手机使用新方式时可能需要重新配对。","Changing methods disconnects current devices. You may need to pair again."),palette(ctx).muted);
                    }
                    let result = actions(ui, s.t("取消", "Cancel"), s.t("连接", "Connect"));
                    allow = result == Some(true);
                    result.is_some()
                },
            );
            if allow {
                if *mode == Mode::Private {
                    if let Ok((_, config)) = phone.form.validated(s) {
                        phone.start_custom(config);
                        app.phone.form.dirty = false;
                    }
                } else {
                    app.settings_ui.mobile_setup = true;
                    phone.start(*mode == Mode::Internet);
                    if *pair {
                        app.settings_ui.dialog =
                            Some(SettingsDialog::Mobile(Dialog::Pair(Invitation::default())));
                    }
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
                            "设备会断开连接。再次使用时需要重新扫码配对。",
                            "This device will disconnect and will need to pair again.",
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
    let mut accept = false;
    let title = if v.pending.is_some() {
        s.t("确认设备", "Check this device")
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
            let bounds = Rect::from_min_max(header.min + vec2(40., 0.), header.max);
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
            let details=s.t(
                "请确认这 8 位字符与手机上显示的一致。授权后，这台设备可以查看并操作所有 Stoat 终端。",
                "Match these 8 characters on your phone. Once authorized, this device can view and control all Stoat terminals.",
            );
            paragraph(ui, details, p.ink);
            let result = actions(ui, s.t("拒绝", "Deny"), s.t("授权", "Allow"));
            accept = result == Some(true);
            result.is_some()
        } else if let Some(error) = &v.error {
            paragraph(ui, error_text(error, s), palette(ctx).negative);
            if v.enabled && !v.busy {
                match actions(ui, s.t("取消", "Cancel"), s.t("重试", "Retry")) {
                    Some(true) => {
                        phone.clear_error();
                        *state = Invitation::default();
                        false
                    }
                    Some(false) => true,
                    None => false,
                }
            } else {
                ui.add_space(sp::FIELD_GAP);
                let row = row_rect(ui, 32.);
                button(
                    ui,
                    right_box(row, 88.),
                    "dismiss-mobile",
                    s.t("关闭", "Close"),
                    false,
                )
                .clicked()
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

fn show_code(ui: &mut Ui, s: &Settings, phone: &Phone, state: &mut Invitation, v: &View) -> bool {
    let p = palette(ui.ctx());
    let Some(code) = v.code.as_deref().filter(|_| v.expires_in > 0) else {
        state.image = None;
        if !state.requested && !state.shown && v.enabled && !v.busy {
            state.requested = true;
            phone.invite();
        }
        if state.requested && !v.busy && !v.enabled {
            paragraph(
                ui,
                s.t("手机连接已关闭。", "Mobile access is off."),
                p.muted,
            );
            return true;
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
    let timer = format!("{:02}:{:02}", v.expires_in / 60, v.expires_in % 60);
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
mod tests {
    use super::*;

    #[test]
    fn locked_keychain_retries_loading_without_enabling_a_listener() {
        use super::super::Language;
        let locked = "Cannot access the system credential store";
        let mut s = Settings {
            language: Language::Chinese,
            ..Settings::default()
        };
        assert!(error_text(locked, &s).contains("解锁后重试"));
        s.language = Language::English;
        assert!(error_text(locked, &s).contains("try again"));
        assert!(can_refresh_devices(locked));
        assert!(!can_refresh_devices(
            "Cannot read the private relay configuration"
        ));
        assert!(!can_refresh_devices(
            "expired: private relay credentials expired"
        ));
    }

    #[test]
    fn scanner_decodes_rendered_modules_at_desktop_scales() {
        let code = format!("stoat://pair/v1/{}", "XA12z_aBw-3Q5".repeat(21));
        let matrix = qr_image(&code).unwrap();
        let n = matrix.width();
        for scale in [2, 3, 5] {
            let mut reader =
                rqrr::PreparedImage::prepare_from_greyscale(n * scale, n * scale, |x, y| {
                    matrix[(x / scale, y / scale)].r()
                });
            let grids = reader.detect_grids();
            assert_eq!(grids.len(), 1);
            assert_eq!(grids[0].decode().unwrap().1, code);
        }
    }

    #[test]
    fn device_identity_is_not_derived_from_its_display_name() {
        assert_eq!(suffix("1234567890ABCD"), "7890abcd");
        let s = Settings::default();
        assert_eq!(
            display_name("Laptop\n\u{202e}phone\u{2069}", &s),
            "Laptopphone"
        );
    }
}
