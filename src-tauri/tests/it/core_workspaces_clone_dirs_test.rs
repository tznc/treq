use crate::common::TestRepo;
use std::fs;
use treq_lib::core::clone_dirs::{clone_dir, CLONED_DIRS_SETTING};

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
