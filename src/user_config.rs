use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GoogleConfig {
    #[serde(default)]
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleConfig {
    #[serde(default = "default_apple_mode")]
    pub mode: String, // "auto" | "server" | "native-macos"
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub key_id: String,
    #[serde(default)]
    pub private_key_path: String,
    #[serde(default)]
    pub token: String,
}

fn default_apple_mode() -> String {
    if cfg!(target_os = "macos") {
        "auto".to_string()
    } else {
        "server".to_string()
    }
}

impl Default for AppleConfig {
    fn default() -> Self {
        Self {
            mode: default_apple_mode(),
            team_id: String::new(),
            key_id: String::new(),
            private_key_path: String::new(),
            token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfig {
    #[serde(default)]
    pub setup_completed: bool,
    #[serde(default = "default_provider")]
    pub default_provider: String,
    #[serde(default = "default_units")]
    pub units: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub google: GoogleConfig,
    #[serde(default)]
    pub apple: AppleConfig,
}

fn default_provider() -> String {
    if cfg!(target_os = "macos") {
        "apple".to_string()
    } else {
        "osm".to_string()
    }
}

fn default_units() -> String {
    "auto".to_string()
}

fn default_theme() -> String {
    "dark".to_string()
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            setup_completed: false,
            default_provider: default_provider(),
            units: default_units(),
            theme: default_theme(),
            google: GoogleConfig::default(),
            apple: AppleConfig::default(),
        }
    }
}

pub fn config_path() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("mapscii-live").join("config.json");
        }
    }
    if cfg!(target_os = "windows") {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("mapscii-live")
            .join("config.json")
    } else {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
            .join("mapscii-live")
            .join("config.json")
    }
}

pub fn config_exists() -> bool {
    config_path().exists()
}

pub fn load_raw_config() -> UserConfig {
    let path = config_path();
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<UserConfig>(&text) {
            return cfg;
        }
    }
    UserConfig::default()
}

/// Load user config with environment variable overrides applied (without writing env secrets to disk).
pub fn load_user_config() -> UserConfig {
    let mut cfg = load_raw_config();

    if let Ok(v) = env::var("GOOGLE_MAPS_API_KEY") {
        if !v.trim().is_empty() {
            cfg.google.api_key = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("APPLE_MAPS_TOKEN") {
        if !v.trim().is_empty() {
            cfg.apple.token = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("APPLE_MAPS_TEAM_ID") {
        if !v.trim().is_empty() {
            cfg.apple.team_id = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("APPLE_MAPS_KEY_ID") {
        if !v.trim().is_empty() {
            cfg.apple.key_id = v.trim().to_string();
        }
    }
    if let Ok(v) = env::var("APPLE_MAPS_PRIVATE_KEY_PATH") {
        if !v.trim().is_empty() {
            cfg.apple.private_key_path = v.trim().to_string();
        }
    }

    cfg
}

pub fn save_user_config(cfg: &UserConfig) -> Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut to_save = cfg.clone();
    to_save.setup_completed = true;
    let json = serde_json::to_string_pretty(&to_save)? + "\n";
    fs::write(&path, json)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

pub fn mask_secret(secret: &str) -> String {
    let t = secret.trim();
    if t.is_empty() {
        return "(not set)".to_string();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 8 {
        return "****".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{}…{}", head, tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mask_secret() {
        assert_eq!(mask_secret(""), "(not set)");
        assert_eq!(mask_secret("short"), "****");
        assert_eq!(mask_secret("AIzaSyD-1234567890-ABCD"), "AIza…ABCD");
    }
}
