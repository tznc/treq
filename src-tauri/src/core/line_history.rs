//! The history of lines picked in the Changes tab across the workspace's
//! stack: each commit's tree, oldest first, after the code before it.

use std::collections::BTreeSet;

use treq_hunk_trace::align::AlignOptions;
use treq_hunk_trace::history::{history, History, Snapshot};

use crate::core::changes::resolve_workspace_dir;
use crate::jj;

/// Commits looked at, newest first: a deeper stack keeps its newest.
const MAX_COMMITS: usize = 30;

/// The history of lines `start..=end` of `path` in the working copy.
pub fn line_history(
  repo_path: &str,
  workspace_id: Option<i64>,
  path: &str,
  start: usize,
  end: usize,
) -> Result<History, String> {
  let dir = resolve_workspace_dir(repo_path, workspace_id)?;
  let log = crate::core::commits::list_commits(repo_path, workspace_id, false, None, None)?;
  // The branch's own commits, oldest first.
  let mut stack: Vec<&jj::JjLogCommit> = log
    .commits
    .iter()
    .filter(|c| !c.on_target_only && !c.is_immutable)
    .take(MAX_COMMITS)
    .collect();
  stack.reverse();
  let Some(oldest) = stack.first() else {
    return Ok(History {
      before: None,
      entries: vec![],
    });
  };
  // Lines move only between files a commit touched, and the picked one.
  let mut files: BTreeSet<String> = BTreeSet::from([path.to_string()]);
  for commit in &stack {
    let diff = jj::jj_get_commit_diff(&dir, &commit.commit_id, "git").map_err(|e| e.to_string())?;
    files.extend(diff.hunks_by_file.into_iter().map(|f| f.path));
  }
  let files: Vec<String> = files.into_iter().collect();
  let read = |revision: &str| {
    jj::jj_file_texts_at_revision(&dir, revision, &files).map_err(|e| e.to_string())
  };
  let mut snapshots = vec![Snapshot {
    title: "Before the stack".into(),
    tree: read(&format!("{}-", oldest.commit_id))?,
  }];
  for commit in &stack {
    snapshots.push(Snapshot {
      title: title(commit),
      tree: read(&commit.commit_id)?,
    });
  }
  Ok(history(
    path,
    start,
    end,
    &snapshots,
    &AlignOptions::default(),
  ))
}

/// A commit's first description line, or what stands for it.
fn title(commit: &jj::JjLogCommit) -> String {
  match commit.description.lines().next().map(str::trim) {
    Some(line) if !line.is_empty() => line.to_string(),
    _ if commit.is_working_copy => "Working copy".into(),
    _ => format!("{} (no description)", commit.short_id),
  }
}
