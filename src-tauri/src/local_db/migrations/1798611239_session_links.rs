//! `session_links`: what a session works on besides the workspace it started
//! in. One row per link, of any `kind`, so a new kind needs no new table.
//!
//! | kind         | scope                                | target       |
//! | workspace    | repository path, '' for the own one  | workspace id |
//! | home         | repository path, '' for the own one  | ''           |
//! | linear_issue | ''                                   | ENG-12       |
//! | github_issue | owner/name                           | issue number |
//! | github_pr    | owner/name                           | PR number    |
//!
//! An unused column is '' and not NULL: SQLite counts NULLs as distinct in a
//! key, so a link could repeat.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  conn
    .execute(
      "CREATE TABLE session_links (
         session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
         kind TEXT NOT NULL,
         scope TEXT NOT NULL,
         target TEXT NOT NULL,
         PRIMARY KEY (session_id, kind, scope, target)
       )",
      [],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to create session_links: {}", e))
}
