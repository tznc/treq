use crate::common::TestRepo;
use treq_lib::core::MaybeEmptyParam;

/// main moves ahead of A in the same file, so rebasing A conflicts. B is stacked
/// on conflicted A. Resolving A's commit in place must clear B's conflict too.
#[test]
fn a_child_picks_up_its_parents_conflict_resolution() {
  let repo = TestRepo::new().expect("create repo");
  let main = repo.default_branch().to_string();
  let a = treq_lib::core::create_workspace(&repo.repo_path, "conf-a", None, None, None, None, None)
    .expect("create A");
  let a_path = repo.workspace_full_path(&a);
  TestRepo::write_workspace_file(&a_path, "f.txt", "a\n").expect("write A");
  treq_lib::core::commit_workspace(&repo.repo_path, a.id, "a").expect("commit A");
  TestRepo::write_workspace_file(&repo.repo_path, "f.txt", "main\n").expect("write main");
  treq_lib::core::commit_workspace(&repo.repo_path, Option::<i64>::None, "main")
    .expect("commit main");
  treq_lib::core::update_workspace_with_title(
    &repo.repo_path,
    a.id,
    MaybeEmptyParam::Some(main),
    MaybeEmptyParam::Omitted,
    MaybeEmptyParam::Omitted,
  )
  .expect("rebase A onto main");
  assert!(treq_lib::jj::workspace_has_unresolved_conflicts(&a_path).expect("A conflicts"));

  let b = treq_lib::core::create_workspace(
    &repo.repo_path,
    "conf-b",
    None,
    None,
    Some(&a.branch_name),
    None,
    None,
  )
  .expect("create B on conflicted A");
  let b_path = repo.workspace_full_path(&b);
  // Treq reads B while A is still conflicted, as the app's status poll does.
  treq_lib::core::workspace_status(&repo.repo_path, Some(b.id)).expect("B status");

  // Resolve A's commit in place: edit the file in A, then `jj squash`.
  TestRepo::write_workspace_file(&a_path, "f.txt", "resolved\n").expect("resolve A");
  TestRepo::run_jj_cli(&a_path, &["squash"]).expect("squash resolution");
  assert!(!treq_lib::jj::workspace_has_unresolved_conflicts(&a_path).expect("A conflicts"));

  let status = treq_lib::core::workspace_status(&repo.repo_path, Some(b.id)).expect("B status");
  assert!(
    status.conflicted_files.is_empty(),
    "{:?}",
    status.conflicted_files
  );
  assert_eq!(
    std::fs::read_to_string(std::path::Path::new(&b_path).join("f.txt")).expect("read B"),
    "resolved\n"
  );
  assert!(TestRepo::jj_working_copy_is_clean(&b_path));
}
