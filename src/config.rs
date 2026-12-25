use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::models::{Playlist, ProviderConfig, Track};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedLibrary {
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub liked_tracks: Vec<Track>,
}

pub fn library_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("lumina-music").join("library.json")
}

pub fn load_library() -> SavedLibrary {
    if let Ok(text) = std::fs::read_to_string(library_path()) {
        serde_json::from_str::<SavedLibrary>(&text).unwrap_or_default()
    } else {
        SavedLibrary::default()
    }
}

pub fn save_library(lib: &SavedLibrary) -> Result<(), String> {
    let path = library_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed to create library dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(lib)
        .map_err(|e| format!("Failed to serialize library: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to write library: {e}"))
}

// Optional compile-time OAuth credentials set once by the app publisher/maintainer.
// When set at build time (e.g. via env vars in CI/release), end users never see
// any developer Client ID fields — only 1-click "Sign in with Spotify / Google".
const BUILTIN_SPOTIFY_CLIENT_ID: Option<&str> = option_env!("LUMINA_SPOTIFY_CLIENT_ID");
const BUILTIN_GOOGLE_CLIENT_ID: Option<&str> = option_env!("LUMINA_GOOGLE_CLIENT_ID");
const BUILTIN_GOOGLE_CLIENT_SECRET: Option<&str> = option_env!("LUMINA_GOOGLE_CLIENT_SECRET");

pub fn config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("lumina-music").join("config.json")
}

pub fn load_config() -> ProviderConfig {
    let mut cfg = if let Ok(text) = std::fs::read_to_string(config_path()) {
        serde_json::from_str::<ProviderConfig>(&text).unwrap_or_default()
    } else {
        ProviderConfig::default()
    };

    // Environment variables (runtime) fill in any blank fields
    if cfg.spotify_client_id.trim().is_empty() {
        if let Ok(v) = std::env::var("SPOTIFY_CLIENT_ID") {
            cfg.spotify_client_id = v;
        }
    }
    if cfg.spotify_access_token.trim().is_empty() {
        if let Ok(v) = std::env::var("SPOTIFY_ACCESS_TOKEN") {
            cfg.spotify_access_token = v;
        }
    }
    if cfg.youtube_api_key.trim().is_empty() {
        if let Ok(v) = std::env::var("YOUTUBE_API_KEY") {
            cfg.youtube_api_key = v;
        }
    }
    if cfg.google_client_id.trim().is_empty() {
        if let Ok(v) = std::env::var("GOOGLE_CLIENT_ID") {
            cfg.google_client_id = v;
        }
    }
    if cfg.google_client_secret.trim().is_empty() {
        if let Ok(v) = std::env::var("GOOGLE_CLIENT_SECRET") {
            cfg.google_client_secret = v;
        }
    }

    // Compile-time built-in defaults (for zero-config end-user builds)
    if cfg.spotify_client_id.trim().is_empty() {
        if let Some(v) = BUILTIN_SPOTIFY_CLIENT_ID {
            cfg.spotify_client_id = v.to_string();
        }
    }
    if cfg.google_client_id.trim().is_empty() {
        if let Some(v) = BUILTIN_GOOGLE_CLIENT_ID {
            cfg.google_client_id = v.to_string();
        }
    }
    if cfg.google_client_secret.trim().is_empty() {
        if let Some(v) = BUILTIN_GOOGLE_CLIENT_SECRET {
            cfg.google_client_secret = v.to_string();
        }
    }

    cfg
}

pub fn save_config(cfg: &ProviderConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to write config: {e}"))
}
