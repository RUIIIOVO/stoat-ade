//! Keep backend diagnostics and private configuration out of display strings.
use super::super::controls::*;
use super::{Phone, Settings, View, paragraph};
use crate::{
    spacing as sp,
    visual::{icon, palette},
};
use egui::{Rect, Ui, pos2, vec2};

pub(super) fn can_refresh_devices(error: &str) -> bool {
    error.starts_with("Keychain ")
        || matches!(
            error,
            "Login keychain unavailable"
                | "Cannot access Stoat device files"
                | "Cannot access the system credential store"
                | "Credential store unavailable"
                | "Another Stoat window is managing mobile access"
                | "Invalid Stoat credential record"
        )
}

pub(super) fn error_text(error: &str, s: &Settings) -> &'static str {
    // A transport error can include a URL or a path. Only render known messages.
    match error {
        "Keychain access cancelled" => s.t(
            "已取消钥匙串授权。重试时，请允许 Stoat 访问配对记录。",
            "Keychain access was cancelled. Allow Stoat to access the pairing record when you retry.",
        ),
        "Keychain authorization failed" => s.t(
            "钥匙串未授权当前版本读取配对记录。请重试并在系统提示中允许访问。",
            "Keychain did not authorize this build. Retry and allow access in the system prompt.",
        ),
        "Keychain interaction required" => s.t(
            "请解锁 Mac 并将 Stoat 切到前台，再重试钥匙串授权。",
            "Unlock your Mac and bring Stoat to the foreground, then retry.",
        ),
        "Login keychain unavailable" => s.t(
            "登录钥匙串不可用。请在“钥匙串访问”中检查默认钥匙串。",
            "Check your default login keychain in Keychain Access.",
        ),
        "Keychain is read-only" => s.t(
            "钥匙串为只读，无法保存设备授权。",
            "Keychain is read-only. Device authorization could not be saved.",
        ),
        "Keychain entitlement missing" => s.t(
            "当前应用签名无法访问钥匙串，请使用正确签名的 Stoat。",
            "This build lacks Keychain access. Use a signed build of Stoat.",
        ),
        "Cannot access Stoat device files" => s.t(
            "无法读写 ~/.stoat 下的设备文件。请检查目录权限。",
            "Check file permissions for the device files in ~/.stoat.",
        ),
        "Device record exceeds credential store limit" => s.t(
            "设备记录过大，请移除不再使用的设备。",
            "Device record too large. Remove unused devices.",
        ),
        "Cannot read the private relay configuration" => s.t(
            "无法读取中继配置。请检查文件和访问权限。",
            "Check the relay file and its permissions.",
        ),
        "invalid: invalid private relay configuration" => s.t(
            "请检查中继地址、访问令牌和证书。",
            "Check the relay URL, token and certificate.",
        ),
        "expired: private relay credentials expired" => s.t(
            "中继令牌已过期。请更新令牌和有效期，再重新开启连接。设备授权已保留。",
            "The relay token expired. Update the token and expiry, then enable access again. Paired devices are still authorized.",
        ),
        "Import a relay configuration first" => s.t(
            "请填写中继地址和访问令牌。",
            "Enter a relay URL and token first.",
        ),
        "Stop mobile access before changing relay" => s.t(
            "请先关闭手机连接，再更换中继。",
            "Turn off mobile access before changing relays.",
        ),
        "Another Stoat window is managing mobile access" => s.t(
            "其他 Stoat 窗口正在管理手机连接。",
            "Another Stoat window is managing mobile access.",
        ),
        "Cannot access the system credential store" | "Credential store unavailable" => s.t(
            "无法访问系统凭据库。如果凭据库已锁定，请解锁后重试。",
            "Check access to your credential store and try again.",
        ),
        "Invalid Stoat credential record" => s.t(
            "无法识别系统凭据库里的 Stoat 记录。",
            "Could not read the Stoat record in your credential store.",
        ),
        "No private IPv4 network available" => s.t(
            "未检测到可用的局域网 IPv4 地址。请连接局域网后重试。",
            "No private IPv4 address found. Join a local network and try again.",
        ),
        "Cannot open the Stoat link on this network" | "Unable to bind the selected network"
        | "offline: unable to initialize network" => s.t(
            "无法在当前网络开启手机连接。请检查网络后重试。",
            "Check your network and try enabling mobile access again.",
        ),
        "Revoke a device before adding another" | "Device limit reached" => s.t(
            "授权设备已达上限。请先撤销一台设备的授权。",
            "Device limit reached. Revoke a device before adding another.",
        ),
        "Pairing request no longer active" | "Pairing request expired" => s.t(
            "配对请求已失效。请重新扫码。",
            "Pairing request expired. Scan a new code.",
        ),
        "Phone disconnected before approval" => s.t(
            "手机已断开。请重新扫码。",
            "Phone disconnected before approval. Scan a new code.",
        ),
        "Cannot reach relay. Try the local network instead." => s.t(
            "无法连接中继。请检查地址、网络和凭据后重试。",
            "Relay unavailable. Check the address, network and credentials, then retry.",
        ),
        "Unable to create invitation" | "invalid: missing connection address" => s.t(
            "无法生成配对码。请检查网络后重试。",
            "Could not create a pairing code. Check the network and try again.",
        ),
        "Turn on mobile access first" => s.t("请先开启手机连接。","Turn on mobile access first."),
        err if err.starts_with("Access blocked locally.") => s.t(
            "已在本机阻止此设备。请重试撤销授权，以更新系统凭据库。",
            "Access blocked locally. Retry revocation to update your credential store.",
        ),
        err if err.starts_with("Access ended,") => s.t(
            "设备已断开，但未能保存撤销结果。请在重启 Stoat 前重试。",
            "Device disconnected. Retry revocation before restarting Stoat.",
        ),
        err if err.starts_with("Keychain error ") => s.t(
            "钥匙串访问失败。请检查登录钥匙串和 Stoat 的访问权限。",
            "Check your login keychain and allow Stoat to access it.",
        ),
        _ => s.t("手机连接不可用，请稍后重试。", "Mobile access is unavailable. Try again later."),
    }
}

pub(super) fn problem(ui: &mut Ui, s: &Settings, view: &View, phone: &Phone, error: &str) -> bool {
    let p = palette(ui.ctx());
    let retry_load = !view.enabled && can_refresh_devices(error) && view.failed_start.is_none();
    let retry_revoke = view.unsaved_revocations.first();
    let retry_start = view.failed_start.is_some();
    let mut retry = false;
    card(ui, |ui| {
        ui.add_space(sp::ITEM_GAP);
        let r = row_rect(ui, 32.);
        let title = if retry_revoke.is_some() {
            s.t("设备授权未保存", "Device changes not saved")
        } else if retry_start && view.enabled {
            s.t("未能切换连接方式", "Could not change method")
        } else if retry_start {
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
        let action = right_box(r, 112.);
        title_detail(
            ui,
            Rect::from_min_max(
                r.min + vec2(28., 0.),
                pos2(action.left() - sp::CONTROL_GAP, r.bottom()),
            ),
            title,
            "",
        );
        if retry_start || retry_load || retry_revoke.is_some() {
            let label = if retry_revoke.is_some() {
                s.t("重试撤销", "Retry revoke")
            } else if retry_start {
                s.t("重新开启", "Try again")
            } else {
                s.t("重新读取", "Reload")
            };
            retry = ui
                .add_enabled_ui(!view.busy, |ui| {
                    button(ui, action, "retry-phone", label, false)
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
            phone.clear_error();
        }
        ui.add_space(sp::CONTROL_GAP);
        paragraph(ui, error_text(error, s), p.muted);
        ui.add_space(sp::SETTINGS_INSET);
    });
    if retry {
        if let Some(id) = retry_revoke {
            phone.revoke(id);
        } else if retry_load {
            phone.load_devices();
        } else {
            return true;
        }
    }
    false
}
