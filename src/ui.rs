use crate::models::{Lyrics, Playlist, Song};
use crate::player::Player;
use crate::storage::Store;
use crate::worker::{now_string, Cmd, Evt};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use std::io::{self, Write};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

type Rgb = (u8, u8, u8);
const BG: Rgb = (16, 14, 20);
const SURFACE: Rgb = (27, 24, 34);
const SURFACE_HI: Rgb = (38, 34, 48);
const PRIMARY: Rgb = (208, 188, 255);
const ON_PRIMARY: Rgb = (40, 28, 70);
const SECONDARY: Rgb = (239, 184, 200);
const TERTIARY: Rgb = (127, 214, 194);
const TEXT: Rgb = (234, 229, 240);
const MUTED: Rgb = (150, 142, 165);
const DANGER: Rgb = (242, 139, 130);

fn fg(c: Rgb) -> String {
    format!("\x1b[38;2;{};{};{}m", c.0, c.1, c.2)
}
fn bg(c: Rgb) -> String {
    format!("\x1b[48;2;{};{};{}m", c.0, c.1, c.2)
}
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    (
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t) as u8,
    )
}
fn fit(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for ch in s.chars() {
        if count >= n {
            break;
        }
        if ch == '\n' || ch == '\r' {
            continue;
        }
        out.push(ch);
        count += 1;
    }
    while count < n {
        out.push(' ');
        count += 1;
    }
    out
}
fn trunc(s: &str, n: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= n {
            out.pop();
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}
fn seg(text: &str, width: usize, f: Rgb, b: Rgb) -> String {
    format!("{}{}{}", fg(f), bg(b), fit(text, width))
}
fn blend_list(t: Rgb, b: Rgb, alpha: f32) -> Rgb {
    mix(b, t, alpha)
}

struct App {
    store: Store,
    player: Player,
    tx: Sender<Cmd>,
    rx: Receiver<Evt>,
    tab: usize,
    sel: usize,
    home: Vec<Song>,
    search_results: Vec<Song>,
    search_query: String,
    input_mode: bool,
    liked: Vec<Song>,
    playlists: Vec<Playlist>,
    playlist_open: Option<(String, String, Vec<Song>)>,
    current: Option<Song>,
    lyrics: Option<Lyrics>,
    pending: usize,
    status: String,
    status_at: Instant,
    nav_y: f32,
    fade: f32,
    scroll: f32,
    started: Instant,
    prev_tab: usize,
    lyric_song: Option<String>,
}

impl App {
    fn new(store: Store, tx: Sender<Cmd>, rx: Receiver<Evt>) -> Self {
        let liked = store.merged_liked();
        let home = liked.iter().take(10).cloned().collect();
        App {
            store,
            player: Player::new(),
            tx,
            rx,
            tab: 0,
            sel: 0,
            home,
            search_results: Vec::new(),
            search_query: String::new(),
            input_mode: false,
            liked,
            playlists: Vec::new(),
            playlist_open: None,
            current: None,
            lyrics: None,
            pending: 0,
            status: String::new(),
            status_at: Instant::now() - Duration::from_secs(10),
            nav_y: 0.0,
            fade: 1.0,
            scroll: 0.0,
            started: Instant::now(),
            prev_tab: 0,
            lyric_song: None,
        }
    }

    fn status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_at = Instant::now();
    }

    fn songs(&self) -> Vec<Song> {
        match self.tab {
            0 => self.home.clone(),
            1 => self.search_results.clone(),
            2 => {
                if let Some((_, _, songs)) = &self.playlist_open {
                    songs.clone()
                } else {
                    Vec::new()
                }
            }
            3 => self.liked.clone(),
            _ => {
                if let Some(s) = &self.current {
                    vec![s.clone()]
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn selected(&self) -> Option<Song> {
        let list = self.songs();
        list.get(self.sel).cloned()
    }

    fn set_tab(&mut self, tab: usize) {
        if tab != self.tab {
            self.prev_tab = self.tab;
            self.tab = tab;
            self.sel = 0;
            self.scroll = 0.0;
            self.fade = 0.0;
            self.input_mode = false;
        }
    }

    fn select(&mut self, idx: usize) {
        let len = if self.tab == 2 && self.playlist_open.is_none() {
            self.playlists.len()
        } else {
            self.songs().len()
        };
        if len > 0 {
            self.sel = idx.min(len - 1);
        } else {
            self.sel = 0;
        }
    }

    fn start_selected(&mut self, mix: bool) {
        if self.tab == 2 && self.playlist_open.is_none() {
            if let Some(p) = self.playlists.get(self.sel).cloned() {
                self.pending += 1;
                let _ = self.tx.send(Cmd::PlaylistSongs(p.id.clone()));
                self.playlist_open = Some((p.id, p.title, Vec::new()));
                self.sel = 0;
                self.seen_status("loading");
            }
            return;
        }
        let Some(song) = self.selected() else { return };
        if !song.is_available {
            self.status("song unavailable");
            return;
        }
        self.current = Some(song.clone());
        self.lyrics = None;
        self.lyric_song = Some(song.youtube_id.clone());
        self.pending += 1;
        self.status("loading stream");
        let _ = self.tx.send(Cmd::Resolve { song: song.clone() });
        if mix {
            self.pending += 1;
            let _ = self.tx.send(Cmd::Mix(song.youtube_id.clone()));
        }
        let dur = song.duration_secs().unwrap_or(0);
        self.pending += 1;
        let _ = self.tx.send(Cmd::Lyrics {
            title: song.title.clone(),
            artist: song.artists.clone(),
            duration: dur,
        });
    }

    fn seen_status(&mut self, msg: &str) {
        self.status(msg.to_string());
        self.status_at = Instant::now();
    }

    fn next_prev(&mut self, delta: i32) {
        let len = self.songs().len();
        if len == 0 {
            return;
        }
        let idx = (self.sel as i32 + delta).rem_euclid(len as i32) as usize;
        self.sel = idx;
        self.start_selected(false);
    }

    fn toggle_like(&mut self) {
        let Some(song) = self.selected().or_else(|| self.current.clone()) else { return };
        let new_state = self.store.toggle_like_local(&song);
        self.liked = self.store.merged_liked();
        if let Some(s) = self.home.iter_mut().find(|s| s.youtube_id == song.youtube_id) {
            s.is_liked = Some(new_state);
        }
        for s in self.search_results.iter_mut() {
            if s.youtube_id == song.youtube_id {
                s.is_liked = Some(new_state);
            }
        }
        if let Some((_, _, songs)) = self.playlist_open.as_mut() {
            for s in songs.iter_mut() {
                if s.youtube_id == song.youtube_id {
                    s.is_liked = Some(new_state);
                }
            }
        }
        if let Some(c) = self.current.as_mut() {
            if c.youtube_id == song.youtube_id {
                c.is_liked = Some(new_state);
            }
        }
        self.pending += 1;
        let _ = self.tx.send(Cmd::Like { id: song.youtube_id.clone(), liked: new_state });
        self.status(if new_state { "liked" } else { "unliked" });
    }

    fn refresh(&mut self) {
        self.pending += 2;
        let _ = self.tx.send(Cmd::RefreshLiked);
        let _ = self.tx.send(Cmd::RefreshLibrary);
        self.status("syncing");
    }

    fn handle_evt(&mut self, evt: Evt) {
        match evt {
            Evt::Liked(songs) => {
                self.pending = self.pending.saturating_sub(1);
                let mut merged = songs;
                for local in &self.store.local_liked {
                    if let Some(s) = merged.iter_mut().find(|s| s.youtube_id == local.youtube_id) {
                        s.is_liked = local.is_liked;
                    }
                }
                if !merged.is_empty() {
                    self.store.set_liked_cache(merged);
                    self.status("liked synced");
                } else {
                    self.status("using local cache");
                }
                self.liked = self.store.merged_liked();
                if self.home.is_empty() {
                    self.home = self.liked.iter().take(10).cloned().collect();
                }
            }
            Evt::Playlists(lists) => {
                self.pending = self.pending.saturating_sub(1);
                let mut list = lists;
                list.insert(
                    0,
                    Playlist {
                        id: "VLLM".into(),
                        title: "Liked Music".into(),
                        cover_href: String::new(),
                        hidden: false,
                        playlist_type: crate::models::PlaylistType::Saved,
                        songs: Vec::new(),
                    },
                );
                self.playlists = list;
                self.store.playlists = self.playlists.clone();
                self.store.save_playlists();
                self.status("library synced");
            }
            Evt::Search(q, songs) => {
                self.pending = self.pending.saturating_sub(1);
                if q == self.search_query {
                    self.search_results = songs;
                    self.sel = 0;
                    self.scroll = 0.0;
                }
            }
            Evt::Stream { song, result } => {
                self.pending = self.pending.saturating_sub(1);
                match result {
                    Ok(url) => {
                        let dur = song.duration_secs().unwrap_or(0);
                        self.player.play(&url, dur);
                        if let Some(c) = self.current.as_mut() {
                            if c.youtube_id == song.youtube_id {
                                c.duration = if song.duration.is_empty() {
                                    format!("{}:{:02}", dur / 60, dur % 60)
                                } else {
                                    song.duration.clone()
                                };
                            }
                        }
                        if self.player.simulated {
                            self.status("mpv missing · simulated");
                        } else {
                            self.status(format!("playing {}", song.title));
                        }
                        self.pending += 1;
                        let _ = self.tx.send(Cmd::Mix(song.youtube_id.clone()));
                    }
                    Err(e) => self.status(format!("stream failed: {e}")),
                }
            }
            Evt::Mix(songs) => {
                self.pending = self.pending.saturating_sub(1);
                let mut out = Vec::new();
                if let Some(c) = &self.current {
                    out.push(c.clone());
                }
                for s in songs {
                    if !out.iter().any(|x| x.youtube_id == s.youtube_id) {
                        out.push(s);
                    }
                }
                self.home = out;
            }
            Evt::PlaylistSongs(id, songs) => {
                self.pending = self.pending.saturating_sub(1);
                if let Some((pid, _, list)) = self.playlist_open.as_mut() {
                    if *pid == id {
                        *list = songs;
                        self.sel = 0;
                        self.status("loaded");
                    }
                }
            }
            Evt::LikeDone { ok, .. } => {
                self.pending = self.pending.saturating_sub(1);
                if !ok {
                    self.status("like sync failed");
                }
            }
            Evt::Lyrics(lyrics) => {
                self.pending = self.pending.saturating_sub(1);
                if self.current.is_some() {
                    self.lyrics = Some(lyrics);
                }
            }
        }
    }

    fn tick_animations(&mut self, dt: f32) {
        let target = self.tab as f32;
        self.nav_y += (target - self.nav_y) * (1.0 - (-dt * 12.0).exp());
        if (target - self.nav_y).abs() < 0.001 {
            self.nav_y = target;
        }
        if self.fade < 1.0 {
            self.fade = (self.fade + dt * 4.5).min(1.0);
        }
        let target_scroll = self.sel as f32;
        self.scroll += (target_scroll - self.scroll) * (1.0 - (-dt * 14.0).exp());
    }

    fn handle_input(&mut self) -> bool {
        let mut quit = false;
        while event::poll(Duration::from_millis(0)).unwrap_or(false) {
            let Ok(ev) = event::read() else { break };
            let Event::Key(key) = ev else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                quit = true;
                continue;
            }
            if self.input_mode {
                match key.code {
                    KeyCode::Enter => {
                        self.input_mode = false;
                        let q = self.search_query.trim().to_string();
                        if !q.is_empty() {
                            self.pending += 1;
                            let _ = self.tx.send(Cmd::Search(q));
                            self.status("searching");
                        }
                    }
                    KeyCode::Esc => self.input_mode = false,
                    KeyCode::Backspace => {
                        self.search_query.pop();
                    }
                    KeyCode::Char(c) => {
                        if self.search_query.chars().count() < 60 {
                            self.search_query.push(c);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match key.code {
                KeyCode::Char('q') => quit = true,
                KeyCode::Tab => self.set_tab((self.tab + 1) % 5),
                KeyCode::BackTab => self.set_tab((self.tab + 4) % 5),
                KeyCode::Char(c @ '1'..='5') => self.set_tab(c as usize - '1' as usize),
                KeyCode::Down | KeyCode::Char('j') => {
                    if key.code == KeyCode::Char('j') && self.tab == 2 && self.playlist_open.is_some() && self.sel == self.songs().len().saturating_sub(1) {
                        self.sel = (self.sel + 1).min(self.songs().len().saturating_sub(1));
                    }
                    self.select(self.sel + 1);
                }
                KeyCode::Up | KeyCode::Char('k') => self.select(self.sel.saturating_sub(1)),
                KeyCode::PageDown => self.select(self.sel + 8),
                KeyCode::PageUp => self.select(self.sel.saturating_sub(8)),
                KeyCode::Home => self.sel = 0,
                KeyCode::End => self.sel = usize::MAX,
                KeyCode::Enter => {
                    if self.tab == 2 && self.playlist_open.is_some() {
                        self.start_selected(false);
                    } else {
                        self.start_selected(true);
                    }
                }
                KeyCode::Char(' ') => {
                    if self.current.is_some() {
                        self.player.toggle_pause();
                        self.status(if self.player.paused() { "paused" } else { "resumed" });
                    } else if self.tab == 2 && self.playlist_open.is_none() {
                        self.start_selected(false);
                    }
                }
                KeyCode::Char('n') => self.next_prev(1),
                KeyCode::Char('p') => self.next_prev(-1),
                KeyCode::Char('l') => self.toggle_like(),
                KeyCode::Char('/') | KeyCode::Char('s') => {
                    if !(key.code == KeyCode::Char('s') && self.tab != 1) {
                        self.set_tab(1);
                        self.input_mode = true;
                    }
                }
                KeyCode::Char('r') => self.refresh(),
                KeyCode::Char('m') => {
                    if let Some(s) = self.current.clone() {
                        self.pending += 1;
                        let _ = self.tx.send(Cmd::Mix(s.youtube_id));
                        self.status("loading mix");
                    }
                }
                KeyCode::Esc => {
                    if self.tab == 2 && self.playlist_open.is_some() {
                        self.playlist_open = None;
                        self.sel = 0;
                    }
                }
                _ => {}
            }
        }
        quit
    }

    fn spinner(&self) -> &'static str {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let idx = ((self.started.elapsed().as_millis() / 80) as usize) % FRAMES.len();
        FRAMES[idx]
    }

    fn render(&self, w: usize, h: usize) -> String {
        if w < 40 || h < 12 {
            return format!("{}Monotube — terminal too small ({}x{}){}", fg(TEXT), w, h, "\x1b[0m");
        }
        let t = self.started.elapsed().as_secs_f32();
        let alpha = self.fade.clamp(0.0, 1.0);
        let mut rows: Vec<String> = Vec::with_capacity(h);

        // Top bar
        let syncing = self.pending > 0;
        let right_text = if syncing {
            format!("{} syncing  {}", self.spinner(), now_string())
        } else {
            format!("ready  {}", now_string())
        };
        let brand = " ◉ MONOTUBE";
        let tab_names = ["Home", "Search", "Library", "Liked", "Now Playing"];
        let center = format!("  {}  ", tab_names[self.tab]);
        let mut top = String::new();
        let left_w = 14.min(w);
        top.push_str(&format!("{}{}", bg(SURFACE), fg(PRIMARY)));
        top.push_str(&fit(brand, left_w));
        let rem = w - left_w - 23;
        top.push_str(&format!("{}{}", fg(blend_list(MUTED, BG, alpha)), fit(&center, rem)));
        top.push_str(&format!("{}{}", fg(if syncing { TERTIARY } else { MUTED }), fit(&right_text, 23)));
        top.push_str("\x1b[0m");
        rows.push(top);

        let wide = w >= 100;
        let side_w = if wide { 22 } else { 8 };
        let right_w = if w >= 116 { 36 } else { 0 };
        let main_w = w.saturating_sub(side_w + right_w).max(10);
        let body_h = h.saturating_sub(2);

        // Sidebar
        let icons = ["⌂", "⌕", "▤", "♥", "♫"];
        let labels = ["Home", "Search", "Library", "Liked", "Now Playing"];
        let mut side_rows: Vec<String> = Vec::with_capacity(body_h);
        for r in 0..body_h {
            // each tab slot = 3 rows, starting at 1
            let mut line = String::new();
            let mut used = false;
            for i in 0..5usize {
                let start = 1 + i * 3;
                if r >= start && r < start + 3 {
                    let offset = r - start;
                    let active_amt = (1.0 - (i as f32 - self.nav_y).abs()).clamp(0.0, 1.0);
                    let pill = if offset == 0 || offset == 2 {
                        // rounded pill edges: dimmer ends
                        mix(SURFACE, PRIMARY, active_amt * 0.55 * alpha)
                    } else {
                        mix(SURFACE, PRIMARY, active_amt * alpha)
                    };
                    let f = if offset == 1 {
                        if active_amt > 0.5 {
                            mix(TEXT, ON_PRIMARY, active_amt)
                        } else {
                            blend_list(MUTED, BG, alpha)
                        }
                    } else {
                        pill
                    };
                    let content = if offset == 1 {
                        if wide {
                            format!("  {}  {}", icons[i], labels[i])
                        } else {
                            format!("   {}   ", icons[i])
                        }
                    } else {
                        String::new()
                    };
                    line.push_str(&format!("{}{}{}", bg(pill), fg(f), fit(&content, side_w)));
                    used = true;
                    break;
                }
            }
            if !used {
                if wide && r >= body_h.saturating_sub(7) && r < body_h.saturating_sub(1) {
                    let hints = ["", "tab   view", "space play/pause", "l     like", "/     search", "r     sync", "q     quit"];
                    let idx = r - (body_h.saturating_sub(7));
                    line.push_str(&format!("{}{}{}", bg(SURFACE), fg(MUTED), fit(hints[idx], side_w)));
                } else {
                    line.push_str(&format!("{}{}", bg(SURFACE), fit("", side_w)));
                }
            }
            side_rows.push(format!("{}{}\x1b[0m", bg(SURFACE), line));
        }

        // Main panel rows
        let mut main_rows: Vec<String> = Vec::with_capacity(body_h);
        let name = if self.store.settings.name.trim().is_empty() { "Mono" } else { self.store.settings.name.trim() };
        let header_title: String = match self.tab {
            0 => format!("Welcome back, {name}."),
            1 => "Search".to_string(),
            2 => {
                if let Some((_, title, _)) = &self.playlist_open {
                    title.clone()
                } else {
                    "Library".to_string()
                }
            }
            3 => "Liked Songs".to_string(),
            _ => "Now Playing".to_string(),
        };
        let header_sub = match self.tab {
            0 => format!("{} tracks", self.home.len()),
            1 => {
                if self.input_mode {
                    format!("> {}█", self.search_query)
                } else if self.search_results.is_empty() {
                    String::from("press / to search")
                } else {
                    format!("{} results", self.search_results.len())
                }
            }
            2 => {
                if let Some((_, _, songs)) = &self.playlist_open {
                    format!("{} tracks", songs.len())
                } else {
                    format!("{} playlists", self.playlists.len())
                }
            }
            3 => format!("{} tracks · local cache", self.liked.len()),
            _ => String::from("Player"),
        };
        let main_bg = mix(BG, SURFACE, 0.25);
        main_rows.push(format!(
            "{}{}{}",
            bg(main_bg),
            fg(blend_list(PRIMARY, main_bg, alpha)),
            fit(&format!("  {}", header_title), main_w),
        ));
        main_rows.push(format!(
            "{}{}{}",
            bg(main_bg),
            fg(blend_list(MUTED, main_bg, alpha)),
            fit(&format!("  {}", header_sub), main_w),
        ));
        let list_h = body_h.saturating_sub(4);
        let item_h = 2usize;
        let visible = (list_h / item_h).max(1);

        if self.tab == 2 && self.playlist_open.is_none() {
            let mut scroll_start = 0usize;
            if self.sel >= visible {
                scroll_start = self.sel + 1 - visible;
            }
            for k in 0..visible {
                let idx = scroll_start + k;
                if let Some(p) = self.playlists.get(idx) {
                    let selected = idx == self.sel;
                    let sel_amt = if selected { 1.0 } else { 0.0 };
                    let bgc = mix(main_bg, SURFACE_HI, sel_amt * alpha);
                    let marker = if selected { format!("{}▌", fg(PRIMARY)) } else { format!("{} ", fg(main_bg)) };
                    let title = trunc(&p.title, main_w.saturating_sub(10));
                    let line1 = format!("{} {}{}", marker, fg(blend_list(TEXT, main_bg, alpha * 0.9 + 0.1)), fit(&format!(" ♪  {}", title), main_w.saturating_sub(1)));
                    let sub = format!("    {} · {}", match p.playlist_type { crate::models::PlaylistType::Saved => "Saved", crate::models::PlaylistType::CreatedByUser => "Your playlist", _ => "Autogenerated" }, p.id);
                    let line2 = format!(" {} {}{}", fg(main_bg), fg(blend_list(MUTED, main_bg, alpha)), fit(&sub, main_w.saturating_sub(1)));
                    main_rows.push(format!("{}{}\x1b[0m", bg(bgc), line1));
                    main_rows.push(format!("{}{}\x1b[0m", bg(bgc), line2));
                } else {
                    main_rows.push(seg("", main_w, TEXT, main_bg));
                    main_rows.push(seg("", main_w, TEXT, main_bg));
                }
            }
        } else {
            let list = self.songs();
            let target_scroll = self.scroll;
            let max_scroll = list.len().saturating_sub(visible);
            let scroll_start = (target_scroll.round() as usize).min(max_scroll);
            for k in 0..visible {
                let idx = scroll_start + k;
                if let Some(song) = list.get(idx) {
                    let selected = idx == self.sel;
                    let selected_playing = self.current.as_ref().map(|c| c.youtube_id == song.youtube_id).unwrap_or(false);
                    let sel_amt = if selected { 1.0 } else { 0.0 };
                    let bgc = mix(main_bg, SURFACE_HI, sel_amt * alpha);
                    let marker = if selected { "▌" } else { " " };
                    let play_glyph = if selected_playing {
                        if self.player.paused() { "⏸" } else { "▶" }
                    } else {
                        "♪"
                    };
                    let dur = if song.duration.is_empty() { "--:--" } else { song.duration.as_str() };
                    let like_glyph = if song.is_liked == Some(true) { "♥" } else { "♡" };
                    let title_w = main_w.saturating_sub(16 + dur.len());
                    let title = trunc(&song.title, title_w);
                    let line1 = format!(
                        "{}{}{}{}",
                        bg(bgc),
                        fg(mix(main_bg, PRIMARY, if selected { 1.0 } else { 0.0 })),
                        fit(&format!(" {}", marker), 2),
                        format!(
                            "{}{}{}",
                            fg(blend_list(if selected_playing { PRIMARY } else { TEXT }, main_bg, if selected { 1.0 } else { alpha * 0.85 + 0.15 })),
                            fit(&format!("{}  {}", play_glyph, title), main_w.saturating_sub(2 + 1 + dur.len() + 1 + 1)),
                            fg(blend_list(MUTED, main_bg, alpha))
                        )
                    );
                    let line1 = format!(
                        "{}{}{}{}{}{}{}{}",
                        bg(bgc),
                        fg(mix(main_bg, PRIMARY, if selected { 1.0 } else { 0.0 })),
                        fit(&format!(" {}", marker), 2),
                        fg(blend_list(if selected_playing { PRIMARY } else { TEXT }, main_bg, if selected { 1.0 } else { 0.85 * alpha + 0.15 })),
                        fit(&format!("{}  {}", play_glyph, title), main_w.saturating_sub(2 + 1 + dur.len() + 1 + 1)),
                        fg(blend_list(MUTED, main_bg, alpha)),
                        fit(&format!(" {} {}", dur, like_glyph), dur.len() + 3),
                        fit("", main_w.saturating_sub(2 + (main_w.saturating_sub(2 + 1 + dur.len() + 1 + 1)) + dur.len() + 3)),
                    );
                    let meta = format!(
                        "    {}{}",
                        trunc(&song.artists, main_w.saturating_sub(18)),
                        if song.is_explicit { "  ·  E" } else { "" }
                    );
                    let line2 = format!(
                        "{}{}{}",
                        bg(bgc),
                        fg(blend_list(MUTED, main_bg, alpha * 0.9 + 0.1)),
                        fit(&meta, main_w)
                    );
                    main_rows.push(format!("{}\x1b[0m", line1));
                    main_rows.push(format!("{}\x1b[0m", line2));
                } else {
                    main_rows.push(seg("", main_w, TEXT, main_bg));
                    main_rows.push(seg("", main_w, TEXT, main_bg));
                }
            }
        }
        // Fill remaining main rows, then status/hints
        while main_rows.len() < body_h.saturating_sub(2) {
            main_rows.push(seg("", main_w, TEXT, main_bg));
        }
        let status_line = if !self.status.is_empty() && self.status_at.elapsed() < Duration::from_secs(4) {
            self.status.clone()
        } else {
            match self.tab {
                2 if self.playlist_open.is_some() => String::from("enter play · esc back · l like · space pause"),
                2 => String::from("enter open playlist · r sync library"),
                1 => String::from("type query · enter search · esc cancel"),
                3 => String::from("enter play · l toggle like · r sync"),
                _ => String::from("enter play + mix · j/k move · l like · tab views"),
            }
        };
        main_rows.push(format!(
            "{}{}{}",
            bg(main_bg),
            fg(blend_list(TERTIARY, main_bg, alpha)),
            fit(&format!("  {}", status_line), main_w)
        ));
        main_rows.push(seg("", main_w, TEXT, main_bg));

        // Right now-playing panel
        let mut right_rows: Vec<String> = Vec::with_capacity(body_h);
        if right_w > 0 {
            let rbg = SURFACE;
            let inner = right_w.saturating_sub(2);
            let song = self.current.as_ref();
            let art_h = 9usize.min(body_h / 3).max(4);
            for r in 0..art_h {
                let mut line = String::new();
                for c in 0..right_w {
                    // animated gradient artwork block
                    let wave = ((c as f32 * 0.22 + r as f32 * 0.35 - t * 1.2).sin() * 0.5 + 0.5);
                    let base = mix(PRIMARY, SECONDARY, (c as f32 / right_w as f32 + wave * 0.4) % 1.0);
                    let c2 = if r == 0 || r == art_h - 1 || c == 0 || c == right_w - 1 {
                        rbg
                    } else {
                        mix(rbg, base, 0.55 + 0.25 * wave)
                    };
                    line.push_str(&format!("{} ", bg(c2)));
                }
                if r == art_h / 2 {
                    // overlay glyph
                    let glyph = "  ♫  ";
                    let start = right_w.saturating_sub(glyph.len()) / 2;
                    let mut overlay = String::new();
                    for (ci, ch) in format!("{}{}{}", " ".repeat(start), glyph, " ".repeat(right_w)).chars().take(right_w).enumerate() {
                        let wave = ((ci as f32 * 0.22 + r as f32 * 0.35 - t * 1.2).sin() * 0.5 + 0.5);
                        let base = mix(PRIMARY, SECONDARY, (ci as f32 / right_w as f32 + wave * 0.4) % 1.0);
                        let c2 = mix(rbg, base, 0.55 + 0.25 * wave);
                        overlay.push_str(&format!("{}{}{}", bg(c2), fg(ON_PRIMARY), ch));
                    }
                    line = overlay;
                }
                right_rows.push(format!("{}{}\x1b[0m", bg(rbg), line));
            }
            right_rows.push(seg("", right_w, TEXT, rbg));
            let title = song.map(|s| s.title.clone()).unwrap_or_else(|| "Not playing".into());
            let artist = song.map(|s| s.artists.clone()).unwrap_or_else(|| "Select a track".into());
            for chunk in wrap_chars(&title, inner).into_iter().take(2) {
                right_rows.push(format!("{}{}{}", bg(rbg), fg(TEXT), fit(&format!(" {}", chunk), right_w)));
            }
            right_rows.push(format!("{}{}{}", bg(rbg), fg(MUTED), fit(&format!(" {}", trunc(&artist, inner)), right_w)));
            right_rows.push(seg("", right_w, TEXT, rbg));
            // animated equalizer
            let bars = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
            let mut eq = String::new();
            for i in 0..inner.min(20) {
                let v = if self.player.active && !self.player.paused() {
                    let s = ((t * 4.0 + i as f32 * 0.9).sin() * 0.5 + 0.5) * 0.7
                        + (((t * 6.3 + i as f32 * 1.7).cos()) * 0.5 + 0.5) * 0.3;
                    (s * (bars.len() - 1) as f32).round() as usize
                } else {
                    0
                };
                eq.push_str(bars[v.min(bars.len() - 1)]);
            }
            right_rows.push(format!("{}{}{}", bg(rbg), fg(if self.player.active { TERTIARY } else { MUTED }), fit(&format!("  {:<width$}", eq, width = inner.saturating_sub(2)), right_w)));
            // progress
            let prog = self.player.progress();
            let bar_w = inner.min(30);
            let pos = (prog * bar_w as f64).round() as usize;
            let mut bar = String::new();
            for i in 0..bar_w {
                if i < pos {
                    bar.push('━');
                } else if i == pos {
                    bar.push('●');
                } else {
                    bar.push('─');
                }
            }
            let pos_secs = self.player.position_secs() as u64;
            let dur = self.player.duration_secs;
            let times = format!("{:02}:{:02} / {:02}:{:02}", pos_secs / 60, pos_secs % 60, dur / 60, dur % 60);
            right_rows.push(format!("{}{}{}", bg(rbg), fg(PRIMARY), fit(&format!("  {}", bar), right_w)));
            right_rows.push(format!("{}{}{}", bg(rbg), fg(MUTED), fit(&format!("  {}", times), right_w)));
            right_rows.push(seg("", right_w, TEXT, rbg));
            // lyrics preview
            let header = self.lyrics.as_ref().map(|l| format!(" Lyrics · {}", l.source)).unwrap_or_else(|| " Lyrics".into());
            right_rows.push(format!("{}{}{}", bg(rbg), fg(SECONDARY), fit(&header, right_w)));
            let now_ms = (self.player.position_secs() * 1000.0) as u64;
            if let Some(l) = &self.lyrics {
                let cur = l.lines.iter().rposition(|x| x.time_ms <= now_ms).unwrap_or(0);
                let start = cur.saturating_sub(1);
                for j in 0..body_h.saturating_sub(right_rows.len() + 1).min(6) {
                    let idx = start + j;
                    if let Some(line) = l.lines.get(idx) {
                        let is_cur = idx == cur;
                        right_rows.push(format!(
                            "{}{}{}",
                            bg(rbg),
                            fg(if is_cur { PRIMARY } else { MUTED }),
                            fit(&format!("  {}", trunc(&line.text, inner.saturating_sub(2))), right_w)
                        ));
                    } else {
                        right_rows.push(seg("", right_w, TEXT, rbg));
                    }
                }
            } else if let Some(plain) = self.lyrics.as_ref().and_then(|l| l.plain.clone()) {
                for line in plain.lines().take(body_h.saturating_sub(right_rows.len() + 1)).take(6) {
                    right_rows.push(format!("{}{}{}", bg(rbg), fg(MUTED), fit(&format!("  {}", trunc(line, inner)), right_w)));
                }
            } else {
                right_rows.push(format!("{}{}{}", bg(rbg), fg(MUTED), fit("  —", right_w)));
            }
            while right_rows.len() < body_h {
                right_rows.push(seg("", right_w, TEXT, rbg));
            }
        } else {
            for _ in 0..body_h {
                right_rows.push(String::new());
            }
        }

        // Assemble body rows
        for r in 0..body_h {
            let mut line = side_rows[r].clone();
            line.push_str(&main_rows[r]);
            if right_w > 0 {
                line.push_str(&right_rows[r]);
            }
            rows.push(line);
        }

        // Bottom now-playing bar
        let mut bottom = String::new();
        let playing = self.current.as_ref();
        let glyph = if self.player.active {
            if self.player.paused() { "⏸" } else { "▶" }
        } else {
            "♪"
        };
        let title = playing
            .map(|s| format!("{} — {}", s.title, s.artists))
            .unwrap_or_else(|| "Monotube".into());
        let title_area = w.saturating_sub(34);
        let dur = self.player.duration_secs;
        let pos_secs = self.player.position_secs() as u64;
        let time = format!("{:02}:{:02}/{:02}:{:02}", pos_secs / 60, pos_secs % 60, dur / 60, dur % 60);
        bottom.push_str(&format!("{}{}", bg(SURFACE_HI), fg(if self.player.active { PRIMARY } else { MUTED })));
        bottom.push_str(&fit(&format!(" {} ", glyph), 3));
        bottom.push_str(&fg(TEXT));
        bottom.push_str(&fit(&format!("{}", trunc(&title, title_area.saturating_sub(3))), title_area.saturating_sub(3)));
        // mini progress bar
        let bar_w = w.saturating_sub(title_area + time.len() + 3).max(6).min(30);
        let pos = (self.player.progress() * bar_w as f64).round() as usize;
        bottom.push_str(&fg(PRIMARY));
        for i in 0..bar_w {
            bottom.push(if i < pos { '━' } else if i == pos { '●' } else { '─' });
        }
        bottom.push_str(&fg(MUTED));
        bottom.push_str(&fit(&format!(" {} ", time), time.len() + 2));
        // pad/truncate bottom to width
        let visible_len = strip_ansi_len(&bottom);
        if visible_len < w {
            bottom.push_str(&bg(SURFACE_HI));
            bottom.push_str(&fit("", w - visible_len));
        }
        bottom.push_str("\x1b[0m");
        rows.push(bottom);

        let mut frame = String::new();
        frame.push_str("\x1b[?2026h\x1b[H");
        for (i, row) in rows.iter().enumerate() {
            frame.push_str(row);
            if i + 1 < rows.len() {
                frame.push_str("\r\n");
            }
        }
        frame.push_str("\x1b[0m\x1b[?2026l");
        frame
    }
}

fn wrap_chars(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        if cur.chars().count() + word.chars().count() + 1 > width && !cur.is_empty() {
            out.push(cur);
            cur = String::new();
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn strip_ansi_len(s: &str) -> usize {
    let mut len = 0usize;
    let mut in_esc = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            in_esc = true;
            if chars.peek() == Some(&'[') {
                chars.next();
            }
            continue;
        }
        if in_esc {
            if ch.is_ascii_alphabetic() {
                in_esc = false;
            }
            continue;
        }
        len += 1;
    }
    len
}

pub fn run_ui(store: Store, tx: Sender<Cmd>, rx: Receiver<Evt>) -> io::Result<()> {
    let mut stdout = io::stdout();
    terminal::enable_raw_mode()?;
    write!(stdout, "\x1b[?1049h\x1b[?25l\x1b[2J")?;
    stdout.flush()?;

    let mut app = App::new(store, tx, rx);
    app.pending += 2;
    let _ = app.tx.send(Cmd::RefreshLiked);
    let _ = app.tx.send(Cmd::RefreshLibrary);

    let mut last = Instant::now();
    let result = (|| -> io::Result<()> {
        loop {
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().min(0.1);
            last = now;
            app.player.tick();

            while let Ok(evt) = app.rx.try_recv() {
                app.handle_evt(evt);
            }
            if app.handle_input() {
                break;
            }
            app.tick_animations(dt);

            let (w, h) = terminal::size()?;
            let frame = app.render(w as usize, h as usize);
            write!(stdout, "{frame}")?;
            stdout.flush()?;
            std::thread::sleep(Duration::from_millis(16));
        }
        Ok(())
    })();

    let _ = write!(stdout, "\x1b[0m\x1b[?25h\x1b[?1049l");
    let _ = stdout.flush();
    let _ = terminal::disable_raw_mode();
    result
}
