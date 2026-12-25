use std::io::Cursor;
use std::process::Command;

use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};

use crate::models::{ProviderKind, Track};

/// Native 100% Pure Rust audio playback engine backed by `rodio` + `symphonia`.
pub struct AudioEngine {
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
    pub init_error: Option<String>,
}

impl AudioEngine {
    pub fn new() -> Self {
        match OutputStream::try_default() {
            Ok((stream, handle)) => Self {
                _stream: Some(stream),
                handle: Some(handle),
                sink: None,
                init_error: None,
            },
            Err(e) => Self {
                _stream: None,
                handle: None,
                sink: None,
                init_error: Some(format!("Audio output unavailable: {e}")),
            },
        }
    }

    pub fn play_bytes(&mut self, bytes: Vec<u8>, volume: f32) -> Result<(), String> {
        if self.handle.is_none() {
            return Err(self
                .init_error
                .clone()
                .unwrap_or_else(|| "No audio output device".into()));
        }

        self.stop();

        let handle = self.handle.as_ref().unwrap();
        let cursor = Cursor::new(bytes);
        let source = Decoder::new(cursor).map_err(|e| format!("Audio decode failed: {e}"))?;
        let sink = Sink::try_new(handle).map_err(|e| format!("Audio sink failed: {e}"))?;
        sink.set_volume(volume.clamp(0.0, 1.0));
        sink.append(source);
        sink.play();
        self.sink = Some(sink);
        Ok(())
    }

    pub fn set_paused(&self, paused: bool) {
        if let Some(ref sink) = self.sink {
            if paused {
                sink.pause();
            } else {
                sink.play();
            }
        }
    }

    pub fn set_volume(&self, volume: f32) {
        if let Some(ref sink) = self.sink {
            sink.set_volume(volume.clamp(0.0, 1.0));
        }
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
    }

    pub fn is_finished(&self) -> bool {
        self.sink.as_ref().map(|s| s.empty()).unwrap_or(false)
    }

    pub fn has_active_sink(&self) -> bool {
        self.sink.is_some()
    }
}

/// Checks if `yt-dlp` is available in PATH for full-song YouTube Music & Spotify matching playback.
pub fn is_yt_dlp_available() -> bool {
    Command::new("yt-dlp")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Resolves playable audio bytes for a track in a background thread/task.
/// Priority:
/// 1) Full YouTube Music audio via `yt-dlp` (for YT Music tracks, or matching Spotify tracks when yt-dlp exists)
/// 2) Direct Spotify 30-second MP3 preview URL when available
pub async fn fetch_track_audio_bytes(track: Track) -> Result<(Vec<u8>, String), String> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let yt_dlp_ok = tokio::task::spawn_blocking(is_yt_dlp_available)
        .await
        .unwrap_or(false);

    if yt_dlp_ok {
        let target = match track.provider {
            ProviderKind::YouTubeMusic => {
                format!("https://www.youtube.com/watch?v={}", track.external_id)
            }
            ProviderKind::Spotify => {
                format!("ytsearch1:{} {} official audio", track.artist, track.title)
            }
        };

        let label = match track.provider {
            ProviderKind::YouTubeMusic => "YT Music (Full)".to_string(),
            ProviderKind::Spotify => "Spotify via YT Audio (Full)".to_string(),
        };

        let stream_result = tokio::task::spawn_blocking(move || download_via_yt_dlp(&target))
            .await
            .map_err(|e| format!("yt-dlp task error: {e}"))?;

        if let Ok(bytes) = stream_result {
            if !bytes.is_empty() {
                return Ok((bytes, label));
            }
        }
    }

    // Fallback: Spotify 30s MP3 preview URL (works with zero external tools!)
    if let Some(ref preview_url) = track.preview_url {
        let resp = client
            .get(preview_url)
            .send()
            .await
            .map_err(|e| format!("Preview download failed: {e}"))?;
        if resp.status().is_success() {
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("Preview read failed: {e}"))?
                .to_vec();
            if !bytes.is_empty() {
                return Ok((bytes, "Spotify Preview (30s)".into()));
            }
        }
    }

    if !yt_dlp_ok {
        Err("Install yt-dlp for full audio playback: winget install yt-dlp.yt-dlp".into())
    } else {
        Err("Could not resolve playable audio stream for this track".into())
    }
}

fn download_via_yt_dlp(target: &str) -> Result<Vec<u8>, String> {
    let temp_dir = std::env::temp_dir().join("lumina-music-cache");
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let id = uuid::Uuid::new_v4();
    let out_template = temp_dir.join(format!("{id}.%(ext)s"));

    // Prefer m4a/mp3/webm directly readable by symphonia-all
    let status = Command::new("yt-dlp")
        .args([
            "-f",
            "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio/best",
            "--no-playlist",
            "--quiet",
            "-o",
            out_template.to_str().unwrap_or("lumina_audio.m4a"),
            target,
        ])
        .status()
        .map_err(|e| format!("Failed to run yt-dlp: {e}"))?;

    if !status.success() {
        return Err("yt-dlp exited with non-zero status".into());
    }

    // Locate the downloaded file by UUID prefix
    let prefix = id.to_string();
    let entries = std::fs::read_dir(&temp_dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(&prefix) {
            let path = entry.path();
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&path);
            return Ok(bytes);
        }
    }

    Err("yt-dlp did not produce an audio file".into())
}
