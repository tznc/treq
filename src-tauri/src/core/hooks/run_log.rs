//! What each hook did, kept with the repository's check logs so the Logs tab
//! shows both.

use crate::core::checks_logs::{
  make_log_line, now_timestamp, query_logs, LogQuery, LogRecordView, LogWriter,
};
use crate::result_ext::ResultExt;

/// The job hook lines are stored under. Hooks belong to no check run, so
/// their run id is 0.
pub const JOB_ID: &str = "hooks";
pub const RUN_ID: i64 = 0;

/// Appends `message` from `script` while it handled `event`.
pub fn write(repo: &str, script: &str, event: &str, level: &str, message: &str) {
  let writer = match LogWriter::create(repo, RUN_ID, JOB_ID) {
    Ok(writer) => writer,
    Err(error) => {
      log::warn!("hooks: opening the run log: {error}");
      return;
    }
  };
  for line in message.lines() {
    writer
      .write_line(&make_log_line(
        now_timestamp(),
        RUN_ID,
        JOB_ID,
        0,
        script,
        if level == "error" { "stderr" } else { "stdout" },
        level,
        &format!("{event}: {line}"),
      ))
      .warn_on_err("write hook log");
  }
}

/// How many lines the Logs tab shows.
const SHOWN: usize = 2000;

/// The newest lines matching `query`, oldest first.
pub fn recent(repo: &str, query: &LogQuery) -> Result<Vec<LogRecordView>, String> {
  let query = LogQuery {
    limit: Some(100_000),
    ..query.clone()
  };
  let mut lines = query_logs(repo, RUN_ID, JOB_ID, &query)?;
  Ok(lines.split_off(lines.len().saturating_sub(SHOWN)))
}
