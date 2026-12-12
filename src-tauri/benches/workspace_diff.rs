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

fn write_workspace_file(
  repo: &TestRepo,
  ws: &treq_lib::local_db::Workspace,
  path: &str,
  content: &str,
) {
  let dir = repo.workspaces_dir().join(&ws.workspace_path);
  let full = dir.join(path);
  fs::create_dir_all(full.parent().expect("workspace file should have a parent"))
    .expect("failed to create parent directories");
  fs::write(full, content).expect("failed to write workspace file");
}

fn setup_workspace_diff() -> (TestRepo, i64) {
  let repo = TestRepo::new().expect("failed to init test repo");
  repo
    .commit_file("target.txt", "target content\n", "target baseline")
    .expect("failed to create target baseline");

  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat-bench-diff",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");

  write_workspace_file(&repo, &workspace, "f1.txt", "first committed file\n");
  treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, "Add f1")
    .expect("failed to commit first diff file");

  write_workspace_file(
    &repo,
    &workspace,
    "nested/f2.txt",
    "second committed file\n",
  );
  treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, "Add f2")
    .expect("failed to commit second diff file");

  write_workspace_file(&repo, &workspace, "uncommitted.txt", "working copy only\n");

  init_bench_app_db(&repo);
  (repo, workspace.id)
}

fn fifty_added_lines() -> String {
  (1..=50)
    .map(|line| format!("added line {line}"))
    .collect::<Vec<_>>()
    .join("\n")
    + "\n"
}

fn setup_workspace_diff_ten_files_fifty_added_lines() -> (TestRepo, i64) {
  let repo = TestRepo::new().expect("failed to init test repo");
  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat-bench-diff-10-files",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");

  let content = fifty_added_lines();
  for index in 1..=10 {
    write_workspace_file(&repo, &workspace, &format!("added-{index}.txt"), &content);
  }

  init_bench_app_db(&repo);
  (repo, workspace.id)
}

/// A repo of 2,000 tracked files with one edit in the workspace: the reload
/// walks the whole working copy to snapshot it.
fn setup_workspace_diff_2000_files() -> (TestRepo, i64) {
  let repo = TestRepo::new().expect("failed to init test repo");
  for index in 0..2000 {
    repo
      .create_file(
        &format!("src/module_{}/file_{index}.rs", index % 40),
        &format!("pub const VALUE: usize = {index};\n"),
      )
      .expect("failed to write tracked file");
  }
  repo
    .commit_file("README.md", "bench\n", "track 2,000 files")
    .expect("failed to commit tracked files");

  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat-bench-diff-2000-files",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");
  write_workspace_file(&repo, &workspace, "src/module_0/file_0.rs", "edited\n");

  init_bench_app_db(&repo);
  (repo, workspace.id)
}

/// The 2,000-file repo with 500 of its files edited in the workspace: a
/// large working-copy change, as after a refactor or a codegen run.
fn setup_workspace_diff_2000_files_500_edits() -> (TestRepo, i64) {
  let (repo, workspace_id) = setup_workspace_diff_2000_files();
  let workspace = treq_lib::local_db::get_workspace_by_id(&repo.repo_path, workspace_id)
    .expect("failed to read workspace")
    .expect("workspace should exist");
  for index in 0..500 {
    write_workspace_file(
      &repo,
      &workspace,
      &format!("src/module_{}/file_{index}.rs", index % 40),
      &format!("pub const VALUE: usize = {};\n", index + 1),
    );
  }
  (repo, workspace_id)
}

fn init_bench_app_db(repo: &TestRepo) {
  let app_dir: PathBuf = repo.temp_dir.path().join("app-data");
  fs::create_dir_all(&app_dir).expect("failed to create benchmark app dir");
  std::env::set_var("TREQ_APP_DATA_DIR", app_dir.to_string_lossy().to_string());

  let db =
    treq_lib::db::Database::new(app_dir.join("treq.db")).expect("failed to open benchmark app db");
  db.init().expect("failed to initialize benchmark app db");
  db.set_setting("conflict_marker_style", "git")
    .expect("failed to set benchmark conflict style");
}

fn bench_workspace_diff(c: &mut Criterion) {
  let mut group = c.benchmark_group("workspace_diff");
  group.sample_size(20);

  group.bench_function("committed_changes", |b| {
    // By reference, so deleting the temp repo stays out of the timing.
    b.iter_batched_ref(
      setup_workspace_diff,
      |(repo, workspace_id)| {
        treq_lib::core::workspace_diff(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(*workspace_id),
        )
        .expect("workspace_diff failed");
      },
      BatchSize::PerIteration,
    );
  });

  group.bench_function("10_files_50_added_lines_each", |b| {
    // By reference, so deleting the temp repo stays out of the timing.
    b.iter_batched_ref(
      setup_workspace_diff_ten_files_fifty_added_lines,
      |(repo, workspace_id)| {
        treq_lib::core::workspace_diff(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(*workspace_id),
        )
        .expect("workspace_diff failed");
      },
      BatchSize::PerIteration,
    );
  });

  group.bench_function("repo_2000_files_one_edit", |b| {
    // By reference, so deleting the temp repo stays out of the timing.
    b.iter_batched_ref(
      setup_workspace_diff_2000_files,
      |(repo, workspace_id)| {
        treq_lib::core::workspace_diff(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(*workspace_id),
        )
        .expect("workspace_diff failed");
      },
      BatchSize::PerIteration,
    );
  });

  group.bench_function("repo_2000_files_500_edits", |b| {
    // By reference, so deleting the temp repo stays out of the timing.
    b.iter_batched_ref(
      setup_workspace_diff_2000_files_500_edits,
      |(repo, workspace_id)| {
        treq_lib::core::workspace_diff(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(*workspace_id),
        )
        .expect("workspace_diff failed");
      },
      BatchSize::PerIteration,
    );
  });

  group.finish();
}

/// One batch of the Changes tab's hunk reads (`BATCH` files) after a reload.
fn bench_file_hunks_batch(c: &mut Criterion) {
  let mut group = c.benchmark_group("file_hunks_batch");
  group.sample_size(10);

  group.bench_function("32_of_500_edits_in_2000_files", |b| {
    let paths: Vec<String> = (0..32)
      .map(|index| format!("src/module_{}/file_{index}.rs", index % 40))
      .collect();
    // By reference, so deleting the temp repo stays out of the timing.
    b.iter_batched_ref(
      setup_workspace_diff_2000_files_500_edits,
      |(repo, workspace_id)| {
        treq_lib::core::list_file_hunks_batch(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(Some(*workspace_id)),
          paths.clone(),
          "git",
          None,
        )
        .expect("list_file_hunks_batch failed");
      },
      BatchSize::PerIteration,
    );
  });

  // As the Changes tab reads after a reload: from the diff's trees.
  group.bench_function("32_of_500_edits_in_2000_files_from_trees", |b| {
    let paths: Vec<String> = (0..32)
      .map(|index| format!("src/module_{}/file_{index}.rs", index % 40))
      .collect();
    b.iter_batched_ref(
      || {
        let (repo, workspace_id) = setup_workspace_diff_2000_files_500_edits();
        let token = treq_lib::core::workspaces::workspace_cli_diff(&repo.repo_path, workspace_id)
          .expect("workspace_diff failed")
          .working_copy_token
          .expect("a token");
        (repo, workspace_id, token)
      },
      |(repo, workspace_id, token)| {
        treq_lib::core::list_file_hunks_batch(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(Some(*workspace_id)),
          paths.clone(),
          "git",
          Some(token),
        )
        .expect("list_file_hunks_batch failed");
      },
      BatchSize::PerIteration,
    );
  });

  group.finish();
}

/// A commit that edits 10 lines in each of 300 files of 200 lines and
/// rewrites (or adds) `large.txt`, 600 lines whose diff the Commits tab
/// defers until it opens. Returns the commit's change id.
fn setup_wide_commit(large_in_base: bool) -> (TestRepo, i64, String) {
  let repo = TestRepo::new().expect("failed to init test repo");
  let text = |edited: usize| {
    (0..200)
      .map(|line| {
        let value = if line % 20 == 0 { edited } else { 0 };
        format!("pub const L{line}: usize = {value};\n")
      })
      .collect::<String>()
  };
  let large = |version: usize| -> String {
    (0..600)
      .map(|line| format!("large line {line} v{version}\n"))
      .collect()
  };
  for index in 0..300 {
    repo
      .create_file(
        &format!("src/module_{}/file_{index}.rs", index % 20),
        &text(0),
      )
      .expect("failed to write tracked file");
  }
  if large_in_base {
    repo
      .create_file("large.txt", &large(0))
      .expect("failed to write large file");
  }
  repo
    .commit_file("README.md", "bench\n", "track 300 files")
    .expect("failed to commit tracked files");
  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat-bench-wide-commit",
    None,
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");
  for index in 0..300 {
    write_workspace_file(
      &repo,
      &workspace,
      &format!("src/module_{}/file_{index}.rs", index % 20),
      &text(1),
    );
  }
  write_workspace_file(&repo, &workspace, "large.txt", &large(1));
  treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, "Wide")
    .expect("failed to commit wide change");
  init_bench_app_db(&repo);
  let log = treq_lib::core::list_commits(&repo.repo_path, Some(workspace.id), false, None, None)
    .expect("list_commits failed");
  let change_id = log
    .commits
    .iter()
    .find(|commit| commit.description == "Wide")
    .expect("the wide commit")
    .change_id
    .clone();
  (repo, workspace.id, change_id)
}

/// Opening the deferred file of a commit that touches 301 files.
fn bench_commit_file_diff(c: &mut Criterion) {
  let mut group = c.benchmark_group("commit_file_diff");
  group.sample_size(20);
  for (name, large_in_base) in [("modified", true), ("added", false)] {
    group.bench_function(format!("1_of_301_files_{name}"), |b| {
      let (repo, workspace_id, change_id) = setup_wide_commit(large_in_base);
      b.iter(|| {
        treq_lib::core::get_commit_file_diff_with_conflict_style(
          &repo.repo_path,
          Some(workspace_id),
          &change_id,
          "large.txt",
          "git",
        )
        .expect("get_commit_file_diff failed")
      });
    });
  }
  group.finish();
}

criterion_group!(
  benches,
  bench_workspace_diff,
  bench_file_hunks_batch,
  bench_commit_file_diff
);
criterion_main!(benches);
