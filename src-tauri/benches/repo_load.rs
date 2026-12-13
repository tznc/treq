#![expect(
  clippy::unwrap_used,
  clippy::let_underscore_must_use,
  clippy::expect_used,
  reason = "test code"
)]
//! What one jj repo load costs, and which part of it: Treq loads the repo
//! from disk on every jj read and write (no in-process cache), so this is the
//! floor under every `jj::*` call. Repos of 100, 2k and 10k commits, with 5
//! and 50 workspaces.
//!
//! `full` is `jj_working_copy_commit_hex`: one `load_workspace_repo` and a
//! commit read. The parts call jj-lib the same way that function does.
//! `parallel_commit_diff` reads a 300-file commit's diff from 4 workspaces,
//! one after another and on 4 threads: what a repo cache that shares one Git
//! backend (and its object lock) across threads would contend on.

use criterion::{criterion_group, criterion_main, Criterion};
use futures::executor::block_on;
use jj_lib::config::{ConfigLayer, ConfigSource, StackedConfig};
use jj_lib::repo::StoreFactories;
use jj_lib::settings::UserSettings;
use jj_lib::workspace::{default_working_copy_factories, Workspace};
use std::path::Path;

#[path = "../tests/common/mod.rs"]
mod e2e_test_helpers;
use e2e_test_helpers::TestRepo;

/// A repo whose default branch has `commits` commits, with `workspaces`
/// Treq workspaces. Returns the repo and one workspace's path.
fn setup(commits: usize, workspaces: usize) -> (TestRepo, String) {
  let repo = TestRepo::new_without_init().expect("failed to init test repo");
  {
    let git = gix::open(&repo.repo_path).expect("open git repo");
    let head = git.head_commit().expect("head commit");
    let tree = head.tree_id().expect("head tree").detach();
    let mut parent = head.id;
    for index in 1..commits {
      parent = git
        .new_commit(format!("History {index}"), tree, [parent])
        .expect("write commit")
        .id;
    }
    let branch = git
      .head_name()
      .expect("head name")
      .expect("HEAD on a branch");
    git
      .reference(
        branch,
        parent,
        gix::refs::transaction::PreviousValue::Any,
        "bench history",
      )
      .expect("move branch");
  }
  treq_lib::core::init(&repo.repo_path).expect("treq init");
  let mut path = String::new();
  for index in 1..=workspaces {
    let workspace = treq_lib::core::create_workspace(
      &repo.repo_path,
      &format!("feat/load-{index}"),
      None,
      None,
      None,
      None,
      None,
    )
    .expect("failed to create workspace");
    path = repo.workspace_full_path(&workspace);
  }
  (repo, path)
}

fn settings() -> UserSettings {
  let mut config = StackedConfig::with_defaults();
  config.add_layer(
    ConfigLayer::parse(
      ConfigSource::User,
      "user.name = \"Bench\"\nuser.email = \"bench@example.com\"\noperation.hostname = \"bench\"\noperation.username = \"bench\"\n",
    )
    .expect("config layer"),
  );
  UserSettings::from_config(config).expect("settings")
}

fn load_workspace(settings: &UserSettings, path: &str) -> Workspace {
  Workspace::load(
    settings,
    Path::new(path),
    &StoreFactories::default(),
    &default_working_copy_factories(),
  )
  .expect("load workspace")
}

fn bench_repo_load(c: &mut Criterion) {
  let mut group = c.benchmark_group("repo_load");
  group.sample_size(30);
  let args: Vec<String> = std::env::args().skip(1).collect();
  let filter = args
    .iter()
    .enumerate()
    .rfind(|(i, a)| {
      !a.starts_with('-') && (*i == 0 || !args[i - 1].starts_with("--") || args[i - 1] == "--bench")
    })
    .map(|(_, a)| a.clone());
  let settings = settings();
  for commits in [100, 2_000, 10_000] {
    for workspaces in [5, 50] {
      let prefix = format!("{commits}c_{workspaces}w");
      if filter
        .as_deref()
        .is_some_and(|f| !format!("repo_load/{prefix}/").contains(f) && !f.contains(&prefix))
      {
        continue;
      }
      let (repo, ws_path) = setup(commits, workspaces);
      let workspace = load_workspace(&settings, &ws_path);
      let loader = workspace.repo_loader().clone();
      let loaded = block_on(loader.load_at_head()).expect("load at head");
      let op = loaded.operation().clone();

      group.bench_function(format!("{prefix}/full_workspace"), |b| {
        b.iter(|| treq_lib::jj::jj_working_copy_commit_hex(std::hint::black_box(&ws_path)).unwrap())
      });
      group.bench_function(format!("{prefix}/full_home"), |b| {
        b.iter(|| {
          treq_lib::jj::jj_working_copy_commit_hex(std::hint::black_box(&repo.repo_path)).unwrap()
        })
      });
      group.bench_function(format!("{prefix}/workspace_load"), |b| {
        b.iter(|| load_workspace(&settings, std::hint::black_box(&ws_path)))
      });
      group.bench_function(format!("{prefix}/load_at_head"), |b| {
        b.iter(|| block_on(loader.load_at_head()).unwrap())
      });
      group.bench_function(format!("{prefix}/index_at_op"), |b| {
        b.iter(|| block_on(loader.index_store().get_index_at_op(&op, loader.store())).unwrap())
      });
      group.bench_function(format!("{prefix}/op_heads"), |b| {
        b.iter(|| block_on(loader.op_heads_store().get_op_heads()).unwrap())
      });
      group.bench_function(format!("{prefix}/gix_open"), |b| {
        b.iter(|| gix::open(std::hint::black_box(&repo.repo_path)).unwrap())
      });
      drop(loaded);
    }
  }
  group.finish();
}

fn bench_parallel_reads(c: &mut Criterion) {
  let mut group = c.benchmark_group("repo_load_parallel");
  group.sample_size(20);
  let repo = TestRepo::new().expect("failed to init test repo");
  let body: String = (0..60).map(|line| format!("line {line}\n")).collect();
  for index in 0..300 {
    repo
      .create_file(&format!("src/dir_{}/file_{index}.txt", index % 30), &body)
      .expect("write file");
  }
  repo
    .commit_file("README.md", "big\n", "add 300 files")
    .expect("commit files");
  let workspaces: Vec<String> = (1..=4)
    .map(|index| {
      let workspace = repo
        .create_workspace_simple(&format!("feat/parallel-{index}"))
        .expect("failed to create workspace");
      repo.workspace_full_path(&workspace)
    })
    .collect();
  let revision = repo.default_branch().to_string();
  let diff = |path: &str| {
    let diff = treq_lib::jj::jj_get_commit_diff(path, &revision, "diff").expect("commit diff");
    std::hint::black_box(diff);
  };
  group.bench_function("commit_diff_4_sequential", |b| {
    b.iter(|| workspaces.iter().for_each(|path| diff(path)))
  });
  group.bench_function("commit_diff_4_threads", |b| {
    b.iter(|| {
      std::thread::scope(|scope| {
        for path in &workspaces {
          scope.spawn(|| diff(path));
        }
      })
    })
  });
  group.finish();
}

criterion_group!(benches, bench_repo_load, bench_parallel_reads);
criterion_main!(benches);
