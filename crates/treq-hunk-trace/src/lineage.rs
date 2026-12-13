//! Follows one hunk through later trees: each PR head of a stack, or each
//! pushed revision of one PR.

use std::collections::BTreeMap;

use crate::align::{align, is_trivial, normalize, AlignOptions, Region};
use crate::trace::Span;

/// Every file of one tree, by path, as lines.
pub type Tree = BTreeMap<String, Vec<String>>;

/// Where part of a hunk is found in a tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
  pub at: Span,
  pub same: usize,
  pub edited: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
  /// Where it was, unchanged.
  Kept,
  /// Where it was, edited.
  Edited,
  /// Now in another file.
  Moved,
  /// Now in another file that already existed, and its own file is gone.
  Merged,
  /// Spread over two or more files.
  Split,
  /// Nowhere.
  Gone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
  /// Index of the tree in the list given to `follow`.
  pub tree: usize,
  pub kind: Kind,
  pub pieces: Vec<Piece>,
}

/// The steps of `hunk` (its span and lines in the tree before `trees[0]`)
/// through `trees`, one per tree, ending at the first `Gone`.
pub fn follow(
  hunk: &Span,
  lines: &[String],
  before: &Tree,
  trees: &[Tree],
  opts: &AlignOptions,
) -> Vec<Step> {
  let mut text = lines.to_vec();
  let mut homes = vec![hunk.path.clone()];
  let mut prev = before;
  let mut steps = Vec::new();
  for (index, tree) in trees.iter().enumerate() {
    let found = locate(&text, &homes, prev, tree, opts);
    let kind = classify(&found, &text, &homes, prev, tree);
    // Less than half found is gone: the scraps left say nowhere it went.
    let pieces = if kind == Kind::Gone {
      &[][..]
    } else {
      &found[..]
    };
    let pieces = pieces
      .iter()
      .map(|(path, r)| Piece {
        at: Span {
          path: path.clone(),
          start: r.b.start + 1,
          end: r.b.end + 1,
        },
        same: r.same(),
        edited: r.edited(),
      })
      .collect();
    steps.push(Step {
      tree: index,
      kind,
      pieces,
    });
    if kind == Kind::Gone {
      break;
    }
    text = found
      .iter()
      .flat_map(|(p, r)| tree[p][r.b.clone()].iter().cloned())
      .collect();
    homes = found.into_iter().map(|(p, _)| p).collect();
    homes.dedup();
    prev = tree;
  }
  steps
}

/// The regions of `tree` that hold `text`, by path then line, each line of
/// `text` in at most one. Searches the hunk's own files and every file the
/// tree changed.
fn locate(
  text: &[String],
  homes: &[String],
  prev: &Tree,
  tree: &Tree,
  opts: &AlignOptions,
) -> Vec<(String, Region)> {
  let meaningful = |r: &Region| {
    r.pairs
      .iter()
      .filter(|p| !is_trivial(&normalize(&text[p.0], opts.normalize)))
      .count()
  };
  let all = text
    .iter()
    .filter(|l| !is_trivial(&normalize(l, opts.normalize)))
    .count();
  let opts = AlignOptions {
    min_lines: opts.min_lines.min(all).max(1),
    ..*opts
  };
  let wanted: std::collections::HashSet<String> = text
    .iter()
    .map(|l| normalize(l, opts.normalize))
    .filter(|n| !is_trivial(n))
    .collect();
  let mut found: Vec<(String, Region)> = tree
    .iter()
    .filter(|(path, lines)| homes.contains(path) || prev.get(*path) != Some(lines))
    // Aligning is quadratic: skip files that share no meaningful line.
    .filter(|(_, lines)| {
      lines
        .iter()
        .any(|l| wanted.contains(&normalize(l, opts.normalize)))
    })
    .flat_map(|(path, lines)| {
      align(text, lines, &opts)
        .into_iter()
        .map(move |r| (path.clone(), r))
    })
    .collect();
  found.sort_by_key(|(path, r)| (std::cmp::Reverse(meaningful(r)), !homes.contains(path)));
  let mut taken = vec![false; text.len()];
  let mut kept = Vec::new();
  for (path, region) in found {
    if region.a.clone().any(|i| taken[i]) {
      continue;
    }
    region.a.clone().for_each(|i| taken[i] = true);
    kept.push((path, region));
  }
  kept.sort_by(|x, y| (&x.0, x.1.b.start).cmp(&(&y.0, y.1.b.start)));
  kept
}

fn classify(
  found: &[(String, Region)],
  text: &[String],
  homes: &[String],
  prev: &Tree,
  tree: &Tree,
) -> Kind {
  let matched: usize = found.iter().map(|(_, r)| r.pairs.len()).sum();
  if found.is_empty() || matched * 2 < text.len() {
    return Kind::Gone;
  }
  let mut paths: Vec<&String> = found.iter().map(|(p, _)| p).collect();
  paths.dedup();
  if paths.len() > 1 {
    return Kind::Split;
  }
  let (path, region) = &found[0];
  if homes.contains(path) {
    let whole = found.len() == 1 && region.same() == text.len() && region.b.len() == text.len();
    return if whole { Kind::Kept } else { Kind::Edited };
  }
  let homes_gone = homes.iter().all(|h| !tree.contains_key(h));
  if homes_gone && prev.contains_key(path) {
    Kind::Merged
  } else {
    Kind::Moved
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const PARSE: &str = "fn parse(input: &str) -> Vec<Token> {\n  let mut tokens = Vec::new();\n  for word in input.split_whitespace() {\n    tokens.push(Token::from(word));\n  }\n  tokens\n}";
  const RENDER: &str = "fn render(tokens: &[Token]) -> String {\n  let parts: Vec<String> = tokens.iter().map(Token::to_string).collect();\n  parts.join(\" \")\n}";

  fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
  }

  fn tree(files: &[(&str, &str)]) -> Tree {
    files
      .iter()
      .map(|(p, t)| (p.to_string(), lines(t)))
      .collect()
  }

  fn span(path: &str, start: usize, end: usize) -> Span {
    Span {
      path: path.into(),
      start,
      end,
    }
  }

  fn start() -> (Span, Vec<String>, Tree) {
    let before = tree(&[("lib.rs", &format!("use x;\n{PARSE}\n{RENDER}"))]);
    (span("lib.rs", 2, 9), lines(PARSE), before)
  }

  fn kinds(steps: &[Step]) -> Vec<Kind> {
    steps.iter().map(|s| s.kind).collect()
  }

  #[test]
  fn follow_keeps_a_hunk_a_later_pr_leaves_alone() {
    let (hunk, text, before) = start();
    let next = tree(&[("lib.rs", &format!("use x;\nuse y;\n{PARSE}\n{RENDER}"))]);
    let steps = follow(&hunk, &text, &before, &[next], &AlignOptions::default());
    assert_eq!(kinds(&steps), vec![Kind::Kept]);
    assert_eq!(steps[0].pieces[0].at, span("lib.rs", 3, 10));
  }

  #[test]
  fn follow_reports_an_edit_in_place() {
    let (hunk, text, before) = start();
    let edited = PARSE.replace("input: &str", "input: &String");
    let next = tree(&[("lib.rs", &format!("use x;\n{edited}\n{RENDER}"))]);
    let steps = follow(&hunk, &text, &before, &[next], &AlignOptions::default());
    assert_eq!(kinds(&steps), vec![Kind::Edited]);
    assert_eq!((steps[0].pieces[0].same, steps[0].pieces[0].edited), (6, 1));
  }

  #[test]
  fn follow_reports_a_move_to_a_new_file() {
    let (hunk, text, before) = start();
    let next = tree(&[
      ("lib.rs", &format!("use x;\n{RENDER}")),
      ("parse.rs", PARSE),
    ]);
    let steps = follow(&hunk, &text, &before, &[next], &AlignOptions::default());
    assert_eq!(kinds(&steps), vec![Kind::Moved]);
    assert_eq!(steps[0].pieces[0].at, span("parse.rs", 1, 8));
  }

  #[test]
  fn follow_reports_a_merge_when_its_file_is_merged_into_another() {
    let (hunk, text, before) = start();
    let mut before = before;
    before.insert("text.rs".into(), lines("fn other() {}"));
    let next = tree(&[("text.rs", &format!("fn other() {{}}\n{PARSE}\n{RENDER}"))]);
    let steps = follow(&hunk, &text, &before, &[next], &AlignOptions::default());
    assert_eq!(kinds(&steps), vec![Kind::Merged]);
  }

  #[test]
  fn follow_reports_a_split_across_files() {
    let before = tree(&[("lib.rs", &format!("{PARSE}\n{RENDER}"))]);
    let text = lines(&format!("{PARSE}\n{RENDER}"));
    let next = tree(&[("parse.rs", PARSE), ("render.rs", RENDER)]);
    let steps = follow(
      &span("lib.rs", 1, 12),
      &text,
      &before,
      &[next],
      &AlignOptions::default(),
    );
    assert_eq!(kinds(&steps), vec![Kind::Split]);
    let paths: Vec<_> = steps[0].pieces.iter().map(|p| p.at.path.as_str()).collect();
    assert_eq!(paths, vec!["parse.rs", "render.rs"]);
  }

  #[test]
  fn follow_stops_once_the_hunk_is_gone() {
    let (hunk, text, before) = start();
    let gone = tree(&[("lib.rs", RENDER)]);
    let steps = follow(
      &hunk,
      &text,
      &before,
      &[gone.clone(), gone],
      &AlignOptions::default(),
    );
    assert_eq!(kinds(&steps), vec![Kind::Gone]);
  }

  #[test]
  fn follow_says_nowhere_for_a_hunk_mostly_gone() {
    let lines = lines("let a = one();\nlet b = two();\nlet c = three();\nlet d = four();");
    let before = tree(&[("lib.rs", &lines.join("\n"))]);
    let after = tree(&[("lib.rs", "let d = four();")]);
    let steps = follow(
      &span("lib.rs", 1, 5),
      &lines,
      &before,
      &[after],
      &AlignOptions::default(),
    );
    assert_eq!(kinds(&steps), vec![Kind::Gone]);
    assert!(steps[0].pieces.is_empty());
  }

  #[test]
  fn follow_tracks_the_new_text_after_each_step() {
    let (hunk, text, before) = start();
    let moved = PARSE.replace("tokens", "toks");
    let t1 = tree(&[("lib.rs", RENDER), ("parse.rs", &moved)]);
    let again = moved
      .replace("word", "w")
      .replace("input: &str", "input: &String");
    let t2 = tree(&[("lib.rs", RENDER), ("text/parse.rs", &again)]);
    let steps = follow(&hunk, &text, &before, &[t1, t2], &AlignOptions::default());
    assert_eq!(kinds(&steps), vec![Kind::Moved, Kind::Moved]);
    assert_eq!(steps[1].pieces[0].at.path, "text/parse.rs");
  }
}
