use crate::gpui_shell::test_helpers::WindowHarness;
use std::{cell::RefCell, rc::Rc};

use gpui::{px, Entity, Modifiers, TestAppContext, VisualTestContext};

use super::*;
use crate::local_db::SessionLink;

fn row(id: i64, title: &str, depth: u32) -> SidebarRow {
  SidebarRow {
    id,
    title: title.into(),
    name: None,
    depth,
    selected: false,
    conflicted: false,
    status: None,
    pr: None,
    review: None,
    target: None,
    archiving: false,
    exiting: false,
    archived: false,
    path: format!("/wt/{title}"),
  }
}

fn pr_row(id: i64, depth: u32, pr: Option<PrState>) -> SidebarRow {
  let mut r = row(id, &format!("b{id}"), depth);
  r.pr = pr;
  r
}

fn ids(rows: &[SidebarRow]) -> Vec<i64> {
  rows.iter().map(|r| r.id).collect()
}

#[test]
fn open_pr_first_moves_open_prs_up_stably() {
  let rows = vec![
    pr_row(1, 0, None),
    pr_row(2, 0, Some(PrState::Open)),
    pr_row(3, 0, None),
    pr_row(4, 0, Some(PrState::Open)),
  ];
  assert_eq!(ids(&open_pr_first(rows)), [2, 4, 1, 3]);
}

#[test]
fn open_pr_first_counts_drafts_but_not_merged_or_closed() {
  let rows = vec![
    pr_row(1, 0, Some(PrState::Merged)),
    pr_row(2, 0, Some(PrState::Closed)),
    pr_row(3, 0, Some(PrState::Draft)),
    pr_row(4, 0, None),
  ];
  assert_eq!(ids(&open_pr_first(rows)), [3, 1, 2, 4]);
}

#[test]
fn open_pr_first_keeps_stacks_together_by_root() {
  let rows = vec![
    pr_row(1, 0, None),
    pr_row(2, 1, Some(PrState::Open)),
    pr_row(3, 0, Some(PrState::Open)),
    pr_row(4, 1, None),
    pr_row(5, 2, None),
    pr_row(6, 0, None),
  ];
  let sorted = open_pr_first(rows);
  assert_eq!(ids(&sorted), [3, 4, 5, 1, 2, 6]);
  assert_eq!(
    sorted.iter().map(|r| r.depth).collect::<Vec<_>>(),
    [0, 1, 2, 0, 1, 0]
  );
}

#[test]
fn open_pr_first_ranks_a_merged_root_by_the_stack_it_still_carries() {
  let rows = vec![
    pr_row(1, 0, Some(PrState::Open)),
    pr_row(2, 0, Some(PrState::Merged)),
    pr_row(3, 1, Some(PrState::Open)),
    pr_row(4, 0, None),
  ];
  assert_eq!(ids(&open_pr_first(rows)), [1, 2, 3, 4]);
}

fn snapshot(workspaces: Vec<SidebarRow>) -> SidebarSnapshot {
  SidebarSnapshot {
    repo_name: "treq".into(),
    settings_open: false,
    github: false,
    linear: None,
    dark: false,
    width: 280.,
    agent_unavailable: None,
    shell_unavailable: None,
    bulk_archive: None,
    repos: vec![RepoSection {
      path: "/src/treq".into(),
      home_ref: Some("main".into()),
      home_selected: true,
      active: true,
      loading: false,
      workspaces,
      label: None,
      missing: false,
      collapsed: false,
    }],
    sessions: Vec::new(),
    project: None,
    project_home: None,
    modal: None,
    can_back: false,
    can_forward: false,
  }
}

/// The main repository "treq" on screen, and a supporting "lib" whose
/// workspace shares an id with treq's.
fn two_repos() -> SidebarSnapshot {
  let mut s = snapshot(vec![row(7, "feat-a", 0)]);
  s.repos[0].label = Some("treq".into());
  s.repos.push(RepoSection {
    path: "/src/lib".into(),
    home_ref: None,
    home_selected: false,
    active: false,
    loading: false,
    workspaces: vec![row(7, "lib-feat", 0)],
    label: Some("lib".into()),
    missing: false,
    collapsed: false,
  });
  s
}

/// A sidebar in a test window, and the actions it sent.
struct Harness {
  cx: VisualTestContext,
  sidebar: Entity<Sidebar>,
  sent: Rc<RefCell<Vec<SidebarAction>>>,
}

impl WindowHarness for Harness {
  fn cx(&mut self) -> &mut VisualTestContext {
    &mut self.cx
  }
}

impl Harness {
  fn new(cx: &mut TestAppContext, snapshot: SidebarSnapshot) -> Self {
    cx.update(crate::gpui_shell::theme::init);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink: ActionSink = {
      let sent = sent.clone();
      Rc::new(move |action, _| sent.borrow_mut().push(action))
    };
    let (sidebar, cx) =
      cx.add_window_view(|_, cx| Sidebar::new(snapshot, sink, cx).watch_terminals(cx));
    let cx = cx.clone();
    Self { cx, sidebar, sent }
  }

  fn bounds(&mut self, selector: &'static str) -> Option<gpui::Bounds<gpui::Pixels>> {
    self.cx.run_until_parked();
    self.cx.debug_bounds(selector)
  }

  /// A mouse down and up at `position`, the `click_count`th in a row.
  fn press(
    &mut self,
    position: gpui::Point<gpui::Pixels>,
    button: MouseButton,
    modifiers: Modifiers,
    click_count: usize,
  ) {
    self.cx.simulate_event(gpui::MouseDownEvent {
      position,
      button,
      modifiers,
      click_count,
      first_mouse: false,
    });
    self.cx.simulate_event(gpui::MouseUpEvent {
      position,
      button,
      modifiers,
      click_count,
    });
  }

  fn sent(&self) -> Vec<SidebarAction> {
    self.sent.borrow().clone()
  }

  fn update(&mut self, f: impl FnOnce(&mut SidebarSnapshot)) {
    let mut snapshot = self
      .sidebar
      .read_with(&self.cx, |s, _| s.snapshot().clone());
    f(&mut snapshot);
    self
      .sidebar
      .update(&mut self.cx, |s, cx| s.set_snapshot(snapshot, cx));
  }
}

#[test]
fn parses_snapshot_from_react() {
  let json = r#"{
    "repoName": "treq",
    "settingsOpen": false,
    "github": false,
    "linear": null,
    "dark": true,
    "width": 280,
    "agentUnavailable": "Not supported here",
    "shellUnavailable": null,
    "bulkArchive": 2,
    "repos": [{
      "path": "/src/treq",
      "homeRef": "main",
      "homeSelected": false,
      "active": true,
      "loading": false,
      "workspaces": [
        {"id": 7, "title": "feat-a", "depth": 1, "selected": true,
         "conflicted": true, "status": {"color": "yellow", "spin": true},
         "pr": "draft", "archiving": false, "exiting": false},
        {"id": 8, "title": "feat-b", "depth": 2, "selected": false,
         "status": null, "pr": null}
      ]
    }]
  }"#;
  let snapshot: SidebarSnapshot = serde_json::from_str(json).expect("parse");
  assert_eq!(snapshot.bulk_archive, Some(2));
  assert_eq!(
    snapshot.agent_unavailable.as_deref(),
    Some("Not supported here")
  );
  let rows = &snapshot.repos[0].workspaces;
  assert_eq!(
    rows[0].status,
    Some(RowStatus {
      color: StatusColor::Yellow,
      spin: true
    })
  );
  assert!(rows[0].conflicted);
  assert_eq!(rows[0].pr, Some(PrState::Draft));
  assert_eq!(rows[0].name, None, "rows from before titles have none");
  // Optional row fields default when React leaves them out.
  assert!(!rows[1].conflicted && !rows[1].archiving);
}

#[test]
fn serializes_actions_for_react() {
  let json = |action| serde_json::to_value(action).expect("json");
  assert_eq!(
    json(SidebarAction::SelectWorkspace {
      id: 3,
      shift: true,
      toggle: false
    }),
    serde_json::json!({"kind": "selectWorkspace", "id": 3, "shift": true, "toggle": false})
  );
  assert_eq!(
    json(SidebarAction::SelectStack {
      id: 3,
      descendants: true
    }),
    serde_json::json!({"kind": "selectStack", "id": 3, "descendants": true})
  );
  assert_eq!(
    json(SidebarAction::ClearSelection),
    serde_json::json!({"kind": "clearSelection"})
  );
  assert_eq!(
    json(SidebarAction::SelectHome {
      repo_path: "/r".into()
    }),
    serde_json::json!({"kind": "selectHome", "repoPath": "/r"})
  );
  assert_eq!(
    json(SidebarAction::StartAgent { id: None }),
    serde_json::json!({"kind": "startAgent", "id": null})
  );
  assert_eq!(
    json(SidebarAction::HomeMenu {
      repo_path: "/r".into()
    }),
    serde_json::json!({"kind": "homeMenu", "repoPath": "/r"})
  );
  assert_eq!(
    json(SidebarAction::DismissModal),
    serde_json::json!({"kind": "dismissModal"})
  );
  assert_eq!(
    json(SidebarAction::WorkspaceMenu { id: 4 }),
    serde_json::json!({"kind": "workspaceMenu", "id": 4})
  );
}

#[test]
fn names_create_buttons_by_what_they_open() {
  assert_eq!(stack_label(None), "New workspace…");
  assert_eq!(stack_label(Some(7)), "Stack on this…");
  assert_eq!(OPEN_WORKSPACES_LABEL, "New workspace…");
}

#[test]
fn nests_stacked_rows_one_icon_width_in_however_deep() {
  assert_eq!(row_indent(0), 10.);
  assert_eq!(row_indent(1), 22.);
  assert_eq!(row_indent(3), 22.);
  // The elbow hangs from the root's icon centre and ends at the row's icon.
  assert_eq!(guide_left(1), row_indent(0) + 5.);
  assert_eq!(guide_left(1) + 6., row_indent(1) - 1.);
  // Deeper rows hang a straight line from the icon centre of the row above.
  for depth in 2..5 {
    assert_eq!(guide_left(depth), row_indent(1) + 5.);
  }
}

#[gpui::test]
fn header_buttons_open_the_palette_and_settings(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.click("command-palette");
  h.click("settings");
  assert_eq!(
    h.sent(),
    vec![
      SidebarAction::OpenCommandPalette,
      SidebarAction::OpenSettings
    ]
  );
}

#[gpui::test]
fn an_empty_project_offers_to_add_a_repository(cx: &mut TestAppContext) {
  let mut s = snapshot(vec![]);
  s.repos.clear();
  s.project = Some("Checkout".into());
  let mut h = Harness::new(cx, s);
  h.click("add-repository");
  assert_eq!(h.sent(), vec![SidebarAction::AddRepository]);
}

#[gpui::test]
fn the_open_button_opens_workspaces(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.click("open-workspaces");
  assert_eq!(h.sent(), vec![SidebarAction::OpenWorkspaces]);
}

#[gpui::test]
fn nav_rows_open_github_and_linear(cx: &mut TestAppContext) {
  let mut s = snapshot(vec![]);
  s.linear = Some(false);
  let mut h = Harness::new(cx, s);
  h.click("github");
  h.click("linear");
  assert_eq!(
    h.sent(),
    vec![SidebarAction::OpenGithub, SidebarAction::OpenLinear]
  );
}

#[gpui::test]
fn the_title_bar_arrows_go_back_and_forward(cx: &mut TestAppContext) {
  let mut s = snapshot(vec![]);
  s.can_back = true;
  s.can_forward = true;
  let mut h = Harness::new(cx, s);
  h.click("nav-back");
  h.click("nav-forward");
  assert_eq!(h.sent(), vec![SidebarAction::Back, SidebarAction::Forward]);
}

#[gpui::test]
fn the_title_bar_arrows_do_nothing_with_nowhere_to_go(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.click("nav-back");
  h.click("nav-forward");
  assert_eq!(h.sent(), vec![]);
}

#[gpui::test]
fn hides_linear_row_when_its_preview_is_off(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  assert!(h.bounds("linear").is_none());
}

#[gpui::test]
fn clicking_home_selects_its_repository(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.click("home");
  assert_eq!(
    h.sent(),
    vec![SidebarAction::SelectHome {
      repo_path: "/src/treq".into()
    }]
  );
}

#[gpui::test]
fn home_actions_show_on_hover_and_do_not_select_home(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  assert!(h.bounds("home-start-agent").is_none(), "hidden until hover");
  h.hover("home");
  h.click("home-start-agent");
  h.hover("home");
  h.click("home-open-shell");
  h.hover("home");
  h.click("home-stack");
  assert_eq!(
    h.sent(),
    vec![
      SidebarAction::StartAgent { id: None },
      SidebarAction::OpenShell { id: None },
      SidebarAction::Stack { id: None },
    ]
  );
}

#[gpui::test]
fn clicking_a_workspace_selects_it(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  h.click("workspace-7");
  assert_eq!(h.sent(), vec![select(7, false, false)]);
}

fn select(id: i64, shift: bool, toggle: bool) -> SidebarAction {
  SidebarAction::SelectWorkspace { id, shift, toggle }
}

#[gpui::test]
fn modified_clicks_carry_shift_and_toggle(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  let at = h.bounds("workspace-7").expect("drawn").center();
  h.press(at, MouseButton::Left, Modifiers::shift(), 1);
  h.press(at, MouseButton::Left, Modifiers::control(), 1);
  h.press(at, MouseButton::Left, Modifiers::command(), 1);
  assert_eq!(
    h.sent(),
    vec![
      select(7, true, false),
      select(7, false, true),
      select(7, false, true)
    ]
  );
}

#[gpui::test]
fn double_click_selects_the_stack(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  let at = h.bounds("workspace-7").expect("drawn").center();
  h.press(at, MouseButton::Left, Modifiers::none(), 1);
  h.press(at, MouseButton::Left, Modifiers::none(), 2);
  h.press(at, MouseButton::Left, Modifiers::shift(), 2);
  assert_eq!(
    h.sent(),
    vec![
      select(7, false, false),
      SidebarAction::SelectStack {
        id: 7,
        descendants: false
      },
      SidebarAction::SelectStack {
        id: 7,
        descendants: true
      },
    ]
  );
}

#[gpui::test]
fn cmd_a_selects_all_once_a_row_focuses_the_sidebar(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  h.cx.simulate_keystrokes("secondary-a");
  assert_eq!(h.sent(), vec![], "the sidebar has no focus yet");
  let at = h.bounds("workspace-7").expect("drawn").center();
  h.press(at, MouseButton::Left, Modifiers::none(), 1);
  h.cx.simulate_keystrokes("secondary-a a secondary-shift-a");
  assert_eq!(
    h.sent(),
    vec![select(7, false, false), SidebarAction::SelectAll]
  );
}

#[gpui::test]
fn clicking_the_list_background_clears_the_selection(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  let list = h.bounds("workspaces").expect("drawn");
  let below_rows = gpui::point(list.center().x, list.bottom() - px(4.));
  h.press(below_rows, MouseButton::Left, Modifiers::none(), 1);
  assert_eq!(h.sent(), vec![SidebarAction::ClearSelection]);
}

#[gpui::test]
fn workspace_rows_have_no_hover_actions(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  h.hover("workspace-7");
  for button in [
    "workspace-7-start-agent",
    "workspace-7-open-shell",
    "workspace-7-stack",
  ] {
    assert!(h.bounds(button).is_none(), "{button}");
  }
}

#[gpui::test]
fn unavailable_actions_do_nothing(cx: &mut TestAppContext) {
  let mut s = snapshot(vec![row(7, "feat-a", 0)]);
  s.agent_unavailable = Some("Agents are not supported here".into());
  s.shell_unavailable = Some("Shells are not supported here".into());
  let mut h = Harness::new(cx, s);
  h.hover("home");
  h.click("home-start-agent");
  h.hover("home");
  h.click("home-open-shell");
  assert!(h.sent().is_empty(), "sent {:?}", h.sent());
}

#[gpui::test]
fn archiving_workspace_ignores_clicks(cx: &mut TestAppContext) {
  let mut archiving = row(7, "feat-a", 0);
  archiving.archiving = true;
  let mut h = Harness::new(cx, snapshot(vec![archiving]));
  h.click("workspace-7");
  assert!(h.sent().is_empty());
  // No hover actions on an archiving row.
  h.hover("workspace-7");
  assert!(h.bounds("workspace-7-start-agent").is_none());
}

#[gpui::test]
fn shows_status_dots(cx: &mut TestAppContext) {
  let mut dirty = row(7, "feat-a", 0);
  dirty.status = Some(RowStatus {
    color: StatusColor::Yellow,
    spin: false,
  });
  let mut h = Harness::new(cx, snapshot(vec![dirty, row(8, "clean", 0)]));
  assert!(h.bounds("status-7").is_some());
  assert!(h.bounds("status-8").is_none());
}

#[gpui::test]
fn status_dots_name_their_state(cx: &mut TestAppContext) {
  let mut dirty = row(7, "feat-a", 0);
  dirty.status = Some(RowStatus {
    color: StatusColor::Yellow,
    spin: false,
  });
  let mut conflicted = row(8, "feat-b", 0);
  conflicted.status = Some(RowStatus {
    color: StatusColor::Red,
    spin: false,
  });
  let mut h = Harness::new(cx, snapshot(vec![dirty, conflicted]));
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  use gpui_testing_library::prelude::*;
  expect(screen.get_by_role(by::role(gpui::Role::Image).name("Uncommitted changes")))
    .to_be_visible();
  expect(screen.get_by_role(by::role(gpui::Role::Image).name("Conflict"))).to_be_visible();
}

#[test]
fn linked_rows_nest_under_the_nearest_linked_ancestor() {
  // 1 ─ 2 ─ 3, 4 beside 2, and 5 alone.
  let rows = [
    row(1, "a", 0),
    row(2, "b", 1),
    row(3, "c", 2),
    row(4, "d", 1),
    row(5, "e", 0),
  ];
  let shape = |ids: &[i64]| -> Vec<(i64, u32)> {
    linked_rows(&rows, ids)
      .iter()
      .map(|r| (r.id, r.depth))
      .collect()
  };
  assert_eq!(shape(&[1, 2, 3]), [(1, 0), (2, 1), (3, 2)]);
  assert_eq!(shape(&[3, 1, 4]), [(1, 0), (3, 1), (4, 1)]);
  assert_eq!(shape(&[2, 3, 5]), [(2, 0), (3, 1), (5, 0)]);
}

/// A session on ENG-12, web#9, treq's stacked feat-a and feat-b, and lib's home.
fn with_session() -> SidebarSnapshot {
  let mut s = two_repos();
  let mut treq = s.repos[0].clone();
  treq.home_ref = None;
  treq.home_selected = false;
  treq.workspaces = vec![row(7, "feat-a", 0), row(8, "feat-b", 1)];
  let mut lib = s.repos[1].clone();
  lib.home_ref = Some("trunk".into());
  lib.workspaces.clear();
  s.sessions = vec![SessionItem {
    id: 3,
    name: "Fix login".into(),
    selected: true,
    streaming: false,
    collapsed: false,
    web_links: vec![
      SessionLink::LinearIssue {
        key: "ENG-12".into(),
      },
      SessionLink::GithubPr {
        repo: "acme/web".into(),
        number: 9,
      },
    ],
    groups: vec![treq, lib],
  }];
  s
}

fn screen(h: &mut Harness) -> gpui_testing_library::Screen {
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  screen
}

#[gpui::test]
fn sessions_show_above_the_workspaces_over_what_they_link_to(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut h = Harness::new(cx, with_session());
  let page = screen(&mut h);
  let user = page.user();
  user.click(&page.get_by_role(by::role(Role::Button).name("Fix login")));
  user.click(&page.get_by_role(by::role(Role::Link).name("Open Linear issue ENG-12")));
  user.click(&page.get_by_role(by::role(Role::Link).name("Open GitHub PR web#9")));
  user.click(&page.get_by_role(by::role(Role::Button).name("feat-b")));
  user.click(&page.get_by_role(by::role(Role::Button).name("trunk")));
  assert_eq!(
    h.sent(),
    vec![
      SidebarAction::OpenSession { id: 3 },
      SidebarAction::OpenUrl {
        url: "https://linear.app/issue/ENG-12".into()
      },
      SidebarAction::OpenUrl {
        url: "https://github.com/acme/web/pull/9".into()
      },
      SidebarAction::SelectWorkspace {
        id: 8,
        shift: false,
        toggle: false
      },
      SidebarAction::SelectHome {
        repo_path: "/src/lib".into()
      },
    ]
  );
  let sessions = h.bounds("sessions").expect("sessions");
  let workspaces = h.bounds("workspaces").expect("workspaces");
  assert!(sessions.bottom() <= workspaces.top());
  assert!(h.bounds("session3-repo0-workspace-8-elbow").is_some());
}

#[gpui::test]
fn a_folded_session_hides_its_links(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut h = Harness::new(cx, with_session());
  let page = screen(&mut h);
  page
    .user()
    .click(&page.get_by_role(by::role(Role::Button).name("Collapse Fix login")));
  assert_eq!(h.sent(), vec![SidebarAction::ToggleSession { id: 3 }]);
  h.update(|s| s.sessions[0].collapsed = true);
  let page = screen(&mut h);
  expect(page.get_by_role(by::role(Role::Button).name("Fix login"))).to_be_visible();
  assert!(page
    .query_by_role(by::role(Role::Button).name("feat-b"))
    .is_none());
}

#[gpui::test]
fn no_sessions_draw_no_section(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  assert!(h.bounds("sessions").is_none());
}

#[gpui::test]
fn shows_skeleton_rows_while_loading(cx: &mut TestAppContext) {
  let mut s = snapshot(vec![]);
  s.repos[0].loading = true;
  let mut h = Harness::new(cx, s);
  assert!(h.bounds("skeleton-0").is_some());
  assert!(h.bounds("skeleton-5").is_some());
  h.update(|s| {
    s.repos[0].loading = false;
    s.repos[0].workspaces = vec![row(7, "feat-a", 0)];
  });
  assert!(h.bounds("skeleton-0").is_none());
  assert!(h.bounds("workspace-7").is_some());
}

#[gpui::test]
fn multi_selection_draws_no_archive_button(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "a", 0), row(8, "b", 0)]));
  h.update(|s| s.bulk_archive = Some(2));
  assert!(h.bounds("bulk-archive").is_none());
}

#[gpui::test]
fn right_click_on_a_multi_selected_row_opens_the_selection_menu(cx: &mut TestAppContext) {
  let mut selected = row(7, "a", 0);
  selected.selected = true;
  let mut other = row(8, "b", 0);
  other.selected = true;
  let mut h = Harness::new(cx, snapshot(vec![selected, other, row(9, "c", 0)]));
  h.update(|s| s.bulk_archive = Some(2));
  right_click(&mut h, "workspace-7");
  right_click(&mut h, "workspace-9");
  assert_eq!(
    h.sent(),
    vec![
      SidebarAction::WorkspacesMenu,
      SidebarAction::WorkspaceMenu { id: 9 },
    ]
  );
}

#[gpui::test]
fn tooltip_shows_after_a_short_rest(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("settings");
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(!s.tooltip_shown("settings")));
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(s.tooltip_shown("settings")));
  // Moving away hides it.
  h.hover("command-palette");
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(!s.tooltip_shown("settings")));
}

/// A repeat hover-enter keeps a shown tooltip instead of hiding and
/// reopening it in a loop.
#[gpui::test]
fn repeat_hover_keeps_a_shown_tooltip(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("settings");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar.update(&mut h.cx, |s, cx| {
    s.hover_tooltip("settings".into(), true, cx)
  });
  h.cx.run_until_parked();
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(s.tooltip_shown("settings")));
  assert!(h.bounds("tooltip").is_some());
}

#[gpui::test]
fn row_button_tooltip_wins_over_its_row(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("home");
  h.hover("home-stack");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar.read_with(&h.cx, |s, _| {
    assert!(s.tooltip_shown("home-stack"));
    assert!(!s.tooltip_shown("home:/src/treq"));
  });
  // Back on the row itself, the row's tooltip returns.
  let home = h.bounds("home").unwrap();
  h.cx.simulate_mouse_move(
    home.origin + gpui::point(gpui::px(40.), gpui::px(8.)),
    None,
    Modifiers::none(),
  );
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar.read_with(&h.cx, |s, _| {
    assert!(s.tooltip_shown("home:/src/treq"));
  });
}

#[gpui::test]
fn workspace_tooltip_draws_beside_the_row(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  h.hover("workspace-7");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  let row = h.bounds("workspace-7").unwrap();
  let tooltip = h
    .bounds("tooltip")
    .expect("the tooltip draws in the window");
  assert!(tooltip.left() > row.right());
  assert!((tooltip.center().y - row.center().y).abs() < gpui::px(1.));
}

#[gpui::test]
fn workspace_tooltip_names_the_target_branch(cx: &mut TestAppContext) {
  let mut targeted = row(7, "fix/transform-non-map-dest", 0);
  targeted.target = Some("main".into());
  let mut h = Harness::new(cx, snapshot(vec![targeted]));
  h.hover("workspace-7");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  use gpui_testing_library::prelude::*;
  let tooltip = by::role(gpui::Role::Tooltip).name("fix/transform-non-map-dest → main");
  expect(screen.get_by_role(tooltip)).to_be_visible();
}

#[gpui::test]
fn titled_row_shows_its_title_and_keeps_the_branch_in_the_tooltip(cx: &mut TestAppContext) {
  let mut titled = row(7, "zn/blissful-shannon", 0);
  titled.name = Some("feat(spool): fail readiness".into());
  let mut h = Harness::new(cx, snapshot(vec![titled]));
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  use gpui_testing_library::prelude::*;
  expect(screen.get_by_text("feat(spool): fail readiness")).to_be_visible();
  expect(screen.get_by_role(by::role(gpui::Role::Button).name("feat(spool): fail readiness")))
    .to_be_visible();
  assert!(
    screen.query_by_text("zn/blissful-shannon").is_none(),
    "the branch moves to the tooltip"
  );
  h.hover("workspace-7");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  screen.redraw();
  let tooltip =
    by::role(gpui::Role::Tooltip).name("feat(spool): fail readiness, zn/blissful-shannon");
  expect(screen.get_by_role(tooltip)).to_be_visible();
}

#[gpui::test]
fn button_tooltip_opens_below_and_closes_on_leave(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("settings");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  let settings = h.bounds("settings").unwrap();
  let tooltip = h
    .bounds("tooltip")
    .expect("the tooltip draws in the window");
  assert!(tooltip.top() > settings.bottom());
  h.hover("command-palette");
  h.cx.run_until_parked();
  assert!(h.bounds("tooltip").is_none());
}

/// A row button's tooltip draws in the window, below the button, and opens
/// no popup window: a window under the pointer took the row's hover on
/// macOS, hiding the row's buttons mid-click.
#[gpui::test]
fn row_button_tooltip_draws_in_the_window_and_the_click_still_lands(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("home");
  h.hover("home-stack");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  let button = h.bounds("home-stack").unwrap();
  let tooltip = h
    .bounds("tooltip")
    .expect("the tooltip draws in the window");
  assert!(tooltip.top() > button.bottom());
  assert!((tooltip.center().x - button.center().x).abs() < gpui::px(1.));
  h.click("home-stack");
  assert_eq!(h.sent(), vec![SidebarAction::Stack { id: None }]);
  assert!(h.bounds("tooltip").is_none());
}

fn right_click(h: &mut Harness, selector: &'static str) {
  let bounds = h
    .bounds(selector)
    .unwrap_or_else(|| panic!("{selector} is not drawn"));
  h.press(bounds.center(), MouseButton::Right, Modifiers::none(), 1);
}

#[gpui::test]
fn right_click_opens_row_menus_without_selecting(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  right_click(&mut h, "home");
  right_click(&mut h, "workspace-7");
  assert_eq!(
    h.sent(),
    vec![
      SidebarAction::HomeMenu {
        repo_path: "/src/treq".into()
      },
      SidebarAction::WorkspaceMenu { id: 7 },
    ]
  );
}

#[gpui::test]
fn right_click_hides_the_tooltip(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  h.hover("workspace-7");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(s.tooltip_shown("workspace:7")));
  right_click(&mut h, "workspace-7");
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(!s.tooltip_shown("workspace:7")));
}

/// A tooltip would draw behind an open menu's popup window, so none starts
/// while one is open.
#[gpui::test]
fn no_tooltip_while_a_menu_is_open(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  crate::gpui_shell::popup::menu_opened();
  h.hover("workspace-7");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  let shown = h
    .sidebar
    .read_with(&h.cx, |s, _| s.tooltip_shown("workspace:7"));
  crate::gpui_shell::popup::hide_menus();
  assert!(!shown);
}

#[gpui::test]
fn modal_backdrop_covers_the_sidebar_and_dismisses(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  assert!(h.bounds("modal-backdrop").is_none());
  h.update(|s| s.modal = Some(0.4));
  let backdrop = h.bounds("modal-backdrop").expect("backdrop drawn");
  let row = h.bounds("workspace-7").unwrap();
  assert!(backdrop.contains(&row.center()));
  // It reaches the sidebar's right edge, border included.
  let sidebar = h.bounds("sidebar").expect("sidebar drawn");
  assert_eq!(backdrop.right(), sidebar.right());
  // A click over a row reaches the backdrop, not the row.
  h.click("workspace-7");
  assert_eq!(h.sent(), vec![SidebarAction::DismissModal]);
}

#[gpui::test]
fn opening_a_modal_hides_the_tooltip(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("settings");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(s.tooltip_shown("settings")));
  h.update(|s| s.modal = Some(0.4));
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(!s.tooltip_shown("settings")));
}

impl Harness {
  /// Presses at `from`, moves to `to` in steps, and lets go there.
  fn drag(&mut self, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
    self.cx.simulate_event(gpui::MouseDownEvent {
      position: from,
      button: MouseButton::Left,
      modifiers: Modifiers::none(),
      click_count: 1,
      first_mouse: false,
    });
    for step in 1..=4 {
      let t = step as f32 / 4.;
      let position = from + (to - from) * t;
      self
        .cx
        .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::none());
    }
    self.cx.simulate_event(gpui::MouseUpEvent {
      position: to,
      button: MouseButton::Left,
      modifiers: Modifiers::none(),
      click_count: 1,
    });
    self.cx.run_until_parked();
  }

  fn center(&mut self, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    self
      .bounds(selector)
      .unwrap_or_else(|| panic!("{selector} is not drawn"))
      .center()
  }
}

#[test]
fn serializes_drag_actions_for_react() {
  let json = |action| serde_json::to_value(action).expect("json");
  assert_eq!(
    json(SidebarAction::MoveWorkspace { id: 3, onto: None }),
    serde_json::json!({"kind": "moveWorkspace", "id": 3, "onto": null})
  );
  assert_eq!(
    json(SidebarAction::ResizeSidebar { width: 320. }),
    serde_json::json!({"kind": "resizeSidebar", "width": 320.0})
  );
  assert_eq!(
    json(SidebarAction::ResetSidebarWidth),
    serde_json::json!({"kind": "resetSidebarWidth"})
  );
}

#[gpui::test]
fn dropping_a_workspace_on_another_stacks_it_there(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0), row(8, "feat-b", 0)]));
  let (from, to) = (h.center("workspace-8"), h.center("workspace-7"));
  h.drag(from, to);
  assert_eq!(
    h.sent(),
    vec![SidebarAction::MoveWorkspace {
      id: 8,
      onto: Some(7)
    }]
  );
}

#[gpui::test]
fn dropping_a_workspace_on_the_list_moves_it_home(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0), row(8, "feat-b", 1)]));
  let list = h.bounds("workspaces").expect("drawn");
  let below_rows = gpui::point(list.center().x, list.bottom() - px(4.));
  let from = h.center("workspace-8");
  h.drag(from, below_rows);
  assert_eq!(
    h.sent(),
    vec![SidebarAction::MoveWorkspace { id: 8, onto: None }]
  );
}

#[gpui::test]
fn dropping_a_workspace_on_itself_does_nothing(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0)]));
  let at = h.center("workspace-7");
  h.drag(at, at + gpui::point(px(30.), px(2.)));
  assert!(h.sent().is_empty());
}

#[gpui::test]
fn dragging_the_edge_resizes_within_bounds(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  let handle = h.center("resize-handle");
  h.drag(handle, gpui::point(px(350.), handle.y));
  assert_eq!(h.sent(), vec![SidebarAction::ResizeSidebar { width: 350. }]);
  h.sidebar
    .read_with(&h.cx, |s, _| assert_eq!(s.width(), 350.));

  let handle = h.center("resize-handle");
  h.drag(handle, gpui::point(px(900.), handle.y));
  assert_eq!(
    h.sent().last(),
    Some(&SidebarAction::ResizeSidebar { width: 480. })
  );
}

#[gpui::test]
fn double_clicking_the_edge_resets_the_width(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  let handle = h.center("resize-handle");
  h.press(handle, MouseButton::Left, Modifiers::none(), 1);
  h.press(handle, MouseButton::Left, Modifiers::none(), 2);
  assert_eq!(h.sent(), vec![SidebarAction::ResetSidebarWidth]);
}

#[test]
fn serializes_repo_actions_for_react() {
  let json = |action| serde_json::to_value(action).expect("json");
  assert_eq!(
    json(SidebarAction::OpenRepoWorkspace {
      repo_path: "/r".into(),
      id: 3
    }),
    serde_json::json!({"kind": "openRepoWorkspace", "repoPath": "/r", "id": 3})
  );
  assert_eq!(
    json(SidebarAction::RepoWorkspaceMenu {
      repo_path: "/r".into(),
      id: 3
    }),
    serde_json::json!({"kind": "repoWorkspaceMenu", "repoPath": "/r", "id": 3})
  );
  assert_eq!(
    json(SidebarAction::ToggleRepo {
      repo_path: "/r".into()
    }),
    serde_json::json!({"kind": "toggleRepo", "repoPath": "/r"})
  );
}

#[gpui::test]
fn rows_of_another_repository_open_it(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  h.click("repo1-workspace-7");
  h.click("workspace-7");
  assert_eq!(
    h.sent(),
    vec![
      SidebarAction::OpenRepoWorkspace {
        repo_path: "/src/lib".into(),
        id: 7
      },
      select(7, false, false),
    ]
  );
}

#[gpui::test]
fn rows_of_another_repository_have_their_own_menu(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  right_click(&mut h, "repo1-workspace-7");
  assert_eq!(
    h.sent(),
    vec![SidebarAction::RepoWorkspaceMenu {
      repo_path: "/src/lib".into(),
      id: 7
    }]
  );
}

#[gpui::test]
fn rows_of_another_repository_have_no_actions(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  h.hover("repo1-workspace-7");
  assert!(h.bounds("workspace-7-start-agent").is_none());
}

#[gpui::test]
fn group_labels_fold_their_repository(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  h.click("group-lib");
  assert_eq!(
    h.sent(),
    vec![SidebarAction::ToggleRepo {
      repo_path: "/src/lib".into()
    }]
  );

  h.update(|s| s.repos[1].collapsed = true);
  assert!(h.bounds("repo1-workspace-7").is_none());
  assert!(h.bounds("workspace-7").is_some());
}

#[test]
fn parses_repo_labels_with_defaults() {
  let json = r#"{"path": "/r", "homeRef": null, "homeSelected": false,
    "active": false, "loading": false, "workspaces": [],
    "label": "lib", "missing": true}"#;
  let repo: RepoSection = serde_json::from_str(json).expect("parse");
  assert_eq!(repo.label.as_deref(), Some("lib"));
  assert!(repo.missing && !repo.collapsed);
}

/// Resting on another workspace's row asks for it to be read ahead;
/// passing over it, or resting on the selected row, does not.
#[gpui::test]
fn resting_on_a_workspace_row_reads_it_ahead(cx: &mut TestAppContext) {
  use crate::gpui_shell::screen::prefetch::HOVER_INTENT;
  let mut selected = row(8, "feat-b", 0);
  selected.selected = true;
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0), selected]));
  let prefetches = |h: &Harness| {
    h.sent()
      .into_iter()
      .filter(|a| matches!(a, SidebarAction::PrefetchWorkspace { .. }))
      .collect::<Vec<_>>()
  };
  h.hover("workspace-7");
  h.cx.executor().advance_clock(HOVER_INTENT / 2);
  h.hover("workspace-8");
  h.cx.executor().advance_clock(HOVER_INTENT * 2);
  h.cx.run_until_parked();
  assert!(prefetches(&h).is_empty());
  h.hover("workspace-7");
  h.cx.executor().advance_clock(HOVER_INTENT);
  h.cx.run_until_parked();
  assert_eq!(prefetches(&h), [SidebarAction::PrefetchWorkspace { id: 7 }]);
}

#[gpui::test]
fn a_long_list_draws_only_the_rows_on_screen_and_keeps_its_scroll(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(many_rows(200)));
  assert!(h.bounds("workspace-0").is_some());
  assert!(h.bounds("workspace-199").is_none(), "far below the window");
  let at = h.bounds("workspaces").expect("list").center();
  for _ in 0..40 {
    h.cx.simulate_event(gpui::ScrollWheelEvent {
      position: at,
      delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-400.))),
      modifiers: Modifiers::none(),
      touch_phase: gpui::TouchPhase::Moved,
    });
  }
  assert!(h.bounds("workspace-199").is_some(), "scrolled to the end");
  assert!(h.bounds("workspace-0").is_none());
  h.update(|s| s.repos[0].workspaces.insert(0, row(500, "feat/new", 0)));
  // As a scrolled div did, the rows below the new one move down a row.
  assert!(
    h.bounds("workspace-190").is_some(),
    "a new row keeps the scroll"
  );
  h.click("workspace-190");
  assert_eq!(
    h.sent().last(),
    Some(&SidebarAction::SelectWorkspace {
      id: 190,
      shift: false,
      toggle: false
    })
  );
}

/// `n` workspaces in stacks of three, some with changes, one streaming.
fn many_rows(n: i64) -> Vec<SidebarRow> {
  (0..n)
    .map(|i| {
      let mut r = row(i, &format!("feat/workspace-{i}"), (i % 3) as u32);
      r.status = (i % 4 == 0).then_some(RowStatus {
        color: StatusColor::Yellow,
        spin: false,
      });
      r.pr = (i % 5 == 0).then_some(PrState::Open);
      r
    })
    .collect()
}

fn draw(h: &mut Harness, refresh: bool) -> std::time::Duration {
  h.cx.run_until_parked();
  h.cx.update(|window, cx| {
    let start = std::time::Instant::now();
    if refresh {
      window.refresh();
    }
    window.draw(cx).clear(cx);
    start.elapsed()
  })
}

fn report(name: &str, samples: &mut [std::time::Duration]) {
  samples.sort();
  let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.;
  let mean = samples.iter().map(|d| ms(*d)).sum::<f64>() / samples.len() as f64;
  println!(
    "{name:<34} n={:<3} mean={mean:>8.2}ms  p50={:>8.2}ms  max={:>8.2}ms",
    samples.len(),
    ms(samples[samples.len() / 2]),
    ms(samples[samples.len() - 1]),
  );
}

/// The sidebar's frame cost with many workspaces (ignored):
/// `cargo test --features gpui-shell --lib sidebar_perf -- --ignored --nocapture --test-threads=1`.
#[gpui::test]
#[ignore = "perf report"]
fn sidebar_perf(cx: &mut TestAppContext) {
  for count in [50, 200] {
    let mut h = Harness::new(cx, snapshot(many_rows(count)));
    for _ in 0..3 {
      draw(&mut h, true);
    }
    let mut full: Vec<_> = (0..20).map(|_| draw(&mut h, true)).collect();
    report(&format!("{count} rows: full frame"), &mut full);
    // The pointer moves down the rows: each crossing redraws.
    let centers: Vec<_> = (0..20)
      .map(|i| {
        let selector: &'static str = Box::leak(format!("workspace-{i}").into_boxed_str());
        h.bounds(selector).expect("row drawn").center()
      })
      .collect();
    let mut hover: Vec<_> = centers
      .iter()
      .map(|&at| {
        let start = std::time::Instant::now();
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        draw(&mut h, false);
        start.elapsed()
      })
      .collect();
    report(&format!("{count} rows: hover next row"), &mut hover);
    // A selection moves: the model sends a new snapshot.
    let mut select: Vec<_> = (0..20)
      .map(|i| {
        let start = std::time::Instant::now();
        h.update(|s| {
          for r in &mut s.repos[0].workspaces {
            r.selected = r.id == i;
          }
        });
        draw(&mut h, false);
        start.elapsed()
      })
      .collect();
    report(&format!("{count} rows: select"), &mut select);
    // A view beside the sidebar redraws, as terminal output or a screen hover does in the shell.
    for cached in [false, true] {
      let sidebar = h.sidebar.clone();
      let (shell, vcx) = cx.add_window_view(|_, cx| Beside {
        sidebar,
        other: cx.new(|_| Other),
        cached,
      });
      vcx.run_until_parked();
      let other = shell.read_with(vcx, |s, _| s.other.clone());
      let mut frames: Vec<_> = (0..20)
        .map(|_| {
          other.update(vcx, |_, cx| cx.notify());
          vcx.update(|window, cx| {
            let start = std::time::Instant::now();
            window.draw(cx).clear(cx);
            start.elapsed()
          })
        })
        .collect();
      let how = if cached { "cached" } else { "uncached" };
      report(&format!("{count} rows: other view, {how}"), &mut frames);
    }
  }
}

/// The shell's layout in short: the sidebar beside another view.
struct Beside {
  sidebar: Entity<Sidebar>,
  other: Entity<Other>,
  cached: bool,
}

impl Render for Beside {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div()
      .size_full()
      .flex()
      .map(|this| match self.cached {
        true => this.child(Sidebar::element(&self.sidebar, cx)),
        false => this.child(self.sidebar.clone()),
      })
      .child(div().flex_1().child(self.other.clone()))
  }
}

struct Other;

impl Render for Other {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    div().size_full().child("screen")
  }
}

#[gpui::test]
fn project_button_opens_the_project_menu(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  assert!(h.bounds("project-button").is_some());
  h.click("project-button");
  assert_eq!(h.sent(), vec![SidebarAction::ProjectMenu]);
  // The menu opens under the button, as wide as it.
  let button = h.bounds("project-button").expect("button");
  let anchor = h.sidebar.read_with(&h.cx, |s, _| s.menu_anchor());
  let MenuAnchor::Button(at) = anchor else {
    panic!("{anchor:?}: not under the button");
  };
  assert_eq!(at, button);
}

#[gpui::test]
fn opening_the_project_menu_hides_its_tooltip(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.hover("project-button");
  h.cx.executor().advance_clock(TOOLTIP_DELAY);
  h.cx.run_until_parked();
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(s.tooltip_shown("project-button")));
  h.click("project-button");
  assert_eq!(h.sent(), vec![SidebarAction::ProjectMenu]);
  h.sidebar
    .read_with(&h.cx, |s, _| assert!(!s.tooltip_shown("project-button")));
}

/// Whether the project button reads as expanded, its menu open.
fn project_expanded(h: &mut Harness) -> Option<bool> {
  use gpui_testing_library::prelude::*;
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  screen
    .get_by_role(gpui_testing_library::by::role(Role::Button).name("Project: Unsaved"))
    .snapshot()
    .expanded()
}

#[gpui::test]
fn project_button_is_expanded_while_its_menu_is_open(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  assert_eq!(project_expanded(&mut h), Some(false), "closed at first");
  h.click("project-button");
  assert_eq!(project_expanded(&mut h), Some(true));
  h.sidebar
    .update_in(&mut h.cx, |s, _, cx| s.menu_closed(s.menu_generation(), cx));
  assert_eq!(project_expanded(&mut h), Some(false), "the menu closed");
}

/// Clicks the project button as the user does.
fn click_project(h: &mut Harness) {
  use gpui_testing_library::prelude::*;
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  let button =
    screen.get_by_role(gpui_testing_library::by::role(Role::Button).name("Project: Unsaved"));
  screen.user().click(&button);
  h.cx.run_until_parked();
}

#[gpui::test]
fn clicking_the_project_button_again_closes_its_menu(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  click_project(&mut h);
  // The press closes the open menu; the click must not open it again.
  click_project(&mut h);
  assert_eq!(h.sent(), vec![SidebarAction::ProjectMenu]);
  h.sidebar
    .update_in(&mut h.cx, |s, _, cx| s.menu_closed(s.menu_generation(), cx));
  assert_eq!(project_expanded(&mut h), Some(false));
  click_project(&mut h);
  assert_eq!(h.sent(), vec![SidebarAction::ProjectMenu; 2], "opens again");
}

#[gpui::test]
fn an_earlier_menu_closing_leaves_the_project_menu_open(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  h.click("project-button");
  let first = h.sidebar.read_with(&h.cx, |s, _| s.menu_generation());
  h.sidebar
    .update_in(&mut h.cx, |s, _, cx| s.menu_closed(first, cx));
  // Opened again: a late close from the first menu lands after.
  h.click("project-button");
  h.sidebar
    .update_in(&mut h.cx, |s, _, cx| s.menu_closed(first, cx));
  assert_eq!(project_expanded(&mut h), Some(true));
}

#[gpui::test]
fn project_button_sits_left_of_the_command_palette(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![]));
  let project = h.bounds("project-button").expect("project button");
  let palette = h.bounds("command-palette").expect("palette");
  assert!(project.origin.x < palette.origin.x);
  assert!((project.center().y - palette.center().y).abs() < gpui::px(1.));
  let settings = h.bounds("settings").expect("settings");
  assert_eq!(
    project.size.height, palette.size.height,
    "same height as search"
  );
  assert_eq!(
    project.size.height, settings.size.height,
    "same height as settings"
  );
}

#[gpui::test]
fn repo_group_headers_are_home_rows(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  let header = h.bounds("home-lib").expect("lib home in its group header");
  let row = h.bounds("repo1-workspace-7").expect("lib workspace");
  assert!(header.origin.y < row.origin.y);
  h.click("home-lib");
  assert_eq!(
    h.sent(),
    vec![SidebarAction::SelectHome {
      repo_path: "/src/lib".into()
    }]
  );
}

#[gpui::test]
fn single_repo_keeps_its_home_row_above_the_list(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(1, "feat-a", 0)]));
  let home = h.bounds("home").expect("home row");
  let github = h.bounds("github").expect("github row");
  assert!(home.origin.y < github.origin.y);
}

#[test]
fn project_label_of_unsaved_window_is_unsaved() {
  assert_eq!(project_label(None), ("Unsaved".into(), "?".into()));
}

#[test]
fn project_label_of_saved_project_is_its_name_and_initial() {
  assert_eq!(
    project_label(Some("checkout")),
    ("checkout".into(), "C".into())
  );
  assert_eq!(project_label(Some("ébène")), ("ébène".into(), "É".into()));
}

#[gpui::test]
fn project_home_row_hides_without_a_project_home(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  assert!(h.bounds("project-home").is_none());
}

#[gpui::test]
fn project_home_row_opens_the_project_home(cx: &mut TestAppContext) {
  let mut s = two_repos();
  s.project_home = Some(false);
  let mut h = Harness::new(cx, s);
  let home = h.bounds("project-home").expect("home row");
  let github = h.bounds("github").expect("github row");
  assert!(home.origin.y < github.origin.y, "Home above Github");
  h.click("project-home");
  assert_eq!(h.sent(), vec![SidebarAction::OpenProjectHome]);
}

#[gpui::test]
fn project_home_row_stays_drawn_while_selected(cx: &mut TestAppContext) {
  let mut s = two_repos();
  s.project_home = Some(true);
  s.repos[0].home_selected = false;
  let mut h = Harness::new(cx, s);
  assert!(h.bounds("project-home").is_some());
  h.update(|s| s.project_home = None);
  assert!(h.bounds("project-home").is_none());
}

#[gpui::test]
fn project_button_draws_for_saved_and_unsaved_projects(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  assert!(h.bounds("project-button").is_some());
  h.update(|s| s.project = Some("Checkout".into()));
  h.click("project-button");
  assert_eq!(h.sent(), vec![SidebarAction::ProjectMenu]);
}

#[gpui::test]
fn hovering_a_terminal_peeks_its_workspace_row(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "feat-a", 0), row(8, "feat-b", 0)]));
  assert!(h.bounds("workspace-peek-7").is_none());
  h.cx
    .update(|_, cx| super::set_hovered_terminal(Some("/wt/feat-a".into()), cx));
  assert!(h.bounds("workspace-peek-7").is_some());
  assert!(h.bounds("workspace-peek-8").is_none());
  h.cx.update(|_, cx| super::set_hovered_terminal(None, cx));
  assert!(h.bounds("workspace-peek-7").is_none());
  // The database keeps the path relative to the repository's workspaces.
  h.update(|s| s.repos[0].workspaces[1].path = "2-feat-b".into());
  h.cx.update(|_, cx| {
    super::set_hovered_terminal(Some("/src/treq/.treq/workspaces/2-feat-b".into()), cx)
  });
  assert!(h.bounds("workspace-peek-8").is_some());
}

#[test]
fn pr_pills_name_the_state_as_github_does() {
  assert_eq!(
    PrState::Open.pill(),
    ("Open", theme::ICON_PR, Tone::GitOpen)
  );
  assert_eq!(
    PrState::Merged.pill(),
    ("Merged", theme::ICON_MERGE, Tone::GitMerged)
  );
  assert_eq!(
    PrState::Closed.pill(),
    ("Closed", theme::ICON_PR_CLOSED, Tone::GitClosed)
  );
  assert_eq!(
    PrState::Draft.pill(),
    ("Draft", theme::ICON_PR_DRAFT, Tone::Neutral)
  );
}

#[gpui::test]
fn a_long_group_name_truncates_before_its_fold_chevron(cx: &mut TestAppContext) {
  const NAME: &str = "an-organisation-with-a-long-name/a-repository-with-an-even-longer-name";
  let mut snapshot = two_repos();
  snapshot.repos[1].label = Some(NAME.into());
  let mut h = Harness::new(cx, snapshot);
  let fold = h
    .bounds(concat!(
      "group-",
      "an-organisation-with-a-long-name/a-repository-with-an-even-longer-name"
    ))
    .expect("fold chevron");
  let home = h
    .bounds(concat!(
      "home-",
      "an-organisation-with-a-long-name/a-repository-with-an-even-longer-name"
    ))
    .expect("home row");
  // The name gives way; the chevron keeps its full size inside the row.
  assert!(fold.right() <= home.right());
  assert!(fold.size.width > gpui::px(0.));
}

#[gpui::test]
fn rows_past_the_first_stack_level_hang_straight_under_it(cx: &mut TestAppContext) {
  let mut h = Harness::new(
    cx,
    snapshot(vec![
      row(7, "root", 0),
      row(8, "first", 1),
      row(9, "second", 2),
      row(10, "third", 3),
    ]),
  );
  let first = h.bounds("workspace-8-icon").expect("first icon");
  let second = h.bounds("workspace-9-icon").expect("second icon");
  let third = h.bounds("workspace-10-icon").expect("third icon");
  // Every level past the root shares the first level's indent.
  assert_eq!(second.left(), first.left());
  assert_eq!(third.left(), first.left());
  assert!(h.bounds("workspace-8-elbow").is_some());
  for (elbow, line, above, icon) in [
    ("workspace-9-elbow", "workspace-9-line", first, second),
    ("workspace-10-elbow", "workspace-10-line", second, third),
  ] {
    assert!(h.bounds(elbow).is_none());
    let line = h.bounds(line).expect("straight line");
    // A 1px line under the icons, from the row above's icon into this one's, with equal end gaps.
    assert_eq!(line.size.width, gpui::px(1.));
    assert!(line.left() > icon.left() && line.right() < icon.right());
    let top_gap = line.top() - above.bottom();
    assert!(top_gap >= gpui::px(0.), "top gap {top_gap:?}");
    assert_eq!(top_gap, icon.top() - line.bottom());
  }
}

#[gpui::test]
fn a_stacked_rows_elbow_reaches_up_to_its_parents_icon(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, snapshot(vec![row(7, "parent", 0), row(8, "child", 1)]));
  let parent = h.bounds("workspace-7").expect("parent row");
  let child = h.bounds("workspace-8").expect("child row");
  let parent_icon = h.bounds("workspace-7-icon").expect("parent icon");
  let child_icon = h.bounds("workspace-8-icon").expect("child icon");
  let elbow = h.bounds("workspace-8-elbow").expect("elbow");
  // Rows are 28px tall and sit flush.
  assert_eq!(parent.size.height, gpui::px(28.));
  assert_eq!(child.top() - parent.bottom(), gpui::px(0.));
  // The elbow's gap above matches its gap beside, within 2px, so both ends look alike.
  let above = elbow.top() - parent_icon.bottom();
  let beside = child_icon.left() - elbow.right();
  assert!(
    above >= gpui::px(0.) && above <= beside + gpui::px(2.),
    "above {above:?}, beside {beside:?}"
  );
}

#[test]
fn a_group_is_focused_while_its_repository_is_on_screen_with_a_selection() {
  let mut s = two_repos();
  // treq is on screen with its home selected; lib is not on screen.
  assert!(group_focused(&s.repos[0]));
  assert!(!group_focused(&s.repos[1]));
  s.repos[0].home_selected = false;
  assert!(!group_focused(&s.repos[0]));
  s.repos[0].workspaces[0].selected = true;
  assert!(group_focused(&s.repos[0]));
  s.repos[1].workspaces[0].selected = true;
  assert!(!group_focused(&s.repos[1]));
}

#[gpui::test]
fn only_the_focused_group_has_an_edge_bar(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, two_repos());
  assert!(h.bounds("edge-treq").is_some());
  assert!(h.bounds("edge-lib").is_none());
  assert!(h.bounds("edge-lib-0").is_none());
}

#[test]
fn a_group_counts_its_workspaces_once_they_load() {
  let mut s = two_repos();
  s.repos[1].workspaces.push(row(8, "lib-fix", 0));
  assert_eq!(workspace_count(&s.repos[1]), Some(2));
  // Folded, it still says how many it hides.
  s.repos[1].collapsed = true;
  assert_eq!(workspace_count(&s.repos[1]), Some(2));
  // Still loading: no count to give yet.
  s.repos[1].workspaces.clear();
  s.repos[1].loading = true;
  assert_eq!(workspace_count(&s.repos[1]), None);
}

#[gpui::test]
fn a_group_header_shows_its_count(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut snapshot = two_repos();
  snapshot.repos[1].home_ref = Some("develop".into());
  snapshot.repos[1]
    .workspaces
    .extend([row(8, "lib-fix", 0), row(9, "lib-docs", 0)]);
  // Folded, it still says how many it hides.
  snapshot.repos[1].collapsed = true;
  let mut h = Harness::new(cx, snapshot);
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  let header = |name: &str| screen.get_by_role(by::role(gpui::Role::Button).name(name));
  expect(
    screen
      .within(&header("main"))
      .get_by_role(by::role(gpui::Role::Label).name("1 workspace")),
  )
  .to_be_visible();
  expect(
    screen
      .within(&header("develop"))
      .get_by_role(by::role(gpui::Role::Label).name("3 workspaces")),
  )
  .to_be_visible();
}

#[gpui::test]
fn reviewed_prs_show_their_review_decision_on_the_row(cx: &mut TestAppContext) {
  use gpui_testing_library::prelude::*;
  let mut approved = pr_row(7, 0, Some(PrState::Open));
  approved.review = Some(ReviewPip::Approved);
  let mut changes = pr_row(8, 0, Some(PrState::Open));
  changes.review = Some(ReviewPip::ChangesRequested);
  let mut h = Harness::new(
    cx,
    snapshot(vec![approved, changes, pr_row(9, 0, Some(PrState::Open))]),
  );
  h.cx.run_until_parked();
  let window = h.cx.update(|window, _| window.window_handle());
  let screen = gpui_testing_library::Screen::new(&h.cx, window);
  screen.redraw();
  let row = |name: &str| screen.get_by_role(by::role(gpui::Role::Button).name(name));
  let pip = |name: &str| by::role(gpui::Role::Image).name(name);
  expect(screen.within(&row("b7")).get_by_role(pip("PR approved"))).to_be_visible();
  expect(
    screen
      .within(&row("b8"))
      .get_by_role(pip("Changes requested")),
  )
  .to_be_visible();
  assert!(screen
    .within(&row("b7"))
    .query_by_role(pip("Changes requested"))
    .is_none());
  assert!(screen
    .within(&row("b8"))
    .query_by_role(pip("PR approved"))
    .is_none());
  for name in ["PR approved", "Changes requested"] {
    assert!(screen.within(&row("b9")).query_by_role(pip(name)).is_none());
  }
}
