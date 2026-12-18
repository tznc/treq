use crate::common::TestRepo;
use std::path::Path;
use std::sync::{Arc, Barrier};
use treq_lib::jj;

fn op_heads(repo_path: &str) -> usize {
  std::fs::read_dir(Path::new(repo_path).join(".jj/repo/op_heads/heads"))
    .unwrap()
    .count()
}

/// Workspaces of one repo share its operation log: snapshots of sibling
/// workspaces at the same moment must not fork it into divergent heads.
#[test]
fn concurrent_snapshots_of_sibling_workspaces_do_not_diverge() {
  let repo = TestRepo::new().unwrap();
  let paths: Vec<String> = (0..4)
    .map(|i| {
      let ws = repo
        .create_workspace_simple(&format!("feat/snap-{i}"))
        .unwrap();
      repo.workspace_full_path(&ws)
    })
    .collect();

  for round in 0..10 {
    let barrier = Arc::new(Barrier::new(paths.len()));
    let threads: Vec<_> = paths
      .iter()
      .cloned()
      .map(|path| {
        let barrier = barrier.clone();
        std::thread::spawn(move || {
          TestRepo::write_workspace_file(&path, "edit.txt", &format!("round {round}")).unwrap();
          barrier.wait();
          jj::jj_get_changed_files(&path).unwrap();
        })
      })
      .collect();
    for t in threads {
      t.join().unwrap();
    }
    assert_eq!(
      op_heads(&repo.repo_path),
      1,
      "op log diverged in round {round}"
    );
  }
}

/// A build deletes a committed output folder while Treq's views read the same
/// workspace at once (status, log, conflicts, file index). Each read snapshots
/// the working copy; none may fork the op log or write a deleted file back.
#[test]
fn concurrent_reads_during_a_bulk_delete_do_not_restore_files() {
  let repo = TestRepo::new().unwrap();
  let ws = repo.create_workspace_simple("feat/dist").unwrap();
  let path = repo.workspace_full_path(&ws);
  for i in 0..400 {
    TestRepo::write_workspace_file(&path, &format!("dist/f{i}.js"), "built\n").unwrap();
  }
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, "build output").unwrap();
  let target = repo.default_branch().to_string();

  let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
  let readers: Vec<_> = (0..4)
    .map(|kind| {
      let (path, target, done) = (path.clone(), target.clone(), done.clone());
      std::thread::spawn(move || {
        while !done.load(std::sync::atomic::Ordering::SeqCst) {
          let _ = match kind {
            0 => jj::jj_get_changed_files(&path).map(|_| ()),
            1 => jj::jj_get_log(&path, &target, Some(false), None).map(|_| ()),
            2 => jj::get_conflicted_files(&path, Some(&target)).map(|_| ()),
            _ => jj::jj_get_tracked_files(&path).map(|_| ()),
          };
        }
      })
    })
    .collect();
  // Like fs.rmSync('dist', {recursive: true}): one file at a time, then the folder.
  for i in 0..400 {
    let _ = std::fs::remove_file(Path::new(&path).join(format!("dist/f{i}.js")));
    if i % 50 == 0 {
      std::thread::sleep(std::time::Duration::from_millis(5));
    }
  }
  let removed = std::fs::remove_dir(Path::new(&path).join("dist"));
  done.store(true, std::sync::atomic::Ordering::SeqCst);
  for reader in readers {
    reader.join().unwrap();
  }

  assert!(removed.is_ok(), "dist was refilled mid-delete: {removed:?}");
  assert_eq!(op_heads(&repo.repo_path), 1, "op log diverged");
  let ops = TestRepo::run_jj_cli(
    &repo.repo_path,
    &["op", "log", "--no-graph", "-T", "description ++ \"\\n\""],
  )
  .unwrap();
  assert!(!ops.contains("reconcile divergent"), "{ops}");
}
