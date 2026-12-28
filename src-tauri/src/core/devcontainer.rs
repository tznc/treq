//! Devcontainer environments: run a repository's terminals and agent sessions
//! inside the container its devcontainer config describes. A repository without
//! one falls back to the file its project names, then the one the application
//! names; Treq stores only their paths.
//!
//! Treq treats the container like a remote host that shares the local
//! filesystem. It starts the container with the Dev Containers CLI and
//! bind-mounts the repository (which holds `.treq/workspaces`) and the system
//! temp directory (which holds agent prompt files) at their host paths, so
//! every path Treq computes on the host is valid inside the container. A PTY
//! then runs `devcontainer exec` instead of a local shell.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};

use serde::Serialize;

use super::{projects, remote::expand_home};
use crate::{db::Database, lock_ext::LockExt};

/// Repo setting that selects where new terminals and agent sessions run.
pub const ENVIRONMENT_SETTING: &str = "environment";
pub const ENVIRONMENT_LOCAL: &str = "local";
pub const ENVIRONMENT_DEVCONTAINER: &str = "devcontainer";

/// Label that marks a container as the one Treq started for a repository.
/// It keeps Treq's container (with its extra mounts) apart from one an editor
/// started for the same folder.
const ID_LABEL_KEY: &str = "treq.repo";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevcontainerStatus {
  /// The repository has a devcontainer config, its own or a fallback, and
  /// the file is there.
  pub configured: bool,
  /// Path of the config in use, there or not.
  pub config_path: Option<String>,
  /// The Dev Containers CLI (`devcontainer`) is on PATH.
  pub cli_available: bool,
  /// Treq's container for this repository is running.
  pub running: bool,
}

/// App setting: the path of the devcontainer.json for repositories that have
/// none of their own or from a project.
pub const CONFIG_PATH_SETTING: &str = "devcontainer_config_path";

/// The setting with the path of project `id`'s devcontainer.json. It stays on
/// this computer: a team's members keep their files in different places.
pub fn project_config_key(id: &str) -> String {
  format!("{CONFIG_PATH_SETTING}:{id}")
}

/// The path stored under `key`, as typed; empty when there is none.
pub fn config_path(db: &Database, key: &str) -> String {
  db.get_setting(key)
    .unwrap_or_else(|e| {
      log::warn!("could not read {key}: {e}");
      None
    })
    .unwrap_or_default()
}

fn expand(path: &str) -> PathBuf {
  expand_home(path, std::env::var("HOME").ok().as_deref()).into()
}

/// Stores `path` under `key`; a blank one clears it.
pub fn set_config_path(db: &Database, key: &str, path: &str) -> Result<(), String> {
  let path = path.trim();
  if !path.is_empty() {
    let file = expand(path);
    if !file.is_absolute() {
      return Err("Enter a full path, or one that starts with ~/".into());
    }
    // The Dev Containers CLI opens no other name.
    if !["devcontainer.json", ".devcontainer.json"]
      .iter()
      .any(|name| file.file_name() == Some(name.as_ref()))
    {
      return Err("The file must be named devcontainer.json or .devcontainer.json".into());
    }
    if !file.is_file() {
      return Err(format!("{} does not exist", file.display()));
    }
  }
  db.set_setting(key, path).map_err(|e| e.to_string())
}

/// Where the Dev Containers CLI looks for a repository's own config.
fn own_configs(repo_path: &str) -> [PathBuf; 2] {
  [".devcontainer/devcontainer.json", ".devcontainer.json"]
    .map(|relative| Path::new(repo_path).join(relative))
}

/// The devcontainer config `repo_path` uses: its own, else its project's
/// (the last opened that has one), else the application's. Only a repository
/// on this machine falls back. A path that was set may be gone.
pub fn config_for(db: &Database, repo_path: &str) -> Option<PathBuf> {
  let own = own_configs(repo_path).into_iter().find(|p| p.is_file());
  if own.is_some() || !Path::new(repo_path).is_dir() {
    return own;
  }
  projects::projects_with_repo(db.conn(), repo_path)
    .unwrap_or_default()
    .iter()
    .map(|project| project_config_key(&project.id))
    .chain([CONFIG_PATH_SETTING.to_string()])
    .map(|key| config_path(db, &key))
    .find(|path| !path.is_empty())
    .map(|path| expand(&path))
}

/// Whether `repo_path`'s terminals and agents run in its devcontainer: as
/// picked, else when its config is one the user set for the project or the
/// application. A repository's own config can run commands on this machine,
/// so it is only used once picked.
pub fn uses_devcontainer(db: &Database, repo_path: &str) -> bool {
  match db.get_repo_setting(repo_path, ENVIRONMENT_SETTING) {
    Ok(Some(environment)) => environment == ENVIRONMENT_DEVCONTAINER,
    Ok(None) => {
      config_for(db, repo_path).is_some_and(|config| !own_configs(repo_path).contains(&config))
    }
    Err(e) => {
      log::warn!("could not read the environment of {repo_path}: {e}");
      false
    }
  }
}

/// Whether Treq installs Claude Code in `repo_path`'s container.
pub fn installs_claude_code(db: &Database, repo_path: &str) -> bool {
  db.get_repo_setting(repo_path, CLAUDE_CODE_SETTING)
    .ok()
    .flatten()
    .is_none_or(|value| value != "false")
}

/// Arguments naming a config the Dev Containers CLI would not find by itself.
/// `exec` needs them as much as `up`.
fn config_args(repo_path: &str, config: Option<&Path>) -> Vec<String> {
  config
    .filter(|path| !own_configs(repo_path).iter().any(|own| own == path))
    .map(|path| vec!["--config".into(), path.to_string_lossy().into_owned()])
    .unwrap_or_default()
}

/// The repository a working directory belongs to: the parent of
/// `.treq/workspaces/<name>` for a workspace, else the directory itself.
pub fn repo_root_for(working_dir: &Path) -> PathBuf {
  for ancestor in working_dir.ancestors() {
    if ancestor
      .file_name()
      .is_some_and(|name| name == "workspaces")
      && ancestor
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == ".treq")
    {
      if let Some(repo) = ancestor.parent().and_then(Path::parent) {
        return repo.to_path_buf();
      }
    }
  }
  working_dir.to_path_buf()
}

fn id_label(repo_path: &str) -> String {
  format!("{ID_LABEL_KEY}={repo_path}")
}

fn bind_mount(path: &str) -> String {
  format!("type=bind,source={path},target={path}")
}

fn temp_dir_string() -> String {
  let temp = std::env::temp_dir();
  let temp = std::fs::canonicalize(&temp).unwrap_or(temp);
  temp.to_string_lossy().trim_end_matches('/').to_string()
}

/// Repo setting that turns off installing Claude Code in the container.
pub const CLAUDE_CODE_SETTING: &str = "devcontainer_claude_code";

const NODE_FEATURE: &str = "ghcr.io/devcontainers/features/node:1";
const CLAUDE_CODE_FEATURE: &str = "ghcr.io/anthropics/devcontainer-features/claude-code:1";

/// Volume that keeps Claude Code's sign-in and settings across container
/// rebuilds and across every repository's container.
const CLAUDE_CONFIG_VOLUME: &str = "treq-claude-config";
pub const CLAUDE_CONFIG_DIR: &str = "/treq/claude-config";

/// Volume holding every agent account profile's config directory, shared by
/// every repository's container like the Claude Code config volume.
const AGENT_PROFILES_VOLUME: &str = "treq-agent-profiles";
pub const AGENT_PROFILES_DIR: &str = "/treq/agent-profiles";

/// Where agent profiles' config directories live for an agent: in the
/// profiles volume inside a container, else under the app data directory.
pub fn agent_profiles_base(in_container: bool, app_data_dir: Option<PathBuf>) -> Option<PathBuf> {
  if in_container {
    Path::new(AGENT_PROFILES_DIR)
      .parent()
      .map(Path::to_path_buf)
  } else {
    app_data_dir
  }
}

/// `docker exec` arguments that create the volumes' directories and give
/// them to the container's remote user.
fn volume_owner_args(container_id: &str, remote_user: &str, claude_code: bool) -> Vec<String> {
  use crate::core::remote::shell_quote;
  let dirs: Vec<String> = std::iter::once(AGENT_PROFILES_DIR)
    .chain(claude_code.then_some(CLAUDE_CONFIG_DIR))
    .map(shell_quote)
    .collect();
  let dirs = dirs.join(" ");
  let script = format!(
    "mkdir -p {dirs} && chown -R {} {dirs}",
    shell_quote(remote_user)
  );
  ["exec", "-u", "root", container_id, "sh", "-c", &script]
    .map(str::to_string)
    .to_vec()
}

/// Features Treq adds to the repository's own so agents can run: Claude Code,
/// plus Node (which the Claude Code feature needs) unless the config has it.
/// Features the config already names are left to the config.
pub fn additional_features(config_json: &str) -> Option<String> {
  // Sorted, so the argument is stable whether or not serde_json's `preserve_order` is on (GPUI).
  let mut features = std::collections::BTreeMap::<String, serde_json::Value>::new();
  if !config_json.contains("anthropics/devcontainer-features/claude-code") {
    if !config_json.contains("devcontainers/features/node") {
      features.insert(NODE_FEATURE.into(), serde_json::json!({}));
    }
    features.insert(CLAUDE_CODE_FEATURE.into(), serde_json::json!({}));
  }
  (!features.is_empty()).then(|| serde_json::json!(features).to_string())
}

/// Arguments for `devcontainer up` that start (or reuse) Treq's container.
/// `claude_code` carries the config text when Claude Code should be set up.
pub fn up_args(
  repo_path: &str,
  temp_dir: &str,
  config: Option<&Path>,
  claude_code: Option<&str>,
) -> Vec<String> {
  let mut args: Vec<String> = vec![
    "up".into(),
    "--workspace-folder".into(),
    repo_path.into(),
    "--id-label".into(),
    id_label(repo_path),
    "--mount".into(),
    bind_mount(repo_path),
    "--mount".into(),
    bind_mount(temp_dir),
    "--mount".into(),
    format!("type=volume,source={AGENT_PROFILES_VOLUME},target={AGENT_PROFILES_DIR}"),
  ];
  args.extend(config_args(repo_path, config));
  if let Some(config_json) = claude_code {
    args.push("--mount".into());
    args.push(format!(
      "type=volume,source={CLAUDE_CONFIG_VOLUME},target={CLAUDE_CONFIG_DIR}"
    ));
    if let Some(features) = additional_features(config_json) {
      args.push("--additional-features".into());
      args.push(features);
    }
  }
  args
}

/// Program and arguments for a PTY that opens a login shell inside Treq's
/// container, in `working_dir` (a host path, mounted at the same path).
pub fn exec_shell_command(
  repo_path: &str,
  working_dir: &str,
  pty_session_id: &str,
  config: Option<&Path>,
) -> (String, Vec<String>) {
  let script = format!(
    "export TERM=xterm-256color TREQ_PTY_SESSION_ID={}; cd {} && exec \"${{SHELL:-/bin/sh}}\" -l",
    crate::core::remote::shell_quote(pty_session_id),
    crate::core::remote::shell_quote(working_dir),
  );
  let mut args: Vec<String> = vec![
    "exec".into(),
    "--workspace-folder".into(),
    repo_path.into(),
    "--id-label".into(),
    id_label(repo_path),
  ];
  args.extend(config_args(repo_path, config));
  args.extend([
    "--remote-env".into(),
    format!("CLAUDE_CONFIG_DIR={CLAUDE_CONFIG_DIR}"),
    "sh".into(),
    "-c".into(),
    script,
  ]);
  ("devcontainer".into(), args)
}

fn cli_available() -> bool {
  crate::binary_paths::detect_binary("devcontainer").is_some()
}

fn is_running(repo_path: &str) -> bool {
  Command::new("docker")
    .args(["ps", "-q", "--filter"])
    .arg(format!("label={}", id_label(repo_path)))
    .env("PATH", crate::binary_paths::get_extended_path())
    .output()
    .ok()
    .filter(|output| output.status.success())
    .is_some_and(|output| !output.stdout.trim_ascii().is_empty())
}

/// The state of `repo_path`'s container; `config` is what [`config_for`] found.
pub fn status(repo_path: &str, config: Option<&Path>) -> DevcontainerStatus {
  let cli = cli_available();
  let configured = config.is_some_and(Path::is_file);
  DevcontainerStatus {
    configured,
    config_path: config.map(|path| path.to_string_lossy().into_owned()),
    cli_available: cli,
    running: configured && is_running(repo_path),
  }
}

/// Held while `repo_path`'s container starts, so two terminals opened
/// together start one container.
fn start_lock(repo_path: &str) -> Arc<Mutex<()>> {
  static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Mutex::default);
  LOCKS
    .lock_or_recover()
    .entry(repo_path.to_string())
    .or_default()
    .clone()
}

/// Starts `repo_path`'s container unless it runs: a terminal cannot open in
/// a stopped one. Blocks like [`up`].
pub fn ensure_running(
  repo_path: &str,
  config: Option<&Path>,
  claude_code: bool,
) -> Result<(), String> {
  let lock = start_lock(repo_path);
  let _starting = lock.lock_or_recover();
  if is_running(repo_path) {
    return Ok(());
  }
  start(repo_path, config, claude_code).map(drop)
}

/// Starts Treq's container for `repo_path`, building it first if needed.
/// With `claude_code`, also installs Claude Code and mounts its config
/// volume. Blocks until `devcontainer up` exits.
pub fn up(
  repo_path: &str,
  config: Option<&Path>,
  claude_code: bool,
) -> Result<DevcontainerStatus, String> {
  let lock = start_lock(repo_path);
  let _starting = lock.lock_or_recover();
  start(repo_path, config, claude_code)
}

fn start(
  repo_path: &str,
  config: Option<&Path>,
  claude_code: bool,
) -> Result<DevcontainerStatus, String> {
  let Some(config) = config else {
    return Err("No devcontainer.json in this repository, its project or the application".into());
  };
  if !config.is_file() {
    return Err(format!("{} does not exist", config.display()));
  }
  if !cli_available() {
    return Err(
      "The Dev Containers CLI is not installed. Install it with `npm install -g @devcontainers/cli`."
        .into(),
    );
  }
  let config_json = std::fs::read_to_string(config).unwrap_or_default();
  let output = Command::new("devcontainer")
    .args(up_args(
      repo_path,
      &temp_dir_string(),
      Some(config),
      claude_code.then_some(config_json.as_str()),
    ))
    .env("PATH", crate::binary_paths::get_extended_path())
    .output()
    .map_err(|e| format!("Failed to run devcontainer up: {e}"))?;
  if !output.status.success() {
    return Err(up_failure_message(&output.stdout, &output.stderr));
  }
  give_volumes_to_remote_user(&output.stdout, claude_code)?;
  // A failed CLI install only logs: agents lose `treq` commands, not their terminal.
  if let Some((container_id, _)) = up_result(&output.stdout) {
    if let Err(e) = install_treq_cli(&container_id) {
      log::warn!("treq CLI not installed in devcontainer: {e}");
    }
  }
  Ok(status(repo_path, Some(config)))
}

/// Overrides the downloaded CLI with a local Linux build of `treq`, for
/// development builds whose version has no release yet.
const CLI_OVERRIDE_ENV: &str = "TREQ_DEVCONTAINER_CLI";
const CLI_INSTALL_PATH: &str = "/usr/local/bin/treq";

/// The release asset architecture for a container's `uname -m`.
fn cli_arch(uname_m: &str) -> Option<&'static str> {
  match uname_m.trim() {
    "x86_64" | "amd64" => Some("x86_64"),
    "aarch64" | "arm64" => Some("aarch64"),
    _ => None,
  }
}

fn cli_asset_url(version: &str, arch: &str) -> String {
  format!(
    "https://github.com/tznc/treq/releases/download/v{version}/treq-cli-{version}-linux-{arch}.tar.gz"
  )
}

fn docker(args: &[&str]) -> Result<String, String> {
  let output = Command::new("docker")
    .args(args)
    .env("PATH", crate::binary_paths::get_extended_path())
    .output()
    .map_err(|e| format!("docker {}: {e}", args[0]))?;
  if !output.status.success() {
    return Err(format!(
      "docker {}: {}",
      args[0],
      String::from_utf8_lossy(&output.stderr).trim()
    ));
  }
  Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A container Treq started for a repository, as `docker ps -a` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreqContainer {
  pub id: String,
  /// The repository it was started for (its `treq.repo` label).
  pub repo_path: String,
  pub running: bool,
}

/// Every container Treq started, running or not, newest first. Empty when
/// Docker is missing or not running.
pub fn containers() -> Vec<TreqContainer> {
  let format = format!("{{{{.ID}}}}\t{{{{.Label \"{ID_LABEL_KEY}\"}}}}\t{{{{.State}}}}");
  let filter = format!("label={ID_LABEL_KEY}");
  docker(&["ps", "-a", "--filter", &filter, "--format", &format])
    .map(|out| parse_containers(&out))
    .unwrap_or_default()
}

fn parse_containers(out: &str) -> Vec<TreqContainer> {
  out
    .lines()
    .filter_map(|line| {
      let mut parts = line.split('\t');
      let id = parts.next()?.trim();
      let repo_path = parts.next()?.trim();
      let state = parts.next().unwrap_or_default().trim();
      (!id.is_empty() && !repo_path.is_empty()).then(|| TreqContainer {
        id: id.to_string(),
        repo_path: repo_path.to_string(),
        running: state == "running",
      })
    })
    .collect()
}

/// [`crate::core::prerequisites::HOST_BINARIES`] inside a running
/// container, looked up by its login shell.
pub fn container_tools(container_id: &str) -> Result<Vec<crate::core::PrerequisiteStatus>, String> {
  let binaries = crate::core::prerequisites::HOST_BINARIES;
  let script = binaries
    .iter()
    .map(|b| format!("command -v {b} >/dev/null 2>&1 && echo {b}"))
    .collect::<Vec<_>>()
    .join("; ");
  let found = docker(&[
    "exec",
    container_id,
    "sh",
    "-lc",
    &format!("{script}; true"),
  ])?;
  let found: Vec<&str> = found.lines().map(str::trim).collect();
  Ok(
    binaries
      .iter()
      .map(|binary| crate::core::PrerequisiteStatus {
        binary: binary.to_string(),
        installed: found.contains(binary),
      })
      .collect(),
  )
}

/// Puts the `treq` CLI matching this app's version on the container's PATH,
/// so agents in it can call `treq` like they do on the host. Skips the
/// download when the container already has that version.
fn install_treq_cli(container_id: &str) -> Result<(), String> {
  let version = env!("CARGO_PKG_VERSION");
  let installed =
    docker(&["exec", container_id, CLI_INSTALL_PATH, "--version"]).unwrap_or_default();
  if installed.trim() == format!("treq {version}") {
    return Ok(());
  }
  if let Some(binary) = std::env::var_os(CLI_OVERRIDE_ENV) {
    let binary = binary.to_string_lossy();
    docker(&["cp", &binary, &format!("{container_id}:{CLI_INSTALL_PATH}")])?;
    return Ok(());
  }
  let uname = docker(&["exec", container_id, "uname", "-m"])?;
  let arch = cli_arch(&uname).ok_or_else(|| format!("no treq CLI build for {}", uname.trim()))?;
  let archive = download_cli(version, arch)?;
  let staged = "/tmp/treq-cli.tar.gz";
  docker(&[
    "cp",
    &archive.to_string_lossy(),
    &format!("{container_id}:{staged}"),
  ])?;
  docker(&[
    "exec",
    "-u",
    "root",
    container_id,
    "sh",
    "-c",
    &format!("tar -xzf {staged} -C /usr/local/bin treq && rm -f {staged}"),
  ])?;
  Ok(())
}

/// Downloads the release archive once per version and architecture into a
/// per-user cache, checks it against the release's `.sha256`, and returns its
/// path. A cached archive is used again only while it still matches.
fn download_cli(version: &str, arch: &str) -> Result<PathBuf, String> {
  let dir = cli_cache_dir()?;
  let archive = dir.join(format!("treq-cli-{version}-linux-{arch}.tar.gz"));
  let checksum = archive.with_extension("gz.sha256");
  if let (Ok(bytes), Ok(expected)) = (std::fs::read(&archive), std::fs::read_to_string(&checksum)) {
    if verify_sha256(&bytes, &expected).is_ok() {
      return Ok(archive);
    }
  }
  let url = cli_asset_url(version, arch);
  let checksum_url = format!("{url}.sha256");
  let (bytes, expected) = fetch_all(&[&url, &checksum_url]).and_then(|mut bodies| {
    let expected = String::from_utf8(bodies.pop().unwrap_or_default())
      .map_err(|e| format!("{checksum_url} is not text: {e}"))?;
    Ok((bodies.pop().unwrap_or_default(), expected))
  })?;
  verify_sha256(&bytes, &expected).map_err(|e| format!("download {url}: {e}"))?;
  // Write then rename so an interrupted download never looks complete.
  let partial = archive.with_extension("partial");
  std::fs::write(&partial, &bytes).map_err(|e| e.to_string())?;
  std::fs::rename(&partial, &archive).map_err(|e| e.to_string())?;
  std::fs::write(&checksum, expected).map_err(|e| e.to_string())?;
  Ok(archive)
}

/// `$XDG_CACHE_HOME/treq/cli` (else `~/.cache/treq/cli`), readable only by
/// the user: a shared temp dir would let another account plant the archive
/// that gets copied into the container.
fn cli_cache_dir() -> Result<PathBuf, String> {
  let base = std::env::var_os("XDG_CACHE_HOME")
    .filter(|v| !v.is_empty())
    .map(PathBuf::from)
    .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
    .ok_or("no cache directory: HOME is not set")?;
  let dir = base.join("treq").join("cli");
  std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
      .map_err(|e| format!("restrict {}: {e}", dir.display()))?;
  }
  Ok(dir)
}

/// Checks `bytes` against a `sha256sum` line (`<hex>  <file>`) or a bare hex digest.
fn verify_sha256(bytes: &[u8], expected: &str) -> Result<(), String> {
  use sha2::{Digest, Sha256};
  let expected = expected
    .split_whitespace()
    .next()
    .ok_or("empty checksum")?
    .to_ascii_lowercase();
  let actual: String = Sha256::digest(bytes)
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect();
  if actual == expected {
    Ok(())
  } else {
    Err(format!(
      "checksum mismatch: expected {expected}, got {actual}"
    ))
  }
}

/// GETs each URL in order. Runs its own runtime on a fresh thread, so it
/// works whether or not the caller is already inside a Tokio runtime.
fn fetch_all(urls: &[&str]) -> Result<Vec<Vec<u8>>, String> {
  std::thread::scope(|scope| {
    scope
      .spawn(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
          .enable_all()
          .build()
          .map_err(|e| e.to_string())?;
        let client = reqwest::Client::builder()
          .connect_timeout(std::time::Duration::from_secs(10))
          .timeout(std::time::Duration::from_secs(300))
          .build()
          .map_err(|e| e.to_string())?;
        runtime.block_on(async {
          let mut bodies = Vec::with_capacity(urls.len());
          for url in urls {
            let body = async {
              let response = client.get(*url).send().await?.error_for_status()?;
              response.bytes().await
            }
            .await
            .map_err(|e| format!("download {url}: {e}"))?;
            bodies.push(body.to_vec());
          }
          Ok(bodies)
        })
      })
      .join()
      .map_err(|payload| {
        format!(
          "download thread panicked: {}",
          crate::telemetry::panic_message(payload.as_ref())
        )
      })?
  })
}

/// Docker creates volumes owned by root; the container's remote user must
/// own them for agents to save their sign-in.
fn give_volumes_to_remote_user(up_stdout: &[u8], claude_code: bool) -> Result<(), String> {
  let Some((container_id, remote_user)) = up_result(up_stdout) else {
    return Ok(());
  };
  let output = Command::new("docker")
    .args(volume_owner_args(&container_id, &remote_user, claude_code))
    .env("PATH", crate::binary_paths::get_extended_path())
    .output()
    .map_err(|e| format!("Failed to prepare the agent config volumes: {e}"))?;
  if !output.status.success() {
    return Err(format!(
      "Failed to prepare the agent config volumes: {}",
      String::from_utf8_lossy(&output.stderr).trim()
    ));
  }
  Ok(())
}

/// The container id and remote user from `devcontainer up`'s JSON result.
fn up_result(stdout: &[u8]) -> Option<(String, String)> {
  let value = String::from_utf8_lossy(stdout)
    .lines()
    .rev()
    .find_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())?;
  Some((
    value.get("containerId")?.as_str()?.to_string(),
    value.get("remoteUser")?.as_str()?.to_string(),
  ))
}

/// `devcontainer up` prints a JSON result line on stdout whose `message`
/// names the failure; its stderr holds the build log. Prefer the message and
/// fall back to the log's last lines.
fn up_failure_message(stdout: &[u8], stderr: &[u8]) -> String {
  let message = String::from_utf8_lossy(stdout)
    .lines()
    .rev()
    .find_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    .and_then(|value| value.get("message")?.as_str().map(str::to_string));
  if let Some(message) = message {
    return format!("Devcontainer failed to start: {message}");
  }
  let stderr = String::from_utf8_lossy(stderr);
  let mut tail: Vec<&str> = stderr.lines().rev().take(5).collect();
  tail.reverse();
  format!("Devcontainer failed to start: {}", tail.join("\n"))
}

#[cfg(test)]
mod tests {
  #[test]
  fn lists_treq_containers_from_docker_ps() {
    let out = "abc123\t/home/me/app\trunning\ndef456\t/home/me/lib\texited\n\tbroken\t\n";
    assert_eq!(
      parse_containers(out),
      vec![
        TreqContainer {
          id: "abc123".into(),
          repo_path: "/home/me/app".into(),
          running: true,
        },
        TreqContainer {
          id: "def456".into(),
          repo_path: "/home/me/lib".into(),
          running: false,
        },
      ]
    );
  }

  use super::*;
  use tempfile::TempDir;

  const CONFIG: &str = r#"{"image":"alpine:3.20"}"#;

  fn write_config(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, CONFIG).unwrap();
  }

  /// A database and a repository `repo` in a temporary folder.
  fn fallback_fixture() -> (TempDir, Database, PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = Database::new(temp.path().join("treq.db")).unwrap();
    db.init().unwrap();
    let repo = temp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    (temp, db, repo)
  }

  fn find(db: &Database, repo: &Path) -> Option<PathBuf> {
    config_for(db, &repo.to_string_lossy())
  }

  fn save_project(db: &Database, name: &str, repo: &Path) -> String {
    projects::save(db.conn(), name, &[repo.to_string_lossy().into_owned()])
      .unwrap()
      .id
  }

  /// A config written at `path` and set under `key`.
  fn set_config(db: &Database, key: &str, path: PathBuf) -> PathBuf {
    write_config(&path);
    set_config_path(db, key, &path.to_string_lossy()).unwrap();
    path
  }

  #[test]
  fn finds_devcontainer_config() {
    let (_temp, db, repo) = fallback_fixture();
    assert_eq!(find(&db, &repo), None);
    for own in [".devcontainer.json", ".devcontainer/devcontainer.json"] {
      write_config(&repo.join(own));
      assert_eq!(find(&db, &repo), Some(repo.join(own)));
    }
  }

  #[test]
  fn falls_back_to_the_project_then_the_application_config() {
    let (temp, db, repo) = fallback_fixture();
    let id = save_project(&db, "Checkout", &repo);
    let app = temp.path().join("app/devcontainer.json");
    let app = set_config(&db, CONFIG_PATH_SETTING, app);
    assert_eq!(find(&db, &repo), Some(app));
    let project = temp.path().join("configs/node/.devcontainer.json");
    let project = set_config(&db, &project_config_key(&id), project);
    assert_eq!(find(&db, &repo), Some(project));
    write_config(&repo.join(".devcontainer.json"));
    assert_eq!(find(&db, &repo), Some(repo.join(".devcontainer.json")));
  }

  #[test]
  fn ignores_the_config_of_a_project_without_the_repo() {
    let (temp, db, repo) = fallback_fixture();
    let other = save_project(&db, "Other", &temp.path().join("other"));
    let path = temp.path().join("devcontainer.json");
    set_config(&db, &project_config_key(&other), path);
    assert_eq!(find(&db, &repo), None);
  }

  #[test]
  fn uses_the_last_opened_project_that_has_a_config() {
    let (temp, db, repo) = fallback_fixture();
    let ids = ["A", "B", "C"].map(|name| save_project(&db, name, &repo));
    let a = temp.path().join("a/devcontainer.json");
    let a = set_config(&db, &project_config_key(&ids[0]), a);
    let b = temp.path().join("b/devcontainer.json");
    set_config(&db, &project_config_key(&ids[1]), b);
    projects::mark_opened(db.conn(), &ids[0]).unwrap();
    projects::mark_opened(db.conn(), &ids[2]).unwrap();
    assert_eq!(find(&db, &repo), Some(a));
  }

  /// Another container than the one asked for must not start in its place.
  #[test]
  fn a_set_config_that_is_gone_is_reported_not_skipped() {
    let (temp, db, repo) = fallback_fixture();
    let id = save_project(&db, "Checkout", &repo);
    let app = temp.path().join("app/devcontainer.json");
    set_config(&db, CONFIG_PATH_SETTING, app);
    let gone = temp.path().join("gone/devcontainer.json");
    let gone = set_config(&db, &project_config_key(&id), gone);
    std::fs::remove_file(&gone).unwrap();
    assert_eq!(find(&db, &repo), Some(gone.clone()));
    let repo = repo.to_string_lossy();
    let status = status(&repo, Some(&gone));
    assert!(!status.configured);
    assert_eq!(status.config_path.as_deref(), gone.to_str());
    let error = up(&repo, Some(&gone), false).unwrap_err();
    assert_eq!(error, format!("{} does not exist", gone.display()));
  }

  /// Setting a path is the choice to use it; a repository's own config can
  /// run commands on this machine, so that one waits to be picked.
  #[test]
  fn a_repo_defaults_to_the_devcontainer_its_user_set() {
    let (temp, db, repo) = fallback_fixture();
    let path = repo.to_string_lossy();
    assert!(!uses_devcontainer(&db, &path));
    let app = temp.path().join("devcontainer.json");
    set_config(&db, CONFIG_PATH_SETTING, app);
    assert!(uses_devcontainer(&db, &path));
    let choose = |value| db.set_repo_setting(&path, ENVIRONMENT_SETTING, value);
    choose(ENVIRONMENT_LOCAL).unwrap();
    assert!(!uses_devcontainer(&db, &path));
    choose(ENVIRONMENT_DEVCONTAINER).unwrap();
    assert!(uses_devcontainer(&db, &path));
  }

  #[test]
  fn a_repo_with_its_own_config_starts_local() {
    let (temp, db, repo) = fallback_fixture();
    let app = temp.path().join("devcontainer.json");
    set_config(&db, CONFIG_PATH_SETTING, app);
    write_config(&repo.join(".devcontainer.json"));
    assert!(!uses_devcontainer(&db, &repo.to_string_lossy()));
  }

  #[test]
  fn does_not_fall_back_for_a_repo_that_is_not_on_this_machine() {
    let (temp, db, _) = fallback_fixture();
    let app = temp.path().join("devcontainer.json");
    set_config(&db, CONFIG_PATH_SETTING, app);
    assert_eq!(find(&db, Path::new("/not/on/this/machine")), None);
  }

  #[test]
  fn sets_only_a_path_the_dev_containers_cli_can_open() {
    let (temp, db, _) = fallback_fixture();
    let set = |path: &Path| set_config_path(&db, CONFIG_PATH_SETTING, &path.to_string_lossy());
    let good = temp.path().join("devcontainer.json");
    write_config(&good);
    set(&good).unwrap();
    let misnamed = temp.path().join("node.json");
    write_config(&misnamed);
    for (bad, reason) in [
      (misnamed.as_path(), "must be named"),
      (temp.path(), "must be named"),
      (
        &temp.path().join("none/devcontainer.json"),
        "does not exist",
      ),
      (Path::new("configs/devcontainer.json"), "full path"),
    ] {
      let error = set(bad).unwrap_err();
      assert!(error.contains(reason), "{}: {error}", bad.display());
    }
    let stored = || config_path(&db, CONFIG_PATH_SETTING);
    assert_eq!(stored(), good.to_string_lossy());
    set(Path::new("  ")).unwrap();
    assert_eq!(stored(), "");
  }

  #[test]
  fn status_reports_a_repo_without_config_as_unconfigured() {
    let status = status("/src/app", None);
    assert!(!status.configured);
    assert!(!status.running);
  }

  #[test]
  fn status_reports_a_configured_container_stopped() {
    let temp = TempDir::new().unwrap();
    let repo = temp.path().to_str().unwrap();
    let config = temp.path().join(".devcontainer.json");
    write_config(&config);
    let status = status(repo, Some(&config));
    assert!(status.configured);
    assert!(!status.running);
  }

  /// The CLI finds a repository's own config; any other must be named,
  /// to `exec` as well as to `up`.
  #[test]
  fn names_a_config_the_cli_would_not_find() {
    let own = Path::new("/src/app/.devcontainer/devcontainer.json");
    assert_eq!(config_args("/src/app", Some(own)), Vec::<String>::new());
    assert_eq!(config_args("/src/app", None), Vec::<String>::new());
    // A configs repository can point at one of its own files.
    let inside = Path::new("/src/app/node/devcontainer.json");
    assert_eq!(
      config_args("/src/app", Some(inside)),
      ["--config", "/src/app/node/devcontainer.json"]
    );
    let shared = Path::new("/data/devcontainer/devcontainer.json");
    let named = ["--config", "/data/devcontainer/devcontainer.json"];
    let up = up_args("/src/app", "/tmp", Some(shared), None);
    assert!(up.windows(2).any(|pair| pair == named), "{up:?}");
    let (_, exec) = exec_shell_command("/src/app", "/src/app", "s-1", Some(shared));
    let program = exec.iter().position(|arg| arg == "sh").unwrap();
    assert!(
      exec[..program].windows(2).any(|pair| pair == named),
      "{exec:?}"
    );
  }

  #[test]
  fn resolves_repo_root_from_workspace_path() {
    assert_eq!(
      repo_root_for(Path::new("/src/app/.treq/workspaces/feature/sub")),
      PathBuf::from("/src/app")
    );
    assert_eq!(
      repo_root_for(Path::new("/src/app")),
      PathBuf::from("/src/app")
    );
  }

  #[test]
  fn up_mounts_repo_and_temp_dir_at_host_paths() {
    let args = up_args("/src/app", "/tmp", None, None);
    assert_eq!(
      args,
      vec![
        "up",
        "--workspace-folder",
        "/src/app",
        "--id-label",
        "treq.repo=/src/app",
        "--mount",
        "type=bind,source=/src/app,target=/src/app",
        "--mount",
        "type=bind,source=/tmp,target=/tmp",
        "--mount",
        "type=volume,source=treq-agent-profiles,target=/treq/agent-profiles",
      ]
    );
  }

  #[test]
  fn agent_profiles_live_in_the_volume_inside_a_container() {
    let profile = crate::core::agent_profiles::AgentProfile {
      agent: "claude".into(),
      name: "work".into(),
    };
    let base = agent_profiles_base(true, Some(Path::new("/host/data").into())).unwrap();
    let dir = crate::core::agent_profiles::config_dir(&base, &profile);
    assert_eq!(dir, Path::new("/treq/agent-profiles/claude/work"));
    assert!(dir.starts_with(AGENT_PROFILES_DIR));
    // On the host they stay under the app data directory.
    assert_eq!(
      agent_profiles_base(false, Some(Path::new("/host/data").into())),
      Some(Path::new("/host/data").into())
    );
    assert_eq!(agent_profiles_base(false, None), None);
  }

  #[test]
  fn hands_the_volumes_to_the_remote_user() {
    let args = volume_owner_args("c1", "node", true);
    assert_eq!(&args[..5], ["exec", "-u", "root", "c1", "sh"]);
    assert_eq!(
      args[6],
      "mkdir -p '/treq/agent-profiles' '/treq/claude-config' && chown -R 'node' '/treq/agent-profiles' '/treq/claude-config'"
    );
    // Without Claude Code there is no config volume to hand over.
    assert_eq!(
      volume_owner_args("c1", "node", false)[6],
      "mkdir -p '/treq/agent-profiles' && chown -R 'node' '/treq/agent-profiles'"
    );
  }

  #[test]
  fn up_adds_claude_code_and_config_volume() {
    let args = up_args("/src/app", "/tmp", None, Some(r#"{"image":"debian"}"#));
    assert_eq!(
      &args[11..],
      [
        "--mount",
        "type=volume,source=treq-claude-config,target=/treq/claude-config",
        "--additional-features",
        r#"{"ghcr.io/anthropics/devcontainer-features/claude-code:1":{},"ghcr.io/devcontainers/features/node:1":{}}"#,
      ]
    );
  }

  #[test]
  fn additional_features_keeps_features_the_config_names() {
    assert_eq!(
      additional_features(
        r#"{"features":{"ghcr.io/devcontainers/features/node:1":{"version":"24"}}}"#
      ),
      Some(r#"{"ghcr.io/anthropics/devcontainer-features/claude-code:1":{}}"#.to_string())
    );
    assert_eq!(
      additional_features(
        r#"{"features":{"ghcr.io/anthropics/devcontainer-features/claude-code:1":{}}}"#
      ),
      None
    );
  }

  #[test]
  fn reads_container_and_user_from_up_result() {
    let stdout =
      b"log\n{\"outcome\":\"success\",\"containerId\":\"abc\",\"remoteUser\":\"vscode\"}\n";
    assert_eq!(up_result(stdout), Some(("abc".into(), "vscode".into())));
    assert_eq!(up_result(b"not json"), None);
  }

  #[test]
  fn exec_opens_login_shell_in_working_dir() {
    let (program, args) =
      exec_shell_command("/src/app", "/src/app/.treq/workspaces/a b", "s-1", None);
    assert_eq!(program, "devcontainer");
    assert_eq!(
      &args[..6],
      [
        "exec",
        "--workspace-folder",
        "/src/app",
        "--id-label",
        "treq.repo=/src/app",
        "--remote-env"
      ]
    );
    assert_eq!(args[6], "CLAUDE_CONFIG_DIR=/treq/claude-config");
    assert_eq!(
      args[9],
      "export TERM=xterm-256color TREQ_PTY_SESSION_ID='s-1'; cd '/src/app/.treq/workspaces/a b' && exec \"${SHELL:-/bin/sh}\" -l"
    );
  }

  #[test]
  fn up_failure_prefers_cli_message() {
    let stdout = br#"{"outcome":"error","message":"Command failed: docker build"}"#;
    assert_eq!(
      up_failure_message(stdout, b"log line"),
      "Devcontainer failed to start: Command failed: docker build"
    );
    assert_eq!(
      up_failure_message(b"", b"a\nb"),
      "Devcontainer failed to start: a\nb"
    );
  }

  #[test]
  fn maps_container_arch_to_cli_asset_arch() {
    assert_eq!(cli_arch("x86_64\n"), Some("x86_64"));
    assert_eq!(cli_arch("aarch64"), Some("aarch64"));
    assert_eq!(cli_arch("arm64"), Some("aarch64"));
    assert_eq!(cli_arch("riscv64"), None);
  }

  #[test]
  fn verifies_sha256sum_lines() {
    // sha256("abc")
    let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    verify_sha256(b"abc", &format!("{digest}  treq-cli.tar.gz\n")).unwrap();
    verify_sha256(b"abc", &digest.to_uppercase()).unwrap();
    verify_sha256(b"abd", digest).unwrap_err();
    verify_sha256(b"abc", "").unwrap_err();
  }

  #[test]
  fn cli_asset_url_points_at_the_matching_release() {
    assert_eq!(
      cli_asset_url("0.4.0", "aarch64"),
      "https://github.com/tznc/treq/releases/download/v0.4.0/treq-cli-0.4.0-linux-aarch64.tar.gz"
    );
  }
}
