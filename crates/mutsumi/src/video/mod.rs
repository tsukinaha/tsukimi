mod backend;
mod error;
#[cfg(target_os = "linux")]
mod layout;
mod mpv;
mod play;
mod player;

pub use backend::*;
pub use error::*;
#[cfg(target_os = "linux")]
pub use layout::*;
pub use mpv::*;
pub use play::*;
pub use player::*;

use gtk::prelude::*;

pub fn init() {
    #[cfg(target_os = "linux")]
    MutsumiVideoLayout::ensure_type();
    #[cfg(target_os = "windows")]
    MPVWin32Area::ensure_type();
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    MPVGLArea::ensure_type();
    MutsumiVideoPlayer::ensure_type();
}
