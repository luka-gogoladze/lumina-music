# Privacy Policy — Lumina Music

**Last updated:** December 25, 2026

Lumina Music is an open-source, local-first desktop music player written in Rust. Your privacy is fundamental to how the application is built.

## 1. Data Collection

Lumina Music **does not operate any central servers, analytics, telemetry, or tracking**. We do not collect, sell, rent, or transmit your personal data to any third party.

## 2. Google / YouTube Data API & Spotify OAuth

When you choose to sign in using **Google OAuth 2.0** (`youtube.readonly`) or **Spotify OAuth 2.0 PKCE**:

- Authentication happens directly between your desktop device and Google/Spotify via your web browser and a local loopback callback (`127.0.0.1`).
- Lumina Music only requests **read-only access** to display your account name, playlists, and liked songs inside the app.
- OAuth tokens are stored **exclusively on your local computer** at:
  - Windows: `%APPDATA%\lumina-music\config.json`
  - macOS / Linux: `~/.config/lumina-music/config.json`
- You can sign out at any time inside **Accounts & Appearance**, which immediately deletes the stored tokens from your device. You may also revoke access from your [Google Account Permissions](https://myaccount.google.com/permissions) or [Spotify Apps Settings](https://www.spotify.com/account/apps/).

## 3. Local Library

Playlists you create or import and songs you favorite are stored locally in `library.json` inside the same configuration directory on your device.

## 4. Open Source Transparency

Lumina Music is 100% open source under the MIT License. You can inspect the complete source code at:
https://github.com/luka-gogoladze/lumina-music

## 5. Contact

For privacy questions, please open an issue on GitHub:
https://github.com/luka-gogoladze/lumina-music/issues
