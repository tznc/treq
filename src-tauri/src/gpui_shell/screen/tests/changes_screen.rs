use gpui::{Modifiers, MouseButton, TestAppContext};

use super::*;

#[gpui::test]
fn changes_tab_lists_files_and_their_diffs(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  for (role, name) in [
    (gpui::Role::Group, "Changes"),
    (gpui::Role::Button, "a.rs"),
    (gpui::Role::Button, "b.rs"),
    (gpui::Role::Group, "a.rs"),
    (gpui::Role::Group, "b.rs"),
    (gpui::Role::Button, "Commit"),
  ] {
    assert!(h.shows(role, name), "{name}");
  }
  assert!(!h.shows(gpui::Role::Group, "Code"));
  assert!(host.calls().contains(&"read workspace diff 7".to_string()));
  assert!(
    host.calls().iter().any(|c| c.starts_with("read hunks")),
    "{:?}",
    host.calls()
  );
}

fn changes_host_with_generated() -> FakeHost {
  let mut host = changes_host();
  host.gitattributes = "gen/** linguist-generated\n".into();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 2, "diff_deferred": false},
      {"path": "Cargo.lock", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false},
      {"path": "gen/api.ts", "status": "A", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -1,2 +1,3 @@", "lines": [" a", "+b", "+c"], "patch": ""}]},
      {"path": "Cargo.lock", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-x", "+y"], "patch": ""}]},
      {"path": "gen/api.ts", "hunks": [{"id": "h", "header": "@@ -0,0 +1,1 @@", "lines": ["+z"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host
}

#[gpui::test]
fn changes_tab_waits_to_read_generated_diffs(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host_with_generated(), changes_route());
  assert!(h.shows(gpui::Role::Group, "Cargo.lock"));
  assert!(offers_load_diff(&mut h, "Cargo.lock"));
  assert!(offers_load_diff(&mut h, "gen/api.ts"));
  assert!(!offers_load_diff(&mut h, "a.rs"));
  let reads: Vec<String> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("read hunks"))
    .collect();
  assert_eq!(reads, vec!["read hunks [\"a.rs\"]".to_string()]);
}

#[gpui::test]
fn changes_tab_loads_a_generated_diff_on_request(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host_with_generated(), changes_route());
  h.click("load-generated-Cargo.lock");
  h.cx.run_until_parked();
  assert!(host
    .calls()
    .contains(&"read hunks [\"Cargo.lock\"]".to_string()));
  assert!(
    !offers_load_diff(&mut h, "Cargo.lock"),
    "the diff shows instead"
  );
  assert!(offers_load_diff(&mut h, "gen/api.ts"));
}

/// Whether the banner says files changed under the review.
fn shows_stale_banner(h: &mut Harness) -> bool {
  h.rendered()
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Status).name(
      gpui_testing_library::TextMatch::regex(" changed since you started reviewing$"),
    ))
    .is_some()
}

/// Whether a group of comments named like `group` holds a comment.
fn has_comment(h: &mut Harness, group: &str) -> bool {
  use gpui_testing_library::by;
  let screen = h.rendered();
  screen
    .query_all_by_role(
      by::role(gpui::Role::Group).name(gpui_testing_library::TextMatch::regex(group)),
    )
    .iter()
    .any(|g| {
      gpui_testing_library::within(g)
        .query_by_role(by::role(gpui::Role::Button).name("Edit comment"))
        .is_some()
    })
}

/// Whether a button named `name` is drawn, shown or waiting for hover.
fn shows_hidden(h: &mut Harness, name: &str) -> bool {
  h.rendered()
    .query_by_role(
      gpui_testing_library::by::role(gpui::Role::Button)
        .name(name)
        .hidden(true),
    )
    .is_some()
}

/// Whether `path`'s card offers "Load diff" for its deferred diff.
fn offers_load_diff(h: &mut Harness, path: &str) -> bool {
  use gpui_testing_library::by;
  let screen = h.rendered();
  screen
    .query_all_by_role(by::role(gpui::Role::Group).name(path))
    .iter()
    .any(|card| {
      gpui_testing_library::within(card)
        .query_by_role(by::role(gpui::Role::Button).name("Load diff"))
        .is_some()
    })
}

/// Clicks the filter button and `item` in its menu.
fn filter(h: &mut Harness, item: &str) {
  h.click("changes-filter");
  h.pick(item);
}

#[gpui::test]
fn changes_tab_hides_generated_files_from_the_list_and_diff(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_with_generated(), changes_route());
  filter(&mut h, "Generated files");
  assert!(h.shows(gpui::Role::Button, "a.rs"));
  assert!(h.shows(gpui::Role::Group, "a.rs"));
  for (role, hidden) in [
    (gpui::Role::Button, "Cargo.lock"),
    (gpui::Role::Group, "Cargo.lock"),
    (gpui::Role::Button, "gen/api.ts"),
  ] {
    assert!(!h.shows(role, hidden), "{hidden}");
  }
  filter(&mut h, "Generated files");
  assert!(h.shows(gpui::Role::Button, "Cargo.lock"));
  assert!(h.shows(gpui::Role::Group, "gen/api.ts"));
}

#[gpui::test]
fn changes_tab_keeps_a_selected_generated_file_listed(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_with_generated(), changes_route());
  h.click("file-row-Cargo.lock");
  h.click("stage-Cargo.lock");
  filter(&mut h, "Generated files");
  assert!(shows_hidden(&mut h, "Unstage Cargo.lock"));
  assert!(!h.shows(gpui::Role::Button, "gen/api.ts"));
}

#[gpui::test]
fn changes_tab_offers_the_filter_only_with_something_to_filter(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  assert!(h.shows(gpui::Role::Button, "a.rs"));
  assert!(!h.shows(gpui::Role::Button, "Filter changes"));
}

fn committed_route(show: bool) -> ScreenSnapshot {
  let mut route = route_json(Some(7), "main");
  route["code"] = true.into();
  route["tab"] = "changes".into();
  route["showCommitted"] = show.into();
  serde_json::from_value(route).expect("changes route")
}

fn changes_host_with_committed() -> FakeHost {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [
      {"path": "c.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "uncommitted_files": [
      {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-a", "+b"], "patch": ""}]},
      {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-c", "+d"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host
}

#[gpui::test]
fn changes_tab_hides_the_committed_group_from_its_checkbox(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_with_committed(), committed_route(true));
  assert!(h.shows(gpui::Role::Button, "Collapse Committed"));
  assert!(h.shows(gpui::Role::Group, "c.rs"));
  assert!(
    !h.shows(gpui::Role::Button, "Filter changes"),
    "no filter button for committed"
  );
  h.click("committed-hide");
  assert_eq!(
    fields(&h, "changes.showCommitted"),
    vec![serde_json::json!(false)]
  );
}

#[gpui::test]
fn changes_tab_hides_the_committed_group_when_filtered_out(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_with_committed(), committed_route(false));
  assert!(h.shows(gpui::Role::Button, "a.rs"));
  assert!(!h.shows(gpui::Role::Button, "Filter changes"));
  assert!(
    h.shows(gpui::Role::Button, "Expand Committed"),
    "the header stays to unhide"
  );
  assert!(!h.shows(gpui::Role::Button, "c.rs"));
  assert!(!h.shows(gpui::Role::Group, "c.rs"));
}

#[gpui::test]
fn changes_tab_lists_the_home_branch_commits(cx: &mut TestAppContext) {
  let mut route = route_json(None, "main");
  route["code"] = true.into();
  route["tab"] = "changes".into();
  route["showCommitted"] = true.into();
  let route = serde_json::from_value(route).expect("home changes route");
  let (mut h, host) = workspace_harness(cx, changes_host_with_committed(), route);
  assert!(h.shows(gpui::Role::Button, "a.rs"));
  assert!(h.shows(gpui::Role::Group, "c.rs"));
  assert!(host.calls().contains(&"read home diff".to_string()));
}

/// `a.rs` is committed and dirty: its branch diff's first hunk is
/// committed, its second the working copy's.
fn changes_host_partly_committed() -> FakeHost {
  let mut host = changes_host();
  let hunk = |header: &str, lines: &[&str]| serde_json::json!({"id": "h", "header": header, "lines": lines, "patch": ""});
  let dirty = hunk("@@ -40,3 +41,4 @@", &[" e", "+f", " g", " h"]);
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 2, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "a.rs", "hunks": [hunk("@@ -8,3 +8,4 @@", &[" a", "+b", " c", " d"]), dirty]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  let dirty = hunk("@@ -41,3 +41,4 @@", &[" e", "+f", " g", " h"]);
  host.working_hunks = Mutex::new(
    serde_json::from_value(serde_json::json!([
      {"path": "a.rs", "hunks": [dirty]}
    ]))
    .expect("working-copy hunks"),
  );
  host
}

/// Whether hunk `h` of `path` is labelled committed.
fn labels_committed(h: &mut Harness, path: &str, hunk: usize) -> bool {
  h.cx.run_until_parked();
  h.cx
    .debug_bounds(super::changes_large::leak(format!(
      "committed-hunk-{path}-{hunk}"
    )))
    .is_some()
}

#[gpui::test]
fn changes_tab_labels_the_hunks_already_committed(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_partly_committed(), committed_route(true));
  assert!(h.shows(gpui::Role::Group, "a.rs"));
  assert!(labels_committed(&mut h, "a.rs", 0));
  assert!(!labels_committed(&mut h, "a.rs", 1));
}

/// Whether hunk `h` of `path` draws its lines.
fn shows_hunk_lines(h: &mut Harness, path: &str, hunk: usize) -> bool {
  h.cx.run_until_parked();
  h.cx
    .debug_bounds(super::changes_large::leak(format!(
      "line-new-{path}-{hunk}-1"
    )))
    .is_some()
}

/// Whether line `l` of hunk `h` of `path` is drawn.
fn draws_line(h: &mut Harness, path: &str, hunk: usize, l: usize) -> bool {
  h.rendered()
    .query_by_element_id(gpui::SharedString::from(format!(
      "diff-line-{path}-{hunk}-{l}"
    )))
    .is_some()
}

/// With Committed hidden, a committed and dirty file shows the working
/// copy's diff: its committed hunk is gone, its new one alone remains.
#[gpui::test]
fn changes_tab_drops_committed_hunks_while_committed_is_hidden(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_partly_committed(), committed_route(false));
  assert!(draws_line(&mut h, "a.rs", 0, 1));
  assert!(!draws_line(&mut h, "a.rs", 1, 1));
}

/// `a.rs` committed on the branch and dirty again, its new line `x` next to
/// the committed `b`: the branch diff joins them in one hunk.
fn changes_host_mixed_hunk() -> FakeHost {
  let mut host = changes_host();
  let change = serde_json::json!(
    {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
  );
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [change],
    "uncommitted_files": [change],
    "hunks_by_file": [{"path": "a.rs", "hunks": [
      {"id": "h", "header": "@@ -8,3 +8,5 @@", "lines": [" a", "+b", "+x", " c", " d"], "patch": ""}
    ]}],
    "too_large_to_render": false
  }))
  .ok();
  host.working_hunks = serde_json::from_value(serde_json::json!([{"path": "a.rs", "hunks": [
    {"id": "h", "header": "@@ -9,2 +9,3 @@", "lines": [" b", "+x", " c"], "patch": ""}
  ]}]))
  .expect("working-copy hunks");
  host
}

/// Hiding Committed from its checkbox leaves a dirty file's new changes
/// alone: a hunk mixing committed and new lines shows only the new ones.
#[gpui::test]
fn changes_tab_shows_only_new_changes_when_committed_is_hidden(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(cx, changes_host_mixed_hunk(), committed_route(true));
  // The branch hunk draws five lines, the working copy's three.
  assert!(draws_line(&mut h, "a.rs", 0, 4));
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(gpui::Role::CheckBox).name("Hide")));
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.show_committed = Some(false);
    }
  });
  h.cx.run_until_parked();
  assert!(!draws_line(&mut h, "a.rs", 0, 4));
  assert!(draws_line(&mut h, "a.rs", 0, 2));
}

#[gpui::test]
fn changes_tab_opens_committed_hunks_while_committed_shows(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_partly_committed(), committed_route(true));
  assert!(shows_hunk_lines(&mut h, "a.rs", 0));
}

fn changes_host_committed_only() -> FakeHost {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [
      {"path": "c.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "uncommitted_files": [],
    "hunks_by_file": [
      {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-c", "+d"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host
}

/// Where `selector` is drawn, from the top.
fn top_of(h: &mut Harness, selector: &'static str) -> gpui::Pixels {
  h.cx.run_until_parked();
  h.cx
    .debug_bounds(selector)
    .unwrap_or_else(|| panic!("{selector} not drawn"))
    .origin
    .y
}

/// With nothing uncommitted there is nothing to commit: no commit box, and
/// the Changes group holds the "No changes" placeholder, above the
/// Committed group whether its files are shown or hidden.
#[gpui::test]
fn changes_tab_offers_no_commit_box_with_nothing_to_commit(cx: &mut TestAppContext) {
  for show in [true, false] {
    let (mut h, _) = workspace_harness(cx, changes_host_committed_only(), committed_route(show));
    let toggle = if show {
      "Collapse Committed"
    } else {
      "Expand Committed"
    };
    assert!(h.shows(gpui::Role::Button, toggle), "show: {show}");
    assert!(!h.shows(gpui::Role::Button, "Commit"), "show: {show}");
    assert!(
      !h.shows(gpui::Role::MultilineTextInput, "Message"),
      "show: {show}"
    );
    assert!(
      h.shows(gpui::Role::Button, "Collapse Changes"),
      "show: {show}"
    );
    assert!(h.shows(gpui::Role::Status, "No changes"), "show: {show}");
    assert!(
      !h.shows(gpui::Role::Status, "Nothing to commit"),
      "show: {show}"
    );
    let header = top_of(&mut h, "changes-section-toggle");
    let empty = top_of(&mut h, "changes-empty");
    let committed = top_of(&mut h, "committed-section-toggle");
    assert!(header < empty, "placeholder under the Changes header");
    assert!(empty < committed, "the Committed group follows");
  }
}

/// Collapsing the empty Changes group folds its placeholder away.
#[gpui::test]
fn changes_tab_collapses_the_empty_changes_group(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_committed_only(), committed_route(true));
  h.click("changes-section-toggle");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Button, "Expand Changes"));
  assert!(!h.shows(gpui::Role::Status, "No changes"));
  assert!(h.shows(gpui::Role::Button, "Collapse Committed"));
}

/// A workspace with nothing changed or committed still shows the Changes
/// group, holding the placeholder.
#[gpui::test]
fn changes_tab_holds_the_placeholder_in_the_changes_group_with_no_changes(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [],
    "hunks_by_file": [],
    "too_large_to_render": false
  }))
  .ok();
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Button, "Collapse Changes"));
  assert!(h.shows(gpui::Role::Status, "No changes"));
  let header = top_of(&mut h, "changes-section-toggle");
  let empty = top_of(&mut h, "changes-empty");
  assert!(header < empty, "placeholder under the Changes header");
}

/// With only conflicts left, the Changes group between Conflicts and
/// Committed holds the placeholder.
#[gpui::test]
fn changes_tab_holds_the_placeholder_between_conflicts_and_committed(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [
      {"path": "c.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "uncommitted_files": [],
    "conflicted_files": ["c.rs"],
    "hunks_by_file": [
      {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-c", "+d"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  let (mut h, _) = workspace_harness(cx, host, committed_route(true));
  assert!(!h.shows(gpui::Role::Status, "Nothing to commit"));
  assert!(h.shows(gpui::Role::Status, "No changes"));
  let conflicts = top_of(&mut h, "conflicts-section-toggle");
  let header = top_of(&mut h, "changes-section-toggle");
  let empty = top_of(&mut h, "changes-empty");
  let committed = top_of(&mut h, "committed-section-toggle");
  assert!(conflicts < header, "Conflicts above Changes");
  assert!(header < empty, "placeholder under the Changes header");
  assert!(empty < committed, "the Committed group follows");
}

/// The commit box sits in the Changes group: under its header, above its
/// files.
#[gpui::test]
fn changes_tab_draws_the_commit_box_inside_the_changes_group(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_with_committed(), committed_route(true));
  assert!(!h.shows(gpui::Role::Status, "Nothing to commit"));
  let mut top = |s: &'static str| {
    h.cx.run_until_parked();
    h.cx
      .debug_bounds(s)
      .unwrap_or_else(|| panic!("{s} not drawn"))
      .origin
      .y
  };
  let header = top("changes-section-toggle");
  let message = top("commit-message");
  let file = top("file-row-a.rs");
  let committed = top("committed-section-toggle");
  assert!(header < message, "header above the commit box");
  assert!(message < file, "commit box above the group's files");
  assert!(file < committed, "the Committed group follows");
}

#[gpui::test]
fn changes_tab_asks_for_a_commit_message(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("commit-message");
  h.cx.simulate_keystrokes("secondary-enter");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Alert, "Enter a commit message."));
  assert!(!host.writes().iter().any(|w| w.starts_with("commit")));
}

#[gpui::test]
fn changes_tab_commits_the_working_copy(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("commit-message");
  h.cx.simulate_input("Fix");
  h.click("commit-button");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .contains(&"commit Some(7) \"Fix\"".to_string()),
    "{:?}",
    host.writes()
  );
}

/// "Commit and push" hands the push to the header, so its Sync spins.
#[gpui::test]
fn changes_tab_commit_and_push_pushes_from_the_header(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("commit-message");
  h.cx.simulate_input("Fix");
  h.click("commit-options");
  h.pick("Commit and push");
  let writes = host.writes();
  let commit = writes.iter().position(|w| w == "commit Some(7) \"Fix\"");
  let push = writes.iter().position(|w| w == "push Some(7)");
  assert!(commit.is_some() && commit < push, "{writes:?}");
}

/// A long name and path truncate before the row's action buttons.
#[gpui::test]
fn changes_tab_keeps_file_actions_inside_a_long_row(cx: &mut TestAppContext) {
  let path = "src/some/deeply/nested/directory/tree/a_really_long_file_name_for_testing.rs";
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": path, "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": path, "hunks": [{"id": "h", "header": "@@ -1,1 +1,1 @@", "lines": ["+a"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
  h.click(leak(format!("file-row-{path}")));
  h.cx.run_until_parked();
  let row = h
    .cx
    .debug_bounds(leak(format!("file-row-{path}")))
    .expect("row");
  for action in ["discard", "stage"] {
    let b = h
      .cx
      .debug_bounds(leak(format!("{action}-{path}")))
      .unwrap_or_else(|| panic!("{action} not drawn"));
    assert!(
      b.right() <= row.right(),
      "{action} {b:?} past the row {row:?}"
    );
  }
}

/// An unselected row draws its discard and stage buttons too, shown on hover.
#[gpui::test]
fn changes_tab_offers_file_actions_on_unselected_rows(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-row-a.rs");
  h.cx.run_until_parked();
  for name in ["Discard changes to b.rs", "Stage b.rs"] {
    assert!(shows_hidden(&mut h, name), "{name}");
  }
}

/// Unhiding Committed during a review reads the committed diffs it hid,
/// though the working copy did not change.
#[gpui::test]
fn unhiding_committed_in_a_review_shows_the_committed_diffs(cx: &mut TestAppContext) {
  let mut host = changes_host_with_committed();
  if let Some(working) = host.working.as_mut() {
    working.working_copy_token = Some("t1".into());
  }
  let (mut h, _) = workspace_harness(cx, host, committed_route(false));
  comment_line(&mut h, "Why?");
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.show_committed = Some(true);
    }
  });
  h.cx.run_until_parked();
  let screen = h.rendered();
  assert!(
    screen
      .query_by_element_id(gpui::SharedString::from("diff-line-c.rs-0-0"))
      .is_some(),
    "c.rs is still loading"
  );
}

/// An uncommitted row's status letter lines up with a committed row's.
#[gpui::test]
fn changes_tab_aligns_status_letters_across_lists(cx: &mut TestAppContext) {
  use gpui_testing_library::by;
  let (mut h, _) = workspace_harness(cx, changes_host_with_committed(), committed_route(true));
  let screen = h.rendered();
  let right = |key: &str| {
    let id = gpui::ElementId::Name(format!("status-{key}").into());
    screen
      .query_all_by_element_id(by::element_id(id))
      .first()
      .unwrap_or_else(|| panic!("{key} not drawn"))
      .snapshot()
      .bounds()
      .right()
  };
  assert_eq!(right("Changes-a.rs"), right("committed-c.rs"));
}

/// Whether the file row named `name` is drawn selected.
fn row_selected(h: &mut Harness, name: &str) -> bool {
  h.rendered()
    .query_by_role(
      gpui_testing_library::by::role(gpui::Role::Button)
        .name(name)
        .selected(true),
    )
    .is_some()
}

/// A click outside the file list drops the row's highlight; its actions wait
/// for hover again.
#[gpui::test]
fn changes_tab_hides_row_actions_after_a_click_away(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-row-a.rs");
  assert!(row_selected(&mut h, "a.rs"));
  assert!(h.shows(gpui::Role::Button, "Stage a.rs"));
  h.click("file-card-a.rs");
  assert!(!row_selected(&mut h, "a.rs"));
  assert!(!h.shows(gpui::Role::Button, "Stage a.rs"));
  assert!(shows_hidden(&mut h, "Stage a.rs"), "still offered on hover");
}

/// Whether the status letter `key` (`<list>-<path>`) shows.
fn shows_letter(h: &mut Harness, key: &str) -> bool {
  let id = gpui::ElementId::Name(format!("status-{key}").into());
  h.rendered()
    .query_all_by_element_id(gpui_testing_library::by::element_id(id))
    .iter()
    .any(|n| n.is_visible())
}

/// A hovered row shows its buttons in place of its status letter.
#[gpui::test]
fn changes_tab_hides_the_status_letter_on_a_hovered_row(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  assert!(shows_letter(&mut h, "Changes-b.rs"));
  h.hover("file-row-b.rs");
  assert!(!shows_letter(&mut h, "Changes-b.rs"));
  assert!(h.shows(gpui::Role::Button, "Stage b.rs"));
  assert!(
    shows_letter(&mut h, "Changes-a.rs"),
    "other rows keep theirs"
  );
}

/// A clicked row keeps its buttons in the letter's place off hover, until a
/// click away.
#[gpui::test]
fn changes_tab_hides_the_status_letter_on_a_clicked_row(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-row-a.rs");
  h.hover("file-card-b.rs");
  assert!(!shows_letter(&mut h, "Changes-a.rs"));
  assert!(h.shows(gpui::Role::Button, "Stage a.rs"));
  h.click("file-card-b.rs");
  assert!(shows_letter(&mut h, "Changes-a.rs"));
}

/// The click that drops the row's highlight still reaches the diff control.
#[gpui::test]
fn changes_tab_click_away_reaches_the_diff_control(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-row-a.rs");
  h.click("viewed-a.rs");
  h.cx.run_until_parked();
  assert!(!row_selected(&mut h, "a.rs"));
  assert!(
    host
      .writes()
      .iter()
      .any(|w| w.starts_with("mark viewed a.rs ")),
    "{:?}",
    host.writes()
  );
}

#[gpui::test]
fn changes_tab_commits_only_staged_files(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-row-a.rs");
  h.click("stage-a.rs");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Button, "Unstage a.rs"));
  h.click("commit-message");
  h.cx.simulate_input("Part");
  h.click("commit-button");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .contains(&"split \"Part\" [\"a.rs\"]".to_string()),
    "{:?}",
    host.writes()
  );
}

#[gpui::test]
fn changes_tab_marks_files_viewed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("viewed-a.rs");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .iter()
      .any(|w| w.starts_with("mark viewed a.rs ")),
    "{:?}",
    host.writes()
  );
  h.click("viewed-a.rs");
  h.cx.run_until_parked();
  assert!(host.writes().contains(&"unmark viewed a.rs".to_string()));
}

/// Viewed marks are kept, so reopening the tab (or the app) shows them
/// again, except on a file whose diff changed since.
#[gpui::test]
fn reopening_the_tab_restores_viewed_files(cx: &mut TestAppContext) {
  let mut host = changes_host();
  let hunks = host.working.as_ref().expect("working").hunks_by_file[0]
    .hunks
    .clone();
  host.viewed = vec![
    (
      "a.rs".into(),
      crate::gpui_shell::screen::changes_data::hunks_hash(&hunks),
    ),
    ("b.rs".into(), "stale".into()),
  ];
  if let Some(diff) = host.working.as_mut() {
    let mut b = diff.uncommitted_files[0].clone();
    b.path = "b.rs".into();
    diff.uncommitted_files.push(b);
    let mut b = diff.hunks_by_file[0].clone();
    b.path = "b.rs".into();
    diff.hunks_by_file.push(b);
  }
  let (h, host) = workspace_harness(cx, host, changes_route());
  h.cx.run_until_parked();
  let viewed = h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    let changes = workspace.changes().expect("changes").read(cx);
    let mut viewed: Vec<String> = changes.viewed.keys().cloned().collect();
    viewed.sort();
    viewed
  });
  assert_eq!(viewed, vec!["a.rs".to_string()], "{:?}", host.writes());
  assert!(
    host.writes().contains(&"unmark viewed b.rs".to_string()),
    "{:?}",
    host.writes()
  );
}

/// A file both committed and dirty is marked viewed at its working-copy
/// diff, and stays viewed when Committed shows its branch diff instead.
#[gpui::test]
fn a_viewed_file_stays_viewed_when_committed_is_shown(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host_partly_committed(), changes_route());
  h.click("viewed-a.rs");
  h.cx.run_until_parked();
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.show_committed = Some(true);
    }
  });
  h.cx.run_until_parked();
  let viewed = h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    let changes = workspace.changes().expect("changes").read(cx);
    changes.viewed.contains_key("a.rs")
  });
  assert!(viewed, "{:?}", host.writes());
  assert!(!host.writes().contains(&"unmark viewed a.rs".to_string()));
}

#[gpui::test]
fn a_viewed_committed_file_stays_viewed_across_reloads(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.working = host.working.map(|mut diff| {
    let committed: crate::jj::JjRevisionDiff = serde_json::from_value(serde_json::json!({
      "committed_files": [
        {"path": "c.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
      ],
      "hunks_by_file": [
        {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-x", "+y"], "patch": ""}]}
      ],
      "too_large_to_render": false
    }))
    .expect("committed diff");
    diff.committed_files = committed.committed_files;
    diff.hunks_by_file.extend(committed.hunks_by_file);
    diff
  });
  let mut route = changes_route();
  if let View::Workspace(r) = &mut route.view {
    r.show_committed = Some(true);
  }
  let (mut h, host) = workspace_harness(cx, host, route);
  h.click("viewed-c.rs");
  h.cx.run_until_parked();
  edit_a_rs(&mut h, &host);
  let viewed = h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    let changes = workspace.changes().expect("changes").read(cx);
    changes.viewed.contains_key("c.rs")
  });
  assert!(viewed, "{:?}", host.writes());
  assert!(!host.writes().contains(&"unmark viewed c.rs".to_string()));
}

/// The committed card's "Show more lines" reads the working copy, which
/// a file with no uncommitted edits shares with the branch head.
#[gpui::test]
fn show_more_lines_expands_a_committed_file(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.working = host.working.map(|mut diff| {
    let committed: crate::jj::JjRevisionDiff = serde_json::from_value(serde_json::json!({
      "committed_files": [
        {"path": "c.rs", "status": "M", "previous_path": null, "changed_line_count": 2, "diff_deferred": false}
      ],
      "hunks_by_file": [
        {"path": "c.rs", "hunks": [
          {"id": "h0", "header": "@@ -1,4 +1,4 @@", "lines": ["-a", "+a", " b", " c", " d"], "patch": ""},
          {"id": "h1", "header": "@@ -30,4 +30,4 @@", "lines": [" a", " b", " c", "-d", "+d"], "patch": ""}
        ]}
      ],
      "too_large_to_render": false
    }))
    .expect("committed diff");
    diff.committed_files = committed.committed_files;
    diff.hunks_by_file.extend(committed.hunks_by_file);
    diff
  });
  let mut route = changes_route();
  if let View::Workspace(r) = &mut route.view {
    r.show_committed = Some(true);
  }
  let (mut h, host) = workspace_harness(cx, host, route);
  h.click("expand-after-c.rs-0");
  h.cx.run_until_parked();
  assert!(
    host.calls().contains(&"read lines c.rs 5..24".to_string()),
    "{:?}",
    host.calls()
  );
  let read = h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    let changes = workspace.changes().expect("changes").read(cx);
    changes
      .context
      .get(&("c.rs".to_string(), 0, super::changes::Dir::After))
      .cloned()
      .unwrap_or_default()
  });
  assert_eq!(read.first().map(String::as_str), Some("line 5"));
  assert_eq!(read.len(), 20);
}

fn committed_gap_host(second: &str) -> FakeHost {
  let mut host = changes_host();
  let second = second.to_string();
  host.working = host.working.map(|mut diff| {
    let committed: crate::jj::JjRevisionDiff = serde_json::from_value(serde_json::json!({
      "committed_files": [
        {"path": "c.rs", "status": "M", "previous_path": null, "changed_line_count": 2, "diff_deferred": false}
      ],
      "hunks_by_file": [
        {"path": "c.rs", "hunks": [
          {"id": "h0", "header": "@@ -1,4 +1,4 @@", "lines": ["-a", "+a", " b", " c", " d"], "patch": ""},
          {"id": "h1", "header": second, "lines": [" a", " b", " c", "-d", "+d"], "patch": ""}
        ]}
      ],
      "too_large_to_render": false
    }))
    .expect("committed diff");
    diff.committed_files = committed.committed_files;
    diff.hunks_by_file.extend(committed.hunks_by_file);
    diff
  });
  host
}

fn show_committed_route() -> ScreenSnapshot {
  let mut route = changes_route();
  if let View::Workspace(r) = &mut route.view {
    r.show_committed = Some(true);
  }
  route
}

/// A gap of at most [`EXPAND_ALL_MAX`] lines offers "Expand all", which
/// reads the whole gap in one click and closes it.
#[gpui::test]
fn expand_all_fills_a_small_gap_between_hunks(cx: &mut TestAppContext) {
  let host = committed_gap_host("@@ -30,4 +30,4 @@");
  let (mut h, host) = workspace_harness(cx, host, show_committed_route());
  h.click("expand-all-c.rs-0");
  h.cx.run_until_parked();
  assert!(
    host.calls().contains(&"read lines c.rs 5..29".to_string()),
    "{:?}",
    host.calls()
  );
  assert!(!h.shows(gpui::Role::Button, "Show more lines of c.rs from line 5"));
  assert!(!h.shows(
    gpui::Role::Button,
    "Expand all 25 lines of c.rs from line 5"
  ));
}

/// Above the first hunk the gap runs from line 1.
#[gpui::test]
fn expand_all_reads_from_the_start_of_the_file(cx: &mut TestAppContext) {
  let mut host = committed_gap_host("@@ -60,4 +60,4 @@");
  host.working = host.working.map(|mut diff| {
    for f in &mut diff.hunks_by_file {
      if f.path == "c.rs" {
        f.hunks.remove(0);
        f.hunks[0].header = "@@ -30,4 +30,4 @@".into();
      }
    }
    diff
  });
  let (mut h, host) = workspace_harness(cx, host, show_committed_route());
  h.click("expand-all-above-c.rs-0");
  h.cx.run_until_parked();
  assert!(
    host.calls().contains(&"read lines c.rs 1..29".to_string()),
    "{:?}",
    host.calls()
  );
  assert!(!h.shows(
    gpui::Role::Button,
    "Expand all 29 lines of c.rs from line 1"
  ));
}

/// Expanded lines number in the same columns as the hunk's own lines.
#[gpui::test]
fn expanded_line_numbers_align_with_the_hunk(cx: &mut TestAppContext) {
  let host = committed_gap_host("@@ -100,4 +100,4 @@");
  let (mut h, _) = workspace_harness(cx, host, show_committed_route());
  h.click("expand-after-c.rs-0");
  h.cx.run_until_parked();
  let hunk = h.cx.debug_bounds("line-new-c.rs-0-1").expect("hunk line");
  let context = h
    .cx
    .debug_bounds("context-new-c.rs-0-after-0")
    .expect("expanded line");
  assert_eq!(hunk.right(), context.right());
}

#[gpui::test]
fn a_large_gap_offers_only_twenty_line_steps(cx: &mut TestAppContext) {
  let host = committed_gap_host("@@ -100,4 +100,4 @@");
  let (mut h, _) = workspace_harness(cx, host, show_committed_route());
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Button, "Show more lines of c.rs from line 5"));
  assert!(h
    .rendered()
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Button).name(
      gpui_testing_library::TextMatch::regex("^Expand all .* of c.rs from line 5$")
    ))
    .is_none());
}

#[gpui::test]
fn changes_tab_discards_everything_once_confirmed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("discard-all-changes");
  assert!(h.shows(gpui::Role::Dialog, "Discard all changes?"));
  h.click("discard-all-dialog-confirm");
  h.cx.run_until_parked();
  let writes = host.writes();
  // Snapshotted first, so the toast can undo it.
  assert_eq!(
    writes[..2],
    [
      "snapshot /repo/.treq/workspaces/login".to_string(),
      "discard /repo/.treq/workspaces/login".to_string()
    ],
    "{writes:?}"
  );
  assert!(!h.shows(gpui::Role::Dialog, "Discard all changes?"));
}

/// Found by the fuzzer: the confirmation listens for Escape only while
/// focus is inside it, so opening it moves the focus there.
#[gpui::test]
fn escape_closes_the_discard_all_confirmation(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("discard-all-changes");
  assert!(h.shows(gpui::Role::Dialog, "Discard all changes?"));
  h.cx.simulate_keystrokes("escape");
  assert!(!h.shows(gpui::Role::Dialog, "Discard all changes?"));
  assert!(!host.writes().iter().any(|w| w.starts_with("discard")));
}

#[gpui::test]
fn changes_tab_reads_again_only_when_files_change(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  let reads = |host: &FakeHost| {
    host
      .calls()
      .iter()
      .filter(|c| c.starts_with("read workspace diff"))
      .count()
  };
  h.drawn("changes-diff-viewer");
  assert_eq!(reads(&host), 1);
  // React bumps this after each read the tab reports.
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.revision += 1;
    }
  });
  h.drawn("changes-diff-viewer");
  assert_eq!(reads(&host), 1);
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.changes_revision += 1;
    }
  });
  h.drawn("changes-diff-viewer");
  assert_eq!(reads(&host), 2);
}

/// An agent edits `a.rs` on disk: its `+c` becomes `+e`, and the watcher
/// bumps `changesRevision`.
fn edit_a_rs(h: &mut Harness, host: &FakeHost) {
  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks[0].lines = vec![" a".into(), "+b".into(), "+e".into()];
  *host.edited.lock().unwrap() = Some(edited);
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.changes_revision += 1;
    }
  });
  h.cx.run_until_parked();
}

/// The diff lines the Changes tab shows for `path`.
fn shown_lines(h: &mut Harness, path: &str) -> Vec<String> {
  h.cx.run_until_parked();
  h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    let changes = workspace.changes().expect("changes").read(cx);
    changes.hunks[path]
      .hunks
      .iter()
      .flat_map(|h| h.lines.clone())
      .collect()
  })
}

#[gpui::test]
fn changes_tab_follows_edits_on_disk_outside_a_review(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.drawn("changes-diff-viewer");
  edit_a_rs(&mut h, &host);
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
  assert!(!shows_stale_banner(&mut h));
}

#[gpui::test]
fn a_refresh_that_reads_the_same_diff_keeps_its_rows(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.drawn("changes-diff-viewer");
  // The hunks `a.rs` shows and the rows' layout revision.
  let state = |h: &mut Harness| {
    h.drawn("changes-diff-viewer");
    h.screen.read_with(&h.cx, |screen, cx| {
      let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
      let changes = workspace.changes().expect("changes").read(cx);
      (
        Arc::as_ptr(&changes.hunks["a.rs"].hunks),
        changes.layout_revision(),
      )
    })
  };
  let before = state(&mut h);
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.changes_revision += 1;
    }
  });
  assert_eq!(state(&mut h), before);
  edit_a_rs(&mut h, &host);
  let after = state(&mut h);
  assert_ne!(after.0, before.0, "the edited file is read again");
  assert_ne!(after.1, before.1, "and laid out again");
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
}

/// `changes_host` whose reads name the working-copy diff they saw.
fn tokened_changes_host() -> FakeHost {
  let mut host = changes_host();
  if let Some(working) = host.working.as_mut() {
    working.working_copy_token = Some("t1".into());
  }
  host
}

#[gpui::test]
fn a_refresh_of_an_unchanged_working_copy_reads_no_hunks(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, tokened_changes_host(), changes_route());
  h.drawn("changes-diff-viewer");
  let (diffs, hunks) = (
    count_calls(&host, "read workspace diff"),
    count_calls(&host, "read hunks"),
  );
  bump_changes_revision(&mut h);
  assert_eq!(count_calls(&host, "read workspace diff"), diffs + 1);
  assert_eq!(
    count_calls(&host, "read hunks"),
    hunks,
    "same diff, nothing to read"
  );

  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks[0].lines = vec![" a".into(), "+b".into(), "+e".into()];
  edited.working_copy_token = Some("t2".into());
  *host.edited.lock().unwrap() = Some(edited);
  bump_changes_revision(&mut h);
  assert!(count_calls(&host, "read hunks") > hunks, "an edit is read");
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
}

#[gpui::test]
fn hunks_read_from_a_newer_diff_are_read_again(cx: &mut TestAppContext) {
  let host = tokened_changes_host();
  *host.hunks_token.lock().unwrap() = Some("t2".into());
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.drawn("changes-diff-viewer");
  let hunks = count_calls(&host, "read hunks");
  bump_changes_revision(&mut h);
  assert!(
    count_calls(&host, "read hunks") > hunks,
    "the diff names t1 but the hunks were read at t2"
  );
}

/// `tokened_changes_host` whose diff names each file's content.
fn content_id_changes_host() -> FakeHost {
  let mut host = tokened_changes_host();
  if let Some(working) = host.working.as_mut() {
    for file in &mut working.uncommitted_files {
      file.content_id = Some(format!("{}@1", file.path));
    }
  }
  host
}

#[gpui::test]
fn a_one_file_edit_reads_only_that_files_hunks(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, content_id_changes_host(), changes_route());
  h.drawn("changes-diff-viewer");
  let b_rs = |h: &mut Harness| {
    h.screen.read_with(&h.cx, |screen, cx| {
      let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
      let changes = workspace.changes().expect("changes").read(cx);
      Arc::as_ptr(&changes.hunks["b.rs"].hunks)
    })
  };
  let before = b_rs(&mut h);
  let hunks = count_calls(&host, "read hunks");

  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks[0].lines = vec![" a".into(), "+b".into(), "+e".into()];
  edited.uncommitted_files[0].content_id = Some("a.rs@2".into());
  edited.working_copy_token = Some("t2".into());
  *host.edited.lock().unwrap() = Some(edited);
  bump_changes_revision(&mut h);

  let reads: Vec<String> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("read hunks"))
    .skip(hunks)
    .collect();
  assert_eq!(reads, ["read hunks [\"a.rs\"]"], "b.rs kept its id");
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
  assert_eq!(b_rs(&mut h), before, "b.rs keeps its hunks");

  // Both read at t2 now: the same diff again reads nothing.
  let hunks = count_calls(&host, "read hunks");
  bump_changes_revision(&mut h);
  assert_eq!(count_calls(&host, "read hunks"), hunks);
}

#[gpui::test]
fn hunks_are_read_from_the_listed_diff(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, tokened_changes_host(), changes_route());
  h.drawn("changes-diff-viewer");
  let reads = count_calls(&host, "read hunks");
  assert!(reads > 0);
  assert_eq!(
    count_calls(&host, "hunks at t1"),
    reads,
    "every batch names t1"
  );
}

#[gpui::test]
fn hunks_read_at_another_diff_keep_no_content_id(cx: &mut TestAppContext) {
  let host = content_id_changes_host();
  *host.hunks_token.lock().unwrap() = Some("t2".into());
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.drawn("changes-diff-viewer");
  let hunks = count_calls(&host, "read hunks");
  // Another token, same ids: the ids can't vouch for hunks read elsewhere.
  let mut edited = host.working.clone().expect("working");
  edited.working_copy_token = Some("t3".into());
  *host.edited.lock().unwrap() = Some(edited);
  bump_changes_revision(&mut h);
  let reads: Vec<String> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("read hunks"))
    .skip(hunks)
    .collect();
  assert_eq!(reads.concat().matches(".rs").count(), 2, "{reads:?}");
}

#[gpui::test]
fn a_review_recheck_reads_only_files_whose_content_changed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, content_id_changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  let hunks = count_calls(&host, "read hunks");
  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks[0].lines = vec![" a".into(), "+b".into(), "+e".into()];
  edited.uncommitted_files[0].content_id = Some("a.rs@2".into());
  edited.working_copy_token = Some("t2".into());
  *host.edited.lock().unwrap() = Some(edited);
  bump_changes_revision(&mut h);

  let reads: Vec<String> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("read hunks"))
    .skip(hunks)
    .collect();
  assert_eq!(reads, ["read hunks [\"a.rs\"]"]);
  assert!(shows_stale_banner(&mut h));
}

/// A review reads a moved working copy whose diffs held once, not again on
/// every refresh after.
#[gpui::test]
fn a_review_reads_a_moved_working_copy_once(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, tokened_changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  let mut moved = host.working.clone().expect("working");
  moved.working_copy_token = Some("t2".into());
  *host.edited.lock().unwrap() = Some(moved);
  bump_changes_revision(&mut h);
  let reads = count_calls(&host, "read hunks");
  bump_changes_revision(&mut h);
  bump_changes_revision(&mut h);
  assert_eq!(count_calls(&host, "read hunks"), reads);
  assert!(!shows_stale_banner(&mut h));
}

#[gpui::test]
fn an_edit_on_disk_during_a_review_waits_behind_the_stale_banner(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  edit_a_rs(&mut h, &host);
  assert!(shows_stale_banner(&mut h), "a changed diff, same file list");
  assert_eq!(
    shown_lines(&mut h, "a.rs"),
    [" a", "+b", "+c"],
    "the reviewed diff stays"
  );
  h.click("reload-stale");
  assert!(!shows_stale_banner(&mut h));
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
}

/// Deleting the last comment ends the review: edits on disk show again.
#[gpui::test]
fn deleting_the_last_comment_ends_the_review(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  click_named(&mut h, gpui::Role::Button, "Delete comment");
  h.cx.run_until_parked();
  edit_a_rs(&mut h, &host);
  assert!(!shows_stale_banner(&mut h));
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
}

#[gpui::test]
fn a_reload_that_drops_the_last_comment_ends_the_review(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  let screen = h.rendered();
  let user = screen.user();
  user.click(&screen.get_by_role(by::role(Role::Button).name("Add file comment on b.rs")));
  user.keyboard("Nit");
  user.click(&screen.get_by_role(by::role(Role::Button).name("Add comment")));
  // b.rs leaves the working copy: the review holds the refresh back.
  let mut without_b = host.working.clone().expect("working");
  without_b.uncommitted_files.remove(1);
  without_b.hunks_by_file.remove(1);
  *host.edited.lock().unwrap() = Some(without_b.clone());
  bump_changes_revision(&mut h);
  assert!(shows_stale_banner(&mut h));
  // Reload drops the comment on b.rs, the review's last.
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Reload")));
  h.cx.run_until_parked();
  without_b.hunks_by_file[0].hunks[0].lines = vec![" a".into(), "+b".into(), "+e".into()];
  *host.edited.lock().unwrap() = Some(without_b);
  bump_changes_revision(&mut h);
  assert!(!shows_stale_banner(&mut h), "no comments, no review");
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+b", "+e"]);
}

#[gpui::test]
fn a_comment_follows_its_line_when_lines_are_added_above(cx: &mut TestAppContext) {
  let mut host = tokened_changes_host();
  host.versions = HashMap::from([
    ("fv1".to_string(), "a\nb\nc\n".to_string()),
    ("fv2".to_string(), "new\na\nb\nc\n".to_string()),
  ]);
  if let Some(working) = host.working.as_mut() {
    working.uncommitted_files[0].content_id = Some("fbase>fv1:git".into());
  }
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  comment_line(&mut h, "Nit");
  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks[0] = serde_json::from_value(serde_json::json!({
    "id": "h", "header": "@@ -1,1 +1,4 @@", "lines": ["+new", " a", "+b", "+c"], "patch": ""
  }))
  .expect("hunk");
  edited.uncommitted_files[0].content_id = Some("fbase>fv2:git".into());
  edited.working_copy_token = Some("t2".into());
  *host.edited.lock().unwrap() = Some(edited);
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.changes_revision += 1;
    }
  });
  h.cx.run_until_parked();
  h.click("reload-stale");
  settle_save(&mut h);
  let saved: serde_json::Value =
    serde_json::from_str(&host.review.lock().unwrap().clone().unwrap_or_default())
      .expect("saved review");
  assert_eq!(saved[0]["start_line"], 3, "{saved}");
  assert_eq!(saved[0]["version"], "fv2", "{saved}");
  assert!(has_comment(&mut h, "^Comments on a.rs line 3$"));
}

/// Selects the line whose gutter is `gutter`, opens its comment box from the
/// keyboard and adds `text`.
fn comment_from_gutter(h: &mut Harness, gutter: &'static str, text: &str) {
  h.click(gutter);
  h.cx.simulate_keystrokes("left");
  h.cx.run_until_parked();
  h.cx.simulate_input(text);
  h.cx.simulate_keystrokes("secondary-enter");
  h.cx.run_until_parked();
}

fn hunk(id: &str, header: &str, lines: &[&str]) -> crate::jj::JjDiffHunk {
  serde_json::from_value(serde_json::json!({
    "id": id, "header": header, "lines": lines, "patch": ""
  }))
  .expect("hunk")
}

/// a.rs committed on the branch and dirty: with Committed on it shows its
/// branch diff, `branch`, while its working copy's diff is `working`.
fn branch_diff_host(
  branch: Vec<crate::jj::JjDiffHunk>,
  working: Vec<crate::jj::JjDiffHunk>,
) -> FakeHost {
  let mut host = tokened_changes_host();
  if let Some(diff) = host.working.as_mut() {
    // a.rs alone, so its card is the first drawn.
    diff.uncommitted_files.truncate(1);
    diff.hunks_by_file.truncate(1);
    diff.committed_files = vec![diff.uncommitted_files[0].clone()];
    diff.uncommitted_files[0].content_id = Some("fbase>fv1:git".into());
    diff.hunks_by_file[0].hunks = branch;
  }
  *host.working_hunks.lock().unwrap() = a_rs_working(working);
  host
}

/// `hunks` as a.rs's working-copy diff.
fn a_rs_working(hunks: Vec<crate::jj::JjDiffHunk>) -> Vec<crate::jj::JjFileDiff> {
  serde_json::from_value(serde_json::json!([{"path": "a.rs", "hunks": hunks}]))
    .expect("working-copy hunks")
}

#[gpui::test]
fn a_removed_line_of_a_branch_diff_keeps_no_file_version(cx: &mut TestAppContext) {
  // The branch diff numbers removed lines from the fork point, not the content id's parent.
  let lines = [" a", "-x", "+b"];
  let host = branch_diff_host(
    vec![hunk("h", "@@ -1,2 +1,2 @@", &lines)],
    vec![hunk("h", "@@ -1,2 +1,2 @@", &lines)],
  );
  let (mut h, host) = workspace_harness(cx, host, show_committed_route());
  comment_from_gutter(&mut h, "gutter-a.rs-0-1", "Nit");
  settle_save(&mut h);
  let saved: serde_json::Value =
    serde_json::from_str(&host.review.lock().unwrap().clone().unwrap_or_default())
      .expect("saved review");
  assert_eq!(saved[0]["line_side"], "old", "{saved}");
  assert!(saved[0].get("version").is_none(), "{saved}");
}

#[gpui::test]
fn a_comment_on_a_branch_diff_follows_its_line_in_the_shown_hunks(cx: &mut TestAppContext) {
  let filler: Vec<String> = (3..=20).map(|n| format!("l{n}")).collect();
  let text = |extra: &str| format!("a\nb\n{}\n{extra}t\nu\n", filler.join("\n"));
  let mut host = branch_diff_host(
    vec![
      hunk("hunk-0", "@@ -1,1 +1,2 @@", &[" a", "+b"]),
      hunk("hunk-1", "@@ -20,1 +21,2 @@", &[" t", "+u"]),
    ],
    vec![hunk("hunk-0", "@@ -21,1 +21,2 @@", &[" t", "+u"])],
  );
  host.versions = HashMap::from([
    ("fv1".to_string(), text("")),
    ("fv2".to_string(), text("new\n")),
  ]);
  let (mut h, host) = workspace_harness(cx, host, show_committed_route());
  comment_from_gutter(&mut h, "gutter-a.rs-1-1", "Nit");
  assert!(has_comment(&mut h, "^Comments on a.rs line 22$"));

  // A line added above it, in both diffs.
  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks = vec![
    hunk("hunk-0", "@@ -1,1 +1,2 @@", &[" a", "+b"]),
    hunk("hunk-1", "@@ -20,1 +21,3 @@", &["+new", " t", "+u"]),
  ];
  edited.uncommitted_files[0].content_id = Some("fbase>fv2:git".into());
  edited.working_copy_token = Some("t2".into());
  *host.edited.lock().unwrap() = Some(edited);
  *host.working_hunks.lock().unwrap() = a_rs_working(vec![hunk(
    "hunk-0",
    "@@ -21,1 +21,3 @@",
    &["+new", " t", "+u"],
  )]);
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.changes_revision += 1;
    }
  });
  h.cx.run_until_parked();
  h.click("reload-stale");
  settle_save(&mut h);
  assert!(has_comment(&mut h, "^Comments on a.rs line 23$"));
}

#[gpui::test]
fn arrow_keys_move_and_extend_the_line_selection(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  // a.rs: " a", "+b", "+c"; b.rs: "+d".
  h.click("gutter-a.rs-0-0");
  h.cx.simulate_keystrokes("down");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 1)])));
  h.cx.simulate_keystrokes("shift-down");
  assert_eq!(
    selected_lines(&mut h),
    Some(("a.rs".into(), vec![(0, 1), (0, 2)]))
  );
  h.cx.simulate_keystrokes("shift-down");
  assert_eq!(
    selected_lines(&mut h),
    Some(("a.rs".into(), vec![(0, 1), (0, 2)])),
    "a selection stays in its file"
  );
  h.cx.simulate_keystrokes("down");
  assert_eq!(selected_lines(&mut h), Some(("b.rs".into(), vec![(0, 0)])));
  h.cx.simulate_keystrokes("up");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 2)])));
  h.cx.simulate_keystrokes("shift-up");
  assert_eq!(
    selected_lines(&mut h),
    Some(("a.rs".into(), vec![(0, 1), (0, 2)]))
  );
  h.cx.simulate_keystrokes("escape");
  assert_eq!(selected_lines(&mut h), None);
}

/// End and Home take the line cursor to the last and first drawn lines.
#[gpui::test]
fn end_and_home_move_the_line_cursor_to_the_ends(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  // a.rs: " a", "+b", "+c"; b.rs: "+d".
  h.click("gutter-a.rs-0-1");
  h.cx.simulate_keystrokes("end");
  assert_eq!(selected_lines(&mut h), Some(("b.rs".into(), vec![(0, 0)])));
  h.cx.simulate_keystrokes("up");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 2)])));
  h.cx.simulate_keystrokes("home");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 0)])));
  h.cx.simulate_keystrokes("down");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 1)])));
}

#[gpui::test]
fn enter_edits_the_comment_on_the_cursor_line(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  h.click("gutter-a.rs-0-1");
  h.cx.simulate_keystrokes("enter");
  assert!(
    h.shows(gpui::Role::MultilineTextInput, "Comment"),
    "Enter opens the line's comment to edit"
  );
}

#[gpui::test]
fn comment_cards_have_no_hover_pencil(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  assert!(has_comment(&mut h, "^Comments on a.rs line \\d+$"));
  let edits = h
    .rendered()
    .query_all_by_role(
      gpui_testing_library::by::role(gpui::Role::Button)
        .name("Edit comment")
        .hidden(true),
    )
    .len();
  assert_eq!(edits, 1, "the card itself edits; no pencil inside it");
}

#[gpui::test]
fn left_comments_the_selected_lines(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("gutter-a.rs-0-1");
  h.cx.simulate_keystrokes("shift-down left");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Add a comment…"));
  h.cx.simulate_input("Both");
  h.cx.simulate_keystrokes("secondary-enter");
  settle_save(&mut h);
  let saved = host.review.lock().unwrap().clone().unwrap_or_default();
  assert!(
    saved.contains("\"start_line\":2") && saved.contains("\"end_line\":3"),
    "{saved}"
  );
  // The diff has the keyboard again.
  h.cx.simulate_keystrokes("down");
  assert!(selected_lines(&mut h).is_some());
}

#[gpui::test]
fn a_suggested_change_is_drawn_and_applied_to_the_file(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("gutter-a.rs-0-1");
  h.cx.simulate_keystrokes("shift-down left");
  h.click("suggest-change");
  // GitHub's way: the block goes into the comment itself and the preview reads it there.
  assert!(!h.shows(gpui::Role::Group, "Suggested change"));
  assert!(h.shows(gpui::Role::Group, "Suggestion preview"));
  assert_eq!(draft_text(&mut h), "```suggestion\nb\nc\n```\n");
  h.cx.simulate_keystrokes("secondary-enter");
  settle_save(&mut h);
  let saved = host.review.lock().unwrap().clone().unwrap_or_default();
  assert!(saved.contains(r"```suggestion\nb\nc\n```"), "{saved}");
  assert!(h.shows(gpui::Role::Group, "Suggestion"), "drawn as a diff");
  // The write changes a.rs on disk; that read is not stale.
  let mut applied = host.working.clone().expect("working");
  applied.hunks_by_file[0].hunks[0].lines = vec![" a".into(), "+B".into()];
  *host.edited.lock().unwrap() = Some(applied);
  h.click("apply-suggestion");
  h.cx.run_until_parked();
  assert!(!shows_stale_banner(&mut h), "its own write shows at once");
  assert_eq!(shown_lines(&mut h, "a.rs"), [" a", "+B"]);
  assert!(
    host
      .calls()
      .iter()
      .any(|c| c.contains("apply suggestion") && c.contains("a.rs 2..3 [\"b\", \"c\"]")),
    "{:?}",
    host.calls()
  );
  assert!(
    !has_comment(&mut h, "^Comments on a.rs line \\d+$"),
    "the applied comment is done"
  );
}

fn draft_text(h: &mut Harness) -> String {
  h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    let changes = workspace.changes().expect("changes").read(cx);
    changes.review.draft_text.clone()
  })
}

#[gpui::test]
fn suggest_change_inserts_the_block_on_its_own_line_at_the_cursor(cx: &mut TestAppContext) {
  let (mut h, _host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("gutter-a.rs-0-1");
  h.cx.simulate_keystrokes("shift-down left");
  h.cx.simulate_input("Wrap it");
  h.click("suggest-change");
  assert_eq!(draft_text(&mut h), "Wrap it\n```suggestion\nb\nc\n```\n");
  // The cursor sits after the block, to go on writing.
  h.cx.simulate_input("thanks");
  assert_eq!(
    draft_text(&mut h),
    "Wrap it\n```suggestion\nb\nc\n```\nthanks"
  );
}

#[gpui::test]
fn the_suggestion_preview_follows_the_comment_text(cx: &mut TestAppContext) {
  let (mut h, _host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("gutter-a.rs-0-1");
  h.cx.simulate_keystrokes("shift-down left");
  h.cx.simulate_input("Nit");
  assert!(!h.shows(gpui::Role::Group, "Suggestion preview"));
  h.cx.simulate_input("\n```suggestion\nB\n```");
  assert!(h.shows(gpui::Role::Group, "Suggestion preview"));
}

#[gpui::test]
fn a_commit_during_a_review_lists_what_is_left_at_once(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  let screen = h.rendered();
  let user = screen.user();
  user.click(&screen.get_by_role(by::role(Role::Button).name("Add file comment on a.rs")));
  user.keyboard("Nit");
  user.click(&screen.get_by_role(by::role(Role::Button).name("Add comment")));
  // The commit takes b.rs out of the working copy.
  let mut committed = host.working.clone().expect("working");
  committed.committed_files = vec![committed.uncommitted_files.remove(1)];
  *host.edited.lock().unwrap() = Some(committed);
  user.type_text(
    &screen.get_by_role(by::role(Role::MultilineTextInput).name("Message")),
    "Fix",
  );
  user.click(&screen.get_by_role(by::role(Role::Button).name("Commit")));
  h.cx.run_until_parked();

  let screen = h.rendered();
  assert!(!shows_stale_banner(&mut h), "its own write shows at once");
  assert!(
    screen
      .query_by_role(by::role(Role::Button).name("b.rs"))
      .is_none(),
    "b.rs left the list"
  );
  expect(screen.get_by_role(by::role(Role::Button).name("a.rs"))).to_be_visible();
  expect(screen.get_by_role(by::role(Role::Button).name("Edit comment"))).to_be_visible();
}

#[gpui::test]
fn changes_tab_comments_a_line_and_keeps_the_review(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  assert!(!h.shows(gpui::Role::Toolbar, "Review"));
  comment_line(&mut h, "Nit");
  assert!(has_comment(&mut h, "^Comments on a.rs line \\d+$"));
  assert!(h.shows(gpui::Role::Toolbar, "Review"));
  settle_save(&mut h);
  assert!(host.writes().contains(&"save review 7 None".to_string()));
  let saved = host.review.lock().unwrap().clone().unwrap_or_default();
  assert!(saved.contains("\"Nit\""), "{saved}");
  assert!(saved.contains("\"file_path\":\"a.rs\""), "{saved}");
  click_named(&mut h, gpui::Role::Button, "Delete comment");
  h.cx.run_until_parked();
  assert!(!has_comment(&mut h, "^Comments on a.rs line \\d+$"));
  assert!(!h.shows(gpui::Role::Toolbar, "Review"));
  assert!(host.writes().contains(&"clear review 7".to_string()));
}

/// A Reload keeps comments on committed files whose lines are still there.
#[gpui::test]
fn a_reload_keeps_comments_on_committed_files(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host_with_committed(), committed_route(true));
  hover_line(&mut h, "diff-line-c.rs-0-1");
  h.click("add-comment-c.rs-0-1");
  h.click("comment-input");
  h.cx.simulate_input("On committed");
  h.click("comment-submit");
  h.cx.run_until_parked();
  let mut edited = host.working.clone().expect("working");
  edited.hunks_by_file[0].hunks[0].lines = vec!["-a".into(), "+e".into()];
  *host.edited.lock().unwrap() = Some(edited);
  bump_changes_revision(&mut h);
  h.click("reload-stale");
  h.cx.run_until_parked();
  assert!(has_comment(&mut h, "^Comments on c.rs line \\d+$"));
}

#[gpui::test]
fn changes_tab_edits_a_comment(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  h.click("inline-comment-card");
  assert!(h.shows(gpui::Role::Button, "Save"));
  h.click("comment-edit");
  h.cx.simulate_input("!");
  h.click("comment-save");
  settle_save(&mut h);
  let saved = host.review.lock().unwrap().clone().unwrap_or_default();
  assert!(saved.contains("\"Nit!\""), "{saved}");
}

#[gpui::test]
fn changes_tab_comments_a_file(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  click_named(&mut h, gpui::Role::Button, "Add file comment on b.rs");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Add a comment…"));
  h.click("comment-input");
  h.cx.simulate_input("Split this");
  h.click("comment-submit");
  assert!(has_comment(&mut h, "^Comments on b.rs$"));
  assert!(h.shows(gpui::Role::Toolbar, "Review"));
}

#[gpui::test]
fn changes_tab_reads_the_kept_review(cx: &mut TestAppContext) {
  let host = changes_host();
  *host.review.lock().unwrap() = Some(
    serde_json::json!([{
      "id": "c1", "file_path": "a.rs", "hunk_id": "h", "start_line": 1, "end_line": 1,
      "line_content": ["+b"], "text": "Kept", "created_at": "", "side": "new"
    }])
    .to_string(),
  );
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(host.calls().contains(&"read review 7".to_string()));
  assert!(has_comment(&mut h, "^Comments on a.rs line \\d+$"));
  assert!(h.shows(gpui::Role::Toolbar, "Review"));
}

#[gpui::test]
fn changes_tab_sends_the_review_to_an_agent(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  h.click("finish-review");
  assert!(h.shows(gpui::Role::Dialog, "Finish your review"));
  h.click("review-plan");
  h.cx.run_until_parked();
  assert!(fields(&h, "changes.review").is_empty());
  let launches = host.launches.lock().unwrap().clone();
  assert_eq!(launches.len(), 1);
  let (request, select) = &launches[0];
  assert_eq!(request.session_name.as_deref(), Some("Code review"));
  assert_eq!(request.mode.as_deref(), Some("plan"));
  assert_eq!(request.workspace_id, Some(7));
  let recorded: Vec<String> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("record review"))
    .collect();
  assert_eq!(recorded, ["record review Some(7) changes plan"]);
  assert!(!select);
  let markdown = request.prompt.clone().unwrap_or_default();
  assert!(
    markdown.contains("Nit") && markdown.contains("a.rs"),
    "{markdown}"
  );
  assert!(!h.shows(gpui::Role::Toolbar, "Review"));
  assert!(!h.shows(gpui::Role::Dialog, "Finish your review"));
  assert!(host.writes().contains(&"clear review 7".to_string()));
  assert!(host
    .writes()
    .contains(&"keep sent comments 7 a.rs:Nit".to_string()));
}

/// Zoomed in, the popover still opens under Finish review, right edges
/// aligned, rather than flipping left of the button.
#[gpui::test]
fn changes_tab_finish_popover_stays_under_its_button_when_zoomed(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  zoom(&mut h, 125);
  comment_line(&mut h, "Nit");
  h.click("finish-review");
  assert_right_aligned_under(&mut h, "finish-review", "finish-review-popover");
}

#[gpui::test]
fn changes_tab_starts_an_ai_review_in_a_new_terminal(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("start-agent-review");
  h.cx.run_until_parked();
  assert!(fields(&h, "changes.startReview").is_empty());
  let launches = host.launches.lock().unwrap().clone();
  assert_eq!(launches.len(), 1, "{:?}", host.calls());
  let (request, select) = &launches[0];
  assert_eq!(request.session_name.as_deref(), Some("AI Review"));
  assert_eq!(request.mode.as_deref(), Some("acceptEdits"));
  assert_eq!(request.workspace_id, Some(7));
  assert!(!select);
  assert!(request.review);
  let prompt = request.prompt.clone().unwrap_or_default();
  assert!(
    prompt.ends_with("Its target is --target-type workspace_diff --target-id 7."),
    "{prompt}"
  );
}

#[gpui::test]
fn starting_an_ai_review_says_so_in_a_toast(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("start-agent-review");
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(
    calls
      .iter()
      .any(|c| c.starts_with("notify toast Review started on ")),
    "{calls:?}"
  );
}

#[gpui::test]
fn changes_tab_discards_the_review_once_confirmed(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  h.click("discard-review");
  assert!(h.shows(gpui::Role::Dialog, "Discard 1 pending comment?"));
  h.click("confirm-discard-review");
  assert!(!h.shows(gpui::Role::Dialog, "Discard 1 pending comment?"));
  assert!(!h.shows(gpui::Role::Toolbar, "Review"));
  assert!(!has_comment(&mut h, "^Comments on a.rs line \\d+$"));
}

#[gpui::test]
fn changes_tab_comments_a_dragged_selection(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.cx.run_until_parked();
  let from = h
    .cx
    .debug_bounds("gutter-a.rs-0-1")
    .expect("gutter")
    .center();
  let to = h
    .cx
    .debug_bounds("gutter-a.rs-0-2")
    .expect("gutter")
    .center();
  h.cx
    .simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
  h.cx
    .simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
  h.cx
    .simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
  h.click("add-comment-a.rs-0-2");
  h.click("comment-input");
  h.cx.simulate_input("Both");
  h.click("comment-submit");
  settle_save(&mut h);
  let saved: serde_json::Value =
    serde_json::from_str(&host.review.lock().unwrap().clone().unwrap_or_default())
      .expect("saved review");
  assert_eq!(saved[0]["start_line"], 2, "{saved}");
  assert_eq!(saved[0]["end_line"], 3, "{saved}");
  assert_eq!(saved[0]["line_content"], serde_json::json!(["+b", "+c"]));
}

#[gpui::test]
fn a_comment_keeps_the_file_version_it_was_written_on(cx: &mut TestAppContext) {
  let mut host = tokened_changes_host();
  if let Some(working) = host.working.as_mut() {
    working.uncommitted_files[0].content_id = Some("fold>fnew".into());
  }
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  comment_line(&mut h, "Nit");
  settle_save(&mut h);
  let saved: serde_json::Value =
    serde_json::from_str(&host.review.lock().unwrap().clone().unwrap_or_default())
      .expect("saved review");
  assert_eq!(saved[0]["version"], "fnew", "{saved}");
}

#[gpui::test]
fn changes_tab_finds_text_in_the_diff(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-card-a.rs");
  h.cx.simulate_keystrokes("cmd-f");
  assert!(h.shows(gpui::Role::Search, "Find"));
  // a.rs: " a", "+b", "+c", b.rs: "+d". A short diff is searched on every key, without a pause.
  h.cx.simulate_input("b");
  h.cx.run_until_parked();
  let count = |h: &mut Harness| {
    h.cx.run_until_parked();
    h.screen.read_with(&h.cx, |screen, cx| {
      let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
      let search = &workspace.changes().expect("changes").read(cx).search;
      (search.current, search.total)
    })
  };
  assert_eq!(count(&mut h), (0, 1));
  h.cx.simulate_keystrokes("enter");
  assert_eq!(count(&mut h), (0, 1));
  h.cx.simulate_keystrokes("escape");
  assert!(!h.shows(gpui::Role::Search, "Find"));
}

#[gpui::test]
fn escape_closes_the_find_bar_after_focus_leaves_it(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-card-a.rs");
  h.cx.simulate_keystrokes("cmd-f");
  assert!(h.shows(gpui::Role::Search, "Find"));
  // Clicking the diff takes focus out of the bar.
  h.click("file-card-a.rs");
  h.cx.simulate_keystrokes("escape");
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Search, "Find"));
}

#[gpui::test]
fn changes_tab_shows_review_threads_on_their_line(cx: &mut TestAppContext) {
  let mut host = changes_host();
  let mut folded = gh_thread("t2", 40, true);
  folded.comments[0].body = "Folded away".into();
  host.threads = vec![gh_thread("t1", 2, false), folded];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(
    host
      .calls()
      .contains(&"read threads feature/login".to_string()),
    "{:?}",
    host.calls()
  );
  // Line 2 is in the diff; line 40 is not, so it sits above the file.
  assert!(h.shows(gpui::Role::Group, "Comment by octo"));
  assert!(h.shows(gpui::Role::Group, "Outdated threads on a.rs"));
  // The resolved one starts folded.
  assert!(h.shows(gpui::Role::Paragraph, "Folded away"));
}

/// A thread above the file names the line it was left on.
#[gpui::test]
fn threads_above_the_file_name_their_line(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  let mut outdated = gh_thread("t2", 0, false);
  outdated.line = None;
  outdated.is_outdated = true;
  outdated.original_line = Some(7);
  host.threads = vec![gh_thread("t1", 40, false), outdated];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let screen = a11y_screen(&mut h);
  let above = screen.get_by_role(by::role(gpui::Role::Group).name("Outdated threads on a.rs"));
  for label in ["Line 40", "Outdated · line 7"] {
    expect(within(&above).get_by_role(by::role(gpui::Role::Label).name(label))).to_be_visible();
  }
}

/// Threads above the file on the same line sit together under one label.
#[gpui::test]
fn threads_above_the_file_on_one_line_sit_together(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  let mut other = gh_thread("t2", 40, false);
  other.comments[0].author.login = "hubot".into();
  host.threads = vec![
    gh_thread("t1", 40, false),
    gh_thread("t3", 50, false),
    other,
  ];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let screen = a11y_screen(&mut h);
  let labels = screen.query_all_by_role(by::role(gpui::Role::Label).name("Line 40"));
  assert_eq!(labels.len(), 1);
  let line = screen.get_by_role(by::role(gpui::Role::Group).name("Threads on line 40"));
  for author in ["Comment by octo", "Comment by hubot"] {
    expect(within(&line).get_by_role(by::role(gpui::Role::Group).name(author))).to_be_visible();
  }
}

#[gpui::test]
fn a_review_thread_draws_its_replies_as_one_card(cx: &mut TestAppContext) {
  let mut host = changes_host();
  let mut thread = gh_thread("t1", 2, false);
  let mut reply = thread.comments[0].clone();
  reply.id = "t1-r".into();
  reply.body = "Non blocking.".into();
  thread.comments.push(reply);
  host.threads = vec![thread];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let first = h.cx.debug_bounds("github-comment-t1-c").expect("first");
  let second = h.cx.debug_bounds("github-comment-t1-r").expect("reply");
  // Replies stack flush inside one card, split by a rule, not a gap.
  assert_eq!(first.bottom(), second.top());
}

#[gpui::test]
fn review_thread_quote_button_sits_in_the_card_bottom_row(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, _host) = workspace_harness(cx, host, changes_route());
  h.cx.run_until_parked();
  let card = by_id_prefix(&mut h, "github-comment-card-").bounds();
  let quote = h.cx.debug_bounds("github-comment-quote").expect("quote");
  let body = h.cx.debug_bounds("github-comment-body").expect("body");
  assert!(
    card.contains(&quote.origin) && card.contains(&quote.bottom_right()),
    "{quote:?} outside {card:?}"
  );
  assert!(quote.top() >= body.bottom(), "{quote:?} not below {body:?}");
  // A "Quote" button inside the comment, reading "Quote".
  use gpui_testing_library::prelude::*;
  let screen = a11y_screen(&mut h);
  let comment = screen.get_by_role(by::role(gpui::Role::Group).name("Comment by octo"));
  let button = within(&comment).get_by_role(by::role(gpui::Role::Button).name("Quote"));
  expect(&button).to_be_visible();
  expect(&button).to_have_text_content("Quote");
  // Text content is the accessible name here, so only the width proves the label is drawn.
  assert!(quote.size.width > gpui::px(40.), "{quote:?} draws no label");
}

#[gpui::test]
fn changes_tab_quotes_a_review_thread(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.click("github-comment-quote");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Add a comment…"));
  h.click("comment-input");
  h.cx.simulate_input("Agreed");
  h.click("comment-submit");
  settle_save(&mut h);
  let saved: serde_json::Value =
    serde_json::from_str(&host.review.lock().unwrap().clone().unwrap_or_default())
      .expect("saved review");
  assert_eq!(saved[0]["source"], "github", "{saved}");
  assert_eq!(saved[0]["github_author"], "octo");
  assert_eq!(
    saved[0]["line_content"],
    serde_json::json!(["Why two lines?"])
  );
  assert_eq!(saved[0]["start_line"], 2);
}

/// Quoting a GitHub comment does not badge it: the saved quote under it says enough.
#[gpui::test]
fn a_quoted_review_comment_has_no_badge(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, _host) = workspace_harness(cx, host, changes_route());
  save_quote(&mut h);
  assert!(h.shows(gpui::Role::Button, "Edit comment"));
  assert!(!h.shows(gpui::Role::Label, "Quoted in your review"));
}

/// Quotes the first thread's comment and saves the reply "Agreed".
fn save_quote(h: &mut Harness) {
  use gpui_testing_library::prelude::*;
  click_button(h, "Quote");
  let screen = a11y_screen(h);
  let input = screen.get_by_role(by::role(gpui::Role::MultilineTextInput).name("Add a comment…"));
  screen.user().click(&input);
  screen.user().type_text(&input, "Agreed");
  click_button(h, "Add comment");
  settle_save(h);
}

/// Clicks the first comment's Quote, then says whether the comment box sits
/// between the first and the second comment.
fn quote_box_follows_the_first_thread(h: &mut Harness) -> bool {
  use gpui_testing_library::prelude::*;
  let screen = a11y_screen(h);
  let quotes = screen.get_all_by_role(by::role(gpui::Role::Button).name("Quote"));
  screen.user().click(&quotes[0]);
  let comments =
    screen.get_all_by_role(by::role(gpui::Role::Group).name(TextMatch::regex("^Comment by ")));
  let input = screen.get_by_role(by::role(gpui::Role::MultilineTextInput).name("Add a comment…"));
  let (first, second, input) = (comments[0].bounds(), comments[1].bounds(), input.bounds());
  input.top() >= first.bottom() && input.bottom() <= second.top()
}

/// Quote opens the comment box under the thread it quotes, not under the
/// last thread on its line, where it can be off screen.
#[gpui::test]
fn quote_opens_the_comment_box_under_the_quoted_thread(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false), gh_thread("t2", 2, false)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(quote_box_follows_the_first_thread(&mut h));
}

/// The same for threads above the file, whose line is not in the diff.
#[gpui::test]
fn quote_opens_the_comment_box_under_a_quoted_thread_above_the_file(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 40, false), gh_thread("t2", 50, false)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Group, "Outdated threads on a.rs"));
  assert!(quote_box_follows_the_first_thread(&mut h));
}

/// Quotes the first of two threads, saves it, then says whether the saved
/// comment sits between the first and the second thread's comment.
fn saved_quote_follows_the_first_thread(h: &mut Harness) -> bool {
  use gpui_testing_library::prelude::*;
  assert!(quote_box_follows_the_first_thread(h));
  h.click("comment-input");
  h.cx.simulate_input("Agreed");
  h.click("comment-submit");
  settle_save(h);
  let screen = a11y_screen(h);
  let comments =
    screen.get_all_by_role(by::role(gpui::Role::Group).name(TextMatch::regex("^Comment by ")));
  let saved = screen.get_by_role(by::role(gpui::Role::Button).name("Edit comment"));
  let (first, second, saved) = (comments[0].bounds(), comments[1].bounds(), saved.bounds());
  saved.top() >= first.bottom() && saved.bottom() <= second.top()
}

fn two_threads(a: i64, b: i64) -> Vec<crate::github::GhReviewThread> {
  let mut second = gh_thread("t2", b, false);
  second.comments[0].url = "https://github.com/o/r/pull/1#c2".into();
  vec![gh_thread("t1", a, false), second]
}

/// A saved quote shows the text it quotes, and that it is a pending local comment.
#[gpui::test]
fn a_saved_quote_shows_its_quote_and_pending_label(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  save_quote(&mut h);
  let screen = a11y_screen(&mut h);
  let saved = screen.get_by_role(by::role(gpui::Role::Button).name("Edit comment"));
  let label =
    within(&saved).get_by_role(by::role(gpui::Role::Label).name("Pending review comment"));
  expect(&label).to_be_visible();
  let quote = within(&saved).get_by_role(by::role(gpui::Role::Button).name("Expand quote"));
  let text = within(&quote).get_by_role(by::role(gpui::Role::Paragraph).name("Why two lines?"));
  expect(&text).to_be_visible();
}

fn click_button(h: &mut Harness, name: &str) {
  use gpui_testing_library::prelude::*;
  let screen = a11y_screen(h);
  screen
    .user()
    .click(&screen.get_by_role(by::role(gpui::Role::Button).name(name)));
}

fn quote_height(h: &mut Harness, name: &str) -> gpui::Pixels {
  use gpui_testing_library::prelude::*;
  let screen = a11y_screen(h);
  screen
    .get_by_role(by::role(gpui::Role::Button).name(name))
    .bounds()
    .size
    .height
}

/// A long quote shows two lines; a click opens it in full and a second
/// click folds it again, without opening the comment's edit box.
#[gpui::test]
fn a_long_saved_quote_folds_to_two_lines(cx: &mut TestAppContext) {
  let mut host = changes_host();
  let mut thread = gh_thread("t1", 2, false);
  thread.comments[0].body = "Why two lines? ".repeat(80);
  host.threads = vec![thread];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  save_quote(&mut h);
  let folded = quote_height(&mut h, "Expand quote");
  click_button(&mut h, "Expand quote");
  let open = quote_height(&mut h, "Collapse quote");
  assert!(open > folded * 2., "{open:?} vs {folded:?}");
  assert!(h.shows(gpui::Role::Button, "Edit comment"));
  click_button(&mut h, "Collapse quote");
  assert_eq!(quote_height(&mut h, "Expand quote"), folded);
}

/// Resting on a saved quote says what a click does, in place of the card's "Click to edit".
#[gpui::test]
fn a_saved_quote_tooltip_says_it_expands(cx: &mut TestAppContext) {
  use crate::gpui_shell::popup::{PopupRequest, TooltipContent};
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  save_quote(&mut h);
  let at = a11y_screen(&mut h)
    .get_by_role(by::role(gpui::Role::Button).name("Expand quote"))
    .bounds()
    .center();
  h.popups.borrow_mut().clear();
  h.cx.simulate_mouse_move(at, None, Modifiers::none());
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(1500));
  h.cx.run_until_parked();
  let shown: Vec<String> = h
    .popups
    .borrow()
    .iter()
    .filter_map(|p| match p {
      PopupRequest::ShowTooltip {
        content: TooltipContent::Text(text),
        ..
      } => Some(text.to_string()),
      _ => None,
    })
    .collect();
  assert_eq!(shown, vec!["Click to expand quote"]);
}

fn saved_card_height(h: &mut Harness) -> gpui::Pixels {
  use gpui_testing_library::prelude::*;
  let screen = a11y_screen(h);
  screen
    .get_by_role(by::role(gpui::Role::Button).name("Edit comment"))
    .bounds()
    .size
    .height
}

/// A pending review comment folds to its header and opens again, without
/// opening its edit box.
#[gpui::test]
fn a_pending_review_comment_collapses_and_expands(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  save_quote(&mut h);
  let open = saved_card_height(&mut h);
  click_button(&mut h, "Collapse comment");
  assert!(h.shows(gpui::Role::Button, "Expand comment"));
  assert!(!h.shows(gpui::Role::Button, "Expand quote"));
  assert!(h.shows(gpui::Role::Label, "Pending review comment"));
  assert!(saved_card_height(&mut h) < open);
  click_button(&mut h, "Expand comment");
  assert!(h.shows(gpui::Role::Button, "Expand quote"));
  assert_eq!(saved_card_height(&mut h), open);
}

/// A saved quote reads under the thread it quotes, like a reply.
#[gpui::test]
fn a_saved_quote_sits_under_the_quoted_thread(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = two_threads(2, 2);
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(saved_quote_follows_the_first_thread(&mut h));
}

/// The same for threads above the file, whose line is not in the diff.
#[gpui::test]
fn a_saved_quote_sits_under_a_quoted_thread_above_the_file(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = two_threads(40, 50);
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(saved_quote_follows_the_first_thread(&mut h));
}

#[gpui::test]
fn changes_tab_draws_a_github_suggestion_as_a_diff(cx: &mut TestAppContext) {
  let mut host = changes_host();
  let mut thread = gh_thread("t1", 2, false);
  thread.comments[0].body = "Drop it.\n\n```suggestion\n```".into();
  thread.comments[0].diff_hunk = "@@ -1,2 +1,2 @@\n a\n+b".into();
  host.threads = vec![thread];
  let (mut h, _host) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Heading, "Suggested change"));
}

/// Text in a review comment selects like any other text, and Quote then
/// quotes only the selection.
#[gpui::test]
fn changes_tab_quotes_the_selected_text_of_a_review_comment(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  // One line, longer than half the card, so its middle is a word.
  const BODY: &str =
    "Why two lines here, when a single line reads the same and keeps the diff smaller?";
  let mut host = changes_host();
  let mut thread = gh_thread("t1", 2, false);
  thread.comments[0].body = BODY.into();
  host.threads = vec![thread];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  let screen = a11y_screen(&mut h);
  let user = screen.user();
  user.dbl_click(&screen.get_by_role(by::role(gpui::Role::Article).name(BODY)));
  let word = user.copy().expect("a word is selected");
  assert!(BODY.contains(&word) && word != BODY, "{word:?}");
  user.click(&screen.get_by_role(by::role(gpui::Role::Button).name("Quote")));
  let input = screen.get_by_role(by::role(gpui::Role::MultilineTextInput).name("Add a comment…"));
  user.type_text(&input, "Agreed");
  user.click(&screen.get_by_role(by::role(gpui::Role::Button).name("Add comment")));
  settle_save(&mut h);
  let saved: serde_json::Value =
    serde_json::from_str(&host.review.lock().unwrap().clone().unwrap_or_default())
      .expect("saved review");
  assert_eq!(saved[0]["line_content"], serde_json::json!([word]));
}

#[gpui::test]
fn changes_tab_reacts_to_a_review_comment(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(!h.shows(gpui::Role::Button, "Eyes (1, you reacted)"));
  h.click("reaction-add-t1-c");
  h.click("reaction-pick-t1-c-EYES");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Button, "Eyes (1, you reacted)"));
  assert!(host.writes().contains(&"react t1-c EYES true".to_string()));
  h.click("reaction-t1-c-EYES");
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Button, "Eyes (1, you reacted)"));
  assert!(host.writes().contains(&"react t1-c EYES false".to_string()));
}

#[gpui::test]
fn changes_tab_resolves_an_agent_comment(cx: &mut TestAppContext) {
  let host = changes_host();
  *host.agent.lock().unwrap() = vec![agent_comment(Some("b and c"))];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Group, "Agent comment on a.rs line 2"));
  assert!(h.shows(gpui::Role::Group, "Suggestion"));
  h.click("agent-resolve-ag");
  h.cx.run_until_parked();
  assert!(host
    .writes()
    .contains(&"resolve agent comment ag".to_string()));
  assert!(!h.shows(gpui::Role::Group, "Agent comment on a.rs line 2"));
}

/// A local review comment's text selects like any other text.
#[gpui::test]
fn changes_tab_selects_the_text_of_a_local_review_comment(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  const TEXT: &str = "Use one line here, since the second only repeats the check above.";
  let host = changes_host();
  let mut comment = agent_comment(None);
  comment.comment_text = TEXT.into();
  *host.agent.lock().unwrap() = vec![comment];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let screen = a11y_screen(&mut h);
  let user = screen.user();
  user.triple_click(&screen.get_by_role(by::role(gpui::Role::Paragraph).name(TEXT)));
  assert_eq!(user.copy().as_deref(), Some(TEXT));
}

#[gpui::test]
fn changes_tab_marks_a_sent_review_comment_and_folds_it_once_resolved(cx: &mut TestAppContext) {
  use gpui::Role;
  let host = changes_host();
  let mut sent = agent_comment(None);
  sent.source = "sent-review".into();
  *host.agent.lock().unwrap() = vec![sent];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(Role::Group, "Sent comment on a.rs line 2"));
  assert!(!h.shows(Role::Group, "Agent comment on a.rs line 2"));
  assert!(!h.shows(Role::Button, "Delete"));
  assert!(!h.shows(Role::Button, "Send to agent"));
  click_named(&mut h, Role::Button, "Resolve");
  h.cx.run_until_parked();
  assert!(host
    .writes()
    .contains(&"resolve agent comment ag".to_string()));
  // Resolved, it stays on its line, folded to one row.
  assert!(h.shows(Role::Button, "Show resolved comment"));
  assert!(!h.shows(Role::Group, "Sent comment on a.rs line 2"));
  click_named(&mut h, Role::Button, "Show resolved comment");
  assert!(h.shows(Role::Group, "Sent comment on a.rs line 2"));
  assert!(!h.shows(Role::Button, "Resolve"));
  assert!(h.shows(Role::Button, "Hide resolved comment"));
}

/// A resolved sent comment folds like a review thread: open, its fold
/// toggle is a separate button above the card, not inside it.
#[gpui::test]
fn a_resolved_sent_comment_folds_from_a_toggle_above_its_card(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let host = changes_host();
  let mut sent = agent_comment(None);
  sent.source = "sent-review".into();
  sent.status = "resolved".into();
  *host.agent.lock().unwrap() = vec![sent];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  click_named(&mut h, Role::Button, "Show resolved comment");
  let screen = a11y_screen(&mut h);
  let hide = screen.get_by_role(
    by::role(Role::Button)
      .name("Hide resolved comment")
      .expanded(true),
  );
  let card = screen.get_by_role(by::role(Role::Group).name("Sent comment on a.rs line 2"));
  assert!(hide.bounds().bottom() <= card.bounds().top());
  screen.user().click(&hide);
  h.cx.run_until_parked();
  assert!(!h.shows(Role::Group, "Sent comment on a.rs line 2"));
  assert!(h.shows(Role::Button, "Show resolved comment"));
}

#[gpui::test]
fn a_sent_comment_whose_code_changed_shows_as_outdated(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::by;
  let host = changes_host();
  let sent = |line: i64, quoted: &str| {
    let mut c = agent_comment(None);
    c.id = format!("sent{line}");
    (c.start_line, c.end_line) = (line, line);
    c.source = "sent-review".into();
    c.quoted_text = Some(quoted.into());
    c
  };
  // Line 2 still reads `+b`; line 3 was `+x` when sent and is `+c` now.
  *host.agent.lock().unwrap() = vec![sent(2, "+b"), sent(3, "+x")];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let screen = h.rendered();
  let outdated = screen.get_by_role(by::role(Role::Group).name("Outdated threads on a.rs"));
  let within = gpui_testing_library::within(&outdated);
  assert!(within
    .query_by_role(by::role(Role::Group).name("Sent comment on a.rs line 3"))
    .is_some());
  assert!(within
    .query_by_role(by::role(Role::Group).name("Sent comment on a.rs line 2"))
    .is_none());
  assert!(h.shows(Role::Group, "Sent comment on a.rs line 2"));
}

#[gpui::test]
fn a_sent_comment_follows_its_line_when_lines_are_added_above(cx: &mut TestAppContext) {
  let mut host = tokened_changes_host();
  host.versions = HashMap::from([
    ("fv1".to_string(), "a\nb\nc\n".to_string()),
    ("fv2".to_string(), "new\na\nb\nc\n".to_string()),
  ]);
  if let Some(working) = host.working.as_mut() {
    working.uncommitted_files[0].content_id = Some("fbase>fv2:git".into());
    working.hunks_by_file[0].hunks[0] = serde_json::from_value(serde_json::json!({
      "id": "h", "header": "@@ -1,1 +1,4 @@", "lines": ["+new", " a", "+b", "+c"], "patch": ""
    }))
    .expect("hunk");
  }
  // Sent on line 2 of the file before a line was added above it.
  let mut sent = agent_comment(None);
  sent.source = "sent-review".into();
  sent.quoted_text = Some("+b".into());
  sent.version = Some("fv1".into());
  *host.agent.lock().unwrap() = vec![sent];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .contains(&"carry agent comment ag 3-3 fv2".to_string()),
    "{:?}",
    host.writes()
  );
  assert!(h.shows(gpui::Role::Group, "Sent comment on a.rs line 3"));
}

#[gpui::test]
fn changes_tab_marks_an_agent_comment_as_local(cx: &mut TestAppContext) {
  use gpui::Role;
  let host = changes_host();
  *host.agent.lock().unwrap() = vec![agent_comment(None)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(Role::Group, "Agent comment on a.rs line 2"));
  assert!(h.shows(Role::Button, "Delete"));
}

#[gpui::test]
fn changes_tab_counts_open_agent_comments(cx: &mut TestAppContext) {
  let host = changes_host();
  *host.agent.lock().unwrap() = vec![agent_comment(None)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Label, "1 local review comment"));
  h.click("agent-resolve-ag");
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Label, "1 local review comment"));
}

#[gpui::test]
fn an_agent_comment_poll_that_reads_the_same_comments_changes_nothing(cx: &mut TestAppContext) {
  let host = changes_host();
  *host.agent.lock().unwrap() = vec![agent_comment(None)];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Group, "Agent comment on a.rs line 2"));
  let revision = |h: &mut Harness| {
    h.screen.read_with(&h.cx, |screen, cx| {
      let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
      workspace
        .changes()
        .expect("changes")
        .read(cx)
        .threads
        .revision
    })
  };
  let (before, reads) = (revision(&mut h), count_calls(&host, "read agent comments"));
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_secs(10));
  h.cx.run_until_parked();
  assert!(count_calls(&host, "read agent comments") > reads, "polled");
  assert_eq!(revision(&mut h), before, "nothing new, nothing redone");

  host.agent.lock().unwrap()[0].comment_text = "Changed".into();
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_secs(10));
  h.cx.run_until_parked();
  assert_ne!(revision(&mut h), before);
}

#[gpui::test]
fn changes_tab_applies_an_agent_suggestion_and_reads_again(cx: &mut TestAppContext) {
  let host = changes_host();
  *host.agent.lock().unwrap() = vec![agent_comment(Some("b and c"))];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  let reads = |host: &FakeHost| {
    host
      .calls()
      .iter()
      .filter(|c| c.starts_with("read workspace diff"))
      .count()
  };
  by_id_prefix(&mut h, "agent-review-comment-card-");
  assert_eq!(reads(&host), 1);
  h.click("agent-apply-ag");
  h.cx.run_until_parked();
  assert!(host
    .writes()
    .contains(&"apply agent suggestion ag".to_string()));
  assert_eq!(reads(&host), 2);
}

/// The Changes tab with GPUI's terminal pane below, its agent session 3
/// open on `feature/login`.
fn changes_with_terminal(cx: &mut TestAppContext) -> (Harness, Arc<FakeHost>) {
  let mut host = changes_host();
  host.sessions = terminal_host().sessions;
  host.workspaces = host.loaded.workspace.clone().into_iter().collect();
  *host.agent.lock().unwrap() = vec![agent_comment(Some("one()"))];
  let mut route = route_json(Some(7), "main");
  route["code"] = true.into();
  route["tab"] = "changes".into();
  route["terminal"] = serde_json::json!({ "activeSessionId": 3 });
  let route = serde_json::from_value(route).expect("changes route");
  workspace_harness(cx, host, route)
}

#[gpui::test]
fn changes_tab_sends_an_agent_comment_to_the_idle_agent(cx: &mut TestAppContext) {
  let (mut h, host) = changes_with_terminal(cx);
  assert!(h.shows(gpui::Role::Group, "Claude 1 terminal"));
  h.click("agent-send-ag");
  h.cx.run_until_parked();
  assert!(fields(&h, "changes.agentComment").is_empty());
  let prompt = "Please address this review comment.\n\na.rs:2\n> Use one line\n\nSuggested change:\n```\none()\n```\n";
  // The text, then Enter as its own later write, so the TUI submits it.
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(500));
  h.cx.run_until_parked();
  let writes = pty_writes(&host);
  let text = format!("write {} {:?}", agent_pty(), prompt);
  let enter = format!("write {} {:?}", agent_pty(), "\r");
  let at = writes
    .iter()
    .position(|w| *w == text)
    .expect("text written");
  assert_eq!(writes.get(at + 1), Some(&enter), "{writes:?}");
  assert!(host.launches.lock().unwrap().is_empty());
  assert!(host
    .calls()
    .contains(&"notify toast Comment sent to agent".to_string()));
}

#[gpui::test]
fn changes_tab_starts_an_agent_for_a_comment_without_an_idle_one(cx: &mut TestAppContext) {
  // The open agent runs in another workspace, so it is not this one's.
  let mut sessions = terminal_host().sessions;
  sessions[0].workspace_id = Some(99);
  let mut changes = changes_host();
  changes.sessions = sessions;
  changes.workspaces = changes.loaded.workspace.clone().into_iter().collect();
  *changes.agent.lock().unwrap() = vec![agent_comment(None)];
  let mut route = route_json(Some(7), "main");
  route["code"] = true.into();
  route["tab"] = "changes".into();
  route["terminal"] = serde_json::json!({ "activeSessionId": 3 });
  let (mut h, host) = workspace_harness(cx, changes, serde_json::from_value(route).expect("route"));
  assert!(h.shows(gpui::Role::Group, "Claude 1 terminal"));
  h.click("agent-send-ag");
  h.cx.run_until_parked();
  let launches = host.launches.lock().unwrap().clone();
  assert_eq!(launches.len(), 1, "{:?}", host.calls());
  let request = &launches[0].0;
  assert_eq!(request.session_name.as_deref(), Some("Review comment"));
  assert_eq!(request.mode.as_deref(), Some("acceptEdits"));
  assert_eq!(
    request.prompt.as_deref(),
    Some("Please address this review comment.\n\na.rs:2\n> Use one line\n")
  );
  assert!(host
    .calls()
    .contains(&"notify toast Comment sent to agent".to_string()));
}

#[gpui::test]
fn changes_tab_sends_an_agent_comment_to_react(cx: &mut TestAppContext) {
  let host = changes_host();
  *host.agent.lock().unwrap() = vec![agent_comment(None)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(!h.shows(gpui::Role::Button, "Apply"));
  h.click("agent-send-ag");
  h.cx.run_until_parked();
  let sent = fields(&h, "changes.agentComment");
  assert_eq!(sent.len(), 1);
  assert_eq!(sent[0]["id"], "ag");
  assert_eq!(sent[0]["comment_text"], "Use one line");
}

#[gpui::test]
fn enter_confirms_the_discard_all_confirmation(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("discard-all-changes");
  assert!(h.shows(gpui::Role::Dialog, "Discard all changes?"));
  h.cx.simulate_keystrokes("enter");
  h.cx.run_until_parked();
  assert!(host.writes().iter().any(|w| w.starts_with("discard")));
  assert!(!h.shows(gpui::Role::Dialog, "Discard all changes?"));
}

#[gpui::test]
fn the_discard_review_confirmation_keeps_on_escape_and_discards_on_enter(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  h.click("discard-review");
  h.cx.simulate_keystrokes("escape");
  assert!(!h.shows(gpui::Role::Dialog, "Discard 1 pending comment?"));
  assert!(h.shows(gpui::Role::Toolbar, "Review"));
  h.click("discard-review");
  h.cx.simulate_keystrokes("enter");
  assert!(!h.shows(gpui::Role::Dialog, "Discard 1 pending comment?"));
  assert!(!h.shows(gpui::Role::Toolbar, "Review"));
}

/// The review toolbar's discard says what it discards, and its
/// confirmation counts the comments it drops.
#[gpui::test]
fn discarding_pending_comments_names_what_it_discards(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  comment_line(&mut h, "Nit");
  let screen = a11y_screen(&mut h);
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("Discard pending comments…")))
    .to_be_visible();
  h.click("discard-review");
  let screen = a11y_screen(&mut h);
  expect(screen.get_by_role(by::role(gpui::Role::Heading).name("Discard 1 pending comment?")))
    .to_be_visible();
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("Cancel"))).to_be_visible();
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("Discard comments"))).to_be_visible();
}

fn changes_host_with_named_statuses() -> FakeHost {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [
      {"path": "c.rs", "status": "R", "previous_path": "old.rs", "changed_line_count": 1, "diff_deferred": false}
    ],
    "uncommitted_files": [
      {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 2, "diff_deferred": false},
      {"path": "b.rs", "status": "A", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -1,2 +1,3 @@", "lines": [" a", "+b", "+c"], "patch": ""}]},
      {"path": "b.rs", "hunks": [{"id": "h", "header": "@@ -0,0 +1,1 @@", "lines": ["+d"], "patch": ""}]},
      {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -1,1 +1,1 @@", "lines": ["-x", "+y"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host
}

/// The file list's status letters name their status, and a committed file's
/// card no longer repeats "Committed": the list's group label says it.
#[gpui::test]
fn file_statuses_are_named_and_committed_cards_carry_no_pill(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(
    cx,
    changes_host_with_named_statuses(),
    committed_route(true),
  );
  assert!(
    h.shows(gpui::Role::Group, "c.rs"),
    "the committed file's card"
  );
  let screen = a11y_screen(&mut h);
  for name in ["Modified", "Added", "Renamed"] {
    expect(screen.get_by_role(by::role(gpui::Role::Label).name(name))).to_be_visible();
  }
  let card = screen.get_by_role(by::role(gpui::Role::Group).name("c.rs"));
  assert!(within(&card)
    .query_by_role(by::role(gpui::Role::Label).name("Committed"))
    .is_none());
}

/// A file with no diff lines (here a binary) is marked viewed by its
/// content, so it is viewed no longer once that content changes.
#[gpui::test]
fn a_viewed_file_without_diff_lines_unmarks_when_it_changes(cx: &mut TestAppContext) {
  let diff = |id: &str| -> crate::jj::JjRevisionDiff {
    serde_json::from_value(serde_json::json!({
      "committed_files": [],
      "uncommitted_files": [
        {"path": "img.png", "status": "M", "previous_path": null, "changed_line_count": 0,
         "diff_deferred": false, "content_id": id}
      ],
      "hunks_by_file": [{"path": "img.png", "hunks": []}],
      "too_large_to_render": false
    }))
    .expect("diff")
  };
  let mut host = changes_host();
  host.working = Some(diff("v1"));
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.click("viewed-img.png");
  h.cx.run_until_parked();
  *host.edited.lock().unwrap() = Some(diff("v2"));
  h.update(|s| {
    if let View::Workspace(r) = &mut s.view {
      r.changes_revision += 1;
    }
  });
  h.cx.run_until_parked();
  assert!(
    host.writes().contains(&"unmark viewed img.png".to_string()),
    "{:?}",
    host.writes()
  );
}

/// A file whose diff holds no hunks (a mode change) is its header alone,
/// saying what changed, with no empty state below it.
#[gpui::test]
fn a_file_without_hunks_shows_its_header_alone(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(cx, hunkless_host(), changes_route());
  let screen = a11y_screen(&mut h);
  let card = screen.get_by_role(by::role(gpui::Role::Group).name("run.sh"));
  // With no lines to show, the header says what changed.
  expect(within(&card).get_by_role(by::role(gpui::Role::Label).name("File mode 100644 → 100755")))
    .to_be_visible();
  assert!(screen.query_by_text("No diff hunks").is_none());
}

/// A file with nothing to view can't be marked viewed.
#[gpui::test]
fn a_file_without_hunks_cannot_be_marked_viewed(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, host) = workspace_harness(cx, hunkless_host(), changes_route());
  for path in ["run.sh", "a.rs"] {
    let screen = a11y_screen(&mut h);
    let viewed = screen.get_by_role(by::role(gpui::Role::CheckBox).name(format!("Viewed {path}")));
    screen.user().click(&viewed);
    h.cx.run_until_parked();
  }
  let writes = host.writes();
  assert!(
    writes.iter().any(|w| w.starts_with("mark viewed a.rs ")),
    "{writes:?}"
  );
  assert!(
    !writes.iter().any(|w| w.starts_with("mark viewed run.sh")),
    "{writes:?}"
  );
}

/// a.rs with a hunk, and run.sh made executable with no hunks.
fn hunkless_host() -> FakeHost {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false},
      {"path": "run.sh", "status": "M", "previous_path": null, "changed_line_count": 0, "diff_deferred": false,
       "mode_change": ["100644", "100755"]}
    ],
    "hunks_by_file": [
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -1 +1 @@", "lines": ["-a", "+b"], "patch": ""}]},
      {"path": "run.sh", "hunks": []}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host
}

/// The Changes header's buttons are named for what they do, so a user (and
/// the QA specs) find discard all by its name rather than by place.
#[gpui::test]
fn the_changes_header_buttons_are_named(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  let screen = a11y_screen(&mut h);
  for name in ["Discard all changes…", "Stash all changes"] {
    expect(screen.get_by_role(by::role(gpui::Role::Button).name(name))).to_be_visible();
  }
  let user = screen.user();
  user.click(&screen.get_by_role(by::role(gpui::Role::Button).name("Discard all changes…")));
  assert!(h.shows(gpui::Role::Dialog, "Discard all changes?"));
}

/// A review thread's fold toggle is a button named for what a click does.
#[gpui::test]
fn a_review_thread_folds_from_a_named_button(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, true)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let screen = a11y_screen(&mut h);
  let show = screen.get_by_role(by::role(gpui::Role::Button).name("Show review thread"));
  screen.user().click(&show);
  let screen = a11y_screen(&mut h);
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("Hide review thread")))
    .to_be_visible();
  assert!(!h.shows(gpui::Role::Paragraph, "Why two lines?"));
}

/// A folded thread counts its comments at the right end of its row.
#[gpui::test]
fn a_folded_review_thread_counts_its_comments_on_the_right(cx: &mut TestAppContext) {
  let mut host = changes_host();
  let mut thread = gh_thread("t1", 2, true);
  let reply = thread.comments[0].clone();
  thread.comments.push(reply);
  host.threads = vec![thread];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Label, "2 comments"));
  let count = h
    .cx
    .debug_bounds("github-thread-comment-count")
    .expect("count");
  let preview = h
    .cx
    .debug_bounds("github-thread-collapsed-preview")
    .expect("preview");
  let row = h.cx.debug_bounds("github-thread-t1").expect("row");
  assert!(
    count.left() >= preview.right(),
    "{count:?} left of {preview:?}"
  );
  assert!(
    row.right() - count.right() < gpui::px(16.),
    "{count:?} not right in {row:?}"
  );
}

/// The Changes section's header is the shared section heading: a heading
/// named by its title, with a toggle that names what it collapses.
#[gpui::test]
fn the_changes_section_header_is_a_heading(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  let screen = a11y_screen(&mut h);
  expect(screen.get_by_role(by::role(gpui::Role::Heading).name("Changes"))).to_be_visible();
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("Collapse Changes"))).to_be_visible();
}

#[gpui::test]
fn a_committed_file_takes_a_file_comment(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let (mut h, _) = workspace_harness(cx, changes_host_committed_only(), committed_route(true));
  let screen = h.rendered();
  let user = screen.user();
  user.click(&screen.get_by_role(by::role(Role::Button).name("Add file comment on c.rs")));
  user.keyboard("Split this");
  user.click(&screen.get_by_role(by::role(Role::Button).name("Add comment")));
  h.cx.run_until_parked();
  expect(
    h.rendered()
      .get_by_role(by::role(Role::Button).name("Edit comment")),
  )
  .to_be_visible();
}

pub(super) fn drag_mouse(
  h: &mut Harness,
  from: gpui::Point<gpui::Pixels>,
  to: gpui::Point<gpui::Pixels>,
) {
  h.cx.simulate_event(gpui::MouseDownEvent {
    position: from,
    button: MouseButton::Left,
    modifiers: Modifiers::none(),
    click_count: 1,
    first_mouse: false,
  });
  for step in 1..=4 {
    let position = from + (to - from) * (step as f32 / 4.);
    h.cx
      .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::none());
  }
  h.cx.simulate_event(gpui::MouseUpEvent {
    position: to,
    button: MouseButton::Left,
    modifiers: Modifiers::none(),
    click_count: 1,
  });
  h.cx.run_until_parked();
}

fn file_list_width(h: &mut Harness) -> f32 {
  h.cx.run_until_parked();
  f32::from(
    h.cx
      .debug_bounds("changes-file-list")
      .expect("file list drawn")
      .size
      .width,
  )
}

#[gpui::test]
fn dragging_the_file_list_edge_resizes_it_within_bounds(cx: &mut TestAppContext) {
  let (mut h, _host) = workspace_harness(cx, changes_host(), changes_route());
  assert_eq!(file_list_width(&mut h), 240.);
  let list = h.cx.debug_bounds("changes-file-list").expect("drawn");
  let handle = h
    .cx
    .debug_bounds("changes-file-list-resize")
    .expect("drawn")
    .center();
  drag_mouse(
    &mut h,
    handle,
    gpui::point(list.left() + gpui::px(320.), handle.y),
  );
  assert_eq!(file_list_width(&mut h), 320.);

  let handle = h
    .cx
    .debug_bounds("changes-file-list-resize")
    .expect("drawn")
    .center();
  drag_mouse(
    &mut h,
    handle,
    gpui::point(list.left() + gpui::px(5.), handle.y),
  );
  assert_eq!(file_list_width(&mut h), 160.);

  let handle = h
    .cx
    .debug_bounds("changes-file-list-resize")
    .expect("drawn")
    .center();
  h.cx.simulate_click(handle, Modifiers::none());
  h.cx.simulate_event(gpui::MouseDownEvent {
    position: handle,
    button: MouseButton::Left,
    modifiers: Modifiers::none(),
    click_count: 2,
    first_mouse: false,
  });
  h.cx.simulate_event(gpui::MouseUpEvent {
    position: handle,
    button: MouseButton::Left,
    modifiers: Modifiers::none(),
    click_count: 2,
  });
  assert_eq!(file_list_width(&mut h), 240.);
}

#[gpui::test]
fn the_file_list_width_is_saved_and_restored(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  let list = h.cx.debug_bounds("changes-file-list").expect("drawn");
  let handle = h
    .cx
    .debug_bounds("changes-file-list-resize")
    .expect("drawn")
    .center();
  drag_mouse(
    &mut h,
    handle,
    gpui::point(list.left() + gpui::px(300.), handle.y),
  );
  h.cx.run_until_parked();
  assert_eq!(
    host.setting("changes_file_list_width").as_deref(),
    Some("300")
  );

  let host = changes_host();
  host
    .settings
    .lock()
    .unwrap()
    .insert("changes_file_list_width".into(), Some("410".into()));
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  assert_eq!(file_list_width(&mut h), 410.);
}

/// Resting on a diff line's + button keeps its "Add comment" tooltip open:
/// small pointer moves over the button must not hide and re-show it.
#[gpui::test]
fn the_add_comment_tooltip_stays_open_while_hovered(cx: &mut TestAppContext) {
  use crate::gpui_shell::popup::PopupRequest;
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  h.cx.run_until_parked();
  let at = h
    .cx
    .debug_bounds("add-comment-a.rs-0-1")
    .expect("+ button")
    .center();
  for i in 0..20 {
    let jitter = gpui::point(gpui::px((i % 2) as f32), gpui::px(0.));
    h.cx
      .simulate_mouse_move(at + jitter, None, Modifiers::none());
    h.cx
      .executor()
      .advance_clock(std::time::Duration::from_millis(100));
    h.cx.run_until_parked();
  }
  let log: Vec<&str> = h
    .popups
    .borrow()
    .iter()
    .filter_map(|p| match p {
      PopupRequest::ShowTooltip { .. } => Some("show"),
      PopupRequest::HideTooltip => Some("hide"),
      _ => None,
    })
    .collect();
  assert_eq!(log, vec!["show"], "tooltip popup requests: {log:?}");
}

#[gpui::test]
fn changes_tab_resolves_a_github_thread(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, false)];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Resolve")));
  h.cx.run_until_parked();
  assert!(host.writes().contains(&"resolve thread t1".to_string()));
  // Resolved threads fold, as they do when read resolved.
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Show review thread"))).to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("Resolve"))
    .is_none());
}

#[gpui::test]
fn changes_tab_offers_no_resolve_on_a_resolved_thread(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  host.threads = vec![gh_thread("t1", 2, true)];
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Show review thread")));
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Hide review thread"))).to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("Resolve"))
    .is_none());
}

fn suggestion_thread(path: &str, line: i64) -> crate::github::GhReviewThread {
  let mut t = gh_thread("t1", line, false);
  t.path = path.into();
  t.comments[0].author_id = Some(42);
  t.comments[0].body = "Rename:\n```suggestion\nB\n```".into();
  t.comments[0].diff_hunk = "@@ -1 +1 @@\n-x\n+old".into();
  t
}

#[gpui::test]
fn changes_tab_applies_a_github_suggestion_and_resolves_it(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![suggestion_thread("a.rs", 2)];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.click("gh-apply-t1-c");
  h.cx.run_until_parked();
  let writes = host.writes();
  assert!(
    writes.iter().any(|w| w.starts_with("apply suggestion")
      && w.contains("a.rs 2..2")
      && w.ends_with("[\"old\"] -> \"B\"")),
    "{writes:?}"
  );
  assert!(
    writes.contains(&"resolve thread t1".to_string()),
    "{writes:?}"
  );
  assert!(!writes.iter().any(|w| w.starts_with("split")), "{writes:?}");
}

#[gpui::test]
fn changes_tab_commits_a_github_suggestion_with_its_author(cx: &mut TestAppContext) {
  let mut host = changes_host_with_committed();
  host.threads = vec![suggestion_thread("c.rs", 1)];
  let (mut h, host) = workspace_harness(cx, host, committed_route(true));
  h.click("gh-commit-t1-c");
  h.cx.run_until_parked();
  let writes = host.writes();
  let apply = writes
    .iter()
    .position(|w| w.starts_with("apply suggestion"))
    .expect("applied");
  let split = writes
    .iter()
    .position(|w| {
      w == "split \"Apply suggestion from @octo\\n\\nCo-authored-by: octo <42+octo@users.noreply.github.com>\" [\"c.rs\"]"
    })
    .unwrap_or_else(|| panic!("{writes:?}"));
  let resolve = writes
    .iter()
    .position(|w| w == "resolve thread t1")
    .expect("resolved");
  assert!(apply < split && split < resolve, "{writes:?}");
}

#[gpui::test]
fn changes_tab_will_not_commit_a_suggestion_into_a_file_with_other_edits(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![suggestion_thread("a.rs", 2)];
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.click("gh-commit-t1-c");
  h.cx.run_until_parked();
  assert!(host.writes().is_empty(), "{:?}", host.writes());
}

#[gpui::test]
fn changes_tab_keeps_the_thread_open_when_a_suggestion_fails(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.threads = vec![suggestion_thread("a.rs", 2)];
  host.fail_apply = true;
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  h.click("gh-apply-t1-c");
  h.cx.run_until_parked();
  assert!(!host.writes().contains(&"resolve thread t1".to_string()));
}

/// A file moved without edits reads `old -> new` with a Moved label; an
/// edited rename keeps `old => new`.
#[gpui::test]
fn an_unedited_move_shows_as_moved(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [
      {"path": "c.rs", "status": "R", "previous_path": "old.rs", "changed_line_count": 1, "diff_deferred": false}
    ],
    "uncommitted_files": [
      {"path": "new/x.ts", "status": "R", "previous_path": "old/x.ts", "changed_line_count": 0, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "c.rs", "hunks": [{"id": "h", "header": "@@ -1,1 +1,1 @@", "lines": ["-x", "+y"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  let (mut h, host) = workspace_harness(cx, host, committed_route(true));
  let screen = a11y_screen(&mut h);
  expect(screen.get_by_role(by::role(gpui::Role::Heading).name("old/x.ts -> new/x.ts")))
    .to_be_visible();
  let moved = screen.get_by_role(by::role(gpui::Role::Group).name("new/x.ts"));
  expect(within(&moved).get_by_role(by::role(gpui::Role::Label).name("Moved"))).to_be_visible();
  expect(screen.get_by_role(by::role(gpui::Role::Heading).name("old.rs => c.rs"))).to_be_visible();
  assert!(
    !host
      .calls()
      .iter()
      .any(|c| c.starts_with("read hunks") && c.contains("new/x.ts")),
    "{:?}",
    host.calls()
  );
}

fn right_click(h: &mut Harness, selector: &'static str) {
  let at = h.cx.debug_bounds(selector).expect("row").center();
  h.cx
    .simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
  h.cx
    .simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
}

/// The row menu marks the whole selection viewed, then not viewed.
#[gpui::test]
fn changes_tab_menu_marks_selected_files_viewed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  h.click("file-row-a.rs");
  let b = h.cx.debug_bounds("file-row-b.rs").expect("row").center();
  h.cx.simulate_click(b, Modifiers::shift());
  h.cx.run_until_parked();
  right_click(&mut h, "file-row-b.rs");
  h.pick("Mark 2 files as viewed");
  for path in ["a.rs", "b.rs"] {
    assert!(
      host
        .writes()
        .iter()
        .any(|w| w.starts_with(&format!("mark viewed {path} "))),
      "{:?}",
      host.writes()
    );
  }
  right_click(&mut h, "file-row-a.rs");
  h.pick("Mark 2 files as not viewed");
  for path in ["a.rs", "b.rs"] {
    assert!(host.writes().contains(&format!("unmark viewed {path}")));
  }
}

/// A row outside the selection marks only itself.
#[gpui::test]
fn changes_tab_menu_marks_one_file_viewed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  right_click(&mut h, "file-row-a.rs");
  h.pick("Mark as viewed");
  let writes = host.writes();
  assert!(
    writes.iter().any(|w| w.starts_with("mark viewed a.rs ")),
    "{writes:?}"
  );
  assert!(!writes.iter().any(|w| w.contains("b.rs")), "{writes:?}");
}

fn changes_host_with_markdown() -> FakeHost {
  let mut host = changes_host();
  if let Some(diff) = host.working.as_mut() {
    let mut md = diff.uncommitted_files[0].clone();
    md.path = "README.md".into();
    diff.uncommitted_files.push(md);
    let mut md = diff.hunks_by_file[0].clone();
    md.path = "README.md".into();
    md.hunks[0].header = "@@ -1,2 +1,2 @@".into();
    md.hunks[0].lines = vec![
      " # Title".into(),
      "-Old **text**".into(),
      "+New **text**".into(),
    ];
    diff.hunks_by_file.push(md);
  }
  host
}

/// A Markdown file's card switches between its diff and its hunks drawn as
/// Markdown, removed and added text marked; other files offer no preview.
#[gpui::test]
fn changes_tab_previews_a_markdown_diff(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let preview = || by::role(gpui::Role::Group).name("Preview of README.md");
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  assert!(!h.shows(gpui::Role::Tab, "Preview"));

  let (mut h, host) = workspace_harness(cx, changes_host_with_markdown(), changes_route());
  assert!(h.shows(gpui::Role::Tab, "Preview"));
  assert!(h.rendered().query_by_role(preview()).is_none());
  h.click("markdown-preview-README.md");
  let screen = h.rendered();
  let card = screen.get_by_role(preview());
  let blocks: Vec<String> = within(&card)
    .get_all_by_role(by::role(gpui::Role::Group))
    .iter()
    .filter_map(|block| block.name())
    .collect();
  assert_eq!(
    blocks,
    vec![
      "Unchanged: # Title".to_string(),
      "Removed: Old **text**".to_string(),
      "Added: New **text**".to_string(),
    ]
  );
  // The preview draws the hunks it has, not the whole file.
  assert!(
    !host
      .calls()
      .iter()
      .any(|c| c.starts_with("read lines README.md")),
    "{:?}",
    host.calls()
  );
  h.click("markdown-code-README.md");
  assert!(h.rendered().query_by_role(preview()).is_none());
}

/// The tooltips that showed after resting on the element `id`.
fn tooltips_on_hover(h: &mut Harness, id: &'static str) -> Vec<String> {
  use crate::gpui_shell::popup::PopupRequest;
  h.cx.run_until_parked();
  let at = h.cx.debug_bounds(id).expect(id).center();
  h.cx.simulate_mouse_move(at, None, Modifiers::none());
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(1500));
  h.cx.run_until_parked();
  h.popups
    .borrow()
    .iter()
    .filter_map(|p| match p {
      PopupRequest::ShowTooltip {
        content: crate::gpui_shell::popup::TooltipContent::Text(text),
        ..
      } => Some(text.to_string()),
      _ => None,
    })
    .collect()
}

fn renamed_host() -> FakeHost {
  let mut host = changes_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "src/new/x.ts", "status": "R", "previous_path": "src/old/x.ts", "changed_line_count": 0, "diff_deferred": false},
      {"path": "a.rs", "status": "M", "previous_path": null, "changed_line_count": 2, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "a.rs", "hunks": [{"id": "h", "header": "@@ -1,2 +1,3 @@", "lines": [" a", "+b", "+c"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  host
}

/// A path heading cut short shows its full text on hover; one shown whole
/// has no tooltip.
#[gpui::test]
fn a_shortened_path_heading_shows_its_full_text_on_hover(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, renamed_host(), changes_route());
  assert_eq!(
    tooltips_on_hover(&mut h, "file-path-src/new/x.ts"),
    vec!["src/old/x.ts -> src/new/x.ts"]
  );
  let (mut h, _) = workspace_harness(cx, renamed_host(), changes_route());
  assert!(tooltips_on_hover(&mut h, "file-path-a.rs").is_empty());
}
