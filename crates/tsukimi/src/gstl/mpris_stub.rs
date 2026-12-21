use anyhow::Result;

use super::player::{
    MusicPlayer,
    imp::ListRepeatMode,
};

impl MusicPlayer {
    pub async fn initialize_mpris(&self) -> Result<()> {
        Ok(())
    }

    pub fn notify_mpris_seeked(&self, _position: i64) {}

    pub fn notify_mpris_song_changed(&self, _has_prev: bool, _has_next: bool) {}

    pub fn notify_mpris_playing(&self) {}

    pub fn notify_mpris_paused(&self) {}

    pub fn notify_mpris_stopped(&self) {}

    #[allow(dead_code)]
    pub fn notify_mpris_loop_status(&self, _status: ListRepeatMode) {}
}
