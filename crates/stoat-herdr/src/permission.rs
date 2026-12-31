//! Per-session overrides. Only emit known flags for the matching CLI.
use super::Terminal;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission {
    ReadOnly,
    WorkspaceWrite,
    FullAccess,
    Manual,
    AcceptEdits,
    Plan,
    Auto,
    DontAsk,
    Bypass,
}

impl Permission {
    pub fn unrestricted(self) -> bool {
        matches!(self, Self::FullAccess | Self::Bypass)
    }

    pub fn options(agent: &str) -> &'static [Self] {
        use Permission::*;
        match agent {
            "codex" => &[ReadOnly, WorkspaceWrite, FullAccess],
            "claude" => &[Manual, AcceptEdits, Plan, Auto, DontAsk, Bypass],
            _ => &[],
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::WorkspaceWrite => "workspace-write",
            Self::FullAccess => "danger-full-access",
            Self::Manual => "manual",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::DontAsk => "dontAsk",
            Self::Bypass => "bypassPermissions",
        }
    }

    pub fn parse(agent: &str, value: &str) -> Option<Self> {
        Self::options(agent)
            .iter()
            .copied()
            .find(|m| m.value() == value)
    }

    fn flag(agent: &str) -> Option<&'static str> {
        match agent {
            "codex" => Some("--sandbox"),
            "claude" => Some("--permission-mode"),
            _ => None,
        }
    }

    pub(super) fn append(self, agent: &str, args: &mut Vec<String>) -> Result<(), String> {
        if !Self::options(agent).contains(&self) {
            return Err("Unsupported permission mode".into());
        }
        args.extend([Self::flag(agent).unwrap().into(), self.value().into()]);
        Ok(())
    }
}

impl Terminal {
    pub fn permission_override(&self) -> Option<Permission> {
        let agent = self.agent.as_deref()?;
        let flag = Permission::flag(agent)?;
        let pair = self.argv.windows(2).find(|pair| pair[0] == flag)?;
        Permission::parse(agent, &pair[1])
    }
}
