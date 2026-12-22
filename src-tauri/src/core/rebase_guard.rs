//! Checks run before any rebase: the target is fetched and its local bookmark
//! synced with origin, and a workspace with uncommitted changes or a target
//! that diverged from origin is held back instead of rebased.

use crate::{jj, local_db};
use serde::{Deserialize, Serialize};

/// Why a workspace's last rebase was held back, or ran with a caveat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RebaseHold {
  /// The parent workspace (the one on the target branch) has changes that
  /// are not committed.
  ParentDirty { branch: String },
  /// The local target bookmark and `<bookmark>@origin` each have commits the
  /// other lacks.
  TargetDiverged { bookmark: String },
  /// The fetch failed, so the rebase used the last-fetched target.
  StaleTarget { error: String },
}

impl RebaseHold {
  /// Whether the rebase must not run. A stale target only warns.
  pub fn blocks(&self) -> bool {
    !matches!(self, RebaseHold::StaleTarget { .. })
  }

  /// One line for a manual rebase's result.
  pub fn message(&self) -> String {
    match self {
      RebaseHold::ParentDirty { branch } => format!(
        "Rebase skipped: parent workspace '{branch}' has uncommitted changes. Commit or discard them there, then rebase."
      ),
      RebaseHold::TargetDiverged { bookmark } => format!(
        "Rebase skipped: local '{bookmark}' and '{bookmark}@origin' have diverged. Push or reset '{bookmark}', then rebase."
      ),
      RebaseHold::StaleTarget { error } => {
        format!("Could not fetch the target, rebased onto the last-fetched one: {error}")
      }
    }
  }
}

/// The target as fetched and synced: whether it diverged, or the fetch failed.
#[derive(Debug, Clone, Default)]
pub struct TargetSync {
  /// The branch of the parent workspace, when it has uncommitted changes.
  pub parent_dirty: Option<String>,
  pub diverged: Option<String>,
  pub fetch_error: Option<String>,
}

impl TargetSync {
  /// What a workspace rebasing onto this target is held by, a dirty parent
  /// first. The workspace's own uncommitted changes never hold it.
  pub fn hold(&self) -> Option<RebaseHold> {
    if let Some(branch) = &self.parent_dirty {
      return Some(RebaseHold::ParentDirty {
        branch: branch.clone(),
      });
    }
    if let Some(bookmark) = &self.diverged {
      return Some(RebaseHold::TargetDiverged {
        bookmark: bookmark.clone(),
      });
    }
    self
      .fetch_error
      .clone()
      .map(|error| RebaseHold::StaleTarget { error })
  }
}

/// Fetches origin and fast-forwards the local bookmark of `target_branch`
/// (`main` or `origin/main`) to its remote. A local bookmark with commits
/// origin lacks while also behind it is left alone and reported as diverged.
pub fn sync_target(repo_path: &str, target_branch: &str) -> TargetSync {
  FetchOnce::default().sync_target(repo_path, target_branch)
}

/// One fetch of a repository, shared by every target an operation syncs:
/// the first sync fetches and the rest reuse its result, so rebasing N
/// workspaces costs one round trip to origin instead of N.
#[derive(Debug, Default)]
pub struct FetchOnce(std::cell::OnceCell<Option<String>>);

impl FetchOnce {
  /// A fetch the caller already ran, with its error.
  pub fn fetched(error: Option<String>) -> Self {
    Self(std::cell::OnceCell::from(error))
  }

  /// [`sync_target`], fetching on the first call only.
  pub fn sync_target(&self, repo_path: &str, target_branch: &str) -> TargetSync {
    let fetch_error = self
      .0
      .get_or_init(|| jj::jj_git_fetch(repo_path).err().map(|e| e.to_string()))
      .clone();
    let bookmark = target_bookmark(target_branch);
    TargetSync {
      diverged: fast_forward_target(repo_path, target_branch),
      parent_dirty: parent_dirty(repo_path, bookmark),
      fetch_error,
    }
  }
}

fn target_bookmark(target_branch: &str) -> &str {
  target_branch
    .strip_prefix("origin/")
    .unwrap_or(target_branch)
}

/// [`sync_target`]'s fast-forward, after a fetch the caller ran: the
/// bookmark when it diverged from origin instead.
pub fn fast_forward_target(repo_path: &str, target_branch: &str) -> Option<String> {
  let bookmark = target_bookmark(target_branch);
  match target_state(repo_path, bookmark) {
    TargetState::Diverged => Some(bookmark.to_string()),
    TargetState::Behind => {
      let remote = format!("{bookmark}@origin");
      if let Err(e) = jj::jj_set_bookmark(repo_path, bookmark, &remote) {
        tracing::warn!("Failed to fast-forward '{bookmark}' to '{remote}': {e}");
      }
      None
    }
    TargetState::Synced => None,
  }
}

enum TargetState {
  Synced,
  Behind,
  Diverged,
}

fn target_state(repo_path: &str, bookmark: &str) -> TargetState {
  if jj::jj_is_bookmark_conflicted(repo_path, bookmark) {
    return TargetState::Diverged;
  }
  // A bookmark missing on either side has nothing to sync.
  let Ok((ahead, behind)) = jj::jj_bookmark_ahead_behind_origin(repo_path, bookmark) else {
    return TargetState::Synced;
  };
  match (ahead > 0, behind > 0) {
    (true, true) => TargetState::Diverged,
    (false, true) => TargetState::Behind,
    _ => TargetState::Synced,
  }
}

/// `branch`, when a workspace on it has changes not yet committed: its
/// children would rebase onto a parent that is about to move.
fn parent_dirty(repo_path: &str, branch: &str) -> Option<String> {
  let parent = local_db::get_workspace_by_branch(repo_path, branch).ok()??;
  let path = crate::auto_rebase::get_full_workspace_path(&parent);
  jj::jj_is_working_copy_empty(&path)
    .is_ok_and(|empty| !empty)
    .then(|| branch.to_string())
}

/// Stores what held the workspace's latest rebase attempt with the workspace,
/// so the app sees holds the CLI's rebases record; `None` clears it.
pub fn record(repo_path: &str, workspace_id: i64, hold: Option<RebaseHold>) {
  let value = hold.and_then(|h| serde_json::to_value(h).ok());
  if let Err(e) = local_db::set_workspace_rebase_hold(repo_path, workspace_id, value) {
    tracing::warn!("Failed to store rebase hold for workspace {workspace_id}: {e}");
  }
}

/// The hold the workspace's last rebase attempt recorded.
pub fn hold(repo_path: &str, workspace_id: i64) -> Option<RebaseHold> {
  let workspace = local_db::get_workspace_by_id(repo_path, workspace_id).ok()??;
  serde_json::from_value(local_db::rebase_hold_of(&workspace)?).ok()
}

#[cfg(test)]
mod tests {
  use crate::jj::fetch_count;
  use crate::local_db::{self, Workspace};
  use crate::test_repo::TestRepo;

  /// `count` workspaces, each committed: a stack on the default branch, or
  /// siblings on it. Origin's default branch is then one commit ahead.
  fn behind_workspaces(repo: &TestRepo, count: usize, stacked: bool) -> Vec<Workspace> {
    let mut target = repo.default_branch().to_string();
    let mut workspaces = Vec::new();
    for level in 0..count {
      let branch = format!("feat/level-{level}");
      let source = (stacked && level > 0).then_some(target.as_str());
      let file = format!("level-{level}.txt");
      let ws = repo
        .create_workspace_with_commit(&branch, &file, "work", source)
        .unwrap();
      local_db::update_workspace_target_branch(&repo.repo_path, ws.id, &target).unwrap();
      if stacked {
        target = branch;
      }
      workspaces.push(ws);
    }
    repo
      .remote_commit_file("advance.txt", "new", "Advance main")
      .unwrap();
    workspaces
  }

  /// Remotes `run` fetches.
  fn fetches(run: impl FnOnce()) -> usize {
    let before = fetch_count();
    run();
    fetch_count() - before
  }

  fn has_advance(repo: &TestRepo, ws: &Workspace) -> bool {
    TestRepo::jj_files_at_revision(&repo.workspace_full_path(ws), &ws.branch_name)
      .unwrap()
      .iter()
      .any(|file| file == "advance.txt")
  }

  #[test]
  fn subtree_rebase_fetches_once_for_every_workspace() {
    let repo = TestRepo::with_remote().unwrap();
    let stack = behind_workspaces(&repo, 3, true);

    let fetched = fetches(|| {
      let result = crate::auto_rebase::rebase_root_subtree_from_workspace_force(
        &repo.repo_path,
        stack[2].id,
        "main",
        "diff",
      )
      .unwrap()
      .unwrap();
      assert!(
        result.rebase_result.success,
        "{}",
        result.rebase_result.message
      );
    });

    assert_eq!(fetched, 1);
    assert!(stack.iter().all(|ws| has_advance(&repo, ws)));
  }

  #[test]
  fn single_workspace_rebase_fetches_the_target_once() {
    let repo = TestRepo::with_remote().unwrap();
    let ws = behind_workspaces(&repo, 1, false).remove(0);

    let fetched = fetches(|| {
      crate::auto_rebase::rebase_single_workspace(&repo.repo_path, ws.id, "main", true, "diff")
        .unwrap();
    });

    assert_eq!(fetched, 1);
    assert!(has_advance(&repo, &ws));
  }

  #[test]
  fn rebase_of_every_target_fetches_once() {
    let repo = TestRepo::with_remote().unwrap();
    behind_workspaces(&repo, 2, true);

    let fetched = fetches(|| {
      crate::auto_rebase::check_and_rebase_all(&repo.repo_path, "diff").unwrap();
    });

    assert_eq!(fetched, 1);
  }

  #[test]
  fn sync_with_remote_fetches_once_for_every_workspace() {
    let repo = TestRepo::with_remote().unwrap();
    let siblings = behind_workspaces(&repo, 3, false);

    let fetched = fetches(|| crate::core::sync_with_remote(&repo.repo_path, "diff").unwrap());

    assert_eq!(fetched, 1);
    assert!(siblings.iter().all(|ws| has_advance(&repo, ws)));
  }
}
