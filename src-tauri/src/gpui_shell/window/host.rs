//! What a window reads from and asks of the backend, faked in tests.
//! Everything blocks, so the window calls it off the main thread.
//!
//! For a remote repository the backend reads over SSH what it reads from
//! disk for a local one, and has nothing of what only a local checkout
//! has (pull requests, supporting repositories).

use crate::gpui_shell::native::Toast;
use crate::result_ext::ResultExt;
use std::{
  collections::{HashMap, HashSet},
  path::{Path, PathBuf},
  sync::{Arc, Mutex},
  time::Duration,
};

use futures::channel::mpsc::{unbounded, UnboundedReceiver};

use tauri::Manager;

use serde_json::Value;

use super::{
  data::{Flags, Read, RepoRead, StackLinks},
  remote::{RemoteHost, UserManagedValues},
};
use crate::{
  core::{
    self,
    agent_launch::LaunchRequest,
    feature_preview::{self, PreviewFeature},
    remote::{RepositoryInspection, TreqCommandRequest},
    remote_control_plane::{SshEndpoint, SshEndpointSource},
    remote_records::{self, RestoreFailure, RestoreSteps, SavedRepository, UserManagedEndpoint},
    repo::RepoBranch,
    supporting_repos::{self, SupportingRepo},
    workspaces::WorkspaceSummary,
    SingleRebaseResult, WorkspaceSidebarStatus,
  },
  github::{GitRemoteInfo, PrInfo},
  gpui_shell::{
    native::{Backend, ToastTone},
    remote_repo::{self, Cutoff, Mutation, RemoteRepository, Transport},
    screen::{account_data::CloudAction, launch_data::LaunchHost},
  },
  local_db::{Session, Workspace},
  lock_ext::LockExt,
  AppState,
};

/// A running watch: edits arrive on `changes` while `_watcher` lives.
pub struct FileWatch {
  pub changes: UnboundedReceiver<()>,
  pub _watcher: Box<dyn Send>,
}

pub trait WindowHost: RemoteHost + Send + Sync {
  /// The saved project this window shows, if any (`core::projects`).
  fn project(&self) -> Option<crate::core::projects::Project> {
    None
  }
  fn workspaces(&self, repo: &str) -> Result<Vec<Workspace>, String>;
  fn statuses(&self, repo: &str) -> Result<Vec<WorkspaceSidebarStatus>, String>;
  /// `has_changes` of `useWorkspaceGitDetail`.
  fn has_changes(&self, repo: &str, workspace_id: i64) -> Option<bool>;
  /// `has_changes` of each of `workspaces`, read together.
  fn has_changes_of(&self, repo: &str, workspaces: &[Workspace]) -> HashMap<i64, bool> {
    workspaces
      .iter()
      .filter_map(|w| self.has_changes(repo, w.id).map(|c| (w.id, c)))
      .collect()
  }
  /// Every workspace's sidebar status and uncommitted changes in one read,
  /// for a repository where that is one round trip. `None` falls back to
  /// `workspaces`, `statuses` and `has_changes`.
  fn summaries(&self, _repo: &str) -> Option<Vec<WorkspaceSummary>> {
    None
  }
  /// The workspaces the local database lists, with no jj or network read,
  /// so a window draws its rows before `statuses` and `has_changes` finish.
  /// `None` where there is no such read (a repository over SSH).
  fn listed_workspaces(&self, _repo: &str) -> Option<Vec<Workspace>> {
    None
  }
  /// The links that keep stacks whole after their base merged.
  fn stack_links(&self, _repo: &str) -> StackLinks {
    StackLinks::default()
  }
  fn sessions(&self, repo: &str) -> Vec<Session>;
  fn branch(&self, repo: &str) -> Option<RepoBranch>;
  fn default_branch(&self, repo: &str) -> Option<String>;
  /// [`Self::branch`] and [`Self::default_branch`], for a repository where
  /// one read answers both.
  fn branches(&self, repo: &str) -> (Option<RepoBranch>, Option<String>) {
    (self.branch(repo), self.default_branch(repo))
  }
  fn remote(&self, repo: &str) -> Option<GitRemoteInfo>;
  /// The pull request poller's cache, by branch.
  fn prs(&self, repo: &str) -> HashMap<String, Option<PrInfo>>;
  fn supporting(&self, main_repo: &str) -> Vec<SupportingRepo>;
  fn setting(&self, key: &str) -> Option<String>;
  fn flags(&self) -> Flags;

  fn save_setting(&self, key: &str, value: &str);
  /// Whether `path` is a Git or jj repository, without writing to it.
  fn is_repo(&self, path: &str) -> bool;
  /// Initializes a Git repository in the folder at `path`.
  fn init_repo(&self, path: &str) -> Result<(), String>;
  /// `init-repo`: sets the repository up, records it as the window's and
  /// starts polling its pull requests.
  fn prepare_repo(&self, main_repo: &str);
  /// `setWindowSupportingRepoPaths`.
  fn set_supporting_paths(&self, paths: Vec<String>);
  /// A folder the user picks, or `None`.
  fn pick_folder(&self) -> Option<String>;
  /// `openRepositoryAtPath`: opens it in this window and reports it
  /// (`NativeEvent::RepoOpened`).
  fn open_repo_at(&self, path: &str);
  fn open_in_new_window(&self, path: &str);
  /// Opens a window on the start screen.
  fn open_blank_window(&self);
  fn add_supporting(&self, main_repo: &str, path: &str) -> Result<String, String>;
  fn remove_supporting(&self, main_repo: &str, path: &str) -> Result<(), String>;
  /// The name of the project the window keeps its repositories in.
  fn project_name(&self) -> Option<String> {
    None
  }
  /// Forgets the window's repository but keeps its project.
  fn clear_repo(&self) {}
  fn launch(&self, request: &LaunchRequest, select: bool) -> Result<(), String>;
  /// Shows `toast` in the window.
  fn show_toast(&self, toast: Toast);
  /// An AI review of workspace `workspace_id` finished: toasts how many
  /// open comments it left, with Show comments opening its Changes tab.
  fn review_done(&self, repo_path: &str, workspace_id: i64);
  fn open_url(&self, url: &str);
  fn open_log_dir(&self);
  /// Watches a local checkout for edits on disk (an agent's, an editor's):
  /// each settled burst sends once. `None` when there is nothing to watch.
  fn watch_files(&self, path: &str) -> Option<FileWatch>;
  /// Watches a local repository's workspace database (`.treq/local.db`) for
  /// writes: each settled burst sends once.
  fn watch_db(&self, repo: &str) -> Option<FileWatch>;
  fn force_rebase(
    &self,
    repo: &str,
    workspace_id: i64,
    branch: &str,
  ) -> Result<SingleRebaseResult, String>;
  /// Forgets the window's repository (Factory Reset).
  fn factory_reset(&self);
  fn dismiss_send_asset(&self, id: &str);
  /// `detect-editor-apps`, for the "Open in…" menus.
  fn detect_editors(&self);
}

/// Reads what `read` asks of repository `repo`. `known` are the workspaces
/// whose git detail was read last: new ones are read too, as
/// `useWorkspaceGitDetail`'s key changes with them.
pub fn read_repo(host: &dyn WindowHost, repo: &str, read: Read, known: &[i64]) -> RepoRead {
  let mut out = RepoRead {
    prs: host.prs(repo),
    ..RepoRead::default()
  };
  if read.workspaces {
    let summaries = host.summaries(repo);
    let (workspaces, statuses) = match &summaries {
      Some(summaries) => (
        Some(summaries.iter().map(|s| s.workspace.clone()).collect()),
        Some(
          summaries
            .iter()
            .map(|s| WorkspaceSidebarStatus {
              current: s.workspace.clone(),
              has_conflicts: s.has_conflicts,
              last_activity_at: s.last_activity_at.clone(),
            })
            .collect::<Vec<_>>(),
        ),
      ),
      None => (host.workspaces(repo).ok(), host.statuses(repo).ok()),
    };
    let conflicted: HashSet<i64> = statuses
      .iter()
      .flatten()
      .filter(|s| s.has_conflicts)
      .map(|s| s.current.id)
      .collect();
    let open: Vec<&Workspace> = workspaces
      .iter()
      .flatten()
      .filter(|w| !conflicted.contains(&w.id))
      .collect();
    let mut sorted: Vec<i64> = open.iter().map(|w| w.id).collect();
    sorted.sort_unstable();
    let mut was = known.to_vec();
    was.sort_unstable();
    if read.detail || sorted != was {
      out.has_changes = Some(match &summaries {
        Some(summaries) => summaries
          .iter()
          .filter(|s| sorted.binary_search(&s.workspace.id).is_ok())
          .map(|s| (s.workspace.id, s.has_changes))
          .collect(),
        None => {
          let open: Vec<Workspace> = open.into_iter().cloned().collect();
          host.has_changes_of(repo, &open)
        }
      });
    }
    out.workspaces = workspaces;
    out.statuses = statuses;
    out.stack = Some(host.stack_links(repo));
  }
  if read.sessions {
    out.sessions = Some(host.sessions(repo));
  }
  if read.detail {
    read_detail(host, repo, &mut out);
  }
  out
}

/// The repository's branch, default branch and remote.
pub fn read_detail(host: &dyn WindowHost, repo: &str, out: &mut RepoRead) {
  // Side by side: for a remote repository each is a round trip.
  let ((branch, default_branch), remote) = std::thread::scope(|scope| {
    let remote = scope.spawn(|| host.remote(repo));
    let branches = host.branches(repo);
    (
      branches,
      remote
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
    )
  });
  out.branch = Some(branch);
  out.default_branch = Some(default_branch);
  out.remote = Some(remote);
}

/// Repositories `open_in_new_window` initialized for the window it opens,
/// so that window's `prepare_repo` doesn't initialize them again.
static JUST_INITIALIZED: std::sync::Mutex<Vec<(String, std::time::Instant)>> =
  std::sync::Mutex::new(Vec::new());

/// How long a window may take to open after its repository was initialized
/// for it.
const JUST_INITIALIZED_FOR: Duration = Duration::from_secs(30);

pub(crate) fn note_just_initialized(repo: &str) {
  let mut noted = JUST_INITIALIZED.lock_or_recover();
  noted.retain(|(_, at)| at.elapsed() < JUST_INITIALIZED_FOR);
  noted.push((repo.to_string(), std::time::Instant::now()));
}

/// Whether `repo` was initialized for the window being prepared; a note
/// serves one window.
fn take_just_initialized(repo: &str) -> bool {
  let mut noted = JUST_INITIALIZED.lock_or_recover();
  noted.retain(|(_, at)| at.elapsed() < JUST_INITIALIZED_FOR);
  match noted.iter().position(|(noted, _)| noted == repo) {
    Some(index) => {
      noted.remove(index);
      true
    }
    None => false,
  }
}

/// When this process last initialized each repository for a window.
static PREPARED: std::sync::Mutex<Vec<(String, std::time::Instant)>> =
  std::sync::Mutex::new(Vec::new());

/// How long a repository's init and rebase pass count for further windows.
const PREPARED_FOR: Duration = Duration::from_secs(60);

fn note_prepared(repo: &str) {
  let mut prepared = PREPARED.lock_or_recover();
  prepared.retain(|(path, at)| path != repo && at.elapsed() < PREPARED_FOR);
  prepared.push((repo.to_string(), std::time::Instant::now()));
}

fn prepared_recently(repo: &str) -> bool {
  let mut prepared = PREPARED.lock_or_recover();
  prepared.retain(|(_, at)| at.elapsed() < PREPARED_FOR);
  prepared.iter().any(|(path, _)| path == repo)
}

/// The branch an `InspectRepository` answer shows.
fn repo_branch(inspection: RepositoryInspection) -> RepoBranch {
  RepoBranch {
    display_ref: inspection
      .current_branch
      .clone()
      .unwrap_or_else(|| inspection.current_change_id.chars().take(8).collect()),
    is_detached: inspection.current_branch.is_none(),
    current_branch: inspection.current_branch,
  }
}

impl Backend {
  /// `InspectRepository` of the window's remote repository `repo`.
  pub(crate) fn inspect_remote(&self, repo: &str) -> Option<RepositoryInspection> {
    let remote = self.remote(repo)?;
    remote
      .read(TreqCommandRequest::InspectRepository {
        repo: remote.repo.canonical_path.clone(),
      })
      .ok()
  }
}

impl WindowHost for Backend {
  fn workspaces(&self, repo: &str) -> Result<Vec<Workspace>, String> {
    if let Some(remote) = self.remote(repo) {
      return remote.workspaces();
    }
    core::list_workspaces(repo)
  }

  fn stack_links(&self, repo: &str) -> StackLinks {
    if self.remote(repo).is_some() {
      return StackLinks::default();
    }
    StackLinks {
      parents: core::workspace_stack_parents(repo).unwrap_or_default(),
      archived: core::archived_stack_parents(repo).unwrap_or_default(),
    }
  }

  fn statuses(&self, repo: &str) -> Result<Vec<WorkspaceSidebarStatus>, String> {
    let Some(remote) = self.remote(repo) else {
      return core::list_workspace_statuses(repo);
    };
    // The host has no sidebar listing: each workspace's own inspection.
    Ok(remote_repo::parallel_map(
      remote.workspaces()?,
      |workspace| {
        let has_conflicts = remote
          .status(Some(workspace.id))
          .is_ok_and(|s| !s.conflicted_files.is_empty());
        WorkspaceSidebarStatus {
          current: workspace,
          has_conflicts,
          last_activity_at: None,
        }
      },
    ))
  }

  fn has_changes(&self, repo: &str, workspace_id: i64) -> Option<bool> {
    match self.remote(repo) {
      Some(remote) => remote
        .status(Some(workspace_id))
        .ok()
        .map(|status| status.partial.has_changes),
      None => core::workspace_has_changes(repo, workspace_id).ok(),
    }
  }

  fn listed_workspaces(&self, repo: &str) -> Option<Vec<Workspace>> {
    match self.remote(repo) {
      Some(_) => None,
      None => core::list_workspaces(repo).ok(),
    }
  }

  fn has_changes_of(&self, repo: &str, workspaces: &[Workspace]) -> HashMap<i64, bool> {
    if self.remote(repo).is_some() {
      return workspaces
        .iter()
        .filter_map(|w| self.has_changes(repo, w.id).map(|c| (w.id, c)))
        .collect();
    }
    core::workspaces_have_changes(repo, workspaces)
  }

  fn summaries(&self, repo: &str) -> Option<Vec<WorkspaceSummary>> {
    let remote = self.remote(repo)?;
    remote.workspace_summaries_if_supported()
  }

  fn sessions(&self, repo: &str) -> Vec<Session> {
    crate::core::sessions::list_sessions(&self.state_scope(repo)).unwrap_or_default()
  }

  fn branch(&self, repo: &str) -> Option<RepoBranch> {
    if self.remote(repo).is_some() {
      return self.inspect_remote(repo).map(repo_branch);
    }
    core::repo::get_repo_current_branch(repo).ok()
  }

  fn branches(&self, repo: &str) -> (Option<RepoBranch>, Option<String>) {
    if Backend::remote(self, repo).is_some() {
      // One `InspectRepository` answers both.
      let inspection = self.inspect_remote(repo);
      let default_branch = inspection.as_ref().map(|i| i.default_branch.clone());
      return (inspection.map(repo_branch), default_branch);
    }
    (self.branch(repo), self.default_branch(repo))
  }

  fn default_branch(&self, repo: &str) -> Option<String> {
    if self.remote(repo).is_some() {
      return self.inspect_remote(repo).map(|i| i.default_branch);
    }
    core::repo::get_repo_default_branch(repo).ok()
  }

  fn remote(&self, repo: &str) -> Option<GitRemoteInfo> {
    if let Some(remote) = Backend::remote(self, repo) {
      return remote.git_remote().ok().flatten();
    }
    crate::core::github_cli::remote(repo).ok().flatten()
  }

  fn prs(&self, repo: &str) -> HashMap<String, Option<PrInfo>> {
    // The poller watches local checkouts only.
    if Backend::remote(self, repo).is_some() {
      return HashMap::new();
    }
    crate::pr_status::global().list_cached(repo)
  }

  fn supporting(&self, main_repo: &str) -> Vec<SupportingRepo> {
    if Backend::remote(self, main_repo).is_some() {
      return Vec::new();
    }
    // The window's project, saved or draft, lists its repositories.
    if let Some(project) =
      crate::gpui_shell::projects::window_repos_project(self.app(), self.label())
    {
      return project
        .repos
        .into_iter()
        .filter(|path| path != main_repo)
        .map(|path| SupportingRepo {
          exists: std::path::Path::new(&path).is_dir(),
          path,
        })
        .collect();
    }
    Vec::new()
  }

  fn project(&self) -> Option<crate::core::projects::Project> {
    crate::gpui_shell::projects::window_project(self.app(), self.label())
  }

  fn setting(&self, key: &str) -> Option<String> {
    self.with_db(|db| db.get_setting(key).ok().flatten())
  }

  fn flags(&self) -> Flags {
    self.with_db(|db| Flags {
      linear: feature_preview::is_enabled(db, PreviewFeature::LinearIntegration),
      logs: true,
      remote_ssh: feature_preview::is_enabled(db, PreviewFeature::RemoteSsh),
      cloud_sandboxes: feature_preview::is_enabled(db, PreviewFeature::CloudSandboxes),
    })
  }

  fn save_setting(&self, key: &str, value: &str) {
    if let Err(err) = self.with_db(|db| db.set_setting(key, value)) {
      log::warn!("failed to save setting {key}: {err}");
    }
  }

  fn is_repo(&self, path: &str) -> bool {
    core::is_repository(path)
  }

  fn init_repo(&self, path: &str) -> Result<(), String> {
    core::init_git_repository(path)
  }

  fn prepare_repo(&self, main_repo: &str) {
    // A repo another window just prepared skips init and rebase: the poll keeps the state fresh.
    let skip = take_just_initialized(main_repo) | prepared_recently(main_repo);
    if !skip {
      match core::init_deferring_rebase(main_repo) {
        Ok(true) => note_prepared(main_repo),
        Ok(false) => {}
        Err(err) => log::error!("Failed to init repo: {err}"),
      }
    }
    self.set_window_repo_path(main_repo);
    crate::pr_status::global().watch_repo(main_repo);
    crate::unwatch_unshown_repos(self.app());
  }

  fn set_supporting_paths(&self, paths: Vec<String>) {
    let state = self.app().state::<AppState>();
    let mut map = state.window_supporting_repo_paths.lock_or_recover();
    if paths.is_empty() {
      map.remove(self.label());
    } else {
      for path in &paths {
        crate::pr_status::global().watch_repo(path);
      }
      map.insert(self.label().to_string(), paths);
    }
    drop(map);
    crate::unwatch_unshown_repos(self.app());
  }

  fn pick_folder(&self) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    self
      .app()
      .dialog()
      .file()
      .set_title("Select folder")
      .blocking_pick_folder()
      .and_then(|folder| folder.into_path().ok())
      .map(|path| path.to_string_lossy().into_owned())
  }

  fn open_repo_at(&self, path: &str) {
    crate::gpui_shell::screen::open_repo_at(self, path);
  }

  fn open_in_new_window(&self, path: &str) {
    if !core::init_deferring_rebase(path).unwrap_or(false) {
      self.toast(
        ToastTone::Error,
        "Not a Git repository",
        "Please select a folder that contains a git repository.",
      );
      return;
    }
    note_just_initialized(path);
    note_prepared(path);
    let label = crate::open_new_window::new_repo_window_label();
    let title = crate::open_new_window::new_repo_window_title(path);
    let (app, path) = (self.app().clone(), path.to_string());
    self
      .app()
      .run_on_main_thread(move || {
        if let Err(err) = crate::gpui_shell::open_window(&app, &label, Some(path), &title) {
          log::error!("failed to open repo window: {err}");
        }
      })
      .ignore_closed();
  }

  fn open_blank_window(&self) {
    // In a GPUI update `run_on_main_thread` runs at once and the window can't attach.
    crate::gpui_shell::defer_main(self.app(), |app| {
      let label = crate::open_new_window::new_repo_window_label();
      if let Err(err) = crate::gpui_shell::open_window(app, &label, None, "Treq") {
        log::error!("failed to open window: {err}");
      }
    });
  }

  fn add_supporting(&self, main_repo: &str, path: &str) -> Result<String, String> {
    let project = crate::gpui_shell::projects::window_repos_project(self.app(), self.label())
      .ok_or("This window has no project to add a repository to")?;
    let added = supporting_repos::validate(main_repo, path)?;
    core::init(&added).map_err(|err| err.to_string())?;
    let inserted =
      self.with_db(|db| crate::core::projects::add_repo(db.conn(), &project.id, &added))?;
    if !inserted {
      return Err("This repository is already added".to_string());
    }
    Ok(added)
  }

  fn remove_supporting(&self, _main_repo: &str, path: &str) -> Result<(), String> {
    let project = crate::gpui_shell::projects::window_repos_project(self.app(), self.label())
      .ok_or("This window has no project to remove a repository from")?;
    self.with_db(|db| crate::core::projects::remove_repo(db.conn(), &project.id, path))
  }

  fn project_name(&self) -> Option<String> {
    crate::gpui_shell::projects::window_repos_project(self.app(), self.label()).map(|p| p.name)
  }

  fn clear_repo(&self) {
    let state = self.app().state::<AppState>();
    state
      .window_repo_paths
      .lock_or_recover()
      .remove(self.label());
    state
      .window_supporting_repo_paths
      .lock_or_recover()
      .remove(self.label());
    crate::unwatch_unshown_repos(self.app());
  }

  fn launch(&self, request: &LaunchRequest, select: bool) -> Result<(), String> {
    self.launch_session(request, select).map(drop)
  }

  fn show_toast(&self, toast: Toast) {
    self.notify(toast.into());
  }

  fn review_done(&self, repo_path: &str, workspace_id: i64) {
    use crate::gpui_shell::native::{register_toast_action, NativeEvent, OpenRequest, ToastAction};
    // `changes_threads::WORKSPACE_DIFF`: the review's target type.
    let comments = crate::core::agent_review::list_comments(
      &self.state_scope(repo_path),
      "workspace_diff",
      &workspace_id.to_string(),
    )
    .map(|list| list.iter().filter(|c| c.status != "resolved").count())
    .unwrap_or(0);
    let (backend, repo) = (self.clone(), repo_path.to_string());
    let id = register_toast_action(move || {
      backend.notify(NativeEvent::Open {
        what: OpenRequest::WorkspaceChanges {
          repo_path: repo,
          workspace_id,
        },
      });
    });
    self.notify(NativeEvent::from(
      Toast::success(super::model::review_done_title(comments)).action(ToastAction {
        label: "Show comments".into(),
        id,
      }),
    ));
  }

  fn open_url(&self, url: &str) {
    Backend::open_url(self, url);
  }

  fn watch_db(&self, repo: &str) -> Option<FileWatch> {
    if self.remote(repo).is_some() {
      return None;
    }
    let dir = Path::new(repo).join(".treq");
    let (tx, changes) = unbounded();
    // Treq's own reads write the database too: send only when what is shown changes.
    let repo_path = repo.to_string();
    let shown = move || shown_from_db(&repo_path);
    let mut last = shown();
    let mut debouncer = notify_debouncer_full::new_debouncer_opt::<
      _,
      notify::RecommendedWatcher,
      notify_debouncer_full::NoCache,
    >(
      WATCH_SETTLE,
      None,
      move |result: notify_debouncer_full::DebounceEventResult| {
        let wrote = result.is_ok_and(|events| {
          events.iter().any(|e| {
            !e.kind.is_access()
              && e.paths.iter().any(|p| {
                p.file_name()
                  .and_then(|n| n.to_str())
                  .is_some_and(|n| n.starts_with("local.db"))
              })
          })
        });
        if wrote {
          let now = shown();
          if now != last {
            last = now;
            tx.unbounded_send(()).ignore_closed();
          }
        }
      },
      notify_debouncer_full::NoCache,
      notify::Config::default(),
    )
    .map_err(|err| log::warn!("Failed to create a database watcher: {err}"))
    .ok()?;
    debouncer
      .watch(&dir, notify::RecursiveMode::NonRecursive)
      .map_err(|err| log::warn!("Failed to watch {}: {err}", dir.display()))
      .ok()?;
    Some(FileWatch {
      changes,
      _watcher: Box::new(debouncer),
    })
  }

  fn watch_files(&self, path: &str) -> Option<FileWatch> {
    if self.remote(path).is_some() {
      return None;
    }
    let (tx, changes) = unbounded();
    let mut gitignore = GitignoreFilter::new(Path::new(path));
    let ops = op_heads_dir(Path::new(path));
    let ops_dir = ops.clone();
    let watcher: Arc<Mutex<Option<CheckoutWatcher>>> = Arc::default();
    let weak = Arc::downgrade(&watcher);
    // `NoCache`: `FileIdMap` would stat every file up front, and the handler needs no file ids.
    let debouncer = notify_debouncer_full::new_debouncer_opt::<
      _,
      notify::RecommendedWatcher,
      notify_debouncer_full::NoCache,
    >(
      WATCH_SETTLE,
      None,
      move |result: notify_debouncer_full::DebounceEventResult| match result {
        Ok(events) => {
          let mut changed = false;
          for path in events.iter().flat_map(|e| e.paths.iter()) {
            let op = ops.as_deref().is_some_and(|ops| path.starts_with(ops))
              || path.ends_with(".git/HEAD");
            if !changes_matter(path, ops.as_deref()) || !op && gitignore.ignores(path) {
              continue;
            }
            changed = true;
            // inotify watches one directory each: a directory created or moved in needs its own.
            #[cfg(target_os = "linux")]
            if path.is_dir() {
              if let Some(watcher) = weak.upgrade() {
                if let Some(watcher) = watcher.lock_or_recover().as_mut() {
                  watcher.watch_tree(path);
                }
              }
            }
          }
          if changed {
            tx.unbounded_send(()).ignore_closed();
          }
        }
        Err(errors) => log::warn!("File watch errors: {errors:?}"),
      },
      notify_debouncer_full::NoCache,
      notify::Config::default(),
    )
    .map_err(|err| log::warn!("Failed to create a file watcher: {err}"))
    .ok()?;
    #[cfg(not(target_os = "linux"))]
    drop(weak);
    let mut checkout = CheckoutWatcher {
      debouncer,
      watched: HashSet::new(),
    };
    checkout.watch_tree(Path::new(path));
    if let Some(ops) = ops_dir {
      if let Err(err) = checkout
        .debouncer
        .watch(&ops, notify::RecursiveMode::NonRecursive)
      {
        log::warn!("Failed to watch {}: {err}", ops.display());
      }
    }
    // `.git/HEAD` moves on a `git checkout` that bypasses jj.
    let git_dir = Path::new(path).join(".git");
    if git_dir.is_dir() {
      if let Err(err) = checkout
        .debouncer
        .watch(&git_dir, notify::RecursiveMode::NonRecursive)
      {
        log::warn!("Failed to watch {}: {err}", git_dir.display());
      }
    }
    if checkout.watched.is_empty() {
      log::warn!("Failed to watch {path}");
      return None;
    }
    *watcher.lock_or_recover() = Some(checkout);
    Some(FileWatch {
      changes,
      _watcher: Box::new(watcher),
    })
  }

  fn open_log_dir(&self) {
    use tauri_plugin_opener::OpenerExt;
    let dir = self.app().state::<AppState>().telemetry.log_dir.clone();
    if let Err(err) = self
      .app()
      .opener()
      .open_path(dir.to_string_lossy(), None::<&str>)
    {
      log::warn!("failed to open the log folder: {err}");
    }
  }

  fn force_rebase(
    &self,
    repo: &str,
    workspace_id: i64,
    branch: &str,
  ) -> Result<SingleRebaseResult, String> {
    let style = self.with_db(core::resolve_conflict_marker_style_from_db);
    core::check_and_rebase_workspaces(
      repo,
      Some(workspace_id),
      Some(branch.to_string()),
      Some(true),
      &style,
    )
  }

  fn factory_reset(&self) {
    self.save_setting("last_opened_repo_path", "");
    self.with_db(remote_records::clear_last_opened);
    self.set_window_repo_path("");
    remote_repo::set_window(self.label(), None);
  }

  fn dismiss_send_asset(&self, id: &str) {
    LaunchHost::dismiss_send_asset(self, id);
  }

  fn detect_editors(&self) {
    self.with_db(|db| {
      core::editor_apps::detect(db);
    });
  }
}

/// `restoreSavedRemoteRepository`'s steps on one endpoint: a probe is the
/// reconnect, and a pinned host key is required.
struct Steps<'a> {
  host: &'a Backend,
  endpoint: &'a SshEndpoint,
  path: &'a str,
}

impl RestoreSteps for Steps<'_> {
  fn reconnect(&self) -> bool {
    self
      .host
      .remote_read(
        self.endpoint,
        TreqCommandRequest::ProbeRepo {
          repo: self.path.to_string(),
        },
      )
      .is_ok()
  }

  fn validate_host_key(&self) -> bool {
    self
      .endpoint
      .host_keys
      .iter()
      .any(|key| !key.fingerprint_sha256.is_empty())
  }

  fn inspect(&self, canonical_path: &str) -> Result<RepositoryInspection, String> {
    let value = self.host.remote_read(
      self.endpoint,
      TreqCommandRequest::InspectRepository {
        repo: canonical_path.to_string(),
      },
    )?;
    serde_json::from_value(value).map_err(|e| format!("invalid_remote_json: {e}"))
  }
}

fn now_iso() -> String {
  chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl RemoteHost for Backend {
  fn saved_repositories(&self, endpoint_id: &str, generation: u64) -> Vec<SavedRepository> {
    self.with_db(|db| remote_records::saved_repositories(db, endpoint_id, generation))
  }

  fn register_user_managed(&self, values: &UserManagedValues) -> Result<SshEndpoint, String> {
    let record = UserManagedEndpoint {
      id: format!("user-managed-{}", super::remote::now_ms()),
      display_name: values.display_name.clone(),
      hostname: values.hostname.clone(),
      port: values.port,
      username: values.username.clone(),
      host_key_fingerprint: values.host_key_fingerprint.clone(),
      auth_identity_reference: values.auth_identity_reference.clone(),
      alias: values.alias.clone(),
      created_at: now_iso(),
      // New hosts keep terminals in the Treq daemon, and the machine's popover can switch to tmux.
      terminal_backend: Default::default(),
    };
    let endpoint = record.to_endpoint();
    super::remote::check_login(self, &endpoint)?;
    self.with_db(|db| remote_records::save_user_managed_endpoint(db, record));
    Ok(endpoint)
  }

  fn remote_read(
    &self,
    endpoint: &SshEndpoint,
    request: TreqCommandRequest,
  ) -> Result<Value, String> {
    Transport::read(self, endpoint, request).inspect_err(|error| {
      if let Some(cutoff) = Cutoff::from_error(error) {
        self.cut_off(&endpoint.id, cutoff);
      }
    })
  }

  fn remote_change(
    &self,
    endpoint: &SshEndpoint,
    request: TreqCommandRequest,
  ) -> Result<Mutation, String> {
    remote_repo::keyed_endpoint_mutation(self, endpoint, &request).inspect_err(|error| {
      if let Some(cutoff) = Cutoff::from_error(error) {
        self.cut_off(&endpoint.id, cutoff);
      }
    })
  }

  fn save_remote_repository(
    &self,
    endpoint_id: &str,
    generation: u64,
    path: &str,
  ) -> Result<SavedRepository, String> {
    self.with_db(|db| {
      let record = remote_records::upsert(
        db,
        endpoint_id,
        generation,
        path,
        None,
        Some(Some(now_iso())),
      )?;
      remote_records::remember_last_opened(db, &record.id);
      Ok(record)
    })
  }

  fn restore_remote(
    &self,
    descriptor: &SavedRepository,
    endpoint: &SshEndpoint,
    generation: u64,
    transition: bool,
  ) -> Result<(SavedRepository, RepositoryInspection), RestoreFailure> {
    let state = self.app().state::<AppState>();
    let steps = Steps {
      host: self,
      endpoint,
      path: &descriptor.canonical_remote_path,
    };
    remote_records::restore_saved_repository(
      || state.db.lock_or_recover(),
      descriptor,
      generation,
      transition,
      &steps,
      &now_iso(),
    )
  }

  fn last_remote(&self) -> Option<(SavedRepository, SshEndpoint, u64)> {
    let id = self.with_db(remote_records::last_opened_id)?;
    self.saved_remote(&id)
  }

  fn saved_remote(&self, id: &str) -> Option<(SavedRepository, SshEndpoint, u64)> {
    let descriptor = self.with_db(|db| remote_records::saved_repository(db, id))?;
    let (endpoint, generation) = self.machine_endpoint(&descriptor.endpoint_id)?;
    // A user-managed endpoint reconnects on the generation it was saved on.
    let generation = match endpoint.source {
      SshEndpointSource::UserManaged => descriptor.endpoint_generation,
      _ => generation,
    };
    Some((descriptor, endpoint, generation))
  }

  fn machine_endpoint(&self, id: &str) -> Option<(SshEndpoint, u64)> {
    let (user_managed, remote_ssh) = self.with_db(|db| {
      let user_managed = remote_records::user_managed_endpoints(db)
        .into_iter()
        .find(|e| e.id == id);
      let remote_ssh = feature_preview::is_enabled(db, PreviewFeature::RemoteSsh);
      (user_managed, remote_ssh)
    });
    // User-managed endpoints need the preview on, but the cloud workspace always connects.
    if let Some(record) = user_managed.filter(|_| remote_ssh) {
      return Some((record.to_endpoint(), 0));
    }
    let cloud = crate::commands::cloud::owned_cloud(self.app())?;
    let status = cloud.snapshot().cloud.instance_status?;
    let endpoint: SshEndpoint = serde_json::from_value(status.endpoint.clone()?).ok()?;
    if endpoint.id != id {
      return None;
    }
    let generation = match endpoint.source {
      SshEndpointSource::Managed { generation, .. } => generation,
      _ => status.instance.as_ref().map_or(0, |i| i.generation),
    };
    Some((endpoint, generation))
  }

  fn cloud_action(&self, action: CloudAction) {
    crate::gpui_shell::screen::account_data::AccountHost::cloud_action(self, action);
  }

  fn show_remote(&self, repository: Option<RemoteRepository>) {
    remote_repo::set_window(self.label(), repository);
  }
}

/// What a window shows from the database of `repo` that the CLI or another
/// window can change: titles, descriptions and what sessions link to.
fn shown_from_db(repo: &str) -> impl PartialEq + std::fmt::Debug {
  let links = crate::core::sessions::list_sessions(repo).ok().map(|list| {
    let links = list.into_iter().map(|s| (s.id, s.links));
    // A session starting or ending changes nothing here.
    links.filter(|(_, l)| !l.is_empty()).collect::<Vec<_>>()
  });
  (crate::core::workspaces::workspace_texts(repo), links)
}

/// How long edits must settle before the Changes tab reads again.
const WATCH_SETTLE: Duration = Duration::from_millis(500);

/// Where jj records each new operation for `checkout`'s repository, so a
/// rewrite that touches no file (an agent's `jj squash`, `abandon` or
/// `rebase`) still reads the counts again. `None` outside a jj repository.
fn op_heads_dir(checkout: &Path) -> Option<PathBuf> {
  let repo = checkout
    .to_str()
    .and_then(crate::jj::derive_repo_path_from_workspace)
    .map(PathBuf::from)
    .unwrap_or_else(|| checkout.to_path_buf());
  let heads = repo.join(".jj/repo/op_heads/heads");
  heads.is_dir().then_some(heads)
}

/// Whether a write under the watch is one to read again for: a new jj
/// operation, or a file nobody ignores.
fn changes_matter(path: &Path, ops: Option<&Path>) -> bool {
  ops.is_some_and(|ops| path.starts_with(ops)) || path.ends_with(".git/HEAD") || !is_ignored(path)
}

/// Writes nobody reviews: jj's and git's own state (jj writes `.jj` on
/// every read, so watching it would loop), dependencies and build output.
fn is_ignored(path: &Path) -> bool {
  path.components().any(|c| {
    matches!(
      c.as_os_str().to_str(),
      Some(".jj" | ".git" | "node_modules" | "target")
    )
  }) || path
    .to_str()
    .is_some_and(|p| p.ends_with(".swp") || p.ends_with('~'))
}

type CheckoutDebouncer =
  notify_debouncer_full::Debouncer<notify::RecommendedWatcher, notify_debouncer_full::NoCache>;

/// A checkout's file watcher. Linux's inotify costs a kernel watch per
/// directory, so there each directory outside ignored trees (`node_modules`,
/// `target`, gitignored output) is watched on its own instead of the whole
/// tree recursively; elsewhere the platform watches the tree in one call.
struct CheckoutWatcher {
  debouncer: CheckoutDebouncer,
  watched: HashSet<PathBuf>,
}

impl CheckoutWatcher {
  /// Watches `root` and, on Linux, every watchable directory beneath it.
  fn watch_tree(&mut self, root: &Path) {
    #[cfg(target_os = "linux")]
    for dir in watchable_dirs(root) {
      if !self.watched.contains(&dir) {
        match self
          .debouncer
          .watch(&dir, notify::RecursiveMode::NonRecursive)
        {
          Ok(()) => {
            self.watched.insert(dir);
          }
          Err(err) => log::warn!("Failed to watch {}: {err}", dir.display()),
        }
      }
    }
    #[cfg(not(target_os = "linux"))]
    if self
      .debouncer
      .watch(root, notify::RecursiveMode::Recursive)
      .map_err(|err| log::warn!("Failed to watch {}: {err}", root.display()))
      .is_ok()
    {
      self.watched.insert(root.to_path_buf());
    }
  }
}

/// `root` and the directories beneath it that a file change can matter in:
/// not `.git`, `.jj`, `node_modules`, `target` or anything gitignored.
#[cfg(target_os = "linux")]
fn watchable_dirs(root: &Path) -> Vec<PathBuf> {
  ignore::WalkBuilder::new(root)
    .standard_filters(false)
    .git_ignore(true)
    .git_global(true)
    .git_exclude(true)
    .require_git(false)
    .hidden(false)
    .filter_entry(|entry| !is_ignored(entry.path()))
    .build()
    .filter_map(Result::ok)
    .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_dir()))
    .map(ignore::DirEntry::into_path)
    .collect()
}

/// Applies the checkout's gitignore rules, so `dist/`, `.next/` and other
/// ignored output stop triggering reloads of the Changes tab. Rules come from
/// every `.gitignore` between the changed path and the root, plus
/// `.git/info/exclude` and the user's global ignore file, with git's
/// precedence (deeper files win).
struct GitignoreFilter {
  root: PathBuf,
  /// Lowest precedence first: global ignore file, then `.git/info/exclude`.
  base: Vec<ignore::gitignore::Gitignore>,
  /// Each directory's own `.gitignore`, read on first use.
  dirs: HashMap<PathBuf, Option<ignore::gitignore::Gitignore>>,
}

impl GitignoreFilter {
  fn new(root: &Path) -> Self {
    let root = root.canonicalize().unwrap_or_else(|e| {
      log::debug!(
        "Reading .gitignore files under {} as written: {e}",
        root.display()
      );
      root.to_path_buf()
    });
    let mut exclude = ignore::gitignore::GitignoreBuilder::new(&root);
    exclude.add(root.join(".git").join("info").join("exclude"));
    let base = [
      Some(ignore::gitignore::Gitignore::global().0),
      exclude.build().ok(),
    ]
    .into_iter()
    .flatten()
    .collect();
    Self {
      root,
      base,
      dirs: HashMap::new(),
    }
  }

  fn ignores(&mut self, path: &Path) -> bool {
    if path.file_name().is_some_and(|name| name == ".gitignore") {
      // The rules themselves changed: drop what was read and let it reload.
      self.dirs.clear();
      return false;
    }
    let Ok(relative) = path.strip_prefix(&self.root) else {
      return false;
    };
    let is_dir = path.is_dir();
    // Deepest directory first: its rules override its ancestors'.
    let dirs: Vec<PathBuf> = relative
      .ancestors()
      .skip(1)
      .map(|dir| self.root.join(dir))
      .collect();
    for dir in dirs {
      let matcher = self.dirs.entry(dir.clone()).or_insert_with(|| {
        let mut builder = ignore::gitignore::GitignoreBuilder::new(&dir);
        builder.add(dir.join(".gitignore"));
        builder.build().ok()
      });
      if let Some(matcher) = matcher {
        match matcher.matched_path_or_any_parents(path, is_dir) {
          ignore::Match::Ignore(_) => return true,
          ignore::Match::Whitelist(_) => return false,
          ignore::Match::None => {}
        }
      }
    }
    for matcher in self.base.iter().rev() {
      match matcher.matched_path_or_any_parents(path, is_dir) {
        ignore::Match::Ignore(_) => return true,
        ignore::Match::Whitelist(_) => return false,
        ignore::Match::None => {}
      }
    }
    false
  }
}

#[cfg(test)]
mod watch_tests {
  use super::*;

  /// A workspace's jj operations land in its repository's op heads: a
  /// rewrite that touches no file still counts as a change.
  #[test]
  fn jj_operations_count_as_changes() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    let heads = repo.join(".jj/repo/op_heads/heads");
    std::fs::create_dir_all(&heads).unwrap();
    let workspace = repo.join(".treq/workspaces/a");
    std::fs::create_dir_all(&workspace).unwrap();
    for checkout in [&repo, &workspace] {
      assert_eq!(op_heads_dir(checkout).as_deref(), Some(heads.as_path()));
    }
    assert!(changes_matter(&heads.join("abc123"), Some(&heads)));
    assert!(!changes_matter(
      &repo.join(".jj/repo/store/x"),
      Some(&heads)
    ));
    assert!(changes_matter(&workspace.join("src.rs"), Some(&heads)));
    assert_eq!(op_heads_dir(tempfile::tempdir().unwrap().path()), None);
  }

  /// A `git checkout` outside treq writes only `.git/HEAD`.
  #[test]
  fn a_git_checkout_counts_as_a_change() {
    let repo = Path::new("/repo");
    assert!(changes_matter(&repo.join(".git/HEAD"), None));
    assert!(!changes_matter(&repo.join(".git/index"), None));
  }

  #[test]
  fn a_repo_prepared_moments_ago_is_not_prepared_again() {
    let repo = "/tmp/prepared-recently-test";
    assert!(!prepared_recently(repo));
    note_prepared(repo);
    assert!(prepared_recently(repo));
    assert!(!prepared_recently("/tmp/some-other-repo"));
  }

  /// The watcher tells the window of a change only when this differs.
  #[test]
  fn what_a_window_shows_from_the_database_includes_session_links() {
    use crate::local_db::{add_session, link_session, unlink_session, SessionLink};
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().to_str().unwrap();
    let id = add_session(repo, None, "Claude".into()).unwrap();
    let before = shown_from_db(repo);
    let lib = SessionLink::place("/src/lib", None);
    link_session(repo, id, &lib).unwrap();
    assert_ne!(shown_from_db(repo), before);
    unlink_session(repo, id, &lib).unwrap();
    assert_eq!(shown_from_db(repo), before);
  }

  /// inotify watches a checkout with `node_modules` and `target` trees:
  /// directories watched recursively vs. per non-ignored directory.
  #[cfg(target_os = "linux")]
  #[test]
  #[ignore = "measurement"]
  fn watch_count_with_ignored_trees() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for i in 0..20 {
      std::fs::create_dir_all(root.join(format!("src/m{i}/inner"))).unwrap();
    }
    for i in 0..500 {
      std::fs::create_dir_all(root.join(format!("node_modules/p{i}/lib"))).unwrap();
      std::fs::create_dir_all(root.join(format!("target/debug/d{i}"))).unwrap();
    }
    let all = walkdir_count(&root);
    println!(
      "recursive: {all} watches, per directory: {}",
      watchable_dirs(&root).len()
    );
  }

  #[cfg(target_os = "linux")]
  fn walkdir_count(dir: &Path) -> usize {
    1 + std::fs::read_dir(dir)
      .unwrap()
      .filter_map(Result::ok)
      .filter(|e| e.path().is_dir())
      .map(|e| walkdir_count(&e.path()))
      .sum::<usize>()
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn watchable_dirs_skip_ignored_trees() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for sub in [
      "src/ui",
      "node_modules/dep",
      "target/debug",
      "dist/js",
      ".git/refs",
    ] {
      std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    std::fs::write(root.join(".gitignore"), "dist/\n").unwrap();
    let mut dirs = watchable_dirs(&root);
    dirs.sort();
    assert_eq!(dirs, [root.clone(), root.join("src"), root.join("src/ui")]);
  }

  #[test]
  fn gitignore_filter_follows_nested_rules() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("sub/dist")).unwrap();
    std::fs::write(root.join(".gitignore"), "dist/\n*.log\n").unwrap();
    std::fs::write(root.join("sub/.gitignore"), "!keep.log\n").unwrap();
    let mut filter = GitignoreFilter::new(&root);
    assert!(filter.ignores(&root.join("dist/app.js")));
    assert!(filter.ignores(&root.join("sub/dist/app.js")));
    assert!(filter.ignores(&root.join("debug.log")));
    assert!(!filter.ignores(&root.join("sub/keep.log")));
    assert!(!filter.ignores(&root.join("src/main.rs")));
    // Editing a `.gitignore` is a change worth reloading for.
    assert!(!filter.ignores(&root.join(".gitignore")));
    // Paths outside the root are never filtered out.
    assert!(!filter.ignores(Path::new("/elsewhere/dist/app.js")));
  }

  #[test]
  fn ignores_vcs_state_and_build_output() {
    assert!(is_ignored(Path::new("/w/.jj/working_copy/checkout")));
    assert!(is_ignored(Path::new("/w/.git/index")));
    assert!(is_ignored(Path::new("/w/web/node_modules/a/index.js")));
    assert!(is_ignored(Path::new("/w/src-tauri/target/debug/treq")));
    assert!(is_ignored(Path::new("/w/src/.main.rs.swp")));
    assert!(!is_ignored(Path::new("/w/src/main.rs")));
    assert!(!is_ignored(Path::new("/w/src/targets.rs")));
  }
}
