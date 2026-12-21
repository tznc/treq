use gpui::TestAppContext;

use super::*;

#[gpui::test]
fn code_tab_draws_files_and_history(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.history = serde_json::from_value(serde_json::json!({
    "commits": [titled("a", "Add the login form"), titled("b", "Check the password")],
    "target_branch": "main",
    "workspace_branch": "feature/login"
  }))
  .ok();
  let (mut h, host) = workspace_harness(cx, host, code_route());
  for (role, name) in [
    (gpui::Role::Group, "Code"),
    (gpui::Role::Toolbar, "Code actions"),
    (gpui::Role::Button, "Start an agent"),
    (gpui::Role::Group, "Description"),
    (gpui::Role::Button, "Go to file"),
    (gpui::Role::Button, "src"),
    (gpui::Role::Button, "README.md"),
    (gpui::Role::Button, "Add the login form"),
    (gpui::Role::Button, "Check the password"),
  ] {
    assert!(h.shows(role, name), "{name}");
  }
  assert!(
    !h.shows(gpui::Role::MultilineTextInput, "Describe a task…"),
    "no inline prompt card"
  );
  let calls = host.calls();
  assert!(
    calls.contains(&"read overview Some(7)".to_string()),
    "{calls:?}"
  );
  assert!(
    calls.iter().any(|c| c.starts_with("read commits Some(7)")),
    "{calls:?}"
  );
}

/// `commit(id, 1, 0)` with its own description, so each row has a name of
/// its own.
fn titled(id: &str, description: &str) -> serde_json::Value {
  let mut c = commit(id, 1, 0);
  c["description"] = description.into();
  c
}

/// Whether the alerts button shows, whatever it counts.
fn offers_alerts(h: &mut Harness) -> bool {
  !h.rendered()
    .query_all_by_role(
      gpui_testing_library::by::role(gpui::Role::Button)
        .name(gpui_testing_library::TextMatch::regex("^Alerts: ")),
    )
    .is_empty()
}

#[gpui::test]
fn code_tab_says_a_remote_file_tree_is_unavailable(cx: &mut TestAppContext) {
  let host = FakeHost {
    failing: vec!["remote_overview"],
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  assert!(h.shows(gpui::Role::Status, "No file tree"));
  assert!(!h.shows(gpui::Role::Status, "No files"));
  assert!(
    h.shows(gpui::Role::Button, "Go to file"),
    "Go to file still opens files"
  );
}

#[gpui::test]
fn code_tab_says_when_commits_fail_to_load(cx: &mut TestAppContext) {
  let host = FakeHost {
    history: None,
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  assert!(
    h.shows(gpui::Role::Status, "Couldn't load commits"),
    "not stuck on Loading commits..."
  );
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Commit read error"));
  h.click("code-history-show-error");
  assert!(
    h.shows(gpui::Role::MultilineTextInput, "Commit read error"),
    "Show error opens the error"
  );
  assert!(!h.shows(gpui::Role::Button, "work"), "no commit rows");
}

#[gpui::test]
fn code_tab_hands_navigation_to_react(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.click("code-entry-src");
  h.click("commit-item-b");
  h.click("code-go-to-file");
  h.cx.run_until_parked();
  assert_eq!(
    fields(&h, "code.open"),
    vec![serde_json::json!({"name": "src", "isDirectory": true})]
  );
  assert_eq!(fields(&h, "code.commit"), vec![serde_json::json!("b")]);
  assert!(h.sent().contains(&press("code.filePicker")));
}

fn home_code_route() -> ScreenSnapshot {
  let mut route = route_json(None, "main");
  route["code"] = true.into();
  serde_json::from_value(route).expect("home route")
}

#[gpui::test]
fn code_tab_lists_submodules_with_their_pin_and_syncs_them_on_request(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.loaded.workspace = None;
  host.overview.entries.push(crate::core::WorkspaceEntry {
    name: "vendor/lib".into(),
    path: "/repo/vendor/lib".into(),
    is_directory: true,
    modified_at: None,
    submodule_pin: Some("abcdef0123456789".into()),
    submodule_synced: Some(false),
    status: None,
  });
  let (mut h, host) = workspace_harness(cx, host, home_code_route());
  assert!(h.shows(gpui::Role::Group, "Submodule vendor/lib"));
  h.click("submodule-sync-vendor/lib");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .contains(&"sync submodule vendor/lib true".to_string()),
    "{:?}",
    host.writes()
  );
}

/// Draws the window once without running the reads a route change started,
/// so the frame shows what a user sees before they land.
fn draw_now(h: &mut Harness) {
  h.cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui::test]
fn code_tab_draws_what_it_read_when_returning_to_it(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  assert!(h.shows(gpui::Role::Group, "Description"));
  h.update(|s| s.view = commits_route().view);
  assert!(h.shows(gpui::Role::Group, "Commits"));
  h.update(|s| s.view = code_route().view);
  draw_now(&mut h);
  assert!(h.cx.debug_bounds("workspace-description").is_some());
  assert!(h.cx.debug_bounds("workspace-overview-skeleton").is_none());
}

#[gpui::test]
fn switching_workspaces_keeps_the_last_one_drawn_until_the_next_loads(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  assert!(h.shows(gpui::Role::Group, "Description"));
  h.update(|s| {
    let mut route = route_json(Some(8), "main");
    route["code"] = true.into();
    route["frameHeight"] = 120.into();
    s.view = serde_json::from_value::<ScreenSnapshot>(route)
      .expect("route")
      .view;
  });
  draw_now(&mut h);
  for selector in [
    "workspace-title",
    "workspace-tab-row",
    "workspace-description",
  ] {
    assert!(h.cx.debug_bounds(selector).is_some(), "{selector}");
  }
  assert!(h.cx.debug_bounds("workspace-overview-skeleton").is_none());
}

#[gpui::test]
fn code_tab_saves_the_description(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  h.click("workspace-description-edit");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Workspace description"));
  h.cx.simulate_input("!");
  h.click("workspace-description-save");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .iter()
      .any(|c| c.starts_with("set description 7 ") && c.contains('!')),
    "{:?}",
    host.writes()
  );
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Workspace description"));
}

#[gpui::test]
fn code_tab_saves_the_description_on_secondary_enter(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  h.click("workspace-description-edit");
  h.cx.simulate_input("!");
  h.cx.simulate_keystrokes("secondary-enter");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .iter()
      .any(|c| c.starts_with("set description 7 ") && c.contains('!')),
    "{:?}",
    host.writes()
  );
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Workspace description"));
}

/// A workspace not opened from a PR may still have one on its branch.
#[gpui::test]
fn code_tab_sends_a_saved_description_to_the_pr(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  h.click("workspace-description-edit");
  h.cx.simulate_input("!");
  h.click("workspace-description-save");
  h.cx.run_until_parked();
  assert!(
    host.writes().contains(&"push to PR 7".to_string()),
    "{:?}",
    host.writes()
  );
}

/// PR #42's record for `code_host`'s workspace: its description still the
/// PR's, or edited since.
fn synced(description: bool) -> Option<crate::local_db::PrSyncRecord> {
  let text = if description {
    "Fix the login flow"
  } else {
    "The PR body"
  };
  let title = code_host().loaded.workspace.map(|ws| ws.title);
  Some(crate::local_db::PrSyncRecord {
    pr_number: 42,
    title,
    description: Some(text.into()),
  })
}

/// Hands the Code tab `code_host`'s workspace with another description, as
/// the window's listing does after an edit.
fn show_description(h: &mut Harness, description: &str) {
  h.screen.update(&mut h.cx, |screen, cx| {
    let code = screen
      .workspace
      .as_ref()
      .unwrap()
      .read(cx)
      .code
      .clone()
      .unwrap();
    code.update(cx, |view, cx| {
      let mut parent = view.parent.clone();
      if let Some(ws) = parent.workspace.as_mut() {
        ws.description = Some(description.into());
      }
      view.set_parent(parent, false, cx);
    });
  });
}

#[gpui::test]
fn code_tab_says_the_description_follows_the_pr(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(true),
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Label, "Synced with PR #42"));
  assert!(!h.shows(gpui::Role::MenuItem, "Save local version"));
}

#[gpui::test]
fn code_tab_more_menu_rereads_the_pr_while_synced(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(true),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  // No Sync buttons: the actions live in the description's menu.
  assert!(!h.shows(gpui::Role::Button, "Sync"));
  h.click("workspace-description-more");
  h.cx.run_until_parked();
  // In sync: only the re-read, nothing to resolve.
  assert!(!h.shows(gpui::Role::MenuItem, "Save local version"));
  h.click("workspace-pr-refresh");
  h.cx.run_until_parked();
  assert!(
    host.writes().contains(&"refresh PR 7".to_string()),
    "{:?}",
    host.writes()
  );
  assert!(h.shows(gpui::Role::Label, "Synced with PR #42"));
}

/// PR #42 with a locally edited description: `code_tab`'s harness, the
/// description's menu open.
fn open_sync_menu(cx: &mut TestAppContext) -> (Harness, std::sync::Arc<FakeHost>) {
  let host = FakeHost {
    pr_sync: synced(false),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Label, "Synced with PR #42"));
  // No status text: the Local draft tab's pip and tooltip say it.
  assert!(!h.shows(gpui::Role::Label, "Not synced with PR #42"));
  assert!(h.shows(
    gpui::Role::Image,
    "Local draft, sent to PR #42 on your next push"
  ));
  let pip = h.cx.debug_bounds("workspace-about-tab-draft-dot").unwrap();
  let draft_tab = h.cx.debug_bounds("workspace-about-tab-draft").unwrap();
  assert!(
    pip.left() >= draft_tab.left() && pip.right() <= draft_tab.right(),
    "{pip:?} {draft_tab:?}"
  );
  assert!(!h.shows(gpui::Role::Button, "Sync"));
  // Header above the description, edit and menu at its right.
  let header = h.cx.debug_bounds("workspace-pr-header").unwrap();
  let more = h.cx.debug_bounds("workspace-description-more").unwrap();
  let edit = h.cx.debug_bounds("workspace-description-edit").unwrap();
  let text = h.cx.debug_bounds("workspace-description").unwrap();
  // Edit, then the menu at the far right.
  assert!(edit.right() <= more.left(), "{edit:?} {more:?}");
  for b in [more, edit] {
    assert!(
      b.top() >= header.top() && b.bottom() <= header.bottom(),
      "{b:?} {header:?}"
    );
  }
  assert!(header.bottom() <= text.top(), "{header:?} {text:?}");
  // The Local draft / GitHub tabs share the header row.
  let tabs = h.cx.debug_bounds("workspace-about-tabs").unwrap();
  assert!(
    tabs.top() >= header.top() && tabs.bottom() <= header.bottom(),
    "{tabs:?} {header:?}"
  );
  assert!(tabs.right() <= edit.left(), "{tabs:?} {edit:?}");
  assert!(!h.shows(gpui::Role::MenuItem, "Save local version"));
  h.click("workspace-description-more");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::MenuItem, "Sync with GitHub"));
  assert!(h.shows(gpui::Role::MenuItem, "Save local version"));
  assert!(h.shows(gpui::Role::MenuItem, "Save GitHub version"));
  (h, host)
}

#[gpui::test]
fn code_tab_sync_menu_saves_the_local_version(cx: &mut TestAppContext) {
  let (mut h, host) = open_sync_menu(cx);
  h.click("workspace-description-sync-local");
  h.cx.run_until_parked();
  assert!(
    host.writes().contains(&"push to PR 7".to_string()),
    "{:?}",
    host.writes()
  );
  assert!(!host.writes().iter().any(|w| w.starts_with("resync")));
}

#[gpui::test]
fn code_tab_sync_menu_saves_the_github_version(cx: &mut TestAppContext) {
  let (mut h, host) = open_sync_menu(cx);
  h.click("workspace-description-sync-github");
  h.cx.run_until_parked();
  assert!(
    host.writes().contains(&"resync from PR 7".to_string()),
    "{:?}",
    host.writes()
  );
  assert!(!host.writes().iter().any(|w| w.starts_with("push")));
}

#[gpui::test]
fn code_tab_rereads_pr_sync_when_the_description_changes(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(true),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  let reads = || {
    host
      .calls()
      .iter()
      .filter(|c| c.as_str() == "read pr sync")
      .count()
  };
  let before = reads();
  show_description(&mut h, "Copied from the PR");
  h.cx.run_until_parked();
  assert!(reads() > before, "{:?}", host.calls());
}

#[gpui::test]
fn code_tab_shows_github_beside_a_local_draft(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(false),
    pr_text: Some(("Login fix on GitHub".into(), "The PR body".into())),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  // The draft shows first, editable.
  assert!(h.shows(gpui::Role::Tab, "Local draft") && h.shows(gpui::Role::Tab, "GitHub"));
  assert!(h.shows(gpui::Role::Button, "Edit description"));
  assert!(!h.shows(gpui::Role::Group, "Pull request on GitHub"));
  h.click("workspace-about-tab-github");
  assert!(h.shows(gpui::Role::Group, "Pull request on GitHub"));
  assert!(!h.shows(gpui::Role::Button, "Edit description"));
  assert!(host.calls().contains(&"read pr text".to_string()));
  // The menu shows under either tab.
  assert!(h.shows(gpui::Role::Button, "More description actions"));
  h.click("workspace-about-tab-draft");
  assert!(h.shows(gpui::Role::Button, "Edit description"));
}

#[gpui::test]
fn code_tab_has_no_tabs_without_a_draft(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(true),
    pr_text: Some(("t".into(), "b".into())),
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Tab, "GitHub"));
  assert!(h.shows(gpui::Role::Button, "Edit description"));
}

#[gpui::test]
fn the_about_card_keeps_the_description_but_not_the_title(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.cx.run_until_parked();
  let card = h.cx.debug_bounds("workspace-about").expect("card");
  let title = h.cx.debug_bounds("workspace-title").expect("title");
  let text = h.cx.debug_bounds("workspace-description").expect("text");
  assert!(card.contains(&text.center()));
  assert!(!card.intersects(&title), "{card:?} {title:?}");
}

#[gpui::test]
fn no_about_card_without_a_description_or_pull_request(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, feature_host(), code_route());
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Group, "Code"));
  assert!(!h.shows(gpui::Role::Group, "About"));
}

#[gpui::test]
fn the_title_edits_in_the_header_on_any_tab(cx: &mut TestAppContext) {
  let mut route = route_json(Some(7), "main");
  route["tab"] = "commits".into();
  let route = serde_json::from_value(route).expect("route");
  let (mut h, host) = workspace_harness(cx, feature_host(), route);
  h.click("workspace-title-edit");
  h.cx.simulate_input("!");
  h.click("workspace-title-save");
  h.cx.run_until_parked();
  assert!(
    host.writes().iter().any(|c| c.starts_with("set title 7 ")),
    "{:?}",
    host.writes()
  );
}

#[gpui::test]
fn code_tab_saves_a_pr_description_to_the_pr(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(true),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.click("workspace-description-edit");
  h.cx.simulate_input("!");
  h.click("workspace-description-save");
  h.cx.run_until_parked();
  let writes = host.writes();
  assert!(
    writes.iter().any(|c| c.starts_with("set description 7 "))
      && writes.contains(&"push to PR 7".to_string()),
    "{writes:?}"
  );
}

#[gpui::test]
fn code_tab_saves_a_pr_title_as_a_local_draft(cx: &mut TestAppContext) {
  let host = FakeHost {
    pr_sync: synced(true),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.click("workspace-title-edit");
  h.cx.simulate_input("!");
  h.click("workspace-title-save-menu");
  h.click("workspace-title-save-draft");
  h.cx.run_until_parked();
  let writes = host.writes();
  assert!(
    writes.iter().any(|c| c.starts_with("set title 7 ")),
    "{writes:?}"
  );
  assert!(!writes.contains(&"push to PR 7".to_string()), "{writes:?}");
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Workspace title"));
}

#[gpui::test]
fn code_tab_offers_no_draft_without_a_pr(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.click("workspace-description-edit");
  assert!(!h.shows(gpui::Role::Button, "More save options"));
}

#[gpui::test]
fn code_tab_shows_no_sync_note_without_a_pr(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Label, "Synced with PR #42"));
  assert!(!h.shows(gpui::Role::Button, "Sync"));
  assert!(!h.shows(gpui::Role::Label, "Not synced with PR #42"));
}

#[gpui::test]
fn the_header_shows_the_title_in_place_of_the_branch(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.cx.run_until_parked();
  let title = h.cx.debug_bounds("workspace-title").expect("title");
  let header = h.cx.debug_bounds("workspace-header").expect("header");
  assert!(header.contains(&title.center()), "{header:?} {title:?}");
  let branch = h.cx.debug_bounds("workspace-branch").expect("branch");
  assert!(
    !header.intersects(&branch),
    "the branch moved to the stack card"
  );
}

#[gpui::test]
fn the_header_title_copies_the_part_dragged_over(cx: &mut TestAppContext) {
  use gpui::{Modifiers, MouseButton};
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.cx.run_until_parked();
  let text = h
    .cx
    .debug_bounds("workspace-title-text")
    .expect("title text");
  let y = text.center().y;
  let (start, end) = (
    gpui::point(text.left() + gpui::px(1.), y),
    gpui::point(text.center().x, y),
  );
  h.cx
    .simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
  h.cx
    .simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
  h.cx
    .simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
  h.cx.simulate_keystrokes(if cfg!(target_os = "macos") {
    "cmd-c"
  } else {
    "ctrl-c"
  });
  h.cx.run_until_parked();
  let copied = h.cx.read_from_clipboard().and_then(|c| c.text());
  let copied = copied.as_deref().unwrap_or_default();
  assert!(
    !copied.is_empty() && copied.len() < "Add login".len() && "Add login".starts_with(copied),
    "copied {copied:?}"
  );
}

#[gpui::test]
fn code_tab_saves_the_title(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  h.click("workspace-title-edit");
  assert!(h.shows(gpui::Role::MultilineTextInput, "Workspace title"));
  h.cx.simulate_input("!");
  h.click("workspace-title-save");
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .iter()
      .any(|c| c.starts_with("set title 7 ") && c.contains('!')),
    "{:?}",
    host.writes()
  );
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Workspace title"));
}

#[gpui::test]
fn code_tab_discards_title_edits_on_cancel_and_escape(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  h.click("workspace-title-edit");
  h.cx.simulate_input("!");
  h.click("workspace-title-cancel");
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Workspace title"));
  h.click("workspace-title-edit");
  h.cx.simulate_input("!");
  h.cx.simulate_keystrokes("escape");
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Workspace title"));
  assert!(
    !host.writes().iter().any(|c| c.starts_with("set title")),
    "{:?}",
    host.writes()
  );
}

#[gpui::test]
fn code_tab_warns_when_rebase_held_for_a_dirty_parent(cx: &mut TestAppContext) {
  let host = FakeHost {
    rebase_hold: Some(crate::core::rebase_guard::RebaseHold::ParentDirty {
      branch: "feature/base".into(),
    }),
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  assert!(h.shows(
    gpui::Role::Alert,
    "Rebase skipped: feature/base has uncommitted changes"
  ));
  assert!(!h.shows(
    gpui::Role::Alert,
    "Rebase skipped: main diverged from origin"
  ));
}

#[gpui::test]
fn code_tab_warns_when_rebase_held_for_diverged_target(cx: &mut TestAppContext) {
  let host = FakeHost {
    rebase_hold: Some(crate::core::rebase_guard::RebaseHold::TargetDiverged {
      bookmark: "main".into(),
    }),
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  assert!(h.shows(
    gpui::Role::Alert,
    "Rebase skipped: main diverged from origin"
  ));
  assert!(!h.shows(
    gpui::Role::Alert,
    "Rebase skipped: feature/base has uncommitted changes"
  ));
}

#[gpui::test]
fn code_tab_notes_a_rebase_onto_a_stale_target(cx: &mut TestAppContext) {
  let host = FakeHost {
    rebase_hold: Some(crate::core::rebase_guard::RebaseHold::StaleTarget {
      error: "offline".into(),
    }),
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  assert!(h.shows(gpui::Role::Alert, "Rebased without fetching"));
}

#[gpui::test]
fn code_tab_shows_no_rebase_warning_without_a_hold(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  assert!(
    h.rendered()
      .query_all_by_role(
        gpui_testing_library::by::role(gpui::Role::Alert)
          .name(gpui_testing_library::TextMatch::regex("^Rebase"))
      )
      .is_empty(),
    "no rebase alerts"
  );
  assert!(host.calls().contains(&"read rebase hold 7".to_string()));
  assert!(!offers_alerts(&mut h), "no alerts, no status button");
}

#[gpui::test]
fn code_tab_agent_button_opens_the_agent_prompt(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.click("code-agent");
  h.cx.run_until_parked();
  assert!(h.sent().contains(&press("code.agentPrompt")));
}

#[gpui::test]
fn home_code_tab_has_the_action_row_and_no_prompt_card(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.loaded.workspace = None;
  let (mut h, _) = workspace_harness(cx, host, home_code_route());
  assert!(h.shows(gpui::Role::Toolbar, "Code actions"));
  assert!(h.shows(gpui::Role::Button, "Start an agent"));
  assert!(h.shows(gpui::Role::Button, "Go to file"));
  assert!(!h.shows(gpui::Role::MultilineTextInput, "Describe a task…"));
}

#[gpui::test]
fn code_tab_gathers_its_alerts_behind_the_status_button(cx: &mut TestAppContext) {
  let mut host = FakeHost {
    rebase_hold: Some(crate::core::rebase_guard::RebaseHold::StaleTarget {
      error: "offline".into(),
    }),
    ..code_host()
  };
  host
    .loaded
    .status
    .as_mut()
    .expect("code host reads a status")
    .conflicted_files = vec!["README.md".into()];
  let (mut h, _) = workspace_harness(cx, host, code_route());
  assert!(offers_alerts(&mut h));
  assert!(
    !h.shows(gpui::Role::Alert, "1 file has conflicts"),
    "alerts wait in the popover"
  );
  assert!(!h.shows(gpui::Role::Alert, "Rebased without fetching"));
  h.click("code-status");
  assert!(h.shows(gpui::Role::Dialog, "Alerts"));
  assert!(h.shows(gpui::Role::Alert, "1 file has conflicts"));
  assert!(h.shows(gpui::Role::Alert, "Rebased without fetching"));
  h.click("code-view-conflicts");
  h.cx.run_until_parked();
  assert_eq!(
    fields(&h, "workspace.tab"),
    vec![serde_json::json!("changes")]
  );
}

#[gpui::test]
fn code_tab_offers_archive_when_the_branch_was_deleted_on_remote(cx: &mut TestAppContext) {
  let host = FakeHost {
    branch_deleted: true,
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  assert!(
    !h.shows(gpui::Role::Alert, "Branch deleted on remote"),
    "alerts wait in the popover"
  );
  h.click("code-status");
  assert!(h.shows(gpui::Role::Alert, "Branch deleted on remote"));
  h.click("code-branch-deleted-archive");
  h.cx.run_until_parked();
  assert!(host.calls().contains(&"archive workspace 7".to_string()));
}

#[gpui::test]
fn code_tab_shows_no_deleted_branch_alert_while_the_branch_exists(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  assert!(!offers_alerts(&mut h), "no alerts, no status button");
  assert!(host.calls().contains(&"read branch deleted 7".to_string()));
}

/// Trunk commits sit under one "On main (read-only)" divider, not an
/// "Immutable" pill on every row.
#[gpui::test]
fn code_tab_groups_trunk_commits_under_a_read_only_divider(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut host = code_host();
  let mut target = titled("t", "Release 1.2");
  target["on_target_only"] = true.into();
  target["is_immutable"] = true.into();
  host.history = serde_json::from_value(serde_json::json!({
    "commits": [commit("a", 10, 4), target],
    "target_branch": "main",
    "workspace_branch": "feature/login"
  }))
  .ok();
  let (mut h, _) = workspace_harness(cx, host, code_route());
  assert!(h.shows(gpui::Role::Button, "Release 1.2"));
  let screen = h.rendered();
  expect(screen.get_by_text("On main (read-only)")).to_be_visible();
  assert!(screen.query_by_text("Recent on main").is_none());
  assert!(screen.query_by_text("Immutable").is_none());
}

/// The deleted-branch alert's Archive has a name of its own, apart from
/// the header's Archive for a merged pull request.
#[gpui::test]
fn the_deleted_branch_alert_names_its_archive_button(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let host = FakeHost {
    branch_deleted: true,
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("Archive workspace")))
    .to_be_visible();
}

#[gpui::test]
fn a_failed_read_shows_errors_not_empty_boxes(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let host = FakeHost {
    history: None,
    failing: vec!["overview"],
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Status).name("Couldn't load commits"))).to_be_visible();
  expect(screen.get_by_role(by::role(Role::Status).name("Can't show this workspace's files")))
    .to_be_visible();
  assert!(screen.query_by_text("No files found").is_none());
  assert!(screen.query_by_text("No README.md found").is_none());
}

/// The user can't fix an unreadable checkout, so the files panel explains
/// it in plain words, offers no Retry, and keeps the raw error behind
/// "Show error".
#[gpui::test]
fn the_files_panel_error_is_plain_with_show_error_and_no_retry(cx: &mut TestAppContext) {
  use gpui::Role;
  use gpui_testing_library::prelude::*;
  let raw = "No such file or directory (os error 2)";
  let host = FakeHost {
    failing: vec!["overview"],
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Status, "Can't show this workspace's files"));
  assert!(
    !h.shows(gpui::Role::Button, "Retry"),
    "no Retry in the files panel"
  );
  assert!(!h.shows(gpui::Role::MultilineTextInput, "File read error"));
  {
    let screen = h.rendered();
    expect(screen.get_by_role(by::role(Role::Status).name("Can't show this workspace's files")))
      .to_be_visible();
    expect(screen.get_by_text("Its folder is missing or can't be read.")).to_be_visible();
    assert!(
      screen
        .query_by_role(by::role(Role::Button).name("Retry"))
        .is_none(),
      "no Retry button"
    );
    assert!(
      screen.query_by_text(raw).is_none(),
      "no raw IO text in the panel"
    );
    expect(screen.get_by_role(by::role(Role::Button).name("Show error"))).to_be_visible();
  }
  h.click("code-files-show-error");
  h.cx.run_until_parked();
  assert!(
    h.shows(gpui::Role::MultilineTextInput, "File read error"),
    "Show error opens the error"
  );
  let screen = h.rendered();
  assert_eq!(
    screen
      .get_by_label_text("File read error")
      .value()
      .as_deref(),
    Some(raw),
    "the popover holds the raw error"
  );
}

#[gpui::test]
fn the_commits_panel_error_has_show_error_but_no_retry_or_message(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let host = FakeHost {
    history: None,
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Status, "Couldn't load commits"));
  assert!(h.shows(gpui::Role::Button, "Show error"));
  assert!(
    !h.shows(gpui::Role::Button, "Retry"),
    "no Retry in the Commits panel"
  );
  let screen = h.rendered();
  assert!(screen.query_by_text("could not be read").is_none());
  assert!(screen
    .query_by_text("Its commit history could not be read.")
    .is_none());
}

#[gpui::test]
fn a_workspace_code_tab_draws_no_readme(cx: &mut TestAppContext) {
  let host = code_host();
  assert!(host.overview.readme.is_some(), "the overview has a readme");
  let (mut h, _) = workspace_harness(cx, host, code_route());
  assert!(h.shows(gpui::Role::Group, "Code"));
  assert!(!h.shows(gpui::Role::Group, "README"));
  assert!(!h.shows(gpui::Role::Status, "No README.md"));
}

#[gpui::test]
fn a_workspace_code_tab_draws_no_missing_readme_box(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.overview.readme = None;
  let (mut h, _) = workspace_harness(cx, host, code_route());
  assert!(h.shows(gpui::Role::Group, "Code"));
  assert!(!h.shows(gpui::Role::Status, "No README.md"));
}

#[gpui::test]
fn the_home_code_view_still_draws_the_readme(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.loaded.workspace = None;
  let (mut h, _) = workspace_harness(cx, host, home_code_route());
  assert!(h.shows(gpui::Role::Group, "README"));
}

fn history_width(h: &mut Harness) -> f32 {
  h.cx.run_until_parked();
  f32::from(
    h.cx
      .debug_bounds("code-history")
      .expect("history drawn")
      .size
      .width,
  )
}

fn history_handle(h: &mut Harness) -> gpui::Point<gpui::Pixels> {
  h.cx
    .debug_bounds("code-history-resize")
    .expect("handle drawn")
    .center()
}

#[gpui::test]
fn dragging_the_history_edge_resizes_it_within_bounds(cx: &mut TestAppContext) {
  use super::changes_screen::drag_mouse;
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  assert_eq!(history_width(&mut h), 240.);
  let right = h.cx.debug_bounds("code-history").expect("drawn").right();

  let handle = history_handle(&mut h);
  drag_mouse(
    &mut h,
    handle,
    gpui::point(right - gpui::px(360.), handle.y),
  );
  assert_eq!(history_width(&mut h), 360.);

  let handle = history_handle(&mut h);
  drag_mouse(&mut h, handle, gpui::point(right - gpui::px(20.), handle.y));
  assert_eq!(history_width(&mut h), 220.);

  let handle = history_handle(&mut h);
  h.cx.simulate_event(gpui::MouseDownEvent {
    position: handle,
    button: gpui::MouseButton::Left,
    modifiers: gpui::Modifiers::none(),
    click_count: 2,
    first_mouse: false,
  });
  h.cx.simulate_event(gpui::MouseUpEvent {
    position: handle,
    button: gpui::MouseButton::Left,
    modifiers: gpui::Modifiers::none(),
    click_count: 2,
  });
  assert_eq!(history_width(&mut h), 240.);
}

#[gpui::test]
fn the_history_width_is_saved_and_restored(cx: &mut TestAppContext) {
  use super::changes_screen::drag_mouse;
  let (mut h, host) = workspace_harness(cx, code_host(), code_route());
  let right = h.cx.debug_bounds("code-history").expect("drawn").right();
  let handle = history_handle(&mut h);
  drag_mouse(
    &mut h,
    handle,
    gpui::point(right - gpui::px(300.), handle.y),
  );
  h.cx.run_until_parked();
  assert_eq!(host.setting("code_history_width").as_deref(), Some("300"));

  let host = code_host();
  host
    .settings
    .lock()
    .unwrap()
    .insert("code_history_width".into(), Some("410".into()));
  let (mut h, _) = workspace_harness(cx, host, code_route());
  assert_eq!(history_width(&mut h), 410.);
}

#[gpui::test]
fn wide_code_tab_puts_files_beside_the_description_within_a_max_width(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.cx
    .simulate_resize(gpui::size(gpui::px(2400.), gpui::px(900.)));
  h.cx.run_until_parked();
  let main = h.cx.debug_bounds("code-main").expect("main column");
  let side = h.cx.debug_bounds("code-side").expect("side column");
  let about = h.cx.debug_bounds("workspace-about").expect("description");
  assert!(
    main.contains(&about.center()),
    "description sits in the main column"
  );
  assert!(
    side.left() >= main.right(),
    "files sit right of the main column"
  );
  assert!(
    side.size.width < main.size.width,
    "the side column is the thinner one"
  );
  let content = h.cx.debug_bounds("code-content").expect("content");
  assert!(f32::from(content.size.width) <= 1280., "{content:?}");
}

#[gpui::test]
fn narrow_code_tab_stacks_files_below_the_description(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  h.cx
    .simulate_resize(gpui::size(gpui::px(900.), gpui::px(900.)));
  h.cx.run_until_parked();
  let main = h.cx.debug_bounds("code-main").expect("main column");
  let side = h.cx.debug_bounds("code-side").expect("side column");
  assert!(
    side.top() >= main.bottom(),
    "files wrap below: {main:?} {side:?}"
  );
}
