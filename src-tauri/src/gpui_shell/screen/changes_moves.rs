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

/// A file's changed lines, sorted by what happened to them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Breakdown {
  /// Removed lines that went to another file.
  pub moved_out: usize,
  /// Lines that came from elsewhere unchanged.
  pub moved_in: usize,
  /// Lines that came from elsewhere and changed on the way.
  pub edited: usize,
  /// Added and removed lines that came from and went nowhere else.
  pub added: usize,
  pub removed: usize,
}

/// What a review reads across files, against a plain diff.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Review {
  /// Lines left to read: new, gone, or changed on the way.
  pub reviewed: usize,
  /// Every changed line, as a plain diff shows them.
  pub plain: usize,
  /// Lines that moved unchanged, and the originals they left.
  pub moved_in: usize,
  pub moved_out: usize,
}

impl Review {
  pub fn of(files: impl IntoIterator<Item = Breakdown>) -> Review {
    let mut r = Review::default();
    for b in files {
      r.reviewed += b.added + b.removed + b.edited;
      r.plain += b.added + b.removed + b.edited + b.moved_in + b.moved_out;
      r.moved_in += b.moved_in;
      r.moved_out += b.moved_out;
    }
    r
  }

  /// How many fewer lines there are to read, in percent, rounded down.
  pub fn fewer_percent(&self) -> usize {
    if self.plain == 0 {
      return 0;
    }
    (self.plain - self.reviewed) * 100 / self.plain
  }
}

/// What became of a file whose lines went elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
  /// Deleted, its lines in a file that is new.
  Moved,
  /// Deleted, its lines in a file that was there.
  Merged,
  /// Its lines went to this many files.
  Split(usize),
}

/// The declaration `line` starts, as "fn matches" or "class Rule": what a
/// run of moved lines is called, when it starts one.
pub fn symbol_of(line: &str) -> Option<String> {
  const KEYWORDS: [&str; 6] = ["fn", "function", "def", "class", "struct", "impl"];
  const MODIFIERS: [&str; 6] = ["pub", "export", "async", "default", "static", "pub(crate)"];
  let mut words = line
    .split_whitespace()
    .skip_while(|w| MODIFIERS.contains(w));
  let keyword = words.next().filter(|w| KEYWORDS.contains(w))?;
  let name: String = words
    .next()?
    .chars()
    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
    .collect();
  (!name.is_empty()).then(|| format!("{keyword} {name}"))
}

/// Where a hunk line sits: (path, hunk index, line index).
type At = (String, usize, usize);

#[derive(Debug, Default)]
pub struct Moves {
  arrivals: HashMap<At, Arrival>,
  departed: HashMap<At, usize>,
  departures: Vec<(String, Departure)>,
  /// Files whose lines went to several others, with each and how many.
  splits: HashMap<String, Vec<(String, usize)>>,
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
    for e in &traced.events {
      if let FileEvent::Split { from, into } = e {
        moves.splits.insert(from.clone(), into.clone());
      }
    }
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

  /// Which run of removed lines a removed line went with, if elsewhere in
  /// the diff: lines of one run share it.
  pub fn run(&self, path: &str, hunk: usize, line: usize) -> Option<usize> {
    self.departed.get(&(path.to_string(), hunk, line)).copied()
  }

  /// The files `path` was split into, with how many lines each took.
  pub fn split_into(&self, path: &str) -> Option<&[(String, usize)]> {
    self.splits.get(path).map(Vec::as_slice)
  }

  /// The files merged into `path`, each with where it starts there.
  pub fn merged_in(&self, path: &str) -> Vec<(&str, u32)> {
    let mut sources: Vec<(&str, u32)> = Vec::new();
    for (from, d) in &self.departures {
      if d.to == path && d.how == How::Merged {
        match sources.iter_mut().find(|(f, _)| f == from) {
          Some((_, start)) => *start = (*start).min(d.start),
          None => sources.push((from, d.start)),
        }
      }
    }
    sources
  }

  /// `path`'s added and removed line counts, sorted by what happened to
  /// each line.
  pub fn breakdown(&self, path: &str, (added, removed): (usize, usize)) -> Breakdown {
    let moved_out = self.departed.keys().filter(|(p, _, _)| p == path).count();
    let (mut arrived, mut edited) = (0, 0);
    for ((p, _, _), a) in &self.arrivals {
      if p == path {
        arrived += 1;
        edited += usize::from(a.was.is_some());
      }
    }
    Breakdown {
      moved_out,
      moved_in: arrived - edited,
      edited,
      added: added.saturating_sub(arrived),
      removed: removed.saturating_sub(moved_out),
    }
  }

  /// What became of `path`: split into several files, or, when deleted,
  /// moved or merged into one.
  pub fn fate(&self, path: &str, deleted: bool) -> Option<Fate> {
    if let Some(into) = self.split_into(path).filter(|into| into.len() > 1) {
      return Some(Fate::Split(into.len()));
    }
    let first = self.departures_from(path).next().filter(|_| deleted)?;
    Some(match first.how {
      How::Moved => Fate::Moved,
      How::Merged => Fate::Merged,
    })
  }

  /// The files lines moved into `path` from (not merged), each with the
  /// first of those lines' numbers there.
  pub fn moved_in(&self, path: &str) -> Vec<(&str, u32)> {
    let mut sources: Vec<(&str, u32)> = Vec::new();
    for ((p, _, _), a) in &self.arrivals {
      if p != path || a.how != How::Moved {
        continue;
      }
      match sources.iter_mut().find(|(f, _)| *f == a.from) {
        Some((_, line)) => *line = (*line).min(a.line),
        None => sources.push((&a.from, a.line)),
      }
    }
    sources.sort();
    sources
  }

  /// Blocks of hunk `h` of `path` (of `len` lines) that arrived from one
  /// file without a change, as (first line, how many): at least two lines,
  /// none of them edited on the way.
  pub fn unchanged_runs(&self, path: &str, h: usize, len: usize) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut l = 0;
    while l < len {
      let Some(first) = self.arrival(path, h, l) else {
        l += 1;
        continue;
      };
      let start = l;
      let mut edited = false;
      while let Some(a) = self.arrival(path, h, l).filter(|a| a.from == first.from) {
        edited |= a.was.is_some();
        l += 1;
      }
      if !edited && l - start >= 2 {
        runs.push((start, l - start));
      }
    }
    runs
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

  fn lines(prefix: &str, n: usize) -> String {
    (0..n)
      .map(|i| format!("pub fn {prefix}_{i}(value: u32) -> u32 {{ value * {i} + {i} }}"))
      .collect::<Vec<_>>()
      .join("\n")
  }

  #[test]
  fn reads_a_split_into_every_file_that_took_lines() {
    let (a, b, c) = (lines("alpha", 4), lines("beta", 4), lines("gamma", 4));
    let old = [hunk("@@ -1,12 +0,0 @@", '-', &format!("{a}\n{b}\n{c}"))];
    let to_a = [hunk("@@ -0,0 +1,4 @@", '+', &a)];
    let to_b = [hunk("@@ -0,0 +1,4 @@", '+', &b)];
    let to_c = [hunk("@@ -0,0 +1,4 @@", '+', &c)];
    let moves = Moves::read(&[
      DiffFile {
        path: "all.rs",
        status: "D",
        hunks: &old,
      },
      DiffFile {
        path: "a.rs",
        status: "A",
        hunks: &to_a,
      },
      DiffFile {
        path: "b.rs",
        status: "A",
        hunks: &to_b,
      },
      DiffFile {
        path: "c.rs",
        status: "A",
        hunks: &to_c,
      },
    ]);
    let into: Vec<&str> = moves
      .split_into("all.rs")
      .expect("split")
      .iter()
      .map(|(p, _)| p.as_str())
      .collect();
    assert_eq!(into, ["a.rs", "b.rs", "c.rs"]);
    assert_eq!(moves.fate("all.rs", true), Some(Fate::Split(3)));
  }

  #[test]
  fn names_the_files_merged_into_another_and_where() {
    let body = lines("label", 5);
    let old = [hunk("@@ -1,5 +0,0 @@", '-', &body)];
    let new = [hunk("@@ -20,0 +21,5 @@", '+', &body)];
    let moves = Moves::read(&[
      DiffFile {
        path: "labels.rs",
        status: "D",
        hunks: &old,
      },
      DiffFile {
        path: "filters.rs",
        status: "M",
        hunks: &new,
      },
    ]);
    assert_eq!(moves.merged_in("filters.rs"), [("labels.rs", 21)]);
  }

  #[test]
  fn breakdown_counts_moved_edited_and_new_lines() {
    let removed = [hunk("@@ -10,7 +9,0 @@", '-', PARSE)];
    let edited = format!("{}\n// new", PARSE.replace("input: &str", "input: &String"));
    let added = [hunk("@@ -0,0 +3,8 @@", '+', &edited)];
    let moves = Moves::read(&[
      DiffFile {
        path: "parser.rs",
        status: "M",
        hunks: &removed,
      },
      DiffFile {
        path: "lexer.rs",
        status: "A",
        hunks: &added,
      },
    ]);
    let none = Breakdown::default();
    assert_eq!(
      moves.breakdown("parser.rs", (0, 7)),
      Breakdown {
        moved_out: 7,
        ..none
      }
    );
    assert_eq!(
      moves.breakdown("lexer.rs", (8, 0)),
      Breakdown {
        moved_in: 6,
        edited: 1,
        added: 1,
        ..none
      }
    );
  }

  #[test]
  fn symbol_names_the_declaration_a_line_starts() {
    assert_eq!(
      symbol_of("fn matches(pr: &Pr) -> bool {").as_deref(),
      Some("fn matches")
    );
    assert_eq!(
      symbol_of("export function matchRule(rule: Rule) {").as_deref(),
      Some("function matchRule")
    );
    assert_eq!(
      symbol_of("  pub async fn run() {").as_deref(),
      Some("fn run")
    );
    assert_eq!(symbol_of("def parse(x):").as_deref(), Some("def parse"));
    assert_eq!(symbol_of("class Rule {").as_deref(), Some("class Rule"));
    assert_eq!(symbol_of("let x = 1;"), None);
    assert_eq!(symbol_of("// fn not_code()"), None);
  }

  #[test]
  fn review_counts_only_lines_left_to_read() {
    let none = Breakdown::default();
    let files = [
      Breakdown {
        moved_out: 7,
        ..none
      },
      Breakdown {
        moved_in: 6,
        edited: 1,
        added: 1,
        ..none
      },
      Breakdown {
        added: 3,
        removed: 2,
        ..none
      },
    ];
    let review = Review::of(files.iter().copied());
    assert_eq!(
      review,
      Review {
        reviewed: 7,
        plain: 20,
        moved_in: 6,
        moved_out: 7
      }
    );
    assert_eq!(review.fewer_percent(), 65);
    assert_eq!(Review::default().fewer_percent(), 0);
  }

  #[test]
  fn fate_names_what_happened_to_a_deleted_file() {
    let body = lines("label", 5);
    let old = [hunk("@@ -1,5 +0,0 @@", '-', &body)];
    let new = [hunk("@@ -20,0 +21,5 @@", '+', &body)];
    let moves = Moves::read(&[
      DiffFile {
        path: "labels.rs",
        status: "D",
        hunks: &old,
      },
      DiffFile {
        path: "filters.rs",
        status: "M",
        hunks: &new,
      },
    ]);
    assert_eq!(moves.fate("labels.rs", true), Some(Fate::Merged));
    assert_eq!(moves.fate("filters.rs", false), None);
  }

  #[test]
  fn unchanged_runs_are_blocks_that_moved_without_a_change() {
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
    assert_eq!(moves.unchanged_runs("parse.rs", 0, 7), [(0, 7)]);
    assert!(moves.unchanged_runs("lib.rs", 0, 7).is_empty());
  }

  #[test]
  fn fate_of_a_file_that_kept_some_lines_is_none() {
    let removed = [hunk("@@ -10,7 +9,0 @@", '-', PARSE)];
    let added = [hunk("@@ -0,0 +3,7 @@", '+', PARSE)];
    let moves = Moves::read(&[
      DiffFile {
        path: "parser.rs",
        status: "M",
        hunks: &removed,
      },
      DiffFile {
        path: "lexer.rs",
        status: "A",
        hunks: &added,
      },
    ]);
    assert_eq!(moves.fate("parser.rs", false), None);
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
    assert_eq!(moves.moved_in("parse.rs"), [("lib.rs", 10)]);
    // The first line changed on the way, so the block stays open.
    assert!(moves.unchanged_runs("parse.rs", 0, 7).is_empty());
    assert!(moves.moved_in("lib.rs").is_empty());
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

  mod props {
    use super::*;
    use proptest::prelude::*;

    /// A file of the diff: status letter and hunks of (sign, text) lines.
    type Spec = (&'static str, Vec<(u32, u32, Vec<(char, String)>)>);

    fn text() -> impl Strategy<Value = String> {
      prop_oneof![
        6 => (0..10usize, 0..2usize).prop_map(|(i, v)| format!("let value_{i} = compute({i}, {v});")),
        1 => Just(String::new()),
        1 => Just("}".to_string()),
        1 => "\\PC{0,40}",
      ]
    }

    fn file() -> impl Strategy<Value = Spec> {
      let status = prop_oneof![Just("A"), Just("D"), Just("M")];
      let hunk = (
        1..30u32,
        1..30u32,
        prop::collection::vec((prop::sample::select(vec![' ', '-', '+']), text()), 0..12),
      );
      (status, prop::collection::vec(hunk, 0..3)).prop_map(|(status, hunks)| {
        let keep = |c: char| match status {
          "A" => c == '+',
          "D" => c == '-',
          _ => true,
        };
        let hunks = hunks
          .into_iter()
          .map(|(o, n, lines)| (o, n, lines.into_iter().filter(|(c, _)| keep(*c)).collect()))
          .collect();
        (status, hunks)
      })
    }

    fn built(specs: &[Spec]) -> Vec<(String, Vec<JjDiffHunk>)> {
      specs
        .iter()
        .enumerate()
        .map(|(i, (_, hunks))| {
          let hunks = hunks
            .iter()
            .map(|(o, n, lines)| {
              let old = lines.iter().filter(|(c, _)| *c != '+').count();
              let new = lines.iter().filter(|(c, _)| *c != '-').count();
              let header = format!("@@ -{o},{old} +{n},{new} @@");
              JjDiffHunk {
                id: header.clone(),
                header,
                lines: lines.iter().map(|(c, t)| format!("{c}{t}")).collect(),
                patch: String::new(),
                conflict_style: Default::default(),
                conflict_regions: vec![],
              }
            })
            .collect();
          (format!("src/f{i}.rs"), hunks)
        })
        .collect()
    }

    proptest! {
      #![proptest_config(crate::test_repo::proptest_config(256))]

      #[test]
      fn every_changed_line_is_counted_once(specs in prop::collection::vec(file(), 0..6)) {
        let files = built(&specs);
        let diff: Vec<DiffFile> = files
          .iter()
          .zip(&specs)
          .map(|((path, hunks), (status, _))| DiffFile { path, status, hunks })
          .collect();
        let moves = Moves::read(&diff);
        let mut breakdowns = vec![];
        for f in &diff {
          let sign = |c: u8| f.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.as_bytes().first() == Some(&c)).count();
          let (adds, dels) = (sign(b'+'), sign(b'-'));
          let b = moves.breakdown(f.path, (adds, dels));
          prop_assert_eq!(b.moved_in + b.edited + b.added, adds, "{}: {:?}", f.path, b);
          prop_assert_eq!(b.moved_out + b.removed, dels, "{}: {:?}", f.path, b);
          breakdowns.push(b);
          for (h, hunk) in f.hunks.iter().enumerate() {
            for (l, line) in hunk.lines.iter().enumerate() {
              if let Some(a) = moves.arrival(f.path, h, l) {
                prop_assert!(line.starts_with('+'), "arrival on {line:?}");
                prop_assert_ne!(&a.from, f.path);
              }
              if moves.departure(f.path, h, l).is_some() {
                prop_assert!(line.starts_with('-'), "departure on {line:?}");
              }
            }
            let mut next = 0;
            for (start, n) in moves.unchanged_runs(f.path, h, hunk.lines.len()) {
              prop_assert!(start >= next && n >= 2 && start + n <= hunk.lines.len());
              let from = &moves.arrival(f.path, h, start).unwrap().from;
              for l in start..start + n {
                let a = moves.arrival(f.path, h, l).unwrap();
                prop_assert!(a.was.is_none() && &a.from == from);
              }
              next = start + n;
            }
          }
          match moves.fate(f.path, f.status == "D") {
            Some(Fate::Split(n)) => prop_assert!(n >= 2),
            Some(_) => prop_assert_eq!(f.status, "D"),
            None => {}
          }
          for d in moves.departures_from(f.path) {
            prop_assert!(d.start <= d.end && d.to != f.path);
          }
        }
        let r = Review::of(breakdowns);
        prop_assert!(r.reviewed <= r.plain && r.fewer_percent() <= 100);
      }

      #[test]
      fn hunks_of_any_shape_read_without_panicking(
        hunks in prop::collection::vec((".{0,30}", prop::collection::vec(".{0,20}", 0..10)), 0..4),
        status in prop_oneof![Just("A"), Just("D"), Just("M"), Just("")],
      ) {
        let hunks: Vec<JjDiffHunk> = hunks
          .into_iter()
          .map(|(header, lines)| JjDiffHunk {
            id: header.clone(),
            header,
            lines,
            patch: String::new(),
            conflict_style: Default::default(),
            conflict_regions: vec![],
          })
          .collect();
        let copy = hunks.clone();
        let moves = Moves::read(&[
          DiffFile { path: "a.rs", status, hunks: &hunks },
          DiffFile { path: "b.rs", status: "M", hunks: &copy },
        ]);
        for path in ["a.rs", "b.rs"] {
          moves.breakdown(path, (0, 0));
          moves.moved_in(path);
          moves.merged_in(path);
          moves.fate(path, true);
          for (h, hunk) in hunks.iter().enumerate() {
            moves.unchanged_runs(path, h, hunk.lines.len());
          }
        }
      }

      #[test]
      fn a_symbol_is_a_keyword_and_a_name(line in "\\PC{0,60}") {
        if let Some(s) = symbol_of(&line) {
          let (keyword, name) = s.split_once(' ').unwrap();
          prop_assert!(["fn", "function", "def", "class", "struct", "impl"].contains(&keyword));
          prop_assert!(!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$'));
        }
      }
    }
  }
}
