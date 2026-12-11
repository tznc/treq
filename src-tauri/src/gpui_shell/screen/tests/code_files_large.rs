//! The Code tab and its file browser on a large repository: a root of
//! thousands of entries, a directory as large, a source file near the 1 MB
//! limit, a minified file of one long line and a long README. The tree and
//! the open file are virtual lists, so only the rows on screen are drawn.

use std::{collections::HashMap, time::Duration};

use gpui::{Modifiers, TestAppContext};

use super::changes_large::timed;
use super::*;

const BASE: &str = "/repo/.treq/workspaces/login";

fn env(name: &str, default: usize) -> usize {
  std::env::var(name)
    .ok()
    .and_then(|v| v.parse().ok())
    .unwrap_or(default)
}

/// Entries in the root and in `big/`.
fn entries() -> usize {
  env("PERF_ENTRIES", 5_000)
}

/// Lines of `big.rs`, about 1 MB at the default.
fn file_lines() -> usize {
  env("PERF_FILE_LINES", 12_000)
}

/// Bytes of `min.js`'s one line.
fn minified_len() -> usize {
  env("PERF_MINIFIED", 200_000)
}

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

fn source(lines: usize) -> String {
  (0..lines)
    .map(|i| {
      format!("    let value_{i} = compute(\"item {i}\", {i}).map(|v| v + {i}); // note {i:>6}\n")
    })
    .collect()
}

fn minified(len: usize) -> String {
  let unit = "function a(b,c){return b.map(function(d){return d+c*2})};var e=\"x\";";
  unit.repeat(len / unit.len() + 1)[..len].to_string()
}

fn readme(sections: usize) -> String {
  (0..sections)
    .map(|i| {
      format!(
        "## Section {i} :rocket:\n\nSome **bold** text and `code` with a [link](https://x.dev/{i}).\n\n\
         - item one\n- item two\n\n```rust\nfn f{i}() {{ let x = {i}; }}\n```\n\n<!-- hidden {i} -->\n\n"
      )
    })
    .collect()
}

/// A root of `entries()` files beside `big/` (as many again), `big.rs`,
/// `min.js` and a long `README.md`.
fn large_host() -> FakeHost {
  let mut host = code_host();
  let n = entries();
  let mut root: Vec<_> = (0..n)
    .map(|i| entry(&format!("zz_{i:05}.txt"), false))
    .collect();
  root.extend([
    entry("big", true),
    entry("big.rs", false),
    entry("min.js", false),
    entry("README.md", false),
  ]);
  let big: Vec<_> = (0..n)
    .map(|i| entry(&format!("big/item_{i:05}.rs"), false))
    .collect();
  let readme = readme(env("PERF_README_SECTIONS", 300));
  host.overview.entries = root.clone();
  host.overview.readme = Some(readme.clone());
  host.dirs = HashMap::from([(BASE.to_string(), root), (format!("{BASE}/big"), big)]);
  host.file_texts = HashMap::from([
    (format!("{BASE}/README.md"), readme),
    (format!("{BASE}/big.rs"), source(file_lines())),
    (format!("{BASE}/min.js"), minified(minified_len())),
  ]);
  host
}

fn route(browser: bool) -> ScreenSnapshot {
  let mut route = route_json(Some(7), "main");
  route["code"] = true.into();
  route["frameHeight"] = 120.into();
  if browser {
    route["fileBrowser"] = serde_json::json!({});
  }
  serde_json::from_value(route).expect("code route")
}

fn scroll_by(h: &mut Harness, at: gpui::Point<gpui::Pixels>, n: usize, dy: f32) -> Vec<Duration> {
  (0..n)
    .map(|_| {
      timed(h, |h| {
        h.cx.simulate_event(gpui::ScrollWheelEvent {
          position: at,
          delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
          modifiers: Modifiers::none(),
          touch_phase: gpui::TouchPhase::Moved,
        })
      })
    })
    .collect()
}

#[gpui::test]
fn a_large_root_and_file_draw_only_the_rows_on_screen(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, large_host(), route(true));
  h.cx.run_until_parked();
  let screen = h.rendered();
  gpui_testing_library::expect(
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("big")),
  )
  .to_be_visible();
  assert!(
    screen
      .query_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("zz_04999.txt"))
      .is_none(),
    "far below the window"
  );
  h.click("file-tree-big.rs");
  let screen = h.rendered();
  gpui_testing_library::expect(
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("Line 1")),
  )
  .to_be_visible();
  let last = format!("Line {}", file_lines());
  assert!(screen
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Button).name(last))
    .is_none());
}

#[gpui::test]
fn the_code_tab_draws_the_root_entries_near_the_viewport(cx: &mut TestAppContext) {
  let mut host = large_host();
  host.overview.readme = Some("# Short".into());
  let (mut h, _) = workspace_harness(cx, host, route(false));
  h.cx.run_until_parked();
  let screen = h.rendered();
  gpui_testing_library::expect(
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("zz_00000.txt")),
  )
  .to_be_visible();
  assert!(
    screen
      .query_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("zz_04999.txt"))
      .is_none(),
    "far below the window"
  );
  let first = h.cx.debug_bounds("code-entry-zz_00000.txt").expect("row");
  let second = h.cx.debug_bounds("code-entry-zz_00001.txt").expect("row");
  let third = h.cx.debug_bounds("code-entry-zz_00002.txt").expect("row");
  let at = first.center();
  // Scrolled down, undrawn rows still take their height. A workspace's Code tab draws no README.
  scroll_by(&mut h, at, 150, -2000.);
  let screen = h.rendered();
  gpui_testing_library::expect(
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("zz_04999.txt")),
  )
  .to_be_visible();
  assert!(screen
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("zz_00000.txt"))
    .is_none());
  assert!(screen
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Heading).name("README.md"))
    .is_none());
  // Every row but the first has a top border.
  let pitch = third.top() - second.top();
  let last = h.cx.debug_bounds("code-entry-zz_04999.txt").expect("row");
  let before = h.cx.debug_bounds("code-entry-zz_04998.txt").expect("row");
  assert_eq!(last.top() - before.top(), pitch);
  // Back at the top, the first rows are where they started.
  scroll_by(&mut h, at, 150, 2000.);
  let screen = h.rendered();
  gpui_testing_library::expect(
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("zz_00000.txt")),
  )
  .to_be_visible();
  assert_eq!(h.cx.debug_bounds("code-entry-zz_00000.txt"), Some(first));
}

#[gpui::test]
fn a_long_line_is_drawn(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, large_host(), route(true));
  h.cx.run_until_parked();
  h.click("file-tree-min.js");
  let screen = h.rendered();
  gpui_testing_library::expect(
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("Line 1")),
  )
  .to_be_visible();
}
