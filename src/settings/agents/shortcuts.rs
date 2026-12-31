//! Picker bindings stay local to this workspace alongside its launch order.
use super::Launcher;
use crate::{
    app::Kind,
    settings::{Settings, keys::Chord},
};
use egui::Key;
use serde::{Deserialize, Serialize};

const AGENT_DIGITS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Program {
    Standard(Kind),
    PowerShell,
}

impl Program {
    pub(crate) fn kind(self) -> Kind {
        match self {
            Self::Standard(k) => k,
            Self::PowerShell => Kind::Terminal,
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Standard(k) => k.id(),
            Self::PowerShell => "powershell",
        }
    }

    pub(crate) fn name(self, s: &Settings) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::Standard(Kind::Terminal) => s.t("终端", "Terminal"),
            Self::Standard(k) => k.name(),
        }
    }

    // Shell defaults also identify the Windows Shift shortcuts, which must
    // never move when ordinary launch keys are reassigned.
    pub(crate) fn shell_key(self) -> Option<Key> {
        match self {
            Self::Standard(Kind::Terminal) => Some(Key::Num0),
            Self::PowerShell => Some(Key::P),
            _ => None,
        }
    }
}

pub(super) fn shells(local: bool) -> impl Iterator<Item = Program> {
    std::iter::once(Program::Standard(Kind::Terminal))
        .chain((cfg!(windows) && local).then_some(Program::PowerShell))
}

// Read previous single-key overrides without turning them into global shortcuts.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(in crate::settings) enum Stored {
    Single(String),
    Combo(Chord),
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(in crate::settings) enum Launch {
    Project,
    Program(Program),
}

impl Launch {
    fn id(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Program(program) => program.id(),
        }
    }

    pub(in crate::settings) fn label(self, s: &Settings) -> &'static str {
        match self {
            Self::Project => s.t("切换项目", "Switch project"),
            Self::Program(program) => program.name(s),
        }
    }

    pub(in crate::settings) fn default_key(self) -> Option<Key> {
        match self {
            Self::Project => Some(Key::F),
            Self::Program(program) => program.shell_key(),
        }
    }

    pub(in crate::settings) fn default_label(self, s: &Settings) -> &'static str {
        self.default_key()
            .map_or_else(|| s.t("自动分配", "Automatic"), |key| key.name())
    }

    pub(in crate::settings) fn modified(self, s: &Settings) -> bool {
        s.launcher.pinned.contains_key(self.id())
    }

    fn custom(self, s: &Settings) -> Option<Chord> {
        match s.launcher.pinned.get(self.id())?.as_ref()? {
            Stored::Single(v) => Key::from_name(v).map(Chord::plain),
            Stored::Combo(chord) => Some(*chord),
        }
    }

    pub(in crate::settings) fn fixed(self, s: &Settings) -> Option<Chord> {
        if self.modified(s) {
            return self.custom(s);
        }
        let default = Chord::plain(self.default_key()?);
        // An older workspace may already have assigned 0 or P to an agent.
        // Preserve that explicit choice without registering a duplicate.
        (!s.launcher.targets().any(|t| t.custom(s) == Some(default))).then_some(default)
    }

    pub(in crate::settings) fn assign(self, s: &mut Settings, key: Option<Chord>) {
        if key.is_some() && key == self.default_key().map(Chord::plain) {
            self.restore(s);
        } else {
            s.launcher
                .pinned
                .insert(self.id().into(), key.map(Stored::Combo));
        }
    }

    pub(in crate::settings) fn restore(self, s: &mut Settings) {
        s.launcher.pinned.remove(self.id());
    }
}

impl Launcher {
    pub(in crate::settings) fn targets(&self) -> impl Iterator<Item = Launch> {
        std::iter::once(Launch::Project).chain(
            self.ordered()
                .into_iter()
                .map(Program::Standard)
                .chain(shells(true))
                .map(Launch::Program),
        )
    }
}

impl Settings {
    pub(crate) fn project_key(&self) -> Option<Chord> {
        Launch::Project.fixed(self)
    }

    pub(in crate::settings) fn launch_owner(&self, key: Chord) -> Option<Launch> {
        self.launcher
            .targets()
            .find(|target| target.fixed(self) == Some(key))
    }

    pub(crate) fn chat_choices(
        &self,
        detected: &[Kind],
        local: bool,
    ) -> Vec<(Program, Option<Chord>)> {
        // Reserve explicit keys even for absent programs. A key should never
        // silently launch something else when the active host changes.
        let reserved: Vec<_> = self
            .launcher
            .targets()
            .filter_map(|t| t.fixed(self))
            .collect();
        let mut free = AGENT_DIGITS
            .into_iter()
            .map(Chord::plain)
            .filter(|k| !reserved.contains(k));
        self.visible_agents(detected)
            .into_iter()
            .map(Program::Standard)
            .map(|program| {
                let action = Launch::Program(program);
                let key = if action.modified(self) {
                    action.fixed(self)
                } else {
                    free.next()
                };
                (program, key)
            })
            .chain(shells(local).map(|program| (program, Launch::Program(program).fixed(self))))
            .collect()
    }
}
