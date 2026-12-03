//! Cmd+E in the diff opens its file in a modal: the file tree open to it and
//! a code editor over all of it, the caret on the cursor's line.

use gpui::{Role, TestAppContext};
use gpui_testing_library::{by, normalize};

use super::file_browser::{browser_host, BASE};
use super::*;

/// The platform's primary modifier, as the keyboard syntax names it.
const SECONDARY: &str = if cfg!(target_os = "macos") {
  "Meta"
} else {
  "Control"
};

/// The diff of `a.rs` ("a", "+b", "+c"), its files browsable.
fn open(cx: &mut TestAppContext) -> (Harness, Arc<FakeHost>) {
  workspace_harness(cx, browser_host(), changes_route())
}

/// What the editor over `path` holds, while it is open.
fn editor(h: &mut Harness, path: &str) -> Option<String> {
  h.cx.run_until_parked();
  h.rendered()
    .query_all_by_role(by::role(Role::MultilineTextInput).name(normalize(&format!("Edit {path}"))))
    .first()
    .map(|node| node.value().unwrap_or_default())
}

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

fn shortcut(h: &mut Harness, key: &str) {
  keyboard(h, &format!("{{{SECONDARY}>}}{key}{{/{SECONDARY}}}"));
}

#[gpui::test]
fn cmd_e_edits_the_whole_file_from_the_cursor_line(cx: &mut TestAppContext) {
  let (mut h, host) = open(cx);
  click_gutter(&mut h, "Line 2 of a.rs");
  shortcut(&mut h, "e");
  assert!(h.shows(Role::Dialog, "a.rs"));
  assert_eq!(editor(&mut h, "a.rs").as_deref(), Some("a\nb\nc"));
  keyboard(&mut h, "x");
  assert_eq!(
    editor(&mut h, "a.rs").as_deref(),
    Some("a\nxb\nc"),
    "the caret starts on line 2"
  );
  shortcut(&mut h, "s");
  assert!(host.calls().contains(&format!(
    r#"write file {BASE} a.rs "a\nb\nc" -> "a\nxb\nc""#
  )));
}

#[gpui::test]
fn escape_leaves_the_editor_then_the_modal(cx: &mut TestAppContext) {
  let (mut h, _) = open(cx);
  click_gutter(&mut h, "Line 2 of a.rs");
  shortcut(&mut h, "e");
  keyboard(&mut h, "{Escape}");
  assert_eq!(editor(&mut h, "a.rs"), None);
  assert!(h.shows(Role::Dialog, "a.rs"), "the file still shows");
  keyboard(&mut h, "{Escape}");
  assert!(!h.shows(Role::Dialog, "a.rs"));
  keyboard(&mut h, "{ArrowDown}");
  assert_eq!(selected_lines(&mut h), Some(("a.rs".into(), vec![(0, 2)])));
}

#[gpui::test]
fn the_tree_opens_to_the_file(cx: &mut TestAppContext) {
  let mut host = browser_host();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      {"path": "src/login.rs", "status": "M", "previous_path": null, "changed_line_count": 1, "diff_deferred": false}
    ],
    "hunks_by_file": [
      {"path": "src/login.rs", "hunks": [{"id": "h", "header": "@@ -1,2 +1,3 @@", "lines": [" fn login() {", "+  login_user();", " }"], "patch": ""}]}
    ],
    "too_large_to_render": false
  }))
  .ok();
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  click_gutter(&mut h, "Line 1 of src/login.rs");
  shortcut(&mut h, "e");
  assert!(h.shows(Role::Button, "login.rs"), "src is expanded");
  assert_eq!(
    editor(&mut h, "src/login.rs").as_deref(),
    Some("fn login() {\n  login_user();\n}")
  );
}
