//! Indexes the foreign keys whose child column had none, and gives the file
//! search one index in place of two that no query needed.
//!
//! Deleting a session or a workspace looks up its children by each foreign
//! key: without `idx_prompt_history_session` and `idx_stashes_workspace`
//! each lookup scanned the whole table. No query filters on
//! `workspace_files.parent_path`, and the `UNIQUE (workspace_id, file_path)`
//! index already finds a workspace's files.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute_batch(
      "CREATE INDEX IF NOT EXISTS idx_prompt_history_session ON prompt_history(session_id);
       CREATE INDEX IF NOT EXISTS idx_stashes_workspace ON stashes(workspace_id);
       DROP INDEX IF EXISTS idx_workspace_files_parent;
       DROP INDEX IF EXISTS idx_workspace_files_workspace;
       CREATE INDEX IF NOT EXISTS idx_workspace_files_search
         ON workspace_files(workspace_id, is_directory, relative_path);",
    )
    .map_err(|e| format!("Failed to create child and file search indexes: {}", e))
}
