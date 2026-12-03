//! Cmd+E edits the diff's file in a modal: the file browser opened to it,
//! its tree beside a code editor over the whole file, the caret on the
//! cursor's line.

use super::*;
use crate::gpui_shell::screen::file_browser::{FileBrowserView, Opening, Route};
use crate::gpui_shell::screen::file_browser_data::FileBrowserHost;

pub(in crate::gpui_shell::screen) struct FileEdit {
  path: String,
  browser: Entity<FileBrowserView>,
}

impl ChangesView {
  /// Cmd+E opens files through `host`, the file browser's.
  pub fn with_files(mut self, host: Arc<dyn FileBrowserHost>) -> Self {
    self.files = Some(host);
    self
  }

  /// Cmd+E: the picked lines' file in the modal, editing from the first of
  /// them; `false` when nothing is picked.
  pub(super) fn open_file_edit(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(host) = self.files.clone().filter(|_| !self.read_only()) else {
      return false;
    };
    let Some((path, edit)) = self.picked_lines() else {
      return false;
    };
    let route = Route {
      selected_file: Some(full_path(&self.parent.working_directory(), &path)),
      expanded_dir: None,
    };
    let opening = Opening {
      route,
      revision: self.options.revision,
    };
    let (parent, react, popups, dark) = (
      self.parent.clone(),
      self.react.clone(),
      self.popups.clone(),
      self.dark,
    );
    let browser = cx.new(|cx| {
      let mut browser = FileBrowserView::new(parent, opening, host, react, popups, dark, cx);
      browser.edit_in_modal(edit.lines.0, cx);
      browser
    });
    self.file_edit = Some(FileEdit { path, browser });
    cx.notify();
    true
  }

  /// The diff takes the keyboard back, and shows what was saved.
  fn close_file_edit(&mut self, cx: &mut Context<Self>) {
    self.file_edit = None;
    self.review.refocus = true;
    self.review.apply_next = true;
    self.load(cx);
  }

  pub(super) fn file_edit_dialog(
    &self,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<ui::Dialog> {
    let edit = self.file_edit.as_ref()?;
    Some(
      ui::Dialog::new("file-edit", p)
        .overlay(window.viewport_size())
        .relative_size(0.9, Some(0.85))
        .title(edit.path.clone())
        .on_close(ui::handler(cx, |view, _, cx| view.close_file_edit(cx)))
        .child(div().flex_1().min_h_0().child(edit.browser.clone())),
    )
  }
}
