//! What the settings screen reads from and writes to the backend, with the
//! defaults React's `SettingsPage` applies to what it reads.

use std::collections::HashMap;

use crate::core::{
  agent_modes,
  agent_profiles::{self, AgentProfile},
};

use super::{account_data::AccountHost, checklist::ToolsHost, settings::RepositoryFields};
use crate::{
  core::{
    agent_command::AGENT_INSTRUCTIONS_SETTING,
    app_setup_script::{self, AppSetupScriptStatus},
    clone_dirs::{CLONED_DIRS_SETTING, CLONE_TRACKED_FILES_SETTING},
    feature_preview::{self, PreviewFeature},
    projects::{self, CLONE_DIRECTORY_SETTING},
    skills::{
      self, CustomSkill, CustomizedSkill, InstalledSkill, SkillCatalogEntry, SkillCatalogSkillView,
      SkillInstallScope,
    },
  },
  gpui_shell::native::{Backend, NativeEvent},
  local_db::AgentReviewComment,
  repo_config::{self, RepoConfig},
};

pub type Values = HashMap<String, Option<String>>;

/// A saved project as the Projects tab lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRow {
  pub id: String,
  pub name: String,
  /// Its own clone folder; `""` follows the Application setting.
  pub clone_directory: String,
}

/// What the settings screen asks of the backend; faked in tests. Everything
/// but `notify` and `open_url` blocks, so it is called off the main thread.
pub trait SettingsHost: ToolsHost + AccountHost {
  fn settings(&self, keys: &[String]) -> Result<Values, String>;
  fn set_settings(&self, values: &[(String, String)]) -> Result<(), String>;
  /// The folder picker, for where Treq clones repositories.
  fn pick_clone_folder(&self) -> Option<String>;
  /// Saved projects, with their clone folders.
  fn projects(&self) -> Result<Vec<ProjectRow>, String>;
  fn set_project_clone_dir(&self, id: &str, dir: &str) -> Result<(), String>;
  fn setup_script(&self) -> Result<AppSetupScriptStatus, String>;
  fn save_setup_script(&self, script: &str, always_run: bool) -> Result<(), String>;
  /// Starts a run; the status reports it as running once this returns.
  fn run_setup_script(&self);
  /// Parses `.treq/config.yaml` and writes what it sets into the repository's
  /// settings, as `load_repo_yaml_config`.
  fn repo_config(&self, repo_path: &str) -> Result<RepoConfig, String>;
  fn repo_settings(&self, repo_path: &str, keys: &[String]) -> Result<Values, String>;
  /// As `set_repo_setting`, for each value.
  fn set_repo_settings(&self, repo_path: &str, values: &[(String, String)]) -> Result<(), String>;
  /// The skill registry, each skill with its install state (`list_skill_catalog`).
  fn skill_catalog(&self, repo_path: Option<&str>) -> Result<Vec<SkillCatalogSkillView>, String>;
  /// The registry as of its last read, if there was one, without the
  /// network: shown while `skill_catalog` reads it again.
  fn skill_catalog_cached(&self, _repo_path: Option<&str>) -> Option<Vec<SkillCatalogSkillView>> {
    None
  }
  fn installed_skills(&self, repo_path: Option<&str>) -> Result<Vec<InstalledSkill>, String>;
  fn install_skill(
    &self,
    skill_id: &str,
    scope: SkillInstallScope,
    repo_path: Option<&str>,
  ) -> Result<(), String>;
  fn uninstall_skill(&self, skill_id: &str, repo_path: Option<&str>) -> Result<(), String>;
  fn set_skill_scope(
    &self,
    skill_id: &str,
    scope: SkillInstallScope,
    repo_path: Option<&str>,
  ) -> Result<(), String>;
  /// User-owned skills in the repository and the home folder.
  fn custom_skills(&self, repo_path: Option<&str>) -> Vec<CustomSkill>;
  /// Writes a user-owned copy of an installed skill into the repository.
  fn customize_skill(&self, skill_id: &str, repo_path: &str) -> Result<CustomizedSkill, String>;
  /// Downloads a registry skill not installed yet and writes it into the
  /// repository as a user-owned copy, checked against its checksum.
  fn customize_registry_skill(
    &self,
    skill_id: &str,
    repo_path: &str,
  ) -> Result<CustomizedSkill, String>;
  /// Copies a skill from the home folder (`source`) into the repository.
  fn customize_global_skill(
    &self,
    name: &str,
    source: &str,
    repo_path: &str,
  ) -> Result<CustomizedSkill, String>;
  /// Writes the review prompt in use (`custom`, else the built-in one) and
  /// the review history where the tuning agent reads them; returns that
  /// directory (`core::review_prompt::write_snapshot`).
  fn snapshot_review_prompt(&self, repo_path: &str, custom: &str) -> Result<String, String>;
  /// The tuning agent's proposed edits still open.
  fn prompt_edits(&self, repo_path: &str) -> Result<Vec<AgentReviewComment>, String>;
  /// Applies edit `id` to `custom` (else the built-in prompt), saves the
  /// result as the repository's review prompt and returns it.
  fn apply_prompt_edit(&self, repo_path: &str, id: &str, custom: &str) -> Result<String, String>;
  /// Dismiss: removes edit `id` without applying it.
  fn delete_prompt_edit(&self, repo_path: &str, id: &str) -> Result<(), String>;
  /// The bytes at `url`, for the account's avatar.
  fn fetch_image(&self, url: &str) -> Result<Vec<u8>, String>;
  fn notify(&self, event: NativeEvent);
}

impl SettingsHost for Backend {
  fn settings(&self, keys: &[String]) -> Result<Values, String> {
    self.with_db(|db| db.get_settings_batch(keys).map_err(|e| e.to_string()))
  }

  fn set_settings(&self, values: &[(String, String)]) -> Result<(), String> {
    self.with_db(|db| {
      values
        .iter()
        .try_for_each(|(key, value)| db.set_setting(key, value))
        .map_err(|e| e.to_string())
    })
  }

  fn pick_clone_folder(&self) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    self
      .app()
      .dialog()
      .file()
      .set_title("Select clone directory")
      .blocking_pick_folder()
      .and_then(|folder| folder.into_path().ok())
      .map(|path| path.to_string_lossy().into_owned())
  }

  fn projects(&self) -> Result<Vec<ProjectRow>, String> {
    self.with_db(|db| {
      projects::list(db.conn())?
        .into_iter()
        .map(|p| {
          Ok(ProjectRow {
            clone_directory: projects::project_clone_dir(db, &p.id)?,
            id: p.id,
            name: p.name,
          })
        })
        .collect()
    })
  }

  fn set_project_clone_dir(&self, id: &str, dir: &str) -> Result<(), String> {
    self.with_db(|db| projects::set_project_clone_dir(db, id, dir))
  }

  fn setup_script(&self) -> Result<AppSetupScriptStatus, String> {
    self.with_db(app_setup_script::get_status)
  }

  fn save_setup_script(&self, script: &str, always_run: bool) -> Result<(), String> {
    self.with_db(|db| app_setup_script::save(db, script, always_run))
  }

  fn run_setup_script(&self) {
    app_setup_script::spawn_run_if_needed(app_setup_script::Trigger::Manual);
  }

  fn repo_config(&self, repo_path: &str) -> Result<RepoConfig, String> {
    let config = repo_config::parse_config(repo_path)?;
    self.with_db(|db| repo_config::sync_to_settings(db, repo_path, &config))?;
    Ok(config)
  }

  fn repo_settings(&self, repo_path: &str, keys: &[String]) -> Result<Values, String> {
    // A remote repository has no settings yet: every key reads its default.
    if self.remote_containing(repo_path).is_some() {
      return Ok(keys.iter().map(|key| (key.clone(), None)).collect());
    }
    self.with_db(|db| {
      keys
        .iter()
        .map(|key| Ok((key.clone(), db.get_repo_setting(repo_path, key)?)))
        .collect::<rusqlite::Result<Values>>()
        .map_err(|e| e.to_string())
    })
  }

  fn set_repo_settings(&self, repo_path: &str, values: &[(String, String)]) -> Result<(), String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(crate::gpui_shell::remote_repo::unsupported(
        "Changing repository settings",
      ));
    }
    self.with_db(|db| save_repo_settings(db, repo_path, values))
  }

  fn skill_catalog(&self, repo_path: Option<&str>) -> Result<Vec<SkillCatalogSkillView>, String> {
    let view = crate::gpui_shell::block_on(crate::commands::skills::catalog_view(repo_path, None))?;
    Ok(view.skills)
  }

  fn skill_catalog_cached(&self, repo_path: Option<&str>) -> Option<Vec<SkillCatalogSkillView>> {
    crate::commands::skills::cached_catalog_view(repo_path, None).map(|view| view.skills)
  }

  fn installed_skills(&self, repo_path: Option<&str>) -> Result<Vec<InstalledSkill>, String> {
    skills::list_installed_skills(repo_path)
  }

  fn install_skill(
    &self,
    skill_id: &str,
    scope: SkillInstallScope,
    repo_path: Option<&str>,
  ) -> Result<(), String> {
    crate::gpui_shell::block_on(crate::commands::skills::download_and_install(
      skill_id, scope, repo_path, None,
    ))?;
    self.with_db(skills::persist_app_index_setting)
  }

  fn uninstall_skill(&self, skill_id: &str, repo_path: Option<&str>) -> Result<(), String> {
    skills::uninstall_skill(skill_id, repo_path)?;
    self.with_db(skills::persist_app_index_setting)
  }

  fn set_skill_scope(
    &self,
    skill_id: &str,
    scope: SkillInstallScope,
    repo_path: Option<&str>,
  ) -> Result<(), String> {
    skills::set_skill_install_scope(skill_id, scope, repo_path)?;
    self.with_db(skills::persist_app_index_setting)
  }

  fn custom_skills(&self, repo_path: Option<&str>) -> Vec<CustomSkill> {
    let repo = repo_path.filter(|repo| self.remote_containing(repo).is_none());
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    skills::list_custom_skills(repo, home.as_deref())
  }

  fn customize_skill(&self, skill_id: &str, repo_path: &str) -> Result<CustomizedSkill, String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(crate::gpui_shell::remote_repo::unsupported(
        "Customizing a skill",
      ));
    }
    skills::customize_skill(skill_id, repo_path)
  }

  fn customize_registry_skill(
    &self,
    skill_id: &str,
    repo_path: &str,
  ) -> Result<CustomizedSkill, String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(crate::gpui_shell::remote_repo::unsupported(
        "Customizing a skill",
      ));
    }
    let (entry, files) =
      crate::gpui_shell::block_on(crate::commands::skills::download_verified(skill_id, None))?;
    skills::customize_skill_from_files(&entry.id, &entry.name, &files, repo_path)
  }

  fn customize_global_skill(
    &self,
    name: &str,
    source: &str,
    repo_path: &str,
  ) -> Result<CustomizedSkill, String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(crate::gpui_shell::remote_repo::unsupported(
        "Customizing a skill",
      ));
    }
    skills::customize_global_skill(name, std::path::Path::new(source), repo_path)
  }

  fn snapshot_review_prompt(&self, repo_path: &str, custom: &str) -> Result<String, String> {
    crate::core::review_prompt::write_snapshot(repo_path, Some(custom))
      .map(|dir| dir.display().to_string())
  }

  fn prompt_edits(&self, repo_path: &str) -> Result<Vec<AgentReviewComment>, String> {
    crate::core::review_prompt::suggestions(repo_path)
  }

  fn apply_prompt_edit(&self, repo_path: &str, id: &str, custom: &str) -> Result<String, String> {
    let prompt = crate::core::review_prompt::apply(repo_path, id, Some(custom))?;
    self.set_repo_settings(repo_path, &[("review_prompt".to_string(), prompt.clone())])?;
    Ok(prompt)
  }

  fn delete_prompt_edit(&self, repo_path: &str, id: &str) -> Result<(), String> {
    crate::core::agent_review::delete_comment(repo_path, id)
  }

  fn fetch_image(&self, url: &str) -> Result<Vec<u8>, String> {
    crate::gpui_shell::block_on(async {
      let response = reqwest::get(url)
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
      let bytes = response.bytes().await.map_err(|e| e.to_string())?;
      Ok(bytes.to_vec())
    })
  }

  fn notify(&self, event: NativeEvent) {
    Backend::notify(self, event);
  }
}

/// `skillMatches`: the skills the search leaves.
pub fn filter_skills<'a>(
  skills: &'a [SkillCatalogSkillView],
  query: &str,
) -> Vec<&'a SkillCatalogSkillView> {
  let query = query.trim().to_lowercase();
  skills
    .iter()
    .filter(|view| {
      let skill = &view.skill;
      let haystack = format!(
        "{} {} {} {}",
        skill.name,
        skill.description.as_deref().unwrap_or_default(),
        skill.source,
        skill.category.as_deref().unwrap_or_default()
      )
      .to_lowercase();
      query.is_empty() || haystack.contains(&query)
    })
    .collect()
}

pub fn scope_value(scope: SkillInstallScope) -> &'static str {
  match scope {
    SkillInstallScope::Application => "application",
    SkillInstallScope::Repository => "repository",
  }
}

pub fn parse_scope(value: &str) -> Option<SkillInstallScope> {
  match value {
    "application" => Some(SkillInstallScope::Application),
    "repository" => Some(SkillInstallScope::Repository),
    _ => None,
  }
}

// Matches `DEFAULT_SKILLS_CATALOG_URL`: the catalog and its pages live there.
const SKILL_REGISTRY_ORIGIN: &str = "https://treq.dev";

/// The skill's page on the treq.dev registry, or the registry itself.
pub fn skill_registry_url(route: Option<&str>) -> String {
  match route {
    Some(route) if route.starts_with("/skills/") => format!("{SKILL_REGISTRY_ORIGIN}{route}"),
    _ => format!("{SKILL_REGISTRY_ORIGIN}/skills"),
  }
}

fn format_bytes(bytes: u64) -> String {
  const KB: f64 = 1024.;
  let b = bytes as f64;
  if b < KB {
    format!("{bytes} B")
  } else if b < KB * KB {
    format!("{:.1} KB", b / KB)
  } else {
    format!("{:.1} MB", b / (KB * KB))
  }
}

/// The catalog metadata a link's install confirmation lists.
pub fn skill_details(skill: &SkillCatalogEntry) -> Vec<(String, String)> {
  let count = skill.files.len();
  let size: u64 = skill.files.iter().map(|f| f.size).sum();
  let files = format!(
    "{count} {}, {}",
    if count == 1 { "file" } else { "files" },
    format_bytes(size)
  );
  [
    ("Catalog id", Some(skill.id.clone())),
    ("Source", Some(skill.source.clone())),
    ("Category", skill.category.clone()),
    ("License", skill.license.clone()),
    ("Files", Some(files)),
  ]
  .into_iter()
  .filter_map(|(label, value)| Some((label.to_string(), value.filter(|v| !v.is_empty())?)))
  .collect()
}

pub const NOTIFY_AGENT_FINISHED: &str = "notify_agent_finished";

/// Each preview feature's title and its page on the website.
pub const PREVIEW_FEATURES: [(PreviewFeature, &str, &str); 5] = [
  (
    PreviewFeature::SkillsInstallation,
    "Skills installation",
    "/docs/how-to/installing-skills",
  ),
  (
    PreviewFeature::RemoteSsh,
    "Remote SSH",
    "/docs/how-to/remote-ssh-workspaces",
  ),
  (
    PreviewFeature::LinearIntegration,
    "Linear integration",
    "/docs/concepts/linear-integration",
  ),
  (
    PreviewFeature::Devcontainers,
    "Devcontainer environments",
    "/docs/how-to/devcontainer-environments",
  ),
  (
    PreviewFeature::CloudSandboxes,
    "Cloud sandboxes",
    "/docs/how-to/cloud-workspaces",
  ),
];

/// `MIN_ZOOM`, `MAX_ZOOM` and `ZOOM_STEP`.
pub const ZOOM: (f32, f32, f32) = (50., 200., 5.);

/// `FONT_SIZE_PRESETS`: size and label.
/// Medium matches the UI's body text (`Density::Desktop`).
pub const FONT_SIZES: [(u32, &str); 5] = [
  (10, "Extra small"),
  (12, "Small"),
  (DEFAULT_FONT_SIZE, "Medium (default)"),
  (16, "Large"),
  (18, "Extra large"),
];

pub const DEFAULT_FONT_SIZE: u32 = 13;

/// The stored terminal size snapped to a preset, so the old 14px default
/// reads as Medium.
pub fn terminal_preset(stored: Option<&str>) -> u32 {
  stored
    .and_then(|v| v.parse::<f32>().ok())
    .map_or(DEFAULT_FONT_SIZE, |v| nearest_font_size(v.round() as u32))
}

/// The terminal's unzoomed mono size: a step below its preset's sans size.
pub fn terminal_font_size(stored: Option<&str>) -> f32 {
  treq_ui::mono_px(terminal_preset(stored) as f32)
}

/// `nearestFontSizePreset`: older builds allowed any size from 8 to 32.
pub fn nearest_font_size(size: u32) -> u32 {
  FONT_SIZES
    .iter()
    .map(|(preset, _)| *preset)
    .fold(FONT_SIZES[0].0, |best, preset| {
      if preset.abs_diff(size) < best.abs_diff(size) {
        preset
      } else {
        best
      }
    })
}

/// The Application tab's values, as last loaded or edited.
#[derive(Debug, Clone, PartialEq)]
pub struct AppFields {
  pub theme: String,
  pub zoom: f32,
  /// The stored size, saved as is unless a preset is picked.
  pub font_size: u32,
  pub default_model: String,
  pub default_agent: String,
  pub conflict_marker_style: String,
  pub notify_agent_finished: bool,
  pub agent_instructions: String,
  /// Where Treq clones repositories; `""` uses the default.
  pub clone_directory: String,
  pub profiles: Vec<AgentProfile>,
  /// Each profile agent's default profile name, `""` for its own sign-in.
  pub default_profiles: Vec<(String, String)>,
  /// Every profile's modes.
  pub modes: agent_modes::Modes,
}

/// The agents that take account profiles, in `AGENTS` order.
pub fn profile_agents() -> impl Iterator<Item = &'static str> {
  crate::core::agent_launch::AGENTS
    .iter()
    .map(|(id, _)| *id)
    .filter(|id| agent_profiles::supports_profiles(id))
}

/// The keys the screen loads: the Application tab's and the preview flags.
pub fn app_keys() -> Vec<String> {
  [
    "theme",
    "ui_zoom",
    "terminal_font_size",
    "default_model",
    "default_agent",
    "conflict_marker_style",
    NOTIFY_AGENT_FINISHED,
    AGENT_INSTRUCTIONS_SETTING,
    CLONE_DIRECTORY_SETTING,
  ]
  .into_iter()
  .map(str::to_string)
  .chain([
    agent_profiles::PROFILES_SETTING.to_string(),
    agent_modes::MODES_SETTING.to_string(),
  ])
  .chain(profile_agents().map(agent_profiles::default_setting))
  .chain(PREVIEW_FEATURES.iter().map(|(f, _, _)| f.setting_key()))
  .collect()
}

fn int_in(values: &Values, key: &str, min: u32, max: u32) -> Option<u32> {
  let value = values.get(key)?.as_deref()?.trim().parse::<u32>().ok()?;
  (min..=max).contains(&value).then_some(value)
}

fn string(values: &Values, key: &str) -> Option<String> {
  values.get(key).cloned().flatten()
}

impl AppFields {
  /// With React's defaults (`settingsHydration`, `SettingsPage`).
  pub fn from_values(values: &Values) -> Self {
    let theme = string(values, "theme")
      .filter(|theme| ["light", "dark", "system"].contains(&theme.as_str()))
      .unwrap_or_else(|| "system".into());
    Self {
      theme,
      zoom: int_in(values, "ui_zoom", ZOOM.0 as u32, ZOOM.1 as u32).unwrap_or(100) as f32,
      font_size: int_in(values, "terminal_font_size", 8, 32).unwrap_or(DEFAULT_FONT_SIZE),
      default_model: string(values, "default_model").unwrap_or_default(),
      default_agent: string(values, "default_agent").unwrap_or_default(),
      conflict_marker_style: string(values, "conflict_marker_style")
        .unwrap_or_else(|| "git".into()),
      // On unless turned off, as the backend reads it.
      notify_agent_finished: string(values, NOTIFY_AGENT_FINISHED)
        .is_none_or(|value| value.trim() != "false"),
      agent_instructions: string(values, AGENT_INSTRUCTIONS_SETTING).unwrap_or_default(),
      profiles: agent_profiles::parse(string(values, agent_profiles::PROFILES_SETTING).as_deref()),
      default_profiles: profile_agents()
        .map(|agent| {
          let name = string(values, &agent_profiles::default_setting(agent));
          (agent.to_string(), name.unwrap_or_default())
        })
        .collect(),
      clone_directory: string(values, CLONE_DIRECTORY_SETTING).unwrap_or_default(),
      modes: agent_modes::parse(string(values, agent_modes::MODES_SETTING).as_deref()),
    }
  }

  /// What Save writes, in `handleSaveApplicationSettings`'s order.
  pub fn to_values(&self) -> Vec<(String, String)> {
    [
      ("default_model", self.default_model.clone()),
      ("default_agent", self.default_agent.clone()),
      ("conflict_marker_style", self.conflict_marker_style.clone()),
      (
        NOTIFY_AGENT_FINISHED,
        self.notify_agent_finished.to_string(),
      ),
      (AGENT_INSTRUCTIONS_SETTING, self.agent_instructions.clone()),
      (CLONE_DIRECTORY_SETTING, self.clone_directory.clone()),
      ("terminal_font_size", self.font_size.to_string()),
      ("ui_zoom", (self.zoom.round() as i64).to_string()),
      (
        agent_profiles::PROFILES_SETTING,
        agent_profiles::to_json(&self.profiles),
      ),
    ]
    .map(|(key, value)| (key.to_string(), value))
    .into_iter()
    .chain(
      self
        .default_profiles
        .iter()
        .map(|(agent, name)| (agent_profiles::default_setting(agent), name.clone())),
    )
    .chain([(
      agent_modes::MODES_SETTING.to_string(),
      agent_modes::to_json(&self.modes),
    )])
    .collect()
  }
}

/// Whether each preview is on, as `parsePreviewSetting`.
pub fn preview_flags(values: &Values) -> Vec<(PreviewFeature, bool)> {
  PREVIEW_FEATURES
    .iter()
    .map(|(feature, _, _)| {
      let on = match string(values, &feature.setting_key()).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => feature_preview::compile_default(*feature),
      };
      (*feature, on)
    })
    .collect()
}

/// The repository settings behind each field, in the order React saves them.
const REPO_KEYS: [&str; 11] = [
  "branch_name_pattern",
  "included_copy_files",
  CLONED_DIRS_SETTING,
  CLONE_TRACKED_FILES_SETTING,
  "default_model",
  "default_agent",
  "auto_push",
  "review_prompt",
  "review_agent",
  "auto_review_trigger",
  AGENT_INSTRUCTIONS_SETTING,
];

pub fn repo_keys() -> Vec<String> {
  REPO_KEYS.map(str::to_string).to_vec()
}

/// `normalizeAutoReviewTrigger`: `"on-push"` is the old name of `"on-pull"`.
fn auto_review_trigger(stored: Option<&str>) -> String {
  match stored {
    Some("on-push") => "on-pull",
    Some(trigger @ ("on-commit" | "on-rebase" | "on-pull")) => trigger,
    _ => "off",
  }
  .to_string()
}

impl Default for RepositoryFields {
  fn default() -> Self {
    Self::from_values(&Values::new())
  }
}

impl RepositoryFields {
  pub fn from_values(values: &Values) -> Self {
    let get = |key: &str| string(values, key).filter(|value| !value.is_empty());
    Self {
      branch_name_pattern: get("branch_name_pattern").unwrap_or_else(|| "treq/{name}".into()),
      included_files: get("included_copy_files").unwrap_or_default(),
      cloned_dirs: get(CLONED_DIRS_SETTING).unwrap_or_default(),
      clone_tracked_files: get(CLONE_TRACKED_FILES_SETTING).as_deref() == Some("true"),
      default_model: get("default_model").unwrap_or_default(),
      default_agent: get("default_agent").unwrap_or_default(),
      auto_push: get("auto_push").as_deref() == Some("true"),
      review_prompt: get("review_prompt").unwrap_or_default(),
      review_agent: get("review_agent").unwrap_or_default(),
      auto_review_trigger: auto_review_trigger(get("auto_review_trigger").as_deref()),
      agent_instructions: get(AGENT_INSTRUCTIONS_SETTING).unwrap_or_default(),
    }
  }

  pub fn to_values(&self) -> Vec<(String, String)> {
    let values = [
      self.branch_name_pattern.clone(),
      self.included_files.clone(),
      self.cloned_dirs.clone(),
      self.clone_tracked_files.to_string(),
      self.default_model.clone(),
      self.default_agent.clone(),
      self.auto_push.to_string(),
      self.review_prompt.clone(),
      self.review_agent.clone(),
      self.auto_review_trigger.clone(),
      self.agent_instructions.clone(),
    ];
    REPO_KEYS
      .iter()
      .zip(values)
      .map(|(key, value)| (key.to_string(), value))
      .collect()
  }

  /// Sets the field GPUI names `field` (as in `"autoPush"`) to `value`.
  pub fn set(&mut self, field: &str, value: &serde_json::Value) {
    let text = || value.as_str().unwrap_or_default().to_string();
    let flag = || value.as_bool().unwrap_or_default();
    match field {
      "branchNamePattern" => self.branch_name_pattern = text(),
      "includedFiles" => self.included_files = text(),
      "clonedDirs" => self.cloned_dirs = text(),
      "cloneTrackedFiles" => self.clone_tracked_files = flag(),
      "defaultModel" => self.default_model = text(),
      "defaultAgent" => self.default_agent = text(),
      "autoPush" => self.auto_push = flag(),
      "reviewPrompt" => self.review_prompt = text(),
      "reviewAgent" => self.review_agent = text(),
      "autoReviewTrigger" => self.auto_review_trigger = text(),
      "agentInstructions" => self.agent_instructions = text(),
      _ => {}
    }
  }
}

/// The fields `.treq/config.yaml` sets, which the screen disables.
pub fn managed_fields(config: &RepoConfig) -> Vec<String> {
  [
    ("branchNamePattern", config.branch_name_pattern.is_some()),
    ("includedFiles", config.included_copy_files.is_some()),
    ("clonedDirs", config.cloned_dirs.is_some()),
    ("defaultModel", config.default_model.is_some()),
    ("defaultAgent", config.default_agent.is_some()),
    ("reviewPrompt", config.review_prompt.is_some()),
    ("reviewAgent", config.review_agent.is_some()),
    ("autoReviewTrigger", config.auto_review_trigger.is_some()),
  ]
  .into_iter()
  .filter(|(_, managed)| *managed)
  .map(|(field, _)| field.to_string())
  .collect()
}

/// `RepoYamlConfigCard`'s `hasAnyValue`: whether the card shows.
pub fn sets_any_value(config: &RepoConfig) -> bool {
  config.branch_name_pattern.is_some()
    || config.default_model.is_some()
    || config.default_agent.is_some()
    || config.target_branch.is_some()
    || config
      .included_copy_files
      .as_ref()
      .is_some_and(|files| !files.is_empty())
}

/// `formatStatus` for the Run row.
pub fn setup_status_text(status: &AppSetupScriptStatus) -> String {
  if status.running {
    return "Running…".into();
  }
  let Some(ran_at) = &status.last_run_at else {
    return "Never run".into();
  };
  // `toLocaleString()` in an en-US locale.
  let ran_at = chrono::DateTime::parse_from_rfc3339(ran_at)
    .map(|at| {
      at.with_timezone(&chrono::Local)
        .format("%-m/%-d/%Y, %-I:%M:%S %p")
        .to_string()
    })
    .unwrap_or_else(|e| {
      log::debug!("Showing setup run time {ran_at:?} as stored: {e}");
      ran_at.clone()
    });
  format!(
    "Last run {ran_at} · {}",
    status.last_status.as_deref().unwrap_or("unknown")
  )
}

/// A repository's name as the Repository page titles it: its folder's.
pub fn repo_name(path: &str) -> String {
  let trimmed = path.trim_end_matches(['/', '\\']);
  trimmed
    .rsplit(['/', '\\'])
    .next()
    .filter(|name| !name.is_empty())
    .unwrap_or(trimmed)
    .to_string()
}

/// When an edited field saves itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTiming {
  /// A choice (select, switch): as soon as it is made.
  Now,
  /// Typed text: once typing pauses for [`SAVE_DEBOUNCE`].
  Debounced,
}

/// How long typing must pause before a text field saves.
pub const SAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);
/// How long the "Saved" tick stays next to a field's label.
pub const SAVED_TICK: std::time::Duration = std::time::Duration::from_millis(1500);

/// When `field` (a screen field id) saves, or `None` when it saves itself
/// (theme, zoom, previews) or isn't a setting at all.
pub fn save_timing(field: &str) -> Option<SaveTiming> {
  match field {
    f if f.starts_with("project.") => Some(SaveTiming::Debounced),
    "repo.branchNamePattern"
    | "repo.includedFiles"
    | "repo.clonedDirs"
    | "repo.reviewPrompt"
    | "repo.agentInstructions"
    | "app.setupScript"
    | "app.agentInstructions"
    | "app.cloneDirectory" => Some(SaveTiming::Debounced),
    "repo.defaultModel"
    | "repo.defaultAgent"
    | "repo.autoPush"
    | "repo.cloneTrackedFiles"
    | "repo.reviewAgent"
    | "repo.autoReviewTrigger"
    | "app.fontSize"
    | "app.defaultModel"
    | "app.defaultAgent"
    | "app.conflictMarkerStyle"
    | "app.notifyAgentFinished"
    | "app.setupScriptAlwaysRun"
    | "app.profiles"
    | "app.modes" => Some(SaveTiming::Now),
    f if f.starts_with("app.defaultProfile.") || f.starts_with("app.defaultMode.") => {
      Some(SaveTiming::Now)
    }
    _ => None,
  }
}

/// `set_repo_setting` for each value.
pub fn save_repo_settings(
  db: &crate::db::Database,
  repo_path: &str,
  values: &[(String, String)],
) -> Result<(), String> {
  for (key, value) in values {
    db.set_repo_setting(repo_path, key, value)
      .map_err(|e| e.to_string())?;
  }
  Ok(())
}

#[cfg(test)]
mod save_timing_tests {
  use super::*;

  #[test]
  fn terminal_size_snaps_to_a_preset() {
    assert_eq!(terminal_preset(None), DEFAULT_FONT_SIZE);
    assert_eq!(terminal_preset(Some("junk")), DEFAULT_FONT_SIZE);
    // The old 14px default reads as Medium.
    assert_eq!(terminal_preset(Some("14")), DEFAULT_FONT_SIZE);
    assert_eq!(terminal_preset(Some("16")), 16);
  }

  #[test]
  fn preview_features_omit_logs() {
    assert!(PREVIEW_FEATURES
      .iter()
      .all(|(_, title, _)| *title != "Logs"));
  }

  #[test]
  fn names_a_repository_by_its_folder() {
    assert_eq!(repo_name("/Users/me/code/event-bus"), "event-bus");
    assert_eq!(repo_name("/Users/me/code/event-bus/"), "event-bus");
    assert_eq!(repo_name("C:\\code\\event-bus"), "event-bus");
    assert_eq!(repo_name("/"), "");
  }

  #[test]
  fn saves_typed_fields_after_a_pause_and_choices_at_once() {
    for field in [
      "repo.branchNamePattern",
      "repo.includedFiles",
      "repo.clonedDirs",
      "repo.reviewPrompt",
      "app.setupScript",
    ] {
      assert_eq!(save_timing(field), Some(SaveTiming::Debounced), "{field}");
    }
    for field in [
      "repo.defaultModel",
      "repo.defaultAgent",
      "repo.autoPush",
      "repo.cloneTrackedFiles",
      "repo.reviewAgent",
      "repo.autoReviewTrigger",
      "app.fontSize",
      "app.defaultModel",
      "app.defaultAgent",
      "app.conflictMarkerStyle",
      "app.notifyAgentFinished",
      "app.setupScriptAlwaysRun",
    ] {
      assert_eq!(save_timing(field), Some(SaveTiming::Now), "{field}");
    }
  }

  #[test]
  fn gives_no_timing_to_fields_that_save_themselves() {
    // Theme, zoom and previews write on their own; tabs and searches don't save.
    for field in [
      "app.theme",
      "app.zoom",
      "settings.tab",
      "skills.query",
      "preview.x",
    ] {
      assert_eq!(save_timing(field), None, "{field}");
    }
  }
}
