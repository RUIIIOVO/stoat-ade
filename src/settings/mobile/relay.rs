//! Private settings only live in the running process. Never put them in
//! workspace preferences, QR codes or the setup prompt.
use super::{Settings, button, group, left_box, palette, paragraph, right_box, row_rect};
use crate::{
    controls::{integer, integer_field},
    spacing as sp,
};
use egui::{TextEdit, Ui};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
pub(crate) struct RelayForm {
    url: String,
    token: String,
    ca: String,
    expiry: String,
    pub(super) dirty: bool,
    pub(super) error: Option<&'static str>,
    notice: Option<&'static str>,
}
impl Drop for RelayForm {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}
#[derive(Serialize, Deserialize)]
struct Fields<'a> {
    url: std::borrow::Cow<'a, str>,
    token: std::borrow::Cow<'a, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ca_der: Option<std::borrow::Cow<'a, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<u64>,
}

impl RelayForm {
    pub(super) fn validated(
        &self,
        s: &Settings,
    ) -> Result<(String, Zeroizing<String>), &'static str> {
        let invalid = s.t(
            "请检查 HTTPS 地址、访问令牌和可选的 CA 证书。",
            "Check the HTTPS address, token and optional CA certificate.",
        );
        if self.url.trim().is_empty() || self.token.trim().is_empty() {
            return Err(s.t(
                "请填写中继地址和访问令牌。",
                "Enter the relay URL and token.",
            ));
        }
        let fields = Fields {
            url: self.url.trim().into(),
            token: self.token.trim().into(),
            ca_der: (!self.ca.trim().is_empty()).then(|| self.ca.trim().into()),
            expires_at: if self.expiry.trim().is_empty() {
                None
            } else {
                Some(integer(&self.expiry, 0..=u64::MAX).ok_or_else(|| {
                    s.t(
                        "有效期请填写 Unix 秒数。",
                        "Enter the expiration time in Unix seconds.",
                    )
                })?)
            },
        };
        let config = Zeroizing::new(serde_json::to_string_pretty(&fields).map_err(|_| invalid)?);
        let url = stoat_link::check_relay_config(&config).map_err(|e| {
            if e.starts_with("expired:") {
                s.t(
                    "令牌已过期，请更新令牌和有效期。",
                    "Token expired. Update the token and expiry.",
                )
            } else {
                invalid
            }
        })?;
        Ok((url, config))
    }
    fn import(&mut self, s: &Settings) -> Result<(), &'static str> {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return Ok(());
        };
        let failure = s.t(
            "无法读取配置。请选择不超过 8 KiB 的有效 JSON 文件。",
            "Choose a valid JSON profile up to 8 KiB.",
        );
        if !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 8192)
        {
            return Err(failure);
        }
        let mut buf = Zeroizing::new(String::new());
        fs::File::open(path)
            .and_then(|f| f.take(8193).read_to_string(&mut buf))
            .map_err(|_| failure)?;
        stoat_link::check_relay_config(&buf).map_err(|e| {
            if e.starts_with("expired:") {
                s.t("导入的令牌已过期。", "The imported token has expired.")
            } else {
                failure
            }
        })?;
        let input: Fields = serde_json::from_str(&buf).map_err(|_| failure)?;
        *self = Self {
            url: input.url.into_owned(),
            token: input.token.into_owned(),
            ca: input.ca_der.unwrap_or_default().into_owned(),
            expiry: input.expires_at.map(|v| v.to_string()).unwrap_or_default(),
            dirty: true,
            error: None,
            notice: Some(s.t(
                "已导入，请核对后应用。",
                "Imported. Review and apply the settings.",
            )),
        };
        Ok(())
    }
    fn export(&mut self, s: &Settings) -> Result<(), &'static str> {
        let (_, config) = self.validated(s)?;
        let Some(path) = rfd::FileDialog::new()
            .set_title(s.t("导出含访问令牌的配置", "Export settings including token"))
            .set_file_name("stoat-relay.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return Ok(());
        };
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|_| {
            s.t(
                "无法新建文件，请选择未使用的文件名。",
                "Could not create file. Choose a new filename.",
            )
        })?;
        if file
            .write_all(config.as_bytes())
            .and_then(|_| file.sync_all())
            .is_err()
        {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(s.t(
                "写入失败，请检查磁盘空间。",
                "Could not write file. Check free space.",
            ));
        }
        self.notice = Some(s.t(
            "配置已导出，请妥善保管。",
            "Exported. Store this file securely.",
        ));
        Ok(())
    }
}

fn input(ui: &mut Ui, label: &str, value: &mut String, hint: &str, secret: bool) -> bool {
    let c = palette(ui.ctx());
    ui.add_space(sp::ITEM_GAP);
    ui.label(egui::RichText::new(label).color(c.ink));
    ui.add_space(sp::CONTROL_GAP);
    let rect = row_rect(ui, sp::FORM_HEIGHT);
    crate::controls::edit_field(
        ui,
        rect,
        TextEdit::singleline(value)
            .password(secret)
            .hint_text(hint)
            .char_limit(8192),
    )
    .changed()
}

pub(super) fn editor(ui: &mut Ui, form: &mut RelayForm, s: &Settings, can_clear: bool) -> bool {
    let mut clear = false;
    let p = palette(ui.ctx());
    group(ui, s.t("中继设置", "Relay settings"), |ui| {
        let mut changed = input(
            ui,
            s.t("中继地址", "Relay URL"),
            &mut form.url,
            "https://relay.example.com",
            false,
        );
        changed |= input(
            ui,
            s.t("访问令牌", "Access token"),
            &mut form.token,
            s.t(
                "32–256 位字母、数字、短横线或下划线",
                "32–256 letters, digits, hyphens or underscores",
            ),
            true,
        );
        ui.add_space(sp::ITEM_GAP);
        ui.collapsing(s.t("高级选项", "Advanced"), |ui| {
            changed |= input(
                ui,
                s.t("CA 证书（可选）", "CA certificate (optional)"),
                &mut form.ca,
                "Base64 DER",
                false,
            );
            ui.add_space(sp::ITEM_GAP);
            ui.label(
                egui::RichText::new(s.t("到期时间（可选）", "Expires at (optional)")).color(p.ink),
            );
            ui.add_space(sp::CONTROL_GAP);
            changed |= integer_field(
                ui,
                &mut form.expiry,
                s.t("Unix 时间戳，单位为秒", "Unix timestamp in seconds"),
                s.t(
                    "有效期请填写 Unix 秒数。",
                    "Enter the expiration time in Unix seconds.",
                ),
                0..=u64::MAX,
                true,
            )
            .changed();
        });
        if changed {
            form.dirty = true;
            form.notice = None;
            form.error = None;
        }
        ui.add_space(sp::ITEM_GAP);
        paragraph(
            ui,
            s.t(
                "复制一句话，让 AI 帮你搭建中继。请勿向 AI 发送令牌或私钥。",
                "Copy a setup prompt for your AI assistant. Never share tokens or private keys.",
            ),
            p.muted,
        );
        let docs = option_env!("STOAT_RELAY_GUIDE_URL").filter(|v| v.starts_with("https://"));
        let r = row_rect(ui, 48.);
        if button(
            ui,
            left_box(r, 160.),
            "copy-relay-prompt",
            s.t("复制配置提示词", "Copy setup prompt"),
            false,
        )
        .clicked()
        {
            let mut prompt=s.t("请指导我在自己的服务器上部署兼容 Stoat 的 Iroh Relay 1.7.0，配置 HTTPS、访问令牌和防火墙，告诉我如何在电脑和手机填写中继地址和各自的令牌，并在本机验证连接，不要索取或输出任何密钥。","Guide me through deploying an Iroh Relay 1.7.0 for Stoat on my own server with HTTPS, token authentication and firewall rules. Explain how to enter the address and separate tokens on desktop and mobile and verify connectivity locally without disclosing any secrets.").to_owned();
            if let Some(url) = docs {
                prompt.push(' ');
                prompt.push_str(url);
            }
            ui.ctx().copy_text(prompt);
            form.notice = Some(s.t("已复制提示词。", "Prompt copied."));
        }
        if let Some(url) = docs {
            ui.place(
                right_box(r, 140.),
                egui::Hyperlink::from_label_and_url(s.t("配置指南", "Setup guide"), url),
            );
        }
        paragraph(ui,s.t("配置仅保留到退出应用。导出的 JSON 含明文令牌，请只保存在可信位置。","Settings last until you quit. The JSON file includes the token in plain text. Store it securely."),p.muted);
        let row = row_rect(ui, sp::SETTINGS_ROW);
        if button(
            ui,
            left_box(row, 120.),
            "import-relay",
            s.t("导入 JSON", "Import JSON"),
            false,
        )
        .clicked()
        {
            form.notice = None;
            form.error = form.import(s).err();
        }
        if button(
            ui,
            left_box(row, 120.).translate(egui::vec2(120. + sp::CONTROL_GAP, 0.)),
            "export-relay",
            s.t("导出 JSON", "Export JSON"),
            false,
        )
        .clicked()
        {
            form.notice = None;
            form.error = form.export(s).err();
        }
        if can_clear {
            clear = button(
                ui,
                right_box(row, 84.),
                "clear-relay",
                s.t("清除", "Clear"),
                false,
            )
            .clicked();
        }
        if let Some(msg) = form.error.or(form.notice) {
            paragraph(
                ui,
                msg,
                if form.error.is_some() {
                    p.negative
                } else {
                    p.positive
                },
            );
            ui.add_space(sp::ITEM_GAP);
        }
    });
    clear
}
