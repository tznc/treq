//! The line history panel, docked beside the diff with the move-aware
//! diff: pick a line, or shift-click a range, and step through what each
//! commit of the stack did to those lines.

use gpui::AnyElement;
use treq_hunk_trace::history::{Change, History};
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
      Some(Ok(h)) => div()
        .text_color(p.muted_foreground)
        .child(summary(h))
        .into_any_element(),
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

#[cfg(test)]
mod tests {
  use super::*;

  fn v(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| l.to_string()).collect()
  }

  fn entry(change: Change, start: usize, lines: &[&str]) -> treq_hunk_trace::history::Entry {
    treq_hunk_trace::history::Entry {
      snapshot: 1,
      title: "step".into(),
      change,
      place: treq_hunk_trace::history::Place {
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
  fn summary_reads_the_steps_in_order() {
    let base = treq_hunk_trace::history::Place {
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
}
