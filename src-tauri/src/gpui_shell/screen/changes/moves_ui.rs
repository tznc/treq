//! What the move-aware diff says under a file's header: where a deleted
//! file's lines went.

use treq_ui::SelectorExt as _;

use super::*;
use crate::gpui_shell::screen::changes_data::line_counts;
use crate::gpui_shell::screen::changes_moves::{Departure, How};

impl ChangesView {
  /// The notes for card `c`, none without the move-aware diff or a move.
  pub(super) fn move_notes(
    &self,
    c: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.clone()?;
    let card = &self.diff.cards[c];
    let path = card.path.clone();
    let mut notes: Vec<gpui::AnyElement> = Vec::new();
    if moves.split_into(&path).is_some_and(|into| into.len() > 1) {
      // Its moved-out rows say where each part went.
    } else if card.status == "D" {
      let gone: Vec<&Departure> = moves.departures_from(&path).collect();
      if let Some(first) = gone.first() {
        let lines = self
          .shown_hunks(&path)
          .map_or(0, |d| line_counts(&d.hunks).1);
        notes.push(whole_file_note(&path, lines, first, &gone, p, cx));
      }
    }
    (!notes.is_empty()).then(|| div().flex().flex_col().children(notes).into_any_element())
  }
}

/// A deleted file whose lines all went to one file: "whole file · N lines
/// merged into <file>", which a click scrolls to.
fn whole_file_note(
  path: &str,
  lines: usize,
  first: &Departure,
  gone: &[&Departure],
  p: &Palette,
  cx: &mut Context<ChangesView>,
) -> gpui::AnyElement {
  let start = gone.iter().map(|d| d.start).min().unwrap_or(first.start);
  let end = gone.iter().map(|d| d.end).max().unwrap_or(first.end);
  let (verb, icon, color) = match first.how {
    How::Merged => ("merged into", theme::ICON_MERGE, p.pr_merged),
    How::Moved => ("moved to", theme::ICON_ARROW_RIGHT, p.pr_merged),
  };
  let to = first.to.clone();
  let alike = first.similarity;
  let line_word = if lines == 1 { "line" } else { "lines" };
  let place = format!("{to}:{start}\u{2013}{end}");
  div()
    .selector(SharedString::from(format!("whole-file-{path}")))
    .role(gpui::Role::Button)
    .aria_label(format!(
      "{lines} {line_word} {verb} {to} lines {start} to {end}"
    ))
    .flex()
    .flex_wrap()
    .items_center()
    .gap_2()
    .px_3()
    .py_2()
    .border_l_2()
    .border_color(color)
    .bg(color.opacity(0.08))
    .cursor_pointer()
    .hover(move |s| s.bg(p.hover()))
    .on_click(cx.listener(move |view, _, _, cx| view.go_to_new_line(&to, start, cx)))
    .child(ui::icon(icon, 14., color))
    .child(div().map(ui::mono).child(format!("{lines} {line_word}")))
    .child(div().text_color(p.muted_foreground).child(verb))
    .child(div().map(ui::mono).text_color(color).child(place))
    .child(
      div()
        .text_color(p.muted_foreground)
        .child(format!("{:.0}% alike", alike * 100.)),
    )
    .test_support()
    .into_any_element()
}
