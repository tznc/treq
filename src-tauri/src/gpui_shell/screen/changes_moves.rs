//! Code the Changes tab's diff moves between files or merges into another,
//! line by line, so the diff can show where each line came from or went.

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
  /// Lines that came from elsewhere unchanged, folded into a row.
  pub moved_in: usize,
  /// Lines that came from elsewhere unchanged but stay shown: alone, or
  /// between edits.
  pub shown_in: usize,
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

impl Breakdown {
  /// Every changed line, as a plain diff shows them.
  pub fn raw(&self) -> usize {
    self.shown() + self.folded()
  }

  /// Lines a folded row stands for.
  pub fn folded(&self) -> usize {
    self.moved_in + self.moved_out
  }

  /// Lines the diff still shows.
  pub fn shown(&self) -> usize {
    self.added + self.removed + self.edited + self.shown_in
  }
}

impl Review {
  pub fn of(files: impl IntoIterator<Item = Breakdown>) -> Review {
    let mut r = Review::default();
    for b in files {
      r.reviewed += b.shown();
      r.plain += b.raw();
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
    let mut added_texts: HashMap<(&str, usize), &str> = HashMap::new();
    // How often each line's text is removed and added across the diff.
    let mut seen: HashMap<&str, (usize, usize)> = HashMap::new();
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
                seen.entry(line.get(1..).unwrap_or_default()).or_default().0 += 1;
                (&mut file.removed, o as usize)
              }
              (Some(b'+'), _, Some(n)) => {
                added_at.insert((f.path, n as usize), (h, l));
                added_texts.insert((f.path, n as usize), line.get(1..).unwrap_or_default());
                seen.entry(line.get(1..).unwrap_or_default()).or_default().1 += 1;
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
      let from = m.from.path.as_str();
      // Code that landed more often than it left claims no move.
      let telling: Vec<&str> = m
        .pairs
        .iter()
        .filter_map(|(old, _, _)| texts.get(&(from, *old)).copied())
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .collect();
      let copied = telling
        .iter()
        .filter(|t| seen.get(*t).is_some_and(|(gone, came)| came > gone))
        .count();
      if copied * 2 > telling.len() {
        continue;
      }
      let how = if merged(&m.from.path, &m.to.path) {
        How::Merged
      } else {
        How::Moved
      };
      let to = m.to.path.as_str();
      let index = moves.departures.len();
      for (old, new, pair) in &m.pairs {
        if let Some(&(h, l)) = added_at.get(&(to, *new)) {
          // Whitespace counts here: a line indented into a new block changed.
          let before = texts[&(from, *old)];
          let same = *pair == Pair::Same && added_texts.get(&(to, *new)) == Some(&before);
          let was = (!same).then(|| before.to_string());
          let arrival = Arrival {
            how,
            from: from.to_string(),
            line: *old as u32,
            was,
          };
          moves.arrivals.insert((to.to_string(), h, l), arrival);
        }
      }
      // A line dropped on the way is a deletion, not a departure.
      for (old, _, _) in &m.pairs {
        if let Some(&(h, l)) = removed_at.get(&(from, *old)) {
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
    for f in files {
      moves.absorb_blank_lines(f, &removed_at, &texts);
    }
    moves
  }

  /// Blank and bracket-only removed lines of `f` that sit between lines
  /// that moved, or that a deleted file left once all its code moved, go
  /// with the move before them: nothing in them is left to read.
  fn absorb_blank_lines(
    &mut self,
    f: &DiffFile,
    removed_at: &HashMap<(&str, usize), (usize, usize)>,
    texts: &HashMap<(&str, usize), &str>,
  ) {
    let mut olds: Vec<usize> = removed_at
      .keys()
      .filter(|(p, _)| *p == f.path)
      .map(|(_, o)| *o)
      .collect();
    olds.sort_unstable();
    let at = |o: &usize| {
      (
        f.path.to_string(),
        removed_at[&(f.path, *o)].0,
        removed_at[&(f.path, *o)].1,
      )
    };
    let blank = |o: &usize| treq_hunk_trace::align::is_trivial(texts[&(f.path, *o)].trim());
    let run_of = |moves: &Moves, o: &usize| moves.departed.get(&at(o)).copied();
    let departed: Vec<usize> = olds
      .iter()
      .filter(|o| run_of(self, o).is_some())
      .copied()
      .collect();
    let (Some(&first), Some(&last)) = (departed.first(), departed.last()) else {
      return;
    };
    let emptied = f.status == "D" && olds.iter().all(|o| blank(o) || run_of(self, o).is_some());
    let mut previous = run_of(self, &first);
    for o in &olds {
      match run_of(self, o) {
        Some(run) => previous = Some(run),
        None if blank(o) && (emptied || (first..last).contains(o)) => {
          let run = previous
            .or_else(|| run_of(self, &first))
            .unwrap_or_default();
          self.departed.insert(at(o), run);
        }
        None => {}
      }
    }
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

  /// `path`'s changed lines, sorted by what happened to each, as the diff
  /// draws them: only lines a folded row stands for count as folded.
  pub fn breakdown(&self, path: &str, hunks: &[JjDiffHunk]) -> Breakdown {
    let sign = |c: u8| {
      hunks
        .iter()
        .flat_map(|h| &h.lines)
        .filter(|l| l.as_bytes().first() == Some(&c))
        .count()
    };
    let (added, removed) = (sign(b'+'), sign(b'-'));
    let moved_out = self.departed.keys().filter(|(p, _, _)| p == path).count();
    let (mut arrived, mut edited) = (0, 0);
    for ((p, _, _), a) in &self.arrivals {
      if p == path {
        arrived += 1;
        edited += usize::from(a.was.is_some());
      }
    }
    let moved_in: usize = hunks
      .iter()
      .enumerate()
      .flat_map(|(h, hunk)| self.unchanged_runs(path, h, hunk.lines.len()))
      .map(|(_, n)| n)
      .sum();
    Breakdown {
      moved_out,
      moved_in,
      shown_in: arrived - edited - moved_in,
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

  /// Blocks of hunk `h` of `path` (of `len` lines) that arrived unchanged
  /// from consecutive lines of one file, as (first line, how many): at
  /// least two lines. An edited line splits a block around it.
  pub fn unchanged_runs(&self, path: &str, h: usize, len: usize) -> Vec<(usize, usize)> {
    let unchanged = |l: usize| self.arrival(path, h, l).filter(|a| a.was.is_none());
    let mut runs = Vec::new();
    let mut l = 0;
    while l < len {
      let Some(first) = unchanged(l) else {
        l += 1;
        continue;
      };
      let start = l;
      l += 1;
      while let Some(a) = unchanged(l).filter(|a| a.from == first.from) {
        if a.line as usize != first.line as usize + (l - start) {
          break;
        }
        l += 1;
      }
      if l - start >= 2 {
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
      moves.breakdown("parser.rs", &removed),
      Breakdown {
        moved_out: 7,
        ..none
      }
    );
    assert_eq!(
      moves.breakdown("lexer.rs", &added),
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
    // The first line changed on the way: the lines after it still fold.
    assert_eq!(moves.unchanged_runs("parse.rs", 0, 7), [(1, 6)]);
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

  /// Reads `files`, each (path, status, hunks).
  fn read(files: &[(&str, &str, &[JjDiffHunk])]) -> Moves {
    let diff: Vec<DiffFile> = files
      .iter()
      .map(|&(path, status, hunks)| DiffFile {
        path,
        status,
        hunks,
      })
      .collect();
    Moves::read(&diff)
  }

  /// `n` numbered lines, with line `i` of `edits` changed a little.
  fn edited(prefix: &str, n: usize, edits: &[usize]) -> String {
    lines(prefix, n)
      .lines()
      .enumerate()
      .map(|(i, l)| match edits.contains(&i) {
        true => l.replace(" + ", " - "),
        false => l.to_string(),
      })
      .collect::<Vec<_>>()
      .join("\n")
  }

  #[test]
  fn twenty_lines_moved_unchanged_fold_on_both_sides() {
    let body = lines("moved", 20);
    let old = [hunk("@@ -5,20 +4,0 @@", '-', &body)];
    let new = [hunk("@@ -9,0 +10,20 @@", '+', &body)];
    let moves = read(&[("a.rs", "M", &old), ("b.rs", "M", &new)]);
    assert_eq!(moves.unchanged_runs("b.rs", 0, 20), [(0, 20)]);
    let (a, b) = (moves.breakdown("a.rs", &old), moves.breakdown("b.rs", &new));
    assert_eq!((a.moved_out, a.removed), (20, 0));
    assert_eq!((b.moved_in, b.added, b.edited), (20, 0, 0));
    let review = Review::of([a, b]);
    assert_eq!((review.plain, review.reviewed), (40, 0));
  }

  #[test]
  fn an_edit_inside_a_move_folds_the_unchanged_lines_around_it() {
    let old = [hunk("@@ -5,20 +4,0 @@", '-', &lines("moved", 20))];
    let new = [hunk("@@ -9,0 +10,20 @@", '+', &edited("moved", 20, &[4]))];
    let moves = read(&[("a.rs", "M", &old), ("b.rs", "M", &new)]);
    assert_eq!(moves.unchanged_runs("b.rs", 0, 20), [(0, 4), (5, 15)]);
    assert!(moves.arrival("b.rs", 0, 4).expect("arrived").was.is_some());
    let b = moves.breakdown("b.rs", &new);
    assert_eq!((b.moved_in, b.edited, b.shown_in), (19, 1, 0));
    let review = Review::of([moves.breakdown("a.rs", &old), b]);
    assert_eq!((review.plain, review.reviewed), (40, 1));
  }

  #[test]
  fn a_lone_unchanged_line_between_edits_stays_shown_and_saves_nothing() {
    let old = [hunk("@@ -1,7 +0,0 @@", '-', &lines("lone", 7))];
    let new = [hunk("@@ -0,0 +1,7 @@", '+', &edited("lone", 7, &[1, 3]))];
    let moves = read(&[("a.rs", "M", &old), ("b.rs", "A", &new)]);
    assert_eq!(moves.unchanged_runs("b.rs", 0, 7), [(4, 3)]);
    let b = moves.breakdown("b.rs", &new);
    assert_eq!((b.moved_in, b.edited, b.shown_in, b.added), (3, 2, 2, 0));
  }

  #[test]
  fn a_run_folds_only_while_its_source_lines_are_consecutive() {
    let (head, tail) = (lines("head", 4), lines("tail", 4));
    let middle = "// left behind\nlet unrelated = true;\nassert!(unrelated);\n// end";
    let source = format!("{head}\n{middle}\n{tail}");
    let old = [hunk("@@ -1,12 +0,0 @@", '-', &source)];
    let new = [hunk("@@ -0,0 +1,8 @@", '+', &format!("{head}\n{tail}"))];
    let moves = read(&[("a.rs", "M", &old), ("b.rs", "A", &new)]);
    assert_eq!(moves.unchanged_runs("b.rs", 0, 8), [(0, 4), (4, 4)]);
  }

  #[test]
  fn a_line_dropped_inside_a_move_stays_a_deletion() {
    let source = lines("drop", 10);
    let landed: Vec<&str> = source.lines().filter(|l| !l.contains("drop_5(")).collect();
    let old = [hunk("@@ -1,10 +0,0 @@", '-', &source)];
    let new = [hunk("@@ -0,0 +1,9 @@", '+', &landed.join("\n"))];
    let moves = read(&[("a.rs", "D", &old), ("b.rs", "A", &new)]);
    assert!(moves.departure("a.rs", 0, 4).is_some());
    assert!(moves.departure("a.rs", 0, 5).is_none());
    let a = moves.breakdown("a.rs", &old);
    assert_eq!((a.moved_out, a.removed), (9, 1));
  }

  #[test]
  fn blank_lines_between_moved_code_go_with_it() {
    let (a, b) = (lines("alpha", 4), lines("beta", 4));
    let old = [hunk("@@ -1,10 +0,0 @@", '-', &format!("{a}\n\n{b}\n}}"))];
    let to_a = [hunk("@@ -0,0 +1,4 @@", '+', &a)];
    let to_b = [hunk("@@ -0,0 +1,4 @@", '+', &b)];
    let moves = read(&[
      ("all.rs", "D", &old),
      ("a.rs", "A", &to_a),
      ("b.rs", "A", &to_b),
    ]);
    let all = moves.breakdown("all.rs", &old);
    assert_eq!((all.moved_out, all.removed), (10, 0));
    // In a file that stays, a blank line next to the move is its own.
    let kept = [hunk("@@ -1,6 +1,0 @@", '-', &format!("{a}\n\n}}"))];
    let moves = read(&[("all.rs", "M", &kept), ("a.rs", "A", &to_a)]);
    assert_eq!(moves.breakdown("all.rs", &kept).removed, 2);
  }

  #[test]
  fn a_split_keeps_the_block_it_deleted_as_a_deletion() {
    let (a, b, gone) = (lines("alpha", 4), lines("beta", 4), lines("gone", 4));
    let old = [hunk("@@ -1,12 +0,0 @@", '-', &format!("{a}\n{gone}\n{b}"))];
    let to_a = [hunk("@@ -0,0 +1,4 @@", '+', &a)];
    let to_b = [hunk("@@ -0,0 +1,4 @@", '+', &b)];
    let moves = read(&[
      ("all.rs", "D", &old),
      ("a.rs", "A", &to_a),
      ("b.rs", "A", &to_b),
    ]);
    assert_eq!(moves.fate("all.rs", true), Some(Fate::Split(2)));
    assert!((4..8).all(|l| moves.departure("all.rs", 0, l).is_none()));
    let all = moves.breakdown("all.rs", &old);
    assert_eq!((all.moved_out, all.removed), (8, 4));
  }

  #[test]
  fn lines_reindented_into_a_conditional_count_as_edited() {
    let body = lines("guard", 6);
    let wrapped = format!(
      "if ready {{\n{}\n}}",
      body
        .lines()
        .map(|l| format!("  {l}"))
        .collect::<Vec<_>>()
        .join("\n")
    );
    let old = [hunk("@@ -1,6 +0,0 @@", '-', &body)];
    let new = [hunk("@@ -0,0 +1,8 @@", '+', &wrapped)];
    let moves = read(&[("a.rs", "M", &old), ("b.rs", "M", &new)]);
    assert!(moves.unchanged_runs("b.rs", 0, 8).is_empty());
    let first = moves.arrival("b.rs", 0, 1).expect("arrived");
    assert_eq!(first.was.as_deref(), body.lines().next());
    let b = moves.breakdown("b.rs", &new);
    assert_eq!((b.moved_in, b.edited, b.added), (0, 6, 2));
  }

  #[test]
  fn a_block_that_landed_twice_is_no_move() {
    let body = lines("dup", 6);
    let old = [hunk("@@ -1,6 +0,0 @@", '-', &body)];
    let new = [hunk("@@ -0,0 +1,6 @@", '+', &body)];
    let moves = read(&[
      ("a.rs", "M", &old),
      ("b.rs", "A", &new),
      ("c.rs", "A", &new),
    ]);
    assert_eq!(moves.departures_from("a.rs").count(), 0);
    for path in ["b.rs", "c.rs"] {
      assert!(moves.unchanged_runs(path, 0, 6).is_empty(), "{path}");
      assert_eq!(moves.breakdown(path, &new).added, 6, "{path}");
    }
    assert_eq!(moves.breakdown("a.rs", &old).removed, 6);
  }

  mod folds {
    use super::*;
    use proptest::prelude::*;

    proptest! {
      #![proptest_config(crate::test_repo::proptest_config(128))]

      // Every changed line is shown or folded once, folded only under a row.
      #[test]
      fn every_line_is_shown_or_folded_once(
        n in 4..24usize,
        edits in prop::collection::vec(any::<bool>(), 24),
        drops in prop::collection::vec(any::<bool>(), 24),
        extra in 0..4usize,
        deleted in any::<bool>(),
      ) {
        let source: Vec<String> = lines("block", n).lines().map(String::from).collect();
        let mut landed: Vec<String> = source
          .iter()
          .enumerate()
          .filter(|(i, _)| *i == 0 || !drops[*i])
          .map(|(i, l)| if edits[i] { l.replace(" + ", " - ") } else { l.clone() })
          .collect();
        landed.extend((0..extra).map(|i| format!("let fresh_{i} = {i};")));
        let old = [hunk(&format!("@@ -1,{n} +0,0 @@"), '-', &source.join("\n"))];
        let new = [hunk(&format!("@@ -0,0 +1,{} @@", landed.len()), '+', &landed.join("\n"))];
        let moves = read(&[("a.rs", if deleted { "D" } else { "M" }, &old), ("b.rs", "A", &new)]);
        let (a, b) = (moves.breakdown("a.rs", &old), moves.breakdown("b.rs", &new));
        prop_assert_eq!(a.raw(), n);
        prop_assert_eq!(b.raw(), landed.len());
        let folded: usize = moves.unchanged_runs("b.rs", 0, landed.len()).iter().map(|r| r.1).sum();
        prop_assert_eq!(b.moved_in, folded);
        let departed = (0..n).filter(|&l| moves.departure("a.rs", 0, l).is_some()).count();
        prop_assert_eq!(a.moved_out, departed);
        for (l, text) in landed.iter().enumerate() {
          // A folded line arrived exactly as it left.
          if let Some(a) = moves.arrival("b.rs", 0, l).filter(|a| a.was.is_none()) {
            prop_assert_eq!(&source[a.line as usize - 1], text);
          }
        }
        let review = Review::of([a, b]);
        prop_assert_eq!(review.plain, n + landed.len());
        prop_assert_eq!(review.plain - review.reviewed, a.folded() + b.folded());
      }
    }
  }
}
