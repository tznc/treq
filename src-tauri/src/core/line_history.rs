//! The history of lines picked in the Changes tab across the workspace's
//! stack: each commit's tree, oldest first, after the code before it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use treq_hunk_trace::align::AlignOptions;
use treq_hunk_trace::history::{history, History, Snapshot};

use crate::core::changes::resolve_workspace_dir;
use crate::jj;

/// Commits looked at, newest first: a deeper stack keeps its newest.
const MAX_COMMITS: usize = 30;

/// The history of lines `start..=end` of `path` in the working copy, or,
/// for a file the stack deletes, in the last commit that had it. An `end`
/// past the file's last line stops there.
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
    .filter(|c| !c.on_target_only && !c.is_immutable && !c.is_working_copy)
    .take(MAX_COMMITS)
    .collect();
  stack.reverse();
  // Lines move only between touched files and the picked one.
  let mut files: BTreeSet<String> = BTreeSet::from([path.to_string()]);
  let changed = crate::core::changes::list_changed_files(repo_path, workspace_id)?;
  files.extend(changed.into_iter().map(|f| f.path));
  for commit in &stack {
    let diff = jj::jj_get_commit_diff(&dir, &commit.commit_id, "git").map_err(|e| e.to_string())?;
    files.extend(diff.hunks_by_file.into_iter().map(|f| f.path));
  }
  let files: Vec<String> = files.into_iter().collect();
  let read = |revision: &str| {
    jj::jj_file_texts_at_revision(&dir, revision, &files).map_err(|e| e.to_string())
  };
  // The code before the stack: the oldest commit's parent, or the working copy's.
  let base = match stack.first() {
    Some(oldest) => format!("{}-", oldest.commit_id),
    None => "@-".to_string(),
  };
  let mut snapshots = vec![Snapshot {
    title: "Before the stack".into(),
    tree: read(&base)?,
  }];
  for commit in &stack {
    snapshots.push(Snapshot {
      title: title(commit),
      tree: read(&commit.commit_id)?,
    });
  }
  // The working copy as it is on disk, saved or not.
  snapshots.push(Snapshot {
    title: "Working copy".into(),
    tree: read_disk(&dir, &files),
  });
  // A deleted file's lines read as they were in the last tree that had it.
  if let Some(last) = snapshots.iter().rposition(|s| s.tree.contains_key(path)) {
    snapshots.truncate(last + 1);
  }
  Ok(history(
    path,
    start,
    end,
    &snapshots,
    &AlignOptions::default(),
  ))
}

/// The files that exist on disk under `dir`, by path.
fn read_disk(dir: &str, files: &[String]) -> BTreeMap<String, Vec<String>> {
  files
    .iter()
    .filter_map(|f| {
      let text = std::fs::read_to_string(Path::new(dir).join(f)).ok()?;
      Some((f.clone(), text.lines().map(str::to_string).collect()))
    })
    .collect()
}

/// A commit's first description line, or what stands for it.
fn title(commit: &jj::JjLogCommit) -> String {
  match commit.description.lines().next().map(str::trim) {
    Some(line) if !line.is_empty() => line.to_string(),
    _ => format!("{} (no description)", commit.short_id),
  }
}
