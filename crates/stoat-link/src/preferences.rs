//! The only settings allowed to cross device boundaries. A new setting
//! requires an explicit schema decision, never serialization of the workspace.
use serde::{Deserialize, Serialize};

// Only action names and key bindings. Never ship an executable macro.
pub type Shortcuts =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, Option<Binding>>>;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub key: String,
    pub modifiers: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub shortcuts: Shortcuts,
    pub version: u32,
    pub language: String,
    pub theme: String,
    pub chat_size: u8,
    pub terminal_size: u8,
    pub line_height: f32,
    pub cursor: String,
    pub ligatures: bool,
    pub start_terminal: bool,
}

impl Preferences {
    pub const LIMIT: usize = 16384;
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > Self::LIMIT {
            return None;
        }
        let value: Self = serde_json::from_slice(bytes).ok()?;
        (value.version == 1
            && value.shortcuts.iter().all(|(platform, bindings)| {
                matches!(platform.as_str(), "macos" | "windows" | "linux")
                    && bindings.len() <= 128
                    && bindings.iter().all(|(action, chord)| {
                        action.len() <= 48
                            && action
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                            && chord.as_ref().is_none_or(|b| {
                                b.key.len() <= 40
                                    && !b.key.contains(char::is_control)
                                    && b.modifiers <= 15
                            })
                    })
            })
            && matches!(value.language.as_str(), "auto" | "zh" | "en")
            && matches!(value.theme.as_str(), "auto" | "light" | "dark")
            && matches!(value.cursor.as_str(), "bar" | "block" | "underline")
            && matches!(value.line_height, 1.25 | 1.5 | 1.75)
            && (12..=24).contains(&value.chat_size)
            && (10..=22).contains(&value.terminal_size))
        .then_some(value)
    }
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preferences are JSON primitives")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_incompatible_and_private_fields() {
        let p = Preferences {
            version: 1,
            shortcuts: Default::default(),
            language: "auto".into(),
            theme: "dark".into(),
            chat_size: 16,
            terminal_size: 14,
            line_height: 1.5,
            cursor: "bar".into(),
            ligatures: true,
            start_terminal: false,
        };
        assert_eq!(Preferences::parse(p.json().as_bytes()), Some(p.clone()));
        for (key, value) in [
            ("version", 2),
            ("token", 0),
            ("confirm", 0),
            ("terminal_size", 0),
        ] {
            let mut data = serde_json::to_value(&p).unwrap();
            data[key] = value.into();
            assert!(Preferences::parse(data.to_string().as_bytes()).is_none());
        }
    }
}
