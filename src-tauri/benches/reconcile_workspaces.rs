#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
//! Reconciling every workspace's working copy after a rewrite, which a
//! commit, abandon or rebase runs, with 5 and 25 workspaces that the rewrite
//! did not touch.

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

fn setup(count: usize) -> (TestRepo, treq_lib::local_db::Workspace) {
  let repo = TestRepo::new().expect("failed to init test repo");
  let mut last = None;
  for index in 1..=count {
    last = Some(
      repo
        .create_workspace_simple(&format!("feat/reconcile-{index}"))
        .expect("failed to create workspace"),
    );
  }
  (repo, last.expect("at least one workspace"))
}

fn bench_reconcile_workspaces(c: &mut Criterion) {
  let mut group = c.benchmark_group("reconcile_workspaces");
  group.sample_size(20);
  for count in [5, 25] {
    let (repo, workspace) = setup(count);
    group.bench_function(format!("reconcile_all/{count}_workspaces"), |b| {
      b.iter(|| {
        treq_lib::jj::reconcile_all_workspaces_after_rewrite(
          std::hint::black_box(&repo.repo_path),
          None,
        )
        .unwrap()
      })
    });
    let path = repo.workspace_full_path(&workspace);
    let edits = AtomicUsize::new(0);
    group.bench_function(format!("commit/{count}_workspaces"), |b| {
      b.iter_batched(
        || {
          let edit = edits.fetch_add(1, Ordering::Relaxed);
          fs::write(format!("{path}/edit.txt"), format!("edit {edit}\n")).expect("write edit");
        },
        |()| {
          treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, "bench commit")
            .expect("commit_workspace failed")
        },
        BatchSize::PerIteration,
      )
    });
  }
  group.finish();
}

criterion_group!(benches, bench_reconcile_workspaces);
criterion_main!(benches);
