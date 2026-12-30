//! Application setup script: a shell script the user sets in Application
//! settings. It runs only when asked: from the Run button in settings, or on
//! every app startup when `always_run` is on. Each run's output is stored as
//! log records next to the app DB, so the Logs tab can show it.
//!
//! Config sync brings the script from the user's other devices. A startup
//! run needs the script approved on this device: saved here, or approved in
//! settings. The approval is a hash in a setting that is never synced.

use crate::result_ext::ResultExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use chrono::Utc;
use jj_lib::lock::FileLock;
use serde::{Deserialize, Serialize};

use crate::core::checks_logs::{
  infer_level, make_log_line, now_timestamp, query_repo_logs, LogQuery, LogRecordView, LogWriter,
};
use crate::core::shell_step::{self, ShellStep, StepOutcome};
use crate::db::Database;

pub const SCRIPT_KEY: &str = "app_setup_script";
pub const ALWAYS_RUN_KEY: &str = "app_setup_script_always_run";
pub const LAST_RUN_ID_KEY: &str = "app_setup_script_last_run_id";
pub const LAST_RUN_AT_KEY: &str = "app_setup_script_last_run_at";
pub const LAST_STATUS_KEY: &str = "app_setup_script_last_status";
/// SHA-256 of the script as last approved on this device. Not synced.
pub const APPROVED_KEY: &str = "app_setup_script_approved_sha256";

/// Job and step on every stored record; the run id tells runs apart.
const LOG_JOB_ID: &str = "setup";
const LOG_STEP_NAME: &str = "Application setup script";

/// What asked for the run. A manual run always runs the saved script; a
/// startup run only when `always_run` is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
  Startup,
  Manual,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct AppSetupScriptStatus {
  pub script: String,
  pub always_run: bool,
  pub last_run_at: Option<String>,
  /// "passed" | "failed"
  pub last_status: Option<String>,
  pub running: bool,
  /// The script was saved or approved on this device; a startup run
  /// waits until it is.
  pub approved: bool,
}

fn digest(script: &str) -> String {
  use sha2::{Digest, Sha256};
  Sha256::digest(script.as_bytes())
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect()
}

/// Runs in this process that will run the script and have not finished.
static PENDING_RUNS: AtomicUsize = AtomicUsize::new(0);

/// A script still running after this long is killed and recorded as failed,
/// so a hung script cannot hold the run claim and block every later run.
const RUN_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub fn get_status(db: &Database) -> Result<AppSetupScriptStatus, String> {
  let get = |key: &str| db.get_setting(key).map_err(|e| e.to_string());
  let script = get(SCRIPT_KEY)?.unwrap_or_default();
  Ok(AppSetupScriptStatus {
    approved: script.trim().is_empty() || get(APPROVED_KEY)? == Some(digest(&script)),
    script,
    always_run: get(ALWAYS_RUN_KEY)?.as_deref() == Some("true"),
    last_run_at: get(LAST_RUN_AT_KEY)?,
    last_status: get(LAST_STATUS_KEY)?,
    running: PENDING_RUNS.load(Ordering::SeqCst) > 0,
  })
}

/// Saves the script as written in this device's settings, which approves it.
pub fn save(db: &Database, script: &str, always_run: bool) -> Result<(), String> {
  db.set_setting(SCRIPT_KEY, script)
    .and_then(|_| db.set_setting(ALWAYS_RUN_KEY, if always_run { "true" } else { "false" }))
    .and_then(|_| db.set_setting(APPROVED_KEY, &digest(script)))
    .map_err(|e| e.to_string())
}

/// Approves the saved script, as shown in settings, to run on this device.
pub fn approve(db: &Database) -> Result<(), String> {
  let script = db
    .get_setting(SCRIPT_KEY)
    .map_err(|e| e.to_string())?
    .unwrap_or_default();
  db.set_setting(APPROVED_KEY, &digest(&script))
    .map_err(|e| e.to_string())
}

/// The script to run for `trigger`, or `None` when it should not run.
fn script_to_run(db: &Database, trigger: Trigger) -> Result<Option<String>, String> {
  let status = get_status(db)?;
  if status.script.trim().is_empty() {
    return Ok(None);
  }
  if trigger == Trigger::Startup && status.always_run && !status.approved {
    log::warn!("Skipping the app setup script at startup: approve it in Settings first");
    return Ok(None);
  }
  let run = trigger == Trigger::Manual || status.always_run;
  Ok(run.then_some(status.script))
}

/// The directory whose `.treq/` holds the run logs for the app DB at `db_path`.
fn logs_root(db_path: &Path) -> String {
  db_path
    .with_extension("setup-script-logs")
    .to_string_lossy()
    .into_owned()
}

/// Output lines of every recorded run, newest run first.
pub fn query_logs(db_path: &Path, query: &LogQuery) -> Result<Vec<LogRecordView>, String> {
  query_repo_logs(&logs_root(db_path), query)
}

/// Sends one run's output to the app log and, when the store opened, to the
/// run's log records.
struct RunLog {
  writer: Option<LogWriter>,
  run_id: i64,
}

impl RunLog {
  fn open(db_path: &Path, run_id: i64) -> Self {
    let writer = LogWriter::create(&logs_root(db_path), run_id, LOG_JOB_ID)
      .inspect_err(|e| log::warn!("App setup script output will not be stored: {}", e))
      .ok();
    Self { writer, run_id }
  }

  fn write(&self, stream: &str, level: &str, message: &str) {
    log::info!("App setup script {}: {}", stream, message);
    if let Some(writer) = &self.writer {
      writer
        .write_line(&make_log_line(
          now_timestamp(),
          self.run_id,
          LOG_JOB_ID,
          0,
          LOG_STEP_NAME,
          stream,
          level,
          message,
        ))
        .best_effort();
    }
  }
}

/// Runs the script from the home directory. Returns whether it exited
/// successfully within `timeout`.
fn execute(script: &str, timeout: Duration, log: RunLog) -> bool {
  let home = std::env::var("HOME").unwrap_or_else(|e| {
    log::warn!("HOME is unusable ({e}); running the app setup script from the current directory");
    ".".to_string()
  });
  let log = Arc::new(log);
  let sink: shell_step::LineSink = {
    let log = log.clone();
    Arc::new(move |stream, message| log.write(stream, infer_level(message), message))
  };
  let step = ShellStep {
    script,
    cwd: Path::new(&home),
    env: None,
    timeout,
  };
  match shell_step::run(&step, sink) {
    Ok(StepOutcome::Exited(status)) => {
      log::info!("App setup script exited with {}", status);
      status.success()
    }
    Ok(StepOutcome::TimedOut) => {
      let message = format!("Timed out after {:?} and was killed.", timeout);
      log.write("stderr", "error", &message);
      false
    }
    Err(e) => {
      log.write("stderr", "error", &format!("Failed to run: {}", e));
      false
    }
  }
}

/// The lock file that serializes runs across every Treq process and thread
/// sharing the app DB at `db_path`.
fn claim_path(db_path: &Path) -> PathBuf {
  db_path.with_extension("setup-script.lock")
}

/// Runs the script when `trigger` calls for it. Returns whether it ran.
///
/// The claim is held for the whole run, so runs from several instances or
/// clicks never overlap and each records its own run id and result.
pub fn run_if_needed(db_path: &Path, trigger: Trigger) -> Result<bool, String> {
  let _claim = FileLock::lock(claim_path(db_path)).map_err(|e| e.to_string())?;
  let db = Database::new(db_path.to_path_buf()).map_err(|e| e.to_string())?;
  let Some(script) = script_to_run(&db, trigger)? else {
    return Ok(false);
  };
  let run_id = db
    .get_setting(LAST_RUN_ID_KEY)
    .map_err(|e| e.to_string())?
    .and_then(|id| id.parse::<i64>().ok())
    .unwrap_or(0)
    + 1;
  db.set_setting(LAST_RUN_ID_KEY, &run_id.to_string())
    .map_err(|e| e.to_string())?;

  let status = if execute(&script, RUN_TIMEOUT, RunLog::open(db_path, run_id)) {
    "passed"
  } else {
    "failed"
  };
  db.set_setting(LAST_RUN_AT_KEY, &Utc::now().to_rfc3339())
    .and_then(|_| db.set_setting(LAST_STATUS_KEY, status))
    .map_err(|e| e.to_string())?;
  Ok(true)
}

/// The app DB path inside the app data dir set at startup.
pub fn app_db_path() -> Result<PathBuf, String> {
  crate::core::app_data_dir()
    .map(|dir| dir.join(crate::core::APP_DB_FILE_NAME))
    .ok_or_else(|| "TREQ_APP_DATA_DIR is not set".to_string())
}

/// Runs `run_if_needed` on a background thread with its own connection to the
/// app DB, so a long script never blocks startup or the settings page.
pub fn spawn_run_if_needed(trigger: Trigger) {
  match app_db_path() {
    Ok(db_path) => {
      spawn_run(db_path, trigger);
    }
    Err(e) => log::warn!("Skipping app setup script: {}", e),
  }
}

/// Whether a startup run would run the script. Checked before waiting on the
/// claim, so a startup that will skip never shows as running while another
/// instance holds the claim.
fn startup_will_run(db_path: &Path) -> Result<bool, String> {
  let db = Database::new(db_path.to_path_buf()).map_err(|e| e.to_string())?;
  Ok(script_to_run(&db, Trigger::Startup)?.is_some())
}

fn spawn_run(db_path: PathBuf, trigger: Trigger) -> JoinHandle<()> {
  // Counted before the thread starts, so the status read after a click sees it.
  let pending = (trigger == Trigger::Manual).then(PendingRun::start);
  std::thread::spawn(move || {
    let _pending = match pending {
      Some(pending) => pending,
      None => match startup_will_run(&db_path) {
        Ok(true) => PendingRun::start(),
        Ok(false) => return,
        Err(e) => {
          log::warn!("App setup script failed: {}", e);
          return;
        }
      },
    };
    if let Err(e) = run_if_needed(&db_path, trigger) {
      log::warn!("App setup script failed: {}", e);
    }
  })
}

/// Counts a run in `PENDING_RUNS` until dropped, including on a panic.
struct PendingRun;

impl PendingRun {
  fn start() -> Self {
    PENDING_RUNS.fetch_add(1, Ordering::SeqCst);
    PendingRun
  }
}

impl Drop for PendingRun {
  fn drop(&mut self) {
    PENDING_RUNS.fetch_sub(1, Ordering::SeqCst);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;
  use tempfile::TempDir;

  /// Serializes tests that read `PENDING_RUNS`, which every test shares.
  static PENDING_RUNS_TESTS: Mutex<()> = Mutex::new(());

  /// Creates the app DB in `dir` and returns its path.
  fn test_db(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("treq.db");
    open(&path).init().unwrap();
    path
  }

  fn open(db_path: &Path) -> Database {
    Database::new(db_path.to_path_buf()).unwrap()
  }

  /// A script that appends a line to `runs.log` in `dir`, so tests can count runs.
  fn counting_script(dir: &TempDir, marker: &str) -> String {
    format!(
      "echo {} >> '{}'",
      marker,
      dir.path().join("runs.log").display()
    )
  }

  fn run_count(dir: &TempDir) -> usize {
    std::fs::read_to_string(dir.path().join("runs.log"))
      .map(|s| s.lines().count())
      .unwrap_or(0)
  }

  #[test]
  fn manual_run_runs_saved_script_and_records_result() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), &counting_script(&dir, "a"), false).unwrap();

    assert!(run_if_needed(&db, Trigger::Manual).unwrap());

    assert_eq!(run_count(&dir), 1);
    let status = get_status(&open(&db)).unwrap();
    assert!(status.last_run_at.is_some());
    assert_eq!(status.last_status.as_deref(), Some("passed"));
  }

  #[test]
  fn manual_run_reruns_unchanged_script() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), &counting_script(&dir, "a"), false).unwrap();
    run_if_needed(&db, Trigger::Manual).unwrap();

    assert!(run_if_needed(&db, Trigger::Manual).unwrap());
    assert_eq!(run_count(&dir), 2);
  }

  #[test]
  fn startup_skips_script_unless_always_run() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), &counting_script(&dir, "a"), false).unwrap();

    assert!(!run_if_needed(&db, Trigger::Startup).unwrap());
    assert_eq!(run_count(&dir), 0);
    assert_eq!(get_status(&open(&db)).unwrap().last_run_at, None);
  }

  #[test]
  fn always_run_runs_script_on_every_startup() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), &counting_script(&dir, "a"), true).unwrap();
    run_if_needed(&db, Trigger::Startup).unwrap();

    assert!(run_if_needed(&db, Trigger::Startup).unwrap());
    assert_eq!(run_count(&dir), 2);
  }

  /// Applies `script`, set to run at startup, as config sync applies a
  /// snapshot pulled from the account.
  fn pull_script(dir: &TempDir, script: &str) {
    use crate::core::config_sync::{app_source, Files, SETTINGS_FILE};
    let settings = serde_json::json!({ SCRIPT_KEY: script, ALWAYS_RUN_KEY: "true" });
    let files = Files::from([(SETTINGS_FILE.to_string(), settings.to_string().into_bytes())]);
    (app_source(dir.path().to_path_buf()).apply)(&files).unwrap();
  }

  #[test]
  fn startup_skips_a_synced_script_this_device_never_approved() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    pull_script(&dir, &counting_script(&dir, "synced"));

    assert!(!run_if_needed(&db, Trigger::Startup).unwrap());
    assert_eq!(run_count(&dir), 0);
    assert!(!get_status(&open(&db)).unwrap().approved);
  }

  #[test]
  fn startup_runs_a_synced_script_once_approved_until_it_changes() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    pull_script(&dir, &counting_script(&dir, "synced"));
    approve(&open(&db)).unwrap();
    assert!(get_status(&open(&db)).unwrap().approved);
    assert!(run_if_needed(&db, Trigger::Startup).unwrap());

    pull_script(&dir, &counting_script(&dir, "changed"));
    assert!(!run_if_needed(&db, Trigger::Startup).unwrap());
    assert_eq!(run_count(&dir), 1);
  }

  #[test]
  fn sync_never_carries_the_approval() {
    assert!(!crate::core::config_sync::synced_setting_keys().contains(&APPROVED_KEY.to_string()));
  }

  #[test]
  fn skips_blank_script() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), "  \n", true).unwrap();

    assert!(!run_if_needed(&db, Trigger::Manual).unwrap());
    assert_eq!(get_status(&open(&db)).unwrap().last_run_at, None);
  }

  #[test]
  fn records_failed_status() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), "exit 3", false).unwrap();

    assert!(run_if_needed(&db, Trigger::Manual).unwrap());
    let status = get_status(&open(&db)).unwrap();
    assert_eq!(status.last_status.as_deref(), Some("failed"));
  }

  #[test]
  fn stores_each_runs_output_as_log_records() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), "echo first; echo 'error: broke' 1>&2", false).unwrap();
    run_if_needed(&db, Trigger::Manual).unwrap();
    save(&open(&db), "echo second", false).unwrap();
    run_if_needed(&db, Trigger::Manual).unwrap();

    // Recorded only after the output drained, so no polling is needed.
    let records = query_logs(&db, &LogQuery::default()).unwrap();

    let lines: Vec<_> = records
      .iter()
      .map(|r| {
        (
          r.run_id,
          r.stream.as_str(),
          r.severity_text.as_str(),
          r.body.as_str(),
        )
      })
      .collect();
    assert_eq!(lines[0], (2, "stdout", "INFO", "second"));
    assert!(lines.contains(&(1, "stdout", "INFO", "first")));
    assert!(lines.contains(&(1, "stderr", "ERROR", "error: broke")));
    assert_eq!(lines.len(), 3);
  }

  #[test]
  fn waits_for_another_instance_holding_the_run_claim() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), &counting_script(&dir, "a"), false).unwrap();
    // Stands in for another Treq process that is mid-run on the same DB.
    let claim = FileLock::lock(claim_path(&db)).unwrap();

    // jj's lock logs each attempt, just before it waits for the claim.
    let trace = dir.path().join("trace.log");
    let log = Arc::new(std::fs::File::create(&trace).unwrap());
    let waiting = std::thread::spawn(move || {
      let _trace =
        tracing::subscriber::set_default(tracing_subscriber::fmt().with_writer(log).finish());
      run_if_needed(&db, Trigger::Manual)
    });
    let asked = crate::test_repo::wait_until(Duration::from_secs(5), || {
      std::fs::read_to_string(&trace)
        .is_ok_and(|t| t.contains("Attempting to lock") && t.contains("setup-script.lock"))
    });
    assert!(asked, "the run never asked for the claim");
    assert_eq!(run_count(&dir), 0);

    drop(claim);
    assert!(waiting.join().unwrap().unwrap());
    assert_eq!(run_count(&dir), 1);
  }

  #[test]
  fn skipping_startup_is_not_running_while_another_instance_runs() {
    let _serial = PENDING_RUNS_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), &counting_script(&dir, "a"), false).unwrap();
    // Stands in for another Treq process that is mid-run on the same DB.
    let claim = FileLock::lock(claim_path(&db)).unwrap();

    let startup = spawn_run(db.clone(), Trigger::Startup);
    // It skips without waiting for the claim, so it ends while that is held.
    assert!(crate::test_repo::wait_until(Duration::from_secs(5), || {
      startup.is_finished()
    }));
    assert!(!get_status(&open(&db)).unwrap().running);

    drop(claim);
    startup.join().unwrap();
    assert_eq!(run_count(&dir), 0);
  }

  #[test]
  fn running_tracks_spawned_runs_only() {
    let _serial = PENDING_RUNS_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), "echo hi", false).unwrap();
    assert!(!get_status(&open(&db)).unwrap().running);

    // The run cannot open its DB and records nothing, yet running still ends.
    spawn_run(dir.path().join("missing/treq.db"), Trigger::Manual)
      .join()
      .unwrap();
    assert!(!get_status(&open(&db)).unwrap().running);
  }

  #[test]
  fn get_status_returns_saved_settings() {
    let dir = TempDir::new().unwrap();
    let db = test_db(&dir);
    save(&open(&db), "echo hi", true).unwrap();

    let status = get_status(&open(&db)).unwrap();
    assert_eq!(status.script, "echo hi");
    assert!(status.always_run);
    assert_eq!(status.last_run_at, None);
  }
}
