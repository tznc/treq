//! Loads the scripts an event goes to and runs them.

use super::actions::TreqHost;
use super::events::{self, EventDef};
use super::loader::{self, Script};
use super::runtime::{self, Outcome};
use super::{queue, run_log, workspace_value};
use crate::core::feature_preview::{is_enabled_in_app_db, PreviewFeature};
use crate::lock_ext::LockExt;
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Mutex;

/// How far hooks can set each other off: an event from a hook's own action
/// is one deeper than the event the hook handled.
pub(super) const MAX_DEPTH: u32 = 3;

thread_local! {
  /// The depth of an event raised on this thread now. Above 0 only while an
  /// after hook, or a command it started, runs.
  static DEPTH: Cell<u32> = Cell::new(
    std::env::var(DEPTH_VAR).ok().and_then(|depth| depth.parse().ok()).unwrap_or_default(),
  );
}

/// Hands the depth to the commands a hook runs, so a `treq` among them counts on.
pub(super) const DEPTH_VAR: &str = "TREQ_HOOK_DEPTH";

pub(super) fn depth() -> u32 {
  DEPTH.get()
}

fn has_lua(dir: &std::path::Path) -> bool {
  std::fs::read_dir(dir).is_ok_and(|entries| {
    entries
      .flatten()
      .any(|entry| entry.path().extension().is_some_and(|ext| ext == "lua"))
  })
}

/// Whether an event in `repo` could reach a script. Cheap without hooks, so
/// callers check it before gathering a payload.
pub fn active(repo: &str) -> bool {
  (has_lua(&loader::repo_dir(repo)) || loader::user_dir().is_some_and(|dir| has_lua(&dir)))
    && is_enabled_in_app_db(PreviewFeature::LuaHooks)
}

/// Problems with before hooks, kept for the CLI to print. The app reads
/// them in the Logs tab, so it does not collect them.
static WARNINGS: Mutex<Option<Vec<String>>> = Mutex::new(None);

pub fn collect_warnings() {
  *WARNINGS.lock_or_recover() = Some(Vec::new());
}

pub fn take_warnings() -> Vec<String> {
  WARNINGS
    .lock_or_recover()
    .as_mut()
    .map(std::mem::take)
    .unwrap_or_default()
}

pub(super) fn warn(message: String) {
  if let Some(warnings) = WARNINGS.lock_or_recover().as_mut() {
    warnings.push(message);
  }
}

type Notice = Box<dyn Fn(&str) + Send + Sync>;

/// Tells the app that the hooks of a repository need approval.
static ON_UNAPPROVED: std::sync::OnceLock<Notice> = std::sync::OnceLock::new();

/// Sets what to do, once per version of a repository's hooks, when an event
/// finds them unapproved.
pub fn on_unapproved(notice: Notice) {
  if ON_UNAPPROVED.set(notice).is_err() {
    log::warn!("hooks: the approval notice was already set");
  }
}

/// Says once per process and version of the files that they need approval.
fn note_unapproved(repo: &str, digest: &str) {
  static NOTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
  let first = NOTED
    .lock_or_recover()
    .get_or_insert_default()
    .insert(format!("{repo}\0{digest}"));
  if first {
    let message =
      "Hooks in .treq/hooks are new or changed. They do not run until you approve them: \
                   review them in the Treq app or with `treq hooks approve`.";
    run_log::write(repo, "treq", "approval", "warning", message);
    warn(message.to_string());
    if let Some(notice) = ON_UNAPPROVED.get() {
      notice(repo);
    }
  }
}

/// The user's scripts, then the repository's when they are approved.
fn scripts(repo: &str) -> Vec<Script> {
  let mut scripts = loader::user_scripts().unwrap_or_else(|error| {
    log::warn!("hooks: {error}");
    Vec::new()
  });
  match loader::repo_hooks(repo) {
    Ok(hooks) if hooks.approved => scripts.extend(hooks.scripts),
    Ok(hooks) if hooks.scripts.is_empty() => {}
    Ok(hooks) => note_unapproved(repo, &hooks.digest),
    Err(error) => log::warn!("hooks: {error}"),
  }
  scripts
}

pub(super) fn with_common_fields(
  repo: &str,
  event: &EventDef,
  payload: Value,
  depth: u32,
) -> Map<String, Value> {
  let mut payload = match payload {
    Value::Object(map) => map,
    _ => Map::new(),
  };
  payload.insert("event".into(), json!(event.name));
  payload.insert("repo".into(), json!(repo));
  payload.insert(
    "origin".into(),
    json!(if depth > 0 { "hook" } else { "treq" }),
  );
  payload
}

/// Runs the before hooks of `event` and returns the fields they changed, or
/// why one stopped the operation. Call it before taking a repository lock.
pub fn before(repo: &str, event: &str, payload: Value) -> Result<Map<String, Value>, String> {
  let mut changes = Map::new();
  if !active(repo) {
    return Ok(changes);
  }
  let Some(event) = events::find(event).filter(|event| event.before) else {
    return Err(format!("'{event}' is not a before hook"));
  };
  let mut payload = with_common_fields(repo, event, payload, depth());
  for script in scripts(repo) {
    let host = Rc::new(TreqHost::new(repo, &script.name, event, &payload));
    if let Outcome::Stop(reason) = runtime::run(&script, event, &mut payload, &mut changes, host) {
      return Err(format!("Stopped by the hook {}: {reason}", script.name));
    }
  }
  Ok(changes)
}

/// Queues the after hooks of `event`.
pub fn after(repo: &str, event: &'static str, payload: Value) {
  let Some(depth) = queueable(repo, event) else {
    return;
  };
  let owned = repo.to_string();
  queue::push(
    repo,
    Box::new(move || run_after(&owned, event, payload, depth)),
  );
}

/// The depth to run the after hooks of `event` at. None when none can run.
fn queueable(repo: &str, event: &str) -> Option<u32> {
  if !active(repo) {
    return None;
  }
  let depth = depth();
  if depth > MAX_DEPTH {
    let message = format!("skipped: hooks set each other off more than {MAX_DEPTH} times");
    run_log::write(repo, "treq", event, "warning", &message);
    return None;
  }
  Some(depth)
}

fn run_after(repo: &str, event: &'static str, payload: Value, depth: u32) {
  let Some(event) = events::find(event) else {
    log::error!("hooks: there is no event '{event}'");
    return;
  };
  let mut payload = with_common_fields(repo, event, payload, depth);
  DEPTH.set(depth + 1);
  for script in scripts(repo) {
    let host = Rc::new(TreqHost::new(repo, &script.name, event, &payload));
    runtime::run(&script, event, &mut payload, &mut Map::new(), host);
  }
  DEPTH.set(0);
}

/// Queues what follows a workspace's commits moving: `event` with whether it
/// left conflicts, and `workspace.conflicted` when the workspace just became
/// conflicted. Conflicts are read on the queue, not in the operation.
pub fn after_moved(repo: &str, event: Option<&'static str>, workspace_id: i64) {
  let Some(depth) = queueable(repo, event.unwrap_or("workspace.conflicted")) else {
    return;
  };
  let owned = repo.to_string();
  queue::push(
    repo,
    Box::new(move || {
      let workspace = match crate::local_db::get_workspace_by_id(&owned, workspace_id) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return,
        Err(error) => {
          log::warn!("hooks: reading workspace {workspace_id}: {error}");
          return;
        }
      };
      let path = crate::auto_rebase::get_full_workspace_path(&workspace);
      let files = crate::jj::get_conflicted_files(&path, workspace.target_branch.as_deref())
        .unwrap_or_default();
      let value = workspace_value(&workspace);
      if let Some(event) = event {
        let payload = json!({ "workspace": value, "conflicts": !files.is_empty() });
        run_after(&owned, event, payload, depth);
      }
      match crate::local_db::mark_hook_conflict(&owned, workspace_id, !files.is_empty()) {
        Ok(true) => {
          let payload = json!({ "workspace": value, "files": files });
          run_after(&owned, "workspace.conflicted", payload, depth);
        }
        Ok(false) => {}
        Err(error) => log::warn!("hooks: {error}"),
      }
    }),
  );
}

/// The commit `branch` is at, for [`rebased`]. None when no hook could run.
pub fn branch_tip(repo: &str, path: &str, branch: &str) -> Option<String> {
  active(repo)
    .then(|| crate::jj::jj_get_commit_id(path, branch).ok())
    .flatten()
}

/// Raises `workspace.rebased` when the rebase moved the branch off `was`,
/// since most rebases of an up to date stack change nothing.
pub fn rebased(
  repo: &str,
  path: &str,
  workspace: &crate::local_db::Workspace,
  was: Option<String>,
) {
  let Some(was) = was else {
    return;
  };
  if branch_tip(repo, path, &workspace.branch_name).is_some_and(|now| now != was) {
    after_moved(repo, Some("workspace.rebased"), workspace.id);
  }
}

/// Waits for every queued after hook. A command calls it before it exits.
pub fn drain() {
  queue::drain();
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::core::checks_logs::{query_logs, LogQuery};
  use tempfile::TempDir;

  /// A repository with approved hooks, and an app data dir of its own.
  struct Fixture {
    _dir: TempDir,
    repo: String,
    _guard: crate::core::AppDataDirGuard,
  }

  fn write(dir: &std::path::Path, name: &str, source: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), source).unwrap();
  }

  fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = TempDir::new().unwrap();
    let guard = crate::core::AppDataDirGuard::set(&dir.path().join("data"));
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    let repo = dir.path().join("repo").to_string_lossy().into_owned();
    for (name, source) in files {
      write(&loader::repo_dir(&repo), name, source);
    }
    let fixture = Fixture {
      _dir: dir,
      repo,
      _guard: guard,
    };
    fixture.approve();
    fixture
  }

  impl Fixture {
    fn approve(&self) {
      let hooks = loader::repo_hooks(&self.repo).unwrap();
      if !hooks.scripts.is_empty() {
        loader::approve(&self.repo, &hooks.digest).unwrap();
      }
    }

    fn logs(&self) -> Vec<String> {
      query_logs(&self.repo, 0, run_log::JOB_ID, &LogQuery::default())
        .unwrap()
        .into_iter()
        .map(|line| format!("{}: {}", line.step_name, line.body))
        .collect()
    }

    fn stored(&self, key: &str) -> Option<String> {
      crate::local_db::hook_store_get(&self.repo, key).unwrap()
    }
  }

  const TAG: &str =
    r#"treq.on("commit.creating", function(e) return { message = e.message .. "+repo" } end)"#;

  #[test]
  fn nothing_runs_without_hook_files() {
    let f = fixture(&[]);
    assert!(!active(&f.repo));
    let changes = before(&f.repo, "commit.creating", json!({ "message": "m" })).unwrap();
    assert!(changes.is_empty());
  }

  #[test]
  fn user_hooks_run_before_repository_hooks() {
    let f = fixture(&[("a.lua", TAG)]);
    write(
      &loader::user_dir().unwrap(),
      "z.lua",
      r#"treq.on("commit.creating", function(e) return { message = e.message .. "+user" } end)"#,
    );
    let changes = before(&f.repo, "commit.creating", json!({ "message": "m" })).unwrap();
    assert_eq!(changes["message"], "m+user+repo");
  }

  #[test]
  fn changed_repo_hooks_wait_for_approval_while_user_hooks_run() {
    let f = fixture(&[("a.lua", TAG)]);
    write(
      &loader::repo_dir(&f.repo),
      "a.lua",
      &format!("{TAG}\n-- edited"),
    );
    let changes = before(&f.repo, "commit.creating", json!({ "message": "m" })).unwrap();
    assert!(changes.is_empty());
    assert!(f.logs().iter().any(|l| l.contains("until you approve")));
    f.approve();
    let changes = before(&f.repo, "commit.creating", json!({ "message": "m" })).unwrap();
    assert_eq!(changes["message"], "m+repo");
  }

  #[test]
  fn hooks_stay_off_with_the_preview_off() {
    let f = fixture(&[("a.lua", TAG)]);
    let db = crate::db::Database::new(crate::core::resolve_app_db_path("")).unwrap();
    db.init().unwrap();
    db.set_setting(&PreviewFeature::LuaHooks.setting_key(), "false")
      .unwrap();
    assert!(!active(&f.repo));
  }

  #[test]
  fn a_veto_names_the_hook_that_stopped_it() {
    let f = fixture(&[(
      "guard.lua",
      r#"treq.on("push.starting", function(e) treq.veto("not on Friday") end)"#,
    )]);
    let error = before(&f.repo, "push.starting", json!({ "branch": "x" })).unwrap_err();
    assert_eq!(error, "Stopped by the hook guard.lua: not on Friday");
  }

  /// The queue thread reads the app data dir from the environment, not this
  /// thread's test override, so these use repository hooks alone.
  #[test]
  fn after_hooks_run_in_order_and_keep_state() {
    let f = fixture(&[(
      "count.lua",
      r#"treq.on("commit.created", function(e)
        treq.store.set("seen", (treq.store.get("seen") or "") .. e.message .. e.origin .. ";")
      end)"#,
    )]);
    for message in ["a", "b", "c"] {
      after(&f.repo, "commit.created", json!({ "message": message }));
    }
    drain();
    assert_eq!(f.stored("seen").as_deref(), Some(r#""atreq;btreq;ctreq;""#));
  }

  #[test]
  fn hooks_that_set_each_other_off_stop_at_the_depth_limit() {
    let f = fixture(&[(
      "loop.lua",
      r#"treq.on("commit.created", function(e)
        treq.store.set("runs", (treq.store.get("runs") or 0) + 1)
      end)"#,
    )]);
    for depth in 0..=MAX_DEPTH + 1 {
      DEPTH.set(depth);
      after(&f.repo, "commit.created", json!({}));
    }
    DEPTH.set(0);
    drain();
    assert_eq!(f.stored("runs").as_deref(), Some("4"));
    assert!(f.logs().iter().any(|l| l.contains("set each other off")));
  }

  #[test]
  fn guards_still_run_at_the_depth_limit() {
    let f = fixture(&[(
      "guard.lua",
      r#"treq.on("push.starting", function() treq.veto("no") end)"#,
    )]);
    DEPTH.set(MAX_DEPTH + 1);
    let result = before(&f.repo, "push.starting", json!({}));
    DEPTH.set(0);
    result.unwrap_err();
  }

  #[test]
  fn commands_a_hook_runs_know_how_deep_they_are() {
    let f = fixture(&[(
      "exec.lua",
      r#"treq.on("commit.created", function()
        treq.store.set("depth", treq.exec("printf %s $TREQ_HOOK_DEPTH").stdout)
      end)"#,
    )]);
    after(&f.repo, "commit.created", json!({}));
    drain();
    assert_eq!(f.stored("depth").as_deref(), Some(r#""1\n""#));
  }

  #[test]
  fn an_after_hook_that_fails_only_logs() {
    let f = fixture(&[
      (
        "a.lua",
        r#"treq.on("commit.created", function() error("boom") end)"#,
      ),
      (
        "b.lua",
        r#"treq.on("commit.created", function() treq.store.set("b", true) end)"#,
      ),
    ]);
    after(&f.repo, "commit.created", json!({}));
    drain();
    assert_eq!(f.stored("b").as_deref(), Some("true"));
    assert!(f
      .logs()
      .iter()
      .any(|l| l.starts_with("a.lua: commit.created: failed:") && l.contains("boom")));
  }
}
