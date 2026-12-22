//! Werk dat langer duurt dan een chatprogramma op een antwoord wil wachten (splitsen, video,
//! importeren): het loopt door op de achtergrond en de AI vraagt af en toe hoe het gaat.

use super::tools::Out;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Zo lang wacht één aanroep. Chatprogramma's geven het vaak na een minuut op.
pub const PATIENCE: Duration = Duration::from_secs(25);

pub struct Job {
    pub id: usize,
    pub label: String,
    progress: AtomicU32,
    cancel: AtomicBool,
    done: Mutex<Option<Result<Out, String>>>,
    ready: Condvar,
}

impl Job {
    /// Voortgang doorgeven (0..1); `false` = stoppen.
    pub fn tell(&self, f: f32) -> bool {
        self.progress.store(f.to_bits(), Ordering::Relaxed);
        !self.cancel.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.done.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    fn end(&self, r: Result<Out, String>) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        self.ready.notify_all();
    }

    /// Even wachten. Klaar? Dan het resultaat, anders hoever het is.
    pub fn wait(&self, max: Duration) -> anyhow::Result<Out> {
        let until = Instant::now() + max;
        let mut g = self.done.lock().unwrap_or_else(|e| e.into_inner());
        while g.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            g = self.ready.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        match &*g {
            Some(Ok(o)) => Ok(o.clone()),
            Some(Err(e)) => Err(anyhow::anyhow!("{} failed: {e}", self.label)),
            None => Ok(Out::text(format!(
                "Still busy with job {}: {} ({:.0}%). Call job with id {} to wait for it. You can use other tools in the meantime.",
                self.id,
                self.label,
                f32::from_bits(self.progress.load(Ordering::Relaxed)) * 100.0,
                self.id
            ))),
        }
    }
}

#[derive(Default)]
pub struct Jobs(Mutex<Vec<Arc<Job>>>);

impl Jobs {
    /// Beginnen en even wachten: kort werk is dan meteen klaar.
    pub fn run(&self, label: impl Into<String>, work: impl FnOnce(&Job) -> anyhow::Result<Out> + Send + 'static) -> anyhow::Result<Out> {
        let label = label.into();
        let job = {
            let mut l = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(same) = l.iter().find(|j| j.label == label && !j.finished()).cloned() {
                drop(l);
                return same.wait(PATIENCE);
            }
            let job = Arc::new(Job { id: l.last().map_or(1, |j| j.id + 1), label, progress: AtomicU32::new(0), cancel: AtomicBool::new(false), done: Mutex::new(None), ready: Condvar::new() });
            l.push(job.clone());
            // Oude resultaten hoeven niet te blijven.
            while l.len() > 40 && l[0].finished() {
                l.remove(0);
            }
            job
        };
        let j = job.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&j)));
            j.end(r.unwrap_or_else(|_| Err(anyhow::anyhow!("unexpected crash"))).map_err(|e| format!("{e:#}")));
        });
        job.wait(PATIENCE)
    }

    pub fn get(&self, id: usize) -> Option<Arc<Job>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|j| j.id == id).cloned()
    }

    pub fn active(&self) -> Vec<Arc<Job>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|j| !j.finished()).cloned().collect()
    }

    pub fn stop_all(&self) {
        self.active().iter().for_each(|j| j.stop());
    }
}
