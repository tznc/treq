//! `home_file_browser_review`: the home repository's file browser review.
//! `file_browser_reviews` needs a workspace; the home repository has none.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute(
      "CREATE TABLE IF NOT EXISTS home_file_browser_review (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            comments TEXT NOT NULL,
            summary_text TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
      [],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to create home_file_browser_review table: {}", e))
}
