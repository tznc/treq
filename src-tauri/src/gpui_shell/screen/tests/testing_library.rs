//! Screen tests written with gpui-testing-library: they find elements by
//! role, name and text, as the React integration tests did with Testing
//! Library, and act through GPUI's real pointer and keyboard dispatch.
//! Elements opt in with `.test_support()` plus a role and accessible name.

use gpui::{Role, TestAppContext};
use gpui_testing_library::prelude::*;

use super::*;

// agent-notification-setting.test.tsx

/// Scrolls the Application tab to its end.
fn scroll_settings_to_end(screen: &gpui_testing_library::Screen) {
  let page = screen.get_by_role(by::role(Role::ComboBox).name("Theme"));
  screen.fire_event().scroll(
    &page,
    gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-20000.))),
  );
  screen.redraw();
}

/// The toggle sits below the setup checklist, so scroll the page to it.
fn notify_toggle(screen: &gpui_testing_library::Screen) -> gpui_testing_library::Node {
  let name = "Notify when an agent finishes";
  let page = screen.get_by_role(by::role(Role::ComboBox).name("Theme"));
  screen.fire_event().scroll(
    &page,
    gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-2000.))),
  );
  screen.redraw();
  screen.get_by_role(by::role(Role::Switch).name(name))
}

#[gpui::test]
fn the_agent_finished_notification_is_on_by_default(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings_route("application"));
  let screen = h.rendered();
  let toggle = notify_toggle(&screen);
  expect(&toggle).to_be_checked();
}

#[gpui::test]
fn turning_the_agent_finished_notification_off_saves_it(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let screen = h.rendered();
  let user = screen.user();

  let toggle = notify_toggle(&screen);
  user.click(&toggle);
  expect(&toggle).not().to_be_checked();
  // The switch saves as it flips, with no Save button and no toast.
  h.cx.run_until_parked();

  let writes = host.writes();
  assert!(
    writes
      .iter()
      .any(|w| w.starts_with("set ") && w.contains("notify_agent_finished=false")),
    "{writes:?}"
  );
  assert!(
    !writes.iter().any(|w| w.starts_with("notify toast")),
    "{writes:?}"
  );
}

// The prompt's Send button.

#[gpui::test]
fn the_prompt_dialog_sends_in_edit_mode_from_the_send_button(cx: &mut TestAppContext) {
  let (mut h, host) = modal_harness(cx, FakeHost::default(), agent_modal());
  let screen = h.rendered();
  let user = screen.user();
  expect(screen.get_by_role(by::role(Role::Dialog).name("Start a new agent session")))
    .to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("More submit options"))
    .is_none());
  assert!(screen
    .query_by_role(by::role(Role::Button).name("Edit"))
    .is_none());
  let send = screen.get_by_role(by::role(Role::Button).name("Send"));
  expect(&send).to_be_enabled();
  user.click(&send);
  assert_eq!(tasks(&mut h, &host)[0].mode, "acceptEdits");
}

#[gpui::test]
fn the_send_button_is_disabled_without_a_prompt(cx: &mut TestAppContext) {
  let mut modal = agent_modal();
  modal["initialPrompt"] = serde_json::Value::Null;
  let (mut h, _) = modal_harness(cx, FakeHost::default(), modal);
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Send"))).to_be_disabled();
}

#[gpui::test]
fn the_prompt_dialog_targets_the_workspace_it_opened_on(cx: &mut TestAppContext) {
  let (mut h, _) = modal_harness(cx, FakeHost::default(), agent_modal());
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Workspace: treq/login"))).to_be_visible();

  let mut on_main = agent_modal();
  on_main["initialWorkspaceId"] = serde_json::Value::Null;
  h.set_modal(None);
  h.set_modal(Some(on_main));
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Workspace: main"))).to_be_visible();
}

#[gpui::test]
fn agents_without_plan_mode_send_the_same_way(cx: &mut TestAppContext) {
  let host = FakeHost::with_settings(&[("/repo:default_agent", "codex")]);
  let (mut h, _) = modal_harness(cx, host, agent_modal());
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Send"))).to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("Run"))
    .is_none());
}

// default-agent.test.tsx (UI parts)

#[gpui::test]
fn the_agent_picker_lists_every_agent(cx: &mut TestAppContext) {
  let (mut h, _) = modal_harness(cx, FakeHost::default(), agent_modal());
  let screen = h.rendered();
  let picker = screen.get_by_role(by::role(Role::ComboBox).name("Agent"));
  expect(&picker).to_have_value("Claude");
  screen.user().click(&picker);
  screen.redraw();
  expect(&picker).to_be_expanded();
  let agents: Vec<String> = screen
    .get_all_by_role(by::role(Role::MenuItem))
    .iter()
    .filter_map(|n| n.name())
    .collect();
  assert_eq!(
    agents,
    ["Claude", "Codex", "Cursor", "Copilot", "Devin", "Gemini"]
  );
}

#[gpui::test]
fn escape_closes_the_workspace_picker_then_the_dialog(cx: &mut TestAppContext) {
  let (mut h, _) = modal_harness(cx, FakeHost::default(), agent_modal());
  let screen = h.rendered();
  let user = screen.user();
  user.click(&screen.get_by_role(by::role(Role::Button).name("Workspace: treq/login")));
  let search = screen.get_by_role(by::role(Role::TextInput).name("Search workspaces…"));
  expect(&search).to_have_focus();

  user.keyboard("{Escape}");
  assert!(screen
    .query_by_role(by::role(Role::TextInput).name("Search workspaces…"))
    .is_none());
  assert!(h.sent().is_empty(), "{:?}", h.sent());

  user.keyboard("{Escape}");
  assert_eq!(h.sent(), vec![press("agentPrompt.close")]);
}

#[gpui::test]
fn the_agent_picker_hides_agents_that_are_not_installed(cx: &mut TestAppContext) {
  let host = FakeHost {
    installed: vec![
      ("claude", true),
      ("codex", false),
      ("cursor-agent", true),
      ("copilot", false),
      ("devin", false),
      ("gemini", false),
    ],
    ..FakeHost::default()
  };
  let (mut h, _) = modal_harness(cx, host, agent_modal());
  // The dialog is built on its first draw, and only then looks up the tools.
  h.rendered();
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::ComboBox).name("Agent")));
  let agents: Vec<String> = screen
    .get_all_by_role(by::role(Role::MenuItem))
    .iter()
    .filter_map(|n| n.name())
    .collect();
  assert_eq!(agents, ["Claude", "Cursor"]);
}

#[gpui::test]
fn choosing_another_agent_offers_to_make_it_the_repo_default(cx: &mut TestAppContext) {
  let (mut h, host) = modal_harness(cx, FakeHost::default(), agent_modal());
  let screen = h.rendered();
  let user = screen.user();
  let save_default = by::role(Role::CheckBox).name("Set as default for this repo");
  assert!(screen.query_by_role(save_default.clone()).is_none());

  user.click(&screen.get_by_role(by::role(Role::ComboBox).name("Agent")));
  user.click(&screen.get_by_role(by::role(Role::MenuItem).name("Codex")));
  let checkbox = screen.get_by_role(save_default.clone());
  expect(&checkbox).not().to_be_checked();
  user.click(&checkbox);
  expect(&checkbox).to_be_checked();

  // Back on the configured agent, there is nothing to save.
  user.click(&screen.get_by_role(by::role(Role::ComboBox).name("Agent")));
  user.click(&screen.get_by_role(by::role(Role::MenuItem).name("Claude")));
  screen.redraw();
  assert!(screen.query_by_role(save_default.clone()).is_none());

  user.click(&screen.get_by_role(by::role(Role::ComboBox).name("Agent")));
  user.click(&screen.get_by_role(by::role(Role::MenuItem).name("Codex")));
  user.click(&screen.get_by_role(save_default));
  user.click(&screen.get_by_role(by::role(Role::Button).name("Send")));
  let start = &tasks(&mut h, &host)[0];
  assert_eq!(start.agent, "codex");
  assert!(start.save_as_repo_default);
}

// workspace/create-dialog-branch-name.test.tsx

#[gpui::test]
fn the_create_dialog_names_the_branch_from_the_title(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    workspaces: vec![workspace_dialogs::workspace(7, "treq/login", Some("main"))],
    ..FakeHost::default()
  });
  let snapshot: ScreenSnapshot = serde_json::from_value(serde_json::json!({
    "kind": "onboarding",
    "dark": false,
    "modal": { "kind": "workspaceDialog", "repoPath": "/repo", "key": 1, "defaults": {} },
  }))
  .expect("snapshot");
  let mut h = Harness::with_host(cx, snapshot, host.clone());
  let screen = h.rendered();
  let user = screen.user();
  expect(screen.get_by_role(by::role(Role::Heading).name("Stack a new workspace"))).to_be_visible();

  user.type_text(&screen.get_by_label_text("Title"), "Dark Mode");
  // The branch check is debounced.
  h.cx
    .background_executor
    .advance_clock(std::time::Duration::from_millis(600));
  h.cx.run_until_parked();
  screen.redraw();
  expect(screen.get_by_label_text("Branch name")).to_have_value("treq/dark-mode");

  user.click(&screen.get_by_role(by::role(Role::Button).name("Create workspace")));
  h.cx.run_until_parked();
  assert!(host
    .calls()
    .iter()
    .any(|c| c.starts_with("create treq/dark-mode")));
  screen.redraw();
  assert!(screen
    .query_by_role(by::role(Role::Heading).name("Stack a new workspace"))
    .is_none());
}

// settings.test.tsx: the tabs

#[gpui::test]
fn settings_tabs_show_which_one_is_open(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings_route("application"));
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Tab).name("Application"))).to_be_selected();
  let repository = screen.get_by_role(by::role(Role::Tab).name("Repository"));
  expect(&repository).not().to_be_selected();
  screen.user().click(&repository);
  h.cx.run_until_parked();
  assert!(h
    .sent()
    .contains(&field("settings.tab", "repository".into())));
}

// feature-preview.test.tsx: the Skills tab follows its preview switch.

#[gpui::test]
fn turning_skills_installation_on_shows_the_skills_tab(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[(
    "feature_preview.skillsInstallation",
    "false",
  )]));
  let mut h = Harness::with_host(cx, settings_route("preview"), host.clone());
  let screen = h.rendered();
  assert!(screen
    .query_by_role(by::role(Role::Tab).name("Skills"))
    .is_none());
  let toggle = screen.get_by_role(by::role(Role::Switch).name("Skills installation"));
  expect(&toggle).not().to_be_checked();
  screen.user().click(&toggle);
  h.cx.run_until_parked();
  screen.redraw();
  expect(&toggle).to_be_checked();
  expect(screen.get_by_role(by::role(Role::Tab).name("Skills"))).to_be_visible();
  assert!(host
    .writes()
    .contains(&"set feature_preview.skillsInstallation=true".to_string()));
}

// The commit box: Commit waits for a message.

#[gpui::test]
fn commit_does_nothing_until_a_message_is_typed(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, changes_host(), changes_route());
  let screen = h.rendered();
  let user = screen.user();
  let commit = || screen.get_by_role(by::role(Role::Button).name("Commit"));
  user.click(&commit());
  h.click("commit-message");
  user.keyboard("   ");
  user.click(&commit());
  h.cx.run_until_parked();
  let screen = h.rendered();
  assert!(
    screen
      .query_by_role(by::role(Role::Alert).name("Enter a commit message."))
      .is_none(),
    "a disabled Commit asks nothing"
  );
  assert!(!host.writes().iter().any(|w| w.starts_with("commit")));
  h.click("commit-message");
  user.keyboard("Fix");
  user.click(&commit());
  h.cx.run_until_parked();
  assert!(
    host
      .writes()
      .contains(&"commit Some(7) \"Fix\"".to_string()),
    "{:?}",
    host.writes()
  );
}

// The remote chooser can be closed without choosing.

#[gpui::test]
fn the_remote_chooser_closes_from_its_x(cx: &mut TestAppContext) {
  let (mut h, _) = remote_harness(
    cx,
    FakeHost::default(),
    setup_route(true, serde_json::json!({})),
  );
  let screen = h.rendered();
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Close")));
  assert_eq!(h.sent(), vec![press("remote.setup.close")]);
}

// Every control is reachable by name: these had none, so a screen reader
// read them as "button" and e2e tests clicked them by position.

fn button(name: &str) -> gpui_testing_library::ByRole {
  by::role(Role::Button).name(name)
}

#[gpui::test]
fn the_workspace_header_names_its_icon_buttons(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, feature_host(), workspace_route());
  let screen = h.rendered();
  for name in [
    "Workspace target",
    "View PR (#42, open)",
    "Open PR on web",
    "Sync with remote: 2 to push",
    "More workspace actions",
  ] {
    expect(screen.get_by_role(button(name))).to_be_visible();
  }
}

#[gpui::test]
fn the_workspace_header_names_the_create_pr_buttons(cx: &mut TestAppContext) {
  let host = FakeHost {
    loaded: feature_loaded(),
    pr: workspace_data::PrCache {
      pr: Some(None),
      ci: None,
    },
    ..FakeHost::default()
  };
  let (mut h, _) = workspace_harness(cx, host, workspace_route());
  let screen = h.rendered();
  expect(screen.get_by_role(button("Create PR"))).to_be_visible();
  expect(screen.get_by_role(button("More create PR options"))).to_be_visible();
}

#[gpui::test]
fn the_create_dialog_names_its_target_button(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, workspace_dialogs::dialog(serde_json::json!({})));
  let screen = h.rendered();
  expect(screen.get_by_role(button("Workspace target"))).to_be_visible();
}

#[gpui::test]
fn the_prerequisites_recheck_is_named(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    listing: listing(),
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, onboarding(), host);
  let screen = h.rendered();
  // It is in this computer's tools popover.
  let user = screen.user();
  // Nothing is installed in the fake, so its button says so.
  user.click(&screen.get_by_role(button("Tools missing on This computer")));
  expect(screen.get_by_role(button("Check again"))).to_be_visible();
}

#[gpui::test]
fn settings_selects_are_named_after_their_fields(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings_route("application"));
  let screen = h.rendered();
  for name in [
    "Theme",
    "Font size",
    "Claude Code model",
    "Default agent",
    "Conflict marker style",
  ] {
    expect(screen.get_by_role(by::role(Role::ComboBox).name(name))).to_be_visible();
  }
}

#[gpui::test]
fn the_view_pr_button_reads_the_pull_requests_status(cx: &mut TestAppContext) {
  for (state, draft, label) in [
    ("OPEN", true, "Draft"),
    ("OPEN", false, "Open"),
    ("CLOSED", false, "Closed"),
    ("MERGED", false, "Merged"),
  ] {
    let mut host = feature_host();
    if let Some(Some(pr)) = host.pr.pr.as_mut() {
      pr.state = state.into();
      pr.is_draft = draft;
    }
    let (mut h, _) = workspace_harness(cx, host, workspace_route());
    let screen = h.rendered();
    let name = format!("View PR (#42, {})", label.to_lowercase());
    screen.get_by_role(by::role(Role::Button).name(name.as_str()));
  }
}

// The terminal pane (QA: a new shell hidden past the row's edge)

#[gpui::test]
fn a_new_shell_takes_focus_fully_in_view(cx: &mut TestAppContext) {
  let (mut h, host) = workspace_harness(cx, terminal_host(), terminal_route(serde_json::json!({})));
  set_terminal(&mut h, serde_json::json!({ "activeSessionId": 3 }));
  click_terminal(&mut h);
  // Each column keeps 40% of the row: two shells beside the agent overflow it.
  h.cx.simulate_keystrokes("cmd-\\");
  h.cx.run_until_parked();
  h.cx.simulate_keystrokes("cmd-\\");
  h.cx.run_until_parked();
  let shown = h.rendered();
  let shells = shown.query_all_by_role(by::role(Role::Group).name("Shell terminal"));
  assert_eq!(shells.len(), 2);
  let last = shells[1].snapshot();
  assert_eq!(
    last.visible_bounds(),
    last.bounds(),
    "the new shell is scrolled fully into view"
  );
  // In the 1400px window, past the agent and the first shell.
  assert!(
    last.bounds().right() <= gpui::px(1400.),
    "{:?}",
    last.bounds()
  );
  let first = shown.get_by_role(by::role(Role::Group).name("Claude 1 terminal"));
  assert!(first.bounds().left() < shells[0].bounds().left());
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::ScrollBar).name("Scroll terminals"))).to_be_visible();

  // What is typed goes to the new shell.
  h.cx.simulate_input("x");
  h.cx.run_until_parked();
  let spawned: Vec<String> = host
    .calls()
    .into_iter()
    .filter_map(|c| {
      c.strip_prefix("spawn ")
        .and_then(|rest| rest.split(' ').next().map(str::to_string))
    })
    .filter(|id| id.starts_with("shell-"))
    .collect();
  assert_eq!(spawned.len(), 2, "{:?}", host.calls());
  assert!(
    host
      .calls()
      .contains(&format!("write {} \"x\"", spawned[1])),
    "{:?}",
    host.calls()
  );
}

#[gpui::test]
fn account_deletion_refusal_is_announced_as_an_alert_in_a_dialog(cx: &mut TestAppContext) {
  let reason = "You are the last owner of Acme. Make another member an owner, or delete the organization, before deleting your account.";
  let host = Arc::new(FakeHost {
    account_deletion: Some(crate::core::supabase::ApiError {
      status: 409,
      code: "last_owner".into(),
      message: reason.into(),
      correlation_id: None,
    }),
    ..FakeHost::default()
  });
  let mut h = signed_in_as_ada(cx, host);
  let s = h.rendered();
  s.user()
    .click(&s.get_by_role(by::role(Role::Button).name("Delete account")));
  let s = h.rendered();
  expect(s.get_by_role(by::role(Role::Dialog).name("Delete your Treq account?"))).to_be_visible();
  settings_act(
    &mut h,
    field("account.delete.email", "ada@example.com".into()),
  );
  h.click("account-delete-confirm");
  let s = h.rendered();
  expect(s.get_by_role(by::role(Role::Alert).name(reason))).to_be_visible();
}

#[gpui::test]
fn the_farewell_after_deleting_an_account_is_an_alert(cx: &mut TestAppContext) {
  let mut h = signed_in_as_ada(cx, Arc::new(FakeHost::default()));
  h.click("account-delete");
  settings_act(
    &mut h,
    field("account.delete.email", "ada@example.com".into()),
  );
  h.click("account-delete-confirm");
  h.set_account(account_state(serde_json::json!({})));
  let s = h.rendered();
  expect(s.get_by_role(by::role(Role::Alert).name("Sorry to see you go"))).to_be_visible();
}

fn setup_status(status: &str) -> crate::core::SetupScriptStatus {
  crate::core::SetupScriptStatus {
    configured: true,
    status: status.into(),
    run_id: Some(4),
  }
}

#[gpui::test]
fn code_tab_alerts_on_a_failed_setup_script_and_opens_its_logs(cx: &mut TestAppContext) {
  let host = FakeHost {
    setup_status: Some(setup_status("failed")),
    logs_preview: true,
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  let screen = h.rendered();
  expect(screen.get_by_role(
    by::role(Role::Alert).name(gpui_testing_library::TextMatch::regex("setup script")),
  ))
  .to_be_visible();
  h.click("code-setup-logs");
  h.cx.run_until_parked();
  assert!(
    h.sent().contains(&ScreenAction::Field {
      field: "workspace.openLogs".into(),
      value: "setup-script".into(),
    }),
    "{:?}",
    h.sent()
  );
}

#[gpui::test]
fn code_tab_offers_setup_logs_only_once_the_script_has_run(cx: &mut TestAppContext) {
  let host = FakeHost {
    setup_status: Some(crate::core::SetupScriptStatus {
      run_id: None,
      ..setup_status("pending")
    }),
    logs_preview: true,
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  let screen = h.rendered();
  expect(screen.get_by_role(
    by::role(Role::Alert).name(gpui_testing_library::TextMatch::regex("setup script")),
  ))
  .to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("View logs"))
    .is_none());
}

#[gpui::test]
fn code_tab_offers_no_setup_logs_without_the_logs_preview(cx: &mut TestAppContext) {
  let host = FakeHost {
    setup_status: Some(setup_status("failed")),
    ..code_host()
  };
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  let screen = h.rendered();
  expect(screen.get_by_role(
    by::role(Role::Alert).name(gpui_testing_library::TextMatch::regex("setup script")),
  ))
  .to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("View logs"))
    .is_none());
}

#[gpui::test]
fn code_tab_reruns_the_setup_script(cx: &mut TestAppContext) {
  let host = FakeHost {
    setup_status: Some(setup_status("passed")),
    ..code_host()
  };
  let (mut h, host) = workspace_harness(cx, host, code_route());
  h.click("code-status");
  h.click("code-setup-rerun");
  h.cx.run_until_parked();
  assert!(host.calls().contains(&"run setup 7".to_string()));
}

#[gpui::test]
fn code_tab_draws_no_setup_alert_without_a_setup_script(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  let screen = h.rendered();
  assert!(screen
    .query_by_role(
      by::role(Role::Alert).name(gpui_testing_library::TextMatch::regex("setup script"))
    )
    .is_none());
}

// Code tab file status

fn status_entry(name: &str, status: &str) -> crate::core::WorkspaceEntry {
  crate::core::WorkspaceEntry {
    name: name.into(),
    path: format!("/repo/.treq/workspaces/login/{name}"),
    is_directory: false,
    modified_at: None,
    submodule_pin: None,
    submodule_synced: None,
    status: Some(status.into()),
  }
}

#[gpui::test]
fn code_tab_marks_each_file_status_and_hides_untouched_files(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.overview.entries = vec![
    status_entry("README.md", "conflict"),
    status_entry("committed.txt", "committed"),
    status_entry("dirty.txt", "workingCopy"),
    status_entry(".gitignore", "untouched"),
  ];
  let (mut h, _) = workspace_harness(cx, host, code_route());
  let screen = h.rendered();
  let user = screen.user();

  for (file, status) in [
    ("README.md", "Conflicted"),
    ("committed.txt", "Committed"),
    ("dirty.txt", "Working copy change"),
  ] {
    expect(screen.get_by_role(by::role(Role::Button).name(file))).to_be_visible();
    expect(screen.get_by_role(by::role(Role::Image).name(status))).to_be_visible();
  }
  assert!(screen
    .query_by_role(by::role(Role::Button).name(".gitignore"))
    .is_none());

  let toggle = screen.get_by_role(by::role(Role::Button).name("Show 1 unchanged file"));
  expect(&toggle).to_be_collapsed();
  user.click(&toggle);
  expect(screen.get_by_role(by::role(Role::Button).name(".gitignore"))).to_be_visible();
  let hide = screen.get_by_role(by::role(Role::Button).name("Hide unchanged files"));
  expect(&hide).to_be_expanded();
  user.click(&hide);
  assert!(screen
    .query_by_role(by::role(Role::Button).name(".gitignore"))
    .is_none());
}

#[gpui::test]
fn code_tab_keeps_entries_without_a_status_visible(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("README.md"))).to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("Show 1 unchanged file"))
    .is_none());
}

#[gpui::test]
fn code_tab_lists_unchanged_files_below_their_toggle(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.overview.entries = vec![
    status_entry(".gitignore", "untouched"),
    status_entry("dirty.txt", "workingCopy"),
  ];
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-unchanged-toggle");
  let top = |h: &mut Harness, selector: &'static str| {
    h.cx.run_until_parked();
    h.cx.debug_bounds(selector).expect(selector).origin.y
  };
  let changed = top(&mut h, "code-entry-dirty.txt");
  let toggle = top(&mut h, "code-unchanged-toggle");
  let unchanged = top(&mut h, "code-entry-.gitignore");
  assert!(changed < toggle, "changed files come first");
  assert!(toggle < unchanged, "unchanged files follow the toggle row");
}

#[gpui::test]
fn code_tab_hides_unchanged_files_again_in_another_workspace(cx: &mut TestAppContext) {
  let mut host = code_host();
  host.overview.entries = vec![
    status_entry(".gitignore", "untouched"),
    status_entry("dirty.txt", "workingCopy"),
  ];
  let (mut h, _) = workspace_harness(cx, host, code_route());
  h.click("code-unchanged-toggle");
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name(".gitignore"))).to_be_visible();
  // The workspace screen hands the tab another workspace.
  h.screen.update(&mut h.cx, |s, cx| {
    let code = s
      .workspace
      .as_ref()
      .expect("workspace")
      .read(cx)
      .code
      .clone();
    code.expect("code tab").update(cx, |code, cx| {
      let mut parent = code.parent.clone();
      if let Some(workspace) = parent.workspace.as_mut() {
        workspace.id = 8;
      }
      code.set_parent(parent, false, cx);
    });
  });
  h.cx.run_until_parked();
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("Show 1 unchanged file"))).to_be_visible();
  assert!(
    screen
      .query_by_role(by::role(Role::Button).name(".gitignore"))
      .is_none(),
    "hidden again by default"
  );
}

// The project instructions dialog: Tab leaves the Instructions box.

fn project_context_screen() -> ScreenSnapshot {
  serde_json::from_value(serde_json::json!({
    "kind": "projectHome",
    "dark": false,
    "name": "Checkout",
    "repos": [
      {"path": "/r/web", "label": "web", "homeRef": "main", "missing": false, "workspaces": []},
    ],
    "revision": 1,
    "modal": {
      "kind": "projectContext", "repoPath": "/r/web", "name": "Checkout",
      "prompt": "", "contextPaths": [],
    },
  }))
  .expect("snapshot")
}

#[gpui::test]
fn tab_moves_between_the_instructions_and_the_context_paths(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, project_context_screen(), host.clone());
  let screen = h.rendered();
  let user = screen.user();
  // Real Tab keys, since `{Tab}` moves focus itself. Order: Instructions, Add files…, the paths.
  user.keyboard("a");
  h.cx.simulate_keystrokes("tab tab");
  user.keyboard("/p.md");
  h.cx.simulate_keystrokes("shift-tab shift-tab");
  user.keyboard("b");
  h.click("project-context-save");
  h.cx.run_until_parked();
  let writes: Vec<String> = host
    .writes()
    .into_iter()
    .filter(|w| w.starts_with("project context "))
    .collect();
  assert_eq!(writes, ["project context \"ab\" [\"/p.md\"]"]);
}

fn devcontainer_path() -> gpui_testing_library::ByRole {
  by::role(Role::TextInput).name("Path to a devcontainer.json")
}

#[gpui::test]
fn the_project_dialog_saves_the_devcontainer_path(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    devcontainers: true,
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, project_context_screen(), host.clone());
  let screen = h.rendered();
  let path = screen.get_by_role(devcontainer_path());
  screen.user().type_text(&path, "/configs/devcontainer.json");
  let save = screen.get_by_role(by::role(Role::Button).name("Save"));
  screen.user().click(&save);
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(
    calls.contains(&r#"project devcontainer "/configs/devcontainer.json""#.to_string()),
    "{calls:?}"
  );
}

/// The pick replaces what was typed, even while the field has focus.
#[gpui::test]
fn the_project_dialog_picks_the_devcontainer_file(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    devcontainers: true,
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, project_context_screen(), host.clone());
  let screen = h.rendered();
  let path = screen.get_by_role(devcontainer_path());
  screen.user().type_text(&path, "/typed");
  let choose = screen.get_by_role(by::role(Role::Button).name("Choose file…"));
  screen.user().click(&choose);
  h.cx.run_until_parked();
  screen.redraw();
  expect(screen.get_by_role(devcontainer_path())).to_have_value("/picked/devcontainer.json");
  let save = screen.get_by_role(by::role(Role::Button).name("Save"));
  screen.user().click(&save);
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(
    calls.contains(&r#"project devcontainer "/picked/devcontainer.json""#.to_string()),
    "{calls:?}"
  );
}

/// The dialog stays open with the reason, and nothing else is saved.
#[gpui::test]
fn the_project_dialog_keeps_a_refused_devcontainer_path(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    devcontainers: true,
    failing: vec!["set_devcontainer"],
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, project_context_screen(), host.clone());
  let screen = h.rendered();
  let path = screen.get_by_role(devcontainer_path());
  screen.user().type_text(&path, "/gone/devcontainer.json");
  let save = screen.get_by_role(by::role(Role::Button).name("Save"));
  screen.user().click(&save);
  h.cx.run_until_parked();
  screen.redraw();
  expect(screen.get_by_role(by::role(Role::Alert).name("no such file"))).to_be_visible();
  let calls = host.calls();
  assert!(!calls.iter().any(|c| c.starts_with("project context")));
}

/// A stored path whose file is gone must not block saving the instructions.
#[gpui::test]
fn the_project_dialog_leaves_an_unedited_devcontainer_path_alone(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    devcontainers: true,
    failing: vec!["set_devcontainer"],
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, project_context_screen(), host.clone());
  let screen = h.rendered();
  let save = screen.get_by_role(by::role(Role::Button).name("Save"));
  screen.user().click(&save);
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(calls.iter().any(|c| c.starts_with("project context")));
  assert!(!calls.iter().any(|c| c.starts_with("project devcontainer")));
}

#[gpui::test]
fn the_project_dialog_hides_the_devcontainer_while_the_preview_is_off(cx: &mut TestAppContext) {
  let mut h = Harness::with_host(cx, project_context_screen(), Arc::new(FakeHost::default()));
  assert!(h.rendered().query_by_role(devcontainer_path()).is_none());
}

#[gpui::test]
fn application_settings_save_the_devcontainer_path_or_say_why_not(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    failing: vec!["set_devcontainer"],
    ..FakeHost::with_settings(&[("feature_preview.devcontainers", "true")])
  });
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let screen = h.rendered();
  scroll_settings_to_end(&screen);
  let path = screen.get_by_role(devcontainer_path());
  screen.user().type_text(&path, "/gone/devcontainer.json");
  h.cx.executor().advance_clock(settings_data::SAVE_DEBOUNCE);
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(
    calls.contains(&r#"app devcontainer "/gone/devcontainer.json""#.to_string()),
    "{calls:?}"
  );
  screen.redraw();
  expect(screen.get_by_role(by::role(Role::Alert).name("Couldn't save: no such file")))
    .to_be_visible();
}

#[gpui::test]
fn application_settings_pick_the_devcontainer_file(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[(
    "feature_preview.devcontainers",
    "true",
  )]));
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let screen = h.rendered();
  scroll_settings_to_end(&screen);
  let path = screen.get_by_role(devcontainer_path());
  screen.user().type_text(&path, "/typed");
  let choose = screen.get_by_role(by::role(Role::Button).name("Choose file…"));
  screen.user().click(&choose);
  h.cx.run_until_parked();
  screen.redraw();
  expect(screen.get_by_role(devcontainer_path())).to_have_value("/picked/devcontainer.json");
  h.cx.executor().advance_clock(settings_data::SAVE_DEBOUNCE);
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(
    calls.contains(&r#"app devcontainer "/picked/devcontainer.json""#.to_string()),
    "{calls:?}"
  );
}

#[gpui::test]
fn application_settings_hide_the_devcontainer_while_the_preview_is_off(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[(
    "feature_preview.devcontainers",
    "false",
  )]));
  let mut h = Harness::with_host(cx, settings_route("application"), host);
  assert!(h.rendered().query_by_role(devcontainer_path()).is_none());
}

/// An OS file drag sends no mouse events, so files dropped right after
/// typing must still land.
#[gpui::test]
fn files_dropped_after_typing_are_added_to_the_context_paths(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, project_context_screen(), host.clone());
  h.rendered().user().keyboard("a");
  let at = h
    .cx
    .debug_bounds("project-context-paths")
    .expect("paths")
    .center();
  let paths = gpui::ExternalPaths(["/p.md".into()].into_iter().collect());
  h.cx.simulate_event(gpui::FileDropEvent::Entered {
    position: at,
    paths,
  });
  h.cx
    .simulate_event(gpui::FileDropEvent::Submit { position: at });
  h.cx.run_until_parked();
  h.click("project-context-save");
  h.cx.run_until_parked();
  let writes: Vec<String> = host
    .writes()
    .into_iter()
    .filter(|w| w.starts_with("project context "))
    .collect();
  assert_eq!(writes, ["project context \"a\" [\"/p.md\"]"]);
}

// Home: a repository deleted from disk, and fresh reads.

fn home_screen() -> ScreenSnapshot {
  serde_json::from_value(serde_json::json!({
    "kind": "projectHome",
    "dark": false,
    "name": "Checkout",
    "repos": [
      {"path": "/r/web", "label": "web", "homeRef": "main", "missing": false, "workspaces": []},
      {"path": "/r/api", "label": "api", "homeRef": "main", "missing": false, "workspaces": []},
    ],
    "revision": 1,
  }))
  .expect("snapshot")
}

fn home_reads(host: &FakeHost, repo: &str) -> usize {
  let call = format!("read home commits {repo}");
  host.calls().iter().filter(|c| **c == call).count()
}

#[gpui::test]
fn home_shows_a_repository_deleted_from_disk_as_not_on_this_machine(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    gone: vec!["/r/api"],
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, home_screen(), host.clone());
  let screen = h.rendered();
  expect(screen.get_by_role(by::role(Role::Button).name("api: not on this machine")))
    .to_be_visible();
  expect(screen.get_by_role(by::role(Role::Button).name("Open web"))).to_be_visible();
  assert_eq!(
    home_reads(&host, "/r/api"),
    0,
    "a missing repository is not read"
  );
  assert_eq!(home_reads(&host, "/r/web"), 1);
}

#[gpui::test]
fn switching_home_tabs_reads_the_repositories_again(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, home_screen(), host.clone());
  h.cx.run_until_parked();
  assert_eq!(home_reads(&host, "/r/web"), 1);
  h.click("project-home-tab-commits");
  h.cx.run_until_parked();
  assert_eq!(home_reads(&host, "/r/web"), 2);
}

#[gpui::test]
fn the_code_tab_offers_start_an_agent(cx: &mut TestAppContext) {
  let (mut h, _) = workspace_harness(cx, code_host(), code_route());
  let screen = h.rendered();
  let button = screen.get_by_role(by::role(Role::Button).name("Start an agent"));
  screen.user().click(&button);
  h.cx.run_until_parked();
  assert!(h.sent().contains(&press("code.agentPrompt")));
}

// Go to file.

#[gpui::test]
fn go_to_file_lists_every_repo_of_the_project_and_opens_the_pick(cx: &mut TestAppContext) {
  let host = FakeHost {
    files: vec!["src/login.rs".into()],
    ..FakeHost::default()
  };
  let (mut h, _) = workspace_harness(cx, host, workspace_route());
  let scope = file_picker::Scope {
    repo_path: "/repo".into(),
    workspace_id: None,
    workspace_path: "/repo".into(),
    linked: vec!["/other".into()],
    query: "log".into(),
  };
  h.screen
    .update(&mut h.cx, |s, cx| s.set_file_picker(Some(scope), cx));
  h.cx.run_until_parked();
  let screen = h.rendered();
  let names: Vec<_> = screen
    .get_all_by_role(by::role(Role::ListBoxOption))
    .iter()
    .filter_map(|n| n.name())
    .collect();
  assert_eq!(names, ["src/login.rs, repo", "src/login.rs, other"]);
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::ListBoxOption).name("src/login.rs, other")));
  assert_eq!(
    fields(&h, "filePicker.select"),
    [serde_json::json!({"repoPath": "/other", "path": "src/login.rs"})]
  );
}
