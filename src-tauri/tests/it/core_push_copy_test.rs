use crate::common::TestRepo;

const BRANCH: &str = "feat/push-copy";

struct Conflicted {
  repo: TestRepo,
  ws: treq_lib::local_db::Workspace,
  ws_dir: String,
  old_main: String,
}

fn remote_git(repo: &TestRepo, args: &[&str]) -> Result<String, String> {
  TestRepo::run_git(repo.remote_path().to_str().expect("utf-8 path"), args)
}

fn remote_tip(repo: &TestRepo, branch: &str) -> String {
  remote_git(repo, &["rev-parse", &format!("refs/heads/{branch}")])
    .expect("remote branch exists")
    .trim()
    .to_string()
}

fn remote_file(repo: &TestRepo, branch: &str, path: &str) -> String {
  remote_git(repo, &["show", &format!("refs/heads/{branch}:{path}")]).expect("remote file exists")
}

fn local_tip(c: &Conflicted) -> String {
  TestRepo::run_jj_cli(
    &c.ws_dir,
    &["log", "-r", BRANCH, "--no-graph", "-T", "commit_id"],
  )
  .expect("local tip")
}

fn local_conflicts(c: &Conflicted) -> String {
  TestRepo::run_jj_cli(
    &c.ws_dir,
    &["log", "-r", "conflicts()", "--no-graph", "-T", "commit_id"],
  )
  .expect("local conflicts")
}

/// A pushed branch that conflicts once Sync rebases it onto a newer main.
fn conflicted_branch(pushed: bool) -> Conflicted {
  let repo = TestRepo::with_remote().expect("repo with remote");
  let ws = if pushed {
    repo.setup_workspace_with_pushed_commit(BRANCH, "conflict.txt", "workspace\n")
  } else {
    repo.create_workspace_with_commit(BRANCH, "conflict.txt", "workspace\n", None)
  }
  .expect("workspace commit");
  let ws_dir = repo.workspace_full_path(&ws);
  let old_main = remote_tip(&repo, repo.default_branch());
  repo
    .remote_commit_on_branch(repo.default_branch(), "conflict.txt", "main\n", "main edit")
    .expect("advance main");
  treq_lib::jj::jj_git_fetch(&repo.repo_path).expect("fetch");
  let rebase =
    treq_lib::jj::jj_rebase_workspace_bookmark_onto(&ws_dir, BRANCH, repo.default_branch())
      .expect("rebase");
  assert!(rebase.success, "rebase failed: {}", rebase.message);
  let c = Conflicted {
    repo,
    ws,
    ws_dir,
    old_main,
  };
  assert!(!local_conflicts(&c).is_empty(), "the rebase must conflict");
  c
}

fn add_local_commit(c: &Conflicted, path: &str, content: &str) {
  TestRepo::write_workspace_file(&c.ws_dir, path, content).expect("write file");
  treq_lib::core::commit_workspace(&c.repo.repo_path, c.ws.id, &format!("Add {path}"))
    .expect("commit");
}

fn push_copy(c: &Conflicted) -> Result<String, String> {
  treq_lib::core::push_workspace_as_copy(&c.repo.repo_path, c.ws.id)
}

#[test]
fn push_copy_keeps_the_remote_on_the_old_base() {
  let c = conflicted_branch(true);
  add_local_commit(&c, "other.txt", "local\n");
  let before = local_tip(&c);

  push_copy(&c).expect("push copy");

  assert_eq!(remote_file(&c.repo, BRANCH, "conflict.txt"), "workspace\n");
  assert_eq!(remote_file(&c.repo, BRANCH, "other.txt"), "local\n");
  let tree = remote_git(
    &c.repo,
    &[
      "ls-tree",
      "-r",
      "--name-only",
      &format!("refs/heads/{BRANCH}"),
    ],
  )
  .expect("ls-tree");
  assert!(
    !tree.contains(".jjconflict"),
    "jj conflict tree pushed:\n{tree}"
  );
  let base = remote_git(
    &c.repo,
    &[
      "merge-base",
      &format!("refs/heads/{}", c.repo.default_branch()),
      &format!("refs/heads/{BRANCH}"),
    ],
  )
  .expect("merge-base");
  assert_eq!(base.trim(), c.old_main, "the copy must sit on the old main");
  let merge = remote_git(
    &c.repo,
    &[
      "merge-tree",
      "--write-tree",
      &format!("refs/heads/{}", c.repo.default_branch()),
      &format!("refs/heads/{BRANCH}"),
    ],
  );
  merge.expect_err("GitHub must see a conflict");
  assert_eq!(local_tip(&c), before, "local history must not change");
  assert!(
    !local_conflicts(&c).is_empty(),
    "local keeps its jj conflict"
  );
}

#[test]
fn push_copy_skips_a_push_the_remote_already_has() {
  let c = conflicted_branch(true);
  let before = remote_tip(&c.repo, BRANCH);

  push_copy(&c).expect("push copy");

  assert_eq!(remote_tip(&c.repo, BRANCH), before);
}

#[test]
fn push_copy_refuses_a_branch_never_pushed() {
  let c = conflicted_branch(false);

  let err = push_copy(&c).expect_err("nothing on origin to keep");

  assert!(err.contains("not on origin"), "unexpected error: {err}");
  remote_git(&c.repo, &["rev-parse", &format!("refs/heads/{BRANCH}")]).expect_err("nothing pushed");
}

#[test]
fn push_copy_refuses_when_moving_back_still_conflicts() {
  let c = conflicted_branch(true);
  // Resolving in a later commit leans on the new main: moved back, it conflicts.
  add_local_commit(&c, "conflict.txt", "resolved\n");
  let before = remote_tip(&c.repo, BRANCH);

  let err = push_copy(&c).expect_err("the copy has conflicts");

  assert!(
    err.contains("Add conflict.txt"),
    "error names the commit: {err}"
  );
  assert_eq!(remote_tip(&c.repo, BRANCH), before);
}

#[test]
fn push_copy_never_overwrites_a_remote_that_moved() {
  let c = conflicted_branch(true);
  add_local_commit(&c, "other.txt", "local\n");
  c.repo
    .remote_commit_on_branch(BRANCH, "theirs.txt", "theirs\n", "collaborator")
    .expect("collaborator push");
  let theirs = remote_tip(&c.repo, BRANCH);

  push_copy(&c).expect_err("the lease must fail");

  assert_eq!(remote_tip(&c.repo, BRANCH), theirs);
}

#[test]
fn push_copy_keeps_a_stack_the_rebase_partly_resolved() {
  let repo = TestRepo::with_remote().expect("repo with remote");
  let ws = repo
    .create_workspace_with_commit(BRANCH, "conflict.txt", "a\n", None)
    .expect("workspace commit");
  let ws_dir = repo.workspace_full_path(&ws);
  for content in ["c\n", "a\n"] {
    TestRepo::write_workspace_file(&ws_dir, "conflict.txt", content).expect("write file");
    treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "edit").expect("commit");
  }
  treq_lib::jj::jj_push(&ws_dir).expect("push");
  treq_lib::jj::jj_git_fetch(&repo.repo_path).expect("fetch");
  let old_main = remote_tip(&repo, repo.default_branch());
  // The middle commit matches main, so the rebase resolves it.
  repo
    .remote_commit_on_branch(repo.default_branch(), "conflict.txt", "c\n", "main edit")
    .expect("advance main");
  treq_lib::jj::jj_git_fetch(&repo.repo_path).expect("fetch");
  treq_lib::jj::jj_rebase_workspace_bookmark_onto(&ws_dir, BRANCH, repo.default_branch())
    .expect("rebase");
  let c = Conflicted {
    repo,
    ws,
    ws_dir,
    old_main,
  };
  assert!(!local_conflicts(&c).is_empty(), "the rebase must conflict");
  add_local_commit(&c, "other.txt", "local\n");

  push_copy(&c).expect("push copy");

  assert_eq!(remote_file(&c.repo, BRANCH, "conflict.txt"), "a\n");
  assert_eq!(remote_file(&c.repo, BRANCH, "other.txt"), "local\n");
}
