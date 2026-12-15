use crate::constants::*;
use crate::models::{Playlist, PlaylistType, Song};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::time::Duration;

pub struct YoutubeClient {
    agent: ureq::Agent,
    pub cookies: Option<String>,
    pub data_sync_id: Option<String>,
    pub visitor_data: Option<String>,
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn runs_text(v: &Value) -> String {
    v.get("runs")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                .collect::<String>()
        })
        .or_else(|| v.get("simpleText").and_then(|t| t.as_str()).map(|x| x.to_string()))
        .unwrap_or_default()
}

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(map) => {
            if let Some(x) = map.get(key) {
                return Some(x);
            }
            for x in map.values() {
                if let Some(found) = find_key(x, key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            if let Some(x) = map.get(key) {
                out.push(x);
            }
            for x in map.values() {
                find_all(x, key, out);
            }
        }
        Value::Array(arr) => {
            for x in arr {
                find_all(x, key, out);
            }
        }
        _ => {}
    }
}

fn first_thumb(v: &Value) -> String {
    // Prefer the largest thumbnail URL in the first thumbnails array.
    fn walk(v: &Value, best: &mut Option<(i64, String)>) {
        match v {
            Value::Object(map) => {
                if let Some(Value::Array(arr)) = map.get("thumbnails") {
                    for t in arr {
                        if let (Some(u), w) = (
                            t.get("url").and_then(|x| x.as_str()),
                            t.get("width").and_then(|x| x.as_i64()).unwrap_or(0),
                        ) {
                            if best.as_ref().map(|(bw, _)| w > *bw).unwrap_or(true) {
                                *best = Some((w, u.to_string()));
                            }
                        }
                    }
                }
                for x in map.values() {
                    walk(x, best);
                }
            }
            Value::Array(arr) => {
                for x in arr {
                    walk(x, best);
                }
            }
            _ => {}
        }
    }
    let mut best = None;
    walk(v, &mut best);
    best.map(|(_, u)| u).unwrap_or_default()
}

fn flex_column_text(renderer: &Value, idx: usize) -> String {
    renderer
        .get("flexColumns")
        .and_then(|c| c.as_array())
        .and_then(|c| c.get(idx))
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|c| c.get("text"))
        .map(runs_text)
        .unwrap_or_default()
}

fn extract_duration(renderer: &Value) -> String {
    if let Some(fc) = renderer.get("fixedColumns").and_then(|c| c.as_array()) {
        for col in fc {
            if let Some(t) = col
                .get("musicResponsiveListItemFixedColumnRenderer")
                .and_then(|r| r.get("text"))
            {
                let txt = runs_text(t);
                if txt.contains(':') {
                    return txt;
                }
            }
        }
    }
    let artists = flex_column_text(renderer, 1);
    for part in artists.split('•').rev() {
        let p = part.trim();
        if p.contains(':') && p.chars().all(|c| c.is_ascii_digit() || c == ':') {
            return p.to_string();
        }
    }
    String::new()
}

fn parse_song_renderer(r: &Value) -> Option<Song> {
    let video_id = r
        .get("playlistItemData")
        .and_then(|p| p.get("videoId"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            r.get("navigationEndpoint")
                .and_then(|n| n.get("watchEndpoint"))
                .and_then(|w| w.get("videoId"))
                .and_then(|v| v.as_str())
        })?
        .to_string();
    let title = flex_column_text(r, 0);
    let mut artists = flex_column_text(r, 1);
    if artists.contains('•') {
        artists = artists
            .split('•')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
    }
    let duration = extract_duration(r);
    let thumbnail_href = first_thumb(r.get("thumbnail").unwrap_or(&Value::Null));
    let mut is_explicit = false;
    let mut icons = Vec::new();
    find_all(r, "iconType", &mut icons);
    for i in icons {
        if s(i) == "MUSIC_EXPLICIT_BADGE" {
            is_explicit = true;
        }
    }
    let liked = find_key(r, "likeButtonRenderer")
        .and_then(|l| l.get("likeStatus"))
        .and_then(|x| x.as_str())
        .map(|x| x == "LIKE");
    let available = r
        .get("musicItemRendererDisplayPolicy")
        .and_then(|x| x.as_str())
        .map(|x| x != "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
        .unwrap_or(true);
    let set_video_id = r
        .get("playlistItemData")
        .and_then(|p| {
            p.get("playlistSetVideoId")
                .or_else(|| p.get("setVideoId"))
        })
        .and_then(|x| x.as_str())
        .map(|x| x.to_string());
    Some(Song {
        youtube_id: video_id,
        title,
        artists,
        duration,
        thumbnail_href,
        is_explicit,
        is_liked: liked,
        is_available: available,
        set_video_id,
    })
}

pub fn collect_songs(v: &Value) -> Vec<Song> {
    let mut renderers = Vec::new();
    find_all(v, "musicResponsiveListItemRenderer", &mut renderers);
    let mut out: Vec<Song> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in renderers {
        if let Some(song) = parse_song_renderer(r) {
            if !song.youtube_id.is_empty() && seen.insert(song.youtube_id.clone()) {
                out.push(song);
            }
        }
    }
    out
}

fn parse_playlist_renderer(r: &Value) -> Option<Playlist> {
    let id = r
        .get("navigationEndpoint")
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseId"))
        .and_then(|x| x.as_str())
        .map(|x| x.trim_start_matches("VL").to_string())
        .or_else(|| {
            r.get("navigationEndpoint")
                .and_then(|n| n.get("watchEndpoint"))
                .and_then(|w| w.get("playlistId"))
                .and_then(|x| x.as_str())
                .map(|x| x.trim_start_matches("VL").to_string())
        })?;
    let title = r.get("title").map(runs_text).unwrap_or_default();
    if title.is_empty() || id.is_empty() {
        return None;
    }
    let cover_href = first_thumb(r.get("thumbnail").unwrap_or(&Value::Null));
    Some(Playlist {
        id,
        title,
        cover_href,
        hidden: false,
        playlist_type: PlaylistType::Saved,
        songs: Vec::new(),
    })
}

pub fn collect_playlists(v: &Value) -> Vec<Playlist> {
    let mut out: Vec<Playlist> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for key in ["musicTwoRowItemRenderer", "musicTwoColumnItemRenderer"] {
        let mut items = Vec::new();
        find_all(v, key, &mut items);
        for item in items {
            if let Some(p) = parse_playlist_renderer(item) {
                if seen.insert(p.id.clone()) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn find_continuation(v: &Value) -> Option<String> {
    find_key(v, "continuationCommand")
        .and_then(|c| c.get("token"))
        .and_then(|x| x.as_str())
        .map(|x| x.to_string())
}

impl YoutubeClient {
    pub fn new(cookies: Option<String>, data_sync_id: Option<String>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build();
        YoutubeClient {
            agent,
            cookies,
            data_sync_id,
            visitor_data: None,
        }
    }

    fn sapisid(&self) -> Option<String> {
        let c = self.cookies.as_ref()?;
        for part in c.split(';') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("SAPISID=").or_else(|| part.strip_prefix("__Secure-3PAPISID=")) {
                return Some(v.to_string());
            }
        }
        None
    }

    fn headers(&self, client: &Value, url: &str) -> Vec<(String, String)> {
        let now = now_ms();
        let origin = if url.contains("www.youtube.com") { "https://www.youtube.com" } else { ORIGIN };
        let mut h = vec![
            ("Content-Type".into(), "application/json; charset=utf-8".into()),
            ("Origin".into(), origin.into()),
            ("Referer".into(), format!("{origin}/")),
            ("X-Goog-Api-Format-Version".into(), "1".into()),
            ("X-Origin".into(), origin.into()),
            ("X-Goog-Event-Time".into(), now.to_string()),
            ("X-Goog-Request-Time".into(), now.to_string()),
            ("X-YouTube-Client-Version".into(), s(client.get("clientVersion").unwrap_or(&Value::Null)).into()),
            ("X-YouTube-Client-Name".into(), s(client.get("xClientName").unwrap_or(&Value::Null)).into()),
            ("User-Agent".into(), s(client.get("userAgent").unwrap_or(&Value::Null)).into()),
        ];
        if let Some(v) = &self.visitor_data {
            h.push(("X-Goog-Visitor-Id".into(), v.clone()));
        }
        if let Some(c) = &self.cookies {
            h.push(("Cookie".into(), c.clone()));
            if let Some(sapisid) = self.sapisid() {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let mut hasher = Sha1::new();
                hasher.update(format!("{ts} {sapisid} {origin}"));
                let hash = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect::<String>();
                let token = format!("{ts}_{hash}");
                h.push((
                    "Authorization".into(),
                    format!("SAPISIDHASH {token} SAPISID1PHASH {token} SAPISID3PHASH {token}"),
                ));
            }
        }
        h
    }

    fn post(&mut self, url: &str, body: Value, client: &Value) -> Result<Value, String> {
        let mut req = self.agent.post(url);
        for (k, v) in self.headers(client, url) {
            req = req.set(&k, &v);
        }
        let resp = req.send_json(body).map_err(|e| format!("http: {e}"))?;
        let text = resp.into_string().map_err(|e| format!("body: {e}"))?;
        let value: Value = serde_json::from_str(&text).map_err(|e| format!("json: {e}"))?;
        if let Some(vd) = value
            .pointer("/responseContext/visitorData")
            .and_then(|x| x.as_str())
        {
            self.visitor_data = Some(vd.to_string());
        }
        Ok(value)
    }

    fn context_body(&self, client: &Value, extra: Value) -> Value {
        let mut root = json!({
            "context": {
                "client": client,
                "user": { "lockedSafetyMode": false }
            }
        });
        if let Some(v) = &self.visitor_data {
            root["context"]["visitorData"] = json!(v);
        }
        if let Some(d) = &self.data_sync_id {
            root["context"]["user"]["onBehalfOfUser"] = json!(d);
        }
        if let (Some(obj), Some(extra_obj)) = (root.as_object_mut(), extra.as_object()) {
            for (k, v) in extra_obj {
                obj.insert(k.clone(), v.clone());
            }
        }
        root
    }

    fn web_post(&mut self, url: &str, extra: Value) -> Result<Value, String> {
        let client = web_remix_client();
        let body = self.context_body(&client, extra);
        self.post(url, body, &client)
    }

    pub fn search(&mut self, query: &str) -> Result<Vec<Song>, String> {
        let extra = json!({ "query": query, "params": LIKE_FILTER });
        let v = self.web_post(&search_url(), extra)?;
        Ok(collect_songs(&v))
    }

    pub fn search_suggestions(&mut self, query: &str) -> Result<Vec<String>, String> {
        let extra = json!({ "query": query });
        let v = self.web_post(&search_suggestions_url(), extra)?;
        let mut out = Vec::new();
        if let Some(arr) = find_key(&v, "suggestions").and_then(|x| x.as_array()) {
            for item in arr {
                if let Some(text) = item
                    .pointer("/suggestionRenderer/content/runs")
                    .and_then(|r| r.as_array())
                    .map(|runs| {
                        runs.iter()
                            .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                            .collect::<String>()
                    })
                {
                    out.push(text);
                }
            }
        }
        Ok(out)
    }

    pub fn liked_playlists(&mut self) -> Result<Vec<Playlist>, String> {
        let v = self.web_post(&browse_url(), json!({ "browseId": "FEmusic_liked_playlists" }))?;
        Ok(collect_playlists(&v))
    }

    pub fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>, String> {
        let browse_id = if playlist_id.starts_with("VL") {
            playlist_id.to_string()
        } else {
            format!("VL{playlist_id}")
        };
        let mut v = self.web_post(&browse_url(), json!({ "browseId": browse_id }))?;
        let mut songs = collect_songs(&v);
        let mut guard = 0;
        while let Some(token) = find_continuation(&v) {
            guard += 1;
            if guard > 10 {
                break;
            }
            match self.web_post(&browse_url(), json!({ "continuation": token })) {
                Ok(next) => {
                    let more = collect_songs(&next);
                    if more.is_empty() {
                        break;
                    }
                    for s in more {
                        if !songs.iter().any(|x| x.youtube_id == s.youtube_id) {
                            songs.push(s);
                        }
                    }
                    v = next;
                }
                Err(_) => break,
            }
        }
        Ok(songs)
    }

    pub fn mix(&mut self, video_id: &str) -> Result<(Vec<Song>, Option<String>), String> {
        let v = self.web_post(
            &next_url(),
            json!({
                "enablePersistentPlaylistPanel": true,
                "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
                "params": "wAEB",
                "isAudioOnly": true,
                "videoId": video_id,
                "playlistId": format!("RDAMVM{video_id}")
            }),
        )?;
        let songs = collect_songs(&v);
        let cont = find_continuation(&v);
        Ok((songs, cont))
    }

    pub fn stream_url(&mut self, video_id: &str) -> Result<String, String> {
        let clients = [visionos_client(), android_client(), web_remix_client()];
        let tries = [1usize, 0, 2, 1, 1, 0, 0, 0, 1, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut last = String::from("no playable audio stream");
        for idx in tries {
            let client = &clients[idx];
            let body = self.context_body(client, json!({ "videoId": video_id }));
            match self.post(&player_url(), body, client) {
                Ok(v) => {
                    let status = v.pointer("/playabilityStatus/status").and_then(|x| x.as_str()).unwrap_or("OK");
                    let reason = v.pointer("/playabilityStatus/reason").and_then(|x| x.as_str()).unwrap_or("");
                    if let Some(formats) = v
                        .pointer("/streamingData/adaptiveFormats")
                        .and_then(|x| x.as_array())
                    {
                        let mut best: Option<(i64, String)> = None;
                        for f in formats {
                            let mime = s(f.get("mimeType").unwrap_or(&Value::Null));
                            if !mime.starts_with("audio/") {
                                continue;
                            }
                            if let Some(url) = f.get("url").and_then(|x| x.as_str()) {
                                let br = f.get("bitrate").and_then(|x| x.as_i64()).unwrap_or(0);
                                if best.as_ref().map(|(b, _)| br > *b).unwrap_or(true) {
                                    best = Some((br, url.to_string()));
                                }
                            }
                        }
                        if let Some((_, url)) = best {
                            return Ok(url);
                        }
                    }
                    last = format!("{status}: {reason}");
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    pub fn set_like(&mut self, video_id: &str, liked: bool) -> Result<(), String> {
        self.web_post(&like_url(liked), json!({ "target": { "videoId": video_id } }))
            .map(|_| ())
    }

    pub fn create_playlist(
        &mut self,
        title: &str,
        description: &str,
        privacy: &str,
        video_ids: &[String],
    ) -> Result<Value, String> {
        self.web_post(
            &create_playlist_url(),
            json!({
                "title": title,
                "description": description,
                "privacyStatus": privacy,
                "videoIds": video_ids
            }),
        )
    }

    pub fn delete_playlist(&mut self, playlist_id: &str) -> Result<(), String> {
        self.web_post(
            &delete_playlist_url(),
            json!({ "playlistId": playlist_id.trim_start_matches("VL") }),
        )
        .map(|_| ())
    }

    pub fn add_to_playlist(&mut self, playlist_id: &str, video_id: &str) -> Result<(), String> {
        self.web_post(
            &edit_playlist_url(),
            json!({
                "playlistId": playlist_id.trim_start_matches("VL"),
                "actions": [{ "action": "ACTION_ADD_VIDEO", "addedVideoId": video_id }]
            }),
        )
        .map(|_| ())
    }

    pub fn remove_from_playlist(
        &mut self,
        playlist_id: &str,
        video_id: &str,
        set_video_id: Option<&str>,
    ) -> Result<(), String> {
        let mut action = json!({ "action": "ACTION_REMOVE_VIDEO", "removedVideoId": video_id });
        if let Some(sv) = set_video_id {
            action["setVideoId"] = json!(sv);
        }
        self.web_post(
            &edit_playlist_url(),
            json!({
                "playlistId": playlist_id.trim_start_matches("VL"),
                "actions": [action]
            }),
        )
        .map(|_| ())
    }

    pub fn lyrics(&self, title: &str, artist: &str, duration_secs: u64) -> Option<crate::models::Lyrics> {
        crate::lyrics::fetch_lyrics(self, title, artist, duration_secs)
    }

    pub fn get(&self, url: &str, user_agent: &str) -> Result<String, String> {
        let resp = self
            .agent
            .get(url)
            .set("User-Agent", user_agent)
            .call()
            .map_err(|e| e.to_string())?;
        resp.into_string().map_err(|e| e.to_string())
    }
}
