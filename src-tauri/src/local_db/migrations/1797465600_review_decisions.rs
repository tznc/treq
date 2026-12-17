//! `review_decisions`: hunks marked reviewed in the Changes tab.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute_batch(super::super::review_decisions::CREATE_REVIEW_DECISIONS)
    .map_err(|e| format!("Failed to create review_decisions table: {}", e))
}
