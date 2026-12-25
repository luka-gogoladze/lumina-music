use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderKind {
    Spotify,
    YouTubeMusic,
}

impl ProviderKind {
    pub fn label(&self) -> &'static str {
        match self {
            ProviderKind::Spotify => "Spotify",
            ProviderKind::YouTubeMusic => "YT Music",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub provider: ProviderKind,
    pub external_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_secs: u32,
    pub accent_rgb: [u8; 3],
    pub secondary_rgb: [u8; 3],
    pub external_url: String,
    #[serde(default)]
    pub preview_url: Option<String>,
    pub explicit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub description: String,
    pub color_a: [u8; 3],
    pub color_b: [u8; 3],
    pub track_ids: Vec<String>,
    #[serde(default)]
    pub spotify_id: Option<String>,
    #[serde(default)]
    pub youtube_id: Option<String>,
    #[serde(default)]
    pub track_count: usize,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub spotify_client_id: String,
    #[serde(default)]
    pub spotify_access_token: String,
    #[serde(default)]
    pub spotify_refresh_token: String,
    #[serde(default)]
    pub spotify_user_name: String,
    #[serde(default)]
    pub google_client_id: String,
    #[serde(default)]
    pub google_client_secret: String,
    #[serde(default)]
    pub google_access_token: String,
    #[serde(default)]
    pub google_refresh_token: String,
    #[serde(default)]
    pub google_user_name: String,
    #[serde(default)]
    pub youtube_api_key: String,
    #[serde(default)]
    pub demo_mode: bool,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            spotify_client_id: String::new(),
            spotify_access_token: String::new(),
            spotify_refresh_token: String::new(),
            spotify_user_name: String::new(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            google_access_token: String::new(),
            google_refresh_token: String::new(),
            google_user_name: String::new(),
            youtube_api_key: String::new(),
            demo_mode: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpotifyAuthSession {
    pub auth_url: String,
    pub code_verifier: String,
    #[allow(dead_code)]
    pub state: String,
}

#[derive(Debug, Clone)]
pub struct SpotifyTokenBundle {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub user_name: String,
}

#[derive(Debug, Clone)]
pub struct GoogleTokenBundle {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub user_name: String,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub tracks: Vec<Track>,
    pub spotify_count: usize,
    pub yt_count: usize,
    pub status_note: String,
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    SearchFinished(SearchResult),
    SpotifyConnected(Result<SpotifyTokenBundle, String>),
    SpotifyPlaylistsLoaded(Result<Vec<Playlist>, String>),
    SpotifyPlaylistTracksLoaded {
        playlist_id: String,
        result: Result<Vec<Track>, String>,
    },
    SpotifyLikedLoaded(Result<Vec<Track>, String>),
    SpotifyPublicPlaylistImported(Result<Playlist, String>),
    GoogleConnected(Result<GoogleTokenBundle, String>),
    YouTubePlaylistsLoaded(Result<Vec<Playlist>, String>),
    YouTubePlaylistTracksLoaded {
        playlist_id: String,
        result: Result<Vec<Track>, String>,
    },
    YouTubeLikedLoaded(Result<Vec<Track>, String>),
    AudioReady {
        track_id: String,
        bytes: Vec<u8>,
        source_label: String,
    },
    AudioFailed {
        track_id: String,
        reason: String,
    },
    #[allow(dead_code)]
    Toast(String),
}

#[derive(Debug, Error)]
pub enum MusicError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Provider not configured: {0}")]
    NotConfigured(String),
    #[error("API error ({provider}): {message}")]
    Api { provider: String, message: String },
}
