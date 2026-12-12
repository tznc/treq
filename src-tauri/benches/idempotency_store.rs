#![expect(clippy::expect_used, reason = "test code")]

use criterion::{criterion_group, criterion_main, Criterion};
use treq_lib::core::idempotency_store::{IdempotencyStore, DEFAULT_RETENTION, DEFAULT_STALE_AFTER};

/// The store traffic of one keyed remote mutation (`with_idempotency_key`):
/// open, claim, complete, clean up.
fn bench_keyed_mutation(c: &mut Criterion) {
  let temp = tempfile::TempDir::new().expect("tempdir");
  let db_path = temp.path().join(".treq").join("local.db");
  let mut key = 0u64;
  let mut group = c.benchmark_group("idempotency_store");
  group.bench_function("keyed_mutation", |b| {
    b.iter(|| {
      key += 1;
      let key = format!("key-{key}");
      let store = IdempotencyStore::open_at(&db_path).expect("open");
      let claim = store
        .claim_or_replay("workspace.create", &key, "fp", DEFAULT_STALE_AFTER, || {
          panic!("a fresh key needs no recovery")
        })
        .expect("claim");
      assert_eq!(claim, None);
      store
        .complete("workspace.create", &key, &serde_json::json!({"id": 42}))
        .expect("complete");
      store.cleanup(DEFAULT_RETENTION).expect("cleanup");
    });
  });
  group.finish();
}

criterion_group!(benches, bench_keyed_mutation);
criterion_main!(benches);
