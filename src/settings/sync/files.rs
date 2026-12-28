//! File previews are not account reviews. A stale cloud reply cannot act
//! on a selected file or overwrite a choice while the picker is open.
use super::*;
use std::{
    io::{Read, Write},
    path::Path,
};

#[derive(Default)]
pub(super) struct Local {
    preview: Option<Preferences>,
    include_keys: bool,
    notice: Option<Notice>,
}
#[derive(Clone, Copy)]
enum Notice {
    Exported,
    Applied,
    Create,
    File,
    Invalid,
}
impl Notice {
    fn message(self, s: &Settings) -> &'static str {
        match self {
            Self::Exported => s.t("本机设置已导出。", "Local settings exported."),
            Self::Applied => s.t("已应用文件中的设置。", "Imported settings applied."),
            Self::Create => s.t("无法创建文件，请选择新文件名。", "Choose a new filename."),
            Self::File => s.t(
                "无法读写文件，请检查路径和权限。",
                "Check the file location and permissions.",
            ),
            Self::Invalid => s.t(
                "请使用有效的 Stoat 设置文件（JSON v1，最大 16 KiB）。",
                "Choose a valid Stoat settings file (JSON v1, up to 16 KiB).",
            ),
        }
    }
}
fn export(path: &Path, s: &Settings) -> Result<(), Notice> {
    let prefs = s.portable();
    let json = prefs.json();
    if Preferences::parse(json.as_bytes()).is_none() {
        return Err(Notice::Invalid);
    }
    let mut file = std::fs::File::create_new(path).map_err(|_| Notice::Create)?;
    if file
        .write_all(json.as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(Notice::File);
    }
    Ok(())
}
fn import(path: &Path) -> Result<Preferences, Notice> {
    if !path.is_file() {
        return Err(Notice::File);
    }
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|f| {
            f.take(Preferences::LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| Notice::File)?;
    Preferences::parse(&bytes).ok_or(Notice::Invalid)
}

impl Local {
    pub fn previewing(&self) -> bool {
        self.preview.is_some()
    }
    pub fn show(&mut self, ui: &mut Ui, s: &mut Settings, idle: bool, automatic: bool) {
        group(ui, s.t("本地备份", "Local backup"), |ui| {
            if self.previewing() {
                self.review(ui, s, idle, automatic);
                return;
            }
            let r = row_rect(ui, sp::SETTINGS_ROW);
            let slot = Rect::from_min_max(r.min, r.max - vec2(236., 0.));
            title_detail(
                ui,
                slot,
                "stoat-settings.json",
                s.t("偏好与本系统快捷键", "Preferences and shortcuts"),
            );
            let read = right_box(r, 108.);
            let write = read.translate(vec2(-read.width() - sp::CONTROL_GAP, 0.));
            if button(ui, write, "export-settings", s.t("导出", "Export"), false).clicked() {
                self.notice = rfd::FileDialog::new()
                    .set_file_name("stoat-settings.json")
                    .save_file()
                    .map(|path| export(&path, s).err().unwrap_or(Notice::Exported));
            }
            ui.add_enabled_ui(idle, |ui| {
                if button(ui, read, "import-settings", s.t("导入", "Import"), false).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON", &["json"])
                        .pick_file()
                {
                    self.notice = match import(&path) {
                        Ok(p) => {
                            self.include_keys = true;
                            self.preview = Some(p);
                            None
                        }
                        Err(e) => Some(e),
                    };
                }
            });
            if let Some(result) = self.notice {
                note(
                    ui,
                    result.message(s),
                    !matches!(result, Notice::Applied | Notice::Exported),
                );
            }
        });
    }

    fn review(&mut self, ui: &mut Ui, s: &mut Settings, idle: bool, automatic: bool) {
        let Some(file) = &self.preview else { return };
        let keys = file.shortcuts.contains_key(std::env::consts::OS);
        if keys {
            let label = s.t("导入本系统快捷键", "Import shortcuts for this OS");
            let r = row(ui, label, true);
            toggle(ui, r, "file-keys", label, &mut self.include_keys);
        } else if !file.shortcuts.is_empty() {
            let message = s.t(
                "文件中的快捷键属于其他系统，本机会保留原快捷键。",
                "The file has shortcuts for other systems. Your shortcuts stay unchanged.",
            );
            note(ui, message, false);
        }
        let Some(preview) = desktop().import(&s.portable(), file, self.include_keys) else {
            self.preview = None;
            self.notice = Some(Notice::Invalid);
            return;
        };
        review::differences(
            ui,
            s,
            &preview.changes,
            s.t("本机", "Local"),
            s.t("文件", "File"),
        );
        if preview.shortcuts_conflict {
            note(
                ui,
                s.t(
                    "文件中的快捷键存在冲突。取消勾选快捷键后，可只导入其他设置。",
                    "Shortcuts conflict. Deselect shortcut import to apply other preferences.",
                ),
                true,
            );
        } else if automatic && !preview.changes.is_empty() {
            note(
                ui,
                s.t(
                    "自动同步已开启，应用后会同步本次更改。",
                    "Automatic sync is on. Imported changes will sync.",
                ),
                false,
            );
        }
        let r = row_rect(ui, sp::SETTINGS_ROW);
        if button(
            ui,
            left_box(r, 96.),
            "cancel-file",
            s.t("取消", "Cancel"),
            false,
        )
        .clicked()
        {
            self.preview = None;
            return;
        }
        ui.add_enabled_ui(
            idle && !preview.changes.is_empty() && preview.candidate().is_some(),
            |ui| {
                if button(
                    ui,
                    right_box(r, 144.),
                    "accept-file",
                    s.t("确认导入", "Import settings"),
                    true,
                )
                .clicked()
                    && let Some(prefs) = preview.candidate()
                {
                    self.notice = Some(if s.accept(prefs) {
                        Notice::Applied
                    } else {
                        Notice::Invalid
                    });
                    self.preview = None;
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, frame, local};
    use super::*;

    #[test]
    fn files_are_exclusive_and_credentials_are_never_imported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let mut settings = local();
        assert!(export(&path, &settings).is_ok());
        let first = std::fs::read(&path).unwrap();
        settings.chat_size = 23.;
        assert!(matches!(export(&path, &settings), Err(Notice::Create)));
        assert_eq!(std::fs::read(&path).unwrap(), first);
        assert_eq!(import(&path).ok(), Some(local().portable()));
        let mut invalid = serde_json::to_value(settings.portable()).unwrap();
        invalid["token"] = "not a preference".into();
        std::fs::write(&path, invalid.to_string()).unwrap();
        assert!(matches!(import(&path), Err(Notice::Invalid)));
        std::fs::write(&path, vec![b' '; Preferences::LIMIT + 1]).unwrap();
        assert!(matches!(import(&path), Err(Notice::Invalid)));
    }

    #[test]
    fn file_preview_is_local_and_invalid_shortcuts_can_be_excluded() {
        use stoat_link::preferences::Binding;
        let mut settings = local();
        let mut incoming = settings.portable();
        incoming.chat_size = 19;
        for action in ["close", "zoom"] {
            incoming
                .shortcuts
                .get_mut(std::env::consts::OS)
                .unwrap()
                .insert(
                    action.into(),
                    Some(Binding {
                        key: "F9".into(),
                        modifiers: 0,
                    }),
                );
        }
        let ctx = Context::default();
        let mut panel = Local {
            preview: Some(incoming),
            include_keys: true,
            notice: None,
        };
        let mut click = |label: &str| {
            let mut draw = |ui: &mut Ui| panel.show(ui, &mut settings, true, false);
            let out = frame(&ctx, 480., None, &mut draw);
            let _ = at(&out, "19 pt");
            frame(&ctx, 480., Some(at(&out, label)), draw);
            (panel.previewing(), settings.chat_size)
        };
        assert_eq!(click("Import settings"), (true, 16.));
        assert_eq!(click("Import shortcuts for this OS"), (true, 16.));
        assert_eq!(click("Import settings"), (false, 19.));
        assert!(settings.bindings.is_empty());
    }
}
