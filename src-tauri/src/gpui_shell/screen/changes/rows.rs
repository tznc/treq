//! The diff as a virtual list. Every file card is cut into rows (its head,
//! a hunk's header, its lines, the context lines read around it and its
//! conflict cards), and a [`gpui::list`] builds and lays out only the rows
//! on screen, so a frame costs the same for five lines or five thousand.
//!
//! What a row draws is derived from the view each frame; only line numbers
//! and the character-level marks are kept between frames, per file, until
//! its diff changes.

use gpui_kit::base::ObservedElement;
use gpui_kit::base::TestSupportExt as _;
use std::{
  collections::{BTreeSet, HashMap, HashSet},
  ops::Range,
  rc::Rc,
  sync::Arc,
  time::{Duration, Instant},
};
use treq_ui::SelectorExt as _;

use tauri_plugin_gpui::gpui::{
  self, div, list, prelude::*, px, AnyElement, Context, ListAlignment, ListOffset, ListState,
  MouseButton, Pixels, SharedString, Stateful, Window,
};

use super::{context_row, ChangesView, Dir};
use crate::gpui_shell::ui::radius;
use crate::{
  gpui_shell::{
    screen::{
      changes_data::{
        bare_note, body, committed_hunks, conflict_lines, conflicts, context_row_numbers, is_bare,
        is_collapsed, line_counts, Body, BodyInput, Conflict, FileHunks,
      },
      changes_moves::{DiffFile, How, Moves},
      changes_review::FILE_HUNK,
      commits_data::{line_number, line_numbers},
      highlight, intraline,
    },
    theme::{self, Palette},
    ui::{self, TextSize},
  },
  jj::JjDiffHunk,
};

/// A file card in the diff.
pub(super) struct Card {
  pub(super) path: String,
  pub(super) status: String,
  pub(super) old_path: Option<String>,
  pub(super) committed: bool,
  pub(super) conflicted: bool,
  pub(super) body: Body,
  pub(super) shut: bool,
  /// What the header says changed when the card is bare.
  pub(super) note: Option<String>,
  /// Hunks of a branch diff already committed, by index.
  settled: HashSet<usize>,
  regions: Vec<Conflict>,
  pub(super) prepared: Option<Rc<Prepared>>,
}

/// One row of the list, by card index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
  /// The card's header and file comments, and everything below them when
  /// the card shows no hunks.
  Head(usize, Body),
  /// A hunk's `@@` header, and whether it reads more lines above.
  HunkHeader(usize, usize, bool),
  /// A line "Show more lines" read, by hunk, side and index.
  Context(usize, usize, Dir, usize),
  /// A diff line, with its comments and comment box.
  Line(usize, usize, usize),
  /// A conflict region, by its index in the card's regions.
  Conflict(usize, usize),
  /// "Show more lines below" under a hunk.
  Below(usize, usize),
  /// Removed lines that moved elsewhere in the diff, as one row, by the
  /// hunk and the run's first line.
  Departed(usize, usize, usize),
  /// Lines that arrived unchanged from one file, as one row that opens
  /// them, by the hunk, the block's first line and how many.
  Arrived(usize, usize, usize, usize),
  /// A hunk marked reviewed, folded to one row.
  Reviewed(usize, usize),
  /// The space under the last card.
  End,
}

impl Row {
  fn card(self) -> Option<usize> {
    match self {
      Row::Head(c, _)
      | Row::HunkHeader(c, ..)
      | Row::Context(c, ..)
      | Row::Line(c, ..)
      | Row::Conflict(c, _)
      | Row::Below(c, _)
      | Row::Departed(c, ..)
      | Row::Arrived(c, ..)
      | Row::Reviewed(c, _) => Some(c),
      Row::End => None,
    }
  }
}

/// Line numbers and character marks of one file's hunks.
pub(super) struct Prepared {
  /// The hunks these were derived from; a reload swaps the `Arc`.
  source: Option<Arc<Vec<JjDiffHunk>>>,
  pub(super) numbers: Vec<Vec<(Option<u32>, Option<u32>)>>,
  changed: Vec<HashMap<usize, Vec<Range<usize>>>>,
  spans: highlight::FileSpans,
}

impl Prepared {
  fn new(path: &str, source: Option<&Arc<Vec<JjDiffHunk>>>) -> Self {
    let hunks = source.map_or(&[][..], |h| h.as_slice());
    Self {
      spans: highlight::FileSpans::new(path, hunks.len()),
      source: source.cloned(),
      numbers: hunks.iter().map(line_numbers).collect(),
      changed: hunks
        .iter()
        .map(|h| intraline::changed_ranges(&h.lines))
        .collect(),
    }
  }

  fn matches(&self, source: Option<&Arc<Vec<JjDiffHunk>>>) -> bool {
    match (&self.source, source) {
      (Some(a), Some(b)) => Arc::ptr_eq(a, b),
      (None, None) => true,
      _ => false,
    }
  }
}

/// The list and the rows it was last told about.
pub(super) struct DiffRows {
  pub(super) list: ListState,
  pub(super) rows: Vec<Row>,
  pub(super) cards: Vec<Card>,
  prepared: HashMap<(String, bool), Rc<Prepared>>,
  /// The rem size the rows were measured at.
  rem: Pixels,
  /// What the rows were laid out from, so an unchanged frame keeps them.
  key: Option<Key>,
  /// Bumped each time the rows are laid out again: the find index and the
  /// placed threads are derived from the same inputs and follow it.
  pub(super) revision: u64,
  /// How long the last layout of the rows took.
  pub(super) layout_cost: Duration,
  /// The card whose header is pinned this frame. Read while the list lays
  /// out its rows, when its state can't be borrowed.
  pinned: Option<usize>,
  /// Where moved and merged lines came from and went, with the
  /// move-aware diff.
  pub(super) moves: Option<Rc<Moves>>,
  /// Each hunk's review status by path and hunk, with the move-aware diff.
  pub(super) review: HashMap<(String, usize), crate::core::review_decisions::Status>,
}

/// Every input of `layout_rows`. The snapshot, the hunks and the lines read
/// around them are too large to compare, so `ChangesView::layout_gen`
/// stands for them: it is bumped wherever any of them changes.
#[derive(PartialEq)]
struct Key {
  generation: u64,
  pr_error: bool,
  changeset_expanded: bool,
  show_committed: Option<bool>,
  /// Generated files the filter keeps because they are staged; `None`
  /// with the filter off.
  kept_generated: Option<BTreeSet<String>>,
  collapsed: HashSet<String>,
  expanded_large: HashSet<String>,
  loaded_generated: HashSet<String>,
  /// Files with a file comment or one being written.
  file_comments: BTreeSet<String>,
}

impl DiffRows {
  /// Whether the file's card is bare: read, with nothing to view.
  pub(super) fn bare(&self, path: &str, committed: bool) -> bool {
    self
      .cards
      .iter()
      .any(|c| c.body == Body::Bare && c.committed == committed && c.path == path)
  }
}

impl Default for DiffRows {
  fn default() -> Self {
    Self {
      // Draws a screen's worth either side, so scrolls and arrow keys rarely hit unmeasured rows.
      list: ListState::new(0, ListAlignment::Top, px(800.)),
      rows: Vec::new(),
      cards: Vec::new(),
      prepared: HashMap::new(),
      rem: px(0.),
      key: None,
      revision: 0,
      layout_cost: Duration::ZERO,
      pinned: None,
      moves: None,
      review: HashMap::new(),
    }
  }
}

/// A card's identity, which a row's index stands for.
fn card_key(cards: &[Card], row: Row) -> Option<(&str, bool)> {
  row
    .card()
    .and_then(|c| cards.get(c))
    .map(|c| (c.path.as_str(), c.committed))
}

impl ChangesView {
  /// The diff a card shows: the branch's for a file in
  /// [`Snapshot::shows_branch_diff`], else the working copy's, else the
  /// branch's.
  pub(super) fn shown_hunks(&self, path: &str) -> Option<&FileHunks> {
    let branch = self
      .snapshot
      .as_ref()
      .and_then(|s| s.committed_hunks.get(path));
    if self
      .snapshot
      .as_ref()
      .is_some_and(|s| s.shows_branch_diff(path))
    {
      return branch.or_else(|| self.hunks.get(path));
    }
    self.hunks.get(path).or(branch)
  }

  /// The hunks of a card shown as its branch diff that are already
  /// committed; none until its working copy's diff is read.
  fn settled_hunks(&self, path: &str) -> HashSet<usize> {
    let Some(snapshot) = self.snapshot.as_ref().filter(|s| s.shows_branch_diff(path)) else {
      return HashSet::new();
    };
    match (snapshot.committed_hunks.get(path), self.hunks.get(path)) {
      (Some(branch), Some(working)) if !working.loading && working.error.is_none() => {
        committed_hunks(&branch.hunks, &working.hunks)
      }
      _ => HashSet::new(),
    }
  }

  fn layout_key(&self) -> Key {
    let review = &self.review;
    Key {
      generation: self.layout_gen,
      pr_error: self.pr.as_ref().is_some_and(|pr| pr.error.is_some()),
      changeset_expanded: self.changeset_expanded,
      show_committed: self.options.show_committed,
      kept_generated: self.hide_generated.then(|| {
        self
          .snapshot
          .iter()
          .flat_map(|s| &s.generated)
          .filter(|p| self.staging.staged.contains(*p))
          .cloned()
          .collect()
      }),
      collapsed: self.collapsed_files.clone(),
      expanded_large: self.expanded_large.clone(),
      loaded_generated: self.loaded_generated.clone(),
      file_comments: review
        .comments
        .iter()
        .filter(|c| c.is_file())
        .map(|c| &c.file_path)
        .chain(
          review
            .draft
            .iter()
            .filter(|d| d.hunk_id == FILE_HUNK)
            .map(|d| &d.file_path),
        )
        .cloned()
        .collect(),
    }
  }

  /// The cards and rows the diff shows now. None while the tab shows a
  /// placeholder instead (loading, no changes, the large-changeset gate).
  fn layout_rows(&mut self) -> (Vec<Card>, Vec<Row>) {
    let Some(snapshot) = self.snapshot.as_ref() else {
      return Default::default();
    };
    if self.pr.as_ref().is_some_and(|pr| pr.error.is_some()) || self.large_changeset_gated() {
      return Default::default();
    }
    let conflicted: HashSet<String> = self.conflicted().into_iter().collect();
    type File = (
      String,
      String,
      Option<String>,
      Option<(String, String)>,
      bool,
    );
    let mut files: Vec<File> = snapshot
      .files
      .iter()
      .filter(|f| !self.hides(&f.path))
      .map(|f| {
        let (path, status, old_path) = (f.path.clone(), f.status.clone(), f.old_path.clone());
        (path, status, old_path, f.mode_change.clone(), false)
      })
      .collect();
    files.extend(
      self
        .visible_committed()
        .into_iter()
        .map(|f| (f.path, f.status, f.previous_path, f.mode_change, true)),
    );
    self.diff.moves = (self.move_aware && !self.raw_diff).then(|| {
      let diff: Vec<DiffFile> = files
        .iter()
        .filter_map(|(path, status, ..)| {
          let data = self.shown_hunks(path).filter(|d| !d.loading)?;
          Some(DiffFile {
            path,
            status,
            hunks: &data.hunks,
          })
        })
        .collect();
      Rc::new(Moves::read(&diff))
    });
    self.diff.review = if self.diff.moves.is_some() {
      let paths: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
      self.review_statuses(&paths)
    } else {
      HashMap::new()
    };
    let mut prepared = std::mem::take(&mut self.diff.prepared);
    let mut kept = HashMap::new();
    let mut cards = Vec::with_capacity(files.len());
    let mut rows = Vec::new();
    for (path, status, old_path, mode_change, committed) in files {
      let data = self.shown_hunks(&path);
      let input = BodyInput {
        path: &path,
        status: &status,
        renamed: old_path.is_some(),
        data,
        collapsed: self.collapsed_files.contains(&path),
        comment_activity: self.file_comment_activity(&path),
        expanded_large: self.expanded_large.contains(&path),
        generated: self.is_generated(&path),
        loaded_generated: self.loaded_generated.contains(&path),
        preview: self.previews.contains(&path),
      };
      let conflicted_file = conflicted.contains(&path);
      let bare = is_bare(&input, conflicted_file);
      // A deleted file whose lines all moved is shut until opened to them.
      let moved_away = status == "D" && self.moved_away(&path);
      // A deleted file that moved only some lines shows the rest as deleted.
      let partly_moved = status == "D"
        && !moved_away
        && self
          .diff
          .moves
          .as_ref()
          .is_some_and(|m| m.departures_from(&path).next().is_some());
      let opened = self.opened_moved_files.contains(&path);
      // A bare header has nothing below it unless file comments follow.
      let shut = if moved_away {
        !opened
      } else {
        is_collapsed(&input) || (bare && !input.comment_activity)
      };
      let kind = match (moved_away, opened) {
        (true, false) => Body::Collapsed,
        (true, true) => Body::Hunks,
        _ if partly_moved && !is_collapsed(&input) => Body::Hunks,
        _ if bare => Body::Bare,
        _ => body(&input),
      };
      let note = bare
        .then(|| bare_note(&status, mode_change.as_ref()))
        .flatten();
      let c = cards.len();
      rows.push(Row::Head(c, kind));
      let mut card = Card {
        conflicted: conflicted_file,
        settled: self.settled_hunks(&path),
        path,
        status,
        old_path,
        committed,
        body: kind,
        shut,
        note,
        regions: Vec::new(),
        prepared: None,
      };
      if kind == Body::Hunks {
        let hunks = data.map(|d| d.hunks.as_slice()).unwrap_or_default();
        let key = (card.path.clone(), committed);
        let source = data.map(|d| &d.hunks);
        let prep = match prepared.remove(&key) {
          Some(p) if p.matches(source) => p,
          _ => Rc::new(Prepared::new(&card.path, source)),
        };
        card.regions = conflicts(&card.path, hunks);
        self.hunk_rows(c, &card, hunks, &prep, &mut rows);
        card.prepared = Some(prep.clone());
        kept.insert(key, prep);
      }
      cards.push(card);
    }
    self.diff.prepared = kept;
    if !rows.is_empty() {
      rows.push(Row::End);
    }
    (cards, rows)
  }

  /// The rows of a card's hunks, as `hunks` drew them.
  fn hunk_rows(
    &self,
    c: usize,
    card: &Card,
    hunks: &[JjDiffHunk],
    prep: &Prepared,
    rows: &mut Vec<Row>,
  ) {
    let path = card.path.as_str();
    let in_region = conflict_lines(&card.regions);
    let mut drawn_regions: HashSet<usize> = HashSet::new();
    let read = |h: usize, dir: Dir| {
      self
        .context
        .get(&(path.to_string(), h, dir))
        .map_or(0, Vec::len)
    };
    for (h, hunk) in hunks.iter().enumerate() {
      if self.diff.review.get(&(path.to_string(), h))
        == Some(&crate::core::review_decisions::Status::Reviewed)
      {
        rows.push(Row::Reviewed(c, h));
        continue;
      }
      let before = read(h, Dir::Before);
      let (above, below) = self.context_ranges(path, hunks, h);
      // Lines above reaching the previous hunk or the file's start leave nothing to separate.
      let joined = above.is_none()
        && (before > 0
          || h
            .checked_sub(1)
            .is_some_and(|prev| read(prev, Dir::After) > 0));
      // A committed hunk keeps its header for the label, and a reviewable one for Mark reviewed.
      let reviewable = self.diff.review.contains_key(&(path.to_string(), h));
      if !joined || card.settled.contains(&h) || reviewable {
        rows.push(Row::HunkHeader(c, h, above.is_some()));
      }
      rows.extend((0..before).map(|i| Row::Context(c, h, Dir::Before, i)));
      let opened_away = card.status == "D" && self.moved_away(path);
      // Unchanged moved blocks show their first line until opened.
      let unchanged: HashMap<usize, usize> = self
        .diff
        .moves
        .as_ref()
        .map(|m| m.unchanged_runs(path, h, hunk.lines.len()))
        .unwrap_or_default()
        .into_iter()
        .collect();
      let mut skip_to = 0;
      for l in 0..hunk.lines.len() {
        if l < skip_to {
          continue;
        }
        if let Some(&n) = unchanged.get(&l) {
          rows.push(Row::Arrived(c, h, l, n));
          if !self.opened_moves.contains(&(path.to_string(), h, l)) {
            skip_to = l + n;
            continue;
          }
        }
        let new = prep.numbers[h].get(l).and_then(|n| n.1);
        if let Some(region) = new.and_then(|n| in_region.get(&(n as usize)).copied()) {
          if card.regions[region].region.start_line == new.unwrap_or(0) as usize
            && drawn_regions.insert(region)
          {
            rows.push(Row::Conflict(c, region));
          }
          continue;
        }
        // An opened moved-away file shows its lines, not where they went.
        if let Some(gone) = self.departed(path, h, l).filter(|_| !opened_away) {
          // The run's later lines are drawn by its first.
          let same_run = l > 0 && self.departed(path, h, l - 1).is_some_and(|d| d == gone);
          if !same_run {
            rows.push(Row::Departed(c, h, l));
          }
          continue;
        }
        rows.push(Row::Line(c, h, l));
      }
      rows.extend((0..read(h, Dir::After)).map(|i| Row::Context(c, h, Dir::After, i)));
      if below.is_some() {
        rows.push(Row::Below(c, h));
      }
    }
  }

  /// The run of moved lines removed line `l` of `path`'s hunk `h` went
  /// with, with the move-aware diff.
  fn departed(&self, path: &str, h: usize, l: usize) -> Option<usize> {
    self.diff.moves.as_ref()?.run(path, h, l)
  }

  /// Scrolls to line `new` of `path`'s card, as numbered after the change.
  /// Picks lines `start..=end` of `path`'s new side, as a gutter drag
  /// would, and scrolls to them: their history opens.
  pub(super) fn pick_new_lines(
    &mut self,
    path: &str,
    start: u32,
    end: u32,
    cx: &mut Context<Self>,
  ) {
    let lines: Vec<(usize, usize)> = self
      .diff
      .cards
      .iter()
      .find(|c| c.path == path)
      .and_then(|card| card.prepared.as_ref())
      .map(|prep| {
        prep
          .numbers
          .iter()
          .enumerate()
          .flat_map(|(h, lines)| {
            lines
              .iter()
              .enumerate()
              .filter(|(_, n)| n.1.is_some_and(|n| (start..=end).contains(&n)))
              .map(move |(l, _)| (h, l))
          })
          .collect()
      })
      .unwrap_or_default();
    // Picked lines in a closed block that moved unchanged open it.
    let opened: Vec<(String, usize, usize)> = match self.diff.moves.as_ref() {
      Some(moves) => lines
        .iter()
        .filter_map(|&(h, l)| {
          let len = self.shown_hunks(path)?.hunks.get(h)?.lines.len();
          let (start, _) = moves
            .unchanged_runs(path, h, len)
            .into_iter()
            .find(|(start, n)| (*start..start + n).contains(&l))?;
          Some((path.to_string(), h, start))
        })
        .collect(),
      None => Vec::new(),
    };
    for key in opened {
      if self.opened_moves.insert(key) {
        self.layout_gen += 1;
      }
    }
    if let (Some(&first), Some(&last)) = (lines.first(), lines.last()) {
      self.review.selection = Some(super::review::LineSelection {
        path: path.to_string(),
        anchor: first,
        head: last,
        lines,
        dragging: false,
      });
    }
    self.go_to_new_line(path, start, cx);
  }

  pub(super) fn go_to_new_line(&mut self, path: &str, new: u32, cx: &mut Context<Self>) {
    let at = self
      .diff
      .cards
      .iter()
      .find(|c| c.path == path)
      .and_then(|card| {
        let prep = card.prepared.as_ref()?;
        prep.numbers.iter().enumerate().find_map(|(h, lines)| {
          let l = lines.iter().position(|n| n.1 == Some(new))?;
          Some((h, l))
        })
      });
    if let Some(ix) = at
      .and_then(|at| self.line_row(path, at))
      .or_else(|| self.card_row(path))
    {
      self.scroll_to_row(ix);
      cx.notify();
    }
  }

  /// Brings the list up to date with the rows, keeping the measured
  /// heights of the rows that did not change.
  pub(super) fn sync_rows(&mut self, window: &mut Window) {
    let rem = window.rem_size();
    if rem != self.diff.rem {
      self.diff.rem = rem;
      self.diff.list.remeasure();
    }
    let key = self.layout_key();
    if self.diff.key.as_ref() == Some(&key) {
      return;
    }
    let started = Instant::now();
    let (cards, rows) = self.layout_rows();
    self.diff.layout_cost = started.elapsed();
    self.diff.key = Some(key);
    self.diff.revision += 1;
    let old = (&self.diff.rows, &self.diff.cards);
    let same = |a: Row, b: Row| a == b && card_key(old.1, a) == card_key(&cards, b);
    if old.0.len() == rows.len() && old.0.iter().zip(&rows).all(|(a, b)| same(*a, *b)) {
      self.diff.cards = cards;
      return;
    }
    let prefix = old
      .0
      .iter()
      .zip(&rows)
      .take_while(|(a, b)| same(**a, **b))
      .count();
    let suffix = old
      .0
      .iter()
      .rev()
      .zip(rows.iter().rev())
      .take(old.0.len().min(rows.len()) - prefix)
      .take_while(|(a, b)| same(**a, **b))
      .count();
    self
      .diff
      .list
      .splice(prefix..old.0.len() - suffix, rows.len() - prefix - suffix);
    self.diff.rows = rows;
    self.diff.cards = cards;
  }

  /// How many times the rows were laid out.
  #[cfg(test)]
  pub(in crate::gpui_shell::screen) fn layout_revision(&self) -> u64 {
    self.diff.revision
  }

  /// The row of a file's card.
  pub(super) fn card_row(&self, path: &str) -> Option<usize> {
    self
      .diff
      .rows
      .iter()
      .position(|r| matches!(r, Row::Head(c, _) if self.diff.cards[*c].path == path))
  }

  /// The row of a diff line.
  pub(super) fn line_row(&self, path: &str, (h, l): (usize, usize)) -> Option<usize> {
    let on_path = |c: &usize| self.diff.cards[*c].path == path;
    // A closed unchanged moved block's row draws its lines.
    self
      .diff
      .rows
      .iter()
      .position(|r| matches!(r, Row::Line(c, rh, rl) if (*rh, *rl) == (h, l) && on_path(c)))
      .or_else(|| {
        self.diff.rows.iter().position(|r| {
          matches!(r, Row::Arrived(c, rh, start, n)
            if *rh == h && (*start..start + n).contains(&l) && on_path(c))
        })
      })
  }

  /// The row of a conflict card, by the conflict's id.
  pub(super) fn conflict_row(&self, id: &str) -> Option<usize> {
    self.diff.rows.iter().position(
      |r| matches!(r, Row::Conflict(c, region) if self.diff.cards[*c].regions[*region].id == id),
    )
  }

  /// Puts row `ix` at the top of the list unless some of it already shows.
  /// The rows between may not be measured yet, so this is the one place
  /// a row can be scrolled to exactly; callers fine-tune once it is drawn.
  pub(super) fn reveal_row(&self, ix: usize) {
    let list = &self.diff.list;
    let view = list.viewport_bounds();
    let shows = list
      .bounds_for_item(ix)
      .is_some_and(|b| b.bottom() > view.top() && b.top() < view.bottom());
    if !shows {
      self.scroll_to_row(ix);
    }
  }

  /// Puts a card's top, and the gap above it, at the top of the list.
  pub(super) fn scroll_to_row(&self, ix: usize) {
    self.diff.list.scroll_to(ListOffset {
      item_ix: ix,
      offset_in_item: px(0.),
    });
  }

  /// The diff's list, with the header of the card it is scrolled into
  /// pinned over its top.
  pub(super) fn diff_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
    div()
      .selector("changes-diff-list")
      .relative()
      .size_full()
      .child(
        list(
          self.diff.list.clone(),
          cx.processor(|view, ix, window, cx| view.row(ix, window, cx)),
        )
        .size_full(),
      )
      .children(self.pinned_header(cx))
  }

  /// The card at the top of the list once its own header has scrolled
  /// out of view, and how far below the list's top the card ends, when
  /// that end is measured.
  fn pinned_card(&self) -> Option<(usize, Option<Pixels>)> {
    let list = &self.diff.list;
    let top = list.logical_scroll_top();
    let row = *self.diff.rows.get(top.item_ix)?;
    let c = row.card()?;
    // A head row starts with the `pt_4` gap above its card.
    if matches!(row, Row::Head(..)) && top.offset_in_item <= self.diff.rem {
      return None;
    }
    let end = top.item_ix
      + self.diff.rows[top.item_ix..]
        .iter()
        .take_while(|r| r.card() == Some(c))
        .count();
    let room = list
      .bounds_for_item(end)
      .map(|b| (b.top() - list.viewport_bounds().top()).max(px(0.)));
    Some((c, room))
  }

  /// The pinned card's header. It is cut to the room above the card's
  /// end, so the next card pushes it up and out.
  fn pinned_header(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let pinned = self.pinned_card();
    self.diff.pinned = pinned.map(|(c, _)| c);
    let (c, room) = pinned?;
    let p = theme::palette(self.dark);
    let shut = self.diff.cards[c].shut;
    let id = format!("pinned-file-header-{}", self.diff.cards[c].path);
    let header = self.card_header(c, &p, cx);
    Some(
      div()
        .selector(SharedString::from(id))
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .when_some(room, |this, room| this.max_h(room))
        .flex()
        .flex_col()
        .justify_end()
        .overflow_hidden()
        .block_mouse_except_scroll()
        .child(
          div()
            .flex_none()
            .border_x_1()
            .border_t_1()
            .when(shut, |this| this.border_b_1())
            .border_color(p.border)
            .bg(p.background)
            .child(header),
        )
        .into_any_element(),
    )
  }

  fn row(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    let Some(&row) = self.diff.rows.get(ix) else {
      return div().into_any_element();
    };
    let p = theme::palette(self.dark);
    let Some(c) = row.card() else {
      // The last card's gap, then room to scroll it up.
      return div().pt_4().pb_32().into_any_element();
    };
    let card = |r: Option<&Row>| r.and_then(|r| r.card());
    let top = !matches!(ix.checked_sub(1).and_then(|i| self.diff.rows.get(i)), Some(r) if card(Some(r)) == Some(c));
    let bottom = card(self.diff.rows.get(ix + 1)) != Some(c);
    let path = self.diff.cards[c].path.clone();
    let content = match row {
      Row::Head(..) => {
        let pinned = self.diff.pinned == Some(c);
        self.card_head(c, pinned, &p, cx)
      }
      _ => ui::text(div(), TextSize::Code)
        .font_family(theme::MONO_FONT)
        .child(self.body_line(row, &p, cx))
        .into_any_element(),
    };
    let frame = div()
      .when(bottom, |this| this.border_b_1().rounded_b(radius::LG))
      .border_x_1()
      .border_color(p.border)
      .overflow_hidden()
      .bg(p.background)
      .child(content);
    let frame = if top {
      // The card's head names the card for assistive tech.
      let id = format!("file-card-{path}");
      frame
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .role(gpui::Role::Group)
        .aria_label(path)
        .border_t_1()
        .rounded_t(radius::LG)
        .test_support()
        .into_any_element()
    } else {
      frame.into_any_element()
    };
    div()
      .when(top, |this| this.pt_4())
      .child(frame)
      .into_any_element()
  }

  /// A row below a card's head.
  fn body_line(&self, row: Row, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    let (c, h) = match row {
      Row::HunkHeader(c, h, _)
      | Row::Context(c, h, ..)
      | Row::Line(c, h, _)
      | Row::Below(c, h)
      | Row::Departed(c, h, _)
      | Row::Arrived(c, h, ..)
      | Row::Reviewed(c, h) => (c, h),
      Row::Conflict(c, region) => {
        return self
          .conflict_card(&self.diff.cards[c].regions[region], p, cx)
          .into_any_element();
      }
      Row::Head(..) | Row::End => return div().into_any_element(),
    };
    let card = &self.diff.cards[c];
    let path = card.path.as_str();
    let hunks = self
      .shown_hunks(path)
      .map(|d| d.hunks.as_slice())
      .unwrap_or_default();
    let Some(hunk) = hunks.get(h) else {
      return div().into_any_element();
    };
    let language = highlight::language(path);
    let border = p.border.opacity(0.4);
    let muted = p.muted_foreground;
    let gutter_cols = |el: ObservedElement<Stateful<gpui::Div>>| {
      el.child(div().w_24().flex_none().border_r_1().border_color(border))
        .child(div().w_6().flex_none())
        .child(div().w_5().flex_none())
    };
    match row {
      Row::HunkHeader(_, _, expandable) => {
        let file = path.to_string();
        gutter_cols(
          div()
            .selector(SharedString::from(format!("hunk-header-{path}-{h}")))
            .when(expandable, |this| {
              this.role(gpui::Role::Button).aria_label("Show more lines")
            })
            .flex()
            .bg(p.muted.opacity(0.6))
            .when(expandable, |this| {
              this
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover()))
                .on_click(cx.listener(move |view, _, _, cx| {
                  view.expand_context(&file, h, Dir::Before, false, cx)
                }))
            }),
        )
        .child(
          div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .px_2()
            .py_0p5()
            .when(expandable, |this| {
              this.child(
                div()
                  .mr_1()
                  .child(ui::icon(theme::ICON_CHEVRON_UP, 12., muted)),
              )
            })
            .child(
              div()
                .truncate()
                .text_color(muted)
                .child(hunk.header.clone()),
            )
            .when(expandable, |this| {
              this.child(
                // Expander button label. ast-grep-ignore: gpui-text-xs-short-label-only
                ui::text(div(), TextSize::Xs)
                  .ml_2()
                  .flex_none()
                  .text_color(muted)
                  .child("Show more lines above"),
              )
            })
            .when(card.settled.contains(&h), |this| {
              let label = div()
                .selector(SharedString::from(format!("committed-hunk-{path}-{h}")))
                .ml_2()
                .flex_none()
                .flex()
                .items_center()
                .gap_1();
              this.child(label.child(ui::Badge::new("Committed", p)))
            })
            // Between hunks the row above offers it, for the same gap.
            .when_some(
              (h == 0)
                .then(|| self.expand_all_range(path, hunks, h, Dir::Before))
                .flatten(),
              |this, range| this.child(self.expand_all_button(path, h, Dir::Before, range, cx)),
            )
            .children(self.review_controls(path, h, p, cx)),
        )
        .into_any_element()
      }
      Row::Context(_, _, dir, i) => {
        let lines = self
          .context
          .get(&(path.to_string(), h, dir))
          .map(Vec::as_slice)
          .unwrap_or_default();
        let line = lines.get(i).map_or("", String::as_str);
        let numbers = context_row_numbers(&hunk.header, dir == Dir::After, lines.len(), i);
        let side = if dir == Dir::After { "after" } else { "before" };
        context_row(
          format!("context-new-{path}-{h}-{side}-{i}"),
          numbers,
          line,
          language,
          p,
        )
        .into_any_element()
      }
      Row::Line(_, _, l) => {
        // Numbered with the card's other lines, not by counting up to this one.
        let numbers = card
          .prepared
          .as_ref()
          .and_then(|prep| prep.numbers.get(h)?.get(l).copied())
          .unwrap_or_else(|| line_number(hunk, l));
        let changed = card
          .prepared
          .as_ref()
          .and_then(|prep| prep.changed.get(h)?.get(&l))
          .map_or(&[][..], Vec::as_slice);
        div()
          .child(
            self
              .diff_line(
                path,
                hunks,
                h,
                l,
                numbers,
                changed,
                card
                  .prepared
                  .as_ref()
                  .and_then(|prep| prep.spans.hunk(h, &hunk.lines)),
                card.conflicted,
                p,
                cx,
              )
              .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, e: &gpui::MouseDownEvent, _, cx| view.line_menu(e.position, cx)),
              )
              .test_support(),
          )
          .children(self.line_extras(path, hunks, h, l, numbers, p, cx))
          .into_any_element()
      }
      Row::Below(..) => {
        let file = path.to_string();
        gutter_cols(
          div()
            .selector(SharedString::from(format!("expand-after-{path}-{h}")))
            .role(gpui::Role::Button)
            .aria_label(match self.context_ranges(path, hunks, h).1 {
              Some((start, _)) => format!("Show more lines of {path} from line {start}"),
              None => "Show more lines".to_string(),
            })
            .flex()
            .bg(p.muted.opacity(0.3))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover()))
            .on_click(cx.listener(move |view, _, _, cx| {
              view.expand_context(&file, h, Dir::After, false, cx)
            })),
        )
        .child(
          // Short label (expander button label). ast-grep-ignore: gpui-text-xs-short-label-only
          ui::text(div(), TextSize::Xs)
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .px_2()
            .py_0p5()
            .text_color(muted)
            .child(ui::icon(theme::ICON_CHEVRON_DOWN, 12., muted))
            .child("Show more lines below")
            .when_some(
              self.expand_all_range(path, hunks, h, Dir::After),
              |this, range| this.child(self.expand_all_button(path, h, Dir::After, range, cx)),
            ),
        )
        .test_support()
        .into_any_element()
      }
      Row::Departed(_, _, l) => self.departed_line(path, h, l, p, cx),
      Row::Arrived(_, _, l, n) => self.arrived_line(path, h, l, n, p, cx),
      Row::Reviewed(..) => self.reviewed_row(path, h, p, cx),
      Row::Head(..) | Row::Conflict(..) | Row::End => div().into_any_element(),
    }
  }

  /// A block that arrived unchanged, as one row: "▸ 22 lines moved
  /// unchanged from filters.rs:1–22", which a click opens or closes.
  fn arrived_line(
    &self,
    path: &str,
    h: usize,
    l: usize,
    n: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let Some(first) = self.diff.moves.as_ref().and_then(|m| m.arrival(path, h, l)) else {
      return div().into_any_element();
    };
    let last = self
      .diff
      .moves
      .as_ref()
      .and_then(|m| m.arrival(path, h, l + n - 1))
      .map_or(first.line, |a| a.line);
    let verb = match first.how {
      How::Moved => "moved",
      How::Merged => "merged in",
    };
    let open = self.opened_moves.contains(&(path.to_string(), h, l));
    let color = p.pr_merged;
    let key = (path.to_string(), h, l);
    div()
      .selector(SharedString::from(format!("arrived-{path}-{h}-{l}")))
      .role(gpui::Role::Button)
      .aria_label(format!(
        "{n} lines {verb} unchanged from {} lines {} to {last}",
        first.from, first.line
      ))
      .aria_expanded(open)
      .flex()
      .items_center()
      .gap_2()
      .px_3()
      .py_1()
      .border_l_2()
      .border_color(color)
      .bg(color.opacity(0.08))
      .cursor_pointer()
      .hover(move |s| s.bg(p.hover()))
      .on_click(cx.listener(move |view, _, _, cx| {
        if !view.opened_moves.remove(&key) {
          view.opened_moves.insert(key.clone());
        }
        view.layout_gen += 1;
        cx.notify();
      }))
      .child(ui::icon(
        if open {
          theme::ICON_CHEVRON_DOWN
        } else {
          theme::ICON_CHEVRON_RIGHT
        },
        12.,
        color,
      ))
      .child(
        div()
          .text_color(color)
          .child(format!("{n} lines {verb} unchanged from")),
      )
      .child(
        div()
          .map(ui::mono)
          .text_color(color)
          .child(format!("{}:{}\u{2013}{last}", first.from, first.line)),
      )
      .test_support()
      .into_any_element()
  }

  /// A run of removed lines that moved, as one line: how many, and where
  /// they went, which a click scrolls to.
  fn departed_line(
    &self,
    path: &str,
    h: usize,
    l: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let Some(moves) = self.diff.moves.as_ref() else {
      return div().into_any_element();
    };
    let (Some(run), Some(gone)) = (moves.run(path, h, l), moves.departure(path, h, l)) else {
      return div().into_any_element();
    };
    let count = self
      .shown_hunks(path)
      .and_then(|d| d.hunks.get(h))
      .map_or(1, |hunk| {
        (l..hunk.lines.len())
          .take_while(|&i| moves.run(path, h, i) == Some(run))
          .count()
      });
    let lines = if count == 1 { "line" } else { "lines" };
    let (verb, color) = match gone.how {
      How::Moved => ("moved to", p.pr_merged),
      How::Merged => ("merged into", p.pr_merged),
    };
    let place = if gone.start == gone.end {
      format!("{}:{}", gone.to, gone.start)
    } else {
      format!("{}:{}\u{2013}{}", gone.to, gone.start, gone.end)
    };
    let spoken = if gone.start == gone.end {
      format!("{count} {lines} {verb} {} line {}", gone.to, gone.start)
    } else {
      format!(
        "{count} {lines} {verb} {} lines {} to {}",
        gone.to, gone.start, gone.end
      )
    };
    let (to, start) = (gone.to.clone(), gone.start);
    let muted = p.muted_foreground;
    // The run's own lines: "lines 7–21 · fn matches".
    let (from_range, symbol) = self
      .diff
      .cards
      .iter()
      .find(|c| c.path == path)
      .and_then(|card| {
        let prep = card.prepared.as_ref()?;
        let numbers = prep.numbers.get(h)?;
        let first = numbers.get(l)?.0?;
        let last = numbers
          .get(l + count - 1)
          .and_then(|n| n.0)
          .unwrap_or(first);
        let hunk = self.shown_hunks(path)?.hunks.get(h)?;
        let symbol = (l..l + count)
          .filter_map(|i| hunk.lines.get(i))
          .map(|t| t.get(1..).unwrap_or(""))
          .find(|t| !t.trim().is_empty())
          .and_then(crate::gpui_shell::screen::changes_moves::symbol_of);
        let range = if first == last {
          format!("line {first}")
        } else {
          format!("lines {first}\u{2013}{last}")
        };
        Some((range, symbol))
      })
      .unwrap_or_else(|| (format!("{count} {lines}"), None));
    let what = match symbol {
      Some(symbol) => format!("{from_range} \u{b7} {symbol}"),
      None => from_range,
    };
    // The place is a link: it picks the lines there, which opens their history.
    let (pick_path, pick_start, pick_end) = (gone.to.clone(), gone.start, gone.end);
    let pick_label = if gone.start == gone.end {
      format!("Pick {} line {}", gone.to, gone.start)
    } else {
      format!("Pick {} lines {} to {}", gone.to, gone.start, gone.end)
    };
    let link = div()
      .selector(SharedString::from(format!("departed-link-{path}-{h}-{l}")))
      .role(gpui::Role::Link)
      .aria_label(pick_label)
      .text_color(color)
      .underline()
      .cursor_pointer()
      .on_click(cx.listener(move |view, _, _, cx| {
        cx.stop_propagation();
        view.pick_new_lines(&pick_path, pick_start, pick_end, cx);
      }))
      .child(place)
      .test_support();
    div()
      .selector(SharedString::from(format!("departed-{path}-{h}-{l}")))
      .role(gpui::Role::Button)
      .aria_label(spoken)
      .flex()
      .flex_wrap()
      .items_center()
      .gap_2()
      .px_3()
      .py_1()
      .border_l_2()
      .border_color(color)
      .bg(color.opacity(0.08))
      .cursor_pointer()
      .hover(move |s| s.bg(p.hover()))
      .on_click(cx.listener(move |view, _, _, cx| view.go_to_new_line(&to, start, cx)))
      .child(ui::icon(theme::ICON_ARROW_RIGHT, 12., color))
      .child(div().map(ui::mono).child(what))
      .child(div().text_color(muted).child(verb))
      .child(link)
      .child(
        div()
          .text_color(muted)
          .child(format!("{:.0}% alike", gone.similarity * 100.)),
      )
      .test_support()
      .into_any_element()
  }

  /// "Expand all (N lines)": reads the whole gap in one click.
  fn expand_all_button(
    &self,
    path: &str,
    h: usize,
    dir: Dir,
    (start, end): (usize, usize),
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let count = end + 1 - start;
    let p = theme::palette(self.dark);
    let id = match dir {
      Dir::Before => format!("expand-all-above-{path}-{h}"),
      Dir::After => format!("expand-all-{path}-{h}"),
    };
    let file = path.to_string();
    let hover = p.foreground;
    // Short label (expander button label). ast-grep-ignore: gpui-text-xs-short-label-only
    ui::text(div(), TextSize::Xs)
      .selector(SharedString::from(id))
      .role(gpui::Role::Button)
      .aria_label(format!(
        "Expand all {count} lines of {path} from line {start}"
      ))
      .ml_3()
      .flex_none()
      .text_color(p.muted_foreground)
      .cursor_pointer()
      .hover(move |s| s.text_color(hover))
      .on_click(cx.listener(move |view, _, _, cx| {
        // The row behind it reads twenty lines.
        cx.stop_propagation();
        view.expand_context(&file, h, dir, true, cx);
      }))
      .child(format!("Expand all ({count} lines)"))
      .test_support()
  }

  /// Added and removed lines of a card, for its header.
  pub(super) fn card_counts(&self, c: usize) -> (usize, usize) {
    self
      .shown_hunks(&self.diff.cards[c].path)
      .filter(|d| !d.loading)
      .map_or((0, 0), |d| line_counts(&d.hunks))
  }
}
