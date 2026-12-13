//! What the move-aware diff says under a file's header: where a deleted
//! file's lines went, the files a file was split into, and the files
//! merged into it.

use treq_ui::SelectorExt as _;

use super::*;
use crate::gpui_shell::screen::changes_data::line_counts;
use crate::gpui_shell::screen::changes_moves::{Departure, Fate, How};
use crate::gpui_shell::ui::{zpx, DismissExt as _};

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
      // Said in the header, by split_label.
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

  /// Where card `c`'s moved-in lines came from, for its header: "← from
  /// github.rs:7" for a move, "← labels.rs merged in at line 24" for a
  /// merge. A click goes to the source, or to where a merge starts.
  pub(super) fn source_labels(
    &self,
    c: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Vec<gpui::AnyElement> {
    let Some(moves) = self.diff.moves.clone() else {
      return Vec::new();
    };
    let path = self.diff.cards[c].path.clone();
    let (color, muted) = (p.pr_merged, p.muted_foreground);
    let label = |id: String, aria: String, from: String, rest: String| {
      div()
        .selector(SharedString::from(id))
        .role(gpui::Role::Button)
        .aria_label(aria)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_1()
        .rounded(zpx(4.))
        .cursor_pointer()
        .hover(move |s| s.bg(color.opacity(0.16)))
        .map(ui::mono)
        .child(ui::icon(theme::ICON_ARROW_LEFT, 12., color))
        .child(div().text_color(color).child(from))
        .child(div().text_color(muted).child(rest))
        .test_support()
    };
    let mut out: Vec<gpui::AnyElement> = Vec::new();
    for (from, line) in moves.moved_in(&path) {
      let target = from.to_string();
      out.push(
        label(
          format!("moved-in-{path}-{from}"),
          format!("Moved in from {from} line {line}"),
          format!("{from}:{line}"),
          String::new(),
        )
        .on_click(cx.listener(move |view, _, _, cx| {
          cx.stop_propagation();
          view.go_to_new_line(&target, 0, cx);
        }))
        .into_any_element(),
      );
    }
    for (from, start) in moves.merged_in(&path) {
      let to = path.clone();
      out.push(
        label(
          format!("merged-in-{path}-{from}"),
          format!("{from} merged in at line {start}"),
          from.to_string(),
          format!("merged in at line {start}"),
        )
        .on_click(cx.listener(move |view, _, _, cx| {
          cx.stop_propagation();
          view.go_to_new_line(&to, start, cx);
        }))
        .into_any_element(),
      );
    }
    out
  }

  /// What became of card `c`'s file, for its header: "Moved" or "Merged"
  /// for a deleted file, or "Split into N files" with its popover.
  pub(super) fn fate_label(
    &self,
    c: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<gpui::AnyElement> {
    let card = &self.diff.cards[c];
    let path = card.path.clone();
    let fate = self.diff.moves.as_ref()?.fate(&path, card.status == "D")?;
    let word = match fate {
      Fate::Split(_) => return self.split_label(c, p, cx),
      Fate::Moved => "Moved",
      Fate::Merged => "Merged",
    };
    Some(
      div()
        .selector(SharedString::from(format!("fate-{path}")))
        .role(gpui::Role::Label)
        .aria_label(format!("{path} was {}", word.to_lowercase()))
        .flex_none()
        .child(ui::Badge::new(word, p).tone(ui::Tone::GitMerged))
        .test_support()
        .into_any_element(),
    )
  }

  /// The changes list's counts for `path`: lines moved out (purple, with
  /// an arrow), lines edited on the way (amber), and lines new or gone
  /// (green and red).
  pub(super) fn list_counts(&self, path: &str, p: &Palette) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.as_ref()?;
    let d = self.shown_hunks(path)?;
    let b = moves.breakdown(path, line_counts(&d.hunks));
    if b.moved_out == 0 && b.edited == 0 {
      return None;
    }
    let count = |n: usize, sign: &str, color: Hsla, label: String| {
      (n > 0).then(|| {
        div()
          .selector(SharedString::from(label.clone()))
          .role(gpui::Role::Label)
          .aria_label(label)
          .text_color(color)
          .child(format!("{sign}{n}"))
          .test_support()
      })
    };
    let moved = (b.moved_out > 0).then(|| {
      let lines = if b.moved_out == 1 { "line" } else { "lines" };
      div()
        .selector(SharedString::from(format!("moved-out-{path}")))
        .role(gpui::Role::Label)
        .aria_label(format!("{} {lines} moved out of {path}", b.moved_out))
        .flex()
        .items_center()
        .gap_0p5()
        .text_color(p.pr_merged)
        .child(ui::icon(theme::ICON_ARROW_RIGHT, 11., p.pr_merged))
        .child(b.moved_out.to_string())
        .test_support()
    });
    Some(
      ui::text(div(), ui::TextSize::Xs)
        .flex()
        .items_center()
        .gap_1p5()
        .flex_none()
        .map(ui::mono)
        .children(moved)
        .children(count(
          b.edited,
          "±",
          p.warning,
          format!("{} edited on the way into {path}", b.edited),
        ))
        .children(count(
          b.added,
          "+",
          ui::Tone::DiffAdded.text(p),
          format!("{} added to {path}", b.added),
        ))
        .children(count(
          b.removed,
          "−",
          ui::Tone::Danger.text(p),
          format!("{} removed from {path}", b.removed),
        ))
        .into_any_element(),
    )
  }

  /// "Split into N files" for a file whose lines went to more than one
  /// file: a label in the card header that lists them in a popover.
  fn split_label(&self, c: usize, p: &Palette, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.clone()?;
    let path = self.diff.cards[c].path.clone();
    let into = moves.split_into(&path).filter(|into| into.len() > 1)?;
    let starts: Vec<(String, usize, u32)> = into
      .iter()
      .map(|(to, n)| {
        let start = moves
          .departures_from(&path)
          .filter(|d| &d.to == to)
          .map(|d| d.start)
          .min()
          .unwrap_or(1);
        (to.clone(), *n, start)
      })
      .collect();
    Some(self.split_note(&path, starts, p, cx))
  }

  /// "Split into N files": a label that lists the files in a popover.
  fn split_note(
    &self,
    path: &str,
    into: Vec<(String, usize, u32)>,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> gpui::AnyElement {
    let label = format!("Split into {} files", into.len());
    let trigger = format!("split-into-{path}");
    let open = self.split_open.as_deref() == Some(path);
    let file = path.to_string();
    let color = p.pr_merged;
    let button = div()
      .selector(SharedString::from(trigger.clone()))
      .role(gpui::Role::Button)
      .aria_label(label.clone())
      .flex()
      .items_center()
      .gap_1()
      .px_2()
      .py_0p5()
      .rounded(zpx(4.))
      .text_color(color)
      .bg(color.opacity(0.12))
      .cursor_pointer()
      .hover(move |s| s.bg(color.opacity(0.2)))
      // A press outside the open popover closes it, so this only opens.
      .on_click(cx.listener(move |view, _, _, cx| {
        cx.stop_propagation();
        view.split_open = Some(file.clone());
        cx.notify();
      }))
      .child(label.clone())
      .child(ui::icon(theme::ICON_CHEVRON_DOWN, 12., color))
      .test_support();
    let popover = open.then(|| {
      let items: Vec<gpui::AnyElement> = into
        .iter()
        .map(|(to, n, start)| {
          let (to, start, shown) = (to.clone(), *start, to.clone());
          let lines = if *n == 1 { "line" } else { "lines" };
          div()
            .selector(SharedString::from(format!("split-file-{path}-{to}")))
            .role(gpui::Role::Button)
            .aria_label(format!("Go to {to}"))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1()
            .rounded(zpx(4.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover()))
            .on_click(cx.listener(move |view, _, _, cx| {
              view.split_open = None;
              view.go_to_new_line(&to, start, cx);
            }))
            .child(div().flex_1().map(ui::mono).child(shown))
            .child(
              div()
                .text_color(p.muted_foreground)
                .child(format!("{n} {lines}")),
            )
            .test_support()
            .into_any_element()
        })
        .collect();
      ui::Popover::new(format!("split-popover-{path}"), p)
        .aria_label(label.clone())
        .w(zpx(320.))
        .gap_1()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .dismiss_with(trigger.clone(), cx, |view, cx| {
          let open = view.split_open.take().is_some();
          if open {
            cx.notify();
          }
          open
        })
        .children(items)
    });
    div()
      .relative()
      .flex_none()
      .child(button)
      .children(popover)
      .into_any_element()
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
  let edited: usize = gone.iter().map(|d| d.edited).sum();
  let (verb, color) = match first.how {
    How::Merged => ("merged into", p.pr_merged),
    How::Moved => ("moved to", p.pr_merged),
  };
  let to = first.to.clone();
  let alike = first.similarity;
  let line_word = if lines == 1 { "line" } else { "lines" };
  let place = format!("{to}:{start}\u{2013}{end}");
  div()
    .selector(SharedString::from(format!("whole-file-{path}")))
    .role(gpui::Role::Button)
    .aria_label(format!("Whole file {verb} {to} lines {start} to {end}"))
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
    .hover(move |s| s.bg(color.opacity(0.16)))
    .on_click(cx.listener(move |view, _, _, cx| view.go_to_new_line(&to, start, cx)))
    .child(
      div()
        .map(ui::mono)
        .child(format!("whole file \u{b7} {lines} {line_word}")),
    )
    .child(div().text_color(p.muted_foreground).child(verb))
    .child(div().map(ui::mono).text_color(color).child(place))
    .when(edited > 0, |this| {
      this.child(ui::Badge::new(format!("{edited} edited"), p).tone(Tone::Warning))
    })
    .child(ui::Badge::new(format!("{:.0}% alike", alike * 100.), p))
    .test_support()
    .into_any_element()
}
