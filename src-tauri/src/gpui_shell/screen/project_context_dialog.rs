//! The Project instructions dialog: the prompt every agent in the project's
//! windows starts with, and the files, folders or URLs they may read
//! (`core::projects::set_context`). It also sets the path of the project's
//! devcontainer.json.

use crate::gpui_shell::ui::zpx;
use crate::result_ext::ResultExt;
use std::sync::Arc;
use treq_ui::SelectorExt as _;

use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use serde::Deserialize;
use tauri_plugin_gpui::gpui::{
  div, prelude::*, Context, Entity, ExternalPaths, FocusHandle, FontWeight, Role, Subscription,
  Window,
};

use super::{
  settings::{devcontainer_control, DEVCONTAINER_LABEL, DEVCONTAINER_PLACEHOLDER},
  workspace_data::WorkspaceHost,
  workspace_dialog_data::WorkspaceDialogHost,
  workspace_modal::press,
  ActionSink,
};
use crate::gpui_shell::{
  native::{NativeEvent, ToastTone},
  theme,
  ui::{self, Button, TextSize, Variant},
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContextRoute {
  pub repo_path: String,
  pub name: String,
  pub prompt: String,
  pub context_paths: Vec<String>,
}

/// `text` with `added` appended one per line, skipping paths it lists already.
pub(super) fn append_paths(text: &str, added: &[String]) -> String {
  let mut lines = parse_paths(text);
  for path in added.iter().map(|p| p.trim()) {
    if !path.is_empty() && !lines.iter().any(|l| l == path) {
      lines.push(path.to_string());
    }
  }
  lines.join("\n")
}

/// One context path per line, trimmed, blank lines dropped.
pub(super) fn parse_paths(text: &str) -> Vec<String> {
  text
    .lines()
    .map(str::trim)
    .filter(|l| !l.is_empty())
    .map(str::to_string)
    .collect()
}

pub struct ProjectContextDialog {
  route: ProjectContextRoute,
  host: Arc<dyn WorkspaceDialogHost>,
  sink: ActionSink,
  dark: bool,
  focus: FocusHandle,
  fields: Option<(Entity<TextareaState>, Entity<TextareaState>)>,
  pub(super) prompt: String,
  pub(super) paths: String,
  pub(super) pending: bool,
  pub(super) error: String,
  /// The project's devcontainer.json: as stored, and as typed. `None` while
  /// the preview is off.
  devcontainer: Option<(String, String)>,
  devcontainer_input: Option<Entity<InputState>>,
  pub(super) dismissed: bool,
  _subscriptions: Vec<Subscription>,
}

impl ProjectContextDialog {
  pub fn new(
    route: ProjectContextRoute,
    host: Arc<dyn WorkspaceDialogHost>,
    sink: ActionSink,
    dark: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    Self {
      prompt: route.prompt.clone(),
      paths: route.context_paths.join("\n"),
      devcontainer: host.project_devcontainer().map(|path| (path.clone(), path)),
      devcontainer_input: None,
      route,
      host,
      sink,
      dark,
      focus: cx.focus_handle(),
      fields: None,
      pending: false,
      error: String::new(),
      dismissed: false,
      _subscriptions: Vec::new(),
    }
  }

  pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
    if self.dark != dark {
      self.dark = dark;
      cx.notify();
    }
  }

  fn close(&mut self, cx: &mut Context<Self>) {
    self.dismissed = true;
    press(&self.sink, "projectContext.close", cx);
    cx.notify();
  }

  /// Adds dropped or picked files to the context box.
  fn add_paths(&mut self, added: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
    if added.is_empty() {
      return;
    }
    self.paths = append_paths(&self.paths, &added);
    if let Some((_, input)) = &self.fields {
      let value = self.paths.clone();
      input.update(cx, |input, cx| input.set_value(value, window, cx));
    }
    cx.notify();
  }

  /// "Add files…": the system file picker; the picks join the context box.
  fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let host = self.host.clone();
    cx.spawn_in(window, async move |this, cx| {
      let files = cx
        .background_spawn(async move { host.pick_context_files() })
        .await;
      if let Some(files) = files {
        this
          .update_in(cx, |view, window, cx| view.add_paths(files, window, cx))
          .ignore_closed();
      }
    })
    .detach();
  }

  /// "Choose file…": the pick becomes the devcontainer path.
  fn pick_devcontainer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let host = self.host.clone();
    cx.spawn_in(window, async move |this, cx| {
      let picked = cx
        .background_spawn(async move { host.pick_project_devcontainer() })
        .await;
      this
        .update_in(cx, |view, window, cx| {
          if let (Some(path), Some((_, typed)), Some(input)) =
            (picked, &mut view.devcontainer, &view.devcontainer_input)
          {
            typed.clone_from(&path);
            input.update(cx, |input, cx| input.set_value(path, window, cx));
          }
        })
        .ignore_closed();
    })
    .detach();
  }

  fn submit(&mut self, cx: &mut Context<Self>) {
    if self.pending {
      return;
    }
    self.pending = true;
    cx.notify();
    let (host, prompt, paths) = (
      self.host.clone(),
      self.prompt.clone(),
      parse_paths(&self.paths),
    );
    // Only an edited path is checked: the file may have gone since.
    let devcontainer = self
      .devcontainer
      .as_ref()
      .and_then(|(stored, typed)| (stored != typed).then(|| typed.clone()));
    cx.spawn(async move |this, cx| {
      let result = cx
        .background_spawn({
          let host = host.clone();
          async move {
            if let Some(path) = devcontainer {
              host.set_project_devcontainer(&path)?;
            }
            host.set_project_context(&prompt, &paths)
          }
        })
        .await;
      this
        .update(cx, |view, cx| {
          view.pending = false;
          match result {
            Ok(()) => {
              WorkspaceHost::notify(
                &*view.host,
                NativeEvent::Toast {
                  title: "Saved project instructions".into(),
                  description: "Agents started from now on get them.".into(),
                  tone: ToastTone::Success,
                  action: None,
                },
              );
              view.close(cx);
            }
            Err(err) => view.error = err,
          }
          cx.notify();
        })
        .ignore_closed();
    })
    .detach();
  }

  fn fields(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> (Entity<TextareaState>, Entity<TextareaState>) {
    if let Some(fields) = &self.fields {
      return fields.clone();
    }
    let area =
      |value: &str, placeholder: &str, rows: usize, window: &mut Window, cx: &mut Context<Self>| {
        let (value, placeholder) = (value.to_string(), placeholder.to_string());
        cx.new(|cx| {
          TextareaState::new(window, cx)
            .auto_grow(rows, 12)
            .placeholder(placeholder)
            .default_value(value)
        })
      };
    let prompt = area(
      &self.prompt,
      "e.g., Use pnpm. Keep the API and web client in sync.",
      4,
      window,
      cx,
    );
    let paths = area(
      &self.paths,
      "One per line: a file, a folder or a URL",
      3,
      window,
      cx,
    );
    prompt.update(cx, |input, cx| input.focus(window, cx));
    self._subscriptions.push(
      cx.subscribe(&prompt, |view, input, event: &InputEvent, cx| {
        if let InputEvent::Change = event {
          view.prompt = input.read(cx).value().to_string();
          cx.notify();
        }
      }),
    );
    self
      ._subscriptions
      .push(cx.subscribe(&paths, |view, input, event: &InputEvent, cx| {
        if let InputEvent::Change = event {
          view.paths = input.read(cx).value().to_string();
          cx.notify();
        }
      }));
    self.fields = Some((prompt.clone(), paths.clone()));
    (prompt, paths)
  }
}

impl ProjectContextDialog {
  /// The devcontainer path's field, while the preview is on.
  fn devcontainer_field(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<Entity<InputState>> {
    let (stored, _) = self.devcontainer.as_ref()?;
    if self.devcontainer_input.is_none() {
      let stored = stored.clone();
      let input = cx.new(|cx| {
        InputState::new(window, cx)
          .placeholder(DEVCONTAINER_PLACEHOLDER)
          .default_value(stored)
      });
      self
        ._subscriptions
        .push(cx.subscribe(&input, |view, input, event: &InputEvent, cx| {
          if let (InputEvent::Change, Some((_, typed))) = (event, &mut view.devcontainer) {
            *typed = input.read(cx).value().to_string();
          }
        }));
      self.devcontainer_input = Some(input);
    }
    self.devcontainer_input.clone()
  }
}

impl Render for ProjectContextDialog {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    if self.dismissed {
      return div().into_any_element();
    }
    let p = theme::palette(self.dark);
    let (prompt, paths) = self.fields(window, cx);
    let devcontainer = self.devcontainer_field(window, cx);
    let pending = self.pending;
    let label = |text: &'static str| {
      ui::text(div(), TextSize::Sm)
        .font_weight(FontWeight::MEDIUM)
        .child(text)
    };
    ui::Dialog::new("project-context-dialog", &p)
      .overlay(window.viewport_size())
      .width(560.)
      .title(format!("{} instructions", self.route.name))
      .description("Every agent started in this project's windows gets these instructions and may read these paths.")
      .focus(&self.focus)
      .on_close(ui::handler(cx, |view, _, cx| view.close(cx)))
      .child(
        div()
          .flex()
          .flex_col()
          .gap_3()
          .py_4()
          .child(label("Instructions"))
          .child(
            div()
              .selector("project-context-prompt")
              .min_h(zpx(90.))
              .child(ui::text(Textarea::new(&prompt), TextSize::Sm)),
          )
          .child(
            div()
              .flex()
              .items_center()
              .justify_between()
              .child(label("Context files and links"))
              .child(
                Button::new("project-context-add-files", &p)
                  .variant(Variant::Outline)
                  .icon(theme::ICON_PAPERCLIP, 14.)
                  .label("Add files…")
                  .on_click(cx.listener(|view, _, window, cx| view.pick(window, cx))),
              ),
          )
          .child(
            div()
              .selector("project-context-paths")
              .min_h(zpx(70.))
              .rounded_md()
              .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_1().border_color(p.primary)
              })
              .on_drop(cx.listener(|view, paths: &ExternalPaths, window, cx| {
                let added = paths
                  .paths()
                  .iter()
                  .map(|p| p.to_string_lossy().to_string())
                  .collect();
                view.add_paths(added, window, cx);
              }))
              .child(ui::text(Textarea::new(&paths), TextSize::Sm)),
          )
          .child(
            ui::text(div(), TextSize::Sm)
              .text_color(p.muted_foreground)
              .child("Drop files here, pick them with Add files…, or type a path or URL per line."),
          )
          .when_some(devcontainer, |this, input| {
            this
              .child(label(DEVCONTAINER_LABEL))
              .child(devcontainer_control(
                "project-context-devcontainer",
                &input,
                &p,
                cx.listener(|view, _, window, cx| view.pick_devcontainer(window, cx)),
              ))
              .child(
                ui::text(div(), TextSize::Sm)
                  .text_color(p.muted_foreground)
                  .child("Used by the project's repositories that have no devcontainer.json of their own. Not shared with your team."),
              )
          })
          .when(!self.error.is_empty(), |this| {
            this.child(
              ui::text(div(), TextSize::Sm)
                .selector("project-context-error")
                .role(Role::Alert)
                .aria_label(self.error.clone())
                .text_color(p.destructive)
                .child(self.error.clone())
                .test_support(),
            )
          }),
      )
      .footer([
        Button::new("project-context-save", &p)
          .disabled(pending)
          .label(if pending { "Saving…" } else { "Save" })
          .on_click(cx.listener(|view, _, _, cx| view.submit(cx)))
          .into_any_element(),
      ])
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::parse_paths;

  #[test]
  fn appends_new_paths_once() {
    assert_eq!(
      super::append_paths("/a.md\n", &["/b.md".into(), "/a.md".into()]),
      "/a.md\n/b.md"
    );
  }

  #[test]
  fn parses_one_path_per_line() {
    assert_eq!(
      parse_paths(" /docs/a.md\n\n https://x.dev \n"),
      ["/docs/a.md", "https://x.dev"]
    );
  }

  /// Dropped paths come in with stray spaces: they join trimmed, once.
  #[test]
  fn appending_a_spaced_path_twice_adds_it_once() {
    let once = super::append_paths("", &[" /a b.md ".into()]);
    assert_eq!(once, "/a b.md");
    assert_eq!(super::append_paths(&once, &[" /a b.md ".into()]), once);
  }

  mod props {
    use super::super::{append_paths, parse_paths};
    use crate::test_repo::proptest_config;
    use proptest::prelude::*;

    fn path() -> impl Strategy<Value = String> {
      prop_oneof![
        3 => "[ ]{0,2}[a-z/._-]{0,8}[ ]{0,2}",
        1 => "[^\\n\\r]{0,8}",
        1 => prop::sample::select(vec!["", " ", "/a.md", "https://x.dev", "日本/ö.md", "🚀"])
          .prop_map(str::to_string),
      ]
    }

    proptest! {
      #![proptest_config(proptest_config(64))]

      #[test]
      fn appending_is_idempotent_and_keeps_what_was_there(
        lines in prop::collection::vec(path(), 0..6),
        added in prop::collection::vec(path(), 0..6),
      ) {
        let text = lines.join("\n");
        let once = append_paths(&text, &added);
        prop_assert_eq!(&append_paths(&once, &added), &once);
        let parsed = parse_paths(&once);
        // What the box held stays first, in order.
        prop_assert!(parsed.starts_with(&parse_paths(&text)));
        // Each added path is there, once more than the box held it.
        for path in added.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
          let had = parse_paths(&text).iter().filter(|l| *l == path).count();
          let has = parsed.iter().filter(|l| *l == path).count();
          prop_assert_eq!(has, had.max(1), "{}", path);
        }
        // Parsing is a fixed point: no blank or untrimmed lines.
        prop_assert!(parsed.iter().all(|l| !l.is_empty() && l.trim() == l));
        prop_assert_eq!(parse_paths(&parsed.join("\n")), parsed);
      }
    }
  }
}
