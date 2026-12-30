use crate::lock_ext::LockExt;
use crate::result_ext::ResultExt;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::jj;

use super::workspaces::RemoteSyncStatus;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RepoStatus {
  pub has_changes: bool,
  pub has_conflicts: bool,
  pub remote_sync: RemoteSyncStatus,
  pub fetch_error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RepoBranch {
  pub current_branch: Option<String>,
  pub display_ref: String,
  pub is_detached: bool,
}

static REPO_COMMIT_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

/// Mutex shared with `commit_repo` and `commit_workspace` so jj commits for one repo path never run concurrently.
pub(crate) fn commit_lock_for_repo(repo_path: &str) -> Arc<Mutex<()>> {
  let locks = REPO_COMMIT_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
  let mut guard = locks.lock_or_recover();
  guard
    .entry(repo_path.to_string())
    .or_insert_with(|| Arc::new(Mutex::new(())))
    .clone()
}

/// Create a new commit on the home repo from the current jj working copy (colocated layout).
pub fn commit_repo(repo_path: &str, message: &str) -> Result<String, String> {
  let lock = commit_lock_for_repo(repo_path);
  let _guard = lock.lock_or_recover();
  let result =
    jj::jj_commit(repo_path, message).map_err(|e| format!("Failed to create commit: {}", e))?;
  jj::jj_drop_autosave_ancestors(repo_path).warn_on_err("jj drop autosave ancestors");
  Ok(result)
}

/// Returns the current checkout branch information for the home repo.
///
/// Imports colocated git refs into jj (same as [`list_repo_branches`]), then resolves the current
/// checkout strictly from the working copy state.
pub fn get_repo_current_branch(repo_path: &str) -> Result<RepoBranch, String> {
  jj::jj_util_import_git_refs(repo_path).map_err(|e| e.to_string())?;
  // A jj rewrite can leave Git HEAD detached at the default tip. Repair only that exact case.
  let _ = jj::repair_detached_home_head_at_default_branch(repo_path).map_err(|e| e.to_string())?;
  let resolved_branch = jj::resolve_home_repo_branch(repo_path).map_err(|e| e.to_string())?;
  let detached_head = read_detached_head_commit(repo_path)?;
  let is_detached = detached_head.is_some() || resolved_branch == "HEAD";

  let current_branch = if is_detached {
    None
  } else {
    Some(resolved_branch.clone())
  };

  let display_ref = if let Some(head) = detached_head {
    head
  } else if resolved_branch == "HEAD" {
    jj::jj_get_commit_id(repo_path, "@")
      .map_err(|e| e.to_string())?
      .chars()
      .take(12)
      .collect()
  } else {
    resolved_branch
  };

  Ok(RepoBranch {
    current_branch,
    display_ref,
    is_detached,
  })
}

/// Returns the repository default branch using jj's canonical resolver.
pub fn get_repo_default_branch(repo_path: &str) -> Result<String, String> {
  jj::get_default_branch(repo_path).map_err(|e| e.to_string())
}

fn read_detached_head_commit(repo_path: &str) -> Result<Option<String>, String> {
  let head_path = Path::new(repo_path).join(".git").join("HEAD");
  let content =
    fs::read_to_string(&head_path).map_err(|e| format!("Failed to read .git/HEAD: {e}"))?;
  let trimmed = content.trim();
  if trimmed.starts_with("ref: ") {
    return Ok(None);
  }
  let short: String = trimmed.chars().take(12).collect();
  if short.is_empty() {
    return Err("Failed to resolve detached HEAD commit".to_string());
  }
  Ok(Some(short))
}

/// Returns the current status of the repository, including a git fetch.
///
/// Performs `jj git fetch` first so that remote sync status reflects the
/// latest remote state. Fetch failures are captured in `fetch_error` and do
/// not prevent the rest of the status from being returned.
///
/// Also tracks remote bookmarks for all workspaces (best-effort, errors
/// are silently ignored).
pub fn repo_status(repo_path: &str) -> Result<RepoStatus, String> {
  // Step 1: fetch — capture error but continue
  let fetch_error = jj::jj_git_fetch(repo_path).err().map(|e| e.to_string());
  // Keep jj view aligned with colocated git state before status checks.
  jj::jj_util_import_git_refs(repo_path).warn_on_err("jj util import git refs");

  // Step 2: default branch for conflict/change checks
  let default_branch = get_repo_default_branch(repo_path).unwrap_or_else(|error| {
    tracing::warn!(%error, repo_path, "default branch lookup failed; using main");
    "main".to_string()
  });

  // Step 3: uncommitted changes
  let has_changes = jj::jj_get_changed_files(repo_path)
    .map(|files| files.iter().any(|file| !is_repo_noise_path(&file.path)))
    .unwrap_or(false);

  // Step 4: conflicts
  let has_conflicts = jj::get_conflicted_files(repo_path, Some(&default_branch))
    .map(|files| !files.is_empty())
    .unwrap_or(false);

  // Step 5: sync status for HEAD's branch. `@-` bookmarks can lag on the default-branch tip.
  let checked_out_branch = jj::resolve_home_repo_branch(repo_path)
    .ok()
    .filter(|branch| !branch.is_empty() && branch != "HEAD")
    .unwrap_or_else(|| default_branch.clone());

  let remote_sync = match jj::check_branch_exists(repo_path, &checked_out_branch) {
    Ok(status) if !status.remote_exists => RemoteSyncStatus::NotOnRemote,
    _ => match jj::jj_get_sync_status(repo_path, &checked_out_branch, false) {
      Ok((0, 0)) => RemoteSyncStatus::InSync,
      Ok((a, 0)) => RemoteSyncStatus::Ahead { count: a },
      Ok((0, b)) => RemoteSyncStatus::Behind { count: b },
      Ok((a, b)) => RemoteSyncStatus::Diverged {
        ahead: a,
        behind: b,
      },
      Err(_) => RemoteSyncStatus::NotOnRemote,
    },
  };

  Ok(RepoStatus {
    has_changes,
    has_conflicts,
    remote_sync,
    fetch_error,
  })
}

fn is_repo_noise_path(path: &str) -> bool {
  path == "node_modules"
    || path.starts_with("node_modules/")
    || path == ".treq"
    || path.starts_with(".treq/")
    || path == ".jj"
    || path.starts_with(".jj/")
    || path.starts_with(".jj")
}

/// Returns the list of local bookmarks (branches), after syncing colocated git into jj.
pub fn list_repo_branches(repo_path: &str) -> Result<Vec<jj::JjBranch>, String> {
  jj::jj_util_import_git_refs(repo_path).map_err(|e| e.to_string())?;
  jj::get_branches(repo_path).map_err(|e| e.to_string())
}

/// Fetches the repository's remotes, returning what the fetch reported.
pub fn fetch_repo(repo_path: &str) -> Result<String, String> {
  jj::jj_git_fetch(repo_path).map_err(|e| e.to_string())
}

/// Whether `branch` exists locally and on `origin`.
pub fn repo_branch_status(repo_path: &str, branch: &str) -> Result<jj::BranchStatus, String> {
  jj::check_branch_exists(repo_path, branch).map_err(|e| e.to_string())
}

/// Whether rebasing the home repo's `branch` onto `target_branch` would
/// likely conflict; `None` when that cannot be told.
pub fn dry_run_home_rebase(
  repo_path: &str,
  branch: &str,
  target_branch: &str,
) -> Option<jj::HomeRebaseDryRunResult> {
  jj::jj_dry_run_home_repo_rebase(repo_path, branch, target_branch).ok()
}

/// Rebases the home repo's `branch` onto `target_branch`.
pub fn rebase_home_branch(
  repo_path: &str,
  branch: &str,
  target_branch: &str,
) -> Result<jj::JjRebaseResult, String> {
  jj::jj_rebase_home_repo_branch(repo_path, branch, target_branch).map_err(|e| e.to_string())
}

/// Whether the user trusted the repo to run its workflows and scripts. Trust
/// is kept in the app database, never in the repo, which could ship a
/// `.treq/local.db` saying it is trusted.
pub fn is_repo_trusted(repo_path: &str) -> bool {
  let Some(db) = trust_db_path() else {
    return false;
  };
  // Read-write without create: a missing database trusts nothing.
  rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
    .and_then(|conn| {
      conn.query_row(
        "SELECT COUNT(*) FROM repo_trust WHERE repo_path = ?1 AND origin = ?2",
        trust_key(repo_path),
        |row| row.get::<_, i64>(0),
      )
    })
    .is_ok_and(|count| count > 0)
}

/// Records that the user trusts the repo, at its current path and origin.
pub fn trust_repo(repo_path: &str) -> Result<(), String> {
  let db = trust_db_path().ok_or("No app data directory to keep repository trust in")?;
  if let Some(dir) = db.parent() {
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
  }
  let conn = rusqlite::Connection::open(db).map_err(|e| format!("Failed to trust repo: {e}"))?;
  conn
    .busy_timeout(std::time::Duration::from_secs(5))
    .and_then(|()| {
      conn.execute(
        "CREATE TABLE IF NOT EXISTS repo_trust (
           repo_path TEXT NOT NULL,
           origin TEXT NOT NULL,
           trusted_at TEXT NOT NULL,
           PRIMARY KEY (repo_path, origin)
         )",
        [],
      )
    })
    .and_then(|_| {
      let [path, origin] = trust_key(repo_path);
      conn.execute(
        "INSERT OR REPLACE INTO repo_trust (repo_path, origin, trusted_at) VALUES (?1, ?2, ?3)",
        [path, origin, chrono::Utc::now().to_rfc3339()],
      )
    })
    .map(drop)
    .map_err(|e| format!("Failed to trust repo: {e}"))
}

/// The app database, or for a CLI started outside the app, the one the app
/// keeps in its default data directory.
fn trust_db_path() -> Option<std::path::PathBuf> {
  super::app_data_dir()
    .or_else(default_app_data_dir)
    .map(|dir| dir.join(super::APP_DB_FILE_NAME))
}

/// Tauri's `app_data_dir` for `com.treq`. Tests have none.
fn default_app_data_dir() -> Option<std::path::PathBuf> {
  if cfg!(test) {
    return None;
  }
  let home = || std::env::var_os("HOME").map(std::path::PathBuf::from);
  let base = if cfg!(target_os = "macos") {
    home()?.join("Library/Application Support")
  } else if cfg!(windows) {
    std::env::var_os("APPDATA")?.into()
  } else {
    std::env::var_os("XDG_DATA_HOME")
      .map(std::path::PathBuf::from)
      .filter(|dir| dir.is_absolute())
      .or_else(|| home().map(|home| home.join(".local/share")))?
  };
  Some(base.join("com.treq"))
}

/// The repo's canonical path, and a SHA-256 of its `origin` URL (which can
/// hold a token), empty without one: a different clone at the same path is
/// not trusted.
fn trust_key(repo_path: &str) -> [String; 2] {
  use sha2::Digest as _;
  let path = fs::canonicalize(repo_path).map_or_else(
    |_| repo_path.to_string(),
    |p| p.to_string_lossy().into_owned(),
  );
  let origin = gix::open(repo_path)
    .ok()
    .and_then(|repo| {
      let remote = repo.find_remote("origin").ok()?;
      let url = remote.url(gix::remote::Direction::Fetch)?.to_bstring();
      let digest = sha2::Sha256::digest(&url);
      Some(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    })
    .unwrap_or_default();
  [path, origin]
}

/// Switches the repository working copy to the given bookmark (branch).
pub fn switch_repo_branch(repo_path: &str, bookmark_name: &str) -> Result<String, String> {
  jj::jj_edit_bookmark(repo_path, bookmark_name).map_err(|e| e.to_string())
}

const SKIP_GITIGNORE_SUGGESTION_NAMES: &[&str] = &[".git", ".jj", ".treq", ".vscode"];

/// Suggests paths suitable for workspace symlinks / copy overlays.
///
/// Combines:
/// 1. Root-level entries that exist and are ignored by `.gitignore`
/// 2. Simple (non-glob) root patterns listed in `.gitignore`
///
/// Results are deduped and sorted. Internal treq/jj/git dirs are excluded.
pub fn list_gitignored_path_suggestions(repo_path: &str) -> Result<Vec<String>, String> {
  let repo = Path::new(repo_path);
  if !repo.exists() {
    return Ok(Vec::new());
  }

  let mut suggestions = std::collections::BTreeSet::new();

  for pattern in simple_gitignore_root_patterns(repo)? {
    suggestions.insert(pattern);
  }

  for name in list_ignored_root_entries(repo)? {
    suggestions.insert(name);
  }

  Ok(suggestions.into_iter().collect())
}

fn list_ignored_root_entries(repo: &Path) -> Result<Vec<String>, String> {
  let walker = ignore::WalkBuilder::new(repo)
    .max_depth(Some(1))
    .hidden(false)
    .git_ignore(true)
    .git_global(true)
    .git_exclude(true)
    .build();

  let all_entries: Vec<_> = fs::read_dir(repo)
    .map_err(|e| format!("Failed to read directory: {}", e))?
    .filter_map(|e| e.ok())
    .filter(|e| {
      e.file_name()
        .to_str()
        .map(|name| !SKIP_GITIGNORE_SUGGESTION_NAMES.contains(&name))
        .unwrap_or(false)
    })
    .map(|e| e.path())
    .collect();

  let non_ignored: std::collections::HashSet<_> = walker
    .filter_map(|e| e.ok())
    .map(|e| e.path().to_path_buf())
    .collect();

  let mut ignored = Vec::new();
  for entry_path in all_entries {
    if !non_ignored.contains(&entry_path) {
      if let Some(name) = entry_path.file_name().and_then(|n| n.to_str()) {
        ignored.push(name.to_string());
      }
    }
  }
  Ok(ignored)
}

fn simple_gitignore_root_patterns(repo: &Path) -> Result<Vec<String>, String> {
  let gitignore_path = repo.join(".gitignore");
  if !gitignore_path.exists() {
    return Ok(Vec::new());
  }
  let content =
    fs::read_to_string(&gitignore_path).map_err(|e| format!("Failed to read .gitignore: {}", e))?;

  let mut patterns = Vec::new();
  for line in content.lines() {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
      continue;
    }
    if line.contains('*') || line.contains('?') || line.contains('[') {
      continue;
    }
    let pattern = line.trim_start_matches('/').trim_end_matches('/');
    if pattern.is_empty() || pattern.contains("..") {
      continue;
    }
    // Only suggest single-segment root paths (e.g. node_modules, .venv).
    if pattern.contains('/') {
      continue;
    }
    if SKIP_GITIGNORE_SUGGESTION_NAMES.contains(&pattern) {
      continue;
    }
    patterns.push(pattern.to_string());
  }
  Ok(patterns)
}

#[cfg(test)]
mod gitignore_suggestion_tests {
  use super::*;
  use tempfile::TempDir;

  #[test]
  fn suggests_ignored_root_entries_and_gitignore_patterns() {
    let temp = TempDir::new().expect("temp dir");
    let repo = temp.path();
    // WalkBuilder git_ignore discovers ignores relative to a git root.
    fs::create_dir_all(repo.join(".git")).expect("mkdir .git");
    fs::write(
      repo.join(".gitignore"),
      "node_modules/\ntarget/\n*.log\nnested/cache/\n",
    )
    .expect("write gitignore");
    fs::create_dir_all(repo.join("node_modules")).expect("mkdir node_modules");
    fs::create_dir_all(repo.join("src")).expect("mkdir src");
    fs::write(repo.join("src/main.rs"), "fn main() {}\n").expect("write src");

    let suggestions =
      list_gitignored_path_suggestions(repo.to_str().unwrap()).expect("suggestions should succeed");
    assert!(
      suggestions.contains(&"node_modules".to_string()),
      "existing ignored dir should be suggested: {:?}",
      suggestions
    );
    assert!(
      suggestions.contains(&"target".to_string()),
      "gitignore pattern target/ should be suggested: {:?}",
      suggestions
    );
    assert!(
      !suggestions.iter().any(|s| s.contains('*')),
      "glob patterns must not be suggested"
    );
    assert!(
      !suggestions.iter().any(|s| s.contains('/')),
      "nested patterns must not be suggested"
    );
    assert!(!suggestions.contains(&"src".to_string()));
  }

  #[test]
  fn returns_empty_when_repo_missing() {
    let suggestions = list_gitignored_path_suggestions("/tmp/treq-does-not-exist-xyz")
      .expect("missing path should not error");
    assert!(suggestions.is_empty());
  }
}

#[cfg(test)]
mod trust_tests {
  use super::{is_repo_trusted, trust_repo};
  use crate::core::AppDataDirGuard;
  use crate::test_cli::git;
  use tempfile::TempDir;

  #[test]
  fn repo_shipping_a_trusted_local_db_is_not_trusted() {
    let app = TempDir::new().unwrap();
    let _app = AppDataDirGuard::set(app.path());
    let repo = TempDir::new().unwrap();
    let repo_path = repo.path().to_str().unwrap();
    // A `.treq/local.db` as a repository could commit it: one trust row.
    crate::local_db::list_supporting_repo_paths(repo_path).unwrap();
    rusqlite::Connection::open(crate::local_db::get_local_db_path(repo_path))
      .unwrap()
      .execute(
        "INSERT INTO repo_trust (id, trusted_at) VALUES (1, 'shipped')",
        [],
      )
      .unwrap();

    assert!(!is_repo_trusted(repo_path));
  }

  #[test]
  fn trust_repo_trusts_that_repo_at_its_origin_only() {
    let app = TempDir::new().unwrap();
    let _app = AppDataDirGuard::set(app.path());
    let (repo, other) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let repo_path = repo.path().to_str().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(
      repo.path(),
      &["remote", "add", "origin", "https://example.com/a.git"],
    );

    trust_repo(repo_path).unwrap();

    assert!(is_repo_trusted(repo_path));
    assert!(!is_repo_trusted(other.path().to_str().unwrap()));
    git(
      repo.path(),
      &["remote", "set-url", "origin", "https://example.com/b.git"],
    );
    assert!(!is_repo_trusted(repo_path));
  }
}
