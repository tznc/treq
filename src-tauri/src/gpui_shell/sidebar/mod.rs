//! The workspace sidebar, drawn by GPUI.
//!
//! The window model builds its [`SidebarSnapshot`] and carries out every
//! click the sidebar sends back as a [`SidebarAction`].

use crate::gpui_shell::ui::{self, zpx, A11yDisabledExt as _, TextSize, Tone};
use crate::result_ext::ResultExt;
use gpui_kit::base::{ObservedElement, TestSupportExt as _};
use std::{cell::Cell, rc::Rc, time::Duration};
use treq_ui::SelectorExt as _;

use serde::{Deserialize, Serialize};
use tauri_plugin_gpui::gpui::{
  self, div, prelude::*, px, svg, Animation, AnimationExt as _, AnyElement, App, ClickEvent,
  Context, Entity, FocusHandle, Hsla, KeyDownEvent, ListAlignment, ListState, MouseButton,
  MouseDownEvent, Pixels, Role, SharedString, StyleRefinement, Transformation, Window,
};

use super::{
  popup::{MenuAnchor, Side, TooltipContent},
  screen::prefetch,
  theme::{self, Palette},
  title_bar,
};

mod sessions;
#[cfg(test)]
mod tests;

pub use sessions::{linked_rows, SessionItem};

/// How long the pointer rests on an element before its tooltip shows, as in
/// the React app's `TooltipProvider`.
const TOOLTIP_DELAY: Duration = Duration::from_millis(200);

/// The sidebar's width range, as React clamps it (`sidebarWidthStore`).
const MIN_WIDTH: f32 = 200.;
const MAX_WIDTH: f32 = 480.;

/// What the sidebar shows, flattened for drawing.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarSnapshot {
  /// The command palette button's label.
  pub repo_name: String,
  pub settings_open: bool,
  /// The GitHub nav row; true while its page is open.
  pub github: bool,
  /// The Linear nav row, or `None` when the Linear preview is off.
  pub linear: Option<bool>,
  /// React's resolved theme, which can differ from the OS appearance.
  pub dark: bool,
  /// Logical pixels; the persisted sidebar width.
  pub width: f32,
  /// Why "Start agent" is unavailable here, or `None` when it works.
  #[serde(default)]
  pub agent_unavailable: Option<String>,
  /// Why "Open shell" is unavailable here, or `None` when it works.
  #[serde(default)]
  pub shell_unavailable: Option<String>,
  /// How many workspaces are multi-selected, or `None` with none.
  #[serde(default)]
  pub bulk_archive: Option<u32>,
  /// The window's repositories: the main one first.
  pub repos: Vec<RepoSection>,
  /// The agent sessions open in the window.
  #[serde(default)]
  pub sessions: Vec<SessionItem>,
  /// The window's saved project name; `None` for an unsaved project.
  #[serde(default)]
  pub project: Option<String>,
  /// The Project home row, with whether its page shows; `None` hides it
  /// (a single repository).
  #[serde(default)]
  pub project_home: Option<bool>,
  /// The opacity of an open webview modal's backdrop, continued over the
  /// sidebar; `None` with no modal open.
  #[serde(default)]
  pub modal: Option<f32>,
  /// The title bar's back arrow has somewhere to go.
  #[serde(default)]
  pub can_back: bool,
  /// The title bar's forward arrow has somewhere to go.
  #[serde(default)]
  pub can_forward: bool,
}

/// One repository: its home row and its workspaces.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSection {
  pub path: String,
  /// The home row's label: the checked-out branch, or a short commit hash
  /// for a detached HEAD. `None` until it loads.
  pub home_ref: Option<String>,
  pub home_selected: bool,
  /// The repository on screen; only it gets workspace actions.
  pub active: bool,
  /// The workspace list has not loaded yet.
  pub loading: bool,
  pub workspaces: Vec<SidebarRow>,
  /// The repository's name in a window with several; `None` with one.
  #[serde(default)]
  pub label: Option<String>,
  /// A supporting repository whose folder is gone.
  #[serde(default)]
  pub missing: bool,
  /// Its workspace group is folded away.
  #[serde(default)]
  pub collapsed: bool,
}

/// One workspace row, in stack order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarRow {
  pub id: i64,
  /// The workspace's branch.
  pub title: String,
  /// The workspace's own title, drawn in place of the branch; `None` when
  /// it has none.
  #[serde(default)]
  pub name: Option<String>,
  /// 0 for a stack root, +1 per level below it.
  pub depth: u32,
  pub selected: bool,
  #[serde(default)]
  pub conflicted: bool,
  pub status: Option<RowStatus>,
  pub pr: Option<PrState>,
  /// The open PR's review decision, as a pip on the branch icon.
  #[serde(default)]
  pub review: Option<ReviewPip>,
  /// The branch the workspace merges into.
  #[serde(default)]
  pub target: Option<String>,
  /// Being archived: dimmed, with a spinner, and not clickable.
  #[serde(default)]
  pub archiving: bool,
  /// Archived and collapsing out of the list.
  #[serde(default)]
  pub exiting: bool,
  /// Archived, kept atop the stack it carried: dimmed, with the archive
  /// icon, and not clickable.
  #[serde(default)]
  pub archived: bool,
  /// The workspace's directory, which its terminals run in.
  #[serde(default)]
  pub path: String,
}

/// `rows` split into stacks, each a root and what stacks on it.
pub fn stacks(rows: Vec<SidebarRow>) -> Vec<Vec<SidebarRow>> {
  let mut stacks: Vec<Vec<SidebarRow>> = Vec::new();
  for row in rows {
    match stacks.last_mut() {
      Some(stack) if row.depth > 0 => stack.push(row),
      _ => stacks.push(vec![row]),
    }
  }
  stacks
}

/// Moves stacks whose root has an open or draft PR above the rest, keeping
/// each stack whole and the order within both groups. A merged root counts
/// as open while an open PR still stacks on it, so it keeps its place.
pub fn open_pr_first(rows: Vec<SidebarRow>) -> Vec<SidebarRow> {
  let mut stacks = stacks(rows);
  let is_open = |r: &SidebarRow| matches!(r.pr, Some(PrState::Open | PrState::Draft));
  let open = |s: &Vec<SidebarRow>| {
    is_open(&s[0]) || (s[0].pr == Some(PrState::Merged) && s.iter().any(is_open))
  };
  stacks.sort_by_key(|s| !open(s));
  stacks.into_iter().flatten().collect()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RowStatus {
  pub color: StatusColor,
  /// An agent in the workspace is streaming output.
  pub spin: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusColor {
  Red,
  Yellow,
  Neutral,
}

/// An open PR's review decision: a green pip when approved, a red one when
/// changes are requested.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewPip {
  Approved,
  ChangesRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState {
  Draft,
  Open,
  Merged,
  Closed,
}

impl PrState {
  /// The state's pill, as GitHub and the workspace header draw it: its
  /// label, icon and tone.
  pub(super) fn pill(self) -> (&'static str, &'static str, Tone) {
    match self {
      PrState::Draft => ("Draft", theme::ICON_PR_DRAFT, Tone::Neutral),
      PrState::Open => ("Open", theme::ICON_PR, Tone::GitOpen),
      PrState::Merged => ("Merged", theme::ICON_MERGE, Tone::GitMerged),
      PrState::Closed => ("Closed", theme::ICON_PR_CLOSED, Tone::GitClosed),
    }
  }
}

/// The project button's name and initial: the saved project's, or
/// "Unsaved" and "?".
fn project_label(project: Option<&str>) -> (String, String) {
  match project {
    Some(name) => {
      let initial = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
      (name.to_string(), initial)
    }
    None => ("Unsaved".into(), "?".into()),
  }
}

/// A click in the GPUI sidebar, for React to carry out. A workspace `id` of
/// `None` means the active repository's home.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SidebarAction {
  #[serde(rename_all = "camelCase")]
  SelectHome {
    repo_path: String,
  },
  /// A single click on a workspace row. `shift` extends a range from the
  /// last clicked row; `toggle` (Cmd or Ctrl) adds or removes the row.
  SelectWorkspace {
    id: i64,
    shift: bool,
    toggle: bool,
  },
  /// A double click on a workspace row: select its whole stack, or with
  /// Shift only the row and its descendants.
  SelectStack {
    id: i64,
    descendants: bool,
  },
  /// Cmd+A (Ctrl+A) with the sidebar focused: selects the open workspace's
  /// stack, then its whole repository.
  SelectAll,
  /// A click on the empty list background.
  ClearSelection,
  OpenSettings,
  OpenCommandPalette,
  /// The project button: lists projects to switch to and saves this one.
  ProjectMenu,
  /// The Project home row.
  OpenProjectHome,
  OpenGithub,
  OpenLinear,
  /// The title bar's back arrow.
  Back,
  /// The title bar's forward arrow.
  Forward,
  /// The Open button beside WORKSPACES: opens workspaces from branches,
  /// links and pull requests.
  OpenWorkspaces,
  /// The empty project's "Add Repository…".
  AddRepository,
  StartAgent {
    id: Option<i64>,
  },
  OpenShell {
    id: Option<i64>,
  },
  /// "Stack a workspace" on top of a workspace or the home branch.
  Stack {
    id: Option<i64>,
  },
  /// Right-click on a repository's home row: React pops its native menu.
  #[serde(rename_all = "camelCase")]
  HomeMenu {
    repo_path: String,
  },
  /// Right-click on a workspace row.
  WorkspaceMenu {
    id: i64,
  },
  /// Right-click on one of several selected workspace rows: the menu acts
  /// on every selected workspace.
  WorkspacesMenu,
  /// Backspace with several workspace rows selected: archives them all.
  ArchiveSelected,
  /// A click on the modal backdrop drawn over the sidebar.
  DismissModal,
  /// A workspace row dropped onto another row, to stack it there, or onto
  /// the list (`onto: None`), to move it to the home branch.
  MoveWorkspace {
    id: i64,
    onto: Option<i64>,
  },
  /// The resize handle was let go at `width`.
  ResizeSidebar {
    width: f32,
  },
  /// A double click on the resize handle.
  ResetSidebarWidth,
  /// A click on a workspace row of a repository that is not on screen.
  #[serde(rename_all = "camelCase")]
  OpenRepoWorkspace {
    repo_path: String,
    id: i64,
  },
  /// A right-click on a workspace row of a repository that is not on screen.
  #[serde(rename_all = "camelCase")]
  RepoWorkspaceMenu {
    repo_path: String,
    id: i64,
  },
  /// A click on a repository's workspace group label.
  #[serde(rename_all = "camelCase")]
  ToggleRepo {
    repo_path: String,
  },
  /// A click on a session: shows its terminal and where it started.
  OpenSession {
    id: i64,
  },
  /// A click on an issue a session links to.
  OpenUrl {
    url: String,
  },
  /// A click on a session's fold chevron.
  ToggleSession {
    id: i64,
  },
  /// The pointer rests on a workspace row of the active repository: read
  /// ahead what selecting it would show.
  PrefetchWorkspace {
    id: i64,
  },
}

/// A workspace row being dragged.
#[derive(Clone)]
struct DraggedWorkspace {
  id: i64,
  title: SharedString,
  palette: Palette,
}

impl Render for DraggedWorkspace {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    ui::text(div(), TextSize::Sm)
      .px_2()
      .py_1()
      .rounded_md()
      .border_1()
      .border_color(self.palette.border)
      .bg(self.palette.sidebar)
      .text_color(self.palette.sidebar_foreground)
      .shadow_md()
      .child(self.title.clone())
  }
}

/// The resize handle being dragged.
#[derive(Clone, Copy)]
struct ResizeDrag;

impl Render for ResizeDrag {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    gpui::Empty
  }
}

/// Where the sidebar's actions go: the window model in the app, a list in
/// tests.
pub type ActionSink = Rc<dyn Fn(SidebarAction, &mut App)>;

/// The sidebar view of one window.
pub struct Sidebar {
  snapshot: SidebarSnapshot,
  sink: ActionSink,
  /// Where the last right-click was, for placing its menu.
  menu_anchor: Rc<Cell<MenuAnchor>>,
  /// The project button's last painted bounds, for its menu's anchor.
  project_button_bounds: Rc<Cell<gpui::Bounds<Pixels>>>,
  /// The project menu is open, so the button's chevron points up.
  project_menu_open: bool,
  /// The press under way began with the project menu open: the shell's
  /// press closes it, so its click must not open it again.
  press_closes_menu: bool,
  /// How many times the project menu opened.
  menu_generation: u64,
  /// The element the pointer rests on, and whether its tooltip shows yet.
  tooltip: Option<(SharedString, bool)>,
  /// The row under the pointer. A button inside it takes the tooltip, and
  /// the row's own tooltip comes back when the pointer leaves the button.
  hovered_row: Option<SharedString>,
  /// The width while the resize handle is dragged, ahead of React.
  drag_width: Option<f32>,
  /// The workspace row the pointer rests on, to read ahead.
  prefetch: prefetch::Intent<i64>,
  /// The workspace list's entries, and the virtual list that draws only
  /// those on screen: a hover or a spinning status dot redraws a few rows,
  /// not every workspace.
  items: Vec<Item>,
  list: ListState,
  /// The directory of the terminal the pointer rests on, whose workspace
  /// row shows a faint highlight.
  peek: Option<String>,
  /// Taken by a press anywhere in the sidebar, so Cmd+A selects its rows.
  focus: FocusHandle,
}

/// The directory of the terminal under the pointer, app-wide.
#[derive(Default)]
struct HoveredTerminal(Option<String>);

impl gpui::Global for HoveredTerminal {}

/// Whether a terminal in `dir` runs in the workspace at `path`, which the
/// database may keep absolute or relative to the repository.
fn runs_in(dir: &str, path: &str) -> bool {
  !path.is_empty() && (dir == path || dir.ends_with(&format!("/{}", path.trim_start_matches("./"))))
}

/// Marks the workspace whose terminal, in `dir`, the pointer rests on.
pub fn set_hovered_terminal(dir: Option<String>, cx: &mut App) {
  if cx.try_global::<HoveredTerminal>().map(|h| &h.0) != Some(&dir) {
    cx.set_global(HoveredTerminal(dir));
  }
}

/// One entry of the workspace list, in display order, by repository index.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
  /// The repository's group label, in a window with several.
  Label(usize),
  /// A placeholder row while the repository's list loads.
  Skeleton(usize, usize),
  /// Workspace row `.1` of the repository.
  Row(usize, usize),
}

impl Item {
  fn repo(self) -> usize {
    match self {
      Item::Label(repo) | Item::Skeleton(repo, _) | Item::Row(repo, _) => repo,
    }
  }
}

/// Where a workspace row is drawn.
struct RowPlace<'a> {
  /// What its keys start with, unique to the list it is in.
  prefix: &'a str,
  /// Pixels its content sits further right than a lone list's.
  indent: f32,
  /// It is under a session, whose own row has the selected fill.
  nested: bool,
}

/// What the workspace list shows of `snapshot`.
fn items(snapshot: &SidebarSnapshot) -> Vec<Item> {
  let mut items = Vec::new();
  for (index, repo) in snapshot.repos.iter().enumerate() {
    if repo.label.is_some() {
      items.push(Item::Label(index));
    }
    if repo.collapsed {
      continue;
    }
    if repo.loading && repo.workspaces.is_empty() {
      items.extend((0..6).map(|i| Item::Skeleton(index, i)));
    }
    items.extend((0..repo.workspaces.len()).map(|row| Item::Row(index, row)));
  }
  items
}

/// How many workspaces a group header counts: `None` until its list loads.
fn workspace_count(repo: &RepoSection) -> Option<usize> {
  (!(repo.loading && repo.workspaces.is_empty())).then_some(repo.workspaces.len())
}

/// Whether a key press is Cmd+A (Ctrl+A off macOS), with no other modifier.
fn selects_all(keystroke: &gpui::Keystroke) -> bool {
  let m = crate::gpui_shell::keys::held(keystroke.modifiers);
  keystroke.key == "a" && m.secondary() && !m.shift && !m.alt
}

/// Whether a repository group holds the focus: its repository is on screen
/// and one of its rows, home included, is selected.
fn group_focused(repo: &RepoSection) -> bool {
  repo.active && (repo.home_selected || repo.workspaces.iter().any(|row| row.selected))
}

impl Sidebar {
  pub fn new(snapshot: SidebarSnapshot, sink: ActionSink, cx: &mut Context<Self>) -> Self {
    let items = items(&snapshot);
    Self {
      list: ListState::new(items.len(), ListAlignment::Top, px(200.)),
      items,
      snapshot,
      sink,
      menu_anchor: Rc::default(),
      project_button_bounds: Rc::default(),
      project_menu_open: false,
      press_closes_menu: false,
      menu_generation: 0,
      tooltip: None,
      hovered_row: None,
      drag_width: None,
      prefetch: prefetch::Intent::default(),
      peek: None,
      focus: cx.focus_handle(),
    }
  }

  /// Follows [`set_hovered_terminal`].
  pub fn watch_terminals(self, cx: &mut Context<Self>) -> Self {
    cx.observe_global::<HoveredTerminal>(|this, cx| {
      let peek = cx.global::<HoveredTerminal>().0.clone();
      if this.peek != peek {
        this.peek = peek;
        cx.notify();
      }
    })
    .detach();
    self
  }

  /// The width drawn: the dragged width while resizing, else React's.
  pub fn width(&self) -> f32 {
    self.drag_width.unwrap_or(self.snapshot.width)
  }

  /// Ends a resize: keeps the new width until React sends it back, and
  /// tells React.
  fn finish_resize(&mut self, cx: &mut Context<Self>) {
    let Some(width) = self.drag_width.take() else {
      return;
    };
    self.snapshot.width = width;
    (self.sink)(SidebarAction::ResizeSidebar { width }, cx);
    cx.notify();
  }

  pub fn snapshot(&self) -> &SidebarSnapshot {
    &self.snapshot
  }

  /// Where the last right-click was, in the window's coordinates.
  pub fn menu_anchor(&self) -> MenuAnchor {
    self.menu_anchor.get()
  }

  /// Counts the project menu's openings, so a late close from an earlier
  /// menu is told apart.
  pub fn menu_generation(&self) -> u64 {
    self.menu_generation
  }

  /// The menu opened at `generation` closed.
  pub fn menu_closed(&mut self, generation: u64, cx: &mut Context<Self>) {
    if generation == self.menu_generation && self.project_menu_open {
      self.project_menu_open = false;
      cx.notify();
    }
  }

  pub fn set_snapshot(&mut self, snapshot: SidebarSnapshot, cx: &mut Context<Self>) {
    if self.snapshot != snapshot {
      if snapshot.modal.is_some() {
        self.tooltip = None;
      }
      let items = items(&snapshot);
      if items != self.items {
        // Rows are one height, so the same index keeps the scroll in place.
        let top = self.list.logical_scroll_top();
        self.list.splice(0..self.items.len(), items.len());
        self.list.scroll_to(top);
        self.items = items;
      }
      self.snapshot = snapshot;
      cx.notify();
    }
  }

  /// The sidebar as the shell lays it out, cached: a frame another view
  /// asks for (a terminal's output, a hover in the screen) reuses the last
  /// drawing instead of building every row again. The sidebar notifies
  /// itself for everything it draws.
  pub fn element(this: &Entity<Self>, cx: &App) -> impl IntoElement {
    let width = this.read(cx).width();
    this.clone().cached(
      StyleRefinement::default()
        .flex_none()
        .w(zpx(width))
        .h_full(),
    )
  }

  /// A click handler that sends `action` and stops the click there, so a
  /// button inside a row does not also select the row.
  fn on_action(
    &self,
    action: SidebarAction,
  ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let sink = self.sink.clone();
    move |_, _, cx| {
      cx.stop_propagation();
      sink(action.clone(), cx);
    }
  }

  /// A workspace row's click handler, which reads the modifiers and click
  /// count into the action.
  fn on_row_click(&self, id: i64) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let sink = self.sink.clone();
    move |event, _, cx| {
      cx.stop_propagation();
      let modifiers = event.modifiers();
      let action = if event.click_count() >= 2 {
        SidebarAction::SelectStack {
          id,
          descendants: modifiers.shift,
        }
      } else {
        SidebarAction::SelectWorkspace {
          id,
          shift: modifiers.shift,
          toggle: modifiers.control || modifiers.platform,
        }
      };
      sink(action, cx);
    }
  }

  /// A drop handler that moves the dragged workspace onto `onto`.
  fn on_workspace_drop(
    &self,
    onto: Option<i64>,
  ) -> impl Fn(&DraggedWorkspace, &mut Window, &mut App) + 'static {
    let sink = self.sink.clone();
    move |dragged, _, cx| {
      if onto != Some(dragged.id) {
        sink(
          SidebarAction::MoveWorkspace {
            id: dragged.id,
            onto,
          },
          cx,
        );
      }
    }
  }

  /// A right-click handler that hides any tooltip, since the menu opens
  /// over it, notes where the menu goes, and sends `action`.
  fn on_menu(
    &self,
    action: SidebarAction,
    cx: &mut Context<Self>,
  ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    let sidebar = cx.entity().downgrade();
    let sink = self.sink.clone();
    let anchor = self.menu_anchor.clone();
    move |event, _, cx| {
      cx.stop_propagation();
      anchor.set(MenuAnchor::Pointer(event.position));
      sidebar
        .update(cx, |this, cx| {
          if this.tooltip.take().is_some() {
            cx.notify();
          }
        })
        .ignore_closed();
      sink(action.clone(), cx);
    }
  }

  /// Starts or stops the tooltip timer for element `key`.
  fn hover_tooltip(&mut self, key: SharedString, hovered: bool, cx: &mut Context<Self>) {
    if !hovered {
      if self.tooltip.as_ref().is_some_and(|(k, _)| *k == key) {
        self.tooltip = None;
        cx.notify();
        if let Some(row) = self.hovered_row.clone().filter(|row| *row != key) {
          self.start_tooltip(row, cx);
        }
      }
      return;
    }
    self.start_tooltip(key, cx);
  }

  /// Hovering a row; a button inside it keeps the tooltip if it has it.
  fn hover_row_tooltip(&mut self, key: SharedString, hovered: bool, cx: &mut Context<Self>) {
    if hovered {
      if self.hovered_row.as_ref() != Some(&key) {
        self.hovered_row = Some(key.clone());
        // The hovered workspace row reserves room for its actions.
        cx.notify();
      }
      if self.tooltip.is_some() {
        return;
      }
    } else if self.hovered_row.as_ref() == Some(&key) {
      self.hovered_row = None;
      cx.notify();
    }
    self.hover_tooltip(key, hovered, cx);
  }

  /// The pointer entered or left workspace `id`'s row: once it rests there,
  /// what selecting the row would show is read ahead.
  fn hover_workspace(&mut self, id: i64, hovered: bool, cx: &mut Context<Self>) {
    self.prefetch.hover(id, hovered, cx, move |this, cx| {
      (this.sink)(SidebarAction::PrefetchWorkspace { id }, cx)
    });
  }

  fn start_tooltip(&mut self, key: SharedString, cx: &mut Context<Self>) {
    if !crate::gpui_shell::tooltips::enter(&mut self.tooltip, &key) {
      return;
    }
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(TOOLTIP_DELAY).await;
      this
        .update(cx, |this, cx| {
          let menu_open = crate::gpui_shell::popup::menu_open();
          if crate::gpui_shell::tooltips::settle(&mut this.tooltip, &key, menu_open) {
            cx.notify();
          }
        })
        .ignore_closed();
    })
    .detach();
  }

  fn tooltip_shown(&self, key: &str) -> bool {
    matches!(&self.tooltip, Some((k, true)) if k.as_ref() == key)
  }

  /// The tooltip `content` on `side` of the element it is a child of,
  /// `border` px wide borders included.
  fn tooltip_anchor(
    &self,
    side: Side,
    content: TooltipContent,
    border: f32,
    cx: &App,
  ) -> impl IntoElement {
    crate::gpui_shell::tooltips::overlay(side, &content, self.snapshot.dark, border, cx)
  }
}

/// How far a grouped repository's workspace rows sit right of a lone
/// repository's, so their branch text (not their icon) starts under the
/// group header's repository name.
const GROUP_INDENT: f32 = 4.;

/// The space between two workspace rows.
const ROW_GAP: f32 = 0.;

/// How far a nested row's elbow reaches above the row: across the gap and
/// the parent row's space under its 12px icon, stopping 1px short of it.
const ELBOW_REACH: f32 = ROW_GAP + (theme::ROW_HEIGHT_COMPACT - 12.) / 2. - 1.;

/// Indentation of a row's content: every row stacked on a root sits one 12px
/// icon past it, however deep, so a tall stack keeps its titles in view.
fn row_indent(depth: u32) -> f32 {
  10. + depth.min(1) as f32 * 12.
}

/// Where a nested row's connector runs: under the icon centre of the row it
/// hangs from (the root's for the first level's elbow, the row above's for
/// a deeper row's straight line).
fn guide_left(depth: u32) -> f32 {
  row_indent(depth.saturating_sub(1)) + 5.
}

fn status_color(color: StatusColor, palette: &Palette) -> Hsla {
  match color {
    StatusColor::Red => palette.destructive,
    StatusColor::Yellow => palette.warning,
    StatusColor::Neutral => palette.muted_foreground,
  }
}

pub(super) fn pr_color(pr: PrState, palette: &Palette) -> Hsla {
  match pr {
    PrState::Draft => palette.muted_foreground,
    PrState::Open => palette.pr_open,
    PrState::Merged => palette.pr_merged,
    PrState::Closed => palette.pr_closed,
  }
}

fn icon(path: &'static str, size: f32, color: Hsla) -> gpui::Svg {
  svg()
    .path(path)
    .size(zpx(size))
    .flex_none()
    .text_color(color)
}

/// A section's name, as SESSIONS and WORKSPACES draw it.
fn section_heading(name: &'static str, palette: &Palette) -> gpui::Div {
  div()
    .flex()
    .flex_none()
    .items_center()
    .justify_between()
    .pl_4()
    .pr_2()
    .pt_3()
    .pb_1()
    .child(
      ui::text(div(), TextSize::Sm)
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette.sidebar_foreground.opacity(0.7))
        .child(name),
    )
}

impl Render for Sidebar {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let snapshot = &self.snapshot;
    let palette = theme::palette(snapshot.dark);
    let width = self.width();

    let header = div()
      .flex()
      .items_center()
      .gap_2()
      .p_2()
      .child(self.project_button(&palette, cx))
      .child(self.header_button(
        "command-palette",
        theme::ICON_SEARCH,
        PALETTE_TOOLTIP,
        None,
        false,
        SidebarAction::OpenCommandPalette,
        &palette,
        cx,
      ))
      .child(self.header_button(
        "settings",
        theme::ICON_SETTINGS,
        "Settings",
        None,
        snapshot.settings_open,
        SidebarAction::OpenSettings,
        &palette,
        cx,
      ));

    let mut sidebar = ui::text(div(), TextSize::Sm)
      .selector("sidebar")
      .track_focus(&self.focus)
      // A press anywhere focuses the sidebar for Cmd+A; the sidebar itself is not a control.
      .cursor_default()
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
      )
      .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
        if selects_all(&event.keystroke) {
          cx.stop_propagation();
          (this.sink.clone())(SidebarAction::SelectAll, cx);
        }
      }))
      .relative()
      .flex()
      .flex_col()
      .flex_none()
      .w(zpx(width))
      .h_full()
      .bg(palette.sidebar)
      .text_color(palette.sidebar_foreground)
      // Room for the edge line child: a GPUI border would paint over the modal backdrop.
      .pr_px()
      // The traffic lights sit here, and the edge line runs past them to the window's top.
      .child(self.title_bar(&palette))
      .child(header);

    // A lone repository's home row sits here. With several, each group header is the home row.
    if !snapshot.repos.iter().any(|repo| repo.label.is_some()) {
      for repo in &snapshot.repos {
        sidebar = sidebar.child(self.home_row(repo, &palette, None, cx));
      }
    }
    if let Some(active) = snapshot.project_home {
      sidebar = sidebar.child(self.nav_row(
        "project-home",
        theme::ICON_HOUSE,
        "Home",
        active,
        SidebarAction::OpenProjectHome,
        &palette,
      ));
    }
    sidebar = sidebar
      .child(self.nav_row(
        "github",
        theme::ICON_GITHUB,
        "GitHub",
        snapshot.github,
        SidebarAction::OpenGithub,
        &palette,
      ))
      .children(snapshot.linear.map(|active| {
        self.nav_row(
          "linear",
          theme::ICON_LINEAR,
          "Linear",
          active,
          SidebarAction::OpenLinear,
          &palette,
        )
      }));

    let grouped = snapshot.repos.iter().any(|repo| repo.label.is_some());
    let any_rows = self.items.iter().any(|item| matches!(item, Item::Row(..)));
    let list = div()
      .selector("workspaces")
      .flex_1()
      .min_h_0()
      // A click on the empty list clears the selection; it is not a control.
      .cursor_default()
      .on_click(self.on_action(SidebarAction::ClearSelection))
      .on_drop(self.on_workspace_drop(None))
      .child(
        gpui::list(
          self.list.clone(),
          cx.processor(|this, ix, _, cx| this.item(ix, cx)),
        )
        .size_full(),
      );

    sidebar
      .children(self.sessions_section(&palette, cx))
      .when(
        grouped || any_rows || snapshot.repos.iter().any(|r| r.loading),
        |this| this.child(div().mx_2().mt_2().h_px().bg(palette.border)),
      )
      .child(
        section_heading("WORKSPACES", &palette)
          .when(snapshot.repos.iter().any(|r| r.active), |this| {
            this.child(self.open_workspaces_button(&palette, cx))
          }),
      )
      .when(snapshot.repos.is_empty(), |this| {
        this.child(self.no_repositories(&palette))
      })
      .child(list)
      .child(
        div()
          .absolute()
          .top_0()
          .bottom_0()
          .right_0()
          .w(zpx(1.))
          .bg(palette.border),
      )
      .child(self.resize_handle(&palette, cx))
      .on_drag_move(
        cx.listener(|this, event: &gpui::DragMoveEvent<ResizeDrag>, _, cx| {
          let width = f32::from(event.event.position.x)
            .round()
            .clamp(MIN_WIDTH, MAX_WIDTH);
          if this.drag_width != Some(width) {
            this.drag_width = Some(width);
            cx.notify();
          }
        }),
      )
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(|this, _, _, cx| this.finish_resize(cx)),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(|this, _, _, cx| this.finish_resize(cx)),
      )
      .when_some(snapshot.modal, |this, opacity| {
        this.child(
          modal_backdrop(&palette, opacity).on_click(self.on_action(SidebarAction::DismissModal)),
        )
      })
  }
}

/// The webview modal's backdrop, continued over the sidebar in the same
/// translucent black. It takes every click and hover.
fn modal_backdrop(palette: &Palette, opacity: f32) -> ObservedElement<gpui::Stateful<gpui::Div>> {
  div()
    .selector("modal-backdrop")
    .absolute()
    .inset_0()
    .bg(palette.scrim().alpha(opacity.clamp(0., 1.)))
    .occlude()
}

/// The search button's name and tooltip, with the shortcut it stands for.
#[cfg(target_os = "macos")]
const PALETTE_TOOLTIP: &str = "Command palette (⌘K)";
#[cfg(not(target_os = "macos"))]
const PALETTE_TOOLTIP: &str = "Command palette (Ctrl+K)";

/// The WORKSPACES heading's create button.
pub(super) const OPEN_WORKSPACES_LABEL: &str = "New workspace…";
const ADD_REPOSITORY_LABEL: &str = "Add repository…";

/// A row's stack button: a new workspace on the home row, one stacked on the
/// workspace elsewhere.
pub(super) fn stack_label(id: Option<i64>) -> &'static str {
  match id {
    None => "New workspace…",
    Some(_) => "Stack on this…",
  }
}

impl Sidebar {
  /// The WORKSPACES heading's Open button.
  /// A project with no repository: says so, and offers to add one.
  fn no_repositories(&self, palette: &Palette) -> impl IntoElement {
    div().px_2().py_2().child(
      ui::EmptyState::new("no-repositories", "No repositories", palette)
        .icon(theme::ICON_FOLDER_PLUS)
        .message("Add one to start a workspace.")
        .action(
          ui::Button::new("add-repository", palette)
            .size(ui::Size::Sm)
            .label(ADD_REPOSITORY_LABEL)
            .on_click(self.on_action(SidebarAction::AddRepository)),
        ),
    )
  }

  fn open_workspaces_button(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    self.row_button(
      "open-workspaces".into(),
      theme::ICON_PR_CREATE,
      OPEN_WORKSPACES_LABEL,
      None,
      SidebarAction::OpenWorkspaces,
      Side::Top,
      palette,
      cx,
    )
  }

  /// The strip the traffic lights sit in on macOS, with the back and
  /// forward arrows at its end; elsewhere, a strip of its own.
  fn title_bar(&self, palette: &Palette) -> impl IntoElement {
    let arrow = |id: &'static str, icon, label: &'static str, can: bool, action| {
      ui::IconButton::new(id, icon, label, palette)
        .disabled(!can)
        .when(can, |this| this.on_click(self.on_action(action)))
    };
    div()
      .relative()
      .flex_none()
      .w_full()
      .h(px(title_bar::HEIGHT))
      .when(title_bar::SHOWN, |this| {
        this.child(title_bar::drag_area("sidebar-title-bar"))
      })
      .child(
        div()
          .absolute()
          .top_0()
          .right_0()
          .h_full()
          .pr_2()
          .flex()
          .items_center()
          .gap_1()
          // Keep presses on the arrows from reaching the drag area, which would move the window.
          .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
          .child(arrow(
            "nav-back",
            theme::ICON_ARROW_LEFT,
            "Previous view",
            self.snapshot.can_back,
            SidebarAction::Back,
          ))
          .child(arrow(
            "nav-forward",
            theme::ICON_ARROW_RIGHT,
            "Next view",
            self.snapshot.can_forward,
            SidebarAction::Forward,
          )),
      )
  }

  /// A square header button with a tooltip below it.
  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  fn header_button(
    &self,
    id: &'static str,
    icon_path: &'static str,
    tooltip: &'static str,
    disabled_reason: Option<&str>,
    active: bool,
    action: SidebarAction,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let key = SharedString::from(id);
    let disabled = disabled_reason.is_some();
    let tip = disabled_reason.unwrap_or(tooltip).to_string();
    div()
      .relative()
      .flex_none()
      .child(
        ui::IconButton::new(id, icon_path, tooltip, palette)
          .outline()
          .selected(active)
          .disabled(disabled)
          .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            this.hover_tooltip(key.clone(), *hovered, cx)
          }))
          .when(!disabled, |this| this.on_click(self.on_action(action))),
      )
      .when(self.tooltip_shown(id), |this| {
        this.child(self.tooltip_anchor(Side::Bottom, TooltipContent::Text(tip.into()), 0., cx))
      })
  }

  /// A small action button inside a row, with a tooltip.
  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  fn row_button(
    &self,
    id: SharedString,
    icon_path: &'static str,
    tooltip: &'static str,
    disabled_reason: Option<&str>,
    action: SidebarAction,
    side: Side,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let disabled = disabled_reason.is_some();
    let tip = disabled_reason.unwrap_or(tooltip).to_string();
    let key = id.clone();
    div()
      .a11y_disabled(disabled)
      .selector(id.clone())
      .role(Role::Button)
      .aria_label(tooltip)
      .relative()
      .flex()
      .flex_none()
      .items_center()
      .justify_center()
      .size(zpx(20.))
      .rounded_sm()
      .when(!disabled, |this| {
        this
          .cursor_pointer()
          .hover(|style| style.bg(palette.hover()))
      })
      .when(disabled, |this| this.opacity(0.4))
      .child(icon(icon_path, 16., palette.foreground))
      .on_hover(
        cx.listener(move |this, hovered: &bool, _, cx| {
          this.hover_tooltip(key.clone(), *hovered, cx)
        }),
      )
      // A click closes the tooltip, as base-ui's does, so it never covers what the button opens.
      .on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
          if this.tooltip.take().is_some() {
            cx.notify();
          }
        }),
      )
      .when(self.tooltip_shown(&id), |this| {
        this.child(self.tooltip_anchor(side, TooltipContent::Text(tip.into()), 0., cx))
      })
      // Swallow clicks on a disabled button too, so the row is not selected.
      .on_click(if disabled {
        Box::new(|_: &ClickEvent, _: &mut Window, cx: &mut App| cx.stop_propagation())
          as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>
      } else {
        Box::new(self.on_action(action))
      })
  }

  /// The agent, shell and stack buttons of a home row.
  fn row_actions(
    &self,
    prefix: &str,
    id: Option<i64>,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> gpui::Div {
    let snapshot = &self.snapshot;
    div()
      .flex()
      .flex_none()
      .items_center()
      .gap_0p5()
      .child(self.row_button(
        format!("{prefix}-start-agent").into(),
        theme::ICON_BOT,
        "Start agent",
        snapshot.agent_unavailable.as_deref(),
        SidebarAction::StartAgent { id },
        Side::Bottom,
        palette,
        cx,
      ))
      .child(self.row_button(
        format!("{prefix}-open-shell").into(),
        theme::ICON_TERMINAL,
        "Open shell",
        snapshot.shell_unavailable.as_deref(),
        SidebarAction::OpenShell { id },
        Side::Bottom,
        palette,
        cx,
      ))
      .child(self.row_button(
        format!("{prefix}-stack").into(),
        if id.is_none() {
          theme::ICON_PR_CREATE
        } else {
          theme::ICON_LAYERS
        },
        stack_label(id),
        None,
        SidebarAction::Stack { id },
        Side::Bottom,
        palette,
        cx,
      ))
  }

  /// A repository's home row: its checked-out branch, with the agent, shell
  /// and stack buttons showing on hover for the active repository.
  fn home_row(
    &self,
    repo: &RepoSection,
    palette: &Palette,
    fold: Option<ui::FoldToggle>,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let label = repo.home_ref.clone().unwrap_or_else(|| "…".into());
    let key = SharedString::from(format!("home:{}", repo.path));
    let group_header = fold.is_some();
    let title: gpui::AnyElement = match &repo.label {
      // Several repositories: the name over the checked-out branch.
      Some(name) => div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
          div()
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .font_weight(gpui::FontWeight::MEDIUM)
            .gap_1p5()
            .child(div().min_w_0().truncate().child(name.clone()))
            // A group header says how many workspaces the group holds, folded or not.
            .when_some(
              workspace_count(repo).filter(|_| group_header),
              |this, count_n| {
                let count = ui::Count::new(count_n, palette).when(repo.home_selected, |c| {
                  c.on_selected(palette.sidebar_foreground)
                });
                let noun = if count_n == 1 {
                  "workspace"
                } else {
                  "workspaces"
                };
                this.child(
                  div()
                    .id(SharedString::from(format!("count-{name}")))
                    .flex_none()
                    .font_weight(gpui::FontWeight::NORMAL)
                    .role(gpui::Role::Label)
                    .aria_label(format!("{count_n} {noun}"))
                    .test_support()
                    .child(count),
                )
              },
            )
            // The chevron hangs in the gutter left of the name, so the text keeps its place.
            .when_some(fold, |this, fold| {
              this.child(
                div()
                  .absolute()
                  .left(zpx(-20.))
                  .top_0()
                  .bottom_0()
                  .flex()
                  .items_center()
                  .child(fold),
              )
            }),
        )
        .when_some(
          repo.home_ref.clone().filter(|_| !repo.missing),
          |this, home_ref| {
            this.child(
              ui::text(div(), TextSize::Code)
                .min_w_0()
                .truncate()
                .font_family(theme::MONO_FONT)
                .text_color(palette.muted_foreground)
                .child(home_ref),
            )
          },
        )
        .into_any_element(),
      None => div()
        .flex_1()
        .min_w_0()
        .truncate()
        .map(ui::mono)
        .child(label.clone())
        .into_any_element(),
    };
    let shown = self.tooltip_shown(&key);
    let tip = TooltipContent::Branch {
      name: None,
      title: label.clone().into(),
      target: None,
      conflicted: false,
      pr: None,
    };
    ui::Row::new(key.clone(), palette)
      .debug_selector({
        let selector = match &repo.label {
          Some(name) if !repo.active => format!("home-{name}"),
          _ => "home".to_string(),
        };
        move || selector
      })
      .role(Role::Button)
      .label(label)
      .density(ui::RowDensity::Default)
      .selected(repo.home_selected)
      .relative()
      .gap_1p5()
      .mx_2()
      // A group header spans its rows, its chevron in the gutter left of the name.
      .when(group_header, |this| this.mx_0().pl_4())
      .rounded_md()
      .text_color(palette.sidebar_foreground)
      .when(repo.missing, |this| this.opacity(0.5))
      // A group header names its repository, so only a lone home row keeps the house.
      .when(repo.label.is_none(), |this| {
        this.leading(icon(theme::ICON_HOUSE, 16., palette.sidebar_foreground))
      })
      .child(title)
      .when(repo.missing, |this| {
        this.child(
          ui::text(div(), TextSize::Sm)
            .flex_none()
            .text_color(palette.muted_foreground)
            .child("missing"),
        )
      })
      // The actions show only while hovered.
      .when(
        repo.active && self.hovered_row.as_ref() == Some(&key),
        |this| this.child(self.row_actions("home", None, palette, cx)),
      )
      .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
        this.hover_row_tooltip(key.clone(), *hovered, cx)
      }))
      .when(shown, |this| {
        this.overlay(self.tooltip_anchor(Side::Right, tip, 0., cx))
      })
      .on_click(self.on_action(SidebarAction::SelectHome {
        repo_path: repo.path.clone(),
      }))
      .on_mouse_down(
        MouseButton::Right,
        self.on_menu(
          SidebarAction::HomeMenu {
            repo_path: repo.path.clone(),
          },
          cx,
        ),
      )
  }

  /// The project button at the sidebar's top left: the project's initial
  /// and name, or "Unsaved project". A click opens the project menu.
  fn project_button(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    let (name, initial) = project_label(self.snapshot.project.as_deref());
    let (name, initial): (SharedString, SharedString) = (name.into(), initial.into());
    let saved = self.snapshot.project.is_some();
    let key = SharedString::from("project-button");
    let bounds = self.project_button_bounds.clone();
    let anchor = self.menu_anchor.clone();
    let sink = self.sink.clone();
    let this = cx.entity().downgrade();
    let picker =
      ui::Picker::new("project-button", palette)
        .label("Project")
        .placement(ui::PickerPlacement::Toolbar)
        .full_width()
        .open(self.project_menu_open)
        .badge(initial)
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
          this.hover_tooltip(key.clone(), *hovered, cx)
        }))
        .on_click({
          let bounds = bounds.clone();
          move |_, _, cx| {
            let closing = this
              .update(cx, |this, _| std::mem::take(&mut this.press_closes_menu))
              .unwrap_or(false);
            if closing {
              return;
            }
            anchor.set(MenuAnchor::Button(bounds.get()));
            this
              .update(cx, |this, cx| {
                this.menu_generation += 1;
                this.project_menu_open = true;
                // A click closes the tooltip, as header buttons do.
                this.tooltip = None;
                cx.notify();
              })
              .ignore_closed();
            sink(SidebarAction::ProjectMenu, cx);
          }
        });
    // An unsaved project reads as the picker's placeholder.
    let picker = if saved {
      picker.value(name)
    } else {
      picker.placeholder(name)
    };
    div()
      .relative()
      .flex_1()
      .min_w_0()
      // Whether the menu was open at the press, before the shell's press closes it.
      .cursor_default()
      .on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, _| this.press_closes_menu = this.project_menu_open),
      )
      .child(picker)
      // The button's outer edge, so its menu opens under it at its width.
      .child(
        gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
          .absolute()
          .top_0()
          .left_0()
          .size_full(),
      )
      .when(self.tooltip_shown("project-button"), |this| {
        this.child(
          self.tooltip_anchor(
            Side::Bottom,
            TooltipContent::Text(
              if self.snapshot.project.is_some() {
                "Switch project"
              } else {
                "Unsaved project: save it or switch"
              }
              .into(),
            ),
            0.,
            cx,
          ),
        )
      })
  }

  /// A repository's group header in a window with several: the
  /// repository's home row (its clone and checked-out branch), with a fold
  /// chevron left of the name.
  fn group_header(
    &self,
    repo: &RepoSection,
    name: &str,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let fold = ui::FoldToggle::new(
      format!("group-{name}"),
      name.to_string(),
      repo.collapsed,
      palette,
    )
    .on_toggle(self.on_action(SidebarAction::ToggleRepo {
      repo_path: repo.path.clone(),
    }));
    self.home_row(repo, palette, Some(fold), cx)
  }

  /// A row above the workspace list: GitHub or Linear.
  fn nav_row(
    &self,
    id: &'static str,
    icon_path: &'static str,
    text: &'static str,
    active: bool,
    action: SidebarAction,
    palette: &Palette,
  ) -> impl IntoElement {
    ui::Row::new(id, palette)
      .role(Role::Button)
      .label(text)
      .density(ui::RowDensity::Default)
      .selected(active)
      .gap_1p5()
      .mx_2()
      .rounded_md()
      .text_color(palette.sidebar_foreground)
      .leading(icon(icon_path, 16., palette.sidebar_foreground))
      .child(div().flex_1().min_w_0().truncate().child(text))
      .on_click(self.on_action(action))
  }

  /// The strip on the sidebar's right edge that drags its width, or resets
  /// it on double click.
  fn resize_handle(&self, palette: &Palette, _cx: &mut Context<Self>) -> impl IntoElement {
    let dragging = self.drag_width.is_some();
    let primary = palette.primary;
    let sink = self.sink.clone();
    div()
      .selector("resize-handle")
      .absolute()
      .top_0()
      .bottom_0()
      // Inside the sidebar, so the screen keeps every click right of it.
      .right_0()
      .w(zpx(4.))
      .cursor_ew_resize()
      .when(dragging, |this| this.bg(primary))
      .hover(move |style| style.bg(palette.handle_hover()))
      .on_drag(ResizeDrag, |drag, _, _, cx| cx.new(|_| *drag))
      .on_click(move |event: &ClickEvent, _, cx| {
        cx.stop_propagation();
        if event.click_count() >= 2 {
          sink(SidebarAction::ResetSidebarWidth, cx);
        }
      })
  }

  /// Entry `ix` of the workspace list, spaced as the list and its
  /// repository sections were as flex columns.
  fn item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
    let Some(&item) = self.items.get(ix) else {
      return div().into_any_element();
    };
    let index = item.repo();
    let Some(repo) = self.snapshot.repos.get(index) else {
      return div().into_any_element();
    };
    let palette = theme::palette(self.snapshot.dark);
    let first_of_repo = ix == 0 || self.items[ix - 1].repo() != index;
    let gap = match item {
      _ if ix == 0 => 0.,
      _ if first_of_repo => 2.,
      _ => ROW_GAP,
    };
    let content = match item {
      Item::Label(_) => {
        let name = repo.label.as_deref().unwrap_or_default();
        self
          .group_header(repo, name, &palette, cx)
          .into_any_element()
      }
      Item::Skeleton(_, i) => skeleton_row(i, &palette).into_any_element(),
      Item::Row(_, row) => match repo.workspaces.get(row) {
        Some(row) => {
          // Ids are per repository; rows of other repositories get their own keys.
          let prefix = if repo.active {
            String::new()
          } else {
            format!("repo{index}-")
          };
          let indent = if repo.label.is_some() {
            GROUP_INDENT
          } else {
            0.
          };
          self
            .workspace_row(
              row,
              repo,
              RowPlace {
                prefix: &prefix,
                indent,
                nested: false,
              },
              &palette,
              cx,
            )
            .into_any_element()
        }
        None => div().into_any_element(),
      },
    };
    let last = ix + 1 == self.items.len();
    let last_of_repo = last || self.items[ix + 1].repo() != index;
    // The focused group gets a blue bar at the sidebar's edge, one stretch per entry.
    let edge = repo
      .label
      .as_deref()
      .filter(|_| group_focused(repo))
      .map(|name| {
        let selector = match item {
          Item::Label(_) => format!("edge-{name}"),
          Item::Skeleton(_, i) | Item::Row(_, i) => format!("edge-{name}-{i}"),
        };
        let head = matches!(item, Item::Label(_));
        let radius = zpx(1.5);
        div()
          .absolute()
          .left(zpx(2.))
          .w(zpx(3.))
          // The header's stretch starts at the header; a row's bridges the gap above it.
          .map(|this| {
            if head {
              this.top(zpx(gap))
            } else {
              this.top_0()
            }
          })
          .map(|this| {
            if last {
              this.bottom(gpui::rems(0.5))
            } else {
              this.bottom_0()
            }
          })
          .when(head, |this| this.rounded_tl(radius).rounded_tr(radius))
          .when(last_of_repo, |this| {
            this.rounded_bl(radius).rounded_br(radius)
          })
          .bg(palette.primary.opacity(0.55))
          .selector(selector)
      });
    // Each repository gets its own element, so per-repository workspace ids do not collide.
    div()
      .id(("repo-section", index))
      .relative()
      .px_2()
      .pt(zpx(gap))
      .when(last, |this| this.pb_2())
      .child(content)
      .children(edge)
      .into_any_element()
  }

  /// A workspace of `repo`, drawn at `place`.
  fn workspace_row(
    &self,
    row: &SidebarRow,
    repo: &RepoSection,
    place: RowPlace,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement + use<> {
    let RowPlace {
      prefix,
      indent: group_indent,
      nested,
    } = place;
    let id = row.id;
    let repo_active = repo.active;
    let key = SharedString::from(format!("{prefix}workspace:{id}"));
    let selector = format!("{prefix}workspace-{id}");
    let branch_color = match row.pr {
      Some(pr) => pr_color(pr, palette),
      None => palette.muted_foreground,
    };

    let label = row.name.as_ref().unwrap_or(&row.title).clone();
    let tip = TooltipContent::Branch {
      name: row.name.clone().map(Into::into),
      title: row.title.clone().into(),
      target: row.target.clone().map(Into::into),
      conflicted: row.conflicted,
      pr: row.pr,
    };

    let leading: gpui::AnyElement = if row.archiving {
      ui::spinner(("archiving", id as u64), 12., palette.muted_foreground).into_any_element()
    } else if row.archived {
      div()
        .selector(format!("{prefix}workspace-{id}-archived"))
        .role(Role::Image)
        .aria_label("Archived")
        .flex_none()
        .child(icon(theme::ICON_ARCHIVE, 12., palette.muted_foreground))
        .into_any_element()
    } else {
      // The React sidebar flips the branch icon vertically.
      div()
        .selector(format!("{prefix}workspace-{id}-icon"))
        .relative()
        .flex_none()
        .child(
          icon(theme::ICON_PR, 12., branch_color)
            .with_transformation(Transformation::scale(gpui::size(1., -1.))),
        )
        // The PR's review decision: a pip hanging off the bottom-right corner.
        .when_some(row.review, |this, review| {
          let (name, label, color) = match review {
            ReviewPip::Approved => ("approved", "PR approved", palette.success),
            ReviewPip::ChangesRequested => {
              ("changes-requested", "Changes requested", palette.pr_closed)
            }
          };
          this.child(
            div()
              .selector(format!("{prefix}workspace-{id}-{name}"))
              .role(Role::Image)
              .aria_label(label)
              .absolute()
              .right(px(-4.))
              .bottom(px(-3.))
              .size(px(6.))
              .rounded_full()
              .border_1()
              .border_color(palette.sidebar)
              .bg(color),
          )
        })
        .into_any_element()
    };

    let indicators = div()
      .flex()
      .flex_none()
      .items_center()
      .gap_1()
      // A conflict is one danger dot: the red status dot already says it.
      .when(
        row.conflicted
          && !row
            .status
            .as_ref()
            .is_some_and(|s| s.color == StatusColor::Red),
        |this| {
          this.child(div().selector(format!("conflict-{id}")).child(ui::Dot::new(
            Tone::Danger,
            "Conflict",
            palette,
          )))
        },
      )
      .when_some(row.status.as_ref(), |this, status| {
        let color = status_color(status.color, palette);
        if status.spin {
          this.child(ui::spinner(("spin", id as u64), 14., color))
        } else {
          this.child(
            div()
              .selector(format!("status-{id}"))
              .role(Role::Image)
              .aria_label(match status.color {
                StatusColor::Red => "Conflict",
                StatusColor::Yellow => "Uncommitted changes",
                StatusColor::Neutral => "Idle",
              })
              .flex_none()
              .size(zpx(8.))
              .rounded_full()
              .bg(color),
          )
        }
      });

    // Archiving or archived rows are dimmed and take no clicks.
    let inert = row.archiving || row.archived;
    let interactive = repo_active && !inert;
    let peek = !row.selected
      && self
        .peek
        .as_deref()
        .is_some_and(|dir| runs_in(dir, &row.path));
    let row_el = ui::Row::new(selector, palette)
      .role(Role::Button)
      .label(label.clone())
      .density(ui::RowDensity::Compact)
      .selected(row.selected)
      .muted(nested)
      .interactive(!inert)
      .relative()
      .gap_1p5()
      .pl(zpx(row_indent(row.depth) + group_indent))
      .pr_2()
      .rounded_md()
      .text_color(palette.sidebar_foreground)
      .when(inert, |this| this.opacity(0.5))
      .when(peek, |this| {
        // The row's own hover fill, as if the pointer rested on it.
        let fill = this.hover_fill();
        this
          .when_some(fill, |this, fill| this.bg(fill))
          .debug_selector(move || format!("workspace-peek-{id}"))
      })
      .when(row.depth == 1, |this| {
        // An elbow into the row, not a bar that reads as a selection marker.
        this.overlay(
          div()
            .selector(format!("{prefix}workspace-{id}-elbow"))
            .absolute()
            .top(zpx(-ELBOW_REACH))
            .left(zpx(guide_left(row.depth) + group_indent))
            .h(zpx(theme::ROW_HEIGHT_COMPACT / 2. + ELBOW_REACH))
            .w(zpx(6.))
            .border_l_1()
            .border_b_1()
            .border_color(palette.stack_connector()),
        )
      })
      .when(row.depth > 1, |this| {
        // Deeper rows keep the first level's indent: a line from the icon above.
        this.overlay(
          div()
            .selector(format!("{prefix}workspace-{id}-line"))
            .absolute()
            .top(zpx(-ELBOW_REACH))
            .left(zpx(guide_left(row.depth) + group_indent))
            .h(zpx(2. * ELBOW_REACH - ROW_GAP))
            .w(zpx(1.))
            .border_l_1()
            .border_color(palette.stack_connector()),
        )
      })
      .leading(leading)
      .child(
        div()
          .selector(format!("{prefix}workspace-{id}-title"))
          .flex_1()
          .min_w_0()
          .truncate()
          .text_color(palette.sidebar_foreground)
          .child(label.clone()),
      )
      .child(indicators)
      .on_hover(cx.listener({
        let key = key.clone();
        let prefetch = !inert && !row.selected && repo_active;
        move |this, hovered: &bool, _, cx| {
          this.hover_row_tooltip(key.clone(), *hovered, cx);
          if prefetch {
            this.hover_workspace(id, *hovered, cx);
          }
        }
      }))
      .when(self.tooltip_shown(&key), |this| {
        this.overlay(self.tooltip_anchor(Side::Right, tip, 0., cx))
      })
      .when(!inert && repo_active, |this| {
        this.on_click(self.on_row_click(id))
      })
      .when(!inert && !repo_active, |this| {
        this.on_click(self.on_action(SidebarAction::OpenRepoWorkspace {
          repo_path: repo.path.clone(),
          id,
        }))
      })
      .when(interactive, |this| {
        let primary = palette.primary;
        this
          .on_drag(
            DraggedWorkspace {
              id,
              title: label.clone().into(),
              palette: *palette,
            },
            |dragged, _, _, cx| cx.new(|_| dragged.clone()),
          )
          .drag_over::<DraggedWorkspace>(move |style, dragged, _, _| {
            if dragged.id == id {
              style
            } else {
              style.bg(primary.opacity(0.2))
            }
          })
          .on_drop(self.on_workspace_drop(Some(id)))
      })
      // An inert row swallows the click, so it does not clear the selection.
      .when(inert, |this| {
        this.on_click(|_, _, cx| cx.stop_propagation())
      })
      // An archived row has no menu: its workspace is gone.
      .when(!row.archived, |this| {
        this.on_mouse_down(
          MouseButton::Right,
          self.on_menu(
            if repo_active && row.selected && self.snapshot.bulk_archive.is_some_and(|n| n > 1) {
              SidebarAction::WorkspacesMenu
            } else if repo_active {
              SidebarAction::WorkspaceMenu { id }
            } else {
              SidebarAction::RepoWorkspaceMenu {
                repo_path: repo.path.clone(),
                id,
              }
            },
            cx,
          ),
        )
      });

    if row.exiting {
      // Collapse out before the archived workspace leaves the data, as in the React sidebar.
      row_el
        .with_animation(
          ("exiting", id as u64),
          Animation::new(Duration::from_millis(200)),
          |row, delta| row.h(zpx(32. * (1. - delta))).opacity(1. - delta),
        )
        .into_any_element()
    } else {
      row_el.into_any_element()
    }
  }
}

/// A placeholder row while the workspace list loads.
fn skeleton_row(index: usize, palette: &Palette) -> impl IntoElement {
  // Varying widths, like the React sidebar's skeleton.
  let width = [70., 55., 80., 60., 75., 50.][index % 6];
  div()
    .selector(format!("skeleton-{index}"))
    .flex()
    .items_center()
    .gap_2()
    .h(zpx(32.))
    .px_2()
    .child(div().size(zpx(16.)).rounded_md().bg(palette.muted))
    .child(
      div()
        .h(zpx(16.))
        .w(gpui::relative(width / 100.))
        .rounded_md()
        .bg(palette.muted),
    )
}
