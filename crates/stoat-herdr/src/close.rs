//! A preference may skip the warning about running tasks. Only an explicit
//! decision about this terminal may discard an agent's unsent input.
use super::{Client, Terminal, configure, decode, json};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseIntent {
    Check { confirm_task: bool },
    Confirmed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseWarning {
    Task,
    Draft { task: bool },
    Unreadable { task: bool },
}

impl CloseIntent {
    fn warning(
        self,
        terminal: &Terminal,
        input: impl FnOnce() -> Result<Option<String>, String>,
    ) -> Option<CloseWarning> {
        let Self::Check { confirm_task } = self else {
            return None;
        };
        let task = terminal.has_active_task();
        if terminal.agent.is_some() {
            match input() {
                Ok(Some(text)) if text.is_empty() => {}
                Ok(_) => return Some(CloseWarning::Draft { task }),
                Err(_) => return Some(CloseWarning::Unreadable { task }),
            }
        }
        (task && confirm_task).then_some(CloseWarning::Task)
    }
}

impl Client {
    /// Check the editor without scrolling or sending keys. A close request
    /// must not follow a model switch to a replacement process.
    pub fn close_terminal(
        &self,
        terminal: &Terminal,
        intent: CloseIntent,
    ) -> Result<Option<CloseWarning>, String> {
        let _lock = configure::SWITCH.lock().unwrap();
        if self.delivering(terminal) {
            return Err("blocked: message delivery in progress".into());
        }
        let mut live: Terminal =
            decode(self.rpc("terminal.get", json!({"terminal":terminal.address}))?)?;
        live.normalize();
        if live.state != "live"
            || live.created_ms != terminal.created_ms
            || live.address != terminal.address
            || live.agent != terminal.agent
            || live.labels.get("stoat-log") != terminal.labels.get("stoat-log")
        {
            return Err("missing: terminal changed before closing".into());
        }
        let warning = intent.warning(&live, || self.submission_input(&live));
        if warning.is_none() {
            self.kill(&live.address)?;
        }
        Ok(warning)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Foreground, Status};

    #[test]
    fn task_preference_and_draft_approval_are_independent() {
        for confirm_task in [false, true] {
            let check = CloseIntent::Check { confirm_task };
            for agent in ["codex", "claude", "pi"] {
                for task in [false, true] {
                    let t = Terminal {
                        agent: Some(agent.into()),
                        status: task.then(|| Status {
                            state: "working".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    };
                    assert_eq!(
                        check.warning(&t, || Ok(Some("draft".into()))),
                        Some(CloseWarning::Draft { task })
                    );
                    assert_eq!(
                        check.warning(&t, || Ok(None)),
                        Some(CloseWarning::Draft { task })
                    );
                    assert_eq!(
                        check.warning(&t, || Err("incomplete".into())),
                        Some(CloseWarning::Unreadable { task })
                    );
                    assert_eq!(
                        check.warning(&t, || Ok(Some(String::new()))),
                        (confirm_task && task).then_some(CloseWarning::Task)
                    );
                    assert_eq!(
                        CloseIntent::Confirmed.warning(&t, || panic!("already approved")),
                        None
                    );
                }
            }
        }
    }

    #[test]
    fn ordinary_shell_needs_no_editor_probe() {
        let mut shell = Terminal {
            foreground: Some(Foreground {
                name: "zsh".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let check = CloseIntent::Check { confirm_task: true };
        assert_eq!(check.warning(&shell, || panic!()), None);
        shell.foreground.as_mut().unwrap().name = "sleep".into();
        assert_eq!(check.warning(&shell, || panic!()), Some(CloseWarning::Task));
        assert_eq!(
            CloseIntent::Check {
                confirm_task: false
            }
            .warning(&shell, || panic!()),
            None
        );
    }
}
