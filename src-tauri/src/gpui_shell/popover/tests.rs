//! Tests for the header popovers.

use crate::gpui_shell::test_helpers::WindowHarness;
use std::{
  cell::{Cell, RefCell},
  rc::Rc,
  sync::Mutex,
};

use gpui::{point, size, Bounds, Entity, Modifiers, TestAppContext, VisualTestContext};
use gpui_testing_library::Queries as _;

use super::{
  checks::{check_duration, ci_state},
  data::{ChecksData, Setup, StartingPrompt, Workflow},
  *,
};
use crate::{
  core::PrerequisiteStatus,
  github::{PrCheckEntry, PrCiStatus},
  gpui_shell::{
    native::NativeEvent,
    screen::{
      checklist::ToolsHost,
      workspace_data::{Loaded, Outcome, PrCache, Route},
    },
  },
  jj::JjBranch,
};

#[derive(Default)]
struct FakeHost {
  prompt: Option<StartingPrompt>,
  branches: Vec<&'static str>,
  calls: Mutex<Vec<String>>,
}

impl FakeHost {
  fn calls(&self) -> Vec<String> {
    self.calls.lock().unwrap().clone()
  }

  fn record(&self, call: String) {
    self.calls.lock().unwrap().push(call);
  }
}

impl ToolsHost for FakeHost {
  fn check_prerequisites(&self) -> Vec<PrerequisiteStatus> {
    Vec::new()
  }

  fn open_url(&self, url: &str) {
    self.record(format!("open {url}"));
  }
}

impl crate::gpui_shell::screen::launch_data::LaunchHost for FakeHost {
  fn start_agent_task(
    &self,
    _: &crate::gpui_shell::screen::launch_data::TaskRequest,
  ) -> Result<bool, String> {
    unreachable!()
  }

  fn launch_session(
    &self,
    _: &crate::gpui_shell::screen::launch_data::LaunchRequest,
    _: bool,
  ) -> Result<crate::gpui_shell::screen::launch_data::SessionStart, String> {
    unreachable!()
  }

  fn session_started(&self, _: &crate::gpui_shell::screen::launch_data::SessionStart, _: bool) {
    unreachable!()
  }

  fn resolve_agent(&self, _: &str, _: Option<&str>) -> Option<String> {
    None
  }

  fn pending_session(
    &self,
    _: i64,
  ) -> Option<crate::gpui_shell::screen::launch_data::PendingSession> {
    None
  }

  fn send_assets(&self) -> Vec<crate::gpui_shell::screen::launch_data::SendAsset> {
    Vec::new()
  }

  fn dismiss_send_asset(&self, _: &str) {}

  fn record_review(&self, _: &str, _: Option<i64>, _: &str, _: &str, _: &str) {}
}

impl crate::gpui_shell::screen::WorkspaceHost for FakeHost {
  fn load(&self, _: &Route) -> Loaded {
    Loaded::default()
  }

  fn pr_cache(&self, _: &str, _: &str) -> PrCache {
    PrCache::default()
  }

  fn push(&self, _: &str, _: Option<i64>) -> Outcome {
    unreachable!()
  }

  fn sync(&self, _: &str, _: Option<i64>) -> Outcome {
    unreachable!()
  }

  fn reset_to_remote(&self, _: &str, _: i64) -> Outcome {
    unreachable!()
  }

  fn close_pr(&self, _: &str, _: u64) -> Outcome {
    unreachable!()
  }

  fn reopen_pr(&self, _: &str, _: u64) -> Outcome {
    unreachable!()
  }

  fn ready_pr(&self, _: &str, _: u64) -> Outcome {
    unreachable!()
  }

  fn rebase_home(&self, _: &str, _: &str, _: &str) -> Outcome {
    unreachable!()
  }

  fn notify(&self, event: NativeEvent) {
    if let NativeEvent::Toast { title, .. } = event {
      self.record(format!("toast {title}"));
    }
  }
}

impl PopoverHost for FakeHost {
  fn starting_prompt(&self, _: &str, _: i64) -> Option<StartingPrompt> {
    self.prompt.clone()
  }

  fn branches(&self, repo_path: &str) -> Result<Vec<JjBranch>, String> {
    self.record(format!("branches {repo_path}"));
    Ok(
      self
        .branches
        .iter()
        .map(|name| JjBranch {
          name: (*name).into(),
          is_current: false,
        })
        .collect(),
    )
  }
}

struct Harness {
  cx: VisualTestContext,
  popover: Entity<Popover>,
  sent: Rc<RefCell<Vec<ScreenAction>>>,
  closed: Rc<Cell<bool>>,
  host: Arc<FakeHost>,
  _closed: gpui::Subscription,
}

impl WindowHarness for Harness {
  fn cx(&mut self) -> &mut VisualTestContext {
    &mut self.cx
  }
}

impl Harness {
  fn new(cx: &mut TestAppContext, kind: Kind, host: FakeHost) -> Self {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink: ActionSink = {
      let sent = sent.clone();
      Rc::new(move |action, _| sent.borrow_mut().push(action))
    };
    cx.update(theme::init);
    let host = Arc::new(host);
    let dyn_host: Arc<dyn PopoverHost> = host.clone();
    let anchor = Bounds::new(point(px(700.), px(10.)), size(px(80.), px(32.)));
    let (popover, cx) =
      cx.add_window_view(|_, cx| Popover::new(kind, anchor, false, dyn_host, sink, cx));
    let mut cx = cx.clone();
    let closed = Rc::new(Cell::new(false));
    let subscription = {
      let closed = closed.clone();
      cx.update(|_, cx| cx.subscribe(&popover, move |_, _: &Closed, _| closed.set(true)))
    };
    Self {
      cx,
      popover,
      sent,
      closed,
      host,
      _closed: subscription,
    }
  }

  /// The names of the branches the user can pick.
  fn branches(&mut self) -> Vec<String> {
    self
      .rendered()
      .query_all_by_role(gpui_testing_library::by::role(gpui::Role::ListBoxOption))
      .iter()
      .filter_map(|option| option.name())
      .collect()
  }

  fn keys(&mut self, keys: &str) {
    self.cx.run_until_parked();
    self.cx.simulate_keystrokes(keys);
    self.cx.run_until_parked();
  }

  fn sent(&self) -> Vec<ScreenAction> {
    self.sent.borrow().clone()
  }
}

fn press(id: &str) -> ScreenAction {
  ScreenAction::Press { id: id.into() }
}

fn field(field: &str, value: &str) -> ScreenAction {
  ScreenAction::Field {
    field: field.into(),
    value: value.into(),
  }
}

fn details() -> Kind {
  Kind::Details(DetailsSpec {
    repo_path: "/repo".into(),
    workspace_id: 7,
    branch: "feature/login".into(),
    target: "main".into(),
    created_at: "2024-03-05T14:07:09Z".into(),
  })
}

fn prompt_host() -> FakeHost {
  FakeHost {
    prompt: Some(StartingPrompt {
      id: 12,
      text: "Add a login form".into(),
    }),
    ..Default::default()
  }
}

fn target(branches: Vec<&'static str>) -> (Kind, FakeHost) {
  (
    Kind::Target(TargetSpec {
      repo_path: "/repo".into(),
      current: Some("main".into()),
      branches: None,
    }),
    FakeHost {
      branches,
      ..Default::default()
    },
  )
}

fn workflow(filename: &str, latest: Option<&str>) -> Workflow {
  Workflow {
    filename: filename.into(),
    name: filename.trim_end_matches(".yml").into(),
    latest: latest.map(|status| (3, status.to_string())),
  }
}

fn checks_input() -> ChecksInput {
  ChecksInput {
    data: ChecksData {
      workflows: vec![
        workflow("lint.yml", Some("passed")),
        workflow("test.yml", None),
      ],
      trusted: true,
      setup: None,
    },
    ci: None,
    running: Vec::new(),
    running_workflows: Vec::new(),
    setup_rerunning: false,
    logs: true,
  }
}

fn checks(input: ChecksInput) -> Kind {
  Kind::Checks(input)
}

#[test]
fn check_durations_read_like_the_header_list() {
  assert_eq!(check_duration(9), "9s");
  assert_eq!(check_duration(61), "1m 1s");
  assert_eq!(check_duration(3725), "1h 2m 5s");
}

#[test]
fn ci_buckets_fold_into_three_states() {
  assert_eq!(ci_state("pass"), "success");
  assert_eq!(ci_state("skipping"), "success");
  assert_eq!(ci_state("fail"), "failure");
  assert_eq!(ci_state("cancel"), "failure");
  assert_eq!(ci_state("pending"), "pending");
}

#[test]
fn checks_roll_up_into_one_state() {
  let mut data = ChecksData::default();
  assert_eq!(data.rollup(&[]), ("none", 0, 0));
  data.workflows = vec![workflow("a.yml", Some("passed")), workflow("b.yml", None)];
  assert_eq!(data.rollup(&[]), ("not-run", 1, 2));
  data.workflows[1].latest = Some((4, "passed".into()));
  assert_eq!(data.rollup(&[]), ("passed", 2, 2));
  data.workflows[1].latest = Some((4, "failed".into()));
  assert_eq!(data.rollup(&[]), ("failed", 1, 2));
  assert_eq!(data.rollup(&["b.yml".to_string()]), ("running", 1, 2));
}

#[test]
fn setup_holds_checks_back_until_it_finishes() {
  let mut data = ChecksData {
    trusted: true,
    ..Default::default()
  };
  assert!(data.can_run());
  data.setup = Some(Setup {
    configured: true,
    status: "running".into(),
  });
  assert!(!data.can_run());
  data.setup = Some(Setup {
    configured: true,
    status: "passed".into(),
  });
  assert!(data.can_run());
  data.trusted = false;
  assert!(!data.can_run());
}

#[gpui::test]
fn details_list_the_workspace_and_its_starting_prompt(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), prompt_host());
  assert!(h
    .rendered()
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Dialog))
    .is_some());
  assert!(h.shows(gpui::Role::Paragraph, "Add a login form"));
  assert!(h.shows(gpui::Role::Button, "View full prompt"));
  assert!(!h.shows(gpui::Role::Status, "No prompt recorded"));
  let shown = h.popover.read_with(&h.cx, |p, _| match &p.content {
    Content::Details(state) => state.prompt().cloned(),
    _ => None,
  });
  assert_eq!(shown.map(|p| p.text), Some("Add a login form".to_string()));
}

#[gpui::test]
fn details_say_when_no_prompt_was_recorded(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), FakeHost::default());
  assert!(h.shows(gpui::Role::Status, "No prompt recorded"));
  assert!(!h.shows(gpui::Role::Button, "Copy"));
}

#[gpui::test]
fn details_copy_the_prompt_and_toast(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), prompt_host());
  h.click("details-copy");
  assert_eq!(
    h.cx.read_from_clipboard().and_then(|item| item.text()),
    Some("Add a login form".to_string())
  );
  assert!(h.host.calls().contains(&"toast Prompt copied".to_string()));
  assert!(!h.closed.get());
}

#[gpui::test]
fn details_hand_the_full_prompt_to_react(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), prompt_host());
  h.click("details-view-full");
  assert_eq!(
    h.sent(),
    vec![ScreenAction::Field {
      field: "workspace.viewFullPrompt".into(),
      value: 12.into()
    }]
  );
  assert!(h.closed.get());
}

#[gpui::test]
fn popovers_close_from_an_outside_press_and_escape(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), prompt_host());
  h.cx.run_until_parked();
  h.cx
    .simulate_click(point(px(10.), px(600.)), Modifiers::none());
  h.cx.run_until_parked();
  assert!(h.closed.get());

  let mut h = Harness::new(cx, details(), prompt_host());
  h.keys("escape");
  assert!(h.closed.get());
}

/// A view with a button under a popover's backdrop.
struct Under {
  clicks: Rc<Cell<usize>>,
  popover: Entity<Popover>,
}

impl Render for Under {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    let clicks = self.clicks.clone();
    div()
      .size_full()
      .child(
        div()
          .id("under")
          .absolute()
          .left(px(0.))
          .top(px(500.))
          .size(px(100.))
          .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
      )
      .child(
        div()
          .absolute()
          .top_0()
          .left_0()
          .child(self.popover.clone()),
      )
  }
}

#[gpui::test]
fn a_press_outside_does_not_reach_what_is_under_the_backdrop(cx: &mut TestAppContext) {
  cx.update(theme::init);
  let clicks = Rc::new(Cell::new(0));
  let host: Arc<dyn PopoverHost> = Arc::new(prompt_host());
  let anchor = Bounds::new(point(px(700.), px(10.)), size(px(80.), px(32.)));
  let (_, cx) = cx.add_window_view({
    let clicks = clicks.clone();
    move |_, cx| {
      let popover =
        cx.new(|cx| Popover::new(details(), anchor, false, host, Rc::new(|_, _| {}), cx));
      Under { clicks, popover }
    }
  });
  cx.run_until_parked();
  cx.simulate_click(point(px(50.), px(550.)), Modifiers::none());
  cx.run_until_parked();
  assert_eq!(clicks.get(), 0);
}

#[gpui::test]
fn the_backdrop_covers_the_window(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), prompt_host());
  h.cx.run_until_parked();
  let backdrop = h
    .cx
    .debug_bounds("header-popover-backdrop")
    .expect("backdrop");
  let viewport = h.cx.update(|window, _| window.viewport_size());
  assert_eq!(backdrop.size, viewport);
}

#[gpui::test]
fn a_press_inside_the_popover_keeps_it_open(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, details(), prompt_host());
  h.click("workspace-details-popover");
  assert!(!h.closed.get());
}

#[gpui::test]
fn target_lists_the_repository_branches(cx: &mut TestAppContext) {
  let (kind, host) = target(vec!["main", "develop", "release"]);
  let mut h = Harness::new(cx, kind, host);
  assert_eq!(h.branches(), ["main", "develop", "release"]);
  assert!(h.host.calls().contains(&"branches /repo".to_string()));
}

/// Branches read ahead while the pointer rested on the button list in the
/// first frame, with nothing loading, and are read again behind.
#[gpui::test]
fn target_lists_branches_read_ahead_at_once(cx: &mut TestAppContext) {
  let (mut kind, host) = target(vec!["main", "develop"]);
  if let Kind::Target(spec) = &mut kind {
    spec.branches = Some(vec!["main".into(), "develop".into()]);
  }
  let mut h = Harness::new(cx, kind, host);
  h.cx.update(|window, cx| {
    window.refresh();
    window.draw(cx).clear(cx);
  });
  assert!(h.cx.debug_bounds("branch-option-1").is_some());
  assert!(h.cx.debug_bounds("target-loading").is_none());
  assert!(h.shows(gpui::Role::ListBoxOption, "develop"));
  assert!(h.host.calls().contains(&"branches /repo".to_string()));
}

#[gpui::test]
fn target_filters_with_the_search_field(cx: &mut TestAppContext) {
  let (kind, host) = target(vec!["main", "develop", "release"]);
  let mut h = Harness::new(cx, kind, host);
  h.cx.run_until_parked();
  h.cx.simulate_input("rel");
  h.cx.run_until_parked();
  assert_eq!(h.branches(), ["release"]);
  assert_eq!(
    h.popover.read_with(&h.cx, |p, _| match &p.content {
      Content::Target(state) => state.selected().map(str::to_string),
      _ => None,
    }),
    Some("release".to_string())
  );
}

#[gpui::test]
fn target_says_when_no_branch_matches(cx: &mut TestAppContext) {
  let (kind, host) = target(vec!["main"]);
  let mut h = Harness::new(cx, kind, host);
  h.cx.run_until_parked();
  h.cx.simulate_input("zzz");
  h.cx.run_until_parked();
  assert!(h.shows(gpui::Role::Status, "No branches match"));
}

#[gpui::test]
fn target_picks_with_the_keyboard(cx: &mut TestAppContext) {
  let (kind, host) = target(vec!["main", "develop", "release"]);
  let mut h = Harness::new(cx, kind, host);
  h.cx.run_until_parked();
  h.keys("down");
  h.keys("down");
  h.keys("up");
  h.keys("enter");
  assert_eq!(h.sent(), vec![field("workspace.target", "develop")]);
  assert!(h.closed.get());
}

/// The arrows, End, Home and PageDown move the selection; Enter picks it.
#[gpui::test]
fn target_moves_the_selection_with_list_keys(cx: &mut TestAppContext) {
  let (kind, host) = target(vec!["main", "develop", "release"]);
  let mut h = Harness::new(cx, kind, host);
  h.cx.run_until_parked();
  h.keys("end");
  h.keys("up");
  h.keys("home");
  h.keys("pagedown");
  h.keys("enter");
  assert_eq!(h.sent(), vec![field("workspace.target", "release")]);
}

#[gpui::test]
fn target_picks_with_a_click(cx: &mut TestAppContext) {
  let (kind, host) = target(vec!["main", "develop"]);
  let mut h = Harness::new(cx, kind, host);
  h.click("branch-option-1");
  assert_eq!(h.sent(), vec![field("workspace.target", "develop")]);
  assert!(h.closed.get());
}

#[gpui::test]
fn checks_run_one_workflow_or_all(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, checks(checks_input()), FakeHost::default());
  assert!(h.shows(gpui::Role::Button, "Run all checks"));
  h.click("checks-run-1");
  h.click("checks-run-all");
  assert_eq!(
    h.sent(),
    vec![
      field("workspace.checksRun", "test.yml"),
      press("workspace.checksRunAll")
    ]
  );
  assert!(!h.closed.get());
}

#[gpui::test]
fn checks_hold_back_until_the_repository_is_trusted(cx: &mut TestAppContext) {
  let mut input = checks_input();
  input.data.trusted = false;
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  h.click("checks-run-1");
  h.click("checks-run-all");
  assert!(h.sent().is_empty());
  h.click("checks-trust");
  assert_eq!(h.sent(), vec![press("workspace.checksTrust")]);
}

#[gpui::test]
fn checks_disable_a_workflow_that_is_running(cx: &mut TestAppContext) {
  let mut input = checks_input();
  input.running = vec!["test.yml".into()];
  input.running_workflows = vec!["test.yml".into()];
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  h.click("checks-run-1");
  h.click("checks-run-all");
  assert!(h.sent().is_empty());
}

#[gpui::test]
fn checks_rerun_the_setup_script(cx: &mut TestAppContext) {
  let mut input = checks_input();
  input.data.setup = Some(Setup {
    configured: true,
    status: "failed".into(),
  });
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  h.click("checks-setup");
  assert_eq!(h.sent(), vec![press("workspace.checksRerunSetup")]);
}

#[gpui::test]
fn checks_close_to_show_the_logs(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, checks(checks_input()), FakeHost::default());
  h.click("checks-view-logs");
  assert_eq!(h.sent(), vec![press("workspace.checksLogs")]);
  assert!(h.closed.get());

  let mut input = checks_input();
  input.logs = false;
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  assert!(!h.shows(gpui::Role::Button, "View logs"));
}

#[gpui::test]
fn checks_list_pull_request_checks_failed_first(cx: &mut TestAppContext) {
  let mut input = checks_input();
  let check = |name: &str, bucket: &str, link: &str| PrCheckEntry {
    name: name.into(),
    bucket: bucket.into(),
    link: link.into(),
    duration_secs: Some(65),
  };
  input.ci = Some(PrCiStatus {
    state: "failure".into(),
    total: 2,
    passed: 1,
    failed: 1,
    pending: 0,
    checks: vec![
      check("build", "pass", ""),
      check("e2e", "fail", "https://github.com/tznc/treq/actions/runs/1"),
    ],
  });
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  assert!(h.shows(gpui::Role::Heading, "GitHub checks · 1/2"));
  let first = h.cx.debug_bounds("ci-check-0").expect("first");
  let second = h.cx.debug_bounds("ci-check-1").expect("second");
  assert!(first.top() < second.top());
  h.click("ci-check-0");
  assert!(h
    .host
    .calls()
    .contains(&"open https://github.com/tznc/treq/actions/runs/1".to_string()));
}

fn failing_ci() -> PrCiStatus {
  let check = |name: &str, bucket: &str, link: &str| PrCheckEntry {
    name: name.into(),
    bucket: bucket.into(),
    link: link.into(),
    duration_secs: None,
  };
  PrCiStatus {
    state: "failure".into(),
    total: 3,
    passed: 1,
    failed: 2,
    pending: 0,
    checks: vec![
      check("build", "pass", ""),
      check("lint", "fail", "https://github.com/o/r/actions/runs/1"),
      check("e2e", "cancel", ""),
    ],
  }
}

#[gpui::test]
fn checks_send_failing_pull_request_checks_to_an_agent(cx: &mut TestAppContext) {
  let mut input = checks_input();
  input.ci = Some(failing_ci());
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  let screen = h.rendered();
  let fix = screen
    .get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("Fix failing checks"));
  screen.user().click(&fix);
  h.cx.run_until_parked();
  assert!(h.closed.get(), "the popover closes");
  let sent = h.sent();
  assert_eq!(sent.len(), 1, "{sent:?}");
  let ScreenAction::Field { field, value } = &sent[0] else {
    panic!("{sent:?}");
  };
  assert_eq!(field, "workspace.fixChecks");
  let prompt = value.as_str().expect("prompt");
  assert!(
    prompt.contains("- lint: https://github.com/o/r/actions/runs/1"),
    "{prompt}"
  );
  assert!(prompt.contains("- e2e"), "{prompt}");
  assert!(!prompt.contains("build"), "{prompt}");
}

#[gpui::test]
fn checks_disable_fix_while_none_fail(cx: &mut TestAppContext) {
  let mut input = checks_input();
  let mut ci = failing_ci();
  ci.checks.retain(|c| c.bucket == "pass");
  input.ci = Some(ci);
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  let screen = h.rendered();
  let fix = screen
    .get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("Fix failing checks"));
  screen.user().click(&fix);
  h.cx.run_until_parked();
  assert!(h.sent().is_empty(), "{:?}", h.sent());
  assert!(!h.closed.get(), "the popover stays open");
}

/// Hovers the Fix button past the tooltip delay and returns the tooltip shown.
fn fix_tooltip(h: &mut Harness) -> Option<String> {
  let screen = h.rendered();
  let fix = screen
    .get_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("Fix failing checks"));
  screen.user().hover(&fix);
  h.cx
    .executor()
    .advance_clock(crate::gpui_shell::tooltips::DELAY);
  h.cx.run_until_parked();
  let screen = h.rendered();
  screen
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Tooltip))
    .and_then(|t| t.name())
}

#[gpui::test]
fn checks_fix_tooltip_says_what_it_does(cx: &mut TestAppContext) {
  let mut input = checks_input();
  input.ci = Some(failing_ci());
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  assert_eq!(
    fix_tooltip(&mut h).as_deref(),
    Some("Start an agent to fix the failing checks")
  );
}

#[gpui::test]
fn checks_fix_tooltip_says_why_it_is_disabled(cx: &mut TestAppContext) {
  let mut input = checks_input();
  let mut ci = failing_ci();
  ci.checks.retain(|c| c.bucket == "pass");
  input.ci = Some(ci);
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  assert_eq!(
    fix_tooltip(&mut h).as_deref(),
    Some("No failing checks to fix")
  );
}

#[gpui::test]
fn checks_list_the_wip_status_last_as_inactive(cx: &mut TestAppContext) {
  let mut input = checks_input();
  let check = |name: &str, bucket: &str| PrCheckEntry {
    name: name.into(),
    bucket: bucket.into(),
    link: String::new(),
    duration_secs: None,
  };
  input.ci = Some(PrCiStatus {
    state: "success".into(),
    total: 1,
    passed: 1,
    failed: 0,
    pending: 0,
    checks: vec![
      check("WIP", crate::github::INACTIVE),
      check("build", "pass"),
    ],
  });
  let mut h = Harness::new(cx, checks(input), FakeHost::default());
  // Below the counted checks, labelled instead of spinning.
  let screen = h.rendered();
  let inactive =
    screen.get_by_role(gpui_testing_library::by::role(gpui::Role::Label).name("WIP inactive"));
  let first = h.cx.debug_bounds("ci-check-0").expect("first");
  assert!(first.top() < inactive.bounds().top());
  assert!(screen
    .query_by_role(gpui_testing_library::by::role(gpui::Role::Label).name("build inactive"))
    .is_none());
}

#[gpui::test]
fn checks_follow_the_workspace_view(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, checks(checks_input()), FakeHost::default());
  assert!(!h.shows(gpui::Role::Button, "Run deploy"));
  let mut input = checks_input();
  input.data.workflows.push(workflow("deploy.yml", None));
  h.popover
    .update(&mut h.cx, |popover, cx| popover.set_checks(input, cx));
  assert!(h.shows(gpui::Role::Button, "Run deploy"));
}
