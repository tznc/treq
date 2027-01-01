//! `treq agent link` and `treq agent unlink`: the workspaces, home
//! repositories, issues and pull requests the session in this terminal works
//! on.

use super::{args::Matches, log_cli_error};
use crate::core::{github_cli, sessions};
use crate::local_db::{self, SessionLink};

/// The links a command names, as typed.
#[derive(Default)]
struct Asked {
  /// Branch names; `.` is the home repository.
  workspaces: Vec<String>,
  linear: Vec<String>,
  github_issues: Vec<String>,
  github_prs: Vec<String>,
}

/// Runs `treq agent link` (`link`) or `treq agent unlink`; false on an error.
pub(super) fn handle(matches: &Matches, link: bool) -> bool {
  let result = super::detect_repo_path().and_then(|here| {
    let target = super::resolve_command_repo(matches)?;
    let mut repos = vec![here.clone()];
    repos.extend(super::repos_alongside(&here));
    let pty = crate::send_dispatch::pty_session_id_from_env();
    let values = |arg: &str| -> Vec<String> {
      let values = matches.args.get(arg).and_then(|arg| arg.value.as_array());
      let values = values.into_iter().flatten().filter_map(|v| v.as_str());
      values.map(str::to_string).collect()
    };
    let asked = Asked {
      workspaces: values("workspaces"),
      linear: values("linear-issue"),
      github_issues: values("github-issue"),
      github_prs: values("github-pr"),
    };
    run(&repos, pty.as_deref(), &target, &asked, link)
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

/// Links the session of terminal `pty` to what is `asked`, or unlinks it, and
/// says what it then works on. `target` has the workspaces, and `repos` are the
/// repositories the session may belong to.
fn run(
  repos: &[String],
  pty: Option<&str>,
  target: &str,
  asked: &Asked,
  link: bool,
) -> Result<String, String> {
  let (repo, id) = pty
    .and_then(|pty| sessions::session_of_pty(repos, pty))
    .ok_or("this works only in a terminal treq launched for an agent")?;
  // Every name resolves before any link changes.
  let places = asked.workspaces.iter().map(|name| {
    let workspace_id = match name.as_str() {
      "." => None,
      name => Some(
        local_db::get_workspace_by_branch(target, name)?
          .ok_or_else(|| format!("workspace '{name}' not found in {target}"))?
          .id,
      ),
    };
    Ok((name, SessionLink::place(target, workspace_id)))
  });
  let own = || match github_cli::remote(target)? {
    Some(remote) => Ok(remote.full_name),
    None => Err(format!(
      "{target} has no GitHub remote: use owner/repo#number"
    )),
  };
  let linear = asked.linear.iter().map(|key| Ok((key, linear_issue(key)?)));
  let issues = asked.github_issues.iter().map(|item| {
    let (repo, number) = github_number(item, own)?;
    Ok((item, SessionLink::GithubIssue { repo, number }))
  });
  let prs = asked.github_prs.iter().map(|item| {
    let (repo, number) = github_number(item, own)?;
    Ok((item, SessionLink::GithubPr { repo, number }))
  });
  let links = places
    .chain(linear)
    .chain(issues)
    .chain(prs)
    .collect::<Result<Vec<_>, String>>()?;
  for (name, target) in &links {
    if link {
      local_db::link_session(&repo, id, target)?;
    } else if !local_db::unlink_session(&repo, id, target)? {
      let hint = match target.as_place() {
        Some(_) => " (where it started always stays)",
        None => "",
      };
      return Err(format!("this session is not linked to '{name}'{hint}"));
    }
  }
  describe(&repo, id)
}

/// The Linear issue `key` (ENG-12, in any case).
fn linear_issue(key: &str) -> Result<SessionLink, String> {
  let all = |part: &str, ok: fn(&char) -> bool| !part.is_empty() && part.chars().all(|c| ok(&c));
  match key.split_once('-') {
    Some((team, number))
      if all(team, char::is_ascii_alphanumeric) && all(number, char::is_ascii_digit) =>
    {
      let key = key.to_ascii_uppercase();
      Ok(SessionLink::LinearIssue { key })
    }
    _ => Err(format!("'{key}' is not a Linear issue key, such as ENG-12")),
  }
}

/// The repository and number of the GitHub issue or PR `item`:
/// owner/repo#number, or a number alone in the repository `own` gives.
fn github_number(
  item: &str,
  own: impl Fn() -> Result<String, String>,
) -> Result<(String, i64), String> {
  let bad = || format!("'{item}' is not a GitHub issue or PR: use a number or owner/repo#number");
  let (repo, number) = item.split_once('#').unwrap_or(("", item));
  let number = number
    .parse()
    .ok()
    .filter(|n: &i64| *n > 0)
    .ok_or_else(bad)?;
  let repo = match repo.split('/').collect::<Vec<_>>()[..] {
    [""] => own()?,
    [owner, name] if !owner.is_empty() && !name.is_empty() => repo.to_string(),
    _ => return Err(bad()),
  };
  Ok((repo, number))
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
      SessionLink::LinearIssue { key } => ("linear-issue".to_string(), key),
      SessionLink::GithubIssue { repo, number } => {
        ("github-issue".to_string(), format!("{repo}#{number}"))
      }
      SessionLink::GithubPr { repo, number } => {
        ("github-pr".to_string(), format!("{repo}#{number}"))
      }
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

  fn names(names: &[&str]) -> Asked {
    Asked {
      workspaces: names.iter().map(|n| n.to_string()).collect(),
      ..Asked::default()
    }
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
  fn links_and_unlinks_issues_and_prs() {
    let dir = TempDir::new().unwrap();
    let app = repo(&dir, "app", &[]);
    let id = local_db::add_session(&app, None, "Claude".into()).unwrap();
    let (repos, pty) = ([app.clone()], agent_pty_id(&app, id));
    let asked = Asked {
      linear: vec!["eng-12".into()],
      github_issues: vec!["acme/web#8".into()],
      github_prs: vec!["acme/web#9".into()],
      ..Asked::default()
    };
    let text = run(&repos, Some(&pty), &app, &asked, true).unwrap();
    assert_eq!(
      text,
      "This session works on:\n  app: home repository\n  linear-issue: ENG-12\n  github-issue: acme/web#8\n  github-pr: acme/web#9\n"
    );
    let text = run(&repos, Some(&pty), &app, &asked, false).unwrap();
    assert_eq!(text, "This session works on:\n  app: home repository\n");
    let error = run(&repos, Some(&pty), &app, &asked, false).unwrap_err();
    assert_eq!(error, "this session is not linked to 'eng-12'");
  }

  #[test]
  fn reads_a_github_number_in_the_repository_it_runs_in() {
    let own = || Ok("acme/api".to_string());
    let at = |repo: &str, number| (repo.to_string(), number);
    assert_eq!(github_number("7", own), Ok(at("acme/api", 7)));
    assert_eq!(github_number("#7", own), Ok(at("acme/api", 7)));
    assert_eq!(github_number("acme/web#8", own), Ok(at("acme/web", 8)));
    for bad in [
      "",
      "0",
      "x",
      "web#8",
      "acme/web",
      "a/b/c#1",
      "acme/web#x",
      "/web#8",
    ] {
      github_number(bad, own).unwrap_err();
    }
  }

  #[test]
  fn takes_only_a_linear_issue_key() {
    for bad in ["", "12", "ENG", "ENG-", "-12", "ENG-1x", "ENG 1-2"] {
      linear_issue(bad).unwrap_err();
    }
    let key = "ENG2-12".to_string();
    assert_eq!(
      linear_issue("eng2-12"),
      Ok(SessionLink::LinearIssue { key })
    );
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
      let error = run(&repos, pty, "/src/app", &Asked::default(), true).unwrap_err();
      assert!(
        error.contains("only in a terminal treq launched"),
        "{pty:?}: {error}"
      );
    }
  }
}
