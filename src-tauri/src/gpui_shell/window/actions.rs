//! What the window does for each action its sidebar, screens, dialogs and
//! overlays send, and for each keyboard shortcut: Dashboard's handlers
//! (`useGpuiSidebar`, `useGpuiWorkspaceScreen`, `useGpuiWorkspaceDialogs`,
//! `useGpuiAgentModals`, `useGpuiOverlays`, `useGpuiGithubScreen` and the
//! panels' own), as changes to the [`Model`] and the [`Effect`]s they need.
//!
//! Each returns `None` for an action that is not the window's: a menu or
//! drag `sidebar_actions` runs, or one a screen runs itself. The remote
//! ones are in `remote_actions`.

use serde_json::{json, Value};

use super::{
  data::Data,
  model::{
    self, workspace_source, ChangeMove, Confirm, Effect, FolderPurpose, GithubTab, Model, Page,
    PendingSelect, Tab, TerminalSummary,
  },
  sidebar, snapshots, tree,
};
use crate::{
  core::agent_launch::pane_session_id,
  gpui_shell::{
    native::{NativeEvent, OpenRequest, ToastTone},
    screen::ScreenAction,
    sidebar::SidebarAction,
  },
  local_db::Workspace,
};

/// A keyboard shortcut the window handles (Dashboard's
/// `useKeyboardShortcut`s, the terminal pane's and the zoom keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
  /// Cmd+N.
  NewWorkspace,
  /// Ctrl+Shift+N off macOS, where File > New Window can't reach the window.
  NewWindow,
  /// Cmd+K.
  Palette,
  /// Cmd+I.
  AgentPrompt,
  /// Cmd+P.
  FilePicker,
  /// `?`.
  ToggleShortcuts,
  Escape,
  /// Cmd+J.
  ToggleTerminal,
  /// Cmd+Ctrl+J.
  MaximizeTerminal,
  /// Cmd+].
  NewAgent,
  /// Cmd+\.
  NewShell,
  ZoomIn,
  ZoomOut,
  /// The mouse's back button.
  Back,
  /// The mouse's forward button.
  Forward,
}

/// What a handler did: changed the model with these effects, or left the
/// action to `sidebar_actions` (a menu or drag) or to nobody.
pub type Handled = Option<Vec<Effect>>;

/// The session name an AI review's agent runs under.
const REVIEW_SESSION: &str = "AI Review";

fn done() -> Handled {
  Some(Vec::new())
}

fn with(effect: Effect) -> Handled {
  Some(vec![effect])
}

impl Model {
  /// A keyboard shortcut.
  pub fn shortcut(&mut self, shortcut: Shortcut, data: &Data) -> Vec<Effect> {
    // A confirmation takes every key until it is answered.
    if self.confirm.is_some() {
      return match shortcut {
        Shortcut::Escape => self.answer(false),
        _ => Vec::new(),
      };
    }
    let repo = self.has_repo();
    // One dialog at a time: Escape only reaches the one on top.
    let free = !self.dialogs.any_open();
    match shortcut {
      Shortcut::NewWorkspace if repo && free => self.new_workspaces(None),
      Shortcut::NewWindow => return vec![Effect::NewWindow],
      Shortcut::Palette if free => self.dialogs.palette = true,
      Shortcut::AgentPrompt if repo && free => self.open_agent_prompt(),
      Shortcut::FilePicker if repo && free => self.open_file_picker(String::new()),
      Shortcut::ToggleShortcuts if free || self.dialogs.shortcuts => {
        self.dialogs.shortcuts = !self.dialogs.shortcuts;
      }
      Shortcut::Escape => {
        self.dialogs.palette = false;
        self.dialogs.file_picker = false;
        self.dialogs.shortcuts = false;
        self.remote.setup = false;
      }
      Shortcut::ToggleTerminal if self.shows_terminal() => {
        self.terminal("toggleCollapse", json!({}));
      }
      Shortcut::MaximizeTerminal if self.shows_terminal() => {
        self.terminal("toggleMaximize", json!({}));
      }
      Shortcut::NewAgent if self.shows_terminal() => return self.new_agent(self.selected, data),
      Shortcut::NewShell if self.shows_terminal() => self.terminal("newShell", json!({})),
      Shortcut::ZoomIn => return vec![self.zoom(super::model::ZOOM_STEP as i32)],
      Shortcut::ZoomOut => return vec![self.zoom(-(super::model::ZOOM_STEP as i32))],
      Shortcut::Back if free => self.go(true),
      Shortcut::Forward if free => self.go(false),
      _ => {}
    }
    Vec::new()
  }

  /// The agent prompt dialog, on the open workspace (main from the
  /// repository's home), unless it is open already.
  fn open_agent_prompt(&mut self) {
    let workspace_id = self.selected;
    self
      .dialogs
      .agent_prompt
      .get_or_insert_with(|| super::model::AgentPrompt {
        workspace_id,
        ..Default::default()
      });
  }

  /// Whether the workspace view, and so the terminal pane, shows.
  fn shows_terminal(&self) -> bool {
    self.has_repo() && matches!(self.page, Page::Workspace)
  }

  /// `useGpuiSidebar`'s action handler.
  pub fn sidebar_action(&mut self, action: &SidebarAction, data: &Data) -> Handled {
    let repo = self.repo().to_string();
    let find = |id: Option<i64>| id.and_then(|id| self.workspace_in(&repo, id, data));
    match action {
      SidebarAction::SelectHome { repo_path } => {
        if *repo_path != repo {
          let missing = data
            .supporting()
            .iter()
            .any(|r| &r.path == repo_path && !r.exists);
          if !missing {
            self.select_repo_home(repo_path, data);
          }
        } else if !self.multi.is_empty() {
          self.clear_multi();
        } else {
          self.select_workspace(None, data);
        }
        done()
      }
      SidebarAction::SelectWorkspace { id, shift, toggle } => {
        let rows = sidebar::visible(data, &repo);
        let from = self.last_index.and_then(|i| rows.get(i)).map(|w| w.id);
        self.click_workspace(&rows, *id, *shift, *toggle, data);
        if *shift {
          // A range down WORKSPACES takes only the rows it lists.
          let listed = sidebar::listed(self, data, &repo);
          if listed.contains(id) {
            let keep = |w: &i64| *w == *id || Some(*w) == from || listed.contains(w);
            self.multi.retain(keep);
          }
        }
        done()
      }
      SidebarAction::SelectStack { id, descendants } => {
        let rows = sidebar::visible(data, &repo);
        if let Some(workspace) = rows.iter().find(|w| w.id == *id) {
          let stack: Vec<&Workspace> = if *descendants {
            std::iter::once(workspace)
              .chain(tree::descendants(&rows, &workspace.branch_name))
              .collect()
          } else {
            tree::entire_stack(&rows, &workspace.branch_name)
          };
          self.multi = stack.iter().map(|w| w.id).collect();
        }
        done()
      }
      SidebarAction::SelectAll => {
        let rows = sidebar::visible(data, &repo);
        self.select_all(&rows);
        done()
      }
      SidebarAction::ClearSelection => {
        if !self.multi.is_empty() {
          self.clear_multi();
        }
        done()
      }
      SidebarAction::OpenSettings => {
        self.open_settings();
        done()
      }
      SidebarAction::OpenCommandPalette => {
        self.dialogs.palette = true;
        done()
      }
      SidebarAction::OpenGithub => {
        self.open_github();
        done()
      }
      SidebarAction::OpenWorkspaces => {
        self.new_workspaces(None);
        done()
      }
      SidebarAction::AddRepository if self.has_repo() || self.empty_project.is_some() => {
        Some(vec![Effect::PickFolder(FolderPurpose::AddSupporting)])
      }
      SidebarAction::AddRepository => done(),
      SidebarAction::OpenProjectHome => {
        self.open_project_home();
        done()
      }
      SidebarAction::OpenLinear => {
        self.open_linear();
        done()
      }
      SidebarAction::Back => {
        self.go(true);
        done()
      }
      SidebarAction::Forward => {
        self.go(false);
        done()
      }
      SidebarAction::StartAgent { id } => {
        if id.is_some() && find(*id).is_none() {
          return done();
        }
        Some(self.new_agent(*id, data))
      }
      SidebarAction::OpenShell { id } => {
        let workspace = find(*id);
        if id.is_none() || workspace.is_some() {
          self.open_shell(workspace.as_ref());
        }
        done()
      }
      SidebarAction::Stack { id } => match (id, find(*id)) {
        (None, _) => {
          self.stack_home(data);
          done()
        }
        (Some(_), Some(workspace)) => {
          self.stack_on(&workspace);
          done()
        }
        _ => done(),
      },
      SidebarAction::DismissModal => done(),
      SidebarAction::ResizeSidebar { width } => with(self.resize_sidebar(Some(*width))),
      SidebarAction::ResetSidebarWidth => with(self.resize_sidebar(None)),
      SidebarAction::OpenRepoWorkspace { repo_path, id } => {
        if let Some(workspace) = self.workspace_in(repo_path, *id, data) {
          self.select_workspace(Some(&workspace), data);
        }
        done()
      }
      SidebarAction::ToggleRepo { repo_path } => with(self.toggle_repo(repo_path)),
      SidebarAction::OpenSession { id } => {
        let started = self.linked_repos(data).into_iter().find_map(|repo| {
          let session = data
            .sessions(&repo)
            .iter()
            .find(|s| pane_session_id(&repo, &self.main_repo, s.id) == *id)?;
          Some((session.workspace_id, repo))
        });
        if let Some((workspace, repo)) = started {
          match workspace.and_then(|w| self.workspace_in(&repo, w, data)) {
            Some(workspace) => self.select_workspace(Some(&workspace), data),
            None => self.select_repo_home(&repo, data),
          }
          self.active_session = Some(*id);
          // It may be active already, with a shell focused or the pane folded.
          self.terminal("focusSession", json!({ "sessionId": id }));
        }
        done()
      }
      SidebarAction::OpenUrl { url } => with(Effect::OpenUrl(url.clone())),
      SidebarAction::ToggleSession { id } => {
        if !self.collapsed_sessions.remove(id) {
          self.collapsed_sessions.insert(*id);
        }
        done()
      }
      // The menus, Bulk Archive and drags run in `sidebar_actions`.
      _ => None,
    }
  }

  /// A screen's or dialog's action (`ScreenAction`).
  pub fn screen_action(&mut self, action: &ScreenAction, data: &Data) -> Handled {
    match action {
      ScreenAction::Press { id } => match self.remote_press(id) {
        Some(effects) => Some(effects),
        None => self.press(id, data),
      },
      ScreenAction::Field { field, value } => match self.remote_field(field, value, data) {
        Some(effects) => Some(effects),
        None => self.field(field, value, data),
      },
      ScreenAction::OpenUrl { url } => with(Effect::OpenUrl(url.clone())),
      // The onboarding screen opens a local repository itself.
      ScreenAction::OpenRepo => with(Effect::PickFolder(FolderPurpose::OpenRepo)),
      ScreenAction::RecheckPrerequisites => done(),
      // A slider let go: the screens that have one save it themselves.
      ScreenAction::Commit { .. } => done(),
    }
  }

  fn press(&mut self, id: &str, data: &Data) -> Handled {
    let (name, arg) = id.split_once(':').unwrap_or((id, ""));
    match name {
      // The workspace view.
      "workspace.branchSwitcher" => self.dialogs.branch_switcher = true,
      "workspace.stack" => return Some(self.stack(data)),
      "workspace.merge" => self.open_merge_preview(),
      "code.filePicker" => self.open_file_picker(String::new()),
      "code.agentPrompt" => self.open_agent_prompt(),
      "fileBrowser.back" => self.view.file_browser = None,
      // The dialogs.
      "workspaceDialog.close" => self.dialogs.workspace_dialog = None,
      "renameWorkspace.close" => self.dialogs.rename = None,
      "openWorkspaces.close" => self.dialogs.open_workspaces = None,
      "workspaceDeletion.close" => self.dialogs.deletion = false,
      "saveProject.close" => self.dialogs.save_project = None,
      "projectHome.changes" | "projectHome.commits" => {
        self.page = Page::Workspace;
        let effects = self.sidebar_action(
          &SidebarAction::SelectHome {
            repo_path: arg.to_string(),
          },
          data,
        );
        self.view.tab = if name == "projectHome.changes" {
          Tab::Changes
        } else {
          Tab::Commits
        };
        return effects;
      }
      "projectHome.open" => {
        self.page = Page::Workspace;
        return self.sidebar_action(
          &SidebarAction::SelectHome {
            repo_path: arg.to_string(),
          },
          data,
        );
      }
      "projectContext.close" => {
        self.dialogs.project_context = false;
        return with(Effect::Refresh { revision: false });
      }
      "saveProject.saved" => {
        self.dialogs.save_project = None;
        return with(Effect::Refresh { revision: false });
      }
      "changeMove.done" => {
        self.dialogs.change_move = None;
        self.view.changes_revision += 1;
        return with(Effect::Refresh { revision: true });
      }
      "changeMove.cancel" => self.dialogs.change_move = None,
      "agentPrompt.close" => self.dialogs.agent_prompt = None,
      "promptHistory.close" => self.dialogs.prompt_history = None,
      "stash.close" => self.dialogs.stash = false,
      "filePicker.close" => self.dialogs.file_picker = false,
      // Pages.
      "settings.close" => self.close_settings(),
      "skills.installRequest.close" => self.skill_install = None,
      // An upsell, such as Linear's Pro error: billing is on Account.
      "account.manage" => {
        self.dialogs.open_workspaces = None;
        self.open_settings();
        if let Page::Settings { tab } = &mut self.page {
          *tab = "account".into();
        }
      }
      "linear.openSettings" => {
        self.open_settings();
        if let Page::Settings { tab } = &mut self.page {
          *tab = "integrations".into();
        }
      }
      "mergePreview.cancel" => self.page = Page::Workspace,
      "mergePreview.merged" => {
        self.page = Page::Workspace;
        self.return_home();
        return with(Effect::Refresh { revision: true });
      }
      "prReview.close" | "prReview.submitted" => {
        if let Page::Github(github) = &mut self.page {
          let number = github.review.take();
          github.tab = GithubTab::Prs;
          github.selected = number.or(github.selected);
          github.creating = false;
          if name == "prReview.submitted" {
            github.reload += 1;
          }
        }
      }
      name if name.starts_with("github.") => return self.github_press(name, arg, data),
      _ => return None,
    }
    done()
  }

  /// `useGpuiGithubScreen`'s presses, which navigate within the view.
  fn github_press(&mut self, name: &str, arg: &str, data: &Data) -> Handled {
    let repo = match &self.page {
      Page::Github(github) => self.github_repo(github, data),
      _ => self.repo().to_string(),
    };
    let repos = self.project_repos(data);
    let number = arg.parse::<i64>().ok();
    match name {
      "github.openWorkspace" | "github.openLogs" => {
        let Some(id) = number else { return done() };
        let logs = name == "github.openLogs" && data.flags.logs;
        return Some(self.select_when_listed(
          PendingSelect {
            repo_path: repo,
            id,
            page: true,
            logs,
          },
          data,
        ));
      }
      _ => {}
    }
    let Page::Github(github) = &mut self.page else {
      return done();
    };
    let number = arg.parse::<u64>().ok();
    match name {
      "github.tab" => {
        github.tab = match arg {
          "issues" => GithubTab::Issues,
          "prs" => GithubTab::Prs,
          // Any other tab name is ignored.
          _ => return done(),
        };
        github.filter = "open".into();
        github.selected = None;
        github.creating = false;
      }
      "github.filter" => {
        github.filter = arg.into();
        github.selected = None;
        github.creating = false;
      }
      "github.select" | "github.created" => {
        github.selected = number;
        github.creating = false;
      }
      "github.new" => {
        github.selected = None;
        github.creating = true;
      }
      "github.close" => {
        github.selected = None;
        github.creating = false;
      }
      "github.review" => github.review = number,
      "github.repo" => {
        if !repos.iter().any(|r| r == arg) {
          return done();
        }
        github.repo = Some(arg.into());
        github.selected = None;
        github.creating = false;
      }
      _ => return None,
    }
    done()
  }

  fn field(&mut self, field: &str, value: &Value, data: &Data) -> Handled {
    let repo = self.repo().to_string();
    match field {
      "workspace.tab" => {
        if let Some(tab) = value.as_str().and_then(Tab::parse) {
          self.view.tab = tab;
        }
      }
      "workspace.tabHome" => {
        if let Some(tab) = value.as_str().and_then(Tab::parse) {
          self.view.tab = tab;
          match tab {
            Tab::Overview => self.view.file_browser = None,
            Tab::Commits => self.view.scroll_to_commit = None,
            _ => {}
          }
        }
      }
      "workspace.openLogs" => {
        if let Some(source) = value.as_str().filter(|_| data.flags.logs) {
          self.open_logs(source);
        }
      }
      "workspace.viewFullPrompt" => {
        if let Some(id) = value.as_i64() {
          self.view_full_prompt(id);
        }
      }
      "workspace.contentHeight" | "changes.files" | "changes.subView" => {}
      "code.open" => {
        let name = value["name"].as_str().unwrap_or_default();
        let directory = value["isDirectory"].as_bool().unwrap_or(false);
        let dir = self.working_directory(data);
        self.open_entry(&dir, name, directory);
      }
      "code.commit" => {
        self.view.scroll_to_commit = value.as_str().map(str::to_string);
        self.view.tab = Tab::Commits;
      }
      "code.stack" => {
        if let Ok(workspace) = serde_json::from_value::<Workspace>(value.clone()) {
          self.select_workspace(Some(&workspace), data);
        }
      }
      // The backend reports the session it started (`AgentSessionStarted`).
      "code.sessionCreated" => {}
      "commits.scrolled" => self.view.scroll_to_commit = None,
      "commits.moveToNew" | "commits.moveToExisting" => {
        let workspace = self.selected_workspace(data).cloned();
        let mut defaults = self.dialog_from(workspace.as_ref());
        defaults["preSelectedCommits"] = json!([value["change_id"]]);
        defaults["activeTab"] = "commits".into();
        let first = value["description"]
          .as_str()
          .and_then(|d| d.lines().next())
          .filter(|line| !line.is_empty());
        if let (Some(first), "commits.moveToNew") = (first, field) {
          defaults["description"] = first.into();
        }
        self.open_workspace_dialog(defaults);
      }
      "commits.stashed" => self.dialogs.stash = true,
      "changes.moveFiles" => {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
        let files: Vec<String> = serde_json::from_value(value["files"].clone()).unwrap_or_default();
        let (source, destination) = (text("sourceBranch"), text("destinationBranch"));
        if !files.is_empty() && source != destination {
          self.dialogs.change_move = Some(ChangeMove {
            files,
            source_branch: source,
            destination_branch: destination,
            destination_label: text("destinationLabel"),
          });
        }
      }
      "changes.moveToNew" => {
        let workspace = self.selected_workspace(data).cloned();
        let mut defaults = self.dialog_from(workspace.as_ref());
        defaults["preSelectedFiles"] = value.clone();
        defaults["activeTab"] = "changes".into();
        self.open_workspace_dialog(defaults);
      }
      "changes.showCommitted" => self.view.show_committed = value.as_bool().unwrap_or(true),
      field if field.starts_with("terminal.") => return self.terminal_field(field, value, data),
      // The dialogs.
      "openWorkspaces.opened" => {
        self.dialogs.open_workspaces = None;
        let (Some(repo_path), Some(id)) = (value["repoPath"].as_str(), value["id"].as_i64()) else {
          return done();
        };
        return Some(self.select_when_listed(
          PendingSelect {
            repo_path: repo_path.to_string(),
            id,
            page: false,
            logs: false,
          },
          data,
        ));
      }
      "workspaceDialog.created" => {
        self.dialogs.workspace_dialog = None;
        let Some(id) = value.as_i64() else {
          return done();
        };
        return Some(self.select_when_listed(
          PendingSelect {
            repo_path: repo,
            id,
            page: false,
            logs: false,
          },
          data,
        ));
      }
      "promptHistory.run" => {
        let prompt = value["prompt"].as_str().unwrap_or_default().to_string();
        self.run_prompt(prompt, value["workspaceId"].as_i64());
      }
      "stash.applyToNew" => self.apply_stash_to_new(value, data),
      "filePicker.select" => {
        self.dialogs.file_picker = false;
        let repo = value["repoPath"].as_str().unwrap_or_default();
        if !repo.is_empty() && repo != self.repo() {
          self.select_repo_home(repo, data);
        }
        if let Some(path) = value["path"].as_str() {
          self.open_file_in(path, data);
        }
      }
      // Pages.
      "settings.tab" => {
        if let (Page::Settings { tab }, Some(value)) = (&mut self.page, value.as_str()) {
          *tab = value.to_string();
        }
      }
      "github.startPrompt" => self.start_prompt_from_issue(json!({
        "source": "github",
        "id": value["number"].to_string(),
        "key": format!("#{}", value["number"]),
        "url": value["url"],
        "title": value["title"],
        "includeSubItems": false,
        "subItemIds": [],
      })),
      "linear.kickoff" => self.start_prompt_from_issue(json!({
        "source": "linear",
        "id": value["id"],
        "key": value["identifier"],
        "url": value["url"],
        "title": value["title"],
        "includeSubItems": value["includeSubissues"].as_bool().unwrap_or(false),
        "subItemIds": value.get("sub_issue_ids").cloned().unwrap_or_else(|| json!([])),
      })),
      // Customizing a skill edits its copy in the home repository.
      "skills.startAgent" => {
        self.page = Page::Workspace;
        return with(Effect::StartAgent {
          repo_path: repo,
          workspace_id: None,
          agent: None,
          profile: None,
          prompt: value["prompt"].as_str().map(str::to_string),
          mode: None,
          name: Some("Customize skill".into()),
          select: true,
        });
      }
      "reviewPrompt.tune" => {
        self.page = Page::Workspace;
        return with(Effect::StartAgent {
          repo_path: repo,
          workspace_id: None,
          agent: None,
          profile: None,
          prompt: value["prompt"].as_str().map(str::to_string),
          mode: Some("plan".into()),
          name: Some("Tune review prompt".into()),
          select: true,
        });
      }
      // A review of text not tied to a workspace runs in the home repository.
      "linear.startReview" | "prReview.startAgentReview" => {
        return with(Effect::StartAgent {
          repo_path: repo,
          workspace_id: None,
          agent: value["agent"].as_str().map(str::to_string),
          profile: None,
          prompt: value["prompt"].as_str().map(str::to_string),
          mode: Some("acceptEdits".into()),
          name: Some("AI Review".into()),
          // The user stays put: the terminal pane shows the agent on every screen.
          select: false,
        });
      }
      _ => return None,
    }
    done()
  }

  /// `ReviewDone` for each AI Review agent whose turn just ended, for the
  /// workspace it reviews.
  fn reviews_done(&self, previous: &[TerminalSummary], data: &Data) -> Vec<Effect> {
    self
      .terminals
      .iter()
      .filter(|t| t.agent && !t.streaming && t.name.as_deref() == Some(REVIEW_SESSION))
      .filter(|t| {
        previous
          .iter()
          .any(|p| p.id.is_some() && p.id == t.id && p.streaming)
      })
      .filter_map(|t| {
        let (repo, branch) = (t.repo_path.as_deref()?, t.branch.as_deref()?);
        let workspace = data
          .workspaces(repo)
          .iter()
          .find(|w| w.branch_name == branch)?;
        Some(Effect::ReviewDone {
          repo_path: repo.to_string(),
          workspace_id: workspace.id,
          branch: branch.to_string(),
        })
      })
      .collect()
  }

  /// The selected workspace's checkout, else the repository's.
  fn working_directory(&self, data: &Data) -> String {
    self
      .selected_workspace(data)
      .map(super::model::full_path)
      .unwrap_or_else(|| self.repo().to_string())
  }

  /// Cmd+P's pick, relative to the checkout it searched.
  fn open_file_in(&mut self, path: &str, data: &Data) {
    let dir = self.working_directory(data);
    self.view.tab = Tab::Overview;
    let full = if path.starts_with('/') {
      path.to_string()
    } else {
      format!("{}/{path}", dir.trim_end_matches('/'))
    };
    self.open_file(&full);
  }

  /// A workspace dialog's defaults from the workspace on screen.
  fn dialog_from(&self, workspace: Option<&Workspace>) -> Value {
    match workspace {
      Some(workspace) => json!({
        "targetBranch": workspace.branch_name,
        "source": workspace_source(workspace),
      }),
      None => json!({"source": {"kind": "home"}}),
    }
  }

  /// The repositories the terminal pane's sessions belong to: the main
  /// one, then the supporting ones (`linkedRepoSessions`).
  pub(super) fn linked_repos(&self, data: &Data) -> Vec<String> {
    if !self.has_repo() {
      return Vec::new();
    }
    std::iter::once(self.main_repo.clone())
      .chain(
        data
          .supporting()
          .iter()
          .filter(|r| r.exists)
          .map(|r| r.path.clone()),
      )
      .collect()
  }

  /// `handleGpuiTerminalField`.
  fn terminal_field(&mut self, field: &str, value: &Value, data: &Data) -> Handled {
    match field {
      // Focus alone never switches workspace: only a header label (`terminal.navigate`) does.
      "terminal.activeSession" => self.active_session = value.as_i64(),
      "terminal.closeSession" => {
        if value.as_i64().is_some() && value.as_i64() == self.active_session {
          self.active_session = None;
        }
      }
      "terminal.newAgent" => {
        // A path, or `{dir, agent, profile, mode}` for an agent like the focused one.
        let text = |key: &str| value[key].as_str().map(str::to_string);
        let (agent, profile, mode) = (text("agent"), text("profile"), text("mode"));
        let Some(dir) = value
          .as_str()
          .or(value["dir"].as_str())
          .filter(|d| !d.is_empty())
        else {
          return Some(self.new_agent(self.selected, data));
        };
        if self.is_remote() {
          let workspace = data
            .workspaces(self.repo())
            .iter()
            .find(|w| super::model::full_path(w) == dir)
            .map(|w| w.id);
          return Some(self.start_remote_agent(workspace, data));
        }
        let workspace = self.linked_repos(data).iter().find_map(|repo| {
          data
            .workspaces(repo)
            .iter()
            .find(|w| super::model::full_path(w) == dir)
            .cloned()
        });
        return match workspace {
          Some(workspace) if workspace.repo_path != self.repo() => with(Effect::StartAgent {
            repo_path: workspace.repo_path.clone(),
            workspace_id: Some(workspace.id),
            agent,
            profile,
            prompt: None,
            mode,
            name: None,
            select: true,
          }),
          workspace => {
            let mut start = self.start_agent(workspace.map(|w| w.id), data);
            if let Effect::StartAgent {
              agent: a,
              profile: p,
              mode: m,
              ..
            } = &mut start
            {
              (*a, *p, *m) = (agent, profile, mode);
            }
            with(start)
          }
        };
      }
      "terminal.navigate" => {
        let key = value["key"].as_str().unwrap_or_default();
        if value["isMainRepo"].as_bool().unwrap_or(false) {
          if self.linked_repos(data).iter().any(|r| r == key) {
            self.select_repo_home(key, data);
          } else {
            self.select_workspace(None, data);
          }
        } else {
          let workspace = self.linked_repos(data).iter().find_map(|repo| {
            data
              .workspaces(repo)
              .iter()
              .find(|w| w.workspace_path == key || super::model::full_path(w) == key)
              .cloned()
          });
          if let Some(workspace) = workspace {
            self.select_workspace(Some(&workspace), data);
            if value["tab"] == "changes" {
              self.view.tab = Tab::Changes;
            }
          }
        }
      }
      "terminal.summaries" => {
        let streaming = |terminals: &[TerminalSummary]| {
          terminals.iter().filter(|t| t.agent && t.streaming).count()
        };
        let was = streaming(&self.terminals);
        let previous = std::mem::take(&mut self.terminals);
        self.terminals = value
          .as_array()
          .map(|list| {
            list
              .iter()
              .map(|s| TerminalSummary {
                id: s["id"].as_str().map(str::to_string),
                name: s["name"].as_str().map(str::to_string),
                agent: s["kind"] == "agent",
                branch: s["branchName"].as_str().map(str::to_string),
                repo_path: s["repoPath"].as_str().map(str::to_string),
                streaming: s["isStreaming"].as_bool().unwrap_or(false),
              })
              .collect()
          })
          .unwrap_or_default();
        // A finished turn may have rewritten history, so tab counts and the Changes tab read again.
        if streaming(&self.terminals) < was {
          self.view.changes_revision += 1;
        }
        let effects = self.reviews_done(&previous, data);
        if !effects.is_empty() {
          return Some(effects);
        }
      }
      "terminal.dismissAsset" => {
        if let Some(id) = value.as_str() {
          return with(Effect::DismissSendAsset(id.to_string()));
        }
      }
      // The app's shortcuts, pressed while the terminal has focus.
      "terminal.shortcut" => {
        let shortcut = match value.as_str() {
          Some("k") => Shortcut::Palette,
          Some("n") => Shortcut::NewWorkspace,
          Some("p") => Shortcut::FilePicker,
          _ => return done(),
        };
        return Some(self.shortcut(shortcut, data));
      }
      _ => return None,
    }
    done()
  }

  /// `handleCreateSessionFromSidebar`: an agent session, on the host for a
  /// remote repository.
  fn new_agent(&mut self, workspace_id: Option<i64>, data: &Data) -> Vec<Effect> {
    if self.is_remote() {
      return self.start_remote_agent(workspace_id, data);
    }
    vec![self.start_agent(workspace_id, data)]
  }

  /// `useGpuiOverlays`' action handler.
  pub fn overlay_action(&mut self, action: &ScreenAction, data: &Data) -> Handled {
    match action {
      ScreenAction::Press { id } if id == "overlay.commandPalette" => {
        self.dialogs.palette = true;
        done()
      }
      ScreenAction::Press { id } if id == "overlay.close" => {
        self.close_top_overlay();
        done()
      }
      ScreenAction::Press { id } => {
        let command = id.strip_prefix("palette.")?;
        let effects = self.palette_command(command, data)?;
        self.dialogs.palette = false;
        Some(effects)
      }
      ScreenAction::Field { field, value } => match field.as_str() {
        "palette.navigate" => {
          self.dialogs.palette = false;
          match value.as_str().filter(|url| !url.is_empty()) {
            Some(url) => with(Effect::OpenUrl(url.to_string())),
            None => done(),
          }
        }
        "palette.goToFile" => {
          self.dialogs.palette = false;
          self.open_file_picker(value.as_str().unwrap_or_default().to_string());
          done()
        }
        "branchSwitcher.openWorkspace" => {
          let repo = self.repo().to_string();
          if let Some(workspace) = value
            .as_i64()
            .and_then(|id| self.workspace_in(&repo, id, data))
          {
            self.set_selected(Some(workspace.id));
          }
          self.dialogs.branch_switcher = false;
          done()
        }
        "workspacePicker.select" => {
          let repo = self.repo().to_string();
          if let Some(workspace) = value
            .as_i64()
            .and_then(|id| self.workspace_in(&repo, id, data))
          {
            self.set_selected(Some(workspace.id));
          }
          self.dialogs.workspace_picker = false;
          done()
        }
        "branchSwitcher.changed" => {
          self.dialogs.branch_switcher = false;
          self.view.changes_revision += 1;
          with(Effect::Refresh { revision: true })
        }
        _ => None,
      },
      _ => None,
    }
  }

  /// Opens the file picker searching for `query`.
  fn open_file_picker(&mut self, query: String) {
    self.dialogs.file_picker = true;
    self.dialogs.file_query = query;
  }

  fn close_top_overlay(&mut self) {
    match snapshots::top_overlay(self) {
      Some(snapshots::Top::WorkspacePicker) => self.dialogs.workspace_picker = false,
      Some(snapshots::Top::Shortcuts) => self.dialogs.shortcuts = false,
      Some(snapshots::Top::BranchSwitcher) => self.dialogs.branch_switcher = false,
      Some(snapshots::Top::Palette) => self.dialogs.palette = false,
      None => {}
    }
  }

  /// Dashboard's `paletteCommands`, by `CommandPalette` item id.
  fn palette_command(&mut self, command: &str, data: &Data) -> Handled {
    let effects = match command {
      "dashboard" => {
        self.return_home();
        Vec::new()
      }
      "settings" => {
        self.open_settings();
        Vec::new()
      }
      "open-repository" => vec![Effect::PickFolder(FolderPurpose::OpenRepo)],
      "open-repository-new-window" => vec![Effect::PickFolder(FolderPurpose::OpenInNewWindow)],
      "switch-branch" => {
        self.dialogs.branch_switcher = true;
        Vec::new()
      }
      "search-files" => {
        self.open_file_picker(String::new());
        Vec::new()
      }
      "go-to-workspace" => {
        self.dialogs.workspace_picker = true;
        Vec::new()
      }
      "create-workspace" => self.stack(data),
      "delete-workspace" => {
        self.dialogs.deletion = true;
        Vec::new()
      }
      "start-agent-with-prompt" => {
        self.open_agent_prompt();
        Vec::new()
      }
      "start-agent-terminal" => self.new_agent(self.selected, data),
      "open-prompt-history" => {
        self.dialogs.prompt_history = Some(None);
        Vec::new()
      }
      "open-stash" => {
        self.dialogs.stash = true;
        Vec::new()
      }
      "toggle-terminal" => {
        self.terminal("toggleCollapse", json!({}));
        Vec::new()
      }
      "maximize-terminal" => {
        self.terminal("toggleMaximize", json!({}));
        Vec::new()
      }
      "new-shell-terminal" => {
        self.terminal("newShell", json!({}));
        Vec::new()
      }
      _ => return None,
    };
    Some(effects)
  }

  /// What a screen reported changing (`useGpuiNativeEvents`), so the
  /// window reads again and follows it.
  pub fn native_event(&mut self, event: &NativeEvent, data: &Data) -> Vec<Effect> {
    match event {
      NativeEvent::RepoOpened { path } => {
        let mut effects = self.open_repo(path);
        effects.push(Effect::ReadPrefs);
        effects
      }
      NativeEvent::SettingsChanged => vec![Effect::ReadPrefs, Effect::Refresh { revision: true }],
      NativeEvent::RepoSettingsChanged { .. } | NativeEvent::WorkspaceChanged { .. } => {
        vec![Effect::Refresh { revision: true }]
      }
      NativeEvent::AgentSessionStarted {
        session,
        pane_session_id,
        select,
      } => {
        self.active_session = Some(*pane_session_id);
        if *select {
          self.page = Page::Workspace;
          self.activate_repo(&session.repo_path, data);
          match session.workspace_id {
            Some(id) => {
              let pending = PendingSelect {
                repo_path: session.repo_path.clone(),
                id,
                page: true,
                logs: false,
              };
              return self.select_when_listed(pending, data);
            }
            None => self.set_selected(None),
          }
        }
        vec![Effect::Refresh { revision: true }]
      }
      NativeEvent::WorkspacesRemoving { repo_path, ids } => {
        self.leave_removed(repo_path, ids, data);
        Vec::new()
      }
      NativeEvent::WorkspacesRemoved { repo_path, ids } => {
        self.leave_removed(repo_path, ids, data);
        vec![Effect::Refresh { revision: true }]
      }
      NativeEvent::WorkspacesRestored { .. } => vec![Effect::Refresh { revision: true }],
      NativeEvent::Open { what } => self.open_request(what, data),
      NativeEvent::RemoteMutation { status, reason } => {
        self.remote_mutation(status, reason.as_deref())
      }
      NativeEvent::RemoteCutoff {
        endpoint_id,
        reason,
      } => {
        self
          .remote
          .cutoffs
          .insert(endpoint_id.clone(), reason.clone());
        Vec::new()
      }
      NativeEvent::RemoteReachability {
        endpoint_id,
        reachable: false,
      } => {
        self.remote.unreachable.insert(endpoint_id.clone());
        Vec::new()
      }
      NativeEvent::RemoteReachability {
        endpoint_id,
        reachable: true,
      } => {
        if self.remote.unreachable.remove(endpoint_id) {
          // Back online: what failed meanwhile reads again.
          vec![Effect::Refresh { revision: true }]
        } else {
          Vec::new()
        }
      }
      NativeEvent::Toast { .. } | NativeEvent::ToastProgress { .. } => Vec::new(),
    }
  }

  /// `openGpuiRequest`: what a GPUI menu or button asks to open.
  fn open_request(&mut self, what: &OpenRequest, data: &Data) -> Vec<Effect> {
    match what {
      OpenRequest::BranchSwitcher { repo_path } => {
        self.activate_repo(repo_path, data);
        self.dialogs.branch_switcher = true;
      }
      OpenRequest::AddRepository if self.has_repo() || self.empty_project.is_some() => {
        return vec![Effect::PickFolder(FolderPurpose::AddSupporting)]
      }
      OpenRequest::AddRepository => {}
      OpenRequest::RepoSettings { repo_path } => {
        self.activate_repo(repo_path, data);
        self.set_selected(None);
        self.open_settings();
      }
      OpenRequest::LocateRepo { repo_path } => {
        return vec![Effect::PickFolder(FolderPurpose::LocateSupporting(
          repo_path.clone(),
        ))]
      }
      OpenRequest::RemoveRepo { repo_path } => {
        let running = self
          .terminals
          .iter()
          .filter(|t| t.streaming && t.repo_path.as_deref() == Some(repo_path.as_str()))
          .count();
        self.ask(Confirm::remove_supporting(repo_path, running))
      }
      OpenRequest::RenameWorkspace {
        repo_path,
        workspace_id,
      } => {
        if let Some(workspace) = self.workspace_in(repo_path, *workspace_id, data) {
          self.dialogs.rename = Some((repo_path.clone(), workspace.id, workspace.branch_name));
        }
      }
      OpenRequest::PrReview { number, state } => self.open_github_pr(*number, state),
      OpenRequest::SaveProject { closing } if self.has_repo() => {
        self.dialogs.save_project = Some(*closing)
      }
      OpenRequest::SaveProject { .. } => {}
      OpenRequest::ProjectContext if self.has_repo() && data.project().is_some() => {
        self.dialogs.project_context = true
      }
      OpenRequest::ProjectContext => {}
      OpenRequest::WorkspaceChanges {
        repo_path,
        workspace_id,
      } => {
        if let Some(workspace) = self.workspace_in(repo_path, *workspace_id, data) {
          self.select_workspace(Some(&workspace), data);
          self.view.tab = Tab::Changes;
        }
      }
    }
    Vec::new()
  }

  /// A menu bar item (`lib.rs`'s menu events).
  pub fn menu(&mut self, item: Menu, data: &Data) -> Vec<Effect> {
    match item {
      Menu::Dashboard => self.return_home(),
      Menu::Settings => self.open_settings(),
      Menu::AddRepository if self.has_repo() || self.empty_project.is_some() => {
        return vec![Effect::PickFolder(FolderPurpose::AddSupporting)]
      }
      Menu::AddRepository => {}
      Menu::OpenSsh => self.open_remote_setup(),
      // With no repository there is no Logs tab: show the log folder.
      Menu::ViewLogs if !self.has_repo() || !data.flags.logs => return vec![Effect::OpenLogDir],
      Menu::ViewLogs => {
        self.page = Page::Workspace;
        self.open_logs("system");
      }
      Menu::FactoryReset => self.ask(Confirm::factory_reset()),
      Menu::ForceRebase => {
        let Some(workspace) = self.selected_workspace(data).cloned() else {
          return vec![Effect::Toast {
            tone: ToastTone::Warning,
            title: "No workspace selected".into(),
            description: "Select a workspace first, then force rebase.".into(),
          }];
        };
        let branch = workspace
          .target_branch
          .clone()
          .filter(|b| !b.is_empty())
          .unwrap_or_else(|| self.default_branch(data));
        return vec![Effect::ForceRebase {
          repo_path: self.repo().to_string(),
          workspace_id: workspace.id,
          branch,
        }];
      }
      Menu::OpenInNewWindowInvalid => return vec![model::not_a_repository()],
    }
    Vec::new()
  }
}

/// The menu bar items a window handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
  Dashboard,
  Settings,
  AddRepository,
  OpenSsh,
  ViewLogs,
  FactoryReset,
  ForceRebase,
  OpenInNewWindowInvalid,
}

#[cfg(test)]
mod tests {
  use std::collections::HashMap;

  use super::{
    super::{
      data::RepoRead,
      model::{Dialogs, FileBrowser},
      tree::tests::workspace,
    },
    *,
  };
  use crate::local_db::Session;

  fn data() -> Data {
    let mut data = Data::default();
    data.apply(
      "/repo",
      RepoRead {
        workspaces: Some(vec![
          workspace(1, "a", Some("main")),
          workspace(2, "b", Some("a")),
          workspace(3, "c", Some("b")),
          workspace(4, "x", Some("main")),
        ]),
        has_changes: Some(HashMap::new()),
        ..RepoRead::default()
      },
    );
    data
  }

  fn model() -> Model {
    Model::new(Some("/repo".into()))
  }

  fn press(id: &str) -> ScreenAction {
    ScreenAction::Press { id: id.into() }
  }

  fn field(name: &str, value: Value) -> ScreenAction {
    ScreenAction::Field {
      field: name.into(),
      value,
    }
  }

  #[test]
  fn the_sidebar_adds_a_repository_to_an_empty_project() {
    let (mut model, data) = (Model::new(None), Data::default());
    assert_eq!(
      model.sidebar_action(&SidebarAction::AddRepository, &data),
      Some(vec![])
    );
    model.show_empty_project("Checkout".into());
    assert_eq!(
      model.sidebar_action(&SidebarAction::AddRepository, &data),
      Some(vec![Effect::PickFolder(FolderPurpose::AddSupporting)])
    );
  }

  #[test]
  fn selects_workspaces_and_ranges_from_the_sidebar() {
    let (mut model, data) = (model(), data());
    let click = |id, shift, toggle| SidebarAction::SelectWorkspace { id, shift, toggle };
    model.sidebar_action(&click(2, false, false), &data);
    assert_eq!(model.selected, Some(2));
    assert!(model.multi.is_empty());
    model.sidebar_action(&click(3, false, true), &data);
    assert_eq!(
      model.multi.iter().copied().collect::<Vec<_>>(),
      [2, 3],
      "the open workspace joins the selection"
    );
    model.sidebar_action(&click(2, true, false), &data);
    assert_eq!(model.multi.len(), 2, "a range from the last click");
    model.sidebar_action(&SidebarAction::ClearSelection, &data);
    assert!(model.multi.is_empty());
    model.sidebar_action(
      &SidebarAction::SelectStack {
        id: 2,
        descendants: false,
      },
      &data,
    );
    assert_eq!(model.multi.iter().copied().collect::<Vec<_>>(), [1, 2, 3]);
    model.sidebar_action(
      &SidebarAction::SelectHome {
        repo_path: "/repo".into(),
      },
      &data,
    );
    assert!(model.multi.is_empty(), "home first drops the selection");
    assert_eq!(model.selected, Some(2));
    model.sidebar_action(
      &SidebarAction::SelectHome {
        repo_path: "/repo".into(),
      },
      &data,
    );
    assert_eq!(model.selected, None);
  }

  fn multi(model: &Model) -> Vec<i64> {
    model.multi.iter().copied().collect()
  }

  #[test]
  fn select_all_grows_from_the_stack_to_the_repository() {
    let (mut model, data) = (model(), data());
    let open = SidebarAction::SelectWorkspace {
      id: 2,
      shift: false,
      toggle: false,
    };
    model.sidebar_action(&open, &data);
    model.sidebar_action(&SidebarAction::SelectAll, &data);
    assert_eq!(multi(&model), [1, 2, 3], "the open workspace's stack first");
    model.sidebar_action(&SidebarAction::SelectAll, &data);
    assert_eq!(multi(&model), [1, 2, 3, 4], "then the whole repository");
  }

  #[test]
  fn select_all_off_a_stack_takes_the_repository() {
    let (mut model, data) = (model(), data());
    let open = SidebarAction::SelectWorkspace {
      id: 4,
      shift: false,
      toggle: false,
    };
    model.sidebar_action(&open, &data);
    model.sidebar_action(&SidebarAction::SelectAll, &data);
    assert_eq!(multi(&model), [1, 2, 3, 4]);
  }

  #[test]
  fn select_all_from_the_home_row_takes_the_repository() {
    let (mut model, data) = (model(), data());
    model.sidebar_action(&SidebarAction::SelectAll, &data);
    assert_eq!(multi(&model), [1, 2, 3, 4]);
  }

  #[test]
  fn save_project_request_opens_the_dialog_and_saving_rereads() {
    let (mut model, data) = (model(), data());
    model.native_event(
      &NativeEvent::Open {
        what: OpenRequest::SaveProject { closing: true },
      },
      &data,
    );
    assert_eq!(model.dialogs.save_project, Some(true));
    let effects = model.screen_action(&press("saveProject.saved"), &data);
    assert_eq!(model.dialogs.save_project, None);
    assert!(format!("{effects:?}").contains("Refresh"));
  }

  #[test]
  fn double_clicking_a_tab_returns_it_to_its_base_page() {
    let (mut model, data) = (model(), data());
    model.view.file_browser = Some(FileBrowser {
      selected_file: Some("a.rs".into()),
      expanded_dir: None,
    });
    model.view.scroll_to_commit = Some("zz".into());
    model.screen_action(&field("workspace.tabHome", json!("overview")), &data);
    assert_eq!(model.view.tab, Tab::Overview);
    assert_eq!(model.view.file_browser, None);
    model.screen_action(&field("workspace.tabHome", json!("commits")), &data);
    assert_eq!(model.view.tab, Tab::Commits);
    assert_eq!(model.view.scroll_to_commit, None);
  }

  #[test]
  fn project_home_opens_and_a_card_opens_its_repository() {
    let (mut model, data) = (model(), data());
    model.sidebar_action(&SidebarAction::OpenProjectHome, &data);
    assert_eq!(model.page, Page::ProjectHome);
    model.screen_action(&press("projectHome.open:/repo"), &data);
    assert_eq!(model.page, Page::Workspace);
    assert_eq!(model.selected, None, "the repository's home");
    model.open_project_home();
    model.screen_action(&press("projectHome.commits:/repo"), &data);
    assert_eq!(model.view.tab, Tab::Commits);
    model.open_project_home();
    model.screen_action(&press("projectHome.changes:/repo"), &data);
    assert_eq!(model.view.tab, Tab::Changes);
  }

  #[test]
  fn project_instructions_need_a_saved_project() {
    let (mut model, data) = (model(), data());
    model.native_event(
      &NativeEvent::Open {
        what: OpenRequest::ProjectContext,
      },
      &data,
    );
    assert!(!model.dialogs.project_context, "unsaved: nothing to edit");
  }

  #[test]
  fn save_project_cancel_closes_the_dialog() {
    let (mut model, data) = (model(), data());
    model.dialogs.save_project = Some(false);
    model.screen_action(&press("saveProject.close"), &data);
    assert_eq!(model.dialogs.save_project, None);
  }

  #[test]
  fn leaves_menus_and_drags_to_their_own_handlers() {
    let (mut model, data) = (model(), data());
    assert_eq!(
      model.sidebar_action(&SidebarAction::ProjectMenu, &data),
      None
    );
  }

  #[test]
  fn settings_return_to_the_page_before() {
    let (mut model, data) = (model(), data());
    model.sidebar_action(&SidebarAction::OpenGithub, &data);
    model.sidebar_action(&SidebarAction::OpenSettings, &data);
    model.screen_action(&field("settings.tab", "application".into()), &data);
    assert_eq!(
      model.page,
      Page::Settings {
        tab: "application".into()
      }
    );
    model.screen_action(&press("settings.close"), &data);
    assert!(matches!(model.page, Page::Github(_)));
  }

  #[test]
  fn manage_account_opens_the_account_settings() {
    let (mut model, data) = (model(), data());
    model.dialogs.open_workspaces = Some(None);
    model.screen_action(&press("account.manage"), &data);
    assert!(model.dialogs.open_workspaces.is_none());
    assert_eq!(
      model.page,
      Page::Settings {
        tab: "account".into()
      }
    );
  }

  #[test]
  fn linear_opens_the_integrations_settings() {
    let (mut model, data) = (model(), data());
    model.sidebar_action(&SidebarAction::OpenLinear, &data);
    model.screen_action(&press("linear.openSettings"), &data);
    assert_eq!(
      model.page,
      Page::Settings {
        tab: "integrations".into()
      }
    );
    model.screen_action(&press("settings.close"), &data);
    assert!(matches!(model.page, Page::Linear));
  }

  #[test]
  fn skill_link_opens_the_skills_tab_until_answered() {
    let (mut model, data) = (model(), data());
    model.sidebar_action(&SidebarAction::OpenGithub, &data);
    model.open_skill_install("anthropic/pdf".into());
    assert_eq!(
      model.page,
      Page::Settings {
        tab: "skills".into()
      }
    );
    assert_eq!(model.skill_install.as_deref(), Some("anthropic/pdf"));
    model.screen_action(&press("skills.installRequest.close"), &data);
    assert_eq!(model.skill_install, None);
    model.screen_action(&press("settings.close"), &data);
    assert!(matches!(model.page, Page::Github(_)));
  }

  #[test]
  fn skill_customize_starts_an_agent_in_the_home_repository() {
    let (mut model, data) = (model(), data());
    model.open_settings();
    let effects = model
      .screen_action(
        &field("skills.startAgent", json!({"prompt": "Edit the skill"})),
        &data,
      )
      .unwrap_or_default();
    assert_eq!(model.page, Page::Workspace);
    assert!(effects.iter().any(|effect| matches!(
      effect,
      Effect::StartAgent {
        workspace_id: None,
        prompt: Some(prompt),
        select: true,
        ..
      } if prompt == "Edit the skill"
    )));
  }

  #[test]
  fn tuning_the_review_prompt_starts_an_agent_in_the_home_repository() {
    let (mut model, data) = (model(), data());
    model.open_settings();
    let effects = model
      .screen_action(
        &field("reviewPrompt.tune", json!({"prompt": "Tune it"})),
        &data,
      )
      .unwrap_or_default();
    assert_eq!(model.page, Page::Workspace);
    assert!(effects.iter().any(|effect| matches!(
      effect,
      Effect::StartAgent {
        workspace_id: None,
        prompt: Some(prompt),
        name: Some(name),
        ..
      } if prompt == "Tune it" && name == "Tune review prompt"
    )));
  }

  #[test]
  fn starting_an_ai_review_keeps_the_github_view() {
    let (mut model, data) = (model(), data());
    model.open_github();
    model.screen_action(&press("github.review:12"), &data);
    let effects = model
      .screen_action(
        &field("prReview.startAgentReview", json!({"prompt": "Review it"})),
        &data,
      )
      .unwrap_or_default();
    assert!(matches!(&model.page, Page::Github(g) if g.review == Some(12)));
    assert!(effects.iter().any(|effect| matches!(
      effect,
      Effect::StartAgent { select: false, name: Some(name), .. } if name == "AI Review"
    )));
  }

  #[test]
  fn the_github_view_switches_between_the_projects_repositories() {
    let (mut model, mut data) = (model(), data());
    data.set_supporting(vec![crate::core::supporting_repos::SupportingRepo {
      path: "/docs".into(),
      exists: true,
    }]);
    model.open_github();
    model.screen_action(&press("github.select:3"), &data);
    model.screen_action(&press("github.repo:/docs"), &data);
    let Page::Github(github) = &model.page else {
      panic!("not GitHub");
    };
    assert_eq!(
      (github.repo.as_deref(), github.selected),
      (Some("/docs"), None),
      "the other repository's list, nothing open"
    );
    assert_eq!(model.repo(), "/repo", "only the GitHub view moves");
    model.screen_action(&press("github.repo:/elsewhere"), &data);
    let Page::Github(github) = &model.page else {
      panic!("not GitHub");
    };
    assert_eq!(
      github.repo.as_deref(),
      Some("/docs"),
      "a path outside the project is ignored"
    );
  }

  #[test]
  fn navigates_the_github_view() {
    let (mut model, data) = (model(), data());
    model.open_github();
    model.screen_action(&press("github.tab:prs"), &data);
    model.screen_action(&press("github.filter:closed"), &data);
    model.screen_action(&press("github.select:12"), &data);
    model.screen_action(&press("github.review:12"), &data);
    let Page::Github(github) = &model.page else {
      panic!("not GitHub");
    };
    assert_eq!(
      (
        github.tab,
        github.filter.as_str(),
        github.selected,
        github.review
      ),
      (GithubTab::Prs, "closed", Some(12), Some(12))
    );
    model.screen_action(&press("prReview.close"), &data);
    let Page::Github(github) = &model.page else {
      panic!("not GitHub");
    };
    assert_eq!((github.selected, github.review), (Some(12), None));
    model.screen_action(&press("github.review:12"), &data);
    model.screen_action(&press("prReview.submitted"), &data);
    let Page::Github(github) = &model.page else {
      panic!("not GitHub");
    };
    assert_eq!(
      (github.selected, github.review, github.reload),
      (Some(12), None, 1),
      "back on the PR, which reads it again"
    );
    model.screen_action(&press("github.openWorkspace:3"), &data);
    assert_eq!((model.selected, &model.page), (Some(3), &Page::Workspace));
  }

  #[test]
  fn a_new_workspace_shows_once_listed() {
    let (mut model, mut data) = (model(), data());
    model.open_workspace_dialog(json!({}));
    let effects = model
      .screen_action(&field("workspaceDialog.created", 9.into()), &data)
      .unwrap();
    assert_eq!(effects, [Effect::Refresh { revision: true }]);
    assert!(model.dialogs.workspace_dialog.is_none());
    assert_eq!(model.selected, None, "not listed yet");
    data.apply(
      "/repo",
      RepoRead {
        workspaces: Some(vec![workspace(9, "new", Some("main"))]),
        ..RepoRead::default()
      },
    );
    assert!(model.resolve_pending(&data));
    assert_eq!(model.selected, Some(9));
  }

  #[test]
  fn moves_a_commit_to_a_new_workspace() {
    let (mut model, data) = (model(), data());
    model.selected = Some(2);
    model.screen_action(
      &field(
        "commits.moveToNew",
        json!({"change_id": "zz", "description": "Fix it\n\nbody"}),
      ),
      &data,
    );
    let (_, defaults) = model.dialogs.workspace_dialog.clone().unwrap();
    assert_eq!(defaults["targetBranch"], "b");
    assert_eq!(defaults["preSelectedCommits"], json!(["zz"]));
    assert_eq!(defaults["description"], "Fix it");
    assert_eq!(defaults["source"]["kind"], "workspace");
  }

  #[test]
  fn asks_before_moving_dropped_files() {
    let (mut model, data) = (model(), data());
    let request = |dest: &str| {
      field(
        "changes.moveFiles",
        json!({"files": ["a.rs"], "sourceBranch": "a", "destinationBranch": dest, "destinationLabel": dest}),
      )
    };
    model.screen_action(&request("a"), &data);
    assert!(model.dialogs.change_move.is_none(), "onto itself");
    model.screen_action(&request("b"), &data);
    assert!(model.dialogs.change_move.is_some());
    model.screen_action(&press("changeMove.done"), &data);
    assert!(model.dialogs.change_move.is_none());
  }

  #[test]
  fn goes_to_file_with_the_palette_query() {
    let (mut model, data) = (model(), data());
    model.dialogs.palette = true;
    model.overlay_action(&field("palette.goToFile", "zzzz".into()), &data);
    assert!(!model.dialogs.palette);
    assert!(model.dialogs.file_picker);
    assert_eq!(model.dialogs.file_query, "zzzz");
    model.overlay_action(&press("filePicker.close"), &data);
    model.screen_action(&press("filePicker.close"), &data);
    assert!(!model.dialogs.file_picker);
    model.shortcut(Shortcut::FilePicker, &data);
    assert_eq!(model.dialogs.file_query, "", "Cmd+P opens empty");
  }

  #[test]
  fn opens_a_picked_file_in_the_repo_it_came_from() {
    let (mut model, mut data) = (model(), data());
    data.set_supporting(vec![crate::core::supporting_repos::SupportingRepo {
      path: "/other".into(),
      exists: true,
    }]);
    model.set_selected(Some(1));
    model.dialogs.file_picker = true;
    let pick = json!({"repoPath": "/other", "path": "src/a.rs"});
    model.screen_action(&field("filePicker.select", pick), &data);
    assert!(!model.dialogs.file_picker);
    assert_eq!(model.repo(), "/other");
    assert_eq!(model.selected, None);
    let browser = model.view.file_browser.clone().expect("opens the file");
    assert_eq!(browser.selected_file.as_deref(), Some("/other/src/a.rs"));
  }

  #[test]
  fn opens_a_file_picked_from_the_repo_on_screen_in_its_workspace() {
    let (mut model, data) = (model(), data());
    model.set_selected(Some(1));
    let pick = json!({"repoPath": "/repo", "path": "src/a.rs"});
    model.screen_action(&field("filePicker.select", pick), &data);
    assert_eq!(model.selected, Some(1));
    let workspace = model
      .selected_workspace(&data)
      .map(super::super::model::full_path);
    let browser = model.view.file_browser.clone().expect("opens the file");
    assert_eq!(
      browser.selected_file,
      workspace.map(|dir| format!("{dir}/src/a.rs"))
    );
  }

  #[test]
  fn opens_the_workspace_that_holds_a_branch() {
    let (mut model, data) = (model(), data());
    model.dialogs.branch_switcher = true;
    model.overlay_action(&field("branchSwitcher.openWorkspace", 4.into()), &data);
    assert_eq!(model.selected, Some(4));
    assert!(!model.dialogs.branch_switcher);
  }

  #[test]
  fn runs_the_palette_command_table() {
    let (mut model, data) = (model(), data());
    model.dialogs.palette = true;
    model.overlay_action(&press("palette.go-to-workspace"), &data);
    assert!(model.dialogs.workspace_picker && !model.dialogs.palette);
    model.overlay_action(&field("workspacePicker.select", 4.into()), &data);
    assert_eq!(model.selected, Some(4));
    assert!(!model.dialogs.workspace_picker);
    model.dialogs.palette = true;
    let effects = model
      .overlay_action(&press("palette.open-repository"), &data)
      .unwrap();
    assert_eq!(effects, [Effect::PickFolder(FolderPurpose::OpenRepo)]);
    assert_eq!(model.overlay_action(&press("palette.unknown"), &data), None);
    model.dialogs.shortcuts = true;
    model.dialogs.palette = true;
    model.overlay_action(&press("overlay.close"), &data);
    assert!(
      !model.dialogs.shortcuts && model.dialogs.palette,
      "the top one"
    );
  }

  #[test]
  fn keeps_the_workspace_until_a_terminal_label_is_clicked() {
    let (mut model, mut data) = (model(), data());
    data.apply(
      "/repo",
      RepoRead {
        sessions: Some(vec![Session {
          id: 5,
          workspace_id: Some(3),
          name: "Claude 1".into(),
          created_at: String::new(),
          last_accessed: String::new(),
          model: None,
          link_url: None,
          links: Vec::new(),
        }]),
        ..RepoRead::default()
      },
    );
    model.set_selected(Some(2));
    model.page = Page::Linear;
    model.screen_action(&field("terminal.activeSession", 5.into()), &data);
    assert_eq!((model.active_session, model.selected), (Some(5), Some(2)));
    assert_eq!(model.page, Page::Linear, "focus leaves the page too");
    model.screen_action(&field("terminal.closeSession", 5.into()), &data);
    assert_eq!(model.active_session, None);
    model.screen_action(
      &field(
        "terminal.navigate",
        json!({"key": ".treq/workspaces/a", "isMainRepo": false}),
      ),
      &data,
    );
    assert_eq!(model.selected, Some(1));
    assert_eq!(model.page, Page::Workspace);
    model.screen_action(
      &field(
        "terminal.navigate",
        json!({"key": "/repo", "isMainRepo": true}),
      ),
      &data,
    );
    assert_eq!(model.selected, None);
    model.screen_action(&field("terminal.shortcut", "k".into()), &data);
    assert!(model.dialogs.palette);
  }

  /// Shift+click in WORKSPACES leaves out the workspace between the two that
  /// only a session shows.
  #[test]
  fn a_range_skips_workspaces_that_only_a_session_shows() {
    let (mut model, mut data) = (model(), Data::default());
    data.apply(
      "/repo",
      RepoRead {
        workspaces: Some(vec![
          workspace(1, "a", Some("main")),
          workspace(2, "b", Some("main")),
          workspace(3, "c", Some("main")),
        ]),
        has_changes: Some(HashMap::new()),
        sessions: Some(vec![Session {
          id: 5,
          workspace_id: Some(2),
          name: "Claude".into(),
          created_at: String::new(),
          last_accessed: String::new(),
          model: None,
          link_url: None,
          links: Vec::new(),
        }]),
        ..RepoRead::default()
      },
    );
    let click = |id, shift| SidebarAction::SelectWorkspace {
      id,
      shift,
      toggle: false,
    };
    let range = |model: &mut Model| {
      model.sidebar_action(&click(1, false), &data);
      model.sidebar_action(&click(3, true), &data);
      model.multi.iter().copied().collect::<Vec<_>>()
    };
    assert_eq!(range(&mut model), [1, 2, 3]);
    model.screen_action(
      &field(
        "terminal.summaries",
        json!([{"id": "agent-5", "kind": "agent", "name": "Claude", "branchName": "b", "repoPath": "/repo", "isStreaming": false}]),
      ),
      &data,
    );
    assert_eq!(range(&mut model), [1, 3]);
  }

  #[test]
  fn opening_a_session_shows_where_it_started_and_focuses_it() {
    let (mut model, mut data) = (model(), data());
    let session = |id, workspace_id| Session {
      id,
      workspace_id,
      name: "Claude".into(),
      created_at: String::new(),
      last_accessed: String::new(),
      model: None,
      link_url: None,
      links: Vec::new(),
    };
    data.apply(
      "/repo",
      RepoRead {
        sessions: Some(vec![session(5, Some(3)), session(6, None)]),
        ..RepoRead::default()
      },
    );
    model.sidebar_action(&SidebarAction::OpenSession { id: 5 }, &data);
    assert_eq!((model.active_session, model.selected), (Some(5), Some(3)));
    let command = model.commands.last().unwrap();
    assert_eq!(
      (&command["kind"], &command["sessionId"]),
      (&json!("focusSession"), &json!(5))
    );
    model.sidebar_action(&SidebarAction::OpenSession { id: 6 }, &data);
    assert_eq!((model.active_session, model.selected), (Some(6), None));

    model.sidebar_action(&SidebarAction::ToggleSession { id: 5 }, &data);
    assert!(model.collapsed_sessions.contains(&5));
    model.sidebar_action(&SidebarAction::ToggleSession { id: 5 }, &data);
    assert!(model.collapsed_sessions.is_empty());
  }

  /// A terminal label's diff counts open that workspace's Changes tab.
  #[test]
  fn a_terminal_label_diff_click_opens_the_changes_tab() {
    let (mut model, data) = (model(), data());
    model.view.tab = Tab::Overview;
    model.screen_action(
      &field(
        "terminal.navigate",
        json!({"key": ".treq/workspaces/a", "isMainRepo": false, "tab": "changes"}),
      ),
      &data,
    );
    assert_eq!((model.selected, model.view.tab), (Some(1), Tab::Changes));
  }

  /// The AI Review agent's turn ending is the review done: the controller
  /// counts its comments for a toast. Other agents' turns are not.
  #[test]
  fn an_ai_review_turn_ending_reports_the_review_done() {
    let (mut model, data) = (model(), data());
    let summary = |name: &str, streaming: bool| json!([{"id": "agent-5", "kind": "agent", "name": name, "branchName": "b", "repoPath": "/repo", "isStreaming": streaming}]);
    model.screen_action(
      &field("terminal.summaries", summary("AI Review", true)),
      &data,
    );
    let effects = model
      .screen_action(
        &field("terminal.summaries", summary("AI Review", false)),
        &data,
      )
      .unwrap_or_default();
    assert_eq!(
      effects,
      vec![Effect::ReviewDone {
        repo_path: "/repo".into(),
        workspace_id: 2,
        branch: "b".into(),
      }]
    );
    model.screen_action(
      &field("terminal.summaries", summary("Claude 1", true)),
      &data,
    );
    let effects = model
      .screen_action(
        &field("terminal.summaries", summary("Claude 1", false)),
        &data,
      )
      .unwrap_or_default();
    assert!(effects.is_empty(), "{effects:?}");
  }

  #[test]
  fn review_done_titles_count_the_comments() {
    use super::super::model::review_done_title;
    assert_eq!(review_done_title(0), "Review done · no comments");
    assert_eq!(review_done_title(1), "Review done · 1 comment");
    assert_eq!(review_done_title(3), "Review done · 3 comments");
  }

  /// A review-done toast's Show comments opens that workspace's Changes tab.
  #[test]
  fn showing_a_reviews_comments_opens_its_changes_tab() {
    let (mut model, data) = (model(), data());
    model.native_event(
      &NativeEvent::Open {
        what: OpenRequest::WorkspaceChanges {
          repo_path: "/repo".into(),
          workspace_id: 3,
        },
      },
      &data,
    );
    assert_eq!(model.selected, Some(3));
    assert_eq!(model.view.tab, Tab::Changes);
    assert!(matches!(model.page, Page::Workspace));
  }

  /// An agent's turn ends when its terminal stops streaming: it may have
  /// rewritten history, so the tab counts and the Changes tab read again.
  #[test]
  fn an_agent_turn_ending_reads_the_counts_again() {
    let (mut model, data) = (model(), data());
    let summary = |kind: &str, streaming: bool| json!([{"kind": kind, "branchName": "a", "repoPath": "/repo", "isStreaming": streaming}]);
    let before = model.view.changes_revision;
    model.screen_action(&field("terminal.summaries", summary("agent", true)), &data);
    assert_eq!(model.view.changes_revision, before, "a turn running");
    model.screen_action(&field("terminal.summaries", summary("agent", false)), &data);
    assert_eq!(model.view.changes_revision, before + 1, "the turn ended");
    model.screen_action(&field("terminal.summaries", summary("agent", false)), &data);
    assert_eq!(model.view.changes_revision, before + 1, "still idle");
    model.screen_action(&field("terminal.summaries", summary("shell", true)), &data);
    model.screen_action(&field("terminal.summaries", summary("shell", false)), &data);
    assert_eq!(
      model.view.changes_revision,
      before + 1,
      "a shell is no agent"
    );
  }

  #[test]
  fn workspace_open_logs_starts_the_logs_tab_on_its_source() {
    let (mut model, mut data) = (model(), data());
    data.flags.logs = true;
    let key = model.view.logs_key;
    model.screen_action(&field("workspace.openLogs", "setup-script".into()), &data);
    assert_eq!(model.view.tab, Tab::Logs);
    assert_eq!(model.view.logs_source, "setup-script");
    assert_eq!(model.view.logs_key, key + 1);
  }

  #[test]
  fn workspace_open_logs_does_nothing_without_the_logs_preview() {
    let (mut model, data) = (model(), data());
    let tab = model.view.tab;
    model.screen_action(&field("workspace.openLogs", "setup-script".into()), &data);
    assert_eq!(model.view.tab, tab);
  }

  #[test]
  fn shortcuts_open_dialogs_and_zoom() {
    let (mut model, data) = (model(), data());
    model.shortcut(Shortcut::NewWorkspace, &data);
    assert_eq!(model.dialogs.open_workspaces, Some(None));
    model.dialogs.open_workspaces = None;
    model.shortcut(Shortcut::ToggleShortcuts, &data);
    assert!(model.dialogs.shortcuts);
    model.shortcut(Shortcut::Escape, &data);
    assert!(!model.dialogs.shortcuts);
    let effects = model.shortcut(Shortcut::ZoomIn, &data);
    assert_eq!(model.prefs.zoom, 105);
    assert_eq!(
      effects,
      [Effect::SaveSetting {
        key: "ui_zoom".into(),
        value: "105".into()
      }]
    );
    model.shortcut(Shortcut::ToggleTerminal, &data);
    assert_eq!(model.commands.last().unwrap()["kind"], "toggleCollapse");
  }

  #[test]
  fn new_window_opens_a_start_screen_window() {
    let (mut model, data) = (model(), data());
    assert_eq!(
      model.shortcut(Shortcut::NewWindow, &data),
      [Effect::NewWindow]
    );
  }

  #[test]
  fn shortcuts_do_not_open_a_dialog_over_another() {
    let (mut model, data) = (model(), data());
    model.selected = Some(2);
    model.stack(&data);
    let stack = model.dialogs.open_workspaces.clone();
    assert!(stack.is_some());
    for shortcut in [
      Shortcut::AgentPrompt,
      Shortcut::NewWorkspace,
      Shortcut::Palette,
      Shortcut::FilePicker,
      Shortcut::ToggleShortcuts,
    ] {
      model.shortcut(shortcut, &data);
    }
    assert_eq!(model.dialogs.open_workspaces, stack, "the same dialog");
    assert_eq!(
      model.dialogs,
      Dialogs {
        open_workspaces: stack,
        workspace_dialog_key: model.dialogs.workspace_dialog_key,
        ..Dialogs::default()
      },
      "nothing over it"
    );
    model.dialogs.shortcuts = true;
    model.dialogs.open_workspaces = None;
    model.shortcut(Shortcut::ToggleShortcuts, &data);
    assert!(!model.dialogs.shortcuts, "closes its own");
  }

  #[test]
  fn follows_what_screens_report() {
    let (mut model, data) = (model(), data());
    model.selected = Some(3);
    model.native_event(
      &NativeEvent::WorkspacesRemoved {
        repo_path: "/repo".into(),
        ids: vec![3],
      },
      &data,
    );
    assert_eq!(model.selected, Some(2), "onto its stack parent");
    model.native_event(
      &NativeEvent::Open {
        what: OpenRequest::PrReview {
          number: 4,
          state: "OPEN".into(),
        },
      },
      &data,
    );
    assert!(matches!(model.page, Page::Github(_)));
    let effects = model.native_event(
      &NativeEvent::RepoOpened {
        path: "/other".into(),
      },
      &data,
    );
    assert_eq!(model.main_repo, "/other");
    assert!(effects.contains(&Effect::ReadPrefs));
  }

  #[test]
  fn menus_need_a_workspace_to_force_rebase() {
    let (mut model, data) = (model(), data());
    assert!(matches!(
      model.menu(Menu::ForceRebase, &data)[..],
      [Effect::Toast { .. }]
    ));
    model.selected = Some(2);
    assert_eq!(
      model.menu(Menu::ForceRebase, &data),
      [Effect::ForceRebase {
        repo_path: "/repo".into(),
        workspace_id: 2,
        branch: "a".into(),
      }]
    );
    assert_eq!(model.menu(Menu::ViewLogs, &data), [Effect::OpenLogDir]);
  }
  #[test]
  fn switching_branch_of_an_unselected_repo_activates_it_first() {
    let (mut model, mut data) = (model(), data());
    data.set_supporting(vec![crate::core::supporting_repos::SupportingRepo {
      path: "/other".into(),
      exists: true,
    }]);
    let what = OpenRequest::BranchSwitcher {
      repo_path: "/other".into(),
    };
    model.open_request(&what, &data);
    assert_eq!(model.repo(), "/other");
    assert!(model.dialogs.branch_switcher);
  }

  fn removing(model: &mut Model, data: &Data, terminals: Value) -> Confirm {
    model.screen_action(&field("terminal.summaries", terminals), data);
    let what = OpenRequest::RemoveRepo {
      repo_path: "/other".into(),
    };
    model.open_request(&what, data);
    model.confirm.take().expect("asks")
  }

  #[test]
  fn removing_a_repo_with_running_agents_offers_to_close_them() {
    let (mut model, data) = (model(), data());
    let summary = |repo: &str, streaming: bool| json!({"kind": "agent", "repoPath": repo, "isStreaming": streaming});
    let confirm = removing(
      &mut model,
      &data,
      json!([
        summary("/other", true),
        summary("/other", true),
        summary("/other", false),
        summary("/repo", true)
      ]),
    );
    assert_eq!(confirm.question.verb, "Close sessions and remove");
    assert!(
      confirm.question.message.contains("2 running sessions"),
      "{}",
      confirm.question.message
    );
  }

  #[test]
  fn removing_a_repo_with_only_idle_sessions_asks_as_before() {
    let (mut model, data) = (model(), data());
    let confirm = removing(
      &mut model,
      &data,
      json!([{"kind": "agent", "repoPath": "/other", "isStreaming": false}]),
    );
    assert_eq!(confirm.question.verb, "Remove repository");
  }

  #[test]
  fn closes_every_terminal_of_a_removed_repo() {
    let (mut model, data) = (model(), data());
    model.close_repo_terminals("/repo", &data);
    let dirs: Vec<_> = model
      .commands
      .iter()
      .filter(|c| c["kind"] == "closeWorkspace")
      .map(|c| c["dir"].as_str().unwrap().to_string())
      .collect();
    let mut expected = vec!["/repo".to_string()];
    expected.extend(
      data
        .workspaces("/repo")
        .iter()
        .map(super::super::model::full_path),
    );
    assert_eq!(dirs, expected);
  }
}
