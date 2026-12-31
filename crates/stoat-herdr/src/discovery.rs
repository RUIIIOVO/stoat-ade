use crate::Client;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{collections::BTreeMap, env, path::PathBuf, process::Command};

pub const INVALID_SESSION: &str = "Choose a dedicated Herdr session name";
pub const INVALID_CORE_PATH: &str = "STOAT_HERDR_BIN must point to a Herdr Core executable";
pub const CORE_NOT_FOUND: &str =
    "Herdr Core not found. Install it from https://herdr.dev/core or set STOAT_HERDR_BIN.";

pub(crate) fn bridge(session: &str) -> Result<Command, String> {
    if session.is_empty()
        || session.eq_ignore_ascii_case("default")
        || !session
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(INVALID_SESSION.into());
    }
    let bin = if let Some(path) = env::var_os("STOAT_HERDR_BIN") {
        let path = PathBuf::from(path);
        if !path.is_absolute() || !path.is_file() {
            return Err(INVALID_CORE_PATH.into());
        }
        path
    } else {
        let mut dirs = Vec::new();
        if let Ok(path) = env::current_exe()
            && let Some(dir) = path.parent()
        {
            dirs.push(dir.to_owned());
            #[cfg(target_os = "macos")]
            if let Some(contents) = dir.parent() {
                dirs.push(contents.join("Helpers/Herdr Core.app/Contents/MacOS"));
            }
        }
        if let Some(path) = env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(path).join("Programs/herdr-core"));
        }
        if let Some(path) = env::var_os("HOME") {
            dirs.push(PathBuf::from(path).join(".local/bin"));
        }
        if let Some(paths) = env::var_os("PATH") {
            dirs.extend(env::split_paths(&paths).filter(|p| p.is_absolute()));
        }
        #[cfg(unix)]
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        let name = format!("herdr-core{}", env::consts::EXE_SUFFIX);
        dirs.iter()
            .map(|p| p.join(&name))
            .find(|p| p.is_file())
            .ok_or(CORE_NOT_FOUND)?
    };
    let mut command = Command::new(bin);
    // Core resolves its own current directory even for discovery commands.
    // Don't inherit a protected project directory or a removable volume.
    if let Some(dir) = std::env::home_dir().filter(|p| p.is_dir()) {
        command.current_dir(dir);
    }
    command
        .args(["connect", "--session", session])
        .env("HC_SESSION", session)
        .env_remove("HC_SOCKET")
        .env_remove("HC_TERMINAL_ID");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    Ok(command)
}

// Only built-in commands enter the probe or launch allowlist. Workspace
// preferences can reorder these IDs, but can never supply an executable.
pub const AGENT_IDS: &[&str] = &["codex", "claude", "pi"];

const UNIX_PROBE: &str = r#"for a in "$@"; do
    p=$(command -v "$a") || continue
    case "$p" in /*) printf '%s\t%s\n' "$a" "$p";; esac
done
exit 0"#;

const WINDOWS_PROBE: &str = r#"[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; foreach ($a in '@agents@') { $p = Get-Command -CommandType Application -Name $a -ErrorAction SilentlyContinue | Select-Object -First 1; if ($p) { Write-Output ($a + [char]9 + $p.Source) } }; exit 0"#;

impl Client {
    // Resolve on the destination machine. Only constant argv is probed, never user input.
    // Absolute executable names also bypass Herdr's same-name prompt templates.
    pub(crate) fn installed(&self, on: Option<&str>) -> Result<BTreeMap<String, String>, String> {
        let mut unix = vec!["sh", "-c", UNIX_PROBE, "stoat-discovery"];
        unix.extend_from_slice(AGENT_IDS);
        let script = WINDOWS_PROBE.replace("@agents@", &AGENT_IDS.join("','"));
        let windows = vec![
            "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ];
        let probes = if cfg!(windows) && on.is_none() {
            [windows, unix]
        } else {
            [unix, windows]
        };
        let mut last_error = "Unable to inspect executable search path".to_owned();
        for argv in probes {
            let result = match self.rpc("machine.exec", json!({"on":on,"argv":argv,"timeout":8})) {
                Ok(result) if result["code"] == 0 => result,
                Ok(_) => continue,
                Err(error) => {
                    last_error = error;
                    continue;
                }
            };
            let bytes = STANDARD
                .decode(result["stdout"].as_str().ok_or("Missing probe output")?)
                .map_err(|e| e.to_string())?;
            let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
            return Ok(text
                .lines()
                .filter_map(|line| {
                    let (name, path) = line.split_once('\t')?;
                    if !AGENT_IDS.contains(&name)
                        || !(path.starts_with('/') || path.as_bytes().get(1) == Some(&b':'))
                    {
                        return None;
                    }
                    Some((name.to_owned(), path.to_owned()))
                })
                .collect());
        }
        Err(last_error)
    }
}

impl Client {
    pub fn pi_models(&self) -> Result<String, String> {
        let path = self
            .installed(None)?
            .remove("pi")
            .ok_or("Pi not installed")?;
        let result = self.rpc(
            "machine.exec",
            json!({"argv":[path,"--list-models"],"timeout":6}),
        )?;
        let bytes = STANDARD
            .decode(result["stdout"].as_str().ok_or("Missing Pi catalogue")?)
            .map_err(|e| e.to_string())?;
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}
