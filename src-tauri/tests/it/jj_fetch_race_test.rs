//! A fetch racing snapshots and ref imports from other Treq processes (the
//! app, `treq` run by agents) must not fork the shared operation log: jj
//! reconciles a fork by rebasing, which can rewrite fetched trunk commits.
#![cfg(desktop)]
use crate::common::TestRepo;
use std::collections::HashSet;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Barrier};
use treq_lib::core::remote::TreqCommandRequest;
use treq_lib::jj;

fn op_heads(repo_path: &str) -> usize {
  std::fs::read_dir(Path::new(repo_path).join(".jj/repo/op_heads/heads"))
    .unwrap()
    .count()
}

fn spawn_treq(request: TreqCommandRequest) -> Child {
  Command::new(env!("CARGO_BIN_EXE_treq"))
    .args(request.cli_args().unwrap())
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .unwrap()
}

#[test]
fn fetch_racing_other_treq_processes_keeps_one_op_head() {
  let repo = TestRepo::with_remote().unwrap();
  let home = repo.repo_path.clone();
  let target = repo.default_branch().to_string();
  let workspaces: Vec<(String, String)> = (0..2)
    .map(|i| {
      let ws = repo
        .create_workspace_simple(&format!("feat/race-{i}"))
        .unwrap();
      (ws.id.to_string(), repo.workspace_full_path(&ws))
    })
    .collect();

  for round in 0..6 {
    for n in 0..=(round % 3) {
      repo
        .remote_commit_file(
          &format!("upstream-{round}-{n}.txt"),
          "upstream\n",
          &format!("upstream {round}.{n}"),
        )
        .unwrap();
    }
    for (_, path) in &workspaces {
      TestRepo::write_workspace_file(path, "edit.txt", &format!("{round}\n")).unwrap();
    }

    let mut children = vec![
      spawn_treq(TreqCommandRequest::GitFetch { repo: home.clone() }),
      spawn_treq(TreqCommandRequest::ListChanges {
        repo: home.clone(),
        workspace: None,
      }),
    ];
    children.extend(workspaces.iter().map(|(id, _)| {
      spawn_treq(TreqCommandRequest::ListChanges {
        repo: home.clone(),
        workspace: Some(id.clone()),
      })
    }));
    let barrier = Arc::new(Barrier::new(2));
    let in_process: Vec<_> = (0..2)
      .map(|kind| {
        let (home, barrier) = (home.clone(), barrier.clone());
        std::thread::spawn(move || {
          barrier.wait();
          let _ = match kind {
            0 => jj::jj_git_fetch(&home).map(|_| ()),
            _ => jj::jj_import_remaining_git_refs(&home),
          };
        })
      })
      .collect();
    for t in in_process {
      t.join().unwrap();
    }
    for mut child in children {
      child.wait().unwrap();
    }

    assert_eq!(op_heads(&home), 1, "round {round}: the op log forked");

    jj::jj_git_fetch(&home).unwrap();
    let local_only = TestRepo::jj_commit_ids_in_revset(
      &home,
      &format!("::{target} ~ ::remote_bookmarks(exact:{target})"),
    )
    .unwrap();
    assert!(
      local_only.is_empty(),
      "round {round}: `{target}` holds commits origin lacks: {local_only:?}"
    );
    let change_ids = TestRepo::jj_change_ids_in_revset(&home, "all()").unwrap();
    let mut seen = HashSet::new();
    let divergent: Vec<_> = change_ids
      .iter()
      .filter(|id| !seen.insert(id.as_str()))
      .collect();
    assert!(
      divergent.is_empty(),
      "round {round}: divergent change ids {divergent:?}"
    );
  }
}
