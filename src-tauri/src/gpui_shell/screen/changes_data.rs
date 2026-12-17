//! What the workspace Changes tab (`ChangesDiffViewer`) reads from and
//! writes to the backend, and the rules its React hooks apply: the files
//! and their sections, which are picked for the next commit, each file's
//! diff body, context expansion and the conflict regions.

use std::{
  collections::{HashMap, HashSet},
  sync::{Arc, LazyLock},
};

use regex::Regex;

use super::commits_data::CommitsHost;
use crate::{
  conflict_markers::{ConflictLineKind, ConflictLineRole, ConflictRegionView, ConflictStyle},
  core::review_decisions::{Decision, Fragment},
  core::{self, generated::GeneratedFiles, WorkspaceFileHunksBatch},
  github::GhReviewThread,
  gpui_shell::{native::Backend, remote_repo::unsupported},
  jj::{JjDiffHunk, JjFileChange, JjRevisionDiff},
  local_db::{AgentReviewComment, PendingReview, StashEntry},
};

/// `LARGE_DIFF_THRESHOLD`: changed lines past which a file's diff waits
/// behind "View changes".
pub const LARGE_FILE_LINES: usize = 250;
/// Lines across the working copy past which the whole list waits behind
/// "View changes".
pub const LARGE_CHANGESET_LINES: usize = 1000;
/// Lines each "Show more lines" click reads.
pub const CONTEXT_STEP: usize = 20;
/// The largest hidden gap "Expand all" offers to read in one click.
pub const EXPAND_ALL_MAX: usize = 40;
/// Unchanged lines the backend's diff keeps around each change.
const DIFF_CONTEXT: usize = 3;
/// The first files read before the rest (`INITIAL_FILE_BATCH`).
pub const FIRST_BATCH: usize = 2;
/// Files read per batch after the first.
pub const BATCH: usize = 32;
/// `HOME_MOVE_ENDPOINT`: the home repository as a move source or target.
pub const HOME_ENDPOINT: &str = ".";
/// `performCommit`'s limit.
pub const MAX_MESSAGE: usize = 500;

/// Editors the "Open in…" menus offer, as detected at startup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditorApps {
  pub cursor: bool,
  pub vscode: bool,
  pub zed: bool,
}

/// What the Changes tab asks of the backend; faked in tests. Everything
/// but `reveal` blocks, so it is called off the main thread.
pub trait ChangesHost: CommitsHost {
  /// `get_workspace_changed_files`, for the home repository.
  fn changed_files(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
  ) -> Result<Vec<JjFileChange>, String>;
  /// `get_workspace_diff`: working copy, committed files and conflicts.
  fn workspace_diff(&self, repo_path: &str, workspace_id: i64) -> Result<JjRevisionDiff, String>;
  /// `core::home_diff`: the home checkout's working copy and its branch's
  /// commits. `None` where the host lists only the working copy.
  fn home_diff(&self, repo_path: &str) -> Option<Result<JjRevisionDiff, String>>;
  /// The hunks of `paths`, from the diff `token` names (`working_copy_token`)
  /// when given and still readable, else from a snapshot.
  fn file_hunks(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    paths: Vec<String>,
    token: Option<&str>,
  ) -> Result<WorkspaceFileHunksBatch, String>;
  /// Lines `start..=end` of the working-copy file, for context.
  fn file_lines(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    path: &str,
    start: usize,
    end: usize,
  ) -> Result<Vec<String>, String>;
  /// The workspace's `linguist-generated` rules (`.gitattributes`).
  fn generated_files(&self, repo_path: &str, workspace_id: Option<i64>) -> GeneratedFiles;
  fn discard_file(&self, workspace_path: &str, path: &str) -> Result<(), String>;
  /// `create_commit`: the whole working copy, pushed if the repository
  /// auto-pushes.
  fn commit(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    message: &str,
  ) -> Result<String, String>;
  /// `jj_split`: only `paths`, then the stack rebased onto it.
  fn split(
    &self,
    workspace_path: &str,
    message: &str,
    paths: Vec<String>,
  ) -> Result<String, String>;
  fn stash_all(&self, repo_path: &str, workspace_id: Option<i64>) -> Result<StashEntry, String>;
  fn mark_viewed(&self, workspace_path: &str, path: &str, hash: &str) -> Result<(), String>;
  fn unmark_viewed(&self, workspace_path: &str, path: &str) -> Result<(), String>;
  /// The files marked viewed, with the hash of the diff each was viewed at.
  fn viewed_files(&self, workspace_path: &str) -> Result<Vec<(String, String)>, String>;
  /// Keeps `decision` for the workspace, so its hunk folds on the next read.
  fn mark_reviewed(
    &self,
    repo_path: &str,
    workspace_path: &str,
    decision: &Decision,
  ) -> Result<(), String>;
  fn undo_reviewed(
    &self,
    repo_path: &str,
    workspace_path: &str,
    fragment: &Fragment,
  ) -> Result<(), String>;
  /// The hunks marked reviewed in the workspace.
  fn reviewed_hunks(&self, repo_path: &str, workspace_path: &str) -> Result<Vec<Decision>, String>;
  /// The repository has a GitHub remote (`useGitRemoteInfo`).
  fn github_remote(&self, repo_path: &str) -> bool;
  fn editor_apps(&self) -> EditorApps;
  /// Shows `path` in the file manager.
  fn reveal(&self, path: &str);
  /// The review kept for the workspace (`load_pending_review`).
  fn load_review(
    &self,
    repo_path: &str,
    workspace_id: i64,
  ) -> Result<Option<PendingReview>, String>;
  /// `save_pending_review`: comments and notes as JSON.
  fn save_review(
    &self,
    repo_path: &str,
    workspace_id: i64,
    comments: &str,
    summary: Option<&str>,
    notes: Option<&str>,
  ) -> Result<(), String>;
  fn clear_review(&self, repo_path: &str, workspace_id: i64) -> Result<(), String>;
  /// The file list's saved width, in the app settings.
  fn file_list_width(&self) -> Option<f32>;
  /// The `moveAwareDiff` preview is on: moved and merged code is traced
  /// across files, deleted files included.
  fn move_aware_diff(&self) -> bool;
  /// What each commit of the workspace's stack did to lines
  /// `start..=end` of `path` in the working copy.
  fn line_history(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    path: &str,
    start: usize,
    end: usize,
  ) -> Result<treq_hunk_trace::history::History, String>;
  fn save_file_list_width(&self, width: f32) -> Result<(), String>;
  /// The review threads of `branch`'s pull request (`gh_list_pr_review_threads`);
  /// none without a GitHub remote or a pull request.
  fn review_threads(&self, repo_path: &str, branch: &str) -> Result<Vec<GhReviewThread>, String>;
  /// Adds (`on`) or removes the user's `content` reaction on a review comment.
  fn react(&self, comment_id: &str, content: &str, on: bool) -> Result<(), String>;
  /// Marks a pull request review thread resolved on GitHub.
  fn resolve_thread(&self, thread_id: &str) -> Result<(), String>;
  /// The review agent's comments on the workspace's diff.
  fn agent_comments(
    &self,
    repo_path: &str,
    workspace_id: i64,
  ) -> Result<Vec<AgentReviewComment>, String>;
  /// Keeps a sent review's line comments on the workspace's diff.
  fn keep_sent_comments(
    &self,
    repo_path: &str,
    workspace_id: i64,
    comments: &[crate::core::review::LineComment],
  ) -> Result<(), String>;
  fn resolve_agent_comment(&self, repo_path: &str, id: &str) -> Result<(), String>;
  fn delete_agent_comment(&self, repo_path: &str, id: &str) -> Result<(), String>;
  /// Splices the comment's suggested change into its file.
  fn apply_agent_suggestion(&self, repo_path: &str, id: &str) -> Result<(), String>;
  /// Replaces lines `start..=end` of a file in the checkout with a review
  /// comment's suggestion, refusing when they no longer read `original`.
  fn apply_suggestion(
    &self,
    workspace_path: &str,
    path: &str,
    lines: (u32, u32),
    original: &[String],
    suggested: &str,
  ) -> Result<(), String>;
}

pub type Host = std::sync::Arc<dyn ChangesHost>;

pub const FILE_LIST_WIDTH_KEY: &str = "changes_file_list_width";

impl ChangesHost for Backend {
  fn line_history(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    path: &str,
    start: usize,
    end: usize,
  ) -> Result<treq_hunk_trace::history::History, String> {
    if self.remote_containing(repo_path).is_some() {
      return Err("Line history reads local repositories only.".into());
    }
    core::line_history::line_history(repo_path, workspace_id, path, start, end)
  }

  fn move_aware_diff(&self) -> bool {
    self.with_db(|db| {
      core::feature_preview::is_enabled(db, core::feature_preview::PreviewFeature::MoveAwareDiff)
    })
  }

  fn file_list_width(&self) -> Option<f32> {
    self
      .with_db(|db| {
        db.get_setting(FILE_LIST_WIDTH_KEY)
          .map_err(|e| e.to_string())
      })
      .ok()
      .flatten()
      .and_then(|w| w.parse().ok())
  }

  fn save_file_list_width(&self, width: f32) -> Result<(), String> {
    self.with_db(|db| {
      db.set_setting(FILE_LIST_WIDTH_KEY, &(width as i64).to_string())
        .map_err(|e| e.to_string())
    })
  }

  fn changed_files(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
  ) -> Result<Vec<JjFileChange>, String> {
    match self.remote_containing(repo_path) {
      Some(remote) => remote.changed_files(workspace_id),
      None => core::list_changed_files(repo_path, workspace_id),
    }
  }

  fn workspace_diff(&self, repo_path: &str, workspace_id: i64) -> Result<JjRevisionDiff, String> {
    match self.remote_containing(repo_path) {
      Some(remote) => remote.workspace_diff(workspace_id),
      None => core::workspace_diff(repo_path, workspace_id),
    }
  }

  fn home_diff(&self, repo_path: &str) -> Option<Result<JjRevisionDiff, String>> {
    // A remote host has no home diff to ask for.
    if self.remote_containing(repo_path).is_some() {
      return None;
    }
    let state = tauri::Manager::state::<crate::AppState>(self.app());
    let style = core::resolve_conflict_marker_style(&state.db);
    Some(core::home_diff(repo_path, &style))
  }

  fn file_hunks(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    paths: Vec<String>,
    token: Option<&str>,
  ) -> Result<WorkspaceFileHunksBatch, String> {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote.file_hunks_batch(workspace_id, paths, token);
    }
    let state = tauri::Manager::state::<crate::AppState>(self.app());
    let style = core::resolve_conflict_marker_style(&state.db);
    core::list_file_hunks_batch(repo_path, workspace_id, paths, &style, token)
  }

  fn file_lines(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    path: &str,
    start: usize,
    end: usize,
  ) -> Result<Vec<String>, String> {
    match self.remote_containing(repo_path) {
      Some(remote) => remote
        .file_lines(workspace_id, path, false, start, end)
        .map(|l| l.lines),
      None => {
        core::get_file_lines(repo_path, workspace_id, path, false, start, end).map(|l| l.lines)
      }
    }
  }

  fn generated_files(&self, repo_path: &str, workspace_id: Option<i64>) -> GeneratedFiles {
    // A remote workspace's files are not on this machine.
    if self.remote_containing(repo_path).is_some() {
      return GeneratedFiles::default();
    }
    core::changes::resolve_workspace_dir(repo_path, workspace_id)
      .map(|dir| GeneratedFiles::read(&dir))
      .unwrap_or_default()
  }

  fn discard_file(&self, workspace_path: &str, path: &str) -> Result<(), String> {
    match self.remote_containing(workspace_path) {
      Some(remote) => remote.restore_file(workspace_path, path).map(drop),
      None => core::discard_file_changes(workspace_path, path).map(|_| ()),
    }
  }

  fn commit(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    message: &str,
  ) -> Result<String, String> {
    match self.remote_containing(repo_path) {
      Some(remote) => remote.create_commit(workspace_id, message),
      None => core::commit_workspace_with_auto_push(repo_path, workspace_id, message),
    }
  }

  fn split(
    &self,
    workspace_path: &str,
    message: &str,
    paths: Vec<String>,
  ) -> Result<String, String> {
    match self.remote_containing(workspace_path) {
      Some(remote) => remote.split(workspace_path, message, paths),
      None => core::split_working_copy(workspace_path, message, paths),
    }
  }

  fn stash_all(&self, repo_path: &str, workspace_id: Option<i64>) -> Result<StashEntry, String> {
    match self.remote_containing(repo_path) {
      Some(remote) => remote.stash_changes(workspace_id),
      None => core::stash_workspace_changes(repo_path, workspace_id),
    }
  }

  fn load_review(
    &self,
    repo_path: &str,
    workspace_id: i64,
  ) -> Result<Option<PendingReview>, String> {
    crate::core::review_drafts::pending_review(&self.state_scope(repo_path), workspace_id)
  }

  fn save_review(
    &self,
    repo_path: &str,
    workspace_id: i64,
    comments: &str,
    summary: Option<&str>,
    notes: Option<&str>,
  ) -> Result<(), String> {
    let scope = self.state_scope(repo_path);
    crate::core::review_drafts::save_pending_review(&scope, workspace_id, comments, summary, notes)
  }

  fn clear_review(&self, repo_path: &str, workspace_id: i64) -> Result<(), String> {
    crate::core::review_drafts::clear_pending_review(&self.state_scope(repo_path), workspace_id)
  }

  fn review_threads(&self, repo_path: &str, branch: &str) -> Result<Vec<GhReviewThread>, String> {
    // A remote repository reads no pull request, so it has no threads.
    if self.remote_containing(repo_path).is_some() {
      return Ok(Vec::new());
    }
    crate::core::github_cli::branch_review_threads(repo_path, branch)
  }

  fn react(&self, comment_id: &str, content: &str, on: bool) -> Result<(), String> {
    crate::core::github_cli::set_reaction(comment_id, content, on)
  }

  fn resolve_thread(&self, thread_id: &str) -> Result<(), String> {
    crate::core::github_cli::resolve_review_thread(thread_id)
  }

  fn agent_comments(
    &self,
    repo_path: &str,
    workspace_id: i64,
  ) -> Result<Vec<AgentReviewComment>, String> {
    crate::core::agent_review::workspace_comments(&self.state_scope(repo_path), workspace_id)
  }

  fn keep_sent_comments(
    &self,
    repo_path: &str,
    workspace_id: i64,
    comments: &[crate::core::review::LineComment],
  ) -> Result<(), String> {
    crate::core::agent_review::keep_sent_comments(
      &self.state_scope(repo_path),
      workspace_id,
      comments,
    )
  }

  fn resolve_agent_comment(&self, repo_path: &str, id: &str) -> Result<(), String> {
    crate::core::agent_review::resolve_comment(&self.state_scope(repo_path), id)
  }

  fn delete_agent_comment(&self, repo_path: &str, id: &str) -> Result<(), String> {
    crate::core::agent_review::delete_comment(&self.state_scope(repo_path), id)
  }

  fn apply_agent_suggestion(&self, repo_path: &str, id: &str) -> Result<(), String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(unsupported("Applying a review suggestion"));
    }
    crate::core::agent_review::apply_agent_review_suggestion(repo_path.into(), id.into())
  }

  fn apply_suggestion(
    &self,
    workspace_path: &str,
    path: &str,
    (start, end): (u32, u32),
    original: &[String],
    suggested: &str,
  ) -> Result<(), String> {
    if self.remote_containing(workspace_path).is_some() {
      return Err(unsupported("Applying a suggestion"));
    }
    crate::core::agent_review::splice_lines(
      workspace_path,
      path,
      start.into(),
      end.into(),
      Some(original),
      suggested,
    )
  }

  fn mark_viewed(&self, workspace_path: &str, path: &str, hash: &str) -> Result<(), String> {
    let state = tauri::Manager::state::<crate::AppState>(self.app());
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.mark_file_viewed(&self.state_scope(workspace_path), path, hash)
      .map_err(|e| e.to_string())
  }

  fn unmark_viewed(&self, workspace_path: &str, path: &str) -> Result<(), String> {
    let state = tauri::Manager::state::<crate::AppState>(self.app());
    let db = state.db.lock().map_err(|e| e.to_string())?;
    db.unmark_file_viewed(&self.state_scope(workspace_path), path)
      .map_err(|e| e.to_string())
  }

  fn mark_reviewed(
    &self,
    repo_path: &str,
    workspace_path: &str,
    decision: &Decision,
  ) -> Result<(), String> {
    crate::core::review_decisions::mark_reviewed(
      &self.state_scope(repo_path),
      &self.state_scope(workspace_path),
      decision,
    )
  }

  fn undo_reviewed(
    &self,
    repo_path: &str,
    workspace_path: &str,
    fragment: &Fragment,
  ) -> Result<(), String> {
    crate::core::review_decisions::undo_reviewed(
      &self.state_scope(repo_path),
      &self.state_scope(workspace_path),
      fragment,
    )
  }

  fn reviewed_hunks(&self, repo_path: &str, workspace_path: &str) -> Result<Vec<Decision>, String> {
    crate::core::review_decisions::reviewed(
      &self.state_scope(repo_path),
      &self.state_scope(workspace_path),
    )
  }

  fn viewed_files(&self, workspace_path: &str) -> Result<Vec<(String, String)>, String> {
    let state = tauri::Manager::state::<crate::AppState>(self.app());
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let views = db
      .get_viewed_files(&self.state_scope(workspace_path))
      .map_err(|e| e.to_string())?;
    Ok(
      views
        .into_iter()
        .map(|v| (v.file_path, v.content_hash))
        .collect(),
    )
  }

  fn github_remote(&self, repo_path: &str) -> bool {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote.git_remote().ok().flatten().is_some();
    }
    crate::core::github_cli::remote(repo_path)
      .ok()
      .flatten()
      .is_some()
  }

  fn editor_apps(&self) -> EditorApps {
    let apps = crate::binary_paths::get_editor_apps_cache().unwrap_or_default();
    let has = |key: &str| apps.get(key).copied().unwrap_or(false);
    EditorApps {
      cursor: has("cursor"),
      vscode: has("vscode"),
      zed: has("zed"),
    }
  }

  fn reveal(&self, path: &str) {
    use tauri_plugin_opener::OpenerExt;
    if let Err(err) = self.app().opener().reveal_item_in_dir(path) {
      log::warn!("failed to reveal {path}: {err}");
      self.toast(
        crate::gpui_shell::native::ToastTone::Error,
        "Open failed",
        err.to_string(),
      );
    }
  }
}

/// A working-copy file (`ParsedFileChange`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
  pub path: String,
  /// jj's status letter: `M`, `A`, `D`, `R`, `C`...
  pub status: String,
  pub old_path: Option<String>,
  /// [`JjFileChange::mode_change`].
  pub mode_change: Option<(String, String)>,
}

impl ChangedFile {
  /// `parseJjChangedFiles`.
  pub fn parse(files: &[JjFileChange]) -> Vec<ChangedFile> {
    files
      .iter()
      .map(|f| ChangedFile {
        path: f.path.clone(),
        status: f.status.clone(),
        old_path: f.previous_path.clone(),
        mode_change: f.mode_change.clone(),
      })
      .collect()
  }
}

/// The files the tab lists, from one read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
  pub files: Vec<ChangedFile>,
  /// Committed on the branch, conflicted paths included.
  pub committed: Vec<JjFileChange>,
  pub committed_hunks: HashMap<String, FileHunks>,
  /// `liveConflictedFiles`, once read; `None` keeps the status's list.
  pub conflicted: Option<Vec<String>>,
  /// Listed paths that are generated, their diffs behind "Load diff".
  pub generated: HashSet<String>,
  /// The diff `files` were read from (`working_copy_token`), when known.
  pub token: Option<String>,
  /// Each file's `content_id` in that diff, where known.
  pub content_ids: HashMap<String, String>,
  /// Dirty files also committed, shown as one diff from the fork point to
  /// the working copy (their `committed_hunks`) while Committed shows:
  /// hidden, they show the working copy's diff, new changes alone.
  pub branch_diff: HashSet<String>,
}

impl Snapshot {
  /// Committed on the branch with no working-copy change: the card shows
  /// only committed work.
  pub fn purely_committed(&self, path: &str) -> bool {
    self.committed.iter().any(|f| f.path == path) && !self.files.iter().any(|f| f.path == path)
  }

  /// How many files the review summary counts.
  /// Uncommitted and committed paths, each once: an empty working copy
  /// on top of branch commits still has a diff to review.
  pub fn review_file_count(&self) -> usize {
    let paths: HashSet<&str> = self
      .files
      .iter()
      .map(|f| f.path.as_str())
      .chain(self.committed.iter().map(|f| f.path.as_str()))
      .collect();
    paths.len()
  }

  /// What `loadChangedFiles` keeps of a workspace's diff.
  pub fn from_workspace_diff(diff: JjRevisionDiff, show_committed: Option<bool>) -> Self {
    let files = ChangedFile::parse(&diff.uncommitted_files);
    let content_ids = diff
      .uncommitted_files
      .iter()
      .filter_map(|f| Some((f.path.clone(), f.content_id.clone()?)))
      .collect();
    let conflicted = diff.conflicted_files.clone();
    let uncommitted: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mut committed = diff.committed_files.clone();
    for path in &conflicted {
      if !uncommitted.contains(path.as_str()) && !committed.iter().any(|f| &f.path == path) {
        committed.push(JjFileChange {
          path: path.clone(),
          status: "C".into(),
          previous_path: None,
          changed_line_count: 0,
          diff_deferred: false,
          content_id: None,
          mode_change: None,
        });
      }
    }
    let branch_diff = if show_committed == Some(true) {
      diff
        .hunks_by_file
        .iter()
        .filter(|f| uncommitted.contains(f.path.as_str()) && !conflicted.contains(&f.path))
        .map(|f| f.path.clone())
        .collect()
    } else {
      HashSet::new()
    };
    let committed_hunks = diff
      .hunks_by_file
      .into_iter()
      .filter(|f| {
        show_committed == Some(true)
          || uncommitted.contains(f.path.as_str())
          || conflicted.contains(&f.path)
      })
      .map(|f| {
        let hunks = FileHunks {
          hunks: f.hunks.into(),
          ..FileHunks::default()
        };
        (f.path, hunks)
      })
      .collect();
    Snapshot {
      files,
      committed,
      committed_hunks,
      conflicted: Some(conflicted),
      generated: HashSet::new(),
      token: diff.working_copy_token,
      content_ids,
      branch_diff,
    }
  }

  /// `path` shows its branch diff rather than the working copy's.
  pub fn shows_branch_diff(&self, path: &str) -> bool {
    self.branch_diff.contains(path)
  }

  /// Takes the hunks of committed files that read the same as in
  /// `previous`, so that comparing the two is a pointer check and the
  /// rows built from them are kept.
  pub fn sharing_hunks(mut self, previous: Option<&Snapshot>) -> Self {
    let Some(previous) = previous else {
      return self;
    };
    for (path, new) in &mut self.committed_hunks {
      if let Some(old) = previous.committed_hunks.get(path) {
        if new.hunks != old.hunks {
          continue;
        }
        new.hunks = old.hunks.clone();
      }
    }
    self
  }

  /// Marks the listed paths `rules` call generated.
  pub fn with_generated(mut self, rules: &GeneratedFiles) -> Self {
    self.generated = self
      .files
      .iter()
      .map(|f| &f.path)
      .chain(self.committed.iter().map(|f| &f.path))
      .filter(|path| rules.is_generated(path))
      .cloned()
      .collect();
    self
  }

  pub fn from_home(files: &[JjFileChange]) -> Self {
    Snapshot {
      files: ChangedFile::parse(files),
      ..Snapshot::default()
    }
  }
}

/// `filterVisibleCommittedFiles`: committed files show when the toggle is
/// on, or when they are also dirty or conflicted. By index into `committed`.
pub fn visible_committed_at(
  committed: &[JjFileChange],
  show: bool,
  always: &HashSet<String>,
) -> Vec<usize> {
  committed
    .iter()
    .enumerate()
    .filter(|(_, f)| show || always.contains(&f.path))
    .map(|(ix, _)| ix)
    .collect()
}

/// Which list a file click came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
  Changes,
  Selected,
}

/// `useFileStaging`: the files picked for the next commit ("Selected"),
/// and the rows highlighted in each list. All client-side: jj has no index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Staging {
  pub staged: HashSet<String>,
  pub selected: HashSet<String>,
  /// Index into all files.
  pub anchor: Option<usize>,
  pub selected_staged: HashSet<String>,
  /// Index into the staged list.
  pub staged_anchor: Option<usize>,
}

impl Staging {
  pub fn unstaged<'a>(&self, files: &'a [ChangedFile]) -> Vec<&'a ChangedFile> {
    files
      .iter()
      .filter(|f| !self.staged.contains(&f.path))
      .collect()
  }

  pub fn staged_list<'a>(&self, files: &'a [ChangedFile]) -> Vec<&'a ChangedFile> {
    files
      .iter()
      .filter(|f| self.staged.contains(&f.path))
      .collect()
  }

  /// `handleFileSelect` / `handleStagedFileSelect`: shift picks the range
  /// from the anchor, cmd toggles, a plain click picks just this row.
  pub fn click(&mut self, list: List, files: &[ChangedFile], path: &str, shift: bool, meta: bool) {
    let paths: Vec<String> = match list {
      List::Changes => files.iter().map(|f| f.path.clone()).collect(),
      List::Selected => self
        .staged_list(files)
        .iter()
        .map(|f| f.path.clone())
        .collect(),
    };
    let Some(idx) = paths.iter().position(|p| p == path) else {
      return;
    };
    let (set, anchor) = match list {
      List::Changes => (&mut self.selected, &mut self.anchor),
      List::Selected => (&mut self.selected_staged, &mut self.staged_anchor),
    };
    match *anchor {
      Some(from) if shift => {
        set.clear();
        let (a, b) = (from.min(idx), from.max(idx));
        set.extend(paths[a..=b.min(paths.len() - 1)].iter().cloned());
      }
      _ if meta => {
        if !set.remove(path) {
          set.insert(path.to_string());
        }
      }
      _ => {
        if !(set.len() == 1 && set.contains(path)) {
          set.clear();
          set.insert(path.to_string());
        }
      }
    }
    *anchor = Some(idx);
  }

  /// `handleStageFile`: the whole selection when `path` is in it.
  pub fn stage(&mut self, path: &str) {
    if self.selected.len() > 1 && self.selected.contains(path) {
      let picked: Vec<String> = self.selected.drain().collect();
      self.staged.extend(picked);
    } else {
      self.staged.insert(path.to_string());
    }
    self.selected.clear();
  }

  pub fn unstage(&mut self, path: &str) {
    self.staged.remove(path);
    self.selected_staged.clear();
  }

  pub fn unstage_all(&mut self) {
    self.staged.clear();
    self.selected_staged.clear();
  }

  /// The "Changes" Plus button: all unstaged, or none when all already are.
  pub fn toggle_all_unstaged(&mut self, files: &[ChangedFile]) {
    let unstaged: Vec<String> = self
      .unstaged(files)
      .iter()
      .map(|f| f.path.clone())
      .collect();
    if !unstaged.is_empty() && self.selected.len() == unstaged.len() {
      self.selected.clear();
    } else {
      self.selected = unstaged.iter().cloned().collect();
    }
    if let Some(last) = unstaged.last() {
      self.anchor = files.iter().position(|f| &f.path == last);
    }
  }

  /// Cmd+A: every row of the list that has a selection, not a toggle.
  pub fn select_all(&mut self, files: &[ChangedFile]) {
    if !self.selected_staged.is_empty() {
      let staged: Vec<String> = self
        .staged_list(files)
        .iter()
        .map(|f| f.path.clone())
        .collect();
      self.staged_anchor = staged.len().checked_sub(1);
      self.selected_staged = staged.into_iter().collect();
    } else {
      let unstaged: Vec<String> = self
        .unstaged(files)
        .iter()
        .map(|f| f.path.clone())
        .collect();
      if let Some(last) = unstaged.last() {
        self.anchor = files.iter().position(|f| &f.path == last);
      }
      self.selected = unstaged.into_iter().collect();
    }
  }

  /// The paths a row action applies to: the selection when the row is in
  /// it, else the row (`filesFor`).
  pub fn targets(&self, path: &str) -> Vec<String> {
    if self.selected.contains(path) {
      let mut all: Vec<String> = self.selected.iter().cloned().collect();
      all.sort();
      all
    } else {
      vec![path.to_string()]
    }
  }

  /// The paths a row's viewed mark applies to: the selection, staged or
  /// not, that the row is in, else the row.
  pub fn viewed_targets(&self, path: &str) -> Vec<String> {
    let set = [&self.selected, &self.selected_staged]
      .into_iter()
      .find(|s| s.contains(path));
    let mut all: Vec<String> = match set {
      Some(set) => set.iter().cloned().collect(),
      None => vec![path.to_string()],
    };
    all.sort();
    all
  }

  /// Drops paths no longer listed.
  pub fn retain(&mut self, files: &[ChangedFile]) {
    let listed: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    self.staged.retain(|p| listed.contains(p.as_str()));
    self.selected.retain(|p| listed.contains(p.as_str()));
    self.selected_staged.retain(|p| listed.contains(p.as_str()));
  }
}

/// The "Changes" Plus button's tooltip.
pub fn select_all_label(selected: usize, files: usize) -> &'static str {
  if selected == files {
    "Deselect all"
  } else {
    "Select all"
  }
}

/// `commitLabel`.
pub fn commit_label(selected: usize) -> String {
  match selected {
    0 => "Commit".into(),
    1 => "Commit 1 file".into(),
    n => format!("Commit {n} files"),
  }
}

/// What a commit button does after committing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitAction {
  Commit,
  Push,
  Pr,
}

pub fn pending_label(action: CommitAction) -> &'static str {
  match action {
    CommitAction::Push => "Pushing…",
    CommitAction::Pr => "Creating PR…",
    CommitAction::Commit => "Committing…",
  }
}

/// `performCommit`'s checks: the message to commit, or the toast's text.
pub fn check_message(message: &str) -> Result<String, &'static str> {
  let message = message.trim();
  if message.is_empty() {
    Err("Enter a commit message.")
  } else if message.chars().count() > MAX_MESSAGE {
    Err("Please keep the message under 500 characters.")
  } else {
    Ok(message.to_string())
  }
}

/// A row's file name and the directory shown after it.
pub fn split_path(path: &str) -> (String, Option<String>) {
  let path = path.trim_end_matches('/');
  match path.rsplit_once('/') {
    Some((dir, name)) if !name.is_empty() => (name.to_string(), Some(dir.to_string())),
    _ => (path.to_string(), None),
  }
}

/// `isBinaryFile`.
pub fn is_binary(path: &str) -> bool {
  const EXTENSIONS: [&str; 25] = [
    ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".svg", ".pdf", ".zip", ".tar", ".gz", ".rar",
    ".7z", ".exe", ".dll", ".so", ".dylib", ".mp3", ".mp4", ".avi", ".mov", ".wmv", ".woff",
    ".woff2", ".ttf",
  ];
  let lower = path.to_ascii_lowercase();
  EXTENSIONS.iter().any(|e| lower.ends_with(e)) || lower.ends_with(".eot")
}

/// The file's full path, for copying and opening.
pub fn full_path(workspace_path: &str, path: &str) -> String {
  if path.starts_with('/') {
    path.to_string()
  } else {
    format!("{}/{path}", workspace_path.trim_end_matches('/'))
  }
}

/// `computeHunksHash`: djb2 over each hunk's header and lines, in hex.
pub fn hunks_hash(hunks: &[JjDiffHunk]) -> String {
  let mut hash: u64 = 5381;
  // Hashes UTF-16 units, as JS `charCodeAt` counts, over the `|`-joined hunks without joining.
  let mut add = |text: &str| {
    for unit in text.encode_utf16() {
      hash = (hash * 33 + u64::from(unit)) % (1 << 32);
    }
  };
  for (i, hunk) in hunks.iter().enumerate() {
    if i > 0 {
      add("|");
    }
    add(&hunk.header);
    hunk.lines.iter().for_each(|line| add(line));
  }
  format!("{hash:x}")
}

/// Added and removed lines.
pub fn line_counts(hunks: &[JjDiffHunk]) -> (usize, usize) {
  hunks
    .iter()
    .flat_map(|h| &h.lines)
    .fold((0, 0), |(a, d), l| {
      if l.starts_with('+') {
        (a + 1, d)
      } else if l.starts_with('-') {
        (a, d + 1)
      } else {
        (a, d)
      }
    })
}

/// The hunks of a file's branch diff (fork point to working copy) that
/// hold no change of its working-copy diff (`working`): already committed.
/// Both diffs number the working copy's lines alike, so a hunk is matched
/// by the lines it spans there, context included: a diff may place a
/// change anywhere among identical lines.
pub fn committed_hunks(branch: &[JjDiffHunk], working: &[JjDiffHunk]) -> HashSet<usize> {
  let dirty: Vec<u32> = working.iter().flat_map(changed_lines).collect();
  branch
    .iter()
    .enumerate()
    .filter(|(_, hunk)| {
      let (_, start) = core::review::hunk_starts(&hunk.header);
      let len = hunk
        .lines
        .iter()
        .filter(|l| !l.starts_with(['-', '\\']))
        .count() as u32;
      !dirty.iter().any(|n| (start..=start + len).contains(n))
    })
    .map(|(h, _)| h)
    .collect()
}

/// Where a hunk's changes land in the working copy: an added line's number,
/// and a removed line's as the number of the line it was removed before.
fn changed_lines(hunk: &JjDiffHunk) -> impl Iterator<Item = u32> + '_ {
  let (_, mut new) = core::review::hunk_starts(&hunk.header);
  hunk
    .lines
    .iter()
    .filter_map(move |line| match line.as_bytes().first() {
      Some(b'+') => {
        new += 1;
        Some(new - 1)
      }
      Some(b'-') => Some(new),
      Some(b'\\') => None,
      _ => {
        new += 1;
        None
      }
    })
}

/// A file's diff as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileHunks {
  pub hunks: Arc<Vec<JjDiffHunk>>,
  pub loading: bool,
  pub error: Option<String>,
  /// The file's `content_id` the hunks were read at, when known: a reread
  /// listing the same id keeps them.
  pub content_id: Option<String>,
}

/// What a file card shows below its header (`fileDisplayState.body`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
  Collapsed,
  Binary,
  Deleted,
  Loading,
  Error,
  Empty,
  /// The diff was read and holds no hunks, such as a mode change: the card
  /// is its header alone, with nothing to collapse.
  Bare,
  /// A generated file whose diff waits behind "Load diff".
  Generated,
  /// Changed lines past [`LARGE_FILE_LINES`].
  Large(usize),
  Hunks,
  /// A Markdown file's hunks drawn as Markdown.
  Preview,
}

/// The inputs to [`body`].
pub struct BodyInput<'a> {
  pub path: &'a str,
  pub status: &'a str,
  pub renamed: bool,
  pub data: Option<&'a FileHunks>,
  pub collapsed: bool,
  pub comment_activity: bool,
  pub expanded_large: bool,
  pub generated: bool,
  /// "Load diff" was clicked on the generated file.
  pub loaded_generated: bool,
  /// The Markdown file shows its hunks drawn as Markdown.
  pub preview: bool,
}

/// Whether the tab draws a diff for the file: a binary file shows a note
/// and a deleted one a placeholder, so their hunks are not read. A
/// working-copy move has no edits to read.
pub fn draws_hunks(path: &str, status: &str) -> bool {
  !is_binary(path) && status != "D" && status != "R"
}

/// Whether the tab reads the file's hunks: those it draws, and with the
/// move-aware diff a deleted file's, to find where its lines went.
pub fn reads_hunks(path: &str, status: &str, move_aware: bool) -> bool {
  draws_hunks(path, status) || (move_aware && status == "D" && !is_binary(path))
}

/// Whether the card is its header alone ([`Body::Bare`]): the diff was read
/// and holds no hunks. A conflicted file keeps its note instead.
pub fn is_bare(input: &BodyInput, conflicted: bool) -> bool {
  !conflicted
    && draws_hunks(input.path, input.status)
    && input
      .data
      .is_some_and(|d| !d.loading && d.error.is_none() && d.hunks.is_empty())
}

/// What a bare card's header says changed, since it shows no lines.
pub fn bare_note(status: &str, mode_change: Option<&(String, String)>) -> Option<String> {
  match (mode_change, status) {
    (Some((old, new)), _) => Some(format!("File mode {old} → {new}")),
    (None, "A") => Some("Empty file".into()),
    // The header already names a rename.
    (None, "R") => None,
    (None, _) => Some("No line changes".into()),
  }
}

/// Whether the file card is shut: comments keep it open; binary files and
/// renames start shut.
pub fn is_collapsed(input: &BodyInput) -> bool {
  !input.comment_activity && (is_binary(input.path) || input.renamed || input.collapsed)
}

pub fn body(input: &BodyInput) -> Body {
  if is_collapsed(input) {
    return Body::Collapsed;
  }
  if is_binary(input.path) {
    return Body::Binary;
  }
  if input.status == "D" {
    return Body::Deleted;
  }
  if input.generated && !input.loaded_generated {
    return Body::Generated;
  }
  let Some(data) = input.data.filter(|d| !d.loading) else {
    return Body::Loading;
  };
  if data.error.is_some() {
    return Body::Error;
  }
  if data.hunks.is_empty() {
    return Body::Empty;
  }
  let (a, d) = line_counts(&data.hunks);
  if a + d > LARGE_FILE_LINES && !input.expanded_large {
    return Body::Large(a + d);
  }
  if input.preview {
    return Body::Preview;
  }
  Body::Hunks
}

/// What a run of a hunk's lines did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
  Context,
  Added,
  Removed,
}

/// A hunk's lines as runs of Markdown, by what they did. Each run is drawn
/// on its own, so a code fence a run leaves open is closed there and opened
/// again in the next.
pub fn markdown_runs(lines: &[String]) -> Vec<(Run, String)> {
  let mut runs: Vec<(Run, String)> = Vec::new();
  let mut fence: Option<&str> = None;
  for line in lines {
    let (run, text) = if let Some(text) = line.strip_prefix('+') {
      (Run::Added, text)
    } else if let Some(text) = line.strip_prefix('-') {
      (Run::Removed, text)
    } else if line.starts_with('\\') {
      // "\ No newline at end of file"
      continue;
    } else {
      (Run::Context, line.strip_prefix(' ').unwrap_or(line))
    };
    match runs.last_mut() {
      Some((last, body)) if *last == run => {
        body.push('\n');
        body.push_str(text);
      }
      last => {
        let mut body = String::new();
        if let (Some(mark), Some((_, prev))) = (fence, last) {
          prev.push('\n');
          prev.push_str(mark);
          body.push_str(mark);
          body.push('\n');
        }
        body.push_str(text);
        runs.push((run, body));
      }
    }
    let trimmed = text.trim_start();
    for mark in ["```", "~~~"] {
      if trimmed.starts_with(mark) {
        fence = match fence {
          Some(open) if open == mark => None,
          None => Some(mark),
          open => open,
        };
      }
    }
  }
  runs
}

/// Lines of every loaded working-copy diff, for the large-changeset gate.
pub fn total_lines<'a>(files: impl Iterator<Item = &'a FileHunks>) -> usize {
  files
    .filter(|f| !f.loading)
    .flat_map(|f| f.hunks.iter())
    .map(|h| h.lines.len())
    .sum()
}

#[expect(clippy::expect_used, reason = "constant pattern")]
static NEW_RANGE: LazyLock<Regex> = LazyLock::new(|| {
  Regex::new(r"@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@").expect("hunk header regex")
});

/// The hunk's new-side start and length.
pub fn new_range(header: &str) -> (usize, usize) {
  NEW_RANGE
    .captures(header)
    .map(|c| {
      (
        c[1].parse().unwrap_or(1),
        c.get(2).map_or(1, |n| n.as_str().parse().unwrap_or(1)),
      )
    })
    .unwrap_or((1, 1))
}

/// The new-side lines a hunk shows, `first..=last`; one that only removes
/// lines shows none (`last == first - 1`).
pub fn new_lines(header: &str) -> (usize, usize) {
  match new_range(header) {
    (start, 0) => (start.saturating_add(1), start),
    (start, count) => (start, start.saturating_add(count - 1)),
  }
}

#[expect(clippy::expect_used, reason = "constant pattern")]
static OLD_RANGE: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"@@ -(\d+)(?:,(\d+))?").expect("hunk header regex"));

/// The old-side lines a hunk shows, as [`new_lines`] numbers the new side.
fn old_lines(header: &str) -> (usize, usize) {
  let (start, count): (usize, usize) = OLD_RANGE
    .captures(header)
    .map(|c| {
      (
        c[1].parse().unwrap_or(1),
        c.get(2).map_or(1, |n| n.as_str().parse().unwrap_or(1)),
      )
    })
    .unwrap_or((1, 1));
  match count {
    0 => (start.saturating_add(1), start),
    _ => (start, start.saturating_add(count - 1)),
  }
}

/// The old and new numbers of new-side line `new`, an unchanged line read
/// above (or, `after`, below) the hunk `header` opens.
pub fn context_number(header: &str, after: bool, new: usize) -> (i64, i64) {
  let (old_first, old_last) = old_lines(header);
  let (new_first, new_last) = new_lines(header);
  let shift = if after {
    (old_last as i64).saturating_sub(new_last as i64)
  } else {
    (old_first as i64).saturating_sub(new_first as i64)
  };
  ((new as i64).saturating_add(shift), new as i64)
}

/// The old and new numbers of row `i` of the `read` lines shown above (or,
/// `after`, below) the hunk `header` opens.
pub fn context_row_numbers(header: &str, after: bool, read: usize, i: usize) -> (i64, i64) {
  let (first, last) = new_lines(header);
  let new = if after {
    last.saturating_add(1).saturating_add(i)
  } else {
    (first + i).saturating_sub(read)
  };
  context_number(header, after, new)
}

/// Unchanged lines closing the hunk. The backend's diff keeps
/// [`DIFF_CONTEXT`] of them unless the file ends first.
fn trailing_context(hunk: &JjDiffHunk) -> usize {
  hunk
    .lines
    .iter()
    .rev()
    .filter(|l| !l.starts_with('\\'))
    .take_while(|l| !l.starts_with('+') && !l.starts_with('-'))
    .count()
}

/// The lines `first..=last` "Show more lines" reads next above and below a
/// hunk, `None` on a side with nothing hidden.
pub type ContextReads = (Option<(usize, usize)>, Option<(usize, usize)>);

/// The lines "Show more lines" reads next above and below hunk `h`, or
/// `None` on a side where nothing is hidden: the file's start or end, or the
/// lines shown for the neighbouring hunk. `loaded(i)` is the lines read so
/// far above and below hunk `i`; `ended` means a read below `h` came back
/// short.
pub fn context_ranges(
  hunks: &[JjDiffHunk],
  h: usize,
  loaded: impl Fn(usize) -> (usize, usize),
  ended: bool,
) -> ContextReads {
  let (first, last) = new_lines(&hunks[h].header);
  let (above, below) = loaded(h);
  let floor = match h.checked_sub(1) {
    Some(prev) => new_lines(&hunks[prev].header)
      .1
      .saturating_add(loaded(prev).1),
    None => 0,
  };
  let before = first
    .saturating_sub(1)
    .checked_sub(above)
    .filter(|end| *end > floor)
    .map(|end| ((end + 1).saturating_sub(CONTEXT_STEP).max(floor + 1), end));
  let start = last.saturating_add(1).saturating_add(below);
  let after = match hunks.get(h + 1) {
    Some(next) => {
      let ceiling = new_lines(&next.header).0.saturating_sub(loaded(h + 1).0);
      (start < ceiling).then(|| {
        (
          start,
          start.saturating_add(CONTEXT_STEP - 1).min(ceiling - 1),
        )
      })
    }
    None if ended || (below == 0 && trailing_context(&hunks[h]) < DIFF_CONTEXT) => None,
    None => Some((start, start.saturating_add(CONTEXT_STEP - 1))),
  };
  (before, after)
}

/// The whole of the hidden gaps above and below hunk `h`, as
/// [`context_ranges`] reads them a step at a time. Below the last hunk the
/// file's end is unknown, so that gap is `None`.
pub fn gap_ranges(
  hunks: &[JjDiffHunk],
  h: usize,
  loaded: impl Fn(usize) -> (usize, usize),
  ended: bool,
) -> ContextReads {
  let (first, last) = new_lines(&hunks[h].header);
  let (above, below) = loaded(h);
  let floor = match h.checked_sub(1) {
    Some(prev) => new_lines(&hunks[prev].header)
      .1
      .saturating_add(loaded(prev).1),
    None => 0,
  };
  let before = first
    .saturating_sub(1)
    .checked_sub(above)
    .filter(|end| *end > floor)
    .map(|end| (floor + 1, end));
  let after = hunks.get(h + 1).and_then(|next| {
    let start = last.saturating_add(1).saturating_add(below);
    let ceiling = new_lines(&next.header).0.saturating_sub(loaded(h + 1).0);
    (!ended && start < ceiling).then(|| (start, ceiling - 1))
  });
  (before, after)
}

/// A conflict region as the tab numbers it (`useConflicts`).
#[derive(Debug, Clone)]
pub struct Conflict {
  pub id: String,
  pub number: usize,
  pub region: ConflictRegionView,
}

/// A file's conflict regions, de-duplicated (the backend repeats them on
/// every hunk) and numbered.
pub fn conflicts(path: &str, hunks: &[JjDiffHunk]) -> Vec<Conflict> {
  let mut seen = HashSet::new();
  let mut out = Vec::new();
  for (i, region) in hunks.iter().flat_map(|h| &h.conflict_regions).enumerate() {
    let number = if region.conflict_number > 0 {
      region.conflict_number
    } else {
      i + 1
    };
    let id = format!("{path}-conflict-{number}");
    if seen.insert(id.clone()) {
      out.push(Conflict {
        id,
        number,
        region: region.clone(),
      });
    }
  }
  out
}

/// The region each new-side line number falls in.
pub fn conflict_lines(conflicts: &[Conflict]) -> HashMap<usize, usize> {
  let mut map = HashMap::new();
  for (i, c) in conflicts.iter().enumerate() {
    for line in c.region.start_line..=c.region.end_line {
      map.entry(line).or_insert(i);
    }
  }
  map
}

/// `getConflictDeletedSides`: a side with no content lines is a deletion.
pub fn deleted_sides(region: &ConflictRegionView) -> (bool, bool) {
  let labelled = matches!(
    region.marker_style,
    ConflictStyle::GitMerge | ConflictStyle::GitDiff3 | ConflictStyle::JjGitDiff3
  );
  if !labelled {
    return (false, false);
  }
  let has = |role| {
    region
      .lines
      .iter()
      .any(|l| l.kind == ConflictLineKind::Content && l.role == role && !l.raw.trim().is_empty())
  };
  (!has(ConflictLineRole::Left), !has(ConflictLineRole::Right))
}

/// The section badge on a marker line.
pub fn section_label(region: &ConflictRegionView, role: ConflictLineRole) -> Option<&'static str> {
  if !matches!(
    region.marker_style,
    ConflictStyle::GitMerge | ConflictStyle::GitDiff3 | ConflictStyle::JjGitDiff3
  ) {
    return None;
  }
  match role {
    ConflictLineRole::Start => Some("Side #1"),
    ConflictLineRole::Base => Some("Base"),
    ConflictLineRole::Separator => Some("Side #2"),
    _ => None,
  }
}

/// A rename's new path, with the folders it shares with `old` shown as `…/`.
pub fn renamed_to(old: &str, new: &str) -> String {
  let shared: usize = old
    .split_inclusive('/')
    .zip(new.split_inclusive('/'))
    .take_while(|(a, b)| a == b && a.ends_with('/'))
    .map(|(a, _)| a.len())
    .sum();
  match new.get(shared..) {
    Some(tail) if shared > 0 => format!("…/{tail}"),
    _ => new.to_string(),
  }
}

/// A file header's full path text, for a tooltip, when the header hides
/// some of it: a rename shortened to `…/`, or text that `overflows` its box.
pub fn path_tip(old: Option<&str>, path: &str, arrow: &str, overflows: bool) -> Option<String> {
  let shortened = old.is_some_and(|old| renamed_to(old, path) != path);
  (shortened || overflows).then(|| match old {
    Some(old) => format!("{old} {arrow} {path}"),
    None => path.trim_end_matches('/').to_string(),
  })
}

/// `paths` and the path each moved file among them left, so an action on
/// a move covers both sides.
pub fn with_moved_from(paths: &[String], files: &[ChangedFile]) -> Vec<String> {
  let mut all = paths.to_vec();
  all.extend(
    files
      .iter()
      .filter(|f| paths.contains(&f.path))
      .filter_map(|f| f.old_path.clone()),
  );
  all
}

/// The Discard toast's description.
pub fn discarded(paths: &[String]) -> String {
  match paths {
    [one] => format!("{one} discarded"),
    many => format!("{} files discarded", many.len()),
  }
}

/// The Stash toast's description.
pub fn stashed(entry: &StashEntry) -> String {
  let n = entry.files_changed.len();
  format!(
    "Stashed {n} file{} ({})",
    if n == 1 { "" } else { "s" },
    entry.short_commit_id
  )
}

pub use crate::core::agent_launch::{diff_summary, review_prompt, review_prompt_for};

#[cfg(test)]
mod tests {
  use super::*;

  fn file(path: &str) -> ChangedFile {
    ChangedFile {
      path: path.into(),
      status: "M".into(),
      old_path: None,
      mode_change: None,
    }
  }

  #[test]
  fn an_action_on_a_moved_file_covers_the_path_it_left() {
    let moved = ChangedFile {
      path: "new/x.rs".into(),
      status: "R".into(),
      old_path: Some("old/x.rs".into()),
      mode_change: None,
    };
    let listed = vec![file("a.rs"), moved];
    assert_eq!(
      with_moved_from(&["a.rs".into(), "new/x.rs".into()], &listed),
      vec!["a.rs", "new/x.rs", "old/x.rs"]
    );
  }

  #[test]
  fn a_rename_shortens_the_folders_both_paths_share() {
    assert_eq!(
      renamed_to(
        "pulumi/o11y-access/Pulumi.yaml",
        "pulumi/o11y-team/Pulumi.yaml"
      ),
      "…/o11y-team/Pulumi.yaml"
    );
    assert_eq!(renamed_to("a/b/old.rs", "a/b/new.rs"), "…/new.rs");
    assert_eq!(renamed_to("x/a.rs", "y/a.rs"), "y/a.rs");
    assert_eq!(renamed_to("ab/c.rs", "abc/c.rs"), "abc/c.rs");
  }

  #[test]
  fn a_path_heading_offers_its_full_text_only_when_some_is_hidden() {
    assert_eq!(
      path_tip(Some("src/old/x.ts"), "src/new/x.ts", "->", false).as_deref(),
      Some("src/old/x.ts -> src/new/x.ts"),
      "shortened to …/"
    );
    assert_eq!(path_tip(Some("x/a.rs"), "y/a.rs", "=>", false), None);
    assert_eq!(
      path_tip(Some("x/a.rs"), "y/a.rs", "=>", true).as_deref(),
      Some("x/a.rs => y/a.rs")
    );
    assert_eq!(path_tip(None, "a.rs", "", false), None);
    assert_eq!(path_tip(None, "a.rs", "", true).as_deref(), Some("a.rs"));
  }

  #[test]
  fn a_working_copy_move_reads_no_hunks() {
    assert!(!draws_hunks("new/x.rs", "R"));
    assert!(draws_hunks("x.rs", "M"));
  }

  fn files(paths: &[&str]) -> Vec<ChangedFile> {
    paths.iter().map(|p| file(p)).collect()
  }

  fn hunk(header: &str, lines: &[&str]) -> JjDiffHunk {
    JjDiffHunk {
      id: "h".into(),
      header: header.into(),
      lines: lines.iter().map(|l| l.to_string()).collect(),
      patch: String::new(),
      conflict_style: Default::default(),
      conflict_regions: Vec::new(),
    }
  }

  fn set(paths: &[&str]) -> HashSet<String> {
    paths.iter().map(|p| p.to_string()).collect()
  }

  /// A branch hunk whose span holds no working-copy change is committed;
  /// one that holds an added or a removed working-copy line is not.
  #[test]
  fn committed_hunks_are_those_the_working_copy_does_not_touch() {
    let branch = [
      hunk("@@ -8,3 +8,6 @@", &[" a", "+b", "+c", "+d", " e", " f"]),
      hunk("@@ -40,3 +43,4 @@", &[" g", "+h", " i", " j"]),
      hunk("@@ -90,4 +94,3 @@", &[" k", "-l", " m", " n"]),
    ];
    let working = [
      hunk("@@ -43,2 +43,3 @@", &[" g", "+h", " i"]),
      hunk("@@ -94,3 +94,2 @@", &[" k", "-l", " m"]),
    ];
    assert_eq!(committed_hunks(&branch, &working), HashSet::from([0]));
  }

  /// With nothing changed in the working copy, every branch hunk is committed.
  #[test]
  fn committed_hunks_are_all_of_them_without_a_working_copy_change() {
    let branch = [hunk("@@ -1 +1 @@", &["-a", "+b"])];
    assert_eq!(committed_hunks(&branch, &[]), HashSet::from([0]));
    assert!(committed_hunks(&[], &branch).is_empty());
  }

  #[test]
  fn click_selects_only_the_row() {
    let fs = files(&["a", "b", "c"]);
    let mut s = Staging::default();
    s.click(List::Changes, &fs, "a", false, false);
    s.click(List::Changes, &fs, "b", false, false);
    assert_eq!(s.selected, set(&["b"]));
    assert_eq!(s.anchor, Some(1));
  }

  #[test]
  fn shift_click_selects_the_range_from_the_anchor() {
    let fs = files(&["a", "b", "c", "d"]);
    let mut s = Staging::default();
    s.click(List::Changes, &fs, "d", false, false);
    s.click(List::Changes, &fs, "b", true, false);
    assert_eq!(s.selected, set(&["b", "c", "d"]));
    assert_eq!(s.anchor, Some(1));
  }

  #[test]
  fn meta_click_toggles_the_row() {
    let fs = files(&["a", "b"]);
    let mut s = Staging::default();
    s.click(List::Changes, &fs, "a", false, false);
    s.click(List::Changes, &fs, "b", false, true);
    assert_eq!(s.selected, set(&["a", "b"]));
    s.click(List::Changes, &fs, "a", false, true);
    assert_eq!(s.selected, set(&["b"]));
  }

  #[test]
  fn stage_takes_the_whole_selection_when_the_row_is_in_it() {
    let fs = files(&["a", "b", "c"]);
    let mut s = Staging {
      selected: set(&["a", "b"]),
      ..Default::default()
    };
    s.stage("a");
    assert_eq!(s.staged, set(&["a", "b"]));
    assert!(s.selected.is_empty());
    assert_eq!(
      s.unstaged(&fs)
        .iter()
        .map(|f| f.path.as_str())
        .collect::<Vec<_>>(),
      ["c"]
    );
    s.stage("c");
    assert_eq!(s.staged, set(&["a", "b", "c"]));
  }

  #[test]
  fn toggle_all_unstaged_selects_then_clears() {
    let fs = files(&["a", "b", "c"]);
    let mut s = Staging {
      staged: set(&["b"]),
      ..Default::default()
    };
    s.toggle_all_unstaged(&fs);
    assert_eq!(s.selected, set(&["a", "c"]));
    assert_eq!(s.anchor, Some(2));
    s.toggle_all_unstaged(&fs);
    assert!(s.selected.is_empty());
  }

  #[test]
  fn select_all_prefers_the_selected_list() {
    let fs = files(&["a", "b", "c"]);
    let mut s = Staging {
      staged: set(&["a", "b"]),
      selected_staged: set(&["a"]),
      ..Default::default()
    };
    s.select_all(&fs);
    assert_eq!(s.selected_staged, set(&["a", "b"]));
    assert!(s.selected.is_empty());
  }

  #[test]
  fn labels_count_files() {
    assert_eq!(commit_label(0), "Commit");
    assert_eq!(commit_label(1), "Commit 1 file");
    assert_eq!(commit_label(3), "Commit 3 files");
    assert_eq!(select_all_label(2, 2), "Deselect all");
    assert_eq!(select_all_label(0, 2), "Select all");
  }

  #[test]
  fn check_message_rejects_empty_and_long_messages() {
    assert_eq!(check_message("  "), Err("Enter a commit message."));
    check_message(&"x".repeat(501)).unwrap_err();
    assert_eq!(check_message(" fix it \n"), Ok("fix it".into()));
  }

  #[test]
  fn split_path_separates_name_and_directory() {
    assert_eq!(
      split_path("src/lib/a.ts"),
      ("a.ts".into(), Some("src/lib".into()))
    );
    assert_eq!(split_path("README.md"), ("README.md".into(), None));
  }

  #[test]
  fn hunks_hash_matches_djb2() {
    // "ab" under djb2: ((5381*33 + 97)*33 + 98) = 5863208, in hex.
    let h = hunk("a", &["b"]);
    assert_eq!(hunks_hash(&[h]), format!("{:x}", 5863208));
  }

  #[test]
  fn hunks_hash_joins_hunks_with_a_bar() {
    let djb2 = |text: &str| {
      let hash = text
        .encode_utf16()
        .fold(5381u64, |h, u| (h * 33 + u64::from(u)) % (1 << 32));
      format!("{hash:x}")
    };
    let hunks = [hunk("@@ 1", &["+a", " é"]), hunk("@@ 2", &[])];
    assert_eq!(hunks_hash(&hunks), djb2("@@ 1+a é|@@ 2"));
  }

  #[test]
  fn body_follows_the_display_rules() {
    let loaded = FileHunks {
      hunks: vec![hunk("@@ -1 +1 @@", &["+a"])].into(),
      ..FileHunks::default()
    };
    let input = |path, data| BodyInput {
      path,
      status: "M",
      renamed: false,
      data,
      collapsed: false,
      comment_activity: false,
      expanded_large: false,
      generated: false,
      loaded_generated: false,
      preview: false,
    };
    assert_eq!(body(&input("a.png", Some(&loaded))), Body::Collapsed);
    assert_eq!(body(&input("a.rs", None)), Body::Loading);
    assert_eq!(body(&input("a.rs", Some(&loaded))), Body::Hunks);
    let big = FileHunks {
      hunks: vec![hunk("@@ -1 +1,251 @@", &["+a"; 251])].into(),
      ..FileHunks::default()
    };
    assert_eq!(body(&input("a.rs", Some(&big))), Body::Large(251));
    let deleted = BodyInput {
      status: "D",
      ..input("a.rs", Some(&loaded))
    };
    assert_eq!(body(&deleted), Body::Deleted);
  }

  #[test]
  fn body_previews_markdown_hunks_once_they_are_read() {
    let loaded = FileHunks {
      hunks: vec![hunk("@@ -1 +1 @@", &["+a"])].into(),
      ..FileHunks::default()
    };
    let big = FileHunks {
      hunks: vec![hunk("@@ -1 +1,251 @@", &["+a"; 251])].into(),
      ..FileHunks::default()
    };
    let input = |status, data, preview| BodyInput {
      path: "README.md",
      status,
      renamed: false,
      data,
      collapsed: false,
      comment_activity: false,
      expanded_large: false,
      generated: false,
      loaded_generated: false,
      preview,
    };
    assert_eq!(body(&input("M", Some(&loaded), false)), Body::Hunks);
    assert_eq!(body(&input("M", None, true)), Body::Loading);
    assert_eq!(body(&input("M", Some(&loaded), true)), Body::Preview);
    assert_eq!(body(&input("M", Some(&big), true)), Body::Large(251));
    assert_eq!(body(&input("D", Some(&loaded), true)), Body::Deleted);
  }

  #[test]
  fn markdown_runs_group_a_hunk_by_change() {
    let lines: Vec<String> = [
      " # Title",
      "-old",
      "+new",
      "+more",
      " tail",
      "\\ No newline at end of file",
    ]
    .iter()
    .map(|l| l.to_string())
    .collect();
    assert_eq!(
      markdown_runs(&lines),
      vec![
        (Run::Context, "# Title".to_string()),
        (Run::Removed, "old".to_string()),
        (Run::Added, "new\nmore".to_string()),
        (Run::Context, "tail".to_string()),
      ]
    );
  }

  #[test]
  fn markdown_runs_close_a_code_fence_split_between_runs() {
    let lines: Vec<String> = [" ```rust", "-let a = 1;", "+let a = 2;", " ```"]
      .iter()
      .map(|l| l.to_string())
      .collect();
    assert_eq!(
      markdown_runs(&lines),
      vec![
        (Run::Context, "```rust\n```".to_string()),
        (Run::Removed, "```\nlet a = 1;\n```".to_string()),
        (Run::Added, "```\nlet a = 2;\n```".to_string()),
        (Run::Context, "```\n```".to_string()),
      ]
    );
  }

  #[test]
  fn bare_note_names_what_changed() {
    let mode = ("100644".to_string(), "100755".to_string());
    assert_eq!(
      bare_note("M", Some(&mode)).as_deref(),
      Some("File mode 100644 → 100755")
    );
    assert_eq!(bare_note("A", None).as_deref(), Some("Empty file"));
    assert_eq!(bare_note("M", None).as_deref(), Some("No line changes"));
    // The header already names a rename.
    assert_eq!(bare_note("R", None), None);
  }

  #[test]
  fn body_waits_for_load_diff_on_a_generated_file() {
    let generated = BodyInput {
      path: "Cargo.lock",
      status: "M",
      renamed: false,
      data: None,
      collapsed: false,
      comment_activity: false,
      expanded_large: false,
      generated: true,
      loaded_generated: false,
      preview: false,
    };
    assert_eq!(body(&generated), Body::Generated);
    let loaded = BodyInput {
      loaded_generated: true,
      ..generated
    };
    assert_eq!(body(&loaded), Body::Loading);
  }

  #[test]
  fn snapshot_marks_generated_files_and_committed_files() {
    let change = |path: &str| JjFileChange {
      path: path.into(),
      status: "M".into(),
      previous_path: None,
      changed_line_count: 1,
      diff_deferred: false,
      content_id: None,
      mode_change: None,
    };
    let snapshot = Snapshot {
      files: ChangedFile::parse(&[change("Cargo.lock"), change("src/a.rs")]),
      committed: vec![change("web/package-lock.json"), change("gen/api.ts")],
      ..Snapshot::default()
    }
    .with_generated(&GeneratedFiles::parse("gen/** linguist-generated\n"));
    let mut generated: Vec<&str> = snapshot.generated.iter().map(String::as_str).collect();
    generated.sort();
    assert_eq!(
      generated,
      ["Cargo.lock", "gen/api.ts", "web/package-lock.json"]
    );
  }

  #[test]
  fn expanded_rows_number_old_and_new_sides() {
    // The report: old 117-137 / new 130-150 hidden between two hunks.
    let first = "@@ -110,8 +120,9 @@";
    let next = "@@ -138,6 +151,17 @@";
    // Twenty read below the first hunk: old 118.., new 129..
    assert_eq!(context_row_numbers(first, true, 20, 0), (118, 129));
    assert_eq!(context_row_numbers(first, true, 20, 19), (137, 148));
    // Two read above the next: old 136-137, new 149-150.
    assert_eq!(context_row_numbers(next, false, 2, 0), (136, 149));
    assert_eq!(context_row_numbers(next, false, 2, 1), (137, 150));
  }

  #[test]
  fn context_lines_number_both_sides() {
    // Old 117-137 / new 130-150 hidden between the hunks.
    let header = "@@ -110,7 +123,7 @@";
    assert_eq!(context_number(header, false, 122), (109, 122));
    assert_eq!(context_number(header, true, 130), (117, 130));
    // A hunk that only adds lines: the old side resumes after its start.
    let added = "@@ -5,0 +6,3 @@";
    assert_eq!(context_number(added, false, 5), (5, 5));
    assert_eq!(context_number(added, true, 9), (6, 9));
    // One that only removes them.
    let removed = "@@ -5,2 +4,0 @@";
    assert_eq!(context_number(removed, false, 4), (4, 4));
    assert_eq!(context_number(removed, true, 5), (7, 5));
  }

  #[test]
  fn gap_ranges_cover_the_whole_hidden_gap() {
    let hunks = [
      hunk("@@ -1,4 +1,4 @@", &["-a", "+a", " b", " c", " d"]),
      hunk("@@ -30,4 +30,4 @@", &[" a", " b", " c", "-d", "+d"]),
    ];
    let none = |_| (0, 0);
    // Lines 5-29 between the hunks; the file's end is unknown below the last.
    assert_eq!(gap_ranges(&hunks, 0, none, false), (None, Some((5, 29))));
    assert_eq!(gap_ranges(&hunks, 1, none, false), (Some((5, 29)), None));
    // Twenty read below the first leave 25-29.
    let loaded = |i| if i == 0 { (0, 20) } else { (0, 0) };
    assert_eq!(gap_ranges(&hunks, 0, loaded, false).1, Some((25, 29)));
    // Twenty read above the second leave 5-9.
    let loaded = |i| if i == 1 { (20, 0) } else { (0, 0) };
    assert_eq!(gap_ranges(&hunks, 0, loaded, false).1, Some((5, 9)));
    // Above the first hunk the gap runs from line 1.
    assert_eq!(gap_ranges(&hunks[1..], 0, none, false).0, Some((1, 29)));
  }

  #[test]
  fn malformed_hunk_headers_do_not_panic() {
    let big = format!("@@ -{m},5 +{m},5 @@", m = usize::MAX);
    for header in ["@@ -0,5 +0,5 @@", "@@ -1,1 +0,5 @@", big.as_str()] {
      let hunks = [hunk(header, &[" a"])];
      let _ = new_lines(header);
      let _ = old_lines(header);
      let _ = context_number(header, true, 1);
      let _ = context_row_numbers(header, true, 3, 1);
      let _ = context_ranges(&hunks, 0, |_| (0, 0), false);
      let _ = gap_ranges(&hunks, 0, |_| (0, 0), false);
    }
  }

  #[test]
  fn context_ranges_step_twenty_lines() {
    let mid = [hunk(
      "@@ -30,4 +30,4 @@",
      &[" a", "-b", "+b", " c", " d", " e"],
    )];
    let ranges = |before, after| context_ranges(&mid, 0, |_| (before, after), false);
    assert_eq!(ranges(0, 0), (Some((10, 29)), Some((34, 53))));
    assert_eq!(ranges(20, 20), (Some((1, 9)), Some((54, 73))));
    assert_eq!(ranges(29, 20).0, None);
    // A read below that came back short reached the end of the file.
    assert_eq!(context_ranges(&mid, 0, |_| (0, 5), true).1, None);
  }

  #[test]
  fn context_ranges_stop_at_the_file_ends() {
    // `.gitignore`: lines 9-13, two of them added at the end of the file.
    let tail = [hunk(
      "@@ -9,3 +9,5 @@",
      &[" a", " b", " c", "+d", "+e", "\\ No newline at end of file"],
    )];
    assert_eq!(
      context_ranges(&tail, 0, |_| (0, 0), false),
      (Some((1, 8)), None)
    );
    assert_eq!(context_ranges(&tail, 0, |_| (8, 0), false), (None, None));
    let head = [hunk("@@ -1,4 +1,4 @@", &[" a", "-b", "+b", " c", " d"])];
    assert_eq!(context_ranges(&head, 0, |_| (0, 0), false).0, None);
  }

  #[test]
  fn context_ranges_stop_at_the_neighbouring_hunk() {
    let hunks = [
      hunk("@@ -1,4 +1,4 @@", &["-a", "+a", " b", " c", " d"]),
      hunk("@@ -30,4 +30,4 @@", &[" a", " b", " c", "-d", "+d"]),
    ];
    // Lines 5-29 are hidden between the hunks.
    assert_eq!(
      context_ranges(&hunks, 0, |_| (0, 0), false).1,
      Some((5, 24))
    );
    assert_eq!(
      context_ranges(&hunks, 1, |_| (0, 0), false).0,
      Some((10, 29))
    );
    // Twenty read below the first leave five above the second.
    let loaded = |i| if i == 0 { (0, 20) } else { (0, 0) };
    assert_eq!(context_ranges(&hunks, 0, loaded, false).1, Some((25, 29)));
    assert_eq!(context_ranges(&hunks, 1, loaded, false).0, Some((25, 29)));
    let loaded = |i| if i == 0 { (0, 20) } else { (5, 0) };
    assert_eq!(context_ranges(&hunks, 0, loaded, false).1, None);
    assert_eq!(context_ranges(&hunks, 1, loaded, false).0, None);
  }

  #[test]
  fn workspace_diff_lists_conflicted_paths_as_committed() {
    let change = |path: &str, status: &str| JjFileChange {
      path: path.into(),
      status: status.into(),
      previous_path: None,
      changed_line_count: 1,
      diff_deferred: false,
      content_id: None,
      mode_change: None,
    };
    let diff = JjRevisionDiff {
      committed_files: vec![change("done.rs", "M")],
      hunks_by_file: Vec::new(),
      uncommitted_files: vec![change("dirty.rs", "M")],
      conflicted_files: vec!["clash.rs".into(), "dirty.rs".into()],
      too_large_to_render: false,
      render_block_reason: None,
      working_copy_token: None,
    };
    let snap = Snapshot::from_workspace_diff(diff, None);
    let committed: Vec<&str> = snap.committed.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(committed, ["done.rs", "clash.rs"]);
    assert_eq!(snap.committed[1].status, "C");
    let always = set(&["dirty.rs", "clash.rs"]);
    let visible: Vec<&str> = visible_committed_at(&snap.committed, false, &always)
      .iter()
      .map(|&ix| snap.committed[ix].path.as_str())
      .collect();
    assert_eq!(visible, ["clash.rs"]);
  }

  /// A file committed on the branch with no working-copy change is purely
  /// committed; one that is also dirty, or only dirty, is not.
  #[test]
  fn purely_committed_needs_committed_and_no_working_copy_change() {
    let change = |path: &str| JjFileChange {
      path: path.into(),
      status: "M".into(),
      previous_path: None,
      changed_line_count: 1,
      diff_deferred: false,
      content_id: None,
      mode_change: None,
    };
    let diff = JjRevisionDiff {
      committed_files: vec![change("done.rs"), change("both.rs")],
      hunks_by_file: Vec::new(),
      uncommitted_files: vec![change("both.rs"), change("dirty.rs")],
      conflicted_files: Vec::new(),
      too_large_to_render: false,
      render_block_reason: None,
      working_copy_token: None,
    };
    let snap = Snapshot::from_workspace_diff(diff, None);
    assert!(snap.purely_committed("done.rs"));
    assert!(!snap.purely_committed("both.rs"));
    assert!(!snap.purely_committed("dirty.rs"));
  }

  /// Where the Committed group shows, a file both committed and dirty
  /// shows the branch diff (fork point to working copy), not the working
  /// copy's own diff; hidden, unoffered, or for dirty-only and conflicted
  /// files, the working copy's.
  #[test]
  fn dirty_committed_file_shows_the_branch_diff_where_committed_shows() {
    let change = |path: &str| JjFileChange {
      path: path.into(),
      status: "M".into(),
      previous_path: None,
      changed_line_count: 1,
      diff_deferred: false,
      content_id: None,
      mode_change: None,
    };
    let hunks = |path: &str| crate::jj::JjFileDiff {
      path: path.into(),
      hunks: Vec::new(),
      conflict_style: Default::default(),
      conflict_regions: Vec::new(),
    };
    let diff = || JjRevisionDiff {
      committed_files: vec![change("done.rs")],
      hunks_by_file: vec![hunks("both.rs"), hunks("done.rs"), hunks("clash.rs")],
      uncommitted_files: vec![change("both.rs"), change("dirty.rs"), change("clash.rs")],
      conflicted_files: vec!["clash.rs".into()],
      too_large_to_render: false,
      render_block_reason: None,
      working_copy_token: None,
    };
    let on = Snapshot::from_workspace_diff(diff(), Some(true));
    assert!(on.shows_branch_diff("both.rs"));
    assert!(!on.shows_branch_diff("dirty.rs"));
    assert!(!on.shows_branch_diff("clash.rs"));
    let hidden = Snapshot::from_workspace_diff(diff(), Some(false));
    assert!(!hidden.shows_branch_diff("both.rs"));
    let unoffered = Snapshot::from_workspace_diff(diff(), None);
    assert!(!unoffered.shows_branch_diff("both.rs"));
  }

  /// A jj workspace whose working copy is empty but whose branch has
  /// commits: the review must count the committed files, not report 0.
  #[test]
  fn review_counts_committed_files_when_the_working_copy_is_empty() {
    let change = |path: &str| JjFileChange {
      path: path.into(),
      status: "M".into(),
      previous_path: None,
      changed_line_count: 1,
      diff_deferred: false,
      content_id: None,
      mode_change: None,
    };
    let diff = JjRevisionDiff {
      committed_files: vec![change("a.rs"), change("b.rs"), change("c.rs")],
      hunks_by_file: Vec::new(),
      uncommitted_files: Vec::new(),
      conflicted_files: Vec::new(),
      too_large_to_render: false,
      render_block_reason: None,
      working_copy_token: None,
    };
    let snap = Snapshot::from_workspace_diff(diff, None);
    assert_eq!(snap.review_file_count(), 3);
  }

  /// A jj workspace has no `.git` of its own, so `git diff` there reads
  /// the home repository's working copy. The review skill must not suggest it.
  #[test]
  fn review_skill_does_not_send_the_agent_to_git_diff() {
    let skill = crate::core::agent_cli::review_skill_md(None);
    assert!(!skill.contains("git diff"), "skill suggests `git diff`");
    assert!(skill.contains("treq changes workspace-diff"));
  }

  #[test]
  fn review_prompt_names_what_is_under_review_and_its_target() {
    let summary = diff_summary(Some("feat/a"), 2);
    assert_eq!(summary, "the feat/a workspace diff (2 changed files)");
    assert_eq!(
      review_prompt("7", &summary),
      "Review the feat/a workspace diff (2 changed files). Its target is --target-type workspace_diff --target-id 7."
    );
  }
}
