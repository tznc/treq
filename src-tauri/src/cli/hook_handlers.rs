//! `treq hooks`: list, try out and approve a repository's Lua hooks.

use super::args::Matches;
use super::{detect_repo_path, get_arg_value, log_cli_error};
use crate::core::feature_preview::{is_enabled_in_app_db, PreviewFeature};
use crate::core::hooks::{self, events, loader};
use serde_json::Value;
use std::io::{IsTerminal, Write};

pub(super) fn handle_hooks(matches: &Matches) -> bool {
  match run(matches) {
    Ok(()) => true,
    Err(error) => {
      log_cli_error(&format!("Error: {error}"));
      false
    }
  }
}

/// Runs a CLI command, then waits for the after hooks it set off, which would
/// die with the process, and prints what the hooks warned about.
pub fn with_hooks(command: impl FnOnce() -> i32) -> i32 {
  hooks::collect_warnings();
  let status = command();
  hooks::drain();
  for warning in hooks::take_warnings() {
    eprintln!("Warning: {warning}");
  }
  status
}

fn run(matches: &Matches) -> Result<(), String> {
  let sub = matches
    .subcommand
    .as_deref()
    .ok_or("treq hooks needs list, test, approve or types")?;
  if sub.name == "types" {
    print!("{}", hooks::TYPE_DEFINITIONS);
    return Ok(());
  }
  let repo = detect_repo_path()?;
  crate::core::init(&repo)?;
  match sub.name.as_str() {
    "list" => {
      print!("{}", list(&repo)?);
      Ok(())
    }
    "test" => {
      let event = get_arg_value(&sub.matches, "event").ok_or("name the event to test")?;
      let data = get_arg_value(&sub.matches, "data");
      print!("{}", test(&repo, &event, data.as_deref())?);
      Ok(())
    }
    "approve" => approve(&repo),
    other => Err(format!("unknown hooks command '{other}'")),
  }
}

fn describe(scripts: &[loader::Script]) -> String {
  scripts
    .iter()
    .map(|script| {
      let handles = match hooks::check_syntax(script) {
        Ok(events) if events.is_empty() => "handles no event".to_string(),
        Ok(events) => events.join(", "),
        Err(error) => format!("does not load: {error}"),
      };
      format!("  {}  {handles}\n", script.name)
    })
    .collect()
}

pub(super) fn list(repo: &str) -> Result<String, String> {
  let user = loader::user_scripts()?;
  let own = loader::repo_hooks(repo)?;
  let mut out = String::new();
  if !is_enabled_in_app_db(PreviewFeature::LuaHooks) {
    out.push_str("Lua hooks are off. Turn on the preview in Settings.\n");
  }
  if !user.is_empty() {
    out.push_str("Your hooks\n");
    out.push_str(&describe(&user));
  }
  if !own.scripts.is_empty() {
    out.push_str(if own.approved {
      "Repository hooks, approved\n"
    } else {
      "Repository hooks, not approved: they do not run. Review them with `treq hooks approve`.\n"
    });
    out.push_str(&describe(&own.scripts));
  }
  if user.is_empty() && own.scripts.is_empty() {
    out.push_str("No hooks. Add a .lua file to .treq/hooks.\n");
  }
  if let Some(dir) = loader::user_dir() {
    out.push_str(&format!(
      "Hooks for every repository go in {}\n",
      dir.display()
    ));
  }
  Ok(out)
}

/// Runs every script against `event`, approved or not: a test changes nothing.
pub(super) fn test(repo: &str, event: &str, data: Option<&str>) -> Result<String, String> {
  let event = events::find(event).ok_or_else(|| {
    let names: Vec<&str> = events::EVENTS.iter().map(|event| event.name).collect();
    format!("there is no event '{event}'. Events: {}", names.join(", "))
  })?;
  let mut payload = events::sample(event);
  if let Some(data) = data {
    let data: serde_json::Map<String, Value> =
      serde_json::from_str(data).map_err(|e| format!("--data must be a JSON object: {e}"))?;
    for (field, value) in data {
      payload[field] = value;
    }
  }
  let mut scripts = loader::user_scripts()?;
  scripts.extend(loader::repo_hooks(repo)?.scripts);

  let report = hooks::test_run::run(repo, &scripts, event, payload);
  let mut out = String::new();
  for (script, lines) in &report.scripts {
    out.push_str(&format!("{script}\n"));
    for line in lines {
      out.push_str(&format!("  {line}\n"));
    }
  }
  for (field, value) in &report.changes {
    out.push_str(&format!("changes {field} to {value}\n"));
  }
  if let Some(reason) = &report.stopped {
    out.push_str(&format!("stops the operation: {reason}\n"));
  }
  if out.is_empty() {
    out = format!("No hook handles {}\n", event.name);
  }
  Ok(out)
}

/// Approval is the user's to give, so it is refused where an agent could be
/// the one typing.
pub(super) fn approval_refusal(in_treq_terminal: bool, interactive: bool) -> Option<&'static str> {
  if in_treq_terminal {
    Some("hooks cannot be approved from a Treq terminal, where agents run. Approve them in Settings, or from a terminal of your own.")
  } else if !interactive {
    Some("approving hooks needs a terminal to ask you in")
  } else {
    None
  }
}

/// The hooks as the user is asked to approve them.
fn review(scripts: &[loader::Script]) -> String {
  scripts
    .iter()
    .map(|script| {
      format!(
        "--- {}\n{}\n\n",
        loader::visible(&script.name),
        loader::visible(&script.source)
      )
    })
    .collect()
}

fn approve(repo: &str) -> Result<(), String> {
  let hooks = loader::repo_hooks(repo)?;
  if hooks.scripts.is_empty() {
    return Err("this repository has no hooks in .treq/hooks".into());
  }
  if hooks.approved {
    println!("Already approved");
    return Ok(());
  }
  let in_treq_terminal = std::env::var_os("TREQ_PTY_SESSION_ID").is_some();
  let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
  if let Some(refusal) = approval_refusal(in_treq_terminal, interactive) {
    return Err(refusal.into());
  }
  print!("{}", review(&hooks.scripts));
  print!("These can run commands on your machine. Approve them? [y/N] ");
  std::io::stdout().flush().map_err(|e| e.to_string())?;
  let mut answer = String::new();
  std::io::stdin()
    .read_line(&mut answer)
    .map_err(|e| e.to_string())?;
  if !matches!(answer.trim(), "y" | "Y" | "yes") {
    return Err("not approved".into());
  }
  loader::approve(repo, &hooks.digest)?;
  println!("Approved");
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn repo_with(name: &str, source: &str) -> (TempDir, String) {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_string_lossy().into_owned();
    std::fs::create_dir_all(loader::repo_dir(&repo)).unwrap();
    std::fs::write(loader::repo_dir(&repo).join(name), source).unwrap();
    (dir, repo)
  }

  #[test]
  fn list_names_events_and_whether_hooks_are_approved() {
    let (dir, repo) = repo_with("a.lua", r#"treq.on("push.starting", function() end)"#);
    let _guard = crate::core::AppDataDirGuard::set(&dir.path().join("data"));
    let before = list(&repo).unwrap();
    assert!(before.contains("not approved"), "{before}");
    assert!(before.contains("a.lua  push.starting"), "{before}");
    let digest = loader::repo_hooks(&repo).unwrap().digest;
    loader::approve(&repo, &digest).unwrap();
    assert!(list(&repo).unwrap().contains("Repository hooks, approved"));
  }

  #[test]
  fn test_runs_unapproved_hooks_on_the_given_data() {
    let (dir, repo) = repo_with(
      "a.lua",
      r#"treq.on("commit.creating", function(e) return { message = "x: " .. e.message } end)"#,
    );
    let _guard = crate::core::AppDataDirGuard::set(&dir.path().join("data"));
    let out = test(&repo, "commit.creating", Some(r#"{"message":"hi"}"#)).unwrap();
    assert!(out.contains(r#"changes message to "x: hi""#), "{out}");
    assert!(test(&repo, "nope", None)
      .unwrap_err()
      .contains("commit.creating"));
    assert_eq!(
      test(&repo, "pr.opened", None).unwrap(),
      "No hook handles pr.opened\n"
    );
  }

  #[test]
  fn approval_is_refused_in_a_treq_terminal_and_without_a_tty() {
    assert!(approval_refusal(true, true)
      .unwrap()
      .contains("Treq terminal"));
    assert!(approval_refusal(false, false).is_some());
    assert_eq!(approval_refusal(false, true), None);
  }

  #[test]
  fn the_review_escapes_file_names() {
    let script = loader::Script {
      name: "a\x1b[8m.lua".into(),
      source: "return".into(),
    };
    assert_eq!(review(&[script]), "--- a\\u{1b}[8m.lua\nreturn\n\n");
  }

  #[test]
  fn reviewed_source_shows_control_characters() {
    assert_eq!(loader::visible("a\x1b[2K\rb\n"), "a\\u{1b}[2K\\rb\n");
    assert_eq!(loader::visible("a\u{202e}b"), "a\\u{202e}b");
  }
}
