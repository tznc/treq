//! The Code tab's file browser, drawn by GPUI from the backend.

use std::{collections::HashMap, time::Duration};

use gpui::{Entity, Modifiers, MouseButton, TestAppContext};

use super::*;
use crate::gpui_shell::screen::file_browser::FileBrowserView;

const BASE: &str = "/repo/.treq/workspaces/login";

fn entry(rel: &str, is_directory: bool) -> crate::core::WorkspaceEntry {
  crate::core::WorkspaceEntry {
    name: rel.rsplit('/').next().unwrap_or(rel).into(),
    path: format!("{BASE}/{rel}"),
    is_directory,
    modified_at: None,
    submodule_pin: None,
    submodule_synced: None,
    status: None,
  }
}

fn browser_host() -> FakeHost {
  let mut host = code_host();
  host.dirs = HashMap::from([
    (
      BASE.to_string(),
      vec![
        entry("src", true),
        entry(".github", true),
        entry("README.md", false),
        entry("a.rs", false),
        entry("logo.png", false),
        entry("gone.txt", false),
      ],
    ),
    (format!("{BASE}/src"), vec![entry("src/login.rs", false)]),
    (
      format!("{BASE}/.github"),
      vec![entry(".github/workflows", true)],
    ),
    (
      format!("{BASE}/.github/workflows"),
      vec![entry(".github/workflows/pages.yml", false)],
    ),
  ]);
  host.file_texts = HashMap::from([
    (format!("{BASE}/README.md"), "# Login\nSign in here".into()),
    (format!("{BASE}/a.rs"), "a\nb\nc".into()),
    (
      format!("{BASE}/src/login.rs"),
      "fn login() {\n  login_user();\n}".into(),
    ),
    (
      format!("{BASE}/.github/workflows/pages.yml"),
      "name: Deploy to Pages".into(),
    ),
  ]);
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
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

fn browser_route(open: serde_json::Value) -> ScreenSnapshot {
  let mut route = route_json(Some(7), "main");
  route["code"] = true.into();
  route["frameHeight"] = 120.into();
  route["fileBrowser"] = open;
  serde_json::from_value(route).expect("file browser route")
}

fn harness(cx: &mut TestAppContext, open: serde_json::Value) -> (Harness, Arc<FakeHost>) {
  workspace_harness(cx, browser_host(), browser_route(open))
}

/// The README opens in its preview; line comments need its code.
fn show_code(h: &mut Harness) {
  h.click("markdown-code");
}

fn browser(h: &mut Harness) -> Entity<FileBrowserView> {
  h.cx.run_until_parked();
  h.screen.read_with(&h.cx, |screen, cx| {
    let workspace = screen.workspace.as_ref().expect("workspace").read(cx);
    workspace.file_browser().cloned().expect("file browser")
  })
}

fn selected(h: &mut Harness) -> Option<String> {
  let browser = browser(h);
  browser.read_with(&h.cx, |b, _| b.selected.clone())
}

#[gpui::test]
fn file_browser_replaces_the_code_tab_and_opens_the_readme(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  assert!(h.shows(gpui::Role::Group, "File browser"));
  assert!(!h.shows(gpui::Role::Group, "README"));
  assert_eq!(selected(&mut h), Some(format!("{BASE}/README.md")));
  assert!(h.shows(gpui::Role::Button, "Copy file contents"));
  assert!(h.shows(gpui::Role::Heading, "README.md"));
  assert!(h
    .rendered()
    .query_by_role(
      gpui_testing_library::by::role(gpui::Role::Label)
        .name(gpui_testing_library::TextMatch::regex("^Modified "))
    )
    .is_some());
  // Hidden directories are left out.
  assert!(h.shows(gpui::Role::Button, "src"));
  assert!(h.shows(gpui::Role::Button, ".github"));
  assert!(host
    .calls()
    .contains(&format!("read file {BASE}/README.md")));
}

#[gpui::test]
fn file_browser_opens_markdown_in_its_preview(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  assert!(h.shows(gpui::Role::Tab, "Preview"));
  assert!(!h.shows(gpui::Role::Button, "Line 1"));
  h.click("markdown-code");
  assert!(h.shows(gpui::Role::Button, "Line 1"));
  assert!(h.shows(gpui::Role::Button, "Line 2"));
  assert!(!h.shows(gpui::Role::Button, "Line 3"));
  h.click("markdown-preview-tab");
  assert!(!h.shows(gpui::Role::Button, "Line 1"));
}

#[gpui::test]
fn file_browser_expands_folders_and_opens_files(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  assert!(!h.shows(gpui::Role::Button, "login.rs"));
  h.click("file-tree-src");
  assert!(h.shows(gpui::Role::Button, "login.rs"));
  assert!(host.calls().contains(&format!("read dir {BASE}/src")));
  h.click("file-tree-src/login.rs");
  assert_eq!(selected(&mut h), Some(format!("{BASE}/src/login.rs")));
  assert!(h.shows(gpui::Role::Button, "Line 3"));
  assert!(!h.shows(gpui::Role::Tab, "Preview"));
  // Clicking the folder again folds it.
  h.click("file-tree-src");
  assert!(!h.shows(gpui::Role::Button, "login.rs"));
}

#[gpui::test]
fn file_browser_opens_what_react_asks_for(cx: &mut TestAppContext) {
  let (mut h, _) = harness(
    cx,
    serde_json::json!({
      "selectedFile": format!("{BASE}/src/login.rs"),
      "expandedDir": format!("{BASE}/src"),
    }),
  );
  assert_eq!(selected(&mut h), Some(format!("{BASE}/src/login.rs")));
  assert!(h.shows(gpui::Role::Button, "login.rs"));
  h.update(|s| {
    if let View::Workspace(route) = &mut s.view {
      route.file_browser.as_mut().unwrap().selected_file = Some(format!("{BASE}/a.rs"));
    }
  });
  assert_eq!(selected(&mut h), Some(format!("{BASE}/a.rs")));
}

/// Cmd+P names only the file's own folder; the folders above it open too.
#[gpui::test]
fn file_browser_expands_every_folder_above_the_file_it_opens_on(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = harness(
    cx,
    serde_json::json!({
      "selectedFile": format!("{BASE}/.github/workflows/pages.yml"),
      "expandedDir": format!("{BASE}/.github/workflows"),
    }),
  );
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  for name in [".github", "workflows", "pages.yml"] {
    expect(screen.get_by_role(by::role(gpui::Role::Button).name(name))).to_be_visible();
  }
}

/// A file far down a long tree opens with its row on screen.
#[gpui::test]
fn file_browser_scrolls_the_tree_to_the_file_it_opens_on(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = browser_host();
  let root = host.dirs.get_mut(BASE).expect("root");
  root.extend((0..200).map(|i| entry(&format!("dir-{i:03}"), true)));
  let (mut h, _) = workspace_harness(cx, host, browser_route(serde_json::json!({})));
  h.cx.run_until_parked();
  h.update(|s| {
    if let View::Workspace(route) = &mut s.view {
      route.file_browser.as_mut().unwrap().selected_file = Some(format!("{BASE}/src/login.rs"));
    }
  });
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("login.rs"))).to_be_visible();
}

#[gpui::test]
fn file_browser_marks_the_working_copy_changes(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  h.click("file-tree-a.rs");
  let browser = browser(&mut h);
  let added = browser.read_with(&h.cx, |b, _| {
    let mut lines: Vec<u32> = b.marks.added.iter().copied().collect();
    lines.sort();
    lines
  });
  assert_eq!(added, [2, 3]);
}

/// A changed file keeps its name in the neutral text color and gets a
/// named dot after it.
#[gpui::test]
fn file_browser_marks_a_changed_file_with_a_named_dot(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let (mut h, _) = harness(cx, serde_json::json!({}));
  assert!(h.shows(gpui::Role::Button, "a.rs"));
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  expect(screen.get_by_role(by::role(gpui::Role::Image).name("Modified"))).to_be_visible();
}

#[gpui::test]
fn file_browser_shows_binary_and_unreadable_files(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  h.click("file-tree-logo.png");
  assert!(h.shows(gpui::Role::Status, "Binary file - cannot display"));
  assert!(!host.calls().contains(&format!("read file {BASE}/logo.png")));
  h.click("file-tree-gone.txt");
  assert!(h.shows(gpui::Role::Status, "Couldn't read gone.txt"));
  assert!(host
    .calls()
    .contains(&"notify toast Failed to read file".to_string()));
}

#[gpui::test]
fn file_browser_back_hands_the_tab_to_react(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  h.click("file-browser-back");
  h.cx.run_until_parked();
  assert!(h.sent().contains(&press("fileBrowser.back")));
  // React closes it: the Code tab's overview comes back.
  h.update(|s| {
    if let View::Workspace(route) = &mut s.view {
      route.file_browser = None;
    }
  });
  assert!(!h.shows(gpui::Role::Group, "File browser"));
}

fn comment_line_one(h: &mut Harness, text: &str) {
  hover_line(h, "code-line-1");
  h.click("add-comment-1");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Add a comment…"));
  h.cx.simulate_input(text);
  h.click("comment-submit");
  h.cx.executor().advance_clock(Duration::from_millis(500));
  h.cx.run_until_parked();
}

#[gpui::test]
fn file_browser_keeps_comments_and_finishes_the_review(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  show_code(&mut h);
  assert!(!h.shows(gpui::Role::Status, "1 comment pending"));
  comment_line_one(&mut h, "Say who");
  assert!(h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(h.shows(gpui::Role::Button, "Edit comment"));
  let saved: serde_json::Value = serde_json::from_str(
    &host
      .browser_review
      .lock()
      .unwrap()
      .clone()
      .unwrap_or_default(),
  )
  .expect("saved review");
  assert_eq!(saved[0]["file_path"], "README.md", "{saved}");
  assert_eq!(saved[0]["start_line"], 1, "{saved}");
  assert_eq!(saved[0]["text"], "Say who", "{saved}");

  h.click("finish-review");
  assert!(h.shows(gpui::Role::Button, "Plan"));
  h.click("review-plan");
  h.cx.run_until_parked();
  assert!(fields(&h, "fileBrowser.review").is_empty());
  let launches = host.launches.lock().unwrap().clone();
  assert_eq!(launches.len(), 1);
  assert_eq!(launches[0].0.session_name.as_deref(), Some("Code review"));
  assert_eq!(launches[0].0.mode.as_deref(), Some("plan"));
  let markdown = launches[0].0.prompt.clone().unwrap_or_default();
  assert!(markdown.contains("README.md"), "{markdown}");
  assert_eq!(
    host
      .calls()
      .iter()
      .filter(|c| c.starts_with("record review"))
      .count(),
    1
  );
  assert!(markdown.contains("Say who"), "{markdown}");
  assert!(!h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(host
    .calls()
    .contains(&"clear browser review Some(7)".to_string()));
}

/// The home repository has no workspace, yet keeps its comments too.
#[gpui::test]
fn file_browser_keeps_comments_in_the_home_repository(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.loaded.workspace = None;
  let mut a = entry("a.rs", false);
  a.path = "/repo/a.rs".into();
  host.dirs = HashMap::from([("/repo".to_string(), vec![a])]);
  host.file_texts = HashMap::from([("/repo/a.rs".to_string(), "a\nb\nc".into())]);
  let mut route = route_json(None, "main");
  route["code"] = true.into();
  route["frameHeight"] = 120.into();
  route["fileBrowser"] = serde_json::json!({});
  let route = serde_json::from_value(route).expect("home route");
  let (mut h, host) = workspace_harness(cx, host, route);
  h.click("file-tree-a.rs");
  comment_line_one(&mut h, "Say who");
  assert!(h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(host
    .calls()
    .contains(&"save browser review None None".to_string()));
}

/// Zoomed in, the popover still opens under Finish review, right edges
/// aligned, rather than flipping left of the button.
#[gpui::test]
fn file_browser_finish_popover_stays_under_its_button_when_zoomed(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  show_code(&mut h);
  zoom(&mut h, 125);
  comment_line_one(&mut h, "Say who");
  h.click("finish-review");
  assert_right_aligned_under(&mut h, "finish-review", "finish-review-popover");
}

#[gpui::test]
fn file_browser_loads_the_kept_review(cx: &mut TestAppContext) {
  let host = browser_host();
  *host.browser_review.lock().unwrap() = Some(
    serde_json::json!([{
      "id": "c1",
      "file_path": "README.md",
      "hunk_id": "browser",
      "start_line": 2,
      "end_line": 2,
      "line_content": ["Sign in here"],
      "text": "Kept",
      "created_at": "2026-10-19T00:00:00Z"
    }])
    .to_string(),
  );
  let (mut h, _) = workspace_harness(cx, host, browser_route(serde_json::json!({})));
  show_code(&mut h);
  assert!(h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(h.shows(gpui::Role::Button, "Edit comment"));
}

#[gpui::test]
fn file_browser_discards_the_review_after_confirming(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  show_code(&mut h);
  comment_line_one(&mut h, "Drop me");
  h.click("discard-review");
  assert!(h.shows(gpui::Role::Dialog, "Discard review?"));
  h.click("keep-reviewing");
  assert!(!h.shows(gpui::Role::Dialog, "Discard review?"));
  assert!(h.shows(gpui::Role::Status, "1 comment pending"));
  h.click("discard-review");
  h.click("confirm-discard-review");
  assert!(!h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(host
    .calls()
    .contains(&"notify toast Review canceled".to_string()));
}

#[gpui::test]
fn file_browser_finds_text_in_the_open_file(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  h.click("file-tree-src");
  h.click("file-tree-src/login.rs");
  h.click("code-line-1");
  h.cx.simulate_keystrokes("cmd-f");
  assert!(h.shows(gpui::Role::TextInput, "Find"));
  h.cx.simulate_input("login");
  h.cx.executor().advance_clock(Duration::from_millis(150));
  let count = |h: &mut Harness| {
    let browser = browser(h);
    browser.read_with(&h.cx, |b, _| (b.search.current, b.matches.len()))
  };
  assert_eq!(count(&mut h), (0, 2));
  h.cx.simulate_keystrokes("enter");
  assert_eq!(count(&mut h), (1, 2));
  h.click("file-search-next");
  assert_eq!(count(&mut h), (0, 2));
  h.click("file-search-close");
  assert!(!h.shows(gpui::Role::TextInput, "Find"));
}

#[gpui::test]
fn file_browser_finds_text_in_the_markdown_preview(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let (mut h, _) = harness(cx, serde_json::json!({}));
  let count = |h: &mut Harness| {
    h.cx.executor().advance_clock(Duration::from_millis(150));
    let browser = browser(h);
    browser.read_with(&h.cx, |b, _| (b.search.current, b.search.total))
  };
  let screen = h.rendered();
  let user = screen.user();
  user.click(&screen.get_by_role(by::role(Role::Tab).name("Preview")));
  user.keyboard("{Meta>}f{/Meta}");
  let screen = h.rendered();
  let find = screen.get_by_role(by::role(Role::TextInput).name("Find"));
  // The preview's text is searched, not its source: "# Login" shows as "Login".
  screen.user().type_text(&find, "#");
  assert_eq!(count(&mut h), (0, 0));
  let screen = h.rendered();
  let user = screen.user();
  user.clear(&find);
  user.type_text(&find, "in");
  assert_eq!(count(&mut h), (0, 2));
  let screen = h.rendered();
  let user = screen.user();
  user.keyboard("{Enter}");
  assert_eq!(count(&mut h), (1, 2));
  user.click(&screen.get_by_role(by::role(Role::Button).name("Next match")));
  assert_eq!(count(&mut h), (0, 2));
  // Back to the code, the source is searched again, from its first match.
  let browser_group = screen.get_by_role(by::role(Role::Group).name("File browser"));
  user.click(&within(&browser_group).get_by_role(by::role(Role::Tab).name("Code")));
  assert_eq!(count(&mut h), (0, 2));
  let screen = h.rendered();
  let user = screen.user();
  let find = screen.get_by_role(by::role(Role::TextInput).name("Find"));
  user.clear(&find);
  user.type_text(&find, "#");
  assert_eq!(count(&mut h), (0, 1));
  user.click(&screen.get_by_role(by::role(Role::Button).name("Close search")));
  assert!(!h.shows(Role::TextInput, "Find"));
}

#[gpui::test]
fn file_browser_tree_menu_copies_paths(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  h.cx.run_until_parked();
  let at = h
    .cx
    .debug_bounds("file-tree-README.md")
    .expect("row")
    .center();
  h.cx
    .simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
  h.cx
    .simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
  h.pick("Copy relative path");
  assert_eq!(
    h.cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
    Some("README.md")
  );
  assert!(host
    .calls()
    .contains(&"notify toast Relative path copied".to_string()));
}

#[gpui::test]
fn file_lines_show_their_numbers_in_a_gutter(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  show_code(&mut h);
  browser(&mut h);
  let gutter = h.cx.debug_bounds("code-gutter-1").expect("gutter");
  let line = h.cx.debug_bounds("code-line-1").expect("line");
  // Four `ch` of line number, as React's `min-w-[4ch]` gutter.
  assert!(gutter.size.width >= gpui::px(30.), "{gutter:?}");
  assert_eq!(gutter.left(), line.left());
}

#[gpui::test]
fn file_browser_discard_review_keeps_on_escape_and_discards_on_enter(cx: &mut TestAppContext) {
  let (mut h, host) = harness(cx, serde_json::json!({}));
  show_code(&mut h);
  comment_line_one(&mut h, "Drop me");
  h.click("discard-review");
  h.cx.simulate_keystrokes("escape");
  assert!(!h.shows(gpui::Role::Dialog, "Discard review?"));
  assert!(h.shows(gpui::Role::Status, "1 comment pending"));
  h.click("discard-review");
  h.cx.simulate_keystrokes("enter");
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(host
    .calls()
    .contains(&"notify toast Review canceled".to_string()));
}

#[gpui::test]
fn an_unreadable_file_is_an_error_state_with_retry(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let (mut h, host) = harness(cx, serde_json::json!({}));
  h.click("file-tree-gone.txt");
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  expect(screen.get_by_role(by::role(Role::Status).name("Couldn't read gone.txt"))).to_be_visible();
  let reads = || {
    host
      .calls()
      .iter()
      .filter(|c| c.starts_with("read file") && c.ends_with("gone.txt"))
      .count()
  };
  let before = reads();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Retry")));
  h.cx.run_until_parked();
  assert_eq!(reads(), before + 1);
}

/// An added file's dot is the diff tone, not state green.
#[test]
fn added_file_dot_uses_the_diff_tone() {
  use crate::gpui_shell::screen::file_browser::status_dot;
  assert_eq!(
    status_dot("A"),
    Some(crate::gpui_shell::ui::Tone::DiffAdded)
  );
  assert_eq!(
    status_dot("??"),
    Some(crate::gpui_shell::ui::Tone::DiffAdded)
  );
  assert_eq!(
    status_dot("D"),
    Some(crate::gpui_shell::ui::Tone::DiffRemoved)
  );
}

/// The open file's selected lines.
fn line_selection(h: &mut Harness) -> Option<(u32, u32)> {
  let browser = browser(h);
  browser.read_with(&h.cx, |b, _| b.selection)
}

fn bounds_of(h: &mut Harness, id: &str) -> gpui::Bounds<gpui::Pixels> {
  h.cx.run_until_parked();
  h.cx
    .debug_bounds(Box::leak(id.to_owned().into_boxed_str()))
    .expect(id)
}

/// Drags with the left button from `from` to `to`, through `via`.
fn drag(
  h: &mut Harness,
  from: gpui::Point<gpui::Pixels>,
  via: &[gpui::Point<gpui::Pixels>],
  to: gpui::Point<gpui::Pixels>,
) {
  h.cx
    .simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
  for &at in via.iter().chain([&to]) {
    h.cx
      .simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    // Time passes between moves, as under a hand, so timers like selection auto-scroll run.
    h.cx.executor().advance_clock(Duration::from_millis(100));
    h.cx.run_until_parked();
  }
  h.cx
    .simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
  h.cx.run_until_parked();
}

#[gpui::test]
fn file_browser_drag_down_the_line_numbers_selects_lines(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  h.click("file-tree-a.rs");
  let at = |h: &mut Harness, n: u32| bounds_of(h, &format!("code-gutter-{n}")).center();
  let (from, via, to) = (at(&mut h, 1), at(&mut h, 2), at(&mut h, 3));
  drag(&mut h, from, &[via], to);
  assert_eq!(line_selection(&mut h), Some((1, 3)));
  // Picking lines selects no text.
  let text = h.cx.update(gpui_kit::base::TextSelection::selected_text);
  assert_eq!(text, "");
}

#[gpui::test]
fn file_browser_selects_and_copies_code_across_lines(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  h.click("file-tree-a.rs");
  let code = bounds_of(&mut h, "code-body-1");
  let first = bounds_of(&mut h, "code-line-1");
  let second = bounds_of(&mut h, "code-line-2");
  let from = gpui::point(code.left() + gpui::px(1.), first.center().y);
  let to = gpui::point(second.right() - gpui::px(2.), second.center().y);
  drag(&mut h, from, &[], to);
  let screen = h.rendered();
  assert_eq!(screen.user().copy().as_deref(), Some("a\nb"));
  // A text drag picks no lines for a comment.
  assert_eq!(line_selection(&mut h), None);
}

#[gpui::test]
fn file_browser_selects_code_across_lines_after_picking_lines(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  h.click("file-tree-a.rs");
  let at = |h: &mut Harness, n: u32| bounds_of(h, &format!("code-gutter-{n}")).center();
  let (one, two) = (at(&mut h, 1), at(&mut h, 2));
  drag(&mut h, one, &[], two);
  assert_eq!(line_selection(&mut h), Some((1, 2)));
  let code = bounds_of(&mut h, "code-body-1");
  let first = bounds_of(&mut h, "code-line-1");
  let second = bounds_of(&mut h, "code-line-2");
  let from = gpui::point(code.left() + gpui::px(1.), first.center().y);
  let to = gpui::point(second.right() - gpui::px(2.), second.center().y);
  drag(&mut h, from, &[], to);
  let screen = h.rendered();
  assert_eq!(screen.user().copy().as_deref(), Some("a\nb"));
}

#[gpui::test]
fn file_browser_copies_blank_lines_in_a_selection(cx: &mut TestAppContext) {
  let mut host = browser_host();
  host
    .file_texts
    .insert(format!("{BASE}/a.rs"), "a\n\nc".into());
  let (mut h, _) = workspace_harness(cx, host, browser_route(serde_json::json!({})));
  h.click("file-tree-a.rs");
  let code = bounds_of(&mut h, "code-body-1");
  let first = bounds_of(&mut h, "code-line-1");
  let third = bounds_of(&mut h, "code-line-3");
  let from = gpui::point(code.left() + gpui::px(1.), first.center().y);
  let to = gpui::point(third.right() - gpui::px(2.), third.center().y);
  drag(&mut h, from, &[], to);
  let screen = h.rendered();
  assert_eq!(screen.user().copy().as_deref(), Some("a\n\nc"));
}

/// Drags the file tree's edge to `x` from the tree's left.
fn drag_tree_edge(h: &mut Harness, x: f32) {
  let left = bounds_of(h, "file-tree-panel").left();
  let handle = bounds_of(h, "file-tree-resize-handle").center();
  let to = gpui::point(left + gpui::px(x), handle.y);
  let via = handle + (to - handle) * 0.5;
  drag(h, handle, &[via], to);
}

#[gpui::test]
fn file_browser_tree_resizes_by_its_edge_within_bounds(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  let width = |h: &mut Harness| f32::from(bounds_of(h, "file-tree-panel").size.width);
  assert_eq!(width(&mut h), 288.);
  drag_tree_edge(&mut h, 388.);
  assert_eq!(width(&mut h), 388.);

  drag_tree_edge(&mut h, 5.);
  assert_eq!(width(&mut h), 160.);
}

#[gpui::test]
fn file_browser_tree_edge_double_click_resets_the_width(cx: &mut TestAppContext) {
  let (mut h, _) = harness(cx, serde_json::json!({}));
  drag_tree_edge(&mut h, 388.);
  assert_eq!(
    f32::from(bounds_of(&mut h, "file-tree-panel").size.width),
    388.
  );
  let handle = bounds_of(&mut h, "file-tree-resize-handle").center();
  for clicks in 1..=2 {
    h.cx.simulate_event(gpui::MouseDownEvent {
      position: handle,
      button: MouseButton::Left,
      modifiers: Modifiers::none(),
      click_count: clicks,
      first_mouse: false,
    });
    h.cx.simulate_event(gpui::MouseUpEvent {
      position: handle,
      button: MouseButton::Left,
      modifiers: Modifiers::none(),
      click_count: clicks,
    });
  }
  h.cx.run_until_parked();
  assert_eq!(
    f32::from(bounds_of(&mut h, "file-tree-panel").size.width),
    288.
  );
}

/// A README of three blocks: a heading, a paragraph over two lines, a list.
fn preview_harness(cx: &mut TestAppContext) -> (Harness, Arc<FakeHost>) {
  let mut host = browser_host();
  host.file_texts.insert(
    format!("{BASE}/README.md"),
    "# Login\n\nSign in here\nwith a passkey\n\n- one\n- two".into(),
  );
  workspace_harness(cx, host, browser_route(serde_json::json!({})))
}

fn saved_review(host: &FakeHost) -> serde_json::Value {
  serde_json::from_str(
    &host
      .browser_review
      .lock()
      .unwrap()
      .clone()
      .unwrap_or_default(),
  )
  .expect("saved review")
}

#[gpui::test]
fn file_browser_comments_on_a_markdown_block_in_the_preview(cx: &mut TestAppContext) {
  let (mut h, host) = preview_harness(cx);
  assert!(h.shows(gpui::Role::Button, "Block 2"));
  h.click("markdown-block-1");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Add a comment…"));
  h.cx.simulate_input("Mention SSO");
  h.click("comment-submit");
  h.cx.executor().advance_clock(Duration::from_millis(500));
  h.cx.run_until_parked();
  // The comment is on the block's source lines, and shows under it.
  let saved = saved_review(&host);
  assert_eq!(saved[0]["start_line"], 3, "{saved}");
  assert_eq!(saved[0]["end_line"], 4, "{saved}");
  assert_eq!(
    saved[0]["line_content"],
    serde_json::json!(["Sign in here", "with a passkey"]),
    "{saved}"
  );
  assert!(h.shows(gpui::Role::Status, "1 comment pending"));
  assert!(h.shows(gpui::Role::Button, "Edit comment"));
  // The same comment shows on its lines in the code.
  show_code(&mut h);
  assert!(h.shows(gpui::Role::Button, "Edit comment"));
}

#[gpui::test]
fn file_browser_shift_click_comments_on_several_blocks(cx: &mut TestAppContext) {
  let (mut h, host) = preview_harness(cx);
  h.click("markdown-block-0");
  let target = h
    .cx
    .debug_bounds("markdown-block-2")
    .expect("block")
    .center();
  h.cx.simulate_click(target, Modifiers::shift());
  h.cx.run_until_parked();
  h.cx.simulate_input("Whole thing");
  h.click("comment-submit");
  h.cx.executor().advance_clock(Duration::from_millis(500));
  h.cx.run_until_parked();
  let saved = saved_review(&host);
  assert_eq!(saved[0]["start_line"], 1, "{saved}");
  assert_eq!(saved[0]["end_line"], 7, "{saved}");
}
