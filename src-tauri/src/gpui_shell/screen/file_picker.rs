//! `FilePicker`: the "Jump to File" dialog, a search over the file indexes
//! of the workspace and the project's other repositories. It covers the whole window, sidebar included, as React's
//! `Command.Dialog` does.

use crate::gpui_shell::ui::radius;
use crate::gpui_shell::ui::zpx;
use crate::result_ext::ResultExt;
use std::{sync::Arc, time::Duration};
use treq_ui::SelectorExt as _;

use gpui_kit::component::input::{Escape, InputEvent, InputState, MoveDown, MoveUp};
use tauri_plugin_gpui::gpui::{
  self, anchored, deferred, div, point, prelude::*, px, Context, Entity, EventEmitter,
  SharedString, Subscription, Task, Window,
};

use super::code_data::CodeHost;
use crate::gpui_shell::{
  theme,
  ui::{self, TextSize},
};

/// Which files the picker searches.
#[derive(Debug, Clone, PartialEq)]
pub struct Scope {
  pub repo_path: String,
  pub workspace_id: Option<i64>,
  /// The checkout to index (workspace or repository root).
  pub workspace_path: String,
  /// The project's other repositories, each searched at its root.
  pub linked: Vec<String>,
  /// What it opens searching for.
  pub query: String,
}

/// A search result: a file and the repository it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
  pub repo_path: String,
  /// Relative to the checkout searched.
  pub path: String,
}

impl Hit {
  /// The repository's folder name, shown under the path.
  fn repo_name(&self) -> &str {
    let trimmed = self.repo_path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed)
  }
}

/// Takes each repository's results in turn, so every repository's best
/// matches come first, until `limit`.
fn interleave(lists: Vec<Vec<Hit>>, limit: usize) -> Vec<Hit> {
  let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
  let mut hits = Vec::new();
  while hits.len() < limit {
    let before = hits.len();
    hits.extend(lists.iter_mut().filter_map(Iterator::next));
    if hits.len() == before {
      break;
    }
  }
  hits.truncate(limit);
  hits
}

pub enum FilePickerEvent {
  Selected(Hit),
  Dismissed,
}

/// The most results a search shows.
const LIMIT: usize = 50;

pub struct FilePicker {
  host: Arc<dyn CodeHost>,
  scope: Scope,
  dark: bool,
  input: Option<Entity<InputState>>,
  pub(super) query: String,
  pub(super) results: Vec<Hit>,
  pub(super) selected: usize,
  _search: Option<Task<()>>,
  _subscription: Option<Subscription>,
}

impl EventEmitter<FilePickerEvent> for FilePicker {}

impl FilePicker {
  pub fn new(host: Arc<dyn CodeHost>, scope: Scope, dark: bool, cx: &mut Context<Self>) -> Self {
    let query = scope.query.clone();
    let mut this = Self {
      host,
      scope,
      dark,
      input: None,
      query: String::new(),
      results: Vec::new(),
      selected: 0,
      _search: None,
      _subscription: None,
    };
    this.search(query, cx);
    this
  }

  /// Searches for `query` once typing pauses, if the host wants a pause (an
  /// empty one searches at once: the picker opening, or the query cleared).
  /// The shown results stay until the new ones arrive.
  pub(super) fn search(&mut self, query: String, cx: &mut Context<Self>) {
    self.query = query.clone();
    let host = self.host.clone();
    let scope = &self.scope;
    // The repository on screen searches its checkout; the others, their root.
    let roots: Vec<(String, Option<i64>, String)> = std::iter::once((
      scope.repo_path.clone(),
      scope.workspace_id,
      scope.workspace_path.clone(),
    ))
    .chain(
      scope
        .linked
        .iter()
        .map(|repo| (repo.clone(), None, repo.clone())),
    )
    .collect();
    let delay = if query.trim().is_empty() {
      Duration::ZERO
    } else {
      roots
        .iter()
        .map(|(repo, ..)| host.file_search_delay(repo))
        .max()
        .unwrap_or_default()
    };
    self._search = Some(cx.spawn(async move |this, cx| {
      if !delay.is_zero() {
        cx.background_executor().timer(delay).await;
      }
      let searches = roots.into_iter().map(|(repo, workspace_id, checkout)| {
        let (host, query) = (host.clone(), query.clone());
        cx.background_spawn(async move {
          let paths = host
            .search_files(&repo, workspace_id, &checkout, &query, LIMIT)
            .unwrap_or_default();
          paths
            .into_iter()
            .map(|path| Hit {
              repo_path: repo.clone(),
              path,
            })
            .collect::<Vec<_>>()
        })
      });
      let results = interleave(futures::future::join_all(searches).await, LIMIT);
      this
        .update(cx, |picker, cx| {
          picker.results = results;
          picker.selected = 0;
          cx.notify();
        })
        .ignore_closed();
    }));
  }

  pub(super) fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
    if let Some(hit) = self.results.get(index) {
      cx.emit(FilePickerEvent::Selected(hit.clone()));
    }
  }

  pub(super) fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
    let len = self.results.len() as isize;
    if len > 0 {
      self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
      cx.notify();
    }
  }

  fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
    if let Some(input) = &self.input {
      return input.clone();
    }
    let query = self.query.clone();
    let input = cx.new(|cx| {
      let mut input = InputState::new(window, cx).placeholder("Go to file…");
      input.set_value(query, window, cx);
      input
    });
    input.update(cx, |input, cx| input.focus(window, cx));
    self._subscription =
      Some(cx.subscribe(
        &input,
        |picker, input, event: &InputEvent, cx| match event {
          InputEvent::Change => {
            let query = input.read(cx).value().to_string();
            picker.search(query, cx);
          }
          InputEvent::PressEnter { .. } => picker.choose(picker.selected, cx),
          _ => {}
        },
      ));
    self.input = Some(input.clone());
    input
  }
}

impl Render for FilePicker {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let p = theme::palette(self.dark);
    let input = self.input(window, cx);
    let viewport = window.viewport_size();
    let width = viewport.width * 0.4;
    let selected = self.selected;
    let list = if self.results.is_empty() {
      if self.query.trim().is_empty() {
        ui::text(div(), TextSize::Sm)
          .px_4()
          .py_8()
          .text_center()
          .text_color(p.muted_foreground)
          .child("Type to search files…")
          .into_any_element()
      } else {
        ui::EmptyState::new("file-picker-empty", "No files match", &p)
          .icon(theme::ICON_FILE_SEARCH)
          .message("Try part of the file name or its folder.")
          .into_any_element()
      }
    } else {
      div()
        .children(self.results.iter().enumerate().map(|(i, hit)| {
          let id = SharedString::from(format!("file-picker-item-{i}"));
          ui::Row::new(id, &p)
            .role(gpui::Role::ListBoxOption)
            .label(format!("{}, {}", hit.path, hit.repo_name()))
            .selected(i == selected)
            .density(ui::RowDensity::Default)
            .px_3()
            .mx_2()
            .rounded(radius::MD)
            .gap_3()
            .leading(ui::icon(theme::ICON_FILE_TEXT, 16., p.muted_foreground))
            .child(
              ui::text(div(), TextSize::Code)
                .font_family(theme::MONO_FONT)
                .min_w_0()
                .truncate()
                .child(hit.path.clone()),
            )
            .trailing(
              ui::text(div(), TextSize::Code)
                .font_family(theme::MONO_FONT)
                .flex_shrink_0()
                .text_color(p.muted_foreground)
                .child(hit.repo_name().to_string()),
            )
            .on_click(cx.listener(move |picker, _, _, cx| picker.choose(i, cx)))
        }))
        .into_any_element()
    };
    let dialog = div()
      .selector("file-picker")
      .w(width)
      .map(|el| ui::floating(el, &p))
      .bg(p.background)
      .text_color(p.foreground)
      .overflow_hidden()
      .occlude()
      .capture_action(cx.listener(|picker, _: &MoveDown, _, cx| {
        picker.step(1, cx);
        cx.stop_propagation();
      }))
      .capture_action(cx.listener(|picker, _: &MoveUp, _, cx| {
        picker.step(-1, cx);
        cx.stop_propagation();
      }))
      .capture_action(cx.listener(|_, _: &Escape, _, cx| {
        cx.emit(FilePickerEvent::Dismissed);
        cx.stop_propagation();
      }))
      .child(
        ui::text(div(), TextSize::Sm)
          .flex()
          .items_center()
          .h(zpx(48.))
          .px_3()
          .border_b_1()
          .border_color(p.border)
          .child(ui::input(&input).appearance(false).bordered(false).flex_1()),
      )
      .child(
        div()
          .id("file-picker-list")
          .max_h(zpx(300.))
          .overflow_y_scroll()
          .py_2()
          .child(list),
      )
      .child(
        ui::text(div(), TextSize::Sm)
          .border_t_1()
          .border_color(p.border)
          .px_3()
          .py_2()
          .flex()
          .items_center()
          .gap_3()
          .text_color(p.muted_foreground)
          .child(
            div()
              .flex()
              .gap_1()
              .child(ui::Kbd::new("↑↓", &p))
              .child("Navigate"),
          )
          .child(
            div()
              .flex()
              .gap_1()
              .child(ui::Kbd::new("↵", &p))
              .child("Open"),
          )
          .child(
            div()
              .flex()
              .gap_1()
              .child(ui::Kbd::new("Esc", &p))
              .child("Close"),
          ),
      );
    deferred(
      anchored().position(point(px(0.), px(0.))).child(
        div()
          .id("file-picker-backdrop")
          // A dismiss target, not a control.
          .cursor_default()
          .w(viewport.width)
          .h(viewport.height)
          .bg(p.scrim())
          .flex()
          .items_center()
          .justify_center()
          .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.emit(FilePickerEvent::Dismissed)),
          )
          .child(dialog),
      ),
    )
    .with_priority(2)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn hit(repo: &str, path: &str) -> Hit {
    Hit {
      repo_path: repo.into(),
      path: path.into(),
    }
  }

  #[test]
  fn takes_each_repos_results_in_turn() {
    let lists = vec![
      vec![hit("/a", "1"), hit("/a", "2"), hit("/a", "3")],
      vec![hit("/b", "1")],
    ];
    let paths: Vec<_> = interleave(lists, 3)
      .into_iter()
      .map(|h| format!("{}{}", h.repo_path, h.path))
      .collect();
    assert_eq!(paths, ["/a1", "/b1", "/a2"]);
  }

  #[test]
  fn names_the_repo_by_its_folder() {
    assert_eq!(hit("/code/treq/", "x").repo_name(), "treq");
    assert_eq!(hit("C:\\code\\svc", "x").repo_name(), "svc");
  }
}
