//! Background jobs with progress, polled through the `job_status` command.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Progress handle given to a running job (0..=1000).
#[derive(Clone, Default)]
pub struct Progress(Arc<AtomicU32>);

impl Progress {
    pub fn set(&self, p: f32) {
        self.0.store((p.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
    }
    fn get(&self) -> f64 {
        self.0.load(Ordering::Relaxed) as f64 / 1000.0
    }
}

enum State {
    Running,
    Done(Value),
    Error(String),
}

struct Job {
    progress: Progress,
    state: State,
}

/// The job table. Independent of the engine lock so polling never waits on
/// a long command.
#[derive(Default)]
pub struct Jobs {
    next: AtomicU32,
    table: Mutex<HashMap<u32, Job>>,
}

impl Jobs {
    /// Run `work` on a new thread and return its job id.
    pub fn spawn<F>(self: &Arc<Self>, work: F) -> u32
    where
        F: FnOnce(Progress) -> Result<Value, String> + Send + 'static,
    {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let progress = Progress::default();
        self.lock().insert(id, Job { progress: progress.clone(), state: State::Running });
        let jobs = Arc::clone(self);
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(progress.clone())))
                .unwrap_or_else(|_| Err("the job panicked".to_string()));
            progress.set(1.0);
            if let Some(job) = jobs.lock().get_mut(&id) {
                job.state = match outcome {
                    Ok(v) => State::Done(v),
                    Err(e) => State::Error(e),
                };
            }
        });
        id
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Job>> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `{state, progress, message, result?}` or `None` for an unknown id.
    pub fn status(&self, id: u32) -> Option<Value> {
        let table = self.lock();
        let job = table.get(&id)?;
        Some(match &job.state {
            State::Running => json!({"state": "running", "progress": job.progress.get(), "message": ""}),
            State::Done(v) => json!({"state": "done", "progress": 1.0, "message": "", "result": v}),
            State::Error(e) => json!({"state": "error", "progress": 1.0, "message": e}),
        })
    }
}
