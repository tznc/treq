#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
//! Reads that only need the repo directory or the operation head: the
//! change marker a remote client polls every 10-15 s, and the home
//! reconciliation that runs before each home working-copy read. Five
//! workspaces, each with an uncommitted file.

use criterion::{criterion_group, criterion_main, Criterion};
use std::fs;

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

fn setup() -> (TestRepo, String) {
  let repo = TestRepo::new().expect("failed to init test repo");
  let mut path = String::new();
  for index in 1..=5 {
    let workspace = treq_lib::core::create_workspace(
      &repo.repo_path,
      &format!("feat/marker-{index}"),
      None,
      None,
      None,
      None,
      None,
    )
    .expect("failed to create workspace");
    path = repo.workspace_full_path(&workspace);
    fs::write(format!("{path}/marker-{index}.txt"), "agent edit\n")
      .expect("failed to write workspace file");
  }
  fs::write(format!("{}/home.txt", repo.repo_path), "home edit\n").expect("write home file");
  (repo, path)
}

fn bench_change_marker(c: &mut Criterion) {
  let mut group = c.benchmark_group("change_marker");
  group.sample_size(30);
  let (repo, workspace) = setup();
  let home = repo.repo_path.as_str();
  let workspace = workspace.as_str();

  group.bench_function("head_operation_id_workspace", |b| {
    b.iter(|| treq_lib::jj::jj_head_operation_id(std::hint::black_box(workspace)).unwrap())
  });
  group.bench_function("head_operation_id_home", |b| {
    b.iter(|| treq_lib::jj::jj_head_operation_id(std::hint::black_box(home)).unwrap())
  });
  // `WorkspaceChangeMarker`, as a remote client polls it.
  for (name, path) in [("workspace", workspace), ("home", home)] {
    group.bench_function(format!("marker_{name}"), |b| {
      b.iter(|| {
        (
          treq_lib::jj::jj_snapshot_head_operation_id(path).unwrap(),
          treq_lib::jj::jj_get_change_id(path, "@").ok(),
        )
      })
    });
  }
  group.bench_function("changed_files_home", |b| {
    b.iter(|| treq_lib::jj::jj_get_changed_files(std::hint::black_box(home)).unwrap())
  });
  group.finish();
}

criterion_group!(benches, bench_change_marker);
criterion_main!(benches);
