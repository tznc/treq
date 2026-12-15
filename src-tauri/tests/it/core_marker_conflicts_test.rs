//! Git conflict markers in a workspace's own commits count as conflicts, as
//! jj conflicts do: "Push with markers" turns one into the other, and the
//! Commits tab, its alert and Resolve must keep seeing it.
use crate::common::TestRepo;

const MARKERS: &str = "<<<<<<< side #1\nours\n=======\ntheirs\n>>>>>>> side #2\n";

fn conflict_flags(repo: &TestRepo, workspace_id: i64) -> Vec<(String, bool)> {
  treq_lib::core::list_commits(&repo.repo_path, Some(workspace_id), false, None, None)
    .expect("list commits")
    .commits
    .into_iter()
    .filter(|c| !c.on_target_only)
    .map(|c| (c.description, c.has_conflicts))
    .collect()
}

fn commit(repo: &TestRepo, ws: &treq_lib::local_db::Workspace, path: &str, text: &str, msg: &str) {
  TestRepo::write_workspace_file(&repo.workspace_full_path(ws), path, text).expect("write");
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, msg).expect("commit");
}

fn flags(pairs: &[(&str, bool)]) -> Vec<(String, bool)> {
  pairs.iter().map(|(d, f)| (d.to_string(), *f)).collect()
}

#[test]
fn a_commit_adding_markers_is_conflicted() {
  let repo = TestRepo::new().expect("repo");
  let ws = repo.create_workspace_simple("feat/markers").expect("ws");
  commit(&repo, &ws, "a.txt", MARKERS, "add markers");
  assert_eq!(
    conflict_flags(&repo, ws.id),
    flags(&[("add markers", true)])
  );
}

#[test]
fn later_commits_inherit_markers_until_one_removes_them() {
  let repo = TestRepo::new().expect("repo");
  let ws = repo
    .create_workspace_simple("feat/markers-later")
    .expect("ws");
  commit(&repo, &ws, "a.txt", MARKERS, "add markers");
  commit(&repo, &ws, "b.txt", "unrelated\n", "unrelated");
  assert_eq!(
    conflict_flags(&repo, ws.id),
    flags(&[("unrelated", true), ("add markers", true)])
  );

  commit(&repo, &ws, "a.txt", "ours\n", "resolve");
  assert_eq!(
    conflict_flags(&repo, ws.id),
    flags(&[
      ("resolve", false),
      ("unrelated", false),
      ("add markers", false)
    ])
  );
}

#[test]
fn markers_already_on_the_target_are_no_conflict() {
  let repo = TestRepo::new().expect("repo");
  repo
    .commit_file("fixture.txt", MARKERS, "fixture with markers")
    .expect("commit fixture on main");
  let ws = repo.create_workspace_simple("feat/fixture").expect("ws");
  // Editing around an existing block adds none.
  commit(
    &repo,
    &ws,
    "fixture.txt",
    &format!("header\n{MARKERS}"),
    "edit fixture",
  );
  assert_eq!(
    conflict_flags(&repo, ws.id),
    flags(&[("edit fixture", false)])
  );
}

#[test]
fn the_marker_push_keeps_the_commit_conflicted() {
  let repo = TestRepo::with_remote().expect("repo");
  let ws = repo
    .create_workspace_with_commit("feat/pushed-markers", "conflict.txt", "workspace\n", None)
    .expect("ws");
  let ws_dir = repo.workspace_full_path(&ws);
  repo
    .create_file("conflict.txt", "main\n")
    .expect("write main");
  treq_lib::jj::jj_commit(&repo.repo_path, "main commit").expect("commit main");
  let rebase = treq_lib::jj::jj_rebase_workspace_bookmark_onto(
    &ws_dir,
    &ws.branch_name,
    repo.default_branch(),
  )
  .expect("rebase");
  assert!(rebase.success, "rebase failed: {}", rebase.message);

  treq_lib::core::push_workspace_to_remote_materializing_conflicts(&repo.repo_path, Some(ws.id))
    .expect("push with markers");
  assert!(
    conflict_flags(&repo, ws.id)
      .iter()
      .all(|(_, conflicted)| *conflicted),
    "{:?}",
    conflict_flags(&repo, ws.id)
  );
}

fn status(repo: &TestRepo, ws: &treq_lib::local_db::Workspace) -> (bool, Vec<String>) {
  let status = treq_lib::core::workspace_status(&repo.repo_path, Some(ws.id)).expect("status");
  (status.partial.has_conflicts, status.conflicted_files)
}

#[test]
fn the_working_copy_lists_committed_and_uncommitted_marker_files() {
  let repo = TestRepo::new().expect("repo");
  let ws = repo.create_workspace_simple("feat/wc-markers").expect("ws");
  commit(&repo, &ws, "a.txt", MARKERS, "add markers");
  assert_eq!(status(&repo, &ws), (true, vec!["a.txt".to_string()]));

  TestRepo::write_workspace_file(&repo.workspace_full_path(&ws), "b.txt", MARKERS)
    .expect("write uncommitted markers");
  assert_eq!(
    status(&repo, &ws),
    (true, vec!["a.txt".to_string(), "b.txt".to_string()])
  );
}

#[test]
fn the_working_copy_ignores_markers_already_on_the_target() {
  let repo = TestRepo::new().expect("repo");
  repo
    .commit_file("fixture.txt", MARKERS, "fixture with markers")
    .expect("commit fixture on main");
  let ws = repo.create_workspace_simple("feat/wc-fixture").expect("ws");
  commit(&repo, &ws, "other.txt", "x\n", "other");
  assert_eq!(status(&repo, &ws), (false, vec![]));
}

#[test]
fn resolve_clears_a_marker_conflict() {
  let repo = TestRepo::new().expect("repo");
  let ws = repo
    .create_workspace_simple("feat/resolve-markers")
    .expect("ws");
  commit(&repo, &ws, "a.txt", MARKERS, "add markers");
  let conflicted = treq_lib::core::list_commits(&repo.repo_path, Some(ws.id), false, None, None)
    .expect("list")
    .commits
    .into_iter()
    .find(|c| c.has_conflicts && !c.on_target_only)
    .expect("marker commit is conflicted");

  let session = treq_lib::core::start_resolve_conflicts(
    &repo.repo_path,
    Some(ws.id),
    Some(vec![conflicted.change_id.clone()]),
  )
  .expect("start resolve");
  assert_eq!(
    session.targets[0].conflicted_files,
    vec!["a.txt".to_string()]
  );

  let unresolved =
    treq_lib::core::resolve_commit(&repo.repo_path, &conflicted.change_id, &[], None)
      .expect("resolve without edits");
  assert!(
    !unresolved.success,
    "markers remain: {}",
    unresolved.message
  );

  let files = std::collections::HashMap::from([("a.txt".to_string(), "ours\n".to_string())]);
  let resolved =
    treq_lib::core::resolve_commit(&repo.repo_path, &conflicted.change_id, &[], Some(files))
      .expect("resolve with replacement");
  assert!(resolved.success, "{}", resolved.message);
  assert_eq!(status(&repo, &ws), (false, vec![]));
  assert_eq!(
    conflict_flags(&repo, ws.id),
    flags(&[("add markers", false)])
  );
}
