use crate::result_ext::ResultExt;
use std::path::Path;

use crate::auto_rebase;
use crate::core::rebase_guard::FetchOnce;
use crate::core::workspaces;
use crate::db::Database;
use crate::jj;
use crate::local_db;

fn full_workspace_path(repo_path: &str, workspace_path: &str) -> String {
  if workspace_path.starts_with('/') {
    workspace_path.to_string()
  } else {
    Path::new(repo_path)
      .join(".treq")
      .join("workspaces")
      .join(workspace_path)
      .to_string_lossy()
      .to_string()
  }
}

/// Try to recover the workspace's branch name by reading the workspace's git state,
/// then run the rebase if recovery succeeds. Returns true if a rebase was performed.
fn try_recover_workspace_branch_name(
  repo_path: &str,
  workspace_id: i64,
  stored_branch: &str,
  workspace_full_path: &str,
  conflict_style: &str,
  fetch: &FetchOnce,
) -> Result<bool, String> {
  // Import the workspace's own git state so jj-lib can see refs from its .git dir.
  let candidate =
    match jj::classify_workspace_bookmark_with_import(workspace_full_path, stored_branch) {
      Ok(jj::WorkspaceBookmarkState::Healthy | jj::WorkspaceBookmarkState::Conflicted) => {
        // Branch visible after git import — DB name was fine; proceed with stored name.
        stored_branch.to_string()
      }
      _ => {
        // Still missing after workspace-scoped import. No recovery possible.
        return Ok(false);
      }
    };

  if candidate != stored_branch {
    local_db::update_workspace_branch_name(repo_path, workspace_id, &candidate)
      .map_err(|e| format!("Failed to update workspace branch name: {}", e))?;
  }

  let result = auto_rebase::rebase_single_workspace_with_fetch(
    repo_path,
    workspace_id,
    "main",
    false,
    conflict_style,
    fetch,
  )?;
  Ok(result.is_some())
}

pub fn ensure_workspace_rebased(
  repo_path: &str,
  workspace_id: i64,
  conflict_style: &str,
) -> Result<bool, String> {
  ensure_rebased(
    repo_path,
    workspace_id,
    conflict_style,
    &FetchOnce::default(),
  )
}

/// [`ensure_workspace_rebased`], syncing the target through `fetch`.
fn ensure_rebased(
  repo_path: &str,
  workspace_id: i64,
  conflict_style: &str,
  fetch: &FetchOnce,
) -> Result<bool, String> {
  let workspace = local_db::get_workspace_by_id(repo_path, workspace_id)?
    .ok_or_else(|| format!("Workspace {} not found", workspace_id))?;

  let target_branch = workspace
    .target_branch
    .clone()
    .unwrap_or_else(|| "main".to_string());

  if workspace.branch_name == target_branch {
    return Ok(false);
  }

  // Classify bookmark state before revset work — revsets fail for conflicted or missing bookmarks.
  match jj::classify_workspace_bookmark(repo_path, &workspace.branch_name)
    .map_err(|e| format!("Failed to classify workspace bookmark: {}", e))?
  {
    jj::WorkspaceBookmarkState::Missing => {
      // Recover real branch name from workspace .git/HEAD when DB has sanitized dir form (dashes vs slashes).
      let workspace_full_path = full_workspace_path(repo_path, &workspace.workspace_path);
      let recovered = try_recover_workspace_branch_name(
        repo_path,
        workspace_id,
        &workspace.branch_name,
        &workspace_full_path,
        conflict_style,
        fetch,
      )?;
      if recovered {
        return Ok(true);
      }
      return Err(format!(
        "Workspace bookmark '{}' not found in repo — skipping auto-rebase. \
                 The workspace's stored bookmark name may be out of sync with jj state.",
        workspace.branch_name
      ));
    }
    jj::WorkspaceBookmarkState::Conflicted => {
      // rebase_single_workspace(force=true) resolves bookmark conflicts before any revset.
      let result = auto_rebase::rebase_single_workspace_with_fetch(
        repo_path,
        workspace_id,
        "main",
        true,
        conflict_style,
        fetch,
      )?;
      return Ok(result.is_some());
    }
    jj::WorkspaceBookmarkState::Healthy => {}
  }

  let workspace_full_path = full_workspace_path(repo_path, &workspace.workspace_path);
  let is_descendant = match jj::jj_workspace_parent_descends_from_target(
    &workspace_full_path,
    &workspace.branch_name,
    &target_branch,
  ) {
    Ok(value) => value,
    Err(jj::JjError::IoError(message))
      if message.contains("could not be resolved")
        || message.contains("did not resolve to a commit") =>
    {
      return Ok(false);
    }
    Err(err) => return Err(format!("Failed to check workspace ancestry: {}", err)),
  };

  if is_descendant {
    return Ok(false);
  }

  let result = auto_rebase::rebase_single_workspace_with_fetch(
    repo_path,
    workspace_id,
    "main",
    false,
    conflict_style,
    fetch,
  )?;
  Ok(result.is_some())
}

/// Why [`init`] could not set up a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitError {
  /// The folder at this path has no `.git` (or `.jj`) to open.
  NotGitRepository(String),
  /// Creating the local database or `.treq` directories failed.
  Setup(String),
}

impl std::fmt::Display for InitError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::NotGitRepository(path) => write!(
        f,
        "{path} is not a Git repository. Open a folder that contains a .git directory."
      ),
      Self::Setup(message) => f.write_str(message),
    }
  }
}

impl std::error::Error for InitError {}

impl From<String> for InitError {
  fn from(message: String) -> Self {
    Self::Setup(message)
  }
}

impl From<InitError> for String {
  fn from(error: InitError) -> Self {
    error.to_string()
  }
}

/// Whether `path` is a Git or jj repository [`init`] accepts.
pub fn is_repository(path: &str) -> bool {
  Path::new(path).join(".git").exists() || jj::is_jj_workspace(path)
}

/// Makes `path` a Git repository, as `git init` does.
pub fn init_git_repository(path: &str) -> Result<(), String> {
  gix::init(path)
    .map(drop)
    .map_err(|e| format!("Failed to initialize a Git repository: {e}"))
}

/// Initializes a repository for use with Treq.
///
/// Sets up both the local database (per-repo) and ensures JJ is initialized.
/// Creates the .treq/workspaces directory if it doesn't exist.
///
/// # Arguments
/// * `repo_path` - Path to the repository root
///
/// # Returns
/// Returns true if successful or already initialized, false if JJ initialization failed.
/// Fails with [`InitError::NotGitRepository`], before writing anything, when the
/// folder is not a Git (or jj) repository.
pub fn init(repo_path: &str) -> Result<bool, InitError> {
  match init_repo_state(repo_path)? {
    Some(conflict_style) => {
      rebase_workspaces(repo_path, &conflict_style, &FetchOnce::default());
      Ok(true)
    }
    None => Ok(false),
  }
}

/// [`init`], with the rebase of every workspace left to a background thread:
/// the caller gets the repository as soon as it is usable, and a workspace
/// that is behind its target is rebased while the window already draws it.
pub fn init_deferring_rebase(repo_path: &str) -> Result<bool, InitError> {
  let Some(conflict_style) = init_repo_state(repo_path)? else {
    return Ok(false);
  };
  let repo_path = repo_path.to_string();
  std::thread::spawn(move || {
    // Without workspaces the fetch's git import would only pre-empt the home reconcile.
    let has_workspaces = local_db::get_workspaces(&repo_path).is_ok_and(|w| !w.is_empty());
    if has_workspaces {
      sync_with_remote(&repo_path, &conflict_style).warn_on_err("sync with remote");
    }
    prune_operation_log_daily(&repo_path);
  });
  Ok(true)
}

/// Fetches origin, fast-forwards each trunk target (one no workspace is on)
/// to its remote, then rebases the workspaces behind their targets. The
/// rebase pass alone compares against local targets, which only this moves.
/// Errs with the fetch error after rebasing onto the local targets.
pub fn sync_with_remote(repo_path: &str, conflict_style: &str) -> Result<(), String> {
  let _syncing = crate::core::remote_sync::start(repo_path);
  let workspaces = local_db::get_workspaces(repo_path)?;
  let fetched = jj::jj_git_fetch(repo_path).map_err(|e| e.to_string());
  if fetched.is_ok() {
    let branches: std::collections::HashSet<&str> =
      workspaces.iter().map(|w| w.branch_name.as_str()).collect();
    let targets: std::collections::BTreeSet<&str> = workspaces
      .iter()
      .map(|w| w.target_branch.as_deref().unwrap_or("main"))
      .filter(|target| !branches.contains(target))
      .collect();
    for target in targets {
      crate::core::rebase_guard::fast_forward_target(repo_path, target);
    }
  }
  // The rebases reuse this fetch instead of fetching again per workspace.
  let fetch = FetchOnce::fetched(fetched.as_ref().err().cloned());
  rebase_workspaces(repo_path, conflict_style, &fetch);
  fetched.map(drop)
}

/// Everything [`init`] does but the rebase pass. The conflict marker style
/// the pass needs, or `None` when jj could not be initialized.
fn init_repo_state(repo_path: &str) -> Result<Option<String>, InitError> {
  if !is_repository(repo_path) {
    return Err(InitError::NotGitRepository(repo_path.to_string()));
  }

  let db_path = local_db::init_local_db(repo_path)?;
  let db = Database::new(db_path).map_err(|e| format!("Failed to open database: {}", e))?;
  db.init()
    .map_err(|e| format!("Failed to initialize database: {}", e))?;

  let workspaces_dir = Path::new(repo_path).join(".treq").join("workspaces");
  std::fs::create_dir_all(&workspaces_dir)
    .map_err(|e| format!("Failed to create workspaces directory: {}", e))?;

  match jj::ensure_jj_initialized(&db, repo_path) {
    Ok(_already_initialized) => {
      workspaces::sync_workspaces(repo_path).warn_on_err("sync workspaces");
      Ok(Some(super::resolve_conflict_marker_style_from_db(&db)))
    }
    Err(_) => Ok(None),
  }
}

/// Operation id of each repo at the end of its last clean rebase pass. While
/// the op head is unchanged no bookmark or workspace moved (both live in the
/// view), so the next pass has nothing to find and is skipped. Per process:
/// a fresh launch always runs one pass.
static LAST_REBASE_PASS: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> =
  std::sync::Mutex::new(None);

fn last_rebase_pass(repo_path: &str) -> Option<String> {
  let guard = LAST_REBASE_PASS.lock().ok()?;
  guard.as_ref()?.get(repo_path).cloned()
}

fn record_rebase_pass(repo_path: &str, operation_id: String) {
  if let Ok(mut guard) = LAST_REBASE_PASS.lock() {
    guard
      .get_or_insert_with(Default::default)
      .insert(repo_path.to_string(), operation_id);
  }
}

/// Rebases each workspace that is behind its target branch, all syncing
/// their targets through `fetch`.
///
/// One repo load classifies every workspace; only those not provably in sync
/// go through [`ensure_workspace_rebased`], which loads per workspace.
fn rebase_workspaces(repo_path: &str, conflict_style: &str, fetch: &FetchOnce) {
  let Ok(all_workspaces) = local_db::get_workspaces(repo_path) else {
    return;
  };
  // No workspaces: a git import here would pre-empt the home repo's reconcile of a git-only commit.
  if all_workspaces.is_empty() {
    return;
  }
  // Refs git moved outside jj must be visible to the checks below and to the skip's op head.
  jj::import_git_refs(repo_path).warn_on_err("import git refs before the rebase pass");
  // Cheap check first: with the op head unchanged since the last clean pass, nothing is behind.
  if let (Some(last), Ok(current)) = (
    last_rebase_pass(repo_path),
    jj::current_operation_id(repo_path),
  ) {
    if last == current {
      return;
    }
  }
  let pairs: Vec<(&str, &str)> = all_workspaces
    .iter()
    .map(|workspace| {
      (
        workspace.branch_name.as_str(),
        workspace.target_branch.as_deref().unwrap_or("main"),
      )
    })
    .collect();
  let snapshot = jj::rebase_snapshot(repo_path, &pairs).ok();

  let mut clean = true;
  for (index, workspace) in all_workspaces.iter().enumerate() {
    if snapshot.as_ref().is_some_and(|s| s.is_in_sync(index)) {
      continue;
    }
    if let Err(err) = ensure_rebased(repo_path, workspace.id, conflict_style, fetch) {
      clean = false;
      tracing::warn!(
        "Init rebase warning: workspace '{}' ({}) failed: {}",
        workspace.workspace_name,
        workspace.id,
        err
      );
    }
  }
  if clean {
    if let Ok(operation_id) = jj::current_operation_id(repo_path) {
      record_rebase_pass(repo_path, operation_id);
    }
  }
}

const PRUNE_STAMP: &str = "op-prune-stamp";
const PRUNE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

static PRUNING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Prunes the jj operation log of `repo_path` when the last attempt, across
/// windows and launches, is more than a day old. Runs on the caller's
/// (background) thread; a failure only logs, and the stamp is written first so
/// a failing repo is retried tomorrow rather than on every launch.
fn prune_operation_log_daily(repo_path: &str) {
  let stamp = Path::new(repo_path).join(".treq").join(PRUNE_STAMP);
  let recent = std::fs::metadata(&stamp)
    .and_then(|m| m.modified())
    .ok()
    .and_then(|modified| modified.elapsed().ok())
    .is_some_and(|age| age < PRUNE_INTERVAL);
  if recent {
    return;
  }
  {
    let Ok(mut running) = PRUNING.lock() else {
      return;
    };
    if running.iter().any(|path| path == repo_path) {
      return;
    }
    running.push(repo_path.to_string());
  }
  std::fs::write(&stamp, b"").warn_on_err("write op prune stamp");
  let cutoff = std::time::SystemTime::now() - jj::oplog::OPERATION_RETENTION;
  match jj::oplog::prune_operation_log(repo_path, cutoff, jj::oplog::MIN_PRUNABLE_OPERATIONS) {
    Ok(outcome) => tracing::info!("jj operation log prune for {repo_path}: {outcome:?}"),
    Err(err) => tracing::warn!("jj operation log prune for {repo_path} failed: {err}"),
  }
  if let Ok(mut running) = PRUNING.lock() {
    running.retain(|path| path != repo_path);
  }
}
