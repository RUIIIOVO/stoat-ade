//! The signed-in account, its device-private sync checkpoint and portable
//! settings have separate lifetimes. File import never requires an account.
mod account;
mod files;
mod history;
mod review;
mod session;
#[cfg(test)]
mod tests;
mod vault;

use super::{Appearance, Cursor, Language, Section, Settings, controls::*};
use crate::{
    spacing as sp,
    visual::{icon, palette},
};
use egui::{Context, Rect, RichText, Ui, vec2};
use session::{Persistence, Session, State, Task};
use stoat_link::{
    preferences::Preferences,
    sync::{Device, Engine, HistoryAction, HistoryView, Record, Side, Status, View},
};

fn desktop() -> Device {
    Device::desktop(|keys| Settings::default().import_shortcuts(keys).is_ok())
}

// A malformed or newer checkpoint should not prevent loading the user's
// unrelated workspaces and drafts. Falling back to no baseline requires review.
pub(super) fn read_record<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Record>, D::Error> {
    let value = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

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
    fn accept(&mut self, p: &Preferences) -> bool {
        // Validate the entire shortcut set before mutating any other field.
        if !p.valid() || self.import_shortcuts(&p.shortcuts).is_err() {
            return false;
        }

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
        true
    }
}

pub(super) struct SyncUi {
    session: Session,
    pub(super) engine: Engine,
    files: files::Local,
    history: history::Panel,
    storage_error: bool,
    workspace_ready: Option<bool>,
}

impl Default for SyncUi {
    fn default() -> Self {
        Self {
            session: Session::default(),
            engine: Engine::new(desktop(), None),
            files: files::Local::default(),
            history: history::Panel::default(),
            storage_error: false,
            workspace_ready: None,
        }
    }
}

impl SyncUi {
    pub(super) fn init(&mut self, path: &std::path::Path, local: &Settings) {
        self.engine = Engine::new(desktop(), local.sync_record.clone());
        self.session.init(path);
    }
    pub(super) fn writing_account(&self) -> bool {
        matches!(
            self.session.task(),
            Some(Task::Save | Task::Logout | Task::Erase)
        )
    }
    // Escape dismisses the innermost review before leaving this settings page.
    pub(super) fn dismiss(&mut self) -> bool {
        if self.files.previewing() {
            self.files = files::Local::default();
        } else if self.engine.view().history.is_some() {
            self.history.dismiss(&mut self.engine);
        } else if self.needs_review() {
            self.engine.cancel();
        } else {
            return false;
        }
        true
    }

    pub(super) fn needs_review(&self) -> bool {
        self.engine.review().is_some()
    }

    fn checkpoint(&mut self, local: &mut Settings) {
        match (&self.session.state, self.session.task()) {
            (State::Ready(_, mode), _) => {
                // Temporary logins keep no lasting baseline. Their in-flight
                // write still needs a non-secret intent beside the preferences.
                let retain =
                    *mode == Persistence::Remembered || self.engine.status() == Status::Uploading;
                let record = self.engine.record().filter(|_| retain);
                if local.sync_record.as_ref() != record {
                    local.sync_record = record.cloned();
                }
            }
            // Credentials could not yet be read or confirmed. Keep a saved
            // checkpoint dormant; do not erase it on a transient outage.
            (_, Some(Task::Restore)) | (State::Locked | State::Unverified(..), None) => {}
            _ => {
                if self.engine.record().is_some() {
                    self.engine.clear();
                }
                local.sync_record = None;
                self.history = history::Panel::default();
            }
        }
    }

    pub(super) fn poll(
        &mut self,
        ctx: &Context,
        s: &mut Settings,
        section: Option<Section>,
        foreground: bool,
        writable: bool,
    ) {
        self.storage_error = !writable;
        self.session.poll(ctx);
        if section != Some(Section::Account) {
            self.files = files::Local::default();
            self.history.close(&mut self.engine);
        }
        if let Some(user) = self.session.account() {
            let ready = foreground
                && !self.storage_error
                && !self.files.previewing()
                && self.session.link.is_none()
                && self.session.task().is_none();
            // Only the settings editor changes portable fields. Don't
            // rebuild the shortcut map for every terminal or animation frame.
            // Poll on leaving the editor, activation changes and timers.
            let workspace = section.is_none().then_some(ready);
            if workspace.is_none()
                || self.workspace_ready != workspace
                || self.engine.status() == Status::SignedOut
                || self.engine.next_wake().is_some()
                || self.engine.pending_checkpoint().is_some()
            {
                let local = s.portable();
                if self.engine.poll(Some(user), &local, ready, |p| s.accept(p)) {
                    ctx.request_repaint();
                }
            }
            self.workspace_ready = workspace;
            if let Some(delay) = self.engine.next_wake() {
                ctx.request_repaint_after(delay);
            }
        }
        self.checkpoint(s);
    }

    pub(super) fn show(&mut self, ui: &mut Ui, s: &mut Settings) {
        self.session.show(
            ui,
            s,
            self.engine.status() == Status::Uploading
                || matches!(self.engine.view().history, Some(HistoryView::Updating)),
        );
        self.checkpoint(s);
        let signed_in = self.session.account().is_some();
        group(ui, s.t("云同步", "Cloud sync"), |ui| {
            if !signed_in {
                let r = row_rect(ui, sp::SETTINGS_ROW + sp::CONTROL_GAP);
                icon(
                    ui.painter(),
                    left_box(r, sp::HIT).center(),
                    "rotate-ccw",
                    18.,
                    palette(ui.ctx()).muted,
                );
                title_detail(
                    ui,
                    Rect::from_min_max(r.min + vec2(sp::FORM_HEIGHT, 0.), r.max),
                    s.t("登录后可同步设置", "Sign in to sync settings"),
                    s.t(
                        "工作区、手机配对和本地备份无需登录。",
                        "Workspaces, phone pairing and local backups need no account.",
                    ),
                );
                return;
            }
            if self.storage_error {
                note(
                    ui,
                    s.t(
                        "本机存档未保存，已暂停同步。",
                        "Sync paused until local changes can be saved.",
                    ),
                    true,
                );
                return;
            }
            ui.add_enabled_ui(
                self.session.task().is_none()
                    && self.session.link.is_none()
                    && !self.files.previewing(),
                |ui| {
                    if let Some(action) = cloud_panel(ui, s, &self.engine.view(), &mut self.history)
                    {
                        action.perform(&mut self.engine);
                        ui.ctx().request_repaint();
                    }
                },
            );
        });
        let view = self.engine.view();
        let idle = !self.storage_error
            && !matches!(
                view.status,
                Status::Checking | Status::Uploading | Status::Review
            )
            && view.history.is_none()
            && !matches!(self.session.state, State::Browser(_))
            && self.session.link.is_none();
        self.files.show(ui, s, idle, view.automatic);
        self.checkpoint(s);
    }
}

enum Action {
    Sync,
    Cancel,
    Automatic(bool),
    Shortcuts(bool),
    Choose(u64, Option<String>, Side),
    Confirm(u64),
    History(HistoryAction),
}
impl Action {
    fn perform(self, engine: &mut Engine) {
        match self {
            Self::Sync => {
                engine.request();
            }
            Self::Cancel => engine.cancel(),
            Self::Automatic(value) => {
                engine.set_automatic(value);
            }
            Self::Shortcuts(value) => {
                engine.set_shortcuts(value);
            }
            Self::Choose(id, field, side) => {
                engine.choose(id, field.as_deref(), side);
            }
            Self::Confirm(id) => {
                engine.confirm(id);
            }
            Self::History(command) => {
                engine.history(command);
            }
        }
    }
}

fn timestamp(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}

fn note(ui: &mut Ui, text: &str, warning: bool) {
    let p = palette(ui.ctx());
    ui.add_space(sp::CONTROL_GAP);
    ui.add(
        egui::Label::new(RichText::new(text).size(13.).color(if warning {
            p.negative
        } else {
            p.muted
        }))
        .wrap(),
    );
    ui.add_space(sp::ITEM_GAP);
}

fn status_title(status: Status, s: &Settings) -> &'static str {
    let t = |zh: &'static str, en: &'static str| s.t(zh, en);
    match status {
        Status::SignedOut => t("未登录", "Signed out"),
        Status::Idle => t("准备同步", "Ready to sync"),
        Status::Checking => t("正在比较设置…", "Checking changes…"),
        Status::Uploading => t("正在上传设置…", "Uploading settings…"),
        Status::Review => t("请核对变更", "Review changes"),
        Status::Synced => t("已同步", "Synced"),
        Status::Changed => t("本机有未同步的变更", "Local changes pending"),
        Status::Offline => t("暂时无法连接云端", "Cloud unavailable"),
        Status::Limited => t(
            "请求过于频繁，请稍后重试",
            "Too many requests. Try again later.",
        ),
        Status::Invalid => t("配置无效或版本不兼容", "Invalid or incompatible settings"),
        Status::Expired => t("登录已过期，请重新登录", "Sign in again"),
        Status::ApplyFailed => t("无法应用变更", "Could not apply changes"),
        Status::Recheck => t("请重新核对同步结果", "Check sync status again"),
        Status::Outdated => t("版本已变化，请重新获取", "Version changed. Check again."),
    }
}

fn summary(ui: &mut Ui, s: &Settings, view: &View<'_>) -> Option<Action> {
    let p = palette(ui.ctx());
    let r = row_rect(ui, sp::SETTINGS_ROW + sp::ITEM_GAP);
    let left = left_box(r, sp::ROW);
    let action = right_box(r, 132.);
    let slot = Rect::from_min_max(
        r.min + vec2(sp::ROW + sp::ITEM_GAP, 0.),
        r.max - vec2(action.width() + sp::CONTROL_GAP, 0.),
    );
    let caption = view.synced_at.map_or_else(
        || s.t("还没有同步记录", "Not synced yet").to_owned(),
        |time| {
            format!(
                "{} {} · v{}",
                s.t("上次同步", "Last sync"),
                timestamp(time),
                view.revision.unwrap_or_default()
            )
        },
    );
    let title = if let Some(review) = view.review {
        review::title(s, review)
    } else if view.pending_local && view.status == Status::Idle {
        status_title(Status::Changed, s).into()
    } else {
        status_title(view.status, s).into()
    };
    title_detail(ui, slot, &title, &caption);
    let (glyph, color) = match view.status {
        Status::Synced => ("circle-check", p.positive),
        Status::Offline => ("cloud-off", p.muted),
        Status::Invalid
        | Status::Expired
        | Status::ApplyFailed
        | Status::Outdated
        | Status::Limited => ("circle-alert", p.negative),
        Status::Review | Status::Changed | Status::Recheck => ("rotate-ccw", p.accent),
        _ => ("rotate-ccw", p.muted),
    };
    ui.painter()
        .rect_filled(left, 9, color.gamma_multiply(0.10));
    if matches!(view.status, Status::Checking | Status::Uploading) {
        ui.place(left, egui::Spinner::new().size(18.).color(p.accent));
    } else {
        icon(ui.painter(), left.center(), glyph, 20., color);
    }
    if view.review.is_some() {
        return None;
    }
    let (label, command, primary) = match view.status {
        Status::Checking => (s.t("取消", "Cancel"), Action::Cancel, false),
        Status::Uploading => (s.t("停止等待", "Stop waiting"), Action::Cancel, false),
        Status::Offline
        | Status::Invalid
        | Status::Limited
        | Status::Recheck
        | Status::ApplyFailed
        | Status::Outdated => (s.t("重新检查", "Retry"), Action::Sync, true),
        _ => (s.t("立即同步", "Sync now"), Action::Sync, true),
    };
    button(ui, action, ("sync-now", primary), label, primary)
        .clicked()
        .then_some(command)
}

fn switch(ui: &mut Ui, key: &str, title: &str, detail: &str, value: bool) -> Option<bool> {
    let r = row_rect(ui, sp::SETTINGS_ROW);
    rule(ui, r, 0.);
    title_detail(
        ui,
        Rect::from_min_max(r.min, r.max - vec2(56., 0.)),
        title,
        detail,
    );
    let mut changed = value;
    toggle(ui, r, key, title, &mut changed);
    (changed != value).then_some(changed)
}

fn cloud_panel(
    ui: &mut Ui,
    s: &Settings,
    view: &View<'_>,
    history: &mut history::Panel,
) -> Option<Action> {
    if let Some(catalog) = &view.history {
        return history.show(ui, s, catalog).map(Action::History);
    }
    let mut event = summary(ui, s, view);
    if view.pending_local
        && matches!(
            view.status,
            Status::Offline
                | Status::Limited
                | Status::Outdated
                | Status::Recheck
                | Status::ApplyFailed
                | Status::Invalid
        )
    {
        note(
            ui,
            s.t("本机有未同步的变更。", "Local changes are still pending."),
            false,
        );
    }
    if let Some(review) = view.review
        && let Some(choice) = review::show(ui, s, review)
    {
        event = Some(choice);
    }
    ui.add_enabled_ui(
        !matches!(view.status, Status::Uploading | Status::Checking),
        |ui| {
            if let Some(value) = switch(
                ui,
                "auto-sync",
                s.t("自动同步", "Automatic sync"),
                s.t(
                    "回到前台或停止编辑几秒后同步。",
                    "Sync when active or a few seconds after edits.",
                ),
                view.automatic,
            ) {
                event = Some(Action::Automatic(value));
            }
            if let Some(value) = switch(
                ui,
                "sync-shortcuts",
                s.t("同步快捷键", "Sync keyboard shortcuts"),
                if view.shortcuts {
                    s.t(
                        "只与相同操作系统的设备共享。",
                        "Share only with the same operating system.",
                    )
                } else {
                    s.t(
                        "仅此设备。不上传或替换本机快捷键。",
                        "Only on this device. No uploads or replacements.",
                    )
                },
                view.shortcuts,
            ) {
                event = Some(Action::Shortcuts(value));
            }
            if view.review.is_some() {
                return;
            }
            let r = row(ui, s.t("历史版本", "Version history"), false);
            if button(
                ui,
                right_box(r, 132.),
                "sync-history",
                s.t("查看历史", "View history"),
                false,
            )
            .clicked()
            {
                event = Some(Action::History(HistoryAction::List));
            }
        },
    );
    let scope = s.t(
        "同步语言、外观、终端显示和默认视图。主机、草稿和设备授权留在本机。",
        "Sync language, appearance, terminal display and default view. Hosts, drafts and device access stay local.",
    );
    note(ui, scope, false);
    event
}
