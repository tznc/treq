//! Lua hooks (`core::hooks`): the approved digest of the repository's hook
//! files, what scripts store, which workspaces were last seen conflicted, and
//! when a hook last started or messaged an agent.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute_batch(
      "CREATE TABLE hook_approval (
         id INTEGER PRIMARY KEY CHECK (id = 1),
         digest TEXT NOT NULL,
         approved_at TEXT NOT NULL
       );
       CREATE TABLE hook_store (
         key TEXT PRIMARY KEY,
         value TEXT NOT NULL
       );
       CREATE TABLE hook_conflicts (
         workspace_id INTEGER PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE
       );
       CREATE TABLE hook_agent_actions (
         workspace_id INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
         at_ms INTEGER NOT NULL
       );
       CREATE INDEX idx_hook_agent_actions_workspace
         ON hook_agent_actions(workspace_id, at_ms);",
    )
    .map_err(|e| format!("Failed to create hook tables: {}", e))
}
