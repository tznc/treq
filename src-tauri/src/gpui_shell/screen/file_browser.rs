//! The Code tab's file browser (`FileBrowser`): the workspace's file tree,
//! the open file with its syntax highlighted and its working-copy changes
//! marked, Cmd+F search, and review comments kept while browsing.
//!
//! Drawn from the backend directly ([`file_browser_data`]). React keeps
//! whether it is open and which file or folder it opens on; Back hands the
//! tab back to it, and a finished review goes to it to start the agent.
//!
//! [`file_browser_data`]: super::file_browser_data

mod review;

use crate::gpui_shell::native::Toast;
use crate::gpui_shell::ui::radius;
use crate::gpui_shell::ui::zpx;
use crate::result_ext::ResultExt;
use gpui_kit::base::TestSupportExt as _;
use std::{
  cell::RefCell,
  collections::{HashMap, HashSet},
  ops::Range,
  rc::Rc,
  sync::Arc,
  time::Duration,
};
use treq_ui::SelectorExt as _;

use gpui_kit::component::{
  input::{InputEvent, Textarea, TextareaState},
  text::{RangeHighlight, RenderedText, TextViewState},
};
use serde::Deserialize;
use serde_json::json;
use tauri_plugin_gpui::gpui::{
  self, anchored, deferred, div, list, point, prelude::*, px, uniform_list, App, Bounds,
  ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, ListAlignment,
  ListOffset, ListState, MouseButton, MouseDownEvent, Pixels, SharedString, Stateful, Subscription,
  Task, UniformListScrollHandle, Window,
};

use gpui_kit::base::TextSelection;

use super::selectable_code::{Picked, SelectableCode};
use super::{
  changes_data::{ChangedFile, EditorApps},
  changes_review::{count_label, review_markdown, LineComment},
  code::Parent,
  file_browser_data::{
    comment_counts, comment_target, dir_status, file_name, flatten, inherit_ignored, is_binary,
    is_ignored, is_markdown, line_marks, line_number_width, parse_review, picked_text, readme,
    relative, review_to_save, sorted, status_title, too_large, FileBrowserHost, LineMarks, TreeRow,
    COMMENT_HUNK,
  },
  find::{self, match_ranges, Find, Findable},
  highlight, prefetch, ActionSink, ScreenAction,
};
use crate::{
  core::WorkspaceEntry,
  gpui_shell::{
    popup::{self, MenuIcon, NativeMenuItem, PopupRequest, PopupSink, Side, TooltipContent},
    theme::{self, Palette},
    time,
    tooltips::{HasTooltips, Tooltips},
    ui::{self, Button, Size, TextSize, Variant},
  },
};

/// How long edits wait before the review is written (`useDebounce(…, 500)`).
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// `TextSize::Code`'s size and line height.
const CODE_FONT: f32 = 12.;
const LINE_HEIGHT: f32 = 18.;
const TREE_WIDTH: f32 = 288.;
const MIN_TREE_WIDTH: f32 = 160.;
const MAX_TREE_WIDTH: f32 = 600.;

/// The tree's edge being dragged.
#[derive(Clone, Copy)]
struct TreeResize;

impl Render for TreeResize {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    gpui::Empty
  }
}

/// JetBrains Mono's advance, for `ch` widths.
const CH: f32 = CODE_FONT * 0.6;

/// Which file or folder React opened the browser on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
  /// `initialSelectedFile`: a full path.
  #[serde(default)]
  pub selected_file: Option<String>,
  /// `initialExpandedDir`: a full path.
  #[serde(default)]
  pub expanded_dir: Option<String>,
}

/// What React opens the browser on, and the files' revision
/// (`changesRevision`), bumped when they change.
#[derive(Clone)]
pub struct Opening {
  pub route: Route,
  pub revision: u64,
}

/// The Markdown preview's text, kept so find can mark matches in it.
struct PreviewDoc {
  state: Entity<TextViewState>,
  /// The text given to `state`, as `prepared_markdown` gives it.
  text: SharedString,
  /// The rendered text last searched; a newer parse is searched again.
  searched: Option<RenderedText>,
  /// Every find match, as byte ranges of `searched`.
  matches: Vec<Range<usize>>,
  _parsed: Subscription,
}

/// The open file's text, split as React splits it. Both halves are shared,
/// so drawing a row or a frame copies neither.
#[derive(Debug, Clone, Default)]
pub(super) struct Opened {
  pub content: SharedString,
  pub lines: Rc<Vec<String>>,
}

/// [`Opened`] before it reaches the main thread: split off it, then shared.
struct Read {
  content: String,
  lines: Vec<String>,
}

impl Read {
  /// `content` split, or `None` when it is too large to show.
  fn of(content: String) -> Option<Self> {
    if too_large(&content) {
      return None;
    }
    let lines = content.split('\n').map(str::to_string).collect();
    Some(Self { content, lines })
  }
}

/// The comment box: what it covers, and whether it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Draft {
  pub start: u32,
  pub end: u32,
  pub content: Vec<String>,
}

/// A text box and the subscription that keeps its text.
struct TextInput {
  state: Entity<TextareaState>,
  _changes: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
  Draft,
  Edit,
  Summary,
}

pub struct FileBrowserView {
  host: Arc<dyn FileBrowserHost>,
  react: ActionSink,
  popups: PopupSink,
  tips: Tooltips,
  pub(super) parent: Parent,
  route: Route,
  revision: u64,
  dark: bool,
  editors: EditorApps,
  /// The root's entries, `None` until read.
  pub(super) root: Option<Vec<WorkspaceEntry>>,
  cache: HashMap<String, Vec<WorkspaceEntry>>,
  pub(super) expanded: HashSet<String>,
  /// `flatten` of the three fields above, dropped whenever one changes.
  tree_rows: Option<Rc<Vec<TreeRow>>>,
  pub(super) changed: Vec<ChangedFile>,
  tree_scroll: UniformListScrollHandle,
  /// The tree's width, and whether its edge is being dragged.
  tree_width: f32,
  tree_resizing: bool,
  pub(super) selected: Option<String>,
  modified_at: Option<String>,
  loading_file: bool,
  pub(super) opened: Option<Opened>,
  language: Option<&'static str>,
  pub(super) marks: LineMarks,
  /// The file read whose hunks `marks` are, once they land.
  marks_read: u64,
  /// Bumped per file read, so a slower earlier read is dropped.
  reads: u64,
  /// The Markdown file switched to its code; the others open in their preview.
  code_view: Option<String>,
  preview_doc: Option<PreviewDoc>,
  list: ListState,
  /// What the rows' heights depend on, to measure them again on change.
  rows_key: Vec<(u32, String, usize)>,
  /// The lines picked by dragging (`lineSelection`) and the drag's anchor.
  pub(super) selection: Option<(u32, u32)>,
  anchor: Option<u32>,
  selecting: bool,
  // The review.
  pub(super) comments: Vec<LineComment>,
  /// The open file's comments, gathered once a frame for its rows.
  file_comments: Rc<Vec<LineComment>>,
  pub(super) summary: String,
  pub(super) draft: Option<Draft>,
  pub(super) draft_open: bool,
  draft_text: String,
  draft_input: Option<TextInput>,
  editing: Option<String>,
  edit_text: String,
  edit_input: Option<TextInput>,
  summary_input: Option<TextInput>,
  pub(super) finish_open: bool,
  use_idle: bool,
  pub(super) discard_dialog: bool,
  hydrated: Option<(String, i64)>,
  pub(super) search: Find,
  /// Every find match: its line (0-based) and byte range.
  pub(super) matches: Vec<(usize, Range<usize>)>,
  anchors: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
  _save: Option<Task<()>>,
  /// The files' revision when the browser was hidden, while another tab
  /// or workspace shows.
  hidden_at: Option<u64>,
  /// The file row the pointer rests on, and the files read ahead that way,
  /// by path, until the workspace's files change.
  hovered: prefetch::Intent<String>,
  prefetched: prefetch::Lru<String, Read>,
  /// Taken by a press on code text, so Cmd+C copies what it selected.
  focus: FocusHandle,
  /// The open file's text selection, by line.
  picked: Picked,
}

impl HasTooltips for FileBrowserView {
  fn tooltips(&mut self) -> &mut Tooltips {
    &mut self.tips
  }
}

impl FileBrowserView {
  pub fn new(
    parent: Parent,
    Opening { route, revision }: Opening,
    host: Arc<dyn FileBrowserHost>,
    react: ActionSink,
    popups: PopupSink,
    dark: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    let editors = host.editor_apps();
    let mut this = Self {
      host,
      react,
      tips: Tooltips::new(popups.clone(), dark),
      popups,
      parent,
      route: Route::default(),
      revision,
      dark,
      editors,
      root: None,
      cache: HashMap::new(),
      tree_rows: None,
      expanded: HashSet::new(),
      changed: Vec::new(),
      tree_scroll: UniformListScrollHandle::new(),
      tree_width: TREE_WIDTH,
      tree_resizing: false,
      selected: None,
      modified_at: None,
      loading_file: false,
      opened: None,
      language: None,
      marks: LineMarks::default(),
      marks_read: 0,
      reads: 0,
      code_view: None,
      preview_doc: None,
      list: ListState::new(0, ListAlignment::Top, px(400.)),
      rows_key: Vec::new(),
      selection: None,
      anchor: None,
      selecting: false,
      comments: Vec::new(),
      file_comments: Rc::default(),
      summary: String::new(),
      draft: None,
      draft_open: false,
      draft_text: String::new(),
      draft_input: None,
      editing: None,
      edit_text: String::new(),
      edit_input: None,
      summary_input: None,
      finish_open: false,
      use_idle: false,
      discard_dialog: false,
      hydrated: None,
      search: Find::default(),
      matches: Vec::new(),
      anchors: Rc::default(),
      _save: None,
      hidden_at: None,
      hovered: prefetch::Intent::default(),
      prefetched: prefetch::Lru::new(8),
      focus: cx.focus_handle(),
      picked: Picked::default(),
    };
    this.start(route, cx);
    this
  }

  /// Reads the tree, the changed files and the kept review, and opens
  /// what `route` asks for.
  fn start(&mut self, route: Route, cx: &mut Context<Self>) {
    let base = self.base();
    self.expanded = HashSet::from([base]);
    self.tree_rows = None;
    self.load_root(cx);
    self.load_changed(cx);
    self.hydrate_review(cx);
    self.apply_route(route, cx);
  }

  pub fn set_parent(
    &mut self,
    parent: Parent,
    Opening { route, revision }: Opening,
    dark: bool,
    cx: &mut Context<Self>,
  ) {
    if self.dark != dark {
      self.dark = dark;
      self.tips.dark = dark;
      cx.notify();
    }
    if self.parent.key() != parent.key() {
      let (host, react, popups) = (self.host.clone(), self.react.clone(), self.popups.clone());
      let opening = Opening { route, revision };
      *self = Self::new(parent, opening, host, react, popups, dark, cx);
      cx.notify();
      return;
    }
    let refresh = self.revision != revision;
    self.parent = parent;
    self.revision = revision;
    if refresh {
      self.refresh(cx);
    }
    self.apply_route(route, cx);
  }

  /// Its tree's first read landed.
  pub(super) fn ready(&self) -> bool {
    self.root.is_some()
  }

  /// Hidden while another tab or workspace shows; shown again, it reads
  /// the tree and the open file again behind what it draws, unless a
  /// newer revision already did.
  pub(super) fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
    match (shown, self.hidden_at) {
      (false, None) => {
        self.hidden_at = Some(self.revision);
        // Cmd+F is the shown view's; drawing again listens again.
        find::unwatch_key(self);
      }
      (true, Some(at)) => {
        self.hidden_at = None;
        // Before its first read lands (a view made ahead), that read is still in flight.
        if at == self.revision && self.ready() {
          self.refresh(cx);
        }
      }
      _ => {}
    }
  }

  /// `initialSelectedFile` and `initialExpandedDir`, when they change.
  fn apply_route(&mut self, route: Route, cx: &mut Context<Self>) {
    if self.route == route {
      return;
    }
    let old = std::mem::replace(&mut self.route, route.clone());
    if route.selected_file != old.selected_file {
      if let Some(path) = route.selected_file {
        self.select_file(&path, cx);
      }
    }
    if route.expanded_dir != old.expanded_dir {
      if let Some(dir) = route.expanded_dir {
        self.load_dir(dir, true, true, cx);
      }
    }
  }

  /// The workspace's files changed: read the open file, the expanded
  /// directories and the changed files again.
  fn refresh(&mut self, cx: &mut Context<Self>) {
    self.prefetched.clear();
    if let Some(path) = self.selected.clone() {
      self.select_file(&path, cx);
    }
    let dirs: Vec<String> = self.expanded.iter().cloned().collect();
    for dir in dirs {
      if dir == self.base() {
        self.load_root(cx);
      } else {
        self.load_dir(dir, true, false, cx);
      }
    }
    self.load_changed(cx);
  }

  /// `basePath`: the workspace's directory.
  pub(super) fn base(&self) -> String {
    self.parent.working_directory()
  }

  /// Runs `work` off the main thread, then `apply`s it unless the browser
  /// moved to another workspace meanwhile.
  fn run<T: Send + 'static>(
    &self,
    work: impl FnOnce(&dyn FileBrowserHost) -> T + Send + 'static,
    apply: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    cx: &mut Context<Self>,
  ) {
    let host = self.host.clone();
    let key = self.parent.key();
    cx.spawn(async move |this, cx| {
      let value = cx
        .background_spawn(async move { work(host.as_ref()) })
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

  fn send_react(&self, action: ScreenAction, cx: &mut App) {
    let react = self.react.clone();
    cx.defer(move |cx| react(action, cx));
  }

  fn popup(&self, request: PopupRequest, cx: &mut App) {
    let popups = self.popups.clone();
    cx.defer(move |cx| popups(request, cx));
  }

  // The tree.

  fn load_root(&mut self, cx: &mut Context<Self>) {
    let base = self.base();
    self.run(
      move |host| host.list_directory(&base).map(sorted),
      |view, result, cx| match result {
        Ok(entries) => {
          let first = view.root.is_none();
          // A refresh that lists the same entries keeps the tree's rows.
          let base = view.base();
          if view.root.as_ref() != Some(&entries) || view.cache.get(&base) != Some(&entries) {
            view.cache.insert(base, entries.clone());
            view.root = Some(entries);
            view.tree_rows = None;
          }
          if first {
            view.open_readme(cx);
          }
        }
        Err(err) => {
          log::warn!("Failed to list directory: {err}");
          if view.root.is_none() {
            view.root = Some(Vec::new());
            view.tree_rows = None;
          }
        }
      },
      cx,
    );
  }

  /// Opens the root's README unless React asked for a file or one is open.
  fn open_readme(&mut self, cx: &mut Context<Self>) {
    if self.route.selected_file.is_some() || self.selected.is_some() {
      return;
    }
    let root = self.root.clone().unwrap_or_default();
    match readme(&root) {
      Some(entry) => {
        let path = entry.path.clone();
        self.select_file(&path, cx);
      }
      None => {
        self.selected = None;
        self.modified_at = None;
        self.opened = None;
      }
    }
  }

  /// Reads `dir` (again, when `force`), then expands it when `expand`.
  fn load_dir(&mut self, dir: String, force: bool, expand: bool, cx: &mut Context<Self>) {
    if !force && self.cache.contains_key(&dir) {
      if expand {
        self.expanded.insert(dir);
        self.tree_rows = None;
        cx.notify();
      }
      return;
    }
    let path = dir.clone();
    let parent_ignored = self
      .cache
      .values()
      .flatten()
      .any(|e| e.path == dir && is_ignored(e));
    self.run(
      move |host| {
        host
          .list_directory(&path)
          .map(|e| sorted(inherit_ignored(e, parent_ignored)))
      },
      move |view, result, _| {
        let entries = match result {
          Ok(entries) => entries,
          Err(err) => {
            super::workspace_data::WorkspaceHost::notify(
              view.host.as_ref(),
              Toast::error("Failed to load directory")
                .description(err)
                .into(),
            );
            Vec::new()
          }
        };
        if view.cache.get(&dir) != Some(&entries) {
          view.cache.insert(dir.clone(), entries);
          view.tree_rows = None;
        }
        if expand && view.expanded.insert(dir) {
          view.tree_rows = None;
        }
      },
      cx,
    );
  }

  fn load_changed(&mut self, cx: &mut Context<Self>) {
    let (repo, workspace_id) = (self.parent.repo_path.clone(), self.parent.workspace_id());
    self.run(
      move |host| host.changed_files(&repo, workspace_id),
      |view, result, _| {
        view.changed = result
          .map(|files| ChangedFile::parse(&files))
          .unwrap_or_default();
      },
      cx,
    );
  }

  fn click_dir(&mut self, path: String, cx: &mut Context<Self>) {
    if self.expanded.remove(&path) {
      self.tree_rows = None;
      cx.notify();
    } else {
      self.load_dir(path, false, true, cx);
    }
  }

  fn rel(&self, path: &str) -> String {
    relative(&self.base(), path)
  }

  /// The file's working-copy status.
  fn file_status(&self, path: &str) -> Option<&str> {
    let rel = self.rel(path);
    self
      .changed
      .iter()
      .find(|f| f.path == rel)
      .map(|f| f.status.as_str())
  }

  // The open file.

  /// `handleFileClick`.
  pub(super) fn select_file(&mut self, path: &str, cx: &mut Context<Self>) {
    let refreshing = self.selected.as_deref() == Some(path);
    if !refreshing {
      find::close(self, cx);
      self.picked.borrow_mut().clear();
      self.selection = None;
      self.anchor = None;
      self.draft = None;
      self.draft_open = false;
      self.draft_input = None;
    }
    self.selected = Some(path.to_string());
    self.reads += 1;
    let read = self.reads;
    let file = path.to_string();
    self.run(
      move |host| host.modified_at(&file),
      move |view, modified, _| {
        if view.reads == read {
          view.modified_at = modified;
        }
      },
      cx,
    );
    if is_binary(path) {
      self.opened = None;
      self.marks = LineMarks::default();
      self.loading_file = false;
      cx.notify();
      return;
    }
    if !refreshing {
      self.loading_file = true;
    }
    let rel = self.rel(path);
    let hunks = self.changed.iter().any(|f| f.path == rel);
    if hunks {
      // The hunks are read beside the file, and mark it once they land.
      let (repo, workspace_id) = (self.parent.repo_path.clone(), self.parent.workspace_id());
      self.run(
        move |host| {
          host
            .file_hunks(&repo, workspace_id, vec![rel.clone()], None)
            .map(|batch| {
              batch
                .files
                .into_iter()
                .find(|f| f.path == rel)
                .map(|f| f.hunks)
                .unwrap_or_default()
            })
        },
        move |view, result, _| {
          if view.reads != read {
            return;
          }
          view.marks_read = read;
          view.marks = match result {
            Ok(hunks) => line_marks(&hunks),
            Err(err) => {
              log::warn!("Failed to load jj hunks: {err}");
              LineMarks::default()
            }
          };
        },
        cx,
      );
    }
    // Read ahead while the pointer rested on its row: drawn at once.
    let now = cx.background_executor().now();
    if let Some(content) = (!refreshing)
      .then(|| self.prefetched.take_fresh(&path.to_string(), now))
      .flatten()
    {
      self.loading_file = false;
      self.marks = LineMarks::default();
      self.show_content(content, false, cx);
      return;
    }
    let file = path.to_string();
    self.run(
      move |host| host.read_file(&file).map(Read::of),
      move |view, result, cx| {
        if view.reads != read {
          return;
        }
        view.loading_file = false;
        // Another file's marks never show here. A reread file keeps its marks until new ones land.
        if !hunks || (!refreshing && view.marks_read != read) {
          view.marks = LineMarks::default();
        }
        match result {
          Ok(None) => {
            super::workspace_data::WorkspaceHost::notify(
              view.host.as_ref(),
              Toast::warning("File too large")
                .description("Files larger than 1MB cannot be displayed.")
                .into(),
            );
            view.selected = None;
            view.opened = None;
          }
          Ok(Some(read)) => view.show_content(read, refreshing, cx),
          Err(err) => {
            super::workspace_data::WorkspaceHost::notify(
              view.host.as_ref(),
              Toast::error("Failed to read file").description(err).into(),
            );
            view.opened = Some(Opened::default());
            view.marks = LineMarks::default();
          }
        }
      },
      cx,
    );
    cx.notify();
  }

  /// The pointer entered or left file `path`'s row.
  fn hover_file(&mut self, path: String, hovered: bool, cx: &mut Context<Self>) {
    let file = path.clone();
    self.hovered.hover(path, hovered, cx, move |view, cx| {
      view.prefetch_file(file, cx)
    });
  }

  /// Reads file `path` ahead, unless it is open or was read ahead lately.
  /// Nothing redraws.
  fn prefetch_file(&mut self, path: String, cx: &mut Context<Self>) {
    let now = cx.background_executor().now();
    if is_binary(&path)
      || self.selected.as_ref() == Some(&path)
      || self.prefetched.has_fresh(&path, now)
    {
      return;
    }
    let (host, key) = (self.host.clone(), self.parent.key());
    cx.spawn(async move |this, cx| {
      let file = path.clone();
      let read = cx
        .background_spawn(async move { host.read_file(&file).map(Read::of) })
        .await;
      let Ok(Some(content)) = read else {
        return;
      };
      this
        .update(cx, |view, cx| {
          if view.parent.key() == key {
            let now = cx.background_executor().now();
            view.prefetched.insert(path, now, content);
          }
        })
        .ignore_closed();
    })
    .detach();
  }

  fn show_content(&mut self, read: Read, refreshing: bool, cx: &mut Context<Self>) {
    // A file read again as it was keeps its rows and their measurements.
    if refreshing
      && self
        .opened
        .as_ref()
        .is_some_and(|o| o.content.as_ref() == read.content)
    {
      return;
    }
    let count = read.lines.len();
    let old = self.opened.as_ref().map_or(0, |o| o.lines.len());
    self.language = self.selected.as_deref().and_then(highlight::language);
    self.opened = Some(Opened {
      content: read.content.into(),
      lines: Rc::new(read.lines),
    });
    if refreshing {
      self.list.splice(0..old, count);
    } else {
      self.list.reset(count);
    }
    self.rows_key.clear();
    self.index_matches(cx);
    cx.notify();
  }

  fn copy_contents(&mut self, cx: &mut Context<Self>) {
    let Some(opened) = self.opened.as_ref() else {
      return;
    };
    cx.write_to_clipboard(ClipboardItem::new_string(opened.content.to_string()));
  }

  fn copy_path(&mut self, cx: &mut Context<Self>) {
    let Some(path) = self.selected.clone() else {
      return;
    };
    cx.write_to_clipboard(ClipboardItem::new_string(self.rel(&path)));
  }

  // Line selection and comments.

  fn press_line(&mut self, line: u32, e: &MouseDownEvent, cx: &mut Context<Self>) {
    if e.click_count >= 2 {
      return;
    }
    self.selecting = true;
    self.anchor = Some(line);
    self.selection = Some((line, line));
    self.draft_open = false;
    self.draft_input = None;
    cx.notify();
  }

  fn drag_line(&mut self, line: u32, cx: &mut Context<Self>) {
    let (true, Some(anchor)) = (self.selecting, self.anchor) else {
      return;
    };
    let next = Some((anchor.min(line), anchor.max(line)));
    if self.selection != next {
      self.selection = next;
      cx.notify();
    }
  }

  fn end_drag(&mut self, cx: &mut Context<Self>) {
    if self.selecting {
      self.selecting = false;
      cx.notify();
    }
  }

  /// The + button (`handleAddComment`).
  pub(super) fn add_comment(&mut self, line: Option<u32>, cx: &mut Context<Self>) {
    let Some(opened) = self.opened.as_ref() else {
      return;
    };
    let Some((start, end, content)) = comment_target(&opened.lines, self.selection, line) else {
      return;
    };
    if start == end && line.is_some() {
      self.selection = Some((start, end));
    }
    self.draft = Some(Draft {
      start,
      end,
      content,
    });
    self.draft_open = true;
    self.draft_input = None;
    cx.notify();
  }

  fn submit_draft(&mut self, cx: &mut Context<Self>) {
    let text = self.draft_text.trim().to_string();
    let (Some(draft), Some(path)) = (self.draft.take(), self.selected.clone()) else {
      return;
    };
    // The review is kept per workspace; the home repository has none.
    if !text.is_empty() && self.parent.workspace_id().is_some() {
      self.comments.push(LineComment {
        id: uuid::Uuid::new_v4().to_string(),
        file_path: self.rel(&path),
        hunk_id: COMMENT_HUNK.into(),
        start_line: draft.start,
        end_line: draft.end,
        line_content: draft.content,
        text,
        created_at: chrono::Utc::now().to_rfc3339(),
        line_side: None,
        source: None,
        github_author: None,
        github_avatar_url: None,
        github_comment_url: None,
      });
      self.save_review(cx);
    }
    self.draft_open = false;
    self.draft_input = None;
    self.selection = None;
    self.draft_text.clear();
    cx.notify();
  }

  fn cancel_draft(&mut self, cx: &mut Context<Self>) {
    self.draft = None;
    self.draft_open = false;
    self.draft_input = None;
    self.draft_text.clear();
    cx.notify();
  }

  fn delete_comment(&mut self, id: &str, cx: &mut Context<Self>) {
    self.comments.retain(|c| c.id != id);
    if self.editing.as_deref() == Some(id) {
      self.editing = None;
      self.edit_input = None;
    }
    self.save_review(cx);
    cx.notify();
  }

  fn start_edit(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
    self.editing = Some(id.into());
    self.edit_text = text.into();
    self.edit_input = None;
    cx.notify();
  }

  fn save_edit(&mut self, cx: &mut Context<Self>) {
    let text = self.edit_text.trim().to_string();
    if text.is_empty() {
      return;
    }
    let Some(id) = self.editing.take() else {
      return;
    };
    if let Some(c) = self.comments.iter_mut().find(|c| c.id == id) {
      c.text = text;
    }
    self.edit_input = None;
    self.save_review(cx);
    cx.notify();
  }

  fn cancel_edit(&mut self, cx: &mut Context<Self>) {
    self.editing = None;
    self.edit_input = None;
    cx.notify();
  }

  // The kept review.

  fn hydrate_review(&mut self, cx: &mut Context<Self>) {
    let Some(id) = self.parent.workspace_id() else {
      return;
    };
    let key = (self.parent.repo_path.clone(), id);
    if self.hydrated.as_ref() == Some(&key) {
      return;
    }
    self.hydrated = Some(key);
    let repo = self.parent.repo_path.clone();
    self.run(
      move |host| host.load_browser_review(&repo, id),
      |view, result, _| match result {
        Ok(Some(review)) => {
          let (comments, summary) = parse_review(&review);
          view.comments = comments;
          view.summary = summary;
        }
        Ok(None) => {}
        Err(err) => log::warn!("Failed to load file browser review: {err}"),
      },
      cx,
    );
  }

  /// Writes the review after edits settle, or forgets it once empty.
  fn save_review(&mut self, cx: &mut Context<Self>) {
    let Some(id) = self.parent.workspace_id() else {
      return;
    };
    let repo = self.parent.repo_path.clone();
    if self.comments.is_empty() && self.summary.trim().is_empty() {
      self._save = None;
      self.run(
        move |host| host.clear_browser_review(&repo, id),
        |_, result, _| {
          if let Err(err) = result {
            log::warn!("Failed to clear file browser review: {err}");
          }
        },
        cx,
      );
      return;
    }
    let (comments, summary) = review_to_save(&self.comments, &self.summary);
    self._save = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SAVE_DELAY).await;
      this
        .update(cx, |view, cx| {
          view.run(
            move |host| host.save_browser_review(&repo, id, &comments, summary.as_deref()),
            |_, result, _| {
              if let Err(err) = result {
                log::warn!("Failed to save file browser review: {err}");
              }
            },
            cx,
          );
        })
        .ignore_closed();
    }));
  }

  fn markdown(&self) -> String {
    review_markdown(&self.comments, &self.summary, &[], &[], &[])
  }

  fn copy_review(&mut self, cx: &mut Context<Self>) {
    cx.write_to_clipboard(ClipboardItem::new_string(self.markdown()));
  }

  /// Plan or Edit: React starts the agent with the review.
  fn send_review(&mut self, plan: bool, cx: &mut Context<Self>) {
    self.send_react(
      ScreenAction::Field {
        field: "fileBrowser.review".into(),
        value: json!({
          "markdown": self.markdown(),
          "mode": if plan { "plan" } else { "acceptEdits" },
          "useIdleAgent": self.use_idle,
        }),
      },
      cx,
    );
    self.reset_review(cx);
  }

  fn reset_review(&mut self, cx: &mut Context<Self>) {
    self.comments.clear();
    self.summary.clear();
    self.summary_input = None;
    self.finish_open = false;
    self.discard_dialog = false;
    self.editing = None;
    self.edit_input = None;
    self.save_review(cx);
    cx.notify();
  }

  fn discard_review(&mut self, cx: &mut Context<Self>) {
    self.reset_review(cx);
    super::workspace_data::WorkspaceHost::notify(
      self.host.as_ref(),
      Toast::success("Review canceled").into(),
    );
  }

  fn input_for(
    &mut self,
    field: Field,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<Entity<TextareaState>> {
    let (slot, text, placeholder) = match field {
      Field::Draft if self.draft_open && self.draft.is_some() => {
        (&self.draft_input, self.draft_text.clone(), "Add a comment…")
      }
      Field::Edit if self.editing.is_some() => (&self.edit_input, self.edit_text.clone(), ""),
      Field::Summary if self.finish_open => (
        &self.summary_input,
        self.summary.clone(),
        "Add a summary comment (optional)…",
      ),
      _ => return None,
    };
    if let Some(input) = slot {
      return Some(input.state.clone());
    }
    let state = cx.new(|cx| {
      TextareaState::new(window, cx)
        .rows(3)
        .placeholder(placeholder)
        .default_value(text)
    });
    let changes = cx.subscribe(&state, move |view, state, event: &InputEvent, cx| {
      if let InputEvent::Change = event {
        let value = state.read(cx).value().to_string();
        match field {
          Field::Draft => view.draft_text = value,
          Field::Edit => view.edit_text = value,
          Field::Summary => {
            view.summary = value;
            view.save_review(cx);
          }
        }
        cx.notify();
      }
    });
    if field != Field::Summary {
      state.update(cx, |s, cx| s.focus(window, cx));
    }
    let input = TextInput {
      state: state.clone(),
      _changes: changes,
    };
    match field {
      Field::Draft => self.draft_input = Some(input),
      Field::Edit => self.edit_input = Some(input),
      Field::Summary => self.summary_input = Some(input),
    }
    Some(state)
  }

  fn ensure_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    for field in [Field::Draft, Field::Edit, Field::Summary] {
      self.input_for(field, window, cx);
    }
    if !self.finish_open {
      self.summary_input = None;
    }
  }

  /// The open file's comments.
  fn file_comments(&self) -> Vec<&LineComment> {
    let Some(path) = self.selected.as_deref() else {
      return Vec::new();
    };
    let rel = self.rel(path);
    self
      .comments
      .iter()
      .filter(|c| c.file_path == rel)
      .collect()
  }

  /// Measures rows again when what follows a line changed.
  fn sync_rows(&mut self) {
    self.file_comments = Rc::new(self.file_comments().into_iter().cloned().collect());
    let mut key: Vec<(u32, String, usize)> = self
      .file_comments
      .iter()
      .map(|c| (c.end_line, c.id.clone(), c.text.len()))
      .collect();
    if let Some(d) = self.draft.as_ref().filter(|_| self.draft_open) {
      key.push((d.end, "draft".into(), 0));
    }
    if let Some(id) = &self.editing {
      key.push((0, format!("edit-{id}"), 0));
    }
    if key != self.rows_key {
      self.rows_key = key;
      let count = self.list.item_count();
      self.list.remeasure_items(0..count);
    }
  }

  // Search.

  /// Whether the open file shows as its Markdown preview.
  fn previewing(&self) -> bool {
    self
      .selected
      .as_deref()
      .is_some_and(|path| is_markdown(path) && self.code_view.as_deref() != Some(path))
  }

  /// Gives the preview the open file's text, made on first use.
  fn sync_preview(&mut self, cx: &mut Context<Self>) {
    let Some(opened) = self.opened.as_ref().filter(|_| self.previewing()) else {
      return;
    };
    let text = super::code::prepared_markdown(&opened.content);
    match &mut self.preview_doc {
      Some(doc) if doc.text == text => {}
      Some(doc) => {
        doc.text = text.clone();
        doc.state.update(cx, |state, cx| state.set_text(&text, cx));
      }
      None => {
        let state = cx.new(|cx| TextViewState::markdown(&text, cx));
        // A parse that lands changes the text the matches index.
        let parsed = cx.observe(&state, |view: &mut Self, state, cx| {
          let text = state.read(cx).rendered_text();
          let stale = view
            .preview_doc
            .as_ref()
            .is_some_and(|doc| doc.searched.as_ref() != Some(&text));
          if stale && view.previewing() {
            view.index_matches(cx);
          }
        });
        self.preview_doc = Some(PreviewDoc {
          state,
          text,
          searched: None,
          matches: Vec::new(),
          _parsed: parsed,
        });
      }
    }
  }

  /// Marks the preview's matches, the current one stronger.
  fn paint_preview(&self, cx: &mut Context<Self>) {
    let Some(doc) = self.preview_doc.as_ref() else {
      return;
    };
    let primary = theme::palette(self.dark).primary;
    let current = self.search.current;
    let marks: Vec<_> = doc
      .matches
      .iter()
      .enumerate()
      .map(|(i, r)| {
        RangeHighlight::new(
          r.clone(),
          primary.opacity(if i == current { 0.6 } else { 0.3 }),
        )
      })
      .collect();
    doc
      .state
      .update(cx, |state, cx| state.set_range_highlights(marks, cx))
      .warn_on_err("mark preview matches");
  }

  /// Every match of the find query in what shows: the preview's text, or
  /// the open file's lines in line order.
  fn index_matches(&mut self, cx: &mut Context<Self>) {
    let query = self.search.applied.clone();
    if self.previewing() {
      self.sync_preview(cx);
      self.matches.clear();
      let total = match self.preview_doc.as_mut() {
        Some(doc) => {
          let text = doc.state.read(cx).rendered_text();
          doc.matches = if query.is_empty() {
            Vec::new()
          } else {
            match_ranges(text.as_str(), &query)
          };
          doc.searched = Some(text);
          doc.matches.len()
        }
        None => 0,
      };
      self.search.set_total(total);
      self.paint_preview(cx);
      return;
    }
    self.matches = match self.opened.as_ref() {
      Some(opened) if !query.is_empty() => opened
        .lines
        .iter()
        .enumerate()
        .flat_map(|(i, line)| match_ranges(line, &query).into_iter().map(move |r| (i, r)))
        .collect(),
      _ => Vec::new(),
    };
    self.search.set_total(self.matches.len());
  }

  // Menus.

  fn copy_toast(&self, text: String, title: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    super::workspace_data::WorkspaceHost::notify(self.host.as_ref(), Toast::success(&title).into());
  }

  /// `FileTreeContextMenu`.
  fn entry_menu(&self, path: &str, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
    let rel = self.rel(path);
    let full = path.to_string();
    let entity = cx.entity().downgrade();
    let copy = |text: String, title: String| {
      let entity = entity.clone();
      move |cx: &mut App| {
        entity
          .update(cx, |view, cx| {
            view.copy_toast(text.clone(), title.clone(), cx)
          })
          .ignore_closed();
      }
    };
    let mut open = vec![{
      let (host, full) = (self.host.clone(), full.clone());
      NativeMenuItem::item(crate::core::context_menu::REVEAL_LABEL, move |_| {
        host.reveal(&full)
      })
      .icon(MenuIcon::FolderOpen)
    }];
    for (on, scheme, label) in [
      (self.editors.cursor, "cursor", "Open in Cursor"),
      (self.editors.vscode, "vscode", "Open in VSCode"),
      (self.editors.zed, "zed", "Open in Zed"),
    ] {
      if on {
        let (host, full) = (self.host.clone(), full.clone());
        open.push(NativeMenuItem::item(label, move |_| {
          host.open_url(&format!("{scheme}://file/{full}"))
        }));
      }
    }
    let items = vec![
      NativeMenuItem::item(
        "Copy relative path",
        copy(rel, "Relative path copied".to_string()),
      )
      .icon(MenuIcon::Copy),
      NativeMenuItem::item("Copy full path", copy(full, "Full path copied".to_string()))
        .icon(MenuIcon::Copy),
      NativeMenuItem::Separator,
      NativeMenuItem::Submenu {
        text: "Open in…".into(),
        icon: Some(MenuIcon::FolderOpen),
        detail: None,
        items: open,
      },
    ];
    self.popup(
      PopupRequest::ShowMenu {
        entries: popup::native_entries(items),
        at,
        dark: self.dark,
      },
      cx,
    );
  }

  fn tip(
    &self,
    key: impl Into<SharedString>,
    text: impl Into<SharedString>,
    side: Side,
    el: impl IntoElement,
    cx: &mut Context<Self>,
  ) -> Stateful<Div> {
    self
      .tips
      .wrap(key, side, Some(TooltipContent::Text(text.into())), el, cx)
  }

  /// Records its parent's bounds as `key`'s, for a popover below it.
  fn anchor(&self, key: &'static str) -> impl IntoElement {
    let anchors = self.anchors.clone();
    gpui::canvas(
      move |b, _, _| {
        anchors.borrow_mut().insert(key.into(), b);
      },
      |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
  }
}

impl Findable for FileBrowserView {
  fn find(&mut self) -> &mut Find {
    &mut self.search
  }

  /// While a text file is open.
  fn can_find(&self) -> bool {
    self.selected.as_deref().is_some_and(|p| !is_binary(p))
  }

  fn query_applied(&mut self, cx: &mut Context<Self>) {
    self.index_matches(cx);
  }

  /// Scrolls the current match's line to the middle, or in the preview
  /// into view.
  fn reveal_current(&mut self, cx: &mut Context<Self>) {
    if self.previewing() {
      self.paint_preview(cx);
      if let Some(doc) = self.preview_doc.as_ref() {
        if let Some(range) = doc.matches.get(self.search.current).cloned() {
          doc
            .state
            .update(cx, |state, cx| state.reveal_range(range, cx))
            .warn_on_err("reveal preview match");
        }
      }
      return;
    }
    let Some(&(line, _)) = self.matches.get(self.search.current) else {
      return;
    };
    let half = (f32::from(self.list.viewport_bounds().size.height) / LINE_HEIGHT / 2.) as usize;
    self.list.scroll_to(ListOffset {
      item_ix: line.saturating_sub(half),
      offset_in_item: px(0.),
    });
  }
}

impl Render for FileBrowserView {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.tips.sync(cx);
    find::watch_key(self, window, cx);
    find::ensure_input(self, window, cx);
    self.ensure_inputs(window, cx);
    self.sync_rows();
    let p = theme::palette(self.dark);
    let header = self.header(&p, cx);
    let tree = self.tree(&p, cx);
    let content = self.content(&p, cx);
    let finish = self.finish_popover(&p, cx);
    let dialog = self.discard_dialog(window, &p, cx);
    ui::text(div(), TextSize::Sm)
      .selector("file-browser")
      .role(gpui::Role::Group)
      .aria_label("File browser")
      .test_support()
      .size_full()
      .flex()
      .flex_col()
      .overflow_hidden()
      .bg(p.background)
      .text_color(p.foreground)
      .track_focus(&self.focus)
      .on_key_down(cx.listener(|view, e: &KeyDownEvent, window, cx| {
        let held = crate::gpui_shell::keys::held(e.keystroke.modifiers);
        if e.keystroke.key == "c" && (held.platform || held.control) && !held.shift {
          let code = view
            .opened
            .as_ref()
            .and_then(|o| picked_text(&o.lines, &view.picked.borrow()));
          let text = code.unwrap_or_else(|| TextSelection::selected_text(window, cx));
          if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.stop_propagation();
          }
        }
      }))
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(|view, _, _, cx| view.end_drag(cx)),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(|view, _, _, cx| view.end_drag(cx)),
      )
      .child(header)
      .child(
        div()
          .flex_1()
          .flex()
          .min_h_0()
          .overflow_hidden()
          .child(tree)
          .child(
            div()
              .flex_1()
              .min_w_0()
              .h_full()
              .bg(p.background)
              .child(content),
          ),
      )
      .children(finish)
      .children(dialog)
  }
}

impl FileBrowserView {
  /// Back, and the review's controls.
  fn header(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    let n = self.comments.len();
    let muted = p.muted_foreground;
    let fg = p.foreground;
    let back = ui::text(div(), TextSize::Sm)
      .selector("file-browser-back")
      .role(gpui::Role::Button)
      .aria_label("Back")
      .flex()
      .items_center()
      .gap_1()
      .text_color(muted)
      .cursor_pointer()
      .hover(move |s| s.text_color(fg))
      .child(ui::icon(theme::ICON_CHEVRON_LEFT, 16., muted))
      .child("Back")
      .on_click(cx.listener(|view, _, _, cx| {
        view.send_react(
          ScreenAction::Press {
            id: "fileBrowser.back".into(),
          },
          cx,
        )
      }));
    div()
      .flex_none()
      .flex()
      .items_center()
      .justify_between()
      .gap_3()
      .px_4()
      .pt_3()
      .pb_2()
      .border_b_1()
      .border_color(p.border)
      .child(div().child(back))
      .when(n > 0, |this| {
        this.child(
          div()
            .flex()
            .items_center()
            .gap_2()
            .child(
              ui::text(div(), TextSize::Sm)
                .selector("file-browser-pending")
                .role(gpui::Role::Status)
                .aria_label(format!("{} pending", count_label(n, "comment")))
                .test_support()
                .flex()
                .items_center()
                .gap_1p5()
                .text_color(muted)
                .child(ui::icon(theme::ICON_MESSAGE, 16., p.primary))
                .child(format!("{} pending", count_label(n, "comment"))),
            )
            .child(
              Button::new("discard-review", p)
                .variant(Variant::Outline)
                .size(Size::Sm)
                .label("Discard")
                .on_click(cx.listener(|view, _, _, cx| {
                  view.discard_dialog = true;
                  cx.notify();
                })),
            )
            .child(
              div()
                .relative()
                .child(
                  Button::new("finish-review", p)
                    .size(Size::Sm)
                    .gap_2()
                    .icon(theme::ICON_SEND, 12.)
                    .label("Finish review")
                    .on_click(cx.listener(|view, _, _, cx| {
                      view.finish_open = !view.finish_open;
                      cx.notify();
                    })),
                )
                .child(self.anchor("finish-review")),
            ),
        )
      })
  }

  fn tree(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
    let resizing = self.tree_resizing;
    let primary = p.primary;
    let palette = *p;
    let handle = div()
      .selector("file-tree-resize-handle")
      .absolute()
      .top_0()
      .bottom_0()
      .right_0()
      .w(zpx(4.))
      .cursor_ew_resize()
      .when(resizing, |this| this.bg(primary))
      .hover(move |style| style.bg(palette.handle_hover()))
      .on_drag(TreeResize, |drag, _, _, cx| cx.new(|_| *drag))
      .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
        cx.stop_propagation();
        if event.click_count() >= 2 {
          this.tree_width = TREE_WIDTH;
          cx.notify();
        }
      }));
    let panel = div()
      .selector("file-tree-panel")
      .relative()
      .w(zpx(self.tree_width))
      .flex_none()
      .h_full()
      .border_r_1()
      .border_color(p.border)
      .bg(p.sidebar)
      .overflow_hidden()
      .on_drag_move(
        cx.listener(|this, event: &gpui::DragMoveEvent<TreeResize>, _, cx| {
          let width = f32::from(event.event.position.x - event.bounds.left())
            .round()
            .clamp(MIN_TREE_WIDTH, MAX_TREE_WIDTH);
          if this.tree_width != width || !this.tree_resizing {
            this.tree_width = width;
            this.tree_resizing = true;
            cx.notify();
          }
        }),
      )
      .on_mouse_up(MouseButton::Left, cx.listener(Self::end_tree_resize))
      .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_tree_resize));
    let Some(root) = self.root.as_ref() else {
      return panel
        .child(ui::delayed(
          "file-tree-loading",
          div()
            .selector("file-tree-loading")
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .child(ui::spinner("file-tree-spin", 24., p.muted_foreground)),
        ))
        .child(handle);
    };
    let rows = self
      .tree_rows
      .get_or_insert_with(|| Rc::new(flatten(root, &self.expanded, &self.cache)))
      .clone();
    let count = rows.len();
    panel
      .child(
        uniform_list(
          "file-tree",
          count,
          cx.processor(move |view, range: Range<usize>, _, cx| {
            let p = theme::palette(view.dark);
            range
              .filter_map(|i| rows.get(i))
              .map(|row| view.tree_row(&row.entry, row.depth, &p, cx))
              .collect::<Vec<_>>()
          }),
        )
        .track_scroll(&self.tree_scroll)
        .size_full(),
      )
      .child(handle)
  }

  fn end_tree_resize(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.tree_resizing) {
      cx.notify();
    }
  }

  fn tree_row(
    &self,
    entry: &WorkspaceEntry,
    depth: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> gpui::AnyElement {
    let id = SharedString::from(format!("file-tree-{}", self.rel(&entry.path)));
    let mono = |text: &str, color: Hsla| {
      ui::text(div(), TextSize::Sm)
        .font_family(theme::MONO_FONT)
        .min_w_0()
        .truncate()
        .text_color(color)
        .child(text.to_string())
    };
    let menu_path = entry.path.clone();
    let row = ui::Row::new(id, p)
      .label(entry.name.clone())
      .w_full()
      .pl(zpx(depth as f32 * 16. + 8.))
      .rounded(radius::MD)
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |view, e: &MouseDownEvent, _, cx| {
          view.entry_menu(&menu_path, e.position, cx)
        }),
      );
    let path = entry.path.clone();
    if entry.is_directory {
      let open = self.expanded.contains(&entry.path);
      let rel = self.rel(&entry.path);
      let status = dir_status(&self.changed, &rel);
      let color = if is_ignored(entry) {
        p.muted_foreground
      } else {
        p.foreground
      };
      return row
        .leading(ui::icon(
          if open {
            theme::ICON_FOLDER_OPEN
          } else {
            theme::ICON_FOLDER
          },
          16.,
          color,
        ))
        .child(mono(&entry.name, color).font_weight(FontWeight::MEDIUM))
        .when(status.is_some(), |this| {
          this.child(div().ml_auto().flex_none().child(self.tip(
            format!("dir-changes-{rel}"),
            "Contains modified files",
            Side::Top,
            div().size_2().rounded_full().bg(ui::Tone::Warning.color(p)),
            cx,
          )))
        })
        .on_click(cx.listener(move |view, _, _, cx| view.click_dir(path.clone(), cx)))
        .into_any_element();
    }
    let rel = self.rel(&entry.path);
    let status = self.file_status(&entry.path).map(str::to_string);
    let count = comment_counts(&self.comments)
      .get(&rel)
      .copied()
      .unwrap_or(0);
    let color = if is_ignored(entry) {
      p.muted_foreground
    } else {
      p.foreground
    };
    let selected = self.selected.as_deref() == Some(entry.path.as_str());
    let primary = p.primary;
    row
      .selected(selected)
      .leading(ui::icon(theme::ICON_FILE_TEXT, 16., p.muted_foreground))
      .child(mono(&entry.name, color))
      .when(count > 0, |this| {
        this.child(
          div().ml_auto().flex_none().child(
            self.tip(
              format!("comments-{rel}"),
              format!(
                "{count} pending review comment{}",
                if count == 1 { "" } else { "s" }
              ),
              Side::Top,
              // Short label (count). ast-grep-ignore: gpui-text-xs-short-label-only
              ui::text(div(), TextSize::Xs)
                .flex()
                .items_center()
                .gap_0p5()
                .text_color(primary)
                .child(ui::icon(theme::ICON_MESSAGE, 12., primary))
                .child(count.to_string()),
              cx,
            ),
          ),
        )
      })
      .when_some(status, |this, status| {
        let bg = status_dot(&status).map_or(p.muted, |tone| tone.color(p));
        this.child(
          div().ml_auto().flex_none().child(
            self.tip(
              format!("status-{rel}"),
              status_title(&status),
              Side::Top,
              div()
                .id(SharedString::from(format!("status-dot-{rel}")))
                .role(gpui::Role::Image)
                .aria_label(status_title(&status))
                .size_2()
                .rounded_full()
                .bg(bg)
                .test_support(),
              cx,
            ),
          ),
        )
      })
      .on_hover({
        let path = path.clone();
        cx.listener(move |view, hovered: &bool, _, cx| view.hover_file(path.clone(), *hovered, cx))
      })
      .on_click(cx.listener(move |view, _, _, cx| view.select_file(&path, cx)))
      .into_any_element()
  }

  fn centered(p: &Palette) -> Div {
    div()
      .size_full()
      .flex()
      .items_center()
      .justify_center()
      .text_color(p.muted_foreground)
  }

  /// `FileContentView`.
  fn content(&mut self, p: &Palette, cx: &mut Context<Self>) -> gpui::AnyElement {
    let Some(path) = self.selected.clone() else {
      return Self::centered(p)
        .debug_selector(|| "file-browser-empty".into())
        .child("Select a file to view its contents")
        .into_any_element();
    };
    if is_binary(&path) {
      return Self::centered(p)
        .id("file-browser-binary")
        .debug_selector(|| "file-browser-binary".into())
        .role(gpui::Role::Status)
        .aria_label("Binary file - cannot display")
        .test_support()
        .flex_col()
        .gap_2()
        .child(ui::icon(theme::ICON_CIRCLE_ALERT, 32., p.muted_foreground))
        .child("Binary file - cannot display")
        .child(ui::text(div(), TextSize::Sm).child(file_name(&path).to_string()))
        .into_any_element();
    }
    if self.loading_file {
      return ui::delayed(
        "file-browser-loading",
        Self::centered(p)
          .debug_selector(|| "file-browser-loading".into())
          .child(ui::spinner("file-spin", 24., p.muted_foreground)),
      )
      .into_any_element();
    }
    if self.opened.as_ref().is_none_or(|o| o.content.is_empty()) {
      let retry = path.clone();
      return Self::centered(p)
        .debug_selector(|| "file-browser-failed".into())
        .child(
          ui::EmptyState::failed(
            "file-browser-failed-state",
            format!("Couldn't read {}", file_name(&path)),
            "The file may have been moved or deleted, or is not text.",
            p,
          )
          .action(ui::error_actions(
            "file-browser",
            format!("Couldn't read {path}"),
            Some(Box::new(
              cx.listener(move |view, _, _, cx| view.select_file(&retry, cx)),
            )),
            p,
          )),
        )
        .into_any_element();
    }
    let markdown = is_markdown(&path);
    let previewing = self.previewing();
    self.sync_preview(cx);
    let preview = self.preview_doc.as_ref().map(|doc| doc.state.clone());
    let body = if let Some(state) = preview.filter(|_| previewing) {
      // The preview scrolls itself, so a long README draws only the blocks on screen.
      div()
        .size_full()
        .relative()
        .child(
          div()
            .selector("file-markdown-preview")
            .size_full()
            .bg(p.background)
            .px_8()
            .py_6()
            .child(super::code::markdown_from_state(&state, self.dark)),
        )
        .children(self.search_bar(p, cx))
        .into_any_element()
    } else {
      div()
        .size_full()
        .relative()
        .child(
          ui::text(div(), TextSize::Sm)
            .size_full()
            .font_family(theme::MONO_FONT)
            .child(
              list(
                self.list.clone(),
                cx.processor(|view, ix: usize, _, cx| view.code_line(ix, cx)),
              )
              .size_full(),
            ),
        )
        .children(self.search_bar(p, cx))
        .into_any_element()
    };
    div()
      .selector("file-content")
      .size_full()
      .flex()
      .flex_col()
      .bg(theme::palette(self.dark).code_background())
      .child(self.path_bar(&path, markdown, previewing, p, cx))
      .child(div().flex_1().min_h_0().overflow_hidden().child(body))
      .into_any_element()
  }

  fn path_bar(
    &self,
    path: &str,
    markdown: bool,
    previewing: bool,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let rel = self.rel(path);
    let muted = p.muted_foreground;
    let left = div()
      .flex()
      .items_center()
      .gap_3()
      .min_w_0()
      .child(
        ui::text(div(), TextSize::Sm)
          .selector("file-content-path")
          .role(gpui::Role::Heading)
          .aria_label(rel.clone())
          .test_support()
          .font_family(theme::MONO_FONT)
          .text_color(muted)
          .child(rel),
      )
      .child(self.tip(
        "copy-file-path",
        "Copy file path",
        Side::Top,
        copy_button(
          "copy-file-path",
          "Copy file path",
          false,
          p,
          cx.listener(|view, _, _, cx| view.copy_path(cx)),
        ),
        cx,
      ));
    let mut right = div().flex().flex_none().items_center().gap_2();
    if let Some(modified) = &self.modified_at {
      right = right.child(
        self.tip(
          "file-modified",
          time::full(modified),
          Side::Top,
          ui::text(div(), TextSize::Sm)
            .selector("file-modified")
            .role(gpui::Role::Label)
            .aria_label(format!("Modified {}", time::relative(modified)))
            .test_support()
            .text_color(muted.opacity(0.9))
            .hover(move |s| s.text_color(muted))
            .child(format!("Modified {}", time::relative(modified))),
          cx,
        ),
      );
    }
    if markdown {
      let file = path.to_string();
      let view = cx.entity().downgrade();
      right = right.child(
        ui::Tabs::new("markdown-view", p)
          .tab(ui::Tab::new("markdown-code", "Code"))
          .tab(ui::Tab::new("markdown-preview-tab", "Preview"))
          .selected(usize::from(previewing))
          .on_select(move |ix, _, cx| {
            let code_view = (ix == 0).then(|| file.clone());
            view
              .update(cx, |view, cx| {
                view.code_view = code_view;
                // Find searches what shows: the code or its preview,
                // from its first match.
                view.search.current = 0;
                view.index_matches(cx);
                cx.notify();
              })
              .ok();
          }),
      );
    }
    right = right.child(self.tip(
      "copy-file-contents",
      "Copy file contents",
      Side::Top,
      copy_button(
        "copy-file-contents",
        "Copy file contents",
        true,
        p,
        cx.listener(|view, _, _, cx| view.copy_contents(cx)),
      ),
      cx,
    ));
    div()
      .flex_none()
      .flex()
      .items_center()
      .justify_between()
      .px_4()
      .pt_2()
      .pb_2()
      .border_b_1()
      .border_color(p.border)
      .child(left)
      .child(right)
  }

  /// A source line, and the comments under it (`FileBrowserListRow`).
  fn code_line(&mut self, ix: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
    let p = theme::palette(self.dark);
    let Some(lines) = self.opened.as_ref().map(|o| o.lines.clone()) else {
      return div().into_any_element();
    };
    let Some(text) = lines.get(ix) else {
      return div().into_any_element();
    };
    let n = ix as u32 + 1;
    let added = self.marks.added.contains(&n);
    let deleted = self.marks.deleted_after.contains(&n);
    let comments = self.file_comments.clone();
    let has_comment = comments
      .iter()
      .any(|c| n >= c.start_line && n <= c.end_line);
    let selected = self.selection.is_some_and(|(s, e)| n >= s && n <= e);
    let width = line_number_width(lines.len());
    let bg = line_fill(selected, has_comment, added, &p);
    let selecting = self.selecting;
    let accent = p.primary;
    // Code line: its parent sets the mono font. ast-grep-ignore: gpui-sans-text-min-size
    let line = ui::text(div(), TextSize::Code)
      .selector(SharedString::from(format!("code-line-{n}")))
      .group("code-line")
      .relative()
      .flex()
      .items_start()
      // Not clipped: a row's clip is what the text selection auto-scrolls
      // against, and that must be the code view, not one line.
      .min_h(zpx(18.))
      .when_some(bg, |this, bg| this.bg(bg))
      .on_mouse_move(cx.listener(move |view, _, _, cx| view.drag_line(n, cx)))
      .when(added, |this| {
        this.child(
          div()
            .absolute()
            .left_0()
            .top_0()
            .w_1()
            .h_full()
            .bg(ui::Tone::DiffAdded.color(&p)),
        )
      })
      .when(deleted, |this| {
        this.child(
          div()
            .selector(format!("deletion-marker-{n}"))
            .absolute()
            .left_0()
            .bottom(zpx(-1.5))
            .w_2()
            .h(zpx(3.))
            .bg(ui::Tone::DiffRemoved.color(&p)),
        )
      })
      .child(
        div()
          .selector(SharedString::from(format!("code-gutter-{n}")))
          .role(gpui::Role::Button)
          .aria_label(format!("Line {n}"))
          .relative()
          .flex()
          .flex_none()
          .items_start()
          .pr_2()
          .cursor_pointer()
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, e: &MouseDownEvent, _, cx| view.press_line(n, e, cx)),
          )
          .child(
            div()
              .min_w(zpx(width as f32 * CH))
              .pr_2()
              .pl(zpx(if added { 4. } else { 2. }))
              .flex()
              .justify_end()
              .text_color(p.muted_foreground.opacity(0.5))
              .child(n.to_string()),
          )
          .test_support(),
      )
      .child(
        // Zero wide, beside the gutter: the + centers on the gutter's edge,
        // as on GitHub, and pressing the number still starts a drag.
        div()
          .w_0()
          .flex_none()
          .flex()
          .justify_center()
          .when(!selecting, |this| {
            this.child(
              self.tip(
                format!("add-comment-tip-{n}"),
                "Add comment",
                Side::Top,
                div()
                  .selector(SharedString::from(format!("add-comment-{n}")))
                  .role(gpui::Role::Button)
                  .aria_label("Add comment")
                  .flex_none()
                  .size_5()
                  .flex()
                  .items_center()
                  .justify_center()
                  .rounded(radius::SM)
                  .bg(accent)
                  .cursor_pointer()
                  .opacity(0.)
                  .group_hover("code-line", |s| s.opacity(1.))
                  .hover(move |s| s.bg(p.primary_hover()))
                  .child(ui::icon(theme::ICON_PLUS, 16., p.primary_foreground))
                  .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                  .on_click(cx.listener(move |view, _, _, cx| {
                    cx.stop_propagation();
                    view.add_comment(Some(n), cx);
                  })),
                cx,
              ),
            )
          }),
      )
      // Keeps the code clear of the +'s right half.
      .child(div().flex_none().w_4())
      .child(
        div()
          .selector(SharedString::from(format!("code-body-{n}")))
          .flex_1()
          .min_w_0()
          .cursor_text()
          .on_mouse_down(
            MouseButton::Left,
            cx.listener(|view, _, window, cx| window.focus(&view.focus, cx)),
          )
          .child(self.marked_line(ix, text)),
      );
    let under: Vec<&LineComment> = comments.iter().filter(|c| c.end_line == n).collect();
    let input_here = self.draft_open && self.draft.as_ref().is_some_and(|d| d.end == n);
    if under.is_empty() && !input_here {
      return line.into_any_element();
    }
    div()
      .child(line)
      .child(self.comment_section(&under, input_here, &p, cx))
      .into_any_element()
  }

  /// A line's text, highlighted, with its search matches marked.
  /// Selectable, so its text copies like any other.
  fn marked_line(&self, ix: usize, text: &str) -> gpui::AnyElement {
    // The matches run in line order: this line's are one run of them.
    let matches = &self.matches;
    let first = matches.partition_point(|(l, _)| *l < ix);
    let count = matches[first..].partition_point(|(l, _)| *l == ix);
    let styled = if self.search.applied.is_empty() || count == 0 {
      highlight::styled(text, self.language, self.dark)
    } else {
      let primary = theme::palette(self.dark).primary;
      let marks = self.search.marks(text, first, primary);
      highlight::styled_marked(text, self.language, self.dark, &marks)
    };
    let id = SharedString::from(format!("code-text-{ix}"));
    let picked = self.picked.clone();
    SelectableCode::new(id, text.to_string().into(), styled, ix as u64, picked).into_any_element()
  }
}

/// The dot after a file's name; `None` for a neutral one.
pub(crate) fn status_dot(status: &str) -> Option<ui::Tone> {
  match status {
    "??" | "A" => Some(ui::Tone::DiffAdded),
    "D" => Some(ui::Tone::DiffRemoved),
    "M" => Some(ui::Tone::Warning),
    "R" => Some(ui::Tone::Primary),
    _ => None,
  }
}

/// A copy button that shows a check for a moment after it copied.
fn copy_button(
  id: &'static str,
  label: &'static str,
  bordered: bool,
  p: &Palette,
  on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> ui::copy_feedback::Copyable {
  let p = *p;
  ui::copy_feedback::copyable(
    SharedString::from(format!("{id}-feedback")),
    move |copied| {
      let button = ui::IconButton::new(id, theme::ICON_COPY, label, &p)
        .size(ui::IconButtonSize::Small)
        .copied(copied)
        .on_click(on_click);
      if bordered {
        button.outline().into_any_element()
      } else {
        button.into_any_element()
      }
    },
  )
}

/// A source line's fill: the selection, then a comment's amber (marking its
/// lines like GitHub), then the added-line tint.
fn line_fill(selected: bool, commented: bool, added: bool, p: &Palette) -> Option<Hsla> {
  if selected {
    Some(p.selected())
  } else if commented {
    Some(p.commented())
  } else if added {
    Some(ui::Tone::DiffAdded.tint(p))
  } else {
    None
  }
}

/// Behind a line's comments: the plain background, so the line's highlight
/// stops at the line and does not wash over the comments.
pub(super) fn comment_section_fill(p: &Palette) -> Hsla {
  p.background
}

#[cfg(test)]
mod line_fill_tests {
  use super::*;

  #[test]
  fn selection_then_comment_then_added() {
    let p = theme::palette(true);
    assert_eq!(line_fill(true, true, true, &p), Some(p.selected()));
    assert_eq!(line_fill(false, true, true, &p), Some(p.commented()));
    assert_eq!(
      line_fill(false, false, true, &p),
      Some(ui::Tone::DiffAdded.tint(&p))
    );
    assert_eq!(line_fill(false, false, false, &p), None);
  }

  #[test]
  fn comment_section_is_not_highlighted() {
    for dark in [true, false] {
      let p = theme::palette(dark);
      assert_eq!(comment_section_fill(&p), p.background);
    }
  }
}
