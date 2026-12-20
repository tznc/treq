use crate::common::TestRepo;
use treq_lib::core::WorkspaceMetadata;

/// main → A (one commit). Inserting S before A gives main → S → A in one step.
#[test]
fn inserts_a_new_workspace_between_a_workspace_and_its_target() {
  let repo = TestRepo::new().expect("create repo");
  let main = repo.default_branch().to_string();
  let a =
    treq_lib::core::create_workspace(&repo.repo_path, "before-a", None, None, None, None, None)
      .expect("create A");
  let a_path = repo.workspace_full_path(&a);
  TestRepo::write_workspace_file(&a_path, "a.txt", "a\n").expect("write A");
  treq_lib::core::commit_workspace(&repo.repo_path, a.id, "a code").expect("commit A");

  let s = treq_lib::core::insert_workspace_before(
    &repo.repo_path,
    "before-s",
    &a.branch_name,
    WorkspaceMetadata {
      exact_branch: true,
      ..Default::default()
    },
    None,
  )
  .expect("insert S before A");

  assert_eq!(s.target_branch.as_deref(), Some(main.as_str()));
  let a = treq_lib::local_db::get_workspace_by_id(&repo.repo_path, a.id)
    .expect("read A")
    .expect("A exists");
  assert_eq!(a.target_branch.as_deref(), Some(s.branch_name.as_str()));
  // A's commit now sits on S's branch, and S does not contain it.
  let on_s = TestRepo::jj_commit_ids_in_revset(&a_path, &format!("{}::before-a", s.branch_name))
    .expect("A above S");
  assert!(!on_s.is_empty());
  assert!(!std::path::Path::new(&repo.workspace_full_path(&s))
    .join("a.txt")
    .exists());
  assert!(std::path::Path::new(&a_path).join("a.txt").exists());
}
