//! The local web server the window talks to (127.0.0.1 only): the page, its API and the videos.
//! Same routes and the same protections as the Python app, so the page works unchanged.

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use percent_encoding::percent_decode_str;
use regex::Regex;
use rust_embed::RustEmbed;
use serde_json::{json, Map, Value};
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::core::App;
use crate::library::plain_name;
use crate::settings::VERSION;
use crate::winutil;

#[derive(RustEmbed)]
#[folder = "../lolrec/ui/"]
struct Ui;

pub type QuitFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Ctx { app: Arc<App>, port: u16, quit: QuitFn }

pub async fn serve(app: Arc<App>, listener: std::net::TcpListener, quit: QuitFn) -> std::io::Result<()> {
    let port = listener.local_addr()?.port();
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let router = Router::new().fallback(handle).with_state(Ctx { app, port, quit });
    axum::serve(listener, router).await
}

fn json_resp(v: Value) -> Response { json_status(StatusCode::OK, v) }
fn json_status(code: StatusCode, v: Value) -> Response {
    (code, [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], v.to_string()).into_response()
}
fn not_found() -> Response { json_status(StatusCode::NOT_FOUND, json!({"error": "not found"})) }
fn forbidden() -> Response { json_status(StatusCode::FORBIDDEN, json!({"error": "forbidden"})) }

fn request_allowed(headers: &HeaderMap, port: u16) -> bool {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") { return false; }
    let site = headers.get("sec-fetch-site").and_then(|h| h.to_str().ok()).unwrap_or("none");
    site == "same-origin" || site == "none"
}

async fn handle(State(cx): State<Ctx>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    // Only this PC's own page: the right Host (blocks DNS rebinding) and no requests from other websites.
    if !request_allowed(&headers, cx.port) { return forbidden(); }
    let path = percent_decode_str(uri.path()).decode_utf8_lossy().into_owned();
    match method {
        Method::GET => get(cx, &path, uri.query().unwrap_or(""), &headers).await,
        Method::POST => {
            // a custom header means other websites' requests need a preflight, which is never approved
            if headers.get("x-lolrec").and_then(|h| h.to_str().ok()) != Some("1") { return forbidden(); }
            if body.len() > 1_000_000 { return json_status(StatusCode::PAYLOAD_TOO_LARGE, json!({"error": "bad request"})); }
            let body: Map<String, Value> = serde_json::from_slice::<Value>(&body).ok()
                .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None }).unwrap_or_default();
            post(cx, &path, body).await
        }
        _ => not_found(),
    }
}

/// Run blocking work (file IO, downloads, ffmpeg) off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("blocking task")
}

async fn get(cx: Ctx, path: &str, query: &str, headers: &HeaderMap) -> Response {
    let app = cx.app.clone();
    match path {
        "/" | "/index.html" => return page(&app),
        "/api/ping" => return json_resp(json!({"app": "lolrec"})),
        "/api/state" => return json_resp(blocking(move || app.state()).await),
        "/api/folders" => return json_resp(json!(app.library().folders())),
        "/api/music" => return json_resp(json!(app.music())),
        "/api/supporters" => return json_resp(blocking(crate::supporters::list).await),
        "/api/clips" => return json_resp(json!(blocking(move || app.library().items()).await)),
        "/api/games" => return json_resp(json!(blocking(move || app.library().games()).await)),
        "/api/storage" => return json_resp(blocking(move || app.storage()).await),
        "/api/settings" => return json_resp(json!({"settings": app.settings.all(), "options": app.options()})),
        "/api/review" => {
            let game = query.split('&').find_map(|kv| kv.strip_prefix("game="))
                .map(|v| percent_decode_str(v).decode_utf8_lossy().into_owned()).unwrap_or_default();
            return json_resp(blocking(move || app.review_full(&game)).await);
        }
        _ => {}
    }
    let parts: Vec<&str> = path.split('/').collect();
    if let Some(name) = path.strip_prefix("/ui/") {
        return ui_file(name);
    }
    if let Some(name) = path.strip_prefix("/media/") {
        return match app.library().path(name) { Some(p) => file(p, headers, false).await, None => not_found() };
    }
    if let Some(id) = path.strip_prefix("/music/") {
        return match app.music_path(id) { Some(p) => file(p, headers, false).await, None => not_found() };
    }
    if let Some(name) = path.strip_prefix("/thumb/") {
        let Some(n) = plain_name(name) else { return not_found() };
        return file(app.library().thumbs().join(n), headers, true).await;
    }
    if let Some(champ) = path.strip_prefix("/skins/") {
        let champ = champ.to_string();
        return json_resp(json!(blocking(move || app.ddragon.skins(&champ)).await));
    }
    let found: Option<PathBuf> = match parts.as_slice() {
        ["", "splash", champ, skin] => {
            let (champ, skin) = (champ.to_string(), skin.trim_end_matches(".jpg").parse::<i64>().unwrap_or(0));
            blocking(move || app.ddragon.splash(&champ, skin)).await
        }
        ["", "frame", key, t] => {
            let (key, t) = (key.to_string(), t.trim_end_matches(".jpg").parse::<f64>().unwrap_or(f64::NAN));
            blocking(move || app.frame(&key, t)).await
        }
        ["", "ddragon", kind, key] => {
            let (kind, key) = (kind.to_string(), key.to_string());
            blocking(move || app.ddragon.icon(&kind, &key)).await
        }
        _ => return not_found(),
    };
    match found { Some(p) => file(p, headers, true).await, None => not_found() }
}

/// index.html with the chosen theme and accent applied up front (no flash of the wrong colors).
fn page(app: &App) -> Response {
    let Some(f) = Ui::get("index.html") else { return not_found() };
    let mut html = String::from_utf8_lossy(&f.data).into_owned();
    let s = &app.settings;
    let mut attrs = String::new();
    let look = s.str("appearance");
    if look == "light" || look == "dark" { attrs += &format!(" data-theme=\"{look}\""); }
    let accent = s.str("accent");
    if accent.len() == 7 && accent.starts_with('#') && accent[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        let ch = |i: usize| u8::from_str_radix(&accent[i..i + 2], 16).unwrap_or(0) as f64;
        let dark_text = 0.2126 * ch(1) + 0.7152 * ch(3) + 0.0722 * ch(5) > 165.0;
        attrs += &format!(" data-accent=\"custom\" style=\"--accent:{accent};--on-accent:{}\"", if dark_text { "#1d1d1f" } else { "#ffffff" });
    } else if accent != "blue" {
        attrs += &format!(" data-accent=\"{accent}\"");
    }
    if s.str("window_controls") == "windows" { attrs += " class=\"winctl\""; }
    html = html.replacen("<html lang=\"en\">", &format!("<html lang=\"en\"{attrs}>"), 1);
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r#"(["'(])/ui/([\w.-]+)"#).unwrap());
    html = re.replace_all(&html, |c: &regex::Captures| format!("{}/ui/{}?v={VERSION}", &c[1], &c[2])).into_owned();
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], html).into_response()
}

/// A file of the page (e.g. the save sound), as bytes.
pub fn ui_bytes(name: &str) -> Option<Vec<u8>> { Ui::get(name).map(|f| f.data.into_owned()) }

fn ui_file(name: &str) -> Response {
    let Some(n) = plain_name(name) else { return not_found() };
    let Some(f) = Ui::get(&n) else { return not_found() };
    ([(header::CONTENT_TYPE, ctype(&n)), (header::CACHE_CONTROL, "no-cache".to_string())], f.data.into_owned()).into_response()
}

fn ctype(name: &str) -> String {
    let lower = name.to_lowercase();
    for (ext, t) in [(".js", "text/javascript; charset=utf-8"), (".css", "text/css; charset=utf-8"),
                     (".html", "text/html; charset=utf-8"), (".svg", "image/svg+xml")] {
        if lower.ends_with(ext) { return t.into(); }
    }
    mime_guess::from_path(name).first_or_octet_stream().to_string()
}

/// A file, with Range support so videos can seek.
async fn file(path: PathBuf, headers: &HeaderMap, cache: bool) -> Response {
    let Ok(mut f) = tokio::fs::File::open(&path).await else { return not_found() };
    let Ok(size) = f.metadata().await.map(|m| m.len()) else { return not_found() };
    let (mut start, mut end, mut partial) = (0u64, size.saturating_sub(1), false);
    if let Some(r) = headers.get(header::RANGE).and_then(|h| h.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")) {
        let first = r.split(',').next().unwrap_or("");
        let (a, b) = first.split_once('-').unwrap_or((first, ""));
        partial = true;
        if !a.is_empty() {
            if let Ok(a) = a.parse::<u64>() { start = a; }
            if let Ok(b) = b.parse::<u64>() { end = b.min(size.saturating_sub(1)); }
        } else if let Ok(b) = b.parse::<u64>() { start = size.saturating_sub(b); }
        if start > end || size == 0 {
            return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))], "").into_response();
        }
    }
    if f.seek(SeekFrom::Start(start)).await.is_err() { return not_found(); }
    let len = if size == 0 { 0 } else { end - start + 1 };
    let stream = tokio_util::io::ReaderStream::with_capacity(f.take(len), 256 * 1024);
    let mut b = Response::builder()
        .status(if partial { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_TYPE, ctype(&path.to_string_lossy()))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, if cache { "max-age=86400" } else { "no-cache" });
    if partial { b = b.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}")); }
    b.body(Body::from_stream(stream)).unwrap_or_else(|_| not_found())
}

fn s(body: &Map<String, Value>, k: &str) -> String {
    match body.get(k) { Some(Value::String(v)) => v.clone(), Some(Value::Null) | None => String::new(), Some(v) => v.to_string() }
}

async fn post(cx: Ctx, path: &str, body: Map<String, Value>) -> Response {
    let app = cx.app.clone();
    let ok = |b: bool| json_resp(json!({"ok": b}));
    match path {
        "/api/settings" => {
            let applied = blocking({ let app = app.clone(); move || app.apply_settings(&body) }).await;
            json_resp(json!({"applied": applied, "settings": app.settings.all(), "options": app.options()}))
        }
        "/api/open-link" => {
            let base = format!("https://github.com/{}", crate::UPDATE_REPO);
            let url = match s(&body, "which").as_str() {
                "repo" => Some(base.clone()), "releases" => Some(format!("{base}/releases")),
                "issues" => Some(format!("{base}/issues")), "license" => Some(format!("{base}/blob/main/LICENSE")), "donate" => Some(crate::supporters::DONATE_URL.to_string()), _ => None,
            };
            if let Some(u) = &url { winutil::open_url(u); }
            ok(url.is_some())
        }
        "/api/folders" => {
            let done = app.library().edit_folder(&s(&body, "action"), &s(&body, "name"), &s(&body, "new"));
            json_resp(json!({"ok": done, "folders": app.library().folders()}))
        }
        "/api/clip/folder" => {
            let ids: Vec<String> = body.get("ids").and_then(Value::as_array).into_iter().flatten()
                .filter_map(|v| v.as_str().map(String::from)).take(500).collect();
            ok(app.library().set_folder(&ids, &s(&body, "folder")))
        }
        "/api/clip/favorite" => { app.set_favorite(&s(&body, "id"), body.get("fav").and_then(Value::as_bool).unwrap_or(false)); ok(true) }
        "/api/clip/rename" => { app.library().rename(&s(&body, "id"), &s(&body, "title")); ok(true) }
        "/api/clip/delete" => { app.delete_clip(&s(&body, "id")); ok(true) }
        "/api/clip/edit" => {
            let id = s(&body, "id");
            let key = blocking(move || app.clip_project(&id)).await;
            json_resp(json!({"ok": key.is_some(), "game": key}))
        }
        "/api/clip/trim" => {
            let (a, b) = (body.get("start").and_then(Value::as_f64), body.get("end").and_then(Value::as_f64));
            ok(match (a, b) { (Some(a), Some(b)) => app.trim_clip(&s(&body, "id"), a, b), _ => false })
        }
        "/api/clip/export" => {
            let focus = body.get("focus").and_then(Value::as_f64).filter(|f| f.is_finite()).unwrap_or(0.5);
            let (id, preset) = (s(&body, "id"), s(&body, "preset"));
            ok(blocking(move || app.export_clip(&id, &preset, focus)).await)
        }
        "/api/clip/upload" => ok(app.upload_clip(&s(&body, "id"))),
        "/api/reel" => {
            let ids: Vec<String> = body.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
            ok(app.custom_reel(&s(&body, "game"), &ids, body.get("intro").and_then(Value::as_bool).unwrap_or(false)))
        }
        "/api/highlights" => {
            let ranges = body.get("ranges").and_then(Value::as_array).cloned().unwrap_or_default();
            let vertical = body.get("vertical").and_then(Value::as_f64).filter(|v| v.is_finite());
            let batch = body.get("batch").and_then(Value::as_array).and_then(|b| {
                let (i, n) = (b.first()?.as_i64()?, b.get(1)?.as_i64()?);
                (b.len() == 2 && 1 <= i && i <= n && n <= 500).then_some((i, n))
            });
            let ok_ = blocking(move || app.export_highlights(&s(&body, "game"), &ranges, body.get("intro").and_then(Value::as_bool).unwrap_or(false),
                &s(&body, "title"), body.get("music").unwrap_or(&Value::Null), vertical, &s(&body, "mode"), body.get("rank").and_then(Value::as_bool).unwrap_or(false), batch)).await;
            ok(ok_)
        }
        "/api/rank" => { let g = s(&body, "game"); json_resp(json!({"rank": blocking(move || app.rank(&g)).await})) }
        "/api/loudness" => {
            let ranges = body.get("ranges").and_then(Value::as_array).cloned().unwrap_or_default();
            let g = s(&body, "game");
            json_resp(json!({"db": blocking(move || app.loudness(&g, &ranges)).await}))
        }
        "/api/music/add" => {
            let picked = blocking(|| rfd::FileDialog::new().set_title("Choose a song for your highlight videos")
                .add_filter("Music", &["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"]).pick_file()).await;
            let added = picked.as_ref().and_then(|p| app.add_music(p));
            json_resp(json!({"ok": added.is_some(), "id": added, "cancelled": picked.is_none(), "music": app.music()}))
        }
        "/api/music/remove" => json_resp(json!({"ok": app.remove_music(&s(&body, "id")), "music": app.music()})),
        "/api/open-profile" => {
            let region = Some(s(&body, "region")).filter(|r| !r.is_empty()).unwrap_or_else(|| app.region());
            let url = crate::lcu::opgg_url(&region, &s(&body, "name"), &s(&body, "tag"));
            if let Some(u) = &url { winutil::open_url(u); }
            ok(url.is_some())
        }
        "/api/game/keep" => ok(app.keep_game(&s(&body, "game"), body.get("keep").and_then(Value::as_bool).unwrap_or(false))),
        "/api/storage/clean" => { let w = s(&body, "what"); json_resp(json!({"removed": blocking(move || app.clean(&w)).await})) }
        "/api/smart/make" => ok(app.smart_video_now(&s(&body, "game"))),
        "/api/weekly" => ok(blocking(move || app.make_weekly(None, None)).await),
        "/api/taste/reset" => { app.taste.reset(); ok(true) }
        "/api/pick-folder" => {
            let cur = app.settings.str("output_dir");
            let c2 = cur.clone();
            let chosen = blocking(move || rfd::FileDialog::new().set_title("Choose where CLIPCO saves your clips").set_directory(&c2).pick_folder()).await;
            json_resp(json!({"chosen": chosen.map(|p| p.display().to_string()), "current": cur}))
        }
        "/api/output-folder" => {
            let (p, mv) = (s(&body, "path"), body.get("move").and_then(Value::as_bool).unwrap_or(false));
            let a = app.clone();
            let done = blocking(move || a.change_output(&p, mv)).await;
            json_resp(json!({"ok": done, "settings": app.settings.all()}))
        }
        "/api/game/skin" => {
            let key = s(&body, "game");
            let Some(skin) = body.get("skin").and_then(Value::as_i64) else { return ok(false) };
            let lib = app.library();
            let known = lib.game(&key).is_some();
            if known { let mut m = Map::new(); m.insert("skin_id".into(), json!(skin.max(0))); m.insert("skin_chosen".into(), json!(true)); lib.set_game(&key, m); }
            ok(known)
        }
        "/api/moments" => {
            let clean: Vec<Value> = body.get("moments").and_then(Value::as_array).into_iter().flatten().take(500)
                .filter_map(|m| clean_moment(m.as_object()?)).collect();
            let mut m = Map::new(); m.insert("moments".into(), json!(clean));
            app.library().set_game(&s(&body, "game"), m); ok(true)
        }
        "/api/reveal" => {
            let lib = app.library();
            let id = s(&body, "id");
            let p = if id.is_empty() { None } else { lib.path(&id) };
            let _ = std::fs::create_dir_all(&lib.folder);
            winutil::reveal(&lib.folder, p.as_deref()); ok(true)
        }
        "/api/clip/save" => { let a = app.clone(); ok(blocking(move || a.save_manual()).await) }
        "/api/hotkey/pause" => { app.pause_hotkey(body.get("paused").and_then(Value::as_bool).unwrap_or(false)); ok(true) }
        "/api/navigate" => { app.navigate(&s(&body, "page")); ok(true) }
        "/api/update/check" => { let a = app.clone(); json_resp(json!({"update": blocking(move || a.check_update()).await, "enabled": true})) }
        "/api/update/install" => ok(app.install_update()),
        "/api/quit" => { let q = cx.quit.clone(); tokio::spawn(async move { q() }); ok(true) }
        // not in the Rust version yet (later stages): the page shows these as unavailable
        _ => json_resp(json!({"ok": false, "error": "not yet in the Rust version"})),
    }
}

/// An edited moment from the editor, kept to known fields and sane sizes.
fn clean_moment(m: &Map<String, Value>) -> Option<Value> {
    let num = |k: &str| m.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
    let (start, end) = (num("start")?, num("end")?);
    if end - start < 0.5 { return None; }
    let txt = |k: &str, d: &str, n: usize| -> String {
        m.get(k).map(|v| match v { Value::String(s) => s.clone(), v => v.to_string() }).unwrap_or_else(|| d.into()).chars().take(n).collect()
    };
    let list = |k: &str, n: usize, len: usize| -> Vec<String> {
        m.get(k).and_then(Value::as_array).into_iter().flatten().take(n)
            .map(|v| match v { Value::String(s) => s.chars().take(len).collect(), v => v.to_string() }).collect()
    };
    Some(json!({"id": txt("id", "", 16), "start": start, "end": end, "key": num("key").unwrap_or(start),
                "title": txt("title", "Moment", 120), "kind": txt("kind", "manual", 20), "score": m.get("score").cloned().unwrap_or(Value::Null),
                "kinds": list("kinds", 10, 20), "tags": list("tags", 10, 60), "game_time": m.get("game_time").cloned().unwrap_or(Value::Null),
                "picked": m.get("picked").and_then(Value::as_bool).unwrap_or(false)}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn hdrs(host: Option<&str>, site: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(v) = host { h.insert(header::HOST, HeaderValue::from_str(v).unwrap()); }
        if let Some(v) = site { h.insert("sec-fetch-site", HeaderValue::from_str(v).unwrap()); }
        h
    }

    #[test]
    fn request_allowed_checks_host_and_sec_fetch_site() {
        assert!(request_allowed(&hdrs(Some("127.0.0.1:47390"), None), 47390));
        assert!(request_allowed(&hdrs(Some("localhost:47390"), Some("none")), 47390));
        assert!(request_allowed(&hdrs(Some("127.0.0.1:47390"), Some("same-origin")), 47390));

        assert!(!request_allowed(&hdrs(None, None), 47390));
        assert!(!request_allowed(&hdrs(Some("127.0.0.1:9999"), None), 47390));
        assert!(!request_allowed(&hdrs(Some("evil.example:47390"), None), 47390));
        assert!(!request_allowed(&hdrs(Some("127.0.0.1"), None), 47390));
        assert!(!request_allowed(&hdrs(Some("127.0.0.1:47390"), Some("cross-site")), 47390));
        assert!(!request_allowed(&hdrs(Some("localhost:47390"), Some("same-site")), 47390));
    }

    #[test]
    fn ctype_and_body_string_helper() {
        assert_eq!(ctype("app.JS"), "text/javascript; charset=utf-8");
        assert_eq!(ctype("style.css"), "text/css; charset=utf-8");
        assert_eq!(ctype("index.html"), "text/html; charset=utf-8");
        assert_eq!(ctype("icon.svg"), "image/svg+xml");
        assert_eq!(ctype("clip.mp4"), "video/mp4");

        let mut m = Map::new();
        m.insert("str".into(), json!("abc"));
        m.insert("num".into(), json!(42));
        m.insert("nil".into(), Value::Null);
        assert_eq!(s(&m, "str"), "abc");
        assert_eq!(s(&m, "num"), "42");
        assert_eq!(s(&m, "nil"), "");
        assert_eq!(s(&m, "missing"), "");
    }

    #[test]
    fn clean_moment_validates_and_truncates() {
        let too_short = json!({"start": 10.0, "end": 10.4}).as_object().unwrap().clone();
        assert!(clean_moment(&too_short).is_none());
        let missing_end = json!({"start": 10.0}).as_object().unwrap().clone();
        assert!(clean_moment(&missing_end).is_none());

        let long_title = "a".repeat(150);
        let tags: Vec<String> = (0..15).map(|i| format!("tag-{i}")).collect();
        let raw = json!({
            "id": "0123456789abcdef_extra",
            "start": "5.5",
            "end": 12.0,
            "title": long_title,
            "tags": tags,
            "picked": true
        }).as_object().unwrap().clone();
        let cleaned = clean_moment(&raw).unwrap();
        assert_eq!(cleaned["id"].as_str().unwrap().len(), 16);
        assert_eq!(cleaned["title"].as_str().unwrap().len(), 120);
        assert_eq!(cleaned["start"], json!(5.5));
        assert_eq!(cleaned["key"], json!(5.5));
        assert_eq!(cleaned["kind"], json!("manual"));
        assert_eq!(cleaned["picked"], json!(true));
        assert_eq!(cleaned["tags"].as_array().unwrap().len(), 10);
    }
}
