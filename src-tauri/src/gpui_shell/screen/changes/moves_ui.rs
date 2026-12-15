//! What the move-aware diff says in a file's header: where its lines went
//! (moved, merged or split, with the files in a popover), the files merged
//! into it, and its counts by what each line did.

use treq_ui::SelectorExt as _;

use super::*;
use crate::gpui_shell::screen::changes_data::line_counts;
use crate::gpui_shell::screen::changes_moves::{Departure, Fate, Moves, Review};
use crate::gpui_shell::ui::{radius, zpx, DismissExt as _};

impl ChangesView {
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
        // Shrinks before it runs under the header's controls.
        .flex_shrink(1.)
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_1()
        .px_1()
        .rounded(radius::SM)
        .cursor_pointer()
        .hover(move |s| s.bg(p.hover()))
        .map(ui::mono)
        .child(ui::icon(theme::ICON_ARROW_LEFT, 12., color))
        .child(div().min_w_0().truncate().text_color(color).child(from))
        .child(div().min_w_0().truncate().text_color(muted).child(rest))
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

  /// Where a file's lines went, for its header: "Moved to x", "Merged into
  /// x" or "Split into N files", a label whose popover lists each file.
  pub(super) fn fate_label(
    &self,
    c: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.clone()?;
    let card = &self.diff.cards[c];
    let path = card.path.clone();
    let fate = moves.fate(&path, card.status == "D")?;
    let removed = self
      .shown_hunks(&path)
      .map_or(0, |d| line_counts(&d.hunks).1);
    let into = destinations(&moves, &path, removed);
    let first = into.first()?.to.clone();
    let (title, icon) = match fate {
      Fate::Split(n) => (format!("Split into {n} files"), theme::ICON_SPLIT),
      Fate::Merged => (format!("Merged into {first}"), theme::ICON_CONVERGE),
      Fate::Moved => (format!("Moved to {first}"), theme::ICON_ARROW_RIGHT),
    };
    Some(self.fate_note(&path, title, icon, into, p, cx))
  }

  /// Whether `path` is a deleted file whose lines all went elsewhere.
  pub(super) fn moved_away(&self, path: &str) -> bool {
    self
      .diff
      .moves
      .as_ref()
      .is_some_and(|m| m.fate(path, true).is_some())
      && self
        .files()
        .iter()
        .any(|f| f.path == path && f.status == "D")
  }

  /// The changes list's counts for `path`: lines moved out (purple, with
  /// an arrow), lines edited on the way (amber), and lines new or gone
  /// (green and red).
  pub(super) fn list_counts(&self, path: &str, p: &Palette) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.as_ref()?;
    let d = self.shown_hunks(path)?;
    let b = moves.breakdown(path, line_counts(&d.hunks));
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
      // Line counts. ast-grep-ignore: gpui-text-xs-short-label-only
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

  /// Card `c`'s header counts by what happened to each line: "+1 · ±1 ·
  /// ⑂8" for a destination (the converge icon for merged in, an arrow for
  /// moved in), "→9" for a source.
  pub(super) fn header_counts(&self, path: &str, p: &Palette) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.as_ref()?;
    let d = self.shown_hunks(path)?;
    let b = moves.breakdown(path, line_counts(&d.hunks));
    let (came, icon) = if moves.merged_in(path).is_empty() {
      ("moved in", theme::ICON_ARROW_LEFT)
    } else {
      ("merged in", theme::ICON_CONVERGE)
    };
    // (shown, spoken, color, icon before the number)
    let parts: Vec<(String, String, Hsla, Option<&str>)> = [
      (
        b.added,
        format!("+{}", b.added),
        None,
        ui::Tone::DiffAdded.text(p),
        None,
      ),
      (
        b.edited,
        format!("\u{b1}{}", b.edited),
        None,
        p.warning,
        None,
      ),
      (
        b.moved_in,
        b.moved_in.to_string(),
        Some(format!("{} {came}", b.moved_in)),
        p.pr_merged,
        Some(icon),
      ),
      (
        b.removed,
        format!("\u{2212}{}", b.removed),
        None,
        ui::Tone::Danger.text(p),
        None,
      ),
      (
        b.moved_out,
        format!("\u{2192}{}", b.moved_out),
        None,
        p.pr_merged,
        None,
      ),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(_, shown, spoken, color, icon)| {
      (spoken.unwrap_or_else(|| shown.clone()), shown, color, icon)
    })
    .collect();
    if parts.is_empty() {
      return None;
    }
    let label = format!(
      "{path}: {}",
      parts
        .iter()
        .map(|(spoken, ..)| spoken.as_str())
        .collect::<Vec<_>>()
        .join(", ")
    );
    let mut row = div()
      .selector(SharedString::from(format!("header-counts-{path}")))
      .role(gpui::Role::Label)
      .aria_label(label)
      .flex()
      .items_center()
      .gap_1()
      .map(ui::mono);
    for (i, (_, shown, color, icon)) in parts.into_iter().enumerate() {
      if i > 0 {
        row = row.child(div().text_color(p.muted_foreground).child("\u{b7}"));
      }
      row = row.children(icon.map(|icon| ui::icon(icon, 12., color)));
      row = row.child(div().text_color(color).child(shown));
    }
    Some(row.test_support().into_any_element())
  }

  /// The changes list's footer: how many lines are left to read against a
  /// plain diff, and how many fewer that is.
  pub(super) fn review_summary(&self, p: &Palette) -> Option<gpui::AnyElement> {
    let moves = self.diff.moves.as_ref()?;
    let review = Review::of(self.files().iter().filter_map(|f| {
      let d = self.shown_hunks(&f.path)?;
      Some(moves.breakdown(&f.path, line_counts(&d.hunks)))
    }));
    if review.moved_in + review.moved_out == 0 {
      return None;
    }
    let lines = |n: usize| if n == 1 { "line" } else { "lines" };
    let label = format!(
      "Reviewing {} {} instead of {}, {}% fewer",
      review.reviewed,
      lines(review.reviewed),
      review.plain,
      review.fewer_percent()
    );
    Some(
      div()
        .selector("review-summary")
        .role(gpui::Role::Label)
        .aria_label(label)
        .m_3()
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(radius::MD)
        .border_1()
        .border_color(p.pr_merged.opacity(0.35))
        .bg(p.pr_merged.opacity(0.08))
        .child(
          div()
            .flex()
            .items_baseline()
            .gap_2()
            .child(
              ui::text(div(), ui::TextSize::Lg)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(p.pr_merged)
                .child(format!("{}% fewer", review.fewer_percent())),
            )
            .child(
              div()
                .text_color(p.muted_foreground)
                .child("lines to review"),
            ),
        )
        .child(ui::text(div(), ui::TextSize::Sm).child(format!(
          "{} {} instead of {}: {} moved {} and the {} {} they replaced are collapsed.",
          review.reviewed,
          lines(review.reviewed),
          review.plain,
          review.moved_in,
          lines(review.moved_in),
          review.moved_out,
          lines(review.moved_out),
        )))
        .test_support()
        .into_any_element(),
    )
  }

  /// A file's fate as a label, `title`, whose popover lists the files its
  /// lines went to, each a link to where they start.
  fn fate_note(
    &self,
    path: &str,
    title: String,
    icon: &'static str,
    into: Vec<Destination>,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> gpui::AnyElement {
    let trigger = format!("fate-{path}");
    let open = self.fate_open.as_deref() == Some(path);
    let file = path.to_string();
    let color = p.pr_merged;
    let button = div()
      .selector(SharedString::from(trigger.clone()))
      .role(gpui::Role::Button)
      .aria_label(title.clone())
      .flex()
      .items_center()
      .gap_1()
      .px_2()
      .py_0p5()
      .rounded(radius::SM)
      .text_color(color)
      .bg(color.opacity(0.12))
      .cursor_pointer()
      .hover(move |s| s.bg(p.hover()))
      // A press outside the open popover closes it, so this only opens.
      .on_click(cx.listener(move |view, _, _, cx| {
        cx.stop_propagation();
        view.fate_open = Some(file.clone());
        cx.notify();
      }))
      .child(ui::icon(icon, 12., color))
      .child(title.clone())
      .child(ui::icon(theme::ICON_CHEVRON_DOWN, 12., color))
      .test_support();
    let popover = open.then(|| {
      let items: Vec<gpui::AnyElement> = into
        .into_iter()
        .map(|d| {
          let lines = if d.lines == 1 { "line" } else { "lines" };
          let (to, start) = (d.to.clone(), d.start);
          div()
            .selector(SharedString::from(format!("fate-file-{path}-{}", d.to)))
            .role(gpui::Role::Button)
            .aria_label(format!("Go to {}", d.to))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1()
            .rounded(radius::SM)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover()))
            .on_click(cx.listener(move |view, _, _, cx| {
              view.fate_open = None;
              view.go_to_new_line(&to, start, cx);
            }))
            // A long path gives way; its range and counts stay whole.
            .child(
              div()
                .flex_1()
                .min_w_0()
                .flex()
                .map(ui::mono)
                .child(div().min_w_0().truncate().child(d.to.clone()))
                .child(
                  div()
                    .flex_none()
                    .child(format!(":{}\u{2013}{}", d.start, d.end)),
                ),
            )
            .child(
              div()
                .flex_none()
                .text_color(p.muted_foreground)
                .child(format!(
                  "{} {lines} \u{b7} {:.0}% alike",
                  d.lines,
                  d.alike * 100.
                )),
            )
            .test_support()
            .into_any_element()
        })
        .collect();
      ui::Popover::new(format!("fate-popover-{path}"), p)
        .aria_label(title.clone())
        .w(zpx(420.))
        .gap_1()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .dismiss_with(trigger.clone(), cx, |view, cx| {
          let open = view.fate_open.take().is_some();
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

/// Where some of a file's lines went: the file, how many lines, where they
/// start and end there, and how alike they are.
struct Destination {
  to: String,
  lines: usize,
  start: u32,
  end: u32,
  alike: f32,
}

/// The files `path`'s lines went to, in the split's order, or the one file
/// all `removed` lines went to.
fn destinations(moves: &Moves, path: &str, removed: usize) -> Vec<Destination> {
  let place = |to: &str, lines: usize| {
    let gone: Vec<&Departure> = moves.departures_from(path).filter(|d| d.to == to).collect();
    Destination {
      to: to.to_string(),
      lines,
      start: gone.iter().map(|d| d.start).min().unwrap_or(1),
      end: gone.iter().map(|d| d.end).max().unwrap_or(1),
      alike: gone.iter().map(|d| d.similarity).sum::<f32>() / gone.len().max(1) as f32,
    }
  };
  match moves.split_into(path).filter(|into| into.len() > 1) {
    Some(into) => into.iter().map(|(to, n)| place(to, *n)).collect(),
    None => moves
      .departures_from(path)
      .next()
      .map(|d| vec![place(&d.to, removed)])
      .unwrap_or_default(),
  }
}
