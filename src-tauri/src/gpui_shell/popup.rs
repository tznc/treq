//! Tooltips and menus that pop out of the GPUI sidebar, drawn like the
//! React app's `TooltipContent` and `ContextMenuContent`. Toasts are drawn
//! in their own window (`toast_layer`).
//!
//! A tooltip is a small borderless, unfocusable Tauri window with GPUI
//! attached, so it can reach past the edge of the shell window; it is built
//! on first use, then moved and resized. Menus draw inside their owner
//! window, over everything in it (see [`in_window_menus`]), so they get its
//! pointer and cursor.

use crate::gpui_shell::ui::zpx;
use crate::gpui_shell::ui::{self, radius, TextSize};
use crate::result_ext::ResultExt;
use std::{
  cell::{Cell, RefCell},
  collections::HashMap,
  rc::Rc,
};
use treq_ui::SelectorExt as _;

use serde::{Deserialize, Serialize};

use crate::core::toast_queue::{QueuedToast, ToastKind};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Wry};
use tauri_plugin_gpui::{
  gpui::{
    self, div, prelude::*, px, svg, App, Bounds, ClipboardItem, Context, Hsla, Pixels, Point,
    SharedString, WeakEntity, Window,
  },
  GpuiOptions, GpuiWindowExt,
};

use super::{
  native::NativeEvent,
  sidebar::PrState,
  theme::{self, Palette},
};

/// A dropdown's gap below its button: `sideOffset={4}`.
const DROPDOWN_OFFSET: f32 = 4.;
/// Between a button and the menu it opens: the design system's full-width
/// dropdown gap.
const BUTTON_MENU_OFFSET: f32 = ui::picker::MENU_GAP;
/// A popup's corners: `rounded-md`.
const POPUP_RADIUS: gpui::Rems = gpui::Rems(0.375);
/// Room around a popup's box for its shadow.
const SHADOW_MARGIN: f32 = 8.;
/// Gap between a tooltip and its element: base-ui's `sideOffset` in
/// `ui/tooltip.tsx`.
pub(crate) const TOOLTIP_OFFSET: f32 = 6.;
/// How close a tooltip may come to the window's edge, as base-ui's
/// collision padding.
pub(crate) const EDGE_PADDING: f32 = 5.;
/// `TextSize::Sm`: 13px on a 20px line.
const TEXT_SIZE: f32 = 13.;
const LINE_HEIGHT: f32 = 20.;
/// A text tooltip's widest box: `max-w-xs`. Longer text wraps.
const TOOLTIP_MAX_WIDTH: f32 = 320.;
/// A branch tooltip's title wraps inside `max-w-xs`, less `px-3` and the border.
const BRANCH_NAME_MAX_WIDTH: f32 = TOOLTIP_MAX_WIDTH - 24. - 2.;
/// A branch tooltip's `branch → target` row wraps beside its `w-3` icon and
/// `gap-1.5`.
const BRANCH_ROW_MAX_WIDTH: f32 = BRANCH_NAME_MAX_WIDTH - 12. - 6.;
/// A [`TooltipContent::List`] row: `text-xs`.
const LIST_ITEM_SIZE: f32 = 11.;
const LIST_ITEM_LINE: f32 = 16.;
/// A menu row: `px-2 py-1.5 text-sm`.
const ITEM_HEIGHT: f32 = 32.;
const ITEM_PADDING_X: f32 = 8.;
/// A menu icon: `w-4 h-4 mr-2`.
const ITEM_ICON: f32 = 16.;
const ITEM_ICON_GAP: f32 = 8.;
/// `my-1 h-px`.
const SEPARATOR_HEIGHT: f32 = 9.;
/// A radio item's `pl-8`, with its dot in a `left-2 h-4 w-4` box.
const RADIO_INSET: f32 = 32.;
/// `ml-2` before a submenu row's detail.
const DETAIL_GAP: f32 = 8.;
/// The menu box: `p-1 border min-w-[8rem]`.
const MENU_PADDING: f32 = 4.;
const MENU_MIN_WIDTH: f32 = 128.;
/// A success toast with nothing but a title is one short line with no close
/// button; it dismisses itself.
pub(crate) fn is_compact(toast: &QueuedToast) -> bool {
  toast.kind == ToastKind::Success && toast.description.is_none() && toast.action.is_none()
}

/// What a tooltip shows.
#[derive(Debug, Clone, PartialEq)]
pub enum TooltipContent {
  Text(SharedString),
  /// A branch in mono with its icon, and its conflict and PR state below,
  /// like the React sidebar's row tooltips. A titled workspace's `name`
  /// sits above the branch.
  Branch {
    name: Option<SharedString>,
    title: SharedString,
    /// The branch it merges into, drawn after an arrow.
    target: Option<SharedString>,
    conflicted: bool,
    pr: Option<PrState>,
    /// When the workspace's scheduled work is ready, under a clock.
    scheduled: Option<SharedString>,
  },
  /// A heading over a list of paths: `font-medium mb-1`, then `text-xs
  /// font-mono` rows `space-y-0.5`, as the header's conflict warning.
  List {
    title: SharedString,
    items: Vec<SharedString>,
  },
  /// Text and its shortcut in a `Kbd` chip: `flex items-center gap-1.5`,
  /// as the terminal pane's control tooltips.
  Shortcut {
    text: SharedString,
    keys: SharedString,
  },
}

impl TooltipContent {
  /// What the tooltip says, as one line: its accessible name.
  pub fn label(&self) -> String {
    match self {
      Self::Text(text) => text.to_string(),
      Self::Shortcut { text, keys } => format!("{text} ({keys})"),
      Self::Branch {
        name,
        title,
        target,
        conflicted,
        pr,
        scheduled,
      } => {
        let branch = match target {
          Some(target) => format!("{title} → {target}"),
          None => title.to_string(),
        };
        let lines = [
          name.as_ref().map(|n| n.to_string()),
          Some(branch),
          conflicted.then(|| "Conflicts detected".to_string()),
          scheduled.as_ref().map(|s| s.to_string()),
          pr.map(|pr| pr.pill().0.to_string()),
        ];
        lines.into_iter().flatten().collect::<Vec<_>>().join(", ")
      }
      Self::List { title, items } => std::iter::once(title)
        .chain(items)
        .map(|s| s.as_ref())
        .collect::<Vec<_>>()
        .join(", "),
    }
  }
}

/// `ui/kbd.tsx`'s `Kbd`: `h-5 min-w-5 px-1 rounded-sm text-xs font-medium`.
const KBD_HEIGHT: f32 = 20.;
const KBD_PADDING_X: f32 = 4.;
/// `gap-1.5` between a [`TooltipContent::Shortcut`]'s text and its chip.
const KBD_GAP: f32 = 6.;

/// A [`TooltipContent::Shortcut`]'s chip width for `keys`.
fn kbd_width(keys_width: f32) -> f32 {
  (keys_width + 2. * KBD_PADDING_X).max(KBD_HEIGHT)
}

/// Which side of its element a tooltip sits on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
  Right,
  Bottom,
  Top,
}

/// A tooltip change from a sidebar. `anchor` is in the window's coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum PopupRequest {
  ShowTooltip {
    anchor: Bounds<Pixels>,
    side: Side,
    content: TooltipContent,
    dark: bool,
  },
  HideTooltip,
  /// A menu of `entries` with its corner at `at`, for a right-click.
  ShowMenu {
    entries: Vec<MenuEntry>,
    at: Point<Pixels>,
    dark: bool,
  },
  /// A menu of `entries` below the button at `anchor`.
  ShowDropdown {
    entries: Vec<MenuEntry>,
    anchor: Bounds<Pixels>,
    dark: bool,
  },
  /// A native `<select>`'s list of `entries` below the control at `anchor`,
  /// lined up with its left edge.
  ShowSelect {
    entries: Vec<MenuEntry>,
    anchor: Bounds<Pixels>,
    dark: bool,
  },
}

/// Item ids at and above this run a GPUI screen's own handler instead of
/// going to React.
const NATIVE_ID_BASE: u32 = 1 << 30;

type Pick = Rc<dyn Fn(&mut App)>;

thread_local! {
  /// The handlers of the native menu last built.
  static NATIVE_PICKS: RefCell<HashMap<u32, Pick>> = RefCell::new(HashMap::new());
}

/// A menu entry whose pick runs a handler on the main thread.
pub enum NativeMenuItem {
  Item {
    text: String,
    icon: Option<MenuIcon>,
    destructive: bool,
    /// A `DropdownMenuRadioItem`, picked or not.
    radio: Option<bool>,
    /// A `DropdownMenuCheckboxItem`, checked or not: picking it toggles
    /// the check and keeps the menu open.
    check: Option<bool>,
    /// The key that runs the item without the menu, in a `Kbd` at the end.
    shortcut: Option<String>,
    on_select: Pick,
  },
  Separator,
  Submenu {
    text: String,
    icon: Option<MenuIcon>,
    /// Muted text after `text`, such as the value a filter is set to.
    detail: Option<String>,
    items: Vec<NativeMenuItem>,
  },
  /// `DropdownMenuLabel`: a heading row nothing picks.
  Label(String),
}

impl NativeMenuItem {
  pub fn item(text: impl Into<String>, on_select: impl Fn(&mut App) + 'static) -> Self {
    NativeMenuItem::Item {
      text: text.into(),
      icon: None,
      destructive: false,
      radio: None,
      check: None,
      shortcut: None,
      on_select: Rc::new(on_select),
    }
  }

  /// A `DropdownMenuSub`: `items` open beside a row reading `text`, then
  /// `detail` muted.
  pub fn submenu(
    text: impl Into<String>,
    detail: Option<String>,
    items: Vec<NativeMenuItem>,
  ) -> Self {
    NativeMenuItem::Submenu {
      text: text.into(),
      icon: None,
      detail,
      items,
    }
  }

  /// Draws the item as a radio item, with its dot when `checked`.
  pub fn radio(mut self, checked: bool) -> Self {
    if let NativeMenuItem::Item { radio, .. } = &mut self {
      *radio = Some(checked);
    }
    self
  }

  /// Draws the item as a checkbox item, with its check when `checked`.
  pub fn check(mut self, checked: bool) -> Self {
    if let NativeMenuItem::Item { check, .. } = &mut self {
      *check = Some(checked);
    }
    self
  }

  pub fn icon(mut self, value: MenuIcon) -> Self {
    match &mut self {
      NativeMenuItem::Item { icon, .. } | NativeMenuItem::Submenu { icon, .. } => {
        *icon = Some(value)
      }
      NativeMenuItem::Separator | NativeMenuItem::Label(_) => {}
    }
    self
  }

  /// Shows `key` (as GPUI binds it, such as `backspace`) at the row's end.
  pub fn shortcut(mut self, key: impl Into<String>) -> Self {
    if let NativeMenuItem::Item { shortcut, .. } = &mut self {
      *shortcut = Some(key.into());
    }
    self
  }

  pub fn destructive(mut self) -> Self {
    if let NativeMenuItem::Item { destructive, .. } = &mut self {
      *destructive = true;
    }
    self
  }
}

/// `items` as menu entries, their handlers kept for the pick. Building a
/// menu drops the previous one's handlers.
pub fn native_entries(items: Vec<NativeMenuItem>) -> Vec<MenuEntry> {
  NATIVE_PICKS.with(|picks| picks.borrow_mut().clear());
  let mut next = NATIVE_ID_BASE;
  fn build(items: Vec<NativeMenuItem>, next: &mut u32) -> Vec<MenuEntry> {
    items
      .into_iter()
      .map(|item| match item {
        NativeMenuItem::Item {
          text,
          icon,
          destructive,
          radio,
          check,
          shortcut,
          on_select,
        } => {
          let id = *next;
          *next += 1;
          NATIVE_PICKS.with(|picks| picks.borrow_mut().insert(id, on_select));
          MenuEntry::Item {
            id,
            text,
            icon,
            destructive,
            radio,
            check,
            shortcut,
          }
        }
        NativeMenuItem::Separator => MenuEntry::Separator,
        NativeMenuItem::Label(text) => MenuEntry::Label { text },
        NativeMenuItem::Submenu {
          text,
          icon,
          detail,
          items,
        } => MenuEntry::Submenu {
          text,
          icon,
          detail,
          items: build(items, next),
        },
      })
      .collect()
  }
  build(items, &mut next)
}

/// The menu a right-click on a GitHub link opens at `at`: "Copy GitHub
/// link", which copies `url`, and for a PR "Copy Treq link", which copies its
/// treq.dev link. Each toasts through `notify`.
pub fn copy_link_menu(
  url: String,
  at: Point<Pixels>,
  dark: bool,
  notify: impl Fn(NativeEvent) + 'static,
) -> PopupRequest {
  PopupRequest::ShowMenu {
    entries: native_entries(copy_link_items(url, notify)),
    at,
    dark,
  }
}

/// [`copy_link_menu`]'s items, for a menu that adds its own.
pub fn copy_link_items(url: String, notify: impl Fn(NativeEvent) + 'static) -> Vec<NativeMenuItem> {
  let notify = std::rc::Rc::new(notify);
  let copy = |label: &str, link: String| {
    let notify = notify.clone();
    NativeMenuItem::item(label, move |cx| {
      cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
      notify(NativeEvent::from(
        crate::gpui_shell::native::Toast::success("Link copied"),
      ));
    })
    .icon(MenuIcon::Link)
  };
  let mut items = vec![copy("Copy GitHub link", url.clone())];
  if let Some(treq) = crate::core::pr_link::treq_web_link(&url) {
    items.push(copy("Copy Treq link", treq));
  }
  items
}

/// Flips the check of checkbox item `id`, in a submenu too.
fn toggle_check(entries: &mut [MenuEntry], id: u32) {
  for entry in entries {
    match entry {
      MenuEntry::Item {
        id: item,
        check: Some(checked),
        ..
      } if *item == id => *checked = !*checked,
      MenuEntry::Submenu { items, .. } => toggle_check(items, id),
      _ => {}
    }
  }
}

/// Picks native menu item `id`, as a click on it would.
#[cfg(test)]
pub fn pick_native(id: u32, cx: &mut App) {
  if let Some(pick) = native_pick(id) {
    pick(cx);
  }
}

fn native_pick(id: u32) -> Option<Pick> {
  (id >= NATIVE_ID_BASE)
    .then(|| NATIVE_PICKS.with(|picks| picks.borrow().get(&id).cloned()))
    .flatten()
}

/// Where a sidebar's popup requests go: popup windows in the app, a list in
/// tests.
pub type PopupSink = Rc<dyn Fn(PopupRequest, &mut App)>;

/// An icon beside a menu item, from the React menus' lucide icons.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuIcon {
  Archive,
  ArrowRightLeft,
  Bot,
  Check,
  Copy,
  FileDiff,
  Globe,
  MessageSquare,
  FolderOpen,
  FolderPlus,
  FolderSearch,
  GitBranch,
  #[serde(rename = "layers-2")]
  Layers,
  Link,
  #[serde(rename = "git-pull-request-closed")]
  PrClosed,
  Pencil,
  RotateCcw,
  Settings,
  Terminal,
  #[serde(rename = "trash-2")]
  Trash2,
}

impl MenuIcon {
  fn path(self) -> &'static str {
    match self {
      MenuIcon::Archive => theme::ICON_ARCHIVE,
      MenuIcon::Bot => theme::ICON_BOT,
      MenuIcon::Copy => theme::ICON_COPY,
      MenuIcon::Check => theme::ICON_CHECK,
      MenuIcon::FolderOpen => theme::ICON_FOLDER_OPEN,
      MenuIcon::FolderPlus => theme::ICON_FOLDER_PLUS,
      MenuIcon::FolderSearch => theme::ICON_FOLDER_SEARCH,
      MenuIcon::ArrowRightLeft => theme::ICON_ARROW_RIGHT_LEFT,
      MenuIcon::FileDiff => theme::ICON_FILE_DIFF,
      MenuIcon::Globe => theme::ICON_GLOBE,
      MenuIcon::MessageSquare => theme::ICON_MESSAGE,
      MenuIcon::GitBranch => theme::ICON_BRANCH,
      MenuIcon::Layers => theme::ICON_LAYERS,
      MenuIcon::Link => theme::ICON_LINK,
      MenuIcon::PrClosed => theme::ICON_PR_CLOSED,
      MenuIcon::Pencil => theme::ICON_PENCIL,
      MenuIcon::RotateCcw => theme::ICON_ROTATE_CCW,
      MenuIcon::Settings => theme::ICON_SETTINGS,
      MenuIcon::Terminal => theme::ICON_TERMINAL,
      MenuIcon::Trash2 => theme::ICON_TRASH,
    }
  }
}

/// One menu entry, as React sends it. Item ids come back in
/// [`MENU_SELECT_EVENT`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MenuEntry {
  Item {
    id: u32,
    text: String,
    #[serde(default)]
    icon: Option<MenuIcon>,
    #[serde(default)]
    destructive: bool,
    /// A radio item (`pl-8`, its dot drawn when `true`).
    #[serde(default)]
    radio: Option<bool>,
    /// A checkbox item (`pl-8`, its check drawn when `true`).
    #[serde(default)]
    check: Option<bool>,
    /// A key that runs the item, in a `Kbd` at the row's end (`ml-auto`).
    #[serde(default)]
    shortcut: Option<String>,
  },
  Separator,
  Submenu {
    text: String,
    #[serde(default)]
    icon: Option<MenuIcon>,
    /// Muted `text-xs` after the text (`ml-2`).
    #[serde(default)]
    detail: Option<String>,
    items: Vec<MenuEntry>,
  },
  /// `DropdownMenuLabel`: `px-2 py-1.5 text-sm font-semibold`.
  Label {
    text: String,
  },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slot {
  Tooltip,
  Menu,
  Submenu,
}

impl Slot {
  /// Whether the popup takes pointer events. A tooltip lets them through to
  /// the window below: its window, shadow margin included, can open under the
  /// pointer, and taking the pointer from the hovered element would hide the
  /// tooltip, which reopens it, in a loop.
  fn takes_pointer(self) -> bool {
    !matches!(self, Slot::Tooltip)
  }

  /// A menu's test id in its owner window.
  fn test_id(self) -> &'static str {
    match self {
      Slot::Submenu => "popup-submenu",
      _ => "popup-menu",
    }
  }

  fn label(self) -> String {
    match self {
      Slot::Tooltip => "gpui-popup-tooltip".into(),
      Slot::Menu => "gpui-popup-menu".into(),
      Slot::Submenu => "gpui-popup-submenu".into(),
    }
  }
}

#[derive(Clone)]
enum Content {
  Empty,
  Tooltip(TooltipContent),
  Menu {
    entries: Vec<MenuEntry>,
    /// The submenu trigger whose submenu is open.
    open_submenu: Option<usize>,
    /// The box's corners.
    radius: gpui::Rems,
  },
}

/// A tooltip window's root view, or a menu drawn in its owner window.
struct PopupView {
  slot: Slot,
  content: Content,
  palette: Palette,
  /// The window the popup belongs to.
  owner: String,
  /// A menu's box in its window, for placing a submenu beside an item.
  frame: Bounds<Pixels>,
  /// A menu's window, `frame`'s coordinates, which it stays inside.
  viewport: Bounds<Pixels>,
}

/// The width of `text` in `family` at `text-sm`, without kerning.
/// A PR state pill's width: its padding, icon, gap and caption label.
fn pr_pill_width(cx: &App, pr: PrState) -> f32 {
  let label = pr.pill().0;
  let size = cx
    .try_global::<theme::Density>()
    .copied()
    .unwrap_or_default()
    .caption();
  2. * 6.
    + ui::BADGE_ICON_SIZE
    + ui::BADGE_ICON_GAP
    + text_width_at(cx, label, theme::SANS_FONT, size) * 1.03
}

fn text_width(cx: &App, text: &str, family: &'static str) -> f32 {
  text_width_at(cx, text, family, TEXT_SIZE)
}

/// The width of `text` in `family` at `size` px, without kerning.
fn text_width_at(cx: &App, text: &str, family: &'static str, size: f32) -> f32 {
  let system = cx.text_system();
  let font = system.resolve_font(&gpui::font(family));
  let size = px(size);
  text
    .chars()
    .map(|ch| {
      system
        .advance(font, size, ch)
        .map(|advance| f32::from(advance.width))
        .unwrap_or(0.)
    })
    .sum()
}

/// The widest line and the line count of `text` at `text-sm`, wrapped at
/// spaces to fit `max` px, as GPUI wraps it.
fn wrapped_text(cx: &App, text: &str, max: f32) -> (f32, usize) {
  wrap_lines(text, max, |s| text_width(cx, s, theme::SANS_FONT))
}

/// A branch tooltip's row: the branch, then an arrow and its target.
fn branch_row(title: &str, target: Option<&str>) -> String {
  match target {
    Some(target) => format!("{title} → {target}"),
    None => title.to_string(),
  }
}

/// The widest line and the line count of `text` in mono at `text-sm`,
/// wrapped to `max` px by GPUI's own wrapper, which also breaks a word
/// longer than the line.
fn wrapped_mono(cx: &App, text: &str, max: f32) -> (f32, usize) {
  let width = text_width(cx, text, theme::MONO_FONT);
  if width <= max {
    return (width, 1);
  }
  let system = cx.text_system();
  let mut wrapper = system.line_wrapper(gpui::font(theme::MONO_FONT), px(TEXT_SIZE));
  let fragments = [gpui::LineFragment::text(text)];
  let breaks = wrapper
    .wrap_line(&fragments, px(max), gpui::IndentAdjustment::NoIndent)
    .count();
  (max, breaks + 1)
}

fn wrap_lines(text: &str, max: f32, width: impl Fn(&str) -> f32) -> (f32, usize) {
  let space = width(" ");
  let (mut widest, mut line, mut lines) = (0f32, 0f32, 1);
  for word in text.split_whitespace() {
    let word = width(word);
    if line > 0. && line + space + word > max {
      widest = widest.max(line);
      line = word;
      lines += 1;
    } else {
      line += if line > 0. { space + word } else { word };
    }
  }
  (widest.max(line), lines)
}

/// The tooltip box's size: `px-3 py-1.5` and a border around its lines.
fn tooltip_size(cx: &App, content: &TooltipContent) -> (f32, f32) {
  // The height of wrapped lines past each row's first.
  let mut flush = 0.;
  let (width, lines) = match content {
    TooltipContent::Text(text) => {
      // Wrapped lines sit flush, without the `gap-1` between rows below.
      let (width, lines) = wrapped_text(cx, text, TOOLTIP_MAX_WIDTH - 24. - 2.);
      return (
        (width + 24. + 2.).ceil(),
        LINE_HEIGHT * lines as f32 + 12. + 2.,
      );
    }
    TooltipContent::Shortcut { text, keys } => {
      // The chip's `font-medium` is a little wider than the regular face.
      let keys = text_width_at(cx, keys, theme::SANS_FONT, LIST_ITEM_SIZE) * 1.03;
      (
        text_width(cx, text, theme::SANS_FONT) + KBD_GAP + kbd_width(keys),
        1,
      )
    }
    TooltipContent::Branch {
      name,
      title,
      target,
      conflicted,
      pr,
      scheduled,
    } => {
      // `gap-1.5` after a `w-3` icon; a long branch wraps, its lines flush.
      let row = branch_row(title, target.as_deref());
      let (row_width, row_lines) = wrapped_mono(cx, &row, BRANCH_ROW_MAX_WIDTH);
      let mut width = 12. + 6. + row_width;
      flush = LINE_HEIGHT * (row_lines - 1) as f32;
      let mut lines = 1;
      if let Some(name) = name {
        // A long title wraps; its lines sit flush, without the `gap-1`.
        let (name_width, name_lines) = wrapped_text(cx, name, BRANCH_NAME_MAX_WIDTH);
        width = width.max(name_width);
        lines += 1;
        flush += LINE_HEIGHT * (name_lines - 1) as f32;
      }
      if *conflicted {
        width = width.max(text_width(cx, "Conflicts detected", theme::SANS_FONT));
        lines += 1;
      }
      if let Some(scheduled) = scheduled {
        width = width.max(12. + 6. + text_width(cx, scheduled, theme::SANS_FONT));
        lines += 1;
      }
      if let Some(pr) = pr {
        width = width.max(pr_pill_width(cx, *pr));
        lines += 1;
      }
      (width, lines)
    }
    TooltipContent::List { title, items } => {
      // The title is `font-medium`, a little wider than the regular face.
      let width = items
        .iter()
        .map(|item| text_width_at(cx, item, theme::MONO_FONT, LIST_ITEM_SIZE))
        .fold(text_width(cx, title, theme::SANS_FONT) * 1.03, f32::max);
      let items = items.len() as f32;
      let height = LINE_HEIGHT + 4. + items * LIST_ITEM_LINE + (items - 1.).max(0.) * 2.;
      return ((width + 24. + 2.).ceil(), height + 12. + 2.);
    }
  };
  let lines = lines as f32;
  (
    (width + 24. + 2.).ceil(),
    LINE_HEIGHT * lines + 4. * (lines - 1.) + flush + 12. + 2.,
  )
}

fn entry_width(cx: &App, entry: &MenuEntry) -> f32 {
  let (text, icon, submenu) = match entry {
    MenuEntry::Separator => return 0.,
    MenuEntry::Label { text } => {
      return ITEM_PADDING_X * 2. + weighted_text_width(cx, text, gpui::FontWeight::SEMIBOLD)
    }
    MenuEntry::Item { text, icon, .. } => (text, icon, false),
    MenuEntry::Submenu { text, icon, .. } => (text, icon, true),
  };
  let mut width = ITEM_PADDING_X * 2. + text_width(cx, text, theme::SANS_FONT);
  if icon.is_some() {
    width += ITEM_ICON + ITEM_ICON_GAP;
  }
  if let MenuEntry::Item { radio, check, .. } = entry {
    if radio.is_some() || check.is_some() {
      width += RADIO_INSET - ITEM_PADDING_X;
    }
  }
  if let MenuEntry::Item {
    shortcut: Some(key),
    ..
  } = entry
  {
    let label = ui::Kbd::label(key);
    width += DETAIL_GAP + kbd_width(text_width_at(cx, &label, theme::SANS_FONT, 12.));
  }
  if let MenuEntry::Submenu {
    detail: Some(detail),
    ..
  } = entry
  {
    width += DETAIL_GAP + text_width_at(cx, detail, theme::SANS_FONT, LIST_ITEM_SIZE);
  }
  if submenu {
    width += text_width(cx, "›", theme::SANS_FONT);
  }
  width
}

fn entry_height(entry: &MenuEntry) -> f32 {
  match entry {
    MenuEntry::Separator => SEPARATOR_HEIGHT,
    _ => ITEM_HEIGHT,
  }
}

/// Where a menu opens: beside the pointer, as a context menu, or under a
/// button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MenuAnchor {
  Pointer(Point<Pixels>),
  Button(Bounds<Pixels>),
}

impl Default for MenuAnchor {
  fn default() -> Self {
    MenuAnchor::Pointer(Point::default())
  }
}

impl MenuAnchor {
  /// How wide the menu box must be on screen: a button's width, so the
  /// menu does not stop partway along it.
  fn width(self) -> f32 {
    match self {
      MenuAnchor::Pointer(_) => 0.,
      MenuAnchor::Button(b) => f32::from(b.size.width),
    }
  }

  /// The menu box's corners: a button's radius under a button, so the two
  /// read as one control.
  fn radius(self) -> gpui::Rems {
    match self {
      MenuAnchor::Pointer(_) => POPUP_RADIUS,
      MenuAnchor::Button(_) => radius::MD,
    }
  }

  /// The menu box's corner for a box of `size` on `screen`.
  fn place(self, size: (f32, f32), screen: Bounds<Pixels>) -> Point<Pixels> {
    match self {
      // base-ui's context menu: 2px right of and 5px above the pointer.
      MenuAnchor::Pointer(at) => place_menu(at + gpui::point(px(2.), px(-5.)), size, screen),
      MenuAnchor::Button(b) => place_below(b, size, screen, true, BUTTON_MENU_OFFSET),
    }
  }
}

/// A menu box's own look: how wide it must be on screen, and its corners.
#[derive(Debug, Clone, Copy)]
struct MenuBox {
  at_least: f32,
  radius: gpui::Rems,
}

impl MenuBox {
  /// Sized by its rows, `rounded-md`.
  const PLAIN: Self = MenuBox {
    at_least: 0.,
    radius: POPUP_RADIUS,
  };
}

/// The narrowest a menu box measured at 100% may be, to be at least
/// `at_least` wide on screen at `zoom`; never under `min-w-[8rem]`.
fn menu_min_width(at_least: f32, zoom: f32) -> f32 {
  (at_least / zoom).max(MENU_MIN_WIDTH)
}

/// The menu box's size: its widest row, at least `min_width`.
fn menu_size(cx: &App, entries: &[MenuEntry], min_width: f32) -> (f32, f32) {
  let inner = entries
    .iter()
    .map(|entry| entry_width(cx, entry))
    .fold(0., f32::max);
  let width = (inner + MENU_PADDING * 2. + 2.).max(min_width).ceil();
  let height = entries.iter().map(entry_height).sum::<f32>() + MENU_PADDING * 2. + 2.;
  (width, height)
}

/// The top of entry `index` inside the menu box.
fn entry_top(entries: &[MenuEntry], index: usize) -> f32 {
  1. + MENU_PADDING + entries[..index].iter().map(entry_height).sum::<f32>()
}

/// The width of `text` in Inter at `text-sm` and `weight`.
fn weighted_text_width(cx: &App, text: &str, weight: gpui::FontWeight) -> f32 {
  let system = cx.text_system();
  let font = system.resolve_font(&gpui::Font {
    weight,
    ..gpui::font(theme::SANS_FONT)
  });
  text
    .chars()
    .map(|ch| {
      system
        .advance(font, px(TEXT_SIZE), ch)
        .map(|advance| f32::from(advance.width))
        .unwrap_or(0.)
    })
    .sum()
}

/// A tooltip's box beside `anchor` (screen coordinates), shifted to stay
/// inside `viewport`, as base-ui does inside the webview.
pub fn place_tooltip(
  anchor: Bounds<Pixels>,
  side: Side,
  size: (f32, f32),
  viewport: Bounds<Pixels>,
) -> Point<Pixels> {
  let (width, height) = size;
  let anchor_left = f32::from(anchor.left());
  let anchor_top = f32::from(anchor.top());
  let (x, y) = match side {
    Side::Right => (
      f32::from(anchor.right()) + TOOLTIP_OFFSET,
      anchor_top + (f32::from(anchor.size.height) - height) / 2.,
    ),
    Side::Bottom => (
      anchor_left + (f32::from(anchor.size.width) - width) / 2.,
      f32::from(anchor.bottom()) + TOOLTIP_OFFSET,
    ),
    Side::Top => (
      anchor_left + (f32::from(anchor.size.width) - width) / 2.,
      anchor_top - TOOLTIP_OFFSET - height,
    ),
  };
  let min_x = f32::from(viewport.left()) + EDGE_PADDING;
  let max_x = f32::from(viewport.right()) - EDGE_PADDING - width;
  let min_y = f32::from(viewport.top()) + EDGE_PADDING;
  let max_y = f32::from(viewport.bottom()) - EDGE_PADDING - height;
  gpui::point(px(x.min(max_x).max(min_x)), px(y.min(max_y).max(min_y)))
}

/// A menu's box with its corner at `at`, flipped to the other side of the
/// point where it would leave `screen`.
pub fn place_menu(at: Point<Pixels>, size: (f32, f32), screen: Bounds<Pixels>) -> Point<Pixels> {
  let (width, height) = size;
  let (mut x, mut y) = (f32::from(at.x), f32::from(at.y));
  if x + width > f32::from(screen.right()) {
    x -= width;
  }
  if y + height > f32::from(screen.bottom()) {
    y -= height;
  }
  gpui::point(
    px(x.max(f32::from(screen.left()))),
    px(y.max(f32::from(screen.top()))),
  )
}

/// A submenu's box beside its trigger row (screen coordinates), on the
/// left instead where the right would leave `screen`.
fn place_submenu(
  trigger: Bounds<Pixels>,
  size: (f32, f32),
  screen: Bounds<Pixels>,
) -> Point<Pixels> {
  let (width, height) = size;
  // base-ui's submenu: its box's top-left at the trigger row's top-right.
  let mut x = f32::from(trigger.right());
  if x + width > f32::from(screen.right()) {
    x = f32::from(trigger.left()) - width;
  }
  let mut y = f32::from(trigger.top());
  if y + height > f32::from(screen.bottom()) {
    y = f32::from(screen.bottom()) - height;
  }
  gpui::point(px(x), px(y))
}

/// What a tooltip shows, as the React app's `TooltipContent` draws it.
fn tooltip_content(content: &TooltipContent, palette: &Palette, cx: &App) -> gpui::AnyElement {
  match content {
    // Text `tooltip_size` fits on one line stays there, even if its shaped width is a hair over.
    TooltipContent::Text(text) => div()
      .when(
        wrapped_text(cx, text, TOOLTIP_MAX_WIDTH - 24. - 2.).1 == 1,
        |this| this.whitespace_nowrap(),
      )
      .child(text.clone())
      .into_any_element(),
    TooltipContent::Shortcut { text, keys } => div()
      .flex()
      .items_center()
      .gap(zpx(KBD_GAP))
      .child(text.clone())
      .child(
        // Short label (kbd hint). ast-grep-ignore: gpui-text-xs-short-label-only
        ui::text(div(), TextSize::Xs)
          .selector("tooltip-kbd")
          .h(zpx(KBD_HEIGHT))
          .min_w(zpx(KBD_HEIGHT))
          .px(zpx(KBD_PADDING_X))
          .flex()
          .items_center()
          .justify_center()
          .rounded(radius::MD)
          .bg(palette.muted)
          .text_color(palette.muted_foreground)
          .font_weight(gpui::FontWeight::MEDIUM)
          .child(keys.clone()),
      )
      .into_any_element(),
    TooltipContent::Branch {
      name,
      title,
      target,
      conflicted,
      pr,
      scheduled,
    } => div()
      .flex()
      .flex_col()
      .gap_1()
      .when_some(name.as_ref(), |this, name| {
        let one_line = wrapped_text(cx, name, BRANCH_NAME_MAX_WIDTH).1 == 1;
        this.child(
          div()
            .max_w(zpx(BRANCH_NAME_MAX_WIDTH))
            .when(one_line, |this| this.whitespace_nowrap())
            .child(name.clone()),
        )
      })
      .child({
        let row = branch_row(title, target.as_deref());
        // The target, after the arrow, is muted.
        let muted = title.len()..row.len();
        div()
          .flex()
          .items_start()
          .gap_1p5()
          .map(ui::mono)
          .child(
            svg()
              .path(theme::ICON_BRANCH)
              .size(zpx(12.))
              // Centred on the first 20px line.
              .mt_1()
              .flex_none()
              .text_color(palette.popover_foreground),
          )
          .child(div().min_w_0().max_w(zpx(BRANCH_ROW_MAX_WIDTH)).child(
            gpui::StyledText::new(row).with_highlights(target.is_some().then(|| {
              (
                muted,
                gpui::HighlightStyle {
                  color: Some(palette.muted_foreground),
                  ..Default::default()
                },
              )
            })),
          ))
      })
      .when(*conflicted, |this| {
        this.child(
          div()
            .text_color(palette.destructive)
            .child("Conflicts detected"),
        )
      })
      .when_some(scheduled.clone(), |this, scheduled| {
        this.child(
          div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
              svg()
                .path(theme::ICON_CLOCK)
                .size(zpx(12.))
                .flex_none()
                .text_color(palette.popover_foreground),
            )
            .child(scheduled),
        )
      })
      .when_some(*pr, |this, pr| {
        let (label, icon, tone) = pr.pill();
        this.child(
          div()
            .flex()
            .child(ui::Badge::new(label, palette).tone(tone).icon(icon)),
        )
      })
      .into_any_element(),
    TooltipContent::List { title, items } => div()
      .flex()
      .flex_col()
      .child(
        div()
          .mb_1()
          .font_weight(gpui::FontWeight::MEDIUM)
          .child(title.clone()),
      )
      .child(
        ui::text(div(), TextSize::Code)
          .flex()
          .flex_col()
          .gap_0p5()
          .font_family(theme::MONO_FONT)
          .children(items.iter().cloned()),
      )
      .into_any_element(),
  }
}

/// A tooltip's box, drawn in the window it belongs to: `rounded-md border
/// bg-popover px-3 py-1.5 shadow-md`, as in its popup window.
pub(crate) fn tooltip_box(content: &TooltipContent, palette: &Palette, cx: &App) -> gpui::Div {
  ui::text(div(), TextSize::Sm)
    .max_w(zpx(TOOLTIP_MAX_WIDTH))
    .px_3()
    .py_1p5()
    .shadow_md()
    .rounded_md()
    .border_1()
    .border_color(palette.border)
    .bg(palette.popover)
    .text_color(palette.popover_foreground)
    .font_family(theme::SANS_FONT)
    .child(tooltip_content(content, palette, cx))
}

impl PopupView {
  fn render_menu(
    &self,
    entries: &[MenuEntry],
    open_submenu: Option<usize>,
    cx: &mut Context<Self>,
  ) -> gpui::AnyElement {
    let palette = self.palette;
    let mut list = div().flex().flex_col();
    for (index, entry) in entries.iter().enumerate() {
      let row = match entry {
        MenuEntry::Separator => div()
          // `-mx-1` cancels the box's padding.
          .mx(zpx(-MENU_PADDING))
          .my_1()
          .h_px()
          .bg(palette.muted)
          .into_any_element(),
        MenuEntry::Label { text } => div()
          .flex()
          .flex_none()
          .items_center()
          .h(zpx(ITEM_HEIGHT))
          .px(zpx(ITEM_PADDING_X))
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .whitespace_nowrap()
          .child(SharedString::from(text.clone()))
          .into_any_element(),
        MenuEntry::Item {
          id,
          text,
          icon,
          destructive,
          radio,
          check,
          shortcut,
        } => {
          let id = *id;
          let checkable = check.is_some();
          let color = if *destructive {
            palette.destructive
          } else {
            palette.popover_foreground
          };
          menu_row(format!("item-{index}"), text, *icon, color, &palette, false)
            .debug_selector(move || format!("menu-item-{id}"))
            .when_some(shortcut.as_deref(), |row, key| {
              row.child(
                div()
                  .ml_auto()
                  .pl(zpx(DETAIL_GAP))
                  .child(ui::Kbd::new(key, &palette)),
              )
            })
            .when_some(*radio, |row, checked| {
              menu_indicator(row, checked.then(|| radio_dot(color)))
            })
            .when_some(*check, |row, checked| {
              let row = row
                .role(gpui::Role::MenuItemCheckBox)
                .aria_toggled(if checked {
                  gpui::accesskit::Toggled::True
                } else {
                  gpui::accesskit::Toggled::False
                });
              menu_indicator(
                row,
                checked.then(|| super::ui::icon(theme::ICON_CHECK, 16., color).into_any_element()),
              )
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
              if *hovered {
                this.set_open_submenu(None, cx);
              }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
              if checkable {
                if let Content::Menu { entries, .. } = &mut this.content {
                  toggle_check(entries, id);
                }
                cx.notify();
              } else {
                close_in_window(cx, Slot::Submenu);
                close_in_window(cx, Slot::Menu);
                window.refresh();
              }
              if let Some(pick) = native_pick(id) {
                pick(cx);
              }
            }))
            .into_any_element()
        }
        MenuEntry::Submenu {
          text,
          icon,
          detail,
          items,
        } => {
          let items = items.clone();
          menu_row(
            format!("submenu-{index}"),
            text,
            *icon,
            palette.popover_foreground,
            &palette,
            open_submenu == Some(index),
          )
          .debug_selector(move || format!("menu-submenu-{index}"))
          .when_some(detail.clone(), |row, detail| {
            row.child(
              // Short label (shortcut detail). ast-grep-ignore: gpui-text-xs-short-label-only
              ui::text(div(), TextSize::Xs)
                .ml(zpx(DETAIL_GAP))
                .text_color(palette.muted_foreground)
                .whitespace_nowrap()
                .child(detail),
            )
          })
          .child(div().ml_auto().child("›"))
          .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered && this.content_open_submenu() != Some(index) {
              this.set_open_submenu(Some(index), cx);
              this.open_submenu(index, items.clone(), super::ui::zoom_factor(cx), cx);
            }
          }))
          .into_any_element()
        }
      };
      list = list.child(row);
    }
    list.into_any_element()
  }

  fn content_open_submenu(&self) -> Option<usize> {
    match &self.content {
      Content::Menu { open_submenu, .. } => *open_submenu,
      _ => None,
    }
  }

  fn set_open_submenu(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
    if let Content::Menu { open_submenu, .. } = &mut self.content {
      if *open_submenu != index {
        let closing = open_submenu.is_some();
        *open_submenu = index;
        cx.notify();
        if closing && index.is_none() && self.slot == Slot::Menu {
          close_in_window(cx, Slot::Submenu);
        }
      }
    }
  }

  /// Opens the submenu of row `index` beside it.
  fn open_submenu(&self, index: usize, items: Vec<MenuEntry>, zoom: f32, cx: &mut App) {
    let Content::Menu { entries, .. } = &self.content else {
      return;
    };
    // The trigger row, inside the box's border and padding.
    let inset = px((1. + MENU_PADDING) * zoom);
    let top = self.frame.origin.y + px(entry_top(entries, index) * zoom);
    let trigger = Bounds::new(
      gpui::point(self.frame.origin.x + inset, top),
      gpui::size(self.frame.size.width - inset * 2., px(ITEM_HEIGHT * zoom)),
    );
    open_in_window(
      cx,
      &self.owner,
      Slot::Submenu,
      items,
      self.palette,
      self.viewport,
      MenuBox::PLAIN,
      move |size, viewport| place_submenu(trigger, size, viewport),
    );
  }
}

/// A menu row: `rounded-sm px-2 py-1.5 text-sm`, the hover fill on hover and
/// the selected fill while its submenu is open.
fn menu_row(
  id: impl Into<SharedString>,
  text: &str,
  icon: Option<MenuIcon>,
  color: Hsla,
  palette: &Palette,
  open: bool,
) -> ui::Row {
  ui::Row::new(id, palette)
    .role(gpui::Role::MenuItem)
    .label(text.to_string())
    .density(ui::RowDensity::Default)
    .selected(open)
    .flex_none()
    .h(zpx(ITEM_HEIGHT))
    .px(zpx(ITEM_PADDING_X))
    .gap_0()
    .rounded_sm()
    .text_color(color)
    .when_some(icon, |this, icon| {
      this.leading(
        svg()
          .path(icon.path())
          .size(zpx(ITEM_ICON))
          .flex_none()
          .mr(zpx(ITEM_ICON_GAP))
          .text_color(color),
      )
    })
    .child(
      div()
        .whitespace_nowrap()
        .child(SharedString::from(text.to_string())),
    )
}

/// Insets `row` to `pl-8` and draws `mark` (a radio dot, a check) in the
/// `left-2 h-4 w-4` box before its text. An overlay, so the box is placed
/// against the row rather than its text.
fn menu_indicator(row: ui::Row, mark: Option<gpui::AnyElement>) -> ui::Row {
  row.pl(zpx(RADIO_INSET)).overlay(
    div()
      .selector("menu-indicator")
      .absolute()
      .top_0()
      .bottom_0()
      .left(zpx(ITEM_PADDING_X))
      .w_4()
      .flex()
      .items_center()
      .justify_center()
      .children(mark),
  )
}

/// A picked radio item's `h-2 w-2` dot.
fn radio_dot(color: Hsla) -> gpui::AnyElement {
  div().size_2().rounded_full().bg(color).into_any_element()
}

impl Render for PopupView {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    // A menu draws in its owner window, which begins the frame and zooms.
    let own_window = self.slot == Slot::Tooltip;
    if own_window {
      #[cfg(feature = "e2e")]
      super::e2e::begin_frame(window);
      super::ui::apply_zoom(window, cx);
    }
    let palette = self.palette;
    let body = match self.content.clone() {
      Content::Empty => None,
      // `px-3 py-1.5 shadow-md`
      Content::Tooltip(content) => Some(tooltip_box(&content, &palette, cx)),
      // `p-1 shadow-md`, `shadow-lg` for a submenu
      Content::Menu {
        entries,
        open_submenu,
        ..
      } => Some(
        div()
          .p(zpx(MENU_PADDING))
          .when(self.slot == Slot::Menu, |this| this.shadow_md())
          .when(self.slot == Slot::Submenu, |this| this.shadow_lg())
          .child(self.render_menu(&entries, open_submenu, cx)),
      ),
    };
    let composited = !own_window || composited();
    let body = body.map(|body| if composited { body } else { body.shadow_none() });
    let rounded = match &self.content {
      Content::Menu { radius, .. } => *radius,
      _ => POPUP_RADIUS,
    };
    ui::text(div(), TextSize::Sm)
      .size_full()
      .when(own_window, |this| this.p(zpx(shadow_margin())))
      .font_family(theme::SANS_FONT)
      .when_some(body, |this, body| {
        // `rounded-md border bg-popover text-popover-foreground`
        this.child(
          body
            .size_full()
            // A tooltip's box comes rounded: square it too.
            .map(|this| {
              if composited {
                this.rounded(rounded)
              } else {
                this.rounded_none()
              }
            })
            .border_1()
            .border_color(palette.border)
            .bg(palette.popover)
            .text_color(palette.popover_foreground),
        )
      })
  }
}

/// Whether a compositor blends the popups' transparent corners and shadow
/// margin. Without one (a bare X11 window manager) they would show black, so
/// popups are drawn square, flat and without the margin.
fn composited() -> bool {
  thread_local! {
    static COMPOSITED: Cell<Option<bool>> = const { Cell::new(None) };
  }
  COMPOSITED.with(|cached| {
    if let Some(composited) = cached.get() {
      return composited;
    }
    #[cfg(target_os = "linux")]
    let composited = { gtk::gdk::Screen::default().is_some_and(|screen| screen.is_composited()) };
    #[cfg(not(target_os = "linux"))]
    let composited = true;
    cached.set(Some(composited));
    composited
  })
}

/// Transparent room around a popup for its shadow, when composited.
fn shadow_margin() -> f32 {
  if composited() {
    SHADOW_MARGIN
  } else {
    0.
  }
}

/// A built popup window and its view.
struct PopupWindow {
  window: tauri::Window<Wry>,
  view: WeakEntity<PopupView>,
}

thread_local! {
  /// Popup windows by label. Only touched on the main thread.
  static WINDOWS: RefCell<HashMap<String, PopupWindow>> = RefCell::default();
  /// A menu is open, so tooltips stay hidden, as under a React context menu.
  static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
  /// What runs when the open menu closes, for its owner's button.
  static MENU_CLOSED: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::default();
  /// The menus open in windows, by owner window and slot.
  static IN_WINDOW: RefCell<HashMap<(String, Slot), InWindow>> = RefCell::default();
}

/// A menu drawn in its owner window.
struct InWindow {
  view: gpui::Entity<PopupView>,
  /// Its box in the window.
  frame: Bounds<Pixels>,
}

/// Opens a menu of `entries` in window `owner`'s `slot`, in place of the one
/// there, placed by `place` given its size and `viewport`, the window's
/// box in its own coordinates.
#[expect(
  clippy::too_many_arguments,
  reason = "a menu's window, slot, rows, look and placement, each needed to open it"
)]
fn open_in_window(
  cx: &mut App,
  owner: &str,
  slot: Slot,
  entries: Vec<MenuEntry>,
  palette: Palette,
  viewport: Bounds<Pixels>,
  menu_box: MenuBox,
  place: impl FnOnce((f32, f32), Bounds<Pixels>) -> Point<Pixels>,
) {
  // Measured at 100%; the window draws at the app's zoom.
  let zoom = super::ui::zoom_factor(cx);
  let (width, height) = menu_size(cx, &entries, menu_min_width(menu_box.at_least, zoom));
  let size = (width * zoom, height * zoom);
  let frame = Bounds::new(place(size, viewport), gpui::size(px(size.0), px(size.1)));
  let view = cx.new(|_| PopupView {
    slot,
    content: Content::Menu {
      entries,
      open_submenu: None,
      radius: menu_box.radius,
    },
    palette,
    owner: owner.to_string(),
    frame,
    viewport,
  });
  IN_WINDOW.with(|menus| {
    menus
      .borrow_mut()
      .insert((owner.to_string(), slot), InWindow { view, frame })
  });
  redraw(cx, owner);
}

/// Forgets the menus in `slot`, in every window, and names their windows.
/// Closing the menu counts as its close for [`on_menu_closed`].
fn take_in_window(slot: Slot) -> Vec<String> {
  if slot == Slot::Menu {
    MENU_OPEN.with(|open| open.set(false));
    run_menu_closed();
  }
  IN_WINDOW.with(|menus| {
    let mut menus = menus.borrow_mut();
    let owners: Vec<String> = menus
      .keys()
      .filter(|(_, s)| *s == slot)
      .map(|(owner, _)| owner.clone())
      .collect();
    for owner in &owners {
      menus.remove(&(owner.clone(), slot));
    }
    owners
  })
}

/// Closes the menus in `slot`.
fn close_in_window(cx: &mut App, slot: Slot) {
  for owner in take_in_window(slot) {
    redraw(cx, &owner);
  }
}

/// Draws shell window `owner` again.
fn redraw(cx: &mut App, owner: &str) {
  let shell = cx
    .try_global::<super::Shells>()
    .and_then(|shells| shells.0.get(owner))
    .and_then(WeakEntity::upgrade);
  if let Some(shell) = shell {
    shell.update(cx, |_, cx| cx.notify());
  }
}

/// Window `owner`'s open menus, a submenu over its menu, for it to draw
/// over everything in it. Each takes the pointer from what is under it.
pub fn in_window_menus(owner: &str) -> Vec<gpui::AnyElement> {
  IN_WINDOW.with(|menus| {
    let menus = menus.borrow();
    [Slot::Menu, Slot::Submenu]
      .into_iter()
      .filter_map(|slot| Some((slot, menus.get(&(owner.to_string(), slot))?)))
      .enumerate()
      .map(|(layer, (slot, menu))| {
        gpui::deferred(
          gpui::anchored().position(menu.frame.origin).child(
            div()
              .selector(slot.test_id())
              .occlude()
              .w(menu.frame.size.width)
              .h(menu.frame.size.height)
              .child(menu.view.clone()),
          ),
        )
        .with_priority(1 + layer)
        .into_any_element()
      })
      .collect()
  })
}

/// A dropdown's box below `anchor` with their right edges lined up, or their
/// left edges when `start` (screen coordinates), `sideOffset={4}` away,
/// flipped above where it would leave `screen`.
pub fn place_dropdown(
  anchor: Bounds<Pixels>,
  size: (f32, f32),
  screen: Bounds<Pixels>,
  start: bool,
) -> Point<Pixels> {
  place_below(anchor, size, screen, start, DROPDOWN_OFFSET)
}

/// A box below `anchor`, `offset` away, as [`place_dropdown`] places one.
fn place_below(
  anchor: Bounds<Pixels>,
  size: (f32, f32),
  screen: Bounds<Pixels>,
  start: bool,
  offset: f32,
) -> Point<Pixels> {
  let (width, height) = size;
  let x = if start {
    f32::from(anchor.left()).min(f32::from(screen.right()) - width)
  } else {
    f32::from(anchor.right()) - width
  }
  .max(f32::from(screen.left()));
  let mut y = f32::from(anchor.bottom()) + offset;
  if y + height > f32::from(screen.bottom()) {
    y = f32::from(anchor.top()) - offset - height;
  }
  gpui::point(px(x), px(y))
}

/// The popup window for `slot`, built on first use. Main thread only.
fn popup_window(
  app: &AppHandle,
  slot: Slot,
) -> Option<(tauri::Window<Wry>, WeakEntity<PopupView>)> {
  let label = slot.label();
  if let Some(found) = WINDOWS.with(|windows| {
    windows
      .borrow()
      .get(&label)
      .map(|popup| (popup.window.clone(), popup.view.clone()))
  }) {
    return Some(found);
  }
  let builder = tauri::WindowBuilder::new(app, &label)
    // Unnamed, it would be listed as Tauri's default "Tauri App".
    .title(&app.package_info().name)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .visible(false)
    .inner_size(1., 1.);
  // Tooltips and menus close when their window loses focus.
  let builder = builder.always_on_top(true);
  let window = builder
    .build()
    .map_err(|err| log::warn!("failed to build a GPUI popup window: {err}"))
    .ok()?;
  // On Linux every window gets the app's menu bar.
  window.remove_menu().ignore_closed();
  // A tooltip or menu type keeps X11 window managers from placing or decorating it.
  #[cfg(target_os = "linux")]
  if let Ok(gtk_window) = window.gtk_window() {
    use gtk::prelude::GtkWindowExt;
    gtk_window.set_type_hint(match slot {
      Slot::Tooltip => gtk::gdk::WindowTypeHint::Tooltip,
      Slot::Menu | Slot::Submenu => gtk::gdk::WindowTypeHint::PopupMenu,
    });
  }
  let view: Rc<RefCell<Option<WeakEntity<PopupView>>>> = Rc::default();
  let built = view.clone();
  let attached = window.attach_gpui_with(
    GpuiOptions::default().focus(false).transparent(true),
    move |cx| {
      let entity = cx.new(|_| PopupView {
        slot,
        content: Content::Empty,
        palette: theme::palette(false),
        owner: String::new(),
        frame: Bounds::default(),
        viewport: Bounds::default(),
      });
      *built.borrow_mut() = Some(entity.downgrade());
      entity
    },
  );
  if let Err(err) = attached {
    log::warn!("failed to attach GPUI to a popup window: {err}");
    window.destroy().ignore_closed();
    return None;
  }
  let view = view.borrow_mut().take()?;
  // X11 compositors judge translucency at first map, so a 1x1 map first avoids a dark box.
  #[cfg(target_os = "linux")]
  {
    window.show().ignore_closed();
    window.hide().ignore_closed();
  }
  // After the map above: on Linux this needs the realized GDK window.
  window
    .set_ignore_cursor_events(!slot.takes_pointer())
    .warn_on_err("let the pointer through a popup");
  WINDOWS.with(|windows| {
    windows.borrow_mut().insert(
      label,
      PopupWindow {
        window: window.clone(),
        view: view.clone(),
      },
    )
  });
  Some((window, view))
}

/// A popup's box on screen, and the zoom it was measured at.
type Placed = (Bounds<Pixels>, f32);

/// Shows `content` in the popup for `slot`, sized by `measure` and placed
/// by `place` (screen coordinates, logical pixels). Main thread only.
fn show(
  app: &AppHandle,
  slot: Slot,
  owner: &str,
  palette: Palette,
  content: Content,
  measure: impl FnOnce(&App, &Content) -> (f32, f32) + 'static,
  place: impl FnOnce((f32, f32)) -> Option<Point<Pixels>> + 'static,
) {
  let Some((window, view)) = popup_window(app, slot) else {
    return;
  };
  let frame: Rc<RefCell<Option<Placed>>> = Rc::default();
  let placed = frame.clone();
  let owner = owner.to_string();
  let updated = tauri_plugin_gpui::with_app(move |cx| {
    // Measured at 100%; the view draws at the app's zoom.
    let zoom = super::ui::zoom_factor(cx);
    let size = measure(cx, &content);
    let size = (size.0 * zoom, size.1 * zoom);
    let Some(origin) = place(size) else {
      return;
    };
    let bounds = Bounds::new(origin, gpui::size(px(size.0), px(size.1)));
    *placed.borrow_mut() = Some((bounds, zoom));
    view
      .update(cx, |view, cx| {
        view.content = content;
        view.palette = palette;
        view.owner = owner;
        view.frame = bounds;
        cx.notify();
      })
      .ignore_closed();
  });
  let Some((bounds, zoom)) = frame.borrow_mut().take().filter(|_| updated.is_ok()) else {
    return;
  };
  let margin = px(shadow_margin() * zoom);
  let size = LogicalSize::new(
    f32::from(bounds.size.width + margin * 2.),
    f32::from(bounds.size.height + margin * 2.),
  );
  window.set_size(size).ignore_closed();
  // GTK keeps a hidden, fixed-size window at its first size otherwise.
  #[cfg(target_os = "linux")]
  if let Ok(gtk_window) = window.gtk_window() {
    use gtk::prelude::{GtkWindowExt, WidgetExt};
    let (width, height) = (size.width.ceil() as i32, size.height.ceil() as i32);
    gtk_window.set_size_request(width, height);
    gtk_window.resize(width, height);
  }
  window
    .set_position(LogicalPosition::new(
      f32::from(bounds.origin.x - margin),
      f32::from(bounds.origin.y - margin),
    ))
    .ignore_closed();
  window.show().ignore_closed();
}

/// A menu opens, in place of any open one, which counts as closed. Main
/// thread only.
pub(crate) fn menu_opened() {
  run_menu_closed();
  MENU_OPEN.with(|open| open.set(true));
}

/// A menu is open, so tooltips stay hidden. Main thread only.
pub fn menu_open() -> bool {
  MENU_OPEN.with(Cell::get)
}

/// Runs `f` once the open menu closes, or at once when none is open. Main
/// thread only.
pub fn on_menu_closed(f: impl FnOnce() + 'static) {
  if MENU_OPEN.with(Cell::get) {
    MENU_CLOSED.with(|closed| *closed.borrow_mut() = Some(Box::new(f)));
  } else {
    f();
  }
}

fn run_menu_closed() {
  if let Some(f) = MENU_CLOSED.with(|closed| closed.borrow_mut().take()) {
    f();
  }
}

/// Hides the popup for `slot` (a tooltip or menu). Main thread only.
fn hide(slot: Slot) {
  if slot == Slot::Tooltip {
    hide_label(&slot.label());
    return;
  }
  let owners = take_in_window(slot);
  if !owners.is_empty() {
    tauri_plugin_gpui::with_app(|cx| {
      for owner in &owners {
        redraw(cx, owner);
      }
    })
    .warn_on_err("redraw a window after closing its menu");
  }
}

fn hide_label(label: &str) {
  let window = WINDOWS.with(|windows| windows.borrow().get(label).map(|p| p.window.clone()));
  if let Some(window) = window {
    window.hide().ignore_closed();
  }
}

/// Hides every tooltip and menu. Main thread only.
pub fn hide_all() {
  hide(Slot::Tooltip);
  hide(Slot::Submenu);
  hide(Slot::Menu);
}

/// Hides the tooltip. Main thread only.
pub fn hide_tooltip() {
  hide(Slot::Tooltip);
}

/// Hides the menus, as a click elsewhere does. Main thread only.
pub fn hide_menus() {
  hide(Slot::Submenu);
  hide(Slot::Menu);
}

/// The client area of `window` on screen, in logical pixels.
pub(super) fn client_bounds(window: &tauri::Window<Wry>) -> Option<Bounds<Pixels>> {
  let scale = window.scale_factor().ok()? as f32;
  let position = window.inner_position().ok()?;
  let size = window.inner_size().ok()?;
  Some(Bounds::new(
    gpui::point(px(position.x as f32 / scale), px(position.y as f32 / scale)),
    gpui::size(
      px(size.width as f32 / scale),
      px(size.height as f32 / scale),
    ),
  ))
}

/// Carries out a sidebar's popup request for window `owner`. Main thread
/// only, outside a GPUI update.
pub fn handle(app: &AppHandle, owner: &str, request: PopupRequest) {
  match request {
    PopupRequest::HideTooltip => hide(Slot::Tooltip),
    PopupRequest::ShowMenu { entries, at, dark } => {
      show_menu(app, owner, entries, MenuAnchor::Pointer(at), dark)
    }
    PopupRequest::ShowDropdown {
      entries,
      anchor,
      dark,
    } => show_dropdown(app, owner, entries, anchor, false, dark),
    PopupRequest::ShowSelect {
      entries,
      anchor,
      dark,
    } => show_dropdown(app, owner, entries, anchor, true, dark),
    PopupRequest::ShowTooltip {
      anchor,
      side,
      content,
      dark,
    } => {
      if MENU_OPEN.with(Cell::get) {
        return;
      }
      let Some(viewport) = tauri::Manager::get_window(app, owner)
        .as_ref()
        .and_then(client_bounds)
      else {
        return;
      };
      let anchor = Bounds::new(anchor.origin + viewport.origin, anchor.size);
      show(
        app,
        Slot::Tooltip,
        owner,
        theme::palette(dark),
        Content::Tooltip(content),
        |cx, content| match content {
          Content::Tooltip(content) => tooltip_size(cx, content),
          _ => (0., 0.),
        },
        move |size| Some(place_tooltip(anchor, side, size, viewport)),
      );
    }
  }
}

/// Shows a menu of `entries` in window `owner`'s `slot`, placed by
/// `place` given its size and the window's box. Main thread only, outside a
/// GPUI update.
fn show_menu_at(
  app: &AppHandle,
  slot: Slot,
  owner: &str,
  entries: Vec<MenuEntry>,
  palette: Palette,
  menu_box: MenuBox,
  place: impl FnOnce((f32, f32), Bounds<Pixels>) -> Point<Pixels> + 'static,
) {
  let Some(client) = tauri::Manager::get_window(app, owner)
    .as_ref()
    .and_then(client_bounds)
  else {
    return;
  };
  let viewport = Bounds::new(Point::default(), client.size);
  tauri_plugin_gpui::with_app(|cx| {
    open_in_window(cx, owner, slot, entries, palette, viewport, menu_box, place)
  })
  .warn_on_err("open a menu");
}

/// Opens a menu of `entries` for window `owner` with its corner at `at`
/// (the window's coordinates). Main thread only.
pub fn show_menu(
  app: &AppHandle,
  owner: &str,
  entries: Vec<MenuEntry>,
  anchor: MenuAnchor,
  dark: bool,
) {
  menu_opened();
  hide(Slot::Tooltip);
  hide(Slot::Submenu);
  show_menu_at(
    app,
    Slot::Menu,
    owner,
    entries,
    theme::palette(dark),
    MenuBox {
      at_least: anchor.width(),
      radius: anchor.radius(),
    },
    move |size, screen| anchor.place(size, screen),
  );
}

/// Opens a menu of `entries` for window `owner` below `anchor`, a button in
/// the window's coordinates. Main thread only.
pub fn show_dropdown(
  app: &AppHandle,
  owner: &str,
  entries: Vec<MenuEntry>,
  anchor: Bounds<Pixels>,
  start: bool,
  dark: bool,
) {
  menu_opened();
  hide(Slot::Tooltip);
  hide(Slot::Submenu);
  show_menu_at(
    app,
    Slot::Menu,
    owner,
    entries,
    theme::palette(dark),
    MenuBox::PLAIN,
    move |size, screen| place_dropdown(anchor, size, screen, start),
  );
}

#[cfg(test)]
mod tests {
  use super::*;

  fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(gpui::point(px(x), px(y)), gpui::size(px(w), px(h)))
  }

  /// A close hook and how many times it ran.
  fn counter() -> (Rc<Cell<u32>>, impl FnOnce() + 'static) {
    let ran = Rc::new(Cell::new(0));
    let hook = {
      let ran = ran.clone();
      move || ran.set(ran.get() + 1)
    };
    (ran, hook)
  }

  #[test]
  fn a_menu_tells_its_owner_once_when_it_closes() {
    let (ran, hook) = counter();
    menu_opened();
    on_menu_closed(hook);
    assert_eq!(ran.get(), 0, "still open");
    hide(Slot::Menu);
    assert_eq!(ran.get(), 1);
    hide(Slot::Menu);
    assert_eq!(ran.get(), 1, "only once");
  }

  #[test]
  fn a_menu_replaced_by_another_counts_as_closed() {
    let (first, hook) = counter();
    menu_opened();
    on_menu_closed(hook);
    let (second, hook) = counter();
    menu_opened();
    on_menu_closed(hook);
    assert_eq!((first.get(), second.get()), (1, 0));
    hide(Slot::Menu);
    assert_eq!((first.get(), second.get()), (1, 1));
  }

  #[test]
  fn a_menu_that_never_opened_closes_at_once() {
    let (ran, hook) = counter();
    hide(Slot::Menu);
    on_menu_closed(hook);
    assert_eq!(ran.get(), 1);
  }

  #[test]
  fn places_a_dropdown_under_its_button_by_either_edge() {
    let anchor = bounds(300., 100., 80., 28.);
    let screen = bounds(0., 0., 1400., 900.);
    let size = (160., 120.);
    assert_eq!(
      place_dropdown(anchor, size, screen, false),
      gpui::point(px(220.), px(132.))
    );
    assert_eq!(
      place_dropdown(anchor, size, screen, true),
      gpui::point(px(300.), px(132.))
    );
  }

  #[test]
  fn lets_the_pointer_through_tooltips_only() {
    assert!(!Slot::Tooltip.takes_pointer());
    assert!(Slot::Menu.takes_pointer());
    assert!(Slot::Submenu.takes_pointer());
  }

  #[test]
  fn places_a_right_tooltip_beside_its_row_centered() {
    let at = place_tooltip(
      bounds(100., 200., 260., 32.),
      Side::Right,
      (120., 34.),
      bounds(0., 0., 1400., 900.),
    );
    assert_eq!(at, gpui::point(px(366.), px(199.)));
  }

  #[test]
  fn centers_a_bottom_tooltip_under_its_button() {
    let at = place_tooltip(
      bounds(200., 10., 20., 20.),
      Side::Bottom,
      (100., 34.),
      bounds(0., 0., 1400., 900.),
    );
    assert_eq!(at, gpui::point(px(160.), px(36.)));
  }

  #[test]
  fn shifts_a_tooltip_inside_the_window() {
    let at = place_tooltip(
      bounds(10., 10., 20., 20.),
      Side::Bottom,
      (100., 34.),
      bounds(0., 0., 1400., 900.),
    );
    assert_eq!(at.x, px(5.));
  }

  #[test]
  fn labels_a_tooltip_with_its_lines() {
    let branch = TooltipContent::Branch {
      name: Some("Fix login".into()),
      title: "fix/login".into(),
      target: Some("main".into()),
      conflicted: true,
      pr: Some(PrState::Open),
      scheduled: Some("Scheduled: ready in 2 days".into()),
    };
    assert_eq!(
      branch.label(),
      "Fix login, fix/login → main, Conflicts detected, Scheduled: ready in 2 days, Open"
    );
    let shortcut = TooltipContent::Shortcut {
      text: "Split".into(),
      keys: "⌘D".into(),
    };
    assert_eq!(shortcut.label(), "Split (⌘D)");
  }

  #[test]
  fn wraps_long_tooltip_text_at_spaces() {
    let width = |s: &str| s.chars().count() as f32;
    assert_eq!(wrap_lines("short tip", 20., width), (9., 1));
    assert_eq!(wrap_lines("aaaa bbbb cccc dddd", 10., width), (9., 2));
    // A word longer than the line keeps a line of its own.
    assert_eq!(wrap_lines("a bbbbbbbbbbbb c", 10., width), (12., 3));
  }

  #[test]
  fn flips_a_menu_that_would_leave_the_screen() {
    let screen = bounds(0., 0., 1000., 800.);
    assert_eq!(
      place_menu(gpui::point(px(100.), px(100.)), (200., 300.), screen),
      gpui::point(px(100.), px(100.))
    );
    assert_eq!(
      place_menu(gpui::point(px(900.), px(700.)), (200., 300.), screen),
      gpui::point(px(700.), px(400.))
    );
  }

  #[test]
  fn opens_a_submenu_on_the_left_near_the_screen_edge() {
    let screen = bounds(0., 0., 1000., 800.);
    let trigger = bounds(700., 100., 200., 32.);
    assert_eq!(
      place_submenu(trigger, (150., 100.), screen),
      gpui::point(px(550.), px(100.))
    );
    let trigger = bounds(100., 100., 200., 32.);
    assert_eq!(
      place_submenu(trigger, (150., 100.), screen),
      gpui::point(px(300.), px(100.))
    );
  }

  #[gpui::test]
  fn sizes_a_titled_branch_tooltip(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
      theme::init(cx);
      let branch = |name: Option<&str>| TooltipContent::Branch {
        name: name.map(|n| n.to_string().into()),
        title: "zn/blissful-shannon".into(),
        target: None,
        conflicted: false,
        pr: None,
        scheduled: None,
      };
      let (_, bare) = tooltip_size(cx, &branch(None));
      // The title sits above the branch, `gap-1` apart.
      let (_, titled) = tooltip_size(cx, &branch(Some("Fix spool")));
      assert_eq!(titled, bare + LINE_HEIGHT + 4.);
      // A long title wraps at `max-w-xs`, its lines flush.
      let (width, long) = tooltip_size(cx, &branch(Some(&"word ".repeat(40))));
      assert!(width <= TOOLTIP_MAX_WIDTH);
      assert!(long >= titled + 2. * LINE_HEIGHT);
    });
  }

  #[gpui::test]
  fn sizes_a_scheduled_branch_tooltip(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
      theme::init(cx);
      let branch = |scheduled: Option<&str>| TooltipContent::Branch {
        name: None,
        title: "a".into(),
        target: None,
        conflicted: false,
        pr: None,
        scheduled: scheduled.map(|s| s.to_string().into()),
      };
      let (_, bare) = tooltip_size(cx, &branch(None));
      let line = "Scheduled: ready in 2 days (Dec 23, 10:00:00 AM)";
      let (width, height) = tooltip_size(cx, &branch(Some(line)));
      // Its own line, a clock icon before the text.
      assert_eq!(height, bare + LINE_HEIGHT + 4.);
      assert!(width >= 12. + 6. + text_width(cx, line, theme::SANS_FONT));
    });
  }

  #[gpui::test]
  fn sizes_a_branch_tooltip_with_its_pr_pill(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
      theme::init(cx);
      let branch = |pr| TooltipContent::Branch {
        name: None,
        title: "a".into(),
        target: None,
        conflicted: false,
        pr,
        scheduled: None,
      };
      let (_, bare) = tooltip_size(cx, &branch(None));
      for pr in [
        PrState::Draft,
        PrState::Open,
        PrState::Merged,
        PrState::Closed,
      ] {
        let (width, height) = tooltip_size(cx, &branch(Some(pr)));
        // The pill sits on its own row, as wide as its icon and label.
        assert_eq!(height, bare + LINE_HEIGHT + 4.);
        assert!(width >= pr_pill_width(cx, pr) + 16.);
      }
    });
  }

  #[test]
  fn reads_every_menu_icon() {
    // Every icon a menu item can name.
    let names = [
      "archive",
      "copy",
      "folder-open",
      "folder-plus",
      "folder-search",
      "git-branch",
      "link",
      "pencil",
      "settings",
      "trash-2",
    ];
    for name in names {
      serde_json::from_value::<MenuIcon>(serde_json::json!(name))
        .unwrap_or_else(|e| panic!("{name} does not parse: {e}"));
    }
  }

  #[test]
  fn reads_menu_entries_from_react() {
    let entries: Vec<MenuEntry> = serde_json::from_str(
      r#"[
        {"kind":"item","id":1,"text":"Copy branch name","icon":"git-branch"},
        {"kind":"separator"},
        {"kind":"submenu","text":"Open in…","icon":"folder-open","items":[
          {"kind":"item","id":2,"text":"Open in Zed"}
        ]},
        {"kind":"item","id":3,"text":"Archive Workspace","icon":"archive","destructive":true}
      ]"#,
    )
    .unwrap();
    assert_eq!(
      entries[2],
      MenuEntry::Submenu {
        text: "Open in…".into(),
        icon: Some(MenuIcon::FolderOpen),
        detail: None,
        items: vec![MenuEntry::Item {
          id: 2,
          text: "Open in Zed".into(),
          icon: None,
          destructive: false,
          radio: None,
          check: None,
          shortcut: None,
        }],
      }
    );
    assert_eq!(entry_top(&entries, 2), 1. + 4. + 32. + 9.);
  }

  struct IndicatorRow;

  impl Render for IndicatorRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let palette = theme::palette(true);
      let row = menu_row(
        "row",
        "All teams",
        None,
        palette.popover_foreground,
        &palette,
        false,
      )
      .debug_selector(|| "row".into());
      div().w(px(240.)).child(menu_indicator(
        row,
        Some(radio_dot(palette.popover_foreground)),
      ))
    }
  }

  #[gpui::test]
  fn places_a_radio_dot_in_the_row_inset_not_over_its_text(cx: &mut gpui::TestAppContext) {
    cx.update(theme::init);
    let (_, cx) = cx.add_window_view(|_, _| IndicatorRow);
    cx.run_until_parked();
    let row = cx.debug_bounds("row").expect("row");
    let dot = cx.debug_bounds("menu-indicator").expect("indicator");
    assert_eq!(dot.origin.x, row.origin.x + px(ITEM_PADDING_X));
    assert_eq!(dot.center().y, row.center().y);
  }

  /// Window "main" as the shell draws it: a full-window button, under the
  /// window's in-window menus.
  struct MenuHost {
    clicks: Rc<Cell<u32>>,
  }

  impl Render for MenuHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let clicks = self.clicks.clone();
      div()
        .id("under")
        .size_full()
        .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
        .children(in_window_menus("main"))
    }
  }

  #[gpui::test]
  fn opens_a_menu_inside_its_window_over_what_is_under_it(cx: &mut gpui::TestAppContext) {
    use gpui_testing_library::prelude::*;
    cx.update(theme::init);
    let clicks = Rc::new(Cell::new(0));
    let window = cx.add_window(|_, _| MenuHost {
      clicks: clicks.clone(),
    });
    let screen = gpui_testing_library::Screen::new(cx, window);
    let picked = Rc::new(Cell::new(false));
    let entries = native_entries(vec![NativeMenuItem::item("Close", {
      let picked = picked.clone();
      move |_| picked.set(true)
    })]);
    screen.update(|window, cx| {
      open_in_window(
        cx,
        "main",
        Slot::Menu,
        entries,
        theme::palette(false),
        bounds(0., 0., 800., 600.),
        MenuBox::PLAIN,
        |size, viewport| place_menu(gpui::point(px(100.), px(50.)), size, viewport),
      );
      window.refresh();
    });
    screen.redraw();
    let item = screen.get_by_role(by::role(gpui::Role::MenuItem).name("Close"));
    assert_eq!(item.bounds().origin.x, px(100. + 1. + MENU_PADDING));
    screen.user().click(&item);
    screen.run_until_parked();
    screen.redraw();
    assert!(picked.get());
    assert_eq!(clicks.get(), 0, "the menu covers what is under it");
    assert!(
      screen
        .query_by_role(by::role(gpui::Role::MenuItem).name("Close"))
        .is_none(),
      "a pick closes the menu"
    );
  }

  #[test]
  fn builds_labels_radio_items_and_submenu_details() {
    let entries = native_entries(vec![
      NativeMenuItem::Label("Filter by".into()),
      NativeMenuItem::Separator,
      NativeMenuItem::submenu(
        "Assignee",
        Some("Ada".into()),
        vec![
          NativeMenuItem::item("Any", |_| {}).radio(false),
          NativeMenuItem::item("Ada", |_| {}).radio(true),
        ],
      ),
    ]);
    assert_eq!(
      entries[0],
      MenuEntry::Label {
        text: "Filter by".into()
      }
    );
    let MenuEntry::Submenu { detail, items, .. } = &entries[2] else {
      panic!("a submenu");
    };
    assert_eq!(detail.as_deref(), Some("Ada"));
    let radios: Vec<_> = items
      .iter()
      .map(|item| match item {
        MenuEntry::Item { radio, .. } => *radio,
        _ => None,
      })
      .collect();
    assert_eq!(radios, [Some(false), Some(true)]);
    assert_eq!(entry_top(&entries, 2), 1. + 4. + 32. + 9.);
  }

  #[test]
  fn toggles_a_checkbox_item_in_a_submenu() {
    let mut entries = native_entries(vec![NativeMenuItem::submenu(
      "View",
      None,
      vec![
        NativeMenuItem::item("Generated files", |_| {}).check(true),
        NativeMenuItem::item("Committed", |_| {}),
      ],
    )]);
    let MenuEntry::Submenu { items, .. } = &entries[0] else {
      panic!("{entries:?}");
    };
    let id = match &items[0] {
      MenuEntry::Item { id, .. } => *id,
      other => panic!("{other:?}"),
    };
    toggle_check(&mut entries, id);
    let MenuEntry::Submenu { items, .. } = &entries[0] else {
      panic!("{entries:?}");
    };
    let checks: Vec<_> = items
      .iter()
      .map(|e| match e {
        MenuEntry::Item { check, .. } => *check,
        _ => None,
      })
      .collect();
    assert_eq!(checks, [Some(false), None]);
  }
}
