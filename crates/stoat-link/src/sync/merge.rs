//! All comparisons operate on the device's projection of the document. Only
//! the outgoing request retains other platforms' entries, from the latest GET.
use crate::preferences::{Binding, Bindings, Preferences, Shortcuts};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeSet};

#[derive(Clone, Copy)]
pub struct Device {
    platform: &'static str,
    check: Option<fn(&Shortcuts) -> bool>,
}

impl Device {
    /// Pass a pure check against the desktop's actual defaults and native
    /// reservations, e.g. |s| Settings::default().import_shortcuts(s).is_ok().
    /// Only the current OS's overrides are ever passed to this callback.
    pub fn desktop(check: fn(&Shortcuts) -> bool) -> Self {
        Self {
            platform: std::env::consts::OS,
            check: Some(check),
        }
    }
    pub fn mobile() -> Self {
        Self {
            platform: "mobile",
            check: None,
        }
    }
    pub(super) fn platform(self) -> &'static str {
        self.platform
    }
    pub(super) fn supports_keys(self) -> bool {
        self.check.is_some()
    }
    pub(super) fn scope(self, include: bool) -> Self {
        if include {
            self
        } else {
            Self {
                check: None,
                ..self
            }
        }
    }

    /// An omitted platform on a device means no synced keyboard data. With
    /// sync enabled an empty override map explicitly means platform defaults.
    pub(super) fn project(self, p: &Preferences) -> Cow<'_, Preferences> {
        if (!self.supports_keys() && p.shortcuts.is_empty())
            || (self.supports_keys()
                && p.shortcuts.len() == 1
                && p.shortcuts.contains_key(self.platform))
        {
            return Cow::Borrowed(p);
        }
        let mut out = p.clone();
        out.shortcuts
            .retain(|os, _| self.supports_keys() && os == self.platform);
        if self.supports_keys() {
            out.shortcuts.entry(self.platform.to_owned()).or_default();
        }
        Cow::Owned(out)
    }

    fn valid_keys(self, p: &Preferences) -> bool {
        let Some(check) = self.check else { return true };
        let mut used = BTreeSet::new();
        p.shortcuts
            .values()
            .flat_map(|v| v.values())
            .flatten()
            .all(|key| used.insert(key))
            && check(&p.shortcuts)
    }

    /// Preview a local file without an account or any network access.
    /// A file without keys for this OS never resets this device's bindings.
    pub fn import(
        self,
        local: &Preferences,
        file: &Preferences,
        include_keys: bool,
    ) -> Option<Import> {
        if !file.valid() {
            return None;
        }
        let scope = self.scope(include_keys && file.shortcuts.contains_key(self.platform));
        let local = scope.project(local);
        if !local.valid() {
            return None;
        }
        let candidate = scope.project(file);
        let changes = changes(&local, Some(&candidate), None, true);
        Some(Import {
            changes,
            shortcuts_conflict: !scope.valid_keys(&candidate),
            candidate: candidate.into_owned(),
        })
    }
}

pub struct Import {
    pub changes: Vec<Change>,
    pub shortcuts_conflict: bool,
    candidate: Preferences,
}
impl Import {
    /// On a shortcut conflict, re-preview with include_keys=false to apply
    /// ordinary preferences without touching any shortcuts.
    pub fn candidate(&self) -> Option<&Preferences> {
        (!self.shortcuts_conflict).then_some(&self.candidate)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Local,
    Cloud,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Value {
    Missing,
    Text(String),
    Size(u8),
    Height(f32),
    Toggle(bool),
    Default,
    Unbound,
    Key(Binding),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    /// v1 field name, or "shortcut.<action>". Localize only at the UI edge.
    pub field: String,
    pub local: Value,
    /// For file/history preview this is the incoming value.
    pub cloud: Value,
    pub conflict: bool,
    pub choice: Option<Side>,
}

fn binding(value: Option<&Option<Binding>>) -> Value {
    match value {
        None => Value::Default,
        Some(None) => Value::Unbound,
        Some(Some(b)) => Value::Key(b.clone()),
    }
}

// Both sides are projected to exactly one platform or to no shortcuts.
// Compare overrides per action, including reset-to-default vs explicit unbind.
fn changes(
    local: &Preferences,
    remote: Option<&Preferences>,
    base: Option<&Preferences>,
    restore: bool,
) -> Vec<Change> {
    let mut out = vec![];
    let mut add = |field: String, here: Value, there: Option<Value>, original: Option<Value>| {
        if there.as_ref() == Some(&here) {
            return;
        }
        let choice = if there.is_none() {
            Some(Side::Local)
        } else if restore || original.as_ref() == Some(&here) {
            Some(Side::Cloud)
        } else if original.is_some() && there == original {
            Some(Side::Local)
        } else {
            None
        };
        out.push(Change {
            field,
            local: here,
            cloud: there.unwrap_or(Value::Missing),
            conflict: choice.is_none() && original.is_some(),
            choice,
        });
    };
    macro_rules! compare {
        ($key:ident, $value:ident) => {{
            let field = |p: &Preferences| Value::$value(p.$key.clone());
            add(
                stringify!($key).to_owned(),
                field(local),
                remote.map(field),
                base.map(field),
            );
        }};
    }
    compare!(language, Text);
    compare!(theme, Text);
    compare!(chat_size, Size);
    compare!(terminal_size, Size);
    compare!(line_height, Height);
    compare!(cursor, Text);
    compare!(ligatures, Toggle);
    compare!(start_terminal, Toggle);
    if let Some((os, here)) = local.shortcuts.first_key_value() {
        let there = remote.and_then(|r| r.shortcuts.get(os));
        let old = base.and_then(|r| r.shortcuts.get(os));
        let actions = here
            .keys()
            .chain(there.into_iter().flat_map(Bindings::keys))
            .collect::<BTreeSet<_>>();
        for action in actions {
            add(
                format!("shortcut.{action}"),
                binding(here.get(action)),
                there.map(|set| binding(set.get(action))),
                old.map(|set| binding(set.get(action))),
            );
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    FirstUpload,
    FirstSync,
    Conflict,
    Changed,
    Restore,
}

#[derive(Clone, Debug, Serialize)]
pub struct Review {
    /// Pass back this ID with each decision. It changes on every rebase.
    pub id: u64,
    pub reason: Reason,
    pub revision: u64,
    pub history_revision: Option<u64>,
    pub changes: Vec<Change>,
    /// For a history restore: what will change in the live cloud copy.
    /// This can differ from the local preview if the device has pending edits.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cloud_changes: Vec<Change>,
    /// Includes duplicate effective keyboard shortcuts across different actions.
    pub shortcuts_conflict: bool,
}
impl Review {
    pub fn ready(&self) -> bool {
        !self.shortcuts_conflict && self.changes.iter().all(|c| c.choice.is_some())
    }
}

#[derive(Clone)]
pub(super) struct Head {
    pub revision: u64,
    pub prefs: Preferences,
}

pub(super) struct Plan {
    pub review: Review,
    pub local: Preferences,
    pub head: Option<Head>,
    pub history: Option<Head>,
    incoming: Preferences,
    device: Device,
    preserve_keys: bool,
}
impl Plan {
    pub fn new(
        device: Device,
        local: Preferences,
        head: Option<Head>,
        base: Option<&Preferences>,
        history: Option<Head>,
        id: u64,
    ) -> Self {
        let source = history.as_ref().or(head.as_ref());
        let mut incoming =
            source.map_or_else(|| local.clone(), |s| device.project(&s.prefs).into_owned());
        let no_group = device.supports_keys()
            && source.is_some_and(|s| !s.prefs.shortcuts.contains_key(device.platform));
        let preserve_keys = no_group && history.is_some();
        if no_group {
            // An older backup without this OS is not a reset command.
            if preserve_keys {
                incoming.shortcuts.clone_from(&local.shortcuts);
            } else {
                incoming.shortcuts.clear();
            }
        }
        let diff = changes(&local, source.map(|_| &incoming), base, history.is_some());
        let no_key_base = base.is_some_and(|p| device.supports_keys() && p.shortcuts.is_empty())
            && diff.iter().any(|c| c.field.starts_with("shortcut."));
        let reason = if history.is_some() {
            Reason::Restore
        } else if head.is_none() {
            Reason::FirstUpload
        } else if base.is_none() || no_key_base {
            Reason::FirstSync
        } else {
            Reason::Conflict
        };
        let review = Review {
            id,
            reason,
            revision: head.as_ref().map_or(0, |h| h.revision),
            history_revision: history.as_ref().map(|h| h.revision),
            changes: diff,
            cloud_changes: vec![],
            shortcuts_conflict: false,
        };
        let mut plan = Self {
            review,
            local,
            head,
            history,
            incoming,
            device,
            preserve_keys,
        };
        plan.update();
        plan
    }

    pub fn select(&mut self, field: Option<&str>, side: Side) -> bool {
        let mut matched = false;
        for item in &mut self.review.changes {
            if field.is_none_or(|f| f == item.field)
                && !(side == Side::Cloud && item.cloud == Value::Missing)
            {
                item.choice = Some(side);
                matched = true;
            }
        }
        self.update();
        matched
    }

    fn update(&mut self) {
        let candidate = self.candidate();
        self.review.shortcuts_conflict = !self.device.valid_keys(&candidate);
        if self.review.history_revision.is_some()
            && let Some(head) = &self.head
        {
            let device = self.device.scope(!self.preserve_keys);
            self.review.cloud_changes = changes(
                &device.project(&head.prefs),
                Some(&device.project(&candidate)),
                None,
                true,
            );
        }
    }

    /// An archive without this platform keeps the current cloud group intact.
    /// That need not mean the group is out of sync with this device.
    pub fn unresolved_keys(&self) -> bool {
        self.preserve_keys
            && self.head.as_ref().is_none_or(|head| {
                self.device.project(&head.prefs).shortcuts != self.local.shortcuts
            })
    }

    pub fn candidate(&self) -> Preferences {
        let mut p = self.local.clone();
        for change in &self.review.changes {
            if change.choice != Some(Side::Cloud) {
                continue;
            }
            match change.field.as_str() {
                "language" => p.language.clone_from(&self.incoming.language),
                "theme" => p.theme.clone_from(&self.incoming.theme),
                "chat_size" => p.chat_size = self.incoming.chat_size,
                "terminal_size" => p.terminal_size = self.incoming.terminal_size,
                "line_height" => p.line_height = self.incoming.line_height,
                "cursor" => p.cursor.clone_from(&self.incoming.cursor),
                "ligatures" => p.ligatures = self.incoming.ligatures,
                "start_terminal" => p.start_terminal = self.incoming.start_terminal,
                key => {
                    let action = key
                        .strip_prefix("shortcut.")
                        .expect("known preference field");
                    let os = self.device.platform;
                    let keys = p.shortcuts.get_mut(os).expect("scoped desktop keys");
                    if let Some(value) = self
                        .incoming
                        .shortcuts
                        .get(os)
                        .and_then(|set| set.get(action))
                    {
                        keys.insert(action.to_owned(), value.clone());
                    } else {
                        keys.remove(action);
                    }
                }
            }
        }
        p
    }

    pub fn upload(&self, local: &Preferences) -> Option<Preferences> {
        let Some(head) = &self.head else {
            return Some(local.clone());
        };
        let mut payload = local.clone();
        payload.shortcuts.clone_from(&head.prefs.shortcuts);
        for (os, group) in &local.shortcuts {
            if !self.preserve_keys && (!group.is_empty() || payload.shortcuts.contains_key(os)) {
                payload.shortcuts.insert(os.clone(), group.clone());
            }
        }
        // A restore is a deliberate new revision, even if a device already
        // matches the selected version. The server must check it still exists.
        (self.history.is_some() || payload != head.prefs).then_some(payload)
    }
}
