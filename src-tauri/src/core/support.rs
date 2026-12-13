//! Support tickets: what the Help menu's Contact Support dialog and
//! `treq support` file through the `file_support_ticket` RPC. Filing needs a
//! signed-in account; signed out, callers point the user at
//! [`SUPPORT_EMAIL`] or sign-in instead.

use std::path::Path;

use serde_json::{json, Value};

use super::supabase::{ApiError, Supabase};
use super::system_logs::LOG_FILE_PREFIX;

pub const SUPPORT_EMAIL: &str = "support@treq.dev";

/// The code [`file`] refuses with when no one is signed in.
pub const NOT_SIGNED_IN: &str = "not_signed_in";

/// The newest log lines a ticket attaches.
pub const LOG_TAIL_LINES: usize = 500;
/// Under the 256 KiB the table accepts.
pub const LOG_TAIL_BYTES: usize = 250 * 1024;

/// Where a ticket was filed from: the table's `source` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
  App,
  Cli,
}

impl Source {
  fn as_str(self) -> &'static str {
    match self {
      Source::App => "app",
      Source::Cli => "cli",
    }
  }
}

/// One ticket. Logs and telemetry are the user's choice to attach.
#[derive(Debug, Clone, PartialEq)]
pub struct Ticket {
  pub source: Source,
  pub body: String,
  pub logs: Option<String>,
  pub telemetry: Option<Value>,
}

/// What a signed-out user is told to do instead.
pub fn signed_out_message() -> String {
  format!("Sign in to Treq to file a support ticket, or email {SUPPORT_EMAIL}.")
}

/// The newest `max_lines` lines of the app's log files, oldest first, cut
/// from the front to fit `max_bytes`. `None` when there are none.
pub fn log_tail(log_dir: &Path, max_lines: usize, max_bytes: usize) -> Option<String> {
  let mut files: Vec<_> = std::fs::read_dir(log_dir)
    .ok()?
    .flatten()
    .map(|entry| entry.path())
    .filter(|path| {
      path.is_file()
        && path
          .file_name()
          .and_then(|name| name.to_str())
          .is_some_and(|name| name.starts_with(&format!("{LOG_FILE_PREFIX}.")))
    })
    .collect();
  // Daily files are named by date, so name order is age order.
  files.sort();
  let mut lines: Vec<String> = Vec::new();
  let mut bytes = 0;
  'files: for path in files.iter().rev() {
    let Ok(content) = std::fs::read_to_string(path) else {
      continue;
    };
    for line in content.lines().rev() {
      // Each line after the first costs a newline too.
      let cost = line.len() + usize::from(!lines.is_empty());
      if lines.len() >= max_lines || bytes + cost > max_bytes {
        break 'files;
      }
      bytes += cost;
      lines.push(line.to_string());
    }
  }
  lines.reverse();
  (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The app's version, OS, architecture and build: nothing about the user's
/// repositories.
pub fn telemetry() -> Value {
  json!({
    "version": env!("CARGO_PKG_VERSION"),
    "os": std::env::consts::OS,
    "arch": std::env::consts::ARCH,
    "build": if cfg!(debug_assertions) { "debug" } else { "release" },
  })
}

/// Files `ticket` as the signed-in user and returns its id.
pub async fn file(supabase: &Supabase, ticket: &Ticket) -> Result<String, ApiError> {
  if supabase.auth.session().is_none() {
    return Err(ApiError::new(NOT_SIGNED_IN, signed_out_message()));
  }
  supabase
    .rpc(
      "file_support_ticket",
      &json!({
        "p_source": ticket.source.as_str(),
        "p_body": ticket.body,
        "p_logs": ticket.logs,
        "p_telemetry": ticket.telemetry,
      }),
    )
    .await
}

#[cfg(test)]
mod tests {
  use wiremock::{
    matchers::{body_json, method, path},
    Mock, MockServer, ResponseTemplate,
  };

  use super::*;
  use crate::core::supabase::test_support::client;

  fn ticket() -> Ticket {
    Ticket {
      source: Source::Cli,
      body: "Agent crashed".into(),
      logs: Some("line".into()),
      telemetry: Some(json!({"os": "linux"})),
    }
  }

  #[test]
  fn signed_out_message_names_the_support_email_and_sign_in() {
    let message = signed_out_message();
    assert!(message.contains(SUPPORT_EMAIL));
    assert!(message.to_lowercase().contains("sign in"));
  }

  #[test]
  fn log_tail_reads_the_newest_lines_across_files_oldest_first() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("treq.2026-12-01"), "a\nb\n").unwrap();
    std::fs::write(dir.path().join("treq.2026-12-02"), "c\nd\n").unwrap();
    std::fs::write(dir.path().join("other.txt"), "x\n").unwrap();
    assert_eq!(log_tail(dir.path(), 3, 1024).as_deref(), Some("b\nc\nd"));
  }

  #[test]
  fn log_tail_drops_the_oldest_lines_to_fit_the_byte_cap() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("treq.2026-12-01"), "aaaa\nbbbb\ncccc\n").unwrap();
    assert_eq!(log_tail(dir.path(), 10, 9).as_deref(), Some("bbbb\ncccc"));
  }

  #[test]
  fn log_tail_is_none_without_logs() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(log_tail(dir.path(), 10, 1024), None);
    assert_eq!(log_tail(&dir.path().join("missing"), 10, 1024), None);
  }

  #[test]
  fn telemetry_reports_version_os_arch_and_build() {
    let value = telemetry();
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["os"], std::env::consts::OS);
    assert_eq!(value["arch"], std::env::consts::ARCH);
    assert!(value["build"] == "debug" || value["build"] == "release");
  }

  #[tokio::test]
  async fn file_refuses_when_signed_out_without_calling_the_server() {
    let server = MockServer::start().await;
    let (supabase, _) = client(&server.uri());
    let error = file(&supabase, &ticket()).await.unwrap_err();
    assert_eq!(error.code, NOT_SIGNED_IN);
    assert!(server.received_requests().await.unwrap().is_empty());
  }

  #[tokio::test]
  async fn file_sends_the_ticket_to_the_rpc_and_returns_its_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
      .and(path("/functions/v1/exchange-desktop-token"))
      .respond_with(ResponseTemplate::new(200).set_body_json(json!({
        "access_token": "a1", "refresh_token": "r1", "expires_in": 3600,
        "user": {"id": "u1"}
      })))
      .mount(&server)
      .await;
    Mock::given(method("POST"))
      .and(path("/rest/v1/rpc/file_support_ticket"))
      .and(body_json(json!({
        "p_source": "cli",
        "p_body": "Agent crashed",
        "p_logs": "line",
        "p_telemetry": {"os": "linux"}
      })))
      .respond_with(ResponseTemplate::new(200).set_body_json("t-1"))
      .mount(&server)
      .await;
    let (supabase, _) = client(&server.uri());
    supabase.auth.exchange_token("t").await.unwrap();
    assert_eq!(file(&supabase, &ticket()).await.unwrap(), "t-1");
  }
}
