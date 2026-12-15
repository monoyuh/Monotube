# Monotube

A minimal YouTube Music player in Rust. Terminal UI, local-first cache, keyboard driven.
Based on [umihi-music](https://github.com/ilianoKokoro/umihi-music) (GPL-3.0).

## Layout

- Animated nav rail + list pane + now-playing panel with equalizer, progress and lyrics.
- Material dark palette: purple primary, pink secondary, teal accents.
- Synced lyrics from LRCLIB (BetterLyrics fallback).
- Background sync for liked songs, playlists and mixes.

## Fast boot and cache

- `liked_cache.json`, `playlists_cache.json` and `liked_local.json` load from disk before
  the first frame. No network on startup.
- Likes update the local cache immediately, then sync to YouTube.
- Empty or logged-out library responses never erase the cache.
- Release build: LTO, single codegen unit, stripped, `panic=abort`.

Data: `~/.local/share/monotube/`

## Playback

Uses `mpv` (audio only), falls back to `ffplay`. Without either, the UI runs and
simulates playback while still resolving stream URLs.

```sh
sudo xbps-install mpv
```

## Usage

```sh
monotube
monotube search "query"
monotube play <videoId|url>
monotube url <videoId|url>
monotube mix <videoId>
monotube lyrics <title> <artist> [secs]
monotube liked [--refresh]
monotube library
monotube playlist <id>
monotube like <videoId> <on|off>
monotube create-playlist <title> [videoId...]
```

### Keys

`Tab` / `1`-`5` views · `j`/`k` or arrows move · `Enter` play / open ·
`Space` pause · `n`/`p` next/prev · `l` like · `/` search · `m` mix ·
`r` sync · `Esc` back · `q` quit

## Config

`~/.local/share/monotube/settings.json`:

```json
{
  "name": "Mono",
  "cookies": "SAPISID=...; __Secure-3PAPISID=...; ..."
}
```

Cookies enable account library, liked songs and playlist edits. SAPISIDHASH headers are
generated automatically.

## Build

```sh
cargo build --release
```

GPL-3.0-or-later. Original project © ilianoKokoro and contributors.
