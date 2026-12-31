use gpui::TestAppContext;

use super::*;

/// Scrolls the tab down by `dy` pixels, or up when negative.
fn scroll(h: &mut Harness, dy: f32) {
  let at = h
    .cx
    .debug_bounds("settings-scroll")
    .expect("drawn")
    .center();
  h.cx.simulate_event(gpui::ScrollWheelEvent {
    position: at,
    delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-dy))),
    ..Default::default()
  });
  h.cx.run_until_parked();
}

#[gpui::test]
fn settings_saves_the_repository_itself(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[(
    "/repo:auto_review_trigger",
    "on-push",
  )]));
  let mut h = Harness::with_host(cx, settings(), host.clone());
  let screen = drawn_settings(&mut h);
  let repo = screen.repository.expect("repository tab");
  assert!(!repo.loading);
  assert_eq!(repo.current_branch.as_deref(), Some("main"));
  assert_eq!(repo.fields.branch_name_pattern, "treq/{name}");
  // The trigger's old name reads as the new one.
  assert_eq!(repo.fields.auto_review_trigger, "on-pull");
  assert_eq!(repo.model_options[0].label, "Use application default");

  // A switch saves as it flips: no Save button, and no toast.
  scroll(&mut h, 400.);
  h.click("settings-auto-push");
  h.cx.run_until_parked();
  assert_eq!(
    host.writes(),
    [
      "set repo /repo branch_name_pattern=treq/{name} included_copy_files= cloned_dirs= clone_tracked_files=false default_model= default_agent= auto_push=true review_prompt= review_agent= auto_review_trigger=on-pull agent_instructions=",
      "notify repoSettingsChanged",
    ]
  );
  assert!(h.shows(gpui::Role::Status, "Saved"), "the Saved tick");
  scroll(&mut h, -400.);
  h.click("settings-tab-application");
  h.click("settings-back");
  // React still owns the tab and closing the page.
  assert_eq!(
    h.sent(),
    vec![
      field("settings.tab", "application".into()),
      press("settings.close"),
    ]
  );
}

#[gpui::test]
fn settings_names_the_repository_it_configures(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  let repo = drawn_settings(&mut h).repository.expect("repository tab");
  assert_eq!(repo.name, "repo");
  assert_eq!(repo.path, "/repo");
  assert!(h.shows(gpui::Role::Heading, "repo"));
}

#[gpui::test]
fn settings_groups_the_repository_overrides(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  assert!(
    h.shows(gpui::Role::ComboBox, "Default agent"),
    "the overrides"
  );
}

#[gpui::test]
fn settings_has_a_back_arrow_instead_of_save_and_close(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  assert!(h.shows(gpui::Role::Button, "Back"));
  assert!(!h.shows(gpui::Role::Button, "Save"));
  assert!(!h.shows(gpui::Role::Button, "Close"));
}

#[gpui::test]
fn settings_saves_a_typed_field_after_a_pause(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, settings(), host.clone());
  h.click("settings-branch-pattern");
  h.cx.simulate_input("x");
  h.cx.run_until_parked();
  assert!(host.writes().is_empty(), "{:?}", host.writes());
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(600));
  h.cx.run_until_parked();
  let writes = host.writes();
  assert!(
    writes[0].starts_with("set repo /repo branch_name_pattern=") && writes[0].contains('x'),
    "{writes:?}"
  );
  assert!(h.shows(gpui::Role::Status, "Saved"));
  // The tick fades after a moment.
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(2000));
  h.cx.run_until_parked();
  assert!(!h.shows(gpui::Role::Status, "Saved"));
}

#[gpui::test]
fn settings_keeps_a_typed_value_and_shows_why_it_did_not_save(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    fail_repo_settings: true,
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, settings(), host);
  h.click("settings-branch-pattern");
  h.cx.simulate_input("x");
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(600));
  h.cx.run_until_parked();
  assert!(!h
    .rendered()
    .query_all_by_role(gpui_testing_library::by::role(gpui::Role::Alert))
    .is_empty());
  assert!(!h.shows(gpui::Role::Status, "Saved"));
  let fields = drawn_settings(&mut h).repository.expect("drawn").fields;
  assert!(fields.branch_name_pattern.contains('x'), "{fields:?}");
}

#[gpui::test]
fn settings_takes_typed_values(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  // Controls report edits from inside the screen's update.
  h.click("settings-branch-pattern");
  h.cx.simulate_input("x");
  let fields = drawn_settings(&mut h).repository.expect("drawn").fields;
  assert!(fields.branch_name_pattern.contains('x'), "{fields:?}");
}

#[gpui::test]
fn settings_disables_what_the_yaml_file_sets(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    config: crate::repo_config::RepoConfig {
      branch_name_pattern: Some("team/{name}".into()),
      cloned_dirs: Some(vec!["target".into()]),
      review_agent: Some("codex".into()),
      ..Default::default()
    },
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, settings(), host.clone());
  let repo = drawn_settings(&mut h).repository.expect("repository tab");
  assert_eq!(
    repo.managed,
    ["branchNamePattern", "clonedDirs", "reviewAgent"]
  );
  assert_eq!(
    repo.yaml_card,
    Some(settings::YamlCard {
      error: None,
      loading: false
    })
  );
  h.click("settings-yaml-reload");
  h.cx.run_until_parked();
  let reads = host
    .calls()
    .iter()
    .filter(|c| *c == "read config /repo")
    .count();
  assert_eq!(reads, 2);
}

#[gpui::test]
fn settings_saves_the_application_itself(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[
    ("terminal_font_size", "15"),
    ("ui_zoom", "120"),
  ]));
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let app = drawn_settings(&mut h).application.expect("application tab");
  // A size older builds allowed shows as the nearest preset.
  assert_eq!(app.font_size, "16");
  assert_eq!(app.zoom, 120.);
  assert!(app.notify_agent_finished);
  assert_eq!(app.conflict_marker_style, "git");
  assert_eq!(app.checklist.title, "Command-line tools");

  let view = h
    .screen
    .read_with(&h.cx, |s, _| s.settings.clone().expect("drawn"));
  let send = |h: &mut Harness, action: ScreenAction| {
    view.update(&mut h.cx, |view, cx| view.handle(action, cx));
  };
  send(&mut h, field("app.theme", "dark".into()));
  h.cx.run_until_parked();
  send(&mut h, field("app.fontSize", "16".into()));
  h.cx.run_until_parked();
  send(&mut h, field("app.defaultAgent", "codex".into()));
  h.cx.run_until_parked();
  send(
    &mut h,
    field("app.cloneDirectory", "~/src/{owner}/{repo}".into()),
  );
  h.cx.run_until_parked();
  // Each choice saves as it is made, without a toast.
  assert_eq!(
    host.writes(),
    [
      "set theme=dark",
      "notify settingsChanged",
      "set default_model= default_agent= conflict_marker_style=git notify_agent_finished=true agent_instructions= clone_directory= terminal_font_size=16 ui_zoom=120 agent_profiles=[] default_profile_claude= default_profile_codex= default_profile_gemini= agent_modes=[]",
      "notify settingsChanged",
      "set default_model= default_agent=codex conflict_marker_style=git notify_agent_finished=true agent_instructions= clone_directory= terminal_font_size=16 ui_zoom=120 agent_profiles=[] default_profile_claude= default_profile_codex= default_profile_gemini= agent_modes=[]",
      "notify settingsChanged",
    ]
  );
}

#[gpui::test]
fn settings_manages_agent_account_profiles(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[
    (
      "agent_profiles",
      r#"[{"agent":"claude","name":"work"},{"agent":"codex","name":"work"}]"#,
    ),
    ("default_profile_claude", "work"),
  ]));
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let app = drawn_settings(&mut h).application.expect("application tab");
  let labels: Vec<_> = app.profiles.iter().map(|p| p.label.as_str()).collect();
  assert_eq!(labels, ["Claude · work", "Codex · work"]);
  let claude = &app.default_profiles[0];
  assert_eq!(
    (claude.agent.as_str(), claude.value.as_str()),
    ("claude", "work")
  );
  let values: Vec<_> = claude.options.iter().map(|o| o.value.as_str()).collect();
  assert_eq!(values, ["", "work"]);

  let view = h
    .screen
    .read_with(&h.cx, |s, _| s.settings.clone().expect("drawn"));
  let send = |h: &mut Harness, action: ScreenAction| {
    view.update(&mut h.cx, |view, cx| view.handle(action, cx));
    h.cx.run_until_parked();
  };
  let press = |id: &str| ScreenAction::Press { id: id.into() };
  // A bad name is refused where it was typed, and nothing is saved.
  send(&mut h, field("app.newProfileName", "My Work".into()));
  send(&mut h, press("app.addProfile"));
  let app = drawn_settings(&mut h).application.expect("drawn");
  assert!(app.profile_error.is_some());
  assert!(host.writes().is_empty(), "{:?}", host.writes());

  send(&mut h, field("app.newProfileAgent", "claude".into()));
  send(&mut h, field("app.newProfileName", "personal".into()));
  send(&mut h, press("app.addProfile"));
  let app = drawn_settings(&mut h).application.expect("drawn");
  assert_eq!(app.profile_error, None);
  assert_eq!(app.new_profile_name, "");
  assert_eq!(app.profiles.len(), 3);
  assert_eq!(
    crate::core::agent_profiles::parse(host.setting("agent_profiles").as_deref()).len(),
    3
  );

  send(
    &mut h,
    field("app.defaultProfile.claude", "personal".into()),
  );
  assert_eq!(
    host.setting("default_profile_claude").as_deref(),
    Some("personal")
  );

  // Removing the default profile clears the default too.
  send(&mut h, press("app.removeProfile:claude/personal"));
  let app = drawn_settings(&mut h).application.expect("drawn");
  assert_eq!(app.profiles.len(), 2);
  assert_eq!(host.setting("default_profile_claude").as_deref(), Some(""));
}

#[gpui::test]
fn settings_saves_the_clone_location_after_a_pause(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  // Tall enough to show the whole tab.
  h.cx
    .simulate_resize(gpui::size(gpui::px(1400.), gpui::px(3000.)));
  h.click("settings-clone-directory");
  h.cx.simulate_input("~/src");
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(600));
  h.cx.run_until_parked();
  let writes = host.writes();
  assert!(writes[0].contains(" clone_directory=~/src "), "{writes:?}");
}

#[gpui::test]
fn settings_browses_for_the_clone_directory(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    picked: Some("/picked/clones".into()),
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  h.cx
    .simulate_resize(gpui::size(gpui::px(1400.), gpui::px(3000.)));
  assert!(h.shows(gpui::Role::Button, "Browse for clone directory"));
  h.click("settings-clone-directory-browse");
  let writes = host.writes();
  assert!(
    writes
      .iter()
      .any(|w| w.contains(" clone_directory=/picked/clones ")),
    "{writes:?}"
  );
  let app = drawn_settings(&mut h).application.expect("application tab");
  assert_eq!(app.clone_directory, "/picked/clones");
}

#[gpui::test]
fn settings_manages_profile_modes(cx: &mut TestAppContext) {
  use crate::core::agent_modes::{self, Mode};
  let host = Arc::new(FakeHost::with_settings(&[
    (
      "agent_profiles",
      r#"[{"agent":"claude","name":"work"},{"agent":"claude","name":"personal"}]"#,
    ),
    (
      "agent_modes",
      r#"[{"agent":"claude","profile":"work","default":"deep","modes":[{"name":"deep","model":"opus","effort":"high"}]}]"#,
    ),
  ]));
  let stored = |host: &FakeHost, profile: &str| -> Vec<Mode> {
    let all = agent_modes::parse(host.setting("agent_modes").as_deref());
    agent_modes::modes_for(&all, "claude", profile).to_vec()
  };
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let app = drawn_settings(&mut h).application.expect("application tab");
  let rows: Vec<_> = app
    .modes
    .iter()
    .map(|m| (m.key.as_str(), m.summary.as_str(), m.default))
    .collect();
  assert_eq!(rows, [("claude/work/deep", "opus · high effort", true)]);
  let work = &app.default_modes[0];
  assert_eq!(
    (work.profile.as_str(), work.value.as_str()),
    ("claude/work", "deep")
  );
  let values: Vec<_> = work.options.iter().map(|o| o.value.as_str()).collect();
  assert_eq!(values, ["", "deep"]);

  let view = h
    .screen
    .read_with(&h.cx, |s, _| s.settings.clone().expect("drawn"));
  let send = |h: &mut Harness, action: ScreenAction| {
    view.update(&mut h.cx, |view, cx| view.handle(action, cx));
    h.cx.run_until_parked();
  };
  let press = |id: &str| ScreenAction::Press { id: id.into() };

  // A new mode for another profile.
  for (name, value) in [
    ("app.modeProfile", "claude/personal"),
    ("app.modeName", "fast"),
    ("app.modeModel", "haiku"),
    ("app.modeEffort", "low"),
    ("app.modePermission", "acceptEdits"),
    ("app.modeInstructions", "Be quick."),
  ] {
    send(&mut h, field(name, value.into()));
  }
  send(&mut h, press("app.saveMode"));
  assert_eq!(
    stored(&host, "personal"),
    [Mode {
      name: "fast".into(),
      model: Some("haiku".into()),
      effort: Some("low".into()),
      permission_mode: Some("acceptEdits".into()),
      instructions: Some("Be quick.".into()),
    }]
  );
  let app = drawn_settings(&mut h).application.expect("drawn");
  assert_eq!(app.mode_draft.name, "");
  assert_eq!(app.mode_error, None);

  // A bad name is refused in place.
  send(&mut h, field("app.modeName", "Deep Work".into()));
  send(&mut h, press("app.saveMode"));
  assert!(drawn_settings(&mut h)
    .application
    .expect("drawn")
    .mode_error
    .is_some());

  // Edit loads a mode into the form; saving it again replaces it.
  send(&mut h, press("app.editMode:claude/work/deep"));
  let draft = drawn_settings(&mut h)
    .application
    .expect("drawn")
    .mode_draft;
  assert_eq!(
    (
      draft.profile.as_str(),
      draft.name.as_str(),
      draft.model.as_str()
    ),
    ("claude/work", "deep", "opus")
  );
  send(&mut h, field("app.modeModel", "sonnet".into()));
  send(&mut h, press("app.saveMode"));
  assert_eq!(stored(&host, "work")[0].model.as_deref(), Some("sonnet"));

  // The profile's default mode, cleared.
  send(&mut h, field("app.defaultMode.claude/work", "".into()));
  let all = agent_modes::parse(host.setting("agent_modes").as_deref());
  assert_eq!(agent_modes::resolve(&all, "claude", "work", None), None);

  send(&mut h, press("app.removeMode:claude/work/deep"));
  assert!(stored(&host, "work").is_empty());
  // Removing a profile drops its modes.
  send(&mut h, press("app.removeProfile:claude/personal"));
  assert!(stored(&host, "personal").is_empty());
}

#[gpui::test]
fn settings_runs_only_the_saved_setup_script(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    setup_script: "brew install jj".into(),
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, settings_route("application"), host.clone());
  let setup = drawn_settings(&mut h)
    .application
    .expect("drawn")
    .setup_script;
  assert!(setup.can_run);
  assert_eq!(setup.status, "Never run");
  // The Run row is below the fold of the test window.
  let view = h
    .screen
    .read_with(&h.cx, |s, _| s.settings.clone().expect("drawn"));
  view.update(&mut h.cx, |view, cx| {
    view.handle(press("app.setupScript.run"), cx)
  });
  h.cx.run_until_parked();
  assert_eq!(host.writes(), ["run setup"]);

  view.update(&mut h.cx, |view, cx| {
    view.handle(field("app.setupScript", "brew install gh".into()), cx)
  });
  let setup = drawn_settings(&mut h)
    .application
    .expect("drawn")
    .setup_script;
  assert!(!setup.can_run);
  assert_eq!(setup.status, "Saving the edited script…");
}

#[gpui::test]
fn settings_switches_previews_itself(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::with_settings(&[(
    "feature_preview.skillsInstallation",
    "false",
  )]));
  let mut h = Harness::with_host(cx, settings_route("preview"), host.clone());
  let screen = drawn_settings(&mut h);
  assert!(!screen.tabs.contains(&settings::Tab::Skills));
  h.click("settings-preview-skillsInstallation");
  h.click("settings-preview-docs-devcontainers");
  h.cx.run_until_parked();
  assert!(drawn_settings(&mut h).tabs.contains(&settings::Tab::Skills));
  assert_eq!(
    host.writes(),
    [
      "set feature_preview.skillsInstallation=true",
      "notify settingsChanged",
      "open http://localhost:3001/docs/how-to/devcontainer-environments",
    ]
  );
}

#[gpui::test]
fn settings_marks_pro_previews(cx: &mut TestAppContext) {
  let mut h = Harness::with_host(cx, settings_route("preview"), Arc::new(FakeHost::default()));
  let preview = drawn_settings(&mut h).preview.expect("preview drawn");
  let pro: Vec<_> = preview
    .features
    .iter()
    .filter(|f| f.pro)
    .map(|f| f.id.as_str())
    .collect();
  assert_eq!(pro, ["linearIntegration", "cloudSandboxes"]);
}

/// A Settings harness tall enough that the Code Review section is on screen.
fn code_review_settings(cx: &mut TestAppContext, host: Arc<FakeHost>) -> Harness {
  let h = Harness::with_host(cx, settings(), host);
  h.cx
    .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2400.)));
  h
}

fn prompt_edit(id: &str) -> crate::local_db::AgentReviewComment {
  let mut comment = agent_comment(Some("Skip style nits"));
  comment.id = id.into();
  comment.target_type = "review_prompt".into();
  comment.target_id = "repo".into();
  comment.file_path = "body.md".into();
  comment.comment_text = "You dismiss style comments".into();
  comment.quoted_text = Some("Flag style".into());
  comment
}

#[gpui::test]
fn settings_tunes_the_review_prompt_with_an_agent(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = code_review_settings(cx, host.clone());
  h.click("settings-tune-review-prompt");
  h.cx.run_until_parked();
  assert!(
    host
      .calls()
      .iter()
      .any(|c| c.starts_with("snapshot review prompt /repo")),
    "{:?}",
    host.calls()
  );
  let sent = h.sent();
  let ScreenAction::Field { field, value } = sent.last().expect("sent") else {
    panic!("not a field: {sent:?}");
  };
  assert_eq!(field, "reviewPrompt.tune");
  let prompt = value["prompt"].as_str().expect("prompt");
  assert!(prompt.contains("/repo/.treq/review-prompt"), "{prompt}");
  assert!(prompt.contains("--target-type review_prompt"), "{prompt}");
}

#[gpui::test]
fn settings_reviews_proposed_prompt_edits_with_the_review_cards(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    prompt_edits: std::sync::Mutex::new(vec![prompt_edit("e1"), prompt_edit("e2")]),
    ..FakeHost::default()
  });
  let mut h = code_review_settings(cx, host.clone());
  // Shared agent card: header row, then Dismiss and a condensed primary Apply on the right.
  assert!(h.shows(gpui::Role::Article, "You dismiss style comments"));
  assert!(h.shows(gpui::Role::Heading, "Local Line 2"));
  assert!(!h.shows(gpui::Role::Button, "Resolve"));
  let dismiss = h
    .cx
    .debug_bounds("prompt-edit-dismiss-e1")
    .expect("dismiss drawn");
  let apply = h
    .cx
    .debug_bounds("prompt-edit-apply-e1")
    .expect("apply drawn");
  let card = h
    .cx
    .debug_bounds("prompt-edit-card-e1")
    .expect("card drawn");
  assert!(
    dismiss.right() <= apply.left(),
    "{dismiss:?} then {apply:?}"
  );
  assert!(
    card.right() - apply.right() < gpui::px(12.),
    "Apply sits at the right edge"
  );
  assert!(
    apply.size.height <= gpui::px(24.),
    "condensed buttons: {apply:?}"
  );
  assert_eq!(
    dismiss.size.height, apply.size.height,
    "Dismiss matches Apply"
  );

  h.click("prompt-edit-apply-e1");
  h.cx.run_until_parked();
  assert!(host.calls().contains(&"apply prompt edit e1".to_string()));
  let fields = drawn_settings(&mut h).repository.expect("drawn").fields;
  assert_eq!(fields.review_prompt, "applied e1");
  assert_eq!(
    h.rendered()
      .query_all_by_role(gpui_testing_library::by::role(gpui::Role::Button).name("Apply"))
      .len(),
    1,
    "an applied edit leaves the list"
  );

  h.click("prompt-edit-dismiss-e2");
  h.cx.run_until_parked();
  assert!(host.calls().contains(&"delete prompt edit e2".to_string()));
  assert!(!h.shows(gpui::Role::Article, "You dismiss style comments"));
}

#[gpui::test]
fn settings_dismisses_every_proposed_prompt_edit_at_once(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    prompt_edits: std::sync::Mutex::new(vec![prompt_edit("e1"), prompt_edit("e2")]),
    ..FakeHost::default()
  });
  let mut h = code_review_settings(cx, host.clone());
  // In the "Proposed edits" row, pulled to the right edge of the cards.
  let all = h
    .cx
    .debug_bounds("prompt-edits-dismiss-all")
    .expect("dismiss all drawn");
  let header = h
    .cx
    .debug_bounds("prompt-edits-header")
    .expect("header drawn");
  let card = h
    .cx
    .debug_bounds("prompt-edit-card-e1")
    .expect("card drawn");
  assert!(header.contains(&all.center()), "{all:?} in {header:?}");
  assert!(
    (card.right() - all.right()).abs() < gpui::px(1.),
    "{all:?} vs {card:?}"
  );

  h.click("prompt-edits-dismiss-all");
  h.cx.run_until_parked();
  let calls = host.calls();
  assert!(
    calls.contains(&"delete prompt edit e1".to_string()),
    "{calls:?}"
  );
  assert!(
    calls.contains(&"delete prompt edit e2".to_string()),
    "{calls:?}"
  );
  assert!(!h.shows(gpui::Role::Article, "You dismiss style comments"));
  assert!(!h.shows(gpui::Role::Button, "Dismiss all"));
}

#[gpui::test]
fn settings_scrolls_its_content(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  h.cx
    .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(400.)));
  h.cx.run_until_parked();
  let before = h.cx.debug_bounds("settings-auto-push").expect("drawn");
  let scroll = h.cx.debug_bounds("settings-scroll").expect("drawn");
  h.cx.simulate_event(gpui::ScrollWheelEvent {
    position: scroll.center(),
    delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-200.))),
    ..Default::default()
  });
  h.cx.run_until_parked();
  let after = h.cx.debug_bounds("settings-auto-push").expect("drawn");
  assert!(after.origin.y < before.origin.y, "{before:?} -> {after:?}");
}

#[gpui::test]
fn settings_fields_are_as_tall_as_react_ones(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  h.cx.run_until_parked();
  // `ui/input.tsx` and the `<select>`s are `h-10`.
  for selector in ["settings-branch-pattern", "settings-repo-default-model"] {
    let bounds = h.cx.debug_bounds(selector).expect("drawn");
    assert_eq!(bounds.size.height, gpui::px(40.), "{selector}");
  }
}

#[gpui::test]
fn settings_closes_on_escape(cx: &mut TestAppContext) {
  let mut h = Harness::new(cx, settings());
  h.cx.simulate_keystrokes("escape");
  h.cx.run_until_parked();
  assert_eq!(h.sent(), vec![press("settings.close")]);
}

fn project_host() -> Arc<FakeHost> {
  Arc::new(FakeHost {
    project_rows: vec![
      settings_data::ProjectRow {
        id: "p1".into(),
        name: "Checkout".into(),
        clone_directory: "~/work".into(),
      },
      settings_data::ProjectRow {
        id: "p2".into(),
        name: "Billing".into(),
        clone_directory: String::new(),
      },
    ],
    ..FakeHost::default()
  })
}

#[gpui::test]
fn settings_projects_tab_lists_each_project_clone_location(cx: &mut TestAppContext) {
  let mut h = Harness::with_host(cx, settings_route("projects"), project_host());
  let drawn = drawn_settings(&mut h);
  assert!(drawn.tabs.contains(&settings::Tab::Projects));
  let tab = drawn.projects.expect("projects tab");
  let rows: Vec<_> = tab
    .rows
    .iter()
    .map(|r| (r.name.as_str(), r.clone_directory.as_str()))
    .collect();
  assert_eq!(rows, [("Checkout", "~/work"), ("Billing", "")]);
}

#[gpui::test]
fn settings_saves_a_project_clone_location_after_a_pause(cx: &mut TestAppContext) {
  let host = project_host();
  let mut h = Harness::with_host(cx, settings_route("projects"), host.clone());
  h.click("settings-project-clone-p2");
  h.cx.simulate_input("/b");
  h.cx.run_until_parked();
  assert!(host.writes().is_empty(), "{:?}", host.writes());
  h.cx
    .executor()
    .advance_clock(std::time::Duration::from_millis(600));
  h.cx.run_until_parked();
  assert_eq!(host.writes(), ["set project p2 clone_directory=/b"]);
}

#[gpui::test]
fn settings_browses_for_a_project_clone_directory(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    picked: Some("/picked/billing".into()),
    ..Arc::try_unwrap(project_host()).ok().unwrap()
  });
  let mut h = Harness::with_host(cx, settings_route("projects"), host.clone());
  h.click("settings-project-clone-p2-browse");
  assert_eq!(
    host.writes(),
    ["set project p2 clone_directory=/picked/billing"]
  );
  let tab = drawn_settings(&mut h).projects.expect("projects tab");
  assert_eq!(tab.rows[1].clone_directory, "/picked/billing");
}
