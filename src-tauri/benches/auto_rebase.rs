#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
use criterion::{criterion_group, criterion_main, BatchSize, BenchmarkId, Criterion, SamplingMode};
use std::fs;

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

fn create_workspace_with_target(
  repo: &TestRepo,
  branch: &str,
  target: &str,
) -> treq_lib::local_db::Workspace {
  let workspace = treq_lib::core::create_workspace(
    &repo.repo_path,
    branch,
    Some(format!("bench workspace for {branch}")),
    None,
    Some(target),
    None,
    None,
  )
  .unwrap_or_else(|e| panic!("failed to create workspace '{branch}': {e}"));

  treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, workspace.id, target)
    .unwrap_or_else(|e| panic!("failed to set target branch for '{branch}': {e}"));

  treq_lib::local_db::get_workspace_by_id(&repo.repo_path, workspace.id)
    .expect("workspace db lookup should succeed")
    .expect("workspace should exist after creation")
}

fn commit_workspace_file(
  repo: &TestRepo,
  workspace: &treq_lib::local_db::Workspace,
  file_name: &str,
  content: &str,
  message: &str,
) {
  let workspace_path = repo.workspaces_dir().join(&workspace.workspace_path);
  fs::write(workspace_path.join(file_name), content)
    .unwrap_or_else(|e| panic!("failed to write '{file_name}': {e}"));

  treq_lib::core::commit_workspace(&repo.repo_path, workspace.id, message)
    .unwrap_or_else(|e| panic!("failed to commit in '{}': {e}", workspace.branch_name));
}

fn setup_auto_rebase_hierarchy(repo: &TestRepo, levels: usize) -> Vec<String> {
  let mut targets = Vec::with_capacity(levels);
  let mut parent_branch = "main".to_string();

  for level in 1..=levels {
    let branch = format!("feat/bench-level-{level}");
    let workspace = create_workspace_with_target(repo, &branch, &parent_branch);

    commit_workspace_file(
      repo,
      &workspace,
      &format!("level-{level}.txt"),
      &format!("benchmark content for level {level}\n"),
      &format!("bench commit level {level}"),
    );

    targets.push(parent_branch.clone());
    parent_branch = branch;
  }

  repo
    .commit_file(
      "main-update.txt",
      "advance main so the hierarchy needs rebasing\n",
      "Advance main for auto_rebase benchmark",
    )
    .expect("failed to advance main branch");

  targets
}

fn bench_auto_rebase_two_levels(c: &mut Criterion) {
  let mut group = c.benchmark_group("auto_rebase_2_levels");
  group.sample_size(10);

  group.bench_function("hierarchy", |b| {
    b.iter_batched_ref(
      || {
        let repo = TestRepo::new().expect("failed to init test repo");
        let targets = setup_auto_rebase_hierarchy(&repo, 2);
        (repo, targets)
      },
      |(repo, targets)| {
        for target in targets {
          treq_lib::auto_rebase::rebase_workspaces_for_target(
            std::hint::black_box(&repo.repo_path),
            std::hint::black_box(target),
            std::hint::black_box("diff"),
          )
          .expect("auto_rebase failed");
        }
      },
      BatchSize::PerIteration,
    );
  });

  group.finish();
}

fn bench_auto_rebase_four_levels(c: &mut Criterion) {
  let mut group = c.benchmark_group("auto_rebase_4_levels");
  group.sample_size(10);

  group.bench_function("hierarchy", |b| {
    b.iter_batched_ref(
      || {
        let repo = TestRepo::new().expect("failed to init test repo");
        let targets = setup_auto_rebase_hierarchy(&repo, 4);
        (repo, targets)
      },
      |(repo, targets)| {
        for target in targets {
          treq_lib::auto_rebase::rebase_workspaces_for_target(
            std::hint::black_box(&repo.repo_path),
            std::hint::black_box(target),
            std::hint::black_box("diff"),
          )
          .expect("auto_rebase failed");
        }
      },
      BatchSize::PerIteration,
    );
  });

  group.finish();
}

/// A stack of `depth` committed workspaces on the default branch, with
/// origin's default branch one commit ahead. Returns the leaf's id.
fn setup_behind_stack(repo: &TestRepo, depth: usize) -> i64 {
  let mut target = repo.default_branch().to_string();
  let mut leaf = 0;
  for level in 1..=depth {
    let branch = format!("feat/subtree-{level}");
    let source = (level > 1).then_some(target.as_str());
    let workspace = repo
      .create_workspace_with_commit(&branch, &format!("level-{level}.txt"), "work\n", source)
      .unwrap();
    treq_lib::local_db::update_workspace_target_branch(&repo.repo_path, workspace.id, &target)
      .unwrap();
    target = branch;
    leaf = workspace.id;
  }
  repo
    .remote_commit_file("advance.txt", "new\n", "Advance main")
    .unwrap();
  leaf
}

/// A manual rebase of a whole stack behind origin, with a local file remote.
fn bench_subtree_force_rebase(c: &mut Criterion) {
  let mut group = c.benchmark_group("auto_rebase_subtree_force");
  group.sample_size(10);
  group.sampling_mode(SamplingMode::Flat);

  for depth in [5, 10] {
    group.bench_with_input(BenchmarkId::from_parameter(depth), &depth, |b, &depth| {
      b.iter_batched_ref(
        || {
          let repo = TestRepo::with_remote().unwrap();
          let leaf = setup_behind_stack(&repo, depth);
          (repo, leaf)
        },
        |(repo, leaf)| {
          let result = treq_lib::auto_rebase::rebase_root_subtree_from_workspace_force(
            &repo.repo_path,
            *leaf,
            "main",
            "diff",
          )
          .unwrap()
          .unwrap();
          assert!(
            result.rebase_result.success,
            "{}",
            result.rebase_result.message
          );
        },
        BatchSize::PerIteration,
      );
    });
  }

  group.finish();
}

criterion_group!(
  benches,
  bench_auto_rebase_two_levels,
  bench_auto_rebase_four_levels,
  bench_subtree_force_rebase
);
criterion_main!(benches);
