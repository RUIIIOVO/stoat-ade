//! Manual sync is deliberately separate from terminal permissions and pairing.
use super::{Appearance, Cursor, Language, Settings, controls::*};
use crate::{spacing as sp, visual::palette};
use egui::{RichText, Ui};
use std::{
    io::{Read, Write},
    time::Duration,
};
use stoat_link::preferences::Shortcuts;
use stoat_link::{
    cloud::{self, Action},
    preferences::Preferences,
};

impl Settings {
    fn portable(&self) -> Preferences {
        Preferences {
            version: 1,
            shortcuts: self.shortcut_set(),
            language: match self.language {
                Language::Chinese => "zh",
                Language::English => "en",
                Language::System => "auto",
            }
            .into(),
            theme: match self.theme {
                Appearance::System => "auto",
                Appearance::Light => "light",
                Appearance::Dark => "dark",
            }
            .into(),
            chat_size: self.chat_size as u8,
            terminal_size: self.terminal_size as u8,
            cursor: match self.cursor {
                Cursor::Bar => "bar",
                Cursor::Block => "block",
                Cursor::Underline => "underline",
            }
            .into(),
            line_height: self.line_height,
            ligatures: self.ligatures,
            start_terminal: self.start_terminal,
        }
    }
    fn apply_preferences(&mut self, p: Preferences) {
        self.language = match p.language.as_str() {
            "zh" => Language::Chinese,
            "en" => Language::English,
            _ => Language::System,
        };
        self.theme = match p.theme.as_str() {
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => Appearance::System,
        };
        self.cursor = match p.cursor.as_str() {
            "bar" => Cursor::Bar,
            "underline" => Cursor::Underline,
            _ => Cursor::Block,
        };
        self.chat_size = p.chat_size.into();
        self.terminal_size = p.terminal_size.into();
        self.line_height = p.line_height;
        self.ligatures = p.ligatures;
        self.start_terminal = p.start_terminal;
    }
}

#[derive(Default)]
pub(super) struct SyncUi {
    login: Option<cloud::Login>,
    session: Option<std::sync::Arc<cloud::Account>>,
    remote_keys: Shortcuts,
    loaded: bool,
    include_keys: bool,
    revision: u64,
    pending: Option<cloud::Job>,
    preview: Option<(Preferences, Option<u64>)>,
    status: &'static str,
}

fn export(s: &Settings) -> &'static str {
    let Some(path) = rfd::FileDialog::new()
        .set_file_name("stoat-settings.json")
        .save_file()
    else {
        return "";
    };
    let Ok(mut file) = std::fs::File::create_new(&path) else {
        return "create";
    };
    if file
        .write_all(s.portable().json().as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return "file";
    }
    "exported"
}

fn import() -> Result<Option<Preferences>, &'static str> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("JSON", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    if !path.is_file() {
        return Err("file");
    }
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|f| {
            f.take(Preferences::LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| "file")?;
    Preferences::parse(&bytes).map(Some).ok_or("invalid")
}

impl SyncUi {
    fn start(&mut self, action: Action) {
        let Some(account) = &self.session else { return };
        match cloud::start(account, action) {
            Ok(job) => {
                self.pending = Some(job);
                self.status = "busy";
            }
            Err(e) => self.status = e.status(),
        }
    }
    fn poll(&mut self, ui: &Ui) {
        if let Some(sign_in) = &self.login {
            ui.ctx().request_repaint_after(Duration::from_millis(300));
            if let Some(result) = sign_in.poll() {
                self.login = None;
                match result {
                    Ok(account) => {
                        self.session = Some(account);
                        self.start(Action::Download);
                    }
                    Err(e) => self.status = e.status(),
                }
            }
        }
        let Some(job) = &self.pending else { return };
        match job.try_recv() {
            Ok(Ok(reply)) => {
                if let Some(p) = reply.preferences {
                    self.include_keys = true;
                    self.preview = Some((p, Some(reply.revision)));
                    self.status = "";
                } else {
                    self.revision = reply.revision;
                    self.loaded = true;
                    self.status = "uploaded";
                }
            }
            Ok(Err(cloud::Error::Code)) => {
                *self = Self::default();
                self.status = "code";
            }
            Ok(Err(cloud::Error::Missing)) => {
                self.loaded = true;
                self.status = "missing";
                self.revision = 0;
                self.remote_keys.clear();
            }
            Ok(Err(e)) => self.status = e.status(),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.status = "offline",
            Err(_) => {
                ui.ctx().request_repaint_after(Duration::from_millis(120));
                return;
            }
        }
        self.pending = None;
    }
    fn message(&self, s: &Settings) -> &'static str {
        match self.status {
            "code" => s.t("登录已过期，请重新登录。", "Sign in again."),
            "offline" => s.t(
                "无法连接同步服务，本机设置未更改。",
                "Sync unavailable. Local settings are unchanged.",
            ),
            "missing" => s.t(
                "已登录，云端尚未保存配置。",
                "Signed in. No cloud copy yet.",
            ),
            "conflict" => s.t(
                "云端版本已变化，请下载后核对。",
                "The cloud copy changed. Download it for review.",
            ),
            "limited" => s.t(
                "请求过于频繁，请稍后重试。",
                "Too many requests. Try again later.",
            ),
            "keys" => s.t(
                "快捷键冲突或无法识别。请取消同步快捷键后重试。",
                "Shortcut conflict. Deselect shortcuts and retry.",
            ),
            "invalid" => s.t(
                "配置无效或版本不兼容。",
                "Invalid or incompatible settings.",
            ),
            "exported" => s.t("已导出本机设置。", "Settings exported."),
            "file" => s.t("文件读写失败。", "Could not read or write file."),
            "create" => s.t("无法创建文件，请选择新文件名。", "Choose a new filename."),
            "busy" => s.t("正在同步…", "Syncing…"),
            "uploaded" => s.t("已上传加密配置。", "Encrypted settings uploaded."),
            "applied" => s.t("已应用设置。", "Settings applied."),
            _ => "",
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, s: &mut Settings) {
        self.poll(ui);
        let muted = palette(ui.ctx()).muted;
        let t = |zh: &'static str, en: &'static str| s.t(zh, en);
        let mut apply = false;
        group(ui, t("Stoat 云同步", "Stoat Sync"), |ui| {
            ui.add_space(sp::ITEM_GAP);
            ui.label(RichText::new(t("同步外观、语言、终端显示和快捷键。主机、对话和设备授权留在本机。","Sync appearance, language, terminal display and shortcuts. Hosts, chats and device access stay local.")).color(muted));
            ui.add_space(sp::ITEM_GAP);
            if let Some(login) = &self.login {
                ui.label(format!(
                    "{}  {}",
                    t("浏览器核对码", "Browser code"),
                    login.check
                ));
                let url = login.url.clone();
                ui.horizontal(|ui| {
                    ui.hyperlink_to(t("重新打开登录页", "Reopen sign-in"), url);
                    if ui.button(t("取消", "Cancel")).clicked() {
                        self.login = None;
                    }
                });
            } else if self.session.is_none() {
                let r = row_rect(ui, sp::SETTINGS_ROW);
                if button(
                    ui,
                    left_box(r, 176.),
                    "account-login",
                    t("登录或注册", "Sign in or register"),
                    true,
                )
                .clicked()
                {
                    match cloud::Login::begin() {
                        Ok(login) => {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(&login.url));
                            self.login = Some(login);
                            self.status = "";
                        }
                        Err(e) => self.status = e.status(),
                    }
                }
            } else {
                ui.label(format!("{} · v{}", t("已登录", "Signed in"), self.revision));
                ui.add_enabled_ui(self.pending.is_none() && self.preview.is_none(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if self.loaded
                            && ui
                                .button(t("上传本机设置", "Upload local settings"))
                                .clicked()
                        {
                            let mut prefs = s.portable();
                            let mut merged = self.remote_keys.clone();
                            merged.append(&mut prefs.shortcuts);
                            prefs.shortcuts = merged;
                            self.start(if self.revision == 0 {
                                Action::Create(prefs)
                            } else {
                                Action::Upload(prefs, self.revision)
                            })
                        }
                        if ui.button(t("下载并预览", "Download and review")).clicked() {
                            self.start(Action::Download)
                        }
                        if ui.button(t("退出登录", "Sign out")).clicked() {
                            if let Some(account) = self.session.take() {
                                account.logout();
                            }
                            *self = Self::default();
                        }
                    });
                });
            }
            ui.add_space(sp::ITEM_GAP);
            ui.label(
                RichText::new(t(
                    "按操作系统分别同步快捷键。手机配对无需登录。",
                    "Shortcuts sync per operating system. Phone pairing needs no account.",
                ))
                .color(muted),
            );
            ui.add_space(sp::ITEM_GAP);
        });
        ui.add_space(sp::SETTINGS_GAP);
        group(ui, t("本地配置", "Local settings"), |ui| {
            let r = row_rect(ui, sp::SETTINGS_ROW);
            ui.add_enabled_ui(
                self.login.is_none() && self.pending.is_none() && self.preview.is_none(),
                |ui| {
                    if button(
                        ui,
                        left_box(r, 132.),
                        "export-settings",
                        t("导出 JSON", "Export JSON"),
                        false,
                    )
                    .clicked()
                    {
                        self.status = export(s)
                    }
                    if button(
                        ui,
                        right_box(r, 132.),
                        "import-settings",
                        t("导入 JSON", "Import JSON"),
                        false,
                    )
                    .clicked()
                    {
                        match import() {
                            Ok(Some(p)) => {
                                self.include_keys = true;
                                self.preview = Some((p, None));
                                self.status = "";
                            }
                            Ok(None) => {}
                            Err(e) => self.status = e,
                        }
                    }
                },
            );
        });
        ui.add_space(sp::BLOCK_GAP);
        if let Some((prefs, revision)) = &self.preview {
            ui.label(t(
                "确认后将替换本机的以下偏好",
                "Review before replacing these local settings",
            ));
            ui.label(format!(
                "{} · {}    {} / {} pt    ×{}    {}",
                prefs.language,
                prefs.theme,
                prefs.chat_size,
                prefs.terminal_size,
                prefs.line_height,
                prefs.cursor
            ));
            let remote = prefs.shortcuts.clone();
            if let Some(keys) = remote.get(std::env::consts::OS) {
                ui.checkbox(
                    &mut self.include_keys,
                    format!(
                        "{} ({}) · {}",
                        t("应用此系统快捷键", "Apply platform shortcuts"),
                        keys.len(),
                        std::env::consts::OS
                    ),
                );
                ui.label(t(
                    "勾选后替换本机快捷键，空列表会恢复默认。",
                    "Replaces local bindings. An empty set restores defaults.",
                ));
            }
            let revision = *revision;
            ui.horizontal_wrapped(|ui| {
                if ui.button(t("应用设置", "Apply")).clicked() {
                    apply = true;
                }
                if ui.button(t("取消", "Cancel")).clicked() {
                    self.preview = None;
                }
                if let Some(v) = revision
                    && ui
                        .button(t("保留本机设置", "Keep local settings"))
                        .clicked()
                {
                    self.revision = v;
                    self.loaded = true;
                    self.remote_keys = remote;
                    self.preview = None;
                }
            });
        }
        if !self.status.is_empty() {
            ui.label(self.message(s));
        }
        if apply && let Some((prefs, revision)) = self.preview.take() {
            if self.include_keys && s.import_shortcuts(&prefs.shortcuts).is_err() {
                self.status = "keys";
                self.preview = Some((prefs, revision));
                return;
            }
            if let Some(v) = revision {
                self.revision = v;
                self.remote_keys = prefs.shortcuts.clone();
                self.loaded = true;
            }
            s.apply_preferences(prefs);
            self.status = "applied";
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_and_synced_preferences_never_replace_hosts_or_safety_controls() {
        let mut s = Settings::default();
        s.hosts[0].address = "local-only.example".into();
        let mut p = s.portable();
        assert!(!p.json().contains("local-only"));
        p.language = "zh".into();
        p.chat_size = 20;
        s.apply_preferences(p.clone());
        assert_eq!(s.import_shortcuts(&p.shortcuts), Ok(()));
        assert_eq!(s.portable(), p);
        assert_eq!(s.hosts[0].address, "local-only.example");
        assert!(s.confirm);
    }

    #[test]
    fn shortcuts_are_scoped_and_conflicts_are_atomic() {
        use stoat_link::preferences::Binding;
        let mut s = Settings::default();
        let mut sets = s.shortcut_set();
        let platform = std::env::consts::OS;
        let other = if platform == "macos" {
            "windows"
        } else {
            "macos"
        };
        let chord = Some(Binding {
            key: "F8".into(),
            modifiers: 0,
        });
        sets.insert(other.into(), [("close".into(), chord.clone())].into());
        s.import_shortcuts(&sets).unwrap();
        assert!(s.bindings.is_empty());
        sets.get_mut(platform)
            .unwrap()
            .insert("new".into(), chord.clone());
        s.import_shortcuts(&sets).unwrap();
        let original = s.bindings.clone();
        sets.get_mut(platform)
            .unwrap()
            .insert("close".into(), chord);
        assert!(s.import_shortcuts(&sets).is_err());
        assert_eq!(s.bindings, original);
    }
}
