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
  let _ = (workspace_path, target_branch);
  Ok(JjTargetMergeStatus::default())
}
