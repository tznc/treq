//! A code editor over a file's text, shared by the diff and the file
//! browser. Cmd+S asks to save and Esc asks to leave; leaving with unsaved
//! edits asks the user first. The owner writes the file (refusing when the
//! disk moved on) and calls [`CodeEditor::saved`] once the write lands.

use gpui_kit::component::{
  input::{Editor, EditorState, InputEvent, Position},
  ActiveTheme as _, Sizable as _,
};
use tauri_plugin_gpui::gpui::{
  div, prelude::*, App, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Pixels,
  Subscription, Window,
};
use treq_ui::SelectorExt as _;

use super::highlight;
use crate::gpui_shell::{
  keys, theme,
  ui::{self, Button, Tone, Variant},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CodeEditorEvent {
  /// Write `text` over the file, then leave if `close`.
  Save {
    text: String,
    close: bool,
  },
  Close,
}

pub(super) struct CodeEditor {
  path: String,
  state: Entity<EditorState>,
  /// The text as the file has it, since it opened or was last saved.
  saved: String,
  /// The text as edited, kept on each change.
  text: String,
  /// The unsaved-edits prompt is open.
  leaving: bool,
  /// As tall as its lines, among other rows, rather than filling its parent.
  fit: bool,
  prompt_focus: FocusHandle,
  _change: Subscription,
}

impl EventEmitter<CodeEditorEvent> for CodeEditor {}

impl CodeEditor {
  /// `text` from `path`, the caret at the start of `line` (from 0).
  pub(super) fn new(
    path: &str,
    text: &str,
    line: u32,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let language = highlight::language(path).unwrap_or("text");
    let value = text.to_string();
    let state = cx.new(|cx| {
      let mut state = EditorState::new(window, cx)
        .language(language)
        .default_value(value);
      state.set_cursor_position(Position::new(line, 0), window, cx);
      // No folding: its gutter buttons take no focus, which test support refuses.
      state.set_folding(false, window, cx);
      state
    });
    let _change = cx.subscribe(&state, |view, state, event: &InputEvent, cx| {
      if let InputEvent::Change = event {
        view.text = state.read(cx).value().to_string();
        cx.notify();
      }
    });
    Self {
      path: path.to_string(),
      state,
      saved: text.to_string(),
      text: text.to_string(),
      leaving: false,
      fit: false,
      prompt_focus: cx.focus_handle(),
      _change,
    }
  }

  /// Draws only its lines, unboxed and as tall as they are, for an editor
  /// among other rows like a diff's; the owner numbers them, one
  /// [`Self::row_height`] each.
  pub(super) fn fit_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.fit = true;
    self.state.update(cx, |state, cx| {
      state.set_scroll_beyond_last_line(Some(0), window, cx);
      state.set_line_number(false, window, cx);
      state.set_soft_wrap(false, window, cx);
    });
  }

  /// The height of one line, as the editor lays them out.
  pub(super) fn row_height(&self, cx: &App) -> Pixels {
    // Reads the laid-out row height. ast-grep-ignore: gpui-no-raw-text-size
    let laid_out = self.state.read(cx).line_height();
    laid_out.unwrap_or(cx.theme().mono_font_size * 1.5)
  }

  pub(super) fn line_count(&self) -> usize {
    self.text.split('\n').count()
  }

  fn dirty(&self) -> bool {
    self.text != self.saved
  }

  /// The owner wrote `text`: it is what the file now holds.
  pub(super) fn saved(&mut self, text: &str, cx: &mut Context<Self>) {
    self.saved = text.to_string();
    cx.notify();
  }

  fn save(&mut self, close: bool, cx: &mut Context<Self>) {
    self.leaving = false;
    if self.dirty() {
      let text = self.text.clone();
      cx.emit(CodeEditorEvent::Save { text, close });
    } else if close {
      cx.emit(CodeEditorEvent::Close);
    }
    cx.notify();
  }

  fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.dirty() {
      self.leaving = true;
      self.prompt_focus.focus(window, cx);
    } else {
      cx.emit(CodeEditorEvent::Close);
    }
    cx.notify();
  }

  fn discard(&mut self, cx: &mut Context<Self>) {
    self.leaving = false;
    cx.emit(CodeEditorEvent::Close);
    cx.notify();
  }

  fn keep_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.leaving = false;
    self.state.update(cx, |state, cx| state.focus(window, cx));
    cx.notify();
  }

  /// Cmd+S and Esc, unless the prompt is open: it takes its own keys.
  fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    if self.leaving {
      return;
    }
    let k = &e.keystroke;
    let held = keys::held(k.modifiers);
    if ui::is_escape(k) {
      cx.stop_propagation();
      self.leave(window, cx);
    } else if k.key == "s" && (held.platform || held.control) && !held.shift && !held.alt {
      cx.stop_propagation();
      self.save(false, cx);
    }
  }

  fn prompt(
    &self,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let name = self.path.rsplit('/').next().unwrap_or(&self.path);
    ui::Dialog::new("code-editor-unsaved", p)
      .overlay(window.viewport_size())
      .width(448.)
      .title(format!("Save changes to {name}?"))
      .description("Your changes are lost if you don't save them.")
      .focus(&self.prompt_focus)
      .on_close(ui::handler(cx, |view, window, cx| {
        view.keep_editing(window, cx)
      }))
      .on_primary(ui::handler(cx, |view, _, cx| view.save(true, cx)))
      .confirm()
      .footer([
        Button::new("code-editor-keep-editing", p)
          .variant(Variant::Outline)
          .label("Keep editing")
          .on_click(cx.listener(|view, _, window, cx| view.keep_editing(window, cx)))
          .into_any_element(),
        Button::new("code-editor-discard", p)
          .variant(Variant::DestructiveOutline)
          .label("Discard")
          .on_click(cx.listener(|view, _, _, cx| view.discard(cx)))
          .into_any_element(),
        Button::new("code-editor-save", p)
          .label("Save")
          .on_click(cx.listener(|view, _, _, cx| view.save(true, cx)))
          .into_any_element(),
      ])
  }
}

impl Render for CodeEditor {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let p = theme::palette(cx.theme().mode.is_dark());
    let prompt = self.leaving.then(|| self.prompt(&p, window, cx));
    let editor = Editor::new(&self.state).aria_label(format!("Edit {}", self.path));
    let editor = if self.fit {
      let height = self.row_height(cx) * self.line_count() as f32;
      div()
        .h(height)
        .child(editor.xsmall().appearance(false).h_full())
    } else {
      div().flex_1().min_h_0().child(editor.h_full())
    };
    div()
      .selector("code-editor")
      .when(self.fit, |el| el.w_full())
      .when(!self.fit, |el| el.size_full())
      .flex()
      .flex_col()
      .capture_key_down(cx.listener(Self::key))
      .child(editor)
      .child(
        div()
          .flex()
          .items_center()
          .justify_end()
          .gap_2()
          .pt_1()
          .font_family(theme::SANS_FONT)
          .text_xs()
          .text_color(p.muted_foreground)
          .children(
            self
              .dirty()
              .then(|| ui::Dot::new(Tone::Warning, "Unsaved changes", &p)),
          )
          .child(keys::hint("⌘+S to save · Esc to close")),
      )
      .children(prompt)
  }
}

/// The lines writing `text` over picked lines leaves in the file, split as
/// [`crate::core::agent_review::splice_lines`] splits them.
pub(super) fn written_lines(text: &str) -> Vec<String> {
  match text.strip_suffix('\n').unwrap_or(text) {
    "" => Vec::new(),
    text => text.split('\n').map(str::to_string).collect(),
  }
}
