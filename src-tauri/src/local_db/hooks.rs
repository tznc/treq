//! What `core::hooks` keeps in the repository's database.

use super::get_connection;
use chrono::Utc;
use rusqlite::{params, OptionalExtension};

pub fn approved_hooks_digest(repo_path: &str) -> Result<Option<String>, String> {
  get_connection(repo_path)?
    .query_row("SELECT digest FROM hook_approval", [], |row| row.get(0))
    .optional()
    .map_err(|e| format!("Failed to read the hook approval: {}", e))
}

pub fn approve_hooks_digest(repo_path: &str, digest: &str) -> Result<(), String> {
  get_connection(repo_path)?
    .execute(
      "INSERT OR REPLACE INTO hook_approval (id, digest, approved_at) VALUES (1, ?1, ?2)",
      params![digest, Utc::now().to_rfc3339()],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to approve hooks: {}", e))
}

pub fn hook_store_get(repo_path: &str, key: &str) -> Result<Option<String>, String> {
  get_connection(repo_path)?
    .query_row(
      "SELECT value FROM hook_store WHERE key = ?1",
      [key],
      |row| row.get(0),
    )
    .optional()
    .map_err(|e| format!("Failed to read the hook store: {}", e))
}

/// Saves `value`, or deletes the key when it is `None`.
pub fn hook_store_set(repo_path: &str, key: &str, value: Option<&str>) -> Result<(), String> {
  let conn = get_connection(repo_path)?;
  match value {
    Some(value) => conn.execute(
      "INSERT OR REPLACE INTO hook_store (key, value) VALUES (?1, ?2)",
      params![key, value],
    ),
    None => conn.execute("DELETE FROM hook_store WHERE key = ?1", [key]),
  }
  .map(|_| ())
  .map_err(|e| format!("Failed to write the hook store: {}", e))
}

/// Records whether a workspace is conflicted, and says whether it just became
/// so.
pub fn mark_hook_conflict(
  repo_path: &str,
  workspace_id: i64,
  conflicted: bool,
) -> Result<bool, String> {
  let conn = get_connection(repo_path)?;
  let sql = if conflicted {
    "INSERT OR IGNORE INTO hook_conflicts (workspace_id) VALUES (?1)"
  } else {
    "DELETE FROM hook_conflicts WHERE workspace_id = ?1"
  };
  conn
    .execute(sql, [workspace_id])
    .map(|rows| conflicted && rows > 0)
    .map_err(|e| format!("Failed to record workspace conflicts: {}", e))
}

/// Counts one agent action against `limit` per `window_ms`. Returns how many
/// the window now holds, or `None` when it was already full.
pub fn claim_hook_agent_action(
  repo_path: &str,
  workspace_id: i64,
  now_ms: u64,
  window_ms: u64,
  limit: i64,
) -> Result<Option<i64>, String> {
  let fail = |e: rusqlite::Error| format!("Failed to count hook agent actions: {}", e);
  let conn = get_connection(repo_path)?;
  let since = now_ms.saturating_sub(window_ms) as i64;
  conn
    .execute("DELETE FROM hook_agent_actions WHERE at_ms <= ?1", [since])
    .map_err(fail)?;
  let used: i64 = conn
    .query_row(
      "SELECT COUNT(*) FROM hook_agent_actions WHERE workspace_id = ?1",
      [workspace_id],
      |row| row.get(0),
    )
    .map_err(fail)?;
  if used >= limit {
    return Ok(None);
  }
  conn
    .execute(
      "INSERT INTO hook_agent_actions (workspace_id, at_ms) VALUES (?1, ?2)",
      params![workspace_id, now_ms as i64],
    )
    .map_err(fail)?;
  Ok(Some(used + 1))
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn repo() -> (TempDir, String, i64) {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_string_lossy().into_owned();
    let workspace = crate::local_db::add_workspace(
      &repo,
      "w".into(),
      "w".into(),
      "feat/w".into(),
      None,
      None,
      None,
    )
    .unwrap();
    (dir, repo, workspace)
  }

  #[test]
  fn store_keeps_replaces_and_deletes_values() {
    let (_dir, repo, _) = repo();
    assert_eq!(hook_store_get(&repo, "k").unwrap(), None);
    hook_store_set(&repo, "k", Some("1")).unwrap();
    hook_store_set(&repo, "k", Some("2")).unwrap();
    assert_eq!(hook_store_get(&repo, "k").unwrap().as_deref(), Some("2"));
    hook_store_set(&repo, "k", None).unwrap();
    assert_eq!(hook_store_get(&repo, "k").unwrap(), None);
  }

  #[test]
  fn conflict_is_new_only_when_the_workspace_was_clean() {
    let (_dir, repo, id) = repo();
    assert!(mark_hook_conflict(&repo, id, true).unwrap());
    assert!(!mark_hook_conflict(&repo, id, true).unwrap());
    assert!(!mark_hook_conflict(&repo, id, false).unwrap());
    assert!(mark_hook_conflict(&repo, id, true).unwrap());
  }

  #[test]
  fn agent_actions_stop_at_the_limit_until_the_window_passes() {
    let (_dir, repo, id) = repo();
    let claim = |now| claim_hook_agent_action(&repo, id, now, 1_000, 2).unwrap();
    assert_eq!(claim(10_000), Some(1));
    assert_eq!(claim(10_500), Some(2));
    assert_eq!(claim(10_900), None);
    assert_eq!(claim(11_100), Some(2));
  }
}
