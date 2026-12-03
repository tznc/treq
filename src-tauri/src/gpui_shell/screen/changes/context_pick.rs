//! Lines "Show more lines" read pick like the diff's own: a press on one's
//! gutter picks it, Shift extends the pick within the file, and E edits
//! the picked lines in place.

use super::*;
use crate::core::review::EditableLines;
use crate::gpui_shell::screen::changes_data::context_row_numbers;

/// Read lines picked by their gutter, numbered on the file's side.
pub(in crate::gpui_shell::screen) struct ContextPick {
  path: String,
  anchor: u32,
  head: u32,
}

impl ChangesView {
  /// A press on read line `n`'s gutter: picks it, or with `extend` the
  /// lines from the one picked first to it.
  pub(super) fn press_context(&mut self, path: &str, n: u32, extend: bool, cx: &mut Context<Self>) {
    let picked = self.context_picked().is_some_and(|(p, ..)| p == path);
    match self
      .review
      .context_pick
      .as_mut()
      .filter(|_| extend && picked)
    {
      Some(pick) => pick.head = n,
      None => {
        self.review.context_pick = Some(ContextPick {
          path: path.into(),
          anchor: n,
          head: n,
        })
      }
    }
    self.review.selection = None;
    self.review.text = None;
    cx.notify();
  }

  /// The picked read lines' file, first and last; `None` while diff lines
  /// or text are picked instead.
  fn context_picked(&self) -> Option<(&str, u32, u32)> {
    if self.review.selection.is_some() || self.review.text.is_some() {
      return None;
    }
    let c = self.review.context_pick.as_ref()?;
    Some((&c.path, c.anchor.min(c.head), c.anchor.max(c.head)))
  }

  pub(super) fn context_picked_at(&self, path: &str, n: u32) -> bool {
    self
      .context_picked()
      .is_some_and(|(p, start, end)| p == path && (start..=end).contains(&n))
  }

  /// The picked read lines as the editor takes them.
  pub(super) fn picked_context_lines(&self) -> Option<(String, EditableLines)> {
    let (path, start, end) = self.context_picked()?;
    let hunks = &self.file_hunks(path)?.hunks;
    let mut read = HashMap::new();
    for ((_, h, dir), lines) in self.context.iter().filter(|((p, ..), _)| p == path) {
      let header = &hunks.get(*h)?.header;
      for (i, line) in lines.iter().enumerate() {
        let (_, new) = context_row_numbers(header, *dir == Dir::After, lines.len(), i);
        read.insert(new, line.clone());
      }
    }
    let original = (start..=end)
      .map(|n| read.get(&i64::from(n)).cloned())
      .collect::<Option<Vec<_>>>()?;
    Some((
      path.to_string(),
      EditableLines {
        lines: (start, end),
        original,
      },
    ))
  }
}
