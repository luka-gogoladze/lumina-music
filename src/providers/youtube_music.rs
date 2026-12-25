use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::models::{GoogleTokenBundle, MusicError, Playlist, ProviderKind, Track};
use crate::providers::MusicProvider;

const YT_API_BASE: &str = "https://www.googleapis.com/youtube/v3";
const YTM_INNERTUBE_SEARCH: &str =
    "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const GOOGLE_REDIRECT_URI: &str = "http://127.0.0.1:8889/callback";

pub struct YouTubeMusicProvider {
    client: Client,
    api_key: Option<String>,
    access_token: Option<String>,
}

impl YouTubeMusicProvider {
    pub fn new(api_key: Option<String>) -> Self {
        Self::with_auth(api_key, None)
    }

    pub fn with_auth(api_key: Option<String>, access_token: Option<String>) -> Self {
        let client = Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36")
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            access_token: access_token.filter(|t| !t.trim().is_empty()),
        }
    }

    /// Runs a one-shot local HTTP server on `127.0.0.1:8889/callback`, opens Google OAuth 2.0
    /// PKCE login in the browser, exchanges the code for tokens, and loads the YouTube channel name.
    pub async fn run_google_pkce_login(
        client_id: String,
        client_secret: String,
    ) -> Result<GoogleTokenBundle, String> {
        let cid = client_id.trim().to_string();
        if cid.is_empty() {
            return Err("Enter your Google OAuth Client ID first".into());
        }

        let mut verifier_bytes = [0u8; 48];
        rand::thread_rng().fill_bytes(&mut verifier_bytes);
        let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);

        let mut hasher = Sha256::new();
        hasher.update(code_verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());

        let mut state_bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut state_bytes);
        let state = URL_SAFE_NO_PAD.encode(state_bytes);

        let scope = "https://www.googleapis.com/auth/youtube.readonly";
        let auth_url = format!(
            "{GOOGLE_AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&code_challenge={}&code_challenge_method=S256&state={}",
            urlencoding::encode(&cid),
            urlencoding::encode(GOOGLE_REDIRECT_URI),
            urlencoding::encode(scope),
            urlencoding::encode(&challenge),
            urlencoding::encode(&state),
        );

        let listener = TcpListener::bind("127.0.0.1:8889")
            .await
            .map_err(|e| format!("Could not bind 127.0.0.1:8889: {e}"))?;

        open::that(&auth_url)
            .map_err(|e| format!("Could not open browser for Google login: {e}"))?;

        let (mut socket, _) = listener
            .accept()
            .await
            .map_err(|e| format!("Google callback accept failed: {e}"))?;

        let mut buf = [0u8; 4096];
        let n = socket
            .read(&mut buf)
            .await
            .map_err(|e| format!("Google callback read failed: {e}"))?;
        let req_str = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_str.lines().next().unwrap_or("");
        let code = extract_query_param(first_line, "code");
        let err_param = extract_query_param(first_line, "error");

        let (html_title, html_msg) = if code.is_some() {
            (
                "YouTube Music Connected",
                "You can close this tab and return to Lumina Music.",
            )
        } else {
            (
                "Connection Failed",
                "Google did not return an authorization code.",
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
            return Err(format!("Google auth cancelled: {err}"));
        }
        let auth_code = code.ok_or_else(|| "Missing OAuth code in Google callback".to_string())?;

        let client = Client::new();
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", auth_code.as_str()),
            ("redirect_uri", GOOGLE_REDIRECT_URI),
            ("client_id", cid.as_str()),
            ("code_verifier", code_verifier.as_str()),
        ];
        let secret_trimmed = client_secret.trim();
        if !secret_trimmed.is_empty() {
            form.push(("client_secret", secret_trimmed));
        }

        let resp = client
            .post(GOOGLE_TOKEN_URL)
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("Google token request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let txt = resp.text().await.unwrap_or_default();
            return Err(format!("Google token HTTP {status}: {txt}"));
        }

        let token_data: GoogleTokenResponse = resp
            .json()
            .await
            .map_err(|e| format!("Invalid Google token JSON: {e}"))?;

        let user_name = fetch_channel_title(&client, &token_data.access_token)
            .await
            .unwrap_or_else(|_| "Google User".into());

        Ok(GoogleTokenBundle {
            access_token: token_data.access_token,
            refresh_token: token_data.refresh_token,
            user_name,
        })
    }

    pub async fn fetch_user_playlists(&self) -> Result<Vec<Playlist>, String> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| "YouTube Music account is not connected".to_string())?;

        let resp = self
            .client
            .get(format!(
                "{YT_API_BASE}/playlists?part=snippet,contentDetails&mine=true&maxResults=50"
            ))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("YouTube playlists request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("YouTube playlists HTTP {status}: {body}"));
        }

        let page: YtPlaylistsPage = resp
            .json()
            .await
            .map_err(|e| format!("Invalid YouTube playlists JSON: {e}"))?;

        let palette = [
            ([255, 72, 104], [62, 24, 46]),
            ([232, 122, 72], [72, 34, 42]),
            ([196, 84, 126], [52, 30, 68]),
            ([132, 94, 247], [38, 30, 74]),
        ];

        Ok(page
            .items
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let (ca, cb) = palette[i % palette.len()];
                let count = p.content_details.map(|c| c.item_count).unwrap_or(0);
                Playlist {
                    id: format!("yt-pl:{}", p.id),
                    name: html_unescape(&p.snippet.title),
                    description: if p.snippet.description.trim().is_empty() {
                        format!("YT Music · {count} items")
                    } else {
                        html_unescape(&p.snippet.description)
                    },
                    color_a: ca,
                    color_b: cb,
                    track_ids: Vec::new(),
                    spotify_id: None,
                    youtube_id: Some(p.id),
                    track_count: count,
                    tracks: Vec::new(),
                }
            })
            .collect())
    }

    pub async fn fetch_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| "YouTube Music account is not connected".to_string())?;

        let url = format!(
            "{YT_API_BASE}/playlistItems?part=snippet,contentDetails&playlistId={}&maxResults=50",
            urlencoding::encode(playlist_id)
        );

        let resp = self
            .client
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("YouTube playlist items failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("YouTube playlist items HTTP {status}: {body}"));
        }

        let page: YtPlaylistItemsPage = resp
            .json()
            .await
            .map_err(|e| format!("Invalid YouTube playlistItems JSON: {e}"))?;

        Ok(page
            .items
            .into_iter()
            .filter_map(|item| {
                let vid = item.content_details.video_id?;
                let title = html_unescape(&item.snippet.title);
                if title == "Deleted video" || title == "Private video" {
                    return None;
                }
                let artist = item
                    .snippet
                    .video_owner_channel_title
                    .unwrap_or_else(|| item.snippet.channel_title.clone())
                    .trim_end_matches(" - Topic")
                    .to_string();

                Some(Track {
                    id: format!("yt:{vid}"),
                    provider: ProviderKind::YouTubeMusic,
                    external_id: vid.clone(),
                    title,
                    artist: html_unescape(&artist),
                    album: "YouTube Music".into(),
                    duration_secs: 224,
                    accent_rgb: [228, 76, 108],
                    secondary_rgb: [72, 34, 68],
                    external_url: format!("https://music.youtube.com/watch?v={vid}"),
                    preview_url: None,
                    explicit: false,
                })
            })
            .collect())
    }

    pub async fn fetch_liked_tracks(&self) -> Result<Vec<Track>, String> {
        // "LL" is the standard YouTube Liked Videos/Music playlist ID for the signed-in user
        self.fetch_playlist_tracks("LL").await
    }

    /// Searches YouTube Music directly via the public InnerTube API — works immediately
    /// with ZERO Google Cloud API keys!
    async fn search_innertube(&self, query: &str, limit: usize) -> Result<Vec<Track>, MusicError> {
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20240601.01.00",
                    "hl": "en",
                    "gl": "US"
                }
            },
            "query": query,
            "params": "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"
        });

        let resp = self
            .client
            .post(YTM_INNERTUBE_SEARCH)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(MusicError::Api {
                provider: "YouTube Music InnerTube".into(),
                message: format!("HTTP {status}: {text}"),
            });
        }

        let json: Value = resp.json().await?;
        let mut tracks = Vec::new();
        collect_innertube_tracks(&json, &mut tracks, limit);
        Ok(tracks)
    }

    async fn search_data_api(
        &self,
        key: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<Track>, MusicError> {
        let url = format!(
            "{YT_API_BASE}/search?part=snippet&type=video&videoCategoryId=10&maxResults={}&q={}&key={}",
            limit.clamp(1, 25),
            urlencoding::encode(query),
            urlencoding::encode(key),
        );

        let resp = self.client.get(url).send().await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(MusicError::Api {
                provider: "YouTube Music".into(),
                message: format!("HTTP {status}: {body}"),
            });
        }

        let payload: YtSearchResponse = resp.json().await?;

        Ok(payload
            .items
            .into_iter()
            .filter_map(|item| {
                let video_id = item.id.video_id?;
                let artist = item
                    .snippet
                    .channel_title
                    .trim_end_matches(" - Topic")
                    .to_string();

                Some(Track {
                    id: format!("yt:{video_id}"),
                    provider: ProviderKind::YouTubeMusic,
                    external_id: video_id.clone(),
                    title: html_unescape(&item.snippet.title),
                    artist: html_unescape(&artist),
                    album: "YouTube Music".into(),
                    duration_secs: 224,
                    accent_rgb: [228, 76, 108],
                    secondary_rgb: [72, 34, 68],
                    external_url: format!("https://music.youtube.com/watch?v={video_id}"),
                    preview_url: None,
                    explicit: false,
                })
            })
            .collect())
    }
}

async fn fetch_channel_title(client: &Client, token: &str) -> Result<String, reqwest::Error> {
    #[derive(Deserialize)]
    struct ChannelsResp {
        items: Vec<ChannelItem>,
    }
    #[derive(Deserialize)]
    struct ChannelItem {
        snippet: ChannelSnippet,
    }
    #[derive(Deserialize)]
    struct ChannelSnippet {
        title: String,
    }

    let resp: ChannelsResp = client
        .get(format!("{YT_API_BASE}/channels?part=snippet&mine=true"))
        .bearer_auth(token)
        .send()
        .await?
        .json()
        .await?;

    Ok(resp
        .items
        .into_iter()
        .next()
        .map(|c| c.snippet.title)
        .unwrap_or_else(|| "Google User".into()))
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

fn collect_innertube_tracks(value: &Value, out: &mut Vec<Track>, limit: usize) {
    if out.len() >= limit {
        return;
    }

    match value {
        Value::Object(map) => {
            if let Some(item) = map.get("musicResponsiveListItemRenderer") {
                if let Some(track) = parse_responsive_item(item) {
                    if !out.iter().any(|t| t.external_id == track.external_id) {
                        out.push(track);
                    }
                }
                if out.len() >= limit {
                    return;
                }
            }
            for v in map.values() {
                collect_innertube_tracks(v, out, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_innertube_tracks(v, out, limit);
                if out.len() >= limit {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn parse_responsive_item(item: &Value) -> Option<Track> {
    let video_id = item
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            item.pointer(
                "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
            )
        })
        .and_then(|v| v.as_str())?
        .to_string();

    let flex = item.get("flexColumns")?.as_array()?;
    let title = flex
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(|r| r.as_array())
        .and_then(|arr| arr.first())
        .and_then(|r| r.get("text"))
        .and_then(|t| t.as_str())?
        .to_string();

    let mut artist = "YouTube Music".to_string();
    let mut album = "Single".to_string();
    let mut duration_secs = 215_u32;

    if let Some(runs) = flex
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(|r| r.as_array())
    {
        let texts: Vec<&str> = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .filter(|t| *t != " • " && *t != " & " && *t != ", ")
            .collect();

        if let Some(first) = texts.first() {
            artist = (*first).to_string();
        }
        if let Some(second) = texts.get(1) {
            if let Some(secs) = parse_duration(second) {
                duration_secs = secs;
            } else {
                album = (*second).to_string();
            }
        }
        if let Some(last) = texts.last() {
            if let Some(secs) = parse_duration(last) {
                duration_secs = secs;
            }
        }
    }

    Some(Track {
        id: format!("yt:{video_id}"),
        provider: ProviderKind::YouTubeMusic,
        external_id: video_id.clone(),
        title,
        artist,
        album,
        duration_secs,
        accent_rgb: [228, 76, 108],
        secondary_rgb: [72, 34, 68],
        external_url: format!("https://music.youtube.com/watch?v={video_id}"),
        preview_url: None,
        explicit: false,
    })
}

fn parse_duration(s: &str) -> Option<u32> {
    let trimmed = s.trim();
    if !trimmed.contains(':') {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].parse::<u32>().ok()?;
            let sec = parts[1].parse::<u32>().ok()?;
            Some(m * 60 + sec)
        }
        3 => {
            let h = parts[0].parse::<u32>().ok()?;
            let m = parts[1].parse::<u32>().ok()?;
            let sec = parts[2].parse::<u32>().ok()?;
            Some(h * 3600 + m * 60 + sec)
        }
        _ => None,
    }
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[derive(Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtPlaylistsPage {
    items: Vec<YtPlaylistItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtPlaylistItem {
    id: String,
    snippet: YtPlaylistSnippet,
    content_details: Option<YtPlaylistContentDetails>,
}

#[derive(Deserialize)]
struct YtPlaylistSnippet {
    title: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtPlaylistContentDetails {
    item_count: usize,
}

#[derive(Deserialize)]
struct YtPlaylistItemsPage {
    items: Vec<YtPlaylistEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtPlaylistEntry {
    snippet: YtEntrySnippet,
    content_details: YtEntryContentDetails,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtEntrySnippet {
    title: String,
    channel_title: String,
    video_owner_channel_title: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtEntryContentDetails {
    video_id: Option<String>,
}

#[derive(Deserialize)]
struct YtSearchResponse {
    items: Vec<YtSearchItem>,
}

#[derive(Deserialize)]
struct YtSearchItem {
    id: YtVideoId,
    snippet: YtSnippet,
}

#[derive(Deserialize)]
struct YtVideoId {
    #[serde(rename = "videoId")]
    video_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YtSnippet {
    title: String,
    channel_title: String,
}

#[async_trait]
impl MusicProvider for YouTubeMusicProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::YouTubeMusic
    }

    fn is_configured(&self) -> bool {
        true
    }

    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>, MusicError> {
        if let Some(ref key) = self.api_key {
            if let Ok(tracks) = self.search_data_api(key, query, limit).await {
                if !tracks.is_empty() {
                    return Ok(tracks);
                }
            }
        }
        self.search_innertube(query, limit).await
    }
}
