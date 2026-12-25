use std::collections::HashSet;
use std::time::Instant;

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Layout, Margin, Order, Pos2, Rect, ResizeDirection,
    RichText, Rounding, ScrollArea, Sense, Stroke, Vec2, ViewportCommand,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::audio::{fetch_track_audio_bytes, is_yt_dlp_available, AudioEngine};
use crate::config::{load_config, load_library, save_config, save_library, SavedLibrary};
use crate::models::{AppEvent, Playlist, ProviderConfig, ProviderKind, SearchResult, Track};
use crate::providers::demo::{demo_playlists, demo_tracks};
use crate::providers::spotify::{SpotifyProvider, DEFAULT_REDIRECT_URI};
use crate::providers::youtube_music::{YouTubeMusicProvider, GOOGLE_REDIRECT_URI};
use crate::providers::MusicProvider;
use crate::theme::{
    bare_icon_button, body_font, display_font, draw_editorial_cover, draw_heart_icon,
    draw_minimal_provider, draw_nav_icon, draw_pause_icon, draw_play_icon, draw_plus_icon,
    draw_queue_icon, draw_repeat_icon, draw_shuffle_icon, draw_skip_icon, draw_visualizer,
    draw_volume_icon, floating_capsule_frame, format_time, install_system_fonts,
    minimal_line_slider, show_matte_glass_card, BlurredAuroraCanvas, GlassTheme, NavIcon,
    SPOTIFY_GREEN, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, YT_CORAL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavPage {
    Home,
    Search,
    Playlists,
    Liked,
    Settings,
}

pub struct LuminaApp {
    rt: Runtime,
    event_tx: mpsc::UnboundedSender<AppEvent>,
    event_rx: mpsc::UnboundedReceiver<AppEvent>,
    audio: AudioEngine,
    yt_dlp_ready: bool,

    aurora: BlurredAuroraCanvas,
    page: NavPage,
    theme: GlassTheme,
    target_accent: [u8; 3],
    target_secondary: [u8; 3],
    started_at: Instant,
    last_frame: Instant,
    is_maximized: bool,

    config: ProviderConfig,
    tracks: Vec<Track>,
    playlists: Vec<Playlist>,
    selected_playlist_id: Option<String>,
    liked_tracks: Vec<Track>,
    liked_ids: HashSet<String>,
    queue: Vec<Track>,

    // Search
    search_query: String,
    provider_filter: Option<ProviderKind>,
    search_results: Vec<Track>,
    search_status: String,
    search_counts: (usize, usize),
    is_searching: bool,

    // Playback
    current_track: Option<Track>,
    audio_source_label: String,
    is_loading_audio: bool,
    is_playing: bool,
    progress_secs: f32,
    volume: f32,
    muted: bool,
    shuffle: bool,
    repeat: bool,
    show_queue: bool,

    // Inputs / notifications
    new_playlist_name: String,
    import_playlist_url: String,
    importing_playlist: bool,
    toast_msg: Option<(String, Instant)>,
    spotify_logging_in: bool,
    google_logging_in: bool,
    show_dev_keys: bool,
}

impl LuminaApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let _ = dotenvy::dotenv();
        install_system_fonts(&cc.egui_ctx);

        let rt = Runtime::new().expect("Failed to create Tokio runtime");
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let audio = AudioEngine::new();
        let yt_dlp_ready = is_yt_dlp_available();

        let config = load_config();
        let saved_lib = load_library();
        let initial_tracks = if !saved_lib.liked_tracks.is_empty() {
            saved_lib.liked_tracks.clone()
        } else {
            demo_tracks()
        };
        let initial_playlists = if !saved_lib.playlists.is_empty() {
            saved_lib.playlists.clone()
        } else {
            demo_playlists()
        };
        let liked_ids: HashSet<String> = saved_lib
            .liked_tracks
            .iter()
            .map(|t| t.id.clone())
            .collect();
        let featured = initial_tracks.first().cloned();

        let mut theme = GlassTheme::default();
        let mut target_accent = [132, 94, 247];
        let mut target_secondary = [45, 58, 128];

        if let Some(ref tr) = featured {
            target_accent = tr.accent_rgb;
            target_secondary = tr.secondary_rgb;
            theme.accent_rgb = [
                tr.accent_rgb[0] as f32,
                tr.accent_rgb[1] as f32,
                tr.accent_rgb[2] as f32,
            ];
            theme.secondary_rgb = [
                tr.secondary_rgb[0] as f32,
                tr.secondary_rgb[1] as f32,
                tr.secondary_rgb[2] as f32,
            ];
        }
        theme.configure_egui(&cc.egui_ctx);

        let now = Instant::now();
        let mut app = Self {
            rt,
            event_tx,
            event_rx,
            audio,
            yt_dlp_ready,
            aurora: BlurredAuroraCanvas::new(),
            page: NavPage::Home,
            theme,
            target_accent,
            target_secondary,
            started_at: now,
            last_frame: now,
            is_maximized: false,
            config,
            search_results: Vec::new(),
            tracks: initial_tracks,
            playlists: initial_playlists,
            selected_playlist_id: None,
            liked_tracks: saved_lib.liked_tracks,
            liked_ids,
            queue: Vec::new(),
            search_query: String::new(),
            provider_filter: None,
            search_status: "Search live across Spotify & YT Music".into(),
            search_counts: (0, 0),
            is_searching: false,
            current_track: featured,
            audio_source_label: String::new(),
            is_loading_audio: false,
            is_playing: false,
            progress_secs: 0.0,
            volume: 0.80,
            muted: false,
            shuffle: false,
            repeat: false,
            show_queue: false,
            new_playlist_name: String::new(),
            import_playlist_url: String::new(),
            importing_playlist: false,
            toast_msg: None,
            spotify_logging_in: false,
            google_logging_in: false,
            show_dev_keys: false,
        };

        // Auto-sync saved Spotify and/or YouTube Music sessions on startup
        if !app.config.spotify_access_token.trim().is_empty() {
            app.sync_spotify_library();
        }
        if !app.config.google_access_token.trim().is_empty() {
            app.sync_youtube_library();
        }

        app
    }

    fn persist_library(&self) {
        let lib = SavedLibrary {
            playlists: self.playlists.clone(),
            liked_tracks: self.liked_tracks.clone(),
        };
        let _ = save_library(&lib);
    }

    fn start_import_spotify_playlist(&mut self) {
        let url = self.import_playlist_url.trim().to_string();
        if url.is_empty() {
            self.set_toast("Paste a Spotify playlist URL first");
            return;
        }
        self.importing_playlist = true;
        self.set_toast("Importing Spotify playlist (no Premium needed)...");

        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = SpotifyProvider::import_public_playlist(&url).await;
            let _ = tx.send(AppEvent::SpotifyPublicPlaylistImported(res));
        });
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast_msg = Some((msg.into(), Instant::now()));
    }

    fn spotify_connected(&self) -> bool {
        !self.config.spotify_access_token.trim().is_empty()
    }

    fn google_connected(&self) -> bool {
        !self.config.google_access_token.trim().is_empty()
    }

    fn play_track(&mut self, track: Track) {
        if self.current_track.as_ref().map(|t| &t.id) == Some(&track.id) {
            self.toggle_play_pause();
            return;
        }

        self.target_accent = track.accent_rgb;
        self.target_secondary = track.secondary_rgb;
        self.current_track = Some(track.clone());
        self.progress_secs = 0.0;
        self.is_playing = true;
        self.is_loading_audio = true;
        self.audio_source_label = "Loading audio...".into();
        self.audio.stop();

        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            match fetch_track_audio_bytes(track.clone()).await {
                Ok((bytes, label)) => {
                    let _ = tx.send(AppEvent::AudioReady {
                        track_id: track.id,
                        bytes,
                        source_label: label,
                    });
                }
                Err(reason) => {
                    let _ = tx.send(AppEvent::AudioFailed {
                        track_id: track.id,
                        reason,
                    });
                }
            }
        });
    }

    fn toggle_play_pause(&mut self) {
        if self.is_playing {
            self.is_playing = false;
            self.audio.set_paused(true);
        } else {
            self.is_playing = true;
            if self.audio.has_active_sink() {
                self.audio.set_paused(false);
            } else if let Some(tr) = self.current_track.clone() {
                // Trigger real audio resolution if no active stream yet
                self.current_track = None;
                self.play_track(tr);
            }
        }
    }

    fn next_track(&mut self) {
        let pool = if !self.queue.is_empty() {
            self.queue.clone()
        } else if !self.search_results.is_empty() {
            self.search_results.clone()
        } else {
            self.tracks.clone()
        };
        if pool.is_empty() {
            return;
        }
        let next = if self.shuffle {
            let idx = rand::random::<usize>() % pool.len();
            pool[idx].clone()
        } else {
            let current_id = self.current_track.as_ref().map(|t| t.id.as_str());
            let idx = pool
                .iter()
                .position(|t| Some(t.id.as_str()) == current_id)
                .map(|i| (i + 1) % pool.len())
                .unwrap_or(0);
            pool[idx].clone()
        };
        self.play_track(next);
    }

    fn prev_track(&mut self) {
        let pool = if !self.queue.is_empty() {
            self.queue.clone()
        } else if !self.search_results.is_empty() {
            self.search_results.clone()
        } else {
            self.tracks.clone()
        };
        if pool.is_empty() {
            return;
        }
        let current_id = self.current_track.as_ref().map(|t| t.id.as_str());
        let idx = pool
            .iter()
            .position(|t| Some(t.id.as_str()) == current_id)
            .map(|i| (i + pool.len() - 1) % pool.len())
            .unwrap_or(0);
        let prev = pool[idx].clone();
        self.play_track(prev);
    }

    fn start_spotify_login(&mut self) {
        let cid = self.config.spotify_client_id.trim().to_string();
        if cid.is_empty() {
            self.show_dev_keys = true;
            self.set_toast("Add Spotify Client ID once below (or build with LUMINA_SPOTIFY_CLIENT_ID)");
            return;
        }
        let _ = save_config(&self.config);
        self.spotify_logging_in = true;
        self.set_toast("Opening Spotify login in browser...");

        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = SpotifyProvider::run_pkce_login(cid).await;
            let _ = tx.send(AppEvent::SpotifyConnected(res));
        });
    }

    fn sign_out_spotify(&mut self) {
        self.config.spotify_access_token.clear();
        self.config.spotify_refresh_token.clear();
        self.config.spotify_user_name.clear();
        self.playlists.retain(|p| p.spotify_id.is_none());
        self.liked_tracks.retain(|t| t.provider != ProviderKind::Spotify);
        self.liked_ids.retain(|id| !id.starts_with("sp:"));
        let _ = save_config(&self.config);
        self.set_toast("Signed out of Spotify");
    }

    fn sign_out_google(&mut self) {
        self.config.google_access_token.clear();
        self.config.google_refresh_token.clear();
        self.config.google_user_name.clear();
        self.playlists.retain(|p| p.youtube_id.is_none());
        self.liked_tracks.retain(|t| t.provider != ProviderKind::YouTubeMusic);
        self.liked_ids.retain(|id| !id.starts_with("yt:"));
        let _ = save_config(&self.config);
        self.set_toast("Signed out of YouTube Music");
    }

    fn sync_spotify_library(&mut self) {
        let token = self.config.spotify_access_token.trim().to_string();
        if token.is_empty() {
            return;
        }
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let sp = SpotifyProvider::new(Some(token));
            let pl_res = sp.fetch_user_playlists().await;
            let _ = tx.send(AppEvent::SpotifyPlaylistsLoaded(pl_res));

            let liked_res = sp.fetch_liked_tracks().await;
            let _ = tx.send(AppEvent::SpotifyLikedLoaded(liked_res));
        });
    }

    fn start_google_login(&mut self) {
        let cid = self.config.google_client_id.trim().to_string();
        if cid.is_empty() {
            self.show_dev_keys = true;
            self.set_toast("Add Google Client ID once below (or build with LUMINA_GOOGLE_CLIENT_ID)");
            return;
        }
        let secret = self.config.google_client_secret.trim().to_string();
        let _ = save_config(&self.config);
        self.google_logging_in = true;
        self.set_toast("Opening Google login in browser...");

        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let res = YouTubeMusicProvider::run_google_pkce_login(cid, secret).await;
            let _ = tx.send(AppEvent::GoogleConnected(res));
        });
    }

    fn sync_youtube_library(&mut self) {
        let token = self.config.google_access_token.trim().to_string();
        if token.is_empty() {
            return;
        }
        let api_key = self.config.youtube_api_key.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let yt = YouTubeMusicProvider::with_auth(Some(api_key), Some(token));
            let pl_res = yt.fetch_user_playlists().await;
            let _ = tx.send(AppEvent::YouTubePlaylistsLoaded(pl_res));

            let liked_res = yt.fetch_liked_tracks().await;
            let _ = tx.send(AppEvent::YouTubeLikedLoaded(liked_res));
        });
    }

    fn load_youtube_playlist_tracks(&mut self, local_id: String, youtube_id: String) {
        let token = self.config.google_access_token.trim().to_string();
        if token.is_empty() {
            return;
        }
        let api_key = self.config.youtube_api_key.clone();
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let yt = YouTubeMusicProvider::with_auth(Some(api_key), Some(token));
            let result = yt.fetch_playlist_tracks(&youtube_id).await;
            let _ = tx.send(AppEvent::YouTubePlaylistTracksLoaded {
                playlist_id: local_id,
                result,
            });
        });
    }

    fn load_spotify_playlist_tracks(&mut self, local_id: String, spotify_id: String) {
        let token = self.config.spotify_access_token.trim().to_string();
        if token.is_empty() {
            return;
        }
        let tx = self.event_tx.clone();
        self.rt.spawn(async move {
            let sp = SpotifyProvider::new(Some(token));
            let result = sp.fetch_playlist_tracks(&spotify_id).await;
            let _ = tx.send(AppEvent::SpotifyPlaylistTracksLoaded {
                playlist_id: local_id,
                result,
            });
        });
    }

    fn trigger_search(&mut self) {
        let query = self.search_query.trim().to_string();
        if query.is_empty() {
            self.search_status = "Type a song or artist name".into();
            return;
        }
        let filter = self.provider_filter;
        let cfg = self.config.clone();
        let tx = self.event_tx.clone();
        self.is_searching = true;
        self.search_status = "Searching live...".into();

        self.rt.spawn(async move {
            let spotify = SpotifyProvider::new(Some(cfg.spotify_access_token));
            let yt = YouTubeMusicProvider::new(Some(cfg.youtube_api_key));

            let want_sp = filter.is_none() || filter == Some(ProviderKind::Spotify);
            let want_yt = filter.is_none() || filter == Some(ProviderKind::YouTubeMusic);

            let sp_fut = async {
                if want_sp && spotify.is_configured() {
                    spotify.search(&query, 15).await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            let yt_fut = async {
                if want_yt {
                    yt.search(&query, 15).await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            };

            let (sp_tracks, yt_tracks) = tokio::join!(sp_fut, yt_fut);

            let mut combined = Vec::new();
            let max_len = sp_tracks.len().max(yt_tracks.len());
            for i in 0..max_len {
                if let Some(t) = sp_tracks.get(i) {
                    combined.push(t.clone());
                }
                if let Some(t) = yt_tracks.get(i) {
                    combined.push(t.clone());
                }
            }

            let status_note = if combined.is_empty() {
                "No results found".into()
            } else {
                format!("{} live songs", combined.len())
            };

            let _ = tx.send(AppEvent::SearchFinished(SearchResult {
                spotify_count: sp_tracks.len(),
                yt_count: yt_tracks.len(),
                tracks: combined,
                status_note,
            }));
        });
    }

    fn poll_async(&mut self) {
        while let Ok(ev) = self.event_rx.try_recv() {
            match ev {
                AppEvent::SearchFinished(res) => {
                    self.search_results = res.tracks;
                    self.search_counts = (res.spotify_count, res.yt_count);
                    self.search_status = res.status_note;
                    self.is_searching = false;
                }
                AppEvent::SpotifyConnected(Ok(bundle)) => {
                    self.spotify_logging_in = false;
                    self.config.spotify_access_token = bundle.access_token;
                    if let Some(rt) = bundle.refresh_token {
                        self.config.spotify_refresh_token = rt;
                    }
                    self.config.spotify_user_name = bundle.user_name.clone();
                    let _ = save_config(&self.config);
                    self.set_toast(format!("Connected as {}", bundle.user_name));
                    self.sync_spotify_library();
                }
                AppEvent::SpotifyConnected(Err(err)) => {
                    self.spotify_logging_in = false;
                    self.set_toast(format!("Spotify: {err}"));
                }
                AppEvent::SpotifyPlaylistsLoaded(Ok(sp_pls)) => {
                    if !sp_pls.is_empty() {
                        // Keep real YouTube Music playlists while replacing demo/old Spotify playlists
                        self.playlists.retain(|p| p.youtube_id.is_some());
                        let mut merged = sp_pls;
                        merged.append(&mut self.playlists);
                        self.playlists = merged;
                        self.set_toast("Synced Spotify playlists");
                    }
                }
                AppEvent::SpotifyPlaylistsLoaded(Err(err)) => {
                    if err.contains("403") || err.to_lowercase().contains("premium") {
                        self.set_toast("Spotify Free: use 'Import Spotify URL' in Playlists (No Premium needed!)");
                    } else {
                        self.set_toast(format!("Playlists: {err}"));
                    }
                }
                AppEvent::SpotifyPublicPlaylistImported(Ok(pl)) => {
                    self.importing_playlist = false;
                    self.import_playlist_url.clear();
                    let name = pl.name.clone();
                    let count = pl.track_count;
                    let id = pl.id.clone();
                    if let Some(existing) = self.playlists.iter_mut().find(|p| p.id == id) {
                        *existing = pl;
                    } else {
                        self.playlists.insert(0, pl);
                    }
                    self.selected_playlist_id = Some(id);
                    self.page = NavPage::Playlists;
                    self.persist_library();
                    self.set_toast(format!("Imported '{name}' ({count} songs) — Ready to play!"));
                }
                AppEvent::SpotifyPublicPlaylistImported(Err(err)) => {
                    self.importing_playlist = false;
                    self.set_toast(err);
                }
                AppEvent::SpotifyPlaylistTracksLoaded {
                    playlist_id,
                    result: Ok(tracks),
                } => {
                    if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
                        pl.track_count = tracks.len();
                        pl.tracks = tracks;
                    }
                }
                AppEvent::SpotifyPlaylistTracksLoaded {
                    result: Err(err), ..
                } => {
                    self.set_toast(err);
                }
                AppEvent::SpotifyLikedLoaded(Ok(tracks)) => {
                    for t in tracks {
                        if self.liked_ids.insert(t.id.clone()) {
                            self.liked_tracks.push(t);
                        }
                    }
                    if !self.liked_tracks.is_empty() {
                        self.tracks = self.liked_tracks.clone();
                    }
                }
                AppEvent::SpotifyLikedLoaded(Err(_)) => {}
                AppEvent::GoogleConnected(Ok(bundle)) => {
                    self.google_logging_in = false;
                    self.config.google_access_token = bundle.access_token;
                    if let Some(rt) = bundle.refresh_token {
                        self.config.google_refresh_token = rt;
                    }
                    self.config.google_user_name = bundle.user_name.clone();
                    let _ = save_config(&self.config);
                    self.set_toast(format!("YT Music connected as {}", bundle.user_name));
                    self.sync_youtube_library();
                }
                AppEvent::GoogleConnected(Err(err)) => {
                    self.google_logging_in = false;
                    self.set_toast(format!("YT Music: {err}"));
                }
                AppEvent::YouTubePlaylistsLoaded(Ok(yt_pls)) => {
                    if !yt_pls.is_empty() {
                        // Keep real Spotify playlists while replacing demo/old YT playlists
                        self.playlists.retain(|p| p.spotify_id.is_some());
                        self.playlists.extend(yt_pls);
                        self.set_toast("Synced YouTube Music playlists");
                    }
                }
                AppEvent::YouTubePlaylistsLoaded(Err(err)) => {
                    self.set_toast(format!("YT Playlists: {err}"));
                }
                AppEvent::YouTubePlaylistTracksLoaded {
                    playlist_id,
                    result: Ok(tracks),
                } => {
                    if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
                        pl.track_count = tracks.len();
                        pl.tracks = tracks;
                    }
                }
                AppEvent::YouTubePlaylistTracksLoaded {
                    result: Err(err), ..
                } => {
                    self.set_toast(err);
                }
                AppEvent::YouTubeLikedLoaded(Ok(tracks)) => {
                    for t in tracks {
                        if self.liked_ids.insert(t.id.clone()) {
                            self.liked_tracks.push(t);
                        }
                    }
                    if !self.liked_tracks.is_empty() {
                        self.tracks = self.liked_tracks.clone();
                    }
                }
                AppEvent::YouTubeLikedLoaded(Err(_)) => {}
                AppEvent::AudioReady {
                    track_id,
                    bytes,
                    source_label,
                } => {
                    if self.current_track.as_ref().map(|t| &t.id) == Some(&track_id) {
                        self.is_loading_audio = false;
                        let vol = if self.muted { 0.0 } else { self.volume };
                        match self.audio.play_bytes(bytes, vol) {
                            Ok(()) => {
                                self.is_playing = true;
                                self.audio_source_label = source_label;
                            }
                            Err(e) => {
                                self.is_playing = false;
                                self.audio_source_label = e.clone();
                                self.set_toast(e);
                            }
                        }
                    }
                }
                AppEvent::AudioFailed { track_id, reason } => {
                    if self.current_track.as_ref().map(|t| &t.id) == Some(&track_id) {
                        self.is_loading_audio = false;
                        self.is_playing = false;
                        self.audio_source_label = "Audio unavailable".into();
                        self.set_toast(reason);
                    }
                }
                AppEvent::Toast(msg) => self.set_toast(msg),
            }
        }
    }

    fn tick_playback(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.2);
        self.last_frame = now;

        self.theme
            .lerp_palette(self.target_accent, self.target_secondary, dt);

        if self.is_playing && !self.is_loading_audio {
            if let Some(ref tr) = self.current_track {
                self.progress_secs += dt;
                if self.audio.has_active_sink() && self.audio.is_finished() {
                    if self.repeat {
                        let same = tr.clone();
                        self.current_track = None;
                        self.play_track(same);
                    } else {
                        self.next_track();
                    }
                } else if self.progress_secs >= tr.duration_secs as f32 && !self.audio.has_active_sink()
                {
                    if self.repeat {
                        self.progress_secs = 0.0;
                    } else {
                        self.next_track();
                    }
                }
            }
        }

        if let Some((_, ts)) = &self.toast_msg {
            if ts.elapsed().as_secs_f32() > 3.6 {
                self.toast_msg = None;
            }
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }

    fn open_playlist(&mut self, pl: &Playlist) {
        self.selected_playlist_id = Some(pl.id.clone());
        self.page = NavPage::Playlists;
        if let Some(ref sp_id) = pl.spotify_id {
            if pl.tracks.is_empty() {
                self.load_spotify_playlist_tracks(pl.id.clone(), sp_id.clone());
            }
        } else if let Some(ref yt_id) = pl.youtube_id {
            if pl.tracks.is_empty() {
                self.load_youtube_playlist_tracks(pl.id.clone(), yt_id.clone());
            }
        }
    }

    fn render_frameless_titlebar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        egui::TopBottomPanel::top("lumina_window_bar")
            .exact_height(38.0)
            .frame(egui::Frame::none().inner_margin(Margin::symmetric(18.0, 6.0)))
            .show_inside(ui, |ui| {
                let bar_rect = ui.max_rect();
                let drag_rect = Rect::from_min_max(
                    bar_rect.min,
                    Pos2::new((bar_rect.right() - 96.0).max(bar_rect.left()), bar_rect.bottom()),
                );
                let drag_resp =
                    ui.interact(drag_rect, ui.id().with("win_drag"), Sense::click_and_drag());
                if drag_resp.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked() {
                    self.is_maximized = !self.is_maximized;
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(self.is_maximized));
                }

                ui.horizontal(|ui| {
                    let (d, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(d.center(), 3.8, self.theme.accent());
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Lumina")
                            .font(display_font(13.5))
                            .color(TEXT_PRIMARY),
                    );

                    if let Some((ref msg, _)) = self.toast_msg {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(msg)
                                .font(body_font(11.5))
                                .color(self.theme.accent()),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        let (c_rect, c_resp) =
                            ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                        if c_resp.hovered() {
                            ui.painter().rect_filled(
                                c_rect,
                                Rounding::same(6.0),
                                Color32::from_rgba_unmultiplied(239, 68, 68, 175),
                            );
                        }
                        let c_col = if c_resp.hovered() {
                            Color32::WHITE
                        } else {
                            TEXT_MUTED
                        };
                        let cr = 4.0;
                        ui.painter().line_segment(
                            [
                                Pos2::new(c_rect.center().x - cr, c_rect.center().y - cr),
                                Pos2::new(c_rect.center().x + cr, c_rect.center().y + cr),
                            ],
                            Stroke::new(1.25_f32, c_col),
                        );
                        ui.painter().line_segment(
                            [
                                Pos2::new(c_rect.center().x - cr, c_rect.center().y + cr),
                                Pos2::new(c_rect.center().x + cr, c_rect.center().y - cr),
                            ],
                            Stroke::new(1.25_f32, c_col),
                        );
                        if c_resp.clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }

                        let (m_rect, m_resp) =
                            ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                        if m_resp.hovered() {
                            ui.painter().rect_filled(
                                m_rect,
                                Rounding::same(6.0),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                            );
                        }
                        let m_col = if m_resp.hovered() {
                            TEXT_PRIMARY
                        } else {
                            TEXT_MUTED
                        };
                        ui.painter().rect_stroke(
                            Rect::from_center_size(m_rect.center(), Vec2::splat(8.0)),
                            Rounding::same(1.5),
                            Stroke::new(1.2_f32, m_col),
                        );
                        if m_resp.clicked() {
                            self.is_maximized = !self.is_maximized;
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(self.is_maximized));
                        }

                        let (n_rect, n_resp) =
                            ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                        if n_resp.hovered() {
                            ui.painter().rect_filled(
                                n_rect,
                                Rounding::same(6.0),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                            );
                        }
                        let n_col = if n_resp.hovered() {
                            TEXT_PRIMARY
                        } else {
                            TEXT_MUTED
                        };
                        ui.painter().line_segment(
                            [
                                Pos2::new(n_rect.center().x - 4.5, n_rect.center().y),
                                Pos2::new(n_rect.center().x + 4.5, n_rect.center().y),
                            ],
                            Stroke::new(1.25_f32, n_col),
                        );
                        if n_resp.clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                });
            });
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        let accent = self.theme.accent();

        egui::SidePanel::left("lumina_sidebar")
            .exact_width(214.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(6, 7, 11, 78))
                    .inner_margin(Margin {
                        left: 16.0,
                        right: 16.0,
                        top: 8.0,
                        bottom: 18.0,
                    }),
            )
            .show_inside(ui, |ui| {
                let side_rect = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(side_rect.right() + 16.0, side_rect.top()),
                        Pos2::new(side_rect.right() + 16.0, side_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 7)),
                );

                ui.set_min_height(ui.available_height());

                ui.label(
                    RichText::new("LIBRARY")
                        .font(display_font(10.0))
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);

                nav_item(
                    ui,
                    NavIcon::Home,
                    "Listen Now",
                    self.page == NavPage::Home,
                    accent,
                    || {
                        self.page = NavPage::Home;
                        self.selected_playlist_id = None;
                    },
                );
                nav_item(
                    ui,
                    NavIcon::Search,
                    "Search",
                    self.page == NavPage::Search,
                    accent,
                    || {
                        self.page = NavPage::Search;
                    },
                );
                nav_item(
                    ui,
                    NavIcon::Playlists,
                    "Playlists",
                    self.page == NavPage::Playlists,
                    accent,
                    || {
                        self.page = NavPage::Playlists;
                    },
                );
                nav_item(
                    ui,
                    NavIcon::Heart,
                    &format!("Favorites  {}", self.liked_ids.len()),
                    self.page == NavPage::Liked,
                    accent,
                    || {
                        self.page = NavPage::Liked;
                    },
                );
                nav_item(
                    ui,
                    NavIcon::Sliders,
                    "Appearance",
                    self.page == NavPage::Settings,
                    accent,
                    || {
                        self.page = NavPage::Settings;
                    },
                );

                ui.add_space(20.0);
                ui.label(
                    RichText::new("PLAYLISTS")
                        .font(display_font(10.0))
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);

                let playlists = self.playlists.clone();
                ScrollArea::vertical()
                    .id_salt("sidebar_pl_scroll")
                    .max_height((ui.available_height() - 40.0).max(80.0))
                    .show(ui, |ui| {
                        for pl in playlists {
                            let active = self.page == NavPage::Playlists
                                && self.selected_playlist_id.as_deref() == Some(pl.id.as_str());
                            let (r_rect, r_resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 28.0),
                                Sense::click(),
                            );
                            if active || r_resp.hovered() {
                                ui.painter().rect_filled(
                                    r_rect,
                                    Rounding::same(8.0),
                                    Color32::from_rgba_unmultiplied(
                                        255,
                                        255,
                                        255,
                                        if active { 10 } else { 5 },
                                    ),
                                );
                            }
                            let dot_c =
                                Color32::from_rgb(pl.color_a[0], pl.color_a[1], pl.color_a[2]);
                            ui.painter().circle_filled(
                                Pos2::new(r_rect.left() + 10.0, r_rect.center().y),
                                3.0,
                                dot_c,
                            );
                            ui.painter().text(
                                Pos2::new(r_rect.left() + 22.0, r_rect.center().y),
                                Align2::LEFT_CENTER,
                                &pl.name,
                                body_font(12.5),
                                if active { TEXT_PRIMARY } else { TEXT_SECONDARY },
                            );
                            if r_resp.clicked() {
                                self.open_playlist(&pl);
                            }
                        }
                    });

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        tiny_dot(
                            ui,
                            if self.spotify_connected() {
                                SPOTIFY_GREEN
                            } else {
                                TEXT_MUTED
                            },
                        );
                        ui.label(
                            RichText::new(if self.spotify_connected() {
                                "Spotify"
                            } else {
                                "Spotify off"
                            })
                            .font(body_font(11.0))
                            .color(TEXT_MUTED),
                        );
                        ui.add_space(6.0);
                        tiny_dot(ui, YT_CORAL);
                        ui.label(
                            RichText::new("YT Music")
                                .font(body_font(11.0))
                                .color(TEXT_MUTED),
                        );
                    });
                });
            });
    }

    fn render_queue_drawer(&mut self, ui: &mut egui::Ui) {
        if !self.show_queue {
            return;
        }
        egui::SidePanel::right("lumina_queue_drawer")
            .exact_width(256.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(8, 9, 14, 115))
                    .inner_margin(Margin {
                        left: 18.0,
                        right: 18.0,
                        top: 10.0,
                        bottom: 96.0,
                    }),
            )
            .show_inside(ui, |ui| {
                let r_rect = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(r_rect.left() - 18.0, r_rect.top()),
                        Pos2::new(r_rect.left() - 18.0, r_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 7)),
                );

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Up Next")
                            .font(display_font(14.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.queue.is_empty() && subtle_text_action(ui, "Clear").clicked() {
                            self.queue.clear();
                        }
                    });
                });
                ui.add_space(12.0);

                let queue_snapshot = self.queue.clone();
                ScrollArea::vertical().id_salt("queue_scroll").show(ui, |ui| {
                    if queue_snapshot.is_empty() {
                        ui.label(
                            RichText::new("No upcoming songs.")
                                .font(body_font(12.0))
                                .color(TEXT_MUTED),
                        );
                    } else {
                        for item in queue_snapshot {
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 46.0),
                                Sense::click(),
                            );
                            if resp.hovered() {
                                ui.painter().rect_filled(
                                    r,
                                    Rounding::same(10.0),
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 7),
                                );
                            }
                            let mut row_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(r.shrink2(Vec2::new(6.0, 5.0)))
                                    .layout(Layout::left_to_right(Align::Center)),
                            );
                            draw_editorial_cover(
                                &mut row_ui,
                                Vec2::splat(34.0),
                                item.accent_rgb,
                                item.secondary_rgb,
                                7.0,
                                &item.id,
                            );
                            row_ui.add_space(8.0);
                            row_ui.vertical(|ui| {
                                ui.set_max_width(150.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&item.title)
                                            .font(display_font(12.5))
                                            .color(TEXT_PRIMARY),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&item.artist)
                                            .font(body_font(11.0))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .truncate(),
                                );
                            });
                            if resp.clicked() {
                                self.play_track(item);
                            }
                        }
                    }
                });
            });
    }

    fn render_track_row(&mut self, ui: &mut egui::Ui, index: usize, track: &Track, time: f64) {
        let is_current = self.current_track.as_ref().map(|t| &t.id) == Some(&track.id);
        let is_liked = self.liked_ids.contains(&track.id);
        let accent = self.theme.accent();

        let row_h = 52.0;
        let full_w = ui.available_width();
        let (row_rect, row_resp) = ui.allocate_exact_size(Vec2::new(full_w, row_h), Sense::click());
        let hovered = row_resp.hovered();

        if is_current {
            ui.painter().rect_filled(
                row_rect,
                Rounding::same(11.0),
                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            );
        } else if hovered {
            ui.painter().rect_filled(
                row_rect,
                Rounding::same(11.0),
                Color32::from_rgba_unmultiplied(255, 255, 255, 6),
            );
        } else {
            ui.painter().line_segment(
                [
                    Pos2::new(row_rect.left() + 42.0, row_rect.bottom()),
                    Pos2::new(row_rect.right() - 8.0, row_rect.bottom()),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 6)),
            );
        }

        let mut action_clicked = false;
        let inner = row_rect.shrink2(Vec2::new(12.0, 6.0));
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
        );

        child_ui.allocate_ui_with_layout(
            Vec2::new(26.0, 38.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if is_current {
                    draw_visualizer(ui, self.is_playing, time, accent);
                } else {
                    ui.label(
                        RichText::new(format!("{}", index + 1))
                            .font(body_font(12.0))
                            .color(TEXT_MUTED),
                    );
                }
            },
        );

        draw_editorial_cover(
            &mut child_ui,
            Vec2::splat(38.0),
            track.accent_rgb,
            track.secondary_rgb,
            8.0,
            &track.id,
        );
        child_ui.add_space(12.0);

        let title_w = (inner.width() * 0.36).max(140.0);
        child_ui.allocate_ui_with_layout(
            Vec2::new(title_w, 38.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.add_space(2.0);
                let title_col = if is_current { accent } else { TEXT_PRIMARY };
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.title)
                            .font(display_font(13.5))
                            .color(title_col),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.artist)
                            .font(body_font(12.0))
                            .color(TEXT_SECONDARY),
                    )
                    .truncate(),
                );
            },
        );

        if inner.width() > 560.0 {
            let album_w = (inner.width() * 0.20).max(80.0);
            child_ui.allocate_ui_with_layout(
                Vec2::new(album_w, 38.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&track.album)
                                .font(body_font(12.0))
                                .color(TEXT_MUTED),
                        )
                        .truncate(),
                    );
                },
            );
        }

        child_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;

            ui.add_sized(
                Vec2::new(36.0, 20.0),
                egui::Label::new(
                    RichText::new(format_time(track.duration_secs as f32))
                        .font(body_font(12.0))
                        .color(TEXT_MUTED),
                ),
            );

            if bare_icon_button(ui, 26.0, false, accent, |p, c, col| {
                draw_plus_icon(p, c, 4.2, col);
            })
            .on_hover_text("Add to Up Next")
            .clicked()
            {
                action_clicked = true;
                self.queue.push(track.clone());
                self.set_toast(format!("Queued '{}'", track.title));
            }

            if bare_icon_button(ui, 26.0, is_liked, accent, |p, c, col| {
                draw_heart_icon(p, c, 5.0, col, is_liked);
            })
            .on_hover_text("Favorite")
            .clicked()
            {
                action_clicked = true;
                if is_liked {
                    self.liked_ids.remove(&track.id);
                    self.liked_tracks.retain(|t| t.id != track.id);
                } else {
                    self.liked_ids.insert(track.id.clone());
                    self.liked_tracks.push(track.clone());
                }
                self.persist_library();
            }

            draw_minimal_provider(ui, track.provider);
        });

        if row_resp.clicked() && !action_clicked {
            self.play_track(track.clone());
        }
    }

    fn render_main_stage(&mut self, ui: &mut egui::Ui, time: f64) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(Margin {
                left: 32.0,
                right: 32.0,
                top: 10.0,
                bottom: 0.0,
            }))
            .show_inside(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("main_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        match self.page {
                            NavPage::Home => self.render_home_page(ui, time),
                            NavPage::Search => self.render_search_page(ui, time),
                            NavPage::Playlists => self.render_playlists_page(ui, time),
                            NavPage::Liked => self.render_liked_page(ui, time),
                            NavPage::Settings => self.render_settings_page(ui),
                        }
                        ui.add_space(104.0);
                    });
            });
    }

    fn render_home_page(&mut self, ui: &mut egui::Ui, time: f64) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Listen Now")
                    .font(display_font(28.0))
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if subtle_glass_button(ui, "Search", false).clicked() {
                    self.page = NavPage::Search;
                }
                if (!self.spotify_connected() || !self.google_connected())
                    && subtle_glass_button(ui, "Sign in", true).clicked()
                {
                    self.page = NavPage::Settings;
                }
            });
        });

        ui.add_space(20.0);
        ui.label(
            RichText::new(if self.spotify_connected() {
                "Your Playlists"
            } else {
                "Curated Mixes"
            })
            .font(display_font(15.0))
            .color(TEXT_SECONDARY),
        );
        ui.add_space(12.0);

        let playlists = self.playlists.clone();
        let cols_count = playlists.len().clamp(1, 4);
        ui.columns(cols_count, |cols| {
            for (i, pl) in playlists.iter().take(4).enumerate() {
                let col = &mut cols[i];
                let side = col.available_width().min(190.0);
                let cover_resp = draw_editorial_cover(
                    col,
                    Vec2::splat(side),
                    pl.color_a,
                    pl.color_b,
                    14.0,
                    &pl.id,
                );
                col.add_space(8.0);
                let t_resp = col.add(
                    egui::Label::new(
                        RichText::new(&pl.name)
                            .font(display_font(13.5))
                            .color(TEXT_PRIMARY),
                    )
                    .truncate()
                    .sense(Sense::click()),
                );
                col.add(
                    egui::Label::new(
                        RichText::new(&pl.description)
                            .font(body_font(11.5))
                            .color(TEXT_MUTED),
                    )
                    .truncate(),
                );
                if cover_resp.clicked() || t_resp.clicked() {
                    self.open_playlist(pl);
                }
            }
        });

        ui.add_space(26.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if !self.liked_tracks.is_empty() {
                    "Your Saved Songs"
                } else {
                    "Explore"
                })
                .font(display_font(15.0))
                .color(TEXT_SECONDARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let audio_note = if self.yt_dlp_ready {
                    "Full audio ready (yt-dlp)"
                } else {
                    "Install yt-dlp for full audio playback"
                };
                ui.label(
                    RichText::new(audio_note)
                        .font(body_font(11.0))
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(8.0);
        thin_divider(ui);
        ui.add_space(4.0);

        let tracks = self.tracks.clone();
        for (idx, tr) in tracks.iter().take(12).enumerate() {
            self.render_track_row(ui, idx, tr, time);
        }
    }

    fn render_search_page(&mut self, ui: &mut egui::Ui, time: f64) {
        ui.label(
            RichText::new("Search")
                .font(display_font(28.0))
                .color(TEXT_PRIMARY),
        );
        ui.add_space(16.0);

        show_matte_glass_card(
            ui,
            self.theme,
            14.0,
            Margin::symmetric(14.0, 9.0),
            |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    draw_nav_icon(ui.painter(), ir.center(), NavIcon::Search, TEXT_MUTED);
                    let edit = ui.add_sized(
                        Vec2::new((ui.available_width() - 78.0).max(140.0), 24.0),
                        egui::TextEdit::singleline(&mut self.search_query)
                            .frame(false)
                            .hint_text("Search real songs on YouTube Music & Spotify..."),
                    );
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if subtle_glass_button(ui, "Search", true).clicked() || enter {
                        self.trigger_search();
                    }
                });
            },
        );

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (sp_n, yt_n) = self.search_counts;
            if subtle_glass_button(
                ui,
                &format!("All  {}", sp_n + yt_n),
                self.provider_filter.is_none(),
            )
            .clicked()
            {
                self.provider_filter = None;
                if !self.search_query.trim().is_empty() {
                    self.trigger_search();
                }
            }
            if subtle_glass_button(
                ui,
                &format!("Spotify  {sp_n}"),
                self.provider_filter == Some(ProviderKind::Spotify),
            )
            .clicked()
            {
                self.provider_filter = Some(ProviderKind::Spotify);
                if !self.search_query.trim().is_empty() {
                    self.trigger_search();
                }
            }
            if subtle_glass_button(
                ui,
                &format!("YouTube Music  {yt_n}"),
                self.provider_filter == Some(ProviderKind::YouTubeMusic),
            )
            .clicked()
            {
                self.provider_filter = Some(ProviderKind::YouTubeMusic);
                if !self.search_query.trim().is_empty() {
                    self.trigger_search();
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let st = if self.is_searching {
                    "Searching live..."
                } else {
                    self.search_status.as_str()
                };
                ui.label(RichText::new(st).font(body_font(11.5)).color(TEXT_MUTED));
            });
        });

        ui.add_space(14.0);
        thin_divider(ui);
        ui.add_space(4.0);

        let results = self.search_results.clone();
        if results.is_empty() && !self.is_searching {
            ui.add_space(18.0);
            ui.label(
                RichText::new(
                    "Type any song or artist and press Enter — YouTube Music search works live right away without an API key.",
                )
                .font(body_font(13.0))
                .color(TEXT_MUTED),
            );
        } else {
            for (idx, tr) in results.iter().enumerate() {
                self.render_track_row(ui, idx, tr, time);
            }
        }
    }

    fn render_playlists_page(&mut self, ui: &mut egui::Ui, time: f64) {
        if let Some(pl_id) = self.selected_playlist_id.clone() {
            if let Some(pl) = self.playlists.iter().find(|p| p.id == pl_id).cloned() {
                if subtle_text_action(ui, "← Playlists").clicked() {
                    self.selected_playlist_id = None;
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    draw_editorial_cover(
                        ui,
                        Vec2::splat(132.0),
                        pl.color_a,
                        pl.color_b,
                        16.0,
                        &pl.id,
                    );
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(if pl.spotify_id.is_some() {
                                "SPOTIFY PLAYLIST"
                            } else {
                                "UNIFIED PLAYLIST"
                            })
                            .font(display_font(10.5))
                            .color(TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(&pl.name)
                                .font(display_font(28.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(&pl.description)
                                .font(body_font(13.0))
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_space(14.0);

                        let pl_tracks = if !pl.tracks.is_empty() {
                            pl.tracks.clone()
                        } else {
                            pl.track_ids
                                .iter()
                                .filter_map(|id| self.tracks.iter().find(|t| &t.id == id).cloned())
                                .collect()
                        };

                        if let Some(first) = pl_tracks.first().cloned() {
                            if white_play_pill(ui, "Play").clicked() {
                                self.queue = pl_tracks.clone();
                                self.play_track(first);
                            }
                        }
                    });
                });

                ui.add_space(22.0);
                thin_divider(ui);
                ui.add_space(4.0);

                let pl_tracks = if !pl.tracks.is_empty() {
                    pl.tracks.clone()
                } else {
                    pl.track_ids
                        .iter()
                        .filter_map(|id| self.tracks.iter().find(|t| &t.id == id).cloned())
                        .collect()
                };

                if pl_tracks.is_empty() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(if pl.spotify_id.is_some() {
                            "Loading tracks from Spotify..."
                        } else {
                            "Empty playlist."
                        })
                        .font(body_font(13.0))
                        .color(TEXT_MUTED),
                    );
                } else {
                    for (idx, tr) in pl_tracks.iter().enumerate() {
                        self.render_track_row(ui, idx, tr, time);
                    }
                }
                return;
            }
        }

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Playlists")
                    .font(display_font(28.0))
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.spotify_connected() && subtle_glass_button(ui, "Refresh", false).clicked() {
                    self.sync_spotify_library();
                }
                if subtle_glass_button(ui, "+ New", true).clicked()
                    && !self.new_playlist_name.trim().is_empty()
                {
                    let name = self.new_playlist_name.trim().to_string();
                    self.playlists.push(Playlist {
                        id: format!("pl-{}", Uuid::new_v4()),
                        name: name.clone(),
                        description: "Spotify · YT Music".into(),
                        color_a: [132, 94, 247],
                        color_b: [38, 42, 82],
                        track_ids: Vec::new(),
                        spotify_id: None,
                        youtube_id: None,
                        track_count: 0,
                        tracks: Vec::new(),
                    });
                    self.new_playlist_name.clear();
                    self.persist_library();
                    self.set_toast(format!("Created '{name}'"));
                }
                ui.add_sized(
                    Vec2::new(160.0, 26.0),
                    egui::TextEdit::singleline(&mut self.new_playlist_name)
                        .hint_text("New playlist..."),
                );
            });
        });

        ui.add_space(12.0);

        // No-Premium Spotify Playlist URL Importer (works for ANY public Spotify playlist!)
        show_matte_glass_card(ui, self.theme, 14.0, Margin::symmetric(14.0, 10.0), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Import Spotify Playlist")
                        .font(display_font(12.5))
                        .color(SPOTIFY_GREEN),
                );
                let edit = ui.add_sized(
                    Vec2::new((ui.available_width() - 230.0).max(160.0), 24.0),
                    egui::TextEdit::singleline(&mut self.import_playlist_url)
                        .frame(false)
                        .hint_text("Paste https://open.spotify.com/playlist/... (No Premium needed)"),
                );
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let lbl = if self.importing_playlist {
                    "Importing..."
                } else {
                    "Import"
                };
                if (subtle_glass_button(ui, lbl, true).clicked() || enter)
                    && !self.importing_playlist
                {
                    self.start_import_spotify_playlist();
                }
            });
        });

        ui.add_space(18.0);
        let playlists = self.playlists.clone();
        ui.columns(4, |cols| {
            for (i, pl) in playlists.into_iter().enumerate() {
                let col = &mut cols[i % 4];
                let side = col.available_width().min(190.0);
                let resp = draw_editorial_cover(
                    col,
                    Vec2::splat(side),
                    pl.color_a,
                    pl.color_b,
                    14.0,
                    &pl.id,
                );
                col.add_space(8.0);
                if col
                    .add(
                        egui::Label::new(
                            RichText::new(&pl.name)
                                .font(display_font(13.5))
                                .color(TEXT_PRIMARY),
                        )
                        .truncate()
                        .sense(Sense::click()),
                    )
                    .clicked()
                    || resp.clicked()
                {
                    self.open_playlist(&pl);
                }
                let count = if pl.track_count > 0 {
                    pl.track_count
                } else {
                    pl.track_ids.len()
                };
                col.label(
                    RichText::new(format!("{count} songs"))
                        .font(body_font(11.5))
                        .color(TEXT_MUTED),
                );
                col.add_space(16.0);
            }
        });
    }

    fn render_liked_page(&mut self, ui: &mut egui::Ui, time: f64) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Favorites")
                    .font(display_font(28.0))
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.spotify_connected() && subtle_glass_button(ui, "Sync", false).clicked() {
                    self.sync_spotify_library();
                }
            });
        });
        ui.add_space(16.0);
        thin_divider(ui);
        ui.add_space(4.0);

        let liked = if !self.liked_tracks.is_empty() {
            self.liked_tracks.clone()
        } else {
            self.tracks
                .iter()
                .filter(|t| self.liked_ids.contains(&t.id))
                .cloned()
                .collect()
        };

        if liked.is_empty() {
            ui.add_space(16.0);
            ui.label(
                RichText::new("Connect Spotify to load your Liked Songs, or tap ♥ on any track.")
                    .font(body_font(13.0))
                    .color(TEXT_MUTED),
            );
        } else {
            for (idx, tr) in liked.iter().enumerate() {
                self.render_track_row(ui, idx, tr, time);
            }
        }
    }

    fn render_settings_page(&mut self, ui: &mut egui::Ui) {
        let accent = self.theme.accent();
        ui.label(
            RichText::new("Accounts & Appearance")
                .font(display_font(28.0))
                .color(TEXT_PRIMARY),
        );
        ui.add_space(18.0);

        // Clean 1-click browser Sign In card (zero developer jargon for end users)
        show_matte_glass_card(ui, self.theme, 16.0, Margin::same(20.0), |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Accounts")
                    .font(display_font(16.0))
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                RichText::new("Sign in via your browser to sync playlists and liked songs.")
                    .font(body_font(12.0))
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(14.0);

            // Spotify row
            ui.horizontal(|ui| {
                tiny_dot(
                    ui,
                    if self.spotify_connected() {
                        SPOTIFY_GREEN
                    } else {
                        TEXT_MUTED
                    },
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Spotify")
                            .font(display_font(14.0))
                            .color(TEXT_PRIMARY),
                    );
                    let sub = if self.spotify_connected() {
                        if self.config.spotify_user_name.is_empty() {
                            "Connected".to_string()
                        } else {
                            format!("Signed in as {}", self.config.spotify_user_name)
                        }
                    } else {
                        "Playlists, liked songs & live search".to_string()
                    };
                    ui.label(RichText::new(sub).font(body_font(11.5)).color(TEXT_MUTED));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if self.spotify_connected() {
                        if subtle_glass_button(ui, "Sign out", false).clicked() {
                            self.sign_out_spotify();
                        }
                        if subtle_glass_button(ui, "Sync", false).clicked() {
                            self.sync_spotify_library();
                        }
                    } else {
                        let lbl = if self.spotify_logging_in {
                            "Waiting for browser..."
                        } else {
                            "Sign in with Spotify"
                        };
                        if subtle_glass_button(ui, lbl, true).clicked() && !self.spotify_logging_in {
                            self.start_spotify_login();
                        }
                    }
                });
            });

            ui.add_space(12.0);
            thin_divider(ui);
            ui.add_space(12.0);

            // YouTube Music (Google) row
            ui.horizontal(|ui| {
                tiny_dot(
                    ui,
                    if self.google_connected() {
                        YT_CORAL
                    } else {
                        TEXT_MUTED
                    },
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("YouTube Music")
                            .font(display_font(14.0))
                            .color(TEXT_PRIMARY),
                    );
                    let sub = if self.google_connected() {
                        if self.config.google_user_name.is_empty() {
                            "Connected".to_string()
                        } else {
                            format!("Signed in as {}", self.config.google_user_name)
                        }
                    } else {
                        "Google account playlists, liked music & full audio".to_string()
                    };
                    ui.label(RichText::new(sub).font(body_font(11.5)).color(TEXT_MUTED));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if self.google_connected() {
                        if subtle_glass_button(ui, "Sign out", false).clicked() {
                            self.sign_out_google();
                        }
                        if subtle_glass_button(ui, "Sync", false).clicked() {
                            self.sync_youtube_library();
                        }
                    } else {
                        let lbl = if self.google_logging_in {
                            "Waiting for browser..."
                        } else {
                            "Sign in with Google"
                        };
                        if subtle_glass_button(ui, lbl, true).clicked() && !self.google_logging_in {
                            self.start_google_login();
                        }
                    }
                });
            });

            ui.add_space(12.0);
            thin_divider(ui);
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                tiny_dot(
                    ui,
                    if self.yt_dlp_ready {
                        SPOTIFY_GREEN
                    } else {
                        YT_CORAL
                    },
                );
                ui.label(
                    RichText::new(if self.yt_dlp_ready {
                        "Audio engine ready (yt-dlp)"
                    } else {
                        "For full audio playback run: winget install yt-dlp.yt-dlp"
                    })
                    .font(body_font(11.5))
                    .color(TEXT_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if subtle_text_action(ui, "Re-check").clicked() {
                        self.yt_dlp_ready = is_yt_dlp_available();
                        self.set_toast(if self.yt_dlp_ready {
                            "yt-dlp ready"
                        } else {
                            "yt-dlp not found"
                        });
                    }
                });
            });
        });

        ui.add_space(12.0);

        // Collapsible Developer / Self-host OAuth Keys (hidden by default for end users!)
        let toggle_lbl = if self.show_dev_keys {
            "▾  Advanced (Developer OAuth keys)"
        } else {
            "▸  Advanced (Developer OAuth keys)"
        };
        if subtle_text_action(ui, toggle_lbl).clicked() {
            self.show_dev_keys = !self.show_dev_keys;
        }

        if self.show_dev_keys {
            ui.add_space(8.0);
            show_matte_glass_card(ui, self.theme, 16.0, Margin::same(18.0), |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("One-time App Credentials")
                        .font(display_font(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(
                        "Set these once as a developer (or bake them into release builds via LUMINA_SPOTIFY_CLIENT_ID / LUMINA_GOOGLE_CLIENT_ID).",
                    )
                    .font(body_font(11.5))
                    .color(TEXT_MUTED),
                );
                ui.add_space(10.0);

                ui.label(
                    RichText::new(format!("Spotify Client ID  ·  Redirect: {DEFAULT_REDIRECT_URI}"))
                        .font(body_font(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.text_edit_singleline(&mut self.config.spotify_client_id);
                ui.add_space(8.0);

                ui.label(
                    RichText::new(format!("Google Client ID  ·  Redirect: {GOOGLE_REDIRECT_URI}"))
                        .font(body_font(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.text_edit_singleline(&mut self.config.google_client_id);
                ui.add_space(6.0);

                ui.label(
                    RichText::new("Google Client Secret (Desktop OAuth)")
                        .font(body_font(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.config.google_client_secret).password(true),
                );
                ui.add_space(10.0);

                if subtle_glass_button(ui, "Save Credentials", true).clicked() {
                    let _ = save_config(&self.config);
                    self.set_toast("Saved developer credentials");
                }
            });
        }

        ui.add_space(14.0);

        show_matte_glass_card(ui, self.theme, 16.0, Margin::same(18.0), |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Frosted Glass & Desktop Blur")
                    .font(display_font(15.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(10.0);

            setting_row(ui, "Backdrop Density", |ui| {
                let mut v = self.theme.backdrop_alpha as f32;
                if minimal_line_slider(ui, &mut v, 250.0, 220.0, accent).changed() {
                    self.theme.backdrop_alpha = v.clamp(95.0, 250.0) as u8;
                }
            });
            setting_row(ui, "Ambient Color Pool", |ui| {
                minimal_line_slider(ui, &mut self.theme.glow_intensity, 0.65, 220.0, accent);
            });
            setting_row(ui, "Card Frost Tint", |ui| {
                let mut v = self.theme.surface_tint as f32;
                if minimal_line_slider(ui, &mut v, 16.0, 220.0, accent).changed() {
                    self.theme.surface_tint = v.clamp(4.0, 16.0) as u8;
                }
            });
        });
    }

    fn render_floating_player_capsule(&mut self, ctx: &egui::Context) {
        let win_w = ctx.screen_rect().width();
        let capsule_w = (win_w - 280.0).clamp(520.0, 820.0);
        let accent = self.theme.accent();

        egui::Area::new(egui::Id::new("lumina_floating_capsule"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(60.0, -16.0))
            .show(ctx, |ui| {
                floating_capsule_frame().show(ui, |ui| {
                    ui.set_width(capsule_w);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(220.0, 48.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                if let Some(tr) = self.current_track.clone() {
                                    let is_liked = self.liked_ids.contains(&tr.id);
                                    draw_editorial_cover(
                                        ui,
                                        Vec2::splat(42.0),
                                        tr.accent_rgb,
                                        tr.secondary_rgb,
                                        10.0,
                                        &tr.id,
                                    );
                                    ui.add_space(8.0);
                                    ui.vertical(|ui| {
                                        ui.add_space(4.0);
                                        ui.set_max_width(130.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&tr.title)
                                                    .font(display_font(13.0))
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .truncate(),
                                        );
                                        let sub = if !self.audio_source_label.is_empty() {
                                            format!("{} · {}", tr.artist, self.audio_source_label)
                                        } else {
                                            tr.artist.clone()
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(sub)
                                                    .font(body_font(10.5))
                                                    .color(TEXT_SECONDARY),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    if bare_icon_button(ui, 26.0, is_liked, accent, |p, c, col| {
                                        draw_heart_icon(p, c, 4.8, col, is_liked);
                                    })
                                    .clicked()
                                    {
                                        if is_liked {
                                            self.liked_ids.remove(&tr.id);
                                            self.liked_tracks.retain(|t| t.id != tr.id);
                                        } else {
                                            self.liked_ids.insert(tr.id.clone());
                                            self.liked_tracks.push(tr.clone());
                                        }
                                    }
                                }
                            },
                        );

                        let center_w = (capsule_w - 390.0).max(180.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(center_w, 48.0),
                            Layout::top_down(Align::Center),
                            |ui| {
                                ui.horizontal(|ui| {
                                    let controls_w = 158.0;
                                    ui.add_space(((ui.available_width() - controls_w) * 0.5).max(0.0));
                                    ui.spacing_mut().item_spacing.x = 8.0;

                                    if bare_icon_button(
                                        ui,
                                        24.0,
                                        self.shuffle,
                                        accent,
                                        |p, c, col| draw_shuffle_icon(p, c, 4.4, col),
                                    )
                                    .clicked()
                                    {
                                        self.shuffle = !self.shuffle;
                                    }

                                    if bare_icon_button(ui, 26.0, false, accent, |p, c, col| {
                                        draw_skip_icon(p, c, 5.2, false, col)
                                    })
                                    .clicked()
                                    {
                                        self.prev_track();
                                    }

                                    let (p_rect, p_resp) =
                                        ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                                    let fill = if p_resp.hovered() {
                                        Color32::WHITE
                                    } else {
                                        Color32::from_rgb(242, 244, 250)
                                    };
                                    ui.painter().circle_filled(p_rect.center(), 16.5, fill);
                                    let ink = Color32::from_rgb(10, 11, 16);
                                    if self.is_playing {
                                        draw_pause_icon(ui.painter(), p_rect.center(), 7.4, ink);
                                    } else {
                                        draw_play_icon(ui.painter(), p_rect.center(), 7.4, ink);
                                    }
                                    if p_resp.clicked() {
                                        self.toggle_play_pause();
                                    }

                                    if bare_icon_button(ui, 26.0, false, accent, |p, c, col| {
                                        draw_skip_icon(p, c, 5.2, true, col)
                                    })
                                    .clicked()
                                    {
                                        self.next_track();
                                    }

                                    if bare_icon_button(
                                        ui,
                                        24.0,
                                        self.repeat,
                                        accent,
                                        |p, c, col| draw_repeat_icon(p, c, 4.4, col),
                                    )
                                    .clicked()
                                    {
                                        self.repeat = !self.repeat;
                                    }
                                });

                                let duration = self
                                    .current_track
                                    .as_ref()
                                    .map(|t| t.duration_secs as f32)
                                    .unwrap_or(1.0)
                                    .max(1.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format_time(self.progress_secs))
                                            .font(body_font(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                    let bar_w = (ui.available_width() - 36.0).max(60.0);
                                    minimal_line_slider(
                                        ui,
                                        &mut self.progress_secs,
                                        duration,
                                        bar_w,
                                        Color32::WHITE,
                                    );
                                    ui.label(
                                        RichText::new(format_time(duration))
                                            .font(body_font(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                });
                            },
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;

                            if bare_icon_button(ui, 28.0, self.show_queue, accent, |p, c, col| {
                                draw_queue_icon(p, c, 5.2, col);
                            })
                            .on_hover_text("Up Next")
                            .clicked()
                            {
                                self.show_queue = !self.show_queue;
                            }

                            let mut vol = if self.muted { 0.0 } else { self.volume };
                            if minimal_line_slider(
                                ui,
                                &mut vol,
                                1.0,
                                74.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                            )
                            .changed()
                            {
                                self.volume = vol;
                                self.muted = self.volume <= 0.001;
                                self.audio.set_volume(if self.muted { 0.0 } else { self.volume });
                            }

                            let is_muted = self.muted || self.volume <= 0.001;
                            if bare_icon_button(ui, 24.0, false, accent, |p, c, col| {
                                draw_volume_icon(p, c, 5.2, is_muted, col);
                            })
                            .clicked()
                            {
                                self.muted = !self.muted;
                                self.audio.set_volume(if self.muted { 0.0 } else { self.volume });
                            }
                        });
                    });
                });
            });
    }
}

impl eframe::App for LuminaApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_async();
        self.tick_playback(ctx);
        handle_frameless_resize(ctx, self.is_maximized);

        let time = self.started_at.elapsed().as_secs_f64();

        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                self.aurora.paint(ctx, ui.painter(), rect, time, &self.theme);

                self.render_frameless_titlebar(ctx, ui);
                self.render_sidebar(ui);
                self.render_queue_drawer(ui);
                self.render_main_stage(ui, time);
            });

        self.render_floating_player_capsule(ctx);
    }
}

fn nav_item(
    ui: &mut egui::Ui,
    icon: NavIcon,
    label: &str,
    active: bool,
    accent: Color32,
    mut on_click: impl FnMut(),
) {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());

    if active {
        ui.painter().rect_filled(
            rect,
            Rounding::same(9.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 11),
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            Rounding::same(9.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 5),
        );
    }

    let icon_col = if active { accent } else { TEXT_SECONDARY };
    let text_col = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };

    draw_nav_icon(
        ui.painter(),
        Pos2::new(rect.left() + 15.0, rect.center().y),
        icon,
        icon_col,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 33.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        if active {
            display_font(13.0)
        } else {
            body_font(13.0)
        },
        text_col,
    );

    if resp.clicked() {
        on_click();
    }
    ui.add_space(2.0);
}

fn subtle_glass_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(255, 255, 255, 13)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 6)
    };
    let border = if active {
        Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 9)
    };
    let col = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let btn = egui::Button::new(
        RichText::new(label)
            .font(if active {
                display_font(12.0)
            } else {
                body_font(12.0)
            })
            .color(col),
    )
    .fill(fill)
    .stroke(Stroke::new(1.0_f32, border))
    .rounding(Rounding::same(99.0));

    ui.add(btn)
}

fn subtle_text_action(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(body_font(12.0))
            .color(TEXT_SECONDARY),
    )
    .frame(false);
    ui.add(btn)
}

fn white_play_pill(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(88.0, 32.0), Sense::click());
    let fill = if resp.hovered() {
        Color32::WHITE
    } else {
        Color32::from_rgb(240, 242, 248)
    };
    ui.painter().rect_filled(rect, Rounding::same(99.0), fill);
    let ink = Color32::from_rgb(10, 11, 16);
    draw_play_icon(
        ui.painter(),
        Pos2::new(rect.left() + 24.0, rect.center().y),
        5.6,
        ink,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        display_font(12.5),
        ink,
    );
    resp
}

fn thin_divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [r.left_center(), r.right_center()],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 7)),
    );
}

fn tiny_dot(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 2.6, color);
}

fn setting_row(ui: &mut egui::Ui, label: &str, add_slider: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(146.0, 20.0),
            egui::Label::new(RichText::new(label).font(body_font(12.5)).color(TEXT_SECONDARY)),
        );
        add_slider(ui);
    });
    ui.add_space(6.0);
}

fn handle_frameless_resize(ctx: &egui::Context, is_maximized: bool) {
    if is_maximized {
        return;
    }
    let rect = ctx.screen_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let m = 6.0;
    let left = pos.x <= rect.left() + m;
    let right = pos.x >= rect.right() - m;
    let top = pos.y <= rect.top() + m;
    let bottom = pos.y >= rect.bottom() - m;

    let dir = match (left, right, top, bottom) {
        (true, false, true, false) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (false, true, true, false) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, false, false, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (false, true, false, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, false, false, false) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (false, true, false, false) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (false, false, true, false) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (false, false, false, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };

    if let Some((resize_dir, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
        }
    }
}
