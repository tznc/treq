//! Chaos tests for the move-aware diff: random clicks on its buttons, links
//! and lines, keys, scrolls, resizes and zoom over a diff that moves, merges
//! and splits code, checking after every step that the tab still shows its
//! diff, at most one block history is open and nothing changed the repository.
//!
//! `PROPTEST_CASES` sets how many cases run and `SEED` the run; a failure
//! prints the shrunk step list.

use gpui::proptest::{collection::vec, prelude::*};
use gpui_testing_library::{by, prelude::*};

use super::*;
use crate::gpui_shell::fuzz;

#[derive(Debug, Clone)]
enum Chaos {
  /// A click on the nth control drawn (buttons, links and lines), counting
  /// round.
  Click(usize),
  ShiftClick(usize),
  Key(&'static str),
  /// The wheel over the diff, by this many pixels (down is negative).
  Scroll(i32),
  Resize(u16, u16),
  /// The rem size, in percent.
  Zoom(u16),
}

const KEYS: &[&str] = &[
  "escape",
  "enter",
  "up",
  "down",
  "shift-down",
  "pagedown",
  "home",
  "end",
  "cmd-f",
  "c",
];

fn chaos() -> impl Strategy<Value = Chaos> {
  prop_oneof![
    6 => (0usize..400).prop_map(Chaos::Click),
    2 => (0usize..400).prop_map(Chaos::ShiftClick),
    3 => gpui::proptest::sample::select(KEYS).prop_map(Chaos::Key),
    2 => (-3000i32..3000).prop_map(Chaos::Scroll),
    1 => (600u16..1800, 400u16..1200).prop_map(|(w, h)| Chaos::Resize(w, h)),
    1 => gpui::proptest::sample::select(&[60u16, 100, 150, 200][..]).prop_map(Chaos::Zoom),
  ]
}

fn signed(sign: char, lines: &[String]) -> Vec<String> {
  lines.iter().map(|l| format!("{sign}{l}")).collect()
}

fn block(name: &str, n: usize) -> Vec<String> {
  (0..n)
    .map(|i| format!("pub fn {name}_{i}(value: u32) -> u32 {{ value * {i} + {i} }}"))
    .collect()
}

/// `github.rs` moves `matches` into `filters.rs`, edited; deleted
/// `labels.rs` merges into `filters.rs`; deleted `monitor.rs` splits into
/// three new files.
fn host() -> FakeHost {
  let mut host = code_host();
  let matches = block("matches", 5);
  let mut edited = matches.clone();
  edited[1] = edited[1].replace("value * 1", "value * 10");
  let labels = block("label", 6);
  let (a, b, c) = (block("poll", 4), block("report", 4), block("watch", 4));
  let monitor: Vec<String> = [a.clone(), b.clone(), c.clone()].concat();
  let added_filters: Vec<String> = [edited, labels.clone()].concat();
  let hunk = |header: &str, lines: Vec<String>| serde_json::json!({"id": header, "header": header, "lines": lines, "patch": ""});
  let file = |path: &str, status: &str, n: usize| serde_json::json!({"path": path, "status": status, "previous_path": null, "changed_line_count": n, "diff_deferred": false});
  host.working = serde_json::from_value(serde_json::json!({
    "committed_files": [],
    "uncommitted_files": [
      file("github.rs", "M", 5), file("filters.rs", "M", 11), file("labels.rs", "D", 6),
      file("monitor.rs", "D", 12), file("poll.rs", "A", 4), file("report.rs", "A", 4), file("watch.rs", "A", 4)
    ],
    "hunks_by_file": [
      {"path": "github.rs", "hunks": [hunk("@@ -10,5 +10,0 @@", signed('-', &matches))]},
      {"path": "filters.rs", "hunks": [hunk("@@ -2,0 +3,11 @@", signed('+', &added_filters))]},
      {"path": "labels.rs", "hunks": [hunk("@@ -1,6 +0,0 @@", signed('-', &labels))]},
      {"path": "monitor.rs", "hunks": [hunk("@@ -1,12 +0,0 @@", signed('-', &monitor))]},
      {"path": "poll.rs", "hunks": [hunk("@@ -0,0 +1,4 @@", signed('+', &a))]},
      {"path": "report.rs", "hunks": [hunk("@@ -0,0 +1,4 @@", signed('+', &b))]},
      {"path": "watch.rs", "hunks": [hunk("@@ -0,0 +1,4 @@", signed('+', &c))]}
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

/// Every control drawn in the diff and the block history, top to bottom:
/// the rest of the window (sync, push, the sidebar) is not this feature's.
fn controls(h: &mut Harness) -> Vec<gpui_testing_library::Node> {
  let screen = h.rendered();
  let mut areas: Vec<gpui::Bounds<gpui::Pixels>> =
    h.cx.debug_bounds("changes-diff-list").into_iter().collect();
  areas.extend(
    screen
      .query_all_by_role(by::role(gpui::Role::Region).name("Block history"))
      .iter()
      .map(|n| n.bounds()),
  );
  let inside = |b: gpui::Bounds<gpui::Pixels>| areas.iter().any(|a| a.contains(&b.center()));
  let mut nodes: Vec<_> = [gpui::Role::Button, gpui::Role::Link, gpui::Role::Row]
    .into_iter()
    .flat_map(|role| screen.query_all_by_role(by::role(role)))
    .filter(|n| n.bounds().size.width > gpui::px(0.) && inside(n.bounds()))
    .collect();
  nodes.sort_by(|a, b| {
    (a.bounds().top(), a.bounds().left())
      .partial_cmp(&(b.bounds().top(), b.bounds().left()))
      .expect("finite")
  });
  nodes
}

fn act(h: &mut Harness, step: &Chaos, log: &mut Vec<String>) {
  match *step {
    Chaos::Click(n) | Chaos::ShiftClick(n) => {
      let nodes = controls(h);
      if nodes.is_empty() {
        return;
      }
      let node = &nodes[n % nodes.len()];
      log.push(format!("{step:?} -> {:?}", node.name()));
      let screen = h.rendered();
      let user = screen.user();
      let shift = matches!(step, Chaos::ShiftClick(_));
      if shift {
        user.keyboard("{Shift>}");
      }
      user.click(node);
      if shift {
        user.keyboard("{/Shift}");
      }
    }
    Chaos::Key(keys) => {
      log.push(format!("{step:?}"));
      h.cx.simulate_keystrokes(keys);
    }
    Chaos::Scroll(dy) => {
      log.push(format!("{step:?}"));
      if let Some(list) = h.cx.debug_bounds("changes-diff-list") {
        h.cx.simulate_event(gpui::ScrollWheelEvent {
          position: list.center(),
          delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy as f32))),
          modifiers: gpui::Modifiers::none(),
          touch_phase: gpui::TouchPhase::Moved,
        });
      }
    }
    Chaos::Resize(w, hh) => {
      log.push(format!("{step:?}"));
      h.cx
        .simulate_resize(gpui::size(gpui::px(w as f32), gpui::px(hh as f32)));
    }
    Chaos::Zoom(z) => {
      log.push(format!("{step:?}"));
      h.cx.update(|window, _| {
        window.set_rem_size(gpui::px(crate::gpui_shell::ui::BASE_REM * z as f32 / 100.));
        window.refresh();
      });
    }
  }
  h.cx.run_until_parked();
  h.cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn check(h: &mut Harness, host: &FakeHost, log: &[String]) {
  let screen = h.rendered();
  let panels = screen.query_all_by_role(by::role(gpui::Role::Region).name("Block history"));
  assert!(
    panels.len() <= 1,
    "{} block histories after {log:#?}",
    panels.len()
  );
  if let Some(list) = h.cx.debug_bounds("changes-diff-list") {
    if list.size.height > gpui::px(200.) && list.size.width > gpui::px(200.) {
      // Lines are rows; file headers and closed moved blocks are buttons.
      let shown = controls(h)
        .iter()
        .any(|r| r.bounds().bottom() > list.top() && r.bounds().top() < list.bottom());
      assert!(shown, "the diff is blank: {list:?} after {log:#?}");
    }
  }
  let writes: Vec<String> = host
    .writes()
    .into_iter()
    // What one click may do: read history, open a link, start a review,
    // mark a file viewed, say so in a toast.
    .filter(|c| {
      ![
        "line history",
        "open ",
        "launch ",
        "notify ",
        "mark viewed",
        "unmark viewed",
        "set setting",
      ]
      .iter()
      .any(|ok| c.starts_with(ok))
    })
    .collect();
  assert!(writes.is_empty(), "wrote {writes:?} after {log:#?}");
}

#[test]
fn the_move_aware_diff_survives_chaos() {
  fuzz::check(
    "the_move_aware_diff_survives_chaos",
    8,
    vec(chaos(), 1..20),
    |cx, steps| {
      let (mut h, host) = workspace_harness(cx, host(), changes_route());
      let mut log = Vec::new();
      check(&mut h, &host, &log);
      for step in &steps {
        if std::env::var_os("CHAOS_TRACE").is_some() {
          eprintln!("chaos step {step:?}");
        }
        act(&mut h, step, &mut log);
        check(&mut h, &host, &log);
      }
    },
  );
}

/// Found by chaos: with the block history open at 150%, the header's
/// "moved in from" label ran under the Viewed checkbox, so clicking it
/// marked the file viewed.
#[gpui::test]
fn header_labels_stay_clear_of_the_header_controls(cx: &mut gpui::TestAppContext) {
  let (mut h, _) = workspace_harness(cx, host(), changes_route());
  // Picking a line docks the block history, which narrows the diff.
  {
    let screen = h.rendered();
    let line = screen.get_by_role(
      by::role(gpui::Role::Button).name("Line 3 of filters.rs, moved from github.rs line 10"),
    );
    screen.user().click(&line);
  }
  h.cx.run_until_parked();
  assert!(h
    .rendered()
    .query_by_role(by::role(gpui::Role::Region).name("Block history"))
    .is_some());
  for zoom in [100u16, 150, 200] {
    h.cx.update(|window, _| {
      window.set_rem_size(gpui::px(
        crate::gpui_shell::ui::BASE_REM * zoom as f32 / 100.,
      ));
      window.refresh();
    });
    h.cx.run_until_parked();
    h.cx.update(|window, cx| window.draw(cx).clear(cx));
    let mut checked = 0;
    for _ in 0..30 {
      for (path, from) in [("poll.rs", "monitor.rs"), ("filters.rs", "github.rs")] {
        let (Some(label), Some(viewed)) = (
          h.cx.debug_bounds(leak(format!("moved-in-{path}-{from}"))),
          h.cx.debug_bounds(leak(format!("viewed-{path}"))),
        ) else {
          continue;
        };
        checked += 1;
        let right = h
          .cx
          .debug_bounds(leak(format!("add-file-comment-{path}")))
          .map_or(viewed.left(), |b| b.left());
        assert!(
          label.size.width == gpui::px(0.) || label.right() <= right,
          "at {zoom}% {path}'s label {label:?} runs under the header controls from {right:?}"
        );
      }
      let Some(list) = h.cx.debug_bounds("changes-diff-list") else {
        break;
      };
      h.cx.simulate_event(gpui::ScrollWheelEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-150.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
      });
      h.cx.run_until_parked();
      h.cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert!(checked > 0, "no header label drawn at {zoom}%");
    let Some(list) = h.cx.debug_bounds("changes-diff-list") else {
      continue;
    };
    h.cx.simulate_event(gpui::ScrollWheelEvent {
      position: list.center(),
      delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(100_000.))),
      modifiers: gpui::Modifiers::none(),
      touch_phase: gpui::TouchPhase::Moved,
    });
    h.cx.run_until_parked();
  }
}

fn leak(s: String) -> &'static str {
  Box::leak(s.into_boxed_str())
}
