//! Hunks marked reviewed, kept per repository and review scope (the
//! workspace), so a review picks up where it stopped after a restart.

use super::get_connection;
use crate::core::review_decisions::{Decision, Fragment};
use rusqlite::params;

pub(super) const CREATE_REVIEW_DECISIONS: &str = "CREATE TABLE IF NOT EXISTS review_decisions (
      scope TEXT NOT NULL,
      fragment TEXT NOT NULL,
      path TEXT NOT NULL,
      comparison TEXT NOT NULL,
      decided_at INTEGER NOT NULL,
      PRIMARY KEY (scope, fragment)
  );";

fn key(fragment: &Fragment) -> Result<String, String> {
  serde_json::to_string(fragment).map_err(|e| e.to_string())
}

/// Records `decision` for `scope`; marking the same hunk again updates it.
pub fn save_review_decision(
  repo_path: &str,
  scope: &str,
  decision: &Decision,
) -> Result<(), String> {
  let conn = get_connection(repo_path)?;
  conn
    .execute(
      "INSERT INTO review_decisions (scope, fragment, path, comparison, decided_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(scope, fragment)
         DO UPDATE SET comparison = excluded.comparison, decided_at = excluded.decided_at",
      params![
        scope,
        key(&decision.fragment)?,
        decision.fragment.path,
        decision.comparison,
        decision.decided_at
      ],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to save a review decision: {e}"))
}

/// Undoes the decision on `fragment` in `scope`.
pub fn delete_review_decision(
  repo_path: &str,
  scope: &str,
  fragment: &Fragment,
) -> Result<(), String> {
  let conn = get_connection(repo_path)?;
  conn
    .execute(
      "DELETE FROM review_decisions WHERE scope = ?1 AND fragment = ?2",
      params![scope, key(fragment)?],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to undo a review decision: {e}"))
}

/// Every decision in `scope`, oldest first.
pub fn review_decisions(repo_path: &str, scope: &str) -> Result<Vec<Decision>, String> {
  let conn = get_connection(repo_path)?;
  let read = |e: rusqlite::Error| format!("Failed to read review decisions: {e}");
  let mut stmt = conn
    .prepare(
      "SELECT fragment, comparison, decided_at FROM review_decisions
         WHERE scope = ?1 ORDER BY decided_at, fragment",
    )
    .map_err(read)?;
  let rows = stmt
    .query_map([scope], |row| {
      Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
    })
    .map_err(read)?;
  let mut decisions = Vec::new();
  for row in rows {
    let (fragment, comparison, decided_at) = row.map_err(read)?;
    // A row this version can't read is left alone, not trusted.
    if let Ok(fragment) = serde_json::from_str(&fragment) {
      decisions.push(Decision {
        fragment,
        comparison,
        decided_at,
      });
    }
  }
  Ok(decisions)
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn decision(path: &str, line: &str, at: i64) -> Decision {
    Decision {
      fragment: Fragment {
        path: path.into(),
        body: vec![format!("+{line}")],
        above: vec!["fn f() {".into()],
        below: vec!["}".into()],
      },
      comparison: "@-".into(),
      decided_at: at,
    }
  }

  #[test]
  fn decisions_survive_a_new_connection_and_undo() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    let (a, b) = (decision("a.rs", "one()", 1), decision("b.rs", "two()", 2));
    save_review_decision(repo, "ws", &a).unwrap();
    save_review_decision(repo, "ws", &b).unwrap();
    save_review_decision(repo, "ws", &a).unwrap();
    assert_eq!(
      review_decisions(repo, "ws").unwrap(),
      [a.clone(), b.clone()]
    );
    delete_review_decision(repo, "ws", &a.fragment).unwrap();
    assert_eq!(review_decisions(repo, "ws").unwrap(), [b]);
  }

  #[test]
  fn another_workspace_inherits_no_decisions() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    save_review_decision(repo, "ws", &decision("a.rs", "one()", 1)).unwrap();
    assert!(review_decisions(repo, "other").unwrap().is_empty());
  }
}
