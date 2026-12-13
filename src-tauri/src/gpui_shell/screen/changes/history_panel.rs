//! The line history panel, docked beside the diff with the move-aware
//! diff: pick a line, or shift-click a range, and step through what each
//! commit of the stack did to those lines.

use gpui::AnyElement;
use treq_hunk_trace::history::{Change, History, Place};
use treq_ui::SelectorExt as _;

use super::*;
use crate::gpui_shell::ui::{radius, zpx};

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
    let count = end - start + 1;
    let range = lines_at(path, *start as usize, *end as usize);
    let body = match &panel.result {
      None => ui::Loading::new("history-loading", &p)
        .label("Reading the stack\u{2026}")
        .into_any_element(),
      Some(Err(e)) => {
        ui::EmptyState::failed("history-error", "Couldn't read the history", e.clone(), &p)
          .action(ui::error_actions(
            "history",
            e.clone(),
            Some(Box::new(cx.listener(|view, _, _, cx| {
              view.history = None;
              view.sync_history(cx);
              cx.notify();
            }))),
            &p,
          ))
          .into_any_element()
      }
      Some(Ok(h)) if h.entries.is_empty() => ui::EmptyState::new(
        "history-empty",
        "No commit in the stack changed these lines.",
        &p,
      )
      .into_any_element(),
      Some(Ok(h)) => self.history_steps(h, panel, &p, cx),
    };
    let muted = p.muted_foreground;
    let close = div()
      .selector("history-close")
      .role(gpui::Role::Button)
      .aria_label("Close block history")
      .p_1()
      .rounded(radius::SM)
      .cursor_pointer()
      .hover(move |s| s.bg(p.hover()))
      .on_click(cx.listener(|view, _, _, cx| {
        view.review.selection = None;
        view.history = None;
        cx.notify();
      }))
      .child(ui::icon(theme::ICON_X, 14., muted))
      .test_support();
    let lines = if count == 1 { "line" } else { "lines" };
    Some(
      div()
        .selector("line-history")
        .role(gpui::Role::Region)
        .aria_label("Block history")
        .w(zpx(WIDTH))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .gap_4()
        .p_4()
        .border_l_1()
        .border_color(p.border)
        .bg(p.sidebar)
        .child(
          div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
              div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                  div()
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(format!("Block history \u{b7} {count} {lines}")),
                )
                .child(close),
            )
            .child(
              div()
                .truncate()
                .map(ui::mono)
                .text_color(muted)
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
    let previous = step.checked_sub(1).map(|i| &h.entries[i]);
    let older: Option<&Place> = if panel.against_base {
      h.before.as_ref()
    } else {
      previous.map(|e| &e.place).or(h.before.as_ref())
    };
    let muted = p.muted_foreground;
    let fg = p.foreground;
    // One dot a step, coloured by what it did; "Before" is the stack's base.
    let stop = |label: String, word: String, color: gpui::Hsla, current: bool| {
      div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .child(
          div()
            .size(zpx(14.))
            .flex_none()
            .rounded_full()
            .border_2()
            .border_color(color)
            .bg(if current { color } else { p.sidebar }),
        )
        .child(
          // Step label. ast-grep-ignore: gpui-text-xs-short-label-only
          ui::text(div(), ui::TextSize::Xs)
            .text_color(if current { fg } else { muted })
            .child(label),
        )
        .child(
          // One-word tag. ast-grep-ignore: gpui-text-xs-short-label-only
          ui::text(div(), ui::TextSize::Xs)
            .text_color(color)
            .child(word),
        )
    };
    let mut stops: Vec<AnyElement> = Vec::new();
    if h.before.is_some() {
      stops.push(
        stop(
          "Before".into(),
          "Written".into(),
          ui::Tone::DiffAdded.color(p),
          false,
        )
        .into_any_element(),
      );
    }
    for (i, e) in h.entries.iter().enumerate() {
      let word = short_word(&e.change);
      let color = tone_color(change_label(&e.change).1, p);
      stops.push(
        stop(format!("#{}", i + 1), capitalized(word), color, i == step)
          .selector(SharedString::from(format!("history-entry-{i}")))
          .role(gpui::Role::Button)
          .aria_label(format!("Step {} of {n}: {}, {word}", i + 1, e.title))
          .cursor_pointer()
          .on_click(cx.listener(move |view, _, _, cx| {
            if let Some(panel) = view.history.as_mut() {
              panel.step = i;
              cx.notify();
            }
          }))
          .test_support()
          .into_any_element(),
      );
    }
    let timeline = div()
      .selector("history-timeline")
      .relative()
      .flex()
      .items_start()
      // The line the dots sit on.
      .child(
        div()
          .absolute()
          .top(zpx(6.))
          .left(zpx(24.))
          .right(zpx(24.))
          .h(zpx(2.))
          .bg(p.border),
      )
      .children(stops);
    let diff_rows = line_diff(
      older.map_or(&[][..], |o| o.lines.as_slice()),
      &entry.place.lines,
    );
    let edited = diff_rows.iter().any(|(s, _)| *s != ' ');
    let (label, tone) = change_label(&entry.change);
    let moved = matches!(
      entry.change,
      Change::MovedFrom(_) | Change::MergedFrom(_) | Change::JoinedFrom(_)
    );
    let label = if moved && edited && !panel.against_base {
      format!("{label} \u{b7} edited")
    } else {
      label
    };
    let place = |pl: &Place| lines_at(&pl.path, pl.start, pl.end);
    let against = match (panel.against_base, previous) {
      (false, Some(prev)) => format!("compared with #{step} {}", prev.title),
      _ => "compared with the code before the stack".to_string(),
    };
    let heading = div()
      .selector("history-step")
      .role(gpui::Role::Status)
      .aria_label(format!("Step {} of {n}", step + 1))
      .flex()
      .flex_col()
      .gap_0p5()
      .child(
        div()
          .flex()
          .flex_wrap()
          .items_baseline()
          .gap_2()
          .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(format!(
            "#{} {}",
            step + 1,
            entry.title
          )))
          .child(div().text_color(tone_color(tone, p)).child(label)),
      )
      .child(
        ui::text(div(), ui::TextSize::Sm)
          .text_color(muted)
          .child(format!("{} \u{b7} {against}", place(&entry.place))),
      );
    let segment =
      |id: &'static str, text: &'static str, aria: &'static str, on: bool, base: bool| {
        Button::new(id, p)
          .variant(if on { Variant::Default } else { Variant::Ghost })
          .size(Size::Sm)
          .label(text)
          .aria_label(aria)
          .pressed(on)
          .on_click(cx.listener(move |view, _, _, cx| view.compare_base(base, cx)))
      };
    let compare = div()
      .flex()
      .items_center()
      .gap_2()
      .child(div().text_color(muted).child("Compare with"))
      .child(
        div()
          .flex()
          .rounded(radius::MD)
          .border_1()
          .border_color(p.border)
          .overflow_hidden()
          .child(segment(
            "history-against-step",
            "previous step",
            "Compare with the previous step",
            !panel.against_base,
            false,
          ))
          .child(segment(
            "history-against-base",
            "before the stack",
            "Compare with the code before the stack",
            panel.against_base,
            true,
          )),
      );
    let rows = numbered(
      older.map_or(entry.place.start, |o| o.start) as u32,
      entry.place.start as u32,
      diff_rows,
    );
    let diff = div()
      .selector("history-diff")
      .flex()
      .flex_col()
      .py_1()
      .rounded(radius::MD)
      .border_1()
      .border_color(p.border)
      .bg(p.background)
      .overflow_hidden()
      .map(ui::mono)
      .children(rows.into_iter().map(|(number, sign, text)| {
        let bg = match sign {
          '-' => Some(ui::Tone::DiffRemoved.tint(p)),
          '+' => Some(ui::Tone::DiffAdded.tint(p)),
          _ => None,
        };
        div()
          .flex()
          .px_2()
          .when_some(bg, |this, bg| this.bg(bg))
          .child(
            div()
              .w(zpx(28.))
              .flex_none()
              .text_color(muted)
              .child(number.to_string()),
          )
          .child(
            div()
              .w_4()
              .flex_none()
              .text_color(muted)
              .child(sign.to_string()),
          )
          .child(div().whitespace_nowrap().child(text))
      }));
    div()
      .flex()
      .flex_col()
      .gap_4()
      .min_h_0()
      .child(timeline)
      .child(heading)
      .child(compare)
      .child(diff)
      .child(
        ui::text(div(), ui::TextSize::Sm)
          .text_color(muted)
          .child(summary(h)),
      )
      .into_any_element()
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
    Change::MovedFrom(from) => (format!("Moved from {from}"), ui::Tone::GitMerged),
    Change::MergedFrom(from) => (format!("Merged in from {from}"), ui::Tone::GitMerged),
    Change::JoinedFrom(files) => (
      format!("Brought together from {} files", files.len()),
      ui::Tone::GitMerged,
    ),
    Change::Added => ("Added".into(), ui::Tone::DiffAdded),
  }
}

/// `path:start–end`, or `path:start` for one line.
fn lines_at(path: &str, start: usize, end: usize) -> String {
  if start == end {
    format!("{path}:{start}")
  } else {
    format!("{path}:{start}\u{2013}{end}")
  }
}

/// What a step did, in a word, for the timeline and the summary.
fn short_word(change: &Change) -> &'static str {
  match change {
    Change::Unchanged => "unchanged",
    Change::Edited => "edited",
    Change::MovedFrom(_) => "moved",
    Change::MergedFrom(_) => "merged",
    Change::JoinedFrom(_) => "joined",
    Change::Added => "added",
  }
}

fn capitalized(word: &str) -> String {
  let mut chars = word.chars();
  chars
    .next()
    .map(|c| c.to_uppercase().chain(chars).collect())
    .unwrap_or_default()
}

/// "Through the stack: written, moved, edited · edited in 1 commit": each
/// step in a word, and how many commits changed the lines.
pub(super) fn summary(h: &History) -> String {
  let words: Vec<&str> = h
    .before
    .iter()
    .map(|_| "written")
    .chain(h.entries.iter().map(|e| short_word(&e.change)))
    .collect();
  let mut before = h.before.as_ref();
  let mut edits = 0;
  for e in &h.entries {
    if let Some(old) = before {
      if e.change != Change::Added && old.lines != e.place.lines {
        edits += 1;
      }
    }
    before = Some(&e.place);
  }
  let mut out = format!("Through the stack: {}", words.join(", "));
  if edits > 0 {
    let commits = if edits == 1 { "commit" } else { "commits" };
    out.push_str(&format!(" \u{b7} edited in {edits} {commits}"));
  }
  out
}

/// Diff rows with their line numbers: the old one for a removed line, the
/// new one for the rest.
pub(super) fn numbered(
  old_start: u32,
  new_start: u32,
  rows: Vec<(char, String)>,
) -> Vec<(u32, char, String)> {
  let (mut old, mut new) = (old_start, new_start);
  rows
    .into_iter()
    .map(|(sign, text)| match sign {
      '-' => {
        old += 1;
        (old - 1, sign, text)
      }
      '+' => {
        new += 1;
        (new - 1, sign, text)
      }
      _ => {
        old += 1;
        new += 1;
        (new - 1, sign, text)
      }
    })
    .collect()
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
    } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
      out.push(('-', old[i].clone()));
      i += 1;
    } else {
      out.push(('+', new[j].clone()));
      j += 1;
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
  fn line_diff_removes_before_it_adds() {
    let diff = line_diff(&v(&["a", "b", "c"]), &v(&["a", "B", "c", "d"]));
    let signs: String = diff.iter().map(|(s, _)| *s).collect();
    assert_eq!(signs, " -+ +");
  }

  fn entry(change: Change, start: usize, lines: &[&str]) -> treq_hunk_trace::history::Entry {
    treq_hunk_trace::history::Entry {
      snapshot: 1,
      title: "step".into(),
      change,
      place: Place {
        path: "a.rs".into(),
        start,
        end: start + lines.len() - 1,
        lines: v(lines),
      },
    }
  }

  #[test]
  fn lines_at_names_one_line_without_a_range() {
    assert_eq!(lines_at("a.ts", 18, 18), "a.ts:18");
    assert_eq!(lines_at("a.ts", 9, 16), "a.ts:9\u{2013}16");
  }

  #[test]
  fn numbered_gives_each_row_its_line() {
    let rows = numbered(10, 3, line_diff(&v(&["a", "b"]), &v(&["a", "c"])));
    assert_eq!(
      rows,
      vec![
        (3, ' ', "a".to_string()),
        (11, '-', "b".to_string()),
        (4, '+', "c".to_string())
      ]
    );
  }

  #[test]
  fn summary_reads_the_steps_in_order() {
    let base = Place {
      path: "a.rs".into(),
      start: 1,
      end: 1,
      lines: v(&["a"]),
    };
    let h = History {
      before: Some(base),
      entries: vec![
        entry(Change::MovedFrom("b.rs".into()), 5, &["a"]),
        entry(Change::Edited, 5, &["A"]),
        entry(Change::Unchanged, 5, &["A"]),
      ],
    };
    assert_eq!(
      summary(&h),
      "Through the stack: written, moved, edited, unchanged \u{b7} edited in 1 commit"
    );
  }

  #[test]
  fn summary_of_lines_the_stack_wrote_says_added() {
    let h = History {
      before: None,
      entries: vec![entry(Change::Added, 1, &["a"])],
    };
    assert_eq!(summary(&h), "Through the stack: added");
  }

  #[test]
  fn line_diff_of_nothing_before_adds_every_line() {
    let diff = line_diff(&[], &v(&["a", "b"]));
    assert_eq!(diff, vec![('+', "a".into()), ('+', "b".into())]);
  }
}
