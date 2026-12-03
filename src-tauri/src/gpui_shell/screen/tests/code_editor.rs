//! The code editor the diff and the file browser edit in: Cmd+S saves, Esc
//! leaves, and leaving with unsaved edits asks first. The editor only asks;
//! its owner writes the file and says when the write landed.

use gpui::{Role, Subscription, TestAppContext};
use gpui_testing_library::{by, prelude::*};

use super::*;
use crate::gpui_shell::screen::code_editor::{CodeEditor, CodeEditorEvent};
use crate::gpui_shell::test_helpers::WindowHarness;

/// The platform's primary modifier, as the keyboard syntax names it.
const SECONDARY: &str = if cfg!(target_os = "macos") {
  "Meta"
} else {
  "Control"
};

type Events = Rc<RefCell<Vec<CodeEditorEvent>>>;

/// The editor's owner: draws it and keeps what it asked for.
struct Owner {
  editor: Entity<CodeEditor>,
  _events: Subscription,
}

impl Render for Owner {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div().size_full().child(self.editor.clone())
  }
}

struct Editing {
  cx: VisualTestContext,
  editor: Entity<CodeEditor>,
  events: Events,
}

impl WindowHarness for Editing {
  fn cx(&mut self) -> &mut VisualTestContext {
    &mut self.cx
  }
}

/// `text` from `a.rs` in an editor, the caret at the start of `line` (from 0).
fn open(cx: &mut TestAppContext, text: &str, line: u32) -> Editing {
  cx.update(crate::gpui_shell::theme::init);
  let events: Events = Rc::default();
  let text = text.to_string();
  let (owner, vcx) = cx.add_window_view({
    let events = events.clone();
    move |window, cx| {
      let editor = cx.new(|cx| CodeEditor::new("a.rs", &text, line, window, cx));
      let _events = cx.subscribe(&editor, move |_, _, event: &CodeEditorEvent, _| {
        events.borrow_mut().push(event.clone())
      });
      Owner { editor, _events }
    }
  });
  let editor = owner.read_with(vcx, |owner, _| owner.editor.clone());
  Editing {
    cx: vcx.clone(),
    editor,
    events,
  }
}

impl Editing {
  fn keyboard(&mut self, keys: &str) {
    self.rendered().user().keyboard(keys);
  }

  fn save(&mut self) {
    self.keyboard(&format!("{{{SECONDARY}>}}s{{/{SECONDARY}}}"));
  }

  fn click_button(&mut self, name: &str) {
    let screen = self.rendered();
    screen
      .user()
      .click(&screen.get_by_role(by::role(Role::Button).name(name)));
  }

  /// What the editor holds, as the user's screen reader reads it.
  fn value(&mut self) -> String {
    self
      .rendered()
      .get_by_role(by::role(Role::MultilineTextInput).name("Edit a.rs"))
      .value()
      .unwrap_or_default()
  }

  fn unsaved(&mut self) -> bool {
    self.shows(Role::Image, "Unsaved changes")
  }

  fn asks_to_save(&mut self) -> bool {
    self.shows(Role::Dialog, "Save changes to a.rs?")
  }

  fn events(&self) -> Vec<CodeEditorEvent> {
    self.events.borrow().clone()
  }

  /// The owner's write landed.
  fn saved(&mut self, text: &str) {
    let editor = self.editor.clone();
    self
      .cx
      .update(|_, cx| editor.update(cx, |editor, cx| editor.saved(text, cx)));
  }
}

fn save_event(text: &str, close: bool) -> CodeEditorEvent {
  CodeEditorEvent::Save {
    text: text.into(),
    close,
  }
}

#[gpui::test]
fn opens_with_the_caret_on_the_line(cx: &mut TestAppContext) {
  let mut h = open(cx, "one\ntwo\nthree", 1);
  assert_eq!(h.value(), "one\ntwo\nthree");
  assert!(!h.unsaved());
  h.keyboard("x");
  assert_eq!(h.value(), "one\nxtwo\nthree");
}

#[gpui::test]
fn typing_marks_it_unsaved_until_the_write_lands(cx: &mut TestAppContext) {
  let mut h = open(cx, "one\ntwo", 0);
  h.keyboard("x");
  assert!(h.unsaved());

  h.save();
  assert_eq!(h.events(), [save_event("xone\ntwo", false)]);
  assert!(h.unsaved(), "unsaved until the owner says the write landed");

  h.saved("xone\ntwo");
  assert!(!h.unsaved());
  assert_eq!(h.value(), "xone\ntwo", "saving keeps the editor open");
}

#[gpui::test]
fn saving_unchanged_text_writes_nothing(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.save();
  h.keyboard("x{Backspace}");
  h.save();
  assert_eq!(h.events(), []);
}

#[gpui::test]
fn escape_leaves_an_editor_with_nothing_unsaved(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.keyboard("{Escape}");
  assert_eq!(h.events(), [CodeEditorEvent::Close]);
  assert!(!h.asks_to_save());
}

#[gpui::test]
fn escape_with_unsaved_edits_asks_first(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.keyboard("x{Escape}");
  assert!(h.asks_to_save());
  assert_eq!(h.events(), []);
}

#[gpui::test]
fn keep_editing_returns_to_the_edits(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.keyboard("x{Escape}");
  h.click_button("Keep editing");
  assert!(!h.asks_to_save());
  assert_eq!(h.events(), []);
  h.keyboard("y");
  assert_eq!(h.value(), "xyone", "the caret is back in the editor");
}

#[gpui::test]
fn escape_in_the_prompt_keeps_editing(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.keyboard("x{Escape}{Escape}");
  assert!(!h.asks_to_save());
  assert_eq!(h.events(), []);
  assert!(h.unsaved());
}

#[gpui::test]
fn discard_leaves_without_saving(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.keyboard("x{Escape}");
  h.click_button("Discard");
  assert_eq!(h.events(), [CodeEditorEvent::Close]);
}

#[gpui::test]
fn save_in_the_prompt_saves_then_leaves(cx: &mut TestAppContext) {
  let mut h = open(cx, "one", 0);
  h.keyboard("x{Escape}");
  h.click_button("Save");
  assert!(!h.asks_to_save());
  assert_eq!(h.events(), [save_event("xone", true)]);
}
