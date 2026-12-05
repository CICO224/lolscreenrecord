//! Voice clipping: say "clip that" (or "ClipCo, clip that") during a game to save a clip.
//! Recognised on this PC by Vosk (its official Windows engine and small English model, downloaded and
//! checked once), listening to your microphone only while you're in a game, for a few phrases only.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::addons::{download, extract, Setup};
use crate::settings::data_dir;
use crate::winutil::NO_WINDOW;

pub fn voice_dir() -> PathBuf {
    data_dir().join("voice")
}
fn bin_dir() -> PathBuf {
    voice_dir().join("bin")
}
fn model_dir() -> PathBuf {
    voice_dir().join("model")
}
const ENGINE: (&[&str], &str) = (&["https://files.pythonhosted.org/packages/c0/4c/deb0861f7da9696f8a255f1731bb73e9412cca29c4b3888a3fcb2a930a59/vosk-0.3.45-py3-none-win_amd64.whl"],
                                 "6994ddc68556c7e5730c3b6f6bad13320e3519b13ce3ed2aa25a86724e7c10ac");
const MODEL: (&[&str], &str) = (&["https://github.com/CICO224/lolscreenrecord/releases/download/model-vosk-small-en-us-0.15/vosk-model-small-en-us-0.15.zip",
                                   "https://huggingface.co/ambind/vosk-model-small-en-us-0.15/resolve/main/vosk-model-small-en-us-0.15_c_.zip",
                                   "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip"],
                                "30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498");
const RATE: i32 = 16000;
// "ClipCo" isn't an English word, so it's heard as "clip co". The other words are decoys, so that
// anything that sounds a bit like "clip that" lands on them instead; anything else is "[unk]".
const PHRASES: &str = r#"["clip that", "clip it", "clip co clip that", "clip co clip it", "flip", "skip", "kill", "click", "ship", "keep", "slip", "lip", "chip", "dip", "tip", "trip", "grip", "clap", "clean", "kick", "that", "it", "this", "the", "[unk]"]"#;
const COOLDOWN: Duration = Duration::from_secs(4);

/// "clip" then "that"/"it" (at most one word between), anywhere in what was said.
pub fn is_trigger(text: &str) -> bool {
    let w: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
    w.iter()
        .enumerate()
        .any(|(i, x)| x == "clip" && w[i + 1..w.len().min(i + 3)].iter().any(|y| y == "that" || y == "it"))
}

pub fn ready() -> bool {
    bin_dir().join("libvosk.dll").exists() && model_dir().join("am").is_dir()
}

/// Download the engine and model (the progress shows in Settings).
pub fn install(s: &Setup) -> Result<(), String> {
    let vd = voice_dir();
    std::fs::create_dir_all(&vd).map_err(|e| e.to_string())?;
    if !bin_dir().join("libvosk.dll").exists() {
        let whl = vd.join("engine.zip");
        download(ENGINE.0, ENGINE.1, &whl, &|p| s.progress(p * 0.25))?;
        let tmp = vd.join("bin.tmp");
        let _ = std::fs::remove_dir_all(&tmp);
        extract(&whl, &tmp, &|n| n.starts_with("vosk/") && n.ends_with(".dll"), "vosk/")?;
        let _ = std::fs::remove_dir_all(bin_dir());
        std::fs::rename(&tmp, bin_dir()).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&whl);
    }
    if !model_dir().join("am").is_dir() {
        let z = vd.join("model.zip");
        download(MODEL.0, MODEL.1, &z, &|p| s.progress(0.25 + p * 0.75))?;
        let tmp = vd.join("model.tmp");
        let _ = std::fs::remove_dir_all(&tmp);
        extract(&z, &tmp, &|_| true, "vosk-model-small-en-us-0.15/")?;
        let _ = std::fs::remove_dir_all(model_dir());
        std::fs::rename(&tmp, model_dir()).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&z);
    }
    Ok(())
}

type ModelNew = unsafe extern "C" fn(*const i8) -> *mut std::ffi::c_void;
type RecNew = unsafe extern "C" fn(*mut std::ffi::c_void, f32, *const i8) -> *mut std::ffi::c_void;
type Accept = unsafe extern "C" fn(*mut std::ffi::c_void, *const i8, i32) -> i32;
type Result_ = unsafe extern "C" fn(*mut std::ffi::c_void) -> *const i8;
type Free = unsafe extern "C" fn(*mut std::ffi::c_void);
type LogLevel = unsafe extern "C" fn(i32);

/// libvosk, loaded once with its model (kept for the next game).
struct Vosk {
    lib: libloading::Library,
    model: usize,
}
// SAFETY: `Vosk` is stored in a `'static` `OnceLock` and never unloaded or mutated; `libvosk`
// models (`VoskModel*`) are immutable and documented thread-safe to share across recognizers.
unsafe impl Send for Vosk {}
// SAFETY: See `Send` justification above; `lib` symbol lookup and read-only `VoskModel*`
// sharing across threads are thread-safe.
unsafe impl Sync for Vosk {}

fn vosk() -> Result<&'static Vosk, String> {
    static V: OnceLock<Result<Vosk, String>> = OnceLock::new();
    V.get_or_init(|| {
        // its other DLLs sit next to it
        let dir: Vec<u16> = bin_dir().as_os_str().encode_wide_null();
        // SAFETY: `dir` is a NUL-terminated UTF-16 path that outlives `SetDllDirectoryW`.
        unsafe {
            windows::Win32::System::LibraryLoader::SetDllDirectoryW(windows::core::PCWSTR(dir.as_ptr())).ok();
        }
        // SAFETY: Loads the SHA-256-verified official `libvosk.dll` installed by `install()`;
        // kept loaded for the process lifetime inside the static `OnceLock`.
        let lib = unsafe { libloading::Library::new(bin_dir().join("libvosk.dll")) }.map_err(|e| e.to_string())?;
        // SAFETY: `vosk_set_log_level` has C signature `void(int)` matching `LogLevel`.
        if let Ok(f) = unsafe { lib.get::<LogLevel>(b"vosk_set_log_level") } {
            // SAFETY: Calling `vosk_set_log_level(-1)` with a valid integer log level.
            unsafe { f(-1) };
        }
        // SAFETY: `vosk_model_new` has C signature `VoskModel*(const char*)` matching `ModelNew`.
        let new: libloading::Symbol<ModelNew> = unsafe { lib.get(b"vosk_model_new") }.map_err(|e| e.to_string())?;
        // Kaldi opens files with narrow paths: try UTF-8, then the ANSI code page's spelling
        let path = model_dir().to_string_lossy().into_owned();
        let c = std::ffi::CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: `c.as_ptr()` is a valid NUL-terminated C string that outlives `vosk_model_new`.
        let model = unsafe { new(c.as_ptr()) };
        if model.is_null() {
            return Err("couldn't load the speech model".into());
        }
        Ok(Vosk {
            model: model as usize,
            lib,
        })
    })
    .as_ref()
    .map_err(|e| e.clone())
}

trait Wide {
    fn encode_wide_null(&self) -> Vec<u16>;
}
impl Wide for std::ffi::OsStr {
    fn encode_wide_null(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain([0]).collect()
    }
}

/// Listens to one microphone until stopped; `on_trigger` runs when you say "clip that".
pub struct Listener {
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    pub error: Arc<Mutex<String>>,
}

impl Listener {
    pub fn start(ffmpeg: PathBuf, mic: String, on_trigger: Arc<dyn Fn() + Send + Sync>) -> Listener {
        let (stop, child, error) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(String::new())),
        );
        let (st, ch, er) = (stop.clone(), child.clone(), error.clone());
        std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || {
                if let Err(e) = listen(&ffmpeg, &mic, &st, &ch, on_trigger) {
                    eprintln!("voice: {e}");
                    *er.lock() = e.chars().take(200).collect();
                }
            })
            .ok();
        Listener { stop, child, error }
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let mut g = self.child.lock();
        if let Some(c) = g.as_mut() {
            let _ = c.kill();
        }
    }
}

fn listen(
    ffmpeg: &std::path::Path,
    mic: &str,
    stop: &AtomicBool,
    child: &Mutex<Option<Child>>,
    on_trigger: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), String> {
    let v = vosk()?;
    // SAFETY: `v` lives for `'static`, so `v.lib` is never unloaded while these function pointers
    // are used; each symbol name matches libvosk's C API signature.
    let (rec_new, accept, result, free) = unsafe {
        (
            *v.lib
                .get::<RecNew>(b"vosk_recognizer_new_grm")
                .map_err(|e| e.to_string())?,
            *v.lib
                .get::<Accept>(b"vosk_recognizer_accept_waveform")
                .map_err(|e| e.to_string())?,
            *v.lib
                .get::<Result_>(b"vosk_recognizer_result")
                .map_err(|e| e.to_string())?,
            *v.lib.get::<Free>(b"vosk_recognizer_free").map_err(|e| e.to_string())?,
        )
    };
    // infallible: PHRASES is a constant literal containing no NUL bytes
    let grammar = std::ffi::CString::new(PHRASES).unwrap();
    // SAFETY: `v.model` is a valid non-null `VoskModel*` alive for `'static` and `grammar` is
    // a NUL-terminated C string that outlives the call.
    let rec = unsafe { rec_new(v.model as *mut _, RATE as f32, grammar.as_ptr()) };
    if rec.is_null() {
        return Err("couldn't start the speech recognizer".into());
    }
    struct RecGuard(*mut std::ffi::c_void, Free);
    impl Drop for RecGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid non-null `VoskRecognizer*` owned exclusively by this
            // guard and freed exactly once on drop.
            unsafe { (self.1)(self.0) };
        }
    }
    let rec = RecGuard(rec, free);
    let mut c = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "dshow",
            "-audio_buffer_size",
            "50",
            "-i",
            &format!("audio={mic}"),
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-f",
            "s16le",
            "-",
        ])
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = c.stdout.take().ok_or("ffmpeg stdout unavailable")?;
    *child.lock() = Some(c);
    let (mut buf, mut last) = ([0u8; 3200], Instant::now() - COOLDOWN); // 0.1 s of audio at a time
    let mut res = Ok(());
    while !stop.load(Ordering::SeqCst) {
        let n = match out.read(&mut buf) {
            Ok(0) | Err(_) => {
                if !stop.load(Ordering::SeqCst) {
                    res = Err("The microphone stopped".into());
                }
                break;
            }
            Ok(n) => n,
        };
        // SAFETY: `rec.0` is a live `VoskRecognizer*`, `buf` is valid for at least `n` bytes
        // (`n <= buf.len() == 3200`), and `buf` outlives the call.
        if unsafe { accept(rec.0, buf.as_ptr() as *const i8, n as i32) } != 0 {
            // the end of something said
            // SAFETY: `rec.0` is a live `VoskRecognizer*`; `vosk_recognizer_result` returns a
            // NUL-terminated C string owned by the recognizer valid until the next call on `rec.0`.
            let ptr = unsafe { result(rec.0) };
            let text = if ptr.is_null() {
                String::new()
            } else {
                // SAFETY: `ptr` is non-null and NUL-terminated, borrowed before any further call on `rec.0`.
                unsafe { std::ffi::CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
            };
            let said = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v["text"].as_str().map(String::from))
                .unwrap_or_default();
            if is_trigger(&said) && last.elapsed() > COOLDOWN {
                last = Instant::now();
                on_trigger();
            }
        }
    }
    drop(rec);
    {
        let mut g = child.lock();
        if let Some(c) = g.as_mut() {
            let _ = c.kill();
        }
    }
    res
}

#[cfg(test)]
mod tests {
    /// The real engine and model (as installed for this user) on a spoken "clip that" in a 16 kHz mono
    /// s16le file named by CLIPCO_VOICE_TEST. Run with: cargo test -- --ignored
    #[test]
    #[ignore]
    fn hears_clip_that() {
        let Ok(path) = std::env::var("CLIPCO_VOICE_TEST") else {
            return;
        };
        let pcm = std::fs::read(path).unwrap();
        let v = super::vosk().expect("vosk");
        let g = std::ffi::CString::new(super::PHRASES).unwrap();
        // SAFETY: `v` lives for `'static` and symbols match libvosk's C API.
        let (new, accept, fin, free) = unsafe {
            (
                *v.lib.get::<super::RecNew>(b"vosk_recognizer_new_grm").unwrap(),
                *v.lib.get::<super::Accept>(b"vosk_recognizer_accept_waveform").unwrap(),
                *v.lib.get::<super::Result_>(b"vosk_recognizer_final_result").unwrap(),
                *v.lib.get::<super::Free>(b"vosk_recognizer_free").unwrap(),
            )
        };
        // SAFETY: `v.model` is valid for `'static` and `g` is a NUL-terminated C string.
        let rec = unsafe { new(v.model as *mut _, 16000.0, g.as_ptr()) };
        assert!(!rec.is_null());
        for c in pcm.chunks(3200) {
            // SAFETY: `rec` is valid and `c` is a readable byte slice of length `c.len()`.
            unsafe { accept(rec, c.as_ptr() as *const i8, c.len() as i32) };
        }
        // SAFETY: `rec` is valid; `fin(rec)` returns a NUL-terminated C string valid until `free(rec)`.
        let ptr = unsafe { fin(rec) };
        let heard = if ptr.is_null() {
            String::new()
        } else {
            // SAFETY: `ptr` is non-null and NUL-terminated.
            unsafe { std::ffi::CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        };
        // SAFETY: `rec` is freed exactly once after `heard` has been copied.
        unsafe { free(rec) };
        println!("heard: {heard}");
        let text = serde_json::from_str::<serde_json::Value>(&heard).unwrap()["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        assert!(super::is_trigger(&text), "{text}");
    }

    #[test]
    fn triggers_like_the_python_app() {
        for t in [
            "clip that",
            "clip it",
            "clip co clip that",
            "[unk] that [unk] clip that [unk]",
            "clip that [unk]",
            "clip click that [unk]",
        ] {
            assert!(super::is_trigger(t), "{t}");
        }
        for t in [
            "",
            "[unk]",
            "flip that",
            "clip",
            "that clip",
            "keep that",
            "ship",
            "clip the the that",
        ] {
            assert!(!super::is_trigger(t), "{t}");
        }
    }

    #[test]
    fn grammar_has_decoys_and_unknown() {
        assert!(super::PHRASES.contains("\"[unk]\""));
        assert!(super::PHRASES.contains("\"flip\""));
    }
}
