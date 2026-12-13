#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
//! The New workspaces dialog plans its text on every keystroke: 20 lines,
//! half branch names and half titles, some stacked.

use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

fn text(lines: usize) -> String {
  (0..lines)
    .map(|i| {
      let indent = if i % 4 == 3 { "  " } else { "" };
      if i % 2 == 0 {
        format!("{indent}feat/plan-{i}")
      } else {
        format!("{indent}Fix the login bug number {i}")
      }
    })
    .collect::<Vec<_>>()
    .join("\n")
}

fn bench(c: &mut Criterion) {
  let mut group = c.benchmark_group("new_workspaces_plan");
  group.sample_size(20);
  let repo = TestRepo::new().expect("test repo");
  for lines in [5, 20] {
    let text = text(lines);
    let rows = treq_lib::core::new_workspaces::plan(&repo.repo_path, &text, None).expect("plan");
    assert_eq!(rows.len(), lines);
    group.bench_function(format!("{lines}_lines"), |b| {
      b.iter(|| {
        black_box(treq_lib::core::new_workspaces::plan(&repo.repo_path, &text, None).expect("plan"))
      })
    });
  }
  group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
