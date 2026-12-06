//! CLIPCO's background work and how far along it is ("Making your highlight video… 42%"), for the status
//! bar. A job is started on its own thread; what it calls (ffmpeg, the vision helper, an upload) reports
//! into it with `report`, scaled into the slice of the job that `part` gives it. Progress never goes back.

use parking_lot::Mutex;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::capture::now;

const UNKNOWN: u64 = u64::MAX; // no progress reported yet (shows a moving bar)

struct Job { id: u64, label: String, started: f64, done: Arc<AtomicU64> }

/// Where this thread's progress goes: a job, and the slice of it (lo..hi) the current step covers.
#[derive(Clone, Default)]
pub struct Reporter(Option<(Arc<AtomicU64>, f64, f64)>);

impl Reporter {
    /// `f` (0..1) of the current step.
    pub fn set(&self, f: f64) {
        let Some((a, lo, hi)) = &self.0 else { return };
        if !f.is_finite() { return; }
        let v = lo + (hi - lo) * f.clamp(0.0, 1.0);
        let _ = a.try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
            (old == UNKNOWN || v > f64::from_bits(old)).then_some(v.to_bits())
        });
    }
}

thread_local! { static CUR: RefCell<Reporter> = RefCell::new(Reporter::default()); }

/// This thread's reporter, to hand to another thread (an upload's reader, an output reader).
pub fn reporter() -> Reporter { CUR.with(|c| c.borrow().clone()) }

/// `f` (0..1) of the current step.
pub fn report(f: f64) { reporter().set(f); }

/// Run `f` as the slice from `a` to `b` (0..1) of the current step; it counts as done when `f` returns.
pub fn part<T>(a: f64, b: f64, f: impl FnOnce() -> T) -> T {
    let prev = reporter();
    let sub = match &prev.0 {
        Some((arc, lo, hi)) => Reporter(Some((arc.clone(), lo + (hi - lo) * a, lo + (hi - lo) * b))),
        None => Reporter(None),
    };
    CUR.with(|c| *c.borrow_mut() = sub);
    let out = f();
    report(1.0);
    CUR.with(|c| *c.borrow_mut() = prev);
    out
}

#[derive(Default)]
pub struct Tasks(Mutex<Vec<Job>>);

/// A running job: it's listed until this is dropped.
pub struct Running<'a> { tasks: &'a Tasks, id: u64, prev: Reporter }

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.tasks.0.lock().retain(|j| j.id != self.id);
        let prev = std::mem::take(&mut self.prev);
        CUR.with(|c| *c.borrow_mut() = prev);
    }
}

impl Tasks {
    /// Start a job with this label (shown in the status bar); this thread reports into it.
    pub fn start(&self, label: &str) -> Running<'_> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let done = Arc::new(AtomicU64::new(UNKNOWN));
        self.0.lock().push(Job { id, label: label.to_string(), started: now(), done: done.clone() });
        let prev = reporter();
        CUR.with(|c| *c.borrow_mut() = Reporter(Some((done, 0.0, 1.0))));
        Running { tasks: self, id, prev }
    }

    pub fn is_empty(&self) -> bool { self.0.lock().is_empty() }

    /// The newest job: {label, progress (0..1 or null), elapsed, more (other jobs running)}.
    pub fn current(&self) -> Option<Value> {
        let jobs = self.0.lock();
        let j = jobs.last()?;
        let d = j.done.load(Ordering::Relaxed);
        let p = (d != UNKNOWN).then(|| (f64::from_bits(d) * 1000.0).round() / 1000.0);
        Some(json!({"label": j.label, "progress": p, "elapsed": ((now() - j.started) * 10.0).round() / 10.0, "more": jobs.len() - 1}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_add_up_and_never_go_back() {
        let t = Tasks::default();
        let p = || t.current().unwrap()["progress"].as_f64();
        {
            let _job = t.start("Making a video…");
            assert_eq!(p(), None, "nothing reported yet: a moving bar");
            part(0.0, 0.5, || { part(0.0, 0.5, || report(0.5)); });
            assert_eq!(p(), Some(0.5));
            part(0.5, 1.0, || {
                report(0.5);
                assert_eq!(p(), Some(0.75));
                report(0.2); // a retry starting over doesn't move the bar back
                assert_eq!(p(), Some(0.75));
                let r = reporter();
                std::thread::spawn(move || r.set(0.9)).join().unwrap(); // from another thread
                assert_eq!(p(), Some(0.95));
            });
            assert_eq!(p(), Some(1.0));
            {
                let _inner = t.start("Picking your best plays…");
                assert_eq!(t.current().unwrap()["more"], 1);
                report(0.3);
            }
            assert_eq!(p(), Some(1.0), "the inner job reported into itself, not the outer one");
        }
        assert!(t.is_empty());
        report(0.5); // no job: nothing happens
    }
}
