//! The only settings allowed to cross device boundaries. A new setting
//! requires an explicit schema decision, never serialization of the workspace.
use serde::{Deserialize, Deserializer, Serialize, de};
use std::collections::BTreeMap;

pub type Bindings = BTreeMap<String, Option<Binding>>;
pub type Shortcuts = BTreeMap<String, Bindings>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub key: String,
    pub modifiers: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    #[serde(
        default,
        deserialize_with = "read_shortcuts",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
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

// serde's default map visitor silently accepts a repeated platform or action.
// A repeated action must not replace the value displayed by another parser.
fn read_shortcuts<'de, D: Deserializer<'de>>(d: D) -> Result<Shortcuts, D::Error> {
    struct Platforms;
    struct Commands;
    // Struct deserialization normally accepts a positional JSON array too.
    struct Key(Binding);
    impl<'de> Deserialize<'de> for Key {
        fn deserialize<T: Deserializer<'de>>(d: T) -> Result<Self, T::Error> {
            struct Object;
            impl<'de> de::Visitor<'de> for Object {
                type Value = Key;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a key and modifier object")
                }
                fn visit_map<M: de::MapAccess<'de>>(self, map: M) -> Result<Key, M::Error> {
                    Binding::deserialize(de::value::MapAccessDeserializer::new(map)).map(Key)
                }
            }
            d.deserialize_map(Object)
        }
    }
    impl<'de> de::Visitor<'de> for Platforms {
        type Value = Shortcuts;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("desktop shortcut groups")
        }
        fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Shortcuts, M::Error> {
            let mut sets = Shortcuts::new();
            while let Some(os) = map.next_key::<String>()? {
                if !matches!(os.as_str(), "macos" | "windows" | "linux") || sets.contains_key(&os) {
                    return Err(de::Error::custom("unknown or repeated platform"));
                }
                let keys = map.next_value_seed(Commands)?;
                sets.insert(os, keys);
            }
            Ok(sets)
        }
    }
    impl<'de> de::DeserializeSeed<'de> for Commands {
        type Value = Bindings;
        fn deserialize<T: Deserializer<'de>>(self, d: T) -> Result<Bindings, T::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de> de::Visitor<'de> for Commands {
        type Value = Bindings;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("shortcut overrides")
        }
        fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Bindings, M::Error> {
            let mut commands = Bindings::new();
            while let Some((id, binding)) = map.next_entry::<String, Option<Key>>()? {
                if !known_action(&id) || commands.insert(id, binding.map(|b| b.0)).is_some() {
                    return Err(de::Error::custom("unknown or repeated action"));
                }
            }
            Ok(commands)
        }
    }
    d.deserialize_map(Platforms)
}

// v1 wire identifiers, independent of the desktop UI library. Future actions
// need an explicit schema decision before they can enter an export.
fn known_action(id: &str) -> bool {
    matches!(
        id,
        "focusSwitch"
            | "paneLeft"
            | "paneRight"
            | "paneUp"
            | "paneDown"
            | "prevAgent"
            | "nextAgent"
            | "prev"
            | "next"
            | "search"
            | "commands"
            | "codex"
            | "claude"
            | "pi"
            | "terminal"
            | "focusTree"
            | "focusEditor"
            | "nextPane"
            | "space"
            | "new"
            | "right"
            | "down"
            | "zoom"
            | "close"
            | "toggle"
            | "settings"
            | "account"
            | "terminalKey"
            | "view"
    )
}

impl Binding {
    fn valid(&self, os: &str) -> bool {
        let key = self.key.as_str();
        let function = key.strip_prefix('F').is_some_and(|n| {
            !n.starts_with('0')
                && n.bytes().all(|c| c.is_ascii_digit())
                && n.parse::<u8>().is_ok_and(|k| (1..=35).contains(&k))
        });
        // Ctrl=1, Alt=2, Shift=4, macOS Command=8.
        if self.modifiers > if os == "macos" { 15 } else { 7 } {
            return false;
        }
        if function {
            return true;
        }
        self.modifiers & !4 != 0
            && (matches!(key.as_bytes(), [b'A'..=b'Z' | b'0'..=b'9'])
                || matches!(
                    key,
                    "Down"
                        | "Left"
                        | "Right"
                        | "Up"
                        | "Escape"
                        | "Tab"
                        | "Backspace"
                        | "Enter"
                        | "Insert"
                        | "Delete"
                        | "Home"
                        | "End"
                        | "PageUp"
                        | "PageDown"
                        | "Copy"
                        | "Cut"
                        | "Paste"
                        | "Space"
                        | "Colon"
                        | "Comma"
                        | "Minus"
                        | "Period"
                        | "Plus"
                        | "Equals"
                        | "Semicolon"
                        | "Backslash"
                        | "Slash"
                        | "Pipe"
                        | "Questionmark"
                        | "Exclamationmark"
                        | "OpenBracket"
                        | "CloseBracket"
                        | "OpenCurlyBracket"
                        | "CloseCurlyBracket"
                        | "Backtick"
                        | "Quote"
                        | "BrowserBack"
                ))
    }
}

impl Preferences {
    pub const LIMIT: usize = 16384;
    pub const CHAT_SIZES: std::ops::RangeInclusive<u8> = 12..=24;
    pub const TERMINAL_SIZES: std::ops::RangeInclusive<u8> = 10..=22;

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > Self::LIMIT
            || bytes.iter().find(|c| !c.is_ascii_whitespace()) != Some(&b'{')
        {
            return None;
        }
        let value: Self = serde_json::from_slice(bytes).ok()?;
        value.valid().then_some(value)
    }

    pub fn valid(&self) -> bool {
        self.version == 1
            && self.shortcuts.iter().all(|(platform, bindings)| {
                matches!(platform.as_str(), "macos" | "windows" | "linux")
                    && bindings.iter().all(|(id, chord)| {
                        known_action(id) && chord.as_ref().is_none_or(|b| b.valid(platform))
                    })
            })
            && matches!(self.language.as_str(), "auto" | "zh" | "en")
            && matches!(self.theme.as_str(), "auto" | "light" | "dark")
            && matches!(self.cursor.as_str(), "bar" | "block" | "underline")
            && matches!(self.line_height, 1.25 | 1.5 | 1.75)
            && Self::CHAT_SIZES.contains(&self.chat_size)
            && Self::TERMINAL_SIZES.contains(&self.terminal_size)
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

#[cfg(test)]
mod wire_tests {
    use super::*;
    const V1: &str = r#"{"version":1,"language":"zh","theme":"auto","chat_size":24,"terminal_size":10,"line_height":1.25,"cursor":"underline","ligatures":false,"start_terminal":false}"#;

    #[test]
    fn old_v1_and_nested_wire_boundaries() {
        assert!(Preferences::parse(V1.as_bytes()).is_some());
        let xyz = format!("{V1}{}", " ".repeat(Preferences::LIMIT - V1.len()));
        assert!(Preferences::parse(xyz.as_bytes()).is_some());
        assert!(Preferences::parse(format!("{xyz} ").as_bytes()).is_none());
        for keys in [
            r#"{"macos":{"new":{"key":"K","modifiers":8}}}"#,
            r#"{"windows":{"search":null,"zoom":{"key":"F35","modifiers":0}}}"#,
            r#"{"linux":{}}"#,
        ] {
            let bytes = format!(r#"{},"shortcuts":{keys}}}"#, &V1[..V1.len() - 1]);
            let p = Preferences::parse(bytes.as_bytes()).unwrap();
            assert_eq!(Some(p.clone()), Preferences::parse(p.json().as_bytes()));
        }
        for keys in [
            r#"{"windows":{"search":{"key":"A","modifiers":8}}}"#,
            r#"{"macos":{"new":null,"new":null}}"#,
            r#"{"macos":{},"macos":{}}"#,
            r#"{"linux":{"new":{"key":"K","modifiers":1,"token":"no"}}}"#,
            r#"{"linux":{"token":{"key":"K","modifiers":1}}}"#,
            r#"{"linux":{"search":{"key":"anything","modifiers":1}}}"#,
            r#"{"linux":{"search":{"key":"F36","modifiers":1}}}"#,
            r#"{"linux":{"search":{"key":"A","modifiers":0}}}"#,
            r#"{"ios":{}}"#,
            r#"{"linux":{"new":["A",1]}}"#,
            r#"{"linux":{"new":{"key":"F+1","modifiers":0}}}"#,
        ] {
            let bytes = format!(r#"{},"shortcuts":{keys}}}"#, &V1[..V1.len() - 1]);
            assert!(Preferences::parse(bytes.as_bytes()).is_none(), "{keys}");
        }
    }
}
