use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    #[serde(default)]
    pub terminals: Vec<Terminal>,
    #[serde(default)]
    pub machines: Vec<Machine>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Machine {
    pub name: String,
    pub target: String,
    pub id: String,
    #[serde(default)]
    pub state: String,
    pub why: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Status {
    pub app: String,
    pub state: String,
    pub kind: Option<String>,
    pub msg: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Foreground {
    pub pid: i64,
    pub name: String,
    pub argv: Vec<String>,
    pub cwd: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Terminal {
    pub address: String,
    pub cwd: String,
    pub created_ms: u64,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub screen: Option<String>,
    pub state: String,
    pub status: Option<Status>,
    pub agent: Option<String>,
    #[serde(skip)]
    pub thread: Option<String>,
    #[serde(skip)]
    pub codex_resume: Option<crate::CodexResume>,
    pub foreground: Option<Foreground>,
    pub reason: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub records: BTreeMap<String, Status>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub argv: Vec<String>,
}

fn identify(arg: &str) -> Option<&'static str> {
    let lower = arg.to_ascii_lowercase();
    let base = lower.rsplit(['/', '\\']).next()?;
    let base = base
        .strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".cmd"))
        .or_else(|| base.strip_suffix(".js"))
        .unwrap_or(base);
    match base {
        "codex" | "codex-cli" => Some("codex"),
        "claude" | "claude-code" => Some("claude"),
        "pi" | "pi-coding-agent" => Some("pi"),
        "cli" if lower.contains("pi-coding-agent") => Some("pi"),
        "cli" if lower.contains("claude-code") => Some("claude"),
        _ => None,
    }
}

fn identify_args(argv: &[String]) -> Option<&'static str> {
    let exe = argv.first()?;
    identify(exe).or_else(|| {
        if matches!(
            exe.rsplit(['/', '\\']).next(),
            Some("node" | "node.exe" | "bun" | "bun.exe")
        ) {
            return identify(argv.get(1)?);
        }
        None
    })
}

impl Terminal {
    /// Herdr marks the whole buffer inexact when it reattaches to a surviving
    /// holder. This describes missing scrollback. Only consider a screen-only
    /// read on a managed local CLI with a matching live status reporter.
    /// Callers must still validate the actual editor or the exact live dialog.
    pub(crate) fn usable_screen(&self, frame: &serde_json::Value) -> bool {
        if frame["how"] != "screen" {
            return false;
        }
        if frame["complete"] == true {
            return true;
        }
        frame["complete"] == false
            && self.screen.as_deref() == Some("inexact")
            && self.state == "live"
            && self.reason.is_none()
            && self.labels.get("stoat").is_some_and(|v| v == "1")
            && self.launch_id().is_some()
            && matches!(self.agent.as_deref(), Some("codex" | "claude" | "pi"))
            && self
                .status
                .as_ref()
                .is_some_and(|s| identify(&s.app) == self.agent.as_deref())
    }

    /// An agent process can be idle before it has published its first status.
    /// A foreground command in a regular terminal is still a running task.
    pub fn has_active_task(&self) -> bool {
        let active = |s: &Status| {
            matches!(
                s.state.as_str(),
                "working" | "running" | "blocked" | "waiting"
            )
        };
        if self.agent.is_none() && self.foreground.is_some() && !self.is_shell() {
            return true;
        }
        self.status.as_ref().map_or_else(
            || self.agent.is_some() && self.records.values().any(active),
            active,
        )
    }

    pub fn is_shell(&self) -> bool {
        self.foreground.as_ref().is_some_and(|fg| {
            let name = fg
                .name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            matches!(
                name.trim_start_matches('-').trim_end_matches(".exe"),
                "sh" | "zsh"
                    | "bash"
                    | "fish"
                    | "dash"
                    | "ksh"
                    | "nu"
                    | "pwsh"
                    | "powershell"
                    | "cmd"
            )
        })
    }

    pub(crate) fn normalize(&mut self) {
        // Keep recovery can replace an agent with a plain shell. Its launch
        // argv and the final program-status record may still name the old CLI.
        if self.is_shell() {
            self.agent = None;
            self.status = None;
            return;
        }
        // Startup trust dialogs have their own OSC 7501 record even while the root is idle.
        if let Some(blocked) = self.records.values().find(|s| s.state == "blocked") {
            self.status = Some(blocked.clone());
        }
        self.agent = self
            .status
            .as_ref()
            .and_then(|s| identify(&s.app))
            .or_else(|| {
                self.foreground
                    .as_ref()
                    .and_then(|fg| identify(&fg.name).or_else(|| identify_args(&fg.argv)))
            })
            .or_else(|| identify_args(&self.argv))
            .map(str::to_owned);
        if self.agent.as_deref() == Some("codex") {
            self.extract_codex_id();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_shell_arguments_from_the_actual_agent() {
        let mut t = Terminal {
            argv: vec!["sh".into(), "codex".into()],
            ..Default::default()
        };
        t.normalize();
        assert!(t.agent.is_none());
        t.foreground = Some(Foreground {
            name: "node".into(),
            argv: vec!["node".into(), "/pkg/pi-coding-agent/dist/cli.js".into()],
            ..Default::default()
        });
        t.normalize();
        assert_eq!(t.agent.as_deref(), Some("pi"));
        t.foreground = None;
        t.argv = vec![r"C:\bin\claude.exe".into()];
        t.normalize();
        assert_eq!(t.agent.as_deref(), Some("claude"));
    }

    #[test]
    fn recovered_shell_does_not_inherit_an_agent_identity() {
        for name in ["zsh", "pwsh.exe", "cmd.exe"] {
            let mut t = Terminal {
                argv: vec!["codex".into()],
                status: Some(Status {
                    app: "codex".into(),
                    state: "idle".into(),
                    ..Default::default()
                }),
                foreground: Some(Foreground {
                    name: name.into(),
                    ..Default::default()
                }),
                ..Default::default()
            };
            t.normalize();
            assert!(t.agent.is_none());
            assert!(t.status.is_none());
        }
    }

    #[test]
    fn scoped_dialog_beats_idle_root() {
        let mut t = Terminal {
            status: Some(Status {
                state: "idle".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        t.records.insert(
            "startup/trust".into(),
            Status {
                state: "blocked".into(),
                app: "codex".into(),
                ..Default::default()
            },
        );
        t.normalize();
        assert_eq!(t.status.unwrap().state, "blocked");
        assert_eq!(t.agent.as_deref(), Some("codex"));
    }
}

#[test]
fn recovered_scrollback_needs_a_matching_managed_live_agent() {
    let mut t = Terminal {
        state: "live".into(),
        address: "t1".into(),
        agent: Some("claude".into()),
        status: Some(Status {
            app: "claude-code".into(),
            state: "blocked".into(),
            ..Default::default()
        }),
        labels: [
            ("stoat".into(), "1".into()),
            ("stoat-log".into(), uuid::Uuid::new_v4().to_string()),
            ("stoat-agent".into(), "claude".into()),
        ]
        .into(),
        ..Default::default()
    };
    let partial = serde_json::json!({"complete":false,"how":"screen"});
    assert!(!t.usable_screen(&partial));
    t.screen = Some("inexact".into());
    assert!(t.usable_screen(&partial));
    assert!(!t.usable_screen(&serde_json::json!({"complete":false,"how":"history"})));
    t.status.as_mut().unwrap().app = "codex".into();
    assert!(!t.usable_screen(&partial));
    t.agent = Some("codex".into());
    t.labels.insert("stoat-agent".into(), "codex".into());
    assert!(t.usable_screen(&partial));
    t.address = "remote/t1".into();
    assert!(!t.usable_screen(&partial));
}
