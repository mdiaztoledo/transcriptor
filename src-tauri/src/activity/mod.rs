//! The activity queue: transcription tasks (imports, retranscriptions, missing stretches)
//! run one at a time, can be paused, reordered and cancelled, and survive a restart.
//!
//! A paused queue releases its model from memory, unless a recording is about to use
//! that same model, in which case the recording takes it over.

pub mod tasks;
pub mod worker;

use std::sync::{Arc, Condvar, Mutex};

/// Shared state of the queue, seen by commands and by the worker.
#[derive(Default)]
pub struct QueueControl {
    inner: Mutex<Control>,
    wake: Condvar,
}

#[derive(Default)]
struct Control {
    /// Model held by the running task (so it shows in the memory list while in use).
    holding: Option<crate::stt::engine_cache::EngineKey>,
    /// The user paused the queue: no new task starts and the current one waits.
    paused: bool,
    /// A recording is using the transcription model: the queue waits until it ends.
    recording: bool,
    /// Id of the task running now (for cancel).
    running: Option<String>,
}

impl QueueControl {
    pub fn is_paused(&self) -> bool {
        self.inner.lock().map(|c| c.paused).unwrap_or(false)
    }

    /// Whether the queue must wait (user pause, or a recording in progress).
    pub fn must_wait(&self) -> bool {
        self.inner.lock().map(|c| c.paused || c.recording).unwrap_or(false)
    }

    pub fn set_paused(&self, paused: bool) {
        if let Ok(mut c) = self.inner.lock() {
            c.paused = paused;
        }
        self.wake.notify_all();
    }

    pub fn set_recording(&self, recording: bool) {
        if let Ok(mut c) = self.inner.lock() {
            c.recording = recording;
        }
        self.wake.notify_all();
    }

    pub fn set_running(&self, id: Option<String>) {
        if let Ok(mut c) = self.inner.lock() {
            c.running = id;
        }
    }

    /// Records (or clears) the model the running task holds.
    pub fn set_holding(&self, model: Option<crate::stt::engine_cache::EngineKey>) {
        if let Ok(mut c) = self.inner.lock() {
            c.holding = model;
        }
    }

    pub fn holding(&self) -> Option<crate::stt::engine_cache::EngineKey> {
        self.inner.lock().ok().and_then(|c| c.holding.clone())
    }

    pub fn running(&self) -> Option<String> {
        self.inner.lock().ok().and_then(|c| c.running.clone())
    }

    /// Blocks while the queue must wait. Returns false when the wait was broken by an
    /// exit request (`stop`) or by the task being cancelled (`cancel`), so the task can
    /// leave. A cancel during a pause takes effect at once, not on resume.
    pub fn wait_while_waiting(&self, stop: &std::sync::atomic::AtomicBool, cancel: &crate::jobs::CancelFlag) -> bool {
        let Ok(mut c) = self.inner.lock() else { return false };
        let leave = |_: ()| stop.load(std::sync::atomic::Ordering::Acquire) || cancel.is_cancelled();
        while (c.paused || c.recording) && !leave(()) {
            c = match self.wake.wait_timeout(c, std::time::Duration::from_millis(250)) {
                Ok((g, _)) => g,
                Err(_) => return false,
            };
        }
        !leave(())
    }

    pub fn notify(&self) {
        self.wake.notify_all();
    }
}

/// Keeps the queue awake with a clone of the app handle for events.
pub type SharedQueue = Arc<QueueControl>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    /// Cancelling a task while the queue is paused must take effect at once, not on resume
    /// (the bug: the wait only watched the pause, so a cancelled task sat there).
    #[test]
    fn a_cancel_during_a_pause_ends_the_wait_at_once() {
        let q = std::sync::Arc::new(QueueControl::default());
        q.set_paused(true);
        let stop = AtomicBool::new(false);
        let cancel = crate::jobs::CancelFlag::default();
        let c2 = cancel.clone();
        let t0 = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            c2.cancel();
        });
        let kept_going = q.wait_while_waiting(&stop, &cancel);
        assert!(!kept_going, "the wait ends with a cancel: the task must leave");
        assert!(t0.elapsed() < Duration::from_secs(5), "and it ends soon, not on resume");
    }

    /// Closing the app with a task running stops it, and the queue does not start new work.
    #[test]
    fn closing_the_app_breaks_a_wait_too() {
        let q = QueueControl::default();
        q.set_paused(true);
        let stop = AtomicBool::new(true);
        assert!(!q.wait_while_waiting(&stop, &crate::jobs::CancelFlag::default()));
    }
}
