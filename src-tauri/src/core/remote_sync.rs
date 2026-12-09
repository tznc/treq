//! Which repositories are syncing with their remote right now, process-wide,
//! so every window's header can spin its Sync while one runs, whoever
//! started it (the header, the sidebar's menu, or opening the repository).

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

/// Syncs in flight, by repository.
static SYNCING: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
static LISTENER: RwLock<Option<fn(&str)>> = RwLock::new(None);

/// True while a sync of `repo_path` runs.
pub fn syncing(repo_path: &str) -> bool {
  SYNCING
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .as_ref()
    .is_some_and(|m| m.contains_key(repo_path))
}

/// The repositories syncing now.
pub fn repos() -> std::collections::BTreeSet<String> {
  SYNCING
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .as_ref()
    .map(|m| m.keys().cloned().collect())
    .unwrap_or_default()
}

/// Marks `repo_path` syncing until the guard drops.
pub fn start(repo_path: &str) -> Guard {
  let first = {
    let mut syncing = SYNCING.lock().unwrap_or_else(|e| e.into_inner());
    let count = syncing
      .get_or_insert_with(HashMap::new)
      .entry(repo_path.to_string())
      .or_default();
    *count += 1;
    *count == 1
  };
  if first {
    changed(repo_path);
  }
  Guard(repo_path.to_string())
}

/// Calls `listener` with the repository each time one starts or stops
/// syncing. Replaces any listener set before.
pub fn on_change(listener: fn(&str)) {
  *LISTENER.write().unwrap_or_else(|e| e.into_inner()) = Some(listener);
}

fn changed(repo_path: &str) {
  let listener = *LISTENER.read().unwrap_or_else(|e| e.into_inner());
  if let Some(listener) = listener {
    listener(repo_path);
  }
}

/// A sync in flight: dropping it ends the sync.
pub struct Guard(String);

impl Drop for Guard {
  fn drop(&mut self) {
    let last = {
      let mut syncing = SYNCING.lock().unwrap_or_else(|e| e.into_inner());
      let map = syncing.get_or_insert_with(HashMap::new);
      match map.get_mut(&self.0) {
        Some(count) if *count > 1 => {
          *count -= 1;
          false
        }
        _ => map.remove(&self.0).is_some(),
      }
    };
    if last {
      changed(&self.0);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;

  static CHANGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

  fn record(repo_path: &str) {
    CHANGED.lock().unwrap().push(repo_path.to_string());
  }

  #[test]
  fn a_repo_syncs_until_its_last_guard_drops() {
    let repo = "/tmp/remote-sync-test-a";
    assert!(!syncing(repo));
    let first = start(repo);
    let second = start(repo);
    assert!(syncing(repo));
    assert!(!syncing("/tmp/remote-sync-test-other"));
    drop(first);
    assert!(syncing(repo), "another sync still runs");
    assert!(repos().contains(&repo.to_string()));
    drop(second);
    assert!(!syncing(repo));
    assert!(!repos().contains(&repo.to_string()));
  }

  #[test]
  fn the_listener_hears_a_sync_start_and_end() {
    on_change(record);
    let repo = "/tmp/remote-sync-test-b";
    drop(start(repo));
    let heard: Vec<_> = CHANGED
      .lock()
      .unwrap()
      .iter()
      .filter(|r| *r == repo)
      .cloned()
      .collect();
    assert_eq!(heard, [repo, repo]);
  }

  #[test]
  fn sync_with_remote_marks_the_repo_syncing_while_it_runs() {
    on_change(record);
    let repo = "/tmp/remote-sync-test-missing-repo";
    let _ = crate::core::sync_with_remote(repo, "diff");
    assert!(CHANGED.lock().unwrap().iter().any(|r| r == repo));
    assert!(!syncing(repo));
  }
}
