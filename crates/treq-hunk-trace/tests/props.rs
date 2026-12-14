//! Properties of alignment, tracing, diff reading and history that must
//! hold for any input.

use std::collections::HashSet;

use proptest::prelude::*;
use treq_hunk_trace::align::{align, line_similarity, normalize, AlignOptions, Normalize};
use treq_hunk_trace::history::{history, Snapshot};
use treq_hunk_trace::lineage::{follow, Kind, Tree};
use treq_hunk_trace::trace::{trace, FileDiff, FileEvent, Run, Span, Status};
use treq_hunk_trace::unified::parse;

/// Lines from a small vocabulary, so runs repeat and moves happen, plus
/// blanks, braces, unicode and the odd long line.
fn line() -> impl Strategy<Value = String> {
  prop_oneof![
    6 => (0..12usize, 0..3usize).prop_map(|(i, v)| format!("let value_{i} = compute({i}, {v});")),
    2 => Just(String::new()),
    2 => Just("}".to_string()),
    1 => "[a-zé漢 \t]{0,12}",
    1 => "\\PC{0,200}",
  ]
}

fn lines(max: usize) -> impl Strategy<Value = Vec<String>> {
  prop::collection::vec(line(), 0..max)
}

fn opts() -> impl Strategy<Value = AlignOptions> {
  (prop::bool::ANY, 0.0f32..1.0, 0..4usize).prop_map(|(s, t, m)| AlignOptions {
    normalize: if s {
      Normalize::Structural
    } else {
      Normalize::Whitespace
    },
    edit_threshold: t,
    min_lines: m,
  })
}

fn runs(max: usize) -> impl Strategy<Value = Vec<Run>> {
  prop::collection::vec((1..40usize, lines(8)), 0..max).prop_map(|rs| {
    // Runs of one side don't overlap and go in order.
    let mut at = 0;
    rs.into_iter()
      .filter(|(_, l)| !l.is_empty())
      .map(|(gap, lines)| {
        at += gap;
        let run = Run { start: at, lines };
        at += run.lines.len();
        run
      })
      .collect()
  })
}

fn diff() -> impl Strategy<Value = Vec<FileDiff>> {
  prop::collection::vec((0..3u8, runs(3), runs(3)), 0..6).prop_map(|files| {
    files
      .into_iter()
      .enumerate()
      .map(|(i, (s, removed, added))| {
        let status = [Status::Added, Status::Deleted, Status::Modified][s as usize];
        FileDiff {
          path: format!("src/f{i}.rs"),
          status,
          removed: if status == Status::Added {
            vec![]
          } else {
            removed
          },
          added: if status == Status::Deleted {
            vec![]
          } else {
            added
          },
        }
      })
      .collect()
  })
}

fn tree() -> impl Strategy<Value = Tree> {
  prop::collection::btree_map(
    (0..4usize).prop_map(|i| format!("f{i}.rs")),
    lines(20),
    0..4,
  )
}

proptest! {
  // 256 cases, or `PROPTEST_CASES`.
  #![proptest_config(ProptestConfig::default())]

  #[test]
  fn similarity_is_a_symmetric_fraction(a in line(), b in line()) {
    let s = line_similarity(&a, &b);
    prop_assert!((0.0..=1.0).contains(&s), "{s}");
    prop_assert_eq!(s, line_similarity(&b, &a));
    prop_assert_eq!(line_similarity(&a, &a), 1.0);
  }

  #[test]
  fn normalizing_twice_changes_nothing(l in line(), s in prop::bool::ANY) {
    let mode = if s { Normalize::Structural } else { Normalize::Whitespace };
    let once = normalize(&l, mode);
    prop_assert_eq!(normalize(&once, mode), once);
  }

  #[test]
  fn regions_stay_in_bounds_and_use_each_line_once(a in lines(30), b in lines(30), o in opts()) {
    let (mut used_a, mut used_b) = (HashSet::new(), HashSet::new());
    for r in align(&a, &b, &o) {
      prop_assert!(r.a.end <= a.len() && r.b.end <= b.len());
      prop_assert!(!r.pairs.is_empty());
      for w in r.pairs.windows(2) {
        prop_assert!(w[0].0 < w[1].0 && w[0].1 < w[1].1, "pairs out of order: {:?}", r.pairs);
      }
      for &(i, j, _) in &r.pairs {
        prop_assert!(r.a.contains(&i) && r.b.contains(&j));
        prop_assert!(used_a.insert(i), "a line {i} in two regions");
        prop_assert!(used_b.insert(j), "b line {j} in two regions");
      }
    }
  }

  #[test]
  fn moves_point_at_real_lines_and_claim_each_added_line_once(d in diff(), o in opts()) {
    let t = trace(&d, &o);
    let file = |p: &str| d.iter().find(|f| f.path == p).unwrap();
    let has = |runs: &[Run], n: usize| runs.iter().any(|r| (r.start..r.start + r.lines.len()).contains(&n));
    let mut claimed = HashSet::new();
    for m in &t.moves {
      prop_assert_ne!(&m.from.path, &m.to.path);
      prop_assert!(m.from.start < m.from.end && m.to.start < m.to.end);
      prop_assert_eq!(m.same + m.edited, m.pairs.len());
      prop_assert!((0.0..=1.0).contains(&m.similarity));
      for &(old, new, _) in &m.pairs {
        prop_assert!(has(&file(&m.from.path).removed, old), "old {old} is not removed");
        prop_assert!(has(&file(&m.to.path).added, new), "new {new} is not added");
        prop_assert!((m.from.start..m.from.end).contains(&old));
        prop_assert!((m.to.start..m.to.end).contains(&new));
        prop_assert!(claimed.insert((m.to.path.clone(), new)), "added line claimed twice");
      }
    }
    for e in &t.events {
      if let FileEvent::Split { from, into } = e {
        prop_assert!(into.len() >= 2);
        prop_assert!(into.iter().all(|(p, n)| p != from && *n > 0));
      }
    }
  }

  #[test]
  fn reading_any_text_does_not_panic(text in "\\PC{0,400}", lines in prop::collection::vec("(@@|---|\\+\\+\\+|[-+ ])[ -~]{0,30}", 0..30)) {
    parse(&text);
    parse(&lines.join("\n"));
  }

  #[test]
  fn a_written_diff_reads_back(d in diff()) {
    let mut text = String::new();
    for f in &d {
      let (old, new) = match f.status {
        Status::Added => ("/dev/null".to_string(), format!("b/{}", f.path)),
        Status::Deleted => (format!("a/{}", f.path), "/dev/null".to_string()),
        Status::Modified => (format!("a/{}", f.path), format!("b/{}", f.path)),
      };
      text += &format!("--- {old}\n+++ {new}\n");
      // One hunk per run, removed runs first, so line numbers come straight
      // from each run.
      for r in &f.removed {
        text += &format!("@@ -{},{} +{},0 @@\n", r.start, r.lines.len(), r.start);
        for l in &r.lines { text += &format!("-{l}\n"); }
      }
      for r in &f.added {
        text += &format!("@@ -{},0 +{},{} @@\n", r.start, r.start, r.lines.len());
        for l in &r.lines { text += &format!("+{l}\n"); }
      }
    }
    // Lines that hold a line break can't survive a text format.
    prop_assume!(d.iter().all(|f| f.removed.iter().chain(&f.added).flat_map(|r| &r.lines).all(|l| !l.contains(['\n', '\r']))));
    let read = parse(&text);
    prop_assert_eq!(read.len(), d.len());
    for (a, b) in read.iter().zip(&d) {
      prop_assert_eq!(&a.path, &b.path);
      prop_assert_eq!(a.status, b.status);
      let flat = |rs: &[Run]| rs.iter().flat_map(|r| r.lines.iter().enumerate().map(move |(i, l)| (r.start + i, l.clone()))).collect::<Vec<_>>();
      prop_assert_eq!(flat(&a.removed), flat(&b.removed));
      prop_assert_eq!(flat(&a.added), flat(&b.added));
    }
  }

  #[test]
  fn following_stops_at_the_first_gone(before in tree(), trees in prop::collection::vec(tree(), 0..4), start in 1..10usize, len in 1..6usize, o in opts()) {
    let Some((path, file)) = before.iter().next() else { return Ok(()) };
    let end = (start + len).min(file.len() + 1);
    if start >= end { return Ok(()) }
    let span = Span { path: path.clone(), start, end };
    let steps = follow(&span, &file[start - 1..end - 1], &before, &trees, &o);
    prop_assert!(steps.len() <= trees.len());
    for (i, s) in steps.iter().enumerate() {
      prop_assert_eq!(s.tree, i);
      if s.kind == Kind::Gone { prop_assert_eq!(i, steps.len() - 1); prop_assert!(s.pieces.is_empty()); }
      for p in &s.pieces {
        let lines = trees[i].get(&p.at.path).map_or(0, Vec::len);
        prop_assert!(p.at.start >= 1 && p.at.start <= p.at.end && p.at.end <= lines + 1, "{:?} in {lines} lines", p.at);
      }
    }
  }

  #[test]
  fn history_places_lie_inside_their_files(trees in prop::collection::vec(tree(), 1..5), start in 0..12usize, len in 0..6usize, o in opts()) {
    let snapshots: Vec<Snapshot> = trees.iter().enumerate().map(|(i, t)| Snapshot { title: format!("#{i}"), tree: t.clone() }).collect();
    let Some(path) = trees.last().unwrap().keys().next().cloned() else { return Ok(()) };
    let h = history(&path, start, start + len, &snapshots, &o);
    prop_assert!(h.entries.len() < snapshots.len());
    let mut last = None;
    for e in &h.entries {
      prop_assert!(e.snapshot >= 1 && e.snapshot < snapshots.len());
      prop_assert!(last < Some(e.snapshot), "entries out of order");
      last = Some(e.snapshot);
      let file = &trees[e.snapshot][&e.place.path];
      prop_assert!(e.place.start >= 1 && e.place.start <= e.place.end + 1 && e.place.end <= file.len(), "{:?} in {} lines", e.place, file.len());
    }
  }
}
