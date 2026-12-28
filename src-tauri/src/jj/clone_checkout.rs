//! Checks a new workspace out by cloning the files its commit shares with the
//! home working copy, so they take no extra disk until either side changes.
//!
//! jj records each checked-out file's size and mtime in `tree_state`, and
//! trusts a file that still matches. A home file that matches its record holds
//! what the home tree says, so it is cloned with its record when the target
//! tree has the same value there. jj then writes every other file as usual.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use jj_lib::protos::local_working_copy::{FileState, TreeState};
use prost::Message as _;

use super::*;

/// Clones one file to a path that doesn't exist yet, keeping its mtime.
pub type CloneFile<'a> = dyn Fn(&Path, &Path) -> std::io::Result<()> + Sync + 'a;

/// The most threads that clone at once.
const MAX_WORKERS: usize = 8;

pub(super) fn check_out_cloning(
  mut workspace: Workspace,
  settings: &UserSettings,
  home: &Path,
  operation: OperationId,
  commit: &Commit,
  clone: &CloneFile<'_>,
) -> Result<(), JjError> {
  let root = workspace.workspace_root().to_path_buf();
  let donors = workspace
    .working_copy()
    .sparse_patterns()
    .map_err(|e| e.to_string())
    .and_then(|paths| donor_files(home, commit, &PrefixMatcher::new(paths)))
    .unwrap_or_else(|error| {
      tracing::warn!(%error, "not cloning files from the home working copy");
      HashMap::new()
    });
  if donors.is_empty() {
    return block_on(workspace.check_out(operation, None, commit))
      .map(|_| ())
      .map_err(|e| checkout_error(&e));
  }

  // Lists every path the checkout wants, sparse patterns applied, all marked unread.
  let mut locked = workspace
    .start_working_copy_mutation()
    .map_err(|e| checkout_error(&e))?;
  block_on(locked.locked_wc().reset(commit)).map_err(|e| checkout_error(&e))?;
  block_on(locked.finish(operation.clone())).map_err(|e| checkout_error(&e))?;

  let (mut state, _) = read_tree_state(&root).map_err(|e| checkout_error(&e))?;
  clone_donors(home, &root, &mut state, &donors, clone);
  fs::write(tree_state_path(&root), state.encode_to_vec()).map_err(|e| checkout_error(&e))?;

  // Loaded again for the new records: files missing from disk count as deleted, so the checkout writes them.
  let mut workspace = Workspace::load(
    settings,
    &root,
    &StoreFactories::default(),
    &default_working_copy_factories(),
  )
  .map_err(|e| checkout_error(&e))?;
  let repo = block_on(workspace.repo_loader().load_at_head()).map_err(|e| checkout_error(&e))?;
  let commit = repo
    .store()
    .get_commit(commit.id())
    .map_err(|e| checkout_error(&e))?;
  let mut locked = workspace
    .start_working_copy_mutation()
    .map_err(|e| checkout_error(&e))?;
  let options = snapshot_options_for_all_paths(&root.to_string_lossy(), &NothingMatcher);
  block_on(locked.locked_wc().snapshot(&options)).map_err(|e| checkout_error(&e))?;
  block_on(locked.locked_wc().check_out(&commit)).map_err(|e| checkout_error(&e))?;
  block_on(locked.finish(operation)).map_err(|e| checkout_error(&e))
}

/// The home files whose record is settled and whose content `commit` shares.
/// Only `wanted` paths are compared, so the result says nothing of the others.
fn donor_files(
  home: &Path,
  commit: &Commit,
  wanted: &PrefixMatcher,
) -> Result<HashMap<String, FileState>, String> {
  let (state, saved_at) = read_tree_state(home)?;
  let target = commit.tree();
  // A conflicted file's text depends on its markers, not only on the tree.
  let [home_tree] = state.tree_ids.as_slice() else {
    return Ok(HashMap::new());
  };
  if !target.tree_ids().is_resolved() {
    return Ok(HashMap::new());
  }
  let home_tree = MergedTree::resolved(commit.store().clone(), TreeId::new(home_tree.clone()));
  let differing: HashSet<RepoPathBuf> = block_on(
    home_tree
      .diff_stream(&target, wanted)
      .map(|entry| entry.values.map(|_| entry.path))
      .try_collect(),
  )
  .map_err(|e| e.to_string())?;
  let differing: HashSet<&str> = differing
    .iter()
    .map(|path| path.as_internal_file_string())
    .collect();
  Ok(
    state
      .file_states
      .into_iter()
      .filter(|entry| !differing.contains(entry.path.as_str()))
      .filter_map(|entry| Some((entry.path, entry.state?)))
      // As in jj: a file written while the records were saved may have changed since.
      .filter(|(_, file)| file.mtime_millis_since_epoch < saved_at)
      .collect(),
  )
}

/// Clones each donor `state` lists and gives it the donor's record.
fn clone_donors(
  home: &Path,
  root: &Path,
  state: &mut TreeState,
  donors: &HashMap<String, FileState>,
  clone: &CloneFile<'_>,
) {
  let stop = AtomicBool::new(false);
  let workers = std::thread::available_parallelism()
    .map_or(1, |n| n.get())
    .min(MAX_WORKERS);
  let chunk = state.file_states.len().div_ceil(workers).max(1);
  std::thread::scope(|scope| {
    for entries in state.file_states.chunks_mut(chunk) {
      let stop = &stop;
      scope.spawn(move || {
        for entry in entries {
          if stop.load(Ordering::Relaxed) {
            return;
          }
          let Some(donor) = donors.get(&entry.path) else {
            continue;
          };
          match clone_donor(home, root, &entry.path, donor, clone) {
            Ok(true) => entry.state = Some(*donor),
            Ok(false) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            // The disk can't clone, so the next file would fail too.
            Err(error) => {
              tracing::warn!(%error, path = %entry.path, "stopped cloning files");
              stop.store(true, Ordering::Relaxed);
            }
          }
        }
      });
    }
  });
}

/// Clones one file, unless it no longer matches its record.
fn clone_donor(
  home: &Path,
  root: &Path,
  path: &str,
  donor: &FileState,
  clone: &CloneFile<'_>,
) -> std::io::Result<bool> {
  let path = RepoPathBuf::from_internal_string(path).map_err(std::io::Error::other)?;
  let from = path.to_fs_path(home).map_err(std::io::Error::other)?;
  let to = path.to_fs_path(root).map_err(std::io::Error::other)?;
  if !matches_record(&from, donor)? {
    return Ok(false);
  }
  if let Some(parent) = to.parent() {
    fs::create_dir_all(parent)?;
  }
  // Checked again after: an edit during the clone may have reached the copy.
  let cloned = clone(&from, &to)
    .and_then(|()| Ok(matches_record(&from, donor)? && matches_record(&to, donor)?));
  if !matches!(cloned, Ok(true)) && to.symlink_metadata().is_ok() {
    fs::remove_file(&to)?;
  }
  cloned
}

fn matches_record(path: &Path, record: &FileState) -> std::io::Result<bool> {
  let metadata = path.symlink_metadata()?;
  Ok(
    metadata.is_file()
      && metadata.len() == record.size
      && modified_millis(&metadata)? == record.mtime_millis_since_epoch,
  )
}

/// Milliseconds since the epoch, rounded as jj does.
fn modified_millis(metadata: &fs::Metadata) -> std::io::Result<i64> {
  let since = metadata
    .modified()?
    .duration_since(std::time::UNIX_EPOCH)
    .map_err(std::io::Error::other)?;
  i64::try_from(since.as_millis()).map_err(std::io::Error::other)
}

fn tree_state_path(root: &Path) -> PathBuf {
  root.join(".jj").join("working_copy").join("tree_state")
}

/// The working copy's records and when jj saved them.
fn read_tree_state(root: &Path) -> Result<(TreeState, i64), String> {
  let path = tree_state_path(root);
  // The time first: a save in between then only makes records look too new.
  let saved_at = fs::metadata(&path)
    .and_then(|metadata| modified_millis(&metadata))
    .map_err(|e| format!("{}: {e}", path.display()))?;
  let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
  let state = TreeState::decode(&*bytes).map_err(|e| format!("{}: {e}", path.display()))?;
  Ok((state, saved_at))
}

fn checkout_error(error: &dyn std::fmt::Display) -> JjError {
  JjError::GitWorkspaceError(format!("Failed to checkout workspace: {error}"))
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
  use super::*;
  use crate::test_repo::TestRepo;
  use std::os::unix::fs::PermissionsExt;
  use std::sync::Mutex;

  const FILES: [&str; 4] = ["keep.txt", "src/edit.txt", "src/gone.txt", "src/tool.sh"];

  /// A home repo with `FILES` committed and recorded by jj.
  fn home() -> TestRepo {
    let repo = TestRepo::new().expect("test repo");
    for file in FILES {
      repo
        .create_file(file, &format!("{file} committed"))
        .expect("set up");
    }
    TestRepo::run_git(&repo.repo_path, &["add", "."]).expect("set up");
    TestRepo::run_git(&repo.repo_path, &["commit", "-qm", "files"]).expect("set up");
    jj_snapshot_head_operation_id(&repo.repo_path).expect("set up");
    repo
  }

  /// Stands in for a reflink, which most test filesystems lack.
  fn byte_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to)?;
    let modified = std::fs::metadata(from)?.modified()?;
    std::fs::File::options()
      .append(true)
      .open(to)?
      .set_modified(modified)
  }

  /// Creates a workspace, returning its folder and the files it cloned.
  fn create(
    repo: &TestRepo,
    sparse: Option<&[String]>,
    clone: impl Fn(&Path, &Path) -> std::io::Result<()> + Sync,
  ) -> (PathBuf, Vec<String>) {
    let cloned = Mutex::new(Vec::new());
    let home = Path::new(&repo.repo_path);
    let record = |from: &Path, to: &Path| {
      clone(from, to)?;
      let relative = from
        .strip_prefix(home)
        .expect("in the home repo")
        .to_string_lossy();
      cloned
        .lock()
        .expect("not poisoned")
        .push(relative.into_owned());
      Ok(())
    };
    let name = create_workspace_cloning(
      &repo.repo_path,
      "clone",
      "clone",
      true,
      None,
      Some(repo.default_branch()),
      sparse,
      Some(&record),
    )
    .expect("set up");
    let mut cloned = cloned.into_inner().expect("not poisoned");
    cloned.sort();
    (home.join(".treq/workspaces").join(name), cloned)
  }

  fn assert_checked_out(workspace: &Path) {
    for file in FILES {
      assert_eq!(
        std::fs::read_to_string(workspace.join(file)).expect("set up"),
        format!("{file} committed")
      );
    }
    let changed = jj_get_changed_files(&workspace.to_string_lossy()).expect("set up");
    assert!(changed.is_empty(), "{changed:?}");
  }

  #[test]
  fn clones_every_unchanged_file() {
    let repo = home();
    let (workspace, cloned) = create(&repo, None, byte_copy);
    for file in FILES {
      assert!(cloned.iter().any(|path| path == file), "{file}: {cloned:?}");
    }
    assert_checked_out(&workspace);
  }

  #[test]
  fn checks_out_committed_files_when_home_has_local_changes() {
    let repo = home();
    let root = Path::new(&repo.repo_path);
    std::fs::write(root.join("src/edit.txt"), "local edit").unwrap();
    std::fs::remove_file(root.join("src/gone.txt")).unwrap();
    std::fs::set_permissions(
      root.join("src/tool.sh"),
      // Only a mode change; nothing runs it. ast-grep-ignore: no-fake-executables-rust-tests
      std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(root.join("src/untracked.txt"), "local").unwrap();

    let (workspace, cloned) = create(&repo, None, byte_copy);

    assert!(cloned.iter().any(|path| path == "keep.txt"), "{cloned:?}");
    assert!(!cloned.iter().any(|path| path == "src/edit.txt"));
    assert_checked_out(&workspace);
    assert!(!workspace.join("src/untracked.txt").exists());
    let mode = std::fs::metadata(workspace.join("src/tool.sh")).unwrap();
    assert_eq!(mode.permissions().mode() & 0o111, 0);
  }

  #[test]
  fn checks_out_normally_when_the_disk_cannot_clone() {
    let repo = home();
    let (workspace, cloned) = create(&repo, None, |_, to| {
      // A reflink makes the file before it finds out.
      std::fs::File::create_new(to)?;
      Err(std::io::ErrorKind::Unsupported.into())
    });
    assert!(cloned.is_empty());
    assert_checked_out(&workspace);
  }

  #[test]
  fn clones_only_the_sparse_paths() {
    let repo = home();
    let (workspace, cloned) = create(&repo, Some(&["src".to_string()]), byte_copy);
    assert_eq!(cloned, ["src/edit.txt", "src/gone.txt", "src/tool.sh"]);
    assert!(!workspace.join("keep.txt").exists());
    let changed = jj_get_changed_files(&workspace.to_string_lossy()).unwrap();
    assert!(changed.is_empty(), "{changed:?}");
  }
}
