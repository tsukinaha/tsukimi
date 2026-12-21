pub mod control_sidebar;
pub mod danmaku;
pub mod danmaku_cache_map;
pub mod danmaku_client;
pub mod danmaku_popover;
pub mod danmaku_scale_row;
pub mod danmaku_search_dialog;
mod danmaku_sync;
pub mod menu_actions;

#[cfg(target_os = "linux")]
pub mod mpris;
#[cfg(not(target_os = "linux"))]
mod mpris_stub;
pub mod options_matcher;
pub mod page;
pub mod sink;
mod trickplay;
pub mod volume_bar;

pub use danmaku_popover::{
    DanmakuPopover,
    DanmakuPopoverStatus,
};
pub use danmaku_scale_row::DanmakuScaleRow;
pub use volume_bar::VolumeBar;
