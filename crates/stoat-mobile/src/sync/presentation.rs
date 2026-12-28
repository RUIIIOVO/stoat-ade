//! Project the shared engine into a mobile-safe view. No Record, Account,
//! shortcut dictionary, secret or raw document crosses this boundary.
use super::Sync;
use serde::Serialize;
use stoat_link::sync::{Change, Reason, Review, Side, Status, Value};

#[derive(Serialize)]
pub struct CloudView {
    epoch: u64,
    status: Status,
    automatic: bool,
    pending_local: bool,
    revision: Option<u64>,
    synced_at: Option<u64>,
    wake_ms: Option<u64>,
    review: Option<Decision>,
    history: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct Decision {
    id: u64,
    reason: Reason,
    revision: u64,
    history_revision: Option<u64>,
    changes: Vec<Row>,
    cloud_changes: Vec<Row>,
    can_confirm: bool,
}

#[derive(Serialize)]
struct Row {
    field: &'static str,
    title: &'static str,
    local: String,
    cloud: String,
    choice: Option<Side>,
    conflict: bool,
}

impl Sync {
    pub(crate) fn view(&self, chinese: bool) -> CloudView {
        let view = self.engine.view();
        CloudView {
            epoch: self.epoch,
            status: if self.save_failed && matches!(view.status, Status::Synced | Status::Idle) {
                Status::ApplyFailed
            } else {
                view.status
            },
            automatic: view.automatic,
            revision: view.revision,
            synced_at: view.synced_at,
            pending_local: view.pending_local,
            wake_ms: self
                .engine
                .next_wake()
                .map(|delay| delay.as_millis().max(1) as u64),
            review: view.review.map(|r| decision(r, chinese)),
            history: view.history.map(|catalog| {
                serde_json::to_value(catalog).expect("history metadata contains JSON primitives")
            }),
        }
    }
}

fn decision(review: &Review, chinese: bool) -> Decision {
    let rows = |changes: &[Change]| {
        changes
            .iter()
            .filter_map(|c| row(c, chinese))
            .collect::<Vec<_>>()
    };
    let changes = rows(&review.changes);
    let cloud_changes = rows(&review.cloud_changes);
    Decision {
        id: review.id,
        reason: review.reason,
        revision: review.revision,
        history_revision: review.history_revision,
        can_confirm: review.ready()
            && changes.len() == review.changes.len()
            && cloud_changes.len() == review.cloud_changes.len(),
        changes,
        cloud_changes,
    }
}

pub(super) fn file_summary(changes: &[Change], chinese: bool) -> String {
    if changes.is_empty() {
        return if chinese {
            "与本机设置相同。"
        } else {
            "Matches local settings."
        }
        .into();
    }
    changes
        .iter()
        .filter_map(|change| row(change, chinese))
        .map(|r| format!("{}  ·  {} → {}", r.title, r.local, r.cloud))
        .collect::<Vec<_>>()
        .join("\n")
}

fn row(item: &Change, chinese: bool) -> Option<Row> {
    let t = |zh, en| if chinese { zh } else { en };
    let (field, title) = match item.field.as_str() {
        "language" => ("language", t("语言", "Language")),
        "theme" => ("theme", t("主题", "Theme")),
        "chat_size" => ("chat_size", t("对话字号", "Chat size")),
        "terminal_size" => ("terminal_size", t("终端字号", "Terminal size")),
        "line_height" => ("line_height", t("行高", "Line height")),
        "cursor" => ("cursor", t("光标", "Cursor")),
        "ligatures" => ("ligatures", t("连字", "Ligatures")),
        "start_terminal" => ("start_terminal", t("默认视图", "Default view")),
        _ => return None,
    };
    let value = |v: &Value| {
        Some(match v {
            Value::Missing => t("未设置", "Not set").to_owned(),
            Value::Text(s) => match s.as_str() {
                "auto" => t("跟随系统", "System"),
                "zh" => "简体中文",
                "en" => "English",
                "light" => t("浅色", "Light"),
                "dark" => t("深色", "Dark"),
                "block" => t("方块", "Block"),
                "bar" => t("竖线", "Bar"),
                "underline" => t("下划线", "Underline"),
                _ => return None,
            }
            .to_owned(),
            Value::Toggle(enabled) => match (field, enabled) {
                ("start_terminal", true) => t("终端", "Terminal"),
                ("start_terminal", false) => t("图形对话", "Chat"),
                (_, true) => t("开启", "On"),
                (_, false) => t("关闭", "Off"),
            }
            .to_owned(),
            Value::Size(n) => n.to_string(),
            Value::Height(n) => n.to_string(),
            _ => return None,
        })
    };
    Some(Row {
        field,
        title,
        local: value(&item.local)?,
        cloud: value(&item.cloud)?,
        choice: item.choice,
        conflict: item.conflict,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_and_conflicts_show_localized_values_without_keys() {
        let mut review = Review {
            id: 42,
            reason: Reason::Restore,
            revision: 6,
            history_revision: Some(5),
            changes: vec![Change {
                field: "theme".into(),
                local: Value::Text("light".into()),
                cloud: Value::Text("dark".into()),
                choice: Some(Side::Cloud),
                conflict: false,
            }],
            cloud_changes: vec![Change {
                field: "start_terminal".into(),
                local: Value::Toggle(false),
                cloud: Value::Toggle(true),
                choice: Some(Side::Cloud),
                conflict: false,
            }],
            shortcuts_conflict: false,
        };
        let zh = decision(&review, true);
        assert_eq!(zh.changes[0].local, "浅色");
        assert_eq!(zh.cloud_changes[0].cloud, "终端");
        assert!(zh.can_confirm);
        review.changes[0].conflict = true;
        review.changes[0].choice = None;
        let en = decision(&review, false);
        assert!(en.changes[0].conflict);
        assert_eq!(en.changes[0].cloud, "Dark");
        assert!(!en.can_confirm);
        review.changes[0].choice = Some(Side::Local);
        review.changes[0].field = "shortcut.secret".into();
        let safe = decision(&review, true);
        assert!(safe.changes.is_empty() && !safe.can_confirm);
        assert!(!serde_json::to_string(&safe).unwrap().contains("secret"));
    }
}
