//! `workspaces.stack_parent`: the merged branch a workspace was stacked on
//! before the merge moved it, so the sidebar keeps the stack together.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute("ALTER TABLE workspaces ADD COLUMN stack_parent TEXT", [])
    .map(|_| ())
    .map_err(|e| format!("Failed to add workspaces stack_parent column: {}", e))
}
