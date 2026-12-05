//! Making videos, ported from the Python app: highlight videos (title card, music with ducking,
//! loudness levelling, vertical 9:16), trims, Discord-sized copies and vertical copies.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::capture::run_quiet;

pub const DISCORD_LIMIT_MB: f64 = 10.0;
pub const CARD_SECONDS: f64 = 3.0;
const MIN_DISCORD_VIDEO_KBPS: f64 = 100.0;
const DUCK_THRESHOLD: f64 = 0.16;
const DUCK_RATIO: f64 = 10.0;

/// How exports are encoded: x264 out of game (smaller files at the same quality), the GPU in game.
#[derive(Clone)]
pub struct EditCfg {
    pub ffmpeg: PathBuf,
    pub encoder: String,
    pub fps: u32,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub w: u32,
    pub h: u32,
    pub audio: bool,
    pub duration: f64,
}

/// Size, sound and length from ffmpeg's banner.
pub fn probe(ffmpeg: &Path, src: &Path) -> Info {
    let (_, err) = run_quiet(ffmpeg, &["-hide_banner", "-i", &src.to_string_lossy()], false);
    static V: OnceLock<Regex> = OnceLock::new();
    static D: OnceLock<Regex> = OnceLock::new();
    let mut i = Info {
        w: 1920,
        h: 1080,
        audio: err.contains("Audio:"),
        duration: 0.0,
    };
    if let Some(c) = V
        // infallible: valid constant regex literal
        .get_or_init(|| Regex::new(r"Video:.*?, (\d{3,5})x(\d{3,5})").unwrap())
        .captures(&err)
    {
        i.w = c[1].parse().unwrap_or(1920);
        i.h = c[2].parse().unwrap_or(1080);
    }
    if let Some(c) = D
        // infallible: valid constant regex literal
        .get_or_init(|| Regex::new(r"Duration: (\d+):(\d+):(\d+(?:\.\d+)?)").unwrap())
        .captures(&err)
    {
        i.duration = c[1].parse::<f64>().unwrap_or(0.0) * 3600.0
            + c[2].parse::<f64>().unwrap_or(0.0) * 60.0
            + c[3].parse::<f64>().unwrap_or(0.0);
    }
    i
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn bitrate_args(encoder: &str, kbps: u32) -> Vec<String> {
    let (b, buf) = (format!("{kbps}k"), format!("{}k", kbps * 2));
    match encoder {
        "h264_amf" => s(&[
            "-c:v",
            "h264_amf",
            "-usage",
            "transcoding",
            "-quality",
            "quality",
            "-rc",
            "vbr_peak",
            "-b:v",
            &b,
            "-maxrate",
            &b,
            "-bufsize",
            &buf,
        ]),
        "h264_nvenc" => s(&[
            "-c:v",
            "h264_nvenc",
            "-preset",
            "p5",
            "-rc",
            "vbr",
            "-b:v",
            &b,
            "-maxrate",
            &b,
            "-bufsize",
            &buf,
        ]),
        "h264_qsv" => s(&["-c:v", "h264_qsv", "-b:v", &b, "-maxrate", &b, "-bufsize", &buf]),
        _ => s(&[
            "-c:v", "libx264", "-preset", "medium", "-b:v", &b, "-maxrate", &b, "-bufsize", &buf, "-pix_fmt", "yuv420p",
        ]),
    }
}

/// GPU exports: about 0.15 bits per pixel per frame (about 19 Mb/s for 1080p60).
pub fn export_kbps(w: u32, h: u32, fps: u32) -> u32 {
    (w as f64 * h as f64 * fps.max(24) as f64 * 0.15 / 1000.0).clamp(2500.0, 40000.0) as u32
}

fn export_args(cfg: &EditCfg, w: u32, h: u32) -> Vec<String> {
    let g = (cfg.fps.max(24) * 2).to_string();
    if cfg.encoder == "libx264" {
        return s(&[
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-threads",
            "4",
            "-x264-params",
            "rc-lookahead=20",
            "-g",
            &g,
        ]);
    }
    let k = export_kbps(w, h, cfg.fps);
    let (b, peak, buf) = (format!("{k}k"), format!("{}k", k * 3 / 2), format!("{}k", k * 2));
    let mut v = match cfg.encoder.as_str() {
        "h264_amf" => s(&[
            "-c:v",
            "h264_amf",
            "-usage",
            "transcoding",
            "-quality",
            "quality",
            "-rc",
            "vbr_peak",
            "-b:v",
            &b,
            "-maxrate",
            &peak,
            "-bufsize",
            &buf,
        ]),
        "h264_nvenc" => s(&[
            "-c:v",
            "h264_nvenc",
            "-preset",
            "p5",
            "-rc",
            "vbr",
            "-cq",
            "21",
            "-b:v",
            &b,
            "-maxrate",
            &peak,
            "-bufsize",
            &buf,
        ]),
        "h264_qsv" => s(&[
            "-c:v", "h264_qsv", "-preset", "medium", "-b:v", &b, "-maxrate", &peak, "-bufsize", &buf,
        ]),
        e => s(&["-c:v", e, "-b:v", &b, "-maxrate", &peak, "-bufsize", &buf]),
    };
    v.extend(s(&["-g", &g]));
    v
}

/// Run ffmpeg into `<out>.part.mp4` at low priority (the PC stays responsive), then move it in place.
fn run(ffmpeg: &Path, args: &[String], out: &Path) -> bool {
    let tmp = out.with_extension("part.mp4");
    let mut a: Vec<&str> = args.iter().map(String::as_str).collect();
    let t = tmp.to_string_lossy().into_owned();
    a.push(&t);
    let (ok, err) = run_quiet(ffmpeg, &a, true);
    if !ok || !tmp.exists() {
        eprintln!(
            "ffmpeg failed: {}",
            err.chars()
                .rev()
                .take(500)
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

fn base() -> Vec<String> {
    s(&["-hide_banner", "-loglevel", "error", "-y"])
}

/// Frame-accurate cut (re-encoded, so it takes a moment).
pub fn trim(cfg: &EditCfg, src: &Path, out: &Path, start: f64, end: f64) -> bool {
    let i = probe(&cfg.ffmpeg, src);
    let mut a = base();
    a.extend(s(&[
        "-ss",
        &format!("{start:.3}"),
        "-i",
        &src.to_string_lossy(),
        "-t",
        &format!("{:.3}", (end - start).max(0.1)),
    ]));
    a.extend(export_args(cfg, i.w, i.h));
    a.extend(s(&["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"]));
    run(&cfg.ffmpeg, &a, out)
}

pub fn discord_max_seconds(limit_mb: f64) -> f64 {
    limit_mb * 8000.0 * 0.92 / (MIN_DISCORD_VIDEO_KBPS + 48.0)
}

/// Re-encode to fit under Discord's upload limit; every retry aims by the last try's real size.
/// Err(max seconds) when even a small, low-bitrate copy wouldn't fit.
pub fn export_discord(cfg: &EditCfg, src: &Path, out: &Path, duration: f64) -> Result<bool, f64> {
    let limit = DISCORD_LIMIT_MB * 1e6;
    let duration = duration.max(1.0);
    let total = limit * 8.0 / 1000.0 * 0.92 / duration;
    let audio = if total >= 600.0 {
        96.0
    } else if total >= 250.0 {
        64.0
    } else {
        48.0
    };
    let mut video = total - audio;
    if video < MIN_DISCORD_VIDEO_KBPS {
        return Err(discord_max_seconds(DISCORD_LIMIT_MB));
    }
    for _ in 0..4 {
        let roomy = video >= 2500.0;
        let height = if video >= 3500.0 {
            1080
        } else if video >= 1500.0 {
            720
        } else if video >= 500.0 {
            480
        } else {
            360
        };
        let vf = format!("scale=-2:'min({height},ih)'{}", if roomy { "" } else { ",fps=30" });
        let mut a = base();
        a.extend(s(&["-i", &src.to_string_lossy(), "-vf", &vf]));
        a.extend(bitrate_args(if roomy { &cfg.encoder } else { "libx264" }, video as u32));
        a.extend(s(&[
            "-c:a",
            "aac",
            "-b:a",
            &format!("{}k", audio as u32),
            "-movflags",
            "+faststart",
        ]));
        if !run(&cfg.ffmpeg, &a, out) {
            return Ok(false);
        }
        let size = out.metadata().map(|m| m.len() as f64).unwrap_or(0.0);
        if size <= limit {
            return Ok(true);
        }
        let audio_bytes = audio * 1000.0 / 8.0 * duration;
        video *= ((limit * 0.94 - audio_bytes) / (size - audio_bytes).max(1.0)).max(0.1);
        if video < MIN_DISCORD_VIDEO_KBPS {
            break;
        }
    }
    let _ = std::fs::remove_file(out); // never leave an oversized "Discord" copy behind
    Err(discord_max_seconds(DISCORD_LIMIT_MB))
}

fn vertical_crop(focus: f64) -> String {
    let cw = "min(iw\\,ih*9/16)";
    format!(
        "crop={cw}:ih:max(0\\,min(iw-{cw}\\,iw*{:.4}-{cw}/2)):0",
        focus.clamp(0.0, 1.0)
    )
}

/// 9:16 (1080x1920) for TikTok, Shorts and Reels, cropped around `focus` (0..1 across).
pub fn export_vertical(cfg: &EditCfg, src: &Path, out: &Path, focus: f64) -> bool {
    let mut a = base();
    a.extend(s(&[
        "-i",
        &src.to_string_lossy(),
        "-vf",
        &format!("{},scale=1080:1920", vertical_crop(focus)),
    ]));
    a.extend(bitrate_args(&cfg.encoder, 8000));
    a.extend(s(&["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"]));
    run(&cfg.ffmpeg, &a, out)
}

fn filter_path(p: &Path) -> String {
    p.to_string_lossy()
        .replace('\\', "/")
        .replace(':', "\\:")
        .replace('\'', "\\'")
}

/// What the title card says and shows.
#[derive(Clone, Default)]
pub struct Card {
    pub name: String,
    pub result: String,
    pub sub: String,
    pub mode: String,
    pub rank: String,
    pub tier: String,
    pub art: Option<PathBuf>,
}

fn tier_color(t: &str) -> &'static str {
    match t.to_uppercase().as_str() {
        "IRON" => "0xA19D94",
        "BRONZE" => "0xCD8B5A",
        "SILVER" => "0xC3CCD6",
        "GOLD" => "0xF0C04A",
        "PLATINUM" => "0x4FD1C5",
        "EMERALD" => "0x3DDC84",
        "DIAMOND" => "0x7CB2FF",
        "MASTER" => "0xC77DFF",
        "GRANDMASTER" => "0xFF6B6B",
        "CHALLENGER" => "0xFFE07A",
        _ => "0xE5E5EA",
    }
}

/// The intro: the champion's splash art with a slow push-in, darkened toward the bottom-left, the result,
/// the champion in large type, an accent bar and the KDA / date line (and the mode and rank).
fn title_card(c: &Card, w: u32, h: u32, fps: u32, work: &Path) -> (Vec<String>, String) {
    let d = CARD_SECONDS;
    let texts = [
        ("result", c.result.to_uppercase()),
        ("name", c.name.clone()),
        ("sub", c.sub.clone()),
        ("mode", c.mode.to_uppercase()),
        ("rank", c.rank.clone()),
    ];
    for (k, v) in &texts {
        let _ = std::fs::write(work.join(format!("card_{k}.txt")), v);
    }
    let tf = |k: &str| filter_path(&work.join(format!("card_{k}.txt")));
    let (bold, font) = (
        filter_path(Path::new(r"C:\Windows\Fonts\segoeuib.ttf")),
        filter_path(Path::new(r"C:\Windows\Fonts\segoeui.ttf")),
    );
    let (inputs, bg) = match c.art.as_ref().filter(|a| a.exists()) {
        Some(art) => {
            let frames = (d * fps as f64) as u32;
            (s(&["-loop", "1", "-framerate", &fps.to_string(), "-t", &format!("{d}"), "-i", &art.to_string_lossy()]),
             format!("[0:v]scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},zoompan=z='1+0.07*on/{frames}':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=1:s={w}x{h}:fps={fps},\
eq=brightness=-0.06:saturation=1.12,vignette=angle=PI/3.6,format=rgba[bg];gradients=s={w}x{h}:r={fps}:d={d}:c0=0x00000000:c1=0x000000E6:nb_colors=2\
:x0=0:y0={}:x1=0:y1={h},format=rgba[shade];[bg][shade]overlay=format=auto", w * 2, h * 2, w * 2, h * 2, (h as f64 * 0.30) as u32))
        }
        None => (
            s(&[
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=0x0C0A15:s={w}x{h}:r={fps}:d={d}"),
            ]),
            "[0:v]null".to_string(),
        ),
    };
    let result = c.result.to_uppercase();
    let color = match result.as_str() {
        "VICTORY" => "0x5BD67A",
        "DEFEAT" => "0xFF6B6B",
        _ => "0xC7C7CC",
    };
    let x = w / 14;
    let (name_size, small) = ((h / 7).min(w / 8), (h / 28).min(w / 24));
    let name_y = h - h / 4 - name_size;
    let bar_y = name_y + (name_size as f64 * 1.12) as u32;
    let sub_y = bar_y + h / 30;
    let result_y = name_y - small - h / 40;
    let mut extra = String::new();
    if !c.mode.is_empty() {
        extra += &format!("drawtext=fontfile='{bold}':textfile='{}':fontcolor=0xFFFFFF@0.72:fontsize={small}:x={x}:y={}:alpha='min(1,max(0,(t-0.1)/0.4))',",
                          tf("mode"), result_y as i64 - (small as f64 * 1.45) as i64);
    }
    if !c.rank.is_empty() {
        extra += &format!("drawtext=fontfile='{bold}':textfile='{}':fontcolor={}:fontsize={}:x={x}:y={}:alpha='min(1,max(0,(t-0.65)/0.4))':shadowcolor=black@0.5:shadowx=0:shadowy=2,",
                          tf("rank"), tier_color(&c.tier), (small as f64 * 1.2) as u32, sub_y + (small as f64 * 1.7) as u32);
    }
    let chain = format!("{bg},drawtext=fontfile='{bold}':textfile='{}':fontcolor={color}:fontsize={small}:x={x}:y={result_y}:alpha='min(1,max(0,(t-0.15)/0.4))',\
{extra}drawtext=fontfile='{bold}':textfile='{}':fontcolor=white:fontsize={name_size}:x='{x}-(1-min(1,t/0.6))*{}':y={name_y}:alpha='min(1,t/0.5)':shadowcolor=black@0.5:shadowx=0:shadowy={},\
drawbox=x={x}:y={bar_y}:w='{}*min(1,max(0,(t-0.3)/0.5))':h={}:color=0xEC4899:t=fill,\
drawtext=fontfile='{font}':textfile='{}':fontcolor=0xE5E5EA:fontsize={small}:x={x}:y={sub_y}:alpha='min(1,max(0,(t-0.5)/0.4))',\
fade=t=in:st=0:d=0.35,fade=t=out:st={}:d=0.5,format=yuv420p,setsar=1",
        tf("result"), tf("name"), w / 40, (h / 300).max(2), w / 6, (h / 150).max(4), tf("sub"), d - 0.5);
    (inputs, chain)
}

/// A piece of a video: `length` seconds from `start` (None = the whole file).
#[derive(Clone, Debug)]
pub struct Clip {
    pub path: PathBuf,
    pub start: Option<f64>,
    pub length: Option<f64>,
}
impl Clip {
    pub fn whole(p: PathBuf) -> Self {
        Clip {
            path: p,
            start: None,
            length: None,
        }
    }
}

/// Average loudness (dBFS) of the game sound in these pieces.
pub fn game_loudness(ffmpeg: &Path, clips: &[Clip]) -> Option<f64> {
    static R: OnceLock<Regex> = OnceLock::new();
    let (mut power, mut seconds) = (0.0, 0.0);
    for c in clips {
        let mut a = s(&["-hide_banner", "-nostats"]);
        if let (Some(st), Some(l)) = (c.start, c.length) {
            a.extend(s(&["-ss", &format!("{st:.3}"), "-t", &format!("{l:.3}")]));
        }
        a.extend(s(&[
            "-i",
            &c.path.to_string_lossy(),
            "-vn",
            "-af",
            "volumedetect",
            "-f",
            "null",
            "-",
        ]));
        let (_, err) = run_quiet(ffmpeg, &a.iter().map(String::as_str).collect::<Vec<_>>(), false);
        let len = c.length.unwrap_or(0.0);
        if let Some(m) = R
            // infallible: valid constant regex literal
            .get_or_init(|| Regex::new(r"mean_volume: (-?[\d.]+) dB").unwrap())
            .captures(&err)
        {
            if len > 0.0 {
                power += 10f64.powf(m[1].parse::<f64>().unwrap_or(-90.0) / 10.0) * len;
                seconds += len;
            }
        }
    }
    (seconds > 0.0 && power > 0.0).then(|| 10.0 * (power / seconds).log10())
}

/// Music under a highlight video.
#[derive(Clone)]
pub struct Music {
    pub path: PathBuf,
    pub volume: f64,
    pub game: f64,
    pub start: f64,
    pub at: f64,
    pub duck: bool,
}

/// Cut each piece into a near-lossless temporary part of the same size, frame rate and sound, then join
/// them without re-encoding (ffmpeg's memory then doesn't grow with the number of plays).
fn prejoin(cfg: &EditCfg, clips: &[Clip], work: &Path, info: &mut dyn FnMut(&Path) -> Info) -> Option<PathBuf> {
    let first = info(&clips.first()?.path);
    let (w, h) = (first.w - first.w % 2, first.h - first.h % 2);
    let fit = format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1");
    let mut parts = vec![];
    for (i, c) in clips.iter().enumerate() {
        let inf = info(&c.path);
        let dur = c.length.unwrap_or(inf.duration);
        let part = work.join(format!("part-{i:03}.mp4"));
        let mut a = base();
        a.extend(s(&["-threads", "2"]));
        if let Some(st) = c.start {
            a.extend(s(&["-ss", &format!("{st:.3}")]));
        }
        a.extend(s(&["-t", &format!("{dur:.3}"), "-i", &c.path.to_string_lossy()]));
        if !inf.audio {
            a.extend(s(&[
                "-f",
                "lavfi",
                "-t",
                &format!("{dur:.3}"),
                "-i",
                "anullsrc=r=48000:cl=stereo",
            ]));
        }
        a.extend(s(&[
            "-map",
            "0:v:0",
            "-map",
            if inf.audio { "0:a:0" } else { "1:a:0" },
            "-vf",
            &format!("{fit},fps={},format=yuv420p", cfg.fps),
            "-af",
            "aresample=48000,aformat=channel_layouts=stereo",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "12",
            "-threads",
            "4",
            "-c:a",
            "aac",
            "-b:a",
            "256k",
            "-shortest",
            &part.to_string_lossy(),
        ]));
        if !run_quiet(&cfg.ffmpeg, &a.iter().map(String::as_str).collect::<Vec<_>>(), true).0 || !part.exists() {
            return None;
        }
        parts.push(part);
    }
    let joined = work.join("joined.mp4");
    let list = work.join("parts.txt");
    let body: String = parts
        .iter()
        .map(|p| format!("file '{}'\n", p.to_string_lossy().replace('\\', "/")))
        .collect();
    std::fs::write(&list, body).ok()?;
    let ok = run_quiet(
        &cfg.ffmpeg,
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
            &joined.to_string_lossy(),
        ],
        true,
    )
    .0;
    let _ = std::fs::remove_file(&list);
    (ok && joined.exists()).then_some(joined)
}

/// Join pieces (in order) into one highlight video, optionally with the title card, music and a
/// vertical 9:16 crop around `vertical` (0..1 across). Loudness is levelled for streaming.
pub fn build_reel(
    cfg: &EditCfg,
    clips: &[Clip],
    out: &Path,
    work: &Path,
    card: Option<&Card>,
    music: Option<&Music>,
    vertical: Option<f64>,
) -> bool {
    if clips.is_empty() {
        return false;
    }
    let _ = std::fs::create_dir_all(work);
    let mut probes: std::collections::HashMap<PathBuf, Info> = Default::default();
    let ffmpeg = cfg.ffmpeg.clone();
    let mut info = |p: &Path| {
        probes
            .entry(p.to_path_buf())
            .or_insert_with(|| probe(&ffmpeg, p))
            .clone()
    };
    if clips.len() > 2 {
        let Some(joined) = prejoin(cfg, clips, work, &mut info) else {
            return false;
        };
        let ok = build_reel(cfg, &[Clip::whole(joined.clone())], out, work, card, music, vertical);
        if let Ok(rd) = std::fs::read_dir(work) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("part-") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let _ = std::fs::remove_file(joined);
        return ok;
    }
    let first = info(&clips[0].path);
    let (mut w, mut h) = (first.w - first.w % 2, first.h - first.h % 2);
    let fit = match vertical {
        Some(f) => {
            w = 1080;
            h = 1920;
            format!("{},scale={w}:{h}", vertical_crop(f))
        }
        None => format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"),
    };
    let fps = cfg.fps;
    let mut args = base();
    let (mut chains, mut labels, mut n) = (vec![], String::new(), 0);
    if let Some(c) = card {
        let (inputs, chain) = title_card(c, w, h, fps, work);
        args.extend(inputs);
        args.extend(s(&[
            "-f",
            "lavfi",
            "-t",
            &format!("{CARD_SECONDS}"),
            "-i",
            "anullsrc=r=48000:cl=stereo",
        ]));
        chains.push(format!("{chain}[v{n}]"));
        chains.push(format!("[1:a]anull[a{n}]"));
        labels += &format!("[v{n}][a{n}]");
        n += 1;
    }
    let base_idx = if card.is_some() { 2 } else { 0 };
    let mut total = if card.is_some() { CARD_SECONDS } else { 0.0 };
    for (i, c) in clips.iter().enumerate() {
        let inf = info(&c.path);
        let idx = base_idx + i;
        if let (Some(st), Some(l)) = (c.start, c.length) {
            args.extend(s(&["-ss", &format!("{st:.3}"), "-t", &format!("{l:.3}")]));
        }
        // one decoder thread per play, or ten plays of a 1080p game hold ~1 GB of frames between them
        args.extend(s(&["-threads", "1", "-i", &c.path.to_string_lossy()]));
        chains.push(format!("[{idx}:v]{fit},setsar=1,fps={fps},format=yuv420p[v{n}]"));
        let len = c.length.unwrap_or(inf.duration);
        if inf.audio {
            chains.push(format!("[{idx}:a]aresample=48000,aformat=channel_layouts=stereo[a{n}]"));
        } else {
            chains.push(format!("anullsrc=r=48000:cl=stereo,atrim=0:{len:.3}[a{n}]"));
        }
        labels += &format!("[v{n}][a{n}]");
        n += 1;
        total += len;
    }
    let mut graph = format!("{};{labels}concat=n={n}:v=1:a=1[v][mix]", chains.join(";"));
    let last = match music.filter(|m| m.path.exists()) {
        Some(m) => {
            // the song loops under the video, fades in and out, with the game sound under it
            let m_idx = args.iter().filter(|a| *a == "-i").count();
            args.extend(s(&["-stream_loop", "-1", "-i", &m.path.to_string_lossy()]));
            let (mv, gv, skip) = (m.volume.clamp(0.0, 1.5), m.game.clamp(0.0, 1.5), m.start.max(0.0));
            let at = m.at.clamp(0.0, (total - 0.5).max(0.0));
            let delay = if at > 0.0 {
                format!("adelay=delays={}:all=1,", (at * 1000.0) as u64)
            } else {
                String::new()
            };
            graph += &format!(";[{m_idx}:a]aresample=48000,aformat=channel_layouts=stereo,atrim=start={skip:.3}:duration={:.3},asetpts=N/SR/TB,afade=t=in:d={},{delay}afade=t=out:st={:.3}:d=2.5,volume={mv:.2}[mus];",
                              total - at, if skip > 0.0 { 0.3 } else { 1.0 }, (total - 2.5).max(0.0));
            match if m.duck {
                game_loudness(&cfg.ffmpeg, clips)
            } else {
                None
            }
            .filter(|l| *l > -80.0)
            {
                Some(loud) => {
                    let key = 10f64.powf((-18.0 - loud) / 20.0);
                    graph += &format!("[mix]asplit=2[g0][gk];[g0]volume={gv:.2}[game];[gk]volume={key:.3}[key];[mus][key]sidechaincompress=threshold={DUCK_THRESHOLD}:ratio={DUCK_RATIO}:attack=15:release=450:detection=rms[musd];[game][musd]amix=inputs=2:duration=first:normalize=0[mixed]");
                }
                None => {
                    graph +=
                        &format!("[mix]volume={gv:.2}[game];[game][mus]amix=inputs=2:duration=first:normalize=0[mixed]")
                }
            }
            "mixed"
        }
        None => "mix",
    };
    graph += &format!(";[{last}]loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000[a]");
    let gfile = work.join("reel_graph.txt");
    if std::fs::write(&gfile, &graph).is_err() {
        return false;
    }
    args.extend(s(&[
        "-filter_complex_threads",
        "2",
        "-/filter_complex",
        &gfile.to_string_lossy(),
        "-map",
        "[v]",
        "-map",
        "[a]",
    ]));
    args.extend(export_args(cfg, w, h));
    args.extend(s(&["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]));
    run(&cfg.ffmpeg, &args, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);
    fn tmp_dir() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "clipco_edit_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn discord_too_long_returns_max_seconds_without_calling_ffmpeg() {
        let dir = tmp_dir();
        let cfg = EditCfg {
            ffmpeg: dir.join("missing_ffmpeg.exe"),
            encoder: "libx264".into(),
            fps: 60,
        };
        let src = dir.join("in.mp4");
        let out = dir.join("out_discord.mp4");
        std::fs::write(&src, b"placeholder").unwrap();

        let err = export_discord(&cfg, &src, &out, 600.0).unwrap_err();
        let expected = discord_max_seconds(DISCORD_LIMIT_MB);
        assert!((err - expected).abs() < 0.01);
        assert!(err > 400.0 && err < 600.0);
        assert!(!out.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_kbps_and_args_respect_encoder_and_bounds() {
        assert_eq!(export_kbps(1920, 1080, 60), 18662);
        assert_eq!(export_kbps(640, 360, 10), 2500);
        assert_eq!(export_kbps(7680, 4320, 120), 40000);

        let x264 = export_args(
            &EditCfg {
                ffmpeg: PathBuf::new(),
                encoder: "libx264".into(),
                fps: 10,
            },
            1920,
            1080,
        );
        assert!(x264.windows(2).any(|w| w == ["-crf", "20"]));
        assert!(x264.windows(2).any(|w| w == ["-g", "48"])); // fps.max(24) * 2

        let nvenc = export_args(
            &EditCfg {
                ffmpeg: PathBuf::new(),
                encoder: "h264_nvenc".into(),
                fps: 60,
            },
            1920,
            1080,
        );
        assert!(nvenc.windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        assert!(nvenc.windows(2).any(|w| w == ["-b:v", "18662k"]));
        assert!(nvenc.windows(2).any(|w| w == ["-g", "120"]));

        assert!(bitrate_args("h264_amf", 4000).contains(&"vbr_peak".to_string()));
        assert!(bitrate_args("h264_qsv", 4000).contains(&"4000k".to_string()));
        assert!(bitrate_args("other", 4000).contains(&"libx264".to_string()));
    }

    #[test]
    fn vertical_crop_filter_path_and_tier_color() {
        let c0 = vertical_crop(-0.5);
        let c1 = vertical_crop(1.5);
        assert!(c0.contains("iw*0.0000"));
        assert!(c1.contains("iw*1.0000"));
        assert_eq!(filter_path(Path::new(r"C:\a'b\c.txt")), r"C\:/a\'b/c.txt");
        assert_eq!(tier_color("gold"), "0xF0C04A");
        assert_eq!(tier_color("CHALLENGER"), "0xFFE07A");
        assert_eq!(tier_color("unranked"), "0xE5E5EA");
    }

    #[test]
    fn title_card_writes_text_files_and_builds_filter_chain() {
        let dir = tmp_dir();
        let art = dir.join("splash.jpg");
        std::fs::write(&art, b"jpg").unwrap();

        let card_with_art = Card {
            name: "Ahri".into(),
            result: "win".into(),
            sub: "10 / 2 / 8".into(),
            mode: "Ranked Solo".into(),
            rank: "Gold II".into(),
            tier: "GOLD".into(),
            art: Some(art.clone()),
        };
        let (inputs, chain) = title_card(&card_with_art, 1920, 1080, 60, &dir);
        assert!(inputs.contains(&art.to_string_lossy().into_owned()));
        assert!(chain.contains("zoompan="));
        assert!(chain.contains("fontcolor=0xF0C04A"));
        assert_eq!(std::fs::read_to_string(dir.join("card_result.txt")).unwrap(), "WIN");
        assert_eq!(std::fs::read_to_string(dir.join("card_name.txt")).unwrap(), "Ahri");
        assert_eq!(
            std::fs::read_to_string(dir.join("card_mode.txt")).unwrap(),
            "RANKED SOLO"
        );

        let card_plain = Card {
            name: "Lux".into(),
            result: "Victory".into(),
            sub: "CLIPCO".into(),
            ..Default::default()
        };
        let (inputs2, chain2) = title_card(&card_plain, 1280, 720, 30, &dir);
        assert!(inputs2.iter().any(|s| s.contains("color=c=0x0C0A15:s=1280x720")));
        assert!(chain2.starts_with("[0:v]null,"));
        assert!(chain2.contains("fontcolor=0x5BD67A"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
