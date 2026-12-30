//! `treq agent link` and `treq agent unlink`: the workspaces and home
//! repositories the session in this terminal works on.

use super::{args::Matches, log_cli_error};
use crate::core::sessions;
use crate::local_db::{self, SessionLink};

/// Runs `treq agent link` (`link`) or `treq agent unlink`; false on an error.
pub(super) fn handle(matches: &Matches, link: bool) -> bool {
  let result = super::detect_repo_path().and_then(|here| {
    let target = super::resolve_command_repo(matches)?;
    let mut repos = vec![here.clone()];
    repos.extend(super::repos_alongside(&here));
    let pty = crate::send_dispatch::pty_session_id_from_env();
    let names: Vec<String> = matches
      .args
      .get("workspaces")
      .and_then(|arg| arg.value.as_array())
      .into_iter()
      .flatten()
      .filter_map(|name| name.as_str().map(str::to_string))
      .collect();
    run(&repos, pty.as_deref(), &target, &names, link)
  });
  match result {
    Ok(text) => {
      print!("{text}");
      true
    }
    Err(error) => {
      log_cli_error(&format!("Error: {error}"));
      false
    }
  }
}

/// Links the session of terminal `pty` to the workspaces `names` of `target`
/// (`.` is its home), or unlinks it, and says what it then works on. `repos`
/// are the repositories the session may belong to.
fn run(
  repos: &[String],
  pty: Option<&str>,
  target: &str,
  names: &[String],
  link: bool,
) -> Result<String, String> {
  let (repo, id) = pty
    .and_then(|pty| sessions::session_of_pty(repos, pty))
    .ok_or("this works only in a terminal treq launched for an agent")?;
  // Every name resolves before any link changes.
  let links = names
    .iter()
    .map(|name| {
      let workspace_id = match name.as_str() {
        "." => None,
        name => Some(
          local_db::get_workspace_by_branch(target, name)?
            .ok_or_else(|| format!("workspace '{name}' not found in {target}"))?
            .id,
        ),
      };
      Ok(SessionLink::place(target, workspace_id))
    })
    .collect::<Result<Vec<_>, String>>()?;
  for (name, target) in names.iter().zip(&links) {
    if link {
      local_db::link_session(&repo, id, target)?;
    } else if !local_db::unlink_session(&repo, id, target)? {
      return Err(format!(
        "this session is not linked to '{name}' (where it started always stays)"
      ));
    }
  }
  describe(&repo, id)
}

fn describe(repo: &str, id: i64) -> Result<String, String> {
  let session = sessions::list_sessions(repo)?
    .into_iter()
    .find(|session| session.id == id)
    .ok_or("this session is no longer listed")?;
  let mut text = String::from("This session works on:\n");
  for link in session.linked(repo) {
    let (repo, name) = match link {
      SessionLink::Home { repo_path } => (repo_path, "home repository".to_string()),
      // A deleted workspace is left out.
      SessionLink::Workspace { repo_path, id } => {
        match local_db::get_workspace_by_id(&repo_path, id)? {
          Some(workspace) => (repo_path, workspace.branch_name),
          None => continue,
        }
      }
      SessionLink::LinearIssue { key } => ("Linear".to_string(), key),
      SessionLink::GithubIssue { repo, number } => (repo, format!("#{number}")),
    };
    let repo = repo.rsplit('/').next().unwrap_or_default();
    text.push_str(&format!("  {repo}: {name}\n"));
  }
  Ok(text)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::core::agent_launch::agent_pty_id;
  use tempfile::TempDir;

  fn repo(dir: &TempDir, name: &str, branches: &[&str]) -> String {
    let repo = dir.path().join(name).to_string_lossy().to_string();
    for branch in branches {
      let path = format!("{repo}/.treq/workspaces/{branch}");
      let (name, branch) = (branch.to_string(), branch.to_string());
      local_db::add_workspace(&repo, name, path, branch, None, None, None).unwrap();
    }
    repo
  }

  fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
  }

  #[test]
  fn links_and_unlinks_workspaces_across_repositories() {
    let dir = TempDir::new().unwrap();
    let (app, lib) = (
      repo(&dir, "app", &["start", "api"]),
      repo(&dir, "lib", &["ui"]),
    );
    let start = local_db::get_workspace_by_branch(&app, "start")
      .unwrap()
      .map(|w| w.id);
    let id = local_db::add_session(&app, start, "Claude".into()).unwrap();
    let pty = agent_pty_id(&app, id);
    // Run from the library, so the session's repository is one alongside.
    let repos = [lib.clone(), app.clone()];

    run(&repos, Some(&pty), &app, &names(&["api"]), true).unwrap();
    let text = run(&repos, Some(&pty), &lib, &names(&["ui", "."]), true).unwrap();
    assert_eq!(
      text,
      "This session works on:\n  app: start\n  app: api\n  lib: ui\n  lib: home repository\n"
    );
    let text = run(&repos, Some(&pty), &lib, &names(&["ui", "."]), false).unwrap();
    assert_eq!(text, "This session works on:\n  app: start\n  app: api\n");
  }

  #[test]
  fn an_unknown_workspace_links_nothing() {
    let dir = TempDir::new().unwrap();
    let app = repo(&dir, "app", &["api"]);
    let id = local_db::add_session(&app, None, "Claude".into()).unwrap();
    let (repos, pty) = ([app.clone()], agent_pty_id(&app, id));
    let error = run(&repos, Some(&pty), &app, &names(&["api", "nope"]), true).unwrap_err();
    assert!(error.contains("'nope' not found"), "{error}");
    assert!(sessions::list_sessions(&app).unwrap()[0].links.is_empty());
  }

  #[test]
  fn keeps_the_workspace_the_session_started_in() {
    let dir = TempDir::new().unwrap();
    let app = repo(&dir, "app", &[]);
    let id = local_db::add_session(&app, None, "Claude".into()).unwrap();
    let (repos, pty) = ([app.clone()], agent_pty_id(&app, id));
    let error = run(&repos, Some(&pty), &app, &names(&["."]), false).unwrap_err();
    assert!(error.contains("always stays"), "{error}");
  }

  #[test]
  fn needs_an_agent_terminal() {
    let repos = ["/src/app".to_string()];
    for pty in [None, Some("shell-1"), Some("session-zzz-1")] {
      let error = run(&repos, pty, "/src/app", &[], true).unwrap_err();
      assert!(
        error.contains("only in a terminal treq launched"),
        "{pty:?}: {error}"
      );
    }
  }
}
