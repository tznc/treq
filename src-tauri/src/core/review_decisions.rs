//! Hunks a reviewer marked reviewed, and whether each decision still holds
//! for the diff as it is now. A decision holds only for one hunk with the
//! same changed lines and the same unchanged lines around them: line
//! numbers and commit ids say nothing about identity.

use serde::{Deserialize, Serialize};

use crate::jj::JjDiffHunk;

/// Unchanged lines kept on each side of a hunk's change, to tell where it is.
const ANCHOR: usize = 2;

/// What a reviewer saw of a hunk: its changed lines, from the first change
/// to the last with the unchanged lines between, and the unchanged lines
/// just around them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fragment {
  pub path: String,
  /// Lines from the first change to the last, each with its sign.
  pub body: Vec<String>,
  pub above: Vec<String>,
  pub below: Vec<String>,
}

impl Fragment {
  /// `hunk` of `path` as a fragment; none when nothing in it changed.
  pub fn of(path: &str, hunk: &JjDiffHunk) -> Option<Fragment> {
    let changed = |l: &String| l.starts_with('+') || l.starts_with('-');
    let first = hunk.lines.iter().position(changed)?;
    let last = hunk.lines.iter().rposition(changed)?;
    let unchanged = |lines: &[String]| -> Vec<String> {
      lines
        .iter()
        .filter(|l| !changed(l))
        .map(|l| l.get(1..).unwrap_or_default().to_string())
        .collect()
    };
    let above = unchanged(&hunk.lines[..first]);
    let below = unchanged(&hunk.lines[last + 1..]);
    Some(Fragment {
      path: path.to_string(),
      body: hunk.lines[first..=last].to_vec(),
      above: above[above.len().saturating_sub(ANCHOR)..].to_vec(),
      below: below.into_iter().take(ANCHOR).collect(),
    })
  }

  /// Changed lines: what marking it reviewed accepts.
  pub fn changed_lines(&self) -> usize {
    self
      .body
      .iter()
      .filter(|l| l.starts_with('+') || l.starts_with('-'))
      .count()
  }
}

/// A hunk marked reviewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
  pub fragment: Fragment,
  /// The comparison it was made in: what the diff was against.
  pub comparison: String,
  /// Milliseconds since the epoch.
  pub decided_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
  Pending,
  Reviewed,
  /// Marked reviewed before, and changed since: its lines or the lines
  /// around it are not what the reviewer saw.
  Changed,
}

/// Each of `hunks`' status under `decisions`.
pub fn statuses(decisions: &[Decision], hunks: &[(&str, &JjDiffHunk)]) -> Vec<Status> {
  let fragments: Vec<Option<Fragment>> = hunks.iter().map(|(p, h)| Fragment::of(p, h)).collect();
  fragments
    .iter()
    .map(|fragment| {
      let Some(fragment) = fragment else {
        return Status::Pending;
      };
      // The same lines twice in a file: the decision could be either's.
      let twins = fragments
        .iter()
        .filter(|f| f.as_ref() == Some(fragment))
        .count();
      if decisions.iter().any(|d| &d.fragment == fragment) {
        return if twins == 1 {
          Status::Reviewed
        } else {
          Status::Pending
        };
      }
      let near = |d: &&Decision| {
        let was = &d.fragment;
        was.path == fragment.path
          && ((!was.above.is_empty() && was.above == fragment.above)
            || (!was.below.is_empty() && was.below == fragment.below)
            || was.body == fragment.body)
      };
      // A decision some other hunk still holds is not this one's.
      let held = |d: &&Decision| fragments.iter().any(|f| f.as_ref() == Some(&d.fragment));
      if decisions.iter().filter(near).any(|d| !held(&d)) {
        Status::Changed
      } else {
        Status::Pending
      }
    })
    .collect()
}

/// Keeps `decision` for `scope` (the workspace) in `repo_path`'s database.
pub fn mark_reviewed(repo_path: &str, scope: &str, decision: &Decision) -> Result<(), String> {
  crate::local_db::save_review_decision(repo_path, scope, decision)
}

pub fn undo_reviewed(repo_path: &str, scope: &str, fragment: &Fragment) -> Result<(), String> {
  crate::local_db::delete_review_decision(repo_path, scope, fragment)
}

/// The decisions kept for `scope`.
pub fn reviewed(repo_path: &str, scope: &str) -> Result<Vec<Decision>, String> {
  crate::local_db::review_decisions(repo_path, scope)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn hunk(header: &str, lines: &[&str]) -> JjDiffHunk {
    JjDiffHunk {
      id: header.into(),
      header: header.into(),
      lines: lines.iter().map(|l| l.to_string()).collect(),
      patch: String::new(),
      conflict_style: Default::default(),
      conflict_regions: vec![],
    }
  }

  fn first() -> JjDiffHunk {
    hunk(
      "@@ -3,4 +3,4 @@",
      &[" fn load() {", "-  read(1)", "+  read(2)", " }"],
    )
  }

  fn second() -> JjDiffHunk {
    hunk(
      "@@ -20,3 +20,4 @@",
      &[" fn save() {", "+  flush();", "   write()", " }"],
    )
  }

  fn decide(path: &str, h: &JjDiffHunk) -> Decision {
    Decision {
      fragment: Fragment::of(path, h).expect("changed"),
      comparison: "@-".into(),
      decided_at: 0,
    }
  }

  fn shifted(h: &JjDiffHunk, by: u32) -> JjDiffHunk {
    let mut h = h.clone();
    h.header = format!("@@ -{by},0 +{by},0 @@");
    h
  }

  #[test]
  fn a_fragment_is_the_change_and_the_lines_around_it() {
    let f = Fragment::of("a.rs", &second()).expect("changed");
    assert_eq!(f.body, ["+  flush();"]);
    assert_eq!(
      (f.above.as_slice(), f.below.as_slice()),
      (
        &["fn save() {".to_string()][..],
        &["  write()".to_string(), "}".to_string()][..]
      )
    );
    assert_eq!(f.changed_lines(), 1);
    assert_eq!(Fragment::of("a.rs", &hunk("@@ @@", &[" same"])), None);
  }

  #[test]
  fn reviewed_hunks_stay_reviewed_when_lines_above_them_move() {
    let decisions = [decide("a.rs", &first()), decide("a.rs", &second())];
    let added = hunk("@@ -1,0 +1,2 @@", &["+// header", "+"]);
    let (a, b) = (shifted(&first(), 5), shifted(&second(), 22));
    let now = statuses(&decisions, &[("a.rs", &added), ("a.rs", &a), ("a.rs", &b)]);
    assert_eq!(now, [Status::Pending, Status::Reviewed, Status::Reviewed]);
  }

  #[test]
  fn an_edited_hunk_reopens_alone_and_undo_returns_the_other() {
    let mut decisions = vec![decide("a.rs", &first()), decide("a.rs", &second())];
    let edited = hunk(
      "@@ -3,4 +3,4 @@",
      &[" fn load() {", "-  read(1)", "+  read(3)", " }"],
    );
    let now = statuses(&decisions, &[("a.rs", &edited), ("a.rs", &second())]);
    assert_eq!(now, [Status::Changed, Status::Reviewed]);
    decisions.retain(|d| d.fragment != decide("a.rs", &second()).fragment);
    let now = statuses(&decisions, &[("a.rs", &edited), ("a.rs", &second())]);
    assert_eq!(now, [Status::Changed, Status::Pending]);
  }

  #[test]
  fn a_rebase_keeps_progress_unless_the_lines_around_changed() {
    let decisions = [decide("a.rs", &first())];
    let rebased = shifted(&first(), 40);
    assert_eq!(
      statuses(&decisions, &[("a.rs", &rebased)]),
      [Status::Reviewed]
    );
    // The function it calls into was renamed on the new base.
    let rebound = hunk(
      "@@ -3,4 +3,4 @@",
      &[" fn load_all() {", "-  read(1)", "+  read(2)", " }"],
    );
    assert_eq!(
      statuses(&decisions, &[("a.rs", &rebound)]),
      [Status::Changed]
    );
  }

  #[test]
  fn the_same_change_twice_holds_no_decision() {
    let decisions = [decide("a.rs", &first())];
    let now = statuses(
      &decisions,
      &[("a.rs", &first()), ("a.rs", &shifted(&first(), 90))],
    );
    assert_eq!(now, [Status::Pending, Status::Pending]);
  }

  #[test]
  fn a_change_moved_to_another_file_needs_a_new_decision() {
    let decisions = [decide("a.rs", &first())];
    assert_eq!(
      statuses(&decisions, &[("b.rs", &first())]),
      [Status::Pending]
    );
  }
}
