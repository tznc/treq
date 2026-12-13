#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
//! The home repo's branch, as every repo window detail read asks for it:
//! the first read of a new repo, and a read with nothing changed since the
//! last one (the op-heads watcher's steady state).

use criterion::{criterion_group, criterion_main, BatchSize, Criterion, SamplingMode};
use std::hint::black_box;

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

fn bench(c: &mut Criterion) {
  let mut group = c.benchmark_group("repo_current_branch");
  group.sample_size(20);
  group.sampling_mode(SamplingMode::Flat);
  group.bench_function("cold", |b| {
    b.iter_batched(
      || TestRepo::new().expect("test repo"),
      |repo| {
        black_box(treq_lib::core::get_repo_current_branch(&repo.repo_path).expect("branch"));
        repo
      },
      BatchSize::PerIteration,
    )
  });
  let repo = TestRepo::new().expect("test repo");
  treq_lib::core::get_repo_current_branch(&repo.repo_path).expect("first read");
  group.bench_function("unchanged", |b| {
    b.iter(|| black_box(treq_lib::core::get_repo_current_branch(&repo.repo_path).expect("branch")))
  });
  group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
