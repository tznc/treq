use super::*;

/// How the workspace stack would land on its target's current tip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JjTargetMergeStatus {
  /// Target commits the workspace does not contain yet.
  pub behind: usize,
  /// Files a rebase onto the target would leave conflicted.
  pub conflicted_files: Vec<String>,
}

/// Merges the working copy with the target tip in memory, the way GitHub test-merges
/// a PR, so conflicts show before a rebase writes them. Writes nothing to the repo.
pub fn jj_trial_merge_with_target(
  workspace_path: &str,
  target_branch: &str,
) -> Result<JjTargetMergeStatus, JjError> {
  if !Path::new(workspace_path).exists() {
    return Ok(JjTargetMergeStatus::default());
  }
  trial_merge_in(
    &load_workspace_repo(workspace_path)?,
    workspace_path,
    target_branch,
  )
}

/// [`jj_trial_merge_with_target`] on a loaded repository.
pub(super) fn trial_merge_in(
  loaded: &LoadedWorkspaceRepo,
  workspace_path: &str,
  target_branch: &str,
) -> Result<JjTargetMergeStatus, JjError> {
  let target_ref = format_revset_symbol(&resolve_local_target_branch_revision(
    loaded,
    workspace_path,
    target_branch,
  )?);
  let behind = evaluate_revset(loaded, &format!("@..{target_ref}"))?
    .iter()
    .count();
  if behind == 0 {
    return Ok(JjTargetMergeStatus::default());
  }

  let head = resolve_commit_by_revision(loaded, "@")?;
  let target = resolve_commit_by_revision(loaded, &target_ref)?;
  // Conflicts the stack already holds are reported elsewhere; count only new ones.
  let existing: HashSet<String> = collect_conflict_paths_from_tree(&head.tree())
    .into_iter()
    .collect();
  let merged = block_on(merge_commit_trees(loaded.repo.as_ref(), &[head, target]))
    .map_err(|e| JjError::IoError(format!("Failed to merge with target: {}", e)))?;
  let mut conflicted_files: Vec<String> = collect_conflict_paths_from_tree(&merged)
    .into_iter()
    .filter(|path| !existing.contains(path))
    .collect();
  conflicted_files.sort();
  conflicted_files.dedup();

  Ok(JjTargetMergeStatus {
    behind,
    conflicted_files,
  })
}
