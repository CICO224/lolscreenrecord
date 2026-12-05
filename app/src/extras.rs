//! Voice clipping, the vision model and automatic updates, hooked into the app.

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

use crate::capture::now;
use crate::core::App;
use crate::settings::data_dir;
use crate::smart::Part;
use crate::{updater, vision, voice};

impl App {
    fn arc(&self) -> Arc<App> {
        // infallible: App::this is set in App::new before returning Arc<App>, and &self keeps the Arc alive
        self.this.get().and_then(|w| w.upgrade()).expect("app")
    }

    // -- voice clipping ---------------------------------------------------------------------------
    /// The microphone voice clipping listens to: its own choice, the recording mic, or the first one.
    pub fn voice_mic(&self) -> Option<String> {
        let mics = self.microphones.read();
        let want = Some(self.settings.str("voice_mic"))
            .filter(|m| !m.is_empty())
            .or_else(|| Some(self.settings.str("microphone")).filter(|m| !m.is_empty()));
        want.filter(|m| mics.contains(m)).or_else(|| mics.first().cloned())
    }

    /// Listen while you're in a game, if voice clipping is on and set up.
    pub fn voice_start(&self) {
        if self.voice.lock().is_some() || !self.settings.bool("voice_clip") || !voice::ready() {
            return;
        }
        let (Some(ffmpeg), true) = (self.ffmpeg.clone(), self.rec.lock().session.is_some()) else {
            return;
        };
        let Some(mic) = self.voice_mic() else {
            self.feed("Voice clipping: no microphone found", "info", None);
            return;
        };
        let app = self.arc();
        *self.voice.lock() = Some(voice::Listener::start(
            ffmpeg,
            mic,
            Arc::new(move || {
                if app.rec.lock().session.is_some() {
                    app.feed("You said “clip that”", "manual", None);
                    app.save_manual();
                }
            }),
        ));
    }

    pub fn voice_stop(&self) {
        let v = self.voice.lock().take();
        if let Some(v) = v {
            v.stop();
        }
    }

    pub fn voice_info(&self) -> Value {
        let mut v = self.voice_setup.info();
        let l = self.voice.lock();
        v["listening"] = json!(l.as_ref().is_some_and(|l| l.error.lock().is_empty()));
        let err = l
            .as_ref()
            .map(|l| l.error.lock().clone())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| v["error"].as_str().unwrap_or("").to_string());
        v["error"] = json!(err);
        v["mic"] = json!(self.voice_mic());
        v
    }

    /// Turned on (or the mic changed): download it the first time, then listen if a game is on.
    pub fn voice_changed(&self) {
        self.voice_stop();
        if self.settings.bool("voice_clip") {
            let app = self.arc();
            self.voice_setup
                .start(voice::install, Some(Box::new(move || app.voice_start())));
        }
    }

    // -- the vision model ---------------------------------------------------------------------------
    pub fn vision_changed(&self) {
        if self.settings.bool("vision") {
            self.vision_setup.start(vision::install, None);
        }
    }

    /// Frames of each play, then each score is set again with what they show: with a trained keep model it
    /// decides; otherwise more action on screen means a little higher.
    pub fn look(&self, parts: &mut [Part]) {
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        if !self.settings.bool("vision") || !vision::ready() || parts.is_empty() {
            return;
        }
        let items: Vec<_> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| (i.to_string(), p.path.clone(), p.start, p.key))
            .collect();
        let res = {
            let _g = self.vision_lock.lock();
            vision::analyze(&ffmpeg, &items)
        };
        for (i, p) in parts.iter_mut().enumerate() {
            let Some(vis) = res.get(&i.to_string()) else { continue };
            if p.manual {
                continue;
            }
            p.info.insert("vis".into(), vis.clone());
            let raw = p.info.get("score").and_then(Value::as_f64).unwrap_or(0.0);
            let chance = if self.settings.bool("learn") {
                self.taste.keep_chance(&Value::Object(p.info.clone()))
            } else {
                None
            };
            p.score = match chance {
                Some(c) => raw * (0.5 + c),
                None => {
                    let action =
                        (vis["motion"].as_f64().unwrap_or(0.0) * 1.5 + vis["flash"].as_f64().unwrap_or(0.0)).min(1.0);
                    p.score * (0.85 + 0.3 * action)
                }
            };
        }
    }

    /// What the plays you just rated look like, for the keep model (in the background).
    pub fn see_later(&self, items: Vec<(String, std::path::PathBuf, f64, f64)>) {
        if !self.settings.bool("vision") || !self.settings.bool("learn") || !vision::ready() || items.is_empty() {
            return;
        }
        let Some(ffmpeg) = self.ffmpeg.clone() else { return };
        let app = self.arc();
        std::thread::spawn(move || {
            let res = {
                let _g = app.vision_lock.lock();
                vision::analyze(&ffmpeg, &items)
            };
            for (k, vis) in res {
                app.taste.add_visual(&k, vis);
            }
        });
    }

    // -- updates ------------------------------------------------------------------------------------
    pub fn check_update(&self) -> Option<Value> {
        match updater::check(&self.settings.str("update_channel")) {
            Ok(u) => {
                *self.update.lock() = u.clone();
                u
            }
            Err(e) => {
                eprintln!("update check failed: {e}");
                self.update.lock().clone()
            }
        }
    }

    /// Is CLIPCO's window open (any process)?
    fn window_open(&self) -> bool {
        self.window_open_hook.get().is_some_and(|f| f())
    }

    /// Check every 6 hours; with automatic updates on, install one as soon as CLIPCO is idle (no game,
    /// nothing saving, window closed).
    pub fn update_loop(&self) {
        let mut last = 0.0;
        loop {
            if now() - last > 6.0 * 3600.0 {
                last = now();
                let was = self.update.lock().is_some();
                if let Some(u) = self.check_update() {
                    if !was && !self.settings.bool("auto_update") {
                        self.tell(
                            &format!(
                                "CLIPCO {} is available — open CLIPCO to update",
                                u["version"].as_str().unwrap_or("")
                            ),
                            false,
                            true,
                        );
                    }
                }
            }
            let idle = !self.rec.lock().in_game && self.tasks.lock().is_empty() && !self.window_open();
            // (read first: a lock taken inside `if let` stays held for the whole block, and installing locks it again)
            let pending = self.update.lock().clone();
            if let Some(u) = pending {
                if self.settings.bool("auto_update") && idle {
                    self.tell(
                        &format!("Updating CLIPCO to {}…", u["version"].as_str().unwrap_or("")),
                        false,
                        true,
                    );
                    self.install_update();
                    return;
                }
            }
            std::thread::sleep(Duration::from_secs(600));
        }
    }

    pub fn install_update(&self) -> bool {
        let Some(info) = self.update.lock().clone() else {
            return false;
        };
        if self.rec.lock().in_game {
            return false;
        }
        if self.update_progress.lock().is_some() {
            return true;
        } // already downloading
        let label = format!("Downloading CLIPCO {}…", info["version"].as_str().unwrap_or(""));
        *self.update_progress.lock() =
            Some(json!({"label": label, "version": info["version"], "done": 0, "total": null, "stage": "download"}));
        let app = self.arc();
        std::thread::spawn(move || {
            let id = now().to_bits();
            app.tasks.lock().push((id, label));
            let res = updater::download_and_launch(&info, &data_dir().join("update"), &|done, total| {
                let mut g = app.update_progress.lock();
                if let Some(p) = g.as_mut() {
                    p["done"] = json!(done);
                    p["total"] = json!(total);
                }
            });
            app.tasks.lock().retain(|(i, _)| *i != id);
            match res {
                Ok(()) => {
                    {
                        let mut g = app.update_progress.lock();
                        if let Some(p) = g.as_mut() {
                            p["stage"] = json!("install");
                        }
                    }
                    // the installer waits for CLIPCO to close, then installs and starts it again
                    if let Some(q) = app.quit_hook.get() {
                        q();
                    }
                }
                Err(e) => {
                    eprintln!("update failed: {e}");
                    *app.update_progress.lock() = None;
                    app.tell(
                        "The update couldn't be downloaded. Try again, or get it from GitHub.",
                        true,
                        true,
                    );
                }
            }
        });
        true
    }
}
