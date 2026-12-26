use crate::common::TestRepo;
use treq_lib::jj;

#[test]
fn resolve_bookmark_conflict_preserves_every_local_change_on_target() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let ws = repo
    .setup_workspace_with_pushed_commit("feat/lossless", "base.txt", "base")
    .expect("Failed to create workspace");
  let workspace_path = repo.workspace_full_path(&ws);

  TestRepo::write_workspace_file(&workspace_path, "one.txt", "one").unwrap();
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "local one").unwrap();
  let first_change = jj::jj_get_change_id(&workspace_path, "@-").unwrap();
  TestRepo::write_workspace_file(&workspace_path, "two.txt", "two").unwrap();
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "local two").unwrap();
  let second_change = jj::jj_get_change_id(&workspace_path, "@-").unwrap();

  repo
    .remote_commit_on_branch("feat/lossless", "remote.txt", "remote", "remote change")
    .unwrap();
  jj::jj_git_fetch(&repo.repo_path).unwrap();
  assert!(jj::jj_is_bookmark_conflicted(
    &workspace_path,
    "feat/lossless"
  ));

  let result = jj::jj_resolve_bookmark_conflict_losslessly(
    &workspace_path,
    "feat/lossless",
    "feat/lossless@origin",
  )
  .expect("lossless resolution should succeed atomically");

  assert_eq!(result.preserved_change_ids.len(), 2);
  assert!(!jj::jj_is_bookmark_conflicted(
    &workspace_path,
    "feat/lossless"
  ));
  for change_id in [first_change, second_change] {
    let reachable =
      jj::jj_log_revset_commit_ids(&workspace_path, &format!("{} & ::feat/lossless", change_id))
        .unwrap();
    assert_eq!(reachable.len(), 1, "captured change must remain reachable");
  }
}

#[test]
fn test_auto_rebase_resolves_bookmark_conflict() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch();

  let ws = repo
    .setup_workspace_with_pushed_commit("feat/conflict-test", "local.txt", "local content")
    .expect("Failed to create pushed workspace");

  let full_path = repo.workspace_full_path(&ws);

  TestRepo::write_workspace_file(&full_path, "local2.txt", "local2").expect("Failed to write file");
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "Add local2.txt")
    .expect("Failed to create local commit");

  repo
    .remote_commit_on_branch(
      "feat/conflict-test",
      "remote.txt",
      "remote content",
      "Remote commit on feat/conflict-test",
    )
    .expect("Failed to make remote commit");

  jj::jj_git_fetch(&repo.repo_path).expect("Failed to fetch");

  assert!(
    jj::jj_is_bookmark_conflicted(&full_path, "feat/conflict-test"),
    "Bookmark should be conflicted after divergent fetch"
  );

  let result = treq_lib::auto_rebase::rebase_single_workspace(
    &repo.repo_path,
    ws.id,
    default_branch,
    true,
    "diff",
  )
  .expect("rebase_single_workspace should succeed");

  assert!(result.is_some(), "Should have performed a rebase");
  assert!(
    !jj::jj_is_bookmark_conflicted(&full_path, "feat/conflict-test"),
    "Bookmark should not be conflicted after rebase"
  );
}

#[test]
fn test_auto_rebase_resolves_conflict_no_local_commits() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch();

  let ws = repo
    .setup_workspace_with_pushed_commit("feat/no-local", "initial.txt", "initial content")
    .expect("Failed to create pushed workspace");

  let full_path = repo.workspace_full_path(&ws);

  repo
    .remote_commit_on_branch(
      "feat/no-local",
      "remote_only.txt",
      "remote only",
      "Remote-only commit",
    )
    .expect("Failed to make remote commit");

  jj::jj_git_fetch(&repo.repo_path).expect("Failed to fetch");

  let result = treq_lib::auto_rebase::rebase_single_workspace(
    &repo.repo_path,
    ws.id,
    default_branch,
    true,
    "diff",
  )
  .expect("rebase_single_workspace should succeed with no local commits");

  assert!(result.is_some(), "Should have performed a rebase");
  assert!(
    !jj::jj_is_bookmark_conflicted(&full_path, "feat/no-local"),
    "Bookmark should not be conflicted after resolution"
  );
}

#[test]
fn test_auto_rebase_batch_resolves_bookmark_conflicts() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch();
  let origin_default = format!("origin/{default_branch}");

  let ws1 = repo
    .setup_workspace_with_pushed_commit("feat/batch-ws1", "ws1.txt", "ws1 content")
    .expect("Failed to create pushed workspace");
  let ws2 = repo
    .setup_workspace_with_pushed_commit("feat/batch-ws2", "ws2.txt", "ws2 content")
    .expect("Failed to create pushed workspace");

  let full_path1 = repo.workspace_full_path(&ws1);
  let full_path2 = repo.workspace_full_path(&ws2);

  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, ws1.id, &origin_default)
    .expect("Failed to set target branch on ws1");
  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, ws2.id, &origin_default)
    .expect("Failed to set target branch on ws2");

  repo
    .remote_commit_file(
      "main_advance.txt",
      "advance main",
      "Advance main for batch test",
    )
    .expect("Failed to advance main");

  TestRepo::write_workspace_file(&full_path1, "local_ws1.txt", "local ws1").expect("write");
  treq_lib::core::commit_workspace(&repo.repo_path, ws1.id, "Local commit on ws1")
    .expect("Failed to create local commit ws1");

  TestRepo::write_workspace_file(&full_path2, "local_ws2.txt", "local ws2").expect("write");
  treq_lib::core::commit_workspace(&repo.repo_path, ws2.id, "Local commit on ws2")
    .expect("Failed to create local commit ws2");

  repo
    .remote_commit_on_branch("feat/batch-ws1", "r1.txt", "r1", "Remote on ws1")
    .expect("Failed to make remote commit on ws1");
  repo
    .remote_commit_on_branch("feat/batch-ws2", "r2.txt", "r2", "Remote on ws2")
    .expect("Failed to make remote commit on ws2");

  jj::jj_git_fetch(&repo.repo_path).expect("Failed to fetch");

  assert!(
    jj::jj_is_bookmark_conflicted(&full_path1, "feat/batch-ws1"),
    "ws1 bookmark should be conflicted after divergent fetch"
  );
  assert!(
    jj::jj_is_bookmark_conflicted(&full_path2, "feat/batch-ws2"),
    "ws2 bookmark should be conflicted after divergent fetch"
  );

  treq_lib::auto_rebase::check_and_rebase_all(&repo.repo_path, "diff")
    .expect("check_and_rebase_all should succeed");

  assert!(
    !jj::jj_is_bookmark_conflicted(&full_path1, "feat/batch-ws1"),
    "ws1 bookmark should not be conflicted after batch rebase"
  );
  assert!(
    !jj::jj_is_bookmark_conflicted(&full_path2, "feat/batch-ws2"),
    "ws2 bookmark should not be conflicted after batch rebase"
  );
}

#[test]
fn test_auto_rebase_no_conflict_still_works() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch();

  let ws = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat/no-conflict",
    Some("feat/no-conflict".to_string()),
    None,
    None,
    None,
    None,
  )
  .expect("Failed to create workspace");

  let full_path = repo.workspace_full_path(&ws);

  TestRepo::write_workspace_file(&full_path, "ws_file.txt", "workspace content")
    .expect("Failed to write file");
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "Add ws_file.txt")
    .expect("Failed to create commit");

  repo
    .remote_commit_file("main_advance.txt", "main advance", "Advance main")
    .expect("Failed to advance main");

  jj::jj_git_fetch(&repo.repo_path).expect("Failed to fetch");

  assert!(
    !jj::jj_is_bookmark_conflicted(&full_path, "feat/no-conflict"),
    "Bookmark should not be conflicted"
  );

  let result = treq_lib::auto_rebase::rebase_single_workspace(
    &repo.repo_path,
    ws.id,
    default_branch,
    true,
    "diff",
  )
  .expect("rebase_single_workspace should succeed on non-conflicted workspace");

  assert!(
    !jj::jj_is_bookmark_conflicted(&full_path, "feat/no-conflict"),
    "Bookmark should not be conflicted after normal rebase"
  );

  let _ = result;
}

#[test]
fn auto_rebase_preserves_only_unmerged_commits_across_multiple_squashed_levels() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch().to_string();
  let level_one = repo
    .create_workspace_with_commit("feat/rebase-one", "one.txt", "one\n", None)
    .expect("Failed to create level one");
  let level_two = repo
    .create_workspace_with_commit(
      "feat/rebase-two",
      "two.txt",
      "two\n",
      Some("feat/rebase-one"),
    )
    .expect("Failed to create level two");
  let level_three = repo
    .create_workspace_with_commit(
      "feat/rebase-three",
      "three.txt",
      "three\n",
      Some("feat/rebase-two"),
    )
    .expect("Failed to create level three");

  for (merged, child, message) in [
    (&level_one, &level_two, "Squashed rebase level one"),
    (&level_two, &level_three, "Squashed rebase level two"),
  ] {
    let merged_tree = TestRepo::run_git(
      &repo.repo_path,
      &["rev-parse", &format!("{}^{{tree}}", merged.branch_name)],
    )
    .expect("Failed to resolve merged tree");
    let parent = TestRepo::run_git(&repo.repo_path, &["rev-parse", &default_branch])
      .expect("Failed to resolve default branch");
    let squash = TestRepo::run_git(
      &repo.repo_path,
      &[
        "commit-tree",
        merged_tree.trim(),
        "-p",
        parent.trim(),
        "-m",
        message,
      ],
    )
    .expect("Failed to create squash commit");
    TestRepo::run_git(
      &repo.repo_path,
      &[
        "update-ref",
        &format!("refs/heads/{default_branch}"),
        squash.trim(),
      ],
    )
    .expect("Failed to advance default branch");
    jj::jj_util_import_git_refs(&repo.repo_path).expect("Failed to import squash");
    treq_lib::core::delete_workspace(&repo.repo_path, &merged.id)
      .expect("Failed to delete merged workspace");

    let result = treq_lib::auto_rebase::rebase_single_workspace(
      &repo.repo_path,
      child.id,
      &default_branch,
      true,
      "diff",
    )
    .expect("Failed to rebase child after squash")
    .expect("Rebase should run");
    assert!(
      result.rebase_result.success,
      "{}",
      result.rebase_result.message
    );

    let child_path = repo.workspace_full_path(child);
    let rebased_ids = jj::jj_log_revset_commit_ids(
      &child_path,
      &format!("{default_branch}..{}", child.branch_name),
    )
    .expect("Failed to inspect rebased topology");
    assert_eq!(
      rebased_ids.len(),
      1,
      "rebase should not retain already-squashed ancestor commits"
    );

    let commits = treq_lib::core::list_commits(&repo.repo_path, Some(child.id), false, None, None)
      .expect("Failed to list rebased child commits");
    let descriptions: Vec<_> = commits
      .commits
      .iter()
      .filter(|commit| !commit.on_target_only)
      .map(|commit| commit.description.as_str())
      .collect();
    assert_eq!(
      descriptions,
      vec![format!(
        "Add {}.txt",
        if child.id == level_two.id {
          "two"
        } else {
          "three"
        }
      )]
    );
  }
}

#[test]
fn force_rebase_rooted_subtree_holds_children_of_conflicted_local_main() {
  let repo = TestRepo::with_remote().expect("Failed to create test repo with remote");
  let default_branch = repo.default_branch();

  // A local workspace on the default branch lets rooted-subtree force rebase include descendants
  // that target it (the local bookmark we intentionally make conflicted).
  let root_main = treq_lib::core::create_workspace(
    &repo.repo_path,
    default_branch,
    Some("root main workspace".to_string()),
    None,
    None,
    None,
    None,
  )
  .expect("Failed to create main workspace");

  let child = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat/force-main-child",
    Some("force main child".to_string()),
    None,
    Some(default_branch),
    None,
    None,
  )
  .expect("Failed to create child workspace");

  let child_path = repo.workspace_full_path(&child);
  TestRepo::write_workspace_file(&child_path, "child.txt", "child content\n")
    .expect("Failed to write child file");
  treq_lib::core::commit_workspace(&repo.repo_path, child.id, "Child commit")
    .expect("Failed to commit child change");

  // Diverge local/remote main so local `main` becomes conflicted after fetch.
  repo
    .commit_file(
      "local_main_conflict.txt",
      "local main conflict\n",
      "Local main conflict commit",
    )
    .expect("Failed to create local main commit");
  repo
    .remote_commit_file(
      "remote_main_conflict.txt",
      "remote main conflict\n",
      "Remote main conflict commit",
    )
    .expect("Failed to create remote main commit");
  jj::jj_git_fetch(&repo.repo_path).expect("Failed to fetch");

  let main_workspace_path = repo.workspace_full_path(&root_main);
  assert!(
    jj::jj_is_bookmark_conflicted(&main_workspace_path, default_branch),
    "main bookmark should be conflicted before force rebase"
  );

  let result = treq_lib::auto_rebase::rebase_root_subtree_from_workspace_force(
    &repo.repo_path,
    root_main.id,
    default_branch,
    "diff",
  )
  .expect("force rooted-subtree rebase should not error when local main is conflicted")
  .expect("force rooted-subtree should run");

  // A diverged target holds its children back rather than rebasing onto it.
  assert!(
    !result.rebase_result.success,
    "{}",
    result.rebase_result.message
  );
  assert!(result.workspaces_rebased.is_empty());
  assert_eq!(
    treq_lib::core::rebase_guard::hold(&repo.repo_path, child.id),
    Some(treq_lib::core::rebase_guard::RebaseHold::TargetDiverged {
      bookmark: default_branch.to_string()
    })
  );
}

#[test]
fn rebase_reports_failure_when_it_produces_conflicts() {
  let repo = TestRepo::with_remote().unwrap();
  let ws = repo
    .create_workspace_with_commit("feat/conf", "shared.txt", "work", None)
    .unwrap();
  let target = repo.default_branch().to_string();
  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, ws.id, &target).unwrap();
  repo
    .remote_commit_file("shared.txt", "upstream", "conflicting")
    .unwrap();

  let result =
    treq_lib::core::check_and_rebase_workspaces(&repo.repo_path, Some(ws.id), None, None, "diff")
      .unwrap();

  assert!(result.rebased);
  assert!(
    !result.success,
    "conflicted rebase reported as success: {}",
    result.message
  );
  assert!(result.message.contains("conflicts"), "{}", result.message);
}

#[test]
fn rebase_skips_stack_whose_changes_already_landed_on_target() {
  assert_landed_stack_is_left_alone(None);
}

#[test]
fn forced_rebase_skips_stack_whose_changes_already_landed_on_target() {
  assert_landed_stack_is_left_alone(Some(true));
}

fn assert_landed_stack_is_left_alone(force: Option<bool>) {
  let repo = TestRepo::with_remote().unwrap();
  let ws = repo
    .create_workspace_with_commit("feat/landed", "a.txt", "one", None)
    .unwrap();
  let workspace_path = repo.workspace_full_path(&ws);
  TestRepo::write_workspace_file(&workspace_path, "b.txt", "two").unwrap();
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "second").unwrap();
  let target = repo.default_branch().to_string();
  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, ws.id, &target).unwrap();
  // Squash-merged upstream: the same changes under new hashes, then main moves on.
  // No PR status is cached, so only the diffs can tell the stack landed.
  repo
    .remote_commit_file("a.txt", "one", "squash part 1")
    .unwrap();
  repo
    .remote_commit_file("b.txt", "two", "squash part 2")
    .unwrap();
  repo
    .remote_commit_file("later.txt", "later", "unrelated")
    .unwrap();
  let before = jj::jj_get_commit_id(&workspace_path, "feat/landed").unwrap();

  let result =
    treq_lib::core::check_and_rebase_workspaces(&repo.repo_path, Some(ws.id), None, force, "diff")
      .unwrap();

  // A forced rebase always reports `rebased`; the stack must still be untouched.
  assert!(result.success, "{}", result.message);
  assert_eq!(
    jj::jj_get_commit_id(&workspace_path, "feat/landed").unwrap(),
    before,
    "landed stack was rewritten: {}",
    result.message
  );
}

#[test]
fn rebase_still_moves_stack_whose_changes_only_partly_landed() {
  let repo = TestRepo::with_remote().unwrap();
  let ws = repo
    .create_workspace_with_commit("feat/partial", "a.txt", "one", None)
    .unwrap();
  let workspace_path = repo.workspace_full_path(&ws);
  TestRepo::write_workspace_file(&workspace_path, "b.txt", "two").unwrap();
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "second").unwrap();
  let target = repo.default_branch().to_string();
  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, ws.id, &target).unwrap();
  repo
    .remote_commit_file("a.txt", "one", "lands a only")
    .unwrap();
  let before = jj::jj_get_commit_id(&workspace_path, "feat/partial").unwrap();

  let result =
    treq_lib::core::check_and_rebase_workspaces(&repo.repo_path, Some(ws.id), None, None, "diff")
      .unwrap();

  assert!(result.success, "{}", result.message);
  assert_ne!(
    jj::jj_get_commit_id(&workspace_path, "feat/partial").unwrap(),
    before,
    "unlanded changes must still rebase: {}",
    result.message
  );
}

/// A pushed branch whose first commit (A) was squash-merged, that then merged
/// the target (X), after which the target changed A's file. With
/// `edit_in_merge`, X also carries a change of its own.
fn pushed_branch_after_squash(
  edit_in_merge: bool,
) -> (TestRepo, treq_lib::local_db::Workspace, String, String) {
  let repo = TestRepo::with_remote().unwrap();
  let ws = repo
    .setup_workspace_with_pushed_commit("feat/pushed", "a.txt", "one\n")
    .unwrap();
  let workspace_path = repo.workspace_full_path(&ws);
  TestRepo::write_workspace_file(&workspace_path, "b.txt", "two\n").unwrap();
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "second").unwrap();
  jj::jj_push(&workspace_path).unwrap();
  let target = repo.default_branch().to_string();
  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, ws.id, &target).unwrap();
  repo
    .remote_commit_file("a.txt", "one\n", "squash of a")
    .unwrap();
  jj::jj_git_fetch(&repo.repo_path).unwrap();
  TestRepo::run_jj_cli(
    &workspace_path,
    &["new", "feat/pushed", &target, "-m", "merge main"],
  )
  .unwrap();
  if edit_in_merge {
    TestRepo::write_workspace_file(&workspace_path, "merge.txt", "made in the merge\n").unwrap();
  }
  TestRepo::run_jj_cli(
    &workspace_path,
    &["bookmark", "set", "feat/pushed", "-r", "@"],
  )
  .unwrap();
  TestRepo::run_jj_cli(&workspace_path, &["new", "feat/pushed"]).unwrap();
  jj::jj_push(&workspace_path).unwrap();
  repo
    .remote_commit_file("a.txt", "one\nlater\n", "edit a")
    .unwrap();
  jj::jj_git_fetch(&repo.repo_path).unwrap();
  (repo, ws, workspace_path, target)
}

fn assert_no_conflicts(workspace_path: &str, message: &str) {
  let conflicted =
    jj::jj_log_revset_commit_ids(workspace_path, "conflicts() & ::feat/pushed").unwrap();
  assert!(conflicted.is_empty(), "conflicted: {message}");
}

/// The landed commit and the merge of the target are dropped, and only the
/// unlanded commit is rebased: history stays linear.
#[test]
fn auto_rebase_linearizes_pushed_branch_whose_first_commit_landed() {
  let (repo, ws, workspace_path, target) = pushed_branch_after_squash(false);

  let result =
    treq_lib::core::check_and_rebase_workspaces(&repo.repo_path, Some(ws.id), None, None, "diff")
      .unwrap();

  assert!(result.success, "{}", result.message);
  assert_no_conflicts(&workspace_path, &result.message);
  let own =
    jj::jj_log_revset_commit_ids(&workspace_path, &format!("{target}..feat/pushed")).unwrap();
  assert_eq!(own.len(), 1, "only B should remain: {}", result.message);
  assert_eq!(
    jj::jj_get_commit_id(&workspace_path, "feat/pushed-").unwrap(),
    jj::jj_get_commit_id(&workspace_path, &target).unwrap(),
    "B should sit on the target: {}",
    result.message
  );
  assert_eq!(
    jj::jj_get_commit_id(&workspace_path, "@-").unwrap(),
    jj::jj_get_commit_id(&workspace_path, "feat/pushed").unwrap(),
    "the working copy should follow the branch"
  );
}

/// A merge with changes of its own cannot be dropped without losing them, so
/// the target is merged in and the pushed commits are kept.
#[test]
fn auto_rebase_merges_target_when_branch_merge_has_its_own_changes() {
  let (repo, ws, workspace_path, _) = pushed_branch_after_squash(true);

  let result =
    treq_lib::core::check_and_rebase_workspaces(&repo.repo_path, Some(ws.id), None, None, "diff")
      .unwrap();

  assert!(result.success, "{}", result.message);
  assert_no_conflicts(&workspace_path, &result.message);
  let rewritten =
    jj::jj_log_revset_commit_ids(&workspace_path, "feat/pushed@origin ~ ::feat/pushed").unwrap();
  assert!(
    rewritten.is_empty(),
    "pushed history was rewritten: {}",
    result.message
  );
}

/// Updating a workspace onto its target from the workspace keeps the branch
/// linear the same way.
#[test]
fn workspace_update_linearizes_pushed_branch_whose_first_commit_landed() {
  let (_repo, _ws, workspace_path, target) = pushed_branch_after_squash(false);

  let result = jj::jj_update_workspace_bookmark(&workspace_path, "feat/pushed", &target).unwrap();

  assert!(result.success, "{}", result.message);
  assert_no_conflicts(&workspace_path, &result.message);
  let own =
    jj::jj_log_revset_commit_ids(&workspace_path, &format!("{target}..feat/pushed")).unwrap();
  assert_eq!(own.len(), 1, "only B should remain: {}", result.message);
  assert_eq!(
    jj::jj_get_commit_id(&workspace_path, "feat/pushed-").unwrap(),
    jj::jj_get_commit_id(&workspace_path, &target).unwrap(),
    "B should sit on the target: {}",
    result.message
  );
}
