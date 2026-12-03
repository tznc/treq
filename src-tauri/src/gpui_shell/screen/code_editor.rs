//! A code editor over a file's text, shared by the diff and the file browser.

use gpui_kit::component::input::{Editor, EditorState};
use tauri_plugin_gpui::gpui::{div, prelude::*, Context, Entity, EventEmitter, Window};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CodeEditorEvent {
  Save { text: String, close: bool },
  Close,
}

pub(super) struct CodeEditor {
  path: String,
  state: Entity<EditorState>,
}

impl EventEmitter<CodeEditorEvent> for CodeEditor {}

impl CodeEditor {
  pub(super) fn new(
    path: &str,
    text: &str,
    _line: u32,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let text = text.to_string();
    let state = cx.new(|cx| EditorState::new(window, cx).default_value(text));
    Self {
      path: path.to_string(),
      state,
    }
  }

  pub(super) fn saved(&mut self, _text: &str, _cx: &mut Context<Self>) {}
}

impl Render for CodeEditor {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div().size_full().child(
      Editor::new(&self.state)
        .aria_label(format!("Edit {}", self.path))
        .h_full(),
    )
  }
}
