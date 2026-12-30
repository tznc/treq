//! `WindowController`: a shell window's [`Model`] and [`Data`] at work. It
//! reads the backend through a [`WindowHost`] on SWR's intervals and on
//! every invalidation, runs the [`Effect`]s the model asks for, and hands
//! the shell what to draw ([`Presentation`]) whenever that changes.

use crate::gpui_shell::native::Toast;
use crate::result_ext::ResultExt;
use std::{collections::HashMap, rc::Rc, sync::Arc};

use futures::StreamExt;

use tauri_plugin_gpui::gpui::{prelude::*, App, Context, Task};

use super::{
  actions::{Menu, Shortcut},
  data::{Data, Flags, Read, RepoRead, BACKGROUND_EVERY, POLL, SESSIONS_POLL},
  host::{read_detail, read_repo, FileWatch, WindowHost},
  model::{self, Confirm, Effect, FolderPurpose, Model},
  remote::{self, Opened, RemoteEffect},
  sidebar, snapshots,
};
use crate::{
  core::{
    agent_launch::LaunchRequest, cloud::ManagedEndpointEvent, supporting_repos::SupportingRepo,
  },
  gpui_shell::{
    confirm::Question,
    native::NativeEvent,
    overlay::OverlaySnapshot,
    screen::{file_picker::Scope, workspace_data, Modal, ScreenAction, ScreenSnapshot, View},
    sidebar::{SidebarAction, SidebarSnapshot},
  },
};

/// How long the watched checkout must go without changes before it reads again.
pub(super) const WATCH_QUIET: std::time::Duration = std::time::Duration::from_millis(1000);
/// The longest a run of changes delays a read.
const WATCH_MAX: std::time::Duration = std::time::Duration::from_secs(10);

/// Everything the shell draws for a window the model drives.
#[derive(Debug, Clone, PartialEq)]
pub struct Presentation {
  pub sidebar: Option<SidebarSnapshot>,
  pub screen: Option<ScreenSnapshot>,
  pub modal: Option<Modal>,
  pub overlay: Option<OverlaySnapshot>,
  /// The confirmation over everything ([`crate::gpui_shell::confirm`]).
  pub confirm: Option<Question>,
  /// Cmd+P's "Jump to File", over the whole window.
  pub file_picker: Option<Scope>,
  /// `ui_zoom`, in percent.
  pub zoom: u32,
  pub dark: bool,
}

/// Draws a presentation; called only when it changed.
pub type Presenter = Rc<dyn Fn(Presentation, &mut App)>;

pub struct WindowController {
  host: Arc<dyn WindowHost>,
  model: Model,
  data: Data,
  present: Presenter,
  shown: Option<Presentation>,
  /// A read in flight, and what to read once it returns.
  reading: bool,
  queued: Option<Read>,
  /// `prepare_repo` finished while a read was in flight: once it returns,
  /// read again if it found no branch.
  recheck_branch: bool,
  /// The checkout watched for edits on disk, and the task that hears them.
  watching: Option<(String, Task<()>)>,
  /// The repository whose workspace database is watched for writes from
  /// outside the window (the CLI, another window), and the task that hears them.
  watching_db: Option<(String, Task<()>)>,
  /// Another window or app has the focus: polls read only every
  /// [`BACKGROUND_EVERY`]th tick, and what they skip waits in `skipped`
  /// for the window to come back.
  background: bool,
  skipped: Option<Read>,
  _pollers: Vec<Task<()>>,
}

impl WindowController {
  /// A window on `repo` (`None`: onboarding, or the last remote
  /// repository once it restores). Reads the settings and the repository,
  /// then keeps reading on SWR's intervals.
  pub fn new(
    host: Arc<dyn WindowHost>,
    repo: Option<String>,
    present: Presenter,
    system_dark: Option<bool>,
    cx: &mut Context<Self>,
  ) -> Self {
    let repo = repo.filter(|r| !r.is_empty());
    // A project's remote repository opens on its machine, as its recent would.
    let remote = repo.as_deref().and_then(crate::core::projects::remote_repo);
    let repo = repo.filter(|_| remote.is_none());
    // A saved folder that is no repository opens onboarding before a read writes `.treq/` into it.
    let refused = repo.clone().filter(|r| !host.is_repo(r));
    if refused.is_some() {
      host.save_setting("last_opened_repo_path", "");
    }
    let repo = repo.filter(|_| refused.is_none());
    let pollers = vec![
      Self::poll(POLL, Read::POLL, cx),
      Self::poll(SESSIONS_POLL, Read::SESSIONS, cx),
    ];
    let mut this = Self {
      host,
      model: Model::new(repo.clone()),
      data: Data::default(),
      present,
      shown: None,
      reading: false,
      queued: None,
      recheck_branch: false,
      watching: None,
      watching_db: None,
      background: false,
      skipped: None,
      _pollers: pollers,
    };
    this.model.prefs.system_dark = system_dark.unwrap_or_default();
    // A window on a project that holds no repository shows it empty.
    if !this.model.has_repo() && remote.is_none() {
      if let Some(name) = this.host.project_name() {
        this.model.show_empty_project(name);
      }
    }
    let host = this.host.clone();
    cx.background_spawn(async move { host.detect_editors() })
      .detach();
    // Prefs apply in the first frame: reading a few settings costs less than a default-theme flash.
    let (values, flags) = read_prefs(&*this.host, &settings_keys(&this.model.main_repo));
    this.apply_prefs(&values, flags);
    let mut effects = vec![Effect::Refresh { revision: false }];
    match repo {
      // A read racing `prepare_repo`'s jj init misses the branch: reread it once prepared.
      Some(repo) => this.background(
        move |host| host.prepare_repo(&repo),
        |this, (), cx| {
          if this.reading {
            this.recheck_branch = true;
          } else {
            this.reread_missing_branch(cx);
          }
        },
        cx,
      ),
      // An empty project stays as it is.
      None if this.model.empty_project.is_some() => {}
      None => effects.push(Effect::from(match remote {
        Some(remote) => RemoteEffect::OpenSaved {
          id: remote.saved_id(),
        },
        None => RemoteEffect::RestoreLast,
      })),
    }
    if let Some(path) = refused {
      effects.push(Effect::OpenRepoAt(path));
    }
    this.run(effects, cx);
    this
  }

  fn apply_prefs(&mut self, values: &HashMap<String, Option<String>>, flags: Flags) {
    self
      .model
      .apply_settings(|key| values.get(key).cloned().flatten());
    self.data.flags = flags;
  }

  /// Workspace `id` of `repo`, as last read.
  pub fn workspace(&self, repo: &str, id: i64) -> Option<&crate::local_db::Workspace> {
    self.data.workspaces(repo).iter().find(|w| w.id == id)
  }

  /// The workspace view's route were a click to select workspace `id` of
  /// the shown repository, for reading it ahead.
  pub fn workspace_route(&self, id: i64) -> Option<workspace_data::Route> {
    let workspace = self.model.workspace_in(self.model.repo(), id, &self.data)?;
    let mut model = self.model.clone();
    model.select_workspace(Some(&workspace), &self.data);
    match snapshots::screen(&model, &self.data)?.view {
      View::Workspace(route) => Some(*route),
      _ => None,
    }
  }

  fn poll(every: std::time::Duration, read: Read, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      let mut tick = 0u32;
      loop {
        cx.background_executor().timer(every).await;
        tick = tick.wrapping_add(1);
        if this
          .update(cx, |this, cx| this.tick(read, tick, cx))
          .is_err()
        {
          break;
        }
      }
    })
  }

  /// A poll's `tick`th turn: it reads, unless the window is in the
  /// background and this turn is one it skips.
  fn tick(&mut self, read: Read, tick: u32, cx: &mut Context<Self>) {
    if self.background && !tick.is_multiple_of(BACKGROUND_EVERY) {
      let skipped = self.skipped.get_or_insert_with(Read::default);
      skipped.workspaces |= read.workspaces;
      skipped.sessions |= read.sessions;
      skipped.detail |= read.detail;
      return;
    }
    self.read(read, cx);
  }

  #[cfg(test)]
  pub fn model(&self) -> &Model {
    &self.model
  }

  #[cfg(test)]
  pub fn data(&self) -> &Data {
    &self.data
  }

  /// A sidebar action; false when it is not the model's (a menu or drag `sidebar_actions` runs).
  pub fn sidebar_action(&mut self, action: &SidebarAction, cx: &mut Context<Self>) -> bool {
    self.handled(|model, data| model.sidebar_action(action, data), cx)
  }

  /// A screen action; false when the model has nothing for it.
  pub fn screen_action(&mut self, action: &ScreenAction, cx: &mut Context<Self>) -> bool {
    self.handled(|model, data| model.screen_action(action, data), cx)
  }

  /// An overlay action; false when the model has nothing for it.
  pub fn overlay_action(&mut self, action: &ScreenAction, cx: &mut Context<Self>) -> bool {
    self.handled(|model, data| model.overlay_action(action, data), cx)
  }

  pub fn native_event(&mut self, event: &NativeEvent, cx: &mut Context<Self>) {
    if let NativeEvent::RepoOpened { path } = event {
      let (host, path) = (self.host.clone(), path.clone());
      cx.background_spawn(async move { host.prepare_repo(&path) })
        .detach();
    }
    let effects = self.model.native_event(event, &self.data);
    // After the model: leaving a removed workspace reads its stack parent from rows about to go.
    match event {
      NativeEvent::WorkspacesRemoving { repo_path, ids } => self.data.hide(repo_path, ids),
      NativeEvent::WorkspacesRestored { repo_path, ids } => self.data.unhide(repo_path, ids),
      _ => {}
    }
    self.run(effects, cx);
  }

  pub fn shortcut(&mut self, shortcut: Shortcut, cx: &mut Context<Self>) {
    let effects = self.model.shortcut(shortcut, &self.data);
    self.run(effects, cx);
  }

  /// The confirmation answered: `yes` for its verb, false for Cancel.
  pub fn answer(&mut self, yes: bool, cx: &mut Context<Self>) {
    let effects = self.model.answer(yes);
    self.run(effects, cx);
  }

  pub fn menu(&mut self, item: Menu, cx: &mut Context<Self>) {
    let effects = self.model.menu(item, &self.data);
    self.run(effects, cx);
  }

  /// A `treq://skill/install` link: Settings shows its confirmation.
  pub fn open_skill_install(&mut self, skill_id: String, cx: &mut Context<Self>) {
    self.model.open_skill_install(skill_id);
    self.run(Vec::new(), cx);
  }

  /// A `treq://agent/start` link: the window asks before its agent starts.
  pub fn ask_agent_link(
    &mut self,
    request: crate::core::agent_launch::AgentDeepLinkRequest,
    cx: &mut Context<Self>,
  ) {
    self.model.ask(Confirm::agent_link(&request));
    self.run(Vec::new(), cx);
  }

  /// A `treq://pr/open` link: the GitHub page shows PR `number`.
  pub fn open_pr(&mut self, number: u64, cx: &mut Context<Self>) {
    self.model.open_github_pr(number, "all");
    self.run(Vec::new(), cx);
  }

  /// A folder the menu bar's "Open…" picked: opens it in this window.
  pub fn open_folder(&mut self, path: String, cx: &mut Context<Self>) {
    self.run(vec![Effect::OpenRepoAt(path)], cx);
  }

  /// The window gained focus: the Changes tab and file browser read again
  /// (`useChangesRevision`); SWR itself does not revalidate on focus.
  /// Back from the background, it reads what its polls skipped meanwhile.
  pub fn focused(&mut self, cx: &mut Context<Self>) {
    self.background = false;
    if let Some(read) = self.skipped.take() {
      self.read(read, cx);
    }
    self.model.view.changes_revision += 1;
    self.present(cx);
  }

  /// The window lost focus: its polls slow down until it is back.
  pub fn blurred(&mut self) {
    self.background = true;
  }

  /// The watched checkout changed on disk: the Changes tab reads again.
  pub fn files_changed(&mut self, cx: &mut Context<Self>) {
    self.model.view.changes_revision += 1;
    // Only the detail read sees the home branch move after `git checkout` or a jj op outside treq.
    self.read(
      Read {
        detail: true,
        ..Read::default()
      },
      cx,
    );
    self.present(cx);
  }

  /// The checkout the Changes tab shows: the selected workspace's, else
  /// the repository's. Remote ones change on another machine.
  fn watch_target(&self) -> Option<String> {
    if !self.model.has_repo() || self.model.is_remote() {
      return None;
    }
    Some(
      self
        .model
        .selected_workspace(&self.data)
        .map(model::full_path)
        .unwrap_or_else(|| self.model.repo().to_string()),
    )
  }

  /// Follows the selection: watches its checkout, dropping the last one.
  fn watch(&mut self, cx: &mut Context<Self>) {
    self.watch_db(cx);
    let target = self.watch_target();
    if self.watching.as_ref().map(|(path, _)| path) == target.as_ref() {
      return;
    }
    self.watching = target.map(|path| {
      let (host, at) = (self.host.clone(), path.clone());
      let task = cx.spawn(async move |this, cx| {
        let watch = cx
          .background_spawn(async move { host.watch_files(&at) })
          .await;
        let Some(FileWatch {
          mut changes,
          _watcher,
        }) = watch
        else {
          return;
        };
        while changes.next().await.is_some() {
          // Reads snapshot, and each snapshot is itself a change the watch sees: wait for quiet.
          let started = std::time::Instant::now();
          loop {
            let quiet = cx.background_executor().timer(WATCH_QUIET);
            futures::select_biased! {
              change = changes.next() => {
                if change.is_none() {
                  return;
                }
                if started.elapsed() >= WATCH_MAX {
                  break;
                }
              }
              _ = futures::FutureExt::fuse(quiet) => break,
            }
          }
          if this.update(cx, |this, cx| this.files_changed(cx)).is_err() {
            break;
          }
        }
      });
      (path, task)
    });
  }

  /// Follows the repository: reads its workspaces again when their database
  /// changes, so a title or description set elsewhere shows at once.
  fn watch_db(&mut self, cx: &mut Context<Self>) {
    let target =
      (self.model.has_repo() && !self.model.is_remote()).then(|| self.model.main_repo.clone());
    if self.watching_db.as_ref().map(|(path, _)| path) == target.as_ref() {
      return;
    }
    self.watching_db = target.map(|repo| {
      let (host, at) = (self.host.clone(), repo.clone());
      let task = cx.spawn(async move |this, cx| {
        let watch = cx.background_spawn(async move { host.watch_db(&at) }).await;
        let Some(FileWatch {
          mut changes,
          _watcher,
        }) = watch
        else {
          return;
        };
        while changes.next().await.is_some() {
          if this
            .update(cx, |this, cx| this.read(Read::POLL, cx))
            .is_err()
          {
            break;
          }
        }
      });
      (repo, task)
    });
  }

  /// `pr-statuses-updated`: the PR poller's cache for `repo_path` changed,
  /// and with `stacks_moved` it retargeted workspaces to follow GitHub.
  /// Windows that show other repositories have nothing to refresh.
  pub fn prs_changed(&mut self, repo_path: &str, stacks_moved: bool, cx: &mut Context<Self>) {
    let shown = self.model.main_repo == repo_path
      || self.data.supporting().iter().any(|r| r.path == repo_path);
    if shown {
      self.read(
        if stacks_moved {
          Read::POLL
        } else {
          Read::default()
        },
        cx,
      );
    }
  }

  /// `listenManagedEndpoint`: the cloud workspace connected, or its
  /// certificate renewed.
  pub fn managed_endpoint(&mut self, event: ManagedEndpointEvent, cx: &mut Context<Self>) {
    let effects = match event {
      ManagedEndpointEvent::Connected {
        endpoint,
        generation,
        open_repositories,
      } => self
        .model
        .remote
        .managed_connected(endpoint, generation, open_repositories),
      ManagedEndpointEvent::Renewed { endpoint } => self.model.remote.managed_renewed(endpoint),
    };
    self.run(effects.into_iter().map(Effect::from).collect(), cx);
  }

  /// `remoteCutoffStore`: an endpoint was cut off (`Some(reason)`) or
  /// reauthenticated (`None`).
  pub fn cutoff_changed(
    &mut self,
    endpoint_id: &str,
    reason: Option<String>,
    cx: &mut Context<Self>,
  ) {
    let cutoffs = &mut self.model.remote.cutoffs;
    match reason {
      Some(reason) => {
        cutoffs.insert(endpoint_id.to_string(), reason);
      }
      None => {
        if cutoffs.remove(endpoint_id).is_some() && self.model.is_remote() {
          // Back from a cutoff: what was refused reads again.
          return self.run(vec![Effect::Refresh { revision: true }], cx);
        }
      }
    }
    self.present(cx);
  }

  /// The account changed: the connection banner follows the cloud
  /// workspace's state.
  pub fn account_changed(&mut self, instance_state: Option<String>, cx: &mut Context<Self>) {
    if self.model.remote.instance_state != instance_state {
      self.model.remote.instance_state = instance_state;
      self.present(cx);
    }
  }

  /// The OS switched between light and dark.
  pub fn set_system_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
    if self.model.prefs.system_dark != dark {
      self.model.prefs.system_dark = dark;
      self.present(cx);
    }
  }

  fn handled(
    &mut self,
    f: impl FnOnce(&mut Model, &Data) -> super::actions::Handled,
    cx: &mut Context<Self>,
  ) -> bool {
    match f(&mut self.model, &self.data) {
      Some(effects) => {
        self.run(effects, cx);
        true
      }
      None => false,
    }
  }

  /// Runs `effects`, then draws what changed.
  fn run(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
    for effect in effects {
      self.effect(effect, cx);
    }
    self.present(cx);
  }

  /// Runs `f` on the host off the main thread, then `then` with its answer.
  fn background<T: Send + 'static>(
    &self,
    f: impl FnOnce(&dyn WindowHost) -> T + Send + 'static,
    then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    cx: &mut Context<Self>,
  ) {
    let host = self.host.clone();
    cx.spawn(async move |this, cx| {
      let value = cx.background_spawn(async move { f(&*host) }).await;
      this
        .update(cx, |this, cx| then(this, value, cx))
        .ignore_closed();
    })
    .detach();
  }

  fn effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
    let main = self.model.main_repo.clone();
    match effect {
      Effect::Refresh { revision } => {
        if revision {
          self.data.revision += 1;
        }
        self.read(Read::ALL, cx);
      }
      Effect::PickFolder(purpose) => self.background(
        |host| host.pick_folder(),
        move |this, path, cx| {
          if let Some(path) = path {
            this.picked(purpose, path, cx);
          }
        },
        cx,
      ),
      Effect::SaveSetting { key, value } => {
        let host = self.host.clone();
        cx.background_spawn(async move { host.save_setting(&key, &value) })
          .detach();
      }
      Effect::StartAgent {
        repo_path,
        workspace_id,
        agent,
        profile,
        prompt,
        mode,
        name,
        select,
      } => {
        let request = LaunchRequest {
          repo_path,
          workspace_id,
          prompt,
          mode,
          agent,
          session_name: name,
          link: None,
          profile,
          review: false,
        };
        self.background(
          move |host| host.launch(&request, select),
          |this, result, cx| {
            if let Err(err) = result {
              this.run(
                vec![Effect::from(
                  Toast::error("Failed to start session").description(&err),
                )],
                cx,
              );
            }
          },
          cx,
        );
      }
      Effect::OpenRepoAt(path) => self.open_folder_at(path, false, cx),
      Effect::OpenInNewWindow(path) => self.open_folder_at(path, true, cx),
      Effect::NewWindow => self.host.open_blank_window(),
      Effect::InitRepo { path, new_window } => self.background(
        move |host| {
          host.init_repo(&path)?;
          match new_window {
            true => host.open_in_new_window(&path),
            false => host.open_repo_at(&path),
          }
          Ok(())
        },
        |this, result: Result<(), String>, cx| {
          if let Err(err) = result {
            this.run(
              vec![Effect::from(
                Toast::error("Failed to open repository").description(&err),
              )],
              cx,
            );
          }
        },
        cx,
      ),
      Effect::ReadPrefs => {
        let keys = settings_keys(&main);
        self.background(
          move |host| read_prefs(host, &keys),
          |this, (values, flags), cx| {
            this.apply_prefs(&values, flags);
            this.present(cx);
          },
          cx,
        );
      }
      Effect::DismissSendAsset(id) => {
        let host = self.host.clone();
        cx.background_spawn(async move { host.dismiss_send_asset(&id) })
          .detach();
      }
      Effect::RemoveSupporting(path) => self.background(
        move |host| {
          let result = host.remove_supporting(&main, &path);
          (path, result)
        },
        |this, (path, result), cx| {
          let effects = match result {
            Ok(()) if this.model.main_repo == path => {
              // The main repository left: the next takes over, or the project shows empty.
              let next = this
                .data
                .supporting()
                .iter()
                .find(|r| r.exists && r.path != path);
              match next {
                Some(next) => vec![Effect::OpenRepoAt(next.path.clone())],
                None => {
                  this.host.clear_repo();
                  let name = this
                    .host
                    .project_name()
                    .unwrap_or_else(|| "Untitled".into());
                  this.model.show_empty_project(name);
                  this.data.clear();
                  Vec::new()
                }
              }
            }
            Ok(()) => {
              this.model.close_repo_terminals(&path, &this.data);
              if this.model.supporting.as_deref() == Some(path.as_str()) {
                this.model.supporting = None;
                this.model.selected = None;
              }
              vec![Effect::Refresh { revision: false }]
            }
            Err(err) => vec![Effect::from(
              Toast::error("Failed to remove repository").description(&err),
            )],
          };
          this.run(effects, cx);
        },
        cx,
      ),
      Effect::OpenLogDir => {
        let host = self.host.clone();
        cx.background_spawn(async move { host.open_log_dir() })
          .detach();
      }
      Effect::StartAgentLink(request) => self.background(
        move |host| crate::gpui_shell::launch::start_deep_link(host, &request),
        |_, (), _| {},
        cx,
      ),
      Effect::FactoryReset => self.background(
        |host| host.factory_reset(),
        |this, (), cx| {
          this.model.reset();
          this.data.clear();
          this.host.show_remote(None);
          this.run(
            vec![Effect::from(Toast::success("Settings reset to defaults"))],
            cx,
          );
        },
        cx,
      ),
      Effect::ForceRebase {
        repo_path,
        workspace_id,
        branch,
      } => self.background(
        move |host| host.force_rebase(&repo_path, workspace_id, &branch),
        |this, result, cx| {
          let done = match result {
            Ok(result) => {
              let message = if result.message.is_empty() {
                "Workspace subtree force rebase finished.".to_string()
              } else {
                result.message
              };
              if result.success {
                Effect::from(Toast::success("Rebased").description(&message))
              } else {
                Effect::from(Toast::warning("Rebased with errors").description(&message))
              }
            }
            Err(err) => Effect::from(Toast::error("Force rebase failed").description(&err)),
          };
          this.run(vec![done, Effect::Refresh { revision: false }], cx);
        },
        cx,
      ),
      Effect::Toast {
        tone,
        title,
        description,
      } => self.host.show_toast(Toast::new(tone, &title, &description)),
      Effect::ReviewDone {
        repo_path,
        workspace_id,
        ..
      } => self.background(
        move |host| host.review_done(&repo_path, workspace_id),
        |_, (), _| {},
        cx,
      ),
      Effect::OpenUrl(url) => self.host.open_url(&url),
      Effect::Remote(effect) => self.remote_effect(*effect, cx),
    }
  }

  /// Runs what the remote side asks: the SSH flows off the main thread.
  fn remote_effect(&mut self, effect: RemoteEffect, cx: &mut Context<Self>) {
    match effect {
      RemoteEffect::LoadSaved {
        endpoint_id,
        generation,
      } => self.background(
        move |host| {
          let saved = host.saved_repositories(&endpoint_id, generation);
          (endpoint_id, saved)
        },
        move |this, (endpoint_id, saved), cx| {
          this
            .model
            .remote
            .saved_listed(&endpoint_id, generation, saved);
          this.present(cx);
        },
        cx,
      ),
      RemoteEffect::RegisterUserManaged(values) => self.background(
        move |host| host.register_user_managed(&values),
        |this, endpoint, cx| {
          let effects = this.model.remote.registered(endpoint);
          this.run(effects.into_iter().map(Effect::from).collect(), cx);
        },
        cx,
      ),
      RemoteEffect::Browse { endpoint, path } => {
        let endpoint_id = endpoint.id.clone();
        self.background(
          move |host| remote::list_directories(host, &endpoint, &path),
          move |this, result, cx| {
            this.model.remote.browsed(&endpoint_id, result);
            this.present(cx);
          },
          cx,
        )
      }
      RemoteEffect::Open {
        endpoint,
        generation,
        path,
        how,
      } => self.background(
        move |host| remote::open(host, &endpoint, generation, &path, &how),
        |this, result, cx| match result {
          Ok(opened) => this.remote_opened(&opened, cx),
          Err((probe, error)) => {
            this.model.remote.failed(probe, error);
            this.present(cx);
          }
        },
        cx,
      ),
      RemoteEffect::Restore {
        endpoint,
        generation,
        descriptor,
        transition,
      } => self.background(
        move |host| {
          host
            .restore_remote(&descriptor, &endpoint, generation, transition)
            .map(|(descriptor, inspection)| Opened {
              descriptor,
              inspection,
              endpoint,
            })
        },
        |this, result, cx| match result {
          Ok(opened) => this.remote_opened(&opened, cx),
          Err(failure) => {
            this.model.remote.restore_failed(failure);
            this.present(cx);
          }
        },
        cx,
      ),
      RemoteEffect::RestoreLast => self.background(
        |host| remote::restore_last(host),
        |this, opened, cx| {
          // A repository opened meanwhile keeps the window.
          if let Some(opened) = opened.filter(|_| !this.model.has_repo()) {
            this.remote_opened(&opened, cx);
          }
        },
        cx,
      ),
      RemoteEffect::Connect { endpoint_id } => self.background(
        move |host| host.machine_endpoint(&endpoint_id),
        |this, endpoint, cx| {
          let effects = match endpoint {
            Some((endpoint, generation)) => this.model.remote.connect(endpoint, generation),
            None => {
              this.model.open_remote_setup();
              Vec::new()
            }
          };
          this.run(effects.into_iter().map(Effect::from).collect(), cx);
          this.present(cx);
        },
        cx,
      ),
      RemoteEffect::OpenSaved { id } => self.background(
        move |host| remote::open_saved(host, &id),
        |this, result, cx| match result {
          Ok(opened) => this.remote_opened(&opened, cx),
          Err(Some(failure)) => {
            this.model.remote.restore_failed(failure);
            this.present(cx);
          }
          Err(None) => {
            this.model.open_remote_setup();
            this.present(cx);
          }
        },
        cx,
      ),
      RemoteEffect::Cloud(action) => self.host.cloud_action(action),
      RemoteEffect::Show(repository) => self.host.show_remote(repository),
    }
  }

  fn remote_opened(&mut self, opened: &Opened, cx: &mut Context<Self>) {
    // A cutoff another window saw holds here too.
    let id = &opened.endpoint.id;
    if let Some(cutoff) = crate::gpui_shell::remote_repo::cutoff(id) {
      self
        .model
        .remote
        .cutoffs
        .insert(id.clone(), cutoff.id().to_string());
    }
    let effects = self.model.remote_opened(opened);
    self.run(effects, cx);
  }

  /// Opens the folder at `path`, here or in a new window; one that is not
  /// a repository first asks to initialize one.
  fn open_folder_at(&mut self, path: String, new_window: bool, cx: &mut Context<Self>) {
    self.background(
      move |host| {
        let repo = host.is_repo(&path);
        match (repo, new_window) {
          (false, _) => {}
          (true, true) => host.open_in_new_window(&path),
          (true, false) => host.open_repo_at(&path),
        }
        (repo, path)
      },
      move |this, (repo, path), cx| {
        if !repo {
          this.model.ask(Confirm::init_repo(&path, new_window));
          this.present(cx);
        }
      },
      cx,
    );
  }

  /// A folder the user picked for `purpose`.
  fn picked(&mut self, purpose: FolderPurpose, path: String, cx: &mut Context<Self>) {
    let main = self.model.main_repo.clone();
    match purpose {
      FolderPurpose::OpenRepo => self.run(vec![Effect::OpenRepoAt(path)], cx),
      FolderPurpose::OpenInNewWindow => self.run(vec![Effect::OpenInNewWindow(path)], cx),
      FolderPurpose::AddSupporting | FolderPurpose::LocateSupporting(_) => {
        let replaced = match purpose {
          FolderPurpose::LocateSupporting(old) => Some(old),
          _ => None,
        };
        self.background(
          move |host| {
            if let Some(old) = replaced {
              host.remove_supporting(&main, &old)?;
            }
            host.add_supporting(&main, &path)
          },
          |this, result, cx| {
            let effect = match result {
              Ok(added) if !this.model.has_repo() => Effect::OpenRepoAt(added),
              Ok(added) => {
                let name = added
                  .rsplit(['/', '\\'])
                  .find(|s| !s.is_empty())
                  .unwrap_or(&added)
                  .to_string();
                Effect::from(Toast::success(format!("Added {name}")))
              }
              Err(err) => Effect::from(Toast::error("Failed to add repository").description(&err)),
            };
            this.run(vec![effect, Effect::Refresh { revision: false }], cx);
          },
          cx,
        );
      }
    }
  }

  /// Reads everything again when the main repository's branch is unknown.
  fn reread_missing_branch(&mut self, cx: &mut Context<Self>) {
    if self.data.home_ref(&self.model.main_repo).is_none() {
      self.read(Read::ALL, cx);
    }
  }

  /// Reads what `read` asks of the window's repositories, once any read in
  /// flight returns.
  fn read(&mut self, read: Read, cx: &mut Context<Self>) {
    if !self.model.has_repo() {
      return;
    }
    if self.reading {
      let queued = self.queued.get_or_insert_with(Read::default);
      queued.workspaces |= read.workspaces;
      queued.sessions |= read.sessions;
      queued.detail |= read.detail;
      return;
    }
    self.reading = true;
    let main = self.model.main_repo.clone();
    let supporting = self.data.supporting().to_vec();
    let known: HashMap<String, Vec<i64>> = std::iter::once(main.clone())
      .chain(supporting.iter().map(|r| r.path.clone()))
      .map(|path| {
        let ids = self
          .data
          .repo(&path)
          .map(|r| r.has_changes.keys().copied().collect())
          .unwrap_or_default();
        (path, ids)
      })
      .collect();
    // Nothing of this repository is read yet: draw it as it arrives.
    if read == Read::ALL && !self.data.loaded(&main) {
      self.read_first(main, supporting, known, cx);
      return;
    }
    self.background(
      // A read that panics must not leave `reading` set, or the window never reads again.
      move |host| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
          read_all(host, &main, supporting, read, &known)
        }))
      },
      move |this, result, cx| {
        let panicked = result.is_err();
        match result {
          // A repository opened while reading the one before.
          Ok(stage) => this.apply_stage(stage, cx),
          Err(_) => log::error!("reading the window's repositories panicked"),
        }
        this.read_done(panicked, cx);
      },
      cx,
    );
  }

  /// [`read_first`]'s stages, each applied as it arrives.
  fn read_first(
    &mut self,
    main: String,
    supporting: Vec<SupportingRepo>,
    known: HashMap<String, Vec<i64>>,
    cx: &mut Context<Self>,
  ) {
    let host = self.host.clone();
    let (send, mut stages) = futures::channel::mpsc::unbounded();
    cx.background_spawn(async move {
      let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        read_first(&*host, &main, supporting, &known, |stage| {
          send.unbounded_send(Some(stage)).ignore_closed();
        })
      }));
      if read.is_err() {
        send.unbounded_send(None).ignore_closed();
      }
    })
    .detach();
    cx.spawn(async move |this, cx| {
      let mut panicked = false;
      while let Some(stage) = stages.next().await {
        match stage {
          Some(stage) => {
            this
              .update(cx, |this, cx| this.apply_stage(stage, cx))
              .ignore_closed();
          }
          None => {
            log::error!("reading the window's repositories panicked");
            panicked = true;
          }
        }
      }
      this
        .update(cx, |this, cx| this.read_done(panicked, cx))
        .ignore_closed();
    })
    .detach();
  }

  /// Takes one stage of a read, unless a repository opened meanwhile.
  fn apply_stage(&mut self, (main, supporting, reads): ReadAll, cx: &mut Context<Self>) {
    if main == self.model.main_repo {
      self.apply(supporting, reads, cx);
    }
  }

  /// The read in flight returned: the next one queued starts.
  fn read_done(&mut self, panicked: bool, cx: &mut Context<Self>) {
    self.reading = false;
    if std::mem::take(&mut self.recheck_branch) && !panicked {
      self.reread_missing_branch(cx);
    }
    if let Some(next) = self.queued.take() {
      self.read(next, cx);
    }
  }

  fn apply(
    &mut self,
    supporting: Option<Vec<SupportingRepo>>,
    reads: Vec<(String, RepoRead)>,
    cx: &mut Context<Self>,
  ) {
    if let Some(supporting) = supporting {
      self.data.set_supporting(supporting);
      self.data.set_project(self.host.project());
    }
    let paths: Vec<String> = reads.iter().map(|(path, _)| path.clone()).collect();
    for (path, read) in reads {
      let applied = self.data.apply(&path, read);
      if let Some(before) = applied.before {
        let now = self.data.workspaces(&path).to_vec();
        self.model.workspaces_listed(&path, &before, &now);
      }
    }
    self.data.retain(&paths);
    // A supporting repository removed from elsewhere leaves the screen.
    if let Some(path) = &self.model.supporting {
      if !self
        .data
        .supporting()
        .iter()
        .any(|r| r.exists && &r.path == path)
      {
        self.model.supporting = None;
        self.model.selected = None;
      }
    }
    self.model.resolve_pending(&self.data);
    self.present(cx);
  }

  /// Builds what the window shows and hands it on if it changed.
  fn present(&mut self, cx: &mut Context<Self>) {
    self.model.record_history();
    self.watch(cx);
    let presentation = Presentation {
      sidebar: sidebar::snapshot(&self.model, &self.data),
      screen: snapshots::screen(&self.model, &self.data),
      modal: snapshots::modal(&self.model, &self.data),
      overlay: snapshots::overlay(&self.model, &self.data),
      confirm: self.model.confirm.as_ref().map(|c| c.question.clone()),
      file_picker: self.file_picker(),
      zoom: self.model.prefs.zoom,
      dark: self.model.prefs.dark(),
    };
    if self.shown.as_ref() == Some(&presentation) {
      return;
    }
    self.shown = Some(presentation.clone());
    (self.present)(presentation, cx);
  }

  /// Cmd+P's scope: the selected workspace's checkout, or the repository,
  /// and the project's other repositories.
  fn file_picker(&self) -> Option<Scope> {
    if !self.model.dialogs.file_picker || !self.model.has_repo() {
      return None;
    }
    let workspace = self.model.selected_workspace(&self.data);
    Some(Scope {
      repo_path: self.model.repo().to_string(),
      workspace_id: workspace.map(|w| w.id),
      workspace_path: workspace
        .map(model::full_path)
        .unwrap_or_else(|| self.model.repo().to_string()),
      linked: self
        .model
        .linked_repos(&self.data)
        .into_iter()
        .filter(|repo| repo != self.model.repo())
        .collect(),
      query: self.model.dialogs.file_query.clone(),
    })
  }
}

/// The supporting repositories (read again with the detail) and each
/// repository's read, main first.
type ReadAll = (String, Option<Vec<SupportingRepo>>, Vec<(String, RepoRead)>);

/// The first read of a window's repositories, handed on in stages so the
/// sidebar draws from the database at once, the header follows with the
/// branch, and the jj reads (statuses, uncommitted changes), which wait on
/// repository locks, come last. A repository over SSH has no database to
/// list, so it is read whole.
fn read_first(
  host: &dyn WindowHost,
  main: &str,
  supporting: Vec<SupportingRepo>,
  known: &HashMap<String, Vec<i64>>,
  emit: impl Fn(ReadAll),
) {
  let listed = |path: &str| {
    let workspaces = host.listed_workspaces(path)?;
    Some(RepoRead {
      sessions: Some(host.sessions(path)),
      workspaces: Some(workspaces),
      prs: host.prs(path),
      ..RepoRead::default()
    })
  };
  let Some(first) = listed(main) else {
    emit(read_all(host, main, supporting, Read::ALL, known));
    return;
  };
  let supporting = host.supporting(main);
  host.set_supporting_paths(
    supporting
      .iter()
      .filter(|r| r.exists)
      .map(|r| r.path.clone())
      .collect(),
  );
  let paths: Vec<String> = std::iter::once(main.to_string())
    .chain(
      supporting
        .iter()
        .filter(|r| r.exists)
        .map(|r| r.path.clone()),
    )
    .collect();
  let rows = paths
    .iter()
    .map(|path| {
      let read = if path == main {
        first.clone()
      } else {
        listed(path).unwrap_or_else(|| RepoRead {
          prs: host.prs(path),
          ..RepoRead::default()
        })
      };
      (path.clone(), read)
    })
    .collect();
  crate::startup::mark("first read: rows listed");
  emit((main.to_string(), Some(supporting), rows));
  let detail = paths
    .iter()
    .map(|path| {
      let mut read = RepoRead {
        prs: host.prs(path),
        ..RepoRead::default()
      };
      read_detail(host, path, &mut read);
      (path.clone(), read)
    })
    .collect();
  crate::startup::mark("first read: branch");
  emit((main.to_string(), None, detail));
  let rest = Read {
    workspaces: true,
    sessions: false,
    detail: false,
  };
  let jj = paths
    .iter()
    .map(|path| (path.clone(), read_repo(host, path, rest, &[])))
    .collect();
  crate::startup::mark("first read: statuses and changes");
  emit((main.to_string(), None, jj));
}

fn read_all(
  host: &dyn WindowHost,
  main: &str,
  supporting: Vec<SupportingRepo>,
  read: Read,
  known: &HashMap<String, Vec<i64>>,
) -> ReadAll {
  let listed = read.detail.then(|| host.supporting(main));
  let repos = listed.as_ref().unwrap_or(&supporting);
  if listed.is_some() {
    host.set_supporting_paths(
      repos
        .iter()
        .filter(|r| r.exists)
        .map(|r| r.path.clone())
        .collect(),
    );
  }
  let reads = std::iter::once(main.to_string())
    .chain(repos.iter().filter(|r| r.exists).map(|r| r.path.clone()))
    .map(|path| {
      let ids = known.get(&path).map(Vec::as_slice).unwrap_or_default();
      let repo = read_repo(host, &path, read, ids);
      (path, repo)
    })
    .collect();
  (main.to_string(), listed, reads)
}

/// The values of settings `keys`, and the preview flags.
fn read_prefs(host: &dyn WindowHost, keys: &[String]) -> (HashMap<String, Option<String>>, Flags) {
  let values = keys.iter().map(|k| (k.clone(), host.setting(k))).collect();
  (values, host.flags())
}

/// The app settings the model follows for a window on `main`.
fn settings_keys(main: &str) -> Vec<String> {
  [
    "theme",
    "ui_zoom",
    "workspace_sidebar_width",
    "default_agent",
  ]
  .into_iter()
  .map(String::from)
  .chain(model::profile_setting_keys())
  .chain([model::collapsed_key(main)])
  .collect()
}
