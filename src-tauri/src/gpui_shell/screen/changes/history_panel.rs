//! The line history panel, docked beside the diff with the move-aware
//! diff: pick a line, or shift-click a range, and step through what each
//! commit of the stack did to those lines.

use gpui::AnyElement;
use treq_hunk_trace::history::{Change, History, Place};
use treq_ui::SelectorExt as _;

use super::*;
use crate::gpui_shell::ui::zpx;

/// The panel's width.
const WIDTH: f32 = 380.;

/// The lines a panel shows: path, then first and last new line number.
type Picked = (String, u32, u32);

pub(super) struct HistoryPanel {
  picked: Picked,
  /// `None` while it is read.
  result: Option<Result<History, String>>,
  /// The entry shown.
  step: usize,
  /// Compare with the code before the stack, not the step before.
  against_base: bool,
}

impl ChangesView {
  /// The lines the selection covers, by their number after the change.
  fn picked_lines(&self) -> Option<Picked> {
    let sel = self.review.selection.as_ref()?;
    let card = self.diff.cards.iter().find(|c| c.path == sel.path)?;
    let prep = card.prepared.as_ref()?;
    let numbers: Vec<u32> = sel
      .lines
      .iter()
      .filter_map(|(h, l)| prep.numbers.get(*h)?.get(*l)?.1)
      .collect();
    Some((
      sel.path.clone(),
      *numbers.iter().min()?,
      *numbers.iter().max()?,
    ))
  }

  /// Reads the history of the picked lines when they change.
  pub(super) fn sync_history(&mut self, cx: &mut Context<Self>) {
    let picked = self.move_aware.then(|| self.picked_lines()).flatten();
    let Some(picked) = picked else {
      self.history = None;
      return;
    };
    if self.history.as_ref().is_some_and(|h| h.picked == picked) {
      return;
    }
    self.history = Some(HistoryPanel {
      picked: picked.clone(),
      result: None,
      step: 0,
      against_base: false,
    });
    let (path, start, end) = picked.clone();
    self.run_changed(
      move |host, parent| {
        host.line_history(
          &parent.repo_path,
          parent.workspace_id(),
          &path,
          start as usize,
          end as usize,
        )
      },
      move |view, read, _| {
        let Some(panel) = view.history.as_mut().filter(|h| h.picked == picked) else {
          return false;
        };
        // The newest change first: the step that made the lines as they read now.
        panel.step = read
          .as_ref()
          .map_or(0, |h| h.entries.len().saturating_sub(1));
        panel.result = Some(read);
        true
      },
      cx,
    );
  }

  /// The panel, when lines are picked with the move-aware diff.
  pub(super) fn history_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let panel = self.history.as_ref()?;
    let p = theme::palette(self.dark);
    let (path, start, end) = &panel.picked;
    let range = if start == end {
      format!("{path}:{start}")
    } else {
      format!("{path}:{start}\u{2013}{end}")
    };
    let body = match &panel.result {
      None => div()
        .text_color(p.muted_foreground)
        .child("Reading the stack\u{2026}")
        .into_any_element(),
      Some(Err(e)) => div()
        .text_color(p.destructive)
        .child(e.clone())
        .into_any_element(),
      Some(Ok(h)) if h.entries.is_empty() => div()
        .text_color(p.muted_foreground)
        .child("No commit in the stack changed these lines.")
        .into_any_element(),
      Some(Ok(h)) => self.history_steps(h, panel, &p, cx),
    };
    Some(
      div()
        .selector("line-history")
        .role(gpui::Role::Region)
        .aria_label("Line history")
        .w(zpx(WIDTH))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .border_l_1()
        .border_color(p.border)
        .bg(p.background)
        .child(
          div()
            .flex()
            .items_center()
            .gap_2()
            .child(
              div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Line history"),
            )
            .child(
              div()
                .flex_1()
                .min_w_0()
                .truncate()
                .map(ui::mono)
                .text_color(p.muted_foreground)
                .child(range),
            ),
        )
        .child(body)
        .test_support()
        .into_any_element(),
    )
  }

  fn history_steps(
    &self,
    h: &History,
    panel: &HistoryPanel,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let n = h.entries.len();
    let step = panel.step.min(n - 1);
    let entry = &h.entries[step];
    let older: Option<&Place> = if panel.against_base {
      h.before.as_ref()
    } else {
      step
        .checked_sub(1)
        .map(|i| &h.entries[i].place)
        .or(h.before.as_ref())
    };
    let (label, tone) = change_label(&entry.change);
    let stepper = div()
      .flex()
      .items_center()
      .gap_2()
      .child(
        Button::new("history-prev", p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .icon(theme::ICON_CHEVRON_LEFT, 12.)
          .aria_label("Previous step")
          .disabled(step == 0)
          .on_click(cx.listener(|view, _, _, cx| view.move_step(-1, cx))),
      )
      .child(
        div()
          .selector("history-step")
          .role(gpui::Role::Status)
          .aria_label(format!("Step {} of {n}", step + 1))
          .flex_1()
          .text_center()
          .text_color(p.muted_foreground)
          .child(format!("Step {} of {n}", step + 1)),
      )
      .child(
        Button::new("history-next", p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .icon(theme::ICON_CHEVRON_RIGHT, 12.)
          .aria_label("Next step")
          .disabled(step + 1 >= n)
          .on_click(cx.listener(|view, _, _, cx| view.move_step(1, cx))),
      );
    let steps = div()
      .flex()
      .flex_col()
      .gap_0p5()
      .children(h.entries.iter().enumerate().map(|(i, e)| {
        let current = i == step;
        let (what, color) = change_label(&e.change);
        let color = tone_color(color, p);
        div()
          .selector(SharedString::from(format!("history-entry-{i}")))
          .role(gpui::Role::Button)
          .aria_label(format!("{}: {what}", e.title))
          .flex()
          .items_center()
          .gap_2()
          .px_2()
          .py_1()
          .rounded(zpx(4.))
          .when(current, |this| this.bg(p.selected()))
          .cursor_pointer()
          .hover(move |s| s.bg(p.hover()))
          .on_click(cx.listener(move |view, _, _, cx| {
            if let Some(panel) = view.history.as_mut() {
              panel.step = i;
              cx.notify();
            }
          }))
          .child(div().size_2().flex_none().rounded_full().bg(color))
          .child(div().flex_1().min_w_0().truncate().child(e.title.clone()))
          .child(div().flex_none().text_color(color).child(what))
          .test_support()
      }));
    let compare = div()
      .flex()
      .items_center()
      .gap_1()
      .child(
        div()
          .text_color(p.muted_foreground)
          .mr_1()
          .child("Compare with"),
      )
      .child(
        Button::new("history-against-step", p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .label("Previous step")
          .aria_label("Compare with the previous step")
          .pressed(!panel.against_base)
          .on_click(cx.listener(|view, _, _, cx| view.compare_base(false, cx))),
      )
      .child(
        Button::new("history-against-base", p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .label("Before the stack")
          .aria_label("Compare with the code before the stack")
          .pressed(panel.against_base)
          .on_click(cx.listener(|view, _, _, cx| view.compare_base(true, cx))),
      );
    let place = |pl: &Place| format!("{}:{}\u{2013}{}", pl.path, pl.start, pl.end);
    let diff_rows = line_diff(
      older.map_or(&[][..], |o| o.lines.as_slice()),
      &entry.place.lines,
    );
    let diff = div()
      .selector("history-diff")
      .flex()
      .flex_col()
      .rounded(zpx(6.))
      .border_1()
      .border_color(p.border)
      .overflow_hidden()
      .map(ui::mono)
      .child(
        div()
          .px_2()
          .py_1()
          .bg(p.muted.opacity(0.6))
          .text_color(p.muted_foreground)
          .truncate()
          .child(match older {
            Some(o) if o.path != entry.place.path => {
              format!("{} \u{2192} {}", place(o), place(&entry.place))
            }
            _ => place(&entry.place),
          }),
      )
      .children(diff_rows.into_iter().map(|(sign, text)| {
        let (bg, fg) = match sign {
          '-' => (Some(ui::Tone::DiffRemoved.tint(p)), p.foreground),
          '+' => (Some(ui::Tone::DiffAdded.tint(p)), p.foreground),
          _ => (None, p.muted_foreground),
        };
        div()
          .flex()
          .px_2()
          .when_some(bg, |this, bg| this.bg(bg))
          .text_color(fg)
          .child(div().w_4().flex_none().child(sign.to_string()))
          .child(div().whitespace_nowrap().child(text))
      }));
    div()
      .flex()
      .flex_col()
      .gap_3()
      .min_h_0()
      .child(stepper)
      .child(
        div()
          .flex()
          .flex_col()
          .gap_1()
          .child(
            div()
              .font_weight(gpui::FontWeight::MEDIUM)
              .truncate()
              .child(entry.title.clone()),
          )
          .child(div().text_color(tone_color(tone, p)).child(label)),
      )
      .child(compare)
      .child(diff)
      .child(steps)
      .into_any_element()
  }

  fn move_step(&mut self, by: isize, cx: &mut Context<Self>) {
    if let Some(panel) = self.history.as_mut() {
      let n = panel
        .result
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map_or(0, |h| h.entries.len());
      panel.step = panel
        .step
        .saturating_add_signed(by)
        .min(n.saturating_sub(1));
      cx.notify();
    }
  }

  fn compare_base(&mut self, on: bool, cx: &mut Context<Self>) {
    if let Some(panel) = self.history.as_mut() {
      panel.against_base = on;
      cx.notify();
    }
  }
}

/// What a step did, and its colour.
fn change_label(change: &Change) -> (String, ui::Tone) {
  match change {
    Change::Unchanged => ("Unchanged".into(), ui::Tone::Neutral),
    Change::Edited => ("Edited".into(), ui::Tone::Warning),
    Change::MovedFrom(from) => (format!("Moved from {from}"), ui::Tone::Primary),
    Change::MergedFrom(from) => (format!("Merged in from {from}"), ui::Tone::GitMerged),
    Change::JoinedFrom(files) => (
      format!("Brought together from {} files", files.len()),
      ui::Tone::GitMerged,
    ),
    Change::Added => ("Added".into(), ui::Tone::DiffAdded),
  }
}

fn tone_color(tone: ui::Tone, p: &Palette) -> gpui::Hsla {
  tone.color(p)
}

/// `old` against `new`, line by line: ' ' kept, '-' removed, '+' added.
pub(super) fn line_diff(old: &[String], new: &[String]) -> Vec<(char, String)> {
  let (n, m) = (old.len(), new.len());
  // Longest common subsequence, from the ends.
  let mut lcs = vec![vec![0usize; m + 1]; n + 1];
  for i in (0..n).rev() {
    for j in (0..m).rev() {
      lcs[i][j] = if old[i] == new[j] {
        lcs[i + 1][j + 1] + 1
      } else {
        lcs[i + 1][j].max(lcs[i][j + 1])
      };
    }
  }
  let (mut i, mut j, mut out) = (0, 0, Vec::new());
  while i < n || j < m {
    if i < n && j < m && old[i] == new[j] {
      out.push((' ', new[j].clone()));
      (i, j) = (i + 1, j + 1);
    } else if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
      out.push(('+', new[j].clone()));
      j += 1;
    } else {
      out.push(('-', old[i].clone()));
      i += 1;
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn v(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| l.to_string()).collect()
  }

  #[test]
  fn line_diff_keeps_common_lines_and_marks_the_rest() {
    let diff = line_diff(&v(&["a", "b", "c"]), &v(&["a", "B", "c", "d"]));
    let signs: String = diff.iter().map(|(s, _)| *s).collect();
    assert_eq!(signs, " +- +");
  }

  #[test]
  fn line_diff_of_nothing_before_adds_every_line() {
    let diff = line_diff(&[], &v(&["a", "b"]));
    assert_eq!(diff, vec![('+', "a".into()), ('+', "b".into())]);
  }
}
