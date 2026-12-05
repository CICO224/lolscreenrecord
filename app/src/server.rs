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
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::core::App;
use crate::library::{plain_name, SavedMoment};
use crate::settings::VERSION;
use crate::winutil;

#[derive(RustEmbed)]
#[folder = "ui/"]
struct Ui;

pub type QuitFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Ctx {
    app: Arc<App>,
    port: u16,
    quit: QuitFn,
}

pub async fn serve(app: Arc<App>, listener: std::net::TcpListener, quit: QuitFn) -> std::io::Result<()> {
    let port = listener.local_addr()?.port();
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let router = Router::new().fallback(handle).with_state(Ctx { app, port, quit });
    axum::serve(listener, router).await
}

fn json_resp(v: Value) -> Response {
    json_status(StatusCode::OK, v)
}
fn json_status(code: StatusCode, v: Value) -> Response {
    (
        code,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        v.to_string(),
    )
        .into_response()
}
fn not_found() -> Response {
    json_status(StatusCode::NOT_FOUND, json!({"error": "not found"}))
}
fn forbidden() -> Response {
    json_status(StatusCode::FORBIDDEN, json!({"error": "forbidden"}))
}

fn request_allowed(headers: &HeaderMap, port: u16) -> bool {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return false;
    }
    let site = headers
        .get("sec-fetch-site")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("none");
    site == "same-origin" || site == "none"
}

async fn handle(State(cx): State<Ctx>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    // Only this PC's own page: the right Host (blocks DNS rebinding) and no requests from other websites.
    if !request_allowed(&headers, cx.port) {
        return forbidden();
    }
    let path = percent_decode_str(uri.path()).decode_utf8_lossy().into_owned();
    match method {
        Method::GET => get(cx, &path, uri.query().unwrap_or(""), &headers).await,
        Method::POST => {
            // a custom header means other websites' requests need a preflight, which is never approved
            if headers.get("x-lolrec").and_then(|h| h.to_str().ok()) != Some("1") {
                return forbidden();
            }
            if body.len() > 1_000_000 {
                return json_status(StatusCode::PAYLOAD_TOO_LARGE, json!({"error": "bad request"}));
            }
            let body: Map<String, Value> = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None })
                .unwrap_or_default();
            post(cx, &path, body).await
        }
        _ => not_found(),
    }
}

/// Run blocking work (file IO, downloads, ffmpeg) off the async threads.
/// Falls back to `T::default()` if the task is cancelled (e.g. during runtime shutdown)
/// rather than panicking and aborting the process.
async fn blocking<T: Default + Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(f).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("blocking task failed: {e}");
            T::default()
        }
    }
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
            let game = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("game="))
                .map(|v| percent_decode_str(v).decode_utf8_lossy().into_owned())
                .unwrap_or_default();
            return json_resp(blocking(move || app.review_full(&game)).await);
        }
        _ => {}
    }
    let parts: Vec<&str> = path.split('/').collect();
    if let Some(name) = path.strip_prefix("/ui/") {
        return ui_file(name);
    }
    if let Some(name) = path.strip_prefix("/media/") {
        return match app.library().path(name) {
            Some(p) => file(p, headers, false).await,
            None => not_found(),
        };
    }
    if let Some(id) = path.strip_prefix("/music/") {
        return match app.music_path(id) {
            Some(p) => file(p, headers, false).await,
            None => not_found(),
        };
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
            let (champ, skin) = (
                champ.to_string(),
                skin.trim_end_matches(".jpg").parse::<i64>().unwrap_or(0),
            );
            blocking(move || app.ddragon.splash(&champ, skin)).await
        }
        ["", "frame", key, t] => {
            let (key, t) = (
                key.to_string(),
                t.trim_end_matches(".jpg").parse::<f64>().unwrap_or(f64::NAN),
            );
            blocking(move || app.frame(&key, t)).await
        }
        ["", "ddragon", kind, key] => {
            let (kind, key) = (kind.to_string(), key.to_string());
            blocking(move || app.ddragon.icon(&kind, &key)).await
        }
        _ => return not_found(),
    };
    match found {
        Some(p) => file(p, headers, true).await,
        None => not_found(),
    }
}

/// index.html with the chosen theme and accent applied up front (no flash of the wrong colors).
fn page(app: &App) -> Response {
    let Some(f) = Ui::get("index.html") else {
        return not_found();
    };
    let mut html = String::from_utf8_lossy(&f.data).into_owned();
    let s = &app.settings;
    let mut attrs = String::new();
    let look = s.str("appearance");
    if look == "light" || look == "dark" {
        attrs += &format!(" data-theme=\"{look}\"");
    }
    let accent = s.str("accent");
    if accent.len() == 7 && accent.starts_with('#') && accent[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        let ch = |i: usize| u8::from_str_radix(&accent[i..i + 2], 16).unwrap_or(0) as f64;
        let dark_text = 0.2126 * ch(1) + 0.7152 * ch(3) + 0.0722 * ch(5) > 165.0;
        attrs += &format!(
            " data-accent=\"custom\" style=\"--accent:{accent};--on-accent:{}\"",
            if dark_text { "#1d1d1f" } else { "#ffffff" }
        );
    } else if accent != "blue" {
        attrs += &format!(" data-accent=\"{accent}\"");
    }
    if s.str("window_controls") == "windows" {
        attrs += " class=\"winctl\"";
    }
    html = html.replacen("<html lang=\"en\">", &format!("<html lang=\"en\"{attrs}>"), 1);
    static R: OnceLock<Regex> = OnceLock::new();
    // infallible: valid constant regex literal
    let re = R.get_or_init(|| Regex::new(r#"(["'(])/ui/([\w.-]+)"#).unwrap());
    html = re
        .replace_all(&html, |c: &regex::Captures| {
            format!("{}/ui/{}?v={VERSION}", &c[1], &c[2])
        })
        .into_owned();
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        html,
    )
        .into_response()
}

/// A file of the page (e.g. the save sound), as bytes.
pub fn ui_bytes(name: &str) -> Option<Vec<u8>> {
    Ui::get(name).map(|f| f.data.into_owned())
}

fn ui_file(name: &str) -> Response {
    let Some(n) = plain_name(name) else { return not_found() };
    let Some(f) = Ui::get(&n) else { return not_found() };
    (
        [
            (header::CONTENT_TYPE, ctype(&n)),
            (header::CACHE_CONTROL, "no-cache".to_string()),
        ],
        f.data.into_owned(),
    )
        .into_response()
}

fn ctype(name: &str) -> String {
    let lower = name.to_lowercase();
    for (ext, t) in [
        (".js", "text/javascript; charset=utf-8"),
        (".css", "text/css; charset=utf-8"),
        (".html", "text/html; charset=utf-8"),
        (".svg", "image/svg+xml"),
    ] {
        if lower.ends_with(ext) {
            return t.into();
        }
    }
    mime_guess::from_path(name).first_or_octet_stream().to_string()
}

/// A file, with Range support so videos can seek.
async fn file(path: PathBuf, headers: &HeaderMap, cache: bool) -> Response {
    let Ok(mut f) = tokio::fs::File::open(&path).await else {
        return not_found();
    };
    let Ok(size) = f.metadata().await.map(|m| m.len()) else {
        return not_found();
    };
    let (mut start, mut end, mut partial) = (0u64, size.saturating_sub(1), false);
    if let Some(r) = headers
        .get(header::RANGE)
        .and_then(|h| h.to_str().ok())
        .and_then(|r| r.strip_prefix("bytes="))
    {
        let first = r.split(',').next().unwrap_or("");
        let (a, b) = first.split_once('-').unwrap_or((first, ""));
        partial = true;
        if !a.is_empty() {
            if let Ok(a) = a.parse::<u64>() {
                start = a;
            }
            if let Ok(b) = b.parse::<u64>() {
                end = b.min(size.saturating_sub(1));
            }
        } else if let Ok(b) = b.parse::<u64>() {
            start = size.saturating_sub(b);
        }
        if start > end || size == 0 {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                "",
            )
                .into_response();
        }
    }
    if f.seek(SeekFrom::Start(start)).await.is_err() {
        return not_found();
    }
    let len = if size == 0 { 0 } else { end - start + 1 };
    let stream = tokio_util::io::ReaderStream::with_capacity(f.take(len), 256 * 1024);
    let mut b = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, ctype(&path.to_string_lossy()))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, if cache { "max-age=86400" } else { "no-cache" });
    if partial {
        b = b.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    b.body(Body::from_stream(stream)).unwrap_or_else(|_| not_found())
}

fn value_to_string(v: Value) -> String {
    match v {
        Value::String(s) => s,
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
#[cfg(test)]
fn s(body: &Map<String, Value>, k: &str) -> String {
    body.get(k).cloned().map(value_to_string).unwrap_or_default()
}
fn de_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(value_to_string(Value::deserialize(d)?))
}
fn de_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_bool().unwrap_or(false))
}
fn de_opt_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Value::deserialize(d)?.as_f64())
}
fn de_opt_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(Value::deserialize(d)?.as_i64())
}
fn de_string_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        _ => vec![],
    })
}
fn de_value_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Value>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a,
        _ => vec![],
    })
}
fn de_batch<'de, D: Deserializer<'de>>(d: D) -> Result<Option<(i64, i64)>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(v.as_array().and_then(|b| {
        let (i, n) = (b.first()?.as_i64()?, b.get(1)?.as_i64()?);
        (b.len() == 2 && 1 <= i && i <= n && n <= 500).then_some((i, n))
    }))
}
fn req<T: DeserializeOwned + Default>(body: Map<String, Value>) -> T {
    serde_json::from_value(Value::Object(body)).unwrap_or_default()
}

#[derive(Default, Deserialize)]
struct OpenLinkReq {
    #[serde(default, deserialize_with = "de_string")]
    which: String,
}
#[derive(Default, Deserialize)]
struct FoldersReq {
    #[serde(default, deserialize_with = "de_string")]
    action: String,
    #[serde(default, deserialize_with = "de_string")]
    name: String,
    #[serde(default, deserialize_with = "de_string")]
    new: String,
}
#[derive(Default, Deserialize)]
struct ClipFolderReq {
    #[serde(default, deserialize_with = "de_string_vec")]
    ids: Vec<String>,
    #[serde(default, deserialize_with = "de_string")]
    folder: String,
}
#[derive(Default, Deserialize)]
struct ClipFavoriteReq {
    #[serde(default, deserialize_with = "de_string")]
    id: String,
    #[serde(default, deserialize_with = "de_bool")]
    fav: bool,
}
#[derive(Default, Deserialize)]
struct ClipRenameReq {
    #[serde(default, deserialize_with = "de_string")]
    id: String,
    #[serde(default, deserialize_with = "de_string")]
    title: String,
}
#[derive(Default, Deserialize)]
struct IdReq {
    #[serde(default, deserialize_with = "de_string")]
    id: String,
}
#[derive(Default, Deserialize)]
struct ClipTrimReq {
    #[serde(default, deserialize_with = "de_string")]
    id: String,
    #[serde(default, deserialize_with = "de_opt_f64")]
    start: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    end: Option<f64>,
}
#[derive(Default, Deserialize)]
struct ClipExportReq {
    #[serde(default, deserialize_with = "de_string")]
    id: String,
    #[serde(default, deserialize_with = "de_string")]
    preset: String,
    #[serde(default, deserialize_with = "de_opt_f64")]
    focus: Option<f64>,
}
#[derive(Default, Deserialize)]
struct ReelReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
    #[serde(default, deserialize_with = "de_string_vec")]
    ids: Vec<String>,
    #[serde(default, deserialize_with = "de_bool")]
    intro: bool,
}
#[derive(Default, Deserialize)]
struct HighlightsReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
    #[serde(default, deserialize_with = "de_value_vec")]
    ranges: Vec<Value>,
    #[serde(default, deserialize_with = "de_bool")]
    intro: bool,
    #[serde(default, deserialize_with = "de_string")]
    title: String,
    #[serde(default)]
    music: Value,
    #[serde(default, deserialize_with = "de_opt_f64")]
    vertical: Option<f64>,
    #[serde(default, deserialize_with = "de_string")]
    mode: String,
    #[serde(default, deserialize_with = "de_bool")]
    rank: bool,
    #[serde(default, deserialize_with = "de_batch")]
    batch: Option<(i64, i64)>,
}
#[derive(Default, Deserialize)]
struct GameReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
}
#[derive(Default, Deserialize)]
struct LoudnessReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
    #[serde(default, deserialize_with = "de_value_vec")]
    ranges: Vec<Value>,
}
#[derive(Default, Deserialize)]
struct OpenProfileReq {
    #[serde(default, deserialize_with = "de_string")]
    region: String,
    #[serde(default, deserialize_with = "de_string")]
    name: String,
    #[serde(default, deserialize_with = "de_string")]
    tag: String,
}
#[derive(Default, Deserialize)]
struct KeepGameReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
    #[serde(default, deserialize_with = "de_bool")]
    keep: bool,
}
#[derive(Default, Deserialize)]
struct CleanStorageReq {
    #[serde(default, deserialize_with = "de_string")]
    what: String,
}
#[derive(Default, Deserialize)]
struct OutputFolderReq {
    #[serde(default, deserialize_with = "de_string")]
    path: String,
    #[serde(default, rename = "move", deserialize_with = "de_bool")]
    mv: bool,
}
#[derive(Default, Deserialize)]
struct GameSkinReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
    #[serde(default, deserialize_with = "de_opt_i64")]
    skin: Option<i64>,
}
#[derive(Default, Deserialize)]
struct MomentsReq {
    #[serde(default, deserialize_with = "de_string")]
    game: String,
    #[serde(default, deserialize_with = "de_value_vec")]
    moments: Vec<Value>,
}
#[derive(Default, Deserialize)]
struct HotkeyPauseReq {
    #[serde(default, deserialize_with = "de_bool")]
    paused: bool,
}
#[derive(Default, Deserialize)]
struct NavigateReq {
    #[serde(default, deserialize_with = "de_string")]
    page: String,
}

fn ok_resp(b: bool) -> Response {
    json_resp(json!({"ok": b}))
}
fn not_yet() -> Response {
    json_resp(json!({"ok": false, "error": "not yet in the Rust version"}))
}

async fn post(cx: Ctx, path: &str, body: Map<String, Value>) -> Response {
    let app = cx.app.clone();
    match path {
        "/api/settings" => post_settings(app, body).await,
        "/api/clip/folder" | "/api/clip/favorite" | "/api/clip/rename" | "/api/clip/delete" | "/api/clip/edit"
        | "/api/clip/trim" | "/api/clip/export" | "/api/clip/upload" | "/api/clip/save" => {
            post_clip(app, path, body).await
        }
        "/api/reel" | "/api/highlights" | "/api/smart/make" | "/api/weekly" => post_video(app, path, body).await,
        "/api/rank" | "/api/loudness" | "/api/game/keep" | "/api/game/skin" | "/api/moments" => {
            post_game(app, path, body).await
        }
        "/api/music/add" | "/api/music/remove" => post_music(app, path, body).await,
        "/api/folders" | "/api/storage/clean" | "/api/pick-folder" | "/api/output-folder" | "/api/taste/reset" => {
            post_storage(app, path, body).await
        }
        "/api/open-link"
        | "/api/open-profile"
        | "/api/reveal"
        | "/api/hotkey/pause"
        | "/api/navigate"
        | "/api/update/check"
        | "/api/update/install"
        | "/api/quit" => post_app(cx, path, body).await,
        // not in the Rust version yet (later stages): the page shows these as unavailable
        _ => not_yet(),
    }
}

async fn post_settings(app: Arc<App>, body: Map<String, Value>) -> Response {
    let applied = blocking({
        let app = app.clone();
        move || app.apply_settings(&body)
    })
    .await;
    json_resp(json!({"applied": applied, "settings": app.settings.all(), "options": app.options()}))
}

async fn post_clip(app: Arc<App>, path: &str, body: Map<String, Value>) -> Response {
    match path {
        "/api/clip/folder" => {
            let mut r: ClipFolderReq = req(body);
            r.ids.truncate(500);
            ok_resp(app.library().set_folder(&r.ids, &r.folder))
        }
        "/api/clip/favorite" => {
            let r: ClipFavoriteReq = req(body);
            app.set_favorite(&r.id, r.fav);
            ok_resp(true)
        }
        "/api/clip/rename" => {
            let r: ClipRenameReq = req(body);
            app.library().rename(&r.id, &r.title);
            ok_resp(true)
        }
        "/api/clip/delete" => {
            let r: IdReq = req(body);
            app.delete_clip(&r.id);
            ok_resp(true)
        }
        "/api/clip/edit" => {
            let r: IdReq = req(body);
            let key = blocking(move || app.clip_project(&r.id)).await;
            json_resp(json!({"ok": key.is_some(), "game": key}))
        }
        "/api/clip/trim" => {
            let r: ClipTrimReq = req(body);
            ok_resp(match (r.start, r.end) {
                (Some(a), Some(b)) => app.trim_clip(&r.id, a, b),
                _ => false,
            })
        }
        "/api/clip/export" => {
            let r: ClipExportReq = req(body);
            let focus = r.focus.filter(|f| f.is_finite()).unwrap_or(0.5);
            ok_resp(blocking(move || app.export_clip(&r.id, &r.preset, focus)).await)
        }
        "/api/clip/upload" => {
            let r: IdReq = req(body);
            ok_resp(app.upload_clip(&r.id))
        }
        "/api/clip/save" => {
            let a = app.clone();
            ok_resp(blocking(move || a.save_manual()).await)
        }
        _ => not_yet(),
    }
}

async fn post_video(app: Arc<App>, path: &str, body: Map<String, Value>) -> Response {
    match path {
        "/api/reel" => {
            let r: ReelReq = req(body);
            ok_resp(app.custom_reel(&r.game, &r.ids, r.intro))
        }
        "/api/highlights" => {
            let r: HighlightsReq = req(body);
            let vertical = r.vertical.filter(|v| v.is_finite());
            let ok_ = blocking(move || {
                app.export_highlights(
                    &r.game, &r.ranges, r.intro, &r.title, &r.music, vertical, &r.mode, r.rank, r.batch,
                )
            })
            .await;
            ok_resp(ok_)
        }
        "/api/smart/make" => {
            let r: GameReq = req(body);
            ok_resp(app.smart_video_now(&r.game))
        }
        "/api/weekly" => ok_resp(blocking(move || app.make_weekly(None, None)).await),
        _ => not_yet(),
    }
}

async fn post_game(app: Arc<App>, path: &str, body: Map<String, Value>) -> Response {
    match path {
        "/api/rank" => {
            let r: GameReq = req(body);
            json_resp(json!({"rank": blocking(move || app.rank(&r.game)).await}))
        }
        "/api/loudness" => {
            let r: LoudnessReq = req(body);
            json_resp(json!({"db": blocking(move || app.loudness(&r.game, &r.ranges)).await}))
        }
        "/api/game/keep" => {
            let r: KeepGameReq = req(body);
            ok_resp(app.keep_game(&r.game, r.keep))
        }
        "/api/game/skin" => {
            let r: GameSkinReq = req(body);
            let Some(skin) = r.skin else { return ok_resp(false) };
            let lib = app.library();
            let known = lib.game(&r.game).is_some();
            if known {
                let mut m = Map::new();
                m.insert("skin_id".into(), json!(skin.max(0)));
                m.insert("skin_chosen".into(), json!(true));
                lib.set_game(&r.game, m);
            }
            ok_resp(known)
        }
        "/api/moments" => {
            let r: MomentsReq = req(body);
            let clean: Vec<SavedMoment> = r
                .moments
                .iter()
                .take(500)
                .filter_map(|m| clean_moment(m.as_object()?))
                .collect();
            let mut m = Map::new();
            m.insert("moments".into(), json!(clean));
            app.library().set_game(&r.game, m);
            ok_resp(true)
        }
        _ => not_yet(),
    }
}

async fn post_music(app: Arc<App>, path: &str, body: Map<String, Value>) -> Response {
    match path {
        "/api/music/add" => {
            let picked = blocking(|| {
                rfd::FileDialog::new()
                    .set_title("Choose a song for your highlight videos")
                    .add_filter("Music", &["mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"])
                    .pick_file()
            })
            .await;
            let added = picked.as_ref().and_then(|p| app.add_music(p));
            json_resp(json!({"ok": added.is_some(), "id": added, "cancelled": picked.is_none(), "music": app.music()}))
        }
        "/api/music/remove" => {
            let r: IdReq = req(body);
            json_resp(json!({"ok": app.remove_music(&r.id), "music": app.music()}))
        }
        _ => not_yet(),
    }
}

async fn post_storage(app: Arc<App>, path: &str, body: Map<String, Value>) -> Response {
    match path {
        "/api/folders" => {
            let r: FoldersReq = req(body);
            let done = app.library().edit_folder(&r.action, &r.name, &r.new);
            json_resp(json!({"ok": done, "folders": app.library().folders()}))
        }
        "/api/storage/clean" => {
            let r: CleanStorageReq = req(body);
            json_resp(json!({"removed": blocking(move || app.clean(&r.what)).await}))
        }
        "/api/taste/reset" => {
            app.taste.reset();
            ok_resp(true)
        }
        "/api/pick-folder" => {
            let cur = app.settings.str("output_dir");
            let c2 = cur.clone();
            let chosen = blocking(move || {
                rfd::FileDialog::new()
                    .set_title("Choose where CLIPCO saves your clips")
                    .set_directory(&c2)
                    .pick_folder()
            })
            .await;
            json_resp(json!({"chosen": chosen.map(|p| p.display().to_string()), "current": cur}))
        }
        "/api/output-folder" => {
            let r: OutputFolderReq = req(body);
            let a = app.clone();
            let done = blocking(move || a.change_output(&r.path, r.mv)).await;
            json_resp(json!({"ok": done, "settings": app.settings.all()}))
        }
        _ => not_yet(),
    }
}

async fn post_app(cx: Ctx, path: &str, body: Map<String, Value>) -> Response {
    let app = cx.app;
    match path {
        "/api/open-link" => {
            let r: OpenLinkReq = req(body);
            let base = format!("https://github.com/{}", crate::UPDATE_REPO);
            let url = match r.which.as_str() {
                "repo" => Some(base.clone()),
                "releases" => Some(format!("{base}/releases")),
                "issues" => Some(format!("{base}/issues")),
                "license" => Some(format!("{base}/blob/main/LICENSE")),
                "donate" => Some(crate::supporters::DONATE_URL.to_string()),
                _ => None,
            };
            if let Some(u) = &url {
                winutil::open_url(u);
            }
            ok_resp(url.is_some())
        }
        "/api/open-profile" => {
            let r: OpenProfileReq = req(body);
            let region = Some(r.region).filter(|s| !s.is_empty()).unwrap_or_else(|| app.region());
            let url = crate::lcu::opgg_url(&region, &r.name, &r.tag);
            if let Some(u) = &url {
                winutil::open_url(u);
            }
            ok_resp(url.is_some())
        }
        "/api/reveal" => {
            let lib = app.library();
            let r: IdReq = req(body);
            let p = if r.id.is_empty() { None } else { lib.path(&r.id) };
            let _ = std::fs::create_dir_all(&lib.folder);
            winutil::reveal(&lib.folder, p.as_deref());
            ok_resp(true)
        }
        "/api/hotkey/pause" => {
            let r: HotkeyPauseReq = req(body);
            app.pause_hotkey(r.paused);
            ok_resp(true)
        }
        "/api/navigate" => {
            let r: NavigateReq = req(body);
            app.navigate(&r.page);
            ok_resp(true)
        }
        "/api/update/check" => {
            let a = app.clone();
            json_resp(json!({"update": blocking(move || a.check_update()).await, "enabled": true}))
        }
        "/api/update/install" => ok_resp(app.install_update()),
        "/api/quit" => {
            let q = cx.quit;
            tokio::spawn(async move { q() });
            ok_resp(true)
        }
        _ => not_yet(),
    }
}

/// An edited moment from the editor, kept to known fields and sane sizes.
fn clean_moment(m: &Map<String, Value>) -> Option<SavedMoment> {
    let num = |k: &str| m.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
    let (start, end) = (num("start")?, num("end")?);
    if end - start < 0.5 {
        return None;
    }
    let txt = |k: &str, d: &str, n: usize| -> String {
        m.get(k)
            .map(|v| match v {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            })
            .unwrap_or_else(|| d.into())
            .chars()
            .take(n)
            .collect()
    };
    let list = |k: &str, n: usize, len: usize| -> Vec<String> {
        m.get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(n)
            .map(|v| match v {
                Value::String(s) => s.chars().take(len).collect(),
                v => v.to_string(),
            })
            .collect()
    };
    let opt_num = |k: &str| {
        m.get(k).and_then(|v| match v {
            Value::Number(n) => Some(n.clone()),
            _ => None,
        })
    };
    Some(SavedMoment {
        id: txt("id", "", 16),
        start,
        end,
        key: num("key").unwrap_or(start),
        title: txt("title", "Moment", 120),
        kind: txt("kind", "manual", 20),
        kinds: list("kinds", 10, 20),
        score: opt_num("score"),
        tags: list("tags", 10, 60),
        game_time: opt_num("game_time"),
        picked: m.get("picked").and_then(Value::as_bool).unwrap_or(false),
        extra: Map::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn hdrs(host: Option<&str>, site: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(v) = host {
            h.insert(header::HOST, HeaderValue::from_str(v).unwrap());
        }
        if let Some(v) = site {
            h.insert("sec-fetch-site", HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn request_allowed_checks_host_and_sec_fetch_site() {
        assert!(request_allowed(&hdrs(Some("127.0.0.1:47390"), None), 47390));
        assert!(request_allowed(&hdrs(Some("localhost:47390"), Some("none")), 47390));
        assert!(request_allowed(
            &hdrs(Some("127.0.0.1:47390"), Some("same-origin")),
            47390
        ));

        assert!(!request_allowed(&hdrs(None, None), 47390));
        assert!(!request_allowed(&hdrs(Some("127.0.0.1:9999"), None), 47390));
        assert!(!request_allowed(&hdrs(Some("evil.example:47390"), None), 47390));
        assert!(!request_allowed(&hdrs(Some("127.0.0.1"), None), 47390));
        assert!(!request_allowed(
            &hdrs(Some("127.0.0.1:47390"), Some("cross-site")),
            47390
        ));
        assert!(!request_allowed(
            &hdrs(Some("localhost:47390"), Some("same-site")),
            47390
        ));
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
        })
        .as_object()
        .unwrap()
        .clone();
        let cleaned = clean_moment(&raw).unwrap();
        assert_eq!(cleaned.id.len(), 16);
        assert_eq!(cleaned.title.len(), 120);
        assert_eq!(cleaned.start, 5.5);
        assert_eq!(cleaned.key, 5.5);
        assert_eq!(cleaned.kind, "manual");
        assert!(cleaned.picked);
        assert_eq!(cleaned.tags.len(), 10);

        let with_nums = json!({"start": 1.0, "end": 5.0, "score": 5, "game_time": 120.5})
            .as_object()
            .unwrap()
            .clone();
        let cn = clean_moment(&with_nums).unwrap();
        let cnv = serde_json::to_value(&cn).unwrap();
        assert_eq!(cnv["score"], json!(5));
        assert_eq!(cnv["game_time"], json!(120.5));
    }

    #[test]
    fn typed_requests_lenient_parsing() {
        let map = |v: Value| v.as_object().unwrap().clone();

        // Number where string is expected, null, and missing
        let r: ClipRenameReq = req(map(json!({"id": 12345, "title": null})));
        assert_eq!(r.id, "12345");
        assert_eq!(r.title, "");

        let r: FoldersReq = req(map(json!({"action": "rename", "name": 42})));
        assert_eq!(r.action, "rename");
        assert_eq!(r.name, "42");
        assert_eq!(r.new, "");

        // Wrong type on one field does not drop sibling fields
        let r: ClipFavoriteReq = req(map(json!({"id": "clip.mp4", "fav": "yes"})));
        assert_eq!(r.id, "clip.mp4");
        assert!(!r.fav);

        let r: ClipTrimReq = req(map(json!({"id": "clip.mp4", "start": "bad", "end": 10.5})));
        assert_eq!(r.id, "clip.mp4");
        assert_eq!(r.start, None);
        assert_eq!(r.end, Some(10.5));

        // Array skips non-strings, folder accepts number
        let r: ClipFolderReq = req(map(json!({"ids": ["a.mp4", 42, null, "b.mp4"], "folder": 7})));
        assert_eq!(r.ids, vec!["a.mp4", "b.mp4"]);
        assert_eq!(r.folder, "7");

        // Renamed field "move"
        let r: OutputFolderReq = req(map(json!({"path": r"D:\Clips", "move": true})));
        assert_eq!(r.path, r"D:\Clips");
        assert!(r.mv);

        // Highlights batch bounds, music passthrough, vertical leniency
        let r: HighlightsReq = req(map(json!({
            "game": 20261202, "ranges": [{"start": 1, "end": 5}], "intro": true,
            "title": "My Reel", "music": {"id": "rise"}, "vertical": 0.5, "mode": "ranked", "rank": true, "batch": [1, 3]
        })));
        assert_eq!(r.game, "20261202");
        assert_eq!(r.ranges.len(), 1);
        assert!(r.intro);
        assert_eq!(r.music, json!({"id": "rise"}));
        assert_eq!(r.vertical, Some(0.5));
        assert!(r.rank);
        assert_eq!(r.batch, Some((1, 3)));

        for bad_batch in [
            json!([0, 3]),
            json!([4, 3]),
            json!([1, 501]),
            json!([1]),
            json!("bad"),
            Value::Null,
        ] {
            let r: HighlightsReq = req(map(json!({"batch": bad_batch})));
            assert_eq!(r.batch, None);
        }

        // GameSkinReq
        let r: GameSkinReq = req(map(json!({"game": 99, "skin": 3})));
        assert_eq!(r.game, "99");
        assert_eq!(r.skin, Some(3));
        let r: GameSkinReq = req(map(json!({"game": "g1", "skin": "3"})));
        assert_eq!(r.game, "g1");
        assert_eq!(r.skin, None);
    }
}
