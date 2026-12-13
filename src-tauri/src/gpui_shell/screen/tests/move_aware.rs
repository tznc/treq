//! The move-aware diff, behind the `moveAwareDiff` preview.

use gpui::TestAppContext;

use super::*;

const MOVED: [&str; 4] = [
  "fn matches(pr: &Pr, query: &str) -> bool {",
  "  let query = query.to_lowercase();",
  "  pr.title.to_lowercase().contains(&query)",
  "}",
];

/// `github.rs` gives up `matches()`, which `filters.rs` takes, and
/// `labels.rs` is deleted.
fn moves_host(on: bool) -> FakeHost {
  let mut host = code_host();
  let removed: Vec<String> = MOVED.iter().map(|l| format!("-{l}")).collect();
  let added: Vec<String> = MOVED.iter().map(|l| format!("+{l}")).collect();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "github.rs", "status": "M", "previous_path": null, "changed_line_count": 4, "diff_deferred": false},
      {"path": "filters.rs", "status": "M", "previous_path": null, "changed_line_count": 4, "diff_deferred": false},
      {"path": "labels.rs", "status": "D", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "github.rs", "hunks": [{"id": "h", "header": "@@ -10,4 +10,0 @@", "lines": removed, "patch": ""}]},
      {"path": "filters.rs", "hunks": [{"id": "h", "header": "@@ -2,0 +3,4 @@", "lines": added, "patch": ""}]},
      {"path": "labels.rs", "hunks": [{"id": "h", "header": "@@ -1,1 +0,0 @@", "lines": ["-pub const RED: u32 = 1;"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  if on {
    host.settings.lock().unwrap().insert(
      crate::core::feature_preview::PreviewFeature::MoveAwareDiff.setting_key(),
      Some("true".into()),
    );
  } else {
    host.settings.lock().unwrap().insert(
      crate::core::feature_preview::PreviewFeature::MoveAwareDiff.setting_key(),
      Some("false".into()),
    );
  }
  host
}

fn read_deleted(host: &FakeHost) -> bool {
  host
    .calls()
    .iter()
    .any(|c| c.starts_with("read hunks") && c.contains("labels.rs"))
}

#[gpui::test]
fn reads_deleted_files_diffs_with_the_preview_on(cx: &mut TestAppContext) {
  let (_h, host) = workspace_harness(cx, moves_host(true), changes_route());
  assert!(read_deleted(&host), "{:?}", host.calls());
}

#[gpui::test]
fn leaves_deleted_files_unread_with_the_preview_off(cx: &mut TestAppContext) {
  let (_h, host) = workspace_harness(cx, moves_host(false), changes_route());
  assert!(!read_deleted(&host), "{:?}", host.calls());
}

fn shows(h: &mut Harness, role: gpui::Role, name: &str) -> bool {
  h.rendered()
    .query_by_role(gpui_testing_library::by::role(role).name(name))
    .is_some()
}

#[gpui::test]
fn collapses_moved_lines_into_one_row_at_their_source(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(true), changes_route());
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "4 lines moved to filters.rs lines 3 to 6"
  ));
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "Removed line 10 of github.rs"
  ));
}

#[gpui::test]
fn marks_moved_lines_with_their_origin_at_the_destination(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(true), changes_route());
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Line 3 of filters.rs, moved from github.rs line 10"
  ));
}

#[gpui::test]
fn shows_a_plain_diff_with_the_preview_off(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(false), changes_route());
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Removed line 10 of github.rs"
  ));
  assert!(shows(&mut h, gpui::Role::Button, "Line 3 of filters.rs"));
  assert!(!shows(
    &mut h,
    gpui::Role::Label,
    "4 lines moved out of github.rs"
  ));
}

#[gpui::test]
fn the_moved_to_row_goes_to_the_destination(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(true), changes_route());
  use gpui_testing_library::{by, prelude::*};
  let screen = h.rendered();
  screen.user().click(
    &screen
      .get_by_role(by::role(gpui::Role::Button).name("4 lines moved to filters.rs lines 3 to 6")),
  );
  h.cx.run_until_parked();
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Line 3 of filters.rs, moved from github.rs line 10"
  ));
}

fn body(prefix: &str, n: usize, sign: char) -> Vec<String> {
  (0..n)
    .map(|i| format!("{sign}pub fn {prefix}_{i}(value: u32) -> u32 {{ value * {i} + {i} }}"))
    .collect()
}

/// `labels.rs` merges into `filters.rs`, and `all.rs` splits into three.
fn merges_host() -> FakeHost {
  let mut host = code_host();
  let mut all = body("alpha", 4, '-');
  all.extend(body("beta", 4, '-'));
  all.extend(body("gamma", 4, '-'));
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "labels.rs", "status": "D", "previous_path": null, "changed_line_count": 5, "diff_deferred": false},
      {"path": "filters.rs", "status": "M", "previous_path": null, "changed_line_count": 5, "diff_deferred": false},
      {"path": "all.rs", "status": "D", "previous_path": null, "changed_line_count": 12, "diff_deferred": false},
      {"path": "a.rs", "status": "A", "previous_path": null, "changed_line_count": 4, "diff_deferred": false},
      {"path": "b.rs", "status": "A", "previous_path": null, "changed_line_count": 4, "diff_deferred": false},
      {"path": "c.rs", "status": "A", "previous_path": null, "changed_line_count": 4, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "labels.rs", "hunks": [{"id": "h", "header": "@@ -1,5 +0,0 @@", "lines": body("label", 5, '-'), "patch": ""}]},
      {"path": "filters.rs", "hunks": [{"id": "h", "header": "@@ -20,0 +21,5 @@", "lines": body("label", 5, '+'), "patch": ""}]},
      {"path": "all.rs", "hunks": [{"id": "h", "header": "@@ -1,12 +0,0 @@", "lines": all, "patch": ""}]},
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -0,0 +1,4 @@", "lines": body("alpha", 4, '+'), "patch": ""}]},
      {"path": "b.rs", "hunks": [{"id": "h", "header": "@@ -0,0 +1,4 @@", "lines": body("beta", 4, '+'), "patch": ""}]},
      {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -0,0 +1,4 @@", "lines": body("gamma", 4, '+'), "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host.settings.lock().unwrap().insert(
    crate::core::feature_preview::PreviewFeature::MoveAwareDiff.setting_key(),
    Some("true".into()),
  );
  host
}

#[gpui::test]
fn says_where_a_merged_file_went(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Whole file merged into filters.rs lines 21 to 25"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "labels.rs merged in at line 21"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Line 21 of filters.rs, merged in from labels.rs line 1"
  ));
}

#[gpui::test]
fn names_where_moved_lines_came_from_in_the_header(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(true), changes_route());
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Moved in from github.rs line 10"
  ));
}

#[gpui::test]
fn labels_what_became_of_each_file(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  assert!(shows(&mut h, gpui::Role::Label, "labels.rs was merged"));
  assert!(shows(
    &mut h,
    gpui::Role::Label,
    "5 lines moved out of labels.rs"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Label,
    "12 lines moved out of all.rs"
  ));
}

#[gpui::test]
fn lists_the_files_of_a_split_in_a_popover(cx: &mut TestAppContext) {
  use gpui_testing_library::{by, prelude::*};
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  assert!(!shows(&mut h, gpui::Role::Button, "Go to a.rs"));
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(gpui::Role::Button).name("Split into 3 files")));
  h.cx.run_until_parked();
  assert!(shows(&mut h, gpui::Role::Dialog, "Split into 3 files"));
  for file in ["a.rs", "b.rs", "c.rs"] {
    assert!(
      shows(&mut h, gpui::Role::Button, &format!("Go to {file}")),
      "{file}"
    );
  }
}

fn history_fixture() -> treq_hunk_trace::history::History {
  use treq_hunk_trace::history::{Change, Entry, History, Place};
  let place = |path: &str, start: usize, lines: &[&str]| Place {
    path: path.into(),
    start,
    end: start + lines.len() - 1,
    lines: lines.iter().map(|l| l.to_string()).collect(),
  };
  History {
    before: Some(place("github.rs", 10, &MOVED)),
    entries: vec![
      Entry {
        snapshot: 1,
        title: "Move matches() into filters".into(),
        change: Change::MovedFrom("github.rs".into()),
        place: place("filters.rs", 3, &MOVED),
      },
      Entry {
        snapshot: 2,
        title: "Working copy".into(),
        change: Change::Unchanged,
        place: place("filters.rs", 3, &MOVED),
      },
    ],
  }
}

fn click(h: &mut Harness, role: gpui::Role, name: &str, shift: bool) {
  use gpui_testing_library::{by, prelude::*};
  let screen = h.rendered();
  let node = screen.get_by_role(by::role(role).name(name));
  let user = screen.user();
  if shift {
    user.keyboard("{Shift>}");
    user.click(&node);
    user.keyboard("{/Shift}");
  } else {
    user.click(&node);
  }
  h.cx.run_until_parked();
}

#[gpui::test]
fn picking_a_line_opens_its_history(cx: &mut TestAppContext) {
  let mut host = moves_host(true);
  host.line_history = Some(history_fixture());
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(!shows(&mut h, gpui::Role::Region, "Line history"));
  click(
    &mut h,
    gpui::Role::Button,
    "Line 3 of filters.rs, moved from github.rs line 10",
    false,
  );
  assert!(shows(&mut h, gpui::Role::Region, "Line history"));
  assert!(shows(&mut h, gpui::Role::Status, "Step 2 of 2"));
  click(&mut h, gpui::Role::Button, "Previous step", false);
  assert!(shows(&mut h, gpui::Role::Status, "Step 1 of 2"));
  click(
    &mut h,
    gpui::Role::Button,
    "Line 5 of filters.rs, moved from github.rs line 12",
    true,
  );
  assert!(
    host
      .calls()
      .contains(&"line history filters.rs:3-5".to_string()),
    "{:?}",
    host.calls()
  );
}

#[gpui::test]
fn no_history_panel_with_the_preview_off(cx: &mut TestAppContext) {
  let mut host = moves_host(false);
  host.line_history = Some(history_fixture());
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  click(&mut h, gpui::Role::Button, "Line 3 of filters.rs", false);
  assert!(!shows(&mut h, gpui::Role::Region, "Line history"));
}
