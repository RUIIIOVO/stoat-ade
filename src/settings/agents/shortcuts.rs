//! Picker bindings stay local to this workspace alongside its launch order.
use super::Launcher;
use crate::{
    app::Kind,
    settings::{Settings, keys::Chord},
};
use egui::Key;
use serde::{Deserialize, Serialize};

const DIGITS: [Key; 10] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
    Key::Num0,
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

    // Elevation must never move when ordinary launch keys are reassigned.
    pub(crate) fn admin_key(self) -> Option<Key> {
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

    pub(in crate::settings) fn default_label(self, s: &Settings) -> &'static str {
        match self {
            Self::Project => "F",
            Self::Program(_) => s.t("自动分配", "Automatic"),
        }
    }

    pub(in crate::settings) fn modified(self, s: &Settings) -> bool {
        s.launcher.pinned.contains_key(self.id())
    }

    pub(in crate::settings) fn fixed(self, s: &Settings) -> Option<Chord> {
        match s.launcher.pinned.get(self.id()) {
            None if self == Self::Project => Some(Chord::plain(Key::F)),
            Some(Some(Stored::Single(v))) => Key::from_name(v).map(Chord::plain),
            Some(Some(Stored::Combo(chord))) => Some(*chord),
            _ => None,
        }
    }

    pub(in crate::settings) fn assign(self, s: &mut Settings, key: Option<Chord>) {
        if self == Self::Project && key == Some(Chord::plain(Key::F)) {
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
        let programs = self
            .visible_agents(detected)
            .into_iter()
            .map(Program::Standard)
            .chain(shells(local));
        // Reserve explicit keys even for absent programs. A key should never
        // silently launch something else when the active host changes.
        let reserved: Vec<_> = self
            .launcher
            .targets()
            .filter_map(|t| t.fixed(self))
            .collect();
        let mut free = DIGITS
            .into_iter()
            .map(Chord::plain)
            .filter(|k| !reserved.contains(k));
        programs
            .map(|program| {
                let action = Launch::Program(program);
                let key = if action.modified(self) {
                    action.fixed(self)
                } else {
                    free.next()
                };
                (program, key)
            })
            .collect()
    }
}
