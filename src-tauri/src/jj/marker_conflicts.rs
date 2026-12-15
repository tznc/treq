use super::*;
use crate::lock_ext::LockExt;
use std::sync::{Mutex, OnceLock};

/// Short ids of `commits` holding a Git conflict block that a mutable commit
/// among them added, as "Push with markers" leaves them. Like a jj conflict,
/// the block marks the commit that added it and every later commit that
/// still carries it, unless every head descending from it (among `commits`
/// and the working copy) has removed it. Blocks a commit did not add, such as
/// those already on the target, are no conflict.
pub(super) fn marker_conflicted_commits(
  repo: &Arc<ReadonlyRepo>,
  commits: &[Commit],
  wc: Option<(&Commit, MergedTree)>,
  is_immutable: &impl Fn(&jj_lib::backend::CommitId) -> Result<bool, revset::RevsetEvaluationError>,
) -> HashSet<String> {
  let store = repo.store();
  let mutable: Vec<&Commit> = commits
    .iter()
    .filter(|c| !is_immutable(c.id()).unwrap_or(true))
    .collect();
  let added: Vec<(&Commit, Vec<RepoPathBuf>)> = mutable
    .iter()
    .map(|c| (*c, added_block_paths(repo, c)))
    .filter(|(_, paths)| !paths.is_empty())
    .collect();
  if added.is_empty() {
    return HashSet::new();
  }
  let index = repo.index();
  let reaches =
    |a: &Commit, b: &Commit| a.id() == b.id() || index.is_ancestor(a.id(), b.id()).unwrap_or(false);
  let mut trees: Vec<(&Commit, MergedTree)> = mutable.iter().map(|c| (*c, c.tree())).collect();
  if let Some((wc_commit, tree)) = wc {
    trees.retain(|(c, _)| c.id() != wc_commit.id());
    trees.push((wc_commit, tree));
  }
  let heads: Vec<&(&Commit, MergedTree)> = trees
    .iter()
    .filter(|(c, _)| !trees.iter().any(|(d, _)| c.id() != d.id() && reaches(c, d)))
    .collect();
  let blocked = |tree: &MergedTree, paths: &[&RepoPathBuf]| -> Vec<RepoPathBuf> {
    paths
      .iter()
      .filter(|path| block_count_at(store, tree, path) > 0)
      .map(|path| (*path).clone())
      .collect()
  };

  mutable
    .iter()
    .filter_map(|commit| {
      let inherited: Vec<&RepoPathBuf> = added
        .iter()
        .filter(|(by, _)| reaches(by, commit))
        .flat_map(|(_, paths)| paths)
        .collect();
      let held = blocked(&commit.tree(), &inherited);
      if held.is_empty() {
        return None;
      }
      let held: Vec<&RepoPathBuf> = held.iter().collect();
      let mut descendants = heads
        .iter()
        .filter(|(head, _)| reaches(commit, head))
        .peekable();
      let resolved_later = descendants.peek().is_some()
        && descendants.all(|(_, tree)| blocked(tree, &held).is_empty());
      (!resolved_later).then(|| commit.id().hex()[..12].to_string())
    })
    .collect()
}

/// Paths whose Git conflict blocks `commit` added over its parents. Cached
/// by commit id: a commit's trees never change.
fn added_block_paths(repo: &Arc<ReadonlyRepo>, commit: &Commit) -> Vec<RepoPathBuf> {
  static CACHE: OnceLock<Mutex<HashMap<String, Vec<RepoPathBuf>>>> = OnceLock::new();
  let cache = CACHE.get_or_init(Default::default);
  let key = commit.id().hex();
  if let Some(paths) = cache.lock_or_recover().get(&key) {
    return paths.clone();
  }
  let store = repo.store();
  let paths = block_on(async {
    let Ok(parent_tree) = commit.parent_tree(repo.as_ref()).await else {
      return Vec::new();
    };
    let tree = commit.tree();
    let matcher = repo_root_matcher();
    let changed: Vec<RepoPathBuf> = parent_tree
      .diff_stream(&tree, &matcher)
      .map(|entry| entry.path)
      .collect()
      .await;
    changed
      .into_iter()
      .filter(|path| block_count_at(store, &tree, path) > block_count_at(store, &parent_tree, path))
      .collect()
  });
  let mut cache = cache.lock_or_recover();
  // Bounded: a long session lists many commits.
  if cache.len() > 4096 {
    cache.clear();
  }
  cache.insert(key, paths.clone());
  paths
}

/// Git conflict blocks in the text file at `path` of `tree`; 0 for anything
/// else, binary files included. Cached by file id.
fn block_count_at(store: &Arc<Store>, tree: &MergedTree, path: &RepoPath) -> usize {
  static CACHE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
  let cache = CACHE.get_or_init(Default::default);
  let Ok(value) = block_on(tree.path_value(path)) else {
    return 0;
  };
  let key = match value.as_resolved() {
    Some(Some(TreeValue::File { id, .. })) => id.hex(),
    _ => return 0,
  };
  if let Some(count) = cache.lock_or_recover().get(&key) {
    return *count;
  }
  let count = block_on(async {
    let Ok(MaterializedTreeValue::File(mut file)) =
      jj_lib::conflicts::materialize_tree_value(store, path, value, &ConflictLabels::unlabeled())
        .await
    else {
      return 0;
    };
    let Ok(bytes) = file.read_all(path).await else {
      return 0;
    };
    match std::str::from_utf8(&bytes) {
      Ok(text) => crate::conflict_markers::git_conflict_block_count(text),
      Err(_) => 0,
    }
  });
  let mut cache = cache.lock_or_recover();
  if cache.len() > 16384 {
    cache.clear();
  }
  cache.insert(key, count);
  count
}

/// Paths of `tree` (the working copy of `commit`, or the commit's own) that
/// hold more Git conflict blocks than where `commit` forks from the default
/// branch: the blocks this branch added, committed or not. Empty when the
/// fork point can't be read.
pub(super) fn marker_conflict_paths(
  loaded: &LoadedWorkspaceRepo,
  workspace_path: &str,
  commit: &Commit,
  tree: &MergedTree,
) -> Vec<String> {
  // `{home}/.jj/repo`, which resolve sandboxes outside `.treq/workspaces` share too.
  let home = loaded.workspace.repo_path().parent().and_then(Path::parent);
  let home = home.map_or_else(
    || workspace_repo_path(workspace_path),
    |p| p.to_string_lossy().to_string(),
  );
  let Ok(branch) = get_default_branch(&home) else {
    return Vec::new();
  };
  let fork = format!(
    "heads(::{} & ::{})",
    commit.id().hex(),
    super::log::format_revset_symbol(&branch)
  );
  let Some(Ok(base_id)) = evaluate_revset(loaded, &fork)
    .ok()
    .and_then(|r| r.iter().next())
  else {
    return Vec::new();
  };
  let Ok(base) = loaded.repo.store().get_commit(&base_id) else {
    return Vec::new();
  };
  let (store, base_tree) = (loaded.repo.store(), base.tree());
  let matcher = repo_root_matcher();
  let changed: Vec<RepoPathBuf> = block_on(
    base_tree
      .diff_stream(tree, &matcher)
      .map(|e| e.path)
      .collect(),
  );
  changed
    .into_iter()
    .filter(|path| block_count_at(store, tree, path) > block_count_at(store, &base_tree, path))
    .map(|path| path.as_internal_file_string().to_string())
    .collect()
}
