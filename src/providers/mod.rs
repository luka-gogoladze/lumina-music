pub mod demo;
pub mod spotify;
pub mod youtube_music;

use async_trait::async_trait;

use crate::models::{MusicError, ProviderKind, Track};

/// Unified abstraction implemented by every streaming service provider
/// (Spotify, YouTube Music, and future open-source community plugins).
#[async_trait]
pub trait MusicProvider: Send + Sync {
    #[allow(dead_code)]
    fn kind(&self) -> ProviderKind;
    fn is_configured(&self) -> bool;
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>, MusicError>;
}
