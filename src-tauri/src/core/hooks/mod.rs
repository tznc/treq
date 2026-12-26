//! Lua hooks: a user's scripts in `<repo>/.treq/hooks/*.lua` and
//! `<app data>/hooks/*.lua`, run around what happens to workspaces, commits,
//! pushes, agents, checks and pull requests.
//!
//! [`before`] runs in the operation, ahead of any repository lock, and can
//! change its values or stop it. [`after`] queues the event and returns. One
//! thread per repository runs the queue, so a slow hook never holds up or
//! fails the operation.
//!
//! The repository's own scripts run only while their contents match the
//! digest the user approved ([`loader`]).

pub mod events;
pub mod loader;
mod run_log;

#[cfg(desktop)]
mod actions;
#[cfg(desktop)]
mod engine;
#[cfg(desktop)]
mod queue;
#[cfg(desktop)]
mod runtime;
#[cfg(desktop)]
pub mod test_run;

#[cfg(desktop)]
pub use engine::{
  active, after, after_moved, before, branch_tip, collect_warnings, drain, on_unapproved, rebased,
  take_warnings,
};
#[cfg(desktop)]
pub(crate) use runtime::check_syntax;

pub use run_log::{recent as recent_logs, JOB_ID as LOG_JOB_ID};

/// The editor type definitions `treq hooks types` prints.
pub const TYPE_DEFINITIONS: &str = include_str!("treq.d.luau");

/// Phones run no hooks: Luau is not built for them.
#[cfg(not(desktop))]
mod stub {
  use serde_json::{Map, Value};

  pub fn active(_repo: &str) -> bool {
    false
  }

  pub fn before(_repo: &str, _event: &str, _payload: Value) -> Result<Map<String, Value>, String> {
    Ok(Map::new())
  }

  pub fn after(_repo: &str, _event: &'static str, _payload: Value) {}

  pub fn after_moved(_repo: &str, _event: Option<&'static str>, _workspace_id: i64) {}

  pub fn branch_tip(_repo: &str, _path: &str, _branch: &str) -> Option<String> {
    None
  }

  pub fn rebased(_repo: &str, _path: &str, _workspace: &super::Workspace, _was: Option<String>) {}
}
#[cfg(not(desktop))]
pub use stub::{active, after, after_moved, before, branch_tip, rebased};

use crate::local_db::Workspace;
use serde_json::{json, Value};

/// The `workspace` table a script sees.
pub fn workspace_value(workspace: &Workspace) -> Value {
  let metadata = crate::core::workspaces::parse_workspace_metadata(workspace.metadata.as_deref());
  json!({
    "id": workspace.id,
    "branch": workspace.branch_name,
    "title": workspace.title,
    "description": workspace.description,
    "target": workspace.target_branch,
    "path": crate::auto_rebase::get_full_workspace_path(workspace),
    "archived": workspace.archived,
    "issue": issue_value(&metadata),
  })
}

/// The issue a workspace was made for: Linear's, else the tracker's.
pub fn issue_value(metadata: &crate::core::workspaces::WorkspaceMetadata) -> Value {
  let (key, url, title) = if metadata.linear_issue_key.is_some() {
    (
      &metadata.linear_issue_key,
      &metadata.linear_issue_url,
      &metadata.linear_issue_title,
    )
  } else {
    (
      &metadata.tracker_item_key,
      &metadata.tracker_item_url,
      &metadata.tracker_item_title,
    )
  };
  match key {
    Some(key) => json!({ "key": key, "url": url, "title": title }),
    None => Value::Null,
  }
}

/// [`after`] for an event about one workspace, read now: the row may be gone
/// by the time its hooks run.
pub fn after_workspace(repo: &str, event: &'static str, workspace_id: i64, mut payload: Value) {
  if !active(repo) {
    return;
  }
  match crate::local_db::get_workspace_by_id(repo, workspace_id) {
    Ok(Some(workspace)) => {
      payload["workspace"] = workspace_value(&workspace);
      after(repo, event, payload);
    }
    Ok(None) => {}
    Err(error) => log::warn!("hooks: reading workspace {workspace_id} for {event}: {error}"),
  }
}
