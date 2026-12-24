//! What the workspace Code tab (`ShowWorkspace`'s Overview) reads from and
//! writes to the backend, and the rules its React components apply to it:
//! the task input's agent, branch names and mentions, the stack, and the
//! commit history column.

use crate::result_ext::ResultExt;
use std::{
  collections::{HashMap, HashSet},
  sync::LazyLock,
};

use regex::{Regex, RegexSet};

use super::{settings_data::SettingsHost, workspace_data::WorkspaceHost};
use crate::{
  core::{
    self,
    devcontainer::{self, DevcontainerStatus},
    feature_preview::{self, PreviewFeature},
    stack_order::Reorder,
    MaybeEmptyParam, WorkspaceEntry,
  },
  github_stack::{GhStack, StackCache},
  gpui_shell::{
    native::Backend,
    remote_repo::{unsupported, UNSUPPORTED},
    time,
  },
  jj::{JjLogCommit, JjLogResult},
  local_db::Workspace,
};

/// What the stack card changes on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackChange {
  /// Installs the `gh stack` extension.
  Install,
  /// Puts these pull requests, bottom first, in one stack.
  Link(Vec<u64>),
  /// Takes stack `n`'s open pull requests out of it.
  Unstack(u64),
  /// Points each branch's open pull request at its new base.
  Bases(Vec<(String, String)>),
  /// Merges all of stack `n` with the repository's default merge method.
  Merge(u64),
}

/// The agents treq launches (`lib/agents.ts`'s `AGENTS`), in picker order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Agent {
  #[default]
  Claude,
  Codex,
  Cursor,
  Copilot,
  Devin,
  Gemini,
}

impl Agent {
  pub const ALL: [Agent; 6] = [
    Agent::Claude,
    Agent::Codex,
    Agent::Cursor,
    Agent::Copilot,
    Agent::Devin,
    Agent::Gemini,
  ];

  pub fn id(self) -> &'static str {
    match self {
      Agent::Claude => "claude",
      Agent::Codex => "codex",
      Agent::Cursor => "cursor",
      Agent::Copilot => "copilot",
      Agent::Devin => "devin",
      Agent::Gemini => "gemini",
    }
  }

  pub fn label(self) -> &'static str {
    match self {
      Agent::Claude => "Claude",
      Agent::Codex => "Codex",
      Agent::Cursor => "Cursor",
      Agent::Copilot => "Copilot",
      Agent::Devin => "Devin",
      Agent::Gemini => "Gemini",
    }
  }

  /// The command-line tool that runs the agent.
  pub fn binary(self) -> &'static str {
    match self {
      Agent::Claude => "claude",
      Agent::Codex => "codex",
      Agent::Cursor => "cursor-agent",
      Agent::Copilot => "copilot",
      Agent::Devin => "devin",
      Agent::Gemini => "gemini",
    }
  }

  /// `toAgentKind`: a stored setting, dropping anything unrecognized.
  pub fn parse(value: Option<&str>) -> Option<Self> {
    Self::ALL.into_iter().find(|a| Some(a.id()) == value)
  }
}

/// The repository setting for the home view's "Run in a new workspace".
pub const NEW_WORKSPACE_SETTING: &str = "home_task_new_workspace";
/// Where new terminals and agents run (`ENVIRONMENT_SETTING`).
pub const ENVIRONMENT_SETTING: &str = "environment";

/// The files and README the Code tab lists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overview {
  pub entries: Vec<WorkspaceEntry>,
  pub readme: Option<String>,
  /// The repository is remote, which has no file tree yet.
  pub unavailable: bool,
  /// The read failed for another reason, such as a deleted checkout.
  pub error: Option<String>,
}

/// What the Code tab's file list says for a remote repository.
pub const REMOTE_FILE_TREE_REASON: &str = "Browsing the file tree is not available for remote repositories yet. Use Go to file to open a file.";

impl Overview {
  /// `ShowWorkspace`'s overview read: a remote repository's refusal shows
  /// as an empty, unavailable tree; any other failure keeps its error.
  pub fn or_unavailable(read: Result<Overview, String>) -> Overview {
    read.unwrap_or_else(|err| {
      let unavailable = err.starts_with(UNSUPPORTED);
      if !unavailable {
        log::warn!("Failed to load workspace overview: {err}");
      }
      Overview {
        error: (!unavailable).then_some(err),
        unavailable,
        ..Overview::default()
      }
    })
  }
}

/// The task input's settings for a repository.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskSettings {
  /// The repository's agent, else the app's (`fromRepo` tells which).
  pub agent: Agent,
  pub from_repo: bool,
  /// `home_task_new_workspace` (on unless "false").
  pub new_workspace: bool,
  /// The editor font size the file list uses (`terminal_font_size`).
  pub font_size: f32,
  /// `None` while the devcontainers preview is off. Its `status` is left
  /// for [`CodeHost::devcontainer_status`] to fill, a `docker ps` the
  /// settings should not wait for.
  pub environment: Option<Environment>,
  /// Each profile and profile mode the agent list offers.
  pub targets: Vec<AgentTarget>,
}

/// An account profile, or one of its modes, in the agent list.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentTarget {
  pub agent: Agent,
  /// `profile` or `profile/mode`, as a session's profile takes it.
  pub target: String,
  /// `Claude · work · deep`.
  pub label: String,
}

/// The profiles and their modes, in the order Settings lists them.
fn agent_targets(profiles: Option<&str>, modes: Option<&str>) -> Vec<AgentTarget> {
  use crate::core::{agent_modes, agent_profiles};
  let modes = agent_modes::parse(modes);
  agent_profiles::parse(profiles)
    .into_iter()
    .filter_map(|profile| {
      let agent = Agent::parse(Some(&profile.agent))?;
      let base = format!("{} · {}", agent.label(), profile.name);
      let mode_targets = agent_modes::modes_for(&modes, &profile.agent, &profile.name)
        .iter()
        .map(|mode| AgentTarget {
          agent,
          target: format!("{}/{}", profile.name, mode.name),
          label: format!("{base} · {}", mode.name),
        })
        .collect::<Vec<_>>();
      Some(
        std::iter::once(AgentTarget {
          agent,
          target: profile.name,
          label: base,
        })
        .chain(mode_targets),
      )
    })
    .flatten()
    .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
  pub devcontainer: bool,
  pub status: Option<DevcontainerStatus>,
}

/// What the Code tab asks of the backend; faked in tests. Everything but
/// `notify` blocks, so it is called off the main thread.
pub trait CodeHost: WorkspaceHost + SettingsHost {
  fn overview(&self, repo_path: &str, workspace_id: Option<i64>) -> Result<Overview, String>;
  fn commits(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    include_target: bool,
    limit: Option<usize>,
  ) -> Result<JjLogResult, String>;
  /// Every workspace's current record, for the stack panel.
  fn workspaces(&self, repo_path: &str) -> Result<Vec<Workspace>, String>;
  /// The native GitHub stack pull request `pr_number` is in, if any.
  fn github_stack(&self, repo_path: &str, pr_number: u64) -> Option<GhStack>;
  /// Whether the `gh stack` extension, which changes GitHub stacks, is installed.
  fn stack_cli_installed(&self) -> bool;
  /// Changes the repository's stacks on GitHub through `gh stack`.
  fn change_github_stack(&self, repo_path: &str, change: StackChange) -> Result<(), String>;
  /// Moves a workspace up, down or out of its stack (`core::stack_order`).
  fn reorder_workspace(
    &self,
    repo_path: &str,
    workspace_id: i64,
    how: Reorder,
  ) -> Result<(), String>;
  fn set_submodule_synced(&self, repo_path: &str, path: &str, enabled: bool) -> Result<(), String>;
  fn set_description(
    &self,
    repo_path: &str,
    workspace_id: i64,
    description: &str,
  ) -> Result<(), String>;
  fn set_title(&self, repo_path: &str, workspace_id: i64, title: &str) -> Result<(), String>;
  /// The pull request text the workspace is checked against: last copied
  /// in, else its branch's PR; `None` with neither (`core::pr_sync`).
  fn pr_sync(&self, repo_path: &str, workspace_id: i64) -> Option<crate::local_db::PrSyncRecord>;
  /// Why the workspace's last rebase was held back, or ran onto a stale
  /// target (`core::rebase_guard`).
  fn rebase_hold(
    &self,
    repo_path: &str,
    workspace_id: i64,
  ) -> Option<crate::core::rebase_guard::RebaseHold>;
  /// The workspace's branch no longer exists, as after a fetch dropped a
  /// branch deleted on the remote (`core::workspace_branch_deleted`).
  fn branch_deleted(&self, repo_path: &str, workspace_id: i64) -> bool;
  /// Copies the pull request's title and body over local edits.
  fn resync_from_pr(&self, repo_path: &str, workspace_id: i64) -> Result<(), String>;
  /// Sends the workspace's local title and description edits to its pull
  /// request.
  fn push_to_pr(&self, repo_path: &str, workspace_id: i64) -> Result<(), String>;
  /// The pull request's title and body as GitHub has them.
  fn pr_text(&self, repo_path: &str, workspace: &Workspace) -> Option<(String, String)>;
  /// Reads the workspace's pull request from GitHub again now, copying its
  /// text in where the workspace still follows it.
  fn refresh_pr(&self, repo_path: &str, workspace_id: i64);
  /// Builds the file index the first time, then searches it.
  fn search_files(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    workspace_path: &str,
    query: &str,
    limit: usize,
  ) -> Result<Vec<String>, String>;
  /// How long typing pauses before `search_files` runs: nothing for a local
  /// in-memory index, a debounce for a remote host's round trip.
  fn file_search_delay(&self, _repo_path: &str) -> std::time::Duration {
    std::time::Duration::from_millis(150)
  }
  /// Builds the file index `search_files` reads, or reads the files again
  /// when it is built: a search meanwhile uses the one it has.
  fn warm_file_index(&self, repo_path: &str, workspace_id: Option<i64>, workspace_path: &str);
  fn devcontainers_enabled(&self) -> bool;
  /// New terminals and agents in the repository run in its devcontainer.
  fn uses_devcontainer(&self, repo_path: &str) -> bool;
  fn devcontainer_status(&self, repo_path: &str) -> DevcontainerStatus;
  fn devcontainer_up(&self, repo_path: &str) -> Result<DevcontainerStatus, String>;
  fn create_session(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    name: &str,
  ) -> Result<i64, String>;
  /// The native "Attach files" dialog; `None` when cancelled.
  fn pick_files(&self) -> Option<Vec<String>>;
  /// The workspace setup script's status; `None` when it cannot be read.
  fn setup(&self, repo_path: &str, workspace_id: i64) -> Option<crate::core::SetupScriptStatus>;
  /// The Logs preview is on.
  fn logs_enabled(&self) -> bool;
  /// Runs the workspace setup script to the end.
  fn run_setup(
    &self,
    target: &crate::core::running_checks::ChecksTarget,
  ) -> Result<Vec<crate::core::checks::JobResult>, String>;
}

/// Each pull request's GitHub stack, for a minute.
static STACKS: std::sync::LazyLock<StackCache> =
  std::sync::LazyLock::new(|| StackCache::new(std::time::Duration::from_secs(60)));

impl CodeHost for Backend {
  fn overview(&self, repo_path: &str, workspace_id: Option<i64>) -> Result<Overview, String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(unsupported("Browsing the file tree"));
    }
    let (entries, readme) = core::workspace_overview(repo_path, workspace_id)?;
    Ok(Overview {
      entries,
      readme,
      unavailable: false,
      error: None,
    })
  }

  fn commits(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    include_target: bool,
    limit: Option<usize>,
  ) -> Result<JjLogResult, String> {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote.commits(workspace_id);
    }
    core::list_commits(repo_path, workspace_id, include_target, None, limit)
  }

  fn workspaces(&self, repo_path: &str) -> Result<Vec<Workspace>, String> {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote.workspaces();
    }
    // Stored records suffice for branches and targets. Statuses would wait on the commit lock.
    core::list_all_workspaces(repo_path)
  }

  fn github_stack(&self, repo_path: &str, pr_number: u64) -> Option<GhStack> {
    if self.remote_containing(repo_path).is_some() {
      return None;
    }
    STACKS.get_or(repo_path, pr_number, std::time::Instant::now(), || {
      core::github_cli::pr_stack(repo_path, pr_number)
        .inspect_err(|err| log::warn!("stack card: GitHub stack of #{pr_number}: {err}"))
        .ok()
        .flatten()
    })
  }

  fn stack_cli_installed(&self) -> bool {
    core::github_cli::stack_installed()
      .inspect_err(|err| log::warn!("stack card: gh extension list: {err}"))
      .unwrap_or(false)
  }

  fn change_github_stack(&self, repo_path: &str, change: StackChange) -> Result<(), String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(unsupported("Changing a GitHub stack"));
    }
    let changed = match change {
      StackChange::Install => core::github_cli::install_stack(),
      StackChange::Link(prs) => core::github_cli::link_stack(repo_path, &prs),
      StackChange::Unstack(n) => core::github_cli::unstack(repo_path, n),
      StackChange::Bases(bases) => core::github_cli::retarget_prs(repo_path, &bases),
      StackChange::Merge(n) => core::github_cli::merge_stack(repo_path, n),
    };
    STACKS.clear();
    changed
  }

  fn reorder_workspace(
    &self,
    repo_path: &str,
    workspace_id: i64,
    how: Reorder,
  ) -> Result<(), String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(unsupported("Reordering a stack"));
    }
    core::stack_order::reorder_workspace(repo_path, workspace_id, how).map(drop)
  }

  fn set_submodule_synced(&self, repo_path: &str, path: &str, enabled: bool) -> Result<(), String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(unsupported("Syncing a git submodule"));
    }
    core::set_submodule_synced(repo_path, path, enabled).map(|_| ())
  }

  fn set_description(
    &self,
    repo_path: &str,
    workspace_id: i64,
    description: &str,
  ) -> Result<(), String> {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote
        .update_workspace(workspace_id, None, None, Some(description))
        .map(drop);
    }
    let description = if description.is_empty() {
      MaybeEmptyParam::EmptyValue
    } else {
      MaybeEmptyParam::Some(description.to_string())
    };
    core::update_workspace(
      repo_path,
      workspace_id,
      MaybeEmptyParam::Omitted,
      description,
    )
    .map(|_| ())
  }
  fn set_title(&self, repo_path: &str, workspace_id: i64, title: &str) -> Result<(), String> {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote
        .update_workspace(workspace_id, None, Some(title), None)
        .map(drop);
    }
    core::update_workspace_with_title(
      repo_path,
      workspace_id,
      MaybeEmptyParam::Omitted,
      MaybeEmptyParam::Some(title.to_string()),
      MaybeEmptyParam::Omitted,
    )
    .map(|_| ())
  }

  fn rebase_hold(
    &self,
    repo_path: &str,
    workspace_id: i64,
  ) -> Option<crate::core::rebase_guard::RebaseHold> {
    if self.remote_containing(repo_path).is_some() {
      return None;
    }
    core::rebase_guard::hold(repo_path, workspace_id)
  }

  fn branch_deleted(&self, repo_path: &str, workspace_id: i64) -> bool {
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote.branch_deleted(workspace_id);
    }
    core::workspace_branch_deleted(repo_path, workspace_id)
  }

  fn pr_sync(&self, repo_path: &str, workspace_id: i64) -> Option<crate::local_db::PrSyncRecord> {
    if self.remote_containing(repo_path).is_some() {
      return None;
    }
    core::pr_sync::effective_workspace_pr_record_cached(repo_path, workspace_id)
  }

  fn refresh_pr(&self, repo_path: &str, workspace_id: i64) {
    if self.remote_containing(repo_path).is_none() {
      core::pr_sync::refresh_workspace_pr(repo_path, workspace_id);
    }
  }

  fn resync_from_pr(&self, repo_path: &str, workspace_id: i64) -> Result<(), String> {
    if self.remote_containing(repo_path).is_some() {
      return Err(unsupported("Syncing from the pull request"));
    }
    core::pr_sync::resync_workspace(repo_path, workspace_id)
  }

  fn push_to_pr(&self, repo_path: &str, workspace_id: i64) -> Result<(), String> {
    // A remote host doesn't sync PR text; saving there stays local.
    if self.remote_containing(repo_path).is_some() {
      return Ok(());
    }
    core::pr_sync::push_edits_to_github(repo_path, workspace_id)
  }

  fn pr_text(&self, repo_path: &str, workspace: &Workspace) -> Option<(String, String)> {
    if self.remote_containing(repo_path).is_some() {
      return None;
    }
    core::pr_sync::github_text(repo_path, workspace)
  }

  fn search_files(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    workspace_path: &str,
    query: &str,
    limit: usize,
  ) -> Result<Vec<String>, String> {
    // A remote repository searches on the host; it has no local index.
    if let Some(remote) = self.remote_containing(repo_path) {
      return remote.search_files(workspace_id, query, limit);
    }
    Ok(crate::commands::workspace::workspace_file_index(workspace_path)?.search(query, limit))
  }

  fn file_search_delay(&self, repo_path: &str) -> std::time::Duration {
    if self.remote_containing(repo_path).is_some() {
      return std::time::Duration::from_millis(150);
    }
    std::time::Duration::ZERO
  }

  fn warm_file_index(&self, repo_path: &str, _workspace_id: Option<i64>, workspace_path: &str) {
    if self.remote_containing(repo_path).is_some() {
      return;
    }
    if let Err(err) = crate::commands::workspace::refresh_workspace_file_index(workspace_path) {
      log::warn!("file index: {err}");
    }
  }

  fn devcontainers_enabled(&self) -> bool {
    self.with_db(|db| feature_preview::is_enabled(db, PreviewFeature::Devcontainers))
  }

  fn uses_devcontainer(&self, repo_path: &str) -> bool {
    self.with_db(|db| devcontainer::uses_devcontainer(db, repo_path))
  }

  fn devcontainer_status(&self, repo_path: &str) -> DevcontainerStatus {
    let config = self.with_db(|db| devcontainer::config_for(db, repo_path));
    devcontainer::status(repo_path, config.as_deref())
  }

  fn devcontainer_up(&self, repo_path: &str) -> Result<DevcontainerStatus, String> {
    let config = self.with_db(|db| devcontainer::config_for(db, repo_path));
    let claude_code = self.with_db(|db| devcontainer::installs_claude_code(db, repo_path));
    devcontainer::up(repo_path, config.as_deref(), claude_code)
  }

  fn create_session(
    &self,
    repo_path: &str,
    workspace_id: Option<i64>,
    name: &str,
  ) -> Result<i64, String> {
    let scope = self.state_scope(repo_path);
    self.with_db(|db| core::sessions::create_session(db, &scope, workspace_id, name.into()))
  }

  fn pick_files(&self) -> Option<Vec<String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let app = self.app().clone();
    // The dialog opens from the main thread; this waits off it.
    self
      .app()
      .run_on_main_thread(move || {
        use tauri_plugin_dialog::DialogExt;
        app
          .dialog()
          .file()
          .set_title("Attach files")
          .pick_files(move |files| {
            tx.send(files).ignore_closed();
          });
      })
      .ignore_closed();
    let files = rx.recv().ok()??;
    Some(
      files
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect(),
    )
  }

  fn setup(&self, repo_path: &str, workspace_id: i64) -> Option<crate::core::SetupScriptStatus> {
    core::get_setup_script_status_sync(repo_path, workspace_id).ok()
  }

  fn logs_enabled(&self) -> bool {
    true
  }

  fn run_setup(
    &self,
    target: &crate::core::running_checks::ChecksTarget,
  ) -> Result<Vec<crate::core::checks::JobResult>, String> {
    core::running_checks::run(target, &core::running_checks::CheckRun::Setup)
  }
}

/// Reads the task input's settings (`TaskInput`'s `agentSettings` and
/// `newWorkspaceSetting`, `useRepoEnvironment`). The environment's status
/// is not read: the caller asks for it next, so the agent and the other
/// settings show without waiting for `docker ps`.
pub fn task_settings(host: &dyn CodeHost, repo_path: &str) -> TaskSettings {
  let keys = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
  let repo = host
    .repo_settings(repo_path, &keys(&["default_agent", NEW_WORKSPACE_SETTING]))
    .unwrap_or_default();
  let app = host
    .settings(&keys(&[
      "default_agent",
      "terminal_font_size",
      crate::core::agent_profiles::PROFILES_SETTING,
      crate::core::agent_modes::MODES_SETTING,
    ]))
    .unwrap_or_default();
  let get =
    |values: &HashMap<String, Option<String>>, key: &str| values.get(key).cloned().flatten();
  let repo_agent = Agent::parse(get(&repo, "default_agent").as_deref());
  let environment = host.devcontainers_enabled().then(|| Environment {
    devcontainer: host.uses_devcontainer(repo_path),
    status: None,
  });
  TaskSettings {
    agent: repo_agent
      .or_else(|| Agent::parse(get(&app, "default_agent").as_deref()))
      .unwrap_or_default(),
    from_repo: repo_agent.is_some(),
    new_workspace: get(&repo, NEW_WORKSPACE_SETTING).as_deref() != Some("false"),
    font_size: super::settings_data::terminal_font_size(get(&app, "terminal_font_size").as_deref()),
    environment,
    targets: agent_targets(
      get(&app, crate::core::agent_profiles::PROFILES_SETTING).as_deref(),
      get(&app, crate::core::agent_modes::MODES_SETTING).as_deref(),
    ),
  }
}

pub use crate::core::new_workspaces::apply_branch_name_pattern;

/// `text` with the bytes from `start` to `end` replaced by `insertion`. Both
/// offsets are clamped to the text and moved back to a char boundary, so a
/// stale offset never splits a multi-byte char.
pub fn replace_range(text: &str, start: usize, end: usize, insertion: &str) -> String {
  let start = text.floor_char_boundary(start);
  let end = text.floor_char_boundary(end);
  format!(
    "{}{insertion}{}",
    text.get(..start).unwrap_or_default(),
    text.get(end.max(start)..).unwrap_or_default()
  )
}

/// The `@` being typed before `cursor` (a byte offset): its offset and the
/// query after it, if it starts the text or follows whitespace.
#[expect(
  clippy::string_slice,
  reason = "offsets come from char_indices() and a checked get(..cursor)"
)]
pub fn mention_at(text: &str, cursor: usize) -> Option<(usize, String)> {
  let before = text.get(..cursor)?;
  for (i, ch) in before.char_indices().rev() {
    if ch == '@' {
      let starts_word = before[..i]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
      return starts_word.then(|| (i, before[i + 1..].to_string()));
    }
    if ch.is_whitespace() {
      return None;
    }
  }
  None
}

/// `insertAtCursor`: `insertion` at `cursor`, after a space unless the text
/// before already ends in one. Returns the text and the new cursor.
pub fn insert_at(text: &str, cursor: usize, insertion: &str) -> (String, usize) {
  let cursor = cursor.min(text.len());
  let (before, after) = text.split_at(cursor);
  let space = if before.is_empty() || before.ends_with(char::is_whitespace) {
    ""
  } else {
    " "
  };
  let inserted = format!("{space}{insertion}");
  (
    format!("{before}{inserted}{after}"),
    before.len() + inserted.len(),
  )
}

/// `looksLikeMarkdown`: block syntax at a line start, or inline emphasis,
/// code or a link.
pub fn looks_like_markdown(text: &str) -> bool {
  #[expect(clippy::expect_used, reason = "constant patterns")]
  static PATTERNS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
      r"(?m)^#{1,6}\s",
      r"(?m)^\s*[-*+]\s",
      r"(?m)^\s*\d+\.\s",
      r"(?m)^>\s",
      r"(?m)^```",
      r"(?m)^\|.*\|\s*$",
      r"\*\*[^*\n]+\*\*",
      r"`[^`\n]+`",
      r"\[[^\]\n]+\]\([^)\s]+\)",
    ])
    .expect("markdown regexes")
  });
  PATTERNS.is_match(text)
}

/// GitHub media links on a line of their own, as `MarkdownContent` draws
/// them: an image URL shows inline, and an attachment URL (GitHub's videos)
/// shows as a card that opens it in the browser, since GPUI cannot play it.
pub fn embed_media(text: &str) -> String {
  #[expect(clippy::expect_used, reason = "constant pattern")]
  static ATTACHMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/user-attachments/assets/[0-9a-fA-F-]+$").expect("regex")
  });
  #[expect(clippy::expect_used, reason = "constant pattern")]
  static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^https?://\S+\.(png|jpe?g|gif|webp|svg)(\?\S*)?$").expect("regex")
  });
  let mut fenced = false;
  text
    .split_inclusive('\n')
    .map(|line| {
      let trimmed = line.trim();
      if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        fenced = !fenced;
      }
      if fenced {
        return line.to_string();
      }
      let end = line.get(line.trim_end().len()..).unwrap_or_default();
      if ATTACHMENT.is_match(trimmed) {
        format!("\n> ▶ **[Video attachment, open in browser]({trimmed})**\n{end}")
      } else if IMAGE.is_match(trimmed) {
        format!("![]({trimmed}){end}")
      } else {
        line.to_string()
      }
    })
    .collect()
}

/// GitHub emoji shortcodes (`:robot:`) as emoji, outside code. Unknown
/// shortcodes stay as typed.
pub fn emojify(text: &str) -> String {
  #[expect(clippy::expect_used, reason = "constant pattern")]
  static SHORTCODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r":([a-z0-9_+-]+):").expect("regex"));
  let mut fenced = false;
  text
    .split_inclusive('\n')
    .map(|line| {
      let trimmed = line.trim_start();
      if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        fenced = !fenced;
        return line.to_string();
      }
      if fenced {
        return line.to_string();
      }
      // Odd pieces between backticks are inline code.
      line
        .split('`')
        .enumerate()
        .map(|(i, piece)| {
          if i % 2 == 1 {
            return piece.to_string();
          }
          SHORTCODE
            .replace_all(piece, |c: &regex::Captures| {
              emojis::get_by_shortcode(&c[1])
                .map_or_else(|| c[0].to_string(), |e| e.as_str().to_string())
            })
            .into_owned()
        })
        .collect::<Vec<_>>()
        .join("`")
    })
    .collect()
}

/// `getWorkspaceDisplayTitle`.
pub fn display_title(workspace: &Workspace) -> String {
  if !workspace.title.is_empty() {
    return workspace.title.clone();
  }
  metadata_field(workspace, "title").unwrap_or_else(|| workspace.branch_name.clone())
}

fn metadata_field(workspace: &Workspace, key: &str) -> Option<String> {
  workspace
    .metadata
    .as_deref()
    .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
    .and_then(|m| m[key].as_str().map(str::to_string))
    .filter(|v| !v.is_empty())
}

/// `workspaceDescription`: the description, else the metadata's.
pub fn description(workspace: &Workspace) -> Option<String> {
  workspace
    .description
    .clone()
    .filter(|d| !d.is_empty())
    .or_else(|| metadata_field(workspace, "description"))
}

/// `getWorkspaceStack` over workspaces not on `default_branch`: the chain
/// through `current_id`, tip first, flagged where current. `None` when the
/// workspace stands alone.
pub fn workspace_stack(
  workspaces: &[Workspace],
  current_id: i64,
  default_branch: &str,
) -> Option<Vec<(Workspace, bool)>> {
  let workspaces: Vec<&Workspace> = workspaces
    .iter()
    .filter(|w| w.branch_name != default_branch)
    .collect();
  let current = *workspaces.iter().find(|w| w.id == current_id)?;

  let mut children: HashMap<&str, Vec<&Workspace>> = HashMap::new();
  for ws in &workspaces {
    if let Some(target) = ws.target_branch.as_deref() {
      children.entry(target).or_default().push(ws);
    }
  }
  let mut descendants = Vec::new();
  let mut stack = vec![current.branch_name.as_str()];
  let mut visited: HashSet<&str> = HashSet::from([current.branch_name.as_str()]);
  while let Some(branch) = stack.pop() {
    for child in children.get(branch).into_iter().flatten() {
      if visited.insert(child.branch_name.as_str()) {
        descendants.push(*child);
        stack.push(child.branch_name.as_str());
      }
    }
  }

  let by_branch: HashMap<&str, &Workspace> = workspaces
    .iter()
    .map(|w| (w.branch_name.as_str(), *w))
    .collect();
  let mut ancestors = Vec::new();
  let mut visited: HashSet<&str> = HashSet::from([current.branch_name.as_str()]);
  let mut branch = current.branch_name.as_str();
  while let Some(parent) = by_branch
    .get(branch)
    .and_then(|ws| ws.target_branch.as_deref())
    .and_then(|target| by_branch.get(target))
  {
    if !visited.insert(parent.branch_name.as_str()) {
      break;
    }
    ancestors.push(*parent);
    branch = parent.branch_name.as_str();
  }
  if descendants.is_empty() && ancestors.is_empty() {
    return None;
  }
  Some(
    ancestors
      .into_iter()
      .rev()
      .chain(std::iter::once(current))
      .chain(descendants)
      .rev()
      .map(|w| (w.clone(), w.id == current_id))
      .collect(),
  )
}

/// `sumWorkspaceDiffStats` over a workspace's own commits.
pub fn diff_stats(commits: &[JjLogCommit]) -> (u32, u32) {
  commits
    .iter()
    .filter(|c| !c.on_target_only)
    .fold((0, 0), |(i, d), c| (i + c.insertions, d + c.deletions))
}

/// `LinearCommitHistory`'s split of a log: the workspace's own commits
/// (without the working copy, or the empty commit on top of it) and the
/// target branch's.
pub fn history_commits(log: &JjLogResult) -> (Vec<&JjLogCommit>, Vec<&JjLogCommit>) {
  let (target, own): (Vec<_>, Vec<_>) = log.commits.iter().partition(|c| c.on_target_only);
  let own: Vec<_> = own.into_iter().filter(|c| !c.is_working_copy).collect();
  let own = match own.as_slice() {
    [first, second, ..]
      if first.description == "(no description)"
        && first.bookmarks.is_empty()
        && !first.is_immutable
        && first.parent_ids.contains(&second.commit_id) =>
    {
      own[1..].to_vec()
    }
    _ => own,
  };
  (own, target)
}

/// `groupCommitsByDay`: runs of commits on the same local day, labelled.
/// Takes the commits or references to them, and keeps what it is given.
pub fn group_by_day<C: std::borrow::Borrow<JjLogCommit>>(
  commits: impl IntoIterator<Item = C>,
) -> Vec<(String, Vec<C>)> {
  let mut groups: Vec<(Option<chrono::NaiveDate>, String, Vec<C>)> = Vec::new();
  for commit in commits {
    let timestamp = &commit.borrow().timestamp;
    let day = time::day(timestamp);
    match groups.last_mut() {
      Some((last, _, list)) if *last == day => list.push(commit),
      _ => groups.push((day, time::day_label(timestamp), vec![commit])),
    }
  }
  groups
    .into_iter()
    .map(|(_, label, list)| (label, list))
    .collect()
}

/// `getCommitHeadline`.
pub fn headline(commit: &JjLogCommit, tentative: bool) -> String {
  let first = commit.description.lines().next().unwrap_or("").trim();
  if !first.is_empty() && first != "(no description)" {
    first.to_string()
  } else if tentative {
    "Working copy".into()
  } else {
    "Untitled commit".into()
  }
}

/// `conflictCount`: unique, trimmed conflicted paths.
pub fn conflict_count(paths: &[String]) -> usize {
  paths
    .iter()
    .map(|p| p.trim())
    .filter(|p| !p.is_empty())
    .collect::<HashSet<_>>()
    .len()
}

/// What the Code tab's alerts are read from.
pub struct AlertState<'a> {
  pub conflicted_files: &'a [String],
  pub rebase_hold: Option<&'a core::rebase_guard::RebaseHold>,
  pub setup: Option<&'a core::SetupScriptStatus>,
  /// A workspace, not the home repository: only a workspace has a setup run.
  pub in_workspace: bool,
  /// A re-run of the setup script is in flight.
  pub setup_rerunning: bool,
  /// The workspace's branch, when it was deleted on the remote.
  pub branch_deleted: Option<&'a str>,
}

/// One alert the Code tab's status button gathers.
#[derive(Debug, Clone, PartialEq)]
pub enum CodeAlert {
  Conflicts {
    count: usize,
  },
  BranchDeleted {
    branch: String,
  },
  Rebase(core::rebase_guard::RebaseHold),
  Setup {
    status: String,
    running: bool,
    run_id: Option<i64>,
  },
}

impl CodeAlert {
  pub fn severity(&self) -> crate::gpui_shell::ui::Severity {
    use crate::gpui_shell::ui::Severity;
    use core::rebase_guard::RebaseHold;
    match self {
      CodeAlert::Conflicts { .. } => Severity::Danger,
      CodeAlert::BranchDeleted { .. } => Severity::Warning,
      CodeAlert::Rebase(RebaseHold::StaleTarget { .. }) => Severity::Info,
      CodeAlert::Rebase(_) => Severity::Warning,
      CodeAlert::Setup {
        status, running, ..
      } if !running && status == "failed" => Severity::Danger,
      CodeAlert::Setup { .. } => Severity::Info,
    }
  }
}

/// The Code tab's alerts, in the order they show.
pub fn code_alerts(state: &AlertState) -> Vec<CodeAlert> {
  let mut alerts = Vec::new();
  let count = conflict_count(state.conflicted_files);
  if count > 0 {
    alerts.push(CodeAlert::Conflicts { count });
  }
  if let Some(branch) = state.branch_deleted {
    alerts.push(CodeAlert::BranchDeleted {
      branch: branch.to_string(),
    });
  }
  if let Some(hold) = state.rebase_hold {
    alerts.push(CodeAlert::Rebase(hold.clone()));
  }
  if let Some(setup) = state.setup.filter(|s| s.configured && state.in_workspace) {
    alerts.push(CodeAlert::Setup {
      status: setup.status.clone(),
      running: state.setup_rerunning || matches!(setup.status.as_str(), "pending" | "running"),
      run_id: setup.run_id,
    });
  }
  alerts
}

/// How many alerts of each severity there are, most serious first, leaving
/// out the severities with none.
pub fn severity_counts(alerts: &[CodeAlert]) -> Vec<(crate::gpui_shell::ui::Severity, usize)> {
  use crate::gpui_shell::ui::Severity;
  [Severity::Danger, Severity::Warning, Severity::Info]
    .into_iter()
    .map(|level| {
      (
        level,
        alerts.iter().filter(|a| a.severity() == level).count(),
      )
    })
    .filter(|(_, n)| *n > 0)
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::core::{rebase_guard::RebaseHold, SetupScriptStatus};
  use crate::gpui_shell::ui::Severity;

  fn setup(status: &str) -> SetupScriptStatus {
    SetupScriptStatus {
      configured: true,
      status: status.into(),
      run_id: Some(3),
    }
  }

  fn alerts_state<'a>(
    conflicted: &'a [String],
    hold: Option<&'a RebaseHold>,
    setup: Option<&'a SetupScriptStatus>,
  ) -> AlertState<'a> {
    AlertState {
      conflicted_files: conflicted,
      rebase_hold: hold,
      setup,
      in_workspace: true,
      setup_rerunning: false,
      branch_deleted: None,
    }
  }

  #[test]
  fn code_alerts_puts_a_deleted_branch_after_conflicts() {
    let files = vec!["a.rs".to_string()];
    let hold = RebaseHold::StaleTarget {
      error: "offline".into(),
    };
    let mut state = alerts_state(&files, Some(&hold), None);
    state.branch_deleted = Some("feat/x");
    let alerts = code_alerts(&state);
    assert_eq!(
      alerts,
      vec![
        CodeAlert::Conflicts { count: 1 },
        CodeAlert::BranchDeleted {
          branch: "feat/x".into()
        },
        CodeAlert::Rebase(hold.clone()),
      ]
    );
    assert_eq!(
      alerts[1].severity(),
      crate::gpui_shell::ui::Severity::Warning
    );
  }

  #[test]
  fn code_alerts_is_empty_for_a_clean_workspace() {
    assert!(code_alerts(&alerts_state(&[], None, None)).is_empty());
  }

  #[test]
  fn code_alerts_lists_conflicts_rebase_and_setup_in_order() {
    let files = vec!["a.rs".to_string(), "b.rs".to_string()];
    let hold = RebaseHold::StaleTarget {
      error: "offline".into(),
    };
    let failed = setup("failed");
    let alerts = code_alerts(&alerts_state(&files, Some(&hold), Some(&failed)));
    assert_eq!(
      alerts,
      vec![
        CodeAlert::Conflicts { count: 2 },
        CodeAlert::Rebase(hold),
        CodeAlert::Setup {
          status: "failed".into(),
          running: false,
          run_id: Some(3),
        },
      ]
    );
    let levels: Vec<Severity> = alerts.iter().map(CodeAlert::severity).collect();
    assert_eq!(levels, [Severity::Danger, Severity::Info, Severity::Danger]);
  }

  #[test]
  fn code_alerts_skips_an_unconfigured_setup_script_and_the_home_repo() {
    let unconfigured = SetupScriptStatus {
      configured: false,
      ..setup("passed")
    };
    assert!(code_alerts(&alerts_state(&[], None, Some(&unconfigured))).is_empty());
    let passed = setup("passed");
    let home = AlertState {
      in_workspace: false,
      ..alerts_state(&[], None, Some(&passed))
    };
    assert!(code_alerts(&home).is_empty());
  }

  #[test]
  fn code_alerts_marks_a_rerunning_setup_script_running() {
    let passed = setup("passed");
    let state = AlertState {
      setup_rerunning: true,
      ..alerts_state(&[], None, Some(&passed))
    };
    assert_eq!(
      code_alerts(&state),
      vec![CodeAlert::Setup {
        status: "passed".into(),
        running: true,
        run_id: Some(3),
      }]
    );
  }

  #[test]
  fn severity_counts_lists_each_present_severity_most_serious_first() {
    let alerts = vec![
      CodeAlert::Rebase(RebaseHold::StaleTarget { error: "x".into() }),
      CodeAlert::Conflicts { count: 1 },
      CodeAlert::Rebase(RebaseHold::StaleTarget { error: "y".into() }),
    ];
    assert_eq!(
      severity_counts(&alerts),
      vec![(Severity::Danger, 1), (Severity::Info, 2)]
    );
    assert!(severity_counts(&[]).is_empty());
  }

  fn workspace(id: i64, branch: &str, target: Option<&str>) -> Workspace {
    Workspace {
      id,
      repo_path: "/repo".into(),
      workspace_name: branch.into(),
      workspace_path: branch.into(),
      branch_name: branch.into(),
      created_at: "2026-10-19T10:00:00Z".into(),
      refreshed_at: None,
      metadata: None,
      target_branch: target.map(str::to_string),
      title: String::new(),
      description: None,
      moved_files: None,
      not_on_remote: false,
      sparse_patterns: None,
      archived: false,
    }
  }

  fn commit(id: &str, description: &str) -> JjLogCommit {
    JjLogCommit {
      commit_id: id.into(),
      short_id: id.into(),
      change_id: format!("c{id}"),
      description: description.into(),
      author_name: "Zn".into(),
      timestamp: "2026-10-19T10:00:00Z".into(),
      parent_ids: vec![],
      is_working_copy: false,
      workspace_label: None,
      bookmarks: vec![],
      is_immutable: false,
      insertions: 1,
      deletions: 2,
      on_target_only: false,
      has_conflicts: false,
    }
  }

  #[test]
  fn branch_patterns_drop_trailing_single_letters() {
    assert_eq!(
      apply_branch_name_pattern("{name}", "feat thing r"),
      "feat-thing"
    );
    assert_eq!(
      apply_branch_name_pattern("me/{name}/", "Add API"),
      "me/add-api"
    );
    assert_eq!(apply_branch_name_pattern("{name}", "!!!"), "unnamed");
  }

  #[test]
  fn branch_patterns_keep_a_one_letter_name() {
    assert_eq!(apply_branch_name_pattern("treq/{name}", "a"), "treq/a");
    assert_eq!(apply_branch_name_pattern("{name}-wip", "a"), "a-wip");
  }

  #[test]
  fn mentions_start_a_word() {
    assert_eq!(mention_at("@src", 4), Some((0, "src".into())));
    assert_eq!(mention_at("look at @ma", 11), Some((8, "ma".into())));
    assert_eq!(mention_at("a@b", 3), None);
    assert_eq!(mention_at("@a b", 4), None);
    assert_eq!(mention_at("@", 1), Some((0, String::new())));
  }

  #[test]
  fn replace_range_never_splits_a_char() {
    assert_eq!(
      replace_range("look @ma now", 5, 8, "@main.rs "),
      "look @main.rs  now"
    );
    // Offsets inside a multi-byte char used to panic the slice.
    assert_eq!(replace_range("你好@ma", 1, 100, "@x "), "@x ");
    assert_eq!(replace_range("😀@ma", 4, 7, "@x "), "😀@x ");
    assert_eq!(replace_range("😀@ma", 1, 6, "@x "), "@x a");
    assert_eq!(replace_range("é", 1, 0, "@"), "@é");
  }

  #[test]
  fn inserts_after_a_space() {
    assert_eq!(insert_at("fix", 3, "@a.rs "), ("fix @a.rs ".into(), 10));
    assert_eq!(insert_at("fix ", 4, "@a.rs "), ("fix @a.rs ".into(), 10));
    assert_eq!(insert_at("", 0, "x"), ("x".into(), 1));
  }

  #[test]
  fn embeds_bare_media_links() {
    let video = "https://github.com/user-attachments/assets/0f1e2d3c-aaaa-bbbb-cccc-123456789abc";
    assert_eq!(
      embed_media(&format!("Demo:\n{video}\nend")),
      format!("Demo:\n\n> ▶ **[Video attachment, open in browser]({video})**\n\nend")
    );
    assert_eq!(
      embed_media("https://example.com/shot.png\n"),
      "![](https://example.com/shot.png)\n"
    );
    // Inline links, code and other URLs stay as typed.
    let kept = format!("see {video}\n```\n{video}\n```\nhttps://example.com/page\n");
    assert_eq!(embed_media(&kept), kept);
  }

  #[test]
  fn emojifies_shortcodes_outside_code() {
    assert_eq!(emojify(":robot: done :+1:"), "🤖 done 👍");
    assert_eq!(
      emojify(":not_an_emoji: 10:30:00"),
      ":not_an_emoji: 10:30:00"
    );
    assert_eq!(emojify("`:robot:` :robot:"), "`:robot:` 🤖");
    assert_eq!(
      emojify("```\n:robot:\n```\n:robot:"),
      "```\n:robot:\n```\n🤖"
    );
  }

  #[test]
  fn detects_markdown() {
    assert!(looks_like_markdown("# Title"));
    assert!(looks_like_markdown("text with `code`"));
    assert!(looks_like_markdown("- item"));
    assert!(!looks_like_markdown("Plain words, nothing else."));
  }

  #[test]
  fn stacks_run_tip_first_without_the_default_branch() {
    let all = vec![
      workspace(1, "main", None),
      workspace(2, "a", Some("main")),
      workspace(3, "b", Some("a")),
      workspace(4, "c", Some("b")),
      workspace(5, "alone", Some("main")),
    ];
    let stack = workspace_stack(&all, 3, "main").expect("stack");
    let ids: Vec<_> = stack.iter().map(|(w, current)| (w.id, *current)).collect();
    assert_eq!(ids, vec![(4, false), (3, true), (2, false)]);
    assert!(workspace_stack(&all, 5, "main").is_none());
  }

  #[test]
  fn history_drops_the_working_copy_and_its_empty_parent() {
    let mut wc = commit("w", "");
    wc.is_working_copy = true;
    let mut empty = commit("e", "(no description)");
    empty.parent_ids = vec!["r".into()];
    let real = commit("r", "Real work");
    let mut target = commit("t", "On main");
    target.on_target_only = true;
    let log = JjLogResult {
      commits: vec![wc, empty, real, target],
      tentative_working_copy: None,
      target_branch: "main".into(),
      workspace_branch: "feat".into(),
      target_branch_commits: vec![],
      merge_base_id: None,
    };
    let (own, target) = history_commits(&log);
    assert_eq!(
      own.iter().map(|c| c.commit_id.as_str()).collect::<Vec<_>>(),
      ["r"]
    );
    assert_eq!(target.len(), 1);
    assert_eq!(diff_stats(&log.commits), (3, 6));
  }

  #[test]
  fn headlines_fall_back_by_kind() {
    assert_eq!(headline(&commit("a", "Fix\n\nbody"), false), "Fix");
    assert_eq!(
      headline(&commit("a", "(no description)"), true),
      "Working copy"
    );
    assert_eq!(headline(&commit("a", ""), false), "Untitled commit");
  }

  #[test]
  fn counts_unique_conflicts() {
    let paths = vec!["a ".into(), "a".into(), "".into(), "b".into()];
    assert_eq!(conflict_count(&paths), 2);
  }

  #[test]
  fn descriptions_fall_back_to_metadata() {
    let mut ws = workspace(1, "a", None);
    ws.metadata = Some(r#"{"description":"From metadata","title":"Meta"}"#.into());
    assert_eq!(description(&ws).as_deref(), Some("From metadata"));
    assert_eq!(display_title(&ws), "Meta");
    ws.description = Some("Own".into());
    assert_eq!(description(&ws).as_deref(), Some("Own"));
  }
}
