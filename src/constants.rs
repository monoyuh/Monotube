pub const ORIGIN: &str = "https://music.youtube.com";
pub const API_KEY: &str = "AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
pub const LIKE_FILTER: &str = "EgWKAQIIAWoSEAMQBBAQEAUQFRAKEAkQERAO";

pub fn browse_url() -> String {
    format!("{ORIGIN}/youtubei/v1/browse?key={API_KEY}&prettyPrint=false")
}
pub fn search_url() -> String {
    format!("{ORIGIN}/youtubei/v1/search?key={API_KEY}&prettyPrint=false")
}
pub fn next_url() -> String {
    format!("{ORIGIN}/youtubei/v1/next?key={API_KEY}&prettyPrint=false")
}
pub fn player_url() -> String {
    "https://www.youtube.com/youtubei/v1/player?prettyPrint=false".into()
}
pub fn like_url(liked: bool) -> String {
    if liked {
        format!("{ORIGIN}/youtubei/v1/like/like?prettyPrint=false")
    } else {
        format!("{ORIGIN}/youtubei/v1/like/removelike?prettyPrint=false")
    }
}
pub fn create_playlist_url() -> String {
    format!("{ORIGIN}/youtubei/v1/playlist/create?key={API_KEY}&prettyPrint=false")
}
pub fn delete_playlist_url() -> String {
    format!("{ORIGIN}/youtubei/v1/playlist/delete?key={API_KEY}&prettyPrint=false")
}
pub fn edit_playlist_url() -> String {
    format!("{ORIGIN}/youtubei/v1/browse/edit_playlist?key={API_KEY}&prettyPrint=false")
}
pub fn search_suggestions_url() -> String {
    format!("{ORIGIN}/youtubei/v1/music/get_search_suggestions?prettyPrint=false")
}

pub fn web_remix_client() -> serde_json::Value {
    serde_json::json!({
        "clientName": "WEB_REMIX",
        "clientVersion": "1.20261018.16.00",
        "xClientName": "67",
        "userAgent": USER_AGENT,
        "platform": "DESKTOP"
    })
}

pub fn visionos_client() -> serde_json::Value {
    serde_json::json!({
        "clientName": "VISIONOS",
        "clientVersion": "0.1",
        "xClientName": "101",
        "userAgent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
        "osName": "visionOS",
        "osVersion": "1.3.21O771",
        "deviceMake": "Apple",
        "deviceModel": "RealityDevice14,1",
        "platform": "DESKTOP"
    })
}

pub fn android_client() -> serde_json::Value {
    serde_json::json!({
        "clientName": "ANDROID",
        "clientVersion": "20.10.38",
        "androidSdkVersion": 34,
        "xClientName": "3",
        "userAgent": "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip"
    })
}
