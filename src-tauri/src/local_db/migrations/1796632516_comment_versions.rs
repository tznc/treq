//! `agent_review_comments.version` and `.outdated`: a comment follows its
//! file's versions as GitHub carries a thread from commit to commit.

use rusqlite::Connection;

pub(super) fn apply(conn: &Connection) -> Result<(), String> {
  let fail =
    |e: rusqlite::Error| format!("Failed to add agent_review_comments version columns: {e}");
  for (column, kind) in [
    ("version", "TEXT"),
    ("outdated", "INTEGER NOT NULL DEFAULT 0"),
  ] {
    // A development build added them under an earlier version of this migration.
    let present: bool = conn
      .query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('agent_review_comments') WHERE name = ?1",
        [column],
        |row| row.get(0),
      )
      .map_err(fail)?;
    if !present {
      conn
        .execute(
          &format!("ALTER TABLE agent_review_comments ADD COLUMN {column} {kind}"),
          [],
        )
        .map_err(fail)?;
    }
  }
  Ok(())
}
