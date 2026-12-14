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
}
