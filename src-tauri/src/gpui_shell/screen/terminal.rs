//! The workspace terminal pane (`WorkspaceTerminalPane`): a row of agent
//! and shell terminals below the tab, each a column with its own header.
//!
//! The terminals run on PTYs GPUI starts itself ([`terminal_data`]) and
//! draw through a terminal emulator ([`terminal_emu`]). React still owns
//! which agent session is active and what a new one starts with: it says
//! so in the route, and hears back when the pane activates, closes or
//! starts a session (`terminal.*` fields).
//!
//! [`terminal_data`]: super::terminal_data
//! [`terminal_emu`]: super::terminal_emu

use crate::core::pty_remote_supervisor::clean_title;
use crate::gpui_shell::native::Toast;
use crate::gpui_shell::sidebar;
use crate::gpui_shell::ui::radius;
use crate::gpui_shell::ui::{zpx, DismissExt as _};
use crate::gpui_shell::web_link::WebLink;
use crate::lock_ext::LockExt as _;
use crate::result_ext::ResultExt;
use gpui_kit::base::ObservedElement;
use std::{
  cell::Cell,
  rc::Rc,
  sync::Arc,
  time::{Duration, Instant},
};
use treq_ui::SelectorExt as _;

use futures::StreamExt as _;
use gpui_kit::component::{
  input::{Escape, Input, InputEvent, InputState},
  Sizable,
};
use serde::{Deserialize, Serialize};
use tauri_plugin_gpui::gpui::{
  self, anchored, deferred, div, img, linear_color_stop, linear_gradient, point, prelude::*, px,
  relative, AnyElement, App, Bounds, ClipboardItem, Context, Div, Entity, ExternalPaths,
  FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels,
  ScrollHandle, ScrollWheelEvent, SharedString, Subscription, Task, Window,
};

use super::{
  code_data::{self, Environment, ENVIRONMENT_SETTING},
  environment,
  terminal_data::{self, AgentStart, Host, Listening, Live, RemoteTarget, Spawn},
  terminal_emu::{self, encode_key, paste_bytes, Key, Mouse, MouseAction, SelectKind},
  terminal_lightbox::{Lightbox, LightboxEvent},
  terminal_send::{assets_for, shell_quote, SendAsset},
  ActionSink, ScreenAction,
};
use crate::gpui_shell::{
  native::NativeEvent,
  popup::{PopupSink, Side, TooltipContent},
  theme::{self, Palette},
  tooltips::{HasTooltips, Tooltips},
  ui::{self, TextSize},
};

/// `useTerminalPaneHeightResize`: the pane's share of the workspace view.
const HEIGHT_DEFAULT: f32 = 33.;
/// Another workspace's terminal, while not hovered or focused.
const DIMMED_OPACITY: f32 = 0.55;
const HEIGHT_MIN: f32 = 15.;
const HEIGHT_MAX: f32 = 60.;
/// `h-1`: the divider above the pane, outside its share of the view.
const DIVIDER_HEIGHT: f32 = 4.;
/// `h-7`: a column's header.
const HEADER_HEIGHT: f32 = 28.;
/// An undragged column never gets narrower than this share of the row (or 300px).
const MIN_COLUMN_SHARE: f32 = 0.4;
/// A dragged column's minimum: its header's buttons still fit.
const MIN_DRAGGED_WIDTH: f32 = 120.;
/// A resized grid reaches the PTY once it stays this long, as VS Code's
/// terminal debounces: each resize makes the program redraw its screen.
const PTY_SETTLE: Duration = Duration::from_millis(100);
/// `onTerminalIdle` fires this long after the process last wrote.
const IDLE_AFTER: Duration = Duration::from_millis(2000);
/// The chat log snapshots the screen at most this often while it changes.
const CHAT_THROTTLE: Duration = Duration::from_secs(1);
/// xterm's cursor blink.
const BLINK: Duration = Duration::from_millis(600);
/// The scrollbar's width (`w-2`).
const SCROLLBAR: f32 = 8.;
/// `pt-1` above the grid.
const TOP_PAD: f32 = 4.;
/// Maximize/restore needs both Cmd and Ctrl: Super and Ctrl off macOS.
const MAXIMIZE_KEYS: &str = if cfg!(target_os = "macos") {
  "⌘ + Ctrl + J"
} else {
  "Super + Ctrl + J"
};
/// `RemoteTerminalPanel`'s xterm font size: mono beside 13px sans.
const REMOTE_FONT_SIZE: f32 = 12.;
/// `h-8`: a remote session's header.
const REMOTE_HEADER_HEIGHT: f32 = 32.;

/// A new session's start that React keeps (`pendingSessionData`), for the
/// sessions React still creates itself. Sessions the backend starts keep
/// theirs in `core::agent_launch` instead.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pending {
  /// The pane's id for the session.
  pub session_id: i64,
  pub pending_prompt: Option<String>,
  pub permission_mode: Option<String>,
  pub agent: Option<String>,
  pub workspace_path: Option<String>,
  pub profile: Option<String>,
}

impl Pending {
  fn start(&self) -> super::launch_data::PendingSession {
    super::launch_data::PendingSession {
      pending_prompt: self.pending_prompt.clone(),
      permission_mode: self.permission_mode.clone(),
      agent: self.agent.clone(),
      workspace_path: self.workspace_path.clone(),
      profile: self.profile.clone(),
      review: false,
    }
  }
}

/// Something Dashboard asks of the pane (its imperative handle).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Command {
  /// Bumped per command, so each runs once.
  pub nonce: u64,
  /// `toggleCollapse`, `toggleMaximize`, `newShell`, `newAgent`,
  /// `closeWorkspace`, `send`, `focusSession`, `openRemote`.
  pub kind: String,
  pub dir: Option<String>,
  pub session_id: Option<i64>,
  pub text: Option<String>,
  /// `openRemote`'s persistent session.
  pub remote: Option<RemoteTarget>,
}

/// What the route says about the pane while GPUI draws it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Route {
  /// The active agent session, while the workspace view shows.
  pub active_session_id: Option<i64>,
  pub pending: Vec<Pending>,
  /// Bumped when React's session list changes.
  pub sessions_revision: u64,
  /// Dashboard's latest commands; those newer than the last run go once.
  pub commands: Vec<Command>,
  /// A remote repository is active: a new shell runs on the host, in the
  /// session the window resolves (`resolveRemoteShell`).
  pub remote_shell: bool,
  /// The window's main repository, which pane session ids are relative to,
  /// while a supporting one is on screen. Empty: the one on screen.
  pub main_repo_path: String,
}

/// `TerminalSessionSummary`, which the sidebar spins on.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
  pub id: String,
  pub kind: &'static str,
  pub name: String,
  pub branch_name: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub repo_path: Option<String>,
  pub is_main_repo: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub agent: Option<String>,
  pub is_streaming: bool,
}

/// What the pane needs from the workspace around it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
  pub repo_path: String,
  /// The selected workspace's directory, else the repository's.
  pub working_directory: String,
  pub current_branch: String,
  /// Workspace directories and their branches, for column labels.
  pub branches: Vec<(String, String)>,
  /// Workspace directories and their display titles, which the labels show
  /// in place of the branch.
  pub titles: Vec<(String, String)>,
  /// Workspace ids by directory, so a new agent opens in its column's.
  pub workspace_ids: Vec<(String, i64)>,
  /// The shown workspace's directory and diff line counts, from the
  /// workspace view's tab row.
  pub loc: Option<(String, super::workspace::Loc)>,
}

impl Place {
  /// What a column's chip calls the workspace at `dir`: its title, else its
  /// branch. None for a directory outside every workspace.
  pub fn workspace_label(&self, dir: &str) -> Option<String> {
    let find = |list: &[(String, String)]| {
      list
        .iter()
        .find(|(path, _)| path == dir)
        .map(|(_, v)| v.clone())
    };
    find(&self.titles).or_else(|| find(&self.branches))
  }

  /// The diff line counts a column's chip shows for the workspace at
  /// `dir`: None when unknown or both zero.
  pub fn workspace_loc(&self, dir: &str) -> Option<&super::workspace::Loc> {
    self
      .loc
      .as_ref()
      .filter(|(path, loc)| path == dir && (loc.insertions > 0 || loc.deletions > 0))
      .map(|(_, loc)| loc)
  }
}

/// `scrollTerminalFullyIntoView`: how far the row scrolls right (negative:
/// left) for the column to be fully visible; a column wider than the row
/// lines its left edge up.
pub fn scroll_delta(row: (f32, f32), column: (f32, f32)) -> f32 {
  if column.1 - column.0 > row.1 - row.0 || column.0 < row.0 {
    column.0 - row.0
  } else if column.1 > row.1 {
    column.1 - row.1
  } else {
    0.
  }
}

/// Whether a click extends the selection instead of starting one:
/// shift+click, as in VS Code, so a block can span a scroll.
pub fn click_extends(click_count: usize, shift: bool, has_selection: bool) -> bool {
  click_count == 1 && shift && has_selection
}

/// The index of the column most shown in the row `row`, counted only when
/// at least half of it (or of the row, for a column wider than it) shows.
pub fn most_visible(
  row: (f32, f32),
  columns: impl IntoIterator<Item = (f32, f32)>,
) -> Option<usize> {
  let width = row.1 - row.0;
  columns
    .into_iter()
    .enumerate()
    .filter_map(|(i, c)| {
      let shown = (c.1.min(row.1) - c.0.max(row.0)).max(0.);
      (shown > 0. && shown * 2. >= (c.1 - c.0).min(width)).then_some((i, shown))
    })
    .max_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(i, _)| i)
}

/// How far shift+wheel scrolls the row right: down is right, whether the
/// platform reports it vertically or already turned it horizontal.
pub fn shift_scroll_right(dx: f32, dy: f32) -> f32 {
  if dy.abs() >= dx.abs() {
    -dy
  } else {
    dx
  }
}

/// `resizeTerminalPair`: moves the divider between two columns, neither
/// going below `min`.
pub fn resize_pair(left: f32, right: f32, delta: f32, min: f32) -> (f32, f32) {
  let next_left = (left + delta).max(min);
  let next_right = (right - (next_left - left)).max(min);
  (next_left, next_right)
}

/// Lines a selection drag at `y` scrolls a view spanning `top..bottom`:
/// up (positive) past the top, down past the bottom, as xterm does.
pub fn edge_scroll(y: f32, top: f32, bottom: f32) -> i32 {
  if y < top {
    1
  } else if y > bottom {
    -1
  } else {
    0
  }
}

/// The pane height after its edge, at `from` percent of a `view` tall view,
/// is dragged `up` pixels: relative to where it was grabbed, so a click
/// leaves it as it was.
pub fn drag_height(from: f32, up: f32, view: f32) -> f32 {
  if view <= 0. {
    return from;
  }
  (from + up / view * 100.).clamp(HEIGHT_MIN, HEIGHT_MAX)
}

/// The row's scrollbar thumb, as its left edge and width, for a row
/// `view` wide that scrolls `max` and is scrolled to `offset`.
pub fn scrollbar_thumb(view: f32, max: f32, offset: f32) -> (f32, f32) {
  let width = (view * view / (view + max)).clamp(32_f32.min(view), view);
  let left = if max > 0. {
    offset.clamp(0., max) / max * (view - width)
  } else {
    0.
  };
  (left, width)
}

/// The column to focus once `closed` goes: the one that takes its place,
/// else the one before.
pub fn neighbour(order: &[String], closed: &str) -> Option<String> {
  let index = order.iter().position(|id| id == closed)?;
  let rest: Vec<&String> = order.iter().filter(|id| *id != closed).collect();
  rest.get(index).or(rest.last()).map(|id| (*id).clone())
}

pub fn agent_column_id(pane_id: i64) -> String {
  format!("agent-{pane_id}")
}

/// `base` scaled by the UI zoom, read off the window's rem size.
fn zoomed_font_size(base: f32, rem: Pixels) -> f32 {
  (base * f32::from(rem) / crate::gpui_shell::ui::BASE_REM).round()
}

/// xterm's cell: the font's advance and height, each rounded down to whole
/// device pixels.
pub fn cell_size(advance: f32, height: f32, scale: f32) -> (f32, f32) {
  let down = |v: f32| (v * scale).floor() / scale;
  (down(advance), down(height))
}

/// Where cell (`row`, `col`) starts in the grid, for the text and the
/// cursor alike. Plain pixels: `cell` is measured at the zoomed font size.
pub fn cell_origin(row: usize, col: usize, (w, h): (f32, f32)) -> gpui::Point<Pixels> {
  point(px(col as f32 * w), px(TOP_PAD + row as f32 * h))
}

/// The cursor on cell (`row`, `col`): a bar when focused (drawn while
/// `on`, for the blink), an outlined cell when not.
pub fn cursor_div(
  (row, col): (usize, usize),
  (w, h): (f32, f32),
  (focused, on): (bool, bool),
  color: gpui::Hsla,
) -> ObservedElement<gpui::Stateful<Div>> {
  // Plain pixels: the cell carries the zoom, so rems would apply it twice and shift the cursor.
  let origin = cell_origin(row, col, (w, h));
  let base = div()
    .selector("terminal-cursor")
    .absolute()
    .top(origin.y)
    .left(origin.x)
    .h(px(h));
  if focused {
    base.w(px(1.)).when(on, |d| d.bg(color))
  } else {
    base.w(px(w)).border_1().border_color(color)
  }
}

/// Where a glyph the font placed at `x` draws once each cell is `cell`
/// wide: at the start of its cell, as xterm's renderer puts it.
pub fn cell_x(x: f32, advance: f32, cell: f32) -> f32 {
  if advance <= 0. {
    return x;
  }
  (x / advance + 1e-3).floor() * cell
}

/// How long a new terminal column takes to slide in, and from how far right.
/// None in headless tests, which read bounds frame by frame: motion on the
/// wall clock would make them flaky.
const ENTER_BASE: Duration = if cfg!(test) {
  Duration::ZERO
} else {
  Duration::from_millis(220)
};
const ENTER_SLIDE: f32 = 48.;
const ENTER_FRAME: Duration = Duration::from_millis(16);

/// How long focus takes to move between columns: the accent bar, header
/// fill and dimming ease over it. None in headless tests, as [`ENTER_BASE`].
const FOCUS_BASE: Duration = if cfg!(test) {
  Duration::ZERO
} else {
  Duration::from_millis(150)
};

#[cfg(test)]
thread_local! {
  /// Holds every column this far into its entrance.
  pub(super) static TEST_ENTER: Cell<Option<f32>> = const { Cell::new(None) };
}

/// A transition's length. QA builds slow it by `TREQ_E2E_MOTION_SCALE`, so a
/// recording from a software-rendered screen catches more than one frame.
fn motion(base: Duration) -> Duration {
  #[cfg(feature = "e2e")]
  if let Some(scale) = std::env::var("TREQ_E2E_MOTION_SCALE")
    .ok()
    .and_then(|v| v.parse::<f32>().ok())
  {
    return base.mul_f32(scale);
  }
  base
}

/// How far into a transition of `length` that started at `at` it is, eased
/// out (0 to 1), while it runs.
fn eased(at: Instant, length: Duration) -> Option<f32> {
  let elapsed = at.elapsed();
  (elapsed < length).then(|| 1. - (1. - elapsed.as_secs_f32() / length.as_secs_f32()).powi(3))
}

/// Redraws the pane each frame for `length`, while a transition runs.
fn redraw_for(length: Duration, cx: &mut Context<TerminalPane>) {
  if length.is_zero() {
    return;
  }
  cx.spawn(async move |pane, cx| {
    let start = Instant::now();
    while start.elapsed() < length + ENTER_FRAME {
      cx.background_executor().timer(ENTER_FRAME).await;
      if pane.update(cx, |_, cx| cx.notify()).is_err() {
        break;
      }
    }
  })
  .detach();
}

/// `a` towards `b` by `t`, channel by channel.
fn mix(a: gpui::Hsla, b: gpui::Hsla, t: f32) -> gpui::Hsla {
  let (a, b) = (gpui::Rgba::from(a), gpui::Rgba::from(b));
  let at = |x: f32, y: f32| x + (y - x) * t;
  gpui::Rgba {
    r: at(a.r, b.r),
    g: at(a.g, b.g),
    b: at(a.b, b.b),
    a: at(a.a, b.a),
  }
  .into()
}

/// The key context of a focused terminal, which the shell's shortcuts read.
pub const TERMINAL_CONTEXT: &str = "Terminal";

/// A key press the pane (or the app) handles before a terminal sees it.
/// `Cmd` is the platform key or Ctrl, as `useTerminalPaneKeyboardShortcuts`
/// reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shortcut {
  ToggleCollapse,
  ToggleMaximize,
  NewAgent,
  NewShell,
  /// Cmd+Enter: a fresh agent or shell like the focused one, in its place.
  Duplicate,
  Close,
  /// Cmd+K, N, P or (off macOS) Shift+N: the app's, which the shell window forwards
  /// to React (`gpui_shell::shortcuts`), so the terminal leaves it.
  App(char),
}

pub fn shortcut(key: &str, ctrl: bool, platform: bool, shift: bool, alt: bool) -> Option<Shortcut> {
  if !(ctrl || platform) || alt {
    return None;
  }
  Some(match key {
    "j" if ctrl && platform => Shortcut::ToggleMaximize,
    "j" if !shift => Shortcut::ToggleCollapse,
    "]" if !shift => Shortcut::NewAgent,
    "\\" if !shift => Shortcut::NewShell,
    "enter" if !shift => Shortcut::Duplicate,
    "w" if !shift => Shortcut::Close,
    "k" | "n" | "p" if !shift => Shortcut::App(key.chars().next()?),
    "n" if !cfg!(target_os = "macos") => Shortcut::App('N'),
    _ => return None,
  })
}

/// What a terminal starts.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
  Shell {
    dir: String,
  },
  Agent {
    start: AgentStart,
    name: String,
    workspace_id: Option<i64>,
    working_dir: Option<String>,
    /// The workspace's branch, which `treq agent msg --list` shows.
    workspace_name: Option<String>,
  },
  /// A persistent session on a remote host (`RemoteTerminalPanel`).
  Remote {
    target: RemoteTarget,
  },
}

/// How a remote session's channel stands (`RemoteTerminalPanel`'s state).
#[derive(Debug, Clone, Default)]
pub struct RemoteState {
  /// Attaches after the first (`attachCount`).
  attaches: u32,
  /// The session is gone on the host, with its exit status.
  pub ended: Option<Option<u32>>,
  /// The channel closed but the session may still run.
  detached: bool,
  /// The channel closed: typing goes nowhere.
  closed: bool,
  pub stopping: bool,
  /// The automatic reattach for this drop was used; output from the
  /// session gives it back, so every drop gets one before Reattach is
  /// offered.
  auto_spent: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
  Preparing,
  Ready,
  Failed(String),
  /// `prepareError`: the agent's command could not be built.
  AgentFailed(String),
}

/// What a terminal tells its pane.
#[derive(Debug, Clone, PartialEq)]
pub enum TermEvent {
  Focused,
  Output { from_process: bool },
  Idle,
  Close,
  Toast { title: String, description: String },
}

/// `TerminalSearchOverlay`.
#[derive(Default)]
struct Search {
  open: bool,
  query: String,
  input: Option<Entity<InputState>>,
  focus: bool,
  _subscription: Option<Subscription>,
}

/// How a terminal tells its pane what happened.
type OnEvent = Rc<dyn Fn(TermEvent, &mut App)>;

/// One terminal: the grid of a PTY's output, typed into while focused.
pub struct TerminalView {
  pub pty: String,
  host: Host,
  start: Start,
  live: Option<Arc<Live>>,
  status: Status,
  /// The size last given to the PTY, which follows the grid once it runs.
  pty_size: Option<(usize, usize)>,
  /// The grid size waiting [`PTY_SETTLE`] to reach the PTY.
  pty_settle: Option<((usize, usize), Task<()>)>,
  focus: FocusHandle,
  /// The unzoomed font size; the window's rem size scales it.
  font_size: f32,
  /// The zoomed font size `cell` was measured at.
  measured_font_size: f32,
  /// The cell size, once measured.
  cell: Option<(f32, f32)>,
  /// The font's own advance, which the cell width rounds down.
  advance: f32,
  pub dark: bool,
  bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
  /// Wheel movement not yet a whole line.
  scroll_rest: f32,
  selecting: bool,
  /// Cmd (Ctrl off macOS) is down: links show underlined, ready to open.
  link_keys: bool,
  /// The cell of the last mouse report, so a move within it sends none.
  reported: Option<(usize, usize)>,
  cursor_on: bool,
  /// The blink's timer. Only a focused cursor in the window in front
  /// blinks, and the timer runs only while one does, so an idle terminal
  /// wakes nothing.
  blink: Option<Task<()>>,
  /// Fires `Idle` once the process stops writing, started by a burst's
  /// first output.
  idle: Option<Task<()>>,
  /// Between a burst's first output and `Idle`: the pane hears of the
  /// output only when this turns on.
  streaming: bool,
  /// When the process last wrote, on the executor's clock.
  last_output: Instant,
  chat_due: bool,
  search: Search,
  tooltips: Tooltips,
  on_event: OnEvent,
  pub remote: RemoteState,
  _exit: Option<Listening>,
  _tasks: Vec<Task<()>>,
  /// Temporary files of this session (an agent's prompt, settings and
  /// skills, and images pasted in), deleted when the terminal closes.
  session_files: Vec<String>,
  /// Redraws when `treq agent msg` changes what waits here.
  _msg_watch: Option<Task<()>>,
}

/// How long after sending text to an agent its Enter follows.
const SUBMIT_DELAY: Duration = Duration::from_millis(100);

/// How often a terminal looks for changes to its waiting messages.
const MSG_WATCH: Duration = Duration::from_secs(1);

/// Notifies `this` whenever `host`'s waiting messages change. A terminal
/// with nothing changing wakes the executor but draws nothing.
fn watch_messages<T: 'static>(host: Host, cx: &mut Context<T>) -> Task<()> {
  cx.spawn(async move |this, cx| {
    let mut seen = host.agent_msg_generation();
    loop {
      cx.background_executor().timer(MSG_WATCH).await;
      let now = host.agent_msg_generation();
      if now == seen {
        continue;
      }
      seen = now;
      if this.update(cx, |_, cx| cx.notify()).is_err() {
        break;
      }
    }
  })
}

/// Deletes a session's temporary files off the main thread.
fn remove_files(host: Host, files: Vec<String>) {
  #[cfg(test)]
  host.remove_session_files(&files);
  #[cfg(not(test))]
  std::thread::spawn(move || host.remove_session_files(&files));
}

impl Drop for TerminalView {
  fn drop(&mut self) {
    if let Start::Agent { start, .. } = &self.start {
      self.host.end_chat(&start.repo_path, start.session_id);
    }
    if self.session_files.is_empty() {
      return;
    }
    remove_files(self.host.clone(), std::mem::take(&mut self.session_files));
  }
}

/// How often a terminal checks whether its shell started the agent.
const AGENT_START_POLL: std::time::Duration = std::time::Duration::from_millis(250);

fn now_millis() -> u128 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_millis())
    .unwrap_or_default()
}

impl HasTooltips for TerminalView {
  fn tooltips(&mut self) -> &mut Tooltips {
    &mut self.tooltips
  }
}

impl TerminalView {
  pub fn new(
    pty: String,
    start: Start,
    host: Host,
    (font_size, dark): (f32, bool),
    popups: PopupSink,
    on_event: OnEvent,
    cx: &mut Context<Self>,
  ) -> Self {
    Self {
      pty,
      host,
      start,
      live: None,
      status: Status::Preparing,
      pty_size: None,
      pty_settle: None,
      focus: cx.focus_handle(),
      font_size,
      measured_font_size: font_size,
      cell: None,
      advance: 0.,
      dark,
      bounds: Rc::default(),
      scroll_rest: 0.,
      selecting: false,
      link_keys: false,
      reported: None,
      cursor_on: true,
      blink: None,
      idle: None,
      streaming: false,
      last_output: cx.background_executor().now(),
      chat_due: false,
      search: Search::default(),
      tooltips: Tooltips::new(popups, dark),
      on_event,
      remote: RemoteState::default(),
      _exit: None,
      _tasks: Vec::new(),
      session_files: Vec::new(),
      _msg_watch: None,
    }
  }

  /// Lets `treq agent msg` reach this agent terminal, now `cols`×`rows`.
  fn register_for_messages(&mut self, cols: usize, rows: usize, cx: &mut Context<Self>) {
    if let Start::Remote { target } = &self.start {
      if matches!(
        target.launch,
        Some(crate::core::remote_pty::PtyLaunchSpec::Agent { .. })
      ) {
        self
          .host
          .agent_msg_register_remote(&self.pty, target, cols as u16, rows as u16);
        if self._msg_watch.is_none() {
          self._msg_watch = Some(watch_messages(self.host.clone(), cx));
        }
      }
      return;
    }
    let Start::Agent {
      start,
      workspace_name,
      ..
    } = &self.start
    else {
      return;
    };
    // Until its shell starts the typed command, `treq agent msg` can't list or type to the agent.
    if !self.host.agent_started(&self.pty) {
      self._tasks.push(cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(AGENT_START_POLL).await;
        let started = this.update(cx, |view, cx| {
          let started = view.host.agent_started(&view.pty);
          if started {
            let (cols, rows) = view.pty_size.unwrap_or((cols, rows));
            view.register_for_messages(cols, rows, cx);
          }
          started
        });
        if started.unwrap_or(true) {
          break;
        }
      }));
      return;
    }
    let session = crate::core::agent_msg::hub::SessionInfo {
      pty_id: self.pty.clone(),
      handle: crate::core::agent_msg::hub::handle(&start.agent, start.session_id),
      harness: start.agent.clone(),
      repo: start.repo_path.clone(),
      workspace: workspace_name.clone(),
      ledger: None,
      project: Vec::new(),
    };
    self
      .host
      .agent_msg_register(&session, cols as u16, rows as u16);
    if self._msg_watch.is_none() {
      self._msg_watch = Some(watch_messages(self.host.clone(), cx));
    }
  }

  pub fn is_agent(&self) -> bool {
    matches!(self.start, Start::Agent { .. })
  }

  fn remote_target(&self) -> Option<&RemoteTarget> {
    match &self.start {
      Start::Remote { target } => Some(target),
      _ => None,
    }
  }

  /// Listens for the remote channel's end before attaching, as
  /// `RemoteTerminalPanel` subscribes first.
  fn watch_exit(&mut self, cx: &mut Context<Self>) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    self._exit = Some(self.host.listen_exit(
      &self.pty,
      Box::new(move |status| {
        tx.unbounded_send(status).ignore_closed();
      }),
    ));
    self._tasks.push(cx.spawn(async move |this, cx| {
      if let Some(status) = rx.next().await {
        this
          .update(cx, |view, cx| view.on_remote_exit(status, cx))
          .ignore_closed();
      }
    }));
  }

  /// `handleChannelExit`: the session outlives its channel, so the host is
  /// asked whether the session still runs.
  fn on_remote_exit(&mut self, status: Option<u32>, cx: &mut Context<Self>) {
    self.remote.closed = true;
    let Some(target) = self.remote_target().cloned() else {
      return;
    };
    if self.remote.stopping {
      return;
    }
    let host = self.host.clone();
    let task = cx
      .background_executor()
      .spawn(async move { host.remote_running(&target) });
    self._tasks.push(cx.spawn(async move |this, cx| {
      let running = task.await;
      this
        .update(cx, |view, cx| {
          if view.remote.stopping {
            return;
          }
          match running {
            Some(false) => {
              view.remote.ended = Some(status);
              cx.notify();
            }
            _ => view.lost(None, cx),
          }
        })
        .ignore_closed();
    }));
  }

  /// The channel dropped or failed: reattaches once on its own, then
  /// shows the error (or the lost channel) with Reattach and Close.
  fn lost(&mut self, error: Option<String>, cx: &mut Context<Self>) {
    if !self.remote.auto_spent {
      self.remote.auto_spent = true;
      self.reattach(cx);
      return;
    }
    match error {
      Some(error) => self.status = Status::Failed(error),
      None => self.remote.detached = true,
    }
    cx.notify();
  }

  /// "Reattach": a fresh local id on the same persistent session, the old
  /// channel closed.
  pub fn reattach(&mut self, cx: &mut Context<Self>) {
    let Some(target) = self.remote_target() else {
      return;
    };
    let next = terminal_data::remote_pty_id(target, now_millis());
    let previous = std::mem::replace(&mut self.pty, next);
    self.host.close_pty(&previous).ignore_closed();
    terminal_data::detach(&previous);
    rekey_kept(&previous, &self.pty);
    self.live = None;
    self._exit = None;
    self._tasks.clear();
    self.status = Status::Preparing;
    self.remote.attaches += 1;
    self.remote.ended = None;
    self.remote.detached = false;
    self.remote.closed = false;
    cx.notify();
  }

  /// "Stop": ends the session on the host, then closes the column.
  pub fn stop(&mut self, cx: &mut Context<Self>) {
    let Some(target) = self.remote_target().cloned() else {
      return;
    };
    self.remote.stopping = true;
    cx.notify();
    let host = self.host.clone();
    let task = cx
      .background_executor()
      .spawn(async move { host.remote_stop(&target) });
    self._tasks.push(cx.spawn(async move |this, cx| {
      let result = task.await;
      this
        .update(cx, |view, cx| {
          view.remote.stopping = false;
          match result {
            Ok(()) => (view.on_event)(TermEvent::Close, cx),
            Err(error) => view.status = Status::Failed(error),
          }
          cx.notify();
        })
        .ignore_closed();
    }));
  }

  /// The grid's size for the measured bounds.
  fn grid_size(&self) -> Option<(usize, usize)> {
    let bounds = self.bounds.get()?;
    let (w, h) = self.cell?;
    let cols = ((f32::from(bounds.size.width) - SCROLLBAR) / w)
      .floor()
      .max(2.) as usize;
    let rows = ((f32::from(bounds.size.height) - TOP_PAD) / h)
      .floor()
      .max(1.) as usize;
    Some((cols, rows))
  }

  fn measure(&mut self, window: &Window, cx: &App) {
    let font_size = zoomed_font_size(self.font_size, window.rem_size());
    if self.cell.is_some() && self.measured_font_size == font_size {
      return;
    }
    self.measured_font_size = font_size;
    let system = cx.text_system();
    let font = system.resolve_font(&gpui::font(theme::MONO_FONT));
    let size = px(font_size);
    let advance = system
      .advance(font, size, 'm')
      .map(|a| f32::from(a.width))
      .unwrap_or(font_size * 0.6);
    let height = f32::from(system.ascent(font, size)) + f32::from(system.descent(font, size)).abs();
    self.advance = advance;
    self.cell = Some(cell_size(advance, height, window.scale_factor()));
  }

  /// Attaches to the PTY once the grid's size is known, starting it if no
  /// PTY runs with the id; afterwards keeps the PTY's size in step.
  fn sync(&mut self, cx: &mut Context<Self>) {
    let Some((cols, rows)) = self.grid_size() else {
      return;
    };
    match self.live.clone() {
      Some(live) => {
        let ready = self.status == Status::Ready;
        // Once the PTY runs, a new width (a full scrollback rewrap) waits for the size to settle.
        let width = live.emulator.lock().ok().map(|mut emulator| {
          let width = if ready { emulator.size().cols } else { cols };
          emulator.resize(width, rows);
          width
        });
        // A resize during PTY start lands once it runs, or the program draws for the wrong size.
        let size = Some((cols, rows));
        if self.pty_size == size && width == Some(cols) {
          self.pty_settle = None;
        } else if ready && self.pty_settle.as_ref().map(|(s, _)| *s) != size {
          let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PTY_SETTLE).await;
            this
              .update(cx, |view, cx| {
                view.pty_settle = None;
                view.settle(cols, rows);
                cx.notify();
              })
              .ignore_closed();
          });
          self.pty_settle = Some(((cols, rows), task));
        }
      }
      None => {
        let (live, _) = terminal_data::attach(&self.host, &self.pty, cols, rows);
        if let Ok(mut emulator) = live.emulator.lock() {
          emulator.resize(cols, rows);
        }
        self.watch(&live, cx);
        self.live = Some(live);
        self.launch(cols, rows, cx);
      }
    }
  }

  /// The grid's settled size: the emulator's width and the PTY follow it.
  fn settle(&mut self, cols: usize, rows: usize) {
    if let Some(Ok(mut emulator)) = self.live.as_ref().map(|live| live.emulator.lock()) {
      emulator.resize(cols, rows);
    }
    self
      .host
      .resize_pty(&self.pty, rows as u16, cols as u16)
      .ignore_closed();
    self
      .host
      .agent_msg_resize(&self.pty, cols as u16, rows as u16);
    self.pty_size = Some((cols, rows));
  }

  fn watch(&mut self, live: &Arc<Live>, cx: &mut Context<Self>) {
    let mut rx = live.watch();
    self._tasks.push(cx.spawn(async move |this, cx| {
      while let Some(mut from_process) = rx.next().await {
        // A burst of output draws once.
        while let Ok(more) = rx.try_recv() {
          from_process |= more;
        }
        if this
          .update(cx, |view, cx| view.on_output(from_process, cx))
          .is_err()
        {
          break;
        }
      }
    }));
  }

  fn blinks(&self, window: &Window) -> bool {
    self.focus.is_focused(window) && window.is_window_active()
  }

  /// Blinks the cursor until the terminal loses focus or the window goes
  /// to the background, then leaves it on.
  fn blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.blink = Some(cx.spawn_in(window, async move |this, cx| loop {
      cx.background_executor().timer(BLINK).await;
      let blinking = this.update_in(cx, |view, window, cx| {
        if view.blinks(window) {
          view.cursor_on = !view.cursor_on;
          cx.notify();
          return true;
        }
        view.blink = None;
        if !view.cursor_on {
          view.cursor_on = true;
          cx.notify();
        }
        false
      });
      if !matches!(blinking, Ok(true)) {
        break;
      }
    }));
  }

  fn on_output(&mut self, from_process: bool, cx: &mut Context<Self>) {
    if from_process {
      // The channel works again, so its next drop gets its own attempt.
      self.remote.auto_spent = false;
      self.last_output = cx.background_executor().now();
      if !self.streaming {
        self.streaming = true;
        (self.on_event)(TermEvent::Output { from_process }, cx);
        self.idle = Some(self.idle_timer(cx));
      }
      if !self.chat_due && self.is_agent() {
        self.chat_due = true;
        cx.spawn(async move |this, cx| {
          cx.background_executor().timer(CHAT_THROTTLE).await;
          this
            .update(cx, |view, _| {
              if std::mem::take(&mut view.chat_due) {
                view.record_chat();
              }
            })
            .ignore_closed();
        })
        .detach();
      }
    }
    cx.notify();
  }

  /// Fires `Idle` once the process has written nothing for `IDLE_AFTER`:
  /// one timer per burst, which sleeps again for what is left whenever
  /// output came in meanwhile.
  fn idle_timer(&self, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      let mut wait = IDLE_AFTER;
      loop {
        cx.background_executor().timer(wait).await;
        let Ok(last) = this.read_with(cx, |view, _| view.last_output) else {
          return;
        };
        let since = cx
          .background_executor()
          .now()
          .saturating_duration_since(last);
        if since >= IDLE_AFTER {
          break;
        }
        wait = IDLE_AFTER - since;
      }
      this
        .update(cx, |view, cx| {
          view.streaming = false;
          view.chat_due = false;
          view.record_chat();
          (view.on_event)(TermEvent::Idle, cx);
        })
        .ignore_closed();
    })
  }

  /// `agentChatRecorder`: snapshots the agent's screen into its chat log.
  fn record_chat(&self) {
    let (Start::Agent { start, .. }, Some(live)) = (&self.start, &self.live) else {
      return;
    };
    let (host, repo, id, screen) = (
      self.host.clone(),
      start.repo_path.clone(),
      start.session_id,
      live.screen_text(),
    );
    std::thread::spawn(move || {
      if let Err(error) = host.record_chat_screen(&repo, id, &screen) {
        log::warn!("record agent chat failed: {error}");
      }
    });
  }

  /// Starts the PTY (preparing an agent's command first) unless it runs.
  fn launch(&mut self, cols: usize, rows: usize, cx: &mut Context<Self>) {
    let (host, pty, start) = (self.host.clone(), self.pty.clone(), self.start.clone());
    self.status = Status::Preparing;
    if matches!(start, Start::Remote { .. }) {
      self.watch_exit(cx);
    }
    let task = cx.background_executor().spawn(async move {
      if host.pty_exists(&pty) {
        host
          .resize_pty(&pty, rows as u16, cols as u16)
          .ignore_closed();
        return Ok((None, Vec::new()));
      }
      let (spawn, warning, files) = match &start {
        Start::Remote { target } => {
          host
            .remote_attach(&pty, target, cols as u16, rows as u16)
            .map_err(|e| (false, e))?;
          return Ok((None, Vec::new()));
        }
        Start::Shell { dir } => (
          Spawn {
            id: pty.clone(),
            working_dir: Some(dir.clone()),
            auto_command: host.shell_command(),
            ..Spawn::default()
          },
          None,
          Vec::new(),
        ),
        Start::Agent {
          start,
          name,
          workspace_id,
          working_dir,
          ..
        } => {
          if let Err(error) = host.register_chat(start, &pty, name) {
            log::warn!("register agent chat failed: {error}");
          }
          let prepared = host.prepare_agent(start).map_err(|e| (true, e))?;
          (
            Spawn {
              id: pty.clone(),
              repo_path: Some(start.repo_path.clone()),
              workspace_id: *workspace_id,
              working_dir: working_dir.clone(),
              auto_command: Some(prepared.command),
            },
            prepared.skill_write_warning,
            prepared.file_paths,
          )
        }
      };
      host.spawn_pty(&spawn).map_err(|e| (false, e))?;
      host
        .resize_pty(&pty, rows as u16, cols as u16)
        .ignore_closed();
      Ok((warning, files))
    });
    self._tasks.push(cx.spawn(async move |this, cx| {
      let result: Result<(Option<String>, Vec<String>), (bool, String)> = task.await;
      this
        .update(cx, |view, cx| {
          view.pty_size = Some((cols, rows));
          if let (Err((false, error)), Some(_)) = (&result, view.remote_target()) {
            view.lost(Some(error.clone()), cx);
            return;
          }
          view.status = match result {
            Ok((warning, files)) => {
              view.session_files.extend(files);
              if let Some(description) = warning {
                (view.on_event)(
                  TermEvent::Toast {
                    title: "Could not write Treq skills".into(),
                    description,
                  },
                  cx,
                );
              }
              Status::Ready
            }
            Err((true, error)) => Status::AgentFailed(error),
            Err((false, error)) if error.contains("Session not found") => Status::Failed(
              "Terminal session is still initializing. Please wait a moment and try again.".into(),
            ),
            Err((false, error)) => Status::Failed(error),
          };
          if view.status == Status::Ready {
            view.register_for_messages(cols, rows, cx);
          }
          cx.notify();
        })
        .ignore_closed();
    }));
  }

  /// `treq agent msg`'s banner: messages wait for this agent. treq types
  /// the wake line itself once the agent is idle and the user stops typing;
  /// "Deliver" types it at once.
  fn msg_banner(&self, p: &Palette) -> Option<impl IntoElement> {
    if self.status != Status::Ready || self._msg_watch.is_none() {
      return None;
    }
    let waiting = self.host.agent_msg_waiting(&self.pty)?;
    let tone = ui::Tone::Warning;
    let summary = if waiting.count == 1 {
      format!("1 message from {} is waiting.", waiting.from)
    } else {
      format!(
        "{} messages are waiting, the newest from {}.",
        waiting.count, waiting.from
      )
    };
    let (deliver_host, deliver_pty) = (self.host.clone(), self.pty.clone());
    let deliver = ui::text(
      ui::Button::new("terminal-msg-deliver", p)
        .variant(ui::Variant::Warning)
        .size(ui::Size::Xs)
        .h_6()
        .px_2(),
      // Short label (button label). ast-grep-ignore: gpui-text-xs-short-label-only
      TextSize::Xs,
    )
    .label("Deliver")
    .on_click(move |_, _, _| deliver_host.agent_msg_deliver_now(&deliver_pty));
    Some(
      div()
        .selector("terminal-msg-banner")
        .role(gpui::Role::Status)
        .aria_label(summary.clone())
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .bg(p.background)
        .child(
          div()
            .absolute()
            .inset_0()
            .bg(tone.tint(p))
            .border_b_1()
            .border_color(tone.border(p)),
        )
        .child(
          div()
            .relative()
            .flex()
            .items_center()
            .gap_3()
            .child(
              ui::text(div(), TextSize::Sm)
                .flex_1()
                .min_w_0()
                .text_color(tone.text(p))
                .child(summary),
            )
            .child(div().flex_shrink_0().child(deliver)),
        ),
    )
  }

  /// "Retry": closes the PTY and starts over.
  fn retry(&mut self, cx: &mut Context<Self>) {
    self.host.close_pty(&self.pty).ignore_closed();
    terminal_data::detach(&self.pty);
    remove_files(self.host.clone(), std::mem::take(&mut self.session_files));
    self.live = None;
    self._tasks.clear();
    self.status = Status::Preparing;
    cx.notify();
  }

  /// `writeAgentMessage`: types `text` into the agent, noting it in the
  /// session's chat log.
  pub fn send_message(&self, text: &str) {
    if let (Start::Agent { start, .. }, Some(live)) = (&self.start, &self.live) {
      let (host, repo, id, screen, message) = (
        self.host.clone(),
        start.repo_path.clone(),
        start.session_id,
        live.screen_text(),
        text.to_string(),
      );
      std::thread::spawn(move || {
        if let Err(error) = host.record_chat_message(&repo, id, &screen, &message) {
          log::warn!("record agent message failed: {error}");
        }
      });
    }
    if let Err(error) = self.host.write_pty(&self.pty, &format!("{text}\r")) {
      log::warn!("pty write failed: {error}");
    }
  }

  /// Text dropped on the terminal (`handleTerminalDrop`), once it runs.
  fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
    // React's remote panel takes no drops.
    if self.status == Status::Ready && self.remote_target().is_none() {
      // Pasted, as a native terminal does with a drop.
      let bracketed = self.with_emulator(|e| e.bracketed_paste()).unwrap_or(false);
      let bytes = paste_bytes(text, bracketed);
      self.write(&String::from_utf8_lossy(&bytes), cx);
    }
  }

  pub fn write(&mut self, data: &str, cx: &mut Context<Self>) {
    // A remote channel takes nothing until it is attached (`isReadyRef`).
    if self.remote_target().is_some() && (self.status != Status::Ready || self.remote.closed) {
      return;
    }
    self.host.agent_msg_key(&self.pty);
    if let Some(live) = &self.live {
      live.typed(data);
      if let Ok(mut emulator) = live.emulator.lock() {
        emulator.scroll_to_bottom();
      }
      cx.notify();
    }
    if let Err(error) = self.host.write_pty(&self.pty, data) {
      log::warn!("pty write failed: {error}");
      // A remote panel shows the failure (`remotePtyWrite(...).catch(handleError)`).
      if self.remote_target().is_some() {
        self.lost(Some(error), cx);
      }
    }
  }

  fn with_emulator<T>(&self, f: impl FnOnce(&mut terminal_emu::Emulator) -> T) -> Option<T> {
    let live = self.live.as_ref()?;
    let mut emulator = live.emulator.lock().ok()?;
    Some(f(&mut emulator))
  }

  fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let k = &event.keystroke;
    let m = crate::gpui_shell::keys::held(k.modifiers);
    if shortcut(&k.key, m.control, m.platform, m.shift, m.alt).is_some() {
      // The pane's, or the app's: let it go on.
      cx.propagate();
      return;
    }
    // Keys typed into the search input are the input's.
    if self.status != Status::Ready || !self.focus.is_focused(window) {
      return;
    }
    if k.key == "f" && (m.platform || m.control) && !m.shift && self.is_agent() {
      self.open_search(cx);
      return;
    }
    let copy = (m.platform && k.key == "c") || (m.control && m.shift && k.key == "c");
    if copy {
      if let Some(text) = self.with_emulator(|e| e.selection_text()).flatten() {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        return;
      }
      if m.platform {
        return;
      }
    }
    let paste = (m.platform && k.key == "v") || (m.control && m.shift && k.key == "v");
    if paste {
      let item = cx.read_from_clipboard();
      let mut pasted = Vec::new();
      // An image pastes as a file path, which Claude Code and Codex attach. Remotes can't read it.
      let text = item.as_ref().and_then(|item| item.text()).or_else(|| {
        let image = item?.into_entries().find_map(|entry| match entry {
          gpui::ClipboardEntry::Image(image) => Some(image),
          _ => None,
        })?;
        if self.remote_target().is_some() {
          return None;
        }
        self
          .host
          .write_pasted_image(&image.bytes)
          .inspect(|path| pasted.push(path.clone()))
          .map(|path| shell_quote(&path))
          .inspect_err(|e| tracing::warn!("failed to save pasted image: {e}"))
          .ok()
      });
      self.session_files.extend(pasted);
      if let Some(text) = text {
        let bracketed = self.with_emulator(|e| e.bracketed_paste()).unwrap_or(false);
        let bytes = paste_bytes(&text, bracketed);
        self.write(&String::from_utf8_lossy(&bytes), cx);
      }
      return;
    }
    if m.platform && k.key == "a" {
      self.with_emulator(|e| e.select_all());
      cx.notify();
      return;
    }
    // Shift+Enter continues the line, as React's terminal did.
    if k.key == "enter" && m.shift && !m.control && !m.alt && !m.platform {
      self.write("\\\r", cx);
      return;
    }
    let app_cursor = self.with_emulator(|e| e.app_cursor()).unwrap_or(false);
    let bytes = encode_key(
      Key {
        key: &k.key,
        key_char: k.key_char.as_deref(),
        ctrl: m.control,
        alt: m.alt,
        shift: m.shift,
        platform: m.platform,
      },
      app_cursor,
    );
    if let Some(bytes) = bytes {
      self.with_emulator(|e| e.clear_selection());
      self.write(&String::from_utf8_lossy(&bytes), cx);
      self.cursor_on = true;
      cx.stop_propagation();
    }
  }

  /// The cell under a window position, and whether it is the cell's right half.
  fn cell_at(&self, position: gpui::Point<Pixels>) -> Option<(usize, usize, bool)> {
    let bounds = self.bounds.get()?;
    let (w, h) = self.cell?;
    let x = (f32::from(position.x) - f32::from(bounds.origin.x)).max(0.);
    let y = (f32::from(position.y) - f32::from(bounds.origin.y) - TOP_PAD).max(0.);
    let (cols, rows) = self.grid_size()?;
    let col = ((x / w) as usize).min(cols - 1);
    let row = ((y / h) as usize).min(rows - 1);
    Some((row, col, x - col as f32 * w > w / 2.))
  }

  /// Sends a mouse event to the program, as xterm does once the program
  /// turns mouse reporting on; returns whether it did. Shift (Linux and
  /// Windows) leaves the mouse to selection, as in xterm.
  fn report(
    &mut self,
    button: terminal_emu::Button,
    action: MouseAction,
    position: gpui::Point<Pixels>,
    modifiers: gpui::Modifiers,
  ) -> bool {
    if self.status != Status::Ready
      || !self.with_emulator(|e| e.mouse_reporting()).unwrap_or(false)
      || (!cfg!(target_os = "macos") && modifiers.shift)
    {
      return false;
    }
    let Some((row, col, _)) = self.cell_at(position) else {
      return true;
    };
    if action == MouseAction::Move && self.reported == Some((row, col)) {
      return true;
    }
    self.reported = Some((row, col));
    let mouse = Mouse {
      button,
      action,
      row,
      col,
      shift: modifiers.shift,
      alt: modifiers.alt,
      ctrl: modifiers.control,
    };
    if let Some(bytes) = self.with_emulator(|e| e.encode_mouse(mouse)).flatten() {
      self
        .host
        .write_pty(&self.pty, &String::from_utf8_lossy(&bytes))
        .ignore_closed();
    }
    true
  }

  fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    (self.on_event)(TermEvent::Focused, cx);
    if event.button == MouseButton::Left && event.modifiers.secondary() {
      let link = self
        .cell_at(event.position)
        .and_then(|(row, col, _)| self.with_emulator(|e| e.link_at(row, col)).flatten());
      if let Some(url) = link {
        // `open_url` blocks, so it runs off the main thread.
        let host = self.host.clone();
        cx.background_executor()
          .spawn(async move { host.open_url(&url) })
          .detach();
        return;
      }
    }
    if let Some(button) = mouse_button(event.button) {
      if self.report(button, MouseAction::Press, event.position, event.modifiers) {
        return;
      }
    }
    if event.button != MouseButton::Left {
      return;
    }
    let Some((row, col, right)) = self.cell_at(event.position) else {
      return;
    };
    if click_extends(
      event.click_count,
      event.modifiers.shift,
      self.with_emulator(|e| e.has_selection()).unwrap_or(false),
    ) {
      self.with_emulator(|e| e.select_extend(row, col, right));
      self.selecting = true;
      cx.notify();
      return;
    }
    let kind = match event.click_count {
      2 => SelectKind::Word,
      n if n >= 3 => SelectKind::Line,
      _ => SelectKind::Simple,
    };
    self.with_emulator(|e| {
      e.clear_find();
      if kind == SelectKind::Simple {
        e.clear_selection();
      }
      e.select_start(row, col, right, kind);
    });
    self.selecting = true;
    cx.notify();
  }

  fn on_mouse_up(&mut self, event: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
    self.selecting = false;
    if let Some(button) = mouse_button(event.button) {
      self.report(
        button,
        MouseAction::Release,
        event.position,
        event.modifiers,
      );
    }
  }

  fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
    let button = match event.pressed_button {
      Some(pressed) => mouse_button(pressed),
      None => Some(terminal_emu::Button::None),
    };
    if let (false, Some(button)) = (self.selecting, button) {
      self.report(button, MouseAction::Move, event.position, event.modifiers);
    }
  }

  /// Extends the selection to the mouse anywhere in the window, scrolling
  /// when it is dragged past the top or bottom edge.
  fn drag_select(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
    if event.pressed_button != Some(MouseButton::Left) {
      self.selecting = false;
      return;
    }
    let Some(bounds) = self.bounds.get() else {
      return;
    };
    let top = f32::from(bounds.origin.y);
    let lines = edge_scroll(
      f32::from(event.position.y),
      top,
      top + f32::from(bounds.size.height),
    );
    if let Some((row, col, right)) = self.cell_at(event.position) {
      self.with_emulator(|e| {
        if lines != 0 && !e.alt_screen() {
          e.scroll(lines);
        }
        e.select_extend(row, col, right);
      });
      cx.notify();
    }
  }

  fn on_scroll(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
    let Some((_, h)) = self.cell else {
      return;
    };
    let delta = event.delta.pixel_delta(px(h));
    // Horizontal swipes and shift+wheel scroll the row of columns instead.
    if event.modifiers.shift || f32::from(delta.x).abs() > f32::from(delta.y).abs() {
      return;
    }
    self.scroll_rest += f32::from(delta.y) / h;
    let lines = self.scroll_rest.trunc() as i32;
    if lines == 0 {
      cx.stop_propagation();
      return;
    }
    self.scroll_rest -= lines as f32;
    let wheel = if lines > 0 {
      terminal_emu::Button::WheelUp
    } else {
      terminal_emu::Button::WheelDown
    };
    // xterm reports one wheel event, however far it went.
    self.reported = None;
    if self.report(wheel, MouseAction::Press, event.position, event.modifiers) {
      cx.stop_propagation();
      return;
    }
    let alt = self.with_emulator(|e| e.alt_screen()).unwrap_or(false);
    if alt {
      // Full-screen programs scroll by arrow keys, as xterm sends them.
      let app_cursor = self.with_emulator(|e| e.app_cursor()).unwrap_or(false);
      let key = if lines > 0 { "up" } else { "down" };
      let bytes = encode_key(
        Key {
          key,
          ..Key::default()
        },
        app_cursor,
      )
      .unwrap_or_default();
      let data = String::from_utf8_lossy(&bytes).repeat(lines.unsigned_abs() as usize);
      self.host.write_pty(&self.pty, &data).ignore_closed();
    } else {
      self.with_emulator(|e| e.scroll(lines));
    }
    cx.stop_propagation();
    cx.notify();
  }

  pub fn open_search(&mut self, cx: &mut Context<Self>) {
    self.search.open = true;
    self.search.focus = true;
    cx.notify();
  }

  fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.search.open = false;
    self.search.query.clear();
    if let Some(input) = &self.search.input {
      input.update(cx, |input, cx| input.set_value("", window, cx));
    }
    self.with_emulator(|e| e.clear_find());
    window.focus(&self.focus, cx);
    cx.notify();
  }

  fn find(&mut self, forward: bool, cx: &mut Context<Self>) {
    let query = self.search.query.clone();
    if query.trim().is_empty() {
      return;
    }
    self.with_emulator(|e| e.find(&query, forward));
    cx.notify();
  }

  fn ensure_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.search.open {
      return;
    }
    let input = match &self.search.input {
      Some(input) => input.clone(),
      None => {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
        self.search._subscription = Some(cx.subscribe(
          &input,
          |view, input, event: &InputEvent, cx| match event {
            InputEvent::Change => {
              view.search.query = input.read(cx).value().to_string();
              cx.notify();
            }
            InputEvent::PressEnter { shift, .. } => view.find(!*shift, cx),
            _ => {}
          },
        ));
        self.search.input = Some(input.clone());
        input
      }
    };
    if std::mem::take(&mut self.search.focus) {
      input.update(cx, |input, cx| input.focus(window, cx));
    }
  }

  fn search_bar(&mut self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let input = self.search.input.clone().filter(|_| self.search.open)?;
    let blank = self.search.query.trim().is_empty();
    let (muted, fg) = (p.muted_foreground, p.foreground);
    let bg = p.background;
    let button = |id: &'static str, icon: &'static str, disabled: bool| {
      div()
        .selector(id)
        .size_5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .bg(bg)
        .text_color(muted)
        .when(disabled, |b| b.opacity(0.4))
        .when(!disabled, |b| {
          b.cursor_pointer()
            .hover(move |s| s.bg(p.hover()).text_color(fg))
        })
        .child(ui::icon(icon, 16., muted))
    };
    let tip = |text: &'static str| Some(TooltipContent::Text(text.into()));
    let previous = button("terminal-find-previous", theme::ICON_CHEVRON_UP, blank)
      .when(!blank, |b| {
        b.on_click(cx.listener(|view, _, _, cx| view.find(false, cx)))
      });
    let next = button("terminal-find-next", theme::ICON_CHEVRON_DOWN, blank).when(!blank, |b| {
      b.on_click(cx.listener(|view, _, _, cx| view.find(true, cx)))
    });
    let close = button("terminal-close-search", theme::ICON_X, false)
      .on_click(cx.listener(|view, _, window, cx| view.close_search(window, cx)));
    let pty = self.pty.clone();
    let previous = self.tooltips.wrap(
      format!("terminal-find-previous-tip-{pty}"),
      Side::Top,
      tip("Previous (Shift+Enter)"),
      previous,
      cx,
    );
    let next = self.tooltips.wrap(
      format!("terminal-find-next-tip-{pty}"),
      Side::Top,
      tip("Next (Enter)"),
      next,
      cx,
    );
    let close = self.tooltips.wrap(
      format!("terminal-close-search-tip-{pty}"),
      Side::Top,
      tip("Close (Esc)"),
      close,
      cx,
    );
    Some(
      div()
        .selector("terminal-search")
        .role(gpui::Role::Search)
        .aria_label("Find in terminal")
        .absolute()
        .top_2()
        .right_2()
        .flex()
        .items_center()
        .gap_0p5()
        .p_0p5()
        .rounded_md()
        .border_1()
        .border_color(p.border)
        .bg(p.background)
        .text_color(p.foreground)
        .shadow_lg()
        .capture_action(cx.listener(|view, _: &Escape, window, cx| {
          view.close_search(window, cx);
          cx.stop_propagation();
        }))
        .child(
          ui::text(div(), TextSize::Sm)
            .h_6()
            .w_48()
            .px_3()
            .flex()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(p.input)
            .bg(p.background)
            .child(Input::new(&input).appearance(false).bordered(false).small()),
        )
        .child(previous)
        .child(next)
        .child(close),
    )
  }

  fn grid(&self, focused: bool) -> Div {
    let scheme = terminal_emu::scheme(self.dark);
    let Some(((w, h), frame)) = self.cell.zip(self.with_emulator(|e| e.frame(scheme))) else {
      return div();
    };
    let (font_size, advance) = (px(self.measured_font_size), self.advance);
    let cursor = frame.cursor.map(|(row, col)| {
      cursor_div(
        (row, col),
        (w, h),
        (focused, self.cursor_on),
        theme::data_color(scheme.foreground),
      )
    });
    let spans = if self.link_keys {
      self.with_emulator(|e| e.link_spans()).unwrap_or_default()
    } else {
      Vec::new()
    };
    let underlines = spans.into_iter().map(|(row, start, end)| {
      let origin = cell_origin(row, start, (w, h));
      div()
        .selector("terminal-link-underline")
        .absolute()
        .top(origin.y + px(h - 1.))
        .left(origin.x)
        .w(px((end - start) as f32 * w))
        .h(px(1.))
        .bg(theme::data_color(scheme.foreground))
    });
    div()
      .absolute()
      .inset_0()
      .child(
        gpui::canvas(
          |_, _, _| {},
          move |bounds, _, window, cx| {
            for (row, runs) in frame.lines.iter().enumerate() {
              for run in runs.iter() {
                let gpui::Point { x, y } = bounds.origin + cell_origin(row, run.col, (w, h));
                if let Some(bg) = run.bg {
                  window.paint_quad(gpui::fill(
                    Bounds::new(point(x, y), gpui::size(px(run.cells as f32 * w), px(h))),
                    theme::data_color(bg),
                  ));
                }
                if run.text.trim().is_empty() && !run.underline && !run.strike {
                  continue;
                }
                paint_run(run, point(x, y), (w, h, advance), font_size, window, cx);
              }
            }
          },
        )
        .size_full(),
      )
      .children(cursor)
      .children(underlines)
  }

  fn scrollbar(&self, p: &Palette) -> Option<Div> {
    let (history, offset, rows) =
      self.with_emulator(|e| (e.history(), e.display_offset(), e.size().rows))?;
    let height = f32::from(self.bounds.get()?.size.height);
    if history == 0 {
      return None;
    }
    let total = (history + rows) as f32;
    let thumb = (rows as f32 / total * height).max(20.);
    let top = (history - offset) as f32 / total * height;
    Some(
      div()
        .absolute()
        .right_0()
        .top(zpx(top.min(height - thumb)))
        .w(zpx(SCROLLBAR))
        .h(zpx(thumb))
        .rounded(radius::SM)
        .bg(p.border),
    )
  }

  /// `RemoteTerminalPanel`'s overlays: attaching, and a lost channel or
  /// an error with Reattach and Close.
  fn remote_overlay(
    &self,
    target: &RemoteTarget,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<AnyElement> {
    let error = match &self.status {
      Status::Failed(error) | Status::AgentFailed(error) => Some(error.clone()),
      _ => None,
    };
    if error.is_some() || self.remote.detached {
      let message = error.clone().unwrap_or_else(|| {
        "Connection to the remote session was lost. The session may still be running on the host."
          .into()
      });
      return Some(
        ui::text(div(), TextSize::Sm)
          .selector("remote-terminal-lost")
          .role(gpui::Role::Alert)
          .aria_label(message.clone())
          .absolute()
          .inset_0()
          .flex()
          .flex_col()
          .items_center()
          .justify_center()
          .gap_2()
          .px_4()
          .text_center()
          .bg(p.background.opacity(0.9))
          .child(
            div()
              .text_color(if error.is_some() {
                ui::Tone::Danger.text(p)
              } else {
                p.foreground
              })
              .child(message),
          )
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .child(
                ui::Button::new("remote-terminal-reattach", p)
                  .size(ui::Size::Sm)
                  .label("Reattach")
                  .on_click(cx.listener(|view, _, _, cx| view.reattach(cx))),
              )
              .child(
                ui::Button::new("remote-terminal-close", p)
                  .size(ui::Size::Sm)
                  .variant(ui::Variant::Outline)
                  .label("Close")
                  .on_click(cx.listener(|view, _, _, cx| (view.on_event)(TermEvent::Close, cx))),
              ),
          )
          .into_any_element(),
      );
    }
    if self.status != Status::Preparing || self.remote.ended.is_some() {
      return None;
    }
    let reattaching = target.reattach || self.remote.attaches > 0;
    let label = if reattaching {
      "Reattaching…"
    } else {
      "Starting remote session…"
    };
    Some(
      ui::text(div(), TextSize::Sm)
        .selector("remote-terminal-attaching")
        .role(gpui::Role::Status)
        .aria_label(label)
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .bg(p.background.opacity(0.8))
        .text_color(p.muted_foreground)
        .child(div().mb_2().child(ui::spinner(
          "remote-terminal-spinner",
          20.,
          p.muted_foreground,
        )))
        .child(label)
        .into_any_element(),
    )
  }

  fn overlay(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
    if let Some(target) = self.remote_target() {
      return self.remote_overlay(&target.clone(), p, cx);
    }
    self.local_overlay(p, cx)
  }

  fn local_overlay(&self, p: &Palette, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
    match &self.status {
      Status::Ready => None,
      Status::Preparing => Some(
        div()
          .selector("terminal-preparing")
          .absolute()
          .inset_0()
          .flex()
          .items_center()
          .justify_center()
          .gap_2()
          .bg(p.background.opacity(0.8))
          .text_color(p.muted_foreground)
          .child(ui::spinner(
            "terminal-preparing-spinner",
            16.,
            p.muted_foreground,
          ))
          .child(ui::text(div(), TextSize::Sm).child("Preparing terminal…"))
          .into_any_element(),
      ),
      Status::AgentFailed(error) => Some(
        div()
          .absolute()
          .inset_0()
          .p_6()
          .flex()
          .items_center()
          .justify_center()
          .bg(theme::data_color(
            terminal_emu::scheme(self.dark).background,
          ))
          .child(
            ui::text(div(), TextSize::Sm)
              .max_w_full()
              .text_center()
              .text_color(p.muted_foreground)
              .child(format!("Failed to start agent: {error}")),
          )
          .into_any_element(),
      ),
      Status::Failed(error) => {
        let error = error.clone();
        Some(
          div()
            .selector("terminal-error")
            .absolute()
            .inset_0()
            .p_6()
            .flex()
            .items_center()
            .justify_center()
            .bg(p.background.opacity(0.9))
            .child(
              ui::card(p)
                .max_w(zpx(384.))
                .p_4()
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                  ui::text(div(), TextSize::Sm)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Unable to start terminal"),
                )
                .child(
                  ui::text(div(), TextSize::Sm)
                    .text_color(p.muted_foreground)
                    .child(error),
                )
                .child(
                  div()
                    .flex()
                    .gap_2()
                    .child(
                      ui::Button::new("terminal-retry", p)
                        .size(ui::Size::Sm)
                        .label("Retry")
                        .on_click(cx.listener(|view, _, _, cx| view.retry(cx))),
                    )
                    .child(
                      ui::Button::new("terminal-close-session", p)
                        .size(ui::Size::Sm)
                        .variant(ui::Variant::Outline)
                        .label("Close session")
                        .on_click(
                          cx.listener(|view, _, _, cx| (view.on_event)(TermEvent::Close, cx)),
                        ),
                    ),
                ),
            )
            .into_any_element(),
        )
      }
    }
  }
}

impl Render for TerminalView {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.measure(window, cx);
    self.sync(cx);
    self.ensure_search_input(window, cx);
    self.tooltips.sync(cx);
    let p = theme::palette(self.dark);
    let focused = self.focus.is_focused(window);
    if self.blink.is_none() && self.blinks(window) {
      self.blink(window, cx);
    }
    let bounds = self.bounds.clone();
    let entity = cx.entity().downgrade();
    let search = self.search_bar(&p, cx);
    div()
      .selector(SharedString::from(format!("terminal-{}", self.pty)))
      .role(gpui::Role::Terminal)
      .aria_label("Terminal")
      .key_context(TERMINAL_CONTEXT)
      .track_focus(&self.focus)
      .relative()
      .size_full()
      .overflow_hidden()
      .bg(theme::data_color(
        terminal_emu::scheme(self.dark).background,
      ))
      .cursor_text()
      .on_key_down(cx.listener(Self::on_key))
      .on_modifiers_changed(cx.listener(|view, e: &gpui::ModifiersChangedEvent, _, cx| {
        if view.link_keys != e.modifiers.secondary() {
          view.link_keys = e.modifiers.secondary();
          cx.notify();
        }
      }))
      .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
      // A click elsewhere blurs the terminal, as with xterm's textarea, and drops its selection.
      .on_mouse_down_out(cx.listener(|view, _, window, cx| {
        if view.focus.is_focused(window) {
          window.blur(cx);
        }
        if view.with_emulator(|e| e.clear_selection()).is_some() {
          cx.notify();
        }
      }))
      .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
      .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
      .on_mouse_move(cx.listener(Self::on_mouse_move))
      .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
      .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
      .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
      .on_scroll_wheel(cx.listener(Self::on_scroll))
      // A selection drag follows the mouse out of the terminal.
      .when(self.selecting, |d| {
        let view = cx.entity().downgrade();
        d.child(
          gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
              window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                  view
                    .update(cx, |view, cx| view.drag_select(e, cx))
                    .ignore_closed();
                }
              });
            },
          )
          .absolute()
          .size_0(),
        )
      })
      .child(
        gpui::canvas(
          move |b, _, cx| {
            if bounds.get() != Some(b) {
              bounds.set(Some(b));
              if let Some(view) = entity.upgrade() {
                cx.defer(move |cx| view.update(cx, |_, cx| cx.notify()));
              }
            }
          },
          |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
      )
      .child(self.grid(focused))
      .children(self.scrollbar(&p))
      .children(search)
      .children(self.msg_banner(&p))
      .children(self.overlay(&p, cx))
  }
}

/// A column of the pane.
struct Column {
  id: String,
  view: Entity<TerminalView>,
  kind: Kind,
  /// Fixed after a divider drag; else the column shares what's left.
  width: Option<f32>,
  streaming: bool,
  bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
  /// When the user opened it, while it still eases in; `None` for one a
  /// closed window left running.
  entered: Option<Instant>,
}

impl Column {
  /// How far into its entrance it is, eased (0 to 1), while it eases in.
  fn enter_progress(&self) -> Option<f32> {
    #[cfg(test)]
    if let Some(progress) = TEST_ENTER.get() {
      return Some(progress);
    }
    eased(self.entered?, motion(ENTER_BASE))
  }
}

/// What an agent session linked itself to.
#[derive(Debug, Clone, PartialEq)]
enum Linked {
  Place {
    /// Its workspace's title or branch, or its repository's directory name.
    name: String,
    /// Its directory, which `terminal.navigate` takes.
    dir: String,
    home: bool,
  },
  /// An issue or pull request.
  Web(crate::local_db::SessionLink),
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
  Agent {
    pane_id: i64,
    /// The session's id in `repo_path`'s session table.
    session_id: i64,
    name: String,
    repo_path: String,
    workspace_path: Option<String>,
    workspace_name: Option<String>,
    agent: String,
    /// What the session works on (a reviewed PR), opened from its header.
    link: Option<String>,
    /// What the session linked itself to.
    linked: Vec<Linked>,
  },
  Shell {
    dir: String,
    /// The name the user gave it, shown in place of "Shell".
    title: Option<String>,
  },
  /// A persistent remote session, in a shell slot.
  Remote { target: Box<RemoteTarget> },
}

/// A divider or the pane's edge being dragged.
#[derive(Clone, Copy)]
enum Drag {
  /// The pane's edge, grabbed at `y` with the pane at `from` percent.
  Height {
    y: f32,
    from: f32,
  },
  Divider {
    left: usize,
    x: f32,
  },
  /// The row's scrollbar thumb, grabbed at `x` with the row scrolled to `from`.
  Scrollbar {
    x: f32,
    from: f32,
  },
}

/// A column the app keeps while its PTY runs, so a pane that opens on its
/// repository after its own pane is gone (its window closed) shows it again.
#[derive(Clone)]
struct Kept {
  id: String,
  kind: Kind,
  start: Start,
  /// The repository the column opened in.
  repo: String,
  /// The pane showing it; `None` once that pane is gone.
  owner: Option<u64>,
  /// When it opened, in [`NEXT_KEPT`] order.
  opened: u64,
}

type KeptColumns = std::sync::Mutex<std::collections::HashMap<String, Kept>>;

/// Kept columns by PTY id.
#[cfg(not(test))]
fn kept() -> &'static KeptColumns {
  static KEPT: std::sync::OnceLock<KeptColumns> = std::sync::OnceLock::new();
  KEPT.get_or_init(Default::default)
}

/// Each test thread keeps its own columns.
#[cfg(test)]
fn kept() -> &'static KeptColumns {
  thread_local! {
    static KEPT: &'static KeptColumns = Box::leak(Box::default());
  }
  KEPT.with(|kept| *kept)
}

/// A kept column's PTY now has the id `next` (a remote reattach).
fn rekey_kept(previous: &str, next: &str) {
  let mut kept = kept().lock_or_recover();
  if let Some(column) = kept.remove(previous) {
    kept.insert(next.to_string(), column);
  }
}

/// The last window closed: its terminals with it.
pub fn forget_kept() {
  kept().lock_or_recover().clear();
}

/// Takes the columns of `repo` no pane shows for pane `owner`.
fn adopt_kept(repo: &str, owner: u64) -> Vec<(String, Kept)> {
  let mut kept = kept().lock_or_recover();
  let mut adopted: Vec<(String, Kept)> = kept
    .iter_mut()
    .filter(|(_, c)| c.owner.is_none() && c.repo == repo)
    .map(|(pty, c)| {
      c.owner = Some(owner);
      (pty.clone(), c.clone())
    })
    .collect();
  adopted.sort_by_key(|(_, c)| c.opened);
  adopted
}

static NEXT_PANE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static NEXT_KEPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Counts the panes that went away leaving columns behind.
static RELEASES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub struct TerminalPane {
  /// Redraws the headers' message badges when they change.
  _msg_watch: Option<Task<()>>,
  /// Names the pane in [`Kept`] columns.
  serial: u64,
  host: Host,
  react: ActionSink,
  popups: PopupSink,
  /// The app's theme, which the pane's chrome follows.
  dark: bool,
  place: Place,
  route: Route,
  incoming: Option<Route>,
  /// A column to focus when the pane next draws.
  focus_next: Option<String>,
  /// A column to scroll into view when the pane next draws.
  reveal: Option<String>,
  /// Commands GPUI itself gave the pane, run at the next draw.
  later: Vec<Command>,
  /// What the terminals said since the pane last drew.
  events: Vec<(String, TermEvent)>,
  font_size: f32,
  pub collapsed: bool,
  pub maximized: bool,
  height: f32,
  columns: Vec<Column>,
  active: Option<String>,
  /// The column focus last left, and when, while focus eases over.
  focus_from: Option<(String, Instant)>,
  /// The workspace view's bounds, for height drags.
  pub container: Rc<Cell<Option<Bounds<Pixels>>>>,
  row: Rc<Cell<Option<Bounds<Pixels>>>>,
  row_scroll: ScrollHandle,
  controls_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
  drag: Option<Drag>,
  last_command: u64,
  summaries: Vec<Summary>,
  tooltips: Tooltips,
  /// The attachment under the mouse, which Cmd+C copies.
  hovered_asset: Option<SendAsset>,
  /// The column under the mouse, which shows undimmed.
  hovered_column: Option<String>,
  /// `SendAssetLightbox`, for the column it opened from.
  lightbox: Option<(String, Entity<Lightbox>, Subscription)>,
  /// `useRepoEnvironment`: where new terminals run, while the
  /// devcontainers preview is on; and the repository it was read for.
  environment: Option<Environment>,
  environment_repo: Option<String>,
  environment_menu: bool,
  starting_devcontainer: bool,
  _environment_task: Option<Task<()>>,
  _keys: Option<Subscription>,
  /// The repository's kept columns join the row when the pane next draws.
  adopt_due: bool,
  /// [`RELEASES`] when the pane last looked for kept columns.
  releases_seen: u64,
  /// Agent sessions being read before their columns open, by pane id.
  opening: std::collections::HashMap<i64, Task<()>>,
  /// The latest [`Pane::read_links`]; a newer one replaces it.
  reading_links: Option<Task<()>>,
  /// The column whose links are listed.
  links_open: Option<String>,
  /// The column whose name is being edited in its header.
  renaming: Option<Renaming>,
}

/// A column's name being edited in place of its title.
struct Renaming {
  id: String,
  input: Entity<InputState>,
  _subscription: Subscription,
}

impl Drop for TerminalPane {
  /// The pane's terminals keep running for the next pane on their
  /// repository.
  fn drop(&mut self) {
    let mut released = false;
    for column in kept().lock_or_recover().values_mut() {
      if column.owner == Some(self.serial) {
        column.owner = None;
        released = true;
      }
    }
    if released {
      RELEASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
  }
}

impl HasTooltips for TerminalPane {
  fn tooltips(&mut self) -> &mut Tooltips {
    &mut self.tooltips
  }
}

impl TerminalPane {
  pub fn new(
    host: Host,
    react: ActionSink,
    popups: PopupSink,
    place: Place,
    _: &mut Context<Self>,
  ) -> Self {
    // Unzoomed: each view scales it by the window's rem size, so zoom reaches open terminals.
    let font_size = super::settings_data::terminal_font_size(
      host
        .settings(&["terminal_font_size".to_string()])
        .unwrap_or_default()
        .get("terminal_font_size")
        .cloned()
        .flatten()
        .as_deref(),
    );
    Self {
      serial: NEXT_PANE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
      adopt_due: true,
      releases_seen: 0,
      host,
      react,
      popups: popups.clone(),
      dark: false,
      place,
      route: Route::default(),
      incoming: None,
      focus_next: None,
      reveal: None,
      later: Vec::new(),
      events: Vec::new(),
      font_size,
      collapsed: true,
      maximized: false,
      height: HEIGHT_DEFAULT,
      columns: Vec::new(),
      active: None,
      focus_from: None,
      container: Rc::default(),
      row: Rc::default(),
      row_scroll: ScrollHandle::new(),
      controls_bounds: Rc::default(),
      drag: None,
      last_command: 0,
      summaries: Vec::new(),
      tooltips: Tooltips::new(popups, false),
      hovered_asset: None,
      hovered_column: None,
      lightbox: None,
      environment: None,
      environment_repo: None,
      environment_menu: false,
      starting_devcontainer: false,
      _environment_task: None,
      _keys: None,
      opening: Default::default(),
      reading_links: None,
      links_open: None,
      renaming: None,
      _msg_watch: None,
    }
  }

  /// Hidden while another screen replaces the workspace view: the pane
  /// keeps its terminals but takes no shortcuts until it draws again.
  pub fn park(&mut self) {
    self._keys = None;
  }

  /// Where the pane sends its actions: the workspace view drawing it.
  pub fn set_react(&mut self, react: ActionSink) {
    self.react = react;
  }

  /// Follows the app's theme, terminals and all.
  pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
    if self.dark == dark {
      return;
    }
    self.dark = dark;
    self.tooltips.dark = dark;
    for column in &self.columns {
      column.view.update(cx, |view, cx| {
        view.dark = dark;
        view.tooltips.dark = dark;
        cx.notify();
      });
    }
    cx.notify();
  }

  /// Reads the repository's environment once the pane opens on it.
  fn load_environment(&mut self, cx: &mut Context<Self>) {
    if self.collapsed {
      // Read again on the next open: it may have changed meanwhile.
      self.environment_repo = None;
      return;
    }
    let repo = self.place.repo_path.clone();
    if repo.is_empty() || self.environment_repo.as_deref() == Some(&repo) {
      return;
    }
    self.environment_repo = Some(repo.clone());
    let host = self.host.clone();
    let task = cx.background_executor().spawn(async move {
      let mut environment = code_data::task_settings(&*host, &repo).environment;
      if let Some(environment) = environment.as_mut() {
        environment.status = Some(host.devcontainer_status(&repo));
      }
      environment
    });
    self._environment_task = Some(cx.spawn(async move |this, cx| {
      let environment = task.await;
      this
        .update(cx, |pane, cx| {
          pane.environment = environment;
          cx.notify();
        })
        .ignore_closed();
    }));
  }

  /// `setEnvironment`: saves the choice, starting a stopped devcontainer.
  fn set_environment(&mut self, devcontainer: bool, cx: &mut Context<Self>) {
    self.environment_menu = false;
    let repo = self.place.repo_path.clone();
    let value = if devcontainer {
      "devcontainer"
    } else {
      "local"
    };
    let saved = self
      .host
      .set_repo_settings(&repo, &[(ENVIRONMENT_SETTING.into(), value.into())]);
    if let Err(error) = saved {
      super::workspace_data::WorkspaceHost::notify(
        &*self.host,
        Toast::error("Failed to save setting")
          .description(error)
          .into(),
      );
      cx.notify();
      return;
    }
    super::workspace_data::WorkspaceHost::notify(
      &*self.host,
      NativeEvent::RepoSettingsChanged { repo_path: repo },
    );
    let Some(environment) = self.environment.as_mut() else {
      return;
    };
    environment.devcontainer = devcontainer;
    let stopped = environment.status.as_ref().is_some_and(|s| !s.running);
    if devcontainer && stopped && !self.starting_devcontainer {
      self.start_devcontainer(cx);
    }
    cx.notify();
  }

  fn start_devcontainer(&mut self, cx: &mut Context<Self>) {
    self.environment_menu = false;
    self.starting_devcontainer = true;
    let (host, repo) = (self.host.clone(), self.place.repo_path.clone());
    let task = cx
      .background_executor()
      .spawn(async move { host.devcontainer_up(&repo) });
    self._environment_task = Some(cx.spawn(async move |this, cx| {
      let result = task.await;
      this
        .update(cx, |pane, cx| {
          pane.starting_devcontainer = false;
          match result {
            Ok(status) => {
              if let Some(environment) = pane.environment.as_mut() {
                environment.status = Some(status);
              }
            }
            Err(error) => super::workspace_data::WorkspaceHost::notify(
              &*pane.host,
              Toast::error("Devcontainer did not start")
                .description(error)
                .into(),
            ),
          }
          cx.notify();
        })
        .ignore_closed();
    }));
    cx.notify();
  }

  /// Double-clicking a column's title edits its name in place.
  fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some(column) = self.columns.iter().find(|c| c.id == id) else {
      return;
    };
    // What shows while the field is empty: the name it falls back to.
    let (current, placeholder) = match &column.kind {
      Kind::Agent { name, .. } => (name.clone(), String::new()),
      Kind::Shell { title, .. } => (title.clone().unwrap_or_default(), "Shell".into()),
      Kind::Remote { target } => (
        target.title.clone().unwrap_or_default(),
        target.label.clone(),
      ),
    };
    let input = cx.new(|cx| {
      InputState::new(window, cx)
        .placeholder(placeholder)
        .default_value(current)
    });
    let subscription = cx.subscribe(&input, |pane, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
        pane.finish_rename(true, cx);
      }
    });
    input.update(cx, |input, cx| {
      input.focus(window, cx);
      input.select_all(window, cx);
    });
    self.renaming = Some(Renaming {
      id: id.to_string(),
      input,
      _subscription: subscription,
    });
    cx.notify();
  }

  /// Ends the edit, keeping what was typed when `save`.
  fn finish_rename(&mut self, save: bool, cx: &mut Context<Self>) {
    let Some(renaming) = self.renaming.take() else {
      return;
    };
    self.focus_next = Some(renaming.id.clone());
    cx.notify();
    if save {
      let typed = renaming.input.read(cx).value().to_string();
      self.rename(&renaming.id, clean_title(&typed), cx);
    }
  }

  /// Names the column: an agent in its session table, a remote session on
  /// its host, a shell for as long as it runs. `None` clears a shell's or a
  /// remote session's name; an agent keeps its own.
  fn rename(&mut self, id: &str, title: Option<String>, cx: &mut Context<Self>) {
    let Some(kind) = self
      .columns
      .iter()
      .find(|c| c.id == id)
      .map(|c| c.kind.clone())
    else {
      return;
    };
    let kind = match kind {
      Kind::Agent {
        ref name,
        ref repo_path,
        session_id,
        ..
      } => {
        let Some(title) = title.filter(|t| t != name) else {
          return;
        };
        if let Err(error) = self.host.rename_session(repo_path, session_id, &title) {
          return super::workspace_data::WorkspaceHost::notify(
            &*self.host,
            Toast::error("Couldn't rename the agent")
              .description(error)
              .into(),
          );
        }
        let mut kind = kind;
        if let Kind::Agent { name, .. } = &mut kind {
          *name = title;
        }
        kind
      }
      Kind::Shell { dir, .. } => Kind::Shell { dir, title },
      Kind::Remote { target } => {
        let host = self.host.clone();
        let typed = title.unwrap_or_default();
        let task = cx
          .background_executor()
          .spawn(async move { host.remote_rename(&target, &typed) });
        let id = id.to_string();
        cx.spawn(async move |pane, cx| {
          let kept = task.await;
          pane
            .update(cx, |pane, cx| match kept {
              Ok(title) => pane.set_title(&id, title, cx),
              Err(error) => super::workspace_data::WorkspaceHost::notify(
                &*pane.host,
                Toast::error("Couldn't rename the session")
                  .description(error)
                  .into(),
              ),
            })
            .ignore_closed();
        })
        .detach();
        return;
      }
    };
    self.set_kind(id, kind, cx);
  }

  /// A remote session's name as its host kept it.
  fn set_title(&mut self, id: &str, title: Option<String>, cx: &mut Context<Self>) {
    let Some(Kind::Remote { mut target }) = self
      .columns
      .iter()
      .find(|c| c.id == id)
      .map(|c| c.kind.clone())
    else {
      return;
    };
    target.title = title;
    self.set_kind(id, Kind::Remote { target }, cx);
  }

  fn set_kind(&mut self, id: &str, kind: Kind, cx: &mut Context<Self>) {
    if let Some(kept) = kept().lock_or_recover().values_mut().find(|k| k.id == id) {
      kept.kind = kind.clone();
    }
    if let Some(column) = self.columns.iter_mut().find(|c| c.id == id) {
      column.kind = kind;
    }
    self.publish(cx);
    cx.notify();
  }

  /// A column's title, which a double click edits.
  fn title(&self, id: &str, text: String, color: gpui::Hsla, cx: &mut Context<Self>) -> AnyElement {
    if let Some(renaming) = self.renaming.as_ref().filter(|r| r.id == id) {
      return div()
        .selector("terminal-rename-input")
        .role(gpui::Role::Group)
        .aria_label("Rename terminal")
        .w(zpx(200.))
        .min_w_0()
        .text_color(color)
        .capture_action(cx.listener(|pane, _: &Escape, _, cx| {
          pane.finish_rename(false, cx);
          cx.stop_propagation();
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
          ui::input(&renaming.input)
            .appearance(false)
            .bordered(false)
            .small(),
        )
        .into_any_element();
    }
    let id = id.to_string();
    let tip = format!("terminal-title-tip-{id}");
    let short = is_short(&text);
    let title = div()
      .selector(SharedString::from(format!("terminal-title-{id}")))
      .role(gpui::Role::Label)
      .aria_label(SharedString::from(text.clone()))
      .min_w_0()
      .truncate()
      .font_weight(gpui::FontWeight::MEDIUM)
      .text_color(color)
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |pane, e: &MouseDownEvent, window, cx| {
          if e.click_count == 2 {
            cx.stop_propagation();
            pane.activate(&id, cx);
            pane.start_rename(&id, window, cx);
          }
        }),
      )
      .child(text);
    let rename = Some(TooltipContent::Text("Double-click to rename".into()));
    self
      .tooltips
      .wrap(tip, Side::Top, rename, title, cx)
      .min_w_0()
      .when(short, |d| d.flex_none())
      .into_any_element()
  }

  /// Whether the pane covers the tab (maximized and open).
  pub fn covers(&self) -> bool {
    self.maximized && !self.collapsed && !self.columns.is_empty()
  }

  pub fn set_place(&mut self, mut place: Place, cx: &mut Context<Self>) {
    if place.loc.is_none() {
      place.loc = self.place.loc.clone();
    }
    if self.place == place {
      return;
    }
    let moved = self.place.working_directory != place.working_directory;
    self.adopt_due |= self.place.repo_path != place.repo_path;
    self.place = place;
    // A new workspace's first terminal goes active, unless a click there already picked one.
    let dir = &self.place.working_directory;
    let active_here = self
      .columns
      .iter()
      .any(|c| self.active.as_deref() == Some(c.id.as_str()) && self.column_key(c) == *dir);
    if moved && !self.collapsed && !active_here {
      let here: Vec<&Column> = self
        .columns
        .iter()
        .filter(|c| self.column_key(c) == *dir)
        .collect();
      // A terminal of the workspace already in view goes active where it is, without a scroll.
      let span = |b: Bounds<Pixels>| (f32::from(b.left()), f32::from(b.right()));
      let shown = self.row.get().and_then(|row| {
        let spans = here.iter().map(|c| c.bounds.get().map_or((0., 0.), span));
        most_visible(span(row), spans)
      });
      if let Some(i) = shown {
        self.active = Some(here[i].id.clone());
      } else if let Some(first) = here.first() {
        self.reveal = Some(first.id.clone());
        self.active = Some(first.id.clone());
      }
    }
    cx.notify();
  }

  fn send(&self, field: &str, value: serde_json::Value, cx: &mut App) {
    (self.react)(
      ScreenAction::Field {
        field: field.into(),
        value,
      },
      cx,
    );
  }

  /// The shown workspace's diff line counts, for its columns' chips.
  pub fn set_loc(&mut self, loc: Option<(String, super::workspace::Loc)>, cx: &mut Context<Self>) {
    if self.place.loc != loc {
      self.place.loc = loc;
      cx.notify();
    }
  }

  /// Takes React's latest word on sessions and commands, acted on when
  /// the pane next draws.
  pub fn set_route(&mut self, route: Route, cx: &mut Context<Self>) {
    if route != self.route && self.incoming.as_ref() != Some(&route) {
      self.incoming = Some(route);
      cx.notify();
    }
  }

  fn apply_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
    if route == self.route {
      return;
    }
    let previous = std::mem::replace(&mut self.route, route.clone());
    for command in &route.commands {
      if command.nonce > self.last_command {
        self.last_command = command.nonce;
        self.run(command, window, cx);
      }
    }
    if route.sessions_revision != previous.sessions_revision {
      self.read_links(cx);
    }
    if route.active_session_id != previous.active_session_id
      || route.sessions_revision != previous.sessions_revision
      || route.pending != previous.pending
    {
      if let Some(id) = route.active_session_id {
        // A newly active session shows, so the pane expands to at least its default height.
        if previous.active_session_id != Some(id) {
          self.reveal_pane();
        }
        // `auto-mount`: the active session opens and takes focus.
        self.open_agent(id, window, cx);
      } else if previous.active_session_id.is_some() {
        self.active = None;
      }
    }
    cx.notify();
  }

  /// Closes every terminal of the workspace at `key` (`closeTerminalsForWorkspace`).
  fn close_workspace(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
    let ids: Vec<String> = self
      .columns
      .iter()
      .filter(|c| self.column_key(c) == key)
      .map(|c| c.id.clone())
      .collect();
    for id in ids {
      self.close(&id, window, cx);
    }
  }

  /// Runs a command of kind `kind` (as React's `GpuiTerminalCommand`s)
  /// when the pane next draws: closing a removed workspace's terminals, or
  /// a palette command.
  pub fn run_later(&mut self, kind: &str, dir: Option<String>, cx: &mut Context<Self>) {
    self.later.push(Command {
      nonce: 0,
      kind: kind.into(),
      dir,
      session_id: None,
      text: None,
      remote: None,
    });
    cx.notify();
  }

  fn run(&mut self, command: &Command, window: &mut Window, cx: &mut Context<Self>) {
    match command.kind.as_str() {
      "toggleCollapse" => self.toggle_collapse(cx),
      "toggleMaximize" => self.toggle_maximize(cx),
      "newShell" => self.add_shell(command.dir.clone(), window, cx),
      "newAgent" => self.new_agent(cx),
      "focusSession" => {
        if let Some(id) = command.session_id.map(agent_column_id) {
          if self.columns.iter().any(|c| c.id == id) {
            self.focus_column(&id, window, cx);
          }
        }
      }
      "openRemote" => {
        if let Some(target) = command.remote.clone() {
          self.open_remote(target, window, cx);
        }
      }
      "closeWorkspace" => {
        let key = command.dir.clone().unwrap_or_default();
        self.close_workspace(&key, window, cx);
      }
      "send" => {
        if let (Some(id), Some(text)) = (command.session_id, &command.text) {
          let column = agent_column_id(id);
          if let Some(view) = self.view(&column) {
            view.update(cx, |view, cx| view.write(&format!("{text}\n"), cx));
          }
          self.focus_column(&column, window, cx);
        }
      }
      _ => {}
    }
  }

  /// `sendToIdleAgent`: sends `text` to an agent of `repo` that runs in
  /// the workspace on `branch` and is not writing, and focuses it. False
  /// when there is none.
  pub fn send_to_idle_agent(
    &mut self,
    repo: &str,
    branch: &str,
    text: &str,
    cx: &mut Context<Self>,
  ) -> bool {
    let idle = self.columns.iter().find(|c| {
      !c.streaming
        && matches!(&c.kind, Kind::Agent { repo_path, workspace_name: Some(name), .. }
          if repo_path == repo && name == branch)
    });
    let Some(column) = idle.map(|c| c.id.clone()) else {
      return false;
    };
    if let Some(view) = self.view(&column) {
      view.update(cx, |view, cx| view.write(text, cx));
      // Enter goes as a later write: a TUI reads a burst ending in it as a paste and won't send.
      let view = view.downgrade();
      cx.spawn(async move |_, cx| {
        cx.background_executor().timer(SUBMIT_DELAY).await;
        view
          .update(cx, |view, cx| view.write("\r", cx))
          .ignore_closed();
      })
      .detach();
    }
    self.focus_next = Some(column);
    cx.notify();
    true
  }

  fn view(&self, id: &str) -> Option<Entity<TerminalView>> {
    self
      .columns
      .iter()
      .find(|c| c.id == id)
      .map(|c| c.view.clone())
  }

  fn column_key(&self, column: &Column) -> String {
    match &column.kind {
      Kind::Agent {
        workspace_path,
        repo_path,
        ..
      } => workspace_path.clone().unwrap_or_else(|| repo_path.clone()),
      Kind::Shell { dir, .. } => dir.clone(),
      Kind::Remote { target } => target.remote_working_directory.clone(),
    }
  }

  /// Uncollapses the pane and grows it to a readable height.
  fn reveal_pane(&mut self) {
    self.collapsed = false;
    self.height = self.height.max(HEIGHT_DEFAULT);
  }

  fn toggle_collapse(&mut self, cx: &mut Context<Self>) {
    self.collapsed = !self.collapsed;
    if self.collapsed {
      self.maximized = false;
    }
    cx.notify();
  }

  fn toggle_maximize(&mut self, cx: &mut Context<Self>) {
    if self.maximized {
      self.maximized = false;
    } else {
      self.collapsed = false;
      self.maximized = true;
    }
    cx.notify();
  }

  fn on_event(&self, id: String, cx: &mut Context<Self>) -> OnEvent {
    let pane = cx.entity().downgrade();
    Rc::new(move |event, cx| {
      let id = id.clone();
      if let Some(pane) = pane.upgrade() {
        cx.defer(move |cx| {
          pane.update(cx, |pane, cx| {
            pane.events.push((id, event));
            cx.notify();
          });
        });
      }
    })
  }

  fn on_term_event(
    &mut self,
    id: &str,
    event: TermEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    match event {
      TermEvent::Focused => self.activate(id, cx),
      TermEvent::Output { from_process: true } => self.set_streaming(id, true, cx),
      TermEvent::Output { .. } => {}
      TermEvent::Idle => self.set_streaming(id, false, cx),
      TermEvent::Close => self.close(id, window, cx),
      TermEvent::Toast { title, description } => {
        super::workspace_data::WorkspaceHost::notify(
          &*self.host,
          NativeEvent::from(Toast::new(
            crate::gpui_shell::native::ToastTone::Warning,
            title,
            description,
          )),
        );
      }
    }
  }

  fn set_streaming(&mut self, id: &str, streaming: bool, cx: &mut Context<Self>) {
    if let Some(column) = self.columns.iter_mut().find(|c| c.id == id) {
      if column.streaming != streaming {
        column.streaming = streaming;
        self.publish(cx);
      }
    }
  }

  /// `onTerminalsChange`: only when the summaries changed.
  fn publish(&mut self, cx: &mut Context<Self>) {
    let summaries = self.build_summaries();
    if summaries != self.summaries {
      self.summaries = summaries.clone();
      self.send(
        "terminal.summaries",
        serde_json::to_value(summaries).unwrap_or_default(),
        cx,
      );
    }
  }

  fn build_summaries(&self) -> Vec<Summary> {
    self
      .columns
      .iter()
      .map(|column| match &column.kind {
        Kind::Agent {
          name,
          repo_path,
          workspace_name,
          agent,
          ..
        } => Summary {
          id: column.id.clone(),
          kind: "agent",
          name: name.clone(),
          branch_name: workspace_name.clone(),
          repo_path: Some(repo_path.clone()),
          is_main_repo: workspace_name.is_none(),
          agent: Some(agent.clone()),
          is_streaming: column.streaming,
        },
        Kind::Shell { .. } | Kind::Remote { .. } => {
          let dir = self.column_key(column);
          let (name, main) = self.label(&dir);
          Summary {
            id: column.id.clone(),
            kind: "shell",
            name: column_title(&column.kind),
            branch_name: Some(name),
            repo_path: None,
            is_main_repo: main,
            agent: None,
            is_streaming: column.streaming,
          }
        }
      })
      .collect()
  }

  /// `resolveTerminalWorkspace` for a shell: the workspace's branch for
  /// its directory, else the home branch.
  fn label(&self, dir: &str) -> (String, bool) {
    match self.place.workspace_label(dir) {
      Some(name) => (name, false),
      None => {
        let agent = self.columns.iter().find_map(|c| match &c.kind {
          Kind::Agent {
            workspace_path: Some(path),
            workspace_name: Some(name),
            ..
          } if path == dir => Some(name.clone()),
          _ => None,
        });
        match agent {
          Some(name) => (name, false),
          None => (self.home_branch(), true),
        }
      }
    }
  }

  fn home_branch(&self) -> String {
    if self.place.current_branch.is_empty() {
      "main".into()
    } else {
      self.place.current_branch.clone()
    }
  }

  /// `handleTerminalDoubleClick`.
  fn scroll_fully_into_view(&mut self, id: &str, cx: &mut Context<Self>) {
    let column = self.columns.iter().find(|c| c.id == id);
    let (Some(row), Some(column)) = (self.row.get(), column.and_then(|c| c.bounds.get())) else {
      return;
    };
    let span = |b: Bounds<Pixels>| (f32::from(b.left()), f32::from(b.right()));
    let delta = scroll_delta(span(row), span(column));
    if delta != 0. {
      let mut offset = self.row_scroll.offset();
      let max = self.row_scroll.max_offset().x;
      offset.x = (offset.x - px(delta)).clamp(-max, px(0.));
      self.row_scroll.set_offset(offset);
      cx.notify();
    }
  }

  /// How focused column `id` looks (0 to 1): easing up as it takes focus,
  /// down as it gives focus up.
  fn focus_level(&self, id: &str) -> f32 {
    let active = self.active.as_deref() == Some(id);
    let progress = self
      .focus_from
      .as_ref()
      .and_then(|(from, at)| Some((from, eased(*at, motion(FOCUS_BASE))?)));
    match progress {
      Some(_) | None if active => progress.map_or(1., |(_, t)| t),
      Some((from, t)) if from == id => 1. - t,
      _ => 0.,
    }
  }

  fn activate(&mut self, id: &str, cx: &mut Context<Self>) {
    if self.active.as_deref() == Some(id) {
      return;
    }
    let from = self.active.replace(id.to_string());
    self.focus_from = Some((from.unwrap_or_default(), Instant::now()));
    redraw_for(motion(FOCUS_BASE), cx);
    if let Some(Kind::Agent { pane_id, .. }) =
      self.columns.iter().find(|c| c.id == id).map(|c| &c.kind)
    {
      if self.route.active_session_id != Some(*pane_id) {
        self.send("terminal.activeSession", (*pane_id).into(), cx);
      }
    }
    cx.notify();
  }

  fn focus_column(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    self.collapsed = false;
    self.reveal = Some(id.to_string());
    self.activate(id, cx);
    if let Some(view) = self.view(id) {
      let focus = view.read(cx).focus.clone();
      window.focus(&focus, cx);
    }
    cx.notify();
  }

  /// Opens (or focuses) the agent session with the pane id `pane_id`.
  /// Reading the session touches the database and the repository (SSH for
  /// a remote one), so it runs in the background and the column joins the
  /// row once it lands.
  fn open_agent(&mut self, pane_id: i64, window: &mut Window, cx: &mut Context<Self>) {
    let id = agent_column_id(pane_id);
    if self.columns.iter().any(|c| c.id == id) {
      // React echoes a clicked column back as active: focus stays where the click put it.
      if self.active.as_deref() != Some(id.as_str()) {
        self.focus_column(&id, window, cx);
      }
      return;
    }
    let main = match &self.route.main_repo_path {
      main if !main.is_empty() => main.clone(),
      _ => self.place.repo_path.clone(),
    };
    let (host, pending) = (self.host.clone(), self.route.pending.clone());
    let read = cx
      .background_executor()
      .spawn(async move { agent_session(&*host, &main, &pending, pane_id) });
    // A newer read for the same session replaces (and drops) the older one.
    let task = cx.spawn(async move |this, cx| {
      let session = read.await;
      this
        .update(cx, |pane, cx| {
          pane.opening.remove(&pane_id);
          let Some((kind, pty, start)) = session else {
            return;
          };
          if !pane.columns.iter().any(|c| c.id == id) {
            pane.push_column(id.clone(), pty, kind, start, cx);
            pane.publish(cx);
          }
          // Another session may have become the active one meanwhile.
          if pane.route.active_session_id == Some(pane_id) {
            pane.focus_next = Some(id);
          }
          cx.notify();
        })
        .ignore_closed();
    });
    self.opening.insert(pane_id, task);
  }

  /// Reads again what every open agent session links to, in the background.
  fn read_links(&mut self, cx: &mut Context<Self>) {
    let open: Vec<(i64, String)> = self
      .columns
      .iter()
      .filter_map(|c| match &c.kind {
        Kind::Agent {
          session_id,
          repo_path,
          ..
        } => Some((*session_id, repo_path.clone())),
        _ => None,
      })
      .collect();
    if open.is_empty() {
      return;
    }
    let host = self.host.clone();
    let read = cx.background_executor().spawn(async move {
      let find = |(id, repo): (i64, String)| {
        let sessions = host.sessions(&repo).ok()?;
        let session = sessions.into_iter().find(|s| s.id == id)?;
        let links = linked(&*host, &repo, &session);
        Some(((id, repo), links))
      };
      open.into_iter().filter_map(find).collect::<Vec<_>>()
    });
    self.reading_links = Some(cx.spawn(async move |this, cx| {
      let read = read.await;
      this
        .update(cx, |pane, cx| {
          for column in &mut pane.columns {
            if let Kind::Agent {
              session_id,
              repo_path,
              linked,
              ..
            } = &mut column.kind
            {
              let found = read
                .iter()
                .find(|((id, repo), _)| id == session_id && repo == repo_path);
              if let Some((_, links)) = found.filter(|(_, links)| links != linked) {
                linked.clone_from(links);
                cx.notify();
              }
            }
          }
        })
        .ignore_closed();
    }));
  }

  /// The active terminal's directory, else the workspace's.
  fn active_dir(&self) -> String {
    self
      .active
      .as_ref()
      .and_then(|id| self.columns.iter().find(|c| &c.id == id))
      .map(|c| self.column_key(c))
      .unwrap_or_else(|| self.place.working_directory.clone())
  }

  fn new_agent(&mut self, cx: &mut Context<Self>) {
    let dir = self.active_dir();
    self.send("terminal.newAgent", dir.into(), cx);
  }

  /// A fresh terminal like the focused one, in its directory: an agent of
  /// the same kind, or a shell.
  fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(column) = self
      .active
      .as_ref()
      .and_then(|id| self.columns.iter().find(|c| &c.id == id))
    else {
      return;
    };
    match &column.kind {
      Kind::Agent { agent, .. } => {
        let mut value = serde_json::json!({ "dir": self.column_key(column), "agent": agent });
        if let Start::Agent { start, .. } = &column.view.read(cx).start {
          // Its profile and mode, else the permission mode it was asked for.
          match (&start.profile, &start.mode) {
            (Some(profile), Some(mode)) => {
              value["profile"] = format!("{}/{}", profile.name, mode.name).into()
            }
            (Some(profile), None) => value["profile"] = profile.name.clone().into(),
            (None, _) => {}
          }
          if let (None, Some(mode)) = (&start.mode, &start.permission_mode) {
            value["mode"] = mode.clone().into();
          }
        }
        self.send("terminal.newAgent", value, cx);
      }
      Kind::Shell { .. } | Kind::Remote { .. } => self.add_shell(None, window, cx),
    }
  }

  fn add_shell(&mut self, dir: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
    let dir = dir.unwrap_or_else(|| self.active_dir());
    if self.route.remote_shell {
      // Remote paths exist only on the host: the window resolves the session and uses `openRemote`.
      self.send("terminal.newRemoteShell", dir.into(), cx);
      return;
    }
    // Two shells opened in the same millisecond still get their own ids.
    let mut millis = now_millis();
    while self
      .columns
      .iter()
      .any(|c| c.id == terminal_data::shell_pty_id(&dir, millis))
    {
      millis += 1;
    }
    let id = terminal_data::shell_pty_id(&dir, millis);
    let start = Start::Shell { dir: dir.clone() };
    // It joins its workspace's terminals, else the end of the row.
    let after = self.columns.iter().rposition(|c| self.column_key(c) == dir);
    let kind = Kind::Shell { dir, title: None };
    self.push_column(id.clone(), id.clone(), kind, start, cx);
    if let Some(index) = after {
      self.columns[index + 1..].rotate_right(1);
    }
    self.publish(cx);
    // The new shell takes focus at the end of the row, scrolled into view.
    self.focus_column(&id, window, cx);
    cx.notify();
  }

  /// `handleOpenRemoteSession`: the session joins the row in a shell slot
  /// and becomes the active terminal.
  fn open_remote(&mut self, target: RemoteTarget, window: &mut Window, cx: &mut Context<Self>) {
    let millis = now_millis();
    let id = terminal_data::remote_column_id(&target.label, millis);
    let pty = terminal_data::remote_pty_id(&target, millis);
    let start = Start::Remote {
      target: target.clone(),
    };
    let kind = Kind::Remote {
      target: Box::new(target),
    };
    self.push_column(id.clone(), pty, kind, start, cx);
    self.publish(cx);
    self.focus_column(&id, window, cx);
  }

  /// A column for `pty`, kept while the PTY runs.
  fn push_column(
    &mut self,
    id: String,
    pty: String,
    kind: Kind,
    start: Start,
    cx: &mut Context<Self>,
  ) {
    kept().lock_or_recover().insert(
      pty.clone(),
      Kept {
        id: id.clone(),
        kind: kind.clone(),
        start: start.clone(),
        repo: self.place.repo_path.clone(),
        owner: Some(self.serial),
        opened: NEXT_KEPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
      },
    );
    let on_event = self.on_event(id.clone(), cx);
    let font_size = match kind {
      Kind::Remote { .. } => REMOTE_FONT_SIZE,
      _ => self.font_size,
    };
    let (host, look, popups) = (
      self.host.clone(),
      (font_size, self.dark),
      self.popups.clone(),
    );
    let view = cx.new(|cx| TerminalView::new(pty, start, host, look, popups, on_event, cx));
    self.columns.push(Column {
      id,
      view,
      kind,
      width: None,
      streaming: false,
      bounds: Rc::default(),
      entered: Some(Instant::now()),
    });
    redraw_for(motion(ENTER_BASE), cx);
  }

  /// Shows the repository's terminals that a closed window left running,
  /// once the pane opens on it or draws after such a window closed.
  /// A local one that ended meanwhile is dropped; a remote one reattaches
  /// to its session on the host.
  fn adopt(&mut self, cx: &mut Context<Self>) {
    let releases = RELEASES.load(std::sync::atomic::Ordering::Relaxed);
    let due = std::mem::take(&mut self.adopt_due) || releases != self.releases_seen;
    self.releases_seen = releases;
    if !due || self.place.repo_path.is_empty() {
      return;
    }
    let mut shown = None;
    for (pty, column) in adopt_kept(&self.place.repo_path, self.serial) {
      let remote = matches!(column.kind, Kind::Remote { .. });
      if !remote && !self.host.pty_exists(&pty) {
        kept().lock_or_recover().remove(&pty);
        terminal_data::detach(&pty);
        continue;
      }
      if self.columns.iter().any(|c| c.id == column.id) {
        continue;
      }
      shown = Some(column.id.clone());
      self.push_column(column.id, pty, column.kind, column.start, cx);
      // It was already open: it shows in place.
      if let Some(last) = self.columns.last_mut() {
        last.entered = None;
      }
    }
    if let Some(id) = shown {
      self.collapsed = false;
      self.reveal = Some(id.clone());
      self.active = Some(id);
      self.publish(cx);
    }
  }

  fn close(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
    let order: Vec<String> = self.columns.iter().map(|c| c.id.clone()).collect();
    let Some(index) = order.iter().position(|c| c == id) else {
      return;
    };
    let column = self.columns.remove(index);
    let pty = column.view.read(cx).pty.clone();
    if let Err(error) = self.host.close_pty(&pty) {
      log::warn!("pty close failed: {error}");
    }
    terminal_data::detach(&pty);
    kept().lock_or_recover().remove(&pty);
    if let Kind::Agent { pane_id, .. } = column.kind {
      self.send("terminal.closeSession", pane_id.into(), cx);
    }
    if self.active.as_deref() == Some(id) {
      self.active = None;
      if let Some(next) = neighbour(&order, id) {
        self.focus_column(&next, window, cx);
      }
    }
    if self.columns.is_empty() {
      self.collapsed = true;
      self.maximized = false;
    }
    self.publish(cx);
    cx.notify();
  }

  fn shortcut(&mut self, shortcut: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
    match shortcut {
      Shortcut::ToggleCollapse => self.toggle_collapse(cx),
      Shortcut::ToggleMaximize => self.toggle_maximize(cx),
      Shortcut::NewAgent => self.new_agent(cx),
      Shortcut::NewShell => self.add_shell(None, window, cx),
      Shortcut::Close => {
        if let Some(id) = self.active.clone() {
          self.close(&id, window, cx);
        }
      }
      Shortcut::Duplicate => self.duplicate(window, cx),
      Shortcut::App(_) => {}
    }
  }

  fn watch_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self._keys.is_some() {
      return;
    }
    let handle = window.window_handle();
    self._keys = Some(cx.observe_keystrokes(move |pane, event, window, cx| {
      if window.window_handle() != handle {
        return;
      }
      let k = &event.keystroke;
      let m = crate::gpui_shell::keys::held(k.modifiers);
      if let Some(found) = shortcut(&k.key, m.control, m.platform, m.shift, m.alt) {
        pane.shortcut(found, window, cx);
      } else if k.key == "c" && (m.platform || m.control) && pane.lightbox.is_none() {
        // `copySendAssetToClipboard`: the hovered attachment's quoted path.
        if let Some(asset) = &pane.hovered_asset {
          cx.write_to_clipboard(ClipboardItem::new_string(shell_quote(&asset.path)));
        }
      }
    }));
  }

  /// The attachments shown over a column's terminal.
  fn column_assets(&self, column: &Column, cx: &App) -> Vec<SendAsset> {
    let pty = column.view.read(cx).pty.clone();
    let active = self.active.as_deref() == Some(column.id.as_str());
    assets_for(&self.host.send_assets(), &pty, active)
  }

  fn open_lightbox(&mut self, column_id: &str, asset_id: &str, cx: &mut Context<Self>) {
    let Some(column) = self.columns.iter().find(|c| c.id == column_id) else {
      return;
    };
    let assets = self.column_assets(column, cx);
    let Some(index) = assets.iter().position(|a| a.id == asset_id) else {
      return;
    };
    let review = matches!(column.kind, Kind::Agent { .. });
    let (host, dark, popups) = (self.host.clone(), self.dark, self.popups.clone());
    let lightbox = cx.new(|cx| Lightbox::new(host, assets, index, review, dark, popups, cx));
    let id = column_id.to_string();
    let subscription = cx.subscribe(&lightbox, move |pane, _, event: &LightboxEvent, cx| {
      pane.on_lightbox(&id, event.clone(), cx)
    });
    self.hovered_asset = None;
    self.lightbox = Some((column_id.to_string(), lightbox, subscription));
    cx.notify();
  }

  fn on_lightbox(&mut self, column_id: &str, event: LightboxEvent, cx: &mut Context<Self>) {
    match event {
      LightboxEvent::Close => {
        self.lightbox = None;
        cx.notify();
      }
      LightboxEvent::SendReview(prompt) => {
        if let Some(view) = self.view(column_id) {
          view.read(cx).send_message(&prompt);
        }
      }
      LightboxEvent::Toast(toast) => {
        super::workspace_data::WorkspaceHost::notify(&*self.host, toast.into())
      }
    }
  }

  /// Keeps the lightbox on its column's attachments; closes it once none
  /// are left, or its column is gone.
  fn sync_lightbox(&mut self, cx: &mut Context<Self>) {
    let Some((column_id, lightbox, _)) = &self.lightbox else {
      return;
    };
    let assets = self
      .columns
      .iter()
      .find(|c| &c.id == column_id)
      .map(|c| self.column_assets(c, cx))
      .unwrap_or_default();
    if assets.is_empty() {
      self.lightbox = None;
      return;
    }
    lightbox.update(cx, |l, cx| l.set_assets(assets, cx));
  }

  /// `TerminalSendPreviews`: the column's attachments over the top of its
  /// terminal, under a fade, each a thumbnail to preview, drag or dismiss.
  /// A dimmed column's thumbnails stay opaque, under a veil of the terminal's background.
  fn previews(
    &mut self,
    index: usize,
    dimmed: bool,
    cx: &mut Context<Self>,
  ) -> Option<impl IntoElement> {
    let column = &self.columns[index];
    let assets = self.column_assets(column, cx);
    if assets.is_empty() {
      return None;
    }
    let column_id = column.id.clone();
    let hovered = self.hovered_asset.as_ref().map(|a| a.id.clone());
    let bg = theme::data_color(terminal_emu::scheme(self.dark).background);
    let dark = theme::palette(true);
    let thumbs = assets.into_iter().map(|asset| {
      let id = asset.id.clone();
      let shown = hovered.as_deref() == Some(id.as_str());
      let (open_column, open_id) = (column_id.clone(), id.clone());
      let (hover_asset, dismiss_id) = (asset.clone(), id.clone());
      let (open_name, remove_name) = (
        format!("Open {}", asset.title),
        format!("Remove {}", asset.title),
      );
      let icon = send_asset_icon(&asset);
      let media = if asset.is_image() {
        div().size_full().child(
          img(std::path::PathBuf::from(&asset.path))
            .object_fit(ObjectFit::Contain)
            .size_full()
            .rounded(radius::MD),
        )
      } else {
        ui::text(div(), TextSize::Sm)
          .size_full()
          .px_1()
          .flex()
          .flex_col()
          .items_center()
          .justify_center()
          .gap_1()
          .child(ui::icon(icon, 16., dark.foreground))
          .child(
            // Clipped at the end, so the name's start shows. Hovering shows the whole name.
            self
              .tooltips
              .wrap(
                format!("terminal-send-title-{id}"),
                Side::Bottom,
                Some(TooltipContent::Text(asset.title.clone().into())),
                div()
                  .selector(SharedString::from(format!("terminal-send-name-{id}")))
                  .role(gpui::Role::Label)
                  .aria_label(asset.title.clone())
                  .max_w_full()
                  .truncate()
                  .child(asset.title.clone()),
                cx,
              )
              .max_w_full()
              .min_w_0(),
          )
      };
      let drag = SendAssetDrag {
        path: asset.path.clone(),
        title: asset.title,
      };
      div()
        .selector(SharedString::from(format!("terminal-send-preview-{id}")))
        .role(gpui::Role::Button)
        .aria_label(open_name)
        .relative()
        .flex_none()
        .w_20()
        .h_12()
        .rounded(radius::MD)
        .border_1()
        .border_color(dark.foreground.opacity(if shown { 0.4 } else { 0.15 }))
        .bg(dark.popover)
        .text_color(dark.foreground)
        .shadow_md()
        .cursor_grab()
        .on_hover(cx.listener(move |pane, hovered: &bool, _, cx| {
          let id = &hover_asset.id;
          if *hovered {
            pane.hovered_asset = Some(hover_asset.clone());
          } else if pane.hovered_asset.as_ref().is_some_and(|a| &a.id == id) {
            pane.hovered_asset = None;
          }
          cx.notify();
        }))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |pane, _, _, cx| pane.open_lightbox(&open_column, &open_id, cx)))
        .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
        .child(media)
        .when(dimmed, |d| {
          d.child(
            div()
              .absolute()
              .inset_0()
              .rounded(radius::MD)
              .bg(bg.opacity(1. - DIMMED_OPACITY)),
          )
        })
        .when(shown, |d| {
          d.child(
            div()
              .selector(SharedString::from(format!("terminal-send-dismiss-{id}")))
              .role(gpui::Role::Button)
              .aria_label(remove_name)
              .absolute()
              .top(zpx(-8.))
              .right(zpx(-8.))
              .size_5()
              .flex()
              .items_center()
              .justify_center()
              .rounded_full()
              .border_1()
              .border_color(dark.muted_foreground)
              .bg(dark.foreground)
              .opacity(0.8)
              .hover(|s| s.opacity(1.))
              .shadow_md()
              .cursor_pointer()
              .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
              .on_click(cx.listener(move |pane, _, _, cx| {
                cx.stop_propagation();
                pane.hovered_asset = None;
                pane.host.dismiss_send_asset(&dismiss_id);
                // React drops its own copy, which its views draw.
                pane.send("terminal.dismissAsset", dismiss_id.clone().into(), cx);
                cx.notify();
              }))
              .child(ui::icon(theme::ICON_X, 12., dark.background)),
          )
        })
    });
    Some(
      div()
        .selector("terminal-send-previews")
        .role(gpui::Role::Group)
        .aria_label("Attachments")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .child(
          div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .when(dimmed, |d| d.opacity(DIMMED_OPACITY))
            .child(div().flex_1().bg(linear_gradient(
              180.,
              linear_color_stop(bg, 0.),
              linear_color_stop(bg.opacity(0.85), 1.),
            )))
            .child(div().flex_1().bg(linear_gradient(
              180.,
              linear_color_stop(bg.opacity(0.85), 0.),
              linear_color_stop(bg.opacity(0.), 1.),
            ))),
        )
        .child(
          div()
            .selector(SharedString::from(format!(
              "terminal-send-previews-drop-{column_id}"
            )))
            .relative()
            .px_3()
            .pb_8()
            .occlude()
            .child(
              div()
                .id(SharedString::from(format!(
                  "terminal-send-group-{column_id}"
                )))
                .flex()
                .gap_2()
                .overflow_x_scroll()
                .pt_2()
                .pr_2()
                .children(thumbs),
            ),
        ),
    )
  }

  /// The row's width and how far it scrolls, while its columns overflow it.
  fn row_overflow(&self) -> Option<(f32, f32)> {
    let view = f32::from(self.row.get()?.size.width);
    let max = f32::from(self.row_scroll.max_offset().x);
    (view > 0. && max >= 1.).then_some((view, max))
  }

  /// A scrollbar under the row while its columns overflow it, so the ones
  /// past the edge show and can be reached.
  fn row_scrollbar(&self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
    let (view, max) = self.row_overflow()?;
    let offset = -f32::from(self.row_scroll.offset().x);
    let (left, width) = scrollbar_thumb(view, max, offset);
    let dragging = matches!(self.drag, Some(Drag::Scrollbar { .. }));
    let hover = p.muted_foreground;
    Some(
      div()
        .selector("terminal-row-scrollbar")
        .role(gpui::Role::ScrollBar)
        .aria_label("Scroll terminals")
        .absolute()
        .bottom_0()
        .left(px(left))
        .w(px(width))
        .h(zpx(SCROLLBAR))
        .rounded(radius::SM)
        .bg(if dragging { hover } else { p.border })
        .hover(move |s| s.bg(p.handle_hover()))
        .occlude()
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(move |pane, e: &MouseDownEvent, _, cx| {
            pane.drag = Some(Drag::Scrollbar {
              x: f32::from(e.position.x),
              from: offset,
            });
            cx.stop_propagation();
            cx.notify();
          }),
        ),
    )
  }

  fn min_width(&self) -> f32 {
    self
      .row
      .get()
      .map(|b| f32::from(b.size.width) * MIN_COLUMN_SHARE)
      .filter(|w| *w > 0.)
      .unwrap_or(300.)
  }

  fn on_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
    let Some(drag) = self.drag else {
      return;
    };
    if event.pressed_button != Some(MouseButton::Left) {
      self.drag = None;
      return;
    }
    let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
    match drag {
      Drag::Height { y: grabbed, from } => {
        if self.maximized {
          return;
        }
        if let Some(b) = self.container.get() {
          self.height = drag_height(from, grabbed - y, f32::from(b.size.height));
        }
      }
      Drag::Divider { left, x: from } => {
        let width = |c: &Column| {
          c.width
            .or_else(|| c.bounds.get().map(|b| f32::from(b.size.width)))
        };
        let (Some(l), Some(r)) = (
          self.columns.get(left).and_then(width),
          self.columns.get(left + 1).and_then(width),
        ) else {
          return;
        };
        let (l, r) = resize_pair(l, r, x - from, MIN_DRAGGED_WIDTH);
        self.columns[left].width = Some(l);
        self.columns[left + 1].width = Some(r);
        self.drag = Some(Drag::Divider { left, x });
      }
      Drag::Scrollbar { x: grabbed, from } => {
        let Some((view, max)) = self.row_overflow() else {
          return;
        };
        let (_, thumb) = scrollbar_thumb(view, max, from);
        let travel = view - thumb;
        let offset = (from + (x - grabbed) * max / travel.max(1.)).clamp(0., max);
        self.row_scroll.set_offset(point(px(-offset), px(0.)));
      }
    }
    cx.notify();
  }

  fn controls(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    let fg = p.foreground;
    let button = |id: &'static str, icon: &'static str, name: &'static str| {
      div()
        .selector(id)
        .role(gpui::Role::Button)
        .aria_label(name)
        .size_5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |s| s.bg(p.hover()))
        .child(ui::icon(icon, 12., fg))
    };
    let tip = |text: &'static str, keys: &'static str| {
      Some(TooltipContent::Shortcut {
        text: text.into(),
        keys: crate::gpui_shell::keys::hint(keys).into(),
      })
    };
    let mut buttons: Vec<gpui::AnyElement> = Vec::new();
    if self.collapsed {
      let b = button("terminal-expand", theme::ICON_CHEVRON_UP, "Expand").on_click(cx.listener(
        |pane, _, _, cx| {
          pane.collapsed = false;
          cx.notify();
        },
      ));
      buttons.push(
        self
          .tooltips
          .wrap("terminal-expand", Side::Top, tip("Expand", "⌘ + J"), b, cx)
          .into_any_element(),
      );
    } else {
      if let Some(environment) = &self.environment {
        let trigger = environment::trigger(
          "terminal-environment",
          environment,
          self.starting_devcontainer,
          environment::PANE_TRIGGER,
          p,
        )
        .on_click(cx.listener(|pane, _, _, cx| {
          pane.environment_menu = !pane.environment_menu;
          cx.notify();
        }));
        let menu = self.environment_menu.then(|| {
          let panel = environment::menu(
            "terminal-environment-menu",
            environment,
            self.starting_devcontainer,
            p,
            Self::set_environment,
            Self::start_devcontainer,
            cx,
          )
          .top(zpx(24.))
          .right_0()
          .dismiss_with("terminal-environment-menu", cx, |pane, cx| {
            let open = std::mem::take(&mut pane.environment_menu);
            cx.notify();
            open
          });
          deferred(panel).with_priority(1)
        });
        buttons.push(
          div()
            .relative()
            .child(trigger)
            .children(menu)
            .into_any_element(),
        );
      }
      if self.maximized {
        let b = button("terminal-restore", theme::ICON_MINIMIZE, "Restore")
          .on_click(cx.listener(|pane, _, _, cx| pane.toggle_maximize(cx)));
        buttons.push(
          self
            .tooltips
            .wrap(
              "terminal-restore",
              Side::Top,
              tip("Restore", MAXIMIZE_KEYS),
              b,
              cx,
            )
            .into_any_element(),
        );
      } else if !self.columns.is_empty() {
        let b = button("terminal-maximize", theme::ICON_MAXIMIZE, "Maximize")
          .on_click(cx.listener(|pane, _, _, cx| pane.toggle_maximize(cx)));
        buttons.push(
          self
            .tooltips
            .wrap(
              "terminal-maximize",
              Side::Top,
              tip("Maximize", MAXIMIZE_KEYS),
              b,
              cx,
            )
            .into_any_element(),
        );
      }
      let b = button("terminal-collapse", theme::ICON_CHEVRON_DOWN, "Collapse").on_click(
        cx.listener(|pane, _, _, cx| {
          pane.collapsed = true;
          pane.maximized = false;
          cx.notify();
        }),
      );
      buttons.push(
        self
          .tooltips
          .wrap(
            "terminal-collapse",
            Side::Top,
            tip("Collapse", "⌘ + J"),
            b,
            cx,
          )
          .into_any_element(),
      );
    }
    div()
      .selector("terminal-pane-controls")
      .role(gpui::Role::Toolbar)
      .aria_label("Terminal pane controls")
      .flex()
      .items_center()
      .gap_px()
      .rounded_md()
      .border_1()
      .border_color(p.border.opacity(0.8))
      .bg(p.background.opacity(0.9))
      .p_0p5()
      .shadow_sm()
      .child({
        let bounds = self.controls_bounds.clone();
        gpui::canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
          .absolute()
          .size_full()
      })
      .children(buttons)
  }

  /// "3 linked" in the header of column `id`, which lists where the session
  /// started and what it links to.
  fn linked_places(
    &self,
    id: &str,
    start: Linked,
    linked: &[Linked],
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let d = theme::palette(true);
    let count = format!("{} linked", linked.len() + 1);
    let column = id.to_string();
    // Short label (count). ast-grep-ignore: gpui-text-xs-short-label-only
    let button = ui::text(div(), TextSize::Xs)
      .selector(SharedString::from(format!("terminal-linked-{id}")))
      .role(gpui::Role::Button)
      .aria_label(count.clone())
      .rounded_sm()
      .bg(d.foreground.opacity(0.08))
      .px_1()
      .py_0p5()
      .font_family(theme::MONO_FONT)
      .font_weight(gpui::FontWeight::MEDIUM)
      .text_color(d.foreground)
      .cursor_pointer()
      .hover(|s| s.bg(p.hover()))
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      // A press outside the open list closes it, so this only opens.
      .on_click(cx.listener(move |pane, _, _, cx| {
        pane.links_open = Some(column.clone());
        cx.notify();
      }))
      .child(count);
    let list = (self.links_open.as_deref() == Some(id)).then(|| {
      let rows: Vec<_> = std::iter::once(&start)
        .chain(linked)
        .enumerate()
        .filter_map(|(i, link)| self.linked_row(format!("terminal-linked-{id}-{i}"), link, p, cx))
        .collect();
      ui::Popover::new(format!("terminal-linked-list-{id}"), p)
        .aria_label("Linked")
        .w(zpx(280.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .dismiss_with("terminal-linked", cx, |pane, cx| {
          let open = pane.links_open.take().is_some();
          if open {
            cx.notify();
          }
          open
        })
        .children(rows)
    });
    div().relative().flex_none().child(button).children(list)
  }

  /// A row of the linked list. An issue or pull request opens on the web.
  fn linked_row(
    &self,
    id: String,
    link: &Linked,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<ui::Row> {
    let row = |icon, name: String| {
      ui::Row::new(id, p)
        .density(ui::RowDensity::Compact)
        .gap_2()
        .px_2()
        .rounded_md()
        .leading(ui::icon(icon, 12., p.muted_foreground))
        .child(div().flex_1().min_w_0().truncate().child(name))
    };
    let (name, dir, home) = match link {
      Linked::Place { name, dir, home } => (name, dir, *home),
      Linked::Web(link) => {
        let link = WebLink::of(link)?;
        let row = row(link.icon, link.name)
          .role(gpui::Role::Link)
          .label(link.label)
          .on_click(cx.listener(move |pane, _, _, cx| {
            pane.links_open = None;
            cx.notify();
            // `open_url` blocks, so it runs off the main thread.
            let (host, url) = (pane.host.clone(), link.url.clone());
            cx.background_executor()
              .spawn(async move { host.open_url(&url) })
              .detach();
          }));
        return Some(row);
      }
    };
    let value = serde_json::json!({ "key": dir, "isMainRepo": home });
    let icon = if home {
      theme::ICON_HOUSE
    } else {
      theme::ICON_BRANCH
    };
    // The lines it changed.
    let loc = self.place.workspace_loc(dir).map(|loc| {
      let count = |text, tone: ui::Tone| super::workspace::loc_count(text, tone.text(p));
      div()
        .flex()
        .gap_1()
        .child(count(format!("+{}", loc.insertions), ui::Tone::DiffAdded))
        .child(count(format!("-{}", loc.deletions), ui::Tone::DiffRemoved))
    });
    let row = row(icon, name.clone())
      .role(gpui::Role::Button)
      .label(format!("Go to {name}"))
      .children(loc)
      .on_click(cx.listener(move |pane, _, _, cx| {
        pane.links_open = None;
        cx.notify();
        let react = pane.react.clone();
        let value = value.clone();
        cx.defer(move |cx| {
          react(
            ScreenAction::Field {
              field: "terminal.navigate".into(),
              value,
            },
            cx,
          )
        });
      }));
    Some(row)
  }

  fn header(&mut self, index: usize, p: &Palette, cx: &mut Context<Self>) -> Div {
    let column = &self.columns[index];
    let active = self.active.as_deref() == Some(column.id.as_str());
    // The fill eases between unfocused and focused as focus moves.
    let level = self.focus_level(&column.id);
    let fill = |off: gpui::Hsla, on: gpui::Hsla, on_resolved: gpui::Hsla| match level {
      l if l >= 1. => on,
      l if l <= 0. => off,
      l => mix(off, on_resolved, l),
    };
    let id = column.id.clone();
    // Agent headers, and a selected shell's in dark theme, sit on a dark fill, so text goes light.
    let on_dark = !matches!(column.kind, Kind::Shell { .. }) || (active && self.dark);
    let d = theme::palette(true);
    let (title_fg, icon_fg): (gpui::Hsla, gpui::Hsla) = if on_dark {
      (d.foreground, d.foreground)
    } else {
      (p.muted_foreground, p.foreground)
    };
    let place = self.place.clone();
    let label = |name: String, main: bool, key: String, react: ActionSink| {
      let tones = if on_dark { &d } else { p };
      let changes = (key.clone(), react.clone());
      let loc = place.workspace_loc(&key).map(|loc| {
        let (key, react) = changes;
        div()
          .selector(SharedString::from(format!("terminal-workspace-loc-{id}")))
          .role(gpui::Role::Button)
          .aria_label("Open changes")
          .flex()
          .flex_none()
          .gap_1()
          .rounded_sm()
          .cursor_pointer()
          .hover(|s| s.underline())
          .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
          .on_click(move |_, _, cx| {
            cx.stop_propagation();
            react(
              ScreenAction::Field {
                field: "terminal.navigate".into(),
                value: serde_json::json!({ "key": key, "isMainRepo": main, "tab": "changes" }),
              },
              cx,
            )
          })
          .child(super::workspace::loc_count(
            format!("+{}", loc.insertions),
            ui::Tone::DiffAdded.text(tones),
          ))
          .child(super::workspace::loc_count(
            format!("-{}", loc.deletions),
            ui::Tone::DiffRemoved.text(tones),
          ))
      });
      // Short label (workspace label). ast-grep-ignore: gpui-text-xs-short-label-only
      ui::text(div(), TextSize::Xs)
        .selector(SharedString::from(format!("terminal-workspace-label-{id}")))
        .role(gpui::Role::Button)
        .aria_label(format!("Go to {name}"))
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap_2()
        .rounded_sm()
        .bg(if on_dark {
          d.foreground.opacity(0.08)
        } else {
          p.muted.opacity(0.6)
        })
        .px_1()
        .py_0p5()
        .font_family(theme::MONO_FONT)
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(title_fg)
        .cursor_pointer()
        .hover(|s| s.bg(p.hover()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
          react(
            ScreenAction::Field {
              field: "terminal.navigate".into(),
              value: serde_json::json!({ "key": key, "isMainRepo": main }),
            },
            cx,
          )
        })
        .child(div().min_w_0().truncate().child(name))
        .children(loc)
    };
    let close_id = column.id.clone();
    let close = div()
      .selector(SharedString::from(format!("terminal-close-{}", column.id)))
      .role(gpui::Role::Button)
      .aria_label("Close terminal")
      .flex()
      .items_center()
      .justify_center()
      .rounded_sm()
      .cursor_pointer()
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .on_click(cx.listener(move |pane, _, window, cx| pane.close(&close_id, window, cx)));
    let base = ui::text(div(), TextSize::Sm)
      .h(zpx(HEADER_HEIGHT))
      .min_h(zpx(HEADER_HEIGHT))
      .px_2()
      .flex()
      .items_center()
      .justify_between()
      .gap_2()
      .border_b_1()
      .border_r_1()
      .border_color(p.border);
    match &column.kind {
      Kind::Agent {
        name,
        workspace_path,
        workspace_name,
        repo_path,
        agent,
        link,
        linked,
        ..
      } => {
        let key = workspace_path.clone().unwrap_or_else(|| repo_path.clone());
        let link = link.clone().map(|url| {
          let host = self.host.clone();
          let open = url.clone();
          // Short label (link label). ast-grep-ignore: gpui-text-xs-short-label-only
          ui::text(div(), TextSize::Xs)
            .selector(SharedString::from(format!(
              "terminal-link-label-{}",
              column.id
            )))
            .role(gpui::Role::Link)
            .aria_label(url.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .rounded_sm()
            .bg(d.foreground.opacity(0.08))
            .px_1()
            .py_0p5()
            .font_family(theme::MONO_FONT)
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(d.foreground)
            .cursor_pointer()
            .hover(|s| s.bg(p.hover()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
              // `open_url` blocks, so it runs off the main thread.
              let (host, open) = (host.clone(), open.clone());
              cx.background_executor()
                .spawn(async move { host.open_url(&open) })
                .detach();
            })
            .child(ui::icon(theme::ICON_GITHUB, 12., d.foreground))
            .child(link_label(&url))
        });
        let waiting = self
          .host
          .agent_msg_waiting(&column.view.read(cx).pty)
          .filter(|waiting| waiting.count > 0);
        let label_name = self
          .place
          .workspace_label(&key)
          .or_else(|| workspace_name.clone())
          .unwrap_or_else(|| self.home_branch());
        // One place is a label that goes there; more are a count that lists them.
        let places = if linked.is_empty() {
          let short = is_short(&label_name);
          self
            .tooltips
            .wrap(
              format!("terminal-workspace-label-tip-{}", column.id),
              Side::Top,
              Some(TooltipContent::Text(label_name.clone().into())),
              label(
                label_name,
                workspace_path.is_none(),
                key,
                self.react.clone(),
              ),
              cx,
            )
            .min_w_0()
            .flex()
            .overflow_hidden()
            .when(short, |d| d.flex_none())
            .into_any_element()
        } else {
          let start = Linked::Place {
            name: label_name,
            dir: key,
            home: workspace_path.is_none(),
          };
          self
            .linked_places(&column.id, start, linked, p, cx)
            .into_any_element()
        };
        let view = column.view.clone();
        let search = div()
          .selector(SharedString::from(format!("terminal-search-{}", column.id)))
          .role(gpui::Role::Button)
          .aria_label("Search terminal")
          .h_6()
          .px_2()
          .flex()
          .items_center()
          .rounded_md()
          .cursor_pointer()
          .hover(|s| s.bg(p.hover()))
          .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
          .on_click(cx.listener(move |_, _, _, cx| view.update(cx, |v, cx| v.open_search(cx))))
          .child(ui::icon(theme::ICON_SEARCH, 16., d.foreground));
        let search = self.tooltips.wrap(
          format!("terminal-search-tip-{}", column.id),
          Side::Top,
          Some(TooltipContent::Text(
            crate::gpui_shell::keys::hint("Search (⌘ + F)").into(),
          )),
          search,
          cx,
        );
        let close = self.tooltips.wrap(
          format!("terminal-close-tip-{}", column.id),
          Side::Top,
          Some(TooltipContent::Shortcut {
            text: "Close".into(),
            keys: crate::gpui_shell::keys::hint("⌘ + W").into(),
          }),
          close
            .h_6()
            .px_2()
            .rounded_md()
            .hover(|s| s.bg(p.hover()))
            .child(ui::icon(theme::ICON_X, 16., d.foreground)),
          cx,
        );
        base
          .bg({
            let on = theme::data_color(terminal_emu::DARK.background).blend(p.primary.opacity(0.4));
            fill(d.accent, on, on)
          })
          .child(
            div()
              .flex()
              .items_center()
              .gap_1p5()
              .flex_1()
              .min_w_0()
              .overflow_hidden()
              .child(ui::icon(agent_icon(agent), 16., d.foreground))
              .child(self.title(&column.id, name.clone(), d.foreground, cx))
              .child(places)
              .children(link),
          )
          .child(
            div()
              .flex()
              .flex_shrink_0()
              .items_center()
              .gap_1()
              .children(waiting.map(|waiting| {
                let count = waiting.count;
                div()
                  .selector("terminal-msg-badge")
                  .role(gpui::Role::Status)
                  .aria_label(if count == 1 {
                    "1 message waiting".to_string()
                  } else {
                    format!("{count} messages waiting")
                  })
                  .child(ui::Count::new(waiting.count, &d))
              }))
              .child(search)
              .child(close),
          )
      }
      Kind::Remote { target } => {
        let view = column.view.clone();
        let (ended, stopping) = {
          let state = &view.read(cx).remote;
          (state.ended, state.stopping)
        };
        let muted = p.muted_foreground;
        let stop = ui::text(
          ui::Button::new("remote-terminal-stop", p)
            .variant(ui::Variant::Ghost)
            .size(ui::Size::Xs)
            .disabled(stopping)
            .h_6()
            .px_2(),
          // Short label (button label). ast-grep-ignore: gpui-text-xs-short-label-only
          TextSize::Xs,
        )
        .label("Stop")
        .on_click({
          let view = view;
          move |_, _, cx| view.update(cx, |v, cx| v.stop(cx))
        });
        let detach_id = column.id.clone();
        let detach = ui::Button::new("remote-terminal-detach", p)
          .aria_label("Detach")
          .variant(ui::Variant::Ghost)
          .size(ui::Size::IconXs)
          .icon(theme::ICON_X, 14.)
          .on_click(cx.listener(move |pane, _, window, cx| pane.close(&detach_id, window, cx)));
        let detach = self.tooltips.wrap(
          format!("remote-terminal-detach-tip-{}", column.id),
          Side::Bottom,
          Some(TooltipContent::Text(
            "Detach (the session keeps running)".into(),
          )),
          div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(detach),
          cx,
        );
        // Wrapped so the active column's selector does not replace this one.
        div().flex_shrink_0().child(
          ui::text(div(), TextSize::Sm)
            .selector("remote-terminal-header")
            .role(gpui::Role::Group)
            .aria_label(format!("{} session", target.endpoint.hostname))
            .h(zpx(REMOTE_HEADER_HEIGHT))
            .min_h(zpx(REMOTE_HEADER_HEIGHT))
            .flex_shrink_0()
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_r_1()
            .border_color(p.border)
            .bg(p.background)
            .child(
              div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(muted)
                .child(ui::icon(theme::ICON_TERMINAL_SQUARE, 14., muted).flex_shrink_0())
                .child(
                  div()
                    .flex_shrink_0()
                    .child(format!("{} ·", target.endpoint.hostname)),
                )
                .child(self.title(&column.id, column_title(&column.kind), muted, cx))
                .children(ended.map(|status| {
                  let text = match status {
                    Some(code) => format!("(session ended, exit {code})"),
                    None => "(session ended)".into(),
                  };
                  // Short label (status label). ast-grep-ignore: gpui-text-xs-short-label-only
                  ui::text(div(), TextSize::Xs)
                    .selector("remote-terminal-ended")
                    .role(gpui::Role::Status)
                    .aria_label(text.clone())
                    .text_color(ui::Tone::Warning.text(p))
                    .child(text)
                })),
            )
            .child(
              div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                  div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(stop),
                )
                .child(detach),
            ),
        )
      }
      Kind::Shell { dir, .. } => {
        let (name, main) = self.label(dir);
        let short = is_short(&name);
        let close = self.tooltips.wrap(
          format!("terminal-close-tip-{}", column.id),
          Side::Top,
          Some(TooltipContent::Shortcut {
            text: "Close".into(),
            keys: crate::gpui_shell::keys::hint("⌘ + W").into(),
          }),
          close
            .size_4()
            .opacity(if on_dark { 0.85 } else { 0.6 })
            .hover(|s| s.opacity(1.))
            .child(ui::icon(theme::ICON_X, 12., icon_fg)),
          cx,
        );
        base
          .bg(fill(
            p.background,
            p.primary.opacity(0.2),
            p.background.blend(p.primary.opacity(0.2)),
          ))
          .child(
            div()
              .flex()
              .items_center()
              .gap_1p5()
              .min_w_0()
              .child(ui::icon(theme::ICON_TERMINAL, 12., title_fg))
              .child(self.title(&column.id, column_title(&column.kind), title_fg, cx))
              .child(
                self
                  .tooltips
                  .wrap(
                    format!("terminal-workspace-label-tip-{}", column.id),
                    Side::Top,
                    Some(TooltipContent::Text(name.clone().into())),
                    label(name, main, dir.clone(), self.react.clone()),
                    cx,
                  )
                  .min_w_0()
                  .flex()
                  .overflow_hidden()
                  .when(short, |d| d.flex_none()),
              ),
          )
          .child(close)
      }
    }
  }

  fn column(&mut self, index: usize, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    // A new terminal widens from nothing as its header and body fade and slide in from the right.
    let enter = self.columns[index].enter_progress();
    let slide = enter.map(|t| ENTER_SLIDE * (1. - t));
    let header = self.header(index, p, cx);
    let remote = matches!(self.columns[index].kind, Kind::Remote { .. });
    let column = &self.columns[index];
    let min = column
      .width
      .map_or_else(|| self.min_width(), |_| MIN_DRAGGED_WIDTH);
    let (id, view, bounds) = (
      column.id.clone(),
      column.view.clone(),
      column.bounds.clone(),
    );
    let active = self.active.as_deref() == Some(id.as_str());
    // Every workspace's terminals show, and other workspaces' dim until hovered or focused.
    let current = self.column_key(column) == self.place.working_directory;
    let dimmed = !current && !active && self.hovered_column.as_deref() != Some(id.as_str());
    // Another workspace's terminal brightens as it takes focus and dims as it gives it up.
    let level = self.focus_level(&id);
    let dim = if !current && self.hovered_column.as_deref() != Some(id.as_str()) {
      DIMMED_OPACITY + (1. - DIMMED_OPACITY) * level
    } else {
      1.
    };
    let state = format!(
      "terminal-{}-{}",
      if current {
        "current"
      } else if dimmed {
        "dimmed"
      } else {
        "other"
      },
      if id.starts_with("agent-") {
        "agent"
      } else {
        "shell"
      }
    );
    let previews = if remote {
      None
    } else {
      self.previews(index, dimmed, cx)
    };
    let column = &self.columns[index];
    let hover_id = id.clone();
    let hover_dir = self.column_key(column);
    let focus_id = id.clone();
    let double_id = id.clone();
    let name = match &column.kind {
      Kind::Agent { .. } | Kind::Shell { .. } => format!("{} terminal", column_title(&column.kind)),
      Kind::Remote { .. } => "Remote terminal".into(),
    };
    div()
      .selector(SharedString::from(format!("terminal-column-{id}")))
      .role(gpui::Role::Group)
      .aria_label(name)
      .aria_selected(active)
      .aria_value(if current {
        "This workspace's terminal"
      } else if dimmed {
        "Another workspace's terminal, dimmed"
      } else {
        "Another workspace's terminal"
      })
      .flex()
      .flex_col()
      .min_h_0()
      .overflow_hidden()
      .flex_shrink_0()
      .when_some(column.width, |d, w| d.w(zpx(w)))
      .when(column.width.is_none(), |d| d.flex_1())
      // Its share of the row grows from nothing, so the divider beside it glides over.
      .when_some(enter, |mut d, t| {
        if column.width.is_none() {
          d.style().flex_grow = Some(t);
        }
        d.min_w(zpx(min * t)).opacity(t)
      })
      .when(enter.is_none(), |d| d.min_w(zpx(min)))
      .relative()
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |pane, e: &MouseDownEvent, _, cx| {
          pane.activate(&focus_id, cx);
          if e.click_count == 2 {
            pane.scroll_fully_into_view(&double_id, cx);
          }
        }),
      )
      .child(
        gpui::canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
          .absolute()
          .size_full(),
      )
      .on_hover(cx.listener(move |pane, hovered: &bool, _, cx| {
        // A drag step lands in a column before the divider catches up; hovering would cost a frame per step.
        if pane.drag.is_some() {
          return;
        }
        let id = Some(hover_id.clone());
        if *hovered {
          pane.hovered_column = id;
          sidebar::set_hovered_terminal(Some(hover_dir.clone()), cx);
        } else if pane.hovered_column == id {
          pane.hovered_column = None;
          sidebar::set_hovered_terminal(None, cx);
        }
        cx.notify();
      }))
      .child(
        header
          .when(dim < 1., |d| d.opacity(dim))
          .when_some(slide, |d, x| d.relative().left(zpx(x)))
          .when(active, |d| {
            d.debug_selector(|| "terminal-column-active".into())
          }),
      )
      .child({
        let (on_asset, on_files) = (view.clone(), view.clone());
        let bg = theme::data_color(terminal_emu::scheme(self.dark).background);
        // Dimmed per layer, not here: a whole-element fade would make the thumbnails see-through.
        div()
          .selector(state)
          .relative()
          .when_some(slide, |d, x| d.left(zpx(x)))
          .flex_1()
          .min_h_0()
          .border_r_1()
          .border_color(p.border.opacity(dim))
          .bg(bg.opacity(dim))
          .on_drop(move |drag: &SendAssetDrag, _, cx| {
            on_asset.update(cx, |view, cx| view.insert(&shell_quote(&drag.path), cx));
          })
          .on_drop(move |paths: &ExternalPaths, _, cx| {
            let text: Vec<String> = paths
              .paths()
              .iter()
              .map(|p| shell_quote(&p.to_string_lossy()))
              .collect();
            if !text.is_empty() {
              on_files.update(cx, |view, cx| view.insert(&text.join(" "), cx));
            }
          })
          // Measured before the view draws: a resized view would otherwise fit its grid a frame late.
          .child({
            let bounds = view.read(cx).bounds.clone();
            gpui::canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
              .absolute()
              .inset_0()
          })
          // Its redraws (output, the blink) leave other terminals' drawing untouched.
          .child(
            div()
              .size_full()
              .when(dim < 1., |d| d.opacity(dim))
              .child(view.cached(gpui::StyleRefinement::default().size_full())),
          )
          .children(previews)
          // Lights up while files or an attachment hover it. A remote session takes no drops.
          .when(!remote, |d| {
            d.child(
              div()
                .selector(SharedString::from(format!("terminal-drop-target-{id}")))
                .absolute()
                .inset_0()
                .border_2()
                .border_color(p.primary)
                .bg(p.primary.opacity(0.1))
                .invisible()
                .drag_over::<ExternalPaths>(|s, _, _, _| s.visible())
                .drag_over::<SendAssetDrag>(|s, _, _, _| s.visible()),
            )
          })
      })
      // `ring-1 ring-inset ring-primary/40` on the active remote session.
      .when(remote && active, |d| {
        d.relative().child(
          div()
            .absolute()
            .inset_0()
            .border_1()
            .border_color(p.primary.opacity(0.4)),
        )
      })
  }
}

/// A `treq send` attachment being dragged onto a terminal
/// (`setSendAssetDragData`).
#[derive(Clone)]
struct SendAssetDrag {
  path: String,
  title: String,
}

/// A text attachment card's file-type icon: Markdown has its own.
pub(super) fn send_asset_icon(asset: &SendAsset) -> &'static str {
  if super::terminal_send::renders_markdown(asset) {
    theme::ICON_FILE_MARKDOWN
  } else {
    theme::ICON_FILE_TEXT
  }
}

impl Render for SendAssetDrag {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    let d = theme::palette(true);
    ui::text(div(), TextSize::Sm)
      .px_2()
      .py_1()
      .rounded(radius::MD)
      .border_1()
      .border_color(d.foreground.opacity(0.4))
      .bg(d.popover)
      .text_color(d.foreground)
      .shadow_md()
      .child(self.title.clone())
  }
}

/// Part of a cell: x, y, width and height as fractions of the cell.
pub type CellPart = (f32, f32, f32, f32);

/// A block element (U+2580 to U+259F) as xterm draws it, filling its cell
/// edge to edge instead of drawing the font's glyph: the parts of the cell
/// it fills (x, y, width, height, as fractions of the cell) and how opaque
/// they are (the shades).
pub fn block(c: char) -> Option<(Vec<CellPart>, f32)> {
  const UL: CellPart = (0., 0., 0.5, 0.5);
  const UR: CellPart = (0.5, 0., 0.5, 0.5);
  const LL: CellPart = (0., 0.5, 0.5, 0.5);
  const LR: CellPart = (0.5, 0.5, 0.5, 0.5);
  let full = (0., 0., 1., 1.);
  let code = c as u32;
  let rects = match code {
    0x2580 => vec![(0., 0., 1., 0.5)],
    0x2581..=0x2587 => {
      let part = (code - 0x2580) as f32 / 8.;
      vec![(0., 1. - part, 1., part)]
    }
    0x2588 => vec![full],
    0x2589..=0x258f => vec![(0., 0., (0x2590 - code) as f32 / 8., 1.)],
    0x2590 => vec![(0.5, 0., 0.5, 1.)],
    0x2591..=0x2593 => return Some((vec![full], (code - 0x2590) as f32 / 4.)),
    0x2594 => vec![(0., 0., 1., 0.125)],
    0x2595 => vec![(0.875, 0., 0.125, 1.)],
    0x2596 => vec![LL],
    0x2597 => vec![LR],
    0x2598 => vec![UL],
    0x2599 => vec![UL, LL, LR],
    0x259a => vec![UL, LR],
    0x259b => vec![UL, UR, LL],
    0x259c => vec![UL, UR, LR],
    0x259d => vec![UR],
    0x259e => vec![UR, LL],
    0x259f => vec![UR, LL, LR],
    _ => return None,
  };
  Some((rects, 1.))
}

/// A shade (`░▒▓`) as xterm's custom glyphs draw it: a 2x2 pattern of
/// device pixels repeated over the cell, a quarter, half or three quarters
/// of them lit.
fn paint_shade(
  origin: gpui::Point<Pixels>,
  (cell, height): (f32, f32),
  alpha: f32,
  color: gpui::Hsla,
  window: &mut Window,
) {
  let pattern: [[bool; 2]; 2] = if alpha <= 0.25 {
    [[true, false], [false, false]]
  } else if alpha <= 0.5 {
    [[true, false], [false, true]]
  } else {
    [[false, true], [true, true]]
  };
  let dot = 1. / window.scale_factor();
  let (cols, rows) = ((cell / dot) as usize, (height / dot) as usize);
  for row in 0..rows {
    for col in 0..cols {
      if pattern[row % 2][col % 2] {
        window.paint_quad(gpui::fill(
          Bounds::new(
            point(
              origin.x + px(col as f32 * dot),
              origin.y + px(row as f32 * dot),
            ),
            gpui::size(px(dot), px(dot)),
          ),
          color,
        ));
      }
    }
  }
}

/// Paints one run of cells, each glyph at the start of its cell, as
/// xterm's renderer does when the font's advance is not a whole pixel.
fn paint_run(
  run: &terminal_emu::Run,
  origin: gpui::Point<Pixels>,
  (cell, height, advance): (f32, f32, f32),
  font_size: Pixels,
  window: &mut Window,
  cx: &mut App,
) {
  let color = theme::data_color(run.fg);
  // Block elements fill their cells; the font draws the rest.
  let mut text = String::with_capacity(run.text.len());
  for (index, c) in run.text.chars().enumerate() {
    match block(c) {
      Some((_, alpha)) if alpha < 1. => {
        let cell_origin = point(origin.x + px(index as f32 * cell), origin.y);
        paint_shade(cell_origin, (cell, height), alpha, color, window);
        text.push(' ');
      }
      Some((rects, _)) => {
        for (x, y, w, h) in rects {
          let origin = point(
            origin.x + px((index as f32 + x) * cell),
            origin.y + px(y * height),
          );
          window.paint_quad(gpui::fill(
            Bounds::new(origin, gpui::size(px(w * cell), px(h * height))),
            color,
          ));
        }
        text.push(' ');
      }
      None => text.push(c),
    }
  }
  if text.trim().is_empty() && !run.underline && !run.strike {
    return;
  }
  let mut font = gpui::font(theme::MONO_FONT);
  if run.bold {
    font.weight = gpui::FontWeight::BOLD;
  }
  if run.italic {
    font.style = gpui::FontStyle::Italic;
  }
  let text_run = gpui::TextRun {
    len: text.len(),
    font,
    color,
    background_color: None,
    underline: run.underline.then_some(gpui::UnderlineStyle {
      thickness: px(1.),
      color: Some(color),
      wavy: false,
    }),
    strikethrough: run.strike.then_some(gpui::StrikethroughStyle {
      thickness: px(1.),
      color: Some(color),
    }),
  };
  let mut line = window
    .text_system()
    .shape_line(text.into(), font_size, &[text_run], None);
  if (advance - cell).abs() > f32::EPSILON {
    let layout: &gpui::LineLayout = &line;
    let snapped = gpui::LineLayout {
      font_size: layout.font_size,
      width: px(run.cells as f32 * cell),
      ascent: layout.ascent,
      descent: layout.descent,
      runs: layout
        .runs
        .iter()
        .map(|shaped| gpui::ShapedRun {
          font_id: shaped.font_id,
          glyphs: shaped
            .glyphs
            .iter()
            .map(|glyph| gpui::ShapedGlyph {
              position: point(
                px(cell_x(f32::from(glyph.position.x), advance, cell)),
                glyph.position.y,
              ),
              ..glyph.clone()
            })
            .collect(),
        })
        .collect(),
      len: layout.len,
    };
    *line = Arc::new(snapped);
  }
  line
    .paint(origin, px(height), gpui::TextAlign::Left, None, window, cx)
    .best_effort();
}

/// A session link's chip text: `#N` for a GitHub pull request, else the
/// URL's host.
pub(super) fn link_label(url: &str) -> String {
  match url.split_once("/pull/") {
    Some((_, rest)) => format!("#{}", rest.split(['/', '?', '#']).next().unwrap_or(rest)),
    None => url
      .split("://")
      .nth(1)
      .and_then(|rest| rest.split('/').next())
      .unwrap_or(url)
      .to_string(),
  }
}

/// What `session` of `repo` links to besides where it started; a deleted
/// workspace is left out.
fn linked(
  host: &dyn terminal_data::TerminalHost,
  repo: &str,
  session: &crate::local_db::Session,
) -> Vec<Linked> {
  let links = session.linked(repo).into_iter().skip(1);
  links
    .filter_map(|link| match link.as_place() {
      None => Some(Linked::Web(link)),
      Some((repo, None)) => Some(Linked::Place {
        name: repo.rsplit('/').next()?.to_string(),
        dir: repo.to_string(),
        home: true,
      }),
      Some((repo, Some(id))) => {
        let workspaces = super::code_data::CodeHost::workspaces(host, repo).ok()?;
        let workspace = workspaces.into_iter().find(|w| w.id == id && !w.archived)?;
        Some(Linked::Place {
          name: super::display_title(&workspace),
          dir: super::merge::full_path(&workspace),
          home: false,
        })
      }
    })
    .collect()
}

/// The session's column and what its terminal starts, read from the
/// session tables of the repository `main` and its supporting ones.
fn agent_session(
  host: &dyn terminal_data::TerminalHost,
  main: &str,
  route_pending: &[Pending],
  pane_id: i64,
) -> Option<(Kind, String, Start)> {
  let mut repos = vec![main.to_string()];
  repos.extend(host.supporting_repos(main));
  for repo in repos {
    let sessions = host.sessions(&repo).unwrap_or_default();
    let Some(session) = sessions
      .into_iter()
      .find(|s| terminal_data::pane_session_id(&repo, main, s.id) == pane_id)
    else {
      continue;
    };
    // The session's start state: the backend's for a session it started, else React's.
    let pending = host.pending_session(pane_id).or_else(|| {
      route_pending
        .iter()
        .find(|p| p.session_id == pane_id)
        .map(Pending::start)
    });
    let pending = pending.as_ref();
    let workspace = session.workspace_id.and_then(|id| {
      super::code_data::CodeHost::workspaces(host, &repo)
        .ok()?
        .into_iter()
        .find(|w| w.id == id)
    });
    let workspace_path = pending
      .and_then(|p| p.workspace_path.clone())
      .or_else(|| workspace.as_ref().map(super::merge::full_path));
    let workspace_name = workspace.map(|w| w.branch_name);
    let agent = pending
      .and_then(|p| p.agent.clone())
      .unwrap_or_else(|| default_agent(host, &repo));
    let pty = terminal_data::agent_pty_id(&repo, session.id);
    let (profile, mode) = agent_profile_mode(
      host,
      &repo,
      &agent,
      pending.and_then(|p| p.profile.as_deref()),
    );
    let start = AgentStart {
      agent: agent.clone(),
      repo_path: repo.clone(),
      workspace_path: workspace_path.clone(),
      session_id: session.id,
      pending_prompt: pending.and_then(|p| p.pending_prompt.clone()),
      // A mode's permission mode wins over the request's.
      permission_mode: mode
        .as_ref()
        .and_then(|m| m.permission_mode.clone())
        .or_else(|| pending.and_then(|p| p.permission_mode.clone())),
      profile,
      mode,
      review: pending.is_some_and(|p| p.review),
    };
    let linked = linked(host, &repo, &session);
    let kind = Kind::Agent {
      pane_id,
      session_id: session.id,
      name: session.name.clone(),
      repo_path: repo,
      workspace_path,
      workspace_name: workspace_name.clone(),
      agent,
      link: session.link_url.clone(),
      linked,
    };
    return Some((
      kind,
      pty,
      Start::Agent {
        start,
        name: session.name,
        workspace_id: session.workspace_id,
        working_dir: pending.and_then(|p| p.workspace_path.clone()),
        workspace_name,
      },
    ));
  }
  None
}

/// Whether header text is short enough to stay whole while longer text beside it truncates.
fn is_short(text: &str) -> bool {
  text.chars().count() <= 16
}

/// What a column's header calls it: the agent session's name, a shell's
/// or a remote session's given name, else "Shell" or the session's label.
fn column_title(kind: &Kind) -> String {
  match kind {
    Kind::Agent { name, .. } => name.clone(),
    Kind::Shell { title, .. } => title.clone().unwrap_or_else(|| "Shell".into()),
    Kind::Remote { target } => target.title.clone().unwrap_or_else(|| target.label.clone()),
  }
}

fn default_agent(host: &dyn terminal_data::TerminalHost, repo: &str) -> String {
  let key = vec!["default_agent".to_string()];
  let read = |v: Result<super::settings_data::Values, String>| {
    v.ok()
      .and_then(|v| v.get("default_agent").cloned().flatten())
      .filter(|v| !v.is_empty())
  };
  read(host.repo_settings(repo, &key))
    .or_else(|| read(host.settings(&key)))
    .unwrap_or_else(|| "claude".into())
}

/// The session's profile and mode from `chosen` (`profile` or `profile/mode`), else the defaults.
fn agent_profile_mode(
  host: &dyn terminal_data::TerminalHost,
  repo: &str,
  agent: &str,
  chosen: Option<&str>,
) -> (
  Option<crate::core::agent_profiles::AgentProfile>,
  Option<crate::core::agent_modes::Mode>,
) {
  use crate::core::agent_modes;
  let read = |v: Result<super::settings_data::Values, String>, key: &str| {
    v.ok().and_then(|v| v.get(key).cloned().flatten())
  };
  let app = |key: &str| read(host.settings(&[key.to_string()]), key);
  let (chosen_profile, chosen_mode) = match chosen.map(agent_modes::split_target) {
    Some((profile, mode)) => (Some(profile), mode),
    None => (None, None),
  };
  let profile = crate::core::agent_profiles::session_profile(
    app,
    |key| read(host.repo_settings(repo, &[key.to_string()]), key),
    agent,
    chosen_profile,
  );
  let mode = profile.as_ref().and_then(|p| {
    let modes = agent_modes::parse(app(agent_modes::MODES_SETTING).as_deref());
    let chosen = chosen_mode.filter(|_| chosen_profile == Some(p.name.as_str()));
    agent_modes::resolve(&modes, agent, &p.name, chosen)
  });
  (profile, mode)
}

/// The emulator's name for a mouse button xterm reports.
fn mouse_button(button: MouseButton) -> Option<terminal_emu::Button> {
  match button {
    MouseButton::Left => Some(terminal_emu::Button::Left),
    MouseButton::Middle => Some(terminal_emu::Button::Middle),
    MouseButton::Right => Some(terminal_emu::Button::Right),
    _ => None,
  }
}

fn agent_icon(agent: &str) -> &'static str {
  match agent {
    "codex" => theme::ICON_AGENT_CODEX,
    "cursor" => theme::ICON_AGENT_CURSOR,
    "copilot" => theme::ICON_AGENT_COPILOT,
    _ => theme::ICON_AGENT_CLAUDE,
  }
}

impl Render for TerminalPane {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.watch_keys(window, cx);
    if self._msg_watch.is_none() && !self.columns.is_empty() {
      self._msg_watch = Some(watch_messages(self.host.clone(), cx));
    }
    self.adopt(cx);
    if let Some(route) = self.incoming.take() {
      self.apply_route(route, window, cx);
    }
    if let Some(column) = self.focus_next.take() {
      self.focus_column(&column, window, cx);
    }
    for command in std::mem::take(&mut self.later) {
      self.run(&command, window, cx);
    }
    for (id, event) in std::mem::take(&mut self.events) {
      self.on_term_event(&id, event, window, cx);
    }
    self.tooltips.sync(cx);
    self.sync_lightbox(cx);
    self.load_environment(cx);
    let p = theme::palette(self.dark);
    // Without terminals the pane, chip included, takes no room.
    if self.columns.is_empty() {
      return div().into_any_element();
    }
    if self.collapsed {
      return div()
        .selector("workspace-terminal-pane")
        .role(gpui::Role::Region)
        .aria_label("Terminal pane")
        .flex()
        .justify_end()
        .m_1p5()
        .child(self.controls(&p, cx))
        .into_any_element();
    }
    if let Some(id) = self.reveal.take() {
      // Columns and dividers alternate in the row.
      if let Some(index) = self.columns.iter().position(|c| c.id == id) {
        self.row_scroll.scroll_to_item(index * 2);
        // A new column widens from nothing: the row follows it until it is whole.
        if self.columns[index].enter_progress().is_some() {
          self.reveal = Some(id);
        }
      }
    }
    let mut row: Vec<gpui::AnyElement> = Vec::new();
    for index in 0..self.columns.len() {
      if index > 0 {
        let left = index - 1;
        row.push(
          div()
            .id(SharedString::from(format!("terminal-divider-{index}")))
            .relative()
            .w_1()
            .h_full()
            .flex_shrink_0()
            .bg(
              if matches!(self.drag, Some(Drag::Divider { left: l, .. }) if l == left) {
                p.primary
              } else {
                p.border
              },
            )
            .hover(|s| s.bg(p.handle_hover()))
            .child(
              div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(zpx(-4.))
                .w_3()
                .cursor_ew_resize()
                .on_mouse_down(
                  MouseButton::Left,
                  cx.listener(move |pane, e: &MouseDownEvent, _, cx| {
                    pane.drag = Some(Drag::Divider {
                      left,
                      x: f32::from(e.position.x),
                    });
                    cx.stop_propagation();
                    cx.notify();
                  }),
                ),
            )
            .into_any_element(),
        );
      }
      row.push(self.column(index, &p, cx).into_any_element());
    }
    let row_bounds = self.row.clone();
    let row_scroll = self.row_scroll.clone();
    let measured_scroll = self.row_scroll.clone();
    let scrollbar = self.row_scrollbar(&p, cx);
    let controls = self.controls(&p, cx);
    let maximized = self.maximized;
    // `height%` of the workspace view, as React sizes the pane, with the divider above it.
    let view_height = self.container.get().map(|b| f32::from(b.size.height));
    div()
      .flex()
      .flex_col()
      .flex_shrink_0()
      .when(maximized, |d| d.flex_1().min_h_0())
      .when(!maximized, |d| match view_height {
        Some(view) => d.h(zpx(
          view * self.height.min(HEIGHT_MAX) / 100. + DIVIDER_HEIGHT,
        )),
        None => d.h(relative(self.height / 100.)),
      })
      // `activePtySessionId` clears on a click outside the pane.
      .on_mouse_down_out(cx.listener(|pane, e: &MouseDownEvent, _, cx| {
        // The controls sit above the pane's edge, but are part of it.
        let on_controls = pane
          .controls_bounds
          .get()
          .is_some_and(|b| b.contains(&e.position));
        if !on_controls && pane.active.take().is_some() {
          cx.notify();
        }
      }))
      // A drag follows the mouse anywhere in the window, as React's document listeners do.
      .when(self.drag.is_some(), |d| {
        let pane = cx.entity().downgrade();
        d.child(
          gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
              let (moved, released) = (pane.clone(), pane);
              window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                  moved
                    .update(cx, |pane, cx| pane.on_drag(e, cx))
                    .ignore_closed();
                }
              });
              window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                  released
                    .update(cx, |pane, cx| {
                      pane.drag = None;
                      cx.notify();
                    })
                    .ignore_closed();
                }
              });
            },
          )
          .absolute()
          .size_0(),
        )
      })
      .when(!maximized, |d| {
        d.child(
          div()
            .relative()
            .h_1()
            .flex_shrink_0()
            .bg(if matches!(self.drag, Some(Drag::Height { .. })) {
              p.primary
            } else {
              p.border
            })
            .hover(|s| s.bg(p.handle_hover()))
            .child(
              div()
                .selector("terminal-height-divider")
                .absolute()
                .left_0()
                .right_0()
                .top(zpx(-4.))
                .h_3()
                .cursor_ns_resize()
                .on_mouse_down(
                  MouseButton::Left,
                  cx.listener(|pane, e: &MouseDownEvent, _, cx| {
                    pane.drag = Some(Drag::Height {
                      y: f32::from(e.position.y),
                      from: pane.height.min(HEIGHT_MAX),
                    });
                    cx.stop_propagation();
                    cx.notify();
                  }),
                ),
            ),
        )
      })
      .child(
        div()
          .selector("workspace-terminal-pane")
          .role(gpui::Role::Region)
          .aria_label("Terminal pane")
          .relative()
          .flex_1()
          .min_h_0()
          .flex()
          .flex_col()
          .border_t_1()
          .border_color(p.border)
          .bg(p.background)
          .child(
            div()
              .selector("terminal-scroll-container")
              .role(gpui::Role::Group)
              .aria_label("Terminals")
              .flex_1()
              .min_h_0()
              .flex()
              .overflow_x_scroll()
              .track_scroll(&self.row_scroll)
              .bg(theme::data_color(
                terminal_emu::scheme(self.dark).background,
              ))
              .children(row)
              // After the columns, so a column's row index stays what `scroll_to_item` counts.
              .child(
                gpui::canvas(
                  // Inside the scrolled row: the scroll is undone so the bounds are the row's own.
                  move |b, _, _| {
                    row_bounds.set(Some(Bounds::new(
                      b.origin - measured_scroll.offset(),
                      b.size,
                    )))
                  },
                  move |b, _, window, _| {
                    // Painted inside the scrolled row: undoing the scroll gives the row's bounds.
                    let b = Bounds::new(b.origin - row_scroll.offset(), b.size);
                    // Ahead of GPUI's own scroll, which maps shift+down left.
                    window.on_mouse_event(move |e: &ScrollWheelEvent, phase, window, cx| {
                      if phase != gpui::DispatchPhase::Capture
                        || !e.modifiers.shift
                        || !b.contains(&e.position)
                      {
                        return;
                      }
                      let d = e.delta.pixel_delta(px(20.));
                      let right = shift_scroll_right(f32::from(d.x), f32::from(d.y));
                      let mut offset = row_scroll.offset();
                      let max = row_scroll.max_offset().x;
                      offset.x = (offset.x - px(right)).clamp(-max, px(0.));
                      row_scroll.set_offset(offset);
                      window.refresh();
                      cx.stop_propagation();
                    });
                  },
                )
                .absolute()
                .size_full(),
              ),
          )
          .children(scrollbar)
          .child(
            div()
              .absolute()
              .right(zpx(6.))
              .when(maximized, |d| d.bottom(zpx(6.)))
              .when(!maximized, |d| d.top(zpx(-28.)))
              .child(controls),
          ),
      )
      .children(self.lightbox.as_ref().map(|(_, lightbox, _)| {
        // Over the whole window, as React's portal to the body.
        deferred(
          anchored()
            .position(point(px(0.), px(0.)))
            .child(lightbox.clone()),
        )
        .with_priority(2)
      }))
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn shift_click_extends_a_selection() {
    assert!(click_extends(1, true, true));
    assert!(!click_extends(1, false, true));
    assert!(!click_extends(1, true, false));
    // Shift+double-click still selects a word.
    assert!(!click_extends(2, true, true));
  }

  #[test]
  fn shift_scroll_down_scrolls_right() {
    // GPUI's wheel delta is negative going down.
    assert_eq!(shift_scroll_right(0., -30.), 30.);
    assert_eq!(shift_scroll_right(0., 30.), -30.);
    // Platforms that turn shift+wheel into a horizontal delta.
    assert_eq!(shift_scroll_right(30., 0.), 30.);
  }

  #[test]
  fn scrolls_a_column_the_least_to_show_it() {
    let row = (0., 1000.);
    assert_eq!(scroll_delta(row, (100., 500.)), 0.);
    assert_eq!(scroll_delta(row, (800., 1200.)), 200.);
    assert_eq!(scroll_delta(row, (-150., 250.)), -150.);
    // Wider than the row: left edges line up.
    assert_eq!(scroll_delta(row, (300., 1500.)), 300.);
  }

  #[test]
  fn picks_the_most_visible_column_at_least_half_shown() {
    let row = (0., 1000.);
    // Second column is fully shown; the first only a sliver.
    assert_eq!(most_visible(row, [(-380., 20.), (24., 424.)]), Some(1));
    // Only a sliver shows: none counts as in view.
    assert_eq!(most_visible(row, [(-380., 20.), (1900., 2300.)]), None);
    // Half or more of a column counts.
    assert_eq!(most_visible(row, [(800., 1200.)]), Some(0));
    // Wider than the row and filling it.
    assert_eq!(most_visible(row, [(-100., 1500.)]), Some(0));
  }

  #[test]
  fn places_the_cursor_on_the_cell_the_text_paints() {
    // Cells are already zoomed pixels (the font size carries `ui_zoom`), so offsets are plain px.
    let cell = (7.5, 17.);
    assert_eq!(cell_origin(0, 0, cell), point(px(0.), px(TOP_PAD)));
    assert_eq!(cell_origin(40, 2, cell), point(px(15.), px(TOP_PAD + 680.)));
  }

  struct CursorOnly((usize, usize), (f32, f32));

  impl Render for CursorOnly {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      div()
        .relative()
        .size_full()
        .child(cursor_div(self.0, self.1, (true, true), gpui::black()))
    }
  }

  #[gpui::test]
  fn draws_the_cursor_on_its_cell_at_any_ui_zoom(cx: &mut gpui::TestAppContext) {
    let cell = (7.5, 17.);
    let (_, cx) = cx.add_window_view(|_, _| CursorOnly((40, 2), cell));
    for zoom in [0.8, 1., 1.5] {
      cx.update(|window, cx| {
        window.set_rem_size(px(crate::gpui_shell::ui::BASE_REM * zoom));
        window.refresh();
        window.draw(cx).clear(cx);
      });
      let bounds = cx.debug_bounds("terminal-cursor").expect("cursor drawn");
      assert_eq!(bounds.origin, cell_origin(40, 2, cell), "zoom {zoom}");
      assert_eq!(bounds.size.height, px(cell.1), "zoom {zoom}");
    }
  }

  #[test]
  fn scales_the_font_with_the_ui_zoom() {
    let rem = crate::gpui_shell::ui::BASE_REM;
    assert_eq!(zoomed_font_size(14., px(rem)), 14.);
    assert_eq!(zoomed_font_size(14., px(rem * 1.5)), 21.);
    assert_eq!(zoomed_font_size(14., px(rem * 0.8)), 11.);
  }

  #[test]
  fn rounds_cells_down_to_whole_device_pixels() {
    assert_eq!(cell_size(8.4, 18.48, 1.), (8., 18.));
    assert_eq!(cell_size(8.4, 18.48, 2.), (8., 18.));
    assert_eq!(cell_size(7.2, 15.84, 2.), (7., 15.5));
  }

  #[test]
  fn draws_block_elements_as_cell_fractions() {
    assert_eq!(block('█'), Some((vec![(0., 0., 1., 1.)], 1.)));
    assert_eq!(block('▀'), Some((vec![(0., 0., 1., 0.5)], 1.)));
    assert_eq!(block('▂'), Some((vec![(0., 0.75, 1., 0.25)], 1.)));
    assert_eq!(block('▊'), Some((vec![(0., 0., 0.75, 1.)], 1.)));
    assert_eq!(block('▐'), Some((vec![(0.5, 0., 0.5, 1.)], 1.)));
    assert_eq!(block('▒'), Some((vec![(0., 0., 1., 1.)], 0.5)));
    assert_eq!(
      block('▚'),
      Some((vec![(0., 0., 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)], 1.))
    );
    assert_eq!(block('a'), None);
  }

  #[test]
  fn places_glyphs_on_their_cells() {
    assert_eq!(cell_x(0., 8.4, 8.), 0.);
    assert_eq!(cell_x(8.4 * 3., 8.4, 8.), 24.);
    // A combining mark shaped just past its letter stays in its cell.
    assert_eq!(cell_x(8.4 * 3. + 0.5, 8.4, 8.), 24.);
  }

  #[test]
  fn sizes_the_row_scrollbar_to_what_shows() {
    // A row showing half of what it holds has a thumb half its width.
    assert_eq!(scrollbar_thumb(600., 600., 0.), (0., 300.));
    assert_eq!(scrollbar_thumb(600., 600., 600.), (300., 300.));
    assert_eq!(scrollbar_thumb(600., 600., 300.), (150., 300.));
    // The thumb stays big enough to grab.
    assert_eq!(scrollbar_thumb(100., 10_000., 0.).1, 32.);
  }

  #[test]
  fn resizes_column_pairs() {
    assert_eq!(resize_pair(400., 400., 50., 300.), (450., 350.));
    assert_eq!(resize_pair(400., 400., 150., 300.), (550., 300.));
    assert_eq!(resize_pair(400., 400., -200., 300.), (300., 500.));
  }

  #[test]
  fn scrolls_a_selection_dragged_past_an_edge() {
    assert_eq!(edge_scroll(50., 100., 400.), 1);
    assert_eq!(edge_scroll(450., 100., 400.), -1);
    assert_eq!(edge_scroll(200., 100., 400.), 0);
  }

  #[test]
  fn clamps_the_pane_height() {
    assert_eq!(drag_height(33., 0., 1000.), 33.);
    assert!((drag_height(20., 100., 1000.) - 30.).abs() < 0.01);
    assert_eq!(drag_height(20., -100., 1000.), HEIGHT_MIN);
    assert_eq!(drag_height(20., 1000., 1000.), HEIGHT_MAX);
  }

  #[test]
  fn focuses_the_neighbour_of_a_closed_column() {
    let order: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
    assert_eq!(neighbour(&order, "a").as_deref(), Some("b"));
    assert_eq!(neighbour(&order, "b").as_deref(), Some("c"));
    assert_eq!(neighbour(&order, "c").as_deref(), Some("b"));
    assert_eq!(neighbour(&["a".to_string()], "a"), None);
  }

  #[test]
  fn reads_pane_shortcuts() {
    assert_eq!(
      shortcut("j", false, true, false, false),
      Some(Shortcut::ToggleCollapse)
    );
    assert_eq!(
      shortcut("j", true, false, false, false),
      Some(Shortcut::ToggleCollapse)
    );
    assert_eq!(
      shortcut("j", true, true, false, false),
      Some(Shortcut::ToggleMaximize)
    );
    assert_eq!(
      shortcut("]", false, true, false, false),
      Some(Shortcut::NewAgent)
    );
    assert_eq!(
      shortcut("\\", true, false, false, false),
      Some(Shortcut::NewShell)
    );
    assert_eq!(
      shortcut("w", false, true, false, false),
      Some(Shortcut::Close)
    );
    assert_eq!(
      shortcut("k", true, false, false, false),
      Some(Shortcut::App('k'))
    );
    assert_eq!(
      shortcut("n", true, false, true, false),
      (!cfg!(target_os = "macos")).then_some(Shortcut::App('N'))
    );
    assert_eq!(
      shortcut("enter", false, true, false, false),
      Some(Shortcut::Duplicate)
    );
    assert_eq!(
      shortcut("enter", true, false, false, false),
      Some(Shortcut::Duplicate)
    );
    assert_eq!(shortcut("enter", false, true, true, false), None);
    assert_eq!(shortcut("c", true, false, false, false), None);
    assert_eq!(shortcut("j", false, false, false, false), None);
  }
}
