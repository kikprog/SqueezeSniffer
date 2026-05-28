//! Portable recent-files list, stored as JSON beside the executable.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub recent: Vec<String>,
    /// "system" (default / empty), "light", or "dark".
    #[serde(default)]
    pub theme: String,
}

fn config_path() -> PathBuf {
    let mut dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    dir.push("squeezesniffer_recent.json");
    dir
}

pub fn load() -> Config {
    std::fs::read_to_string(config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &Config) {
    if let Ok(s) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(config_path(), s);
    }
}

pub fn add_recent(cfg: &mut Config, path: &str) {
    cfg.recent.retain(|p| p != path);
    cfg.recent.insert(0, path.to_string());
    cfg.recent.truncate(10);
}
