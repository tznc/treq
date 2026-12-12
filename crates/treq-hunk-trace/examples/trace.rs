//! Prints the moves, merges and splits in a unified diff read from stdin:
//! `git diff A B | cargo run -p treq-hunk-trace --example trace [--structural]`

use std::io::Read;

use treq_hunk_trace::align::{AlignOptions, Normalize};
use treq_hunk_trace::{trace::trace, unified::parse};

fn main() {
  let mut text = String::new();
  std::io::stdin()
    .read_to_string(&mut text)
    .expect("a diff on stdin");
  let structural = std::env::args().any(|a| a == "--structural");
  let opts = AlignOptions {
    normalize: if structural {
      Normalize::Structural
    } else {
      Normalize::Whitespace
    },
    min_lines: 4,
    ..Default::default()
  };
  let t = trace(&parse(&text), &opts);
  for m in &t.moves {
    println!(
      "{}:{}-{} -> {}:{}-{}  same {} edited {} ({:.0}%)",
      m.from.path,
      m.from.start,
      m.from.end - 1,
      m.to.path,
      m.to.start,
      m.to.end - 1,
      m.same,
      m.edited,
      m.similarity * 100.0
    );
  }
  for e in &t.events {
    println!("{e:?}");
  }
}
