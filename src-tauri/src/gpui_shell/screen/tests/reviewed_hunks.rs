//! Hunks marked reviewed fold away, behind the `moveAwareDiff` preview.

use gpui::TestAppContext;
use gpui_testing_library::by;

use super::*;
use crate::core::review_decisions::{Decision, Fragment};

fn hunks() -> serde_json::Value {
  serde_json::json!([
    {"id": "a", "header": "@@ -1,3 +1,3 @@", "lines": [" fn a() {", "-  old_a();", "+  new_a();", " }"], "patch": ""},
    {"id": "b", "header": "@@ -9,3 +9,3 @@", "lines": [" fn b() {", "-  old_b();", "+  new_b();", " }"], "patch": ""}
  ])
}

/// `app.rs` changes in two places; `reviewed` holds the decisions kept.
fn reviewed_host(on: bool, reviewed: Vec<Decision>) -> FakeHost {
  let mut host = code_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "app.rs", "status": "M", "previous_path": null, "changed_line_count": 4, "diff_deferred": false}
    ],
    "hunks_by_file": [{"path": "app.rs", "hunks": hunks()}],
    "too_large_to_render": false
  }))
  .ok();
  host.settings.lock().unwrap().insert(
    crate::core::feature_preview::PreviewFeature::MoveAwareDiff.setting_key(),
    Some(on.to_string()),
  );
  *host.reviewed.lock().unwrap() = reviewed;
  host
}

fn decision(lines: &[&str]) -> Decision {
  let hunk: crate::jj::JjDiffHunk = serde_json::from_value(serde_json::json!(
    {"id": "x", "header": "@@ -1 +1 @@", "lines": lines, "patch": ""}
  ))
  .unwrap();
  Decision {
    fragment: Fragment::of("app.rs", &hunk).unwrap(),
    comparison: String::new(),
    decided_at: 1,
  }
}

fn shows(h: &mut Harness, role: gpui::Role, name: &str) -> bool {
  h.rendered()
    .query_by_role(by::role(role).name(name))
    .is_some()
}

fn click(h: &mut Harness, name: &str) {
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(gpui::Role::Button).name(name)));
  h.cx.run_until_parked();
}

#[gpui::test]
fn marking_a_hunk_folds_it_and_undo_brings_it_back(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, reviewed_host(true, vec![]), changes_route());
  click(&mut h, "Mark reviewed: app.rs change 1");
  assert!(host.calls().contains(&"mark reviewed app.rs".to_string()));
  assert!(shows(
    &mut h,
    gpui::Role::Group,
    "Reviewed: app.rs change 1, 2 lines"
  ));
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "Mark reviewed: app.rs change 1"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Mark reviewed: app.rs change 2"
  ));
  click(&mut h, "Undo review: app.rs change 1");
  assert!(host.calls().contains(&"undo reviewed app.rs".to_string()));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Mark reviewed: app.rs change 1"
  ));
}

#[gpui::test]
fn hunks_reviewed_earlier_stay_folded_and_edited_ones_reopen(cx: &mut TestAppContext) {
  let kept = vec![
    decision(&[" fn a() {", "-  old_a();", "+  new_a();", " }"]),
    // Reviewed before the agent rewrote the line.
    decision(&[" fn b() {", "-  old_b();", "+  draft_b();", " }"]),
  ];
  let (mut h, _) = workspace_harness(cx, reviewed_host(true, kept), changes_route());
  assert!(shows(
    &mut h,
    gpui::Role::Group,
    "Reviewed: app.rs change 1, 2 lines"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Status,
    "Changed since review: app.rs change 2"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Mark reviewed: app.rs change 2"
  ));
}

#[gpui::test]
fn a_failed_save_keeps_the_hunk_pending_with_a_retry(cx: &mut TestAppContext) {
  let mut host = reviewed_host(true, vec![]);
  host.fail_review = true;
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  click(&mut h, "Mark reviewed: app.rs change 1");
  assert!(!shows(
    &mut h,
    gpui::Role::Group,
    "Reviewed: app.rs change 1, 2 lines"
  ));
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Retry marking reviewed: app.rs change 1"
  ));
}

#[gpui::test]
fn no_review_marks_with_the_preview_off(cx: &mut TestAppContext) {
  let kept = vec![decision(&[" fn a() {", "-  old_a();", "+  new_a();", " }"])];
  let (mut h, _) = workspace_harness(cx, reviewed_host(false, kept), changes_route());
  assert!(!shows(
    &mut h,
    gpui::Role::Button,
    "Mark reviewed: app.rs change 1"
  ));
  assert!(!shows(
    &mut h,
    gpui::Role::Group,
    "Reviewed: app.rs change 1, 2 lines"
  ));
}

#[gpui::test]
fn marking_a_hunk_reads_no_lines_above_it(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, reviewed_host(true, vec![]), changes_route());
  // Change 2's header also opens the lines above it; the button must not.
  click(&mut h, "Mark reviewed: app.rs change 2");
  click(&mut h, "Undo review: app.rs change 2");
  assert!(shows(
    &mut h,
    gpui::Role::Button,
    "Mark reviewed: app.rs change 2"
  ));
  assert!(shows(&mut h, gpui::Role::Button, "Show more lines"));
}
