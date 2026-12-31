//! Runs after hooks behind the operations that caused them: one thread per
//! repository, one event at a time.

use crate::lock_ext::LockExt;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Condvar, Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;

fn workers() -> &'static Mutex<HashMap<String, Sender<Job>>> {
  static WORKERS: OnceLock<Mutex<HashMap<String, Sender<Job>>>> = OnceLock::new();
  WORKERS.get_or_init(Mutex::default)
}

/// Jobs queued or running, by repository.
static PENDING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// Counts a job as done however it ends.
struct Done;
impl Drop for Done {
  fn drop(&mut self) {
    *PENDING.0.lock_or_recover() -= 1;
    PENDING.1.notify_all();
  }
}

fn spawn_worker() -> Sender<Job> {
  let (sender, jobs) = channel::<Job>();
  std::thread::spawn(move || {
    for job in jobs {
      let _done = Done;
      job();
    }
  });
  sender
}

pub fn push(repo: &str, job: Job) {
  *PENDING.0.lock_or_recover() += 1;
  let mut workers = workers().lock_or_recover();
  let worker = workers.entry(repo.to_string()).or_insert_with(spawn_worker);
  // The worker is gone only if a job panicked: start another.
  if let Err(unsent) = worker.send(job) {
    let fresh = spawn_worker();
    if fresh.send(unsent.0).is_err() {
      drop(Done);
    }
    *worker = fresh;
  }
}

/// Waits until every queued job has run, and any they queued.
pub fn drain() {
  let mut pending = PENDING.0.lock_or_recover();
  while *pending > 0 {
    pending = PENDING
      .1
      .wait(pending)
      .unwrap_or_else(std::sync::PoisonError::into_inner);
  }
}
