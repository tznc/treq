//! `SettingsPage`: every tab.
//!
//! Drawn from the backend directly: GPUI loads and saves the settings
//! itself, then tells React (see `native`) so its stores and caches follow.
//! React still owns which tab shows, closing the page, and the Supabase
//! session the Account and Integrations tabs show (see `account`).

use crate::gpui_shell::native::Toast;
use crate::gpui_shell::ui::radius;
use crate::gpui_shell::ui::zpx;
use crate::result_ext::ResultExt;
use gpui_kit::base::ObservedElement;
use std::{collections::HashSet, rc::Rc, sync::Arc, time::Duration};
use treq_ui::SelectorExt as _;

use gpui_kit::base::TestSupportExt as _;
use serde::Deserialize;
use tauri_plugin_gpui::gpui::{
  self, div, prelude::*, AnyElement, Context, FontWeight, Role, SharedString, Window,
};

pub(super) mod account;

// The tests read what the tabs draw by these names.
#[cfg_attr(
  not(test),
  expect(unused_imports, reason = "re-exported for the tests only")
)]
pub use account::{
  AccountRoute, AccountTab, CloudCard, CloudEndpoint, CloudInstance, CloudRoute, CloudUsage,
  DeleteAccountDialog, GithubSection, IntegrationsTab, InviteRow, LinearSection, MachinesTab,
  MemberRow, OrgCard, ProcessRow, ProviderKeyRow, ProviderKeysSection, SignedIn, SizeOption,
  StatusTone, Subscription, TeamSection, UsageReport, User,
};

use super::{
  agent_card::{self, CardAction},
  checklist,
  settings_data::{self as data, AppFields, SettingsHost},
  ActionSink, ScreenAction,
};
use crate::{
  core::{
    agent_modes,
    app_setup_script::AppSetupScriptStatus,
    feature_preview::PreviewFeature,
    skills::{
      self, CustomSkill, CustomSkillLevel, InstalledSkill, SkillCatalogSkillView, SkillInstallScope,
    },
    PrerequisiteStatus,
  },
  gpui_shell::{
    form::{self, Controls, SelectOption},
    native::{self, NativeEvent},
    popup::PopupSink,
    theme::{self, Palette},
    tooltips::{HasTooltips, Tooltips},
    ui::{self, Button, Size, TextSize, Variant},
  },
  local_db::AgentReviewComment,
  repo_config::RepoConfig,
};

/// How often the tuning agent's proposed edits are read again.
const PROMPT_EDITS_POLL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tab {
  Repository,
  Application,
  Projects,
  Account,
  Machines,
  Integrations,
  Skills,
  Preview,
}

impl Tab {
  fn label(self) -> &'static str {
    match self {
      Tab::Repository => "Repository",
      Tab::Application => "Application",
      Tab::Projects => "Projects",
      Tab::Account => "Account",
      Tab::Machines => "Machines",
      Tab::Integrations => "Integrations",
      Tab::Skills => "Skills",
      Tab::Preview => "Feature preview",
    }
  }

  fn icon(self) -> &'static str {
    match self {
      Tab::Repository => theme::ICON_FOLDER_GIT,
      Tab::Application => theme::ICON_SETTINGS,
      Tab::Projects => theme::ICON_LAYERS,
      Tab::Account => theme::ICON_USER,
      Tab::Machines => theme::ICON_SERVER,
      Tab::Integrations => theme::ICON_PLUG,
      Tab::Skills => theme::ICON_BOOK_OPEN,
      Tab::Preview => theme::ICON_FLASK,
    }
  }

  fn value(self) -> &'static str {
    match self {
      Tab::Repository => "repository",
      Tab::Application => "application",
      Tab::Projects => "projects",
      Tab::Account => "account",
      Tab::Machines => "machines",
      Tab::Integrations => "integrations",
      Tab::Skills => "skills",
      Tab::Preview => "preview",
    }
  }
}

/// What React sends: the tab it shows and the repository in view.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
  pub tab: Tab,
  pub repo_path: Option<String>,
  /// The home repository's branch, as the workspace header shows it.
  pub current_branch: Option<String>,
  /// The catalog skill a `treq://skill/install` link asked to install.
  #[serde(default)]
  pub install_request: Option<String>,
}

/// What the screen draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
  pub tab: Tab,
  pub tabs: Vec<Tab>,
  pub application: Option<Application>,
  pub projects: Option<ProjectsTab>,
  pub repository: Option<Repository>,
  pub preview: Option<Preview>,
  pub skills: Option<SkillsTab>,
  pub account: Option<AccountTab>,
  pub machines: Option<MachinesTab>,
  pub integrations: Option<IntegrationsTab>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillsTab {
  pub installed: usize,
  pub loading: bool,
  pub error: Option<String>,
  pub query: String,
  /// The status filter chips.
  pub filters: Vec<SkillFilter>,
  /// Every skill the search and the filter leave, labelled by status:
  /// installed or customized ones first, then the rest of the registry.
  pub rows: Vec<SkillRow>,
  /// The skill whose install dialog is open, by name.
  pub dialog: Option<SkillDialog>,
  /// The confirmation for a `treq://skill/install` link.
  pub confirm: Option<SkillConfirm>,
}

/// What the user checks before a link's skill installs for all agents.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillConfirm {
  pub title: String,
  pub description: Option<String>,
  /// Catalog metadata, as label and value.
  pub details: Vec<(String, String)>,
  pub checksum: Option<String>,
  pub registry_url: String,
  /// Why the skill cannot install, or that the registry is loading.
  pub notice: Option<String>,
  pub can_install: bool,
  pub busy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillFilter {
  pub id: &'static str,
  pub label: &'static str,
  pub selected: bool,
}

pub const LABEL_APP_WIDE: &str = "App-wide";
pub const LABEL_REPOSITORY: &str = "Repository";
pub const LABEL_CUSTOM_REPO: &str = "Custom · Repo";
pub const LABEL_CUSTOM_GLOBAL: &str = "Custom · Global";
pub const LABEL_UNCATALOGED: &str = "Not in registry";

/// The filter chips, in order: id and label.
const SKILL_FILTERS: [(&str, &str); 5] = [
  ("installed", "Installed"),
  ("app-wide", LABEL_APP_WIDE),
  ("repository", LABEL_REPOSITORY),
  ("custom", "Custom"),
  ("not-installed", "Not installed"),
];

/// A hand-written skill's row id: its level and name.
fn custom_row_id(skill: &CustomSkill) -> String {
  let level = match skill.level {
    CustomSkillLevel::Repo => "repo",
    CustomSkillLevel::Global => "global",
  };
  format!("custom-{level}/{}", skill.name)
}

fn skill_filter_matches(filter: &str, row: &SkillRow) -> bool {
  let has = |label: &str| row.labels.iter().any(|l| l == label);
  match filter {
    "installed" => !row.labels.is_empty(),
    "app-wide" => has(LABEL_APP_WIDE),
    "repository" => has(LABEL_REPOSITORY),
    "custom" => has(LABEL_CUSTOM_REPO) || has(LABEL_CUSTOM_GLOBAL),
    "not-installed" => row.labels.is_empty(),
    _ => true,
  }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillRow {
  pub id: String,
  pub name: String,
  pub source: String,
  pub description: Option<String>,
  pub has_url: bool,
  pub proprietary: bool,
  /// The install level, when installed.
  pub installed: Option<String>,
  /// The repository holds a user-owned copy that catalog updates never touch.
  pub customized: bool,
  /// Installed but no longer listed in the registry.
  pub uncataloged: bool,
  /// A user-owned skill with no registry entry: hand-written.
  pub custom: bool,
  /// Its install status: level, custom copies, registry state.
  pub labels: Vec<String>,
  pub busy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillDialog {
  pub name: String,
  pub busy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Application {
  pub theme: String,
  pub theme_options: Vec<SelectOption>,
  pub zoom: f32,
  pub zoom_min: f32,
  pub zoom_max: f32,
  pub zoom_step: f32,
  pub font_size: String,
  pub font_size_options: Vec<SelectOption>,
  pub default_model: String,
  pub model_options: Vec<SelectOption>,
  pub default_agent: String,
  pub agent_options: Vec<SelectOption>,
  pub conflict_marker_style: String,
  pub conflict_options: Vec<SelectOption>,
  pub notify_agent_finished: bool,
  pub checklist: checklist::Checklist,
  pub setup_script: SetupScript,
  pub agent_instructions: String,
  pub clone_directory: String,
  /// What an empty template means, shown as its placeholder.
  pub default_clone_dir: String,
  pub profiles: Vec<ProfileRow>,
  pub default_profiles: Vec<DefaultProfile>,
  pub profile_agent_options: Vec<SelectOption>,
  pub new_profile_agent: String,
  pub new_profile_name: String,
  pub profile_error: Option<String>,
  pub modes: Vec<ModeRow>,
  pub default_modes: Vec<DefaultMode>,
  pub mode_draft: ModeDraft,
  pub mode_error: Option<String>,
  pub mode_profile_options: Vec<SelectOption>,
  pub effort_options: Vec<SelectOption>,
  pub permission_options: Vec<SelectOption>,
}

/// A profile mode in the Application tab.
#[derive(Debug, Clone, PartialEq)]
pub struct ModeRow {
  /// `agent/profile/mode`, what Edit and Remove name.
  pub key: String,
  pub label: String,
  /// What it sets, such as `opus · high effort`.
  pub summary: String,
  pub default: bool,
}

/// The default mode of one profile that has modes.
#[derive(Debug, Clone, PartialEq)]
pub struct DefaultMode {
  /// `agent/profile`.
  pub profile: String,
  pub label: String,
  pub value: String,
  pub options: Vec<SelectOption>,
}

/// The mode form's fields; `profile` is `agent/profile`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModeDraft {
  pub profile: String,
  pub name: String,
  pub model: String,
  pub effort: String,
  pub permission: String,
  pub instructions: String,
}

/// An agent account profile in the Application tab.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileRow {
  /// `agent/name`, what Remove names.
  pub key: String,
  pub label: String,
}

/// The default account of one agent that takes profiles.
#[derive(Debug, Clone, PartialEq)]
pub struct DefaultProfile {
  pub agent: String,
  pub label: String,
  pub value: String,
  pub options: Vec<SelectOption>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectsTab {
  pub rows: Vec<data::ProjectRow>,
  pub loading: bool,
  pub error: Option<String>,
  /// The Application clone directory, each empty field's placeholder.
  pub app_dir: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SetupScript {
  pub script: String,
  pub always_run: bool,
  pub loading: bool,
  pub can_run: bool,
  pub status: String,
  pub status_error: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Repository {
  /// The repository's folder name, the page's title; its full path under it.
  pub name: String,
  pub path: String,
  pub yaml_card: Option<YamlCard>,
  pub current_branch: Option<String>,
  pub loading: bool,
  pub fields: RepositoryFields,
  pub managed: Vec<String>,
  pub model_options: Vec<SelectOption>,
  pub agent_options: Vec<SelectOption>,
  pub review_agent_options: Vec<SelectOption>,
  pub trigger_options: Vec<SelectOption>,
  pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YamlCard {
  pub error: Option<String>,
  pub loading: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RepositoryFields {
  pub branch_name_pattern: String,
  pub included_files: String,
  pub cloned_dirs: String,
  pub clone_tracked_files: bool,
  pub default_model: String,
  pub default_agent: String,
  pub auto_push: bool,
  pub review_prompt: String,
  pub review_agent: String,
  pub auto_review_trigger: String,
  pub agent_instructions: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
  pub features: Vec<PreviewFeatureRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreviewFeatureRow {
  pub id: String,
  pub title: String,
  pub checked: bool,
  /// Needs a Pro plan: a `PRO` badge beside the title.
  pub pro: bool,
}

/// `{ value, label }` pairs as `SelectOption`s.
fn options(pairs: &[(&str, &str)]) -> Vec<SelectOption> {
  pairs
    .iter()
    .map(|(value, label)| SelectOption {
      value: value.to_string(),
      label: label.to_string(),
    })
    .collect()
}

/// The launchable agents (`core::agent_launch::AGENTS`), after a first
/// "default" option.
fn agent_options(default: &str) -> Vec<SelectOption> {
  options(&[
    ("", default),
    ("claude", "Claude"),
    ("codex", "Codex"),
    ("cursor", "Cursor"),
    ("copilot", "Copilot"),
    ("devin", "Devin"),
    ("gemini", "Gemini"),
  ])
}

/// The mode form's profile: the one chosen, else the first profile.
fn mode_profile(
  draft: &ModeDraft,
  profiles: &[crate::core::agent_profiles::AgentProfile],
) -> String {
  if !draft.profile.is_empty() {
    return draft.profile.clone();
  }
  profiles
    .first()
    .map(|p| format!("{}/{}", p.agent, p.name))
    .unwrap_or_default()
}

/// What a mode sets, such as `opus · high effort · Plan`.
fn mode_summary(mode: &agent_modes::Mode) -> String {
  let parts: Vec<String> = [
    mode.model.clone(),
    mode.effort.as_ref().map(|e| format!("{e} effort")),
    mode
      .permission_mode
      .as_deref()
      .map(|p| permission_label(p).to_string()),
    mode
      .instructions
      .as_ref()
      .map(|_| "instructions".to_string()),
  ]
  .into_iter()
  .flatten()
  .collect();
  if parts.is_empty() {
    "Agent defaults".into()
  } else {
    parts.join(" · ")
  }
}

fn permission_label(mode: &str) -> &str {
  match mode {
    "plan" => "Plan",
    "acceptEdits" => "Accept edits",
    other => other,
  }
}

/// An agent's name as the user sees it.
fn agent_label(agent: &str) -> &str {
  crate::core::agent_launch::AGENTS
    .iter()
    .find(|(id, _)| *id == agent)
    .map_or(agent, |(_, label)| label)
}

/// `CLAUDE_MODEL_OPTIONS`, after a first "default" option.
fn model_options(default: &str) -> Vec<SelectOption> {
  options(&[
    ("", default),
    ("sonnet", "Sonnet"),
    ("opus", "Opus"),
    ("haiku", "Haiku"),
    ("sonnet[1m]", "Sonnet (1M)"),
    ("opusplan", "Opus Plan"),
  ])
}

/// The app setup script's status and unsaved edits.
#[derive(Default)]
struct Setup {
  status: Option<AppSetupScriptStatus>,
  error: Option<String>,
  script: Option<String>,
  always_run: Option<bool>,
  /// Set from a Run click until the status reports the run.
  starting: bool,
  polling: bool,
}

impl Setup {
  fn script(&self) -> String {
    self
      .script
      .clone()
      .or_else(|| self.status.as_ref().map(|s| s.script.clone()))
      .unwrap_or_default()
  }

  fn always_run(&self) -> bool {
    self
      .always_run
      .or_else(|| self.status.as_ref().map(|s| s.always_run))
      .unwrap_or(false)
  }

  /// `setupScriptRunState`.
  fn view(&self) -> SetupScript {
    let script = self.script();
    let unsaved = self.status.as_ref().is_some_and(|s| script != s.script);
    let can_run = self
      .status
      .as_ref()
      .is_some_and(|s| !s.running && !self.starting && !unsaved && !s.script.trim().is_empty());
    let (status, status_error) = match (&self.error, &self.status) {
      (Some(error), _) => (format!("Could not load the setup script: {error}"), true),
      (None, _) if unsaved => ("Saving the edited script…".into(), false),
      (None, Some(status)) => (data::setup_status_text(status), false),
      (None, None) => (String::new(), false),
    };
    SetupScript {
      script,
      always_run: self.always_run(),
      loading: self.status.is_none(),
      can_run,
      status,
      status_error,
    }
  }
}

/// The Repository tab's state for one repository.
struct Repo {
  path: String,
  /// `None` until loaded.
  loaded: Option<Result<RepositoryFields, String>>,
  /// The fields as edited, kept across reloads, as React's draft.
  draft: Option<RepositoryFields>,
  config: Option<Result<RepoConfig, String>>,
  /// `.treq/config.yaml` is being read.
  config_loading: bool,
  saving: bool,
  save_error: Option<String>,
  /// The tuning agent's proposed review prompt edits, still open.
  edits: Vec<AgentReviewComment>,
  /// Edits an Apply or Dismiss runs for.
  edits_busy: HashSet<String>,
}

impl Repo {
  fn new(path: String) -> Self {
    Self {
      path,
      loaded: None,
      draft: None,
      config: None,
      config_loading: true,
      saving: false,
      save_error: None,
      edits: Vec::new(),
      edits_busy: HashSet::new(),
    }
  }

  fn fields(&self) -> RepositoryFields {
    match (&self.draft, &self.loaded) {
      (Some(draft), _) => draft.clone(),
      (None, Some(Ok(loaded))) => loaded.clone(),
      _ => RepositoryFields::default(),
    }
  }
}

/// The Skills tab (`SkillLibrarySettings`).
#[derive(Default)]
struct Skills {
  /// `None` while the registry loads.
  catalog: Option<Result<Vec<SkillCatalogSkillView>, String>>,
  installed: Vec<InstalledSkill>,
  /// User-owned skills in the repository and the home folder.
  custom: Vec<CustomSkill>,
  query: String,
  /// The selected status filter chip's id; empty shows every skill.
  filter: String,
  /// The skill an action runs for.
  pending: Option<String>,
  /// The skill whose install dialog is open.
  dialog: Option<String>,
}

/// The settings screen, its state from the backend, and its fields.
pub struct SettingsView {
  host: Arc<dyn SettingsHost>,
  /// React's handlers, for the tab and Close.
  react: ActionSink,
  /// This view's own handler, which the drawn controls call.
  sink: ActionSink,
  route: Route,
  dark: bool,
  controls: Controls,
  /// `None` until loaded.
  app: Option<AppFields>,
  preview: Vec<(PreviewFeature, bool)>,
  statuses: Option<Vec<PrerequisiteStatus>>,
  validating: bool,
  setup: Setup,
  repo: Option<Repo>,
  /// Loaded the first time the Skills tab shows.
  skills: Option<Skills>,
  account: account::State,
  tips: Tooltips,
  /// Auto-save: each field's "Saved" tick or save error.
  marks: std::collections::HashMap<String, FieldMark>,
  /// Typed fields waiting for a pause, with the edit generation that started
  /// each wait: a newer edit restarts it.
  pending: std::collections::HashMap<String, u64>,
  edits: u64,
  /// Held by the page itself so Escape, with no field or dialog focused,
  /// goes back.
  focus: gpui::FocusHandle,
  focused_once: bool,
  /// An Application save is running; `app_again` holds fields edited
  /// meanwhile, which save once it finishes.
  app_saving: bool,
  app_again: Vec<String>,
  /// The account profile being added, and why the last add was refused.
  new_profile: (String, String),
  /// The mode being added or edited, and why the last save was refused.
  mode_draft: ModeDraft,
  mode_error: Option<String>,
  profile_error: Option<String>,
  /// Fields edited while a Repository save ran.
  repo_again: Vec<String>,
  /// Saved projects, loaded when the Projects tab shows; `Err` if that failed.
  projects: Option<Result<Vec<data::ProjectRow>, String>>,
}

/// What a field shows next to its label after auto-saving.
#[derive(Debug, Clone, PartialEq)]
enum FieldMark {
  /// Saved at this time; the tick shows for [`data::SAVED_TICK`].
  Saved(std::time::Instant),
  Error(String),
}

impl HasTooltips for SettingsView {
  fn tooltips(&mut self) -> &mut Tooltips {
    &mut self.tips
  }
}

impl SettingsView {
  pub fn new(
    route: Route,
    host: Arc<dyn SettingsHost>,
    react: ActionSink,
    dark: bool,
    popups: PopupSink,
    cx: &mut Context<Self>,
  ) -> Self {
    let view = cx.weak_entity();
    // Controls report changes inside this view's update, so they are handled after it.
    let sink: ActionSink = Rc::new(move |action, cx| {
      let view = view.clone();
      cx.defer(move |cx| {
        view
          .update(cx, |view, cx| view.handle(action, cx))
          .ignore_closed();
      });
    });
    let mut this = Self {
      host,
      react,
      controls: Controls::new(sink.clone()),
      sink,
      route: route.clone(),
      dark,
      app: None,
      preview: data::preview_flags(&data::Values::new()),
      statuses: None,
      validating: false,
      setup: Setup::default(),
      repo: None,
      skills: None,
      account: account::State::default(),
      tips: Tooltips::new(popups, dark),
      marks: Default::default(),
      pending: Default::default(),
      edits: 0,
      focus: cx.focus_handle(),
      focused_once: false,
      app_saving: false,
      app_again: Vec::new(),
      new_profile: ("claude".into(), String::new()),
      profile_error: None,
      mode_draft: ModeDraft::default(),
      mode_error: None,
      repo_again: Vec::new(),
      projects: None,
    };
    this.load_app(cx);
    this.load_setup(cx);
    this.check(cx);
    this.set_repo(route.repo_path, cx);
    this.show_skills(cx);
    if this.route.tab == Tab::Integrations {
      this.load_linear(cx);
    }
    if this.route.tab == Tab::Projects {
      this.load_projects(cx);
    }
    this.sync_account(cx);
    // The tuning agent records its proposed edits while Settings is open.
    cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(PROMPT_EDITS_POLL).await;
      let polled = this.update(cx, |view, cx| {
        if view.route.tab == Tab::Repository {
          view.load_prompt_edits(cx);
        }
      });
      if polled.is_err() {
        return;
      }
    })
    .detach();
    cx.observe_global::<super::account_data::Account>(|view, cx| {
      view.sync_account(cx);
      cx.notify();
    })
    .detach();
    this
  }

  pub fn set_route(&mut self, route: Route, dark: bool, cx: &mut Context<Self>) {
    if self.route != route || self.dark != dark {
      let repo_moved = self.route.repo_path != route.repo_path;
      let tab_moved = self.route.tab != route.tab;
      // Leaving a tab or repository saves what is still waiting to.
      if repo_moved || tab_moved {
        self.flush_pending(cx);
      }
      if repo_moved {
        self.set_repo(route.repo_path.clone(), cx);
        self.skills = None;
      }
      self.route = route;
      self.dark = dark;
      self.tips.dark = dark;
      self.show_skills(cx);
      if self.route.tab == Tab::Integrations && (repo_moved || tab_moved) {
        self.load_linear(cx);
      }
      if self.route.tab == Tab::Projects && tab_moved {
        self.load_projects(cx);
      }
      self.sync_account(cx);
      cx.notify();
    }
  }

  /// Runs `work` off the main thread, then `done` with its result here.
  fn spawn<T: Send + 'static>(
    &self,
    cx: &mut Context<Self>,
    work: impl FnOnce(&dyn SettingsHost) -> T + Send + 'static,
    done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
  ) {
    let host = self.host.clone();
    cx.spawn(async move |this, cx| {
      let result = cx.background_spawn(async move { work(&*host) }).await;
      this
        .update(cx, |view, cx| {
          done(view, result, cx);
          cx.notify();
        })
        .ignore_closed();
    })
    .detach();
  }

  /// Picks the clone folder in the system dialog and saves it at once.
  fn browse_clone_dir(&mut self, cx: &mut Context<Self>) {
    self.spawn(
      cx,
      |host| host.pick_clone_folder(),
      |view, picked, cx| {
        let (Some(path), Some(app)) = (picked, view.app.as_mut()) else {
          return;
        };
        app.clone_directory = path;
        let field = "app.cloneDirectory".to_string();
        view.pending.remove(&field);
        view.save_fields(vec![field], cx);
      },
    );
  }

  fn load_projects(&mut self, cx: &mut Context<Self>) {
    self.spawn(
      cx,
      |host| host.projects(),
      |view, rows, _| view.projects = Some(rows),
    );
  }

  /// Saves each `project.<id>` field's clone directory.
  fn save_projects(&mut self, fields: Vec<String>, cx: &mut Context<Self>) {
    let rows = match &self.projects {
      Some(Ok(rows)) => rows.clone(),
      _ => return,
    };
    for field in fields {
      let Some(row) = field
        .strip_prefix("project.")
        .and_then(|id| rows.iter().find(|r| r.id == id))
        .cloned()
      else {
        continue;
      };
      self.spawn(
        cx,
        move |host| host.set_project_clone_dir(&row.id, &row.clone_directory),
        move |view, result, cx| view.mark(vec![field], result, cx),
      );
    }
  }

  /// Picks project `id`'s clone directory in the system dialog and saves it.
  fn browse_project_dir(&mut self, id: String, cx: &mut Context<Self>) {
    self.spawn(
      cx,
      |host| host.pick_clone_folder(),
      move |view, picked, cx| {
        let Some(path) = picked else {
          return;
        };
        let Some(Ok(rows)) = &mut view.projects else {
          return;
        };
        let Some(row) = rows.iter_mut().find(|r| r.id == id) else {
          return;
        };
        row.clone_directory = path;
        let field = format!("project.{id}");
        view.pending.remove(&field);
        view.save_fields(vec![field], cx);
      },
    );
  }

  fn load_app(&mut self, cx: &mut Context<Self>) {
    self.spawn(
      cx,
      |host| host.settings(&data::app_keys()),
      |view, values, _| match values {
        Ok(values) => {
          view.app = Some(AppFields::from_values(&values));
          view.preview = data::preview_flags(&values);
        }
        Err(err) => log::warn!("failed to load the settings: {err}"),
      },
    );
  }

  fn load_setup(&mut self, cx: &mut Context<Self>) {
    self.spawn(
      cx,
      |host| host.setup_script(),
      |view, status, cx| view.set_setup_status(status, cx),
    );
  }

  fn set_setup_status(
    &mut self,
    status: Result<AppSetupScriptStatus, String>,
    cx: &mut Context<Self>,
  ) {
    match status {
      Ok(status) => {
        let running = status.running;
        self.setup.status = Some(status);
        self.setup.error = None;
        if running {
          self.poll_setup(cx);
        }
      }
      Err(err) => self.setup.error = Some(err),
    }
  }

  /// Reads the status every second while the script runs.
  fn poll_setup(&mut self, cx: &mut Context<Self>) {
    if self.setup.polling {
      return;
    }
    self.setup.polling = true;
    let host = self.host.clone();
    cx.spawn(async move |this, cx| loop {
      cx.background_executor().timer(Duration::from_secs(1)).await;
      let host = host.clone();
      let status = cx
        .background_spawn(async move { host.setup_script() })
        .await;
      let running = status.as_ref().is_ok_and(|s| s.running);
      let alive = this
        .update(cx, |view, cx| {
          if let Ok(status) = status {
            view.setup.status = Some(status);
          }
          view.setup.polling = running;
          cx.notify();
        })
        .is_ok();
      if !running || !alive {
        break;
      }
    })
    .detach();
  }

  fn check(&mut self, cx: &mut Context<Self>) {
    self.validating = true;
    cx.notify();
    self.spawn(
      cx,
      |host| host.check_prerequisites(),
      |view, statuses, _| {
        view.statuses = Some(statuses);
        view.validating = false;
      },
    );
  }

  fn set_repo(&mut self, path: Option<String>, cx: &mut Context<Self>) {
    self.repo = path.filter(|p| !p.is_empty()).map(Repo::new);
    self.load_repo(cx);
  }

  /// Reads `.treq/config.yaml`, which writes what it sets into the
  /// repository's settings, then the settings.
  fn load_repo(&mut self, cx: &mut Context<Self>) {
    let Some(repo) = &mut self.repo else {
      return;
    };
    repo.config_loading = true;
    let path = repo.path.clone();
    self.spawn(
      cx,
      {
        let path = path.clone();
        move |host| {
          let config = host.repo_config(&path);
          let fields = host
            .repo_settings(&path, &data::repo_keys())
            .map(|values| RepositoryFields::from_values(&values));
          (config, fields)
        }
      },
      move |view, (config, fields), _| {
        let Some(repo) = view.repo.as_mut().filter(|repo| repo.path == path) else {
          return;
        };
        repo.config = Some(config);
        repo.config_loading = false;
        repo.loaded = Some(fields);
      },
    );
    self.load_prompt_edits(cx);
  }

  fn load_prompt_edits(&mut self, cx: &mut Context<Self>) {
    let Some(path) = self.repo.as_ref().map(|repo| repo.path.clone()) else {
      return;
    };
    self.spawn(
      cx,
      {
        let path = path.clone();
        move |host| host.prompt_edits(&path)
      },
      move |view, edits, _| {
        let Some(repo) = view.repo.as_mut().filter(|repo| repo.path == path) else {
          return;
        };
        match edits {
          Ok(edits) => repo.edits = edits,
          Err(err) => log::warn!("Failed to read review prompt edits: {err}"),
        }
      },
    );
  }

  /// Dismiss all: removes every proposed edit without applying any.
  fn dismiss_all_prompt_edits(&mut self, cx: &mut Context<Self>) {
    let Some(repo) = self.repo.as_mut().filter(|repo| repo.edits_busy.is_empty()) else {
      return;
    };
    let ids: Vec<String> = repo.edits.iter().map(|edit| edit.id.clone()).collect();
    repo.edits_busy.extend(ids.iter().cloned());
    let path = repo.path.clone();
    self.spawn(
      cx,
      move |host| {
        ids
          .iter()
          .try_for_each(|id| host.delete_prompt_edit(&path, id))
      },
      |view, result, cx| {
        if let Some(repo) = view.repo.as_mut() {
          repo.edits_busy.clear();
          if result.is_ok() {
            repo.edits.clear();
          }
        }
        if let Err(err) = result {
          view.host.notify(NativeEvent::from(
            Toast::error("Review prompt").description(err),
          ));
        }
        view.load_prompt_edits(cx);
      },
    );
  }

  /// Apply or Dismiss on a proposed review prompt edit. Apply
  /// writes into the prompt as edited here and saves it.
  fn prompt_edit_action(&mut self, action: CardAction, id: String, cx: &mut Context<Self>) {
    let Some(repo) = self
      .repo
      .as_mut()
      .filter(|repo| !repo.edits_busy.contains(&id))
    else {
      return;
    };
    repo.edits_busy.insert(id.clone());
    let (path, custom) = (repo.path.clone(), repo.fields().review_prompt);
    let work = {
      let id = id.clone();
      move |host: &dyn SettingsHost| match action {
        CardAction::Apply => host.apply_prompt_edit(&path, &id, &custom).map(Some),
        CardAction::Resolve | CardAction::Dismiss => {
          host.delete_prompt_edit(&path, &id).map(|()| None)
        }
      }
    };
    self.spawn(cx, work, move |view, result, cx| {
      let Some(repo) = view.repo.as_mut() else {
        return;
      };
      repo.edits_busy.remove(&id);
      match result {
        Ok(prompt) => {
          repo.edits.retain(|edit| edit.id != id);
          if let Some(prompt) = prompt {
            for fields in [
              repo.draft.as_mut(),
              repo.loaded.as_mut().and_then(|l| l.as_mut().ok()),
            ]
            .into_iter()
            .flatten()
            {
              fields.review_prompt = prompt.clone();
            }
            view.host.notify(NativeEvent::from(
              Toast::success("Review prompt updated").description(String::new()),
            ));
          }
        }
        Err(err) => view.host.notify(NativeEvent::from(
          Toast::error("Review prompt").description(err),
        )),
      }
      view.load_prompt_edits(cx);
    });
  }

  /// Writes app settings now, as the theme, zoom and preview switches do.
  /// Loads the skill registry the first time the Skills tab shows.
  fn show_skills(&mut self, cx: &mut Context<Self>) {
    if self.route.tab == Tab::Skills && self.skills.is_none() {
      self.skills = Some(Skills {
        ..Skills::default()
      });
      self.load_skills(cx);
    }
  }

  fn load_skills(&mut self, cx: &mut Context<Self>) {
    let repo = self.route.repo_path.clone();
    // The registry as last read shows at once; the read below replaces it.
    if self.skills.as_ref().is_some_and(|s| s.catalog.is_none()) {
      let cached_repo = repo.clone();
      self.spawn(
        cx,
        move |host| host.skill_catalog_cached(cached_repo.as_deref()),
        |view, cached, _| {
          if let Some((skills, cached)) = view.skills.as_mut().zip(cached) {
            if skills.catalog.is_none() {
              skills.catalog = Some(Ok(cached));
            }
          }
        },
      );
    }
    self.spawn(
      cx,
      move |host| {
        let repo = repo.as_deref();
        (
          host.skill_catalog(repo),
          host.installed_skills(repo),
          host.custom_skills(repo),
        )
      },
      |view, (catalog, installed, custom), _| {
        if let Some(skills) = &mut view.skills {
          skills.catalog = Some(catalog);
          skills.installed = installed.unwrap_or_default();
          skills.custom = custom;
        }
      },
    );
  }

  /// Runs a skill action, then reads the registry again, as `runAction`.
  fn skill_action(
    &mut self,
    skill_id: String,
    cx: &mut Context<Self>,
    work: impl FnOnce(&dyn SettingsHost, Option<&str>) -> Result<(), String> + Send + 'static,
  ) {
    self.skill_action_then(skill_id, None, cx, work);
  }

  /// `skill_action`, toasting `success` when the work succeeds.
  fn skill_action_then(
    &mut self,
    skill_id: String,
    success: Option<(&'static str, String)>,
    cx: &mut Context<Self>,
    work: impl FnOnce(&dyn SettingsHost, Option<&str>) -> Result<(), String> + Send + 'static,
  ) {
    let Some(skills) = &mut self.skills else {
      return;
    };
    if skills.pending.is_some() {
      return;
    }
    skills.pending = Some(skill_id);
    let repo = self.route.repo_path.clone();
    self.spawn(
      cx,
      move |host| work(host, repo.as_deref()),
      |view, result, cx| {
        match (result, success) {
          (Err(err), _) => view.host.notify(NativeEvent::from(
            Toast::error("Skill library").description(err),
          )),
          (Ok(()), Some((title, body))) => view
            .host
            .notify(NativeEvent::from(Toast::success(title).description(body))),
          (Ok(()), None) => {}
        }
        if let Some(skills) = &mut view.skills {
          skills.pending = None;
        }
        view.load_skills(cx);
      },
    );
  }

  fn press_skill(&mut self, action: &str, id: &str, cx: &mut Context<Self>) {
    let id = id.to_string();
    match action {
      "skills.install" => {
        if let Some(skills) = &mut self.skills {
          skills.dialog = Some(id);
        }
      }
      "skills.dialog" => {
        let Some(skill_id) = self.skills.as_mut().and_then(|s| s.dialog.take()) else {
          return;
        };
        if let Some(scope) = data::parse_scope(&id) {
          self.skill_action(skill_id.clone(), cx, move |host, repo| {
            host.install_skill(&skill_id, scope, repo)
          });
        }
      }
      "skills.uninstall" => self.skill_action(id.clone(), cx, move |host, repo| {
        host.uninstall_skill(&id, repo)
      }),
      "skills.customize" => self.customize_skill(id, cx),
      // Clicking the selected chip clears the filter.
      "skills.filter" => {
        if let Some(skills) = &mut self.skills {
          skills.filter = if skills.filter == id {
            String::new()
          } else {
            id
          };
        }
      }
      "skills.source" => {
        let url = self
          .skills
          .as_ref()
          .and_then(|s| s.catalog.as_ref()?.as_ref().ok())
          .and_then(|list| list.iter().find(|v| v.skill.id == id))
          .and_then(|v| v.skill.url.clone());
        if let Some(url) = url {
          self.host.open_url(&url);
        }
      }
      _ => {}
    }
  }

  fn catalog_skill(&self, id: &str) -> Option<&SkillCatalogSkillView> {
    self
      .skills
      .as_ref()?
      .catalog
      .as_ref()?
      .as_ref()
      .ok()?
      .iter()
      .find(|v| v.skill.id == id)
  }

  /// The confirmation a `treq://skill/install` link shows, from the catalog.
  fn skill_confirm(&self) -> Option<SkillConfirm> {
    let id = self.route.install_request.as_ref()?;
    let skills = self.skills.as_ref()?;
    let mut confirm = SkillConfirm {
      title: format!("Install {id} for all agents?"),
      description: None,
      details: Vec::new(),
      checksum: None,
      registry_url: data::skill_registry_url(None),
      notice: None,
      can_install: false,
      busy: skills.pending.as_deref() == Some(id.as_str()),
    };
    let view = match &skills.catalog {
      None => {
        confirm.notice = Some("Loading skill registry…".into());
        return Some(confirm);
      }
      Some(Err(err)) => {
        confirm.notice = Some(err.clone());
        return Some(confirm);
      }
      Some(Ok(list)) => list.iter().find(|v| &v.skill.id == id),
    };
    let Some(view) = view else {
      confirm.notice = Some(format!(
        "{id} is not in the Treq skill catalog, so it cannot be installed."
      ));
      return Some(confirm);
    };
    let skill = &view.skill;
    confirm.title = format!("Install {} for all agents?", skill.name);
    confirm.description = skill.description.clone().filter(|d| !d.is_empty());
    confirm.details = data::skill_details(skill);
    confirm.checksum = skill.checksum.clone().filter(|c| !c.trim().is_empty());
    confirm.registry_url = data::skill_registry_url(skill.route.as_deref());
    confirm.notice = if skill.proprietary {
      Some("Proprietary skills cannot be installed from the registry.".into())
    } else {
      view.installed.as_ref().map(|installed| {
        format!(
          "{} is already installed at the {} level.",
          skill.name,
          data::scope_value(installed.scope)
        )
      })
    };
    confirm.can_install = confirm.notice.is_none();
    Some(confirm)
  }

  /// Customize: writes a user-owned copy of an installed skill into the
  /// repository (once), then asks the window for an agent to edit it.
  fn customize_skill(&mut self, id: String, cx: &mut Context<Self>) {
    let custom = self.skills.as_ref().and_then(|skills| {
      skills
        .custom
        .iter()
        .find(|skill| custom_row_id(skill) == id)
        .cloned()
    });
    // A repository copy is already the user's: edit it in place.
    if let Some(skill) = custom
      .as_ref()
      .filter(|s| s.level == CustomSkillLevel::Repo)
    {
      let prompt = skills::edit_custom_skill_prompt(&skill.name, &skill.paths);
      self.start_skill_agent(prompt, cx);
      return;
    }
    let installed = self.catalog_skill(&id).and_then(|v| v.installed.clone());
    if custom.is_none() {
      let Some(view) = self.catalog_skill(&id) else {
        return;
      };
      if view.customized {
        let name = installed.map_or_else(|| view.skill.name.clone(), |i| i.name);
        let prompt = skills::customize_skill_prompt(
          &name,
          &format!(".agents/skills/{name}"),
          &format!(".claude/skills/{name}"),
        );
        self.start_skill_agent(prompt, cx);
        return;
      }
    }
    let Some(repo) = self.route.repo_path.clone() else {
      return;
    };
    let Some(skills) = &mut self.skills else {
      return;
    };
    if skills.pending.is_some() {
      return;
    }
    skills.pending = Some(id.clone());
    // Agents edit in the repo, so each customisation starts from a repo copy of the skill.
    let work = move |host: &dyn SettingsHost| match (&custom, &installed) {
      (Some(skill), _) => {
        let source = skill.paths.first().cloned().unwrap_or_default();
        host.customize_global_skill(&skill.name, &source, &repo)
      }
      (None, Some(_)) => host.customize_skill(&id, &repo),
      (None, None) => host.customize_registry_skill(&id, &repo),
    };
    self.spawn(cx, work, |view, result, cx| {
      if let Some(skills) = &mut view.skills {
        skills.pending = None;
      }
      match result {
        Ok(copy) => {
          let prompt = skills::customize_skill_prompt(
            &copy.name,
            &copy.agents_skill_path,
            &copy.claude_skill_path,
          );
          view.start_skill_agent(prompt, cx);
        }
        Err(err) => view.host.notify(NativeEvent::from(
          Toast::error("Skill library").description(err),
        )),
      }
      view.load_skills(cx);
    });
  }

  fn start_skill_agent(&self, prompt: String, cx: &mut Context<Self>) {
    (self.react)(
      ScreenAction::Field {
        field: "skills.startAgent".into(),
        value: serde_json::json!({ "prompt": prompt }),
      },
      cx,
    );
  }

  /// Answers a `treq://skill/install` link's confirmation; `install` installs
  /// the catalog skill for all agents (application level).
  fn answer_skill_link(&mut self, install: bool, cx: &mut Context<Self>) {
    let Some(id) = self.route.install_request.clone() else {
      return;
    };
    (self.react)(
      ScreenAction::Press {
        id: "skills.installRequest.close".into(),
      },
      cx,
    );
    if !install {
      return;
    }
    let name = self
      .catalog_skill(&id)
      .map_or_else(|| id.clone(), |v| v.skill.name.clone());
    let success = (
      "Skill installed",
      format!("{name} is installed for all agents. New workspaces get it automatically."),
    );
    self.skill_action_then(id.clone(), Some(success), cx, move |host, repo| {
      host.install_skill(&id, SkillInstallScope::Application, repo)
    });
  }

  fn write_settings(&self, values: Vec<(String, String)>, cx: &mut Context<Self>) {
    self.spawn(
      cx,
      move |host| {
        let result = host.set_settings(&values);
        if result.is_ok() {
          host.notify(NativeEvent::SettingsChanged);
        }
        result
      },
      |_, result, _| {
        if let Err(err) = result {
          log::warn!("failed to save a setting: {err}");
        }
      },
    );
  }

  /// Saves the Application tab for the edited `fields`, which get the
  /// "Saved" tick or the error.
  fn save_application(&mut self, fields: Vec<String>, cx: &mut Context<Self>) {
    let Some(app) = self.app.clone() else {
      return;
    };
    if self.app_saving {
      self.app_again.extend(fields);
      return;
    }
    self.app_saving = true;
    // Unedited, the script may be the "" of an unloaded status.
    let script = (self.setup.script.is_some() || self.setup.always_run.is_some())
      .then(|| (self.setup.script(), self.setup.always_run()));
    self.spawn(
      cx,
      move |host| {
        let result = host
          .set_settings(&app.to_values())
          .and_then(|()| match &script {
            Some((script, always_run)) => host.save_setup_script(script, *always_run),
            None => Ok(()),
          });
        if result.is_ok() {
          host.notify(NativeEvent::SettingsChanged);
        }
        (result, host.setup_script())
      },
      move |view, (result, status), cx| {
        view.app_saving = false;
        view.set_setup_status(status, cx);
        view.mark(fields, result, cx);
        let again = std::mem::take(&mut view.app_again);
        if !again.is_empty() {
          view.save_application(again, cx);
        }
      },
    );
  }

  /// Shows the "Saved" tick, or the error, next to each of `fields`, and
  /// hides the tick again after [`data::SAVED_TICK`].
  fn mark(&mut self, fields: Vec<String>, result: Result<(), String>, cx: &mut Context<Self>) {
    let now = cx.background_executor().now();
    for field in fields {
      let mark = match &result {
        Ok(()) => FieldMark::Saved(now),
        Err(err) => FieldMark::Error(format!("Couldn't save: {err}")),
      };
      self.marks.insert(field, mark);
    }
    if result.is_ok() {
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(data::SAVED_TICK).await;
        this
          .update(cx, |view, cx| {
            let now = cx.background_executor().now();
            view.marks.retain(|_, mark| match mark {
              FieldMark::Saved(at) => now.duration_since(*at) < data::SAVED_TICK,
              FieldMark::Error(_) => true,
            });
            cx.notify();
          })
          .ignore_closed();
      })
      .detach();
    }
  }

  /// A field was edited: save it now, or once typing pauses.
  fn schedule_save(&mut self, field: &str, cx: &mut Context<Self>) {
    let Some(timing) = data::save_timing(field) else {
      return;
    };
    match timing {
      data::SaveTiming::Now => self.save_fields(vec![field.to_string()], cx),
      data::SaveTiming::Debounced => {
        self.edits += 1;
        let edit = self.edits;
        self.pending.insert(field.to_string(), edit);
        let field = field.to_string();
        cx.spawn(async move |this, cx| {
          cx.background_executor().timer(data::SAVE_DEBOUNCE).await;
          this
            .update(cx, |view, cx| {
              // A newer edit restarted the wait, or a flush saved it already.
              if view.pending.get(&field) == Some(&edit) {
                view.pending.remove(&field);
                view.save_fields(vec![field], cx);
              }
            })
            .ignore_closed();
        })
        .detach();
      }
    }
  }

  /// Saves the typed fields still waiting for a pause, as leaving does.
  fn flush_pending(&mut self, cx: &mut Context<Self>) {
    let fields: Vec<String> = self.pending.drain().map(|(field, _)| field).collect();
    if !fields.is_empty() {
      self.save_fields(fields, cx);
    }
  }

  /// Saves `fields`, split by the tab that owns them.
  fn save_fields(&mut self, fields: Vec<String>, cx: &mut Context<Self>) {
    let (project, fields): (Vec<String>, Vec<String>) =
      fields.into_iter().partition(|f| f.starts_with("project."));
    if !project.is_empty() {
      self.save_projects(project, cx);
    }
    let (repo, app): (Vec<String>, Vec<String>) =
      fields.into_iter().partition(|f| f.starts_with("repo."));
    if !repo.is_empty() {
      self.save_repository(repo, cx);
    }
    if !app.is_empty() {
      self.save_application(app, cx);
    }
  }

  /// Tune with agent: exports the review history, then asks the window for
  /// an agent that proposes a revised review prompt from it.
  fn tune_review_prompt(&mut self, cx: &mut Context<Self>) {
    let Some(repo) = self.repo.as_ref() else {
      return;
    };
    let (path, current) = (repo.path.clone(), repo.fields().review_prompt);
    self.spawn(
      cx,
      move |host| host.snapshot_review_prompt(&path, &current),
      move |view, result, cx| match result {
        Ok(dir) => {
          let prompt = crate::core::review_prompt::tune_prompt(&dir);
          (view.react)(
            ScreenAction::Field {
              field: "reviewPrompt.tune".into(),
              value: serde_json::json!({ "prompt": prompt }),
            },
            cx,
          );
        }
        Err(err) => view.host.notify(NativeEvent::from(
          Toast::error("Review prompt").description(err),
        )),
      },
    );
  }

  /// The tuning agent's proposed edits, each on the review card.
  fn prompt_edits(
    &self,
    edits: &[AgentReviewComment],
    busy: &HashSet<String>,
    p: &Palette,
  ) -> impl IntoElement {
    div()
      .selector("settings-prompt-edits")
      .flex()
      .flex_col()
      .gap_3()
      .child(
        div()
          .selector("prompt-edits-header")
          .flex()
          .items_center()
          .justify_between()
          .gap_2()
          .child(
            ui::text(div(), TextSize::Sm)
              .font_weight(FontWeight::MEDIUM)
              .child(format!("Proposed edits ({})", edits.len())),
          )
          .child(
            Button::new("prompt-edits-dismiss-all", p)
              .variant(Variant::Ghost)
              .size(Size::Xs)
              .gap_1()
              .disabled(!busy.is_empty())
              .icon(theme::ICON_X, 12.)
              .label("Dismiss all")
              .on_click(self.press("repo.promptEdits.dismissAll")),
          ),
      )
      .children(edits.iter().map(|edit| {
        let location = if edit.end_line == edit.start_line {
          format!("Line {}", edit.start_line)
        } else {
          format!("Lines {}-{}", edit.start_line, edit.end_line)
        };
        let spec = agent_card::CardSpec {
          id_prefix: "prompt-edit",
          location,
          resolvable: false,
          busy: busy.contains(&edit.id),
        };
        agent_card::agent_comment_card(edit, spec, p, |action| {
          let name = match action {
            CardAction::Apply => "apply",
            CardAction::Resolve | CardAction::Dismiss => "dismiss",
          };
          Box::new(self.press(&format!("repo.promptEdit.{name}:{}", edit.id)))
        })
      }))
  }

  /// Saves the Repository tab for the edited `fields`, which get the
  /// "Saved" tick or the error.
  fn save_repository(&mut self, fields: Vec<String>, cx: &mut Context<Self>) {
    let Some(repo) = self.repo.as_mut() else {
      return;
    };
    if repo.saving {
      self.repo_again.extend(fields);
      return;
    }
    repo.saving = true;
    let (path, values) = (repo.path.clone(), repo.fields().to_values());
    self.spawn(
      cx,
      {
        let path = path.clone();
        move |host| {
          let result = host.set_repo_settings(&path, &values);
          if result.is_ok() {
            host.notify(NativeEvent::RepoSettingsChanged { repo_path: path });
          }
          result
        }
      },
      move |view, result, cx| {
        let Some(repo) = view.repo.as_mut().filter(|repo| repo.path == path) else {
          return;
        };
        repo.saving = false;
        repo.save_error = None;
        view.mark(fields, result, cx);
        let again = std::mem::take(&mut view.repo_again);
        if !again.is_empty() {
          view.save_repository(again, cx);
        }
      },
    );
  }

  fn run_setup(&mut self, cx: &mut Context<Self>) {
    if !self.setup.view().can_run {
      return;
    }
    self.setup.starting = true;
    self.spawn(
      cx,
      |host| {
        host.run_setup_script();
        host.setup_script()
      },
      |view, status, cx| {
        view.setup.starting = false;
        view.set_setup_status(status, cx);
      },
    );
  }

  pub(super) fn handle(&mut self, action: ScreenAction, cx: &mut Context<Self>) {
    match action {
      ScreenAction::Press { id } if self.press_account(&id, cx) => {}
      ScreenAction::Press { id } => match id.split_once(':') {
        Some((action, edit)) if action.starts_with("repo.promptEdit.") => {
          let action = match action {
            "repo.promptEdit.apply" => CardAction::Apply,
            _ => CardAction::Dismiss,
          };
          self.prompt_edit_action(action, edit.to_string(), cx);
        }
        Some((action, skill)) if action.starts_with("skills.") => {
          let skill = skill.to_string();
          self.press_skill(action, &skill, cx);
        }
        Some(("app.editMode", key)) => {
          let key = key.to_string();
          self.edit_mode(&key);
        }
        Some(("app.removeMode", key)) => {
          let key = key.to_string();
          self.remove_mode(&key, cx);
        }
        Some(("app.removeProfile", key)) => {
          let key = key.to_string();
          self.remove_profile(&key, cx);
        }
        Some(("preview.docs", feature)) => {
          if let Some((_, _, path)) = data::PREVIEW_FEATURES
            .iter()
            .find(|(f, _, _)| f.as_str() == feature)
          {
            self.host.open_url(&format!("{}{path}", native::web_url()));
          }
        }
        _ => match id.as_str() {
          "settings.close" => {
            // Typed edits still waiting for a pause save on the way out.
            self.flush_pending(cx);
            (self.react)(ScreenAction::Press { id }, cx);
          }
          "app.setupScript.run" => self.run_setup(cx),
          "app.addProfile" => self.add_profile(cx),
          "app.cloneDirectory.browse" => self.browse_clone_dir(cx),
          "app.saveMode" => self.save_mode(cx),
          browse
            if let Some(id) = browse
              .strip_prefix("project.")
              .and_then(|rest| rest.strip_suffix(".browse")) =>
          {
            self.browse_project_dir(id.to_string(), cx);
          }
          "repo.reviewPrompt.tune" => self.tune_review_prompt(cx),
          "repo.promptEdits.dismissAll" => self.dismiss_all_prompt_edits(cx),
          "repo.yaml.reload" => self.load_repo(cx),
          "skills.confirm.install" => self.answer_skill_link(true, cx),
          "skills.confirm.cancel" => self.answer_skill_link(false, cx),
          "skills.confirm.registry" => {
            if let Some(confirm) = self.skill_confirm() {
              self.host.open_url(&confirm.registry_url);
            }
          }
          "skills.dialog.cancel" => {
            if let Some(skills) = &mut self.skills {
              skills.dialog = None;
            }
          }
          _ => (self.react)(ScreenAction::Press { id }, cx),
        },
      },
      ScreenAction::Field { field, value } => self.set_field(field, value, cx),
      ScreenAction::Commit { field, value } if field == "app.zoom" => {
        let zoom = value.as_f64().unwrap_or(100.) as f32;
        if let Some(app) = &mut self.app {
          app.zoom = zoom;
        }
        self.write_settings(
          vec![("ui_zoom".into(), (zoom.round() as i64).to_string())],
          cx,
        );
      }
      ScreenAction::RecheckPrerequisites => self.check(cx),
      ScreenAction::OpenUrl { url } => self.host.open_url(&url),
      other => (self.react)(other, cx),
    }
    cx.notify();
  }

  fn set_field(&mut self, field: String, value: serde_json::Value, cx: &mut Context<Self>) {
    if self.set_account_field(&field, &value) {
      return;
    }
    let text = value.as_str().unwrap_or_default().to_string();
    if let Some(id) = field.strip_prefix("project.") {
      if let Some(Ok(rows)) = &mut self.projects {
        if let Some(row) = rows.iter_mut().find(|r| r.id == id) {
          row.clone_directory = text;
          self.marks.remove(&field);
          self.schedule_save(&field, cx);
        }
      }
      return;
    }
    if let Some(name) = field.strip_prefix("repo.") {
      if let Some(repo) = &mut self.repo {
        let mut fields = repo.fields();
        fields.set(name, &value);
        repo.draft = Some(fields);
        self.marks.remove(&field);
        self.schedule_save(&field, cx);
      }
      return;
    }
    if let Some(name) = field.strip_prefix("skills.") {
      if let Some(id) = name.strip_prefix("level:") {
        if let Some(scope) = data::parse_scope(&text) {
          let id = id.to_string();
          self.skill_action(id.clone(), cx, move |host, repo| {
            host.set_skill_scope(&id, scope, repo)
          });
        }
      } else if let (Some(skills), "query") = (&mut self.skills, name) {
        skills.query = text;
      }
      return;
    }
    if let Some(id) = field.strip_prefix("preview.") {
      let on = value.as_bool().unwrap_or_default();
      if let Some((feature, checked)) = self.preview.iter_mut().find(|(f, _)| f.as_str() == id) {
        *checked = on;
        let key = feature.setting_key();
        self.write_settings(vec![(key, on.to_string())], cx);
      }
      return;
    }
    match field.as_str() {
      "app.setupScript" => self.setup.script = Some(text),
      "app.setupScriptAlwaysRun" => self.setup.always_run = value.as_bool(),
      "settings.tab" => {
        (self.react)(ScreenAction::Field { field, value }, cx);
        return;
      }
      _ => {
        let Some(app) = &mut self.app else {
          return;
        };
        match field.as_str() {
          "app.theme" => {
            app.theme = text.clone();
            self.write_settings(vec![("theme".into(), text)], cx);
          }
          "app.zoom" => app.zoom = value.as_f64().unwrap_or(100.) as f32,
          "app.fontSize" => {
            if let Ok(size) = text.parse() {
              app.font_size = size;
            }
          }
          "app.defaultModel" => app.default_model = text,
          "app.defaultAgent" => app.default_agent = text,
          "app.conflictMarkerStyle" => app.conflict_marker_style = text,
          "app.notifyAgentFinished" => app.notify_agent_finished = value.as_bool().unwrap_or(true),
          "app.agentInstructions" => app.agent_instructions = text,
          "app.cloneDirectory" => app.clone_directory = text,
          "app.newProfileAgent" => self.new_profile.0 = text,
          "app.modeProfile" => self.mode_draft.profile = text,
          "app.modeName" => {
            self.mode_draft.name = text;
            self.mode_error = None;
          }
          "app.modeModel" => self.mode_draft.model = text,
          "app.modeEffort" => self.mode_draft.effort = text,
          "app.modePermission" => self.mode_draft.permission = text,
          "app.modeInstructions" => self.mode_draft.instructions = text,
          "app.newProfileName" => {
            self.new_profile.1 = text;
            self.profile_error = None;
          }
          _ => {
            if let Some(agent) = field.strip_prefix("app.defaultProfile.") {
              if let Some((_, name)) = app.default_profiles.iter_mut().find(|(a, _)| a == agent) {
                *name = text;
              }
            } else if let Some((agent, profile)) = field
              .strip_prefix("app.defaultMode.")
              .and_then(|key| key.split_once('/'))
            {
              let name = Some(text.as_str()).filter(|t| !t.is_empty());
              if let Ok(modes) = agent_modes::set_default(&app.modes, agent, profile, name) {
                app.modes = modes;
              }
            }
          }
        }
      }
    }
    if field.starts_with("app.") {
      self.marks.remove(&field);
      self.schedule_save(&field, cx);
    }
  }

  fn add_profile(&mut self, cx: &mut Context<Self>) {
    let Some(app) = &mut self.app else {
      return;
    };
    let (agent, name) = &self.new_profile;
    match crate::core::agent_profiles::add(&app.profiles, agent, name) {
      Ok(profiles) => {
        app.profiles = profiles;
        self.new_profile.1.clear();
        self.profile_error = None;
        self.save_fields(vec!["app.profiles".into()], cx);
      }
      Err(err) => self.profile_error = Some(err),
    }
  }

  /// Saves the mode form as a mode of its profile, adding or replacing it.
  fn save_mode(&mut self, cx: &mut Context<Self>) {
    let Some(app) = &mut self.app else {
      return;
    };
    let draft = ModeDraft {
      profile: mode_profile(&self.mode_draft, &app.profiles),
      ..self.mode_draft.clone()
    };
    let Some((agent, profile)) = draft.profile.split_once('/') else {
      self.mode_error = Some("Choose a profile for the mode".into());
      return;
    };
    let mode = agent_modes::Mode {
      name: draft.name.clone(),
      model: Some(draft.model.clone()),
      effort: Some(draft.effort.clone()),
      permission_mode: Some(draft.permission.clone()),
      instructions: Some(draft.instructions.clone()),
    };
    match agent_modes::save(&app.modes, agent, profile, mode) {
      Ok(modes) => {
        app.modes = modes;
        self.mode_draft = ModeDraft {
          profile: draft.profile.clone(),
          ..Default::default()
        };
        self.mode_error = None;
        self.save_fields(vec!["app.modes".into()], cx);
      }
      Err(err) => self.mode_error = Some(err),
    }
  }

  /// Loads `agent/profile/mode` into the mode form.
  fn edit_mode(&mut self, key: &str) {
    let Some(app) = &self.app else {
      return;
    };
    let mut parts = key.splitn(3, '/');
    let (Some(agent), Some(profile), Some(name)) = (parts.next(), parts.next(), parts.next())
    else {
      return;
    };
    let Some(mode) = agent_modes::modes_for(&app.modes, agent, profile)
      .iter()
      .find(|m| m.name == name)
    else {
      return;
    };
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    self.mode_draft = ModeDraft {
      profile: format!("{agent}/{profile}"),
      name: mode.name.clone(),
      model: text(&mode.model),
      effort: text(&mode.effort),
      permission: text(&mode.permission_mode),
      instructions: text(&mode.instructions),
    };
    self.mode_error = None;
  }

  fn remove_mode(&mut self, key: &str, cx: &mut Context<Self>) {
    let Some(app) = &mut self.app else {
      return;
    };
    let mut parts = key.splitn(3, '/');
    if let (Some(agent), Some(profile), Some(name)) = (parts.next(), parts.next(), parts.next()) {
      app.modes = agent_modes::remove(&app.modes, agent, profile, name);
      self.save_fields(vec!["app.modes".into()], cx);
    }
  }

  /// Removes `agent/name`, and clears it where it was the default.
  fn remove_profile(&mut self, key: &str, cx: &mut Context<Self>) {
    let (Some(app), Some((agent, name))) = (&mut self.app, key.split_once('/')) else {
      return;
    };
    app.profiles = crate::core::agent_profiles::remove(&app.profiles, agent, name);
    app.modes = agent_modes::remove_profile(&app.modes, agent, name);
    for (a, default) in &mut app.default_profiles {
      if a == agent && default == name {
        default.clear();
      }
    }
    self.save_fields(vec!["app.profiles".into()], cx);
  }

  /// The tick or error `key`'s field shows.
  fn mark_of(&self, key: &str) -> Mark {
    let (saved, error) = match self.marks.get(key) {
      Some(FieldMark::Saved(_)) => (true, None),
      Some(FieldMark::Error(err)) => (false, Some(err.clone())),
      None => (false, None),
    };
    Mark {
      key: key.to_string(),
      saved,
      error,
    }
  }

  fn preview_on(&self, feature: PreviewFeature) -> bool {
    self.preview.iter().any(|(f, on)| *f == feature && *on)
  }

  /// What to draw, from the state above.
  pub(super) fn screen(&self) -> Settings {
    let tab = self.route.tab;
    let mut tabs = vec![
      Tab::Repository,
      Tab::Application,
      Tab::Projects,
      Tab::Account,
    ];
    if self.preview_on(PreviewFeature::CloudSandboxes) {
      tabs.push(Tab::Machines);
    }
    tabs.push(Tab::Integrations);
    if self.preview_on(PreviewFeature::SkillsInstallation) {
      tabs.push(Tab::Skills);
    }
    tabs.push(Tab::Preview);
    let application = (tab == Tab::Application).then(|| {
      let app = self
        .app
        .clone()
        .unwrap_or_else(|| AppFields::from_values(&data::Values::new()));
      Application {
        theme: app.theme,
        theme_options: options(&[("system", "System"), ("light", "Light"), ("dark", "Dark")]),
        zoom: app.zoom,
        zoom_min: data::ZOOM.0,
        zoom_max: data::ZOOM.1,
        zoom_step: data::ZOOM.2,
        font_size: data::nearest_font_size(app.font_size).to_string(),
        font_size_options: data::FONT_SIZES
          .iter()
          .map(|(size, label)| SelectOption {
            value: size.to_string(),
            label: label.to_string(),
          })
          .collect(),
        default_model: app.default_model,
        model_options: model_options("Default"),
        default_agent: app.default_agent,
        agent_options: agent_options("Default (Claude)"),
        conflict_marker_style: app.conflict_marker_style,
        conflict_options: options(&[
          ("git", "Git Diff3 (Default)"),
          ("diff", "JJ Diff"),
          ("snapshot", "JJ Snapshot"),
        ]),
        notify_agent_finished: app.notify_agent_finished,
        agent_instructions: app.agent_instructions,
        profiles: app
          .profiles
          .iter()
          .map(|p| ProfileRow {
            key: format!("{}/{}", p.agent, p.name),
            label: format!("{} · {}", agent_label(&p.agent), p.name),
          })
          .collect(),
        default_profiles: app
          .default_profiles
          .iter()
          .map(|(agent, value)| DefaultProfile {
            agent: agent.clone(),
            label: agent_label(agent).to_string(),
            value: value.clone(),
            options: std::iter::once(SelectOption {
              value: String::new(),
              label: format!("{}'s own sign-in", agent_label(agent)),
            })
            .chain(
              app
                .profiles
                .iter()
                .filter(|p| &p.agent == agent)
                .map(|p| SelectOption {
                  value: p.name.clone(),
                  label: p.name.clone(),
                }),
            )
            .collect(),
          })
          .collect(),
        profile_agent_options: data::profile_agents()
          .map(|agent| SelectOption {
            value: agent.to_string(),
            label: agent_label(agent).to_string(),
          })
          .collect(),
        new_profile_agent: self.new_profile.0.clone(),
        new_profile_name: self.new_profile.1.clone(),
        profile_error: self.profile_error.clone(),
        clone_directory: app.clone_directory,
        default_clone_dir: crate::core::projects::default_clone_dir(),
        modes: app
          .modes
          .iter()
          .flat_map(|entry| {
            entry.modes.iter().map(move |mode| ModeRow {
              key: format!("{}/{}/{}", entry.agent, entry.profile, mode.name),
              label: format!(
                "{} · {} · {}",
                agent_label(&entry.agent),
                entry.profile,
                mode.name
              ),
              summary: mode_summary(mode),
              default: entry.default.as_deref() == Some(mode.name.as_str()),
            })
          })
          .collect(),
        default_modes: app
          .modes
          .iter()
          .map(|entry| DefaultMode {
            profile: format!("{}/{}", entry.agent, entry.profile),
            label: format!("{} · {}", agent_label(&entry.agent), entry.profile),
            value: entry.default.clone().unwrap_or_default(),
            options: std::iter::once(SelectOption {
              value: String::new(),
              label: "No mode".into(),
            })
            .chain(entry.modes.iter().map(|m| SelectOption {
              value: m.name.clone(),
              label: m.name.clone(),
            }))
            .collect(),
          })
          .collect(),
        mode_draft: ModeDraft {
          profile: mode_profile(&self.mode_draft, &app.profiles),
          ..self.mode_draft.clone()
        },
        mode_error: self.mode_error.clone(),
        mode_profile_options: app
          .profiles
          .iter()
          .map(|p| SelectOption {
            value: format!("{}/{}", p.agent, p.name),
            label: format!("{} · {}", agent_label(&p.agent), p.name),
          })
          .collect(),
        effort_options: options(&[
          ("", "Default effort"),
          ("low", "Low"),
          ("medium", "Medium"),
          ("high", "High"),
          ("xhigh", "Extra high"),
          ("max", "Max"),
        ]),
        permission_options: options(&[
          ("", "Default permissions"),
          ("acceptEdits", "Accept edits"),
          ("plan", "Plan"),
        ]),
        checklist: checklist::from_statuses(
          "Command-line tools",
          self.statuses.as_deref(),
          self.validating,
        ),
        setup_script: self.setup.view(),
      }
    });
    let repository = self
      .repo
      .as_ref()
      .filter(|_| tab == Tab::Repository)
      .map(|repo| {
        let config = repo.config.as_ref().and_then(|c| c.as_ref().ok());
        let config_error = repo
          .config
          .as_ref()
          .and_then(|c| c.as_ref().err())
          .map(|err| format!("Failed to load .treq/config.yaml: {err}"));
        let load_error = repo
          .loaded
          .as_ref()
          .and_then(|l| l.as_ref().err())
          .map(|err| format!("Failed to load settings: {err}"));
        Repository {
          name: data::repo_name(&repo.path),
          path: repo.path.clone(),
          yaml_card: (config_error.is_some() || config.is_some_and(data::sets_any_value))
            .then_some(YamlCard {
              error: config_error,
              loading: repo.config_loading,
            }),
          current_branch: self.route.current_branch.clone(),
          loading: repo.loaded.is_none() || repo.config_loading,
          fields: repo.fields(),
          managed: config.map(data::managed_fields).unwrap_or_default(),
          model_options: model_options("Use application default"),
          agent_options: agent_options("Use application default"),
          review_agent_options: agent_options("Use default agent"),
          trigger_options: options(&[
            ("off", "Off"),
            ("on-commit", "On commit"),
            ("on-rebase", "On rebase"),
            ("on-pull", "On pull from remote"),
          ]),
          error: repo.save_error.clone().or(load_error),
        }
      });
    let preview = (tab == Tab::Preview).then(|| Preview {
      features: data::PREVIEW_FEATURES
        .iter()
        .map(|(feature, title, _)| PreviewFeatureRow {
          id: feature.as_str().to_string(),
          title: title.to_string(),
          checked: self.preview_on(*feature),
          pro: feature.pro_only(),
        })
        .collect(),
    });
    let skills = (tab == Tab::Skills)
      .then_some(self.skills.as_ref())
      .flatten()
      .map(|skills| {
        let pending = skills.pending.as_deref();
        let (loading, error, catalog) = match &skills.catalog {
          None => (true, None, &[][..]),
          Some(Err(err)) => (false, Some(err.clone()), &[][..]),
          Some(Ok(list)) => (false, None, &list[..]),
        };
        let query = skills.query.trim().to_lowercase();
        let custom_named = |name: &str, level: CustomSkillLevel| {
          skills
            .custom
            .iter()
            .any(|c| c.level == level && c.name == name)
        };
        let level_label = |scope: SkillInstallScope| match scope {
          SkillInstallScope::Application => LABEL_APP_WIDE,
          SkillInstallScope::Repository => LABEL_REPOSITORY,
        };
        // Custom copies of installed registry skills join that skill's row.
        let mut merged: Vec<(&str, CustomSkillLevel)> = Vec::new();
        let (mut labelled, mut rest) = (Vec::new(), Vec::new());
        for view in data::filter_skills(catalog, &skills.query) {
          // The registry can't install proprietary skills, so only installed ones are listed.
          if view.skill.proprietary && view.installed.is_none() {
            continue;
          }
          let mut labels = Vec::new();
          let mut customized = view.customized;
          if let Some(installed) = &view.installed {
            labels.push(level_label(installed.scope).to_string());
            for level in [CustomSkillLevel::Repo, CustomSkillLevel::Global] {
              if custom_named(&installed.name, level) {
                merged.push((installed.name.as_str(), level));
                customized |= level == CustomSkillLevel::Repo;
              }
            }
            if customized {
              labels.push(LABEL_CUSTOM_REPO.into());
            }
            if custom_named(&installed.name, CustomSkillLevel::Global) {
              labels.push(LABEL_CUSTOM_GLOBAL.into());
            }
          }
          let row = SkillRow {
            id: view.skill.id.clone(),
            name: view.skill.name.clone(),
            source: view.skill.source.clone(),
            description: view.skill.description.clone().filter(|d| !d.is_empty()),
            has_url: view.skill.url.is_some(),
            proprietary: view.skill.proprietary,
            installed: view
              .installed
              .as_ref()
              .map(|i| data::scope_value(i.scope).to_string()),
            customized,
            uncataloged: false,
            custom: false,
            labels,
            busy: pending == Some(view.skill.id.as_str()),
          };
          if row.labels.is_empty() {
            rest.push(row);
          } else {
            labelled.push(row);
          }
        }
        // Installed skills the registry dropped stay listed, to uninstall.
        if matches!(skills.catalog, Some(Ok(_))) {
          for installed in &skills.installed {
            if catalog.iter().any(|v| v.skill.id == installed.id)
              || !installed.name.to_lowercase().contains(&query)
            {
              continue;
            }
            labelled.push(SkillRow {
              id: installed.id.clone(),
              name: installed.name.clone(),
              source: String::new(),
              description: None,
              has_url: false,
              proprietary: false,
              installed: Some(data::scope_value(installed.scope).to_string()),
              customized: false,
              uncataloged: true,
              custom: false,
              labels: vec![
                level_label(installed.scope).to_string(),
                LABEL_UNCATALOGED.into(),
              ],
              busy: pending == Some(installed.id.as_str()),
            });
          }
        }
        for custom in &skills.custom {
          let haystack = format!(
            "{} {}",
            custom.name,
            custom.description.as_deref().unwrap_or_default()
          )
          .to_lowercase();
          if merged.contains(&(custom.name.as_str(), custom.level)) || !haystack.contains(&query) {
            continue;
          }
          labelled.push(SkillRow {
            id: custom_row_id(custom),
            name: custom.name.clone(),
            source: String::new(),
            description: custom.description.clone(),
            has_url: false,
            proprietary: false,
            installed: None,
            customized: true,
            uncataloged: false,
            custom: true,
            labels: vec![match custom.level {
              CustomSkillLevel::Repo => LABEL_CUSTOM_REPO.into(),
              CustomSkillLevel::Global => LABEL_CUSTOM_GLOBAL.into(),
            }],
            busy: false,
          });
        }
        labelled.extend(rest);
        let filter = skills.filter.as_str();
        let filters = SKILL_FILTERS
          .iter()
          .map(|&(id, label)| SkillFilter {
            id,
            label,
            selected: id == filter,
          })
          .collect();
        let rows = labelled
          .into_iter()
          .filter(|row| skill_filter_matches(filter, row))
          .collect();
        SkillsTab {
          installed: skills.installed.len(),
          loading,
          error,
          query: skills.query.clone(),
          filters,
          rows,
          dialog: skills.dialog.as_ref().map(|id| SkillDialog {
            name: catalog
              .iter()
              .find(|v| &v.skill.id == id)
              .map_or_else(|| id.clone(), |v| v.skill.name.clone()),
            busy: pending == Some(id.as_str()),
          }),
          confirm: self.skill_confirm(),
        }
      });
    Settings {
      tab,
      tabs,
      application,
      repository,
      preview,
      skills,
      account: (tab == Tab::Account).then(|| self.account_tab()),
      machines: (tab == Tab::Machines).then(|| self.machines_tab()),
      projects: (tab == Tab::Projects).then(|| ProjectsTab {
        rows: match &self.projects {
          Some(Ok(rows)) => rows.clone(),
          _ => Vec::new(),
        },
        loading: self.projects.is_none(),
        error: match &self.projects {
          Some(Err(err)) => Some(err.clone()),
          _ => None,
        },
        app_dir: self
          .app
          .as_ref()
          .map(|app| app.clone_directory.clone())
          .filter(|d| !d.trim().is_empty())
          .unwrap_or_else(crate::core::projects::default_clone_dir),
      }),
      integrations: (tab == Tab::Integrations).then(|| self.integrations_tab()),
    }
  }

  fn press(&self, id: &str) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let (sink, id) = (self.sink.clone(), id.to_string());
    move |_, _, cx| sink(ScreenAction::Press { id: id.clone() }, cx)
  }

  fn field(&self, field: &str) -> impl Fn(bool, &mut Window, &mut gpui::App) + 'static {
    let (sink, field) = (self.sink.clone(), field.to_string());
    move |value, _, cx| {
      sink(
        ScreenAction::Field {
          field: field.clone(),
          value: value.into(),
        },
        cx,
      )
    }
  }
}

/// `<Label>`: 13px medium, `leading-none`.
fn label(text: impl Into<SharedString>) -> gpui::Div {
  ui::text(div(), TextSize::Sm)
    .h(zpx(13.))
    .font_weight(FontWeight::MEDIUM)
    .child(text.into())
}

/// The muted help line under a field, `mt-1` or `mt-2`.
fn help(text: impl Into<SharedString>, p: &Palette, mt: f32) -> gpui::Div {
  ui::text(div().mt(zpx(mt)), TextSize::Sm)
    .text_color(p.muted_foreground)
    .child(text.into())
}

/// The help line under Branch Name Pattern: the pattern and the branch it
/// gives a sample workspace name, following unsaved edits.
fn branch_preview(pattern: &str) -> String {
  let pattern = match pattern.trim() {
    "" => "treq/{name}",
    pattern => pattern,
  };
  format!(
    "{pattern} → {}",
    super::code_data::apply_branch_name_pattern(pattern, "add dark mode")
  )
}

/// A label above a control, with a help line under it.
fn field_block(
  name: &str,
  control: impl IntoElement,
  help_text: Option<&str>,
  p: &Palette,
) -> gpui::Div {
  saved_field_block(name, control, help_text, Mark::default(), p)
}

/// What an auto-saving field shows: the "Saved" tick by its label, or why
/// it didn't save under it.
#[derive(Debug, Clone, Default)]
struct Mark {
  key: String,
  saved: bool,
  error: Option<String>,
}

impl Mark {
  /// "✓ Saved", muted, next to the label.
  fn tick(&self, p: &Palette) -> Option<gpui::AnyElement> {
    self.saved.then(|| {
      let id = format!("settings-saved-{}", self.key);
      ui::text(div(), TextSize::Sm)
        .selector(SharedString::from(id))
        .role(gpui::Role::Status)
        .aria_label("Saved")
        .flex()
        .items_center()
        .gap_1()
        .text_color(p.muted_foreground)
        .child(ui::icon(theme::ICON_CHECK, 12., p.muted_foreground))
        .child("Saved")
        .test_support()
        .into_any_element()
    })
  }

  /// The save error, under the control.
  fn error(&self, p: &Palette) -> Option<gpui::AnyElement> {
    self.error.clone().map(|text| {
      let id = format!("settings-error-{}", self.key);
      ui::text(div().mt_1(), TextSize::Sm)
        .selector(SharedString::from(id))
        .role(gpui::Role::Alert)
        .aria_label(text.clone())
        .text_color(ui::Tone::Danger.text(p))
        .child(text)
        .test_support()
        .into_any_element()
    })
  }
}

/// A label (with its "Saved" tick) above a control, with a help line and
/// any save error under it.
fn saved_field_block(
  name: &str,
  control: impl IntoElement,
  help_text: Option<&str>,
  mark: Mark,
  p: &Palette,
) -> gpui::Div {
  div()
    .child(
      div()
        .flex()
        .items_center()
        .gap_2()
        .child(label(name.to_string()))
        .children(mark.tick(p)),
    )
    .child(div().mt_2().child(control))
    .children(mark.error(p))
    .when_some(help_text, |this, text| {
      this.child(help(text.to_string(), p, 4.))
    })
}

/// A label and help text on the left, a switch on the right.
fn switch_row(
  name: &str,
  help_text: &str,
  switch: impl IntoElement,
  mark: Mark,
  p: &Palette,
) -> gpui::Div {
  div()
    .flex()
    .items_center()
    .justify_between()
    .gap_4()
    .child(
      div()
        .flex_1()
        .min_w_0()
        .child(
          div()
            .flex()
            .items_center()
            .gap_2()
            .child(label(name.to_string()))
            .children(mark.tick(p)),
        )
        .child(help(help_text.to_string(), p, 4.))
        .children(mark.error(p)),
    )
    .child(switch)
}

impl Render for SettingsView {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.tips.sync(cx);
    let p = theme::palette(self.dark);
    let s = self.screen();

    // Every field saves as it changes, so the header only needs a way back.
    let header = div()
      .flex()
      .items_center()
      .gap_2()
      .min_h(zpx(48.))
      .border_b_1()
      .border_color(p.border)
      .px_6()
      .py_2()
      .child(
        ui::IconButton::new("settings-back", theme::ICON_ARROW_LEFT, "Back", &p)
          .on_click(self.press("settings.close")),
      )
      .child(
        ui::text(div(), TextSize::Lg)
          .font_weight(FontWeight::SEMIBOLD)
          .child("Settings"),
      );

    let tabs = div()
      .w(zpx(192.))
      .flex_none()
      .flex()
      .flex_col()
      .gap_1()
      .children(s.tabs.iter().map(|&tab| {
        let active = tab == s.tab;
        let id = SharedString::from(format!("settings-tab-{}", tab.value()));
        let sink = self.sink.clone();
        ui::Row::new(id, &p)
          .role(Role::Tab)
          .label(tab.label())
          .density(ui::RowDensity::Default)
          .selected(active)
          .px_4()
          .rounded(radius::MD)
          .font_weight(FontWeight::MEDIUM)
          .leading(ui::icon(
            tab.icon(),
            16.,
            if active {
              p.foreground
            } else {
              p.muted_foreground
            },
          ))
          .child(tab.label())
          .on_click(move |_, _, cx| {
            sink(
              ScreenAction::Field {
                field: "settings.tab".into(),
                value: tab.value().into(),
              },
              cx,
            )
          })
      }));

    let content: AnyElement = match s.tab {
      Tab::Application => match &s.application {
        Some(app) => self.application(app, &p, window, cx).into_any_element(),
        None => div().into_any_element(),
      },
      Tab::Projects => match &s.projects {
        Some(projects) => self.projects_tab(projects, &p, window, cx),
        None => div().into_any_element(),
      },
      Tab::Repository => match &s.repository {
        Some(repo) => self.repository(repo, &p, window, cx).into_any_element(),
        None => div()
          .text_center()
          .py_8()
          .text_color(p.muted_foreground)
          .child("Set repository in Application tab")
          .into_any_element(),
      },
      Tab::Preview => match &s.preview {
        Some(preview) => self.preview(preview, &p).into_any_element(),
        None => div().into_any_element(),
      },
      Tab::Skills => match &s.skills {
        Some(skills) => self.skills(skills, &p, window, cx).into_any_element(),
        None => div().into_any_element(),
      },
      Tab::Account => match &s.account {
        Some(account) => self.account(account, &p, window, cx),
        None => div().into_any_element(),
      },
      Tab::Machines => match &s.machines {
        Some(machines) => self.machines(machines, &p, cx),
        None => div().into_any_element(),
      },
      Tab::Integrations => match &s.integrations {
        Some(integrations) => self
          .integrations(integrations, &p, window, cx)
          .into_any_element(),
        None => div().into_any_element(),
      },
    };
    let dialog = s
      .skills
      .as_ref()
      .and_then(|skills| skills.dialog.clone())
      .map(|dialog| self.skill_dialog(&dialog, &p));
    let confirm = s
      .skills
      .as_ref()
      .and_then(|skills| skills.confirm.clone())
      .map(|confirm| self.skill_confirm_dialog(&confirm, &p));
    let delete_dialog = match (&s.account, &s.machines) {
      (_, Some(MachinesTab::SignedIn(card))) if card.confirming_delete => {
        Some(self.cloud_delete_dialog(&p).into_any_element())
      }
      (Some(AccountTab::SignedIn(signed_in)), _) => {
        signed_in.delete_account.as_ref().map(|dialog| {
          let email = signed_in.email.clone().unwrap_or_default();
          self
            .delete_account_dialog(dialog, &email, &p, window, cx)
            .into_any_element()
        })
      }
      _ => None,
    };
    let delete_dialog = delete_dialog.or_else(|| self.team_confirm_dialog(&p));

    if !std::mem::replace(&mut self.focused_once, true) {
      window.focus(&self.focus, cx);
    }
    let open = dialog.is_some() || confirm.is_some() || delete_dialog.is_some();
    div()
      .relative()
      .size_full()
      .flex()
      .flex_col()
      .bg(p.background)
      .track_focus(&self.focus)
      .on_key_down(
        cx.listener(move |view, e: &gpui::KeyDownEvent, window, cx| {
          if ui::is_escape(&e.keystroke) && !open && view.focus.is_focused(window) {
            (view.sink)(
              ScreenAction::Press {
                id: "settings.close".into(),
              },
              cx,
            );
            cx.stop_propagation();
          }
        }),
      )
      .child(header)
      .child(
        div()
          .selector("settings-scroll")
          .flex_1()
          .min_h_0()
          .overflow_y_scroll()
          .child(
            div()
              .max_w(zpx(1088.))
              .mx_auto()
              .p_6()
              .flex()
              .gap_8()
              .child(tabs)
              .child(div().flex_1().min_w_0().child(content)),
          ),
      )
      .children(dialog)
      .children(confirm)
      .children(delete_dialog)
  }
}

impl SettingsView {
  /// Agent accounts: each agent's default account, the profiles, and a row
  /// to add one.
  fn agent_accounts(
    &mut self,
    app: &Application,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> gpui::Div {
    let mut block = div().flex().flex_col().gap_3().child(label("Agent accounts")).child(help(
      "Sign in to more than one account per agent, such as work and personal. Start a prompt with @name to use one.",
      p,
      0.,
    ));
    for default in &app.default_profiles {
      let field = format!("app.defaultProfile.{}", default.agent);
      let select = self
        .controls
        .select(&field, &default.options, &default.value, window, cx);
      let name = format!("Default {} account", default.label);
      block = block.child(saved_field_block(
        &name,
        form::select_field(
          format!("settings-default-profile-{}", default.agent),
          &name,
          &select,
          false,
        ),
        None,
        self.mark_of(&field),
        p,
      ));
    }
    for profile in &app.profiles {
      block = block.child(
        div()
          .flex()
          .items_center()
          .justify_between()
          .child(ui::text(div(), TextSize::Sm).child(profile.label.clone()))
          .child(
            Button::new(
              SharedString::from(format!("settings-profile-remove-{}", profile.key)),
              p,
            )
            .variant(Variant::Ghost)
            .size(Size::Sm)
            .label("Remove")
            .on_click(self.press(&format!("app.removeProfile:{}", profile.key))),
          ),
      );
    }
    let agent = self.controls.select(
      "app.newProfileAgent",
      &app.profile_agent_options,
      &app.new_profile_agent,
      window,
      cx,
    );
    let name = self.controls.input(
      "app.newProfileName",
      &app.new_profile_name,
      "work",
      window,
      cx,
    );
    block
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(div().w(zpx(160.)).flex_none().child(form::select_field(
            "settings-new-profile-agent",
            "Agent",
            &agent,
            false,
          )))
          .child(div().flex_1().min_w_0().child(form::input_field(
            "settings-new-profile-name",
            &name,
            false,
            false,
          )))
          .child(
            Button::new("settings-profile-add", p)
              .variant(Variant::Outline)
              .size(Size::Sm)
              .label("Add")
              .on_click(self.press("app.addProfile")),
          ),
      )
      .children(app.profile_error.as_ref().map(|err| {
        ui::text(div(), TextSize::Sm)
          .text_color(p.destructive)
          .child(err.clone())
      }))
      .children((!app.profiles.is_empty()).then(|| self.profile_modes(app, p, window, cx)))
  }

  /// Modes: each profile's default mode, its modes, and the add or edit form.
  fn profile_modes(
    &mut self,
    app: &Application,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> gpui::Div {
    let mut block = div().flex().flex_col().gap_3().mt_3().child(label("Modes")).child(help(
      "Presets on a profile's account: model, effort, permission mode and instructions. Pick one in the prompt's agent list, or start a prompt with @profile/mode.",
      p,
      0.,
    ));
    for default in &app.default_modes {
      let field = format!("app.defaultMode.{}", default.profile);
      let select = self
        .controls
        .select(&field, &default.options, &default.value, window, cx);
      let name = format!("Default mode for {}", default.label);
      block = block.child(saved_field_block(
        &name,
        form::select_field(
          format!("settings-default-mode-{}", default.profile),
          &name,
          &select,
          false,
        ),
        None,
        self.mark_of(&field),
        p,
      ));
    }
    for mode in &app.modes {
      let name = if mode.default {
        format!("{} (default)", mode.label)
      } else {
        mode.label.clone()
      };
      block = block.child(
        div()
          .flex()
          .items_center()
          .justify_between()
          .gap_2()
          .child(
            div()
              .min_w_0()
              .child(ui::text(div(), TextSize::Sm).child(name))
              .child(
                ui::text(div(), TextSize::Sm)
                  .text_color(p.muted_foreground)
                  .child(mode.summary.clone()),
              ),
          )
          .child(
            div()
              .flex()
              .gap_1()
              .child(
                Button::new(
                  SharedString::from(format!("settings-mode-edit-{}", mode.key)),
                  p,
                )
                .variant(Variant::Ghost)
                .size(Size::Sm)
                .label("Edit")
                .on_click(self.press(&format!("app.editMode:{}", mode.key))),
              )
              .child(
                Button::new(
                  SharedString::from(format!("settings-mode-remove-{}", mode.key)),
                  p,
                )
                .variant(Variant::Ghost)
                .size(Size::Sm)
                .label("Remove")
                .on_click(self.press(&format!("app.removeMode:{}", mode.key))),
              ),
          ),
      );
    }
    let draft = &app.mode_draft;
    let profile = self.controls.select(
      "app.modeProfile",
      &app.mode_profile_options,
      &draft.profile,
      window,
      cx,
    );
    let name = self.controls.input(
      "app.modeName",
      &draft.name,
      "Name, or blank for default",
      window,
      cx,
    );
    let model = self.controls.input(
      "app.modeModel",
      &draft.model,
      "Model, such as opus",
      window,
      cx,
    );
    let effort = self.controls.select(
      "app.modeEffort",
      &app.effort_options,
      &draft.effort,
      window,
      cx,
    );
    let permission = self.controls.select(
      "app.modePermission",
      &app.permission_options,
      &draft.permission,
      window,
      cx,
    );
    let instructions = self.controls.textarea(
      "app.modeInstructions",
      &draft.instructions,
      "Added to the agent's system prompt in this mode",
      2,
      window,
      cx,
    );
    let row = || div().flex().items_center().gap_2();
    block
      .child(
        row()
          .child(div().w(zpx(200.)).flex_none().child(form::select_field(
            "settings-mode-profile",
            "Mode profile",
            &profile,
            false,
          )))
          .child(div().flex_1().min_w_0().child(form::input_field(
            "settings-mode-name",
            &name,
            false,
            false,
          ))),
      )
      .child(
        row()
          .child(div().flex_1().min_w_0().child(form::input_field(
            "settings-mode-model",
            &model,
            false,
            false,
          )))
          .child(div().w(zpx(150.)).flex_none().child(form::select_field(
            "settings-mode-effort",
            "Effort",
            &effort,
            false,
          )))
          .child(div().w(zpx(150.)).flex_none().child(form::select_field(
            "settings-mode-permission",
            "Permission mode",
            &permission,
            false,
          ))),
      )
      .child(form::textarea_field(&instructions, false, false))
      .child(
        row().justify_end().child(
          Button::new("settings-mode-save", p)
            .variant(Variant::Outline)
            .size(Size::Sm)
            .label("Save mode")
            .on_click(self.press("app.saveMode")),
        ),
      )
      .children(app.mode_error.as_ref().map(|err| {
        ui::text(div(), TextSize::Sm)
          .text_color(p.destructive)
          .child(err.clone())
      }))
  }

  fn application(
    &mut self,
    app: &Application,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let theme_select =
      self
        .controls
        .select("app.theme", &app.theme_options, &app.theme, window, cx);
    let zoom = self.controls.slider(
      "app.zoom",
      app.zoom_min,
      app.zoom_max,
      app.zoom_step,
      app.zoom,
      window,
      cx,
    );
    let font = self.controls.select(
      "app.fontSize",
      &app.font_size_options,
      &app.font_size,
      window,
      cx,
    );
    let model = self.controls.select(
      "app.defaultModel",
      &app.model_options,
      &app.default_model,
      window,
      cx,
    );
    let agent = self.controls.select(
      "app.defaultAgent",
      &app.agent_options,
      &app.default_agent,
      window,
      cx,
    );
    let conflict = self.controls.select(
      "app.conflictMarkerStyle",
      &app.conflict_options,
      &app.conflict_marker_style,
      window,
      cx,
    );
    let instructions = self.controls.textarea(
      "app.agentInstructions",
      &app.agent_instructions,
      "Added to every agent's system prompt",
      4,
      window,
      cx,
    );
    let clone_dir = self.controls.input(
      "app.cloneDirectory",
      &app.clone_directory,
      &app.default_clone_dir,
      window,
      cx,
    );
    let script = self.controls.textarea(
      "app.setupScript",
      &app.setup_script.script,
      "brew install jj",
      4,
      window,
      cx,
    );
    let accounts = self.agent_accounts(app, p, window, cx);
    let ctx = super::Ctx {
      palette: *p,
      sink: &self.sink,
    };
    let setup = &app.setup_script;

    div()
      .flex()
      .flex_col()
      .gap_6()
      .child(field_block(
        "Theme",
        form::select_field("settings-theme", "Theme", &theme_select, false),
        None,
        p,
      ))
      .child(
        div()
          .child(
            div()
              .flex()
              .items_center()
              .justify_between()
              .child(label("UI zoom"))
              .child(
                ui::text(div(), TextSize::Sm)
                  .text_color(p.muted_foreground)
                  .child(format!("{}%", app.zoom)),
              ),
          )
          .child(div().mt_3().child(form::slider_field(&zoom)))
          .child(help(
            if cfg!(target_os = "macos") {
              "Scale the application interface. Use ⌘ + + to zoom in and ⌘ + - to zoom out in 5% steps."
            } else {
              "Scale the application interface. Use Ctrl + + to zoom in and Ctrl + - to zoom out in 5% steps."
            },
            p,
            8.,
          )),
      )
      .child(
        div()
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .child(label("Font size"))
              .children(self.mark_of("app.fontSize").tick(p)),
          )
          .child(
            div()
              .mt_2()
              .child(form::select_field("settings-font-size", "Font size", &font, false)),
          )
          .child(help(
            "Font size for terminal, code diff display, and overview files",
            p,
            8.,
          )),
      )
      .child(saved_field_block(
        "Claude Code model",
        form::select_field("settings-default-model", "Claude Code model", &model, false),
        Some("Default model for new Claude Code sessions"),
        self.mark_of("app.defaultModel"),
        p,
      ))
      .child(saved_field_block(
        "Default agent",
        form::select_field("settings-default-agent", "Default agent", &agent, false),
        Some("Default agent for new sessions"),
        self.mark_of("app.defaultAgent"),
        p,
      ))

      .child(checklist::render(&app.checklist, &ctx))
      .child(saved_field_block(
        "Conflict marker style",
        form::select_field("settings-conflict-marker-style", "Conflict marker style", &conflict, false),
        Some("Style of conflict markers written to files during rebase. Git Diff3 is compatible with most editors."),
        self.mark_of("app.conflictMarkerStyle"),
        p,
      ))
      .child(accounts)
      .child(
        div()
          .flex()
          .items_start()
          .justify_between()
          .gap_4()
          .child(
            div()
              .child(
                div()
                  .flex()
                  .items_center()
                  .gap_2()
                  .child(label("Notify when an agent finishes"))
                  .children(self.mark_of("app.notifyAgentFinished").tick(p)),
              )
              .child(help(
                "Show an OS notification when an agent finishes or asks for input while no Treq window is focused.",
                p,
                4.,
              )),
          )
          .child(div().mt_1().child(form::switch(
            "settings-notify-agent-finished",
            "Notify when an agent finishes",
            app.notify_agent_finished,
            false,
            p,
            self.field("app.notifyAgentFinished"),
          ))),
      )
      .child(
        div()
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .child(label("Application setup script"))
              .children(self.mark_of("app.setupScript").tick(p)),
          )
          .child(
            div()
              .mt_2()
              .child(form::textarea_field(&script, true, setup.loading)),
          )
          .children(self.mark_of("app.setupScript").error(p))
          .child(help(
            "Shell script run from your home directory when you click Run. Its output is in the Logs tab under App setup.",
            p,
            4.,
          ))
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .mt_3()
              .child(form::switch(
                "settings-setup-always-run",
                "Run on every app startup",
                setup.always_run,
                setup.loading,
                p,
                self.field("app.setupScriptAlwaysRun"),
              ))
              .child(label("Run on every app startup")),
          )
          .child(
            div()
              .flex()
              .items_center()
              .gap_3()
              .mt_3()
              .child(
                Button::new("settings-setup-run", p)
                  .variant(Variant::Outline)
                  .size(Size::Sm)
                  .disabled(!setup.can_run)
                  .child(
                    div()
                      .flex()
                      .mr_1()
                      .child(ui::icon(theme::ICON_PLAY, 12., p.foreground)),
                  )
                  .label("Run")
                  .on_click(self.press("app.setupScript.run")),
              )
              .child(
                ui::text(div(), TextSize::Sm)
                  .text_color(if setup.status_error {
                    p.destructive
                  } else {
                    p.muted_foreground
                  })
                  .child(setup.status.clone()),
              ),
          ),
      )      .child(saved_field_block(
        "Agent instructions",
        form::textarea_field(&instructions, true, false),
        Some("Added to every agent terminal in every repository."),
        self.mark_of("app.agentInstructions"),
        p,
      ))
      .child(saved_field_block(
        "Clone directory",
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(div().flex_1().min_w_0().child(form::input_field(
            "settings-clone-directory",
            &clone_dir,
            true,
            false,
          )))
          .child(
            ui::IconButton::new(
              "settings-clone-directory-browse",
              theme::ICON_FOLDER_OPEN,
              "Browse for clone directory",
              p,
            )
            .on_click(self.press("app.cloneDirectory.browse")),
          ),
        Some("Repositories Treq clones go here, in <owner>/<repo> folders. Projects can choose their own."),
        self.mark_of("app.cloneDirectory"),
        p,
      ))
  }

  fn projects_tab(
    &mut self,
    tab: &ProjectsTab,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let note = |text: String| {
      div()
        .text_center()
        .py_8()
        .text_color(p.muted_foreground)
        .child(text)
        .into_any_element()
    };
    if tab.loading {
      return note("Loading projects…".into());
    }
    if let Some(err) = &tab.error {
      return note(format!("Couldn't load projects: {err}"));
    }
    if tab.rows.is_empty() {
      return note("No saved projects yet.".into());
    }
    let mut list = div().flex().flex_col().gap_6();
    for row in &tab.rows {
      let key = format!("project.{}", row.id);
      let input = self
        .controls
        .input(&key, &row.clone_directory, &tab.app_dir, window, cx);
      let id = format!("settings-project-clone-{}", row.id);
      list = list.child(saved_field_block(
        &row.name,
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(div().flex_1().min_w_0().child(form::input_field(
            SharedString::from(id.clone()),
            &input,
            true,
            false,
          )))
          .child(
            ui::IconButton::new(
              SharedString::from(format!("{id}-browse")),
              theme::ICON_FOLDER_OPEN,
              format!("Browse for {} clone directory", row.name),
              p,
            )
            .on_click(self.press(&format!("{key}.browse"))),
          ),
        Some("Clone directory for repositories added to this project. Leave empty to use the Application setting."),
        self.mark_of(&key),
        p,
      ));
    }
    list.into_any_element()
  }

  fn repository(
    &mut self,
    repo: &Repository,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let managed = |field: &str| repo.managed.iter().any(|m| m == field);
    let f = &repo.fields;

    let yaml_card = repo.yaml_card.as_ref().map(|card| {
      let reload = Button::new("settings-yaml-reload", p)
        .variant(Variant::Outline)
        .size(Size::Sm)
        .disabled(card.loading)
        .label(if card.loading {
          "Reloading…"
        } else {
          "Reload"
        })
        .on_click(self.press("repo.yaml.reload"));
      let body = match &card.error {
        Some(error) => ui::text(div(), TextSize::Sm)
          .text_color(p.destructive)
          .child(error.clone()),
        None => ui::text(div(), TextSize::Sm)
          .child(
            div()
              .font_weight(FontWeight::MEDIUM)
              .child("Synced from .treq/config.yaml."),
          )
          .child(div().text_color(p.muted_foreground).child(
            "Settings shown as disabled below are managed by that file — edit it directly to change them.",
          )),
      };
      ui::card(p)
        .when(card.error.is_some(), |this| {
          this.border_color(p.destructive.opacity(0.5))
        })
        .when(card.error.is_none(), |this| this.bg(p.muted.opacity(0.5)))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .p_4()
        .child(div().flex_1().child(body))
        .child(reload)
    });

    let branch = repo.current_branch.clone().map(|branch| {
      div()
        .border_b_1()
        .border_color(p.border)
        .pb_6()
        .child(
          ui::text(div(), TextSize::Sm)
            .text_color(p.muted_foreground)
            .child("Current branch"),
        )
        .child(
          ui::text(div(), TextSize::Code)
            .mt_1()
            .flex()
            .items_center()
            .gap_2()
            .child(ui::icon(theme::ICON_BRANCH, 12., p.foreground))
            .child(div().font_family(theme::MONO_FONT).child(branch)),
        )
    });

    let (edits, edits_busy) = self
      .repo
      .as_ref()
      .map(|r| (r.edits.clone(), r.edits_busy.clone()))
      .unwrap_or_default();
    let body: AnyElement = if repo.loading {
      ui::delayed(
        "settings-loading",
        div()
          .py_8()
          .child(ui::Loading::new("settings-loading-spinner", p).label("Loading settings…")),
      )
      .into_any_element()
    } else {
      let pattern = self.controls.input(
        "repo.branchNamePattern",
        &f.branch_name_pattern,
        "treq/{name}",
        window,
        cx,
      );
      let included = self.controls.textarea(
        "repo.includedFiles",
        &f.included_files,
        "e.g., .env\n.env.local",
        4,
        window,
        cx,
      );
      let cloned = self.controls.textarea(
        "repo.clonedDirs",
        &f.cloned_dirs,
        "e.g., node_modules\ntarget",
        2,
        window,
        cx,
      );
      let model = self.controls.select(
        "repo.defaultModel",
        &repo.model_options,
        &f.default_model,
        window,
        cx,
      );
      let agent = self.controls.select(
        "repo.defaultAgent",
        &repo.agent_options,
        &f.default_agent,
        window,
        cx,
      );
      let review_prompt = self.controls.textarea(
        "repo.reviewPrompt",
        &f.review_prompt,
        "Leave empty to use the built-in review skill as is",
        6,
        window,
        cx,
      );
      let agent_instructions = self.controls.textarea(
        "repo.agentInstructions",
        &f.agent_instructions,
        "Added to every agent's system prompt in this repository",
        4,
        window,
        cx,
      );
      let review_agent = self.controls.select(
        "repo.reviewAgent",
        &repo.review_agent_options,
        &f.review_agent,
        window,
        cx,
      );
      let trigger = self.controls.select(
        "repo.autoReviewTrigger",
        &repo.trigger_options,
        &f.auto_review_trigger,
        window,
        cx,
      );
      div()
        .flex()
        .flex_col()
        .gap_6()
        .child(saved_field_block(
          "Branch name pattern",
          form::input_field("settings-branch-pattern", &pattern, true, managed("branchNamePattern")),
          Some(&branch_preview(&f.branch_name_pattern)),
          self.mark_of("repo.branchNamePattern"),
          p,
        ))
        .child(saved_field_block(
          "Included files and directories",
          form::textarea_field(&included, true, managed("includedFiles")),
          Some("Paths to copy into each new workspace (e.g. .env). For heavy folders like node_modules, use Cloned folders."),
          self.mark_of("repo.includedFiles"),
          p,
        ))
        .child(saved_field_block(
          "Cloned folders",
          form::textarea_field(&cloned, true, managed("clonedDirs")),
          Some("Ignored folders each new workspace starts with, sharing disk space with the home repo until a file changes. Skipped on disks that can't clone files (needs APFS, Btrfs or XFS)."),
          self.mark_of("repo.clonedDirs"),
          p,
        ))
        .child(switch_row(
          "Clone tracked files",
          "New workspaces share disk space with the home repo for files that are the same in both. Needs APFS, Btrfs or XFS; other disks get a normal checkout.",
          form::switch(
            "settings-clone-tracked-files",
            "Clone tracked files",
            f.clone_tracked_files,
            false,
            p,
            self.field("repo.cloneTrackedFiles"),
          ),
          self.mark_of("repo.cloneTrackedFiles"),
          p,
        ))
        .child(
          // The repository's own choices over the Application tab's.
          div()
            .selector("settings-repo-overrides")
            .flex()
            .flex_col()
            .gap_4()
            .border_t_1()
            .border_color(p.border)
            .pt_6()
            .child(
              div()
                .child(
                  ui::text(div(), TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .child("Overrides for this repository"),
                )
                .child(help(
                  "Leave on 'Use application default' to follow Application settings.",
                  p,
                  4.,
                )),
            )
            .child(saved_field_block(
              "Claude Code model",
              form::select_field("settings-repo-default-model", "Claude Code model", &model, managed("defaultModel")),
              Some("Default model for new Claude Code sessions in this repository"),
              self.mark_of("repo.defaultModel"),
              p,
            ))
            .child(saved_field_block(
              "Default agent",
              form::select_field("settings-repo-default-agent", "Default agent", &agent, managed("defaultAgent")),
              Some("Default agent for new sessions in this repository"),
              self.mark_of("repo.defaultAgent"),
              p,
            ))
            .child(saved_field_block(
              "Agent instructions",
              form::textarea_field(&agent_instructions, true, false),
              Some("Added to every agent terminal in this repository, after the application instructions."),
              self.mark_of("repo.agentInstructions"),
              p,
            )),
        )
        .child(switch_row(
          "Auto-push to remote",
          "Automatically push to the remote after every commit in this repository",
          form::switch(
            "settings-auto-push",
            "Auto-push to remote",
            f.auto_push,
            false,
            p,
            self.field("repo.autoPush"),
          ),
          self.mark_of("repo.autoPush"),
          p,
        ))
        .child(
          div()
            .flex()
            .flex_col()
            .gap_4()
            .border_t_1()
            .border_color(p.border)
            .pt_6()
            .child(
              div()
                .child(
                  ui::text(div(), TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .child("Code review"),
                )
                .child(help(
                  "Settings for the AI review agent. Its comments stay local to this machine and are never pushed to GitHub.",
                  p,
                  4.,
                )),
            )
            .child(saved_field_block(
              "Review instructions",
              form::textarea_field(&review_prompt, true, managed("reviewPrompt")),
              Some("Added to the end of the treq-review skill that every AI review of a diff or pull request follows."),
              self.mark_of("repo.reviewPrompt"),
              p,
            ))
            .child(
              div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                  Button::new("settings-tune-review-prompt", p)
                    .variant(Variant::Outline)
                    .size(Size::Sm)
                    .label("Tune with agent")
                    .on_click(self.press("repo.reviewPrompt.tune")),
                )
                .child(div().flex_1().min_w_0().child(help(
                  "An agent reads the last 30 days of reviews (Logs → Reviews) and proposes edits to these instructions for you to review below.",
                  p,
                  0.,
                ))),
            )
            .when(!edits.is_empty(), |this| {
              this.child(self.prompt_edits(&edits, &edits_busy, p))
            })
            .child(saved_field_block(
              "Review agent",
              form::select_field("settings-review-agent", "Review agent", &review_agent, managed("reviewAgent")),
              Some("Agent launched by Start Review (overrides the default agent)"),
              self.mark_of("repo.reviewAgent"),
              p,
            ))
            .child(saved_field_block(
              "Automatic review",
              form::select_field("settings-auto-review-trigger", "Automatic review", &trigger, managed("autoReviewTrigger")),
              Some("Opens a review terminal on its own after the chosen operation finishes in a workspace of this repository."),
              self.mark_of("repo.autoReviewTrigger"),
              p,
            )),
        )
        .when_some(repo.error.clone(), |this, error| {
          this.child(
            ui::text(div(), TextSize::Sm)
              .text_color(p.destructive)
              .child(error),
          )
        })
        .into_any_element()
    };

    // Which repository these settings belong to.
    let title = div()
      .selector("settings-repo-name")
      .child(
        ui::text(div(), TextSize::Xl)
          .id("settings-repo-name")
          .role(gpui::Role::Heading)
          .aria_label(repo.name.clone())
          .font_weight(FontWeight::SEMIBOLD)
          .child(repo.name.clone())
          .test_support(),
      )
      .child(
        ui::text(div().mt_1(), TextSize::Sm)
          .text_color(p.muted_foreground)
          .truncate()
          .child(repo.path.clone()),
      );

    div()
      .flex()
      .flex_col()
      .gap_6()
      .child(title)
      .children(yaml_card)
      .children(branch)
      .child(body)
  }

  fn preview(&self, preview: &Preview, p: &Palette) -> impl IntoElement {
    div()
      .flex()
      .flex_col()
      .gap_6()
      .child(
        div()
          .child(
            ui::text(div(), TextSize::Sm)
              .font_weight(FontWeight::SEMIBOLD)
              .child("Feature preview"),
          )
          .child(help(
            "Turn on experimental features. Off hides them in the UI and blocks the matching backend commands. Dev builds start with every preview flag on. Release builds use the shipped default until you change a switch.",
            p,
            4.,
          )),
      )
      .child(
        div()
          .flex()
          .flex_col()
          .gap_4()
          .children(preview.features.iter().map(|feature| {
            div()
              .flex()
              .items_center()
              .justify_between()
              .gap_4()
              .rounded(radius::MD)
              .border_1()
              .border_color(p.border)
              .p_4()
              .child(
                div()
                  .flex()
                  .items_center()
                  .gap_2()
                  .min_w_0()
                  .child(
                    ui::text(div(), TextSize::Sm)
                      .min_w_0()
                      .font_weight(FontWeight::MEDIUM)
                      .child(feature.title.clone()),
                  )
                  .when(feature.pro, |this| this.child(ui::Badge::new("PRO", p))),
              )
              .child(
                div()
                  .flex()
                  .items_center()
                  .gap_2()
                  .flex_shrink_0()
                  .child(
                    Button::new(format!("settings-preview-docs-{}", feature.id), p)
                      .variant(Variant::Ghost)
                      .size(Size::Sm)
                      .label("Docs")
                      .icon(theme::ICON_EXTERNAL_LINK, 12.)
                      .aria_label(format!("{} docs", feature.title))
                      .on_click(self.press(&format!("preview.docs:{}", feature.id))),
                  )
                  .child(
                    form::switch(
                      format!("settings-preview-{}", feature.id),
                      feature.title.clone(),
                      feature.checked,
                      false,
                      p,
                      self.field(&format!("preview.{}", feature.id)),
                    ),
                  ),
              )
          })),
      )
  }

  fn skills(
    &mut self,
    tab: &SkillsTab,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let query = self.controls.input(
      "skills.query",
      &tab.query,
      "Search by name or description",
      window,
      cx,
    );
    let level_options = options(&[("application", "Application"), ("repository", "Repository")]);
    let draw = |list: &[SkillRow], view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
      list
        .iter()
        .map(|row| {
          let level = row.installed.as_ref().map(|value| {
            view.controls.select(
              &format!("skills.level:{}", row.id),
              &level_options,
              value,
              window,
              cx,
            )
          });
          view.skill_row(row, level, p)
        })
        .collect::<Vec<_>>()
    };
    let rows = draw(&tab.rows, self, window, cx);
    let chips = tab.filters.iter().map(|filter| {
      Button::new(format!("skill-filter-{}", filter.id), p)
        .variant(if filter.selected {
          Variant::Default
        } else {
          Variant::Outline
        })
        .size(Size::Sm)
        .label(filter.label)
        .on_click(self.press(&format!("skills.filter:{}", filter.id)))
    });
    div()
      .flex()
      .flex_col()
      .gap_4()
      .selector("skill-library-settings")
      .child(
        div()
          .child(
            ui::text(div(), TextSize::Sm)
              .font_weight(FontWeight::SEMIBOLD)
              .child("Skill library"),
          )
          .child(help(
            "Browse the Treq skill registry and install skills into this application or the current repository. Installed skills are copied into new workspaces after checksum verification.",
            p,
            4.,
          )),
      )
      .child(
        div()
          .flex()
          .flex_wrap()
          .items_end()
          .gap_3()
          .child(
            div()
              .min_w(zpx(192.))
              .flex_1()
              .child(label("Search skills"))
              .child(div().mt_2().child(form::input_field(
                "skills-search",
                &query,
                false,
                false,
              ))),
          ),
      )
      .child(
        div()
          .selector("skill-filters")
          .flex()
          .flex_wrap()
          .gap_2()
          .children(chips),
      )
      .when(tab.loading, |this| {
        this.child(ui::delayed(
          "skills-loading",
          div().child(ui::Skeleton::new("skills-loading", 3, p).row_height(56.)),
        ))
      })
      .when_some(tab.error.clone(), |this, err| {
        this.child(
          ui::EmptyState::new("skills-error", "Couldn't load the skill registry", p)
            .error(true)
            .icon(theme::ICON_CIRCLE_ALERT)
            .message(err)
            .action(
              ui::Button::new("skills-retry", p)
                .size(ui::Size::Sm)
                .label("Retry")
                .on_click(cx.listener(|view, _, _, cx| view.load_skills(cx))),
            ),
        )
      })
      .when(!tab.loading && tab.error.is_none() && tab.rows.is_empty(), |this| {
        this.child(
          ui::EmptyState::new("skills-empty", "No skills match", p)
            .icon(theme::ICON_SEARCH)
            .message("Clear the search or pick another filter to see more skills."),
        )
      })
      .child(div().flex().flex_col().gap_3().children(rows))
  }

  /// `SkillRow`: one registry skill, with its install control.
  fn skill_row(
    &self,
    row: &SkillRow,
    level: Option<gpui::Entity<form::SelectStateOf>>,
    p: &Palette,
  ) -> ObservedElement<gpui::Stateful<gpui::Div>> {
    let id = &row.id;
    let selector = format!("skill-row-{id}");
    div()
      .relative()
      .flex()
      .flex_col()
      .gap_2()
      .border_1()
      .border_color(p.border)
      .rounded(radius::MD)
      .p_3()
      .selector(selector)
      .child(
        div().flex().items_start().justify_between().gap_3().child(
          div()
            .min_w_0()
            .child(
              div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                  ui::text(div(), TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(row.name.clone()),
                )
                .when(!row.source.is_empty(), |this| {
                  this.child(
                    // Short label (source tag). ast-grep-ignore: gpui-text-xs-short-label-only
                    ui::text(div(), TextSize::Xs)
                      .text_color(p.muted_foreground)
                      .child(row.source.clone()),
                  )
                })
                .children(row.labels.iter().map(|label| {
                  let tone = match label.as_str() {
                    LABEL_APP_WIDE | LABEL_REPOSITORY => p.primary,
                    LABEL_CUSTOM_REPO | LABEL_CUSTOM_GLOBAL => p.warning,
                    _ => p.muted_foreground,
                  };
                  // Short label (tag). ast-grep-ignore: gpui-text-xs-short-label-only
                  ui::text(div(), TextSize::Xs)
                    .flex_none()
                    .px_1p5()
                    .rounded(radius::SM)
                    .border_1()
                    .border_color(tone.opacity(0.5))
                    .bg(tone.opacity(0.1))
                    .text_color(tone)
                    .child(label.clone())
                })),
            )
            .when_some(row.description.clone(), |this, description| {
              this.child(
                ui::text(div().mt_1(), TextSize::Sm)
                  .text_color(p.muted_foreground)
                  .line_clamp(2)
                  .text_ellipsis()
                  .child(description),
              )
            }),
        ),
      )
      .child(self.skill_actions(row, level, p))
  }

  /// A skill row's bottom line: Docs, Customise and the install level, its
  /// select and Uninstall (or Install…), all on the right.
  fn skill_actions(
    &self,
    row: &SkillRow,
    level: Option<gpui::Entity<form::SelectStateOf>>,
    p: &Palette,
  ) -> gpui::Div {
    let id = &row.id;
    let customise =
      (!row.uncataloged && !row.proprietary && self.route.repo_path.is_some()).then(|| {
        Button::new(format!("skill-customize-{id}"), p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .disabled(row.busy)
          .aria_label(format!("Customise {}", row.name))
          .icon(theme::ICON_PENCIL, 14.)
          .label("Customise")
          .on_click(self.press(&format!("skills.customize:{id}")))
      });
    let docs = row.has_url.then(|| {
      Button::new(format!("skill-source-{id}"), p)
        // Ghost tinted as a link, so the label is not underlined.
        .variant(Variant::Ghost)
        .size(Size::Sm)
        .text_color(p.primary)
        .aria_label(format!("Docs for {}", row.name))
        .icon(theme::ICON_BOOK_OPEN, 14.)
        .label("Docs")
        .on_click(self.press(&format!("skills.source:{id}")))
    });
    let right = if row.proprietary {
      Some(
        ui::text(div(), TextSize::Sm)
          .text_color(p.muted_foreground)
          .child("Proprietary skills cannot be installed from the registry.")
          .into_any_element(),
      )
    } else if let Some(level) = level {
      Some(
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(
            ui::text(div(), TextSize::Sm)
              .font_weight(FontWeight::MEDIUM)
              .child("Install level"),
          )
          .child(div().w(zpx(120.)).child(form::small_select_field(
            format!("skill-level-{id}"),
            "Install level",
            &level,
            row.busy,
          )))
          .child(
            Button::new(format!("skill-uninstall-{id}"), p)
              .aria_label(format!("Uninstall {}", row.name))
              .variant(Variant::DestructiveOutline)
              .size(Size::IconSm)
              .disabled(row.busy)
              .icon(theme::ICON_TRASH, 14.)
              .on_click(self.press(&format!("skills.uninstall:{id}"))),
          )
          .into_any_element(),
      )
    } else if row.custom {
      None
    } else {
      Some(
        install_button(row, p)
          .on_click(self.press(&format!("skills.install:{id}")))
          .into_any_element(),
      )
    };
    // The proprietary note stays on the left; every action sits on the right.
    let (note, right) = if row.proprietary {
      (right, None)
    } else {
      (None, right)
    };
    div()
      .w_full()
      .flex()
      .items_center()
      .justify_end()
      .gap_2()
      .when(note.is_some(), |el| el.justify_between())
      .children(note)
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .children(docs)
          .children(customise)
          .children(right),
      )
  }

  /// The install dialog: where to store the skill.
  fn skill_dialog(&self, dialog: &SkillDialog, p: &Palette) -> impl IntoElement {
    // "**Repository** writes …": the name bold within the sentence.
    let paragraph = |strong: &str, rest: &str| {
      let text = format!("{strong} {rest}");
      let bold = gpui::HighlightStyle {
        font_weight: Some(FontWeight::MEDIUM),
        ..Default::default()
      };
      div().child(gpui::StyledText::new(text).with_highlights([(0..strong.len(), bold)]))
    };
    let busy = dialog.busy;
    let press = |id: &str| -> account::ClickFn { Box::new(self.press(id)) };
    div().absolute().inset_0().child(
      ui::Dialog::new("skill-install-dialog", p)
        .width(576.)
        .title(format!("Install {}", dialog.name))
        .description("Choose whether this skill is stored for every repository on this machine, or only for the current repository.")
        .on_close(account::handler(press("skills.dialog.cancel")))
        .on_primary(account::handler(press("skills.dialog:repository")))
        .primary_disabled(busy)
          .child(
            ui::text(div(), TextSize::Sm)
              .py_2()
              .flex()
              .flex_col()
              .gap_3()
              .child(paragraph(
                "Repository",
                "writes the skill under .treq/skills/ in this repository. Only this repository uses it.",
              ))
              .child(paragraph(
                "Application",
                "writes the skill into Treq application data. Every repository on this machine can use it.",
              )),
          )
          .footer([
            Button::new("skill-dialog-application", p)
              .variant(Variant::Outline)
              .disabled(busy)
              .label("Install for application")
              .on_click(self.press("skills.dialog:application"))
              .into_any_element(),
            Button::new("skill-dialog-repository", p)
              .disabled(busy)
              .label("Install for repository")
              .on_click(self.press("skills.dialog:repository"))
              .into_any_element(),
          ]),
    )
  }
  /// A `treq://skill/install` link's confirmation: the catalog entry's
  /// description, metadata and checksum, and its registry page.
  fn skill_confirm_dialog(&self, confirm: &SkillConfirm, p: &Palette) -> impl IntoElement {
    let rows = confirm.details.iter().map(|(label, value)| {
      div()
        .flex()
        .gap_4()
        .child(
          div()
            .w(zpx(96.))
            .flex_none()
            .text_color(p.muted_foreground)
            .child(label.clone()),
        )
        .child(div().min_w_0().child(value.clone()))
    });
    let checksum = confirm.checksum.clone().map_or_else(
      || {
        div()
          .text_color(p.muted_foreground)
          .child("Not published. Treq records the checksum of the downloaded files.")
      },
      |sum| div().font_family(theme::MONO_FONT).text_xs().child(sum),
    );
    let press = |id: &str| -> account::ClickFn { Box::new(self.press(id)) };
    div().absolute().inset_0().child(
      ui::Dialog::new("skill-confirm-dialog", p)
        .width(576.)
        .title(confirm.title.clone())
        .description("A link asked Treq to install this skill. Treq installs the copy from its skill catalog, never content from the link.")
        .on_close(account::handler(press("skills.confirm.cancel")))
        .when(confirm.can_install, |d| {
          d.on_primary(account::handler(press("skills.confirm.install")))
        })
        .primary_disabled(confirm.busy)
          .when_some(confirm.description.clone(), |this, description| {
            this.child(ui::text(div(), TextSize::Sm).child(description))
          })
          .when(!confirm.details.is_empty(), |this| {
            this.child(
              ui::text(div(), TextSize::Sm)
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(radius::MD)
                .border_1()
                .border_color(p.border)
                .children(rows)
                .child(
                  div()
                    .flex()
                    .gap_4()
                    .child(
                      div()
                        .w(zpx(96.))
                        .flex_none()
                        .text_color(p.muted_foreground)
                        .child("SHA-256"),
                    )
                    .child(div().min_w_0().flex_1().child(checksum)),
                ),
            )
            .child(
              ui::text(div(), TextSize::Sm)
                .text_color(p.muted_foreground)
                .child("Treq verifies the downloaded files against this checksum before installing."),
            )
          })
          .when_some(confirm.notice.clone(), |this, notice| {
            this.child(ui::text(div(), TextSize::Sm).child(notice))
          })
          // The registry link sits apart, left of the action pair.
          .footer(
            [
              Some(
                Button::new("skill-confirm-registry", p)
                  .variant(Variant::Ghost)
                  .size(Size::Sm)
                  .icon(theme::ICON_EXTERNAL_LINK, 14.)
                  .label("View in skill registry")
                  .on_click(self.press("skills.confirm.registry"))
                  .into_any_element(),
              ),
              Some(div().flex_1().into_any_element()),
              Some(
                Button::new("skill-confirm-cancel", p)
                  .variant(Variant::Outline)
                  .disabled(confirm.busy)
                  .label(if confirm.can_install { "Cancel" } else { "Close" })
                  .on_click(self.press("skills.confirm.cancel"))
                  .into_any_element(),
              ),
              confirm.can_install.then(|| {
                Button::new("skill-confirm-install", p)
                  .disabled(confirm.busy)
                  .label("Install")
                  .on_click(self.press("skills.confirm.install"))
                  .into_any_element()
              }),
            ]
            .into_iter()
            .flatten(),
          ),
    )
  }
}

/// A skill card's Install…, before its click handler.
pub(super) fn install_button(row: &SkillRow, p: &Palette) -> Button {
  Button::new(format!("skill-install-{}", row.id), p)
    .variant(Variant::Default)
    .size(Size::Sm)
    .disabled(row.busy)
    .aria_label(format!("Install {}…", row.name))
    .label("Install…")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_agent_picker_offers_every_launchable_agent() {
    let offered: Vec<_> = agent_options("Default")[1..]
      .iter()
      .map(|o| (o.value.clone(), o.label.clone()))
      .collect();
    let launchable: Vec<_> = crate::core::agent_launch::AGENTS
      .iter()
      .map(|(id, label)| (id.to_string(), label.to_string()))
      .collect();
    assert_eq!(offered, launchable);
  }

  #[test]
  fn previews_the_branch_an_edited_pattern_gives() {
    assert_eq!(
      branch_preview("treq/{name}"),
      "treq/{name} → treq/add-dark-mode"
    );
    assert_eq!(branch_preview("qa/{name}"), "qa/{name} → qa/add-dark-mode");
    assert_eq!(branch_preview("  "), "treq/{name} → treq/add-dark-mode");
  }
}
