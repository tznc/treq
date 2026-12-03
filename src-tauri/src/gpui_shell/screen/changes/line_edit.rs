//! E edits the picked diff lines in place. A code editor stands in for the
//! lines the file still has (context and added lines, never removed ones),
//! and Cmd+S writes them straight into the checkout's file, refused when the
//! file no longer reads as the editor last saw it.

use super::*;
use crate::core::review::{editable_lines, selection};
use crate::gpui_shell::native::Toast;
use crate::gpui_shell::screen::code_editor::{CodeEditor, CodeEditorEvent};
use gpui::{AnyElement, Subscription};

/// The lines open in the editor. The editor stands at the row numbered
/// `lines.0` on the file's side, so it stays put when the diff reloads.
pub(in crate::gpui_shell::screen) struct LineEdit {
  pub path: String,
  /// The file's lines `start..=end`, from 1, and what they read when the
  /// editor last saw the file.
  pub lines: (u32, u32),
  pub original: Vec<String>,
  /// Built on the first frame, which has the window it needs.
  editor: Option<(Entity<CodeEditor>, Subscription)>,
}

impl ChangesView {
  /// E: opens the editor on the selected lines, the cursor's line, or the
  /// lines the selected text spans; `false` when none can be edited.
  pub(super) fn start_line_edit(&mut self, cx: &mut Context<Self>) -> bool {
    if self.read_only() || self.review.line_edit.is_some() {
      return false;
    }
    let picked = match (&self.review.selection, &self.review.text) {
      (Some(s), _) => Some((s.path.clone(), s.lines.clone(), s.head.0)),
      (None, Some(t)) => self.file_hunks(&t.path).map(|d| {
        let rows = selection(&d.hunks, t.anchor.0, t.head.0);
        (t.path.clone(), rows, t.head.0 .0)
      }),
      (None, None) => None,
    };
    let Some((path, rows, head)) = picked else {
      return false;
    };
    let Some(edit) = self
      .file_hunks(&path)
      .and_then(|d| editable_lines(&d.hunks, &rows, head))
    else {
      return false;
    };
    self.review.line_edit = Some(LineEdit {
      path,
      lines: edit.lines,
      original: edit.original,
      editor: None,
    });
    cx.notify();
    true
  }

  /// Builds the editor the first frame after E.
  pub(super) fn ensure_line_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(edit) = self
      .review
      .line_edit
      .as_mut()
      .filter(|e| e.editor.is_none())
    else {
      return;
    };
    let (path, text) = (edit.path.clone(), edit.original.join("\n"));
    let editor = cx.new(|cx| {
      let mut editor = CodeEditor::new(&path, &text, 0, window, cx);
      editor.fit_lines(window, cx);
      editor
    });
    let events = cx.subscribe(
      &editor,
      |view, _, event: &CodeEditorEvent, cx| match event {
        CodeEditorEvent::Save { text, close } => view.save_line_edit(text.clone(), *close, cx),
        CodeEditorEvent::Close => view.close_line_edit(cx),
      },
    );
    edit.editor = Some((editor, events));
  }

  fn save_line_edit(&mut self, text: String, close: bool, cx: &mut Context<Self>) {
    let Some(edit) = self.review.line_edit.as_ref() else {
      return;
    };
    let workspace = self.parent.working_directory();
    let (path, lines, original) = (edit.path.clone(), edit.lines, edit.original.clone());
    self.run(
      move |host, _| {
        host
          .apply_suggestion(&workspace, &path, lines, &original, &text)
          .map(|()| text)
      },
      move |view, result, cx| match result {
        Ok(text) => {
          let written = written_lines(&text);
          if close || written.is_empty() {
            view.close_line_edit(cx);
          } else if let Some(edit) = view.review.line_edit.as_mut() {
            edit.lines.1 = edit.lines.0 + written.len() as u32 - 1;
            edit.original = written;
            if let Some((editor, _)) = &edit.editor {
              editor.update(cx, |editor, cx| editor.saved(&text, cx));
            }
          }
          // This view's own write: shown at once, not behind the stale banner.
          view.review.apply_next = true;
          view.load(cx);
        }
        Err(err) => {
          let name = view
            .review
            .line_edit
            .as_ref()
            .map_or("", |e| e.path.as_str());
          super::tell(
            view.host.as_ref(),
            Toast::error(format!("Could not save {name}"))
              .description(err)
              .into(),
          )
        }
      },
      cx,
    );
  }

  /// The diff takes the keyboard back.
  fn close_line_edit(&mut self, cx: &mut Context<Self>) {
    self.review.line_edit = None;
    self.review.refocus = true;
    cx.notify();
  }

  /// What a row of `path` numbered `new` on the file's side draws while the
  /// editor is open: the editor on its first line, with the file's line
  /// numbers in the gutter, and nothing on the others. `None` for a row it
  /// does not cover.
  pub(super) fn line_edit_row(
    &self,
    path: &str,
    new: Option<u32>,
    p: &Palette,
    cx: &App,
  ) -> Option<AnyElement> {
    let edit = self.review.line_edit.as_ref().filter(|e| e.path == path)?;
    let (editor, _) = edit.editor.as_ref()?;
    let (start, end) = edit.lines;
    match new? {
      n if n == start => {
        let (row, count) = {
          let editor = editor.read(cx);
          (editor.row_height(cx), editor.line_count() as u32)
        };
        let numbers = (start..start + count).map(move |n| div().h(row).child(n.to_string()));
        Some(
          div()
            .flex()
            .bg(p.background)
            .child(
              // As the diff's own lines number theirs, on the file's side.
              div()
                .w_24()
                .flex_none()
                .flex()
                .gap_1()
                .border_r_1()
                .border_color(p.border.opacity(0.4))
                .text_color(p.muted_foreground)
                .child(div().w_10().mr_1())
                .child(div().w_10().flex().flex_col().items_end().children(numbers)),
            )
            .child(div().w_6().flex_none())
            .child(div().w_5().flex_none())
            .child(div().flex_1().min_w_0().pr_2().child(editor.clone()))
            .into_any_element(),
        )
      }
      n if n > start && n <= end => Some(div().into_any_element()),
      _ => None,
    }
  }
}

/// The lines writing `text` leaves in the file, split as
/// [`crate::core::agent_review::splice_lines`] splits them.
fn written_lines(text: &str) -> Vec<String> {
  match text.strip_suffix('\n').unwrap_or(text) {
    "" => Vec::new(),
    text => text.split('\n').map(str::to_string).collect(),
  }
}
