//! Moves, merges and splits of code within one diff.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::align::{align, is_trivial, normalize, AlignOptions, Pair};

/// Whether a file exists on each side of the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
  Added,
  Deleted,
  Modified,
}

/// A run of consecutive removed or added lines; `start` is its first line's
/// number (1-based) in the old or new file.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
  pub start: usize,
  pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileDiff {
  pub path: String,
  pub status: Status,
  pub removed: Vec<Run>,
  pub added: Vec<Run>,
}

/// Lines of one file: `start..end`, 1-based, end exclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
  pub path: String,
  pub start: usize,
  pub end: usize,
}

/// Removed lines that reappear, perhaps edited, as added lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Move {
  pub from: Span,
  pub to: Span,
  pub same: usize,
  pub edited: usize,
  pub similarity: f32,
  /// Matched lines in order: (old line number, new line number, how).
  pub pairs: Vec<(usize, usize, Pair)>,
}

/// What happened to whole files.
#[derive(Debug, Clone, PartialEq)]
pub enum FileEvent {
  /// A deleted file's code landed, mostly, in one added file.
  Rename { from: String, to: String },
  /// Code of deleted files landed in one file: `from` lists each source with
  /// the lines it gave.
  Merge {
    into: String,
    from: Vec<(String, usize)>,
  },
  /// One file's removed code landed in two or more other files.
  Split {
    from: String,
    into: Vec<(String, usize)>,
  },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trace {
  pub moves: Vec<Move>,
  pub events: Vec<FileEvent>,
}

/// Share of a deleted file's removed lines that must land somewhere for it to
/// count as renamed or merged.
const DRAINED: f32 = 0.2;

/// Every cross-file move in `diff` (each added line claimed by at most one
/// move, biggest first) and the file-level events they add up to.
pub fn trace(diff: &[FileDiff], opts: &AlignOptions) -> Trace {
  let runs = |added: bool| -> Vec<(usize, &Run)> {
    diff
      .iter()
      .enumerate()
      .flat_map(|(f, d)| {
        let side = if added { &d.added } else { &d.removed };
        side.iter().map(move |r| (f, r))
      })
      .collect()
  };
  let (sources, targets) = (runs(false), runs(true));
  // Pair only runs that share a meaningful line: aligning every pair is quadratic.
  let mut index: HashMap<String, Vec<usize>> = HashMap::new();
  for (t, (_, run)) in targets.iter().enumerate() {
    for line in &run.lines {
      let n = normalize(line, opts.normalize);
      if !is_trivial(&n) {
        index.entry(n).or_default().push(t);
      }
    }
  }
  let mut found = Vec::new();
  for (s, (sf, src)) in sources.iter().enumerate() {
    let mut candidates: Vec<usize> = src
      .lines
      .iter()
      .filter_map(|l| index.get(&normalize(l, opts.normalize)))
      .flatten()
      .copied()
      .filter(|&t| targets[t].0 != *sf)
      .collect();
    candidates.sort_unstable();
    candidates.dedup();
    for t in candidates {
      for region in align(&src.lines, &targets[t].1.lines, opts) {
        found.push((s, t, region));
      }
    }
  }
  found.sort_by(|x, y| {
    (y.2.pairs.len(), y.2.similarity())
      .partial_cmp(&(x.2.pairs.len(), x.2.similarity()))
      .unwrap_or(std::cmp::Ordering::Equal)
  });
  let (mut taken_src, mut taken_dst) = (HashSet::new(), HashSet::new());
  let mut moves = Vec::new();
  for (s, t, region) in found {
    let free = region.a.clone().all(|i| !taken_src.contains(&(s, i)))
      && region.b.clone().all(|j| !taken_dst.contains(&(t, j)));
    if !free {
      continue;
    }
    taken_src.extend(region.a.clone().map(|i| (s, i)));
    taken_dst.extend(region.b.clone().map(|j| (t, j)));
    let ((sf, src), (tf, dst)) = (sources[s], targets[t]);
    moves.push(Move {
      from: Span {
        path: diff[sf].path.clone(),
        start: src.start + region.a.start,
        end: src.start + region.a.end,
      },
      to: Span {
        path: diff[tf].path.clone(),
        start: dst.start + region.b.start,
        end: dst.start + region.b.end,
      },
      same: region.same(),
      edited: region.edited(),
      similarity: region.similarity(),
      pairs: region
        .pairs
        .iter()
        .map(|&(i, j, how)| (src.start + i, dst.start + j, how))
        .collect(),
    });
  }
  let events = events(diff, &moves);
  Trace { moves, events }
}

fn events(diff: &[FileDiff], moves: &[Move]) -> Vec<FileEvent> {
  let status: HashMap<&str, Status> = diff.iter().map(|d| (d.path.as_str(), d.status)).collect();
  let removed: HashMap<&str, usize> = diff
    .iter()
    .map(|d| {
      (
        d.path.as_str(),
        d.removed.iter().map(|r| r.lines.len()).sum(),
      )
    })
    .collect();
  // Lines moved, by source then destination.
  let mut flow: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
  for m in moves {
    *flow
      .entry(&m.from.path)
      .or_default()
      .entry(&m.to.path)
      .or_default() += m.same + m.edited;
  }
  let drained = |from: &str, lines: usize| {
    status[from] == Status::Deleted && lines as f32 >= removed[from] as f32 * DRAINED
  };
  let mut events = Vec::new();
  let mut into: BTreeMap<&str, Vec<(String, usize)>> = BTreeMap::new();
  for (from, to) in &flow {
    let total: usize = to.values().sum();
    if to.len() == 1 {
      let (dest, &lines) = to.iter().next().expect("one destination");
      if drained(from, lines) {
        into
          .entry(dest)
          .or_default()
          .push((from.to_string(), lines));
      }
    } else if status[from] == Status::Deleted || total as f32 >= removed[from] as f32 * DRAINED {
      let into = to.iter().map(|(p, &n)| (p.to_string(), n)).collect();
      events.push(FileEvent::Split {
        from: from.to_string(),
        into,
      });
    }
  }
  for (dest, from) in into {
    if status[dest] == Status::Added && from.len() == 1 {
      let from = from[0].0.clone();
      events.push(FileEvent::Rename {
        from,
        to: dest.to_string(),
      });
    } else {
      events.push(FileEvent::Merge {
        into: dest.to_string(),
        from,
      });
    }
  }
  events
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::align::{Normalize, Pair};

  fn run(start: usize, text: &str) -> Run {
    Run {
      start,
      lines: text.lines().map(str::to_string).collect(),
    }
  }

  fn file(path: &str, status: Status, removed: Vec<Run>, added: Vec<Run>) -> FileDiff {
    FileDiff {
      path: path.into(),
      status,
      removed,
      added,
    }
  }

  const PARSE: &str = "fn parse(input: &str) -> Vec<Token> {\n  let mut tokens = Vec::new();\n  for word in input.split_whitespace() {\n    tokens.push(Token::from(word));\n  }\n  tokens\n}";
  const RENDER: &str = "fn render(tokens: &[Token]) -> String {\n  let parts: Vec<String> = tokens.iter().map(Token::to_string).collect();\n  parts.join(\" \")\n}";

  #[test]
  fn trace_finds_a_function_moved_to_another_file_with_an_edit() {
    let edited = PARSE.replace("input: &str", "input: &String");
    let diff = vec![
      file("src/lib.rs", Status::Modified, vec![run(10, PARSE)], vec![]),
      file("src/parse.rs", Status::Added, vec![], vec![run(3, &edited)]),
    ];
    let t = trace(&diff, &AlignOptions::default());
    assert_eq!(t.moves.len(), 1);
    let m = &t.moves[0];
    assert_eq!(
      m.from,
      Span {
        path: "src/lib.rs".into(),
        start: 10,
        end: 17
      }
    );
    assert_eq!(
      m.to,
      Span {
        path: "src/parse.rs".into(),
        start: 3,
        end: 10
      }
    );
    assert_eq!((m.same, m.edited), (6, 1));
  }

  #[test]
  fn trace_pairs_each_moved_line_with_its_line_numbers() {
    let edited = PARSE.replace("input: &str", "input: &String");
    let diff = vec![
      file("src/lib.rs", Status::Modified, vec![run(10, PARSE)], vec![]),
      file("src/parse.rs", Status::Added, vec![], vec![run(3, &edited)]),
    ];
    let pairs = &trace(&diff, &AlignOptions::default()).moves[0].pairs;
    assert_eq!(pairs.len(), 7);
    assert_eq!(pairs[0], (10, 3, Pair::Edited));
    assert_eq!(pairs[6], (16, 9, Pair::Same));
  }

  #[test]
  fn trace_ignores_unrelated_removed_and_added_code() {
    let diff = vec![
      file("a.rs", Status::Modified, vec![run(1, PARSE)], vec![]),
      file("b.rs", Status::Modified, vec![], vec![run(1, RENDER)]),
    ];
    assert_eq!(trace(&diff, &AlignOptions::default()), Trace::default());
  }

  #[test]
  fn trace_reports_a_deleted_file_absorbed_by_an_existing_one_as_a_merge() {
    let diff = vec![
      file(
        "src/render.rs",
        Status::Deleted,
        vec![run(1, RENDER)],
        vec![],
      ),
      file(
        "src/parse.rs",
        Status::Modified,
        vec![],
        vec![run(40, RENDER)],
      ),
    ];
    let t = trace(&diff, &AlignOptions::default());
    assert_eq!(
      t.events,
      vec![FileEvent::Merge {
        into: "src/parse.rs".into(),
        from: vec![("src/render.rs".into(), 4)]
      }]
    );
  }

  #[test]
  fn trace_reports_two_deleted_files_combined_into_a_new_one_as_a_merge() {
    let diff = vec![
      file("src/parse.rs", Status::Deleted, vec![run(1, PARSE)], vec![]),
      file(
        "src/render.rs",
        Status::Deleted,
        vec![run(1, RENDER)],
        vec![],
      ),
      file(
        "src/text.rs",
        Status::Added,
        vec![],
        vec![run(1, &format!("{PARSE}\n\n{RENDER}"))],
      ),
    ];
    let t = trace(&diff, &AlignOptions::default());
    assert_eq!(
      t.events,
      vec![FileEvent::Merge {
        into: "src/text.rs".into(),
        from: vec![("src/parse.rs".into(), 7), ("src/render.rs".into(), 4)],
      }]
    );
  }

  #[test]
  fn trace_reports_a_deleted_file_landing_in_one_new_file_as_a_rename() {
    let diff = vec![
      file("old.rs", Status::Deleted, vec![run(1, PARSE)], vec![]),
      file(
        "new.rs",
        Status::Added,
        vec![],
        vec![run(1, &PARSE.replace("tokens", "toks"))],
      ),
    ];
    let t = trace(&diff, &AlignOptions::default());
    assert_eq!(
      t.events,
      vec![FileEvent::Rename {
        from: "old.rs".into(),
        to: "new.rs".into()
      }]
    );
  }

  #[test]
  fn trace_reports_a_merge_when_a_third_of_a_deleted_file_survives() {
    let rewritten = (0..14)
      .map(|i| format!("rewritten_line_{i}()"))
      .collect::<Vec<_>>()
      .join("\n");
    let diff = vec![
      file(
        "old.rs",
        Status::Deleted,
        vec![run(1, &format!("{PARSE}\n{rewritten}"))],
        vec![],
      ),
      file("kept.rs", Status::Modified, vec![], vec![run(1, PARSE)]),
    ];
    let t = trace(&diff, &AlignOptions::default());
    assert_eq!(
      t.events,
      vec![FileEvent::Merge {
        into: "kept.rs".into(),
        from: vec![("old.rs".into(), 7)]
      }]
    );
  }

  #[test]
  fn trace_reports_one_file_spread_over_two_as_a_split() {
    let diff = vec![
      file(
        "src/text.rs",
        Status::Deleted,
        vec![run(1, &format!("{PARSE}\n\n{RENDER}"))],
        vec![],
      ),
      file("src/parse.rs", Status::Added, vec![], vec![run(1, PARSE)]),
      file("src/render.rs", Status::Added, vec![], vec![run(1, RENDER)]),
    ];
    let t = trace(&diff, &AlignOptions::default());
    assert_eq!(
      t.events,
      vec![FileEvent::Split {
        from: "src/text.rs".into(),
        into: vec![("src/parse.rs".into(), 7), ("src/render.rs".into(), 4)],
      }]
    );
  }

  #[test]
  fn trace_claims_each_added_line_once_when_code_is_duplicated() {
    let diff = vec![
      file("a.rs", Status::Modified, vec![run(1, PARSE)], vec![]),
      file("b.rs", Status::Modified, vec![run(1, PARSE)], vec![]),
      file("c.rs", Status::Modified, vec![], vec![run(1, PARSE)]),
    ];
    assert_eq!(trace(&diff, &AlignOptions::default()).moves.len(), 1);
  }

  #[test]
  fn trace_structural_follows_a_move_that_renamed_variables() {
    let renamed = PARSE.replace("tokens", "out").replace("word", "w");
    let diff = vec![
      file("a.rs", Status::Modified, vec![run(1, PARSE)], vec![]),
      file("b.rs", Status::Modified, vec![], vec![run(1, &renamed)]),
    ];
    let opts = AlignOptions {
      normalize: Normalize::Structural,
      ..Default::default()
    };
    assert_eq!(trace(&diff, &opts).moves[0].same, 7);
  }
}
