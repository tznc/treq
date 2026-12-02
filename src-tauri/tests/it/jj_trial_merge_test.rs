use crate::common::TestRepo;
use treq_lib::jj;

/// A workspace whose target moved on after it branched, as when `master` gains
/// commits that GitHub merges against but no rebase has run yet.
fn workspace_behind_target(target_path: &str, target_content: &str) -> (TestRepo, String, i64) {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch().to_string();
  let ws = repo
    .create_workspace_with_commit("feat/trial", "shared.txt", "workspace\n", None)
    .expect("Failed to create workspace");
  repo
    .remote_commit_on_branch(
      &default_branch,
      target_path,
      target_content,
      "target moves on",
    )
    .expect("Failed to commit on target");
  jj::jj_git_fetch(&repo.repo_path).expect("Failed to fetch");
  let path = repo.workspace_full_path(&ws);
  (repo, path, ws.id)
}

#[test]
fn trial_merge_reports_conflicts_a_rebase_onto_the_target_would_hit() {
  let (repo, path, _) = workspace_behind_target("shared.txt", "target\n");

  let status = jj::jj_trial_merge_with_target(&path, repo.default_branch()).unwrap();

  assert_eq!(status.behind, 1);
  assert_eq!(status.conflicted_files, vec!["shared.txt".to_string()]);
  assert!(
    jj::get_conflicted_files(&path, Some(repo.default_branch()))
      .unwrap()
      .is_empty(),
    "the trial merge must not write a conflict into the workspace"
  );
}

#[test]
fn trial_merge_is_clean_when_the_target_touched_other_files() {
  let (repo, path, _) = workspace_behind_target("other.txt", "target\n");

  let status = jj::jj_trial_merge_with_target(&path, repo.default_branch()).unwrap();

  assert_eq!(status.behind, 1);
  assert!(status.conflicted_files.is_empty());
}

#[test]
fn trial_merge_is_empty_when_up_to_date_with_the_target() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let ws = repo
    .create_workspace_with_commit("feat/fresh", "a.txt", "a\n", None)
    .expect("Failed to create workspace");

  let status =
    jj::jj_trial_merge_with_target(&repo.workspace_full_path(&ws), repo.default_branch()).unwrap();

  assert_eq!(status, jj::JjTargetMergeStatus::default());
}

#[test]
fn trial_merge_of_a_missing_path_is_empty() {
  let temp = tempfile::TempDir::new().unwrap();
  let path = temp.path().join(".treq/workspaces/gone");

  let status = jj::jj_trial_merge_with_target(path.to_str().unwrap(), "main").unwrap();

  assert_eq!(status, jj::JjTargetMergeStatus::default());
}

#[test]
fn workspace_status_carries_the_trial_merge() {
  let (repo, _, id) = workspace_behind_target("shared.txt", "target\n");

  let status = treq_lib::core::workspace_status(&repo.repo_path, Some(id)).unwrap();

  assert!(!status.partial.has_conflicts);
  let merge = status.target_merge.expect("trial merge should run");
  assert_eq!(merge.behind, 1);
  assert_eq!(merge.conflicted_files, vec!["shared.txt".to_string()]);
}
