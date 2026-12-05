//! FFmpeg capture: the same pipeline as the Python app (Windows Graphics Capture of the League
//! window, or Desktop Duplication of a screen, into the graphics card's encoder), written as
//! 2-second MPEG-TS segments. Clip-only recording keeps a ring of them; Full game keeps them all
//! and joins them when the game ends. Clips are cut by stream copy: instant, no re-encode.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use regex::Regex;

use crate::audio::Loopback;
use crate::winutil::NO_WINDOW;

const BELOW_NORMAL: u32 = 0x0000_4000;
pub const ENCODER_NAMES: [(&str, &str); 4] = [
    ("h264_amf", "AMD (AMF)"),
    ("h264_nvenc", "NVIDIA (NVENC)"),
    ("h264_qsv", "Intel (Quick Sync)"),
    ("libx264", "CPU (x264)"),
];
pub fn encoder_name(id: &str) -> String {
    ENCODER_NAMES
        .iter()
        .find(|(k, _)| *k == id)
        .map_or(id, |(_, v)| v)
        .to_string()
}
fn qp(quality: &str) -> u32 {
    match quality {
        "low" => 28,
        "high" => 19,
        _ => 23,
    }
}

pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Run ffmpeg (or anything) without a console window; (success, stderr).
pub fn run_quiet(exe: &Path, args: &[&str], low_priority: bool) -> (bool, String) {
    let out = Command::new(exe)
        .args(args)
        .creation_flags(NO_WINDOW | if low_priority { BELOW_NORMAL } else { 0 })
        .stdin(Stdio::null())
        .output();
    match out {
        Ok(o) => (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned()),
        Err(e) => (false, e.to_string()),
    }
}

/// Encoders that actually work on this PC, best first (x264 always works).
pub fn detect_encoders(ffmpeg: &Path) -> Vec<String> {
    let mut ok: Vec<String> = ["h264_amf", "h264_nvenc", "h264_qsv"]
        .iter()
        .filter(|enc| {
            run_quiet(
                ffmpeg,
                &[
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=black:s=640x360:r=30,format=bgra",
                    "-frames:v",
                    "5",
                    "-c:v",
                    enc,
                    "-f",
                    "null",
                    "-",
                ],
                false,
            )
            .0
        })
        .map(|s| s.to_string())
        .collect();
    ok.push("libx264".into());
    ok
}

pub fn list_microphones(ffmpeg: &Path) -> Vec<String> {
    let (_, err) = run_quiet(
        ffmpeg,
        &["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"],
        false,
    );
    parse_microphones(&err)
}

fn parse_microphones(err: &str) -> Vec<String> {
    err.lines()
        .filter(|l| l.trim_end().ends_with("(audio)") && l.contains('"'))
        .filter_map(|l| l.split('"').nth(1).map(String::from))
        .collect()
}

/// Duration from ffmpeg's own banner (no ffprobe needed).
pub fn probe_duration(ffmpeg: &Path, video: &Path) -> f64 {
    let (_, err) = run_quiet(ffmpeg, &["-hide_banner", "-i", &video.to_string_lossy()], false);
    parse_duration(&err)
}

fn parse_duration(err: &str) -> f64 {
    static R: OnceLock<Regex> = OnceLock::new();
    // infallible: valid constant regex literal
    R.get_or_init(|| Regex::new(r"Duration: (\d+):(\d+):(\d+(?:\.\d+)?)").unwrap())
        .captures(err)
        .map_or(0.0, |c| {
            c[1].parse::<f64>().unwrap_or(0.0) * 3600.0
                + c[2].parse::<f64>().unwrap_or(0.0) * 60.0
                + c[3].parse::<f64>().unwrap_or(0.0)
        })
}

pub fn make_thumbnail(ffmpeg: &Path, video: &Path, thumb: &Path, at: f64) {
    if let Some(d) = thumb.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    run_quiet(
        ffmpeg,
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            &format!("{:.2}", at.max(0.0)),
            "-i",
            &video.to_string_lossy(),
            "-frames:v",
            "1",
            "-vf",
            "scale=480:-2",
            "-q:v",
            "5",
            &thumb.to_string_lossy(),
        ],
        false,
    );
}

/// Join files that share one encoding into `out`, without re-encoding.
pub fn concat(ffmpeg: &Path, files: &[PathBuf], out: &Path, tmp_dir: &Path) -> bool {
    let _ = std::fs::create_dir_all(tmp_dir);
    let list = tmp_dir.join(format!("concat_{:?}.txt", std::thread::current().id()).replace(['(', ')'], ""));
    let body: String = files
        .iter()
        .map(|p| {
            let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            let s = abs
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .replace('\\', "/")
                .replace('\'', "'\\''");
            format!("file '{s}'\n")
        })
        .collect();
    if std::fs::write(&list, body).is_err() {
        return false;
    }
    let tmp = out.with_extension("part.mp4");
    let (ok, err) = run_quiet(
        ffmpeg,
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            &list.to_string_lossy(),
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            &tmp.to_string_lossy(),
        ],
        false,
    );
    let _ = std::fs::remove_file(&list);
    if !ok || !tmp.exists() {
        eprintln!(
            "concat failed: {}",
            err.chars()
                .rev()
                .take(400)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        );
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    std::fs::rename(&tmp, out).is_ok()
}

// -- the League window -------------------------------------------------------------------------
pub const GAME_WINDOW_TITLE: &str = "League of Legends (TM) Client";
const GAME_EXE: &str = "league of legends.exe";

/// (window handle, process id) of the running League game, if any.
pub fn find_game() -> (Option<isize>, Option<u32>) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let title = HSTRING::from(GAME_WINDOW_TITLE);
    // SAFETY: `&title` is a valid NUL-terminated UTF-16 `HSTRING`; `FindWindowW` returns
    // an `HWND` which is checked for non-null before passing to `GetWindowThreadProcessId`
    // with a valid writable `&mut pid`.
    let found = unsafe {
        if let Ok(h) = FindWindowW(None, &title) {
            if !h.0.is_null() {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                Some((h.0 as isize, (pid != 0).then_some(pid)))
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some((h, pid)) = found {
        return (Some(h), pid);
    }
    (None, process_id(GAME_EXE))
}

/// The id of a running process by exe name (case-insensitive).
pub fn process_id(exe: &str) -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    // SAFETY: `CreateToolhelp32Snapshot` takes only value arguments and returns an owned handle.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut e = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = None;
    // SAFETY: `snap` is a valid snapshot handle and `e.dwSize` is set to `size_of::<PROCESSENTRY32W>()`.
    let mut ok = unsafe { Process32FirstW(snap, &mut e) }.is_ok();
    while ok {
        let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
        if String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase() == exe {
            found = Some(e.th32ProcessID);
            break;
        }
        // SAFETY: `snap` is still open and `&mut e` remains a valid `PROCESSENTRY32W`.
        ok = unsafe { Process32NextW(snap, &mut e) }.is_ok();
    }
    // SAFETY: `snap` is an owned valid handle closed exactly once here.
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    found
}

pub fn monitor_count() -> i32 {
    // SAFETY: `GetSystemMetrics` takes only a constant integer index and has no preconditions.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CMONITORS)
    }
    .max(1)
}

// -- configuration and the ffmpeg process --------------------------------------------------------
#[derive(Clone)]
pub struct CaptureConfig {
    pub ffmpeg: PathBuf,
    pub encoder: String,
    pub fps: u32,
    pub quality: String,
    pub monitor: u32,
    pub keyframe_seconds: u32,
    pub cursor: bool,
    pub window: Option<isize>, // record only this window (Windows Graphics Capture)
}

impl CaptureConfig {
    fn video_input(&self) -> Vec<String> {
        let src = if let Some(w) = self.window {
            // only the game window: other windows on top, the taskbar and the desktop never show
            format!("gfxcapture=hwnd={w}:max_framerate={}:capture_cursor={}:display_border=0:width=-2:height=-2,hwdownload,format=bgra",
                    self.fps, self.cursor as u8)
        } else if self.encoder == "h264_amf" && !self.cursor {
            // AMD's own capture keeps frames on the GPU end to end (it can't draw the cursor)
            format!("vsrc_amf=monitor_index={}:framerate={}", self.monitor, self.fps)
        } else {
            format!(
                "ddagrab=output_idx={}:framerate={}:draw_mouse=1,hwdownload,format=bgra",
                self.monitor, self.fps
            )
        };
        vec!["-f".into(), "lavfi".into(), "-i".into(), src]
    }

    fn video_encode(&self) -> Vec<String> {
        let q = qp(&self.quality);
        let mut v: Vec<String> = match self.encoder.as_str() {
            // "transcoding" usage + forced IDR: "lowlatency" ignores forced keyframes (breaks segmenting)
            "h264_amf" => vec![
                "-c:v",
                "h264_amf",
                "-usage",
                "transcoding",
                "-quality",
                "speed",
                "-rc",
                "cqp",
                "-qp_i",
                &q.to_string(),
                "-qp_p",
                &(q + 2).to_string(),
                "-forced_idr",
                "1",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            "h264_nvenc" => vec![
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p3",
                "-rc",
                "constqp",
                "-qp",
                &q.to_string(),
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            "h264_qsv" => vec![
                "-c:v",
                "h264_qsv",
                "-preset",
                "veryfast",
                "-global_quality",
                &q.to_string(),
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            _ => vec![
                "-c:v",
                "libx264",
                "-preset",
                "superfast",
                "-crf",
                &q.to_string(),
                "-pix_fmt",
                "yuv420p",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        };
        v.extend([
            "-g".into(),
            (self.fps * self.keyframe_seconds).to_string(),
            "-force_key_frames".into(),
            format!("expr:gte(t,n_forced*{})", self.keyframe_seconds),
        ]);
        v
    }
}

/// Windows kills everything in this job when CLIPCO exits for any reason, so ffmpeg is never
/// left behind recording the screen.
fn kill_with_app(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;
    static JOB: OnceLock<Option<isize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        // SAFETY: `CreateJobObjectW(None, None)` creates an unnamed job object with default
        // security attributes. The handle is intentionally kept open for the process lifetime
        // on success (so Windows terminates child processes on exit), and closed on failure.
        let job = unsafe { CreateJobObjectW(None, None) }.ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `job` is a valid job object handle, `&info` is a valid
        // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, and the byte length matches its size.
        let set_ok = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .is_ok();
        if !set_ok {
            // SAFETY: `job` is an owned valid handle not stored in `JOB`; close once to avoid leaking it.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(job);
            }
            return None;
        }
        Some(job.0 as isize)
    });
    if let Some(j) = job {
        // SAFETY: `*j` is the live process-lifetime job handle and `child.as_raw_handle()` is
        // a valid OS handle for the still-live `Child` borrowed for this call.
        unsafe {
            let _ = AssignProcessToJobObject(HANDLE(*j as _), HANDLE(child.as_raw_handle() as _));
        }
    }
}

struct FFmpeg {
    child: Child,
}

impl FFmpeg {
    fn start(args: &[String], log: &Path) -> std::io::Result<Self> {
        let Some((prog, rest)) = args.split_first() else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "empty ffmpeg command",
            ));
        };
        let log = std::fs::File::create(log)?;
        let child = Command::new(prog)
            .args(rest)
            .creation_flags(NO_WINDOW | BELOW_NORMAL)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()?;
        kill_with_app(&child);
        Ok(FFmpeg { child })
    }
    fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    fn pid(&self) -> u32 {
        self.child.id()
    }
    /// Ask it to finish ("q": it closes its files properly), or kill it after `timeout`.
    fn stop(mut self, timeout: Duration) {
        if self.running() {
            if let Some(stdin) = self.child.stdin.as_mut() {
                let _ = stdin.write_all(b"q");
                let _ = stdin.flush();
            }
            let until = std::time::Instant::now() + timeout;
            while std::time::Instant::now() < until {
                if !self.running() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// -- a recording session ------------------------------------------------------------------------
pub struct CaptureSession {
    pub cfg: CaptureConfig,
    pub work_dir: PathBuf,
    pub ring_seconds: Option<u32>, // None = keep everything (full game)
    pub game_audio: bool,
    pub audio_pid: Option<u32>,
    pub microphone: Option<String>,
    pub game_volume: u32,
    pub audio_scope: Option<&'static str>,
    pub audio_note: Option<String>,
    pub mode: &'static str, // "editor" (full game) or "clips"
    pub started_at: Option<f64>,
    process: Option<FFmpeg>,
    loopback: Option<Loopback>,
}

impl CaptureSession {
    pub fn new(cfg: CaptureConfig, work_dir: PathBuf, ring_seconds: Option<u32>) -> Self {
        CaptureSession {
            cfg,
            work_dir,
            ring_seconds,
            game_audio: true,
            audio_pid: None,
            microphone: None,
            game_volume: 100,
            audio_scope: None,
            audio_note: None,
            mode: "clips",
            started_at: None,
            process: None,
            loopback: None,
        }
    }
    pub fn seg_seconds(&self) -> f64 {
        self.cfg.keyframe_seconds as f64
    }

    pub fn start(&mut self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.work_dir)?;
        for (_, p) in self.segments() {
            let _ = std::fs::remove_file(p);
        }
        let mut inputs = self.cfg.video_input();
        let mut audio_inputs = 0;
        self.audio_note = None;
        self.audio_scope = None;
        if self.game_audio {
            // the game's own sound if possible, else everything you hear
            let tries: Vec<Option<u32>> = match self.audio_pid {
                Some(p) => vec![Some(p), None],
                None => vec![None],
            };
            for pid in tries {
                match Loopback::open(pid) {
                    Ok(lb) => {
                        inputs.extend(lb.ffmpeg_input_args());
                        audio_inputs += 1;
                        self.audio_scope = Some(if pid.is_some() { "game" } else { "system" });
                        self.loopback = Some(lb);
                        break;
                    }
                    Err(e) => {
                        eprintln!("audio (pid={pid:?}): {e}");
                        self.audio_note = Some(e);
                    }
                }
            }
            if self.audio_scope == Some("system") && self.audio_pid.is_some() {
                self.audio_note = Some("Couldn't isolate League audio — recording all sounds".into());
            }
        }
        if let Some(mic) = &self.microphone {
            inputs.extend(
                ["-f", "dshow", "-audio_buffer_size", "50", "-i"]
                    .iter()
                    .map(|s| s.to_string()),
            );
            inputs.push(format!("audio={mic}"));
            audio_inputs += 1;
        }
        // the game's volume (boosted with a limiter, so it never distorts)
        let gain = self.game_volume.clamp(10, 400) as f64 / 100.0;
        let game_chain = format!(
            "volume={gain:.2}{}",
            if gain > 1.0 {
                ",alimiter=limit=0.97:level=false"
            } else {
                ""
            }
        );
        let maps: Vec<String> = if audio_inputs == 1 && self.audio_scope.is_some() && (gain - 1.0).abs() > 1e-9 {
            vec![
                "-filter_complex".into(),
                format!("[1:a]{game_chain}[a]"),
                "-map".into(),
                "0:v".into(),
                "-map".into(),
                "[a]".into(),
            ]
        } else if audio_inputs == 1 {
            vec!["-map".into(), "0:v".into(), "-map".into(), "1:a".into()]
        } else if audio_inputs == 2 {
            vec![
                "-filter_complex".into(),
                format!(
                    "[1:a]{game_chain}[g];[g][2:a]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[a]"
                ),
                "-map".into(),
                "0:v".into(),
                "-map".into(),
                "[a]".into(),
            ]
        } else {
            vec!["-map".into(), "0:v".into()]
        };
        let mut seg: Vec<String> = vec![
            "-f",
            "segment",
            "-segment_time",
            &self.cfg.keyframe_seconds.to_string(),
            "-segment_format",
            "mpegts",
            "-reset_timestamps",
            "1",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        if let Some(ring) = self.ring_seconds {
            seg.extend([
                "-segment_wrap".into(),
                ((ring as f64 / self.seg_seconds()).ceil() as u32 + 2).to_string(),
            ]);
        }
        let mut args: Vec<String> = vec![
            self.cfg.ffmpeg.to_string_lossy().into_owned(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "warning".into(),
            "-y".into(),
        ];
        args.extend(inputs);
        args.extend(maps);
        args.extend(self.cfg.video_encode());
        if audio_inputs > 0 {
            args.extend(["-c:a", "aac", "-b:a", "160k"].iter().map(|s| s.to_string()));
        }
        args.extend(seg);
        args.push(self.work_dir.join("seg%05d.ts").to_string_lossy().into_owned());
        eprintln!("ffmpeg: {}", args.join(" "));
        self.process = Some(FFmpeg::start(&args, &self.work_dir.join("ffmpeg.log"))?);
        self.started_at = Some(now());
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(p) = self.process.take() {
            p.stop(Duration::from_secs(10));
        }
        if let Some(lb) = self.loopback.take() {
            lb.close();
        }
        self.started_at = None;
    }

    pub fn running(&mut self) -> bool {
        self.process.as_mut().is_some_and(|p| p.running())
    }
    pub fn pid(&self) -> Option<u32> {
        self.process.as_ref().map(|p| p.pid())
    }

    pub fn last_error(&self) -> String {
        std::fs::read_to_string(self.work_dir.join("ffmpeg.log"))
            .ok()
            .and_then(|s| s.trim().lines().last().map(String::from))
            .unwrap_or_default()
    }

    pub fn buffered_seconds(&self) -> f64 {
        let Some(t) = self.started_at else { return 0.0 };
        let e = now() - t;
        self.ring_seconds.map_or(e, |r| e.min(r as f64))
    }

    /// (end time, path) of every written segment, oldest first.
    pub fn segments(&self) -> Vec<(f64, PathBuf)> {
        segments_in(&self.work_dir)
    }
}

/// Save the wall-clock range [start, end] from a session's segments (one save at a time); returns the
/// clip's actual, segment-aligned start.
pub fn save_range(ffmpeg: &Path, work_dir: &Path, seg: f64, out: &Path, start: f64, end: f64) -> Option<f64> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.lock();
    let segs: Vec<(f64, PathBuf)> = segments_in(work_dir)
        .into_iter()
        .filter(|(t, _)| *t >= start && t - seg <= end + 0.5)
        .collect();
    if segs.is_empty()
        || !concat(
            ffmpeg,
            &segs.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>(),
            out,
            work_dir,
        )
    {
        return None;
    }
    Some(segs[0].0 - seg)
}

pub fn segments_in(dir: &Path) -> Vec<(f64, PathBuf)> {
    let mut v: Vec<(f64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_string_lossy().into_owned();
            if !(name.starts_with("seg") && name.ends_with(".ts")) {
                return None;
            }
            let m = e.metadata().ok()?;
            if m.len() == 0 {
                return None;
            }
            let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
            Some((t, p))
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

/// Join every segment of a finished full game (and delete them).
pub fn save_full(ffmpeg: &Path, work_dir: &Path, out: &Path) -> bool {
    let segs: Vec<PathBuf> = segments_in(work_dir).into_iter().map(|(_, p)| p).collect();
    let ok = !segs.is_empty() && concat(ffmpeg, &segs, out, work_dir);
    if ok {
        for p in segs {
            let _ = std::fs::remove_file(p);
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("clipco-cap-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn cfg(encoder: &str, window: Option<isize>, cursor: bool) -> CaptureConfig {
        CaptureConfig {
            ffmpeg: PathBuf::from("ffmpeg.exe"),
            encoder: encoder.into(),
            fps: 60,
            quality: "high".into(),
            monitor: 1,
            keyframe_seconds: 2,
            cursor,
            window,
        }
    }

    #[test]
    fn encoder_names_and_qp() {
        assert_eq!(encoder_name("h264_nvenc"), "NVIDIA (NVENC)");
        assert_eq!(encoder_name("h264_amf"), "AMD (AMF)");
        assert_eq!(encoder_name("h264_qsv"), "Intel (Quick Sync)");
        assert_eq!(encoder_name("libx264"), "CPU (x264)");
        assert_eq!(encoder_name("custom_enc"), "custom_enc");
        assert_eq!(qp("low"), 28);
        assert_eq!(qp("standard"), 23);
        assert_eq!(qp("high"), 19);
    }

    #[test]
    fn parse_microphones_extracts_audio_devices() {
        let stderr = r#"[dshow @ 000] "Integrated Webcam" (video)
[dshow @ 000]   Alternative name "@device_pnp_..."
[dshow @ 000] "Microphone (Blue Yeti)" (audio)
[dshow @ 000] "Headset Mic (HyperX)" (audio)
"#;
        assert_eq!(
            parse_microphones(stderr),
            vec!["Microphone (Blue Yeti)", "Headset Mic (HyperX)"]
        );
        assert!(parse_microphones("no devices").is_empty());
    }

    #[test]
    fn parse_duration_extracts_ffmpeg_banner() {
        let stderr = "Input #0, mov,mp4:\n  Duration: 01:02:03.45, start: 0.000000, bitrate: 5000 kb/s\n";
        assert!((parse_duration(stderr) - 3723.45).abs() < 1e-6);
        assert_eq!(parse_duration("no duration here"), 0.0);
    }

    #[test]
    fn capture_config_video_input_and_encode_args() {
        let win = cfg("h264_nvenc", Some(42), true).video_input();
        assert!(win[3].contains("gfxcapture=hwnd=42:max_framerate=60:capture_cursor=1"));

        let amf_nocursor = cfg("h264_amf", None, false).video_input();
        assert!(amf_nocursor[3].contains("vsrc_amf=monitor_index=1:framerate=60"));

        let dda = cfg("libx264", None, true).video_input();
        assert!(dda[3].contains("ddagrab=output_idx=1:framerate=60"));

        let enc_amf = cfg("h264_amf", None, true).video_encode();
        assert!(enc_amf.contains(&"-forced_idr".to_string()));
        assert!(enc_amf.contains(&"19".to_string()));
        assert!(enc_amf.contains(&"120".to_string())); // 60 fps * 2s GOP

        let enc_x264 = cfg("libx264", None, true).video_encode();
        assert!(enc_x264.contains(&"superfast".to_string()));
        assert!(enc_x264.contains(&"yuv420p".to_string()));
    }

    #[test]
    fn capture_session_buffered_seconds_and_last_error() {
        let d = tmp_dir();
        let mut s = CaptureSession::new(cfg("libx264", None, true), d.clone(), Some(180));
        assert_eq!(s.seg_seconds(), 2.0);
        assert_eq!(s.buffered_seconds(), 0.0);
        assert_eq!(s.last_error(), "");

        s.started_at = Some(now() - 500.0);
        assert!((s.buffered_seconds() - 180.0).abs() < 1.0);

        s.ring_seconds = None;
        assert!(s.buffered_seconds() >= 499.0);

        std::fs::write(d.join("ffmpeg.log"), "line 1\n  Error opening input  \n").unwrap();
        assert_eq!(s.last_error(), "  Error opening input");
    }

    #[test]
    fn segments_in_filters_and_sorts_by_mtime() {
        let d = tmp_dir();
        let base = SystemTime::now() - Duration::from_secs(100);
        let write_seg = |name: &str, data: &[u8], age_s: u64| {
            use std::io::Write;
            let mut f = std::fs::File::create(d.join(name)).unwrap();
            f.write_all(data).unwrap();
            f.set_modified(base + Duration::from_secs(age_s)).unwrap();
        };
        write_seg("seg00002.ts", b"ts2", 20);
        write_seg("seg00001.ts", b"ts1", 10);
        write_seg("seg00003.ts", b"", 30); // empty segment ignored
        write_seg("other.mp4", b"mp4", 15); // non-segment ignored

        let segs = segments_in(&d);
        let names: Vec<String> = segs
            .iter()
            .map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["seg00001.ts", "seg00002.ts"]);
    }
}
