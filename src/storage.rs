use crate::models::{LikedCache, Playlist, Settings, Song};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn data_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_DATA_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("monotube");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/monotube")
}

fn read_json<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    let path = data_dir().join(name);
    fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_json<T: serde::Serialize>(name: &str, value: &T) -> std::io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".{name}.tmp"));
    let dst = dir.join(name);
    fs::write(&tmp, serde_json::to_vec(value)?)?;
    fs::rename(tmp, dst)
}

/// Hot-path store. Everything here is loaded synchronously from local disk only,
/// so the app can boot without waiting on the network.
pub struct Store {
    pub liked: LikedCache,
    pub playlists: Vec<Playlist>,
    pub local_liked: Vec<Song>,
    pub settings: Settings,
}

impl Store {
    pub fn load() -> Self {
        Store {
            liked: read_json("liked_cache.json"),
            playlists: read_json("playlists_cache.json"),
            local_liked: read_json("liked_local.json"),
            settings: read_json("settings.json"),
        }
    }

    pub fn save_liked(&self) {
        let _ = write_json("liked_cache.json", &self.liked);
    }
    pub fn save_playlists(&self) {
        let _ = write_json("playlists_cache.json", &self.playlists);
    }
    pub fn save_local_liked(&self) {
        let _ = write_json("liked_local.json", &self.local_liked);
    }
    pub fn save_settings(&self) {
        let _ = write_json("settings.json", &self.settings);
    }

    pub fn liked_is_stale(&self, max_age_secs: u64) -> bool {
        self.liked.songs.is_empty() || now_secs().saturating_sub(self.liked.fetched_at) > max_age_secs
    }

    pub fn set_liked_cache(&mut self, songs: Vec<Song>) {
        self.liked = LikedCache {
            fetched_at: now_secs(),
            songs,
        };
        self.save_liked();
    }

    /// Locally cached likes always win for instant paint; network list is merged in.
    pub fn merged_liked(&self) -> Vec<Song> {
        if self.local_liked.is_empty() {
            return self.liked.songs.clone();
        }
        let mut out = self.liked.songs.clone();
        for local in &self.local_liked {
            if let Some(existing) = out.iter_mut().find(|s| s.youtube_id == local.youtube_id) {
                existing.is_liked = local.is_liked;
            } else if local.is_liked == Some(true) {
                out.insert(0, local.clone());
            }
        }
        out
    }

    pub fn toggle_like_local(&mut self, song: &Song) -> bool {
        let currently = self
            .merged_liked()
            .iter()
            .find(|s| s.youtube_id == song.youtube_id)
            .and_then(|s| s.is_liked)
            .unwrap_or(false);
        let new_state = !currently;
        let mut updated = song.clone();
        updated.is_liked = Some(new_state);
        if let Some(s) = self
            .local_liked
            .iter_mut()
            .find(|s| s.youtube_id == song.youtube_id)
        {
            s.is_liked = Some(new_state);
        } else {
            self.local_liked.push(updated);
        }
        if let Some(s) = self
            .liked
            .songs
            .iter_mut()
            .find(|s| s.youtube_id == song.youtube_id)
        {
            s.is_liked = Some(new_state);
        }
        self.save_local_liked();
        self.save_liked();
        new_state
    }
}
