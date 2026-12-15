mod constants;
mod lyrics;
mod models;
mod player;
mod storage;
mod ui;
mod worker;
mod youtube;

use models::{Playlist, Song};
use storage::Store;
use youtube::YoutubeClient;

fn extract_video_id(input: &str) -> String {
    let input = input.trim();
    if !input.contains("://") && !input.contains('/') && !input.contains('?') {
        return input.to_string();
    }
    if let Some(rest) = input.split("youtu.be/").nth(1) {
        return rest.split(['?', '&', '/']).next().unwrap_or("").to_string();
    }
    if let Some(rest) = input.split("v=").nth(1) {
        return rest.split(['&', '#']).next().unwrap_or("").to_string();
    }
    input.to_string()
}

fn print_song(song: &Song) {
    println!(
        "{}  {}  —  {}  [{}]{}",
        song.youtube_id,
        song.title,
        song.artists,
        song.duration,
        if song.is_explicit { "  E" } else { "" }
    );
}

fn print_playlist(p: &Playlist) {
    println!("{}  {} ({} tracks)", p.id, p.title, p.songs.len());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = Store::load();

    if args.is_empty() {
        let (tx, rx) = worker::spawn_worker(store.settings.clone());
        if let Err(e) = ui::run_ui(store, tx, rx) {
            eprintln!("ui error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let mut client = YoutubeClient::new(store.settings.cookies.clone(), store.settings.data_sync_id.clone());
    let result: Result<(), String> = match args[0].as_str() {
        "search" => {
            let q = args[1..].join(" ");
            if q.is_empty() {
                Err("usage: monotube search <query>".into())
            } else {
                client.search(&q).map(|songs| {
                    for s in &songs {
                        print_song(s);
                    }
                    eprintln!("{} result(s)", songs.len());
                })
            }
        }
        "url" => {
            if args.len() < 2 {
                Err("usage: monotube url <videoId|youtubeUrl>".into())
            } else {
                let id = extract_video_id(&args[1]);
                client.stream_url(&id).map(|u| println!("{u}"))
            }
        }
        "play" => {
            if args.len() < 2 {
                Err("usage: monotube play <videoId|youtubeUrl>".into())
            } else {
                let id = extract_video_id(&args[1]);
                client.stream_url(&id).map(|u| {
                    println!("{u}");
                    let status = std::process::Command::new("mpv")
                        .args(["--no-video", "--really-quiet", "--force-window=no", &u])
                        .status();
                    if let Err(e) = status {
                        eprintln!("mpv not available ({e}); URL printed above");
                    }
                })
            }
        }
        "mix" => {
            if args.len() < 2 {
                Err("usage: monotube mix <videoId>".into())
            } else {
                let id = extract_video_id(&args[1]);
                client.mix(&id).map(|(songs, _)| {
                    for s in &songs {
                        print_song(s);
                    }
                })
            }
        }
        "lyrics" => {
            if args.len() < 3 {
                Err("usage: monotube lyrics <title> <artist> [durationSecs]".into())
            } else {
                let dur: u64 = args.get(3).and_then(|x| x.parse().ok()).unwrap_or(0);
                match client.lyrics(&args[1], &args[2], dur) {
                    Some(l) => {
                        println!("[{}]", l.source);
                        if let Some(p) = l.plain {
                            println!("{p}");
                        } else {
                            for line in l.lines {
                                println!("[{:02}:{:05.2}] {}", line.time_ms / 60000, (line.time_ms % 60000) as f64 / 1000.0, line.text);
                            }
                        }
                        Ok(())
                    }
                    None => Err("no lyrics found".into()),
                }
            }
        }
        "liked" => {
            // Uses the persistent local cache first; only hits network on --refresh.
            if args.iter().any(|a| a == "--refresh") {
                client.playlist_songs("VLLM").map(|songs| {
                    let mut st = store;
                    st.set_liked_cache(songs);
                    for s in st.merged_liked() {
                        print_song(&s);
                    }
                })
            } else {
                let st = store;
                for s in st.merged_liked() {
                    print_song(&s);
                }
                eprintln!("(from local cache; pass --refresh to sync)");
                Ok(())
            }
        }
        "library" => client.liked_playlists().map(|playlists| {
            for p in &playlists {
                print_playlist(p);
            }
        }),
        "playlist" => {
            if args.len() < 2 {
                Err("usage: monotube playlist <playlistId>".into())
            } else {
                client.playlist_songs(&args[1]).map(|songs| {
                    for s in &songs {
                        print_song(s);
                    }
                })
            }
        }
        "like" => {
            if args.len() < 3 {
                Err("usage: monotube like <videoId> <on|off>".into())
            } else {
                let liked = args[2] == "on" || args[2] == "true";
                client.set_like(&extract_video_id(&args[1]), liked)
            }
        }
        "create-playlist" => {
            if args.len() < 3 {
                Err("usage: monotube create-playlist <title> <videoId>...".into())
            } else {
                let ids: Vec<String> = args[2..].iter().map(|x| extract_video_id(x)).collect();
                client
                    .create_playlist(&args[1], "", "PRIVATE", &ids)
                    .map(|v| println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()))
            }
        }
        "-h" | "--help" | "help" => {
            println!(
                "Monotube — YouTube Music player\n\n\
                 UI:  monotube\n\
                 CLI: monotube search <query>\n\
                 \x20    monotube play <videoId|url>\n\
                 \x20    monotube url <videoId|url>\n\
                 \x20    monotube mix <videoId>\n\
                 \x20    monotube lyrics <title> <artist> [secs]\n\
                 \x20    monotube liked [--refresh]\n\
                 \x20    monotube library\n\
                 \x20    monotube playlist <id>\n\
                 \x20    monotube like <videoId> <on|off>\n\
                 \x20    monotube create-playlist <title> [videoId...]\n\n\
                 Data: {}",
                storage::data_dir().display()
            );
            Ok(())
        }
        other => Err(format!("unknown command: {other}. Try --help")),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
