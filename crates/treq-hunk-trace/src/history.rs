//! The history of lines picked in the newest tree: what each earlier
//! snapshot (a stack's PR heads, oldest first) did to them.

use crate::align::AlignOptions;
use crate::lineage::{follow, Kind, Tree};
use crate::trace::Span;

/// One tree of the history and what to call it.
pub struct Snapshot {
  pub title: String,
  pub tree: Tree,
}

/// Where the lines were in a snapshot, and what they read there.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
  pub path: String,
  /// First and last line, from 1.
  pub start: usize,
  pub end: usize,
  pub lines: Vec<String>,
}

/// What one snapshot did to the lines, against the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
  Unchanged,
  Edited,
  /// Moved here from another file.
  MovedFrom(String),
  /// Brought in from a file that this snapshot deletes.
  MergedFrom(String),
  /// Brought together from several files.
  JoinedFrom(Vec<String>),
  /// Written in this snapshot.
  Added,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
  /// Index of the snapshot.
  pub snapshot: usize,
  pub title: String,
  pub change: Change,
  /// Where the lines are once this snapshot applies.
  pub place: Place,
}

#[derive(Debug, Clone, PartialEq)]
pub struct History {
  /// Where the lines were in the first snapshot, if they were there.
  pub before: Option<Place>,
  /// One entry per later snapshot that held the lines, oldest first.
  pub entries: Vec<Entry>,
}

/// The history of lines `start..=end` of `path` in the last snapshot.
/// `snapshots[0]` is the code before the history starts.
pub fn history(
  path: &str,
  start: usize,
  end: usize,
  snapshots: &[Snapshot],
  opts: &AlignOptions,
) -> History {
  let Some((last, older)) = snapshots.split_last() else {
    return History {
      before: None,
      entries: vec![],
    };
  };
  let file = last.tree.get(path).cloned().unwrap_or_default();
  // Lines count from 1: a start of 0 means the first line.
  let start = start.max(1);
  let end = end.min(file.len());
  let lines = file
    .get(start.saturating_sub(1)..end)
    .unwrap_or_default()
    .to_vec();
  if lines.is_empty() {
    return History {
      before: None,
      entries: vec![],
    };
  }
  let current = Place {
    path: path.to_string(),
    start,
    end,
    lines: lines.clone(),
  };
  // Followed backwards: from the newest tree to the oldest.
  let back: Vec<Tree> = older.iter().rev().map(|s| s.tree.clone()).collect();
  let span = Span {
    path: path.to_string(),
    start,
    end: end + 1,
  };
  let steps = follow(&span, &lines, &last.tree, &back, opts);
  // Where the lines were in each older snapshot, newest first.
  let places: Vec<Option<Place>> = steps
    .iter()
    .map(|step| {
      let tree = &back[step.tree];
      let biggest = step.pieces.iter().max_by_key(|p| p.same + p.edited)?;
      let at = &biggest.at;
      let lines = tree.get(&at.path)?.get(at.start - 1..at.end - 1)?.to_vec();
      Some(Place {
        path: at.path.clone(),
        start: at.start,
        end: at.end - 1,
        lines,
      })
    })
    .collect();
  let mut entries = Vec::new();
  let mut newer = current;
  // Snapshot `i` changed the lines from where they were in `i - 1`.
  for (k, step) in steps.iter().enumerate() {
    let i = snapshots.len() - 1 - k;
    let older_place = places[k].clone();
    let change = match step.kind {
      Kind::Kept => Change::Unchanged,
      Kind::Edited => Change::Edited,
      // Followed backwards, a move into a new file reads as a merge:
      // name it by which files each side holds instead.
      Kind::Moved | Kind::Merged => {
        let from = older_place
          .as_ref()
          .map_or(String::new(), |p| p.path.clone());
        let source_gone = !snapshots[i].tree.contains_key(&from);
        let into_existing = snapshots[i - 1].tree.contains_key(&newer.path);
        if source_gone && into_existing {
          Change::MergedFrom(from)
        } else {
          Change::MovedFrom(from)
        }
      }
      Kind::Split => {
        let mut paths: Vec<String> = step.pieces.iter().map(|p| p.at.path.clone()).collect();
        paths.dedup();
        Change::JoinedFrom(paths)
      }
      Kind::Gone => Change::Added,
    };
    entries.push(Entry {
      snapshot: i,
      title: snapshots[i].title.clone(),
      change,
      place: newer.clone(),
    });
    match older_place {
      Some(p) if step.kind != Kind::Gone => newer = p,
      _ => break,
    }
  }
  let before = match steps.last() {
    Some(step) if step.kind != Kind::Gone && steps.len() == back.len() => {
      places.last().cloned().flatten()
    }
    _ => None,
  };
  entries.reverse();
  History { before, entries }
}

#[cfg(test)]
mod tests {
  use super::*;

  const PARSE: &str = "fn parse(input: &str) -> Vec<Token> {\n  let mut tokens = Vec::new();\n  for word in input.split_whitespace() {\n    tokens.push(Token::from(word));\n  }\n  tokens\n}";

  fn snap(title: &str, files: &[(&str, &str)]) -> Snapshot {
    Snapshot {
      title: title.into(),
      tree: files
        .iter()
        .map(|(p, t)| (p.to_string(), t.lines().map(str::to_string).collect()))
        .collect(),
    }
  }

  fn changes(h: &History) -> Vec<(&str, Change)> {
    h.entries
      .iter()
      .map(|e| (e.title.as_str(), e.change.clone()))
      .collect()
  }

  #[test]
  fn history_of_lines_moved_then_edited() {
    let edited = PARSE.replace("Vec::new()", "Vec::with_capacity(8)");
    let snapshots = [
      snap("base", &[("lib.rs", &format!("use x;\n{PARSE}"))]),
      snap("#1 move", &[("lib.rs", "use x;"), ("parse.rs", PARSE)]),
      snap(
        "#2 docs",
        &[("lib.rs", "use x;\n// docs"), ("parse.rs", PARSE)],
      ),
      snap(
        "#3 tune",
        &[("lib.rs", "use x;\n// docs"), ("parse.rs", &edited)],
      ),
    ];
    let h = history("parse.rs", 1, 7, &snapshots, &AlignOptions::default());
    assert_eq!(
      changes(&h),
      vec![
        ("#1 move", Change::MovedFrom("lib.rs".into())),
        ("#2 docs", Change::Unchanged),
        ("#3 tune", Change::Edited),
      ]
    );
    let before = h.before.expect("in the base");
    assert_eq!(
      (before.path.as_str(), before.start, before.end),
      ("lib.rs", 2, 8)
    );
    assert_eq!(h.entries[0].place.path, "parse.rs");
    assert!(h.entries[2].place.lines[1].contains("with_capacity"));
  }

  #[test]
  fn history_names_a_merge_into_an_existing_file() {
    let snapshots = [
      snap("base", &[("labels.rs", PARSE), ("filters.rs", "use y;")]),
      snap("#1 merge", &[("filters.rs", &format!("use y;\n{PARSE}"))]),
    ];
    let h = history("filters.rs", 2, 8, &snapshots, &AlignOptions::default());
    assert_eq!(
      changes(&h),
      vec![("#1 merge", Change::MergedFrom("labels.rs".into()))]
    );
  }

  #[test]
  fn history_of_lines_past_the_end_is_empty() {
    let snapshots = [
      snap("base", &[("lib.rs", "use x;")]),
      snap("#1", &[("lib.rs", "use x;")]),
    ];
    let h = history("lib.rs", 10, 14, &snapshots, &AlignOptions::default());
    assert_eq!(
      h,
      History {
        before: None,
        entries: vec![]
      }
    );
  }

  #[test]
  fn history_reads_a_start_of_zero_as_the_first_line() {
    let snapshots = [snap("base", &[]), snap("#1", &[("lib.rs", "use x;")])];
    let h = history("lib.rs", 0, 1, &snapshots, &AlignOptions::default());
    assert_eq!(h.entries[0].place.start, 1);
  }

  #[test]
  fn history_starts_where_the_lines_were_written() {
    let snapshots = [
      snap("base", &[("lib.rs", "use x;")]),
      snap("#1 add", &[("lib.rs", &format!("use x;\n{PARSE}"))]),
      snap("#2 keep", &[("lib.rs", &format!("use x;\n{PARSE}"))]),
    ];
    let h = history("lib.rs", 2, 8, &snapshots, &AlignOptions::default());
    assert_eq!(
      changes(&h),
      vec![("#1 add", Change::Added), ("#2 keep", Change::Unchanged)]
    );
    assert_eq!(h.before, None);
  }
}
