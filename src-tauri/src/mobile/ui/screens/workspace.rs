//! One workspace: its branch and status over four tabs (Terminals,
//! Changes, Commits, Code), with the workspace's actions in the ⋯ menu and a
//! switcher to its siblings on the title.

use crate::mobile::ui::widgets::TouchButton as _;
use std::{cell::RefCell, collections::HashSet, rc::Rc, time::Duration};

use crate::{
  core::{
    remote::{CreatedPullRequest, RemotePullRequestStatus, ReviewScope, TreqCommandRequest},
    remote_control_plane::SshEndpoint,
    workspaces::{WorkspaceStatus, WorkspaceSummary},
  },
  jj::{JjBranch, JjFileChange, JjRevisionDiff},
  local_db::Workspace,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{button::Button, h_flex, input::InputState, v_flex, ActiveTheme},
  div, list, px, AnyElement, App, AppContext, ClipboardItem, Context, Entity, InteractiveElement,
  IntoElement, ListState, ParentElement, Render, StatefulInteractiveElement, Styled, Task,
  WeakEntity, Window,
};
use serde::Deserialize;
use treq_ui::{
  tabs::{Tab, Tabs, TabsStyle},
  theme, Badge, Tone,
};

use super::{
  ask_then,
  code::CodeView,
  commits::{self, CommitsScreen},
  conflicts, mutation_message, on_epoch,
  pull_request::{self, CreateSheet},
  terminal::Sessions,
  workspaces, Op,
};
use crate::mobile::{
  errors,
  remote::{self, IdempotencyKeys, Mutation},
  store::SnapshotWorkspace,
  ui::{
    self, load, nav,
    review::{self, Review},
    sheet, widgets, Load, Location,
  },
};

/// How often the change marker is polled to notice remote edits.
const MARKER_POLL: Duration = Duration::from_secs(15);

/// How often the Terminals tab rereads its sessions while shown, so each
/// agent's working or idle state stays current.
const SESSIONS_POLL: Duration = Duration::from_secs(5);

/// The repository and workspace a view works in. `id` is the numeric
/// workspace id the remote CLI expects.
#[derive(Clone)]
pub struct Target {
  pub repo: String,
  pub id: String,
  pub name: String,
}

pub fn open(repo: String, workspace_id: String, name: String, cx: &mut App) {
  place(false, repo, workspace_id, name, cx)
}

/// Shows another workspace in place of this one.
fn replace(repo: String, workspace_id: String, name: String, cx: &mut App) {
  place(true, repo, workspace_id, name, cx)
}

fn place(replace: bool, repo: String, workspace_id: String, name: String, cx: &mut App) {
  let location = Location {
    repo: Some(repo.clone()),
    workspace: Some(SnapshotWorkspace {
      id: workspace_id.clone(),
      name: name.clone(),
    }),
  };
  // The header's actions reach the screen once it exists.
  let screen: Rc<RefCell<Option<WeakEntity<WorkspaceScreen>>>> = Default::default();
  let (switch_repo, switch_id) = (repo.clone(), workspace_id.clone());
  let menu_screen = screen.clone();
  let header = nav::Header {
    on_title: Some(Rc::new(move |_, cx| {
      switcher(switch_repo.clone(), switch_id.clone(), cx)
    })),
    more: Some(Rc::new(move |_, cx| {
      if let Some(screen) = menu_screen.borrow().as_ref() {
        if let Err(e) = screen.update(cx, |screen, cx| screen.menu(cx)) {
          log::debug!("Ignored the workspace menu: the workspace screen closed: {e}");
        }
      }
    })),
  };
  let build = move |window: &mut Window, cx: &mut App| {
    let entity = cx.new(|cx| WorkspaceScreen::new(repo, workspace_id, name, window, cx));
    *screen.borrow_mut() = Some(entity.downgrade());
    entity
  };
  if replace {
    nav::replace_with(name_of(&location), header, location, cx, build);
  } else {
    nav::push_with(name_of(&location), header, location, cx, build);
  }
}

fn name_of(location: &Location) -> String {
  location
    .workspace
    .as_ref()
    .map(|w| w.name.clone())
    .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
  Terminals,
  Changes,
  Commits,
  Code,
}

const VIEWS: [View; 4] = [View::Terminals, View::Changes, View::Commits, View::Code];

#[derive(Deserialize)]
struct ChangeMarker {
  operation_id: Option<String>,
}

/// `tab` with its count, unless there's nothing to count.
fn counted(tab: Tab, count: usize) -> Tab {
  if count > 0 {
    tab.count(count)
  } else {
    tab
  }
}

fn status_request(target: &Target) -> TreqCommandRequest {
  TreqCommandRequest::InspectWorkspace {
    repo: target.repo.clone(),
    workspace: target.id.clone(),
  }
}

fn diff_request(target: &Target) -> TreqCommandRequest {
  TreqCommandRequest::WorkspaceDiff {
    repo: target.repo.clone(),
    workspace: target.id.clone(),
  }
}

/// Starts reading workspace `id`'s status and changes on `endpoint`, for a
/// screen about to open.
pub fn prefetch(endpoint: &SshEndpoint, repo: &str, id: &str) {
  let target = Target {
    repo: repo.to_string(),
    id: id.to_string(),
    name: String::new(),
  };
  remote::prefetch_on::<WorkspaceStatus>(endpoint.clone(), status_request(&target));
  remote::prefetch_on::<JjRevisionDiff>(endpoint.clone(), diff_request(&target));
}

/// "M" → "Modified", for a changed file's row.
fn status_name(status: &str) -> &str {
  match status {
    "A" => "Added",
    "D" => "Deleted",
    "M" => "Modified",
    "R" => "Renamed",
    "C" => "Copied",
    other => other,
  }
}

/// A changed file's row detail. Line counts show only when the host
/// counted them (uncommitted files come without).
fn change_detail(change: &JjFileChange) -> String {
  let mut detail = status_name(&change.status).to_string();
  if let Some(previous) = &change.previous_path {
    detail.push_str(&format!(" · from {previous}"));
  }
  match change.changed_line_count {
    0 => {}
    1 => detail.push_str(" · 1 line"),
    n => detail.push_str(&format!(" · {n} lines")),
  }
  detail
}

mod changes;

pub struct WorkspaceScreen {
  target: Target,
  view: View,
  status: Load<WorkspaceStatus>,
  diff: Load<JjRevisionDiff>,
  /// The branch's pull request, read with the host's `gh`.
  pr: Load<RemotePullRequestStatus>,
  marker: Option<String>,
  sessions: Entity<Sessions>,
  /// The Changes tab's review, kept on the host.
  review: Entity<Review>,
  /// The uncommitted files' diffs, shown inline on the Changes tab.
  hunks: changes::FileHunks,
  /// Large files the user asked to see.
  opened: HashSet<String>,
  /// Lines picked for a comment.
  picked: Option<changes::PickedLines>,
  /// Made when the Commits tab is first shown.
  commits: Option<Entity<CommitsScreen>>,
  /// Made when the Code tab is first shown.
  code: Option<Entity<CodeView>>,
  commit_message: Entity<InputState>,
  /// The Changes tab's items as the last render left them.
  change_items: Vec<ChangeItem>,
  change_rows: ListState,
  /// The action running from this screen, by name.
  busy: Option<&'static str>,
  message: Option<(bool, String)>,
  /// The last mutation whose result was ambiguous, for "Check again".
  unsure: Option<Unsure>,
  keys: IdempotencyKeys,
  /// Set once a change applied here, so the pages below (the workspace
  /// list) refetch when this one closes.
  changed: bool,
  _poll: Task<()>,
  _sessions_poll: Task<()>,
}

/// A mutation whose result was ambiguous: checked again by reading state,
/// with its idempotency key kept, never by sending it again.
struct Unsure {
  name: &'static str,
  inputs: Vec<String>,
  request: TreqCommandRequest,
  success: String,
  /// Delete and archive leave the page once they are known to have applied.
  leave: bool,
}

impl WorkspaceScreen {
  fn new(
    repo: String,
    id: String,
    name: String,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    on_epoch(cx, |this, cx| this.reload(cx));
    let poll = cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(MARKER_POLL).await;
      let polled = this.update(cx, |this, cx| {
        // Skipped while hidden. The next visible tick catches up and foregrounding refetches.
        if crate::mobile::backend::in_foreground() && nav::is_top(cx.entity_id(), cx) {
          this.poll_marker(cx);
        }
      });
      if polled.is_err() {
        break;
      }
    });
    let sessions_poll = cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(SESSIONS_POLL).await;
      let polled = this.update(cx, |this, cx| {
        if this.view == View::Terminals
          && crate::mobile::backend::in_foreground()
          && nav::is_top(cx.entity_id(), cx)
        {
          this.sessions.update(cx, |sessions, cx| sessions.reload(cx));
        }
      });
      if polled.is_err() {
        break;
      }
    });
    let target = Target { repo, id, name };
    cx.on_release(|this, cx| {
      if this.changed {
        cx.defer(ui::refetch);
      }
    })
    .detach();
    // Shown at once when this workspace was open before; refetched either way.
    let status = remote::last::<WorkspaceStatus>(&status_request(&target));
    // Sessions list from the last status or the list's summary, not waiting on this round trip.
    let workspace = status
      .as_ref()
      .map(|s| s.partial.current.clone())
      .or_else(|| {
        remote::last::<Vec<WorkspaceSummary>>(&workspaces::summaries_request(&target.repo))?
          .into_iter()
          .find(|s| s.workspace.id.to_string() == target.id)
          .map(|s| s.workspace)
      });
    let sessions = cx.new(|cx| Sessions::new(target.clone(), workspace, cx));
    cx.observe(&sessions, |_, _, cx| cx.notify()).detach();
    let review = cx.new(|cx| Review::new(target.clone(), ReviewScope::Changes, cx));
    cx.observe(&review, |_, _, cx| cx.notify()).detach();
    let mut this = Self {
      view: View::Terminals,
      status: status.map_or(Load::Idle, Load::Ready),
      diff: remote::last(&diff_request(&target)).map_or(Load::Idle, Load::Ready),
      pr: remote::last(&pull_request::status_request(&target)).map_or(Load::Idle, Load::Ready),
      target,
      marker: None,
      sessions,
      review,
      hunks: Default::default(),
      opened: HashSet::new(),
      picked: None,
      commits: None,
      code: None,
      commit_message: cx.new(|cx| InputState::new(window, cx).placeholder("Commit message")),
      change_items: Vec::new(),
      change_rows: widgets::list_state(),
      busy: None,
      message: None,
      unsure: None,
      keys: IdempotencyKeys::default(),
      changed: false,
      _poll: poll,
      _sessions_poll: sessions_poll,
    };
    this.load_hunks(cx);
    this.fetch(true, cx);
    this.poll_marker(cx);
    this
  }

  fn reload(&mut self, cx: &mut Context<Self>) {
    self.fetch(false, cx);
    self.poll_marker(cx);
  }

  /// Reads the workspace's status, changes and sessions. `join` as in
  /// [`remote::read_cached`].
  fn fetch(&mut self, join: bool, cx: &mut Context<Self>) {
    if self.status.ready().is_none() {
      self.status = Load::Loading;
    }
    if self.diff.ready().is_none() {
      self.diff = Load::Loading;
    }
    let first = join;
    load::run(
      cx,
      remote::read_cached::<WorkspaceStatus>(status_request(&self.target), join),
      move |this, result, cx| {
        if let Ok(status) = &result {
          let workspace = status.partial.current.clone();
          this
            .sessions
            .update(cx, |sessions, cx| sessions.set_workspace(workspace, cx));
          // Prefetch Commits once this tab's reads are back, so that tab opens on content.
          if first && this.commits.is_none() {
            commits::prefetch(&this.target);
          }
        }
        this.status = Load::from_result(result);
      },
    );
    load::run(
      cx,
      remote::read_cached::<JjRevisionDiff>(diff_request(&self.target), join),
      |this, result, cx| {
        this.diff = Load::from_result(result);
        this.load_hunks(cx);
      },
    );
    // GitHub is slow and optional: a failed read keeps the last answer.
    load::run(
      cx,
      remote::read_cached::<RemotePullRequestStatus>(
        pull_request::status_request(&self.target),
        join,
      ),
      |this, result, _| match result {
        Ok(status) => this.pr = Load::Ready(status),
        Err(error) if this.pr.ready().is_none() => this.pr = Load::Failed(error),
        Err(_) => {}
      },
    );
    if !join {
      self.sessions.update(cx, |sessions, cx| sessions.reload(cx));
      if let Some(commits) = &self.commits {
        commits.update(cx, |commits, cx| commits.reload(cx));
      }
      if let Some(code) = &self.code {
        code.update(cx, |code, cx| code.reload(cx));
      }
    }
  }

  /// Refetches when the workspace changed on the host since the last poll.
  fn poll_marker(&mut self, cx: &mut Context<Self>) {
    let Target { repo, id, .. } = self.target.clone();
    load::run(
      cx,
      async move {
        remote::read::<ChangeMarker>(TreqCommandRequest::WorkspaceChangeMarker {
          repo,
          workspace: Some(id),
        })
        .await
      },
      |this, result, cx| {
        if let Ok(marker) = result {
          let changed = this.marker.is_some() && this.marker != marker.operation_id;
          this.marker = marker.operation_id;
          if changed {
            // The marker was just read: refetch the rest only.
            this.fetch(false, cx);
          }
        }
      },
    );
  }

  fn select(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
    self.view = view;
    if view == View::Commits && self.commits.is_none() {
      let target = self.target.clone();
      let commits = cx.new(|cx| CommitsScreen::new(target, cx));
      cx.subscribe(&commits, |this, _, _: &commits::Changed, cx| {
        this.changed = true;
        this.reload(cx);
      })
      .detach();
      self.commits = Some(commits);
    }
    if view == View::Code && self.code.is_none() {
      let (target, sessions) = (self.target.clone(), self.sessions.clone());
      let screen = cx.weak_entity();
      // From the file viewer, above this page: back here, on Changes.
      let show_changes: review::Handler = Rc::new(move |window, cx| {
        nav::pop(cx);
        if let Err(e) = screen.update(cx, |screen, cx| screen.select(View::Changes, window, cx)) {
          log::debug!("Ignored switching to Changes: the workspace screen closed: {e}");
        }
      });
      self.code = Some(cx.new(|cx| CodeView::new(target, sessions, show_changes, window, cx)));
    }
    cx.notify();
  }

  fn workspace(&self) -> Option<&Workspace> {
    self.status.ready().map(|s| &s.partial.current)
  }

  fn target_branch(&self) -> String {
    self
      .workspace()
      .and_then(|w| w.target_branch.clone())
      .unwrap_or_else(|| "main".into())
  }

  /// The ⋯ menu: everything done to the workspace as a whole.
  fn menu(&mut self, cx: &mut Context<Self>) {
    let Some(workspace) = self.workspace().cloned() else {
      return;
    };
    let this = cx.weak_entity();
    let repo = self.target.repo.clone();
    let branch = workspace.branch_name.clone();
    let target = self.target_branch();
    let on = |f: fn(&mut Self, &mut Context<Self>)| {
      let this = this.clone();
      move |_: &mut Window, cx: &mut App| {
        if let Err(e) = this.update(cx, f) {
          log::debug!("Ignored a workspace menu action: the workspace screen closed: {e}");
        }
      }
    };
    let (stack_repo, stack_branch) = (repo.clone(), branch.clone());
    let (rename_repo, rename_ws) = (repo, workspace.clone());
    let reload = this.clone();
    let mut entries = vec![
      sheet::MenuEntry::new("menu-push", "Push", on(|s, cx| s.run(Op::Push, cx))),
      sheet::MenuEntry::new(
        "menu-rebase",
        format!("Rebase onto {target}"),
        on(|s, cx| s.run(Op::Rebase, cx)),
      ),
      sheet::MenuEntry::new("menu-target", "Change target…", on(Self::change_target)),
      sheet::MenuEntry::new(
        "menu-stack",
        "New workspace stacked on this",
        move |_, cx| {
          workspaces::new_workspace(
            stack_repo.clone(),
            Some(stack_branch.clone()),
            Rc::new(ui::refetch),
            cx,
          )
        },
      ),
      sheet::MenuEntry::new("menu-rename", "Rename…", move |_, cx| {
        let reload = reload.clone();
        workspaces::rename(
          rename_repo.clone(),
          rename_ws.clone(),
          Rc::new(move |cx| {
            if let Err(e) = reload.update(cx, |screen, cx| {
              screen.changed = true;
              screen.reload(cx)
            }) {
              log::debug!("Skipped the reload after a rename: the workspace screen closed: {e}");
            }
          }),
          cx,
        )
      }),
      sheet::MenuEntry::new("menu-copy", "Copy branch name", move |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(branch.clone()))
      }),
      sheet::MenuEntry::new("menu-archive", "Archive", on(Self::confirm_archive)),
      sheet::MenuEntry::new(
        "menu-delete",
        "Delete…",
        on(|s, cx| s.run(Op::DeleteWorkspace, cx)),
      )
      .danger(),
    ];
    let pr_entry = match &self.pr {
      Load::Ready(RemotePullRequestStatus {
        pull_request: Some(pr),
        ..
      }) => Some(sheet::MenuEntry::new(
        "menu-pr",
        format!("Pull request #{}", pr.number),
        on(Self::show_pr),
      )),
      Load::Ready(RemotePullRequestStatus {
        github_repo: None, ..
      }) => None,
      _ => Some(sheet::MenuEntry::new(
        "menu-pr",
        "Create pull request…",
        on(Self::create_pr_sheet),
      )),
    };
    if let Some(entry) = pr_entry {
      entries.insert(1, entry);
    }
    sheet::menu(workspaces::title_of(&workspace), entries, cx);
  }

  fn show_pr(&mut self, cx: &mut Context<Self>) {
    let Some(number) = self
      .pr
      .ready()
      .and_then(|s| s.pull_request.as_ref())
      .map(|pr| pr.number)
    else {
      return;
    };
    super::pr_detail::open(self.target.repo.clone(), number, cx);
  }

  fn create_pr_sheet(&mut self, cx: &mut Context<Self>) {
    if let Load::Failed(error) = &self.pr {
      self.message = Some((false, errors::describe(error).message));
      return cx.notify();
    }
    let Some(workspace) = self.workspace() else {
      return;
    };
    let title = workspaces::title_of(workspace);
    let body = workspace.description.clone().unwrap_or_default();
    let into = self.target_branch();
    let this = cx.weak_entity();
    let on_create: pull_request::OnCreate = Box::new(move |title, body, draft, cx| {
      if let Err(e) = this.update(cx, |screen, cx| screen.create_pr(title, body, draft, cx)) {
        log::warn!("Dropped a new pull request: the workspace screen closed: {e}");
      }
    });
    sheet::open(Some("New pull request".into()), cx, move |window, cx| {
      cx.new(|cx| CreateSheet::new(title, body, into, on_create, window, cx))
    });
  }

  fn create_pr(&mut self, title: String, body: String, draft: bool, cx: &mut Context<Self>) {
    if self.busy.is_some() {
      return;
    }
    let Target { repo, id, .. } = self.target.clone();
    let inputs = [repo.clone(), id.clone(), title.clone()];
    let key = self.keys.key_for("pr", &[&repo, &id, &title]);
    self.busy = Some("pr");
    self.message = None;
    self.unsure = None;
    let request = TreqCommandRequest::CreatePullRequest {
      repo,
      workspace: id,
      title,
      body,
      draft,
      idempotency_key: key,
    };
    let unsure = Unsure {
      name: "pr",
      inputs: inputs.to_vec(),
      request: request.clone(),
      success: "Pull request created.".into(),
      leave: false,
    };
    load::run(cx, remote::mutate(request), move |this, outcome, cx| {
      this.busy = None;
      let refs: Vec<&str> = inputs.iter().map(String::as_str).collect();
      this.keys.settle("pr", &refs, &outcome);
      if matches!(outcome, Ok(Mutation::Ambiguous(_))) {
        this.unsure = Some(unsure);
      }
      this.message = Some(match &outcome {
        Ok(Mutation::Applied(value)) => {
          this.changed = true;
          let created = serde_json::from_value::<CreatedPullRequest>(value.clone()).ok();
          (
            true,
            created.map_or("Pull request created.".into(), |pr| {
              format!("Pull request #{} created.", pr.number)
            }),
          )
        }
        other => (
          false,
          errors::describe(&mutation_message(other, "").1).message,
        ),
      });
      this.reload(cx);
    });
    cx.notify();
  }

  fn push(&mut self, cx: &mut Context<Self>) {
    let Target { repo, id, .. } = self.target.clone();
    let key = self.keys.key_for("push", &[&repo, &id]);
    self.mutate(
      "push",
      vec![repo.clone(), id.clone()],
      TreqCommandRequest::GitPush {
        repo,
        workspace: Some(id),
        idempotency_key: key,
      },
      "Pushed.",
      cx,
    );
  }

  fn rebase(&mut self, cx: &mut Context<Self>) {
    let Target { repo, id, .. } = self.target.clone();
    let target = self.target_branch();
    let key = self.keys.key_for("rebase", &[&repo, &id, &target]);
    self.mutate(
      "rebase",
      vec![repo.clone(), id.clone(), target.clone()],
      TreqCommandRequest::RebaseWorkspace {
        repo,
        workspace: id,
        target_branch: target,
        idempotency_key: key,
      },
      "Rebased.",
      cx,
    );
  }

  fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let message = self.commit_message.read(cx).value().trim().to_string();
    if message.is_empty() {
      self.message = Some((false, "Enter a commit message.".into()));
      return cx.notify();
    }
    let Target { repo, id, .. } = self.target.clone();
    let key = self.keys.key_for("commit", &[&repo, &id, &message]);
    self
      .commit_message
      .update(cx, |state, cx| state.set_value("", window, cx));
    self.mutate(
      "commit",
      vec![repo.clone(), id.clone(), message.clone()],
      TreqCommandRequest::CreateCommit {
        repo,
        workspace: Some(id),
        message,
        base_change_id: None,
        idempotency_key: key,
      },
      "Committed.",
      cx,
    );
  }

  /// Runs a workspace mutation, then shows its outcome and refetches.
  fn mutate(
    &mut self,
    name: &'static str,
    inputs: Vec<String>,
    request: TreqCommandRequest,
    success: &'static str,
    cx: &mut Context<Self>,
  ) {
    if self.busy.is_some() {
      return;
    }
    self.busy = Some(name);
    self.message = None;
    self.unsure = None;
    let unsure = Unsure {
      name,
      inputs: inputs.clone(),
      request: request.clone(),
      success: success.into(),
      leave: false,
    };
    load::run(cx, remote::mutate(request), move |this, outcome, cx| {
      this.busy = None;
      let refs: Vec<&str> = inputs.iter().map(String::as_str).collect();
      this.keys.settle(name, &refs, &outcome);
      if matches!(outcome, Ok(Mutation::Ambiguous(_))) {
        this.unsure = Some(unsure);
      }
      let (ok, text) = mutation_message(&outcome, success);
      this.changed |= ok;
      this.message = Some((
        ok,
        if ok {
          text
        } else {
          errors::describe(&text).message
        },
      ));
      this.reload(cx);
    });
    cx.notify();
  }

  /// Reads whether the ambiguous mutation applied, without resending it.
  fn check_again(&mut self, cx: &mut Context<Self>) {
    if self.busy.is_some() {
      return;
    }
    let Some(unsure) = self.unsure.take() else {
      return;
    };
    self.busy = Some("check");
    self.message = None;
    let request = unsure.request.clone();
    load::run(
      cx,
      remote::check_again(request),
      move |this, outcome, cx| {
        this.busy = None;
        let refs: Vec<&str> = unsure.inputs.iter().map(String::as_str).collect();
        this.keys.settle(unsure.name, &refs, &outcome);
        let applied = matches!(outcome, Ok(Mutation::Applied(_)));
        if applied && unsure.leave {
          this.changed = true;
          return nav::pop(cx);
        }
        let (ok, text) = mutation_message(&outcome, &unsure.success);
        this.changed |= ok;
        this.message = Some((
          ok,
          if ok {
            text
          } else {
            errors::describe(&text).message
          },
        ));
        if matches!(outcome, Ok(Mutation::Ambiguous(_))) {
          this.unsure = Some(unsure);
        }
        this.reload(cx);
      },
    );
    cx.notify();
  }

  fn change_target(&mut self, cx: &mut Context<Self>) {
    let screen = cx.weak_entity();
    let repo = self.target.repo.clone();
    let current = self.target_branch();
    let own = self
      .workspace()
      .map(|w| w.branch_name.clone())
      .unwrap_or_default();
    sheet::open(Some("Change target".into()), cx, move |_, cx| {
      cx.new(|cx| TargetSheet::new(repo, own, current, screen, cx))
    });
  }

  fn set_target(&mut self, branch: String, cx: &mut Context<Self>) {
    let Target { repo, id, .. } = self.target.clone();
    self.mutate(
      "target",
      vec![repo.clone(), id.clone(), branch.clone()],
      TreqCommandRequest::UpdateWorkspace {
        repo,
        workspace: id,
        target_branch: Some(branch),
        title: None,
        description: None,
      },
      "Target changed.",
      cx,
    );
  }

  fn confirm_archive(&mut self, cx: &mut Context<Self>) {
    let Some(status) = self.status.ready() else {
      return;
    };
    if !status.partial.has_changes {
      return self.archive(cx);
    }
    let this = cx.weak_entity();
    sheet::confirm(
      "Archive with uncommitted changes?",
      format!(
        "{} has uncommitted changes. Archiving removes its checkout, so commit them first if you need them.",
        workspaces::title_of(&status.partial.current)
      ),
      "Archive workspace",
      true,
      move |_, cx| {
        if let Err(e) = this.update(cx, |screen, cx| screen.archive(cx)) { log::debug!("Ignored archiving the workspace: the workspace screen closed: {e}"); }
      },
      cx,
    );
  }

  fn archive(&mut self, cx: &mut Context<Self>) {
    let request = TreqCommandRequest::ArchiveWorkspace {
      repo: self.target.repo.clone(),
      workspace: self.target.id.clone(),
    };
    self.leave_after(request, "archive", cx);
  }

  /// Runs a menu mutation, asking first only when it is destructive.
  fn run(&mut self, op: Op, cx: &mut Context<Self>) {
    let Some(workspace) = self.workspace() else {
      return;
    };
    let title = workspaces::title_of(workspace);
    let branch = workspace.branch_name.clone();
    let this = cx.weak_entity();
    let (heading, body, label) = match op {
      Op::DeleteWorkspace => (
        format!("Delete {title}?"),
        format!(
          "Deletes the workspace's checkout and its record. The branch {branch} and its commits stay in the repository."
        ),
        "Delete workspace",
      ),
      _ => (String::new(), String::new(), ""),
    };
    ask_then(
      op,
      heading,
      body,
      label,
      move |cx| {
        if let Err(e) = this.update(cx, |screen, cx| match op {
          Op::Push => screen.push(cx),
          Op::Rebase => screen.rebase(cx),
          Op::DeleteWorkspace => screen.delete(cx),
          _ => {}
        }) {
          log::debug!("Ignored a workspace operation: the workspace screen closed: {e}");
        }
      },
      cx,
    );
  }

  fn delete(&mut self, cx: &mut Context<Self>) {
    let request = TreqCommandRequest::DeleteWorkspace {
      repo: self.target.repo.clone(),
      workspace: self.target.id.clone(),
    };
    self.leave_after(request, "delete", cx);
  }

  /// Runs a mutation that ends the workspace, then returns to the list.
  fn leave_after(
    &mut self,
    request: TreqCommandRequest,
    name: &'static str,
    cx: &mut Context<Self>,
  ) {
    self.busy = Some(name);
    self.message = None;
    self.unsure = None;
    let unsure = Unsure {
      name,
      inputs: Vec::new(),
      request: request.clone(),
      success: String::new(),
      leave: true,
    };
    load::run(cx, remote::mutate(request), |this, outcome, cx| {
      this.busy = None;
      match outcome {
        Ok(Mutation::Applied(_)) => {
          this.changed = true;
          nav::pop(cx);
        }
        other => {
          if matches!(other, Ok(Mutation::Ambiguous(_))) {
            this.unsure = Some(unsure);
          }
          this.message = Some((
            false,
            errors::describe(&mutation_message(&other, "").1).message,
          ))
        }
      }
    });
    cx.notify();
  }

  fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let palette = treq_ui::theme::current(cx);
    let Some(status) = self.status.ready() else {
      return match &self.status {
        Load::Failed(error) => widgets::error_text(errors::describe(error).message, cx),
        _ => widgets::muted("Loading…", cx),
      }
      .px_4()
      .py_2();
    };
    let partial = &status.partial;
    let workspace = &partial.current;
    v_flex()
      .px_4()
      .py_2()
      .gap_2()
      .child(
        h_flex()
          .gap_1()
          .min_w_0()
          .text_sm()
          .child(
            widgets::mono(workspace.branch_name.clone(), cx)
              .min_w_0()
              .truncate(),
          )
          .child(div().text_color(muted).child("→"))
          .child(
            widgets::mono(self.target_branch(), cx)
              .text_color(muted)
              .truncate(),
          ),
      )
      .child(
        h_flex()
          .flex_wrap()
          .gap_2()
          .when(partial.has_conflicts, |row| {
            row.child(
              Badge::new(
                format!("{} conflicted", status.conflicted_files.len().max(1)),
                &palette,
              )
              .tone(Tone::Danger),
            )
          })
          // Uncommitted work is information, not a problem: a neutral badge.
          .child(if partial.has_changes {
            Badge::new("Uncommitted changes", &palette)
          } else {
            Badge::new("Clean", &palette).tone(Tone::Success)
          })
          .when(partial.commits_ahead > 0, |row| {
            row.child(Badge::new(
              format!("↑{} ahead", partial.commits_ahead),
              &palette,
            ))
          })
          .when_some(
            self.pr.ready().and_then(|s| pull_request::tag(s, &palette)),
            |row, tag| {
              row.child(
                div()
                  .id("pr-tag")
                  .child(tag)
                  .on_click(cx.listener(|this, _, _, cx| this.show_pr(cx))),
              )
            },
          ),
      )
  }

  fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = treq_ui::theme::current(cx);
    let running = self.sessions.read(cx).running();
    let (files, conflicts) = self.diff.ready().map_or((0, false), |diff| {
      (
        diff.uncommitted_files.len() + diff.committed_files.len(),
        !diff.conflicted_files.is_empty(),
      )
    });
    let ahead = self.status.ready().map_or(0, |s| s.partial.commits_ahead);
    let view = self.view;
    let this = cx.weak_entity();
    // The workspace's areas, at the bottom in reach of the thumb.
    div().flex_none().child(
      Tabs::new("workspace-tabs", &palette)
        .style(TabsStyle::Bar)
        .tab(counted(
          Tab::new("tab-terminals", "Terminals").icon(theme::ICON_TERMINAL),
          running,
        ))
        .tab({
          let tab = counted(
            Tab::new("tab-changes", "Changes").icon(theme::ICON_FILE_DIFF),
            files,
          );
          if conflicts {
            tab.dot(Tone::Danger, "Conflict")
          } else {
            tab
          }
        })
        .tab(counted(
          Tab::new("tab-commits", "Commits").icon(theme::ICON_COMMIT),
          ahead,
        ))
        .tab(Tab::new("tab-code", "Code").icon(theme::ICON_CODE))
        .selected(VIEWS.iter().position(|v| *v == view).unwrap_or(0))
        .on_select(move |ix, window, cx| {
          if let Err(e) = this.update(cx, |screen, cx| screen.select(VIEWS[ix], window, cx)) {
            log::debug!("Ignored a workspace tab switch: the workspace screen closed: {e}");
          }
        }),
    )
  }

  /// The Changes tab: sections, file cards and each file's diff as a
  /// virtualized list, so only the files near the screen are built.
  fn changes(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let Load::Ready(diff) = &self.diff else {
      let message = match &self.diff {
        Load::Failed(error) => widgets::card(cx).child(widgets::failed(
          "changes-failed",
          error,
          cx.listener(|this, _, _, cx| this.reload(cx)),
          cx,
        )),
        _ => widgets::card(cx).child(widgets::skeleton("changes", 5, cx)),
      };
      return div()
        .id("changes")
        .size_full()
        .overflow_y_scroll()
        .child(widgets::page().child(message))
        .into_any_element();
    };
    let items = change_items(diff);
    widgets::resize(&self.change_rows, items.len());
    self.change_items = items;
    let screen = cx.weak_entity();
    list(self.change_rows.clone(), move |ix, _, cx| {
      screen
        .update(cx, |this, cx| this.change_item(ix, cx))
        .unwrap_or_else(|e| {
          log::debug!("Drawing change row {ix} empty: the screen closed: {e}");
          div().into_any_element()
        })
    })
    .size_full()
    .into_any_element()
  }

  fn change_item(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
    let (Some(item), Load::Ready(diff)) = (self.change_items.get(ix), &self.diff) else {
      return div().into_any_element();
    };
    match *item {
      ChangeItem::Title(section) => {
        let title = match section {
          Section::Conflicts => "Conflicts".to_string(),
          Section::Uncommitted => "Uncommitted".to_string(),
          Section::Committed => format!("On this branch · vs {}", self.target_branch()),
        };
        widgets::section(title, cx).px_4().pt_4().into_any_element()
      }
      ChangeItem::Empty(section) => {
        let message = match section {
          Section::Uncommitted => "No uncommitted changes.",
          _ => "No committed changes yet.",
        };
        div()
          .px_4()
          .pt_2()
          .child(widgets::card(cx).child(widgets::empty(
            gpui_kit::SharedString::from(format!("changes-empty-{}", section as usize)),
            message,
            cx,
          )))
          .into_any_element()
      }
      ChangeItem::Conflict(i, slot) => {
        let t = self.target.clone();
        let row = widgets::row(
          format!("conflict-{i}"),
          diff.conflicted_files[i].clone(),
          Some("Conflicted".into()),
          cx,
        )
        .text_color(cx.theme().danger)
        .on_click(move |_, _, cx| conflicts::open(t.clone(), cx));
        let item = widgets::card_item(row, slot.first, slot.last, cx);
        if slot.first {
          item.pt_2().into_any_element()
        } else {
          item.into_any_element()
        }
      }
      ChangeItem::File { committed, index } => {
        let files = if committed {
          &diff.committed_files
        } else {
          &diff.uncommitted_files
        };
        div()
          .px_4()
          .pt_2()
          .child(self.file_block(&files[index], committed, diff, cx))
          .into_any_element()
      }
      ChangeItem::End => div().h(px(16.)).into_any_element(),
    }
  }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Section {
  Conflicts,
  Uncommitted,
  Committed,
}

/// Where a conflict row sits in its card.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Slot {
  first: bool,
  last: bool,
}

/// One item of the Changes list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ChangeItem {
  Title(Section),
  Empty(Section),
  Conflict(usize, Slot),
  File { committed: bool, index: usize },
  End,
}

/// The Changes tab flattened to list items: a title per section, then its
/// rows or file blocks. The commit bar sits under the list.
fn change_items(diff: &JjRevisionDiff) -> Vec<ChangeItem> {
  let mut items = Vec::new();
  if !diff.conflicted_files.is_empty() {
    items.push(ChangeItem::Title(Section::Conflicts));
    let n = diff.conflicted_files.len();
    items.extend((0..n).map(|i| {
      ChangeItem::Conflict(
        i,
        Slot {
          first: i == 0,
          last: i + 1 == n,
        },
      )
    }));
  }
  items.push(ChangeItem::Title(Section::Uncommitted));
  if diff.uncommitted_files.is_empty() {
    items.push(ChangeItem::Empty(Section::Uncommitted));
  } else {
    items.extend(
      (0..diff.uncommitted_files.len()).map(|index| ChangeItem::File {
        committed: false,
        index,
      }),
    );
  }
  items.push(ChangeItem::Title(Section::Committed));
  if diff.committed_files.is_empty() {
    items.push(ChangeItem::Empty(Section::Committed));
  } else {
    items.extend(
      (0..diff.committed_files.len()).map(|index| ChangeItem::File {
        committed: true,
        index,
      }),
    );
  }
  items.push(ChangeItem::End);
  items
}

impl Render for WorkspaceScreen {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let body = match self.view {
      View::Terminals => self.sessions.clone().into_any_element(),
      View::Changes => v_flex()
        .size_full()
        .child(div().flex_1().min_h_0().child(self.changes(cx)))
        .children(self.changes_footer(cx))
        .into_any_element(),
      View::Commits => match &self.commits {
        Some(commits) => commits.clone().into_any_element(),
        None => div().into_any_element(),
      },
      View::Code => match &self.code {
        Some(code) => code.clone().into_any_element(),
        None => div().into_any_element(),
      },
    };
    let tabs = self.tab_bar(cx);
    let border = cx.theme().border;
    v_flex()
      .size_full()
      .child(self.header(cx))
      .children(self.message.clone().map(|(ok, text)| {
        let line = if ok {
          widgets::muted(text, cx)
        } else {
          widgets::error_text(text, cx)
        };
        let check = self.unsure.is_some().then(|| {
          Button::new("check-again")
            .outline()
            .label("Check again")
            .on_click(cx.listener(|this, _, _, cx| this.check_again(cx)))
            .touch()
        });
        v_flex()
          .gap_2()
          .px_4()
          .pb_2()
          .child(line)
          .children(check.map(|b| h_flex().child(b)))
      }))
      .children(self.busy.map(|name| {
        widgets::muted(
          match name {
            "push" => "Pushing…",
            "rebase" => "Rebasing…",
            "commit" => "Committing…",
            "target" => "Changing target…",
            "archive" => "Archiving…",
            "delete" => "Deleting…",
            "pr" => "Pushing and opening the pull request…",
            "check" => "Checking whether it applied…",
            _ => "Working…",
          },
          cx,
        )
        .px_4()
        .pb_2()
      }))
      .child(
        div()
          .flex_1()
          .min_h_0()
          .border_t_1()
          .border_color(border)
          .child(body),
      )
      .child(tabs)
  }
}

/// Picking the branch a workspace merges into.
struct TargetSheet {
  /// The workspace's own branch, which can't be its target.
  own: String,
  current: String,
  branches: Load<Vec<JjBranch>>,
  screen: WeakEntity<WorkspaceScreen>,
}

impl TargetSheet {
  fn new(
    repo: String,
    own: String,
    current: String,
    screen: WeakEntity<WorkspaceScreen>,
    cx: &mut Context<Self>,
  ) -> Self {
    load::run(
      cx,
      remote::read::<Vec<JjBranch>>(TreqCommandRequest::ListBranches { repo }),
      |this, result, cx| {
        this.branches = Load::from_result(result);
        cx.notify();
      },
    );
    Self {
      own,
      current,
      branches: Load::Loading,
      screen,
    }
  }
}

impl Render for TargetSheet {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    match &self.branches {
      Load::Idle | Load::Loading => div().child(widgets::skeleton("branches", 5, cx)),
      Load::Failed(error) => div().child(
        widgets::empty("branches-failed", errors::describe(error).message, cx)
          .error(true)
          .icon(treq_ui::theme::ICON_CIRCLE_ALERT),
      ),
      Load::Ready(branches) => v_flex().children(
        branches
          .iter()
          .filter(|b| b.name != self.own)
          .enumerate()
          .map(|(i, branch)| {
            let name = branch.name.clone();
            let current = name == self.current;
            let screen = self.screen.clone();
            widgets::choice(format!("target-{i}"), name.clone(), None, current, cx).on_click(
              move |_, _, cx| {
                sheet::close(cx);
                if !current {
                  let name = name.clone();
                  if let Err(e) = screen.update(cx, |screen, cx| screen.set_target(name, cx)) {
                    log::debug!("Ignored a target branch change: the workspace screen closed: {e}");
                  }
                }
              },
            )
          }),
      ),
    }
  }
}

/// Jump to another workspace in this repository.
fn switcher(repo: String, current: String, cx: &mut App) {
  sheet::open(Some("Workspaces".into()), cx, move |_, cx| {
    cx.new(|cx| {
      load::run(
        cx,
        workspaces::load_summaries(repo.clone(), true),
        |this: &mut Switcher, result, cx| {
          this.list = Load::from_result(result);
          cx.notify();
        },
      );
      // The list as last read shows until the fresh one is back.
      let list =
        remote::last(&workspaces::summaries_request(&repo)).map_or(Load::Loading, Load::Ready);
      Switcher {
        repo,
        current,
        list,
      }
    })
  });
}

struct Switcher {
  repo: String,
  current: String,
  list: Load<Vec<WorkspaceSummary>>,
}

impl Render for Switcher {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = treq_ui::theme::current(cx);
    let list = match &self.list {
      Load::Idle | Load::Loading => return div().child(widgets::skeleton("switcher", 5, cx)),
      Load::Failed(error) => {
        return div().child(
          widgets::empty("switcher-failed", errors::describe(error).message, cx)
            .error(true)
            .icon(treq_ui::theme::ICON_CIRCLE_ALERT),
        )
      }
      Load::Ready(list) => list,
    };
    let repo = self.repo.clone();
    v_flex()
      .children(workspaces::stack_order(list).into_iter().map(|entry| {
        let summary = &list[entry.index];
        let workspace = &summary.workspace;
        let id = workspace.id.to_string();
        let title = workspaces::title_of(workspace);
        let current = id == self.current;
        let repo = repo.clone();
        widgets::row(
          format!("switch-workspace-{}", entry.index),
          title.clone(),
          Some(workspace.branch_name.clone().into()),
          cx,
        )
        .pl(px(16. + 16. * entry.depth as f32))
        .when(current, |row| row.bg(palette.selected()))
        .on_click(move |_, _, cx| {
          sheet::close(cx);
          if !current {
            replace(repo.clone(), id.clone(), title.clone(), cx);
          }
        })
      }))
      .child(
        widgets::row("switch-all-workspaces", "All workspaces", None, cx).on_click(|_, _, cx| {
          sheet::close(cx);
          nav::pop(cx);
        }),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn change(status: &str, lines: usize, previous: Option<&str>) -> JjFileChange {
    JjFileChange {
      path: "src/a.rs".into(),
      status: status.into(),
      previous_path: previous.map(str::to_string),
      changed_line_count: lines,
      diff_deferred: false,
      content_id: None,
      mode_change: None,
    }
  }

  #[core::prelude::v1::test]
  fn uncounted_files_show_no_line_count() {
    assert_eq!(change_detail(&change("M", 0, None)), "Modified");
    assert_eq!(change_detail(&change("A", 1, None)), "Added · 1 line");
    assert_eq!(
      change_detail(&change("R", 12, Some("src/b.rs"))),
      "Renamed · from src/b.rs · 12 lines"
    );
  }

  fn file(path: &str) -> JjFileChange {
    JjFileChange {
      path: path.into(),
      ..change("M", 1, None)
    }
  }

  fn revision(conflicted: usize, uncommitted: usize, committed: usize) -> JjRevisionDiff {
    let files = |n: usize| (0..n).map(|i| file(&format!("f{i}"))).collect::<Vec<_>>();
    JjRevisionDiff {
      committed_files: files(committed),
      hunks_by_file: Vec::new(),
      uncommitted_files: files(uncommitted),
      conflicted_files: (0..conflicted).map(|i| format!("c{i}")).collect(),
      too_large_to_render: false,
      render_block_reason: None,
      working_copy_token: None,
    }
  }

  #[core::prelude::v1::test]
  fn changes_flatten_to_titled_sections() {
    let file = |committed, index| ChangeItem::File { committed, index };
    assert_eq!(
      change_items(&revision(1, 2, 1)),
      vec![
        ChangeItem::Title(Section::Conflicts),
        ChangeItem::Conflict(
          0,
          Slot {
            first: true,
            last: true
          }
        ),
        ChangeItem::Title(Section::Uncommitted),
        file(false, 0),
        file(false, 1),
        ChangeItem::Title(Section::Committed),
        file(true, 0),
        ChangeItem::End,
      ]
    );
    assert_eq!(
      change_items(&revision(0, 0, 0)),
      vec![
        ChangeItem::Title(Section::Uncommitted),
        ChangeItem::Empty(Section::Uncommitted),
        ChangeItem::Title(Section::Committed),
        ChangeItem::Empty(Section::Committed),
        ChangeItem::End,
      ]
    );
  }
}
