//! Model catalogues belong to the host. Never accept arbitrary CLI flags from a peer.
use crate::{Choices, Model};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use stoat_herdr::{Client, Terminal};

fn json(path: &Path) -> Value {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn root(var: &str, default: &str) -> PathBuf {
    env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::home_dir().unwrap_or_default().join(default))
}
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 192
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._/:@[]".contains(&b))
}
fn item(id: &str, label: &str, efforts: &[&str], default: &str) -> Model {
    let efforts: Vec<String> = efforts
        .iter()
        .filter(|e| valid(e))
        .map(|x| x.to_string())
        .collect();
    let default_effort = efforts
        .iter()
        .find(|e| *e == default)
        .or(efforts.first())
        .cloned()
        .unwrap_or_default();
    Model {
        id: id.into(),
        label: label.into(),
        efforts,
        default_effort,
    }
}
fn codex() -> Choices {
    let dir = root("CODEX_HOME", ".codex");
    let config = fs::read_to_string(dir.join("config.toml"))
        .ok()
        .and_then(|s| s.parse::<toml::Table>().ok())
        .unwrap_or_default();
    let setting = |key: &str| config.get(key).and_then(|s| s.as_str()).unwrap_or("");
    let catalog = PathBuf::from(setting("model_catalog_json"));
    let list = json(&if catalog.is_absolute() {
        catalog
    } else {
        dir.join("models_cache.json")
    });
    let mut models = Vec::<Model>::new();
    for m in list["models"].as_array().into_iter().flatten() {
        let Some(id) = m["slug"].as_str().filter(|s| valid(s)) else {
            continue;
        };
        if (m["visibility"] == "hide" && id != setting("model"))
            || models.iter().any(|m| m.id == id)
        {
            continue;
        }
        let efforts = m["supported_reasoning_levels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["effort"].as_str())
            .collect::<Vec<_>>();
        models.push(item(
            id,
            m["display_name"].as_str().unwrap_or(id),
            &efforts,
            m["default_reasoning_level"].as_str().unwrap_or("medium"),
        ));
    }
    Choices {
        models,
        model: setting("model").into(),
        effort: setting("model_reasoning_effort").into(),
    }
}
fn claude() -> Choices {
    let settings = json(&root("CLAUDE_CONFIG_DIR", ".claude").join("settings.json"));
    let setting = |name: &str| {
        env::var(name)
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| settings["env"][name].as_str().map(String::from))
    };
    let model = setting("ANTHROPIC_MODEL")
        .unwrap_or_else(|| settings["model"].as_str().unwrap_or("sonnet").into());
    let third_party = ["BEDROCK", "VERTEX", "FOUNDRY"].iter().any(|provider| {
        setting(&format!("CLAUDE_CODE_USE_{provider}"))
            .is_some_and(|v| matches!(v.as_str(), "1" | "true"))
    });
    let mut models = vec![];
    let picker = settings["modelPicker"]["options"]
        .as_array()
        .into_iter()
        .flatten()
        .take(256)
        .filter_map(|m| {
            let id = m["model"].as_str().filter(|s| valid(s))?;
            let label = m["label"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() < 192 && !s.chars().any(char::is_control))
                .unwrap_or(id);
            Some((id, label))
        })
        .collect::<Vec<_>>();
    let mut aliases = picker.iter().map(|(key, _)| *key).collect::<Vec<_>>();
    if aliases.is_empty() {
        aliases.extend(["sonnet", "opus", "haiku"]);
        if !third_party {
            aliases.push("fable");
        }
    }
    let caps = setting("CLAUDE_CODE_MODEL_CAPABILITIES").unwrap_or_default();
    aliases.push(&model);
    for id in aliases {
        if !valid(id) || models.iter().any(|m: &Model| m.id == id) {
            continue;
        }
        // Aliases can point to an older model on a different provider.
        let alias = id.trim_end_matches("[1m]");
        let resolved = match alias {
            "sonnet" | "opus" | "haiku" | "fable" => setting(&format!(
                "ANTHROPIC_DEFAULT_{}_MODEL",
                alias.to_ascii_uppercase()
            ))
            .unwrap_or_else(|| {
                if third_party && alias == "haiku" {
                    "haiku-4-5".into()
                } else {
                    alias.into()
                }
            }),
            _ => alias.into(),
        }
        .to_ascii_lowercase()
        .replace('.', "-");
        let levels: &[&str] = if resolved.contains("haiku-4")
            || resolved.contains("haiku-3")
            || ["opus", "sonnet"].iter().any(|family| {
                ["3", "4-0", "4-1", "4-5"]
                    .iter()
                    .any(|v| resolved.contains(&format!("{family}-{v}")))
            }) {
            &[]
        } else if resolved.contains("opus-4-6") || resolved.contains("sonnet-4-6") {
            &["low", "medium", "high", "max"]
        } else {
            &["low", "medium", "high", "xhigh", "max"]
        };
        let default = if resolved.contains("opus-4-7") {
            "xhigh"
        } else if resolved.contains("-4-") || resolved.contains("-5-0") {
            "high"
        } else {
            "medium"
        };
        let label = picker
            .iter()
            .find(|(key, _)| *key == id)
            .map_or(id, |(_, name)| *name);
        let mut supported = levels.to_vec();
        if let Some((_, values)) = caps
            .split(';')
            .filter_map(|v| v.split_once('='))
            .find(|(name, _)| *name == alias)
        {
            let has = |cap: &str| values.split(',').any(|v| v == cap);
            supported.retain(|level| match *level {
                "xhigh" => has("xhigh_effort"),
                "max" => has("max_effort"),
                _ => has("effort"),
            });
        }
        models.push(item(id, label, &supported, default));
    }
    Choices {
        models,
        model,
        effort: setting("CLAUDE_CODE_EFFORT_LEVEL")
            .unwrap_or_else(|| settings["effortLevel"].as_str().unwrap_or("").into()),
    }
}
fn pi(client: &Client) -> Choices {
    let settings = json(&root("PI_CODING_AGENT_DIR", ".pi/agent").join("settings.json"));
    let model = match (
        settings["defaultProvider"].as_str(),
        settings["defaultModel"].as_str(),
    ) {
        (Some(provider), Some(id)) => format!("{provider}/{id}"),
        _ => String::new(),
    };
    let mut models = Vec::new();
    let output = client.pi_models().unwrap_or_default();
    for line in output.lines().skip(1).take(512) {
        let columns: Vec<_> = line.split_whitespace().collect();
        if columns.len() < 6 {
            continue;
        }
        let id = format!("{}/{}", columns[0], columns[1]);
        if !valid(&id) {
            continue;
        }
        let efforts: &[&str] = if columns[4] == "yes" {
            &["off", "minimal", "low", "medium", "high", "xhigh", "max"]
        } else {
            &[]
        };
        models.push(item(&id, &id, efforts, "medium"));
    }
    Choices {
        models,
        model,
        effort: settings["defaultThinkingLevel"]
            .as_str()
            .unwrap_or("")
            .into(),
    }
}

// Prefer the live model over the launch flags and the last recorded turn.
// Only recognise catalogued names and effort levels in the editor footer.
pub fn apply_footer(c: &mut Choices, agent: &str, footer: &str) {
    fn key(name: &str) -> String {
        name.chars()
            .filter(|ch| !matches!(ch, ' ' | '-' | '_'))
            .map(|ch| ch.to_ascii_lowercase())
            .collect()
    }
    let label = footer.split(" · ").next().unwrap_or_default().trim();
    let (name, level) = if agent == "pi" {
        let Some((left, level)) = footer
            .rsplit_once(" • ")
            .or_else(|| footer.rsplit_once(" · "))
        else {
            return;
        };
        (left.split_whitespace().last().unwrap_or(""), level.trim())
    } else {
        label.rsplit_once(' ').unwrap_or((label, ""))
    };
    let provider = if agent == "pi" {
        footer
            .rsplit_once('(')
            .and_then(|(_, tail)| tail.split_once(") "))
            .map(|(name, _)| name)
    } else {
        None
    };
    let needle = key(name);
    let mut found = c.models.iter().filter(|m| {
        key(&m.id) == needle
            || key(&m.label) == needle
            || (agent == "pi"
                && m.id.split_once('/').is_some_and(|(p, n)| {
                    provider.is_none_or(|value| value == p) && key(n) == needle
                }))
    });
    if let Some(model) = found.next()
        && found.next().is_none()
        && let Some(effort) = model.efforts.iter().find(|e| e.eq_ignore_ascii_case(level))
    {
        c.model.clone_from(&model.id);
        c.effort.clone_from(effort);
    } else if let Some(model) = c
        .models
        .iter()
        .find(|m| key(&m.id) == key(label) || key(&m.label) == key(label))
        && c.model != model.id
    {
        c.model.clone_from(&model.id);
        c.effort.clone_from(&model.default_effort);
    }
}

pub fn choices(client: &Client, t: &Terminal) -> Choices {
    let screen = client.read(&t.address, 0).unwrap_or_default();
    choices_from(client, t, &screen)
}

pub fn choices_from(client: &Client, t: &Terminal, screen: &str) -> Choices {
    session_choices(client, t, screen).0
}

// Only use the CLI's live footer for display. An apparent permission mode
// in an old message must never become a permission grant at relaunch.
fn claude_footer(c: &mut Choices, screen: &str, footer: &str) -> Option<stoat_herdr::Permission> {
    use stoat_herdr::Permission;
    let mut lines = screen.trim_end().lines().rev();
    if lines
        .by_ref()
        .take(7)
        .any(|s| s.trim_start().starts_with("────────"))
        && lines
            .by_ref()
            .take(20)
            .any(|s| s.trim_start().starts_with("────────"))
        && let Some(status) = lines
            .next()
            .and_then(|s| s.trim().strip_suffix(" · /effort"))
        && let Some(level) = status.split_whitespace().last()
        && c.current()
            .is_some_and(|m| m.efforts.iter().any(|e| e == level))
    {
        c.effort = level.to_string();
    }
    let (mode, _) = footer.split_once(" (shift+tab to cycle)")?;
    match mode.trim_start_matches(|c: char| !c.is_alphabetic()) {
        "auto mode on" => Some(Permission::Auto),
        "plan mode on" => Some(Permission::Plan),
        "manual mode on" => Some(Permission::Manual),
        "accept edits on" => Some(Permission::AcceptEdits),
        "bypass permissions on" => Some(Permission::Bypass),
        _ => None,
    }
}

pub fn session_choices(
    client: &Client,
    t: &Terminal,
    screen: &str,
) -> (Choices, Option<stoat_herdr::Permission>) {
    if t.address.contains('/')
        || !t.labels.contains_key("stoat-log")
        || t.agent.as_ref() != t.labels.get("stoat-agent")
    {
        return Default::default();
    }
    static CACHE: Mutex<Vec<(String, Instant, Choices)>> = Mutex::new(Vec::new());
    let Some(agent) = t.agent.as_deref() else {
        return Default::default();
    };
    let cached = CACHE
        .lock()
        .unwrap()
        .iter()
        .find(|(kind, time, _)| kind == agent && time.elapsed() < Duration::from_secs(30))
        .map(|v| v.2.clone());
    let mut c = cached.unwrap_or_else(|| {
        let c = match agent {
            "codex" => codex(),
            "claude" => claude(),
            "pi" => pi(client),
            _ => Choices::default(),
        };
        let mut cache = CACHE.lock().unwrap();
        cache.retain(|v| v.0 != agent);
        cache.push((agent.into(), Instant::now(), c.clone()));
        c
    });
    if let Some(id) = t.labels.get("stoat-model").filter(|id| !id.is_empty()) {
        c.model.clone_from(id);
        c.effort = t.labels.get("stoat-effort").cloned().unwrap_or_default();
    }
    let (actual, effort, permission) = t.recent_settings();
    if let Some(id) = actual.filter(|id| c.models.iter().any(|m| &m.id == id)) {
        c.model = id
    }
    if let Some(e) = effort {
        c.effort = e
    }
    if c.model.is_empty() {
        c.model = c.models.first().map(|m| m.id.clone()).unwrap_or_default()
    }
    if let Some(m) = c.current() {
        if !m.efforts.contains(&c.effort) {
            c.effort = m.default_effort.clone()
        }
    } else {
        c.effort.clear()
    }
    let mut mode = permission.or_else(|| t.permission_override());
    if let Some(edit) = t.editor(screen) {
        if agent == "claude" {
            mode = claude_footer(&mut c, screen, edit.footer).or(mode);
        } else {
            apply_footer(&mut c, agent, edit.footer);
        }
    }
    (c, mode)
}

pub fn configure(client: &Client, t: &Terminal, model: &str, effort: &str) -> Result<(), String> {
    let options = choices(client, t);
    if !options.allows(model, effort) {
        return Err("Unsupported model or reasoning effort".into());
    }
    if model == options.model && effort == options.effort {
        return Ok(());
    }
    client.configure(t, model, effort)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_settings_override_previous_turn_without_guessing() {
        let mut c = Choices {
            models: vec![
                item("gpt-6.2-astra", "GPT-6.2-Astra", &["high", "xhigh"], "high"),
                item("ai/group/wb", "ai/group/wb", &["high"], "high"),
            ],
            ..Default::default()
        };
        apply_footer(&mut c, "codex", "GPT-6.2 Astra xhigh · ~/path · Say hi");
        assert_eq!((&*c.model, &*c.effort), ("gpt-6.2-astra", "xhigh"));
        apply_footer(&mut c, "codex", "GPT-6.2 Astra invalid · ~");
        assert_eq!(c.effort, "xhigh");
        apply_footer(&mut c, "pi", "0% (ai) group/wb • high");
        assert_eq!((&*c.model, &*c.effort), ("ai/group/wb", "high"));
    }

    #[test]
    fn claude_live_footer_matches_model_menu() {
        let mut c = Choices {
            models: vec![item("haiku", "haiku", &["medium", "high"], "high")],
            model: "haiku".into(),
            effort: "high".into(),
        };
        let footer = "⏵⏵ auto mode on (shift+tab to cycle) · ← for agents";
        let screen = format!("◐ medium · /effort\n────────\n❯ \n────────\n{footer}");
        assert_eq!(
            claude_footer(&mut c, &screen, footer),
            Some(stoat_herdr::Permission::Auto)
        );
        assert_eq!(c.effort, "medium");
    }

    #[test]
    fn only_offer_supported_reasoning_levels() {
        let a = item("a", "A", &["low", "medium"], "high");
        assert_eq!(a.default_effort, "low");
        let choices = Choices {
            models: vec![a, item("b", "B", &[], "")],
            model: "a".into(),
            effort: "low".into(),
        };
        assert!(choices.allows("a", "medium"));
        assert!(choices.allows("b", ""));
        assert!(!choices.allows("a", ""));
        assert!(!choices.allows("b", "low"));
        assert!(!choices.allows("ghost", "medium"));
        assert!(!valid("--option"));
        assert!(!valid("one two"));
    }
}
