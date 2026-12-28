//! Local JSON operations never open a cloud session or replace a device's
//! account, pairing or platform-specific shortcuts.
use super::{Mobile, Shared};

impl Mobile {
    pub(super) fn showing_local_file(&self) -> bool {
        matches!(
            self.data.sync_status.as_str(),
            "import" | "export" | "save_failed"
        )
    }

    pub(super) fn local_file_command(&mut self, action: &str, value: &str) -> bool {
        let local = self.showing_local_file();
        match action {
            "import" | "export" => {
                // The file picker can return after a background sync completed.
                // Never replace a pending review with a different document.
                if self.sync.job.is_some() || !self.data.sync_preview.is_empty() {
                    self.error(
                        "请先完成当前设置操作，再选择文件。",
                        "Finish reviewing the current settings and choose the file again.",
                    );
                    return true;
                }
                if action == "export" {
                    self.data.sync_status = "export".into();
                    self.data.sync_preview = self.local.prefs.shared().json();
                } else if let Some(prefs) = Shared::parse(value.as_bytes()).and_then(|file| {
                    stoat_link::sync::Device::mobile()
                        .import(&self.local.prefs.shared(), &file, false)?
                        .candidate()
                        .cloned()
                }) {
                    self.data.sync_preview = summary(&prefs, self.chinese_ui());
                    self.sync.preview = Some((prefs, None));
                    self.data.sync_status = "import".into();
                } else {
                    self.data.sync_status = "invalid".into();
                }
            }
            "apply_file" | "cancel_file" if !local || value != self.data.sync_preview => {
                return true;
            }
            "apply_file" => {
                let Some((prefs, None)) = &self.sync.preview else {
                    return true;
                };
                let old = self.local.prefs.clone();
                self.local.prefs.apply_shared(prefs.clone());
                // Persist on the serial native worker before reporting success.
                if !self.store.checkpoint(&self.local) {
                    self.local.prefs = old;
                    self.data.sync_status = "save_failed".into();
                } else {
                    self.sync.preview = None;
                    self.data.sync_preview.clear();
                    self.data.sync_status = "applied".into();
                }
            }
            "cancel_file" => {
                self.sync.preview = None;
                self.data.sync_preview.clear();
                self.data.sync_status.clear();
            }
            // An old cloud button can still dispatch after opening the file
            // sheet. Only the exact file preview can be accepted or dismissed.
            "apply" | "cancel" | "download" | "upload" | "keep" if local => return true,
            _ => return false,
        }
        self.changed();
        true
    }
}

// Include every value that will change, in the current UI language, and no
// untrusted filenames, raw JSON, shortcut identifiers or unknown fields.
fn summary(p: &Shared, zh: bool) -> String {
    let t = |ch, en| if zh { ch } else { en };
    let automatic = t("跟随系统", "System");
    let language = match p.language.as_str() {
        "zh" => "简体中文",
        "en" => "English",
        _ => automatic,
    };
    let theme = match p.theme.as_str() {
        "dark" => t("深色", "Dark"),
        "light" => t("浅色", "Light"),
        _ => automatic,
    };
    let cursor = match p.cursor.as_str() {
        "bar" => t("竖线", "Bar"),
        "underline" => t("下划线", "Underline"),
        _ => t("方块", "Block"),
    };
    let ligatures = if p.ligatures {
        t("开启", "On")
    } else {
        t("关闭", "Off")
    };
    let view = if p.start_terminal {
        t("终端", "Terminal")
    } else {
        t("图形对话", "Chat")
    };
    [
        (t("语言", "Language"), language.to_owned()),
        (t("主题", "Theme"), theme.to_owned()),
        (t("对话字号", "Chat size"), p.chat_size.to_string()),
        (t("终端字号", "Terminal size"), p.terminal_size.to_string()),
        (t("行高", "Line height"), p.line_height.to_string()),
        (t("光标", "Cursor"), cursor.to_owned()),
        (t("连字", "Ligatures"), ligatures.to_owned()),
        (t("默认视图", "Default view"), view.to_owned()),
    ]
    .map(|(key, value)| format!("{key}  ·  {value}"))
    .join("\n")
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::fs;

    fn command(app: &mut Mobile, action: &str, value: &str) -> Value {
        let input = json!({"op":"sync_settings", "action":action, "value":value}).to_string();
        serde_json::from_str(&app.call(&input)).unwrap()
    }

    fn desktop_file() -> Value {
        json!({
            "version":1, "language":"en", "theme":"dark", "chat_size":18, "terminal_size":15,
            "line_height":1.25, "cursor":"underline", "ligatures":true, "start_terminal":true,
            "shortcuts":{"macos":{"close":{"key":"W","modifiers":8}}}
        })
    }

    #[test]
    fn a_local_import_is_reviewed_then_persisted_without_host_or_account_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Mobile::new(dir.path().into(), "Mock");
        app.local
            .prefs
            .default_agents
            .insert("not-exported-host".into(), "pi".into());
        app.local.prefs.confirm = false;
        app.local.panes.entry("local".into()).or_default().draft = "not-exported-draft".into();
        app.sync
            .remote_keys
            .insert("windows".into(), Default::default());
        app.data.sync_version = 9;
        let original = app.local.prefs.clone();
        let file = desktop_file().to_string();
        let response = command(&mut app, "import", &file);
        let review = response["sync_preview"].as_str().unwrap();
        assert!(review.contains("English") && review.contains("18") && review.contains("1.25"));
        assert!(!review.contains("macos"));
        assert_eq!(app.local.prefs, original);
        command(&mut app, "cancel_file", review);
        assert_eq!(app.local.prefs, original);
        command(&mut app, "apply_file", review);
        assert_eq!(app.local.prefs, original);

        command(&mut app, "import", &file);
        command(&mut app, "apply_file", "stale");
        assert_eq!(app.local.prefs, original);
        let result = command(&mut app, "apply_file", review);
        assert_eq!(result["sync_status"], "applied");
        assert_eq!(app.data.sync_version, 9);
        assert!(app.sync.remote_keys.contains_key("windows"));
        let new = app.local.prefs.clone();
        assert!(!new.confirm);
        assert_eq!(new.default_agents, original.default_agents);
        let saved = command(&mut app, "export", "");
        let raw = saved["sync_preview"].as_str().unwrap();
        assert!(
            !raw.contains("not-exported") && !raw.contains("shortcuts") && !raw.contains("confirm")
        );
        let mut expected = desktop_file();
        expected.as_object_mut().unwrap().remove("shortcuts");
        assert_eq!(serde_json::from_str::<Value>(raw).unwrap(), expected);
        drop(app);
        let reopened = Mobile::new(dir.path().into(), "Mock");
        assert_eq!(reopened.local.prefs, new);
        assert_eq!(reopened.local.panes["local"].draft, "not-exported-draft");
    }

    #[test]
    fn a_late_file_selection_cannot_replace_or_apply_a_cloud_review() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Mobile::new(dir.path().into(), "Mock");
        let original = app.local.prefs.clone();
        app.sync.preview = Some((original.shared(), Some(8)));
        app.data.sync_status = "preview".into();
        app.data.sync_preview = original.shared().json();
        let incoming = desktop_file().to_string();
        let result = command(&mut app, "import", &incoming);
        assert_eq!(result["sync_preview"], original.shared().json());
        assert!(!result["error"].as_str().unwrap().is_empty());
        command(&mut app, "apply_file", &incoming);
        assert_eq!(app.local.prefs, original);
        assert_eq!(app.sync.preview.as_ref().unwrap().1, Some(8));
    }

    #[test]
    fn malformed_documents_and_storage_failures_do_not_change_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mobile-v1.json");
        fs::write(&path, b"corrupt").unwrap();
        let mut app = Mobile::new(dir.path().into(), "Mock");
        let original = app.local.prefs.clone();
        let mut private = desktop_file();
        private["token"] = "fixture".into();
        for invalid in [
            private.to_string(),
            "{".into(),
            " ".repeat(Shared::LIMIT + 1),
        ] {
            let result = command(&mut app, "import", &invalid);
            assert_eq!(result["sync_status"], "invalid");
            assert_eq!(result["sync_preview"], "");
        }
        let response = command(&mut app, "import", &desktop_file().to_string());
        let review = response["sync_preview"].as_str().unwrap();
        app.clear_cloud();
        assert_eq!(app.data.sync_preview, review);
        let result = command(&mut app, "apply_file", review);
        assert_eq!(result["sync_status"], "save_failed");
        assert_eq!(app.local.prefs, original);
        assert_eq!(fs::read(&path).unwrap(), b"corrupt");
    }
    #[test]
    fn a_late_cloud_action_or_reply_cannot_apply_or_replace_a_local_preview() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Mobile::new(dir.path().into(), "Mock");
        let original = app.local.prefs.clone();
        let review =
            command(&mut app, "import", &desktop_file().to_string())["sync_preview"].clone();
        for action in ["apply", "cancel", "keep", "upload", "download"] {
            command(&mut app, action, "");
            assert_eq!(app.data.sync_status, "import");
            assert_eq!(app.data.sync_preview, review);
            assert_eq!(app.local.prefs, original);
        }
        let (reply, receiver) = std::sync::mpsc::channel();
        app.sync.job = Some(receiver);
        reply
            .send(Ok(stoat_link::cloud::Reply {
                revision: 12,
                preferences: Some(original.shared()),
            }))
            .unwrap();
        app.sync_poll();
        assert_eq!(app.data.sync_status, "import");
        assert_eq!(app.data.sync_preview, review);
        assert_eq!(app.local.prefs, original);
    }
}
