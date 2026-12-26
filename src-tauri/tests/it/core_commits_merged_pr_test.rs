//! A workspace's own commits stay listed after its pull request merges.

use crate::common::TestRepo;
use treq_lib::local_db::Workspace;

/// A pushed workspace with two commits of its own.
fn pushed_workspace(repo: &TestRepo) -> Workspace {
  let ws = repo
    .create_workspace_with_commit("feat/merged", "one.txt", "one\n", None)
    .expect("create workspace");
  repo
    .commit_workspace_file(&ws, "two.txt", "two\n", "Add two.txt")
    .expect("second commit");
  treq_lib::jj::jj_push(&repo.workspace_full_path(&ws)).expect("push");
  ws
}

/// Commits `tree` on the remote's default branch, as GitHub's merge does.
fn land(repo: &TestRepo, tree: &str, branch_parent: Option<&str>, message: &str) {
  let remote = repo.remote_path().to_string_lossy().to_string();
  let main = format!("refs/heads/{}", repo.default_branch());
  let mut args = vec!["commit-tree", tree, "-p", &main];
  if let Some(parent) = branch_parent {
    args.extend(["-p", parent]);
  }
  args.extend(["-m", message]);
  let commit = TestRepo::run_git(&remote, &args).expect("commit on the remote");
  TestRepo::run_git(&remote, &["update-ref", &main, commit.trim()]).expect("move main");
}

fn delete_remote_branch(repo: &TestRepo) {
  let remote = repo.remote_path().to_string_lossy().to_string();
  TestRepo::run_git(&remote, &["update-ref", "-d", "refs/heads/feat/merged"])
    .expect("delete the remote branch");
}

fn fetch(repo: &TestRepo) {
  treq_lib::jj::jj_git_fetch(&repo.repo_path).expect("fetch");
}

fn auto_rebase(repo: &TestRepo) {
  treq_lib::auto_rebase::rebase_workspaces_for_target(
    &repo.repo_path,
    repo.default_branch(),
    "diff",
  )
  .expect("auto-rebase");
}

fn own_commits(repo: &TestRepo, ws: &Workspace) -> Vec<String> {
  treq_lib::core::list_commits(&repo.repo_path, Some(ws.id), true, None, None)
    .expect("list commits")
    .commits
    .into_iter()
    .filter(|commit| !commit.on_target_only)
    .map(|commit| commit.description)
    .collect()
}

const OWN: [&str; 2] = ["Add two.txt", "Add one.txt"];
const BRANCH_TREE: &str = "refs/heads/feat/merged^{tree}";

#[test]
fn keeps_commits_when_the_remote_branch_is_deleted() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = pushed_workspace(&repo);
  delete_remote_branch(&repo);
  fetch(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN);
}

#[test]
fn lists_commits_after_a_squash_merge_deletes_the_branch() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = pushed_workspace(&repo);
  land(&repo, BRANCH_TREE, None, "Merged (#1)");
  delete_remote_branch(&repo);
  fetch(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN);

  auto_rebase(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN, "after the auto-rebase");
}

#[test]
fn lists_commits_after_a_merge_commit_deletes_the_branch() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = pushed_workspace(&repo);
  land(
    &repo,
    BRANCH_TREE,
    Some("refs/heads/feat/merged"),
    "Merge pull request #1",
  );
  delete_remote_branch(&repo);
  fetch(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN);

  auto_rebase(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN, "after the auto-rebase");
}

#[test]
fn lists_commits_after_a_squash_merge_keeps_the_branch() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = pushed_workspace(&repo);
  land(&repo, BRANCH_TREE, None, "Merged (#1)");
  fetch(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN);

  auto_rebase(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN, "after the auto-rebase");
}

#[test]
fn lists_only_the_top_level_after_a_stack_is_squash_merged() {
  let repo = TestRepo::with_remote().expect("repo");
  let base = repo
    .create_workspace_with_commit("feat/base", "base.txt", "base\n", None)
    .expect("base");
  treq_lib::jj::jj_push(&repo.workspace_full_path(&base)).expect("push base");
  let top = repo
    .create_workspace_with_commit("feat/merged", "top.txt", "top\n", Some("feat/base"))
    .expect("top");
  treq_lib::jj::jj_push(&repo.workspace_full_path(&top)).expect("push top");
  treq_lib::local_db::update_workspace_target_branch(
    &repo.repo_path,
    top.id,
    repo.default_branch(),
  )
  .expect("retarget");
  land(&repo, "refs/heads/feat/base^{tree}", None, "Base (#1)");
  land(&repo, BRANCH_TREE, None, "Top (#2)");
  delete_remote_branch(&repo);
  fetch(&repo);
  assert_eq!(own_commits(&repo, &top), ["Add top.txt"]);
}

#[test]
fn lists_every_commit_after_a_rebase_merge() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = pushed_workspace(&repo);
  land(
    &repo,
    "refs/heads/feat/merged~1^{tree}",
    None,
    "Add one.txt",
  );
  land(&repo, BRANCH_TREE, None, "Add two.txt");
  delete_remote_branch(&repo);
  fetch(&repo);
  assert_eq!(own_commits(&repo, &ws), OWN);
}

#[test]
fn lists_nothing_for_a_workspace_with_no_commits_behind_its_target() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = repo.create_workspace_simple("feat/empty").expect("create");
  land(
    &repo,
    "refs/heads/feature-remote^{tree}",
    None,
    "Later work",
  );
  fetch(&repo);
  assert_eq!(own_commits(&repo, &ws), [""; 0]);
}
