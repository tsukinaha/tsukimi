use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        OnceLock,
        RwLock,
    },
};

use once_cell::sync::Lazy;
pub mod settings;
pub use self::settings::Settings;
use crate::{
    client::jellyfin_client::JELLYFIN_CLIENT,
    utils::spawn_tokio_blocking,
};
pub static SETTINGS: Lazy<Settings> = Lazy::new(Settings::default);

static CACHE_PATH: Lazy<PathBuf> = Lazy::new(|| gtk::glib::user_cache_dir().join("tsukimi"));

pub async fn jellyfin_cache_path() -> PathBuf {
    static CREATED_DIRS: OnceLock<RwLock<HashSet<PathBuf>>> = OnceLock::new();
    let created_dirs = CREATED_DIRS.get_or_init(|| RwLock::new(HashSet::new()));

    let path = CACHE_PATH.join(&JELLYFIN_CLIENT.session().server_name_hash);
    if created_dirs.read().is_ok_and(|dirs| dirs.contains(&path)) {
        return path;
    }

    let path_for_create = path.clone();
    spawn_tokio_blocking(move || {
        std::fs::create_dir_all(&path_for_create).expect("Failed to create directory");
    })
    .await;

    if let Ok(mut dirs) = created_dirs.write() {
        dirs.insert(path.clone());
    }
    path
}
