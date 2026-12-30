//! The workspace Code tab (`ShowWorkspace`'s Overview): the workspace's
//! title, its action row (Agent, alerts, Go to file), description and stack, its files (and, on home, the README), and its commit
//! history in a column on the right.
//!
//! Drawn from the backend directly ([`code_data`]). What stays React's goes
//! back to it as screen actions: opening a file or folder in the file
//! browser, the Commits and Changes tabs, Cmd+P's picker, moving to another
//! workspace, and the agent terminal a new task starts in.
//!
//! [`code_data`]: super::code_data

use crate::gpui_shell::actions;
use crate::gpui_shell::native::Toast;
use crate::gpui_shell::ui::radius;
use crate::gpui_shell::ui::{zpx, DismissExt as _};
use crate::result_ext::ResultExt;
use gpui_kit::base::ObservedElement;
use std::{
  cell::{Cell, RefCell},
  collections::HashMap,
  ops::Range,
  rc::Rc,
  sync::{Arc, LazyLock},
  time::Duration,
};
use treq_ui::SelectorExt as _;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
  input::{Escape, Textarea, TextareaState},
  text::{TextView, TextViewState, TextViewStyle},
};
use serde_json::json;
use tauri_plugin_gpui::gpui::{
  self, anchored, deferred, div, prelude::*, px, relative, rems, Animation, AnimationExt as _,
  AnyElement, App, Context, Div, Entity, FontWeight, Hsla, KeyDownEvent, Pixels, Role,
  ScrollHandle, SharedString, Stateful, Subscription, Window,
};

use super::{
  code_data::{
    self, description, diff_stats, display_title, group_by_day, headline, history_commits,
    looks_like_markdown, task_settings, workspace_stack, Agent, AlertState, CodeAlert, CodeHost,
    Overview, StackChange, TaskSettings, REMOTE_FILE_TREE_REASON,
  },
  merge::full_path,
  prefetch, ActionSink, ScreenAction, SendsActions,
};
use crate::{
  core::{
    pr_sync::{self, SyncState},
    rebase_guard::RebaseHold,
    running_checks::{CheckRun, ChecksTarget},
    stack_order::Reorder,
    WorkspaceEntry,
  },
  github::PrInfo,
  github_stack::GhStack,
  gpui_shell::{
    checks_run,
    confirm::{self, Question},
    native::NativeEvent,
    popup::{PopupSink, Side, TooltipContent},
    theme::{self, Palette},
    time,
    tooltips::{HasTooltips, Tooltips},
    ui::{self, Button, Size, TextSize, Variant},
  },
  jj::{JjLogCommit, JjLogResult},
  local_db::{PrSyncRecord, Workspace},
};

/// `LinearCommitHistory`'s page size.
const HISTORY_PAGE: usize = 14;
const STACK_DOCS_PATH: &str = "/docs/concepts/workspaces#stacks-and-rebasing";
/// The Code tab's content stops growing past this width.
const CONTENT_MAX_W: f32 = 1280.;
/// The narrowest the description column and the files column get side by
/// side; narrower, the files wrap below.
const MAIN_MIN_W: f32 = 480.;
const SIDE_MIN_W: f32 = 280.;
/// A root of at most this many entries draws every row.
const ENTRIES_ALL: usize = 200;
/// How often a pending or running setup script's status is read again.
const SETUP_POLL: Duration = Duration::from_millis(1500);
/// Rows drawn past each edge of the viewport.
const ENTRIES_OVERSCAN: usize = 20;
/// The Commits column's default width, how far its edge drags, and the
/// setting that keeps it.
const HISTORY_WIDTH: f32 = 240.;
const MIN_HISTORY_WIDTH: f32 = 220.;
const MAX_HISTORY_WIDTH: f32 = 600.;
const HISTORY_WIDTH_KEY: &str = "code_history_width";

/// The Commits column's edge being dragged.
#[derive(Clone, Copy)]
struct HistoryResize;

impl Render for HistoryResize {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    gpui::Empty
  }
}

/// What the workspace header already read, which the tab draws from too.
#[derive(Debug, Clone)]
pub struct Parent {
  pub repo_path: String,
  /// `None` for the home repository.
  pub workspace: Option<Workspace>,
  /// The workspace status's conflicted files.
  pub conflicted_files: Vec<String>,
  /// `defaultTargetBranch`: the stack's base.
  pub default_branch: String,
  /// Bumped when React refreshes its caches, so the tab reads again.
  pub revision: u64,
  /// The repository is remote: local-only actions stay hidden.
  pub remote: bool,
}

impl PartialEq for Parent {
  fn eq(&self, other: &Self) -> bool {
    self.repo_path == other.repo_path
      && self.remote == other.remote
      && self.conflicted_files == other.conflicted_files
      && self.default_branch == other.default_branch
      && self.revision == other.revision
      && self.workspace == other.workspace
  }
}

/// Tells React what the tab changed.
fn tell(host: &dyn CodeHost, event: NativeEvent) {
  super::workspace_data::WorkspaceHost::notify(host, event);
}

impl Parent {
  pub(super) fn key(&self) -> (String, Option<i64>) {
    (
      self.repo_path.clone(),
      self.workspace.as_ref().map(|w| w.id),
    )
  }

  pub(super) fn workspace_id(&self) -> Option<i64> {
    self.workspace.as_ref().map(|w| w.id)
  }

  /// `workingDirectory`.
  pub(super) fn working_directory(&self) -> String {
    self
      .workspace
      .as_ref()
      .map_or_else(|| self.repo_path.clone(), full_path)
  }
}

/// A stack row with its lines changed.
/// What the stack card shows from the workspace header.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StackCard {
  pub branch: String,
  pub target: Option<super::workspace::Target>,
  /// Stack on this…'s tooltip; `None` hides the button.
  pub stack_tooltip: Option<String>,
}

/// The header's part of the Code tab: the stack card's data, and where the
/// header's popovers anchor.
#[derive(Clone, Default)]
pub struct CodeChrome {
  pub card: Rc<RefCell<StackCard>>,
  pub bounds: Rc<RefCell<HashMap<SharedString, gpui::Bounds<Pixels>>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StackRow {
  pub workspace: Workspace,
  pub current: bool,
  pub stats: (u32, u32),
  pub pr: Option<PrInfo>,
}

/// A stack row's pull request: its number in its state's colour.
fn pr_chip(pr: &PrInfo, p: &Palette) -> impl IntoElement {
  let (state, tone) = match pr.state.to_uppercase().as_str() {
    "OPEN" if pr.is_draft => ("draft", ui::Tone::Neutral),
    "OPEN" => ("open", ui::Tone::GitOpen),
    "MERGED" => ("merged", ui::Tone::GitMerged),
    _ => ("closed", ui::Tone::GitClosed),
  };
  div()
    .selector(format!("workspace-stack-pr-{}", pr.number))
    .role(Role::Status)
    .aria_label(format!("Pull request #{}, {state}", pr.number))
    .child(ui::Badge::new(format!("#{}", pr.number), p).tone(tone))
}

/// What a GitHub stack becomes once a reorder moves one of its workspaces.
struct Relink {
  /// Each moved branch's new pull request base.
  bases: Vec<(String, String)>,
  /// The open pull requests, bottom first.
  prs: Vec<u64>,
}

/// [`Relink`] for moving workspace `id` by `how` on `rows` (tip first), the
/// order `core::stack_order` leaves: the taken-out workspace's pull request
/// goes onto `default_branch`.
fn relink(rows: &[StackRow], id: i64, how: Reorder, default_branch: &str) -> Relink {
  let mut order: Vec<&StackRow> = rows.iter().rev().collect();
  let base = order
    .first()
    .and_then(|r| r.workspace.target_branch.clone())
    .unwrap_or_else(|| default_branch.to_string());
  let mut out = None;
  if let Some(i) = order.iter().position(|r| r.workspace.id == id) {
    match how {
      Reorder::Up if i + 1 < order.len() => order.swap(i, i + 1),
      Reorder::Down if i > 0 => order.swap(i, i - 1),
      Reorder::Out => out = Some(order.remove(i)),
      _ => {}
    }
  }
  let below = std::iter::once(base).chain(order.iter().map(|r| r.workspace.branch_name.clone()));
  let mut bases: Vec<(String, String)> = order
    .iter()
    .zip(below)
    .filter(|(r, below)| r.workspace.target_branch.as_deref() != Some(below.as_str()))
    .map(|(r, below)| (r.workspace.branch_name.clone(), below))
    .collect();
  bases.extend(out.map(|r| (r.workspace.branch_name.clone(), default_branch.to_string())));
  let prs = order
    .iter()
    .filter_map(|r| r.pr.as_ref())
    .filter(|pr| pr.state.eq_ignore_ascii_case("open"))
    .map(|pr| pr.number)
    .collect();
  Relink { bases, prs }
}

/// The pull request the stack card speaks for: the shown workspace's, else
/// the first row's that has one.
fn stack_pr(rows: &[StackRow]) -> Option<&PrInfo> {
  rows
    .iter()
    .filter(|r| r.current)
    .chain(rows)
    .find_map(|r| r.pr.as_ref())
}

/// What [`CodeView::load`] reads, all at once.
struct Read {
  overview: Overview,
  setup: Option<crate::core::SetupScriptStatus>,
  /// The Logs preview is on, so the setup alert can open its logs.
  logs: bool,
  history: Result<JjLogResult, String>,
  stack: Option<Vec<StackRow>>,
  settings: TaskSettings,
  pr_sync: PrSyncRead,
  rebase_hold: Option<RebaseHold>,
  branch_deleted: bool,
}

/// The workspace's PR sync record, and when its read started: reads land out
/// of order, and only one that started later may replace what shows.
type PrSyncRead = (u64, Option<PrSyncRecord>);

fn read_pr_sync(host: &dyn CodeHost, parent: &Parent) -> PrSyncRead {
  static STARTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
  let started = STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  let record = parent
    .workspace_id()
    .and_then(|id| host.pr_sync(&parent.repo_path, id));
  (started, record)
}

impl Read {
  /// Reads everything the tab shows for `parent`, `limit` commits of the
  /// home repository's history. Blocks.
  fn of(host: &dyn CodeHost, parent: &Parent, limit: usize) -> Self {
    // Independent reads: run them side by side.
    std::thread::scope(|scope| {
      let overview = scope.spawn(|| host.overview(&parent.repo_path, parent.workspace_id()));
      let history = scope.spawn(|| read_history(host, parent, limit));
      let stack = scope.spawn(|| read_stack(host, parent));
      let setup = scope.spawn(|| {
        parent
          .workspace_id()
          .and_then(|id| host.setup(&parent.repo_path, id))
      });
      let settings = task_settings(host, &parent.repo_path);
      let pr_sync = read_pr_sync(host, parent);
      let rebase_hold = parent
        .workspace_id()
        .and_then(|id| host.rebase_hold(&parent.repo_path, id));
      let branch_deleted = parent
        .workspace_id()
        .is_some_and(|id| host.branch_deleted(&parent.repo_path, id));
      let logs = host.logs_enabled();
      Read {
        overview: Overview::or_unavailable(super::joined(overview)),
        logs,
        setup: super::joined(setup),
        history: super::joined(history),
        stack: super::joined(stack),
        settings,
        pr_sync,
        rebase_hold,
        branch_deleted,
      }
    })
  }
}

/// The commit history column: `limit` commits of the home repository, a
/// page of a workspace's.
fn read_history(host: &dyn CodeHost, parent: &Parent, limit: usize) -> Result<JjLogResult, String> {
  let home = parent.workspace.is_none();
  host.commits(
    &parent.repo_path,
    parent.workspace_id(),
    true,
    Some(if home { limit } else { HISTORY_PAGE }),
  )
}

/// The workspace's stack with each row's diff stats; `None` at home.
fn read_stack(host: &dyn CodeHost, parent: &Parent) -> Option<Vec<StackRow>> {
  let current = parent.workspace.as_ref()?;
  let workspaces = host.workspaces(&parent.repo_path).unwrap_or_default();
  // A workspace outside any stack is a stack of one.
  let stack = workspace_stack(&workspaces, current.id, &parent.default_branch)
    .unwrap_or_else(|| vec![(current.clone(), true)]);
  // Each row's commits are an independent read: read them all at once.
  Some(std::thread::scope(|scope| {
    #[expect(
      clippy::needless_collect,
      reason = "every read starts before the first is joined"
    )]
    let reads: Vec<_> = stack
      .into_iter()
      .map(|(workspace, current)| {
        let (id, branch) = (workspace.id, workspace.branch_name.clone());
        let read = scope.spawn(move || {
          let stats = host
            .commits(&parent.repo_path, Some(id), false, None)
            .map(|log| diff_stats(&log.commits))
            .unwrap_or_default();
          let pr = host.pr_cache(&parent.repo_path, &branch).pr.flatten();
          (stats, pr)
        });
        (workspace, current, read)
      })
      .collect();
    reads
      .into_iter()
      .map(|(workspace, current, read)| {
        let (stats, pr) = super::joined(read);
        StackRow {
          workspace,
          current,
          stats,
          pr,
        }
      })
      .collect()
  }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
  /// The description editor's Save options.
  SaveDescription,
  /// The description's Sync options: keep the local text or GitHub's.
  SyncDescription,
  /// The stack card's level button: the stack on GitHub.
  Stack,
  /// A stack row's ⋯ button: that workspace's place in the stack.
  StackRow(i64),
}

/// Which side of a local draft the title and description card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AboutTab {
  #[default]
  Draft,
  GitHub,
}

pub struct CodeView {
  host: Arc<dyn CodeHost>,
  react: ActionSink,
  pub(super) parent: Parent,
  /// The workspace the tab moves to once [`CodeView::load`] reads it.
  next: Option<Parent>,
  /// Other workspaces read ahead of a switch to them (`prefetch`).
  prefetched: prefetch::Lru<(String, Option<i64>), (Parent, Read)>,
  dark: bool,
  tips: Tooltips,
  pub(super) overview: Option<Overview>,
  /// Shared, so a frame takes it without copying every commit.
  pub(super) history: Option<Rc<JjLogResult>>,
  pub(super) history_limit: usize,
  history_loading: bool,
  /// The Commits column's width, and whether its edge is being dragged.
  history_width: f32,
  history_resizing: bool,
  /// Why the last commit read failed, while there is no history to show.
  history_error: Option<String>,
  /// The failed read's message, read-only so it can be copied into a report.
  history_error_text: Option<Entity<TextareaState>>,
  /// Whether "Show error" has the error's popover open.
  history_error_open: bool,
  /// The failed file read's message, read-only so it can be copied.
  files_error_text: Option<Entity<TextareaState>>,
  /// Whether the files panel's "Show error" has its popover open.
  files_error_open: bool,
  /// Whether the alerts button has its popover open.
  status_open: bool,
  pub(super) stack: Option<Vec<StackRow>>,
  /// The native GitHub stack the stack's pull requests are in.
  github_stack: Option<GhStack>,
  /// Whether `gh stack` is installed, once read.
  stack_cli: Option<bool>,
  /// A change to the GitHub stack is running.
  stack_busy: bool,
  /// The open confirmation, such as merging the stack.
  confirm: Option<confirm::Pending<Self>>,
  pub(super) settings: Option<TaskSettings>,
  pub(super) menu: Option<Menu>,
  /// The title being edited, and its editor.
  chrome: CodeChrome,
  /// The description being edited, and its editor.
  pub(super) description_draft: Option<Entity<TextareaState>>,
  saving_description: bool,
  /// The PR text last copied into the workspace, as the latest-started
  /// read found it; [`Self::pr_sync`] checks the shown workspace against it.
  pr_sync: PrSyncRead,
  /// Why the workspace's last rebase was held back (`core::rebase_guard`).
  rebase_hold: Option<RebaseHold>,
  /// The workspace's branch is gone, as after its PR merged.
  branch_deleted: bool,
  resyncing: bool,
  /// The card's tab while a local draft differs from the pull request, and
  /// the PR's title and body as the GitHub tab last read them.
  about_tab: AboutTab,
  pr_text: Option<(String, String)>,
  syncing_submodule: bool,
  /// The workspace setup script's status, and whether the Logs tab is
  /// there to show its output.
  setup: Option<crate::core::SetupScriptStatus>,
  logs_enabled: bool,
  /// The file list shows its untouched entries.
  show_untouched: bool,
  /// The tab's scroll, and where the root's entry rows sit in it.
  scroll: ScrollHandle,
  entry_rows: Rc<EntryRows>,
  _subscriptions: Vec<Subscription>,
}

/// Where the root's entry rows sit, measured as they draw, so a root of
/// thousands of entries draws only the rows near the viewport: drawing all
/// of 5,000 took most of a second a frame (debug).
#[derive(Default)]
struct EntryRows {
  /// A row's height with its top border (every row but the first).
  pitch: Cell<Option<Pixels>>,
  /// The first row's top in the scrolled content.
  top: Cell<Option<Pixels>>,
}

impl EntryRows {
  /// The rows of `count` to draw while `scroll` shows what it does.
  fn shown(&self, count: usize, scroll: &ScrollHandle) -> Range<usize> {
    if count <= ENTRIES_ALL {
      return 0..count;
    }
    let (Some(pitch), Some(top)) = (self.pitch.get(), self.top.get()) else {
      return 0..ENTRIES_ALL;
    };
    let pitch = f32::from(pitch).max(1.);
    // A scroll past the end draws where layout clamps it, not a frame later.
    let offset = (-scroll.offset().y).min(scroll.max_offset().y);
    let from = f32::from(offset - top);
    let to = from + f32::from(scroll.bounds().size.height);
    let first = ((from / pitch).floor().max(0.) as usize).saturating_sub(ENTRIES_OVERSCAN);
    let last = ((to / pitch).ceil().max(0.) as usize + ENTRIES_OVERSCAN).min(count);
    first.min(last)..last
  }
}

impl HasTooltips for CodeView {
  fn tooltips(&mut self) -> &mut Tooltips {
    &mut self.tips
  }
}

impl SendsActions for CodeView {
  fn sink(&self) -> &ActionSink {
    &self.react
  }
}

impl CodeView {
  pub fn new(
    parent: Parent,
    host: Arc<dyn CodeHost>,
    react: ActionSink,
    popups: PopupSink,
    chrome: CodeChrome,
    dark: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    let mut this = Self {
      host,
      react,
      parent,
      next: None,
      prefetched: prefetch::Lru::new(2),
      dark,
      tips: Tooltips::new(popups, dark),
      overview: None,
      history: None,
      history_limit: HISTORY_PAGE,
      history_loading: false,
      history_width: HISTORY_WIDTH,
      history_resizing: false,
      history_error: None,
      history_error_text: None,
      history_error_open: false,
      files_error_text: None,
      files_error_open: false,
      status_open: false,
      stack: None,
      github_stack: None,
      stack_cli: None,
      stack_busy: false,
      confirm: None,
      settings: None,
      menu: None,
      chrome,
      description_draft: None,
      saving_description: false,
      pr_sync: (0, None),
      rebase_hold: None,
      branch_deleted: false,
      resyncing: false,
      about_tab: AboutTab::Draft,
      pr_text: None,
      syncing_submodule: false,
      setup: None,
      logs_enabled: false,
      show_untouched: false,
      scroll: ScrollHandle::new(),
      entry_rows: Rc::default(),
      _subscriptions: Vec::new(),
    };
    this.load(cx);
    this.hydrate_history_width(cx);
    this
  }

  /// The Commits column's width as last left.
  fn hydrate_history_width(&mut self, cx: &mut Context<Self>) {
    self.read(
      |host, _| {
        host
          .settings(&[HISTORY_WIDTH_KEY.to_string()])
          .ok()
          .and_then(|mut v| v.remove(HISTORY_WIDTH_KEY).flatten())
          .and_then(|w| w.parse::<f32>().ok())
      },
      |view, width, _| {
        if let Some(width) = width.filter(|w| w.is_finite()) {
          if !view.history_resizing {
            view.history_width = width.round().clamp(MIN_HISTORY_WIDTH, MAX_HISTORY_WIDTH);
          }
        }
      },
      cx,
    );
  }

  /// Keeps the Commits column's width for the next window and launch.
  fn save_history_width(&mut self, cx: &mut Context<Self>) {
    let width = (self.history_width as i64).to_string();
    let host = self.host.clone();
    cx.background_spawn(async move {
      if let Err(err) = host.set_settings(&[(HISTORY_WIDTH_KEY.to_string(), width)]) {
        log::warn!("Failed to save the commits width: {err}");
      }
    })
    .detach();
  }

  /// Ends a drag of the Commits column's edge, keeping the width.
  fn finish_history_resize(&mut self, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.history_resizing) {
      self.save_history_width(cx);
      cx.notify();
    }
  }

  /// The Commits column, with a handle on its left edge that drags its width.
  fn history_column(
    &mut self,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let palette = *p;
    let handle = div()
      .selector("code-history-resize")
      .absolute()
      .top_0()
      .bottom_0()
      .left_0()
      .w(zpx(4.))
      .cursor_ew_resize()
      .when(self.history_resizing, |this| this.bg(palette.primary))
      .hover(move |style| style.bg(palette.handle_hover()))
      .on_drag(HistoryResize, |drag, _, _, cx| cx.new(|_| *drag))
      .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
        cx.stop_propagation();
        if event.click_count() >= 2 {
          this.history_width = HISTORY_WIDTH;
          this.save_history_width(cx);
          cx.notify();
        }
      }));
    div()
      .selector("code-history")
      .relative()
      .w(zpx(self.history_width))
      .flex_none()
      .h_full()
      .bg(p.muted.opacity(0.2))
      .child(self.history(p, window, cx))
      .child(handle)
      .on_drag_move(
        cx.listener(|this, event: &gpui::DragMoveEvent<HistoryResize>, _, cx| {
          let width = f32::from(event.bounds.right() - event.event.position.x)
            .round()
            .clamp(MIN_HISTORY_WIDTH, MAX_HISTORY_WIDTH);
          if this.history_width != width || !this.history_resizing {
            this.history_width = width;
            this.history_resizing = true;
            cx.notify();
          }
        }),
      )
      .on_mouse_up_out(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| this.finish_history_resize(cx)),
      )
      .on_mouse_up(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| this.finish_history_resize(cx)),
      )
  }

  pub fn set_parent(&mut self, parent: Parent, dark: bool, cx: &mut Context<Self>) {
    if self.dark != dark {
      self.dark = dark;
      self.tips.dark = dark;
      cx.notify();
    }
    let current = self.next.as_ref().unwrap_or(&self.parent);
    if current == &parent {
      return;
    }
    // Conflicted files or the workspace record changing alone (a late header read) don't reread.
    let reread = current.key() != parent.key()
      || current.revision != parent.revision
      || current.default_branch != parent.default_branch;
    // A new title or description, edited or synced from the PR, can start or stop following it.
    let text = |p: &Parent| {
      p.workspace
        .as_ref()
        .map(|w| (w.title.clone(), w.description.clone()))
    };
    let resync = !reread && text(current) != text(&parent);
    if parent.key() != self.parent.key() {
      // Another workspace swaps in one frame once read (`apply`), so the tab never draws empty.
      let now = cx.background_executor().now();
      let ahead = self
        .prefetched
        .take_fresh(&parent.key(), now)
        .filter(|(read, _)| {
          read.revision == parent.revision && read.default_branch == parent.default_branch
        });
      self.next = Some(parent);
      if let Some((read_for, read)) = ahead {
        self.apply(read_for, read, cx);
      }
    } else {
      self.next = None;
      self.parent = parent;
      cx.notify();
    }
    if reread {
      self.load(cx);
    } else if resync {
      self.read(read_pr_sync, |view, read, _| view.take_pr_sync(read), cx);
    }
  }

  /// Reads everything the tab shows off the main thread and applies it in
  /// one go, so the tab never draws half of a read.
  fn load(&mut self, cx: &mut Context<Self>) {
    let host = self.host.clone();
    let parent = self.next.clone().unwrap_or_else(|| self.parent.clone());
    let limit = if self.next.is_some() {
      HISTORY_PAGE
    } else {
      self.history_limit
    };
    self.history_loading = true;
    cx.spawn(async move |this, cx| {
      let read = cx
        .background_spawn(async move {
          let read = Read::of(host.as_ref(), &parent, limit);
          (parent, read)
        })
        .await;
      this
        .update(cx, |view, cx| view.apply(read.0, read.1, cx))
        .ignore_closed();
    })
    .detach();
  }

  /// Reads workspace `parent` ahead of a switch to it, which then draws at
  /// once (`set_parent`). Nothing on screen changes.
  pub(super) fn prefetch(&mut self, parent: Parent, cx: &mut Context<Self>) {
    let now = cx.background_executor().now();
    let current = self.next.as_ref().unwrap_or(&self.parent);
    if parent.key() == current.key() || self.prefetched.has_fresh(&parent.key(), now) {
      return;
    }
    let host = self.host.clone();
    cx.spawn(async move |this, cx| {
      let read = cx
        .background_spawn(async move {
          let read = Read::of(host.as_ref(), &parent, HISTORY_PAGE);
          (parent, read)
        })
        .await;
      this
        .update(cx, |view, cx| {
          let now = cx.background_executor().now();
          view.prefetched.insert(read.0.key(), now, read);
        })
        .ignore_closed();
    })
    .detach();
  }

  /// It shows its workspace's read, with no other workspace's on the way.
  pub(super) fn ready(&self) -> bool {
    self.next.is_none() && self.overview.is_some()
  }

  /// Reads the tab again, drawing what it has meanwhile.
  pub(super) fn revalidate(&mut self, cx: &mut Context<Self>) {
    self.load(cx);
  }

  /// Shows what [`Self::load`] read for `parent`, unless the tab moved on to
  /// another workspace meanwhile.
  fn apply(&mut self, parent: Parent, read: Read, cx: &mut Context<Self>) {
    let moved = match &self.next {
      Some(next) if next.key() == parent.key() => {
        self.parent = self.next.take().unwrap_or(parent);
        self.history_limit = HISTORY_PAGE;
        self.description_draft = None;
        self.about_tab = AboutTab::Draft;
        self.pr_text = None;
        self.menu = None;
        self.history = None;
        self.history_error = None;
        self.history_error_open = false;
        self.files_error_open = false;
        self.show_untouched = false;
        true
      }
      None if self.parent.key() == parent.key() => false,
      _ => return,
    };
    // A revalidation that finds what already shows draws nothing new.
    let unchanged = !moved
      && !(self.history_loading && self.history_limit > HISTORY_PAGE)
      && self.overview.as_ref() == Some(&read.overview)
      && self.history.as_deref() == read.history.as_ref().ok()
      && self.history_error.is_none()
      && self.stack == read.stack
      && self.settings.as_ref() == Some(&read.settings)
      && self.pr_sync.1 == read.pr_sync.1
      && self.rebase_hold == read.rebase_hold
      && self.branch_deleted == read.branch_deleted
      && self.setup == read.setup
      && self.logs_enabled == read.logs;
    self.overview = Some(read.overview);
    self.logs_enabled = read.logs;
    self.set_setup(read.setup, cx);
    self.set_history(read.history);
    if moved {
      self.github_stack = None;
    }
    self.stack = read.stack;
    self.load_github_stack(cx);
    self.settings = Some(read.settings);
    self.take_pr_sync(read.pr_sync);
    self.rebase_hold = read.rebase_hold;
    self.branch_deleted = read.branch_deleted;
    if !unchanged {
      cx.notify();
    }
  }

  /// Reads the stack's GitHub stack after the rest: it waits on the network.
  /// Draws only when it changed, so an unchanged revalidation draws nothing.
  fn load_github_stack(&mut self, cx: &mut Context<Self>) {
    let Some(number) = self.stack.as_deref().and_then(stack_pr).map(|pr| pr.number) else {
      self.github_stack = None;
      return;
    };
    let (host, parent) = (self.host.clone(), self.parent.clone());
    let key = parent.key();
    let read_cli = self.stack_cli.is_none();
    cx.spawn(async move |this, cx| {
      let (stack, cli) = cx
        .background_spawn(async move {
          let cli = read_cli.then(|| host.stack_cli_installed());
          (host.github_stack(&parent.repo_path, number), cli)
        })
        .await;
      this
        .update(cx, |view, cx| {
          if cli.is_some() {
            view.stack_cli = cli;
          }
          if view.parent.key() == key && view.github_stack != stack {
            view.github_stack = stack;
            cx.notify();
          }
        })
        .ignore_closed();
    })
    .detach();
  }

  /// Runs `read` off the main thread, then `apply`s it unless the tab moved
  /// to another workspace meanwhile.
  fn read<T: Send + 'static>(
    &self,
    read: impl FnOnce(&dyn CodeHost, &Parent) -> T + Send + 'static,
    apply: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    cx: &mut Context<Self>,
  ) {
    let (host, parent) = (self.host.clone(), self.parent.clone());
    let key = parent.key();
    cx.spawn(async move |this, cx| {
      let value = cx
        .background_spawn(async move { read(host.as_ref(), &parent) })
        .await;
      this
        .update(cx, |view, cx| {
          if view.parent.key() == key {
            apply(view, value, cx);
            cx.notify();
          }
        })
        .ignore_closed();
    })
    .detach();
  }

  /// Shows the setup script's status; reads it again while it has not
  /// finished.
  fn set_setup(&mut self, setup: Option<crate::core::SetupScriptStatus>, cx: &mut Context<Self>) {
    let unfinished = setup
      .as_ref()
      .is_some_and(|s| s.configured && matches!(s.status.as_str(), "pending" | "running"));
    self.setup = setup;
    if unfinished {
      let key = self.parent.key();
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(SETUP_POLL).await;
        this
          .update(cx, |view, cx| {
            if view.parent.key() == key {
              view.load_setup(cx);
            }
          })
          .ignore_closed();
      })
      .detach();
    }
  }

  fn load_setup(&mut self, cx: &mut Context<Self>) {
    self.read(
      |host, parent| {
        parent
          .workspace_id()
          .and_then(|id| host.setup(&parent.repo_path, id))
      },
      |view, setup, cx| view.set_setup(setup, cx),
      cx,
    );
  }

  /// Runs the setup script again, then reads its status.
  fn rerun_setup(&mut self, cx: &mut Context<Self>) {
    let Some(workspace) = self.parent.workspace.clone() else {
      return;
    };
    let target = ChecksTarget {
      repo_path: self.parent.repo_path.clone(),
      workspace_id: workspace.id,
      workspace_path: full_path(&workspace),
    };
    let (host, view) = (self.host.clone(), cx.weak_entity());
    let repo_path = target.repo_path.clone();
    checks_run::start(
      cx,
      target,
      CheckRun::Setup,
      move |target, _| host.run_setup(target),
      move |_, cx| {
        view
          .update(cx, |view, cx| {
            tell(
              view.host.as_ref(),
              NativeEvent::WorkspaceChanged { repo_path },
            );
            view.load_setup(cx);
          })
          .ignore_closed();
      },
    );
    cx.notify();
  }

  fn load_overview(&mut self, cx: &mut Context<Self>) {
    self.read(
      |host, parent| {
        Overview::or_unavailable(host.overview(&parent.repo_path, parent.workspace_id()))
      },
      |view, overview, _| view.overview = Some(overview),
      cx,
    );
  }

  fn load_history(&mut self, cx: &mut Context<Self>) {
    self.history_loading = true;
    let limit = self.history_limit;
    self.read(
      move |host, parent| read_history(host, parent, limit),
      |view, history, _| view.set_history(history),
      cx,
    );
  }

  /// Shows a commit read: the history, or why it failed while there is none.
  fn set_history(&mut self, history: Result<JjLogResult, String>) {
    self.history_loading = false;
    match history {
      Ok(history) => {
        self.history = Some(Rc::new(history));
        self.history_error = None;
        self.history_error_open = false;
      }
      Err(err) => {
        log::warn!("Failed to load commits: {err}");
        // Keep what was read before; only an empty view says it failed.
        if self.history.is_none() {
          self.history_error = Some(err);
        }
      }
    }
  }

  /// Reports a save: `Ok(Some(err))` saved it here but not to the PR, so it
  /// stays a local draft. Returns whether the edit landed.
  fn saved(&self, what: &str, result: Result<Option<String>, String>) -> bool {
    match result {
      Ok(pr_error) => {
        tell(
          self.host.as_ref(),
          NativeEvent::WorkspaceChanged {
            repo_path: self.parent.repo_path.clone(),
          },
        );
        if let Some(err) = pr_error {
          tell(
            self.host.as_ref(),
            Toast::error("Saved as a local draft")
              .description(format!("The pull request wasn't updated: {err}"))
              .into(),
          );
        }
        true
      }
      Err(err) => {
        tell(
          self.host.as_ref(),
          Toast::error(format!("Failed to save {what}"))
            .description(err)
            .into(),
        );
        false
      }
    }
  }

  fn resync_from_pr(&mut self, cx: &mut Context<Self>) {
    let Some(ws) = &self.parent.workspace else {
      return;
    };
    if self.resyncing {
      return;
    }
    let id = ws.id;
    self.resyncing = true;
    self.read(
      move |host, parent| host.resync_from_pr(&parent.repo_path, id),
      |view, result, _| {
        view.resyncing = false;
        match result {
          Ok(()) => tell(
            view.host.as_ref(),
            NativeEvent::WorkspaceChanged {
              repo_path: view.parent.repo_path.clone(),
            },
          ),
          Err(err) => tell(
            view.host.as_ref(),
            Toast::error("Failed to resync from the pull request")
              .description(err)
              .into(),
          ),
        }
      },
      cx,
    );
  }

  /// Keeps `read` unless a read that started later already landed.
  fn take_pr_sync(&mut self, read: PrSyncRead) {
    if read.0 >= self.pr_sync.0 {
      self.pr_sync = read;
    }
  }

  /// Which of the shown workspace's fields still follow its pull request.
  fn pr_sync(&self) -> Option<SyncState> {
    let workspace = self.parent.workspace.as_ref()?;
    Some(pr_sync::state(workspace, self.pr_sync.1.as_ref()?))
  }

  /// The card's header on a workspace with a pull request: the Local draft
  /// / GitHub tabs while the text differs, and at the right "Synced" while
  /// it matches the PR, the edit button and the description's menu.
  fn pr_header(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
    let sync = self.pr_sync()?;
    let differs = !(sync.title && sync.description);
    let note = |id: &'static str, text: String| {
      ui::text(div(), TextSize::Sm)
        .selector(id)
        .role(Role::Label)
        .aria_label(SharedString::from(text.clone()))
        .test_support()
        .text_color(p.muted_foreground)
        .child(text)
    };
    // While the text differs, the Local draft tab's pip says so.
    let status = (!differs).then(|| {
      div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(ui::icon(theme::ICON_CHECK, 14., p.success))
        .child(note(
          "workspace-description-synced",
          format!("Synced with PR #{}", sync.pr_number),
        ))
        .mr_1()
    });
    // Edit shows only on the draft, outside its editor.
    let edit = (self.about_tab == AboutTab::Draft && self.description_draft.is_none())
      .then(|| self.parent.workspace.as_ref().and_then(description))
      .flatten()
      .map(|text| self.edit_button(text, p, cx));
    Some(
      div()
        .selector("workspace-pr-header")
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .pb_3()
        .border_b_1()
        .border_color(p.border)
        .child(div().min_w_0().when(differs, |left| {
          left.child(self.about_tabs(sync.pr_number, p, cx))
        }))
        .child(
          div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .children(status)
            .children(edit)
            .child(self.more_menu(&sync, p, cx)),
        )
        .into_any_element(),
    )
  }

  /// The pencil that opens the description's editor on `text`.
  fn edit_button(&self, text: String, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    Button::new("workspace-description-edit", p)
      .aria_label("Edit description")
      .variant(Variant::Ghost)
      .size(Size::Icon)
      .w(zpx(20.))
      .h(zpx(20.))
      .child(ui::icon(theme::ICON_PENCIL, 16., p.muted_foreground))
      .on_click(
        cx.listener(move |view, _, window, cx| view.edit_description(text.clone(), window, cx)),
      )
      .into_any_element()
  }

  /// The description's ⋮ menu: read the PR again and, while the text differs
  /// from it, save the local version to the PR or take GitHub's.
  fn more_menu(&self, sync: &SyncState, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    let open = self.menu == Some(Menu::SyncDescription);
    let differs = !(sync.title && sync.description);
    let panel = menu_panel("workspace-description-sync-menu", p)
      .top(zpx(24.))
      .right_0()
      .w(zpx(240.))
      .child(
        ui::MenuItem::new("workspace-pr-refresh", "Sync with GitHub", p)
          .description("Read the pull request again now")
          .on_click(cx.listener(|view, _, _, cx| view.sync_with_pr(cx))),
      )
      .when(differs, |panel| {
        panel
          .child(
            ui::MenuItem::new("workspace-description-sync-local", "Save local version", p)
              .description("Update the pull request with the text here")
              .on_click(cx.listener(|view, _, _, cx| view.push_to_pr(cx))),
          )
          .child(
            ui::MenuItem::new(
              "workspace-description-sync-github",
              "Save GitHub version",
              p,
            )
            .description("Replace the text here with the pull request's")
            .on_click(cx.listener(|view, _, _, cx| {
              view.menu = None;
              view.resync_from_pr(cx)
            })),
          )
      });
    div()
      .relative()
      .child(
        Button::new("workspace-description-more", p)
          .aria_label("More description actions")
          .variant(Variant::Ghost)
          .size(Size::Icon)
          .w(zpx(20.))
          .h(zpx(20.))
          .disabled(self.resyncing)
          .child(ui::icon(theme::ICON_MORE, 16., p.muted_foreground))
          .on_click(cx.listener(|view, _, _, cx| view.toggle_menu(Menu::SyncDescription, cx))),
      )
      .when(open, |this| {
        this.child(deferred(self.close_menu_on_outside(panel, cx)).with_priority(1))
      })
      .into_any_element()
  }

  /// Reads the PR from GitHub again now instead of waiting for the poll.
  fn sync_with_pr(&mut self, cx: &mut Context<Self>) {
    let Some(ws) = &self.parent.workspace else {
      return;
    };
    if self.resyncing {
      return;
    }
    let id = ws.id;
    self.resyncing = true;
    self.menu = None;
    cx.notify();
    self.read(
      move |host, parent| {
        host.refresh_pr(&parent.repo_path, id);
        read_pr_sync(host, parent)
      },
      |view, read, _| {
        view.resyncing = false;
        view.take_pr_sync(read);
        tell(
          view.host.as_ref(),
          NativeEvent::WorkspaceChanged {
            repo_path: view.parent.repo_path.clone(),
          },
        );
      },
      cx,
    );
  }

  /// Sends the local title and description to the PR.
  fn push_to_pr(&mut self, cx: &mut Context<Self>) {
    let Some(ws) = &self.parent.workspace else {
      return;
    };
    if self.resyncing {
      return;
    }
    let id = ws.id;
    self.resyncing = true;
    self.menu = None;
    self.read(
      move |host, parent| host.push_to_pr(&parent.repo_path, id),
      |view, result, _| {
        view.resyncing = false;
        match result {
          Ok(()) => tell(
            view.host.as_ref(),
            NativeEvent::WorkspaceChanged {
              repo_path: view.parent.repo_path.clone(),
            },
          ),
          Err(err) => tell(
            view.host.as_ref(),
            Toast::error("Failed to update the pull request")
              .description(err)
              .into(),
          ),
        }
      },
      cx,
    );
  }

  fn edit_description(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
    let draft = cx.new(|cx| {
      TextareaState::new(window, cx)
        .auto_grow(1, 30)
        .default_value(text)
    });
    draft.update(cx, |d, cx| d.focus(window, cx));
    self.description_draft = Some(draft);
    cx.notify();
  }

  /// Saves the description being edited, as [`Self::save_title`] does.
  fn save_description(&mut self, draft: bool, cx: &mut Context<Self>) {
    let (Some(editor), Some(ws)) = (&self.description_draft, &self.parent.workspace) else {
      return;
    };
    let text = editor.read(cx).value().to_string();
    let (id, to_pr) = (ws.id, !draft);
    self.saving_description = true;
    self.menu = None;
    self.read(
      move |host, parent| {
        host.set_description(&parent.repo_path, id, &text)?;
        Ok(
          to_pr
            .then(|| host.push_to_pr(&parent.repo_path, id).err())
            .flatten(),
        )
      },
      |view, result, _| {
        view.saving_description = false;
        if view.saved("description", result) {
          view.description_draft = None;
        }
      },
      cx,
    );
  }

  /// An editor's Save: on a workspace that follows its pull request, a split
  /// button whose menu saves a local draft instead.
  fn save_button(
    &self,
    id: &'static str,
    menu: Menu,
    disabled: bool,
    p: &Palette,
    save: fn(&mut Self, bool, &mut Context<Self>),
    cx: &mut Context<Self>,
  ) -> AnyElement {
    if self.pr_sync.1.is_none() {
      return Button::new(id, p)
        .size(Size::Sm)
        .disabled(disabled)
        .label("Save")
        .on_click(cx.listener(move |view, _, _, cx| save(view, false, cx)))
        .into_any_element();
    }
    let open = self.menu == Some(menu) && !disabled;
    let draft_id = SharedString::from(format!("{id}-draft"));
    let panel = menu_panel("workspace-save-menu", p)
      .top(zpx(32.))
      .right_0()
      .w(zpx(240.))
      .child(
        ui::MenuItem::new(draft_id, "Save as local draft", p)
          .description("Keep it here; it goes to the pull request on your next push")
          .on_click(cx.listener(move |view, _, _, cx| save(view, true, cx))),
      );
    div()
      .relative()
      .child(
        ui::SplitButton::new(id, "Save", p)
          .menu_label("More save options")
          .disabled(disabled)
          .open(open)
          .on_click(cx.listener(move |view, _, _, cx| save(view, false, cx)))
          .on_menu(cx.listener(move |view, _, _, cx| view.toggle_menu(menu, cx))),
      )
      .when(open, |this| {
        this.child(deferred(self.close_menu_on_outside(panel, cx)).with_priority(1))
      })
      .into_any_element()
  }

  fn sync_submodule(&mut self, path: String, enabled: bool, cx: &mut Context<Self>) {
    self.syncing_submodule = true;
    self.read(
      move |host, parent| host.set_submodule_synced(&parent.repo_path, &path, enabled),
      |view, result, cx| {
        view.syncing_submodule = false;
        if let Err(err) = result {
          log::warn!("Failed to set submodule sync: {err}");
        }
        view.load_overview(cx);
      },
      cx,
    );
  }

  fn open_entry(&self, entry: &WorkspaceEntry, cx: &mut App) {
    self.field(
      "code.open",
      json!({ "name": entry.name, "isDirectory": entry.is_directory }),
      cx,
    );
  }

  fn close_menu_on_outside(
    &self,
    panel: ObservedElement<Stateful<Div>>,
    cx: &mut Context<Self>,
  ) -> ObservedElement<Stateful<Div>> {
    panel.dismiss_with("code-menu", cx, |view, cx| {
      let open = view.menu.take().is_some();
      if open {
        cx.notify();
      }
      open
    })
  }

  fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
    self.menu = if self.menu == Some(menu) {
      None
    } else {
      Some(menu)
    };
    cx.notify();
  }
}

/// Tailwind's `animate-pulse`.
fn pulse(el: Div, id: &'static str) -> impl IntoElement {
  el.with_animation(
    id,
    Animation::new(Duration::from_secs(2))
      .repeat()
      .with_max_fps(ui::PULSE_FPS),
    |el, delta| el.opacity(1. - 0.5 * (1. - (2. * delta - 1.).abs())),
  )
}

/// `rounded-lg border` around a section.
fn section(p: &Palette) -> Div {
  div().rounded(radius::LG).border_1().border_color(p.border)
}

/// A dropdown's panel (`DropdownMenuContent`), drawn over the tab.
pub(super) fn menu_panel(id: &'static str, p: &Palette) -> ObservedElement<Stateful<Div>> {
  div()
    .selector(id)
    .absolute()
    .p_1()
    .rounded(radius::MD)
    .border_1()
    .border_color(p.border)
    .bg(p.popover)
    .text_color(p.popover_foreground)
    .shadow_md()
    .occlude()
}

pub(super) fn agent_icon(agent: Agent) -> &'static str {
  match agent {
    Agent::Claude => theme::ICON_AGENT_CLAUDE,
    Agent::Codex => theme::ICON_AGENT_CODEX,
    Agent::Cursor => theme::ICON_AGENT_CURSOR,
    Agent::Copilot => theme::ICON_AGENT_COPILOT,
    Agent::Devin => theme::ICON_AGENT_DEVIN,
    Agent::Gemini => theme::ICON_AGENT_GEMINI,
  }
}

/// `MarkdownContent`'s prose on the app's type scale: body at `Sm`, code at
/// `Code`, so it reads like the UI around it and follows its zoom.
pub(super) fn markdown(id: impl Into<SharedString>, text: &str, dark: bool) -> Div {
  let id: SharedString = id.into();
  styled_markdown(TextView::markdown(id, prepared_markdown(text)), dark)
}

/// [`markdown`] drawn from `state`, which holds the text as
/// [`prepared_markdown`] gives it, so ranges of it can be marked.
pub(super) fn markdown_from_state(state: &Entity<TextViewState>, dark: bool) -> Div {
  styled_markdown(TextView::new(state), dark)
}

fn styled_markdown(view: TextView, dark: bool) -> Div {
  let body = TextSize::Sm.metrics().0;
  // Mono parent. ast-grep-ignore: gpui-sans-text-min-size
  let code = TextSize::Code.metrics().0;
  let style = TextViewStyle {
    is_dark: dark,
    ..TextViewStyle::default()
  }
  .paragraph_gap(rems(1.25 * body / 16.))
  .code_block(gpui::StyleRefinement::default().text_size(zpx(code)));
  ui::text(div(), TextSize::Sm).child(
    view
      .style(style)
      .code_scale(code / body)
      .table_scale(1.)
      .selectable(true)
      .scrollable(false)
      .on_link_click(|url, event, _, cx| {
        let opens = match event {
          gpui::ClickEvent::Mouse(click) => matches!(
            click.up.button,
            gpui::MouseButton::Left | gpui::MouseButton::Middle
          ),
          gpui::ClickEvent::Keyboard(_) => true,
          gpui::ClickEvent::Touch(click) => !click.long_press,
        };
        if let Some(opener) = opens.then(|| cx.try_global::<UrlOpener>()).flatten() {
          (opener.0)(url);
        }
      }),
  )
}

/// Opens a link in the system browser: `App::open_url`, `TextView`'s
/// default, does nothing under tauri-plugin-gpui. Set by [`super::Screen`].
pub(super) struct UrlOpener(pub(super) Rc<dyn Fn(&str)>);

impl gpui::Global for UrlOpener {}

/// The texts [`prepared_markdown`] keeps; a page shows only a few.
const PREPARED_MAX: usize = 64;

thread_local! {
  /// Markdown texts as drawn, by their source.
  static PREPARED: RefCell<HashMap<String, SharedString>> = RefCell::default();
}

/// `text` as `MarkdownContent` draws it: HTML comments never show, and
/// shortcodes show as emoji, as on GitHub. Kept by source, since every frame
/// draws it again: a long README cost a regex pass, `emojify` and a copy per
/// frame, and the same string lets `TextView` skip comparing the text.
pub(super) fn prepared_markdown(text: &str) -> SharedString {
  if let Some(hit) = PREPARED.with(|p| p.borrow().get(text).cloned()) {
    return hit;
  }
  #[expect(clippy::expect_used, reason = "constant pattern")]
  static HTML_COMMENT: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?s)<!--.*?-->").expect("regex"));
  let prepared: SharedString = super::code_data::emojify(&super::code_data::embed_media(
    &HTML_COMMENT.replace_all(text, ""),
  ))
  .into();
  PREPARED.with(|p| {
    let mut p = p.borrow_mut();
    if p.len() >= PREPARED_MAX {
      p.clear();
    }
    p.insert(text.to_string(), prepared.clone());
  });
  prepared
}

impl Render for CodeView {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.tips.sync(cx);
    let p = theme::palette(self.dark);
    let left = div()
      .id("code-scroll")
      .track_scroll(&self.scroll)
      .flex_1()
      .min_w_0()
      .h_full()
      .overflow_y_scroll()
      .border_r_1()
      .border_color(p.border)
      .child(
        // Two columns that wrap to one when the tab is too narrow for both.
        div()
          .debug_selector(|| "code-content".into())
          .w_full()
          .max_w(zpx(CONTENT_MAX_W))
          .mx_auto()
          .p_4()
          .flex()
          .flex_wrap()
          .items_start()
          .gap_4()
          .child(
            div()
              .debug_selector(|| "code-main".into())
              .flex_grow(3.)
              .flex_basis(zpx(MAIN_MIN_W))
              .min_w_0()
              .flex()
              .flex_col()
              .gap_4()
              .when(self.overview.is_none(), |this| this.child(skeleton(&p)))
              .children(self.about(&p, window, cx))
              .child(self.action_row(&p, cx))
              .children(self.stack_panel(&p, cx))
              .children(self.readme(&p)),
          )
          .child(
            div()
              .debug_selector(|| "code-side".into())
              .flex_grow(1.)
              .flex_basis(zpx(SIDE_MIN_W))
              .min_w_0()
              .child(self.files(&p, window, cx)),
          ),
      );
    div()
      .selector("workspace-code")
      .role(gpui::Role::Group)
      .aria_label("Code")
      .size_full()
      .flex()
      .bg(p.background)
      .text_color(p.foreground)
      .child(left)
      .child(self.history_column(&p, window, cx))
      .children(confirm::render(Self::confirm_slot, self, window, &p, cx))
      .test_support()
  }
}

/// The icon and colour an alert of `level` shows, as [`ui::Alert`] draws it.
fn severity_icon(level: ui::Severity, p: &Palette) -> (&'static str, gpui::Hsla) {
  match level {
    ui::Severity::Info => (theme::ICON_INFO, p.primary),
    ui::Severity::Warning => (theme::ICON_TRIANGLE_ALERT, p.warning),
    ui::Severity::Danger => (theme::ICON_CIRCLE_ALERT, p.destructive),
  }
}

/// Why the last rebase skipped this workspace, or ran onto a target it
/// could not fetch. Clears once a rebase passes its checks.
fn rebase_alert(hold: &RebaseHold, p: &Palette) -> ui::Alert {
  match hold {
    RebaseHold::ParentDirty { branch } => ui::Alert::new(
      "code-rebase-held-parent-dirty",
      format!("Rebase skipped: {branch} has uncommitted changes"),
      p,
    )
    .severity(ui::Severity::Warning)
    .message(format!(
      "Commit or discard the changes in {branch}; the next rebase picks this workspace up."
    )),
    RebaseHold::TargetDiverged { bookmark } => ui::Alert::new(
      "code-rebase-held-diverged",
      format!("Rebase skipped: {bookmark} diverged from origin"),
      p,
    )
    .severity(ui::Severity::Warning)
    .message(format!(
      "Local {bookmark} and origin/{bookmark} each have commits the other lacks. \
       Push {bookmark}, or reset it to origin/{bookmark}, then rebase."
    )),
    RebaseHold::StaleTarget { .. } => {
      ui::Alert::new("code-rebase-stale-target", "Rebased without fetching", p)
        .severity(ui::Severity::Info)
        .message("Fetching origin failed, so the rebase used the last-fetched target.")
    }
  }
}

fn skeleton(p: &Palette) -> impl IntoElement {
  let bar = |h: f32| div().h(zpx(h)).rounded(radius::SM).bg(p.muted.opacity(0.4));
  div()
    .selector("workspace-overview-skeleton")
    .flex()
    .flex_col()
    .gap_4()
    .child(pulse(
      div()
        .h(zpx(40.))
        .rounded(radius::LG)
        .bg(p.muted.opacity(0.5)),
      "sk-1",
    ))
    .child(pulse(
      div()
        .h(zpx(40.))
        .rounded(radius::LG)
        .bg(p.muted.opacity(0.5)),
      "sk-2",
    ))
    .child(
      section(p)
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .child(pulse(
          div()
            .h(zpx(16.))
            .w(zpx(128.))
            .rounded(radius::SM)
            .bg(p.muted.opacity(0.5)),
          "sk-3",
        ))
        .child(pulse(bar(12.), "sk-4"))
        .child(pulse(bar(12.).w(relative(11. / 12.)), "sk-5"))
        .child(pulse(bar(12.).w(relative(10. / 12.)), "sk-6")),
    )
}

impl CodeView {
  /// The tab's alerts, as [`code_data::code_alerts`] gathers them.
  pub(super) fn alerts(&self, cx: &App) -> Vec<CodeAlert> {
    let workspace_id = self.parent.workspace_id();
    let setup_rerunning = workspace_id.is_some_and(|id| {
      checks_run::keys(cx, &self.parent.repo_path).contains(&CheckRun::Setup.key(id))
    });
    code_data::code_alerts(&AlertState {
      conflicted_files: &self.parent.conflicted_files,
      rebase_hold: self.rebase_hold.as_ref(),
      setup: self.setup.as_ref(),
      in_workspace: workspace_id.is_some(),
      setup_rerunning,
      branch_deleted: self
        .branch_deleted
        .then(|| {
          self
            .parent
            .workspace
            .as_ref()
            .map(|w| w.branch_name.as_str())
        })
        .flatten(),
    })
  }

  /// One row under the title card: Start an agent on the left; the alerts button
  /// and Go to file on the right.
  fn action_row(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    div()
      .selector("code-action-row")
      .role(gpui::Role::Toolbar)
      .aria_label("Code actions")
      .flex()
      .items_center()
      .gap_2()
      .child(self.start_agent(p))
      .child(div().flex_1())
      .children(self.status_button(p, cx))
      .child(self.go_to_file(p))
      .test_support()
  }

  /// Every alert behind one button that counts them by severity; it opens
  /// a popover with each alert and its actions. Hidden with no alerts.
  fn status_button(&mut self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let alerts = self.alerts(cx);
    if alerts.is_empty() {
      self.status_open = false;
      return None;
    }
    let counts = code_data::severity_counts(&alerts);
    let name = counts
      .iter()
      .map(|(level, n)| {
        let what = match level {
          ui::Severity::Danger => "error",
          ui::Severity::Warning => "warning",
          ui::Severity::Info => "info",
        };
        format!("{n} {what}")
      })
      .collect::<Vec<_>>()
      .join(", ");
    let mut button = Button::new("code-status", p)
      .variant(Variant::Outline)
      .size(Size::Sm)
      .gap_2()
      .aria_label(format!("Alerts: {name}"));
    for (level, n) in counts {
      let (icon, color) = severity_icon(level, p);
      button = button.child(
        div()
          .flex()
          .items_center()
          .gap_1()
          .child(ui::icon(icon, 14., color))
          .child(n.to_string()),
      );
    }
    // A press outside the open popover closes it, so this only opens.
    let button = button.on_click(cx.listener(|view, _, _, cx| {
      view.status_open = true;
      cx.notify();
    }));
    let popover = self.status_open.then(|| {
      let items: Vec<AnyElement> = alerts.iter().map(|a| self.alert(a, p, cx)).collect();
      ui::Popover::new("code-status-popover", p)
        .aria_label("Alerts")
        .w(zpx(420.))
        .gap_2()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .dismiss_with("code-status", cx, |view, cx| {
          let open = std::mem::take(&mut view.status_open);
          if open {
            cx.notify();
          }
          open
        })
        .children(items)
    });
    Some(div().relative().child(button).children(popover))
  }

  fn alert(&self, alert: &CodeAlert, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    match alert {
      CodeAlert::Conflicts { count } => self.conflicts(*count, p).into_any_element(),
      CodeAlert::BranchDeleted { branch } => {
        self.branch_deleted_alert(branch, p).into_any_element()
      }
      CodeAlert::Rebase(hold) => rebase_alert(hold, p).into_any_element(),
      CodeAlert::Setup {
        status,
        running,
        run_id,
      } => self
        .setup_alert(status, *running, *run_id, alert.severity(), p, cx)
        .into_any_element(),
    }
  }

  fn conflicts(&self, count: usize, p: &Palette) -> impl IntoElement {
    let react = self.react.clone();
    ui::Alert::new(
      "code-conflicts",
      format!(
        "{count} {} {} conflicts",
        if count == 1 { "file" } else { "files" },
        if count == 1 { "has" } else { "have" }
      ),
      p,
    )
    .severity(ui::Severity::Danger)
    .message("Resolve them before you push or merge.")
    .action(
      Button::new("code-view-conflicts", p)
        .variant(Variant::Outline)
        .size(Size::Sm)
        .label("Resolve…")
        .on_click(move |_, _, cx| {
          let react = react.clone();
          cx.defer(move |cx| {
            react(
              ScreenAction::Field {
                field: "workspace.tab".into(),
                value: "changes".into(),
              },
              cx,
            )
          });
        }),
    )
  }

  /// The workspace's branch was deleted, usually by a fetch after its pull
  /// request merged: the work has landed, so offer to archive it.
  fn branch_deleted_alert(&self, branch: &str, p: &Palette) -> impl IntoElement {
    let react = self.react.clone();
    ui::Alert::new("code-branch-deleted", "Branch deleted on remote", p)
      .severity(ui::Severity::Warning)
      .message(format!(
        "{branch} no longer exists, usually because its pull request merged. \
           Archive the workspace once you no longer need it."
      ))
      .action(
        Button::new("code-branch-deleted-archive", p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .label("Archive")
          // Apart from the header's Archive, which a merged PR shows.
          .aria_label("Archive workspace")
          .on_click(move |_, _, cx| {
            let react = react.clone();
            cx.defer(move |cx| {
              react(
                ScreenAction::Press {
                  id: "workspace.archive".into(),
                },
                cx,
              )
            });
          }),
      )
  }

  /// The workspace setup script: its state, re-run, and a link to its
  /// output in the Logs tab once it has run.
  fn setup_alert(
    &self,
    status: &str,
    running: bool,
    run_id: Option<i64>,
    severity: ui::Severity,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let (title, message) = match status {
      _ if running && status != "pending" => (
        "Running the workspace setup script",
        "Checks run once it finishes.",
      ),
      "pending" => (
        "The workspace setup script has not run yet",
        "Checks run once it finishes.",
      ),
      "failed" => ("Workspace setup script failed", "Checks can still run."),
      _ => ("Workspace setup script passed", "Checks can run."),
    };
    let logs = (self.logs_enabled && run_id.is_some()).then(|| {
      let react = self.react.clone();
      Button::new("code-setup-logs", p)
        .variant(Variant::Ghost)
        .size(Size::Sm)
        .label("View logs")
        .on_click(move |_, _, cx| {
          let react = react.clone();
          cx.defer(move |cx| {
            react(
              ScreenAction::Field {
                field: "workspace.openLogs".into(),
                value: "setup-script".into(),
              },
              cx,
            )
          });
        })
    });
    ui::Alert::new("code-setup", title, p)
      .severity(severity)
      .message(message)
      .actions(logs)
      .action(
        Button::new("code-setup-rerun", p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .disabled(running)
          .label("Re-run setup script")
          .on_click(cx.listener(|view, _, _, cx| view.rerun_setup(cx))),
      )
  }

  /// The workspace's full title, wrapped rather than truncated, with an
  /// inline editor behind its pencil.
  /// The workspace's title and description in one card, with the pull
  /// request's sync state in its header. While a local draft differs from
  /// the PR, tabs switch between the draft and what GitHub has.
  fn about(
    &mut self,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<impl IntoElement> {
    let draft = self
      .pr_sync()
      .is_some_and(|sync| !(sync.title && sync.description));
    if !draft {
      // The next draft opens on itself.
      self.about_tab = AboutTab::Draft;
    }
    self.parent.workspace.as_ref()?;
    let github = draft && self.about_tab == AboutTab::GitHub;
    let body = if github {
      Some(self.github_text(p).into_any_element())
    } else {
      self
        .description(p, window, cx)
        .map(IntoElement::into_any_element)
    };
    let header = self.pr_header(p, cx);
    if !draft && body.is_none() && header.is_none() {
      return None;
    }
    let card = section(p)
      .id("workspace-about")
      .debug_selector(|| "workspace-about".into())
      .role(gpui::Role::Group)
      .aria_label("About")
      .px_4()
      .py_3()
      .flex()
      .flex_col()
      .gap_3()
      .children(header);
    Some(card.children(body).test_support())
  }

  /// Local draft / GitHub, the draft's tab marked with a warning pip whose
  /// tooltip says where the draft goes.
  fn about_tabs(&self, pr_number: u64, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    let view = cx.weak_entity();
    ui::Tabs::new("workspace-about-tabs", p)
      .style(ui::TabsStyle::Underline)
      .tab(
        ui::Tab::new("workspace-about-tab-draft", "Local draft").dot(
          ui::Tone::Warning,
          format!("Local draft, sent to PR #{pr_number} on your next push"),
        ),
      )
      .tab(ui::Tab::new("workspace-about-tab-github", "GitHub"))
      .selected(match self.about_tab {
        AboutTab::Draft => 0,
        AboutTab::GitHub => 1,
      })
      .on_select(move |ix, _, cx| {
        let tab = [AboutTab::Draft, AboutTab::GitHub][ix];
        view
          .update(cx, |view, cx| view.select_about_tab(tab, cx))
          .ignore_closed();
      })
  }

  /// Shows `tab`; the GitHub tab reads the PR's text again on the way.
  fn select_about_tab(&mut self, tab: AboutTab, cx: &mut Context<Self>) {
    self.about_tab = tab;
    cx.notify();
    if tab == AboutTab::GitHub {
      self.read(
        |host, parent| {
          parent
            .workspace
            .as_ref()
            .and_then(|ws| host.pr_text(&parent.repo_path, ws))
        },
        |view, text, _| view.pr_text = text,
        cx,
      );
    }
  }

  /// The pull request's title and body as GitHub has them, read-only.
  fn github_text(&self, p: &Palette) -> impl IntoElement {
    let panel = div()
      .selector("workspace-about-github")
      .role(gpui::Role::Group)
      .aria_label("Pull request on GitHub")
      .flex()
      .flex_col()
      .gap_3();
    let Some((title, body)) = self.pr_text.clone() else {
      return panel
        .child(
          ui::text(div(), TextSize::Sm)
            .text_color(p.muted_foreground)
            .child("Reading the pull request…"),
        )
        .test_support();
    };
    panel
      .child(
        ui::text(div(), TextSize::Xl)
          .font_weight(FontWeight::SEMIBOLD)
          .text_color(p.foreground)
          .whitespace_normal()
          .child(title),
      )
      .child(if body.is_empty() {
        ui::EmptyState::new("workspace-about-no-description", "No description", p)
          .message("The pull request has no description.")
          .into_any_element()
      } else if looks_like_markdown(&body) {
        markdown("workspace-about-github-md", &body, self.dark).into_any_element()
      } else {
        ui::text(div(), TextSize::Sm)
          .whitespace_normal()
          .child(body)
          .into_any_element()
      })
      .test_support()
  }

  fn description(
    &mut self,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<impl IntoElement> {
    let text = self.parent.workspace.as_ref().and_then(description)?;
    let card = div()
      .selector("workspace-description")
      .role(gpui::Role::Group)
      .aria_label("Description")
      .relative();
    let Some(draft) = self.description_draft.clone() else {
      // With a PR, the edit button sits in the card's header instead.
      let overlay = self.pr_sync().is_none();
      let shown = if looks_like_markdown(&text) {
        div()
          .when(overlay, |d| d.pr_8())
          .child(markdown("workspace-description-md", &text, self.dark))
          .into_any_element()
      } else {
        ui::text(div(), TextSize::Sm)
          .when(overlay, |d| d.pr_8())
          .whitespace_normal()
          .child(text.clone())
          .into_any_element()
      };
      let edit = overlay.then(|| {
        div()
          .absolute()
          .top_0()
          .right_0()
          .child(self.edit_button(text, p, cx))
      });
      return Some(
        card
          .children(edit)
          .child(shown)
          .test_support()
          .into_any_element(),
      );
    };
    let _ = window;
    let saving = self.saving_description;
    Some(
      card
        .child(
          div()
            .id("workspace-description-editor")
            .flex()
            .flex_col()
            .gap_2()
            // ⌘/Ctrl+Enter is unbound in inputs (`treq_ui::theme`), so the key is read directly.
            .capture_key_down(cx.listener(|view, e: &KeyDownEvent, _, cx| {
              let k = &e.keystroke;
              if k.key == "enter" && k.modifiers.secondary() {
                view.save_description(false, cx);
                cx.stop_propagation();
              }
            }))
            .capture_action(cx.listener(|view, _: &Escape, _, cx| {
              view.description_draft = None;
              cx.notify();
              cx.stop_propagation();
            }))
            .child(
              ui::text(div(), TextSize::Sm)
                .selector("workspace-description-input")
                .child(Textarea::new(&draft).aria_label("Workspace description")),
            )
            .child(
              div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                  Button::new("workspace-description-cancel", p)
                    .variant(Variant::Ghost)
                    .size(Size::Sm)
                    .disabled(saving)
                    .label("Cancel")
                    .on_click(cx.listener(|view, _, _, cx| {
                      view.description_draft = None;
                      cx.notify();
                    })),
                )
                .child(self.save_button(
                  "workspace-description-save",
                  Menu::SaveDescription,
                  saving,
                  p,
                  Self::save_description,
                  cx,
                )),
            ),
        )
        .test_support()
        .into_any_element(),
    )
  }

  fn stack_panel(&mut self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let stack = self.stack.clone()?;
    let current = stack.iter().position(|row| row.current).unwrap_or(0);
    let max = stack
      .iter()
      .map(|r| r.stats.0.max(r.stats.1))
      .max()
      .unwrap_or(0);
    let digits = |n: u32| n.to_string().len() + 1;
    let plus_ch = digits(stack.iter().map(|r| r.stats.0).max().unwrap_or(0));
    let minus_ch = digits(stack.iter().map(|r| r.stats.1).max().unwrap_or(0));
    let help = self.tips.wrap(
      "stack-help",
      Side::Top,
      Some(TooltipContent::Text(
        "A stack is a chain of workspaces that build on each other. Each targets the workspace \
         below it instead of the default branch. Click a workspace to navigate to it."
          .into(),
      )),
      div()
        .id("stack-help")
        .role(gpui::Role::Button)
        .aria_label("Learn about stacks")
        .cursor_pointer()
        .child(ui::icon(
          theme::ICON_CIRCLE_HELP,
          14.,
          p.muted_foreground.opacity(0.7),
        ))
        .on_click(cx.listener(|view, _, _, _| {
          let url = format!("{}{STACK_DOCS_PATH}", crate::gpui_shell::native::web_url());
          view.host.open_url(&url);
        })),
      cx,
    );
    let header = ui::text(div(), TextSize::Sm)
      .flex()
      .items_center()
      .gap_1p5()
      .font_weight(FontWeight::SEMIBOLD)
      .text_color(p.muted_foreground)
      .mb_4()
      .child(ui::icon(theme::ICON_LAYERS, 16., p.muted_foreground))
      .child("Stack")
      .child(help)
      .children(self.stack_button(p, cx))
      .child(self.stack_level_button(stack.len() - current, stack.len(), p, cx));
    let base = div()
      .relative()
      .flex()
      .items_start()
      .gap_3()
      .py_2()
      .px_2()
      .mx_neg_2()
      .text_color(p.muted_foreground)
      .child(
        div()
          .flex_none()
          .mt_0p5()
          .size(zpx(14.))
          .flex()
          .items_center()
          .justify_center()
          .child(ui::icon(theme::ICON_ARROW_DOWN, 14., p.muted_foreground)),
      )
      .child(
        ui::text(div(), TextSize::Code)
          .flex_1()
          .min_w_0()
          .font_family(theme::MONO_FONT)
          .truncate()
          .child(self.parent.default_branch.clone()),
      );
    let len = stack.len();
    let rows: Vec<_> = stack
      .into_iter()
      .enumerate()
      .map(|(i, row)| self.stack_row(row, (i, len), max, (plus_ch, minus_ch), p, cx))
      .collect();
    Some(
      section(p)
        .debug_selector(|| "workspace-stack-panel".into())
        .p_4()
        .child(self.branch_row(p))
        .child(header)
        .child(
          div()
            .relative()
            .child(
              div()
                .absolute()
                // Centre the 2px rail on the 14px dots/arrow (centre x = 7px).
                .left(zpx(6.))
                .top_2()
                // End at the base-branch arrow's tip, not the row's padding.
                .bottom(zpx(15.))
                .w(zpx(2.))
                .bg(p.border),
            )
            .children(rows)
            .child(base),
        ),
    )
  }

  /// The card's top row: the branch and its target picker.
  fn branch_row(&self, p: &Palette) -> impl IntoElement {
    let card = self.chrome.card.borrow().clone();
    let press = |id: &'static str, react: ActionSink| {
      move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
        let react = react.clone();
        cx.defer(move |cx| react(ScreenAction::Press { id: id.into() }, cx));
      }
    };
    let mut row = div()
      .flex()
      .items_center()
      .gap_2()
      .min_w_0()
      .mb_4()
      .child(ui::icon(theme::ICON_BRANCH_BOLD, 16., p.muted_foreground))
      .child(
        ui::text(div(), TextSize::Code)
          .font_family(theme::MONO_FONT)
          .font_weight(FontWeight::SEMIBOLD)
          .min_w_0()
          .max_w(zpx(220.))
          .truncate()
          .selector("workspace-branch")
          .child(card.branch.clone()),
      );
    if let Some(target) = &card.target {
      let label = target.branch.clone().unwrap_or_else(|| "Select…".into());
      let button = Button::new("workspace-target", p)
        .aria_label("Workspace target")
        .variant(Variant::Outline)
        .size(Size::Sm)
        .disabled(target.disabled)
        .max_w(zpx(220.))
        .map(|b| {
          let fg = b.foreground();
          if target.loading {
            b.child(ui::spinner("workspace-target-spin", 16., fg))
          } else {
            b.icon(theme::ICON_BRANCH_BOLD, 16.)
          }
        })
        .child(div().map(ui::mono).min_w_0().truncate().child(label))
        .child(ui::icon(
          theme::ICON_CHEVRON_DOWN,
          16.,
          p.foreground.opacity(0.5),
        ))
        .on_click(press("workspace.target", self.react.clone()));
      let bounds = self.chrome.bounds.clone();
      row = row
        .child(ui::icon(theme::ICON_ARROW_RIGHT, 16., p.muted_foreground))
        .child(
          div().relative().flex_none().child(button).child(
            gpui::canvas(
              move |b, _, _| {
                bounds.borrow_mut().insert("workspace-target".into(), b);
              },
              |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
          ),
        );
    }
    row
  }

  /// Stacks a new workspace on this one; `None` without a tooltip.
  fn stack_button(&mut self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
    let tooltip = self.chrome.card.borrow().stack_tooltip.clone()?;
    let react = self.react.clone();
    let button = Button::new("workspace-stack", p)
      .variant(Variant::Outline)
      .size(Size::Sm)
      .gap_1()
      .px_2()
      .ml_2()
      .font_weight(FontWeight::NORMAL)
      .icon(theme::ICON_PR_CREATE, 16.)
      .label("Stack new workspace")
      .on_click(move |_, _, cx| {
        let react = react.clone();
        cx.defer(move |cx| {
          react(
            ScreenAction::Press {
              id: "workspace.stack".into(),
            },
            cx,
          )
        });
      });
    Some(
      self
        .tips
        .wrap(
          "workspace-stack",
          Side::Top,
          Some(TooltipContent::Text(tooltip.into())),
          button,
          cx,
        )
        .into_any_element(),
    )
  }

  /// The workspace's level in the stack, counted from the bottom as GitHub
  /// does. Its icon says whether the stack is on GitHub, whose menu it opens.
  fn stack_level_button(
    &mut self,
    level: usize,
    total: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let number = self.github_stack.as_ref().map(|s| s.number);
    let (icon, status, tip) = match number {
      Some(n) => (
        theme::ICON_GITHUB,
        format!("GitHub stack #{n}"),
        format!("Stack #{n} on GitHub"),
      ),
      None => (
        theme::ICON_LAYERS,
        "not stacked on GitHub".into(),
        "Not stacked on GitHub".into(),
      ),
    };
    // Styled like the Stack new workspace button beside it.
    let button = Button::new("workspace-stack-level", p)
      .variant(Variant::Outline)
      .size(Size::Sm)
      .gap_1()
      .px_2()
      .font_weight(FontWeight::NORMAL)
      .aria_label(format!("Stack level {level} of {total}, {status}"))
      .disabled(self.stack_busy)
      .icon(icon, 16.)
      .label(format!("{level}/{total}"))
      .on_click(cx.listener(|view, _, _, cx| view.toggle_menu(Menu::Stack, cx)));
    // The header's semibold would carry into the menu's items.
    let panel = menu_panel("workspace-stack-menu", p)
      .top(zpx(28.))
      .right_0()
      .w(zpx(220.))
      .font_weight(FontWeight::NORMAL)
      .children(self.stack_menu_items(p, cx));
    let open = self.menu == Some(Menu::Stack) && !self.stack_busy;
    let el = div().relative().child(button).when(open, |this| {
      this.child(deferred(self.close_menu_on_outside(panel, cx)).with_priority(1))
    });
    div()
      .ml_auto()
      .child(self.tips.wrap(
        "workspace-stack-level",
        Side::Top,
        Some(TooltipContent::Text(tip.into())),
        el,
        cx,
      ))
      .into_any_element()
  }

  /// A stack row's ⋯ menu: open its pull request, or move its workspace
  /// up, down or out of the stack. `index` counts rows from the tip.
  fn row_menu_items(
    &self,
    row: &StackRow,
    (index, len): (usize, usize),
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    let mut items = Vec::new();
    if let Some(pr) = &row.pr {
      let url = pr.url.clone();
      items.push(
        ui::MenuItem::new("workspace-stack-row-pr", "Open pull request", p)
          .on_click(cx.listener(move |view, _, _, cx| {
            view.menu = None;
            view.host.open_url(&url);
            cx.notify();
          }))
          .into_any_element(),
      );
      items.push(ui::MenuSeparator::new(p).into_any_element());
    }
    let id = row.workspace.id;
    items.extend(
      [
        ("workspace-stack-up", "Move up", Reorder::Up, index > 0),
        (
          "workspace-stack-down",
          "Move down",
          Reorder::Down,
          index + 1 < len,
        ),
        (
          "workspace-stack-out",
          "Take out of stack",
          Reorder::Out,
          len > 1,
        ),
      ]
      .into_iter()
      .map(|(item, label, how, can)| {
        ui::MenuItem::new(item, label, p)
          .disabled(!can)
          // A disabled item still hears clicks.
          .when(can, |item| {
            item.on_click(cx.listener(move |view, _, _, cx| view.reorder(id, how, cx)))
          })
          .into_any_element()
      }),
    );
    items
  }

  /// A stack row's ⋯ button and, while open, its menu.
  fn row_more(
    &mut self,
    row: &StackRow,
    place: (usize, usize),
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let id = row.workspace.id;
    let button = Button::new(format!("workspace-stack-more-{id}"), p)
      .variant(Variant::Ghost)
      .size(Size::Sm)
      .px_1()
      .disabled(self.stack_busy)
      .icon(theme::ICON_MORE, 16.)
      .aria_label(format!("More actions for {}", row.workspace.branch_name))
      .on_click(cx.listener(move |view, _, _, cx| {
        // The row behind it opens the workspace.
        cx.stop_propagation();
        view.toggle_menu(Menu::StackRow(id), cx);
      }));
    let open = self.menu == Some(Menu::StackRow(id)) && !self.stack_busy;
    let menu = open.then(|| {
      let panel = menu_panel("workspace-stack-row-menu", p)
        .top(zpx(28.))
        .right_0()
        .w(zpx(200.))
        .children(self.row_menu_items(row, place, p, cx));
      deferred(self.close_menu_on_outside(panel, cx)).with_priority(1)
    });
    div().relative().child(button).children(menu)
  }

  /// The stack on GitHub: open, create, extend, unstack or merge it, once
  /// `gh stack` is installed.
  fn stack_menu_items(&self, p: &Palette, cx: &mut Context<Self>) -> Vec<ui::MenuItem> {
    let rows = self.stack.as_deref().unwrap_or_default();
    // Rows are tip first; GitHub wants the bottom first.
    let open: Vec<u64> = rows
      .iter()
      .rev()
      .filter_map(|r| r.pr.as_ref())
      .filter(|pr| pr.state.eq_ignore_ascii_case("open"))
      .map(|pr| pr.number)
      .collect();
    let change = |change: StackChange| {
      cx.listener(
        move |view: &mut Self, _: &gpui::ClickEvent, _: &mut Window, cx| {
          view.change_stack(change.clone(), cx)
        },
      )
    };
    let mut items = Vec::new();
    if self.github_stack.is_some() {
      items.push(
        ui::MenuItem::new("workspace-stack-open", "Open on GitHub", p)
          .on_click(cx.listener(|view, _, _, cx| view.open_stack_on_github(cx))),
      );
    }
    if self.stack_cli == Some(false) {
      items.push(
        ui::MenuItem::new("workspace-stack-install", "Install gh stack", p)
          .on_click(change(StackChange::Install)),
      );
      return items;
    }
    let Some(stack) = &self.github_stack else {
      let ready = !open.is_empty() && open.len() == rows.len();
      items.push(
        ui::MenuItem::new("workspace-stack-create", "Create stack on GitHub", p)
          .disabled(!ready)
          // A disabled item still hears clicks.
          .when(ready, |item| item.on_click(change(StackChange::Link(open)))),
      );
      return items;
    };
    let missing = open
      .iter()
      .any(|n| !stack.entries.iter().any(|e| e.number == *n));
    if missing {
      items.push(
        ui::MenuItem::new("workspace-stack-link", "Add missing pull requests", p)
          .on_click(change(StackChange::Link(open))),
      );
    }
    let number = stack.number;
    items.push(
      ui::MenuItem::new("workspace-stack-unstack", "Unstack on GitHub", p)
        .on_click(change(StackChange::Unstack(number))),
    );
    items.push(
      ui::MenuItem::new("workspace-stack-merge", "Merge stack…", p)
        .on_click(cx.listener(move |view, _, _, cx| view.ask_merge_stack(number, cx))),
    );
    items
  }

  /// Moves workspace `id`; for a stack on GitHub, asks first and stacks
  /// the pull requests again in the new order.
  fn reorder(&mut self, id: i64, how: Reorder, cx: &mut Context<Self>) {
    self.menu = None;
    let rows = self.stack.as_deref().unwrap_or_default();
    let github = self
      .github_stack
      .as_ref()
      .filter(|_| self.stack_cli != Some(false))
      .map(|stack| {
        (
          stack.number,
          relink(rows, id, how, &self.parent.default_branch),
        )
      });
    let Some((number, relink)) = github else {
      return self.run_reorder(id, how, None, cx);
    };
    let key = self.parent.key();
    let question = Question::new(
      format!("Reorder stack #{number} on GitHub too?"),
      "Treq rebases the workspaces here, then stacks their pull requests again on GitHub in the new order.",
      "Reorder",
    );
    confirm::ask(
      &mut self.confirm,
      question,
      move |view: &mut Self, cx| {
        if view.parent.key() == key {
          view.run_reorder(id, how, Some((number, relink)), cx);
        }
      },
      cx,
    );
  }

  fn run_reorder(
    &mut self,
    id: i64,
    how: Reorder,
    github: Option<(u64, Relink)>,
    cx: &mut Context<Self>,
  ) {
    if self.stack_busy {
      return;
    }
    self.stack_busy = true;
    self.read(
      move |host, parent| {
        let repo = parent.repo_path.as_str();
        host
          .reorder_workspace(repo, id, how)
          .map_err(|e| ("Failed to reorder the stack", e))?;
        let Some((number, relink)) = github else {
          return Ok(());
        };
        [
          StackChange::Unstack(number),
          StackChange::Bases(relink.bases),
          StackChange::Link(relink.prs),
        ]
        .into_iter()
        .try_for_each(|change| host.change_github_stack(repo, change))
        .map_err(|e| ("Failed to change the stack on GitHub", e))
      },
      |view, result, cx| {
        view.stack_busy = false;
        if let Err((title, err)) = result {
          tell(
            view.host.as_ref(),
            Toast::error(title).description(err).into(),
          );
        }
        tell(
          view.host.as_ref(),
          NativeEvent::WorkspaceChanged {
            repo_path: view.parent.repo_path.clone(),
          },
        );
        view.load(cx);
      },
      cx,
    );
  }

  fn ask_merge_stack(&mut self, number: u64, cx: &mut Context<Self>) {
    self.menu = None;
    let key = self.parent.key();
    let question = Question::new(
      format!("Merge stack #{number}?"),
      "Every pull request in it merges on GitHub at once, with the repository's default merge method.",
      "Merge stack",
    );
    confirm::ask(
      &mut self.confirm,
      question,
      move |view: &mut Self, cx| {
        if view.parent.key() == key {
          view.change_stack(StackChange::Merge(number), cx);
        }
      },
      cx,
    );
  }

  /// Runs `change` on GitHub, then reads the stack again.
  fn change_stack(&mut self, change: StackChange, cx: &mut Context<Self>) {
    if self.stack_busy {
      return;
    }
    self.stack_busy = true;
    self.menu = None;
    let install = change == StackChange::Install;
    self.read(
      move |host, parent| host.change_github_stack(&parent.repo_path, change),
      move |view, result, cx| {
        view.stack_busy = false;
        match result {
          Ok(()) => {
            if install {
              view.stack_cli = Some(true);
            }
            view.load_github_stack(cx);
          }
          Err(err) => tell(
            view.host.as_ref(),
            Toast::error("Failed to change the stack on GitHub")
              .description(err)
              .into(),
          ),
        }
      },
      cx,
    );
  }

  fn confirm_slot(view: &mut Self) -> &mut Option<confirm::Pending<Self>> {
    &mut view.confirm
  }

  fn open_stack_on_github(&mut self, cx: &mut Context<Self>) {
    self.menu = None;
    if let Some(pr) = self.stack.as_deref().and_then(stack_pr) {
      self.host.open_url(&pr.url);
    }
    cx.notify();
  }

  fn stack_row(
    &mut self,
    row: StackRow,
    place: (usize, usize),
    max: u32,
    (plus_ch, minus_ch): (usize, usize),
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let id = SharedString::from(format!("workspace-stack-item-{}", row.workspace.id));
    let title = display_title(&row.workspace);
    let branch = row.workspace.branch_name.clone();
    let created = row.workspace.created_at.clone();
    let time = self.tips.wrap(
      format!("stack-time-{}", row.workspace.id),
      Side::Top,
      Some(TooltipContent::Text(time::full(&created).into())),
      // Short label (timestamp). ast-grep-ignore: gpui-text-xs-short-label-only
      ui::text(div(), TextSize::Xs)
        .text_color(p.muted_foreground)
        .child(time::relative(&created)),
      cx,
    );
    let (ins, del) = row.stats;
    let workspace = row.workspace.clone();
    let more = self.row_more(&row, place, p, cx);
    // A stack entry: the sidebar row is the button that opens it.
    ui::Row::new(id, p)
      .role(Role::ListItem)
      .label(title.clone())
      .selected(row.current)
      .relative()
      .w_full()
      .gap_3()
      .py_2()
      .mx_neg_2()
      .rounded(radius::MD)
      .leading(stack_dot(row.current, p))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .child(
            ui::text(div(), TextSize::Sm)
              .truncate()
              .child(title.clone()),
          )
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .mt_0p5()
              .flex_wrap()
              .children(row.pr.as_ref().map(|pr| pr_chip(pr, p)))
              // Its branch, unless the title already names it.
              .when(branch != title, |this| {
                this.child(
                  div()
                    .map(ui::mono)
                    .text_color(p.muted_foreground)
                    .min_w_0()
                    .truncate()
                    .selector(format!("stack-branch-{}", row.workspace.id))
                    .role(Role::Status)
                    .aria_label(format!("Branch {branch}"))
                    .child(branch),
                )
              })
              .child(time),
          ),
      )
      .when(ins > 0 || del > 0, |this| {
        this.trailing(loc_indicator(ins, del, max, (plus_ch, minus_ch), p))
      })
      .actions(more, 28.)
      .on_click(cx.listener(move |view, _, _, cx| {
        let value = serde_json::to_value(&workspace).unwrap_or_default();
        view.field("code.stack", value, cx);
      }))
  }

  fn go_to_file(&self, p: &Palette) -> impl IntoElement {
    let button = self.command_button(
      "code-go-to-file",
      theme::ICON_SEARCH,
      actions::GO_TO_FILE,
      "Go to file",
      "code.filePicker",
      p,
    );
    div()
      .flex_shrink(1.)
      .min_w(zpx(160.))
      .w(zpx(280.))
      .child(button.w_full())
  }

  /// Opens the "Start a new agent session" modal.
  fn start_agent(&self, p: &Palette) -> Button {
    self.command_button(
      "code-agent",
      theme::ICON_BOT,
      actions::NEW_AGENT_WITH_PROMPT,
      "Start an agent",
      "code.agentPrompt",
      p,
    )
  }

  /// A [`Variant::Command`] button: icon, `label` and `action`'s shortcut.
  fn command_button(
    &self,
    id: &'static str,
    icon: &'static str,
    action: actions::Action,
    label: &'static str,
    press: &'static str,
    p: &Palette,
  ) -> Button {
    let react = self.react.clone();
    Button::new(id, p)
      .variant(Variant::Command)
      .icon(icon, 16.)
      .label(label)
      .shortcut(ui::Kbd::from_label(action.keys.join(" + "), p))
      .on_click(move |_, _, cx| {
        let react = react.clone();
        cx.defer(move |cx| react(ScreenAction::Press { id: press.into() }, cx));
      })
  }

  /// Records row `i`'s pitch (any row but the first) and, from the first row drawn (`first`),
  /// where row 0 sits in the scrolled content. A new measure draws the view again, which
  /// nothing else would while the screen is cached.
  fn measure_entry_row(&self, i: usize, first: usize, cx: &Context<Self>) -> impl IntoElement {
    let (rows, scroll) = (self.entry_rows.clone(), self.scroll.clone());
    let view = cx.weak_entity();
    gpui::canvas(
      move |b, _, cx| {
        let before = (rows.pitch.get(), rows.top.get());
        if i > 0 {
          rows.pitch.set(Some(b.size.height));
        }
        if i == first {
          let above = match (first, rows.pitch.get()) {
            (0, _) | (_, None) => px(0.),
            (n, Some(pitch)) => pitch * n as f32 - px(1.),
          };
          let top = b.top() - above - scroll.bounds().top() - scroll.offset().y;
          rows.top.set(Some(top));
        }
        if (rows.pitch.get(), rows.top.get()) != before {
          if let Some(view) = view.upgrade() {
            cx.defer(move |cx| view.update(cx, |_, cx| cx.notify()));
          }
        }
      },
      |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
  }

  fn files(
    &mut self,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let all = self
      .overview
      .as_ref()
      .map_or(&[][..], |o| o.entries.as_slice());
    // Untouched entries fold behind a toggle, but submodules and status-less entries stay on top.
    let untouched =
      |e: &WorkspaceEntry| e.submodule_pin.is_none() && e.status.as_deref() == Some("untouched");
    let (rest, mut entries): (Vec<&WorkspaceEntry>, Vec<&WorkspaceEntry>) =
      all.iter().partition(|e| untouched(e));
    let changed = entries.len();
    let untouched_count = rest.len();
    let show_untouched = self.show_untouched;
    if show_untouched {
      entries.extend(rest);
    }
    let font = self
      .settings
      .as_ref()
      .map_or(super::settings_data::terminal_font_size(None), |s| {
        s.font_size
      });
    let home = self.parent.workspace.is_none();
    let muted_fg = p.muted_foreground;
    let mut list = section(p).flex().flex_col();
    let loaded = self.overview.is_some();
    let empty = all.is_empty();
    let unavailable = self.overview.as_ref().is_some_and(|o| o.unavailable);
    let count = entries.len();
    let shown = self.entry_rows.shown(count, &self.scroll);
    let pitch = self.entry_rows.pitch.get().unwrap_or_default();
    // Rows not drawn keep their room: the first is a border shorter.
    if shown.start > 0 {
      list = list.child(div().h(pitch * shown.start as f32 - px(1.)));
    }
    let mut toggle = (untouched_count > 0).then(|| {
      self
        .unchanged_toggle(untouched_count, changed > 0, p, cx)
        .into_any_element()
    });
    for (i, entry) in entries.iter().enumerate().take(shown.end).skip(shown.start) {
      if i == changed {
        list = list.children(toggle.take());
      }
      let pin = entry.submodule_pin.clone();
      let submodule = pin.is_some();
      let icon = match (&pin, entry.is_directory) {
        (Some(_), _) => (theme::ICON_FOLDER_GIT, ui::Tone::Primary.color(p)),
        (None, true) => (theme::ICON_FOLDER, ui::Tone::Primary.color(p)),
        (None, false) => (theme::ICON_FILE, p.muted_foreground),
      };
      let pip = match entry.status.as_deref() {
        Some("conflict") => Some((ui::Tone::Danger.color(p), "Conflicted")),
        Some("committed") => Some((ui::Tone::Primary.color(p), "Committed")),
        Some("workingCopy") => Some((ui::Tone::Warning.color(p), "Working copy change")),
        _ => None,
      };
      // The pip after the name carries the status; the name stays neutral.
      let name_color = match pip {
        Some(_) => p.foreground,
        None => p.muted_foreground.opacity(0.7),
      };
      let pip_id = SharedString::from(format!("code-entry-status-{}", entry.name));
      // A row has something above it: an earlier row, or the toggle.
      let divided = i > 0 || (i >= changed && untouched_count > 0);
      let id = SharedString::from(format!("code-entry-{}", entry.name));
      let open = (*entry).clone();
      let synced = entry.submodule_synced.unwrap_or(false);
      let path = entry.name.clone();
      let syncing = self.syncing_submodule;
      let row_label = format!("Submodule {}", entry.name);
      list = list.child(
        div()
          .selector(if submodule {
            format!("submodule-row-{}", entry.name)
          } else {
            format!("code-entry-{}", entry.name)
          })
          .when(submodule, |row| {
            row.role(gpui::Role::Group).aria_label(row_label)
          })
          .when(divided, |this| this.border_t_1().border_color(p.border))
          .when(
            count > ENTRIES_ALL && (i == shown.start || i == 1),
            |this| {
              this
                .relative()
                .child(self.measure_entry_row(i, shown.start, cx))
            },
          )
          .flex()
          .items_center()
          .hover(move |s| s.bg(p.hover()))
          .child(
            ui::text(div(), TextSize::Sm)
              .id(id)
              .role(Role::Button)
              .aria_label(entry.name.clone())
              .test_support()
              .flex()
              .items_center()
              .gap_3()
              .px_4()
              .py_1()
              .flex_1()
              .min_w_0()
              .cursor_pointer()
              .child(ui::icon(icon.0, 16., icon.1))
              .child(
                div()
                  .flex_1()
                  .min_w_0()
                  .flex()
                  .font_family(theme::MONO_FONT)
                  .text_size(zpx(font))
                  .line_height(zpx((font * 1.5).round()))
                  .child(
                    div()
                      .min_w_0()
                      .truncate()
                      .text_color(name_color)
                      .child(entry.name.clone()),
                  )
                  .when_some(pin, |this, pin| {
                    this.child(div().flex_none().text_color(muted_fg).child(format!(
                      "\u{a0}@ {}",
                      pin.chars().take(7).collect::<String>()
                    )))
                  }),
              )
              .children(pip.map(|(color, label)| {
                div()
                  .id(pip_id.clone())
                  .role(Role::Image)
                  .aria_label(label)
                  .test_support()
                  .size_2()
                  .flex_none()
                  .rounded_full()
                  .bg(color)
              }))
              .on_click(cx.listener(move |view, _, _, cx| view.open_entry(&open, cx))),
          )
          .when(home && submodule, |this| {
            this.child(
              ui::text(
                ui::Checkbox::new(format!("submodule-sync-{path}"), p),
                // Short label (checkbox label). ast-grep-ignore: gpui-text-xs-short-label-only
                TextSize::Xs,
              )
              .checked(synced)
              .disabled(syncing)
              .label("Sync")
              .gap_1p5()
              .pr_4()
              .pl_2()
              .text_color(p.muted_foreground)
              .when(!syncing, |this| {
                let path = path.clone();
                this.on_click(
                  cx.listener(move |view, _, _, cx| view.sync_submodule(path.clone(), !synced, cx)),
                )
              }),
            )
          })
          .test_support(),
      );
    }
    // The toggle ends the list only when no drawn row follows. Scrolled above, it stays undrawn.
    if changed >= shown.end {
      list = list.children(toggle);
    }
    if shown.end < count {
      list = list.child(div().h(pitch * (count - shown.end) as f32));
    }
    let error = self.overview.as_ref().and_then(|o| o.error.clone());
    if let Some(err) = error {
      list = list.child(
        ui::EmptyState::new("code-files-error", "Can't show this workspace's files", p)
          .error(true)
          .icon(theme::ICON_CIRCLE_ALERT)
          .message("Its folder is missing or can't be read.")
          .action(self.show_error(ErrorPanel::Files, &err, p, window, cx)),
      );
    } else if loaded && empty {
      list = list.child(if unavailable {
        ui::EmptyState::new("code-files-unavailable", "No file tree", p)
          .message(REMOTE_FILE_TREE_REASON)
      } else {
        ui::EmptyState::new("code-files-empty", "No files", p)
          .message("This workspace's checkout has no files yet.")
      });
    }
    list
  }

  /// The row that shows or hides the file list's `count` untouched entries.
  fn unchanged_toggle(
    &self,
    count: usize,
    divided: bool,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let show = self.show_untouched;
    let muted_fg = p.muted_foreground;
    let label = if show {
      "Hide unchanged files".to_string()
    } else if count == 1 {
      "Show 1 unchanged file".to_string()
    } else {
      format!("Show {count} unchanged files")
    };
    // Short label (toggle label). ast-grep-ignore: gpui-text-xs-short-label-only
    ui::text(div(), TextSize::Xs)
      .selector("code-unchanged-toggle")
      .role(Role::Button)
      .aria_label(label.clone())
      .aria_expanded(show)
      .test_support()
      .when(divided, |this| this.border_t_1().border_color(p.border))
      .flex()
      .items_center()
      .gap_2()
      .px_4()
      .py_1p5()
      .text_color(muted_fg)
      .cursor_pointer()
      .hover(move |s| s.bg(p.hover()))
      .child(ui::icon(
        if show {
          theme::ICON_CHEVRON_DOWN
        } else {
          theme::ICON_CHEVRON_RIGHT
        },
        12.,
        muted_fg,
      ))
      .child(label)
      .on_click(cx.listener(|view, _, _, cx| {
        view.show_untouched = !view.show_untouched;
        cx.notify();
      }))
  }

  fn readme(&self, p: &Palette) -> Option<impl IntoElement> {
    // Only the home (main tree) Code view shows the README; a workspace's does not.
    if self.parent.workspace.is_some() {
      return None;
    }
    let overview = self.overview.as_ref()?;
    // A failed read says so above; it is not a missing README.
    if overview.error.is_some() {
      return None;
    }
    let readme = overview.readme.clone();
    Some(
      section(p)
        .id("code-readme")
        .debug_selector(|| "code-readme".into())
        .role(gpui::Role::Group)
        .aria_label("README")
        .test_support()
        .p_6()
        .child(match readme {
          Some(text) => div()
            .child(
              ui::text(div(), TextSize::Lg)
                .id("code-readme-title")
                .role(gpui::Role::Heading)
                .aria_label("README.md")
                .font_weight(FontWeight::SEMIBOLD)
                .mb_4()
                .child("README.md")
                .test_support(),
            )
            .child(markdown("code-readme-md", &text, self.dark))
            .into_any_element(),
          None => ui::EmptyState::new("code-readme-none", "No README.md", p)
            .icon(theme::ICON_FILE_MARKDOWN)
            .message("Add a README.md at the root to describe this repository.")
            .into_any_element(),
        }),
    )
  }

  /// The read-only, wrapping text area that shows a panel's failed read.
  fn error_text(
    &mut self,
    panel: ErrorPanel,
    err: &str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Entity<TextareaState> {
    let slot = match panel {
      ErrorPanel::History => &self.history_error_text,
      ErrorPanel::Files => &self.files_error_text,
    };
    if let Some(text) = slot.clone() {
      if text.read(cx).value() != err {
        text.update(cx, |s, cx| s.set_value(err.to_string(), window, cx));
      }
      return text;
    }
    let text = cx.new(|cx| {
      let mut state = TextareaState::new(window, cx)
        .auto_grow(2, 12)
        .default_value(err.to_string());
      state.set_readonly(true, cx);
      state
    });
    match panel {
      ErrorPanel::History => self.history_error_text = Some(text.clone()),
      ErrorPanel::Files => self.files_error_text = Some(text.clone()),
    }
    text
  }

  fn set_error_open(&mut self, panel: ErrorPanel, open: bool) {
    match panel {
      ErrorPanel::History => self.history_error_open = open,
      ErrorPanel::Files => self.files_error_open = open,
    }
  }

  /// A panel's "Show error" button, with the raw error in a popover under
  /// it once pressed.
  fn show_error(
    &mut self,
    panel: ErrorPanel,
    err: &str,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let (id, open) = match panel {
      ErrorPanel::History => ("code-history-show-error", self.history_error_open),
      ErrorPanel::Files => ("code-files-show-error", self.files_error_open),
    };
    div().flex().gap_2().child(
      div()
        .child(
          Button::new(id, p)
            .variant(Variant::Outline)
            .size(Size::Sm)
            .label("Show error")
            // A press outside the open popover closes it, so this only opens.
            .on_click(cx.listener(move |view, _, _, cx| {
              view.set_error_open(panel, true);
              cx.notify();
            })),
        )
        .when(open, |el| {
          el.child(self.error_popover(panel, err, p, window, cx))
        }),
    )
  }

  /// The failed read's message in a popover under "Show error", selectable
  /// so it can be copied into a bug report.
  fn error_popover(
    &mut self,
    panel: ErrorPanel,
    err: &str,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let text = self.error_text(panel, err, window, cx);
    let (id, label) = match panel {
      ErrorPanel::History => ("code-history-error-popover", "Commit read error"),
      ErrorPanel::Files => ("code-files-error-popover", "File read error"),
    };
    let close = move |view: &mut Self, cx: &mut Context<Self>| {
      view.set_error_open(panel, false);
      cx.notify();
    };
    deferred(
      anchored().snap_to_window_with_margin(px(8.)).child(
        div()
          .selector(id)
          .mt_1()
          .w(zpx(360.))
          .p_2()
          .rounded(radius::MD)
          .border_1()
          .border_color(p.border)
          .bg(p.popover)
          .text_color(p.popover_foreground)
          .shadow_md()
          .occlude()
          .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
          .on_mouse_down_out(cx.listener(move |view, _, _, cx| close(view, cx)))
          .capture_action(cx.listener(move |view, _: &Escape, _, cx| {
            close(view, cx);
            cx.stop_propagation();
          }))
          .child(
            ui::text(
              Textarea::new(&text)
                .readonly(true)
                .aria_label(label)
                .px_3()
                .py_2(),
              TextSize::Code,
            )
            .font_family(theme::MONO_FONT),
          ),
      ),
    )
    .with_priority(1)
  }

  fn history(
    &mut self,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let Some(log) = self.history.clone() else {
      let status = match self.history_error.clone() {
        Some(err) => ui::EmptyState::new("code-history-error", "Couldn't load commits", p)
          .error(true)
          .icon(theme::ICON_CIRCLE_ALERT)
          .action(self.show_error(ErrorPanel::History, &err, p, window, cx))
          .into_any_element(),
        None => ui::delayed(
          "code-history-loading",
          div()
            .child(ui::Loading::new("code-history-loading-spinner", p).label("Loading commits…")),
        )
        .into_any_element(),
      };
      return div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(status)
        .into_any_element();
    };
    let heading = ui::text(div(), TextSize::Sm)
      .font_weight(FontWeight::SEMIBOLD)
      .text_color(p.muted_foreground)
      .mb_4()
      .child("Commits");
    let (own, target) = history_commits(&log);
    let home = self.parent.workspace.is_none();
    let default_workspace =
      !home && !log.workspace_branch.is_empty() && log.workspace_branch == log.target_branch;
    let target_section = !home && !default_workspace && !target.is_empty();
    let diverged = home && !target.is_empty();
    let tentative = log.tentative_working_copy.clone();
    if own.is_empty() && !diverged && !target_section && tentative.is_none() {
      return div()
        .p_4()
        .child(heading)
        .child(
          ui::EmptyState::new("code-history-empty", "No commits yet", p)
            .icon(theme::ICON_COMMIT)
            .message("Changes you commit will appear here."),
        )
        .into_any_element();
    }

    let mut track = div().relative().child(
      div()
        .absolute()
        .left(zpx(7.))
        .top_2()
        .bottom_2()
        .w(zpx(2.))
        .bg(p.border),
    );
    if let Some(wc) = &tentative {
      track = track.child(div().mb_3().child(self.commit_item(
        &wc.commit,
        Kind::Tentative(wc.workspace_label.clone()),
        true,
        p,
        cx,
      )));
    }
    let mut first = true;
    for (label, commits) in group_by_day(own.iter().copied()) {
      // `first:mt-0` never applies, as the track line is first. Block layout collapses the margin.
      let mut group = div().mt_5();
      group = group.child(day_label(&label, p));
      for commit in &commits {
        group = group.child(self.commit_item(commit, Kind::Own, first, p, cx));
        first = false;
      }
      track = track.child(group);
    }
    if home && own.len() + 1 >= self.history_limit {
      let loading = self.history_loading && self.history_limit > HISTORY_PAGE;
      track = track.child(
        div().mt_3().pl_7().child(
          ui::Row::load_more("history-load-more", loading, p)
            .title("Load more commits")
            .when(!loading, |row| {
              row.on_click(cx.listener(|view, _, _, cx| {
                view.history_limit += HISTORY_PAGE;
                view.load_history(cx);
                cx.notify();
              }))
            }),
        ),
      );
    }
    if diverged || target_section {
      if target_section && own.is_empty() {
        track = track.child(
          ui::text(div(), TextSize::Sm)
            .pl_7()
            .mb_3()
            .text_color(p.muted_foreground)
            .child("There are no commits within this workspace branch yet."),
        );
      }
      let label = if diverged {
        div()
          .flex()
          .child("Diverged from\u{a0}")
          .child(div().map(ui::mono).child(log.target_branch.clone()))
          .when_some(log.merge_base_id.clone(), |this, base| {
            this.child(
              div()
                .ml_1()
                .map(ui::mono)
                .opacity(0.6)
                .child(format!("@ {base}")),
            )
          })
      } else {
        {
          let text = format!("On {} (read-only)", log.target_branch);
          div().child(
            div()
              .id("history-divider")
              .role(Role::Heading)
              .aria_label(text.clone())
              .child(text)
              .test_support(),
          )
        }
      };
      track = track.child(separator(label, p));
      for (label, commits) in group_by_day(target.iter().copied()) {
        let mut group = div().mt_5().child(day_label(&label, p));
        for commit in &commits {
          group = group.child(self.commit_item(commit, Kind::Target, false, p, cx));
        }
        track = track.child(group);
      }
    }
    div()
      .id("history-scroll")
      .size_full()
      .overflow_y_scroll()
      .child(div().p_4().child(heading).child(track))
      .into_any_element()
  }

  fn commit_item(
    &mut self,
    commit: &JjLogCommit,
    kind: Kind,
    first: bool,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let tentative = matches!(kind, Kind::Tentative(_));
    let target = matches!(kind, Kind::Target);
    let title = headline(commit, tentative);
    let warning = ui::Tone::Warning;
    let yellow_bg = warning.tint(p);
    let yellow_border = warning.border(p);
    let dot = if tentative {
      warning.color(p)
    } else if target {
      p.muted_foreground.opacity(0.5)
    } else if first {
      p.primary
    } else {
      p.muted_foreground
    };
    let ts = commit.timestamp.clone();
    let time = self.tips.wrap(
      format!("commit-time-{}", commit.commit_id),
      Side::Top,
      Some(TooltipContent::Text(time::full(&ts).into())),
      // Short label (timestamp). ast-grep-ignore: gpui-text-xs-short-label-only
      ui::text(div(), TextSize::Xs)
        .text_color(p.muted_foreground)
        .child(time::relative(&ts)),
      cx,
    );
    let (green, red) = (ui::Tone::DiffAdded.text(p), ui::Tone::DiffRemoved.text(p));
    let change = commit.change_id.clone();
    let id = SharedString::from(format!("commit-item-{}", commit.commit_id));
    let column = p.background.blend(p.muted.opacity(0.2));
    let body = div()
      .selector(id)
      .role(gpui::Role::Button)
      .aria_label(title.clone())
      .flex_1()
      .min_w_0()
      .pt_0p5()
      .rounded(radius::MD)
      .cursor_pointer()
      .when(first && !target && !tentative, |this| {
        // Opaque over the column's `bg-muted/20`, or the shadow shows through.
        this
          .bg(column.blend(p.accent.opacity(0.5)))
          .p_2()
          .m_neg_2()
          .shadow_sm()
          .border_1()
          .border_color(p.accent)
      })
      .when(tentative, |this| {
        this.bg(column.blend(yellow_bg)).p_2().m_neg_2().shadow_sm()
      })
      .when(target, |this| this.bg(p.muted.opacity(0.3)).p_2().m_neg_2())
      .hover(move |s| s.bg(p.hover()))
      .child(ui::text(div(), TextSize::Sm).truncate().child(title))
      .when_some(
        match &kind {
          Kind::Tentative(label) if !label.is_empty() => Some(label.clone()),
          _ => None,
        },
        |this, label| {
          this.child(
            ui::text(div(), TextSize::Code)
              .mt_0p5()
              .font_family(theme::MONO_FONT)
              .text_color(p.muted_foreground)
              .truncate()
              .child(label),
          )
        },
      )
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .mt_0p5()
          .flex_wrap()
          .child(time)
          .when(commit.insertions > 0 || commit.deletions > 0, |this| {
            this.child(
              // Timestamp and diff counts. ast-grep-ignore: gpui-text-xs-short-label-only
              ui::text(div(), TextSize::Xs)
                .ml_auto()
                .flex()
                .child(
                  div()
                    .text_color(green)
                    .child(format!("+{}", commit.insertions)),
                )
                .child("\u{a0}")
                .child(
                  div()
                    .text_color(red)
                    .child(format!("-{}", commit.deletions)),
                ),
            )
          }),
      )
      .on_click(cx.listener(move |view, _, _, cx| {
        view.field("code.commit", change.clone().into(), cx);
      }))
      .test_support();
    div()
      .relative()
      .flex()
      .items_start()
      .gap_3()
      .py_2()
      .px_2()
      .mx_neg_2()
      .rounded(radius::MD)
      .hover(move |s| s.bg(p.hover()))
      .when(tentative, |this| {
        this.bg(yellow_bg).border_1().border_color(yellow_border)
      })
      .when(target, |this| this.opacity(0.6))
      .child(history_dot(dot, p))
      .child(body)
  }
}

/// A commit's dot on the history track.
pub(super) fn history_dot(color: gpui::Hsla, p: &Palette) -> impl IntoElement {
  div().relative().flex_none().child(
    div()
      .size(zpx(14.))
      .rounded_full()
      .border_2()
      .border_color(p.background)
      .bg(color),
  )
}

#[derive(Debug, Clone)]
enum Kind {
  Own,
  Target,
  /// The dirty working copy, with its workspace's label.
  Tentative(String),
}

fn day_label(label: &str, p: &Palette) -> impl IntoElement {
  // Short label (section heading). ast-grep-ignore: gpui-text-xs-short-label-only
  ui::text(div(), TextSize::Xs)
    .mb_1()
    .pl_7()
    .text_color(p.muted_foreground)
    .child(label.to_string())
}

/// The dashed `Diverged from` / `On main (read-only)` rule.
fn separator(label: Div, p: &Palette) -> impl IntoElement {
  // `border-t border-dashed`, as Chromium dashes a 1px border.
  let dashes = || {
    div()
      .flex_1()
      .h(zpx(1.))
      .overflow_hidden()
      .flex()
      .gap_1()
      .children((0..60).map(|_| div().flex_none().w(zpx(3.)).h(zpx(1.)).bg(p.border)))
  };
  div().my_4().pl_7().child(
    div()
      .flex()
      .items_center()
      .gap_2()
      .child(dashes())
      .child(
        // Short label (divider label). ast-grep-ignore: gpui-text-xs-short-label-only
        ui::text(label, TextSize::Xs)
          .whitespace_nowrap()
          .px_2()
          .text_color(p.muted_foreground),
      )
      .child(dashes()),
  )
}

/// `StackDot`.
fn stack_dot(highlighted: bool, p: &Palette) -> impl IntoElement {
  // On the title line; the row centres everything else.
  div().flex_none().self_start().mt_0p5().child(
    div()
      .size(zpx(14.))
      .rounded_full()
      .border_2()
      .border_color(p.background)
      .bg(if highlighted {
        p.primary
      } else {
        p.muted_foreground
      }),
  )
}

/// `WorkspaceLocIndicator`: `+N [bar] -M` in columns `plus_ch`/`minus_ch`
/// characters wide, so the bars line up down a stack.
fn loc_indicator(
  insertions: u32,
  deletions: u32,
  max: u32,
  (plus_ch, minus_ch): (usize, usize),
  p: &Palette,
) -> impl IntoElement {
  const HALF: f32 = 14.;
  // JetBrains Mono's advance at 11px.
  const CH: f32 = 11. * 0.6;
  let width = |n: u32| {
    if n == 0 || max == 0 {
      0.
    } else {
      ((n as f32 / max as f32) * HALF).round().max(1.)
    }
  };
  let (added, removed) = (ui::Tone::DiffAdded, ui::Tone::DiffRemoved);
  let (green, red) = (added.color(p), removed.color(p));
  let count = |text: String, color: Hsla, ch: usize| {
    // Short label (diff count). ast-grep-ignore: gpui-text-xs-short-label-only
    ui::text(div(), TextSize::Xs)
      .flex_none()
      .whitespace_nowrap()
      .w(zpx(ch as f32 * CH))
      .font_family(theme::MONO_FONT)
      .text_color(color)
      .child(text)
  };
  div()
    .selector("workspace-loc-indicator")
    .flex()
    .items_center()
    .gap_1p5()
    .child(
      count(format!("+{insertions}"), added.text(p), plus_ch)
        .flex()
        .justify_end(),
    )
    .child(
      div()
        .flex()
        .flex_none()
        .items_center()
        .h(zpx(6.))
        .child(
          div()
            .flex()
            .justify_end()
            .h_full()
            .w(zpx(HALF))
            .child(div().h_full().w(zpx(width(insertions))).bg(green)),
        )
        .child(div().w_px().h_full().bg(p.border))
        .child(
          div()
            .flex()
            .h_full()
            .w(zpx(HALF))
            .child(div().h_full().w(zpx(width(deletions))).bg(red)),
        ),
    )
    .child(count(format!("-{deletions}"), removed.text(p), minus_ch))
}

/// Reads the whole tab again after a failed read.
/// A panel whose failed read can show its raw error.
#[derive(Clone, Copy)]
enum ErrorPanel {
  History,
  Files,
}
