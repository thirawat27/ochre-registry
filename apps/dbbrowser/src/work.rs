//! Keeps the database on a thread of its own, so that the window answers while SQLite works.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use alovira::waker;

use crate::db::Db;

type Job<T> = Box<dyn FnOnce(&mut Option<Db>, &Arc<AtomicBool>) -> T + Send>;

/// Does one thing after the other and tells what came of it.
pub struct Work<T> {
    jobs: Sender<Job<T>>,
    told: Receiver<T>,
    stop: Arc<AtomicBool>,
    waiting: usize,
    since: Instant,
}

impl<T: Send + 'static> Work<T> {
    pub fn new() -> Self {
        let (jobs, todo) = channel::<Job<T>>();
        let (send, told) = channel();
        let stop: Arc<AtomicBool> = Arc::default();
        let flag = stop.clone();
        let run = move || {
            let mut db = None;
            while let Ok(job) = todo.recv() {
                let t = job(&mut db, &flag);
                if send.send(t).is_err() {
                    break;
                }
                waker().wake();
            }
        };
        // SQLite needs more than a thread usually gets.
        _ = std::thread::Builder::new().name("database".into()).stack_size(2 << 20).spawn(run);
        Self { jobs, told, stop, waiting: 0, since: Instant::now() }
    }

    pub fn ask(&mut self, job: impl FnOnce(&mut Option<Db>, &Arc<AtomicBool>) -> T + Send + 'static) {
        if self.waiting == 0 {
            self.stop.store(false, Ordering::Relaxed);
            self.since = Instant::now();
        }
        if self.jobs.send(Box::new(job)).is_ok() {
            self.waiting += 1;
        }
    }

    pub fn next(&mut self) -> Option<T> {
        let t = self.told.try_recv().ok()?;
        self.waiting = self.waiting.saturating_sub(1);
        if self.waiting == 0 {
            self.stop.store(false, Ordering::Relaxed);
        }
        Some(t)
    }

    /// For how many seconds something is being done.
    pub fn busy(&self) -> Option<f32> {
        (self.waiting > 0).then(|| self.since.elapsed().as_secs_f32())
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl<T> Drop for Work<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
