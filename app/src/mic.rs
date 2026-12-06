//! How loud your microphone is during a game, for the keep model: a play you yelled about is probably one
//! you liked. Only loudness numbers are kept (one every quarter second, in memory, for this game); no
//! audio is stored or sent anywhere. Runs only while a game is recorded with a microphone selected.

use std::collections::VecDeque;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::capture::now;
use crate::winutil::NO_WINDOW;

const RATE: usize = 8000;
const CHUNK: usize = RATE / 4; // a quarter second
const KEEP: usize = 4 * 60 * 20; // the last 20 minutes

pub struct MicMeter { levels: Arc<Mutex<VecDeque<(f64, f64)>>>, child: Arc<Mutex<Option<Child>>> }

/// dBFS of 16-bit samples (silence is -90).
pub fn level(samples: &[i16]) -> f64 {
    if samples.is_empty() { return -90.0; }
    let ms = samples.iter().map(|&s| (s as f64 / 32768.0).powi(2)).sum::<f64>() / samples.len() as f64;
    (10.0 * ms.max(1e-9).log10()).max(-90.0)
}

/// How much louder you got during `start..end` than you usually are: the loudest second of the play
/// minus your typical level this game, in dB (None until there's a minute to compare with).
pub fn lift(levels: &[(f64, f64)], start: f64, end: f64) -> Option<f64> {
    if levels.len() < 4 * 60 { return None; }
    let mut all: Vec<f64> = levels.iter().map(|l| l.1).collect();
    all.sort_by(f64::total_cmp);
    let typical = all[all.len() / 2];
    let during: Vec<f64> = levels.iter().filter(|(t, _)| *t >= start && *t <= end).map(|l| l.1).collect();
    if during.len() < 4 { return None; }
    // the loudest second (4 chunks averaged), so one click or bump doesn't count
    let peak = during.windows(4.min(during.len())).map(|w| w.iter().sum::<f64>() / w.len() as f64).fold(f64::MIN, f64::max);
    Some(((peak - typical).max(0.0) * 10.0).round() / 10.0)
}

impl MicMeter {
    pub fn start(ffmpeg: &Path, mic: &str) -> Option<MicMeter> {
        let mut c = Command::new(ffmpeg).args(["-hide_banner", "-loglevel", "error", "-f", "dshow", "-audio_buffer_size", "50",
                "-i", &format!("audio={mic}"), "-ac", "1", "-ar", &RATE.to_string(), "-f", "s16le", "-"])
            .creation_flags(NO_WINDOW | 0x4000).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        crate::capture::kill_with_app(&c);
        let mut out = c.stdout.take()?;
        let levels = Arc::new(Mutex::new(VecDeque::new()));
        let child = Arc::new(Mutex::new(Some(c)));
        let lv = levels.clone();
        std::thread::Builder::new().name("mic-meter".into()).spawn(move || {
            let mut buf = vec![0u8; CHUNK * 2];
            while out.read_exact(&mut buf).is_ok() {
                let samples: Vec<i16> = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                let mut l = lv.lock();
                l.push_back((now(), level(&samples)));
                while l.len() > KEEP { l.pop_front(); }
            }
        }).ok()?;
        Some(MicMeter { levels, child })
    }

    pub fn lift(&self, start: f64, end: f64) -> Option<f64> {
        let l: Vec<(f64, f64)> = self.levels.lock().iter().copied().collect();
        lift(&l, start, end)
    }

    pub fn stop(&self) {
        if let Some(mut c) = self.child.lock().take() { let _ = c.kill(); let _ = c.wait(); }
    }
}

impl Drop for MicMeter { fn drop(&mut self) { self.stop(); } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yelling_lifts_a_play() {
        assert_eq!(level(&[0; 100]), -90.0);
        assert!((level(&[16384; 100]) + 6.02).abs() < 0.01); // half scale: -6 dB
        // five minutes of quiet talk at -40 dB, then 2 s of yelling at -15 dB
        let mut l: Vec<(f64, f64)> = (0..1200).map(|i| (i as f64 * 0.25, -40.0)).collect();
        for x in l.iter_mut().skip(600).take(8) { x.1 = -15.0; }
        assert_eq!(lift(&l, 145.0, 160.0), Some(25.0));
        assert_eq!(lift(&l, 10.0, 20.0), Some(0.0));
        assert_eq!(lift(&l[..100], 10.0, 20.0), None); // not enough to compare with yet
    }
}
