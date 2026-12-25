# Lumina Music

> **100% Pure Rust** open-source unified **Spotify** & **YouTube Music** native desktop application with a GPU-rendered **Glassmorphism** UI (`eframe` / `egui`). Zero Node.js, zero WebView, zero HTML/CSS/JS.

## Features

- **100% Pure Rust Native Desktop App**: Single lightweight executable built with `eframe`/`egui` and `tokio`.
- **GPU-Rendered Glassmorphism Design**:
  - Dynamic layered ambient orbs that shift colors to match the currently playing track.
  - Translucent frosted glass panels with specular top highlights and soft drop shadows.
  - Live customization sliders for **Frost Opacity**, **Ambient Glow**, and **Corner Roundness**.
- **Unified Spotify & YouTube Music Search**: Concurrent async search (`tokio::join!`) via an extensible `MusicProvider` trait.
- **Cross-Platform Playlists & Queue**: Mix Spotify studio tracks and YouTube Music live sets in one playlist and queue.
- **OAuth2 PKCE + Built-in Demo Mode**: Works immediately with built-in demo data, or plug in your Spotify Client ID / Access Token and YouTube Data API v3 Key in `.env` or inside **Providers & Glass**.

## Project Structure

```text
lumina-music/
├── Cargo.toml                  # Pure Rust dependencies (no npm / no Tauri)
├── src/
│   ├── main.rs                 # Native desktop window entrypoint (eframe)
│   ├── app.rs                  # LuminaApp UI, async search & playback state
│   ├── theme.rs                # Glassmorphism design system, ambient orbs & visualizer
│   ├── models.rs               # Unified Track, Playlist, ProviderKind types
│   └── providers/
│       ├── mod.rs              # Async MusicProvider trait
│       ├── spotify.rs          # Spotify Web API + OAuth2 PKCE
│       ├── youtube_music.rs    # YouTube Data API v3 Music search
│       └── demo.rs             # Built-in cross-platform demo catalog
└── .env.example
```

## Running the Desktop App

```powershell
# Add Cargo to PATH if not already loaded in this terminal
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

cd d:\work\lumina-music
cargo run
```

For an optimized release `.exe` (`target\release\lumina-music.exe`):

```powershell
cargo build --release
```

### Windows Toolchain Note

- **Default MSVC (`stable-x86_64-pc-windows-msvc`)**: Requires the free Visual Studio Build Tools (`VCTools` workload — command-line linker only, no IDE required):
  ```powershell
  winget install Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
  ```
- **Alternative (GNU / MinGW-w64 without VS Build Tools)**: Because this app is 100% Pure Rust (no WebView2/COM), you can also build with `rustup toolchain install stable-x86_64-pc-windows-gnu` and MinGW-w64 (`gcc`).

## Live API Configuration (Optional)

Copy `.env.example` to `.env` or enter credentials inside the **Providers & Glass** tab:

```env
SPOTIFY_CLIENT_ID=your_spotify_client_id
SPOTIFY_ACCESS_TOKEN=your_spotify_oauth_token
YOUTUBE_API_KEY=your_youtube_data_api_v3_key
```

## License

MIT License — see [LICENSE](LICENSE).
