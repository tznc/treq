//! Code the Changes tab's diff moves between files or merges into another,
//! line by line, so the diff can show where each line came from or went.
#![allow(
  dead_code,
  reason = "the Changes screen draws these from the next change on"
)]

use std::collections::HashMap;

use treq_hunk_trace::align::{AlignOptions, Pair};
use treq_hunk_trace::trace::{trace, FileDiff, FileEvent, Run, Status};

use crate::core::review::numbered;
use crate::jj::JjDiffHunk;

/// One file of the diff, as the tab read it.
pub struct DiffFile<'a> {
  pub path: &'a str,
  /// jj's status letter: `A` added, `D` deleted, anything else changed.
  pub status: &'a str,
  pub hunks: &'a [JjDiffHunk],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
  Moved,
  /// Moved out of a file this diff deletes, into a file that was there.
  Merged,
}

/// An added line that came from elsewhere in the diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
  pub how: How,
  pub from: String,
  /// Its number in `from`, before the change.
  pub line: u32,
  /// The text it had there, when it changed on the way.
  pub was: Option<String>,
}

/// Removed lines that went elsewhere in the diff.
#[derive(Debug, Clone, PartialEq)]
pub struct Departure {
  pub how: How,
  pub to: String,
  /// First and last line they now fill in `to`.
  pub start: u32,
  pub end: u32,
  pub edited: usize,
  pub similarity: f32,
}

/// Where a hunk line sits: (path, hunk index, line index).
type At = (String, usize, usize);

#[derive(Debug, Default)]
pub struct Moves {
  arrivals: HashMap<At, Arrival>,
  departed: HashMap<At, usize>,
  departures: Vec<(String, Departure)>,
}

impl Moves {
  pub fn read(files: &[DiffFile]) -> Moves {
    // Each removed and added line's place in the hunks, by its line number.
    let mut removed_at: HashMap<(&str, usize), (usize, usize)> = HashMap::new();
    let mut added_at: HashMap<(&str, usize), (usize, usize)> = HashMap::new();
    let mut texts: HashMap<(&str, usize), &str> = HashMap::new();
    let diff: Vec<FileDiff> = files
      .iter()
      .map(|f| {
        let mut file = FileDiff {
          path: f.path.to_string(),
          status: match f.status {
            "A" => Status::Added,
            "D" => Status::Deleted,
            _ => Status::Modified,
          },
          removed: vec![],
          added: vec![],
        };
        for (h, hunk) in f.hunks.iter().enumerate() {
          for (l, (line, (old, new))) in hunk.lines.iter().zip(numbered(hunk)).enumerate() {
            let (runs, n) = match (line.as_bytes().first(), old, new) {
              (Some(b'-'), Some(o), _) => {
                removed_at.insert((f.path, o as usize), (h, l));
                texts.insert((f.path, o as usize), line.get(1..).unwrap_or_default());
                (&mut file.removed, o as usize)
              }
              (Some(b'+'), _, Some(n)) => {
                added_at.insert((f.path, n as usize), (h, l));
                (&mut file.added, n as usize)
              }
              _ => continue,
            };
            match runs.last_mut() {
              Some(run) if run.start + run.lines.len() == n => run
                .lines
                .push(line.get(1..).unwrap_or_default().to_string()),
              _ => runs.push(Run {
                start: n,
                lines: vec![line.get(1..).unwrap_or_default().to_string()],
              }),
            }
          }
        }
        file
      })
      .collect();
    let traced = trace(&diff, &AlignOptions::default());
    let merged = |from: &str, to: &str| {
      traced.events.iter().any(|e| match e {
        FileEvent::Merge {
          into,
          from: sources,
        } => into == to && sources.iter().any(|(p, _)| p == from),
        _ => false,
      })
    };
    let mut moves = Moves::default();
    for m in traced.moves {
      let how = if merged(&m.from.path, &m.to.path) {
        How::Merged
      } else {
        How::Moved
      };
      let from = m.from.path.as_str();
      let to = m.to.path.as_str();
      let index = moves.departures.len();
      for (old, new, pair) in &m.pairs {
        if let Some(&(h, l)) = added_at.get(&(to, *new)) {
          let was = (*pair == Pair::Edited).then(|| texts[&(from, *old)].to_string());
          let arrival = Arrival {
            how,
            from: from.to_string(),
            line: *old as u32,
            was,
          };
          moves.arrivals.insert((to.to_string(), h, l), arrival);
        }
      }
      for old in m.from.start..m.from.end {
        if let Some(&(h, l)) = removed_at.get(&(from, old)) {
          moves.departed.insert((from.to_string(), h, l), index);
        }
      }
      let departure = Departure {
        how,
        to: m.to.path.clone(),
        start: m.to.start as u32,
        end: (m.to.end - 1) as u32,
        edited: m.edited,
        similarity: m.similarity,
      };
      moves.departures.push((m.from.path, departure));
    }
    moves
  }

  /// Where hunk line `line` of `path`'s hunk `hunk` came from, if an
  /// added line arrived from elsewhere.
  pub fn arrival(&self, path: &str, hunk: usize, line: usize) -> Option<&Arrival> {
    self.arrivals.get(&(path.to_string(), hunk, line))
  }

  /// Where a removed line went, if elsewhere in the diff.
  pub fn departure(&self, path: &str, hunk: usize, line: usize) -> Option<&Departure> {
    let i = self.departed.get(&(path.to_string(), hunk, line))?;
    Some(&self.departures[*i].1)
  }

  /// Every run of `path`'s removed lines that went elsewhere.
  pub fn departures_from<'a>(&'a self, path: &'a str) -> impl Iterator<Item = &'a Departure> {
    self
      .departures
      .iter()
      .filter(move |(p, _)| p == path)
      .map(|(_, d)| d)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const PARSE: &str = "fn parse(input: &str) -> Vec<Token> {\n  let mut tokens = Vec::new();\n  for word in input.split_whitespace() {\n    tokens.push(Token::from(word));\n  }\n  tokens\n}";

  fn hunk(header: &str, sign: char, text: &str) -> JjDiffHunk {
    JjDiffHunk {
      id: header.into(),
      header: header.into(),
      lines: text.lines().map(|l| format!("{sign}{l}")).collect(),
      patch: String::new(),
      conflict_style: Default::default(),
      conflict_regions: vec![],
    }
  }

  #[test]
  fn read_marks_each_moved_line_with_where_it_came_from() {
    let removed = [hunk("@@ -10,7 +9,0 @@", '-', PARSE)];
    let edited = PARSE.replace("input: &str", "input: &String");
    let added = [hunk("@@ -0,0 +3,7 @@", '+', &edited)];
    let moves = Moves::read(&[
      DiffFile {
        path: "lib.rs",
        status: "M",
        hunks: &removed,
      },
      DiffFile {
        path: "parse.rs",
        status: "A",
        hunks: &added,
      },
    ]);
    let first = moves.arrival("parse.rs", 0, 0).expect("arrived");
    assert_eq!(
      (first.how, first.from.as_str(), first.line),
      (How::Moved, "lib.rs", 10)
    );
    assert_eq!(
      first.was.as_deref(),
      Some("fn parse(input: &str) -> Vec<Token> {")
    );
    assert_eq!(moves.arrival("parse.rs", 0, 1).expect("arrived").was, None);
  }

  #[test]
  fn read_marks_removed_lines_with_where_they_went() {
    let removed = [hunk("@@ -10,7 +9,0 @@", '-', PARSE)];
    let added = [hunk("@@ -0,0 +3,7 @@", '+', PARSE)];
    let moves = Moves::read(&[
      DiffFile {
        path: "lib.rs",
        status: "M",
        hunks: &removed,
      },
      DiffFile {
        path: "parse.rs",
        status: "A",
        hunks: &added,
      },
    ]);
    let gone = moves.departure("lib.rs", 0, 3).expect("departed");
    assert_eq!(
      (gone.to.as_str(), gone.start, gone.end, gone.edited),
      ("parse.rs", 3, 9, 0)
    );
    assert_eq!(moves.departures_from("lib.rs").count(), 1);
  }

  #[test]
  fn read_calls_code_from_a_deleted_file_merged_into_an_existing_one() {
    let removed = [hunk("@@ -1,7 +0,0 @@", '-', PARSE)];
    let added = [hunk("@@ -40,0 +41,7 @@", '+', PARSE)];
    let moves = Moves::read(&[
      DiffFile {
        path: "parse.rs",
        status: "D",
        hunks: &removed,
      },
      DiffFile {
        path: "text.rs",
        status: "M",
        hunks: &added,
      },
    ]);
    assert_eq!(
      moves.arrival("text.rs", 0, 0).expect("arrived").how,
      How::Merged
    );
    assert_eq!(
      moves.departure("parse.rs", 0, 0).expect("departed").how,
      How::Merged
    );
  }

  #[test]
  fn read_leaves_unrelated_changes_unmarked() {
    let removed = [hunk("@@ -1,7 +0,0 @@", '-', PARSE)];
    let added = [hunk("@@ -0,0 +1,3 @@", '+', "fn other() {\n  todo!()\n}")];
    let moves = Moves::read(&[
      DiffFile {
        path: "a.rs",
        status: "M",
        hunks: &removed,
      },
      DiffFile {
        path: "b.rs",
        status: "M",
        hunks: &added,
      },
    ]);
    assert_eq!(moves.arrival("b.rs", 0, 0), None);
    assert_eq!(moves.departures_from("a.rs").count(), 0);
  }
}
