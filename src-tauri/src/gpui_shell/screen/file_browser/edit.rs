//! The open file edits in a code editor: E over the picked lines, in place
//! of them, and Cmd+E over the whole file. Cmd+S writes the edits straight
//! into the checkout, refused when the file no longer reads as the editor
//! last saw it.

use super::*;
use crate::gpui_shell::screen::code_editor::{written_lines, CodeEditor, CodeEditorEvent};

/// What the editor stands in for, and what it read when last saved.
#[derive(Clone)]
enum Span {
  /// The file's lines `start..=end`, from 1.
  Lines((u32, u32), Vec<String>),
  /// All of it.
  File(String),
}

pub(super) struct CodeEdit {
  path: String,
  span: Span,
  /// The caret's line, from 0.
  caret: u32,
  /// Built on the first frame, which has the window it needs.
  editor: Option<(Entity<CodeEditor>, Subscription)>,
}

impl FileBrowserView {
  /// E edits the picked lines and Cmd+E the whole file, when the browser
  /// itself has the keyboard. `true` when an editor opened.
  pub(super) fn edit_key(
    &mut self,
    e: &KeyDownEvent,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let held = crate::gpui_shell::keys::held(e.keystroke.modifiers);
    if e.keystroke.key != "e" || held.shift || held.alt || !self.focus.is_focused(window) {
      return false;
    }
    self.start_code_edit(held.platform || held.control, cx)
  }

  fn start_code_edit(&mut self, whole: bool, cx: &mut Context<Self>) -> bool {
    let (Some(path), Some(opened)) = (self.selected.clone(), self.opened.as_ref()) else {
      return false;
    };
    if self.code_edit.is_some() || is_binary(&path) {
      return false;
    }
    // The picked lines, from 1: the gutter's, else the selected text's.
    let picked = self.selection.or_else(|| {
      let text = self.picked.borrow();
      Some((
        *text.keys().next()? as u32 + 1,
        *text.keys().next_back()? as u32 + 1,
      ))
    });
    let (span, caret) = match picked {
      _ if whole => (
        Span::File(opened.content.to_string()),
        picked.map_or(0, |(s, _)| s - 1),
      ),
      Some((start, end)) => {
        let Some(lines) = opened.lines.get(start as usize - 1..end as usize) else {
          return false;
        };
        (Span::Lines((start, end), lines.to_vec()), 0)
      }
      None => return false,
    };
    self.code_edit = Some(CodeEdit {
      path,
      span,
      caret,
      editor: None,
    });
    cx.notify();
    true
  }

  /// Shown in a modal over another view, with no header of its own: opens
  /// the tree to the file and, once it reads, edits all of it from `line`.
  pub(in crate::gpui_shell::screen) fn edit_in_modal(&mut self, line: u32, cx: &mut Context<Self>) {
    self.in_modal = true;
    self.pending_edit = Some(line);
    let Some(file) = self.selected.clone() else {
      return;
    };
    let base = self.base();
    let dirs = std::path::Path::new(&file).ancestors().skip(1);
    for dir in dirs.map(|d| d.to_string_lossy().into_owned()) {
      if dir.len() <= base.len() || !dir.starts_with(&base) {
        break;
      }
      self.load_dir(dir, false, true, cx);
    }
  }

  /// The file read: the edit [`Self::edit_in_modal`] asked for starts.
  pub(super) fn start_pending_edit(&mut self, cx: &mut Context<Self>) {
    if let Some(line) = self.pending_edit.take() {
      self.selection = Some((line, line));
      self.start_code_edit(true, cx);
    }
  }

  /// Builds the editor the first frame after E or Cmd+E.
  pub(super) fn ensure_code_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.refocus_code) {
      window.focus(&self.focus, cx);
    }
    let Some(edit) = self.code_edit.as_mut().filter(|e| e.editor.is_none()) else {
      return;
    };
    let rel = relative(&self.parent.working_directory(), &edit.path);
    let (text, fit) = match &edit.span {
      Span::Lines(_, original) => (original.join("\n"), true),
      Span::File(content) => (content.clone(), false),
    };
    let caret = edit.caret;
    let editor = cx.new(|cx| {
      let mut editor = CodeEditor::new(&rel, &text, caret, window, cx);
      if fit {
        editor.fit_lines(window, cx);
      }
      editor
    });
    let events = cx.subscribe_in(
      &editor,
      window,
      |view, _, event: &CodeEditorEvent, window, cx| match event {
        CodeEditorEvent::Save { text, close } => view.save_code_edit(text.clone(), *close, cx),
        CodeEditorEvent::Close => view.close_code_edit(window, cx),
      },
    );
    edit.editor = Some((editor, events));
  }

  fn save_code_edit(&mut self, text: String, close: bool, cx: &mut Context<Self>) {
    let Some(edit) = self.code_edit.as_ref() else {
      return;
    };
    let (base, path) = (self.base(), edit.path.clone());
    let rel = self.rel(&path);
    let span = edit.span.clone();
    self.run(
      move |host| {
        match &span {
          Span::Lines(lines, original) => {
            host.apply_suggestion(&base, &rel, *lines, original, &text)
          }
          Span::File(expected) => host.write_file(&base, &rel, expected, &text),
        }
        .map(|()| text)
      },
      move |view, result, cx| match result {
        Ok(text) => {
          view.saved_code_edit(&text, close, cx);
          // Shows what was written, and its changes.
          view.load_changed(cx);
          view.select_file(&path, cx);
        }
        Err(err) => super::super::workspace_data::WorkspaceHost::notify(
          view.host.as_ref(),
          Toast::error(format!("Could not save {}", file_name(&path)))
            .description(err)
            .into(),
        ),
      },
      cx,
    );
  }

  /// The editor now reads as the file: it compares its next save with that.
  fn saved_code_edit(&mut self, text: &str, close: bool, cx: &mut Context<Self>) {
    let Some(edit) = self.code_edit.as_mut() else {
      return;
    };
    match &mut edit.span {
      Span::Lines((start, end), original) => {
        *original = written_lines(text);
        *end = *start + original.len().max(1) as u32 - 1;
      }
      Span::File(content) => *content = text.to_string(),
    }
    if close || matches!(&edit.span, Span::Lines(_, lines) if lines.is_empty()) {
      self.code_edit = None;
      // The prompt that saved held the keyboard; hand it back.
      self.refocus_code = true;
    } else if let Some((editor, _)) = &edit.editor {
      editor.update(cx, |editor, cx| editor.saved(text, cx));
    }
    cx.notify();
  }

  /// The browser takes the keyboard back.
  fn close_code_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.code_edit = None;
    window.focus(&self.focus, cx);
    cx.notify();
  }

  /// The editor over the whole file, filling the content pane.
  pub(super) fn file_editor(&self) -> Option<gpui::AnyElement> {
    let edit = self.code_edit.as_ref()?;
    let (editor, _) = edit.editor.as_ref()?;
    matches!(edit.span, Span::File(_)).then(|| {
      div()
        .size_full()
        .p_2()
        .child(editor.clone())
        .into_any_element()
    })
  }

  /// What line `n` (from 1) draws while the editor is over picked lines:
  /// the editor on the first, numbered as the file numbers its lines, and
  /// nothing on the others. `None` for a line it does not cover.
  pub(super) fn line_editor(
    &self,
    n: u32,
    width: usize,
    p: &Palette,
    cx: &App,
  ) -> Option<gpui::AnyElement> {
    let edit = self.code_edit.as_ref()?;
    let (editor, _) = edit.editor.as_ref()?;
    let Span::Lines((start, end), _) = edit.span else {
      return None;
    };
    if n < start || n > end {
      return None;
    }
    if n > start {
      return Some(div().into_any_element());
    }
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
          div()
            .flex_none()
            .min_w(zpx(width as f32 * CH))
            .pr_2()
            .pl_0p5()
            .flex()
            .flex_col()
            .items_end()
            .text_color(p.muted_foreground.opacity(0.5))
            .children(numbers),
        )
        // Less the editor's own inset, so its text lines up with the code.
        .child(div().flex_none().w_4())
        .child(div().flex_1().min_w_0().pr_2().child(editor.clone()))
        .into_any_element(),
    )
  }

  /// What the rows' heights depend on while the editor is open.
  pub(super) fn code_edit_key(&self) -> Option<(u32, String, usize)> {
    match self.code_edit.as_ref()?.span {
      Span::Lines((start, end), _) => Some((start, "code-edit".into(), end as usize)),
      Span::File(_) => None,
    }
  }
}
