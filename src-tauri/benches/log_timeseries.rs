#![expect(clippy::unwrap_used, reason = "test code")]
//! What the Logs tab's chart reads: check-log lines counted per time bucket
//! and severity, from 100k lines one second apart (about 28 hours).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use tempfile::TempDir;
use treq_lib::core::checks_logs::{
  format_timestamp, make_log_line, query_log_timeseries, LogQuery, LogWriter,
};

/// The chart's column cap (`MAX_COLUMNS` in the Logs tab).
const MAX_BUCKETS: i64 = 200;

fn setup(lines: u64) -> (TempDir, String) {
  let dir = TempDir::new().unwrap();
  let repo = dir.path().to_string_lossy().to_string();
  let writer = LogWriter::create(&repo, 1, "build").unwrap();
  for i in 0..lines {
    let level = if i % 10 == 4 { "error" } else { "info" };
    writer
      .write_line(&make_log_line(
        format_timestamp(1_785_000_000_000_000_000 + i * 1_000_000_123),
        (i / 500) as i64,
        "build",
        (i % 5) as i64,
        "cargo test",
        "stdout",
        level,
        &format!("   Compiling crate-{i} v0.{i}.3"),
      ))
      .unwrap();
  }
  (dir, repo)
}

fn bench(c: &mut Criterion) {
  let mut group = c.benchmark_group("log_timeseries");
  group.sample_size(10);
  let (_dir, repo) = setup(100_000);
  let all = LogQuery::default();
  group.bench_function("100k_lines/all", |b| {
    b.iter(|| black_box(query_log_timeseries(&repo, &all, MAX_BUCKETS).unwrap()))
  });
  group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
