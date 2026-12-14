//! Follows one hunk through snapshots of a tree, one directory each (say each
//! PR head of a stack, exported with `git archive`):
//! `cargo run -p treq-hunk-trace --example follow -- path:start-end DIR0 DIR1 ...`
//! The hunk is read from DIR0; one line per later directory.

use std::path::Path;

use treq_hunk_trace::align::AlignOptions;
use treq_hunk_trace::lineage::{follow, Tree};
use treq_hunk_trace::trace::Span;

fn read(dir: &Path, root: &Path, tree: &mut Tree) {
  for entry in std::fs::read_dir(dir).expect("a directory").flatten() {
    let path = entry.path();
    if path.is_dir() {
      read(&path, root, tree);
    } else if let Ok(text) = std::fs::read_to_string(&path) {
      let rel = path
        .strip_prefix(root)
        .expect("under root")
        .to_string_lossy()
        .into_owned();
      tree.insert(rel, text.lines().map(str::to_string).collect());
    }
  }
}

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let (path, range) = args[0].rsplit_once(':').expect("path:start-end");
  let (start, end) = range.split_once('-').expect("start-end");
  let (start, end): (usize, usize) = (start.parse().unwrap(), end.parse::<usize>().unwrap() + 1);
  let trees: Vec<Tree> = args[1..]
    .iter()
    .map(|d| {
      let mut tree = Tree::new();
      read(Path::new(d), Path::new(d), &mut tree);
      tree
    })
    .collect();
  let lines = trees[0][path][start - 1..end - 1].to_vec();
  let hunk = Span {
    path: path.into(),
    start,
    end,
  };
  for step in follow(
    &hunk,
    &lines,
    &trees[0],
    &trees[1..],
    &AlignOptions::default(),
  ) {
    let at: Vec<String> = step
      .pieces
      .iter()
      .map(|p| {
        format!(
          "{}:{}-{} same {} edited {}",
          p.at.path,
          p.at.start,
          p.at.end - 1,
          p.same,
          p.edited
        )
      })
      .collect();
    println!("{} {:?} {}", step.tree + 1, step.kind, at.join(" | "));
  }
}
