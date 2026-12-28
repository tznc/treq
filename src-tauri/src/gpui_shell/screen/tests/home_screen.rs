use gpui::TestAppContext;

use super::*;

const WORKSPACE_JSON: &str = r#"{
  "header": {
    "branch": "feature/login",
    "title": "Add login",
    "home": false,
    "linear": {"key": "ENG-12", "url": "https://linear.app/t/ENG-12", "title": "Login"},
    "target": {"branch": "main", "loading": false, "disabled": false},
    "homeTarget": null,
    "stack": {"tooltip": "Stack a new workspace on feature/login"},
    "push": null,
    "viewPr": {"number": 42, "state": "OPEN", "draft": false},
    "createPr": null,
    "statusLoading": false,
    "sync": {"ahead": 2, "behind": 0, "disabled": false, "spinning": false},
    "checks": {"status": "passed", "count": "7/7 checks passed", "name": "Checks: Treq 3/3, GitHub 4/4"},
    "merge": {"passing": true, "disabled": false, "tooltip": null},
    "details": true,
    "more": {"disabled": false}
  },
  "tabRow": {
    "tab": "overview",
    "commits": {"kind": "count", "count": 2, "tone": "muted"},
    "changes": {"count": 5, "tone": "uncommitted"},
    "logs": false,
    "busy": null,
    "loc": {"insertions": 12, "deletions": 4}
  }
}"#;

#[test]
fn workspace_header_is_what_react_drew() {
  let expected: workspace::Workspace = serde_json::from_str(WORKSPACE_JSON).expect("parse");
  let (header, tab_row) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &feature_loaded(),
    &open_pr(),
    workspace_data::Pending::None,
  );
  assert_eq!(header, expected.header);
  assert_eq!(tab_row, expected.tab_row);
}

/// A push, from the header or from "Commit and push", spins Sync.
#[test]
fn workspace_header_spins_sync_while_pushing() {
  let (header, _) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &feature_loaded(),
    &open_pr(),
    workspace_data::Pending::Push,
  );
  let sync = header.sync.expect("sync");
  assert!(sync.spinning && sync.disabled);
}

/// The header's own Sync spins it.
#[test]
fn workspace_header_spins_sync_while_syncing() {
  let (header, _) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &feature_loaded(),
    &open_pr(),
    workspace_data::Pending::Sync,
  );
  let sync = header.sync.expect("sync");
  assert!(sync.spinning && sync.disabled);
}

/// A sync the header didn't start (the sidebar's menu, opening the
/// repository) spins it too.
#[test]
fn workspace_header_spins_sync_while_the_repo_syncs_elsewhere() {
  let loaded = workspace_data::Loaded {
    syncing: true,
    ..feature_loaded()
  };
  let (header, _) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &loaded,
    &open_pr(),
    workspace_data::Pending::None,
  );
  let sync = header.sync.expect("sync");
  assert!(sync.spinning && sync.disabled);
}

/// A sync started elsewhere redraws the header of its repository's
/// windows only, from what they already read: nothing reads again.
#[gpui::test]
fn workspace_header_follows_syncs_of_its_own_repository(cx: &mut TestAppContext) {
  use crate::gpui_shell::screen::workspace::RemoteSyncing;
  use gpui_testing_library::{by, expect};
  let (mut h, host) = workspace_harness(cx, feature_host(), workspace_route());
  let reads = || {
    host
      .calls()
      .iter()
      .filter(|c| c.starts_with("read workspace"))
      .count()
  };
  let before = reads();
  let sync = |h: &mut Harness| {
    h.rendered()
      .get_by_role(by::role(gpui::Role::Button).name("Sync with remote: 2 to push"))
  };
  h.cx
    .update(|_, cx| cx.set_global(RemoteSyncing(["/other".to_string()].into())));
  h.cx.run_until_parked();
  expect(sync(&mut h)).to_be_enabled();
  h.cx
    .update(|_, cx| cx.set_global(RemoteSyncing(["/repo".to_string()].into())));
  h.cx.run_until_parked();
  expect(sync(&mut h)).to_be_disabled();
  h.cx.update(|_, cx| cx.set_global(RemoteSyncing::default()));
  h.cx.run_until_parked();
  expect(sync(&mut h)).to_be_enabled();
  assert_eq!(reads(), before, "a sync's start and end read nothing again");
}

#[test]
fn workspace_header_shows_the_home_ref_the_sidebar_shows() {
  let mut json = route_json(None, "main");
  json["homeRef"] = "65a12f90fd6d".into();
  let route: ScreenSnapshot = serde_json::from_value(json).expect("route");
  let (header, _) = workspace_data::workspace_view(
    route_of(&route),
    &workspace_data::Loaded::default(),
    &workspace_data::PrCache::default(),
    workspace_data::Pending::None,
  );
  assert_eq!(header.branch, "65a12f90fd6d");
  assert!(
    header.home_target.is_none(),
    "home is not on a feature branch"
  );
}

#[test]
fn workspace_header_offers_the_home_rebase() {
  let route: ScreenSnapshot = serde_json::from_value(route_json(None, "feat/home")).expect("route");
  let loaded = workspace_data::Loaded {
    home_ahead: 2,
    ..Default::default()
  };
  let (header, _) = workspace_data::workspace_view(
    route_of(&route),
    &loaded,
    &workspace_data::PrCache::default(),
    workspace_data::Pending::None,
  );
  assert!(header.home);
  assert_eq!(header.branch, "feat/home");
  let target = header.home_target.expect("home target");
  assert_eq!(
    target.rebase.expect("rebase").tooltip,
    "Rebase feat/home onto main (2 new commits)"
  );
  assert_eq!(
    header.stack.expect("stack").tooltip,
    "Create a workspace from feat/home"
  );
}

#[gpui::test]
fn workspace_header_sends_what_it_does_not_do_itself(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, feature_host(), workspace_route());
  for selector in [
    "workspace-view-pr",
    "workspace-view-pr-menu",
    "workspace-merge",
    "workspace-more",
  ] {
    h.click(selector);
  }
  h.click("workspace-linear");
  h.cx.run_until_parked();
  // View PR and More run in GPUI (`workspace/actions.rs`).
  assert_eq!(h.sent(), vec![press("workspace.merge")]);
  assert_eq!(
    host.writes(),
    vec![
      "notify open",
      "open https://github.com/tznc/treq/pull/42",
      "open https://linear.app/t/ENG-12",
    ]
  );
}

#[gpui::test]
fn workspace_header_github_buttons_copy_their_link(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, feature_host(), workspace_route());
  let pr = "https://github.com/tznc/treq/pull/42";
  for (selector, url) in [
    ("workspace-view-pr", pr.to_string()),
    ("workspace-view-pr-menu", pr.to_string()),
    ("workspace-checks", format!("{pr}/checks")),
  ] {
    h.right_click(selector);
    h.pick("Copy GitHub link");
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(url.as_str()), "{selector}");
  }
  h.right_click("workspace-view-pr");
  h.pick("Copy Treq link");
  let copied = h.cx.read_from_clipboard().and_then(|c| c.text());
  assert_eq!(
    copied.as_deref(),
    Some("https://treq.dev/open/pr/tznc/treq/42")
  );
  assert!(h.sent().is_empty());
  assert_eq!(host.writes(), vec!["notify toast Link copied"; 4]);
}

#[gpui::test]
fn workspace_header_pr_menu_closes_the_pr(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, feature_host(), workspace_route());
  h.right_click("workspace-view-pr");
  h.pick("Close pull request");
  h.cx.run_until_parked();
  assert!(h.sent().is_empty());
  let writes = host.writes();
  assert_eq!(
    writes[..2],
    ["close pr 42", "notify toast Pull request closed",]
  );
}

#[gpui::test]
fn workspace_header_pr_menu_reopens_a_closed_pr(cx: &mut TestAppContext) {
  let mut host = feature_host();
  if let Some(Some(pr)) = host.pr.pr.as_mut() {
    pr.state = "CLOSED".into();
  }
  let (mut h, host) = workspace_harness(cx, host, workspace_route());
  h.right_click("workspace-view-pr");
  h.pick("Reopen pull request");
  h.cx.run_until_parked();
  assert!(h.sent().is_empty());
  let writes = host.writes();
  assert_eq!(
    writes[..2],
    ["reopen pr 42", "notify toast Pull request reopened"]
  );
}

#[gpui::test]
fn workspace_header_pr_menu_marks_a_draft_ready(cx: &mut TestAppContext) {
  let mut host = feature_host();
  if let Some(Some(pr)) = host.pr.pr.as_mut() {
    pr.is_draft = true;
  }
  let (mut h, host) = workspace_harness(cx, host, workspace_route());
  h.right_click("workspace-view-pr");
  h.pick("Mark ready for review");
  h.cx.run_until_parked();
  assert!(h.sent().is_empty());
  let writes = host.writes();
  assert_eq!(
    writes[..2],
    [
      "mark pr 42 ready",
      "notify toast Pull request ready for review"
    ]
  );
}

#[gpui::test]
fn workspace_header_syncs_itself(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, feature_host(), workspace_route());
  h.click("workspace-sync");
  h.cx.run_until_parked();
  assert!(h.sent().is_empty());
  assert_eq!(
    host.writes(),
    vec![
      "sync Some(7)",
      "notify toast Sync failed",
      "notify workspaceChanged",
    ]
  );
  // The revision bump on `workspaceChanged` rereads the header, so the header adds no read itself.
  let reads = host
    .calls()
    .iter()
    .filter(|c| c.starts_with("read workspace "))
    .count();
  assert_eq!(reads, 1);
}

fn in_sync_loaded() -> workspace_data::Loaded {
  let mut loaded = feature_loaded();
  if let Some(status) = loaded.status.as_mut() {
    status.remote_sync = crate::core::workspaces::RemoteSyncStatus::InSync;
  }
  loaded
}

#[test]
fn workspace_header_shows_sync_when_the_branch_matches_its_remote() {
  let (header, _) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &in_sync_loaded(),
    &open_pr(),
    workspace_data::Pending::None,
  );
  let sync = header.sync.expect("sync");
  assert_eq!((sync.ahead, sync.behind), (0, 0));
}

#[test]
fn workspace_header_shows_sync_when_the_branch_is_not_on_the_remote() {
  let mut loaded = in_sync_loaded();
  if let Some(w) = loaded.workspace.as_mut() {
    w.not_on_remote = true;
  }
  let (header, _) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &loaded,
    &open_pr(),
    workspace_data::Pending::None,
  );
  assert!(header.sync.expect("sync").not_on_remote);
}

#[test]
fn workspace_header_sync_carries_the_last_rebase_onto_the_target() {
  let mut loaded = feature_loaded();
  if let Some(w) = loaded.workspace.as_mut() {
    w.metadata = Some(r#"{"last_rebased_at":"2026-11-27T09:00:00Z"}"#.into());
  }
  let (header, _) = workspace_data::workspace_view(
    route_of(&workspace_route()),
    &loaded,
    &open_pr(),
    workspace_data::Pending::None,
  );
  assert_eq!(
    header.sync.expect("sync").rebased,
    Some(workspace::Rebased {
      target: "main".into(),
      at: "2026-11-27T09:00:00Z".into(),
    })
  );
}

#[gpui::test]
fn workspace_header_draws_no_sync_pip_when_in_sync(cx: &mut TestAppContext) {
  let host = FakeHost {
    loaded: in_sync_loaded(),
    pr: open_pr(),
    ..FakeHost::default()
  };
  let (mut h, _) = workspace_harness(cx, host, workspace_route());
  let screen = h.rendered();
  gpui_testing_library::expect(screen.get_by_role(
    gpui_testing_library::by::role(gpui::Role::Button).name("Sync with remote: Up to date"),
  ))
  .to_be_visible();
  h.cx.run_until_parked();
  assert!(h.cx.debug_bounds("workspace-sync-pip").is_none());
}

#[gpui::test]
fn workspace_header_draws_the_sync_pip_when_out_of_sync(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, feature_host(), workspace_route());
  h.rendered();
  h.cx.run_until_parked();
  assert!(h.cx.debug_bounds("workspace-sync-pip").is_some());
}

fn refreshed_prs(host: &FakeHost) -> Vec<String> {
  host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("refresh pr status"))
    .collect()
}

/// A sync's push starts new checks on GitHub a moment later: the poller
/// reads the branch's pull request again then, not on its next round.
#[gpui::test]
fn workspace_header_reads_checks_again_a_moment_after_a_sync(cx: &mut TestAppContext) {
  let host = FakeHost {
    synced: true,
    ..feature_host()
  };
  let (mut h, host) = workspace_harness(cx, host, workspace_route());
  h.click("workspace-sync");
  h.cx.run_until_parked();
  assert!(
    refreshed_prs(&host).is_empty(),
    "GitHub has no new checks yet"
  );
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_secs(5));
  h.cx.run_until_parked();
  assert_eq!(refreshed_prs(&host), ["refresh pr status feature/login"]);
}

#[gpui::test]
fn workspace_header_leaves_checks_after_a_failed_or_remote_sync(cx: &mut TestAppContext) {
  // A local sync that fails, then a remote repository's that succeeds.
  for remote in [false, true] {
    let host = FakeHost {
      synced: remote,
      react_actions: remote,
      ..feature_host()
    };
    let (mut h, host) = workspace_harness(cx, host, workspace_route());
    h.click("workspace-sync");
    h.cx.run_until_parked();
    h.cx
      .executor()
      .advance_clock(std::time::Duration::from_secs(5));
    h.cx.run_until_parked();
    assert!(refreshed_prs(&host).is_empty());
  }
}

#[gpui::test]
fn workspace_header_reads_again_when_the_model_refreshes(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, feature_host(), workspace_route());
  let screen = h.rendered();
  gpui_testing_library::expect(screen.get_by_role(
    gpui_testing_library::by::role(gpui::Role::Button).name("Sync with remote: 2 to push"),
  ))
  .to_be_visible();
  h.update(|s| s.dark = true);
  h.update(|s| match &mut s.view {
    View::Workspace(route) => route.revision = 3,
    _ => unreachable!(),
  });
  h.cx.run_until_parked();
  let reads: Vec<_> = host
    .calls()
    .into_iter()
    .filter(|c| c.starts_with("read workspace "))
    .collect();
  assert_eq!(reads, vec!["read workspace 0", "read workspace 3"]);
  assert!(host.calls().contains(&"read pr feature/login".to_string()));
}

#[gpui::test]
fn workspace_tabs_switch_through_react(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, feature_host(), workspace_route());
  use gpui_testing_library::{by, expect, TextMatch};
  let screen = h.rendered();
  let count = || TextMatch::regex(r"^\d+(, uncommitted changes)?$");
  for tab in ["Commits", "Changes"] {
    let tab = screen.get_by_role(by::role(gpui::Role::Tab).name(tab));
    expect(
      screen
        .within(&tab)
        .get_by_role(by::role(gpui::Role::Image).name(count())),
    )
    .to_be_visible();
  }
  expect(screen.get_by_role(
    by::role(gpui::Role::Image).name(TextMatch::regex(r"^\d+ lines added, \d+ lines removed$")),
  ))
  .to_be_visible();
  assert!(screen
    .query_by_role(by::role(gpui::Role::Tab).name("Logs"))
    .is_none());
  h.click("workspace-tab-changes");
  h.cx.run_until_parked();
  assert_eq!(h.sent(), vec![field("workspace.tab", "changes".into())]);
}

#[gpui::test]
fn home_workspace_opens_the_branch_switcher(cx: &mut TestAppContext) {
  let route = serde_json::from_value(route_json(None, "main")).expect("route");
  let (mut h, _) = workspace_harness(cx, FakeHost::default(), route);
  h.click("workspace-branch");
  h.cx.run_until_parked();
  assert_eq!(h.sent(), vec![press("workspace.branchSwitcher")]);
}

/// Home's header has no New workspace… button.
#[gpui::test]
fn home_header_has_no_new_workspace_button(cx: &mut TestAppContext) {
  let route = serde_json::from_value(route_json(None, "main")).expect("route");
  let (mut h, _) = workspace_harness(cx, FakeHost::default(), route);
  h.cx.run_until_parked();
  assert!(h.cx.debug_bounds("workspace-stack").is_none());
}

/// A repeat hover-enter, as a popup window opening can send, keeps a shown
/// header tooltip instead of hiding and reopening it in a loop.
#[gpui::test]
fn a_repeat_hover_keeps_a_shown_header_tooltip(cx: &mut TestAppContext) {
  use crate::gpui_shell::popup::PopupRequest;
  let mut host = feature_host();
  if let Some(status) = host.loaded.status.as_mut() {
    status.conflicted_files = vec!["src/a.rs".into()];
  }
  let (mut h, _) = workspace_harness(cx, host, workspace_route());
  h.cx.run_until_parked();
  let at = h
    .cx
    .debug_bounds("workspace-merge")
    .expect("merge")
    .center();
  h.cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(300));
  h.cx.run_until_parked();
  let workspace = h
    .screen
    .read_with(&h.cx, |screen, _| screen.workspace.clone())
    .expect("workspace");
  let key = workspace
    .read_with(&h.cx, |view, _| view.shown_tooltip())
    .expect("a shown tooltip");
  workspace.update(&mut h.cx, |view, cx| {
    view.hover_tooltip(key.clone(), true, cx)
  });
  h.cx.run_until_parked();
  assert_eq!(
    workspace.read_with(&h.cx, |view, _| view.shown_tooltip()),
    Some(key)
  );
  assert!(!h.popups.borrow().contains(&PopupRequest::HideTooltip));
}

#[gpui::test]
fn a_disabled_merge_button_says_why_first(cx: &mut TestAppContext) {
  use crate::gpui_shell::popup::{PopupRequest, TooltipContent};
  let mut host = feature_host();
  if let Some(status) = host.loaded.status.as_mut() {
    status.conflicted_files = vec!["src/a.rs".into(), "src/b.rs".into()];
  }
  let (mut h, _) = workspace_harness(cx, host, workspace_route());
  h.cx.run_until_parked();
  let at = h
    .cx
    .debug_bounds("workspace-merge")
    .expect("merge")
    .center();
  h.cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(300));
  h.cx.run_until_parked();
  let popups = h.popups.borrow();
  let text = popups
    .iter()
    .rev()
    .find_map(|p| match p {
      PopupRequest::ShowTooltip {
        content: TooltipContent::Text(text),
        ..
      } => Some(text.to_string()),
      _ => None,
    })
    .expect("a tooltip on the disabled Merge… button");
  assert!(text.starts_with("Resolve conflicts to merge"), "{text}");
}

fn home_route_on(home_branch: &str, default_branch: &str) -> ScreenSnapshot {
  let mut json = route_json(None, home_branch);
  json["defaultBranch"] = default_branch.into();
  serde_json::from_value(json).expect("route")
}

#[test]
fn workspace_header_shows_no_target_at_home_on_the_repo_default_branch() {
  let route = home_route_on("master", "master");
  let (header, _) = workspace_data::workspace_view(
    route_of(&route),
    &workspace_data::Loaded::default(),
    &workspace_data::PrCache::default(),
    workspace_data::Pending::None,
  );
  assert_eq!(header.branch, "master");
  assert!(header.home_target.is_none(), "master is the default branch");
}

#[test]
fn workspace_header_offers_the_home_rebase_onto_the_repo_default_branch() {
  let route = home_route_on("feat/home", "master");
  let loaded = workspace_data::Loaded {
    home_ahead: 1,
    ..Default::default()
  };
  let (header, _) = workspace_data::workspace_view(
    route_of(&route),
    &loaded,
    &workspace_data::PrCache::default(),
    workspace_data::Pending::None,
  );
  let target = header.home_target.expect("home target");
  assert_eq!(target.branch, "master");
  assert_eq!(
    target.rebase.expect("rebase").tooltip,
    "Rebase feat/home onto master (1 new commit)"
  );
}

#[test]
fn a_workspace_without_a_target_compares_with_the_repo_default_branch() {
  let mut row: crate::local_db::Workspace =
    serde_json::from_value(workspace_row("master")).expect("row");
  row.target_branch = None;
  assert!(!workspace_data::has_committed_changes(&row, "master"));
  assert!(workspace_data::has_committed_changes(&row, "main"));
}
