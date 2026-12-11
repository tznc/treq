//! The Changes tab on a large working copy: several files of about 500
//! changed lines each, every one expanded. The diff is a virtual list, so
//! only the rows on screen are drawn; jumping to a file, the arrow keys and
//! find still reach rows that are not.

use std::time::{Duration, Instant};

use gpui::{Modifiers, TestAppContext};

use super::*;

pub(super) const FILES: usize = 6;
/// Replaced lines per file: as many removed as added.
const PAIRS: usize = 250;

pub(super) fn pairs() -> usize {
  std::env::var("PERF_PAIRS")
    .ok()
    .and_then(|v| v.parse().ok())
    .unwrap_or(PAIRS)
}

fn line(file: usize, i: usize, new: bool) -> String {
  let value = if new { i * 3 + 1 } else { i * 3 };
  format!(
    "    let value_{i} = compute_{file}(\"item {i}\", {value}).map(|v| v + {value}); // note {i}"
  )
}

/// `FILES` Rust files, each one hunk of `PAIRS` removed and added lines.
pub(super) fn large_host() -> FakeHost {
  let mut host = code_host();
  let files: Vec<_> = (0..FILES)
    .map(|f| {
      serde_json::json!({
        "path": format!("src/module_{f}.rs"),
        "status": "M",
        "previous_path": null,
        "changed_line_count": pairs() * 2,
        "diff_deferred": false,
      })
    })
    .collect();
  let hunks: Vec<_> = (0..FILES)
    .map(|f| {
      let mut lines = Vec::new();
      for chunk in 0..pairs() / 10 {
        for i in chunk * 10..chunk * 10 + 10 {
          lines.push(format!("-{}", line(f, i, false)));
        }
        for i in chunk * 10..chunk * 10 + 10 {
          lines.push(format!("+{}", line(f, i, true)));
        }
        lines.push(format!(" // context {chunk}"));
      }
      let old = lines.iter().filter(|l| !l.starts_with('+')).count();
      let new = lines.iter().filter(|l| !l.starts_with('-')).count();
      serde_json::json!({
        "path": format!("src/module_{f}.rs"),
        "hunks": [{
          "id": "h",
          "header": format!("@@ -1,{old} +1,{new} @@"),
          "lines": lines,
          "patch": "",
        }],
      })
    })
    .collect();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": files,
    "hunks_by_file": hunks,
    "too_large_to_render": false
  }))
  .ok();
  host
}

/// A full frame: the Changes view rendered, laid out and painted again.
pub(super) fn frame(h: &mut Harness) -> Duration {
  h.cx.run_until_parked();
  h.cx.update(|window, cx| {
    let start = Instant::now();
    window.refresh();
    window.draw(cx).clear(cx);
    start.elapsed()
  })
}

pub(super) fn timed(h: &mut Harness, act: impl FnOnce(&mut Harness)) -> Duration {
  let start = Instant::now();
  act(h);
  h.cx.run_until_parked();
  h.cx.update(|window, cx| window.draw(cx).clear(cx));
  start.elapsed()
}

pub(super) fn leak(s: String) -> &'static str {
  Box::leak(s.into_boxed_str())
}

/// The large working copy with every file's diff shown.
pub(super) fn expanded(cx: &mut TestAppContext) -> Harness {
  expanded_with(cx, large_host())
}

pub(super) fn expanded_with(cx: &mut TestAppContext, host: FakeHost) -> Harness {
  let (mut h, _) = workspace_harness(cx, host, changes_route());
  if h.drawn("view-large-changeset") {
    h.click("view-large-changeset");
  }
  // Picking a file in the list shows its diff, however large.
  for f in (0..FILES).rev() {
    h.click(leak(format!("file-row-src/module_{f}.rs")));
  }
  h.cx.run_until_parked();
  h
}

/// What row `l` of file `f`'s hunk reads, its sign first.
fn code(f: usize, l: usize) -> String {
  let (chunk, r) = (l / 21, l % 21);
  match r {
    0..10 => format!("-{}", line(f, chunk * 10 + r, false)),
    10..20 => format!("+{}", line(f, chunk * 10 + r - 10, true)),
    _ => format!(" // context {chunk}"),
  }
}

/// Whether the user sees row `l` of file `f`.
fn shows_line(h: &mut Harness, f: usize, l: usize) -> bool {
  h.shows(gpui::Role::Row, &code(f, l))
}

fn gutter(f: usize, l: usize) -> &'static str {
  leak(format!("gutter-src/module_{f}.rs-0-{l}"))
}

#[gpui::test]
fn a_large_diff_draws_only_the_rows_on_screen(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  assert!(h.shows(gpui::Role::Heading, "src/module_0.rs"));
  assert!(shows_line(&mut h, 0, 0));
  assert!(!shows_line(&mut h, 0, 400), "far below the window");
  assert!(!h.shows(gpui::Role::Heading, "src/module_5.rs"));
}

/// Scrolling draws rows of hunks already highlighted: their spans are
/// read, not looked up again by hashing the whole hunk for every line.
#[gpui::test]
fn scrolling_a_large_diff_highlights_each_hunk_once(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  let at = h
    .cx
    .debug_bounds("changes-diff-list")
    .expect("list")
    .center();
  let before = super::super::highlight::hunk_lookups();
  for _ in 0..5 {
    h.cx.simulate_event(gpui::ScrollWheelEvent {
      position: at,
      delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-100.))),
      modifiers: Modifiers::none(),
      touch_phase: gpui::TouchPhase::Moved,
    });
    frame(&mut h);
  }
  let lookups = super::super::highlight::hunk_lookups() - before;
  assert!(lookups <= FILES, "{lookups} hunk lookups over 5 frames");
}

#[gpui::test]
fn a_large_diff_scrolls_to_a_file_picked_in_the_list(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  h.click("file-row-src/module_4.rs");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Heading, "src/module_4.rs"));
  assert!(shows_line(&mut h, 4, 0));
  assert!(
    !shows_line(&mut h, 0, 0),
    "scrolled away from the first file"
  );
  let card = h
    .cx
    .debug_bounds("file-card-src/module_4.rs")
    .expect("card");
  let list = h.cx.debug_bounds("changes-diff-list").expect("list");
  assert!(
    card.top() >= list.top() && card.top() < list.top() + gpui::px(40.),
    "{card:?} at the top of {list:?}"
  );
}

#[gpui::test]
fn a_large_diff_follows_the_cursor_line_off_screen(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  h.click(gutter(0, 0));
  for _ in 0..120 {
    h.cx.simulate_keystrokes("down");
  }
  h.cx.run_until_parked();
  assert!(shows_line(&mut h, 0, 120), "the cursor's line is drawn");
  assert!(!shows_line(&mut h, 0, 0));
  let line = h.cx.debug_bounds(gutter(0, 120)).expect("line");
  let list = h.cx.debug_bounds("changes-diff-list").expect("list");
  assert!(
    line.top() >= list.top() && line.bottom() <= list.bottom(),
    "{line:?} inside {list:?}"
  );
}

#[gpui::test]
fn a_large_diff_finds_text_on_rows_not_drawn(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  h.click("file-card-src/module_0.rs");
  h.cx.simulate_keystrokes("cmd-f");
  assert!(h.shows(gpui::Role::TextInput, "Find"));
  // Only module 5's last pair has `value_249 = compute_5`.
  h.cx.simulate_input("value_249 = compute_5");
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(150));
  h.cx.run_until_parked();
  // Enter reveals line 249, removed at +9 or added at +19 in the last chunk: either way +19 shows.
  h.cx.simulate_keystrokes("enter");
  h.cx.run_until_parked();
  assert!(
    shows_line(&mut h, 5, 24 * 21 + 19),
    "the match's line is drawn"
  );
  assert!(!shows_line(&mut h, 0, 0));
}

/// The one element of `role` named `name` that the user sees.
fn seen(h: &mut Harness, role: gpui::Role, name: &str) -> gpui_testing_library::Node {
  use gpui_testing_library::{by, prelude::*};
  h.rendered()
    .get_by_role(by::role(role).name(name.to_string()))
}

/// Clicks the element of `role` named `name` that the user sees.
fn click_seen(h: &mut Harness, role: gpui::Role, name: &str) {
  let node = seen(h, role, name);
  h.rendered().user().click(&node);
  h.cx.run_until_parked();
}

/// The line of file `f` in the middle of those the user sees.
fn a_line_of(h: &mut Harness, f: usize) -> gpui_testing_library::Node {
  use gpui_testing_library::{by, prelude::*};
  let file = format!("compute_{f}(");
  let mut lines: Vec<_> = h
    .rendered()
    .query_all_by_role(by::role(gpui::Role::Row))
    .into_iter()
    .filter(|row| row.name().is_some_and(|name| name.contains(&file)))
    .collect();
  assert!(!lines.is_empty(), "no line of file {f} on screen");
  lines.sort_by(|a, b| a.bounds().top().partial_cmp(&b.bounds().top()).unwrap());
  lines.swap_remove(lines.len() / 2)
}

/// Scrolls the diff by `dy` with the pointer over a line of file `f`; a
/// negative `dy` scrolls down.
fn scroll_diff(h: &mut Harness, f: usize, dy: f32) {
  let line = a_line_of(h, f);
  h.rendered().fire_event().scroll(
    &line,
    gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
  );
  h.cx.run_until_parked();
}

#[gpui::test]
fn a_file_header_in_place_is_not_pinned(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  let card = seen(&mut h, gpui::Role::Group, "src/module_0.rs");
  let header = seen(&mut h, gpui::Role::Heading, "src/module_0.rs");
  assert!(
    card.contains(&header),
    "the one header shown is the card's own"
  );
}

#[gpui::test]
fn scrolling_through_a_file_keeps_its_header_in_place(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  scroll_diff(&mut h, 0, -600.);
  assert!(
    !shows_line(&mut h, 0, 0),
    "the card's own header scrolled away"
  );
  let header = seen(&mut h, gpui::Role::Heading, "src/module_0.rs").bounds();
  let line = a_line_of(&mut h, 0);
  let below = line.bounds();
  scroll_diff(&mut h, 0, -200.);
  assert!(line.bounds().top() < below.top(), "the lines scrolled");
  assert_eq!(
    seen(&mut h, gpui::Role::Heading, "src/module_0.rs").bounds(),
    header,
    "the header stays put"
  );
}

#[gpui::test]
fn a_header_scrolled_under_the_pinned_one_shows_once(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  // The card's own header is part way out of the top, under the pinned one.
  scroll_diff(&mut h, 0, -24.);
  seen(&mut h, gpui::Role::Heading, "src/module_0.rs");
  seen(&mut h, gpui::Role::CheckBox, "Viewed src/module_0.rs");
}

#[gpui::test]
fn the_next_file_pushes_the_pinned_header_out(cx: &mut TestAppContext) {
  let mut h = expanded(cx);
  click_seen(&mut h, gpui::Role::Button, "src/module_1.rs");
  // The first file's last lines come back above the second file's card.
  scroll_diff(&mut h, 1, 60.);
  assert!(h.shows(gpui::Role::Heading, "src/module_0.rs"), "pinned");
  scroll_diff(&mut h, 1, -56.);
  assert!(
    !h.shows(gpui::Role::Heading, "src/module_0.rs"),
    "the second file's card pushed it out"
  );
  assert!(h.shows(gpui::Role::Heading, "src/module_1.rs"));
}

#[gpui::test]
fn the_pinned_header_marks_its_file_viewed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, large_host(), changes_route());
  // Past the large-changeset gate, then the first file's diff.
  click_seen(&mut h, gpui::Role::Button, "View changes");
  click_seen(&mut h, gpui::Role::Button, "src/module_0.rs");
  scroll_diff(&mut h, 0, -600.);
  click_seen(&mut h, gpui::Role::CheckBox, "Viewed src/module_0.rs");
  assert!(
    host
      .writes()
      .iter()
      .any(|w| w.starts_with("mark viewed src/module_0.rs ")),
    "{:?}",
    host.writes()
  );
}

/// `count` modified Rust files, `src/f{i}.rs`, one added line each, and the
/// extra `(path, status)` files after them.
fn listed_host(count: usize, extra: &[(&str, &str)]) -> FakeHost {
  let mut host = code_host();
  let paths: Vec<(String, String)> = (0..count)
    .map(|i| (format!("src/f{i}.rs"), "M".to_string()))
    .chain(extra.iter().map(|(p, s)| (p.to_string(), s.to_string())))
    .collect();
  let files: Vec<_> = paths
    .iter()
    .map(|(path, status)| {
      serde_json::json!({
        "path": path, "status": status, "previous_path": null,
        "changed_line_count": 1, "diff_deferred": false,
      })
    })
    .collect();
  let hunks: Vec<_> = paths
    .iter()
    .map(|(path, _)| {
      serde_json::json!({
        "path": path,
        "hunks": [{ "id": "h", "header": "@@ -1 +1,2 @@", "lines": [" a", "+b"], "patch": "" }],
      })
    })
    .collect();
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": files,
    "hunks_by_file": hunks,
    "too_large_to_render": false
  }))
  .ok();
  host
}

#[gpui::test]
fn a_long_file_list_draws_only_the_rows_on_screen(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, listed_host(3_000, &[]), changes_route());
  assert!(h.shows(gpui::Role::Button, "src/f0.rs"));
  assert!(
    !h.shows(gpui::Role::Button, "src/f2999.rs"),
    "far below the window"
  );
  assert!(h.shows(gpui::Role::Button, "Collapse Changes"));
  // Scrolling the list brings the last rows in.
  let toggle = h.cx.debug_bounds("changes-section-toggle").expect("header");
  // Each wheel step moves the list as far as the rows measured so far reach.
  for _ in 0..200 {
    if h.shows(gpui::Role::Button, "src/f2999.rs") {
      break;
    }
    h.cx.simulate_event(gpui::ScrollWheelEvent {
      position: toggle.center() + gpui::point(gpui::px(0.), gpui::px(200.)),
      delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-100_000.))),
      modifiers: Modifiers::none(),
      touch_phase: gpui::TouchPhase::Moved,
    });
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
  }
  let shown: Vec<usize> = (0..3_000)
    .filter(|i| {
      h.cx
        .debug_bounds(leak(format!("file-row-src/f{i}.rs")))
        .is_some()
    })
    .collect();
  assert!(
    shown.contains(&2_999),
    "rows drawn after scrolling: {:?}..{:?}",
    shown.first(),
    shown.last()
  );
  assert!(!h.shows(gpui::Role::Button, "src/f0.rs"));
  // A row picked after scrolling selects that file.
  h.click("file-row-src/f2999.rs");
  assert!(h.cx.debug_bounds("file-row-src/f2999.rs").is_some());
}

#[gpui::test]
fn hunks_of_binary_and_deleted_files_are_not_read(cx: &mut TestAppContext) {
  let host = listed_host(2, &[("logo.png", "M"), ("old.rs", "D")]);
  let (mut h, host) = workspace_harness(cx, host, changes_route());
  assert!(h.shows(gpui::Role::Button, "logo.png"));
  assert!(h.shows(gpui::Role::Button, "old.rs"));
  let reads: Vec<String> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("read hunks"))
    .collect();
  assert_eq!(
    reads,
    vec![r#"read hunks ["src/f0.rs", "src/f1.rs"]"#.to_string()]
  );
}
