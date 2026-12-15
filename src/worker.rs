use crate::models::{Lyrics, Playlist, Song};
use crate::storage::Store;
use crate::youtube::YoutubeClient;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

pub enum Cmd {
    RefreshLiked,
    RefreshLibrary,
    Search(String),
    Resolve { song: Song },
    Mix(String),
    PlaylistSongs(String),
    Like { id: String, liked: bool },
    Lyrics { title: String, artist: String, duration: u64 },
}

pub enum Evt {
    Liked(Vec<Song>),
    Playlists(Vec<Playlist>),
    Search(String, Vec<Song>),
    Stream { song: Song, result: Result<String, String> },
    Mix(Vec<Song>),
    PlaylistSongs(String, Vec<Song>),
    LikeDone { id: String, ok: bool },
    Lyrics(Lyrics),
}

pub fn spawn_worker(store_settings: crate::models::Settings) -> (Sender<Cmd>, Receiver<Evt>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (evt_tx, evt_rx) = mpsc::channel::<Evt>();
    thread::spawn(move || {
        let mut client = YoutubeClient::new(store_settings.cookies.clone(), store_settings.data_sync_id.clone());
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                Cmd::RefreshLiked => {
                    let songs = client.playlist_songs("VLLM").unwrap_or_default();
                    let _ = evt_tx.send(Evt::Liked(songs));
                }
                Cmd::RefreshLibrary => {
                    let playlists = client.liked_playlists().unwrap_or_default();
                    let _ = evt_tx.send(Evt::Playlists(playlists));
                }
                Cmd::Search(q) => {
                    let songs = client.search(&q).unwrap_or_default();
                    let _ = evt_tx.send(Evt::Search(q, songs));
                }
                Cmd::Resolve { song } => {
                    let result = client.stream_url(&song.youtube_id);
                    let _ = evt_tx.send(Evt::Stream { song, result });
                }
                Cmd::Mix(id) => {
                    let songs = client.mix(&id).map(|(s, _)| s).unwrap_or_default();
                    let _ = evt_tx.send(Evt::Mix(songs));
                }
                Cmd::PlaylistSongs(id) => {
                    let songs = client.playlist_songs(&id).unwrap_or_default();
                    let _ = evt_tx.send(Evt::PlaylistSongs(id, songs));
                }
                Cmd::Like { id, liked } => {
                    let ok = client.set_like(&id, liked).is_ok();
                    let _ = evt_tx.send(Evt::LikeDone { id, ok });
                }
                Cmd::Lyrics { title, artist, duration } => {
                    if let Some(lyrics) = client.lyrics(&title, &artist, duration) {
                        let _ = evt_tx.send(Evt::Lyrics(lyrics));
                    }
                }
            }
        }
    });
    (cmd_tx, evt_rx)
}

pub fn parse_liked_fallback(v: &Value) -> Vec<Song> {
    crate::youtube::collect_songs(v)
}

pub fn now_string() -> String {
    let secs = crate::storage::now_secs();
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    format!("{:02}:{:02}", h, m)
}

#[allow(dead_code)]
pub fn wait(ms: u64) {
    thread::sleep(Duration::from_millis(ms));
}

pub fn liked_from_store(store: &Store) -> Vec<Song> {
    store.merged_liked()
}
