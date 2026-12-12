//! Fuzzy local alignment of two runs of lines.

/// How lines are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Normalize {
  /// Leading and trailing whitespace and runs of inner whitespace ignored.
  Whitespace,
  /// As `Whitespace`, and every identifier and literal reads the same, so a
  /// line survives renames: `let a = f(1);` equals `let b = g(2);`.
  Structural,
}

const KEYWORDS: &[&str] = &[
  "as",
  "async",
  "await",
  "break",
  "case",
  "catch",
  "class",
  "const",
  "continue",
  "def",
  "default",
  "do",
  "else",
  "enum",
  "export",
  "extends",
  "false",
  "fn",
  "for",
  "from",
  "func",
  "function",
  "if",
  "impl",
  "import",
  "in",
  "interface",
  "let",
  "loop",
  "match",
  "mod",
  "mut",
  "new",
  "nil",
  "None",
  "null",
  "pub",
  "return",
  "self",
  "Self",
  "static",
  "struct",
  "super",
  "switch",
  "this",
  "throw",
  "trait",
  "true",
  "try",
  "type",
  "use",
  "var",
  "where",
  "while",
  "yield",
];

pub fn normalize(line: &str, mode: Normalize) -> String {
  let mut out = String::with_capacity(line.len());
  let mut chars = line.trim().chars().peekable();
  let mut space = false;
  while let Some(c) = chars.next() {
    if c.is_whitespace() {
      space = true;
      continue;
    }
    if space && !out.is_empty() {
      out.push(' ');
    }
    space = false;
    if mode == Normalize::Whitespace {
      out.push(c);
      continue;
    }
    if c.is_alphabetic() || c == '_' {
      let mut word = String::from(c);
      while let Some(&n) = chars.peek().filter(|n| n.is_alphanumeric() || **n == '_') {
        word.push(n);
        chars.next();
      }
      out.push_str(if KEYWORDS.contains(&word.as_str()) {
        &word
      } else {
        "$"
      });
    } else if c.is_ascii_digit() {
      while chars
        .peek()
        .is_some_and(|n| n.is_alphanumeric() || *n == '.' || *n == '_')
      {
        chars.next();
      }
      out.push('#');
    } else if c == '"' || c == '\'' || c == '`' {
      let mut escaped = false;
      for n in chars.by_ref() {
        if escaped {
          escaped = false;
        } else if n == '\\' {
          escaped = true;
        } else if n == c {
          break;
        }
      }
      out.push('#');
    } else {
      out.push(c);
    }
  }
  out
}

fn bigrams(s: &str) -> Vec<(char, char)> {
  let chars: Vec<char> = s.chars().collect();
  let mut grams: Vec<_> = chars.windows(2).map(|w| (w[0], w[1])).collect();
  grams.sort_unstable();
  grams
}

/// How alike two lines are, from 0.0 to 1.0: the Dice coefficient of their
/// character bigrams.
pub fn line_similarity(a: &str, b: &str) -> f32 {
  if a == b {
    return 1.0;
  }
  let (x, y) = (bigrams(a), bigrams(b));
  if x.is_empty() || y.is_empty() {
    return 0.0;
  }
  let (mut i, mut j, mut shared) = (0, 0, 0);
  while i < x.len() && j < y.len() {
    match x[i].cmp(&y[j]) {
      std::cmp::Ordering::Equal => {
        shared += 1;
        i += 1;
        j += 1;
      }
      std::cmp::Ordering::Less => i += 1,
      std::cmp::Ordering::Greater => j += 1,
    }
  }
  2.0 * shared as f32 / (x.len() + y.len()) as f32
}

/// How a line pair in a region matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pair {
  /// Equal once normalized.
  Same,
  /// Alike but edited.
  Edited,
}

/// A run of `a` that reappears, perhaps edited, as a run of `b`.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
  pub a: std::ops::Range<usize>,
  pub b: std::ops::Range<usize>,
  /// Matched lines in order: (index in `a`, index in `b`, how).
  pub pairs: Vec<(usize, usize, Pair)>,
}

impl Region {
  pub fn same(&self) -> usize {
    self.pairs.iter().filter(|p| p.2 == Pair::Same).count()
  }

  pub fn edited(&self) -> usize {
    self.pairs.iter().filter(|p| p.2 == Pair::Edited).count()
  }

  /// Share of the longer side that matched, edits counting half.
  pub fn similarity(&self) -> f32 {
    let long = self.a.len().max(self.b.len()).max(1);
    (self.same() as f32 + self.edited() as f32 * 0.5) / long as f32
  }
}

#[derive(Debug, Clone, Copy)]
pub struct AlignOptions {
  pub normalize: Normalize,
  /// Lines at least this alike (after normalizing) count as an edit.
  pub edit_threshold: f32,
  /// Regions with fewer matched non-trivial lines are dropped.
  pub min_lines: usize,
}

impl Default for AlignOptions {
  fn default() -> Self {
    Self {
      normalize: Normalize::Whitespace,
      edit_threshold: 0.6,
      min_lines: 3,
    }
  }
}

/// A line that says little on its own: blank, or only brackets and punctuation.
pub fn is_trivial(normalized: &str) -> bool {
  !normalized.chars().any(char::is_alphanumeric)
}

/// Every region of `a` that reappears in `b`, best first, each line in at most
/// one region (Smith-Waterman over lines, repeated with used lines masked).
pub fn align(a: &[String], b: &[String], opts: &AlignOptions) -> Vec<Region> {
  const GAP: i32 = -2;
  let na: Vec<String> = a.iter().map(|l| normalize(l, opts.normalize)).collect();
  let nb: Vec<String> = b.iter().map(|l| normalize(l, opts.normalize)).collect();
  let (n, m) = (na.len(), nb.len());
  // Scored once: how each line pair matches, and what that is worth.
  let mut cell = vec![(None::<Pair>, -4i32); n * m];
  for i in 0..n {
    for j in 0..m {
      let trivial = is_trivial(&na[i]) || is_trivial(&nb[j]);
      cell[i * m + j] = if na[i] == nb[j] {
        (Some(Pair::Same), if trivial { 1 } else { 4 })
      } else if !trivial
        // Dice can reach at most 2·short/(short+long): skip pairs too unequal in length.
        && 2 * na[i].len().min(nb[j].len()) >= (opts.edit_threshold * (na[i].len() + nb[j].len()) as f32) as usize
        && line_similarity(&na[i], &nb[j]) >= opts.edit_threshold
      {
        (Some(Pair::Edited), 2)
      } else {
        (None, -4)
      };
    }
  }
  let (mut used_a, mut used_b) = (vec![false; n], vec![false; m]);
  let mut regions = Vec::new();
  let w = m + 1;
  loop {
    let mut h = vec![0i32; (n + 1) * w];
    let mut best = (0, 0, 0);
    for i in 1..=n {
      for j in 1..=m {
        if used_a[i - 1] || used_b[j - 1] {
          continue;
        }
        let v = (h[(i - 1) * w + j - 1] + cell[(i - 1) * m + j - 1].1)
          .max(h[(i - 1) * w + j] + GAP)
          .max(h[i * w + j - 1] + GAP)
          .max(0);
        h[i * w + j] = v;
        if v > best.0 {
          best = (v, i, j);
        }
      }
    }
    // Below one meaningful matching line is noise. Short regions still count:
    // `join` may chain them into a long one before `min_lines` applies.
    if best.0 < 4 {
      break;
    }
    let (_, mut i, mut j) = best;
    let mut pairs = Vec::new();
    while i > 0 && j > 0 && h[i * w + j] > 0 {
      let (kind, score) = cell[(i - 1) * m + j - 1];
      if h[i * w + j] == h[(i - 1) * w + j - 1] + score {
        if let Some(kind) = kind {
          pairs.push((i - 1, j - 1, kind));
        }
        i -= 1;
        j -= 1;
      } else if h[i * w + j] == h[(i - 1) * w + j] + GAP {
        i -= 1;
      } else {
        j -= 1;
      }
    }
    pairs.reverse();
    let (first, last) = (pairs[0], pairs[pairs.len() - 1]);
    let region = Region {
      a: first.0..last.0 + 1,
      b: first.1..last.1 + 1,
      pairs,
    };
    region.a.clone().for_each(|i| used_a[i] = true);
    region.b.clone().for_each(|j| used_b[j] = true);
    regions.push(region);
  }
  let meaningful = |r: &Region| r.pairs.iter().filter(|p| !is_trivial(&na[p.0])).count();
  let mut joined = join(regions);
  joined.retain(|r| meaningful(r) >= opts.min_lines);
  joined.sort_by_key(|r| std::cmp::Reverse(r.pairs.len()));
  joined
}

/// Most lines inserted or removed inside a block that still reads as one.
const MAX_GAP: usize = 8;

/// Joins regions that follow one another on both sides with small gaps
/// between: local alignment stops where a run of inserted lines costs more
/// than the lines after it bring back.
fn join(mut regions: Vec<Region>) -> Vec<Region> {
  regions.sort_by_key(|r| r.a.start);
  let mut out: Vec<Region> = Vec::new();
  for r in regions {
    if let Some(prev) = out.last_mut() {
      let follows = r.a.start >= prev.a.end && r.b.start >= prev.b.end;
      if follows && r.a.start - prev.a.end <= MAX_GAP && r.b.start - prev.b.end <= MAX_GAP {
        prev.a.end = r.a.end;
        prev.b.end = r.b.end;
        prev.pairs.extend(r.pairs);
        continue;
      }
    }
    out.push(r);
  }
  out
}

#[cfg(test)]
mod tests {
  fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
  }

  #[test]
  fn align_finds_an_exact_block_inside_other_lines() {
    let a = lines("x1\nfn total(items: &[u32]) -> u32 {\n  items.iter().sum()\n}\nx2");
    let b = lines("zz\nyy\nfn total(items: &[u32]) -> u32 {\n  items.iter().sum()\n}");
    let regions = align(
      &a,
      &b,
      &AlignOptions {
        min_lines: 2,
        ..Default::default()
      },
    );
    assert_eq!(regions.len(), 1);
    assert_eq!((regions[0].a.clone(), regions[0].b.clone()), (1..4, 2..5));
    assert_eq!(regions[0].same(), 3);
  }

  #[test]
  fn align_tolerates_an_edited_and_an_inserted_line() {
    let a = lines("fn load(path: &str) -> String {\n  let text = read(path);\n  let trimmed = text.trim();\n  trimmed.to_string()\n}");
    let b = lines("fn load(path: &Path) -> String {\n  let text = read(path);\n  log::debug!(\"loaded\");\n  let trimmed = text.trim();\n  trimmed.to_string()\n}");
    let regions = align(&a, &b, &AlignOptions::default());
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].same(), 4);
    assert_eq!(regions[0].edited(), 1);
    assert_eq!(regions[0].b, 0..6);
  }

  #[test]
  fn align_spans_a_block_of_inserted_lines() {
    let body = "fn matches(pr: &Pr) -> bool {\n  let a = pr.author();\n  let b = pr.base();\n  let c = pr.title();\n  let q = query();\n  q.is_empty() || c.contains(q)\n}";
    let a = lines(body);
    let inserted = body.replace(
      "  let q = query();",
      "  if let Some(h) = head {\n    if pr.head != h {\n      return false;\n    }\n  }\n  let q = query();",
    );
    let regions = align(&a, &lines(&inserted), &AlignOptions::default());
    assert_eq!(regions.len(), 1);
    assert_eq!((regions[0].a.clone(), regions[0].b.clone()), (0..7, 0..12));
  }

  #[test]
  fn align_finds_two_blocks_that_swapped_order() {
    let a = lines("alpha_one()\nalpha_two()\nalpha_three()\nbeta_one()\nbeta_two()\nbeta_three()");
    let b = lines("beta_one()\nbeta_two()\nbeta_three()\nalpha_one()\nalpha_two()\nalpha_three()");
    let mut regions = align(&a, &b, &AlignOptions::default());
    regions.sort_by_key(|r| r.a.start);
    assert_eq!(regions.len(), 2);
    assert_eq!((regions[0].a.clone(), regions[0].b.clone()), (0..3, 3..6));
    assert_eq!((regions[1].a.clone(), regions[1].b.clone()), (3..6, 0..3));
  }

  #[test]
  fn align_ignores_runs_of_only_brackets() {
    let a = lines("}\n}\n}\n)\n}");
    let b = lines("}\n}\n}\n)\n}");
    assert!(align(&a, &b, &AlignOptions::default()).is_empty());
  }

  #[test]
  fn align_structural_follows_a_renamed_block() {
    let a = lines("let total = items.len();\nif total > 10 {\n  return Err(too_many(total));\n}");
    let b = lines("let count = entries.len();\nif count > 20 {\n  return Err(overflow(count));\n}");
    assert!(align(&a, &b, &AlignOptions::default()).is_empty());
    let opts = AlignOptions {
      normalize: Normalize::Structural,
      ..Default::default()
    };
    assert_eq!(align(&a, &b, &opts)[0].same(), 4);
  }

  use super::*;

  #[test]
  fn normalize_ignores_whitespace_differences() {
    assert_eq!(
      normalize("   let  x =\t1; ", Normalize::Whitespace),
      "let x = 1;"
    );
  }

  #[test]
  fn normalize_structural_hides_names_and_literals() {
    assert_eq!(
      normalize("let total = add(1, \"a\");", Normalize::Structural),
      normalize("let sum = plus(22, \"bc\");", Normalize::Structural),
    );
  }

  #[test]
  fn normalize_structural_keeps_keywords_and_punctuation() {
    assert_ne!(
      normalize("if a { b }", Normalize::Structural),
      normalize("while a { b }", Normalize::Structural),
    );
  }

  #[test]
  fn line_similarity_is_one_for_equal_lines() {
    assert_eq!(line_similarity("foo(bar)", "foo(bar)"), 1.0);
  }

  #[test]
  fn line_similarity_is_high_for_a_small_edit() {
    assert!(line_similarity("let total = items.len();", "let total = item.len();") > 0.8);
  }

  #[test]
  fn line_similarity_is_low_for_unrelated_lines() {
    assert!(line_similarity("let total = items.len();", "}") < 0.2);
  }
}
