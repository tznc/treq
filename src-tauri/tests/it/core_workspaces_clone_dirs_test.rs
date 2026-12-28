use crate::common::TestRepo;
use std::fs;
use treq_lib::core::clone_dirs::{
  clone_dir, clone_file, CLONED_DIRS_SETTING, CLONE_TRACKED_FILES_SETTING,
};

/// The `cloned_dirs` setting reaches a new workspace. A disk that can't clone
/// (ext4, as on most CI) must still get its workspace, without the folder.
#[test]
fn create_workspace_clones_configured_dirs_where_the_disk_can() {
  let repo = TestRepo::new().expect("test repo");
  repo
    .create_file("node_modules/pkg/index.js", "home")
    .expect("create ignored file");
  let app_db = treq_lib::core::resolve_app_db_path(&repo.repo_path);
  TestRepo::ensure_dir(app_db.parent().expect("app db dir")).expect("create app db dir");
  let db = treq_lib::db::Database::new(app_db).expect("open app db");
  db.init().expect("init app db");
  db.set_repo_setting(&repo.repo_path, CLONED_DIRS_SETTING, "node_modules")
    .expect("save setting");

  let workspace =
    treq_lib::core::create_workspace(&repo.repo_path, "feat/clone", None, None, None, None, None)
      .expect("create workspace");

  let home = std::path::Path::new(&repo.repo_path).join("node_modules");
  let cloned = repo
    .workspaces_dir()
    .join(&workspace.workspace_path)
    .join("node_modules");
  let probe = tempfile::TempDir::new_in(&repo.repo_path).expect("probe dir");
  if clone_dir(&home, &probe.path().join("probe")).is_err() {
    assert!(!cloned.exists(), "no partial clone");
    return;
  }
  TestRepo::write_path(cloned.join("pkg/index.js"), "workspace").expect("write to the clone");
  assert_eq!(
    fs::read_to_string(home.join("pkg/index.js")).expect("read home"),
    "home"
  );
}

/// Both clone settings together give a clean workspace on any disk.
#[test]
fn create_workspace_clones_tracked_files_when_the_setting_is_on() {
  let repo = TestRepo::new().expect("test repo");
  let app_db = treq_lib::core::resolve_app_db_path(&repo.repo_path);
  TestRepo::ensure_dir(app_db.parent().expect("app db dir")).expect("create app db dir");
  let db = treq_lib::db::Database::new(app_db).expect("open app db");
  db.init().expect("init app db");
  db.set_repo_setting(&repo.repo_path, CLONE_TRACKED_FILES_SETTING, "true")
    .expect("save setting");
  repo
    .create_file("tracked.txt", "committed")
    .expect("create file");
  TestRepo::run_git(&repo.repo_path, &["add", "tracked.txt"]).expect("git add");
  TestRepo::run_git(&repo.repo_path, &["commit", "-qm", "tracked"]).expect("git commit");
  treq_lib::jj::jj_snapshot_head_operation_id(&repo.repo_path).expect("snapshot home");

  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat/tracked",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("create workspace");

  let root = repo.workspaces_dir().join(&workspace.workspace_path);
  let home = std::path::Path::new(&repo.repo_path).join("tracked.txt");
  let modified = |path: &std::path::Path| fs::metadata(path).and_then(|m| m.modified());
  let probe = tempfile::TempDir::new_in(&repo.repo_path).expect("probe dir");
  if clone_file(&home, &probe.path().join("probe")).is_ok() {
    // Only a clone keeps the home file's mtime.
    assert_eq!(
      modified(&root.join("tracked.txt")).expect("workspace mtime"),
      modified(&home).expect("home mtime")
    );
  }
  let changed = treq_lib::jj::jj_get_changed_files(&root.to_string_lossy()).expect("changes");
  assert!(changed.is_empty(), "{changed:?}");
  TestRepo::write_path(root.join("tracked.txt"), "workspace").expect("write to the workspace");
  assert_eq!(fs::read_to_string(home).expect("read home"), "committed");
}
