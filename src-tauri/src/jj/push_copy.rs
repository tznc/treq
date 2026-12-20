use super::*;

/// What [`jj_push_copy_on_remote_base`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushCopy {
  /// No commit to push holds a jj conflict: push the branch as it is.
  NotNeeded,
  /// Origin already holds the copy's content.
  UpToDate,
  Pushed,
}

/// Pushes `branch_name` as a copy moved back onto the base its origin branch
/// sits on, when commits to push hold jj conflicts. Moving them back drops the
/// conflicts the rebase onto `target_branch` caused, so origin gets clean code
/// and GitHub reports the conflict against the target itself. The local
/// bookmark and working copy stay as they are.
pub fn jj_push_copy_on_remote_base(
  workspace_path: &str,
  branch_name: &str,
  target_branch: &str,
) -> Result<PushCopy, JjError> {
  if !Path::new(workspace_path).exists() {
    return Ok(PushCopy::NotNeeded);
  }
  validate_branch_name(branch_name, "workspace")?;
  let repo_lock = repo_op_lock(workspace_path);
  let _guard = repo_lock
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner());
  let loaded = load_workspace_repo(workspace_path)?;
  let repo = loaded.repo.as_ref();
  let origin = RemoteName::new("origin");
  let view = repo.view();
  let Some(tip) = view
    .get_local_bookmark(RefName::new(branch_name))
    .as_normal()
    .cloned()
  else {
    return Err(JjError::IoError(format!(
      "Cannot push: bookmark '{branch_name}' not found"
    )));
  };
  let remote_target = view
    .get_remote_bookmark(RemoteRefSymbol {
      name: RefName::new(branch_name),
      remote: origin,
    })
    .target
    .clone();
  let mut trunk: Vec<jj_lib::backend::CommitId> = view
    .get_remote_bookmark(RemoteRefSymbol {
      name: RefName::new(target_branch),
      remote: origin,
    })
    .target
    .added_ids()
    .cloned()
    .collect();
  trunk.extend(
    view
      .get_local_bookmark(RefName::new(target_branch))
      .added_ids()
      .cloned(),
  );
  let trunk = revset::RevsetExpression::commits(trunk);
  let stack = eval_commits(
    repo,
    &trunk.range(&revset::RevsetExpression::commits(vec![tip.clone()])),
  )?;
  if !stack.iter().any(Commit::has_conflict) {
    return Ok(PushCopy::NotNeeded);
  }
  let no_base = || {
    JjError::IoError(format!(
      "Cannot push: '{branch_name}' is not on origin yet, so its conflicted commits have no earlier base to go on. Resolve the conflicts first."
    ))
  };
  let remote_tip = remote_target.as_normal().cloned().ok_or_else(no_base)?;
  let bases = eval_commits(
    repo,
    &revset::RevsetExpression::commits(vec![remote_tip.clone()])
      .ancestors()
      .intersection(&trunk.ancestors())
      .heads(),
  )?;
  let [old_base] = bases.as_slice() else {
    return Err(no_base());
  };

  // Commits origin already has are copied from origin's own version: a rebase
  // that resolved one of them against the new target loses what it held.
  let on_origin: HashMap<_, Commit> = eval_commits(
    repo,
    &trunk.range(&revset::RevsetExpression::commits(vec![remote_tip.clone()])),
  )?
  .into_iter()
  .map(|commit| (commit.change_id().clone(), commit))
  .collect();

  let mut tx = loaded.repo.start_transaction();
  let mut copies: HashMap<jj_lib::backend::CommitId, Commit> = HashMap::new();
  // Revsets list children first; parents are copied first.
  for commit in stack.iter().rev() {
    let old_parents = block_on(commit.parents()).map_err(copy_error)?;
    let mut new_parents: Vec<Commit> = Vec::new();
    for parent in &old_parents {
      let new_parent = copies.get(parent.id()).unwrap_or(old_base);
      if !new_parents.iter().any(|p| p.id() == new_parent.id()) {
        new_parents.push(new_parent.clone());
      }
    }
    let (tree, reuse) = match on_origin.get(commit.change_id()) {
      Some(pushed) => {
        let pushed_parents = block_on(pushed.parents()).map_err(copy_error)?;
        let on_copy = rebase_tree(tx.repo(), &new_parents, &pushed_parents, pushed.tree())?;
        let as_rebased = rebase_tree(tx.repo(), &old_parents, &pushed_parents, pushed.tree())?;
        if as_rebased.tree_ids() == commit.tree_ids() {
          let same_parents = new_parents
            .iter()
            .map(Commit::id)
            .eq(pushed_parents.iter().map(Commit::id));
          (on_copy, same_parents.then(|| pushed.clone()))
        } else {
          // Edited since the rebase: replay the edit onto origin's version.
          (merge_trees(on_copy, as_rebased, commit.tree())?, None)
        }
      }
      None => (
        rebase_tree(tx.repo(), &new_parents, &old_parents, commit.tree())?,
        None,
      ),
    };
    if tree.has_conflict() {
      let subject = commit.description().lines().next().unwrap_or_default();
      return Err(JjError::IoError(format!(
        "Cannot push: commit {} \"{subject}\" still conflicts on the base origin/{branch_name} sits on. Resolve the conflicts first.",
        HexPrefix::from_id(commit.change_id()).reverse_hex().chars().take(12).collect::<String>()
      )));
    }
    if let Some(pushed) = reuse {
      copies.insert(commit.id().clone(), pushed);
      continue;
    }
    let parent_ids = new_parents.iter().map(|p| p.id().clone()).collect();
    let copy = block_on(
      tx.repo_mut()
        .new_commit(parent_ids, tree)
        .set_description(commit.description())
        .set_author(commit.author().clone())
        .write(),
    )
    .map_err(copy_error)?;
    copies.insert(commit.id().clone(), copy);
  }
  let copy_tip = copies.get(&tip).ok_or_else(no_base)?;
  let remote_commit = repo.store().get_commit(&remote_tip).map_err(copy_error)?;
  if copy_tip.id() == &remote_tip || remote_commit.tree_ids() == copy_tip.tree_ids() {
    return Ok(PushCopy::UpToDate);
  }

  let subprocess_options = git_subprocess_options(&loaded.settings)?;
  let targets = git::GitPushRefTargets {
    bookmarks: vec![(
      RefName::new(branch_name).to_owned(),
      Diff::new(Some(remote_tip), Some(copy_tip.id().clone())),
    )],
  };
  let stats = git::push_refs(
    tx.repo_mut(),
    subprocess_options,
    origin,
    &targets,
    &mut SilentGitCallback,
    &git::GitPushOptions::default(),
  )
  .map_err(|e| JjError::IoError(format!("Failed to push bookmark: {e}")))?;
  if !stats.all_ok() {
    return Err(JjError::IoError(format!(
      "Cannot push: origin/{branch_name} changed since the last fetch. Sync again first."
    )));
  }
  block_on(tx.commit("push copy on origin base"))
    .map_err(|e| JjError::IoError(format!("Failed to commit push metadata: {e}")))?;
  Ok(PushCopy::Pushed)
}

/// `tree` moved from parents `from` onto parents `onto`, as a rebase does.
fn rebase_tree(
  repo: &dyn jj_lib::repo::Repo,
  onto: &[Commit],
  from: &[Commit],
  tree: MergedTree,
) -> Result<MergedTree, JjError> {
  if onto.iter().map(Commit::id).eq(from.iter().map(Commit::id)) {
    return Ok(tree);
  }
  let onto = block_on(jj_lib::rewrite::merge_commit_trees(repo, onto)).map_err(copy_error)?;
  let from = block_on(jj_lib::rewrite::merge_commit_trees(repo, from)).map_err(copy_error)?;
  merge_trees(onto, from, tree)
}

/// `side` + (`tree` − `base`).
fn merge_trees(
  side: MergedTree,
  base: MergedTree,
  tree: MergedTree,
) -> Result<MergedTree, JjError> {
  block_on(MergedTree::merge(Merge::from_vec(vec![
    (side, "origin base".to_string()),
    (base, "rebased parents".to_string()),
    (tree, "pushed revision".to_string()),
  ])))
  .map_err(copy_error)
}

fn copy_error(e: impl std::fmt::Display) -> JjError {
  JjError::IoError(format!("Failed to copy commits to push: {e}"))
}

fn eval_commits(
  repo: &dyn jj_lib::repo::Repo,
  expression: &Arc<revset::ResolvedRevsetExpression>,
) -> Result<Vec<Commit>, JjError> {
  expression
    .clone()
    .evaluate(repo)
    .map_err(copy_error)?
    .iter()
    .commits(repo.store())
    .collect::<Result<_, _>>()
    .map_err(copy_error)
}
