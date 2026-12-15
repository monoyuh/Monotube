use crate::models::{Lyrics, LyricsLine};
use crate::youtube::YoutubeClient;
use serde_json::Value;

const UA: &str = "monotube";

fn parse_lrc(raw: &str) -> Vec<LyricsLine> {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if !line.starts_with('[') {
            continue;
        }
        let Some(end) = line.find(']') else { continue };
        let stamp = &line[1..end];
        let text = line[end + 1..].trim().to_string();
        let parts: Vec<&str> = stamp.split(':').collect();
        if parts.len() != 2 {
            continue;
        }
        let (Ok(mins), Some((sec, frac))) = (
            parts[0].parse::<u64>(),
            parts[1].split_once('.'),
        ) else {
            continue;
        };
        let Ok(secs) = sec.parse::<u64>() else { continue };
        let ms = match frac.len() {
            2 => frac.parse::<u64>().unwrap_or(0) * 10,
            _ => frac.parse::<u64>().unwrap_or(0),
        };
        lines.push(LyricsLine {
            time_ms: mins * 60_000 + secs * 1_000 + ms,
            text,
        });
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn lrclib(client: &YoutubeClient, title: &str, artist: &str, duration: u64) -> Option<Lyrics> {
    let enc = |s: &str| {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
                b' ' => "+".into(),
                _ => format!("%{:02X}", b),
            })
            .collect::<String>()
    };
    let url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}",
        enc(title),
        enc(artist),
        duration
    );
    if let Ok(body) = client.get(&url, UA) {
        if let Ok(v) = serde_json::from_str::<Value>(&body) {
            if let Some(synced) = v.get("syncedLyrics").and_then(|x| x.as_str()) {
                let lines = parse_lrc(synced);
                if !lines.is_empty() {
                    return Some(Lyrics {
                        lines,
                        plain: v.get("plainLyrics").and_then(|x| x.as_str()).map(|x| x.to_string()),
                        source: "LRCLIB".into(),
                    });
                }
            }
        }
    }
    let search_url = format!(
        "https://lrclib.net/api/search?track_name={}&artist_name={}",
        enc(title),
        enc(artist)
    );
    let body = client.get(&search_url, UA).ok()?;
    let arr: Vec<Value> = serde_json::from_str(&body).ok()?;
    for item in arr {
        if let Some(synced) = item.get("syncedLyrics").and_then(|x| x.as_str()) {
            let lines = parse_lrc(synced);
            if !lines.is_empty() {
                return Some(Lyrics {
                    lines,
                    plain: item.get("plainLyrics").and_then(|x| x.as_str()).map(|x| x.to_string()),
                    source: "LRCLIB".into(),
                });
            }
        }
    }
    None
}

pub fn fetch_lyrics(client: &YoutubeClient, title: &str, artist: &str, duration: u64) -> Option<Lyrics> {
    if let Some(l) = lrclib(client, title, artist, duration) {
        return Some(l);
    }
    let enc = |s: &str| {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
                b' ' => "+".into(),
                _ => format!("%{:02X}", b),
            })
            .collect::<String>()
    };
    let url = format!(
        "https://api.betterlyrics.org/getLyrics?s={}&a={}&al=&d={}",
        enc(title),
        enc(artist),
        duration
    );
    let body = client.get(&url, UA).ok()?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let ttml = v.get("ttml").and_then(|x| x.as_str())?;
    let mut lines = Vec::new();
    for seg in ttml.split("<p ").skip(1) {
        let Some(begin_pos) = seg.find("begin=\"") else { continue };
        let rest = &seg[begin_pos + 7..];
        let Some(end_pos) = rest.find('"') else { continue };
        let stamp = &rest[..end_pos];
        let parts: Vec<&str> = stamp.split(':').collect();
        let time_ms = match parts.as_slice() {
            [m, s] => m.parse::<f64>().unwrap_or(0.0) as u64 * 60_000
                + (s.parse::<f64>().unwrap_or(0.0) * 1000.0) as u64,
            [h, m, s] => h.parse::<f64>().unwrap_or(0.0) as u64 * 3_600_000
                + m.parse::<f64>().unwrap_or(0.0) as u64 * 60_000
                + (s.parse::<f64>().unwrap_or(0.0) * 1000.0) as u64,
            _ => continue,
        };
        let text = seg
            .split('>')
            .nth(1)
            .unwrap_or("")
            .split("</p>")
            .next()
            .unwrap_or("")
            .replace("<span", "")
            .split('>')
            .map(|x| x.split('<').next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("")
            .trim()
            .to_string();
        if !text.is_empty() {
            lines.push(LyricsLine { time_ms, text });
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    if lines.is_empty() {
        None
    } else {
        Some(Lyrics {
            lines,
            plain: None,
            source: "BetterLyrics".into(),
        })
    }
}
