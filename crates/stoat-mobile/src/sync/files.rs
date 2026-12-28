//! Local JSON operations never open a cloud session or replace a device's
//! account, pairing or platform-specific shortcuts.
use super::{Device, Mobile, Shared, presentation};

impl Mobile {
    pub(super) fn showing_local_file(&self) -> bool {
        matches!(
            self.data.sync_status.as_str(),
            "selecting" | "import" | "export" | "save_failed"
        )
    }

    pub(super) fn local_file_command(&mut self, action: &str, value: &str) -> bool {
        let local = self.showing_local_file();
        match action {
            "cancel_selection" => {
                if self.data.sync_status != "selecting" {
                    return true;
                }
                self.data.sync_status.clear();
            }
            "select_file" | "import" | "export" => {
                // Suspend sync before the system picker backgrounds us. Its
                // returning foreground event can precede the file contents.
                if self.sync.blocks_file() || !self.data.sync_preview.is_empty() {
                    self.error(
                        "请先完成当前设置操作，再选择文件。",
                        "Finish reviewing the current settings and choose the file again.",
                    );
                    return true;
                }
                if action == "select_file" {
                    self.data.sync_status = "selecting".into();
                } else if action == "export" {
                    self.data.sync_status = "export".into();
                    self.data.sync_preview = self.local.prefs.shared().json();
                } else if let Some((prefs, summary)) =
                    Shared::parse(value.as_bytes()).and_then(|file| {
                        let import =
                            Device::mobile().import(&self.local.prefs.shared(), &file, false)?;
                        Some((
                            import.candidate()?.clone(),
                            presentation::file_summary(&import.changes, self.chinese_ui()),
                        ))
                    })
                {
                    self.data.sync_preview = summary;
                    self.sync.file = Some(prefs);
                    self.data.sync_status = "import".into();
                } else {
                    self.data.sync_status = "invalid".into();
                }
            }
            "apply_file" | "cancel_file" if !local || value != self.data.sync_preview => {
                return true;
            }
            "apply_file" => {
                let Some(prefs) = &self.sync.file else {
                    return true;
                };
                let Some(review) =
                    Device::mobile().import(&self.local.prefs.shared(), prefs, false)
                else {
                    return true;
                };
                let summary = presentation::file_summary(&review.changes, self.chinese_ui());
                if summary != self.data.sync_preview {
                    self.data.sync_preview = summary;
                    self.error(
                        "本机偏好已更改，请重新核对。",
                        "Local settings changed. Review them again.",
                    );
                    return true;
                }
                let old = self.local.prefs.clone();
                self.local.prefs.apply_shared(prefs.clone());
                // Persist on the serial native worker before reporting success.
                if !self.store.checkpoint(&self.local) {
                    self.local.prefs = old;
                    self.data.sync_status = "save_failed".into();
                } else {
                    self.sync.file = None;
                    self.data.sync_preview.clear();
                    self.data.sync_status = "applied".into();
                }
            }
            "cancel_file" => {
                self.sync.file = None;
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
        assert!(app.local.sync.is_none());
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
    fn changing_settings_while_a_file_is_open_requires_fresh_consent() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Mobile::new(dir.path().into(), "Mock");
        let file = desktop_file().to_string();
        let first = command(&mut app, "import", &file)["sync_preview"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(first.contains("→"));
        app.local.prefs.chat_size = 23;
        let stale = command(&mut app, "apply_file", &first);
        assert_eq!(app.local.prefs.chat_size, 23);
        assert_ne!(stale["sync_preview"], first);
        assert_eq!(stale["sync_status"], "import");
        let latest = stale["sync_preview"].as_str().unwrap();
        assert!(latest.contains("23"));
        command(&mut app, "apply_file", latest);
        assert_eq!(app.local.prefs.chat_size, 18);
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
    fn returning_from_the_file_picker_keeps_cloud_paused_until_a_decision() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Mobile::new(dir.path().into(), "Mock");
        command(&mut app, "select_file", "");
        assert!(app.showing_local_file());
        app.sync_foreground(false);
        app.sync_foreground(true);
        assert!(app.showing_local_file());
        command(&mut app, "cancel_selection", "");
        assert!(!app.showing_local_file());
        command(&mut app, "select_file", "");
        command(&mut app, "import", &desktop_file().to_string());
        command(&mut app, "cancel_selection", "");
        assert_eq!(app.data.sync_status, "import");
        assert!(app.sync.file.is_some());
    }

    #[test]
    fn a_late_cloud_action_cannot_apply_or_replace_a_local_preview() {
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
        command(&mut app, "cancel_file", "stale");
        app.sync_foreground(false);
        app.sync_foreground(true);
        app.sync_poll();
        assert_eq!(app.data.sync_status, "import");
        assert_eq!(app.data.sync_preview, review);
        assert_eq!(app.local.prefs, original);
    }
}
