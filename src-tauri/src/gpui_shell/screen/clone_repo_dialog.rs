//! The palette's Clone repository dialog: clones a URL or `owner/name` into
//! a saved project, in that project's clone folder, else the app's
//! (`core::projects::clone_into_project`).

use crate::gpui_shell::ui::zpx;
use crate::result_ext::ResultExt;
use std::sync::Arc;
use treq_ui::SelectorExt as _;

use gpui_kit::component::input::{InputEvent, InputState};
use serde::Deserialize;
use tauri_plugin_gpui::gpui::{
  deferred, div, prelude::*, AnyElement, Context, Entity, FocusHandle, FontWeight, Role,
  Subscription, Window,
};

use super::{
  workspace_data::WorkspaceHost,
  workspace_dialog_data::{CloneTarget, WorkspaceDialogHost},
  workspace_modal::press,
  ActionSink,
};
use crate::gpui_shell::{
  native::{NativeEvent, ToastTone},
  theme,
  ui::{self, Button, TextSize},
};

/// What the window model sends for the dialog (`snapshots::workspace_modal`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneRepoRoute {
  /// This window's saved project, picked first.
  pub project_id: Option<String>,
}

const NO_PROJECTS: &str = "Save a project first, then clone into it.";

/// Where `spec` lands inside `dir`: `<dir>/<owner>/<repo>`, as typed.
fn destination(dir: &str, spec: &str) -> Option<String> {
  let id = crate::core::projects::managed_clone_path(std::path::Path::new(""), spec.trim())?;
  let rest: Vec<String> = id
    .iter()
    .skip(1)
    .map(|p| p.to_string_lossy().to_string())
    .collect();
  Some(format!(
    "{}/{}",
    dir.trim().trim_end_matches(['/', '\\']),
    rest.join("/")
  ))
}

pub struct CloneRepoDialog {
  host: Arc<dyn WorkspaceDialogHost>,
  sink: ActionSink,
  dark: bool,
  focus: FocusHandle,
  input: Option<Entity<InputState>>,
  spec: String,
  targets: Vec<CloneTarget>,
  selected: Option<String>,
  menu_open: bool,
  pending: bool,
  error: String,
  pub(super) dismissed: bool,
  _subscription: Option<Subscription>,
}

impl CloneRepoDialog {
  pub fn new(
    route: CloneRepoRoute,
    host: Arc<dyn WorkspaceDialogHost>,
    sink: ActionSink,
    dark: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    let targets = host.clone_targets();
    let selected = route
      .project_id
      .filter(|id| targets.iter().any(|t| &t.id == id))
      .or_else(|| targets.first().map(|t| t.id.clone()));
    Self {
      host,
      sink,
      dark,
      focus: cx.focus_handle(),
      input: None,
      spec: String::new(),
      targets,
      selected,
      menu_open: false,
      pending: false,
      error: String::new(),
      dismissed: false,
      _subscription: None,
    }
  }

  pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
    if self.dark != dark {
      self.dark = dark;
      cx.notify();
    }
  }

  fn target(&self) -> Option<&CloneTarget> {
    let id = self.selected.as_ref()?;
    self.targets.iter().find(|t| &t.id == id)
  }

  fn can_submit(&self) -> bool {
    !self.spec.trim().is_empty() && self.target().is_some() && !self.pending
  }

  fn close(&mut self, cx: &mut Context<Self>) {
    self.dismissed = true;
    press(&self.sink, "cloneRepo.close", cx);
    cx.notify();
  }

  fn submit(&mut self, cx: &mut Context<Self>) {
    if !self.can_submit() {
      return;
    }
    let Some(target) = self.target().cloned() else {
      return;
    };
    let spec = self.spec.trim().to_string();
    self.pending = true;
    self.error.clear();
    cx.notify();
    let host = self.host.clone();
    cx.spawn(async move |this, cx| {
      let result = cx
        .background_spawn({
          let (host, id, spec) = (host.clone(), target.id.clone(), spec.clone());
          async move { host.clone_into_project(&id, &spec) }
        })
        .await;
      this
        .update(cx, |view, cx| {
          view.pending = false;
          match result {
            Ok(added) => {
              let verb = if added.cloned { "Cloned" } else { "Added" };
              WorkspaceHost::notify(
                &*view.host,
                NativeEvent::Toast {
                  title: format!("{verb} {spec} into {}", target.name),
                  description: added.path,
                  tone: ToastTone::Success,
                  action: None,
                },
              );
              view.dismissed = true;
              press(&view.sink, "cloneRepo.done", cx);
            }
            Err(err) => view.error = err,
          }
          cx.notify();
        })
        .ignore_closed();
    })
    .detach();
  }

  fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
    if let Some(input) = &self.input {
      return input.clone();
    }
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo or a clone URL"));
    input.update(cx, |input, cx| input.focus(window, cx));
    self._subscription = Some(cx.subscribe(
      &input,
      |view, input, event: &InputEvent, cx| match event {
        InputEvent::Change => {
          view.spec = input.read(cx).value().to_string();
          view.error.clear();
          cx.notify();
        }
        InputEvent::PressEnter { .. } => view.submit(cx),
        _ => {}
      },
    ));
    self.input = Some(input.clone());
    input
  }

  fn project_select(&mut self, p: &theme::Palette, cx: &mut Context<Self>) -> AnyElement {
    let current = self.target().map_or(String::new(), |t| t.name.clone());
    let menu = self.menu_open.then(|| {
      let panel = super::code::menu_panel("clone-repo-project-menu", p)
        .top(zpx(36.))
        .left_0()
        .right_0()
        .children(self.targets.iter().map(|t| {
          let checked = self.selected.as_deref() == Some(t.id.as_str());
          let id = t.id.clone();
          ui::MenuItem::new(format!("clone-repo-project-{}", t.id), t.name.clone(), p)
            .checked(checked)
            .aria_selected(checked)
            .on_click(cx.listener(move |view, _, _, cx| {
              view.selected = Some(id.clone());
              view.menu_open = false;
              cx.notify();
            }))
        }))
        .on_mouse_down_out(cx.listener(|view, _, _, cx| {
          if view.menu_open {
            view.menu_open = false;
            cx.notify();
          }
        }));
      deferred(panel).with_priority(3)
    });
    div()
      .relative()
      .w_full()
      .child(
        div()
          .selector("clone-repo-project")
          .role(Role::ComboBox)
          .aria_label("Project")
          .aria_value(current.clone())
          .aria_expanded(self.menu_open)
          .w_full()
          .cursor_pointer()
          .child(
            ui::Picker::new("clone-repo-project-picker", p)
              .value(current)
              .open(self.menu_open),
          )
          .on_click(cx.listener(|view, _, _, cx| {
            view.menu_open = !view.menu_open;
            cx.notify();
          })),
      )
      .children(menu)
      .into_any_element()
  }
}

impl Render for CloneRepoDialog {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    if self.dismissed {
      return div().into_any_element();
    }
    let p = theme::palette(self.dark);
    let input = self.input(window, cx);
    let (pending, can_submit) = (self.pending, self.can_submit());
    let row = |label: &'static str, control: AnyElement| {
      div()
        .flex()
        .items_start()
        .gap_4()
        .child(
          ui::text(div(), TextSize::Sm)
            .w(zpx(96.))
            .flex_none()
            .h(zpx(32.))
            .flex()
            .items_center()
            .font_weight(FontWeight::MEDIUM)
            .child(label),
        )
        .child(div().flex_1().min_w_0().child(control))
    };
    let hint = match self.target() {
      None => NO_PROJECTS.to_string(),
      Some(t) => match destination(&t.dir, &self.spec) {
        Some(path) => format!("Clones into {path}"),
        None => format!("Clones into {}", t.dir),
      },
    };
    let project = (!self.targets.is_empty()).then(|| row("Project", self.project_select(&p, cx)));
    let repository = row(
      "Repository",
      div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
          div()
            .selector("clone-repo-spec")
            .w_full()
            .child(Styled::h(ui::input(&input).disabled(pending), zpx(32.))),
        )
        .child(
          ui::text(div(), TextSize::Sm)
            .selector("clone-repo-hint")
            .role(Role::Status)
            .aria_label(hint.clone())
            .text_color(p.muted_foreground)
            .child(hint),
        )
        .into_any_element(),
    );
    ui::Dialog::new("clone-repo-dialog", &p)
      .overlay(window.viewport_size())
      .width(520.)
      .title("Clone repository")
      .description("A repository already on this machine is added as is, without cloning again.")
      .focus(&self.focus)
      .on_close(ui::handler(cx, |view, _, cx| view.close(cx)))
      .on_primary(ui::handler(cx, |view, _, cx| view.submit(cx)))
      .primary_disabled(!can_submit)
      .child(
        div()
          .flex()
          .flex_col()
          .gap_3()
          .py_4()
          .children(project)
          .child(repository)
          .when(!self.error.is_empty(), |this| {
            this.child(
              ui::text(div(), TextSize::Sm)
                .selector("clone-repo-error")
                .role(Role::Status)
                .aria_label(self.error.clone())
                .text_color(p.destructive)
                .child(self.error.clone()),
            )
          }),
      )
      .footer(vec![Button::new("clone-repo-submit", &p)
        .disabled(!can_submit)
        .label(if pending { "Cloning…" } else { "Clone" })
        .on_click(cx.listener(|view, _, _, cx| view.submit(cx)))
        .into_any_element()])
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::destination;

  #[test]
  fn destination_nests_owner_and_repo_under_the_folder() {
    assert_eq!(
      destination("~/code/", "git@github.com:acme/api.git").as_deref(),
      Some("~/code/acme/api")
    );
    assert_eq!(
      destination("/c", "https://gitlab.com/a/b/c").as_deref(),
      Some("/c/a/b/c")
    );
    assert_eq!(destination("/c", "not a repo"), None);
  }
}
