//! The file browser edits like the diff: E opens the picked lines in a code
//! editor, Cmd+E the whole file, and Cmd+S writes them into the file.

use gpui::{Role, TestAppContext};
use gpui_testing_library::{by, normalize};

use super::file_browser::{harness, BASE};
use super::*;

/// The platform's primary modifier, as the keyboard syntax names it.
const SECONDARY: &str = if cfg!(target_os = "macos") {
  "Meta"
} else {
  "Control"
};

/// `a.rs` ("a", "b", "c") open in the file browser.
fn open_a(cx: &mut TestAppContext) -> (Harness, Arc<FakeHost>) {
  harness(
    cx,
    serde_json::json!({"selectedFile": format!("{BASE}/a.rs")}),
  )
}

/// What the editor over `a.rs` holds, while it is open.
fn editor(h: &mut Harness) -> Option<String> {
  h.cx.run_until_parked();
  h.rendered()
    .query_all_by_role(by::role(Role::MultilineTextInput).name(normalize("Edit a.rs")))
    .first()
    .map(|node| node.value().unwrap_or_default())
}

fn writes(host: &FakeHost) -> Vec<String> {
  host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("apply suggestion") || c.starts_with("write file"))
    .collect()
}

/// Picks line `n` by its number, as a click on the gutter does.
fn pick_line(h: &mut Harness, n: u32) {
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name(format!("Line {n}"))));
}

fn keyboard(h: &mut Harness, keys: &str) {
  h.rendered().user().keyboard(keys);
  h.cx.run_until_parked();
}

fn shortcut(h: &mut Harness, key: &str) {
  keyboard(h, &format!("{{{SECONDARY}>}}{key}{{/{SECONDARY}}}"));
}

#[gpui::test]
fn e_edits_the_picked_line_and_cmd_s_writes_it(cx: &mut TestAppContext) {
  let (mut h, host) = open_a(cx);
  pick_line(&mut h, 2);
  keyboard(&mut h, "e");
  assert_eq!(editor(&mut h).as_deref(), Some("b"));
  keyboard(&mut h, "x");
  shortcut(&mut h, "s");
  assert_eq!(
    writes(&host),
    [format!(
      r#"apply suggestion {BASE} a.rs 2..2 ["b"] -> "xb""#
    )]
  );
  assert_eq!(
    editor(&mut h).as_deref(),
    Some("xb"),
    "saving keeps editing"
  );
  keyboard(&mut h, "{Escape}");
  assert_eq!(editor(&mut h), None);
  assert!(h.shows(Role::Button, "Line 2"), "the file shows again");
}

#[gpui::test]
fn cmd_e_edits_the_whole_file_from_the_picked_line(cx: &mut TestAppContext) {
  let (mut h, host) = open_a(cx);
  pick_line(&mut h, 2);
  shortcut(&mut h, "e");
  assert_eq!(editor(&mut h).as_deref(), Some("a\nb\nc"));
  keyboard(&mut h, "x");
  assert_eq!(
    editor(&mut h).as_deref(),
    Some("a\nxb\nc"),
    "the caret starts on line 2"
  );
  shortcut(&mut h, "s");
  assert_eq!(
    writes(&host),
    [format!(r#"write file {BASE} a.rs "a\nb\nc" -> "a\nxb\nc""#)]
  );
}

#[gpui::test]
fn a_refused_write_keeps_the_edits(cx: &mut TestAppContext) {
  let mut host = super::file_browser::browser_host();
  host.refuse_writes = Some("a.rs changed on disk".into());
  let (mut h, host) = workspace_harness(
    cx,
    host,
    super::file_browser::browser_route(serde_json::json!({"selectedFile": format!("{BASE}/a.rs")})),
  );
  pick_line(&mut h, 1);
  keyboard(&mut h, "ex");
  shortcut(&mut h, "s");
  assert!(host
    .calls()
    .iter()
    .any(|c| c.starts_with("notify") && c.contains("Could not save a.rs")));
  assert_eq!(editor(&mut h).as_deref(), Some("xa"));
}
