//! Chaos test of pushing a conflicted branch as a copy on its origin base:
//! random stacks, main edits, later local commits and collaborator pushes.
//! Local history never changes, the remote never gets jj conflicts or markers,
//! and a pushed copy is the branch's own side on the old main.

use crate::common::{proptest_config, TestRepo};
use proptest::prelude::*;
use std::collections::BTreeMap;

const BRANCH: &str = "feat/push-copy-chaos";
const FILES: [&str; 2] = ["f0.txt", "f1.txt"];
const CONTENTS: [&str; 3] = ["a\n", "b\n", "c\n"];

#[derive(Debug, Clone)]
struct Scenario {
  stack: Vec<(usize, usize)>,
  main: Vec<(usize, usize)>,
  later: Vec<(usize, usize)>,
  collaborator: bool,
}

fn scenario() -> impl Strategy<Value = Scenario> {
  let edit = || (0..FILES.len(), 0..CONTENTS.len());
  (
    prop::collection::vec(edit(), 1..=3),
    prop::collection::vec(edit(), 1..=2),
    prop::collection::vec(edit(), 0..=2),
    prop::bool::weighted(0.2),
  )
    .prop_map(|(stack, main, later, collaborator)| Scenario {
      stack,
      main,
      later,
      collaborator,
    })
}

fn fail(e: impl std::fmt::Display) -> TestCaseError {
  TestCaseError::fail(e.to_string())
}

fn git(repo: &TestRepo, args: &[&str]) -> Result<String, String> {
  TestRepo::run_git(repo.remote_path().to_str().expect("utf-8 path"), args)
}

fn jj(ws_dir: &str, revset: &str) -> Result<String, TestCaseError> {
  TestRepo::run_jj_cli(
    ws_dir,
    &["log", "-r", revset, "--no-graph", "-T", "commit_id ++ ' '"],
  )
  .map_err(fail)
}

/// `file` at the branch tip, with conflict markers where it conflicts.
fn local_file(ws_dir: &str, file: &str) -> Option<String> {
  let listed = TestRepo::run_jj_cli(ws_dir, &["file", "list", "-r", BRANCH, file]).ok()?;
  (!listed.trim().is_empty())
    .then(|| TestRepo::run_jj_cli(ws_dir, &["file", "show", "-r", BRANCH, file]).ok())
    .flatten()
}

/// The tree GitHub's merge of `theirs` into `ours` writes, conflicts included.
fn merge_tree(repo: &TestRepo, ours: &str, theirs: &str) -> Result<String, TestCaseError> {
  let output = std::process::Command::new("git")
    .current_dir(repo.remote_path())
    .args(["merge-tree", "--write-tree", ours, theirs])
    .output()
    .map_err(fail)?;
  let stdout = String::from_utf8_lossy(&output.stdout);
  Ok(stdout.lines().next().unwrap_or_default().to_string())
}

fn tip(repo: &TestRepo, branch: &str) -> Result<String, TestCaseError> {
  Ok(
    git(repo, &["rev-parse", &format!("refs/heads/{branch}")])
      .map_err(fail)?
      .trim()
      .to_string(),
  )
}

/// Writes `file` and commits it when that changes it; `model` holds the
/// branch's last write to each file.
fn commit(
  repo: &TestRepo,
  ws: &treq_lib::local_db::Workspace,
  model: &mut BTreeMap<usize, usize>,
  (file, content): (usize, usize),
) -> Result<(), TestCaseError> {
  if model.insert(file, content) == Some(content) {
    return Ok(());
  }
  let ws_dir = repo.workspace_full_path(ws);
  TestRepo::write_workspace_file(&ws_dir, FILES[file], CONTENTS[content]).map_err(fail)?;
  treq_lib::core::commit_workspace(&repo.repo_path, ws.id, &format!("Edit {}", FILES[file]))
    .map_err(fail)?;
  Ok(())
}

fn run(s: &Scenario) -> Result<(), TestCaseError> {
  let repo = TestRepo::with_remote().map_err(fail)?;
  let main = repo.default_branch().to_string();
  let (file, content) = s.stack[0];
  let ws = repo
    .create_workspace_with_commit(BRANCH, FILES[file], CONTENTS[content], None)
    .map_err(fail)?;
  let ws_dir = repo.workspace_full_path(&ws);
  let mut model = BTreeMap::from([(file, content)]);
  for &edit in &s.stack[1..] {
    commit(&repo, &ws, &mut model, edit)?;
  }
  treq_lib::jj::jj_push(&ws_dir).map_err(fail)?;
  treq_lib::jj::jj_git_fetch(&repo.repo_path).map_err(fail)?;
  let old_main = tip(&repo, &main)?;
  for &(file, content) in &s.main {
    repo
      .remote_commit_on_branch(&main, FILES[file], CONTENTS[content], "main edit")
      .map_err(fail)?;
  }
  treq_lib::jj::jj_git_fetch(&repo.repo_path).map_err(fail)?;
  let rebase =
    treq_lib::jj::jj_rebase_workspace_bookmark_onto(&ws_dir, BRANCH, &main).map_err(fail)?;
  prop_assert!(rebase.success, "rebase failed: {}", rebase.message);
  for &edit in &s.later {
    commit(&repo, &ws, &mut model, edit)?;
  }
  if s.collaborator {
    repo
      .remote_commit_on_branch(BRANCH, "theirs.txt", "theirs\n", "collaborator")
      .map_err(fail)?;
  }

  let remote_before = tip(&repo, BRANCH)?;
  let local_before = jj(&ws_dir, BRANCH)?;
  let conflicts_before = jj(&ws_dir, "conflicts()")?;
  let stack_conflicts = !jj(&ws_dir, &format!("::{BRANCH} & conflicts()"))?.is_empty();

  let local_files: Vec<Option<String>> = FILES.iter().map(|f| local_file(&ws_dir, f)).collect();

  let result = treq_lib::core::push_workspace_as_copy(&repo.repo_path, ws.id);

  let remote_after = tip(&repo, BRANCH)?;
  if !stack_conflicts && result.is_ok() {
    // Plain push: it may abandon empty commits locally. A push that loses its
    // lease still reports Ok there: a known gap of jj_push_bookmark.
    prop_assert!(
      s.collaborator || remote_after.clone() + " " == jj(&ws_dir, BRANCH)?,
      "plain push sent another tip"
    );
    return Ok(());
  }
  prop_assert_eq!(&jj(&ws_dir, BRANCH)?, &local_before, "local tip moved");
  prop_assert_eq!(
    &jj(&ws_dir, "conflicts()")?,
    &conflicts_before,
    "local conflicts changed"
  );
  match result {
    Err(err) => {
      prop_assert_eq!(
        &remote_after,
        &remote_before,
        "a refused push changed origin: {}",
        err
      );
      let lease = err.contains("changed since the last fetch");
      let moved_back = err.contains("still conflicts");
      prop_assert!(lease || moved_back, "unexpected refusal: {}", err);
      prop_assert!(
        !lease || s.collaborator,
        "lease failed with no collaborator: {}",
        err
      );
      // Only later commits can lean on the new main.
      prop_assert!(
        !moved_back || !s.later.is_empty(),
        "stack alone still conflicts: {}",
        err
      );
    }
    Ok(_) => {
      if s.collaborator {
        // Up to date with what origin had: the collaborator's push stays.
        prop_assert_eq!(
          &remote_after,
          &remote_before,
          "a copy push overwrote a collaborator"
        );
        return Ok(());
      }
      let reference = format!("refs/heads/{BRANCH}");
      let names = git(&repo, &["ls-tree", "-r", "--name-only", &reference]).map_err(fail)?;
      prop_assert!(
        !names.contains(".jjconflict"),
        "jj conflict tree pushed:\n{}",
        names
      );
      let main_ref = format!("refs/heads/{main}");
      let base = git(&repo, &["merge-base", &main_ref, &reference]).map_err(fail)?;
      prop_assert_eq!(
        base.trim(),
        old_main.as_str(),
        "copy is not on the old main"
      );
      // GitHub merging the copy into main must show what the user has locally.
      let merged = merge_tree(&repo, &main_ref, &reference)?;
      for (name, local) in FILES.iter().zip(&local_files) {
        let pushed = git(&repo, &["show", &format!("{reference}:{name}")]).ok();
        prop_assert!(
          !pushed.unwrap_or_default().contains("<<<<<<<"),
          "{} pushed markers",
          name
        );
        let on_github = git(&repo, &["show", &format!("{merged}:{name}")]).ok();
        match local {
          Some(text) if text.contains("<<<<<<<") => prop_assert!(
            on_github.unwrap_or_default().contains("<<<<<<<"),
            "{} conflicts locally but GitHub merges it",
            name
          ),
          // GitHub merges endpoints, jj merges commit by commit: it may report a
          // conflict that a later local commit resolved, never other code.
          _ => prop_assert!(
            on_github == *local || on_github.unwrap_or_default().contains("<<<<<<<"),
            "GitHub merges {} differently",
            name
          ),
        }
      }
    }
  }
  Ok(())
}

proptest! {
  #![proptest_config(proptest_config(12))]

  #[test]
  fn push_copy_survives_random_histories(s in scenario()) {
    run(&s)?;
  }
}
