#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
use criterion::{criterion_group, criterion_main, BatchSize, Criterion};

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

fn setup_delete_workspace() -> (TestRepo, i64) {
  let repo = TestRepo::new().expect("failed to init test repo");
  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    "feat/delete-bench",
    Some("delete bench workspace".to_string()),
    None,
    None,
    None,
    None,
  )
  .expect("failed to create workspace");

  (repo, workspace.id)
}

fn bench_delete_workspace(c: &mut Criterion) {
  let mut group = c.benchmark_group("delete_workspace");
  group.sample_size(20);

  group.bench_function("default", |b| {
    b.iter_batched_ref(
      setup_delete_workspace,
      |(repo, workspace_id)| {
        treq_lib::core::delete_workspace(
          std::hint::black_box(&repo.repo_path),
          std::hint::black_box(workspace_id),
        )
        .expect("delete_workspace failed");
      },
      BatchSize::PerIteration,
    );
  });

  group.finish();
}

/// Deleting a workspace row cascades to its sessions and their prompt
/// history. The database holds 40 workspaces, each with 5 sessions and 500
/// prompts of 1.5 KB: 20,000 prompts in all.
fn bench_delete_workspace_row_20k_prompts(c: &mut Criterion) {
  use treq_lib::local_db::{add_prompt_history, add_session, add_workspace, delete_workspace};
  let temp = tempfile::TempDir::new().expect("tempdir");
  let repo = temp.path().to_str().expect("utf8 path");
  let body = "x".repeat(1500);
  let add = |index: usize| -> i64 {
    let name = format!("ws-{index}");
    let id = add_workspace(repo, name.clone(), name.clone(), name, None, None, None).unwrap();
    let sessions: Vec<i64> = (0..5)
      .map(|_| add_session(repo, Some(id), "session".into()).unwrap())
      .collect();
    for prompt in 0..500 {
      add_prompt_history(repo, Some(id), Some(sessions[prompt % 5]), &body, None).unwrap();
    }
    id
  };
  for index in 0..40 {
    add(index);
  }

  let mut group = c.benchmark_group("delete_workspace_row");
  group.sample_size(10);
  let mut next = 40;
  group.bench_function("20k_prompts", |b| {
    b.iter_batched(
      || {
        next += 1;
        add(next)
      },
      |id| delete_workspace(repo, id).expect("delete_workspace failed"),
      BatchSize::PerIteration,
    );
  });
  group.finish();
}

criterion_group!(
  benches,
  bench_delete_workspace,
  bench_delete_workspace_row_20k_prompts
);
criterion_main!(benches);
