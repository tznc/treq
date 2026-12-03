//! E edits the picked diff lines in place: a code editor stands in for the
//! lines the file still has, and Cmd+S writes them straight into the file.

use gpui::{Role, TestAppContext};
use gpui_testing_library::{by, normalize};

use super::changes_screen::{changes_host_with_committed, committed_route};
use super::*;

/// The platform's primary modifier, as the keyboard syntax names it.
const SECONDARY: &str = if cfg!(target_os = "macos") {
  "Meta"
} else {
  "Control"
};

/// What the editor over `path`'s lines holds, while it is open.
fn editor(h: &mut Harness, path: &str) -> Option<String> {
  h.cx.run_until_parked();
  h.rendered()
    .query_all_by_role(by::role(Role::MultilineTextInput).name(normalize(&format!("Edit {path}"))))
    .first()
    .map(|node| node.value().unwrap_or_default())
}

/// The file writes asked of the host.
fn writes(host: &FakeHost) -> Vec<String> {
  host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("apply suggestion"))
    .collect()
}

/// Clicks a line's gutter, named as the user hears it: "Line 2 of a.rs".
fn click_gutter(h: &mut Harness, name: &str) {
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name(name)));
}

fn keyboard(h: &mut Harness, keys: &str) {
  h.rendered().user().keyboard(keys);
  h.cx.run_until_parked();
}

fn save(h: &mut Harness) {
  keyboard(h, &format!("{{{SECONDARY}>}}s{{/{SECONDARY}}}"));
}

#[gpui::test]
fn e_edits_the_picked_lines_and_cmd_s_writes_them(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  // a.rs: " a", "+b", "+c"; the context line is in the file too.
  click_gutter(&mut h, "Line 1 of a.rs");
  keyboard(&mut h, "{Shift>}{ArrowDown}{ArrowDown}{/Shift}e");
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("a\nb\nc"));

  keyboard(&mut h, "x");
  assert!(h.shows(Role::Image, "Unsaved changes"));
  save(&mut h);
  assert_eq!(
    writes(&host),
    [r#"apply suggestion /repo/.treq/workspaces/login a.rs 1..3 ["a", "b", "c"] -> "xa\nb\nc""#]
  );
  assert_eq!(
    editor(&mut h, "a.rs").as_deref(),
    Some("xa\nb\nc"),
    "saving keeps editing"
  );
  assert!(!h.shows(Role::Image, "Unsaved changes"));

  // The next save replaces what the last one wrote.
  keyboard(&mut h, "y");
  save(&mut h);
  assert_eq!(
    writes(&host)[1],
    r#"apply suggestion /repo/.treq/workspaces/login a.rs 1..3 ["xa", "b", "c"] -> "xya\nb\nc""#
  );
}

#[gpui::test]
fn e_edits_the_cursor_line(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  click_gutter(&mut h, "Line 2 of a.rs");
  keyboard(&mut h, "e");
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("b"));
}

#[gpui::test]
fn e_edits_the_lines_of_a_text_selection(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host(), changes_route());
  let screen = h.rendered();
  screen
    .user()
    .triple_click(&screen.get_by_role(by::role(Role::Row).name("+c")));
  keyboard(&mut h, "e");
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("c"));
}

#[gpui::test]
fn escape_leaves_and_the_diff_takes_the_keys_back(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  click_gutter(&mut h, "Line 2 of a.rs");
  keyboard(&mut h, "e{Escape}");
  assert_eq!(editor(&mut h, "a.rs"), None);
  assert!(writes(&host).is_empty());
  keyboard(&mut h, "{ArrowDown}");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 2)])));
}

#[gpui::test]
fn discarding_unsaved_edits_writes_nothing(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  click_gutter(&mut h, "Line 2 of a.rs");
  keyboard(&mut h, "ex{Escape}");
  assert!(h.shows(Role::Dialog, "Save changes to a.rs?"));
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Discard")));
  assert_eq!(editor(&mut h, "a.rs"), None);
  assert!(writes(&host).is_empty());
}

#[gpui::test]
fn a_refused_write_keeps_the_edits(cx: &mut TestAppContext) {
  let mut host = changes_host();
  host.refuse_writes = Some("a.rs changed on disk".into());
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  click_gutter(&mut h, "Line 2 of a.rs");
  keyboard(&mut h, "ex");
  save(&mut h);
  assert!(host
    .calls()
    .iter()
    .any(|c| c.starts_with("notify") && c.contains("Could not save a.rs")));
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("xb"));
  assert!(h.shows(Role::Image, "Unsaved changes"));
}

#[gpui::test]
fn e_edits_the_kept_side_of_a_committed_file(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host_with_committed(), committed_route(true));
  // c.rs is committed: "-c", "+d"; the removed line is not in the file.
  click_gutter(&mut h, "Removed line 1 of c.rs");
  keyboard(&mut h, "{Shift>}{ArrowDown}{/Shift}e");
  assert_eq!(editor(&mut h, "c.rs").as_deref(), Some("d"));
  keyboard(&mut h, "x");
  save(&mut h);
  assert_eq!(
    writes(&host),
    [r#"apply suggestion /repo/.treq/workspaces/login c.rs 1..1 ["d"] -> "xd""#]
  );
}

#[gpui::test]
fn e_on_removed_lines_alone_opens_nothing(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, changes_host_with_committed(), committed_route(true));
  click_gutter(&mut h, "Removed line 1 of a.rs");
  keyboard(&mut h, "e");
  assert_eq!(editor(&mut h, "a.rs"), None);
}

/// a.rs's hunk closes on three unchanged lines, so the lines below it
/// ("line 7" on) can be read.
fn context_host() -> FakeHost {
  let mut host = changes_host();
  host.working = host.working.map(|mut diff| {
    diff.hunks_by_file[0].hunks[0] = serde_json::from_value(serde_json::json!({
      "id": "h", "header": "@@ -1,4 +1,6 @@",
      "lines": [" a", "+b", "+c", " d", " e", " f"], "patch": ""
    }))
    .expect("hunk");
    diff
  });
  host
}

/// Reads the lines below a.rs's hunk.
fn show_lines_below(h: &mut Harness) {
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Show more lines of a.rs from line 7")));
  h.cx.run_until_parked();
}

#[gpui::test]
fn e_edits_a_line_show_more_lines_read(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, context_host(), changes_route());
  show_lines_below(&mut h);
  click_gutter(&mut h, "Line 8 of a.rs");
  keyboard(&mut h, "e");
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("line 8"));
  keyboard(&mut h, "x");
  save(&mut h);
  assert_eq!(
    writes(&host),
    [r#"apply suggestion /repo/.treq/workspaces/login a.rs 8..8 ["line 8"] -> "xline 8""#]
  );
}

#[gpui::test]
fn shift_click_extends_the_picked_read_lines(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, context_host(), changes_route());
  show_lines_below(&mut h);
  click_gutter(&mut h, "Line 9 of a.rs");
  let screen = h.rendered();
  let user = screen.user();
  user.keyboard("{Shift>}");
  user.click(&screen.get_by_role(by::role(Role::Button).name("Line 7 of a.rs")));
  user.keyboard("{/Shift}");
  keyboard(&mut h, "e");
  assert_eq!(
    editor(&mut h, "a.rs").as_deref(),
    Some("line 7\nline 8\nline 9")
  );
}

#[gpui::test]
fn picking_a_diff_line_drops_the_picked_read_line(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, context_host(), changes_route());
  show_lines_below(&mut h);
  click_gutter(&mut h, "Line 7 of a.rs");
  click_gutter(&mut h, "Line 2 of a.rs");
  keyboard(&mut h, "e");
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("b"));
}

#[gpui::test]
fn escape_drops_the_picked_read_line(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, context_host(), changes_route());
  show_lines_below(&mut h);
  click_gutter(&mut h, "Line 7 of a.rs");
  keyboard(&mut h, "{Escape}e");
  assert_eq!(editor(&mut h, "a.rs"), None);
}
