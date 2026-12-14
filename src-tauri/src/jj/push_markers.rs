use super::*;

/// Rewrites the commits pushing `branch_name` would send to origin so no
/// jj conflict reaches Git: each conflicted file holds Git conflict markers
/// instead. Every commit from the first conflicted one up keeps its snapshot,
/// and commits above the branch (the working copy) are rebased onto it.
/// Returns how many commits were rewritten.
// home-head-test: materialize_conflicts_for_push
pub fn jj_materialize_conflicts_for_push(
  workspace_path: &str,
  branch_name: &str,
) -> Result<usize, JjError> {
  if !Path::new(workspace_path).exists() {
    return Ok(0);
  }
  validate_branch_name(branch_name, "workspace")?;
  let mut loaded = load_workspace_repo_for_history_edit(workspace_path)?;
  let old_wc_commit = get_workspace_wc_commit(&loaded)?;
  let Some(tip) = loaded
    .repo
    .view()
    .get_local_bookmark(RefName::new(branch_name))
    .as_normal()
    .cloned()
  else {
    return Ok(0);
  };
  let old_heads: Vec<_> = loaded
    .repo
    .view()
    .remote_bookmarks(RemoteName::new("origin"))
    .flat_map(|(_, remote_ref)| remote_ref.target.added_ids().cloned())
    .collect();
  let mut to_push: Vec<Commit> = revset::RevsetExpression::commits(old_heads)
    .range(&revset::RevsetExpression::commits(vec![tip]))
    .evaluate(loaded.repo.as_ref())
    .map_err(|e| JjError::IoError(format!("Failed to find commits to push: {}", e)))?
    .iter()
    .commits(loaded.repo.store())
    .collect::<Result<_, _>>()
    .map_err(|e| JjError::IoError(format!("Failed to find commits to push: {}", e)))?;
  if !to_push.iter().any(|commit| commit.has_conflict()) {
    return Ok(0);
  }
  // Revsets list children first; parents are rewritten first.
  to_push.reverse();

  let merge_options = MergeOptions::from_settings(&loaded.settings)
    .map_err(|e| JjError::IoError(format!("Failed to load merge options: {}", e)))?;
  let mut tx = loaded.repo.start_transaction();
  let mut rewritten: HashMap<jj_lib::backend::CommitId, jj_lib::backend::CommitId> = HashMap::new();
  for commit in &to_push {
    let moved = commit
      .parent_ids()
      .iter()
      .any(|id| rewritten.contains_key(id));
    if !commit.has_conflict() && !moved {
      continue;
    }
    let parents = commit
      .parent_ids()
      .iter()
      .map(|id| rewritten.get(id).unwrap_or(id).clone())
      .collect();
    let tree = block_on(git_native_tree(
      tx.repo().store(),
      commit.tree(),
      &merge_options,
    ))?;
    let new_commit = block_on(
      tx.repo_mut()
        .rewrite_commit(commit)
        .set_parents(parents)
        .set_tree(tree)
        .write(),
    )
    .map_err(|e| JjError::IoError(format!("Failed to rewrite conflicted commit: {}", e)))?;
    rewritten.insert(commit.id().clone(), new_commit.id().clone());
  }
  block_on(tx.repo_mut().rebase_descendants())
    .map_err(|e| JjError::IoError(format!("Failed to rebase descendants: {}", e)))?;
  git::export_refs(tx.repo_mut()).warn_on_err("export refs");
  let new_repo = block_on(tx.commit("materialize conflicts for push"))
    .map_err(|e| JjError::IoError(format!("Failed to commit conflict rewrite: {}", e)))?;
  update_workspace_after_history_edit(
    &mut loaded,
    &new_repo,
    old_wc_commit.as_ref(),
    CheckoutMode::Immediate,
  )?;
  Ok(rewritten.len())
}

/// `tree` with each conflicted text file replaced by its Git-marker
/// rendering. A conflict that is not plain text (binary, symlink, file vs
/// directory) has no lossless Git form, so it is refused.
async fn git_native_tree(
  store: &Arc<Store>,
  tree: MergedTree,
  merge_options: &MergeOptions,
) -> Result<MergedTree, JjError> {
  if !tree.has_conflict() {
    return Ok(tree);
  }
  let options = ConflictMaterializeOptions {
    marker_style: ConflictMarkerStyle::Git,
    marker_len: None,
    merge: merge_options.clone(),
  };
  let conflicts: Vec<_> = tree.conflicts().collect();
  let mut builder = MergedTreeBuilder::new(tree.clone());
  for (path, value) in conflicts {
    let value = value.map_err(|e| JjError::IoError(format!("Failed to read conflict: {}", e)))?;
    let refuse = || {
      JjError::IoError(format!(
        "Cannot push: {} has a conflict with no Git form. Resolve it first.",
        path.as_internal_file_string()
      ))
    };
    let MaterializedTreeValue::FileConflict(file) =
      jj_lib::conflicts::materialize_tree_value(store, &path, value, tree.labels())
        .await
        .map_err(|e| JjError::IoError(format!("Failed to read conflict: {}", e)))?
    else {
      return Err(refuse());
    };
    if file.contents.iter().any(|side| side.contains(&0)) {
      return Err(refuse());
    }
    let bytes = materialize_merge_result_to_bytes(&file.contents, &file.labels, &options);
    let id = store
      .write_file(&path, &mut bytes.as_slice())
      .await
      .map_err(|e| JjError::IoError(format!("Failed to write file: {}", e)))?;
    builder.set_or_remove(
      path,
      Merge::normal(TreeValue::File {
        id,
        executable: file.executable.unwrap_or(false),
        copy_id: file
          .copy_id
          .unwrap_or_else(jj_lib::backend::CopyId::placeholder),
      }),
    );
  }
  let tree = builder
    .write_tree()
    .await
    .map_err(|e| JjError::IoError(format!("Failed to write tree: {}", e)))?;
  if tree.has_conflict() {
    return Err(JjError::IoError(
      "Cannot push: a conflict has no Git form. Resolve it first.".to_string(),
    ));
  }
  Ok(tree)
}
