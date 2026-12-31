//! Projects: the set of repositories one Treq window shows. A saved project
//! has a name and is listed on the welcome page; a window opened on a plain
//! repository holds an unsaved project until the user saves it.
//!
//! Projects live in the app database (`treq.db`), so every window and the CLI
//! see the same list. See `docs/design/projects.md`.

use crate::lock_ext::LockExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
  pub id: String,
  pub name: String,
  /// Repository paths (each repo's clone directory), in sidebar order.
  pub repos: Vec<String>,
  pub created_at: String,
  pub last_opened_at: String,
  /// Instructions added to every agent started in the project's windows.
  pub prompt: String,
  /// Files, folders or URLs agents may read for context.
  pub context_paths: Vec<String>,
  /// An unsaved window's project: kept, but not listed until promoted.
  pub draft: bool,
  /// The Team organization that owns the project; `None` for personal.
  pub org_id: Option<String>,
}

/// What closing a window should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseAction {
  /// Close without asking.
  Close,
  /// Ask the user to save the unsaved project, with this name prefilled.
  PromptSave { suggested_name: String },
}

pub fn init(conn: &Connection) -> rusqlite::Result<()> {
  conn.execute_batch(
    "CREATE TABLE IF NOT EXISTS projects (
       id TEXT PRIMARY KEY,
       name TEXT NOT NULL,
       created_at TEXT NOT NULL,
       last_opened_at TEXT NOT NULL
     );
     CREATE TABLE IF NOT EXISTS project_repos (
       project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
       repo_path TEXT NOT NULL,
       position INTEGER NOT NULL,
       PRIMARY KEY (project_id, repo_path)
     );",
  )?;
  // Added after the first prototype: an older table gains them here.
  for (column, ddl) in [
    (
      "prompt",
      "ALTER TABLE projects ADD COLUMN prompt TEXT NOT NULL DEFAULT ''",
    ),
    (
      "context_paths",
      "ALTER TABLE projects ADD COLUMN context_paths TEXT NOT NULL DEFAULT '[]'",
    ),
    (
      "draft",
      "ALTER TABLE projects ADD COLUMN draft INTEGER NOT NULL DEFAULT 0",
    ),
    ("org_id", "ALTER TABLE projects ADD COLUMN org_id TEXT"),
  ] {
    let has: i64 = conn.query_row(
      "SELECT COUNT(*) FROM pragma_table_info('projects') WHERE name = ?1",
      [column],
      |r| r.get(0),
    )?;
    if has == 0 {
      conn.execute(ddl, [])?;
    }
  }
  Ok(())
}

fn now() -> String {
  // Nanoseconds keep two saves in one second in order.
  chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

fn err(e: rusqlite::Error) -> String {
  e.to_string()
}

fn exists(conn: &Connection, id: &str) -> Result<(), String> {
  let found: Option<i64> = conn
    .query_row("SELECT 1 FROM projects WHERE id = ?1", [id], |r| r.get(0))
    .optional()
    .map_err(err)?;
  found
    .map(drop)
    .ok_or_else(|| format!("No project with id '{id}'"))
}

fn clean_name(name: &str) -> Result<String, String> {
  let name = name.trim();
  if name.is_empty() {
    return Err("A project needs a name".to_string());
  }
  Ok(name.to_string())
}

fn repos_of(conn: &Connection, id: &str) -> Result<Vec<String>, String> {
  let mut stmt = conn
    .prepare("SELECT repo_path FROM project_repos WHERE project_id = ?1 ORDER BY position")
    .map_err(err)?;
  let rows = stmt.query_map([id], |r| r.get(0)).map_err(err)?;
  rows.collect::<Result<_, _>>().map_err(err)
}

pub fn save(conn: &Connection, name: &str, repos: &[String]) -> Result<Project, String> {
  let name = clean_name(name)?;
  if repos.is_empty() {
    return Err("A project needs at least one repository".to_string());
  }
  insert(conn, &name, repos, false)
}

/// An unsaved window's project, named after its first repository.
pub fn draft(conn: &Connection, repos: &[String]) -> Result<Project, String> {
  let name = repos
    .first()
    .and_then(|r| r.rsplit(['/', '\\']).find(|s| !s.is_empty()))
    .unwrap_or("Untitled")
    .to_string();
  insert(conn, &name, repos, true)
}

/// The draft an unsaved window on `repo` keeps its repositories in: the
/// newest draft led by `repo`, else a new one of `repo` and `seed()`.
pub fn draft_for_repo(
  conn: &Connection,
  repo: &str,
  seed: impl FnOnce() -> Vec<String>,
) -> Result<Project, String> {
  let found: Option<String> = conn
    .query_row(
      "SELECT p.id FROM projects p JOIN project_repos r ON r.project_id = p.id
       WHERE p.draft = 1 AND r.repo_path = ?1
         AND r.position = (SELECT MIN(position) FROM project_repos WHERE project_id = p.id)
       ORDER BY p.created_at DESC LIMIT 1",
      [repo],
      |r| r.get(0),
    )
    .optional()
    .map_err(err)?;
  if let Some(project) = found.map(|id| get(conn, &id)).transpose()?.flatten() {
    return Ok(project);
  }
  let repos: Vec<String> = std::iter::once(repo.to_string()).chain(seed()).collect();
  draft(conn, &repos)
}

/// Saves draft `id` as a listed project named `name`.
pub fn promote(conn: &Connection, id: &str, name: &str) -> Result<(), String> {
  let name = clean_name(name)?;
  exists(conn, id)?;
  conn
    .execute(
      "UPDATE projects SET name = ?2, draft = 0 WHERE id = ?1",
      params![id, name],
    )
    .map_err(err)
    .map(drop)
}

fn insert(conn: &Connection, name: &str, repos: &[String], draft: bool) -> Result<Project, String> {
  let mut unique: Vec<String> = Vec::new();
  for repo in repos {
    if !unique.contains(repo) {
      unique.push(repo.clone());
    }
  }
  let id = uuid::Uuid::new_v4().to_string();
  let at = now();
  conn
    .execute(
      "INSERT INTO projects (id, name, created_at, last_opened_at, draft) VALUES (?1, ?2, ?3, ?3, ?4)",
      params![id, name, at, draft],
    )
    .map_err(err)?;
  for (position, repo) in unique.iter().enumerate() {
    conn
      .execute(
        "INSERT INTO project_repos (project_id, repo_path, position) VALUES (?1, ?2, ?3)",
        params![id, repo, position as i64],
      )
      .map_err(err)?;
  }
  get(conn, &id)?.ok_or_else(|| "The project was not saved".to_string())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<Project>, String> {
  let row = conn
    .query_row(
      "SELECT name, created_at, last_opened_at, prompt, context_paths, draft, org_id FROM projects WHERE id = ?1",
      [id],
      |r| {
        Ok((
          r.get::<_, String>(0)?,
          r.get::<_, String>(1)?,
          r.get::<_, String>(2)?,
          r.get::<_, String>(3)?,
          r.get::<_, String>(4)?,
          r.get::<_, bool>(5)?,
          r.get::<_, Option<String>>(6)?,
        ))
      },
    )
    .optional()
    .map_err(err)?;
  let Some((name, created_at, last_opened_at, prompt, context, draft, org_id)) = row else {
    return Ok(None);
  };
  Ok(Some(Project {
    id: id.to_string(),
    name,
    repos: repos_of(conn, id)?,
    created_at,
    last_opened_at,
    prompt,
    context_paths: serde_json::from_str(&context).unwrap_or_default(),
    draft,
    org_id,
  }))
}

/// Saved projects, most recently opened first.
pub fn list(conn: &Connection) -> Result<Vec<Project>, String> {
  let mut stmt = conn
    .prepare("SELECT id FROM projects WHERE draft = 0 ORDER BY last_opened_at DESC, name")
    .map_err(err)?;
  let ids: Vec<String> = stmt
    .query_map([], |r| r.get(0))
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)?;
  ids
    .iter()
    .filter_map(|id| get(conn, id).transpose())
    .collect()
}

/// Sets the project's agent instructions and context paths. Blank and
/// repeated paths are dropped.
pub fn set_context(
  conn: &Connection,
  id: &str,
  prompt: &str,
  context_paths: &[String],
) -> Result<(), String> {
  exists(conn, id)?;
  let mut paths: Vec<String> = Vec::new();
  for path in context_paths.iter().map(|p| p.trim()) {
    if !path.is_empty() && !paths.iter().any(|p| p == path) {
      paths.push(path.to_string());
    }
  }
  let json = serde_json::to_string(&paths).map_err(|e| e.to_string())?;
  conn
    .execute(
      "UPDATE projects SET prompt = ?2, context_paths = ?3 WHERE id = ?1",
      params![id, prompt.trim(), json],
    )
    .map_err(err)
    .map(drop)
}

/// Saved projects owned by `org_id` (`None`: personal), most recently
/// opened first.
pub fn list_for_owner(conn: &Connection, org_id: Option<&str>) -> Result<Vec<Project>, String> {
  Ok(
    list(conn)?
      .into_iter()
      .filter(|p| p.org_id.as_deref() == org_id)
      .collect(),
  )
}

/// Moves the project to a Team organization, or back to personal with `None`.
pub fn set_owner(conn: &Connection, id: &str, org_id: Option<&str>) -> Result<(), String> {
  exists(conn, id)?;
  conn
    .execute(
      "UPDATE projects SET org_id = ?2 WHERE id = ?1",
      params![id, org_id],
    )
    .map_err(err)
    .map(drop)
}

/// Writes a project pulled from sync (a team one, or the user's personal one
/// from another device) under its shared id, replacing any local copy.
/// Keeps the local `last_opened_at`.
pub fn put_synced_project(
  conn: &Connection,
  id: &str,
  org_id: Option<&str>,
  name: &str,
  repos: &[String],
  prompt: &str,
  context_paths: &[String],
) -> Result<(), String> {
  let name = clean_name(name)?;
  let at = now();
  conn
    .execute(
      "INSERT INTO projects (id, name, created_at, last_opened_at, org_id) VALUES (?1, ?2, ?3, ?3, ?4)
       ON CONFLICT(id) DO UPDATE SET name = excluded.name, org_id = excluded.org_id",
      params![id, name, at, org_id],
    )
    .map_err(err)?;
  conn
    .execute("DELETE FROM project_repos WHERE project_id = ?1", [id])
    .map_err(err)?;
  for repo in repos {
    add_repo(conn, id, repo)?;
  }
  set_context(conn, id, prompt, context_paths)
}

pub fn rename(conn: &Connection, id: &str, name: &str) -> Result<(), String> {
  let name = clean_name(name)?;
  exists(conn, id)?;
  conn
    .execute(
      "UPDATE projects SET name = ?2 WHERE id = ?1",
      params![id, name],
    )
    .map_err(err)
    .map(drop)
}

/// Adds `repo` to project `id`; true when it was not there yet.
pub fn add_repo(conn: &Connection, id: &str, repo: &str) -> Result<bool, String> {
  exists(conn, id)?;
  conn
    .execute(
      "INSERT OR IGNORE INTO project_repos (project_id, repo_path, position)
       VALUES (?1, ?2, (SELECT COALESCE(MAX(position), -1) + 1 FROM project_repos WHERE project_id = ?1))",
      params![id, repo],
    )
    .map_err(err)
    .map(|inserted| inserted > 0)
}

pub fn remove_repo(conn: &Connection, id: &str, repo: &str) -> Result<(), String> {
  exists(conn, id)?;
  conn
    .execute(
      "DELETE FROM project_repos WHERE project_id = ?1 AND repo_path = ?2",
      params![id, repo],
    )
    .map_err(err)
    .map(drop)
}

pub fn delete(conn: &Connection, id: &str) -> Result<(), String> {
  conn
    .execute("DELETE FROM project_repos WHERE project_id = ?1", [id])
    .map_err(err)?;
  conn
    .execute("DELETE FROM projects WHERE id = ?1", [id])
    .map_err(err)
    .map(drop)
}

pub fn mark_opened(conn: &Connection, id: &str) -> Result<(), String> {
  exists(conn, id)?;
  conn
    .execute(
      "UPDATE projects SET last_opened_at = ?2 WHERE id = ?1",
      params![id, now()],
    )
    .map_err(err)
    .map(drop)
}

/// `owner/name` alone means a GitHub repository; anything else is a clone URL
/// as given.
pub fn clone_url(spec: &str) -> String {
  let spec = spec.trim();
  let parts: Vec<&str> = spec.split('/').collect();
  if parts.len() == 2
    && !spec.contains(':')
    && parts
      .iter()
      .all(|p| !p.is_empty() && *p != "." && *p != "..")
  {
    return format!("https://github.com/{spec}.git");
  }
  spec.to_string()
}

/// Where Treq keeps its own clone of `url`: `<root>/<host>/<owner>/<name>`.
/// `None` for a local path or anything it cannot read as a repository URL.
pub fn managed_clone_path(root: &Path, url: &str) -> Option<std::path::PathBuf> {
  let url = clone_url(url);
  let rest = if let Some((_, rest)) = url.split_once("://") {
    // ssh://git@host/owner/name, https://host/owner/name
    let rest = rest.rsplit_once('@').map(|(_, r)| r).unwrap_or(rest);
    rest.to_string()
  } else if let Some((user_host, path)) = url.split_once(':') {
    // git@host:owner/name
    let host = user_host
      .rsplit_once('@')
      .map(|(_, h)| h)
      .unwrap_or(user_host);
    if host.contains('/') || host.is_empty() {
      return None;
    }
    format!("{host}/{path}")
  } else {
    return None;
  };
  let parts: Vec<&str> = rest
    .trim_end_matches('/')
    .trim_end_matches(".git")
    .split('/')
    .filter(|p| !p.is_empty())
    .collect();
  if parts.len() < 3 || parts.iter().any(|p| *p == "." || *p == "..") {
    return None;
  }
  let mut path = root.to_path_buf();
  for part in parts {
    path.push(part);
  }
  Some(path)
}

/// The app setting holding the folder Treq clones repositories into.
pub const CLONE_DIRECTORY_SETTING: &str = "clone_directory";

/// `$TREQ_CLONES_DIR`, else `~/.treq/repos`.
pub fn default_clone_dir() -> String {
  std::env::var("TREQ_CLONES_DIR")
    .ok()
    .filter(|d| !d.is_empty())
    .unwrap_or_else(|| "~/.treq/repos".to_string())
}

/// The clone folder the app settings hold, else the default.
pub fn clone_dir(db: &crate::db::Database) -> String {
  db.get_setting(CLONE_DIRECTORY_SETTING)
    .ok()
    .flatten()
    .filter(|d| !d.trim().is_empty())
    .unwrap_or_else(default_clone_dir)
}

/// Project `id`'s own clone folder on this machine; `""` when it follows
/// the app's. Kept as a project-scoped, local-only app setting.
pub fn project_clone_dir(db: &crate::db::Database, id: &str) -> Result<String, String> {
  db.get_project_setting(id, CLONE_DIRECTORY_SETTING)
    .map(Option::unwrap_or_default)
    .map_err(|e| e.to_string())
}

/// Sets project `id`'s clone folder on this machine; `""` follows the app's.
pub fn set_project_clone_dir(db: &crate::db::Database, id: &str, dir: &str) -> Result<(), String> {
  exists(db.conn(), id)?;
  db.set_project_setting(id, CLONE_DIRECTORY_SETTING, dir.trim())
    .map_err(|e| e.to_string())
}

/// Where Treq clones `url` inside folder `dir`: `<dir>/<owner>/<repo>`, the
/// owner holding every group between host and name. `None` for anything
/// that is not a repository URL.
pub fn clone_path(dir: &str, url: &str) -> Option<std::path::PathBuf> {
  let id = managed_clone_path(Path::new(""), url)?;
  let rest: std::path::PathBuf = id.iter().skip(1).collect();
  let dir = dir.trim();
  let root = match dir.strip_prefix('~') {
    Some(after) if after.is_empty() || after.starts_with('/') => {
      let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
      Path::new(&home).join(after.trim_start_matches('/'))
    }
    _ => dir.into(),
  };
  Some(root.join(rest))
}

/// A repository on this machine for `spec`: an existing folder as it is, or
/// a URL (or `owner/name`) cloned once into folder `dir` and reused after. A
/// `known` repo whose `origin` names the same repository is reused instead.
/// Returns the folder and whether this call cloned it.
pub fn ensure_repo(spec: &str, dir: &str, known: &[String]) -> Result<(String, bool), String> {
  let as_path = Path::new(spec.trim());
  if as_path.is_dir() {
    let path = std::fs::canonicalize(as_path).map_err(|e| e.to_string())?;
    return Ok((path.to_string_lossy().to_string(), false));
  }
  let dest =
    clone_path(dir, spec).ok_or_else(|| format!("'{spec}' is not a folder or a repository URL"))?;
  if let Some(found) = known_clone(spec, known) {
    return Ok((found, false));
  }
  if dest.join(".git").exists() {
    return Ok((dest.to_string_lossy().to_string(), false));
  }
  if let Some(parent) = dest.parent() {
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
  }
  let dest_str = dest.to_string_lossy().to_string();
  crate::core::remote::clone_repository(&clone_url(spec), &dest_str)?;
  Ok((dest_str, true))
}

/// The first of `known` whose `origin` is the repository `spec` names.
fn known_clone(spec: &str, known: &[String]) -> Option<String> {
  let id = |url: &str| managed_clone_path(Path::new(""), url);
  let want = id(spec)?;
  known
    .iter()
    .find(|repo| origin_url(repo).and_then(|url| id(&url)).as_ref() == Some(&want))
    .cloned()
}

/// The fetch URL of `repo`'s `origin` remote, read with gix.
fn origin_url(repo: &str) -> Option<String> {
  let repo = gix::open(repo).ok()?;
  let remote = repo.find_remote("origin").ok()?;
  let url = remote.url(gix::remote::Direction::Fetch)?;
  Some(url.to_bstring().to_string())
}

/// Every local repository of any project, saved or draft, once.
pub fn all_repos(conn: &Connection) -> Result<Vec<String>, String> {
  let mut stmt = conn
    .prepare("SELECT DISTINCT repo_path FROM project_repos WHERE repo_path NOT LIKE 'ssh:%'")
    .map_err(err)?;
  let rows = stmt.query_map([], |r| r.get(0)).map_err(err)?;
  rows.collect::<Result<_, _>>().map_err(err)
}

/// A repository on an SSH machine, as a project stores it: the remote
/// window's cache key, `ssh:<endpoint>:gen<generation>:<path>`
/// (`gpui_shell::window::remote::cache_key`).
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteRepoRef {
  pub endpoint_id: String,
  pub generation: u64,
  pub path: String,
}

impl RemoteRepoRef {
  /// The id of its saved remote repository record (`remote_records`).
  pub fn saved_id(&self) -> String {
    crate::core::remote_records::repository_id(&self.endpoint_id, self.generation, &self.path)
  }
}

/// The remote repository project entry `repo` names; `None` for a local path.
pub fn remote_repo(repo: &str) -> Option<RemoteRepoRef> {
  let rest = repo.strip_prefix("ssh:")?;
  rest.match_indices(":gen").find_map(|(at, _)| {
    let (endpoint_id, after) = rest.split_at_checked(at)?;
    let (generation, path) = after.strip_prefix(":gen")?.split_once(':')?;
    Some(RemoteRepoRef {
      endpoint_id: endpoint_id.to_string(),
      generation: generation.parse().ok()?,
      path: path.to_string(),
    })
  })
}

/// Where a remote repository of a project lives.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOverview {
  /// The machine's endpoint id; the CLI shows its host name when known.
  pub host: String,
  pub path: String,
}

/// One repository of a project as `treq project status` reports it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoOverview {
  pub path: String,
  pub exists: bool,
  /// Set for a repository on an SSH machine, which this machine cannot read.
  pub remote: Option<RemoteOverview>,
  pub workspaces: Vec<WorkspaceOverview>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOverview {
  pub branch: String,
  pub title: String,
  pub target_branch: Option<String>,
  pub path: String,
}

/// Every repository of `project` and the workspaces each one lists, read
/// from the repositories' own databases. A missing repository lists none.
pub fn overview(project: &Project) -> Vec<RepoOverview> {
  project
    .repos
    .iter()
    .map(|path| {
      if let Some(remote) = remote_repo(path) {
        return RepoOverview {
          path: remote.path.clone(),
          exists: false,
          remote: Some(RemoteOverview {
            host: remote.endpoint_id,
            path: remote.path,
          }),
          workspaces: Vec::new(),
        };
      }
      let exists = Path::new(path).is_dir();
      let workspaces = if exists {
        crate::local_db::get_workspaces(path)
          .unwrap_or_default()
          .into_iter()
          .filter(|w| !w.archived)
          .map(|w| WorkspaceOverview {
            branch: w.branch_name,
            title: w.title,
            target_branch: w.target_branch,
            path: w.workspace_path,
          })
          .collect()
      } else {
        Vec::new()
      };
      RepoOverview {
        path: path.clone(),
        exists,
        remote: None,
        workspaces,
      }
    })
    .collect()
}

/// A Home card's numbers for one repository.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RepoStats {
  /// Commit timestamps of the recent history, for the activity chart.
  pub commit_times: Vec<String>,
  /// Open issues and pull requests on GitHub: the count read and whether
  /// there are more; `None` without GitHub or `gh`.
  pub open_issues: Option<(usize, bool)>,
  pub open_prs: Option<(usize, bool)>,
  pub workspaces: usize,
  pub archived: usize,
  /// Bytes on disk under the repository's workspaces folder.
  pub workspace_bytes: u64,
}

/// Bytes of the files under `dir`, not following symlinks; 0 if missing.
pub fn dir_size(dir: &Path) -> u64 {
  let Ok(entries) = std::fs::read_dir(dir) else {
    return 0;
  };
  entries
    .flatten()
    .map(|entry| match entry.file_type() {
      Ok(t) if t.is_dir() => dir_size(&entry.path()),
      Ok(t) if t.is_file() => entry.metadata().map(|m| m.len()).unwrap_or(0),
      _ => 0,
    })
    .sum()
}

/// Commits read for the activity chart.
const ACTIVITY_COMMITS: usize = 300;

/// Open issues and pull requests: the count read and whether there are more.
type OpenCounts = (Option<(usize, bool)>, Option<(usize, bool)>);

/// Blocks: everything a Home card shows for `repo`.
pub fn repo_stats(repo: &str, github: Option<&str>) -> RepoStats {
  repo_stats_with(repo, github, |name| {
    (
      crate::core::github_cli::list_issues(name, "open", None)
        .ok()
        .map(|page| (page.items.len(), page.has_more)),
      crate::core::github_cli::list_prs(name, "open", 1)
        .ok()
        .map(|page| (page.items.len(), page.has_more)),
    )
  })
}

/// How long Home reuses a repository's GitHub counts and workspace size. Its
/// revision moves on most changes, and each read asks GitHub twice and stats
/// every file of every checkout.
const SLOW_STATS_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// The slow parts of [`RepoStats`], as read at an instant.
#[derive(Clone)]
struct SlowStats {
  read_at: std::time::Instant,
  open_counts: OpenCounts,
  workspace_bytes: u64,
}

/// Keyed by repository, GitHub name and workspace count, so a workspace made
/// or removed is sized at once.
type SlowStatsKey = (String, Option<String>, usize);

static SLOW_STATS: std::sync::LazyLock<std::sync::Mutex<HashMap<SlowStatsKey, SlowStats>>> =
  std::sync::LazyLock::new(Default::default);

/// [`repo_stats`] with GitHub's counts read by `open_counts`.
fn repo_stats_with(
  repo: &str,
  github: Option<&str>,
  open_counts: impl FnOnce(&str) -> OpenCounts,
) -> RepoStats {
  let workspaces = crate::local_db::get_workspaces(repo).unwrap_or_default();
  let key = (
    repo.to_string(),
    github.map(str::to_string),
    workspaces.len(),
  );
  let cached = SLOW_STATS
    .lock_or_recover()
    .get(&key)
    .filter(|stats| stats.read_at.elapsed() < SLOW_STATS_TTL)
    .cloned();
  let slow = cached.unwrap_or_else(|| {
    let stats = SlowStats {
      read_at: std::time::Instant::now(),
      open_counts: github.map(open_counts).unwrap_or((None, None)),
      workspace_bytes: dir_size(&Path::new(repo).join(".treq").join("workspaces")),
    };
    SLOW_STATS.lock_or_recover().insert(key, stats.clone());
    stats
  });
  let archived = workspaces.iter().filter(|w| w.archived).count();
  let commit_times =
    crate::core::commits::list_commits(repo, None, false, None, Some(ACTIVITY_COMMITS))
      .map(|log| {
        log
          .commits
          .into_iter()
          .filter(|c| !c.is_working_copy)
          .map(|c| c.timestamp)
          .collect()
      })
      .unwrap_or_default();
  let (open_issues, open_prs) = slow.open_counts;
  RepoStats {
    commit_times,
    open_issues,
    open_prs,
    workspaces: workspaces.len() - archived,
    archived,
    workspace_bytes: slow.workspace_bytes,
  }
}

/// Saved projects that list repository `repo`.
pub fn projects_with_repo(conn: &Connection, repo: &str) -> Result<Vec<Project>, String> {
  Ok(
    list(conn)?
      .into_iter()
      .filter(|p| p.repos.iter().any(|r| r == repo))
      .collect(),
  )
}

/// The repositories that share a project, saved or draft, with `repo`:
/// oldest project first, each in its sidebar order.
pub fn repos_alongside(conn: &Connection, repo: &str) -> Result<Vec<String>, String> {
  let mut stmt = conn
    .prepare(
      "SELECT r.project_id FROM project_repos r JOIN projects p ON p.id = r.project_id
       WHERE r.repo_path = ?1 ORDER BY p.created_at, p.id",
    )
    .map_err(err)?;
  let ids: Vec<String> = stmt
    .query_map([repo], |r| r.get(0))
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)?;
  let mut out: Vec<String> = Vec::new();
  for id in ids {
    for other in repos_of(conn, &id)? {
      if other != repo && !out.contains(&other) {
        out.push(other);
      }
    }
  }
  Ok(out)
}

/// The name offered when saving an unsaved project: its repository folder
/// names joined with " + ".
pub fn suggested_name(repos: &[String]) -> String {
  let names: Vec<&str> = repos
    .iter()
    .map(|repo| {
      Path::new(repo.trim_end_matches(['/', '\\']))
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(repo)
    })
    .filter(|name| !name.trim().is_empty())
    .collect();
  if names.is_empty() {
    "Untitled project".to_string()
  } else {
    names.join(" + ")
  }
}

/// Closing a window on an unsaved project of two or more repositories asks
/// to save it; a saved project or a single repository just closes.
pub fn close_action(project_id: Option<&str>, repos: &[String]) -> CloseAction {
  // A plain single-repository window is today's behaviour; it closes quietly.
  if project_id.is_some() || repos.len() < 2 {
    return CloseAction::Close;
  }
  CloseAction::PromptSave {
    suggested_name: suggested_name(repos),
  }
}

/// A live window already showing `project_id`, which switching focuses
/// instead of opening another. `windows` pairs each window label with its
/// project; `is_live` says whether a label is still open, since a closed
/// window can stay recorded.
pub fn window_for_project<'a>(
  windows: &'a [(String, Option<String>)],
  project_id: &str,
  is_live: impl Fn(&str) -> bool,
) -> Option<&'a str> {
  windows
    .iter()
    .filter(|(_, project)| project.as_deref() == Some(project_id))
    .map(|(label, _)| label.as_str())
    .find(|label| is_live(label))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn conn() -> Connection {
    let conn = Connection::open_in_memory().expect("open");
    init(&conn).expect("init");
    conn
  }

  fn repos(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| p.to_string()).collect()
  }

  #[test]
  fn put_synced_project_inserts_then_replaces_by_id() {
    let conn = conn();
    put_synced_project(&conn, "t1", Some("o1"), "Team", &repos(&["/r/a"]), "p", &[]).unwrap();
    put_synced_project(
      &conn,
      "t1",
      Some("o1"),
      "Team 2",
      &repos(&["/r/b", "/r/a"]),
      "q",
      &repos(&["/d"]),
    )
    .unwrap();
    let got = get(&conn, "t1").unwrap().unwrap();
    assert_eq!((got.name.as_str(), got.prompt.as_str()), ("Team 2", "q"));
    assert_eq!(got.repos, repos(&["/r/b", "/r/a"]));
    assert_eq!(got.context_paths, repos(&["/d"]));
    assert_eq!(got.org_id.as_deref(), Some("o1"));
  }

  #[test]
  fn new_project_is_personal() {
    let conn = conn();
    let saved = save(&conn, "Solo", &repos(&["/r/a"])).expect("save");
    assert_eq!(saved.org_id, None);
  }

  #[test]
  fn set_owner_moves_project_to_team_and_back() {
    let conn = conn();
    let saved = save(&conn, "Shared", &repos(&["/r/a"])).expect("save");
    set_owner(&conn, &saved.id, Some("org-1")).expect("to team");
    assert_eq!(
      get(&conn, &saved.id).unwrap().unwrap().org_id.as_deref(),
      Some("org-1")
    );
    set_owner(&conn, &saved.id, None).expect("to personal");
    assert_eq!(get(&conn, &saved.id).unwrap().unwrap().org_id, None);
  }

  #[test]
  fn list_for_owner_filters_by_personal_or_org() {
    let conn = conn();
    let mine = save(&conn, "Mine", &repos(&["/r/a"])).expect("save");
    let team = save(&conn, "Team", &repos(&["/r/b"])).expect("save");
    let other = save(&conn, "Other", &repos(&["/r/c"])).expect("save");
    set_owner(&conn, &team.id, Some("org-1")).unwrap();
    set_owner(&conn, &other.id, Some("org-2")).unwrap();
    let ids = |o| {
      list_for_owner(&conn, o)
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect::<Vec<_>>()
    };
    assert_eq!(ids(None), vec![mine.id]);
    assert_eq!(ids(Some("org-1")), vec![team.id]);
  }

  #[test]
  fn set_owner_rejects_unknown_project() {
    set_owner(&conn(), "missing", None).unwrap_err();
  }

  #[test]
  fn saves_project_with_repos_in_order() {
    let conn = conn();
    let saved = save(&conn, "Checkout", &repos(&["/r/web", "/r/api"])).expect("save");
    let loaded = get(&conn, &saved.id).expect("get").expect("exists");
    assert_eq!(loaded.name, "Checkout");
    assert_eq!(loaded.repos, repos(&["/r/web", "/r/api"]));
  }

  #[test]
  fn rejects_blank_project_name() {
    let conn = conn();
    save(&conn, "  ", &repos(&["/r/web"])).unwrap_err();
  }

  #[test]
  fn rejects_project_without_repos() {
    let conn = conn();
    save(&conn, "Empty", &[]).unwrap_err();
  }

  #[test]
  fn drops_duplicate_repos_when_saving() {
    let conn = conn();
    let saved = save(&conn, "P", &repos(&["/r/web", "/r/web", "/r/api"])).expect("save");
    assert_eq!(saved.repos, repos(&["/r/web", "/r/api"]));
  }

  #[test]
  fn returns_none_for_unknown_project() {
    let conn = conn();
    assert_eq!(get(&conn, "missing").expect("get"), None);
  }

  #[test]
  fn lists_most_recently_opened_first() {
    let conn = conn();
    let a = save(&conn, "A", &repos(&["/r/a"])).expect("a");
    let b = save(&conn, "B", &repos(&["/r/b"])).expect("b");
    mark_opened(&conn, &a.id).expect("open a");
    let names: Vec<String> = list(&conn)
      .expect("list")
      .into_iter()
      .map(|p| p.name)
      .collect();
    assert_eq!(names, vec!["A".to_string(), "B".to_string()]);
    mark_opened(&conn, &b.id).expect("open b");
    let names: Vec<String> = list(&conn)
      .expect("list")
      .into_iter()
      .map(|p| p.name)
      .collect();
    assert_eq!(names, vec!["B".to_string(), "A".to_string()]);
  }

  #[test]
  fn renames_project() {
    let conn = conn();
    let p = save(&conn, "Old", &repos(&["/r/a"])).expect("save");
    rename(&conn, &p.id, "New").expect("rename");
    assert_eq!(get(&conn, &p.id).unwrap().unwrap().name, "New");
  }

  #[test]
  fn rejects_blank_rename() {
    let conn = conn();
    let p = save(&conn, "Old", &repos(&["/r/a"])).expect("save");
    rename(&conn, &p.id, "").unwrap_err();
  }

  #[test]
  fn adds_repo_at_end_once() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/a"])).expect("save");
    add_repo(&conn, &p.id, "/r/b").expect("add");
    add_repo(&conn, &p.id, "/r/b").expect("add again is a no-op");
    assert_eq!(
      get(&conn, &p.id).unwrap().unwrap().repos,
      repos(&["/r/a", "/r/b"])
    );
  }

  #[test]
  fn removes_repo() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/a", "/r/b"])).expect("save");
    remove_repo(&conn, &p.id, "/r/a").expect("remove");
    assert_eq!(get(&conn, &p.id).unwrap().unwrap().repos, repos(&["/r/b"]));
  }

  #[test]
  fn a_project_can_lose_its_last_repo() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/a"])).expect("save");
    remove_repo(&conn, &p.id, "/r/a").expect("remove");
    assert!(get(&conn, &p.id).unwrap().unwrap().repos.is_empty());
  }

  #[test]
  fn drafts_hold_repos_but_are_not_listed() {
    let conn = conn();
    let d = draft(&conn, &repos(&["/r/a", "/r/b", "/r/a"])).expect("draft");
    assert!(d.draft);
    assert_eq!(d.name, "a");
    assert_eq!(d.repos, repos(&["/r/a", "/r/b"]));
    assert!(list(&conn).unwrap().is_empty());
  }

  #[test]
  fn a_draft_with_no_repos_is_named_untitled() {
    let conn = conn();
    assert_eq!(draft(&conn, &[]).expect("draft").name, "Untitled");
  }

  #[test]
  fn a_repos_draft_is_seeded_once_then_reused() {
    let conn = conn();
    let d = draft_for_repo(&conn, "/r/a", || repos(&["/r/b"])).expect("draft");
    assert_eq!(d.repos, repos(&["/r/a", "/r/b"]));
    let again = draft_for_repo(&conn, "/r/a", || panic!("not seeded twice")).expect("again");
    assert_eq!(again.id, d.id);
  }

  #[test]
  fn a_repos_draft_ignores_saved_projects_and_other_repos() {
    let conn = conn();
    let saved = save(&conn, "P", &repos(&["/r/a"])).expect("save");
    let other = draft(&conn, &repos(&["/r/x", "/r/a"])).expect("other");
    let d = draft_for_repo(&conn, "/r/a", Vec::new).expect("draft");
    assert_ne!(d.id, saved.id);
    assert_ne!(d.id, other.id);
    assert_eq!(d.repos, repos(&["/r/a"]));
  }

  #[test]
  fn repos_alongside_come_from_saved_and_draft_projects() {
    let conn = conn();
    save(&conn, "P", &repos(&["/r/a", "/r/b"])).expect("save");
    draft(&conn, &repos(&["/r/c", "/r/a", "/r/b"])).expect("draft");
    save(&conn, "Other", &repos(&["/r/x"])).expect("other");
    assert_eq!(
      repos_alongside(&conn, "/r/a").unwrap(),
      repos(&["/r/b", "/r/c"])
    );
    assert!(repos_alongside(&conn, "/r/none").unwrap().is_empty());
  }

  #[test]
  fn promoting_a_draft_names_and_lists_it() {
    let conn = conn();
    let d = draft(&conn, &repos(&["/r/a"])).expect("draft");
    promote(&conn, &d.id, " Checkout ").expect("promote");
    let listed = list(&conn).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
      (listed[0].name.as_str(), listed[0].draft),
      ("Checkout", false)
    );
    promote(&conn, &d.id, "  ").unwrap_err();
  }

  #[test]
  fn same_repo_can_be_in_two_projects() {
    let conn = conn();
    let a = save(&conn, "A", &repos(&["/r/api"])).expect("a");
    let b = save(&conn, "B", &repos(&["/r/api", "/r/ios"])).expect("b");
    remove_repo(&conn, &b.id, "/r/api").expect("remove from b");
    assert_eq!(
      get(&conn, &a.id).unwrap().unwrap().repos,
      repos(&["/r/api"])
    );
  }

  #[test]
  fn deletes_project_and_its_repos() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/a"])).expect("save");
    delete(&conn, &p.id).expect("delete");
    assert_eq!(get(&conn, &p.id).expect("get"), None);
    let rows: i64 = conn
      .query_row("SELECT COUNT(*) FROM project_repos", [], |r| r.get(0))
      .expect("count");
    assert_eq!(rows, 0);
  }

  #[test]
  fn changes_to_unknown_project_fail() {
    let conn = conn();
    rename(&conn, "missing", "X").unwrap_err();
    add_repo(&conn, "missing", "/r/a").unwrap_err();
    mark_opened(&conn, "missing").unwrap_err();
  }

  #[test]
  fn new_project_has_no_prompt_or_context() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/a"])).expect("save");
    assert_eq!(p.prompt, "");
    assert!(p.context_paths.is_empty());
  }

  #[test]
  fn stores_prompt_and_context_paths() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/a"])).expect("save");
    set_context(
      &conn,
      &p.id,
      "  Use pnpm.\nKeep API and web in sync.  ",
      &repos(&[
        "/docs/style.md",
        " ",
        "/docs/style.md",
        "https://x.dev/spec",
      ]),
    )
    .expect("set");
    let p = get(&conn, &p.id).unwrap().unwrap();
    assert_eq!(p.prompt, "Use pnpm.\nKeep API and web in sync.");
    assert_eq!(
      p.context_paths,
      repos(&["/docs/style.md", "https://x.dev/spec"])
    );
  }

  #[test]
  fn setting_context_on_unknown_project_fails() {
    let conn = conn();
    set_context(&conn, "missing", "x", &[]).unwrap_err();
  }

  #[test]
  fn init_adds_context_columns_to_an_older_table() {
    let conn = Connection::open_in_memory().expect("open");
    conn
      .execute_batch(
        "CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL,
           created_at TEXT NOT NULL, last_opened_at TEXT NOT NULL);
         INSERT INTO projects VALUES ('p', 'Old', 'a', 'a');",
      )
      .expect("old schema");
    init(&conn).expect("init");
    let p = get(&conn, "p").unwrap().unwrap();
    assert_eq!(p.prompt, "");
  }

  #[test]
  fn managed_clone_path_follows_host_owner_and_name() {
    let root = Path::new("/home/me/.treq/repos");
    for url in [
      "https://github.com/tznc/my-repo.git",
      "https://github.com/tznc/my-repo",
      "git@github.com:tznc/my-repo.git",
      "ssh://git@github.com/tznc/my-repo",
    ] {
      assert_eq!(
        managed_clone_path(root, url).expect(url),
        root.join("github.com/tznc/my-repo"),
        "{url}"
      );
    }
    assert_eq!(
      managed_clone_path(root, "tznc/my-repo").unwrap(),
      root.join("github.com/tznc/my-repo")
    );
  }

  #[test]
  fn managed_clone_path_rejects_what_is_not_a_repo_url() {
    let root = Path::new("/r");
    assert!(managed_clone_path(root, "/home/me/code/app").is_none());
    assert!(managed_clone_path(root, "https://github.com/../../etc").is_none());
    assert!(managed_clone_path(root, "").is_none());
  }

  #[test]
  fn clone_url_expands_owner_slash_name_to_github() {
    assert_eq!(
      clone_url("tznc/my-repo"),
      "https://github.com/tznc/my-repo.git"
    );
    assert_eq!(
      clone_url("git@github.com:a/b.git"),
      "git@github.com:a/b.git"
    );
  }

  #[test]
  fn finds_projects_that_hold_a_repo() {
    let conn = conn();
    let a = save(&conn, "A", &repos(&["/r/api", "/r/web"])).expect("a");
    save(&conn, "B", &repos(&["/r/ios"])).expect("b");
    let found: Vec<String> = projects_with_repo(&conn, "/r/api")
      .unwrap()
      .into_iter()
      .map(|p| p.id)
      .collect();
    assert_eq!(found, vec![a.id]);
    assert!(projects_with_repo(&conn, "/r/none").unwrap().is_empty());
  }

  /// `root` as a clone folder setting.
  fn tpl(root: &Path) -> String {
    root.display().to_string()
  }

  #[test]
  fn clone_path_nests_owner_and_repo_under_the_folder() {
    let got = clone_path("/code", "git@github.com:tznc/treq.git");
    assert_eq!(got, Some("/code/tznc/treq".into()));
    assert_eq!(
      clone_path(" /code/ ", "tznc/treq"),
      Some("/code/tznc/treq".into())
    );
  }

  #[test]
  fn clone_path_keeps_nested_groups_in_owner() {
    let got = clone_path("/c", "https://gitlab.com/a/b/c.git");
    assert_eq!(got, Some("/c/a/b/c".into()));
  }

  #[test]
  fn clone_path_expands_a_leading_tilde() {
    let home = std::env::var("HOME").unwrap();
    let got = clone_path("~/src", "tznc/treq").unwrap();
    assert_eq!(got, Path::new(&home).join("src/tznc/treq"));
  }

  #[test]
  fn clone_path_rejects_what_is_not_a_repo_url() {
    assert_eq!(clone_path("/c", "no such thing"), None);
  }

  #[test]
  fn clone_dir_reads_the_app_setting_else_the_default() {
    let dir = tempfile::TempDir::new().unwrap();
    let db = crate::db::Database::new(dir.path().join("app.db")).unwrap();
    db.init().unwrap();
    assert_eq!(clone_dir(&db), default_clone_dir());
    db.set_setting(CLONE_DIRECTORY_SETTING, "/x").unwrap();
    assert_eq!(clone_dir(&db), "/x");
    db.set_setting(CLONE_DIRECTORY_SETTING, "  ").unwrap();
    assert_eq!(clone_dir(&db), default_clone_dir());
  }

  #[test]
  fn ensure_repo_clones_into_the_folder_by_owner_and_repo() {
    let (_src, url) = local_origin();
    let root = tempfile::TempDir::new().unwrap();
    let (path, cloned) = ensure_repo(&url, &tpl(root.path()), &[]).unwrap();
    assert!(cloned);
    assert!(Path::new(&path).join("README.md").exists());
    assert!(path.starts_with(&tpl(root.path())), "{path}");
    assert!(path.ends_with("/owner/name"), "{path}");
  }

  fn app_db() -> (tempfile::TempDir, crate::db::Database) {
    let dir = tempfile::TempDir::new().unwrap();
    let db = crate::db::Database::new(dir.path().join("app.db")).unwrap();
    db.init().unwrap();
    (dir, db)
  }

  #[test]
  fn a_project_keeps_its_clone_dir_in_local_settings() {
    let (_dir, db) = app_db();
    let p = save(db.conn(), "a", &repos(&["/r/one"])).unwrap();
    assert_eq!(project_clone_dir(&db, &p.id).unwrap(), "");
    set_project_clone_dir(&db, &p.id, " /proj ").unwrap();
    assert_eq!(project_clone_dir(&db, &p.id).unwrap(), "/proj");
    // A project-scoped row of the local-only setting, apart from the app's.
    assert_eq!(
      db.get_project_setting(&p.id, CLONE_DIRECTORY_SETTING)
        .unwrap()
        .as_deref(),
      Some("/proj")
    );
    assert_eq!(db.get_setting(CLONE_DIRECTORY_SETTING).unwrap(), None);
    assert!(crate::core::config_sync::is_local_only_setting(
      CLONE_DIRECTORY_SETTING
    ));
    // The project row, which syncs, holds no folder.
    let row = get(db.conn(), &p.id).unwrap().unwrap();
    assert!(!format!("{row:?}").contains("/proj"));
  }

  #[test]
  fn setting_a_clone_dir_needs_an_existing_project() {
    let (_dir, db) = app_db();
    set_project_clone_dir(&db, "nope", "/x").expect_err("no such project");
  }

  #[test]
  fn ensure_repo_takes_an_existing_folder_as_is() {
    let dir = tempfile::TempDir::new().unwrap();
    let (path, cloned) = ensure_repo(dir.path().to_str().unwrap(), "/unused", &[]).unwrap();
    assert!(!cloned);
    assert_eq!(Path::new(&path), std::fs::canonicalize(dir.path()).unwrap());
  }

  #[test]
  fn ensure_repo_reuses_an_earlier_clone() {
    let root = tempfile::TempDir::new().unwrap();
    let dest = root.path().join("tznc/app");
    std::fs::create_dir_all(dest.join(".git")).unwrap();
    let (path, cloned) = ensure_repo("tznc/app", &tpl(root.path()), &[]).unwrap();
    assert!(!cloned, "no second clone");
    assert_eq!(Path::new(&path), dest);
  }

  #[test]
  fn ensure_repo_clones_a_url_once() {
    // A local bare repository stands in for the remote: no network.
    let src = tempfile::TempDir::new().unwrap();
    let work = src.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let git = |args: &[&str], dir: &Path| {
      let ok = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .unwrap()
        .success();
      assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"], &work);
    std::fs::write(work.join("README.md"), "hi").unwrap();
    git(&["add", "."], &work);
    git(&["commit", "-qm", "init"], &work);
    let url = format!("file://{}", work.display());
    // file:// URLs have no owner/name, so clone into an explicit layout.
    let root = tempfile::TempDir::new().unwrap();
    let spec = format!("{url}/x");
    assert!(managed_clone_path(root.path(), &spec).is_some());
    let dest = root.path().join("clone");
    crate::core::remote::clone_repository(&url, dest.to_str().unwrap()).unwrap();
    assert!(dest.join("README.md").exists());
  }

  /// A local git repository at `<tmp>/host/owner/name` with one commit,
  /// standing in for a remote: no network.
  fn local_origin() -> (tempfile::TempDir, String) {
    let src = tempfile::TempDir::new().unwrap();
    let work = src.path().join("host/owner/name");
    std::fs::create_dir_all(&work).unwrap();
    let git = |args: &[&str]| {
      let ok = std::process::Command::new("git")
        .args(args)
        .current_dir(&work)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .unwrap()
        .success();
      assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "hi").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "init"]);
    let url = format!("file://{}", work.display());
    (src, url)
  }

  #[test]
  fn ensure_repo_clones_a_url_under_root_then_reuses_it() {
    let (_src, url) = local_origin();
    let root = tempfile::TempDir::new().unwrap();
    let expected = clone_path(&tpl(root.path()), &url).unwrap();
    let (path, cloned) = ensure_repo(&url, &tpl(root.path()), &[]).unwrap();
    assert!(cloned);
    assert_eq!(Path::new(&path), expected);
    assert!(expected.join("README.md").exists());
    assert!(expected.starts_with(root.path()));
    let (again, cloned) = ensure_repo(&url, &tpl(root.path()), &[]).unwrap();
    assert!(!cloned, "the second call reuses the clone");
    assert_eq!(again, path);
  }

  #[test]
  fn ensure_repo_reuses_a_known_repo_with_the_same_origin() {
    let known = tempfile::TempDir::new().unwrap();
    let path = known.path().to_string_lossy().to_string();
    let git = |args: &[&str]| {
      assert!(std::process::Command::new("git")
        .args(args)
        .current_dir(&path)
        .status()
        .unwrap()
        .success());
    };
    git(&["init", "-q"]);
    git(&["remote", "add", "origin", "git@github.com:tznc/treq.git"]);
    let root = tempfile::TempDir::new().unwrap();
    let other = "/no/such/repo".to_string();
    let (got, cloned) =
      ensure_repo("tznc/treq", &tpl(root.path()), &[other, path.clone()]).unwrap();
    assert!(!cloned, "no clone for a repo treq already has");
    assert_eq!(got, path);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
  }

  #[test]
  fn all_repos_lists_local_repos_of_saved_and_draft_projects_once() {
    let conn = conn();
    save(&conn, "a", &repos(&["/r/one", "/r/two"])).unwrap();
    draft(&conn, &repos(&["/r/two", "/r/three"])).unwrap();
    let mut got = all_repos(&conn).unwrap();
    got.sort();
    assert_eq!(got, repos(&["/r/one", "/r/three", "/r/two"]));
  }

  #[test]
  fn ensure_repo_rejects_what_is_neither_folder_nor_url() {
    let root = tempfile::TempDir::new().unwrap();
    let err = ensure_repo("no such thing", &tpl(root.path()), &[]).unwrap_err();
    assert!(err.contains("not a folder or a repository URL"), "{err}");
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
  }

  #[test]
  fn ensure_repo_trims_a_folder_spec() {
    let dir = tempfile::TempDir::new().unwrap();
    let spec = format!("  {}  ", dir.path().display());
    let (path, cloned) = ensure_repo(&spec, "/unused", &[]).unwrap();
    assert!(!cloned);
    assert_eq!(Path::new(&path), std::fs::canonicalize(dir.path()).unwrap());
  }

  #[test]
  fn ensure_repo_fails_when_the_clone_fails() {
    let root = tempfile::TempDir::new().unwrap();
    let missing = tempfile::TempDir::new().unwrap();
    let url = format!("file://{}/host/owner/gone", missing.path().display());
    let (result, dest) = (
      ensure_repo(&url, &tpl(root.path()), &[]),
      clone_path(&tpl(root.path()), &url).unwrap(),
    );
    result.unwrap_err();
    assert!(!dest.join(".git").exists());
  }

  #[test]
  fn overview_lists_an_existing_repo_without_workspaces() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().to_string_lossy().to_string();
    let project = Project {
      id: "p".into(),
      name: "P".into(),
      repos: vec![path.clone(), "/definitely/missing".into()],
      created_at: String::new(),
      last_opened_at: String::new(),
      prompt: String::new(),
      context_paths: Vec::new(),
      draft: false,
      org_id: None,
    };
    let overview = overview(&project);
    crate::local_db::release_connections_under(dir.path());
    assert_eq!(overview.len(), 2);
    assert_eq!(overview[0].path, path);
    assert!(overview[0].exists);
    assert!(overview[0].workspaces.is_empty());
    assert!(!overview[1].exists);
  }

  #[test]
  fn repo_stats_of_a_plain_folder_counts_workspace_bytes_only() {
    let dir = tempfile::TempDir::new().unwrap();
    let ws = dir.path().join(".treq/workspaces/a");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("f"), vec![0u8; 42]).unwrap();
    let stats = repo_stats(dir.path().to_str().unwrap(), None);
    crate::local_db::release_connections_under(dir.path());
    assert_eq!(stats.workspace_bytes, 42);
    assert_eq!(stats.workspaces, 0);
    assert_eq!(stats.archived, 0);
    assert!(stats.commit_times.is_empty());
    assert_eq!(stats.open_issues, None);
    assert_eq!(stats.open_prs, None);
  }

  #[test]
  fn repo_stats_reads_commit_times_of_a_repo() {
    let repo = crate::test_repo::TestRepo::new().unwrap();
    let stats = repo_stats(&repo.repo_path, None);
    assert!(!stats.commit_times.is_empty(), "{stats:?}");
    assert_eq!(stats.workspaces, 0);
  }

  #[test]
  fn repo_stats_reuses_github_counts_and_size_read_just_before() {
    let dir = tempfile::TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    let ws = dir.path().join(".treq/workspaces/a");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("f"), vec![0u8; 42]).unwrap();
    let reads = std::cell::Cell::new(0);
    let counts = |_: &str| {
      reads.set(reads.get() + 1);
      (Some((3, false)), Some((1, false)))
    };

    let first = repo_stats_with(repo, Some("o/r"), counts);
    std::fs::write(ws.join("g"), vec![0u8; 8]).unwrap();
    let second = repo_stats_with(repo, Some("o/r"), counts);
    crate::local_db::release_connections_under(dir.path());

    assert_eq!(reads.get(), 1);
    assert_eq!(second.open_issues, Some((3, false)));
    assert_eq!(second.open_prs, Some((1, false)));
    assert_eq!(second.workspace_bytes, first.workspace_bytes);
  }

  #[test]
  fn repo_stats_sizes_again_when_a_workspace_is_added() {
    let dir = tempfile::TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    let ws = dir.path().join(".treq/workspaces/a");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("f"), vec![0u8; 42]).unwrap();
    let first = repo_stats_with(repo, None, |_| (None, None));

    std::fs::write(ws.join("g"), vec![0u8; 8]).unwrap();
    crate::local_db::add_workspace(repo, "a".into(), "a".into(), "a".into(), None, None, None)
      .unwrap();
    let second = repo_stats_with(repo, None, |_| (None, None));
    crate::local_db::release_connections_under(dir.path());

    assert_eq!(first.workspace_bytes, 42);
    assert_eq!(second.workspace_bytes, 50);
  }

  #[cfg(unix)]
  #[test]
  fn dir_size_does_not_follow_symlinks() {
    let dir = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    std::fs::write(outside.path().join("big"), vec![0u8; 1000]).unwrap();
    std::fs::write(dir.path().join("small"), vec![0u8; 10]).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
    assert_eq!(dir_size(dir.path()), 10);
  }

  #[test]
  fn add_repo_says_whether_the_repository_was_new() {
    let conn = conn();
    let p = save(&conn, "P", &repos(&["/r/web"])).unwrap();
    assert!(add_repo(&conn, &p.id, "/r/api").unwrap());
    assert!(!add_repo(&conn, &p.id, "/r/api").unwrap());
    assert!(!add_repo(&conn, &p.id, "/r/web").unwrap());
  }

  #[test]
  fn reads_a_remote_repository_key() {
    assert_eq!(
      remote_repo("ssh:ep-1:gen3:/srv/app"),
      Some(RemoteRepoRef {
        endpoint_id: "ep-1".into(),
        generation: 3,
        path: "/srv/app".into(),
      })
    );
    // An endpoint id may hold colons; the path follows the generation.
    let odd = remote_repo("ssh:a:b:gen0:~/x:gen1:y").unwrap();
    assert_eq!(
      (odd.endpoint_id.as_str(), odd.path.as_str()),
      ("a:b", "~/x:gen1:y")
    );
    assert_eq!(
      odd.saved_id(),
      crate::core::remote_records::repository_id("a:b", 0, "~/x:gen1:y")
    );
  }

  #[test]
  fn local_paths_are_not_remote_keys() {
    assert_eq!(remote_repo("/r/web"), None);
    assert_eq!(remote_repo("ssh:nogen"), None);
    assert_eq!(remote_repo("ssh:ep:genx:/p"), None);
  }

  #[test]
  fn overview_names_the_host_of_a_remote_repository() {
    let project = Project {
      id: "p".into(),
      name: "P".into(),
      repos: repos(&["ssh:ep-1:gen0:/srv/app"]),
      created_at: String::new(),
      last_opened_at: String::new(),
      prompt: String::new(),
      context_paths: Vec::new(),
      draft: false,
      org_id: None,
    };
    let repo = &overview(&project)[0];
    assert_eq!(repo.path, "/srv/app");
    assert_eq!(
      repo.remote,
      Some(RemoteOverview {
        host: "ep-1".into(),
        path: "/srv/app".into()
      })
    );
  }

  #[test]
  fn window_for_project_is_none_without_windows() {
    assert_eq!(window_for_project(&[], "p1", |_| true), None);
  }

  #[test]
  fn window_for_project_ignores_unsaved_windows() {
    let windows = vec![("main".to_string(), None), ("w2".to_string(), None)];
    assert_eq!(window_for_project(&windows, "", |_| true), None);
  }

  #[test]
  fn overview_lists_missing_repos_without_workspaces() {
    let project = Project {
      id: "p".into(),
      name: "P".into(),
      repos: repos(&["/definitely/missing/repo"]),
      created_at: String::new(),
      last_opened_at: String::new(),
      prompt: String::new(),
      context_paths: Vec::new(),
      draft: false,
      org_id: None,
    };
    let overview = overview(&project);
    assert_eq!(overview.len(), 1);
    assert!(!overview[0].exists && overview[0].workspaces.is_empty());
  }

  #[test]
  fn dir_size_adds_up_nested_files() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
    std::fs::write(dir.path().join("a/one"), vec![0u8; 100]).unwrap();
    std::fs::write(dir.path().join("a/b/two"), vec![0u8; 50]).unwrap();
    assert_eq!(dir_size(dir.path()), 150);
    assert_eq!(dir_size(&dir.path().join("missing")), 0);
  }

  #[test]
  fn suggests_name_from_repo_folders() {
    assert_eq!(
      suggested_name(&repos(&["/r/web", "/code/api/"])),
      "web + api"
    );
  }

  #[test]
  fn suggests_fallback_name_without_repos() {
    assert_eq!(suggested_name(&[]), "Untitled project");
  }

  #[test]
  fn suggests_fallback_name_for_blank_repo_paths() {
    assert_eq!(suggested_name(&repos(&["", "  "])), "Untitled project");
    assert_eq!(suggested_name(&repos(&["", "/r/web"])), "web");
  }

  #[test]
  fn closing_unsaved_project_prompts_to_save() {
    assert_eq!(
      close_action(None, &repos(&["/r/web", "/r/api"])),
      CloseAction::PromptSave {
        suggested_name: "web + api".to_string()
      }
    );
  }

  #[test]
  fn closing_saved_project_just_closes() {
    assert_eq!(
      close_action(Some("p1"), &repos(&["/r/web"])),
      CloseAction::Close
    );
  }

  #[test]
  fn closing_unsaved_single_repo_just_closes() {
    assert_eq!(close_action(None, &repos(&["/r/web"])), CloseAction::Close);
  }

  #[test]
  fn closing_window_without_repos_just_closes() {
    assert_eq!(close_action(None, &[]), CloseAction::Close);
  }

  #[test]
  fn finds_window_already_showing_project() {
    let windows = vec![
      ("main".to_string(), None),
      ("treq-1".to_string(), Some("p1".to_string())),
    ];
    assert_eq!(window_for_project(&windows, "p1", |_| true), Some("treq-1"));
    assert_eq!(window_for_project(&windows, "p2", |_| true), None);
  }
}

#[cfg(test)]
mod proptests {
  use super::*;
  use crate::test_repo::proptest_config;
  use proptest::prelude::*;
  use std::collections::BTreeMap;
  use std::path::Component;

  fn conn() -> Connection {
    let conn = Connection::open_in_memory().expect("open");
    init(&conn).expect("init");
    conn
  }

  /// Names a user might type: plain, unicode, whitespace-only, very long.
  fn name() -> impl Strategy<Value = String> {
    prop_oneof![
      3 => "[a-zA-Z0-9 ._-]{0,12}",
      2 => "\\PC{0,8}",
      1 => prop::sample::select(vec![
        "", "   ", "\t\n", " Checkout ", "日本語", "🚀 launch", "\u{200b}", "é\u{301}",
        "\u{202e}rtl", "a + b", "'; DROP TABLE projects; --",
      ])
      .prop_map(str::to_string),
      1 => (1usize..2000).prop_map(|n| "x".repeat(n)),
    ]
  }

  /// A small pool so the same repository comes up again.
  fn repo() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
      "/r/web",
      "/r/api",
      "/r/web/",
      "/r/ünï 日本",
      "C:\\code\\api",
      "/r/a b",
    ])
    .prop_map(str::to_string)
  }

  #[derive(Debug, Clone)]
  enum Op {
    Save(String, Vec<String>),
    Rename(usize, String),
    AddRepo(usize, String),
    RemoveRepo(usize, String),
    Delete(usize),
    SetContext(usize, String, Vec<String>),
    MarkOpened(usize),
    /// An operation on an id no project has.
    Unknown(String),
  }

  fn op() -> impl Strategy<Value = Op> {
    let paths = || prop::collection::vec(prop_oneof![repo(), name()], 0..4);
    prop_oneof![
      3 => (name(), prop::collection::vec(repo(), 0..4)).prop_map(|(n, r)| Op::Save(n, r)),
      2 => (any::<usize>(), name()).prop_map(|(i, n)| Op::Rename(i, n)),
      2 => (any::<usize>(), repo()).prop_map(|(i, r)| Op::AddRepo(i, r)),
      2 => (any::<usize>(), repo()).prop_map(|(i, r)| Op::RemoveRepo(i, r)),
      1 => any::<usize>().prop_map(Op::Delete),
      2 => (any::<usize>(), name(), paths()).prop_map(|(i, p, c)| Op::SetContext(i, p, c)),
      1 => any::<usize>().prop_map(Op::MarkOpened),
      1 => name().prop_map(Op::Unknown),
    ]
  }

  #[derive(Debug, Clone, PartialEq)]
  struct Model {
    name: String,
    repos: Vec<String>,
    prompt: String,
    paths: Vec<String>,
  }

  fn pick(model: &BTreeMap<String, Model>, i: usize) -> Option<String> {
    (!model.is_empty()).then(|| {
      model
        .keys()
        .nth(i % model.len())
        .cloned()
        .expect("in range")
    })
  }

  fn dedup(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
      if !out.contains(&item) {
        out.push(item);
      }
    }
    out
  }

  /// Applies `op` to the model, returning whether the store must accept it.
  fn apply(model: &mut BTreeMap<String, Model>, conn: &Connection, op: &Op) {
    match op {
      Op::Save(name, repos) => {
        let result = save(conn, name, repos);
        let valid = !name.trim().is_empty() && !repos.is_empty();
        assert_eq!(result.is_ok(), valid, "save {name:?} {repos:?}: {result:?}");
        if let Ok(project) = result {
          model.insert(
            project.id,
            Model {
              name: name.trim().to_string(),
              repos: dedup(repos.iter().cloned()),
              prompt: String::new(),
              paths: Vec::new(),
            },
          );
        }
      }
      Op::Rename(i, name) => {
        let Some(id) = pick(model, *i) else { return };
        let result = rename(conn, &id, name);
        assert_eq!(result.is_ok(), !name.trim().is_empty(), "{result:?}");
        if result.is_ok() {
          model.get_mut(&id).unwrap().name = name.trim().to_string();
        }
      }
      Op::AddRepo(i, repo) => {
        let Some(id) = pick(model, *i) else { return };
        add_repo(conn, &id, repo).expect("add repo");
        let m = model.get_mut(&id).unwrap();
        if !m.repos.contains(repo) {
          m.repos.push(repo.clone());
        }
      }
      Op::RemoveRepo(i, repo) => {
        let Some(id) = pick(model, *i) else { return };
        remove_repo(conn, &id, repo).expect("remove repo");
        model.get_mut(&id).unwrap().repos.retain(|r| r != repo);
      }
      Op::Delete(i) => {
        let Some(id) = pick(model, *i) else { return };
        delete(conn, &id).expect("delete");
        model.remove(&id);
      }
      Op::SetContext(i, prompt, paths) => {
        let Some(id) = pick(model, *i) else { return };
        set_context(conn, &id, prompt, paths).expect("set context");
        let m = model.get_mut(&id).unwrap();
        m.prompt = prompt.trim().to_string();
        m.paths = dedup(
          paths
            .iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty()),
        );
      }
      Op::MarkOpened(i) => {
        let Some(id) = pick(model, *i) else { return };
        mark_opened(conn, &id).expect("mark opened");
      }
      Op::Unknown(name) => {
        let id = "no-such-project";
        rename(conn, id, &format!("{name}x")).unwrap_err();
        add_repo(conn, id, "/r/web").unwrap_err();
        remove_repo(conn, id, "/r/web").unwrap_err();
        set_context(conn, id, name, &[]).unwrap_err();
        mark_opened(conn, id).unwrap_err();
        assert_eq!(get(conn, id).unwrap(), None);
        delete(conn, id).expect("deleting nothing is fine");
      }
    }
  }

  fn check(model: &BTreeMap<String, Model>, conn: &Connection) {
    let listed = list(conn).expect("list");
    assert_eq!(listed.len(), model.len());
    // Most recently opened first, then by name.
    for pair in listed.windows(2) {
      assert!(
        (pair[0].last_opened_at.as_str(), &pair[1].name)
          >= (pair[1].last_opened_at.as_str(), &pair[0].name),
        "out of order: {pair:?}"
      );
    }
    for project in &listed {
      let m = model
        .get(&project.id)
        .expect("listed project is in the model");
      let got = get(conn, &project.id).unwrap().expect("get");
      assert_eq!(&got, project);
      assert_eq!(
        (&got.name, &got.repos, &got.prompt, &got.context_paths),
        (&m.name, &m.repos, &m.prompt, &m.paths)
      );
      assert!(got.created_at <= got.last_opened_at);
    }
    for (id, m) in model {
      for repo in &m.repos {
        assert!(projects_with_repo(conn, repo)
          .unwrap()
          .iter()
          .any(|p| &p.id == id));
      }
    }
  }

  proptest! {
    #![proptest_config(proptest_config(32))]

    /// Any sequence of project writes leaves the store equal to a simple
    /// in-memory model.
    #[test]
    fn project_store_follows_the_model(ops in prop::collection::vec(op(), 1..25)) {
      let conn = conn();
      let mut model = BTreeMap::new();
      for op in &ops {
        apply(&mut model, &conn, op);
        check(&model, &conn);
      }
    }

    #[test]
    fn suggested_name_is_never_empty(repos in prop::collection::vec(
      prop_oneof![repo(), name(), Just("/".to_string()), Just(String::new())], 0..4)
    ) {
      prop_assert!(!suggested_name(&repos).trim().is_empty(), "{:?}", suggested_name(&repos));
    }

    /// Only an unsaved project of two or more repositories asks to save.
    #[test]
    fn close_action_prompts_only_for_unsaved_multi_repo(
      saved in any::<bool>(),
      repos in prop::collection::vec(repo(), 0..5),
    ) {
      let id = saved.then_some("p1");
      let action = close_action(id, &repos);
      if !saved && repos.len() >= 2 {
        prop_assert_eq!(action, CloseAction::PromptSave { suggested_name: suggested_name(&repos) });
      } else {
        prop_assert_eq!(action, CloseAction::Close);
      }
    }

    /// Whatever the spec, Treq's clone of it stays under the clones root.
    #[test]
    fn managed_clone_path_stays_under_root(spec in prop_oneof![
      2 => "[a-z]{1,4}(://|@|:)?[a-z.@:/]{0,6}(\\.\\./|/\\.\\.|//|/)[a-z./]{0,8}",
      2 => "\\PC{0,16}",
      1 => prop::sample::select(vec![
        "../../etc/passwd", "https://h/../../x", "https://h/o/..", "git@h:../../x",
        "git@h:/etc/passwd", "ssh://git@h//abs/olute", "/abs/o/n", "C:\\x\\y\\z",
        "https://h/o/n/..", "https://h/./o/n", "https://日本/ö/ñ.git", "file:///etc/passwd",
        "https://h/o/n%2F..", "a/b", "../b", "a/..", "https://h/o/..git", ":/a/b/c",
      ]).prop_map(str::to_string),
    ]) {
      let root = Path::new("/clones/root");
      if let Some(path) = managed_clone_path(root, &spec) {
        prop_assert!(path.starts_with(root), "{spec:?} -> {path:?}");
        let below = path.strip_prefix(root).unwrap();
        prop_assert!(
          below.components().all(|c| matches!(c, Component::Normal(_))),
          "{spec:?} -> {path:?}"
        );
        prop_assert!(below.components().count() >= 3, "{spec:?} -> {path:?}");
      }
      // owner/name expands to GitHub, and nothing else is rewritten.
      let url = clone_url(&spec);
      prop_assert!(url == spec.trim() || url.starts_with("https://github.com/"), "{url}");
    }
  }
}
