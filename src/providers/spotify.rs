use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::models::{
    MusicError, Playlist, ProviderKind, SpotifyAuthSession, SpotifyTokenBundle, Track,
};
use crate::providers::MusicProvider;

const SPOTIFY_API_BASE: &str = "https://api.spotify.com/v1";
const SPOTIFY_AUTH_BASE: &str = "https://accounts.spotify.com/authorize";
const SPOTIFY_TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
pub const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:8888/callback";

pub struct SpotifyProvider {
    client: Client,
    access_token: Option<String>,
}

impl SpotifyProvider {
    pub fn new(access_token: Option<String>) -> Self {
        Self {
            client: Client::new(),
            access_token: access_token.filter(|t| !t.trim().is_empty()),
        }
    }

    pub fn build_pkce_auth_session(client_id: &str) -> SpotifyAuthSession {
        let mut verifier_bytes = [0u8; 48];
        rand::thread_rng().fill_bytes(&mut verifier_bytes);
        let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);

        let mut hasher = Sha256::new();
        hasher.update(code_verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());

        let mut state_bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut state_bytes);
        let state = URL_SAFE_NO_PAD.encode(state_bytes);

        let scopes = [
            "user-read-private",
            "user-read-email",
            "user-library-read",
            "playlist-read-private",
            "playlist-read-collaborative",
            "user-read-playback-state",
            "user-modify-playback-state",
        ]
        .join(" ");

        let auth_url = format!(
            "{SPOTIFY_AUTH_BASE}?response_type=code&client_id={}&scope={}&redirect_uri={}&code_challenge_method=S256&code_challenge={}&state={}",
            urlencoding::encode(client_id.trim()),
            urlencoding::encode(&scopes),
            urlencoding::encode(DEFAULT_REDIRECT_URI),
            urlencoding::encode(&challenge),
            urlencoding::encode(&state),
        );

        SpotifyAuthSession {
            auth_url,
            code_verifier,
            state,
        }
    }

    /// Runs a one-shot local HTTP server on `127.0.0.1:8888/callback`, opens the user's
    /// browser to Spotify OAuth PKCE login, captures the auth code, and exchanges it for tokens.
    pub async fn run_pkce_login(client_id: String) -> Result<SpotifyTokenBundle, String> {
        let cid = client_id.trim().to_string();
        if cid.is_empty() {
            return Err("Enter your Spotify Client ID first".into());
        }

        let session = Self::build_pkce_auth_session(&cid);
        let listener = TcpListener::bind("127.0.0.1:8888")
            .await
            .map_err(|e| format!("Could not bind 127.0.0.1:8888: {e}"))?;

        open::that(&session.auth_url)
            .map_err(|e| format!("Could not open browser for Spotify login: {e}"))?;

        let (mut socket, _) = listener
            .accept()
            .await
            .map_err(|e| format!("Callback accept failed: {e}"))?;

        let mut buf = [0u8; 4096];
        let n = socket
            .read(&mut buf)
            .await
            .map_err(|e| format!("Callback read failed: {e}"))?;
        let req_str = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_str.lines().next().unwrap_or("");
        let code = extract_query_param(first_line, "code");
        let err_param = extract_query_param(first_line, "error");

        let (html_title, html_msg) = if code.is_some() {
            (
                "Connected to Lumina",
                "You can close this tab and return to Lumina Music.",
            )
        } else {
            (
                "Connection Failed",
                "Spotify did not return an authorization code.",
            )
        };

        let body = format!(
            "<!doctype html><html><body style='background:#090a0f;color:#f6f7fb;font-family:Segoe UI,sans-serif;display:flex;height:100vh;align-items:center;justify-content:center;margin:0'><div style='text-align:center'><h2>{html_title}</h2><p style='color:#9aa2b4'>{html_msg}</p></div></body></html>"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.flush().await;

        if let Some(err) = err_param {
            return Err(format!("Spotify auth cancelled: {err}"));
        }
        let auth_code = code.ok_or_else(|| "Missing OAuth code in callback".to_string())?;

        // Exchange PKCE authorization code for access_token & refresh_token
        let client = Client::new();
        let form = [
            ("grant_type", "authorization_code"),
            ("code", auth_code.as_str()),
            ("redirect_uri", DEFAULT_REDIRECT_URI),
            ("client_id", cid.as_str()),
            ("code_verifier", session.code_verifier.as_str()),
        ];

        let resp = client
            .post(SPOTIFY_TOKEN_URL)
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("Token request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let txt = resp.text().await.unwrap_or_default();
            return Err(format!("Token exchange HTTP {status}: {txt}"));
        }

        let token_data: SpotifyTokenResponse = resp
            .json()
            .await
            .map_err(|e| format!("Invalid token JSON: {e}"))?;

        let user_name = fetch_user_display_name(&client, &token_data.access_token)
            .await
            .unwrap_or_else(|_| "Spotify User".into());

        Ok(SpotifyTokenBundle {
            access_token: token_data.access_token,
            refresh_token: token_data.refresh_token,
            user_name,
        })
    }

    pub async fn fetch_user_playlists(&self) -> Result<Vec<Playlist>, String> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| "Spotify is not connected".to_string())?;

        let resp = self
            .client
            .get(format!("{SPOTIFY_API_BASE}/me/playlists?limit=50"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Playlists request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("Spotify playlists HTTP {status}: {body}"));
        }

        let page: SpotifyPlaylistsPage = resp
            .json()
            .await
            .map_err(|e| format!("Invalid playlists JSON: {e}"))?;

        let palette = [
            ([30, 215, 96], [22, 48, 36]),
            ([132, 94, 247], [38, 34, 78]),
            ([76, 132, 236], [24, 38, 72]),
            ([228, 76, 108], [68, 28, 52]),
            ([232, 122, 72], [78, 36, 42]),
            ([96, 156, 198], [28, 44, 62]),
        ];

        Ok(page
            .items
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let (ca, cb) = palette[i % palette.len()];
                let count = p.tracks.map(|t| t.total).unwrap_or(0);
                Playlist {
                    id: format!("sp-pl:{}", p.id),
                    name: p.name,
                    description: if p.description.trim().is_empty() {
                        format!("Spotify · {count} songs")
                    } else {
                        p.description
                    },
                    color_a: ca,
                    color_b: cb,
                    track_ids: Vec::new(),
                    spotify_id: Some(p.id),
                    youtube_id: None,
                    track_count: count,
                    tracks: Vec::new(),
                }
            })
            .collect())
    }

    pub async fn fetch_playlist_tracks(&self, spotify_playlist_id: &str) -> Result<Vec<Track>, String> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| "Spotify is not connected".to_string())?;

        let url = format!(
            "{SPOTIFY_API_BASE}/playlists/{}/tracks?limit=50",
            urlencoding::encode(spotify_playlist_id)
        );
        let resp = self
            .client
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Playlist tracks request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("Playlist tracks HTTP {status}: {body}"));
        }

        let page: SpotifyPlaylistItemsPage = resp
            .json()
            .await
            .map_err(|e| format!("Invalid playlist tracks JSON: {e}"))?;

        Ok(page
            .items
            .into_iter()
            .filter_map(|entry| entry.track.map(map_spotify_track))
            .collect())
    }

    pub async fn fetch_liked_tracks(&self) -> Result<Vec<Track>, String> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| "Spotify is not connected".to_string())?;

        let resp = self
            .client
            .get(format!("{SPOTIFY_API_BASE}/me/tracks?limit=50"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Liked tracks request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("Liked tracks HTTP {status}: {body}"));
        }

        let page: SpotifySavedTracksPage = resp
            .json()
            .await
            .map_err(|e| format!("Invalid liked tracks JSON: {e}"))?;

        Ok(page
            .items
            .into_iter()
            .map(|entry| map_spotify_track(entry.track))
            .collect())
    }

    /// Imports ANY public Spotify playlist directly from its public embed page —
    /// requires ZERO Spotify Premium and ZERO Developer API keys!
    pub async fn import_public_playlist(url_or_id: &str) -> Result<Playlist, String> {
        let playlist_id = extract_spotify_playlist_id(url_or_id)
            .ok_or_else(|| "Paste a valid Spotify playlist link (open.spotify.com/playlist/...)".to_string())?;

        let embed_url = format!("https://open.spotify.com/embed/playlist/{playlist_id}");
        let client = Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36")
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))?;

        let html = client
            .get(&embed_url)
            .send()
            .await
            .map_err(|e| format!("Could not load Spotify playlist: {e}"))?
            .text()
            .await
            .map_err(|e| format!("Could not read playlist HTML: {e}"))?;

        let marker = r#"<script id="__NEXT_DATA__" type="application/json">"#;
        let start = html
            .find(marker)
            .map(|i| i + marker.len())
            .ok_or_else(|| "Playlist data not found (make sure the playlist is Public)".to_string())?;
        let end = html[start..]
            .find("</script>")
            .map(|i| start + i)
            .ok_or_else(|| "Malformed Spotify embed page".to_string())?;

        let json: serde_json::Value = serde_json::from_str(&html[start..end])
            .map_err(|e| format!("Could not parse playlist JSON: {e}"))?;

        let entity = json
            .pointer("/props/pageProps/state/data/entity")
            .ok_or_else(|| "Spotify playlist entity missing (make sure it is Public)".to_string())?;

        let name = entity
            .get("name")
            .or_else(|| entity.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or("Imported Spotify Playlist")
            .to_string();

        let track_list = entity
            .get("trackList")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "No tracks found in playlist".to_string())?;

        let tracks: Vec<Track> = track_list
            .iter()
            .filter_map(|item| {
                let title = item.get("title")?.as_str()?.to_string();
                let artist = item
                    .get("subtitle")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown Artist")
                    .replace('\u{00a0}', " ")
                    .to_string();
                let duration_ms = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(210_000);
                let uri = item.get("uri").and_then(|v| v.as_str()).unwrap_or("");
                let ext_id = uri
                    .rsplit(':')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("imported")
                    .to_string();
                let preview_url = item
                    .pointer("/audioPreview/url")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                Some(Track {
                    id: format!("sp:{ext_id}"),
                    provider: ProviderKind::Spotify,
                    external_id: ext_id.clone(),
                    title,
                    artist,
                    album: name.clone(),
                    duration_secs: (duration_ms / 1000) as u32,
                    accent_rgb: [30, 215, 96],
                    secondary_rgb: [28, 62, 54],
                    external_url: format!("https://open.spotify.com/track/{ext_id}"),
                    preview_url,
                    explicit: item
                        .get("isExplicit")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                })
            })
            .collect();

        let count = tracks.len();
        Ok(Playlist {
            id: format!("sp-imp:{playlist_id}"),
            name,
            description: format!("Imported from Spotify · {count} songs (No Premium needed)"),
            color_a: [30, 215, 96],
            color_b: [22, 48, 36],
            track_ids: tracks.iter().map(|t| t.id.clone()).collect(),
            spotify_id: None,
            youtube_id: None,
            track_count: count,
            tracks,
        })
    }
}

fn extract_spotify_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(after) = trimmed.split("playlist/").nth(1) {
        let id = after
            .split(['?', '/', '&', '#'])
            .next()
            .unwrap_or("")
            .trim();
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some(after) = trimmed.strip_prefix("spotify:playlist:") {
        let id = after.trim();
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    // Raw playlist ID (alphanumeric, ~22 chars)
    if trimmed.len() >= 16 && trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Some(trimmed.to_string());
    }
    None
}

async fn fetch_user_display_name(client: &Client, token: &str) -> Result<String, reqwest::Error> {
    #[derive(Deserialize)]
    struct Me {
        display_name: Option<String>,
        id: String,
    }
    let me: Me = client
        .get(format!("{SPOTIFY_API_BASE}/me"))
        .bearer_auth(token)
        .send()
        .await?
        .json()
        .await?;
    Ok(me.display_name.unwrap_or(me.id))
}

fn extract_query_param(request_line: &str, key: &str) -> Option<String> {
    let path = request_line.split_whitespace().nth(1)?;
    let query = path.split('?').nth(1)?;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        let k = parts.next()?;
        let v = parts.next().unwrap_or("");
        if k == key {
            return Some(urlencoding::decode(v).ok()?.into_owned());
        }
    }
    None
}

fn map_spotify_track(item: SpotifyTrackItem) -> Track {
    let artist = item
        .artists
        .into_iter()
        .map(|a| a.name)
        .collect::<Vec<_>>()
        .join(", ");

    let id = item.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let external_url = item
        .external_urls
        .and_then(|u| u.spotify)
        .unwrap_or_else(|| format!("https://open.spotify.com/track/{id}"));

    Track {
        id: format!("sp:{id}"),
        provider: ProviderKind::Spotify,
        external_id: id,
        title: item.name,
        artist,
        album: item.album.name,
        duration_secs: item.duration_ms / 1000,
        accent_rgb: [30, 215, 96],
        secondary_rgb: [28, 62, 54],
        external_url,
        preview_url: item.preview_url,
        explicit: item.explicit,
    }
}

#[derive(Deserialize)]
struct SpotifyTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistsPage {
    items: Vec<SpotifyPlaylistItem>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistItem {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    tracks: Option<SpotifyTracksCount>,
}

#[derive(Deserialize)]
struct SpotifyTracksCount {
    total: usize,
}

#[derive(Deserialize)]
struct SpotifyPlaylistItemsPage {
    items: Vec<SpotifyPlaylistTrackWrapper>,
}

#[derive(Deserialize)]
struct SpotifyPlaylistTrackWrapper {
    track: Option<SpotifyTrackItem>,
}

#[derive(Deserialize)]
struct SpotifySavedTracksPage {
    items: Vec<SpotifySavedTrackWrapper>,
}

#[derive(Deserialize)]
struct SpotifySavedTrackWrapper {
    track: SpotifyTrackItem,
}

#[derive(Deserialize)]
struct SpotifySearchResponse {
    tracks: Option<SpotifyTrackPage>,
}

#[derive(Deserialize)]
struct SpotifyTrackPage {
    items: Vec<SpotifyTrackItem>,
}

#[derive(Deserialize)]
struct SpotifyTrackItem {
    id: Option<String>,
    name: String,
    duration_ms: u32,
    #[serde(default)]
    explicit: bool,
    preview_url: Option<String>,
    external_urls: Option<SpotifyExternalUrls>,
    artists: Vec<SpotifyArtist>,
    album: SpotifyAlbum,
}

#[derive(Deserialize)]
struct SpotifyExternalUrls {
    spotify: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyArtist {
    name: String,
}

#[derive(Deserialize)]
struct SpotifyAlbum {
    name: String,
}

#[async_trait]
impl MusicProvider for SpotifyProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Spotify
    }

    fn is_configured(&self) -> bool {
        self.access_token.is_some()
    }

    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>, MusicError> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| MusicError::NotConfigured("Spotify access token".into()))?;

        let url = format!(
            "{SPOTIFY_API_BASE}/search?q={}&type=track&limit={}",
            urlencoding::encode(query),
            limit.clamp(1, 25)
        );

        let resp = self.client.get(url).bearer_auth(token).send().await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(MusicError::Api {
                provider: "Spotify".into(),
                message: format!("HTTP {status}: {body}"),
            });
        }

        let payload: SpotifySearchResponse = resp.json().await?;
        let items = payload.tracks.map(|p| p.items).unwrap_or_default();

        Ok(items.into_iter().map(map_spotify_track).collect())
    }
}
