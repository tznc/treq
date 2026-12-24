//! `session_workspaces`: the workspaces and home repositories a session works
//! on besides the one it started in.
//!
//! `repo_path` is '' for the session's own repository, and `workspace_id` 0
//! for the repository's home: SQLite counts NULLs as distinct in a key.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute(
      "CREATE TABLE session_workspaces (
         session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
         repo_path TEXT NOT NULL,
         workspace_id INTEGER NOT NULL,
         PRIMARY KEY (session_id, repo_path, workspace_id)
       )",
      [],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to create session_workspaces: {}", e))
}
