//! `treq support`: files a support ticket as the account signed in to the
//! desktop app, so an agent can file one for its user. It uses the app's
//! stored access token as it is and never refreshes it (see
//! [`Auth::adopt_stored`](crate::core::auth::Auth::adopt_stored)).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::args::Matches;
use super::get_arg_value;
use super::workspace_handlers::get_arg_flag;
use crate::core::{
  auth::{SessionStore, SESSION_SETTING},
  supabase::{desktop_env, Supabase},
  support::{self, Source, Ticket},
};

/// `tauri.conf.json`'s `identifier`: the keychain service and the app's
/// folder names.
const APP_IDENTIFIER: &str = "com.treq";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SupportArgs {
  pub message: String,
  pub logs: bool,
  pub telemetry: bool,
}

pub(super) fn parse_support_args(matches: &Matches) -> Result<SupportArgs, String> {
  let message = get_arg_value(matches, "message")
    .map(|m| m.trim().to_string())
    .filter(|m| !m.is_empty())
    .ok_or_else(|| "a message is required".to_string())?;
  Ok(SupportArgs {
    message,
    logs: get_arg_flag(matches, "logs"),
    telemetry: get_arg_flag(matches, "telemetry"),
  })
}

/// The ticket `args` asks for; logs and telemetry only when asked for.
pub(super) fn ticket(args: &SupportArgs, log_dir: Option<&Path>) -> Ticket {
  Ticket {
    source: Source::Cli,
    body: args.message.clone(),
    logs: log_dir
      .filter(|_| args.logs)
      .and_then(|dir| support::log_tail(dir, support::LOG_TAIL_LINES, support::LOG_TAIL_BYTES)),
    telemetry: args.telemetry.then(support::telemetry),
  }
}

/// Tauri's `app_log_dir` for `os`, read from the environment through `env`.
pub(super) fn app_log_dir_with(os: &str, env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
  let var = |key: &str| env(key).filter(|v| !v.is_empty()).map(PathBuf::from);
  match os {
    "macos" => var("HOME").map(|home| home.join("Library/Logs").join(APP_IDENTIFIER)),
    "windows" => var("LOCALAPPDATA").map(|dir| dir.join(APP_IDENTIFIER).join("logs")),
    _ => var("XDG_DATA_HOME")
      .or_else(|| var("HOME").map(|home| home.join(".local/share")))
      .map(|dir| dir.join(APP_IDENTIFIER).join("logs")),
  }
}

/// The app's stored session, read only: the CLI never writes it back.
struct StoredSession(Option<String>);

impl SessionStore for StoredSession {
  fn load(&self) -> Option<String> {
    self.0.clone()
  }
  fn save(&self, _value: &str) {}
}

/// The session the desktop app keeps: the keychain, else the app database.
fn stored_session() -> Option<String> {
  #[cfg(feature = "gui")]
  {
    use crate::core::session_secrets::{KeyringSecret, Secret as _};
    match KeyringSecret::new(APP_IDENTIFIER, SESSION_SETTING).and_then(|secret| secret.get()) {
      Ok(Some(value)) if !value.is_empty() => return Some(value),
      Ok(_) => {}
      Err(error) => tracing::debug!(%error, "reading the session from the keychain"),
    }
  }
  let db_path = crate::core::app_data_dir()?.join(crate::core::APP_DB_FILE_NAME);
  let db = crate::db::Database::new(db_path).ok()?;
  db.get_setting(SESSION_SETTING)
    .ok()
    .flatten()
    .filter(|v| !v.is_empty())
}

pub(super) fn handle_support(matches: &Matches) -> bool {
  let args = match parse_support_args(matches) {
    Ok(args) => args,
    Err(error) => {
      super::log_cli_error(&format!("Error: {error}"));
      eprintln!("Usage: treq support <message> [--logs] [--telemetry]");
      return false;
    }
  };
  let supabase = Supabase::new(
    &desktop_env().supabase,
    Arc::new(StoredSession(stored_session())),
  );
  if !supabase.auth.adopt_stored() {
    eprintln!("{}", support::signed_out_message());
    return false;
  }
  let log_dir = app_log_dir_with(std::env::consts::OS, |key| std::env::var(key).ok());
  let ticket = ticket(&args, log_dir.as_deref());
  let result = tokio::runtime::Builder::new_current_thread()
    .enable_all()
    .build()
    .map_err(|e| e.to_string())
    .and_then(|runtime| {
      runtime
        .block_on(support::file(&supabase, &ticket))
        .map_err(|e| e.to_string())
    });
  match result {
    Ok(id) => {
      println!("Filed support ticket {id}");
      true
    }
    Err(error) => {
      super::log_cli_error(&format!("Error filing the support ticket: {error}"));
      false
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn matches(args: &[&str]) -> Matches {
    let argv = ["treq", "support"].into_iter().chain(args.iter().copied());
    super::super::args::parse(argv)
      .expect("support arguments parse")
      .subcommand
      .expect("support subcommand")
      .matches
  }

  #[test]
  fn parses_the_message_and_opt_in_flags() {
    assert_eq!(
      parse_support_args(&matches(&[" Agent crashed ", "--logs", "--telemetry"])),
      Ok(SupportArgs {
        message: "Agent crashed".into(),
        logs: true,
        telemetry: true,
      })
    );
    assert_eq!(
      parse_support_args(&matches(&["hi"])),
      Ok(SupportArgs {
        message: "hi".into(),
        logs: false,
        telemetry: false,
      })
    );
  }

  #[test]
  fn refuses_a_missing_or_blank_message() {
    assert!(parse_support_args(&matches(&[])).is_err());
    assert!(parse_support_args(&matches(&["  "])).is_err());
  }

  #[test]
  fn attaches_logs_and_telemetry_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("treq.2026-12-01"), "a\n").unwrap();
    let args = |logs, telemetry| SupportArgs {
      message: "m".into(),
      logs,
      telemetry,
    };

    let bare = ticket(&args(false, false), Some(dir.path()));
    assert_eq!((bare.logs, bare.telemetry), (None, None));

    let full = ticket(&args(true, true), Some(dir.path()));
    assert_eq!(full.source, Source::Cli);
    assert_eq!(full.logs.as_deref(), Some("a"));
    assert_eq!(full.telemetry, Some(support::telemetry()));
  }

  #[test]
  fn finds_the_app_log_dir_like_tauri() {
    let env = |key: &str| match key {
      "HOME" => Some("/home/u".to_string()),
      "LOCALAPPDATA" => Some("C:/Users/u/AppData/Local".to_string()),
      _ => None,
    };
    assert_eq!(
      app_log_dir_with("macos", env),
      Some(PathBuf::from("/home/u/Library/Logs/com.treq"))
    );
    assert_eq!(
      app_log_dir_with("linux", env),
      Some(PathBuf::from("/home/u/.local/share/com.treq/logs"))
    );
    assert_eq!(
      app_log_dir_with("windows", env),
      Some(PathBuf::from("C:/Users/u/AppData/Local/com.treq/logs"))
    );
    assert_eq!(app_log_dir_with("linux", |_| None), None);
  }

  #[test]
  fn app_identifier_matches_tauri_conf() {
    let conf: serde_json::Value =
      serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    assert_eq!(conf["identifier"], APP_IDENTIFIER);
  }
}
