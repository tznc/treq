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
  open_moved_block(&mut h);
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
  assert!(shows(&mut h, gpui::Role::Label, "Deleted"));
}

#[gpui::test]
fn the_raw_diff_switch_shows_every_line_and_back(cx: &mut TestAppContext) {
  use gpui_testing_library::{by, prelude::*};
  let (mut h, _) = workspace_harness(cx, moves_host(true), changes_route());
  let moved = "4 lines moved to filters.rs lines 3 to 6";
  let removed = "Removed line 10 of github.rs";
  assert!(shows(&mut h, gpui::Role::Button, moved));
  for raw in [true, false] {
    let screen = h.rendered();
    let switch = screen.get_by_role(by::role(gpui::Role::CheckBox).name("Show raw diff"));
    screen.user().click(&switch);
    h.cx.run_until_parked();
    assert_eq!(shows(&mut h, gpui::Role::Button, removed), raw);
    assert_eq!(shows(&mut h, gpui::Role::Button, moved), !raw);
  }
}

#[gpui::test]
fn no_raw_diff_switch_with_the_preview_off(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(false), changes_route());
  assert!(!shows(&mut h, gpui::Role::CheckBox, "Show raw diff"));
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
  // The block came over unchanged, so its closed row is where it went.
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "4 lines moved unchanged from github.rs lines 10 to 13"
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
  click(&mut h, gpui::Role::Button, "Merged into filters.rs", false);
  assert!(shows(&mut h, gpui::Role::Dialog, "Merged into filters.rs"));
  assert!(shows(&mut h, gpui::Role::Button, "Go to filters.rs"));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "labels.rs merged in at line 21"
  ));
  click(
    &mut h,
    gpui::Role::Button,
    "5 lines merged in unchanged from labels.rs lines 1 to 5",
    false,
  );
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
  // One badge per header: "Deleted" says enough.
  assert!(!shows(&mut h, gpui::Role::Label, "labels.rs was merged"));
  assert!(shows(&mut h, gpui::Role::Label, "filters.rs: 5 merged in"));
  assert!(shows(&mut h, gpui::Role::Label, "labels.rs: \u{2192}5"));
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
fn the_changes_list_counts_lines_instead_of_lettering_status(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  assert!(!shows(&mut h, gpui::Role::Label, "Added"));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "100% less lines to review"
  ));
}

#[gpui::test]
fn the_review_summary_opens_what_took_the_lines_away(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  assert!(!shows(&mut h, gpui::Role::Dialog, "Fewer lines to review"));
  click(
    &mut h,
    gpui::Role::Button,
    "100% less lines to review",
    false,
  );
  assert!(shows(&mut h, gpui::Role::Dialog, "Fewer lines to review"));
  for line in [
    "34 lines in a plain diff",
    "17 moved lines collapsed",
    "17 lines they replaced collapsed",
    "0 lines to review",
    "all.rs: 12 fewer",
    "labels.rs: 5 fewer",
  ] {
    assert!(shows(&mut h, gpui::Role::Label, line), "{line}");
  }
}

#[gpui::test]
fn collapses_a_block_that_moved_unchanged_into_one_row(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  let row = "4 lines moved unchanged from all.rs lines 1 to 4";
  let line = "Line 1 of a.rs, moved from all.rs line 1";
  assert!(shows(&mut h, gpui::Role::Button, row));
  assert!(!shows(&mut h, gpui::Role::Button, line));
  click(&mut h, gpui::Role::Button, row, false);
  assert!(shows(&mut h, gpui::Role::Button, line));
}

#[gpui::test]
fn a_file_whose_lines_all_moved_is_its_header_alone(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  // Its header says where the lines went: no row below it, no "File deleted".
  assert!(shows(&mut h, gpui::Role::Button, "Merged into filters.rs"));
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "5 lines merged into filters.rs lines 21 to 25"
  ));
  assert!(h.cx.debug_bounds("whole-file-labels.rs").is_none());
  assert!(h.cx.debug_bounds("deleted-file-placeholder").is_none());
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "Removed line 1 of labels.rs"
  ));
}

#[gpui::test]
fn a_file_whose_lines_all_moved_opens_to_its_lines(cx: &mut TestAppContext) {
  use gpui_testing_library::{by, prelude::*};
  let (mut h, _) = workspace_harness(cx, merges_host(), changes_route());
  let screen = h.rendered();
  let chevron = screen.get_by_role(by::role(gpui::Role::Button).name("Expand labels.rs"));
  screen.user().click(&chevron);
  h.cx.run_until_parked();
  // Its lines, as they were, not a row saying where they went.
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Removed line 1 of labels.rs"
  ));
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "5 lines merged into filters.rs lines 21 to 25"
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

/// `all.rs` splits into two files and deletes a block that went nowhere.
fn split_with_deletion_host() -> FakeHost {
  let mut host = code_host();
  let mut all = body("alpha", 4, '-');
  all.extend(body("gone", 4, '-'));
  all.extend(body("beta", 4, '-'));
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "all.rs", "status": "D", "previous_path": null, "changed_line_count": 12, "diff_deferred": false},
      {"path": "a.rs", "status": "A", "previous_path": null, "changed_line_count": 4, "diff_deferred": false},
      {"path": "b.rs", "status": "A", "previous_path": null, "changed_line_count": 4, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "all.rs", "hunks": [{"id": "h", "header": "@@ -1,12 +0,0 @@", "lines": all, "patch": ""}]},
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -0,0 +1,4 @@", "lines": body("alpha", 4, '+'), "patch": ""}]},
      {"path": "b.rs", "hunks": [{"id": "h", "header": "@@ -0,0 +1,4 @@", "lines": body("beta", 4, '+'), "patch": ""}]}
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
fn a_split_file_that_also_deleted_lines_shows_the_deletion(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, split_with_deletion_host(), changes_route());
  assert!(shows(&mut h, gpui::Role::Button, "Split into 2 files"));
  // The block that went nowhere is a real deletion: it stays in view.
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Removed line 5 of all.rs"
  ));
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

/// Opens the block `filters.rs` took from `github.rs` unchanged.
fn open_moved_block(h: &mut Harness) {
  click(
    h,
    gpui::Role::Button,
    "4 lines moved unchanged from github.rs lines 10 to 13",
    false,
  );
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
  assert!(!shows(&mut h, gpui::Role::Region, "Block history"));
  open_moved_block(&mut h);
  click(
    &mut h,
    gpui::Role::Button,
    "Line 3 of filters.rs, moved from github.rs line 10",
    false,
  );
  assert!(shows(&mut h, gpui::Role::Region, "Block history"));
  assert!(shows(&mut h, gpui::Role::Status, "Step 2 of 2"));
  click(
    &mut h,
    gpui::Role::Button,
    "Step 1 of 2: Move matches() into filters, moved",
    false,
  );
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
fn the_comparison_arrow_moves_between_earlier_steps(cx: &mut TestAppContext) {
  use gpui_testing_library::{by, prelude::*};
  let mut host = moves_host(true);
  host.line_history = Some(history_fixture());
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  open_moved_block(&mut h);
  click(
    &mut h,
    gpui::Role::Button,
    "Line 3 of filters.rs, moved from github.rs line 10",
    false,
  );
  let previous = "Compare with #1 Move matches() into filters";
  let base = "Compare with the code before the stack";
  // The arrow runs from the step before to the one shown.
  assert!(shows(&mut h, gpui::Role::Slider, previous));
  // Only earlier steps can be compared with.
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "Compare with #2 Working copy"
  ));
  click(&mut h, gpui::Role::Button, base, false);
  assert!(shows(&mut h, gpui::Role::Slider, base));
  // Its tail drags back along the steps.
  let screen = h.rendered();
  let tail = screen.get_by_role(by::role(gpui::Role::Slider).name(base));
  let to = screen.get_by_role(by::role(gpui::Role::Button).name(previous));
  screen.user().drag_and_drop(&tail, &to);
  h.cx.run_until_parked();
  assert!(shows(&mut h, gpui::Role::Slider, previous));
}

#[gpui::test]
fn picking_a_file_header_opens_the_file_history(cx: &mut TestAppContext) {
  let mut host = moves_host(true);
  host.line_history = Some(history_fixture());
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(!shows(&mut h, gpui::Role::Region, "Block history"));
  click(&mut h, gpui::Role::Heading, "filters.rs", false);
  assert!(shows(&mut h, gpui::Role::Region, "Block history"));
  let whole = format!("line history filters.rs:1-{}", u32::MAX);
  assert!(host.calls().contains(&whole), "{:?}", host.calls());
}

#[gpui::test]
fn no_file_history_with_the_preview_off(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, moves_host(false), changes_route());
  click(&mut h, gpui::Role::Heading, "filters.rs", false);
  assert!(!shows(&mut h, gpui::Role::Region, "Block history"));
}

#[gpui::test]
fn the_moved_to_link_picks_the_destination_lines(cx: &mut TestAppContext) {
  let mut host = moves_host(true);
  host.line_history = Some(history_fixture());
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  click(
    &mut h,
    gpui::Role::Link,
    "Pick filters.rs lines 3 to 6",
    false,
  );
  assert!(shows(&mut h, gpui::Role::Region, "Block history"));
  assert!(
    host
      .calls()
      .contains(&"line history filters.rs:3-6".to_string()),
    "{:?}",
    host.calls()
  );
}

#[gpui::test]
fn the_close_button_closes_the_history(cx: &mut TestAppContext) {
  let mut host = moves_host(true);
  host.line_history = Some(history_fixture());
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  open_moved_block(&mut h);
  click(
    &mut h,
    gpui::Role::Button,
    "Line 3 of filters.rs, moved from github.rs line 10",
    false,
  );
  assert!(shows(&mut h, gpui::Role::Region, "Block history"));
  click(&mut h, gpui::Role::Button, "Close block history", false);
  assert!(!shows(&mut h, gpui::Role::Region, "Block history"));
}

#[gpui::test]
fn no_history_panel_with_the_preview_off(cx: &mut TestAppContext) {
  let mut host = moves_host(false);
  host.line_history = Some(history_fixture());
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  click(&mut h, gpui::Role::Button, "Line 3 of filters.rs", false);
  assert!(!shows(&mut h, gpui::Role::Region, "Block history"));
}
