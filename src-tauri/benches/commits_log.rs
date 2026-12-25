#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use std::fs;
use std::path::PathBuf;

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

/// A workspace of 30 commits over 500 tracked files, with an uncommitted
/// edit: what the Commits tab lists when it opens.
fn setup_commits_log() -> (TestRepo, i64) {
  let repo = TestRepo::new().expect("failed to init test repo");
  for index in 0..500 {
    repo
      .create_file(
        &format!("src/module_{}/file_{index}.rs", index % 20),
        &format!("pub const VALUE: usize = {index};\n"),
      )
      .expect("failed to write tracked file");
  }
  repo
    .commit_file("README.md", "bench\n", "track 500 files")
    .expect("failed to commit tracked files");

  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat-bench-log",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");
  let dir = repo.workspaces_dir().join(&workspace.workspace_path);
  for index in 0..30 {
    fs::write(
      dir.join(format!("src/module_0/file_{index}.rs")),
      format!("pub const VALUE: usize = {};\n", index + 1000),
    )
    .expect("failed to edit workspace file");
    treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, &format!("Edit {index}"))
      .expect("failed to commit workspace edit");
  }
  fs::write(dir.join("src/module_1/file_1.rs"), "uncommitted\n")
    .expect("failed to write uncommitted edit");

  let app_dir: PathBuf = repo.temp_dir.path().join("app-data");
  fs::create_dir_all(&app_dir).expect("failed to create benchmark app dir");
  std::env::set_var("TREQ_APP_DATA_DIR", app_dir.to_string_lossy().to_string());
  let db =
    treq_lib::db::Database::new(app_dir.join("treq.db")).expect("failed to open benchmark app db");
  db.init().expect("failed to initialize benchmark app db");

  (repo, workspace.id)
}

/// `history` commits on the default branch, then a workspace of `own`
/// commits on top: a long-lived repository, or a long-running branch.
fn setup_large_log(history: usize, own: usize) -> (TestRepo, i64) {
  let repo = TestRepo::new().expect("failed to init test repo");
  for index in 0..history {
    repo
      .commit_file(
        &format!("src/history_{}.rs", index % 50),
        &format!("pub const VALUE: usize = {index};\n"),
        &format!("History {index}"),
      )
      .expect("failed to commit history");
  }
  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat-bench-large-log",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");
  let dir = repo.workspaces_dir().join(&workspace.workspace_path);
  for index in 0..own {
    fs::write(
      dir.join(format!("src/own_{}.rs", index % 50)),
      format!("pub const VALUE: usize = {index};\n"),
    )
    .expect("failed to edit workspace file");
    treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, &format!("Own {index}"))
      .expect("failed to commit workspace edit");
  }
  let app_dir: PathBuf = repo.temp_dir.path().join("app-data");
  fs::create_dir_all(&app_dir).expect("failed to create benchmark app dir");
  std::env::set_var("TREQ_APP_DATA_DIR", app_dir.to_string_lossy().to_string());
  let db =
    treq_lib::db::Database::new(app_dir.join("treq.db")).expect("failed to open benchmark app db");
  db.init().expect("failed to initialize benchmark app db");
  (repo, workspace.id)
}

/// The home checkout on `feature`, which forked from the default branch
/// after `history` commits; each side has 5 commits since. A workspace with
/// 5 commits forked there too; returns its directory.
fn setup_home_diverged(history: usize) -> (TestRepo, String) {
  let repo = TestRepo::new().expect("failed to init test repo");
  let default_branch = repo.default_branch().to_string();
  for index in 0..history {
    repo
      .commit_file(
        &format!("src/history_{}.rs", index % 50),
        &format!("pub const VALUE: usize = {index};\n"),
        &format!("History {index}"),
      )
      .expect("failed to commit history");
  }
  let workspace = repo
    .create_workspace_simple("feat-bench-fork")
    .expect("failed to create workspace");
  let workspace_dir = repo.workspace_full_path(&workspace);
  for index in 0..5 {
    TestRepo::write_workspace_file(&workspace_dir, &format!("own_{index}.rs"), "own\n")
      .expect("failed to edit workspace file");
    treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, "Own")
      .expect("failed to commit workspace edit");
  }
  TestRepo::run_git(&repo.repo_path, &["checkout", "-b", "feature"]).expect("branch feature");
  for index in 0..5 {
    repo
      .commit_file(&format!("feature_{index}.rs"), "feature\n", "Feature")
      .expect("failed to commit feature");
  }
  TestRepo::run_git(&repo.repo_path, &["checkout", &default_branch]).expect("checkout main");
  for index in 0..5 {
    repo
      .commit_file(&format!("main_{index}.rs"), "main\n", "Main")
      .expect("failed to commit main");
  }
  TestRepo::run_git(&repo.repo_path, &["checkout", "feature"]).expect("checkout feature");
  let app_dir: PathBuf = repo.temp_dir.path().join("app-data");
  fs::create_dir_all(&app_dir).expect("failed to create benchmark app dir");
  std::env::set_var("TREQ_APP_DATA_DIR", app_dir.to_string_lossy().to_string());
  let db =
    treq_lib::db::Database::new(app_dir.join("treq.db")).expect("failed to open benchmark app db");
  db.init().expect("failed to initialize benchmark app db");
  (repo, workspace_dir)
}

fn list(repo: &TestRepo, workspace_id: i64) {
  treq_lib::core::list_commits(
    std::hint::black_box(&repo.repo_path),
    std::hint::black_box(Some(workspace_id)),
    true,
    None,
    None,
  )
  .expect("list_commits failed");
}

fn bench_commits_log(c: &mut Criterion) {
  let mut group = c.benchmark_group("commits_log");
  group.sample_size(20);

  // The first read caches each commit's diff stat.
  group.bench_function("30_commits_cold", |b| {
    // By reference, so deleting the temp repo stays out of the timing.
    b.iter_batched_ref(
      setup_commits_log,
      |(repo, workspace_id)| list(repo, *workspace_id),
      BatchSize::PerIteration,
    );
  });

  let (repo, workspace_id) = setup_commits_log();
  list(&repo, workspace_id);
  group.bench_function("30_commits_warm", |b| {
    b.iter(|| list(&repo, workspace_id));
  });

  // A workspace of 10 commits over 2,000 on the default branch.
  let (repo, workspace_id) = setup_large_log(2000, 10);
  list(&repo, workspace_id);
  group.bench_function("history_2000_warm", |b| {
    b.iter(|| list(&repo, workspace_id));
  });

  // A branch of 300 commits.
  let (repo, workspace_id) = setup_large_log(10, 300);
  list(&repo, workspace_id);
  group.bench_function("own_300_warm", |b| {
    b.iter(|| list(&repo, workspace_id));
  });

  group.finish();
}

/// Reads that find where the home checkout's branch forked from the
/// default branch, over a long shared history.
fn bench_home_fork_point(c: &mut Criterion) {
  let mut group = c.benchmark_group("home_fork_point");
  group.sample_size(10);
  for history in [2000, 10000] {
    let (repo, workspace_dir) = setup_home_diverged(history);
    let default_branch = repo.default_branch().to_string();
    let log = treq_lib::core::list_commits(&repo.repo_path, None, false, None, Some(20))
      .expect("list_commits failed");
    assert!(log.merge_base_id.is_some(), "the fork point is found");
    let committed = treq_lib::jj::jj_get_committed_files(&workspace_dir, Some(&default_branch))
      .expect("committed files failed");
    assert_eq!(committed.len(), 5, "the workspace's own files");
    group.bench_function(format!("diverged_log_{history}"), |b| {
      b.iter(|| {
        treq_lib::core::list_commits(&repo.repo_path, None, false, None, Some(20))
          .expect("list_commits failed")
      });
    });
    group.bench_function(format!("dry_run_rebase_{history}"), |b| {
      b.iter(|| {
        treq_lib::jj::jj_dry_run_home_repo_rebase(&repo.repo_path, "feature", &default_branch)
          .expect("dry run failed")
      });
    });
    group.bench_function(format!("committed_files_{history}"), |b| {
      b.iter(|| {
        treq_lib::jj::jj_get_committed_files(&workspace_dir, Some(&default_branch))
          .expect("committed files failed")
      });
    });
  }
  group.finish();
}

criterion_group!(benches, bench_commits_log, bench_home_fork_point);
criterion_main!(benches);
