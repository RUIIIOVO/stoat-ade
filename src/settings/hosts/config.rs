//! Enumerate literal aliases only. OpenSSH applies HostName, User, Port,
//! IdentityFile and ProxyJump itself when the user chooses an alias.
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Catalog {
    pub aliases: Vec<String>,
    pub unreadable: bool,
    visited: HashSet<PathBuf>,
    seen: HashSet<String>,
}

impl Catalog {
    pub fn load() -> Self {
        let mut catalog = Self::default();
        if let Some(home) = std::env::home_dir() {
            let path = home.join(".ssh/config");
            if path.exists() {
                catalog.read(&home, &path, 0);
            }
        }
        catalog
    }

    fn read(&mut self, home: &Path, path: &Path, depth: usize) {
        if depth > 16 || self.visited.len() >= 128 {
            self.unreadable = true;
            return;
        }
        let Ok(path) = path.canonicalize() else {
            self.unreadable = true;
            return;
        };
        if !self.visited.insert(path.clone()) {
            return;
        }
        if !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 2 * 1024 * 1024)
        {
            self.unreadable = true;
            return;
        }
        let Ok(text) = fs::read_to_string(path) else {
            self.unreadable = true;
            return;
        };
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, rest)) = line
                .trim()
                .split_once(|c: char| c.is_ascii_whitespace() || c == '=')
            else {
                continue;
            };
            let include = key.eq_ignore_ascii_case("include");
            if !include && !key.eq_ignore_ascii_case("host") {
                continue;
            }
            let rest = rest.trim_start().trim_start_matches('=').trim_start();
            for word in shlex::Shlex::new(rest) {
                if include {
                    let file = word
                        .strip_prefix("~/")
                        .map(|s| home.join(s))
                        .unwrap_or_else(|| home.join(".ssh").join(&word));
                    if !word.contains(['*', '?', '[']) {
                        self.read(home, &file, depth + 1);
                        continue;
                    }
                    if let Some(pattern) = file.to_str()
                        && let Ok(files) = glob::glob(pattern)
                    {
                        for file in files.flatten().take(128) {
                            self.read(home, &file, depth + 1);
                        }
                    }
                } else if !word.contains(['*', '?', '!', '@'])
                    && super::valid_target(&word)
                    && self.seen.insert(word.to_ascii_lowercase())
                {
                    self.aliases.push(word);
                }
            }
        }
    }
}
