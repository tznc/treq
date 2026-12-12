//! Reads a unified diff (`git diff`, `jj diff --git`) into `FileDiff`s.

use crate::trace::{FileDiff, Run, Status};

pub fn parse(text: &str) -> Vec<FileDiff> {
  let mut files: Vec<FileDiff> = Vec::new();
  let (mut old_line, mut new_line) = (0, 0);
  let mut old_path: Option<String> = None;
  for line in text.lines() {
    if let Some(path) = line.strip_prefix("--- ") {
      old_path = Some(path.to_string());
    } else if let Some(path) = line.strip_prefix("+++ ") {
      let old = old_path.take().unwrap_or_default();
      let (status, path) = match (old.as_str(), path) {
        ("/dev/null", new) => (Status::Added, new),
        (old, "/dev/null") => (Status::Deleted, old),
        (_, new) => (Status::Modified, new),
      };
      let path = path
        .strip_prefix("b/")
        .or_else(|| path.strip_prefix("a/"))
        .unwrap_or(path);
      files.push(FileDiff {
        path: path.to_string(),
        status,
        removed: vec![],
        added: vec![],
      });
    } else if let Some(header) = line.strip_prefix("@@ ") {
      let mut ranges = header.split(' ');
      old_line = start(ranges.next(), '-');
      new_line = start(ranges.next(), '+');
    } else if let Some(file) = files.last_mut() {
      let (side, text) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
      match side {
        "-" | "+" => {
          let removed = side == "-";
          let (runs, n) = if removed {
            (&mut file.removed, &mut old_line)
          } else {
            (&mut file.added, &mut new_line)
          };
          // Context lines and hunk headers move both counters, so a run
          // continues only while its side's lines are consecutive.
          match runs.last_mut() {
            Some(run) if run.start + run.lines.len() == *n => run.lines.push(text.to_string()),
            _ => runs.push(Run {
              start: *n,
              lines: vec![text.to_string()],
            }),
          }
          *n += 1;
        }
        " " | "" => {
          old_line += 1;
          new_line += 1;
        }
        _ => {}
      }
    }
  }
  files
}

/// The first line number of a hunk range such as `-3,4` or `+1`.
fn start(range: Option<&str>, sign: char) -> usize {
  range
    .and_then(|r| r.strip_prefix(sign))
    .and_then(|r| r.split(',').next())
    .and_then(|n| n.parse().ok())
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
  use super::*;

  const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs
index 111..222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -3,4 +3,3 @@ fn top() {
 keep
-gone one
-gone two
+fresh
 keep
diff --git a/src/b.rs b/src/b.rs
new file mode 100644
--- /dev/null
+++ b/src/b.rs
@@ -0,0 +1,2 @@
+one
+two
diff --git a/src/c.rs b/src/c.rs
deleted file mode 100644
--- a/src/c.rs
+++ /dev/null
@@ -1 +0,0 @@
-only
\\ No newline at end of file
";

  #[test]
  fn parse_reads_runs_with_their_line_numbers() {
    let files = parse(DIFF);
    assert_eq!(files[0].path, "src/a.rs");
    assert_eq!(files[0].status, Status::Modified);
    assert_eq!(
      files[0].removed,
      vec![Run {
        start: 4,
        lines: vec!["gone one".into(), "gone two".into()]
      }]
    );
    assert_eq!(
      files[0].added,
      vec![Run {
        start: 4,
        lines: vec!["fresh".into()]
      }]
    );
  }

  #[test]
  fn parse_reads_added_and_deleted_files() {
    let files = parse(DIFF);
    assert_eq!(
      (files[1].path.as_str(), files[1].status),
      ("src/b.rs", Status::Added)
    );
    assert_eq!(files[1].added[0].lines, vec!["one", "two"]);
    assert_eq!(
      (files[2].path.as_str(), files[2].status),
      ("src/c.rs", Status::Deleted)
    );
    assert_eq!(
      files[2].removed,
      vec![Run {
        start: 1,
        lines: vec!["only".into()]
      }]
    );
  }

  #[test]
  fn parse_reads_removed_lines_that_look_like_file_headers() {
    let files = parse("--- a/x.md\n+++ /dev/null\n@@ -1,3 +0,0 @@\n----\n-+++ b\n-text\n");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].removed[0].lines, vec!["---", "+++ b", "text"]);
  }

  #[test]
  fn parse_splits_runs_at_context_lines() {
    let files = parse("--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@\n-a\n mid\n-b\n");
    assert_eq!(files[0].removed.len(), 2);
    assert_eq!(files[0].removed[1].start, 3);
  }
}
