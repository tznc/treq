//! What Lua hooks need from the agent terminals: typing a message into an
//! idle agent, and noticing when an agent stops working.

use super::delivery::{self, Action};
use super::hub::{Hub, Terminals};
use super::idle::{Harness, Screen};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const KIND: &str = "agent_type";

/// `treq.agent.send`, sent to the instance that has the repository open.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TypeRequest {
  pub kind: String,
  pub repo: String,
  pub branch: String,
  pub text: String,
}

impl TypeRequest {
  pub fn new(repo: &str, branch: &str, text: &str) -> Self {
    Self {
      kind: KIND.to_string(),
      repo: repo.to_string(),
      branch: branch.to_string(),
      text: text.to_string(),
    }
  }
}

/// The terminal of an agent on `branch` that waits at an empty prompt.
pub fn idle_agent(
  hub: &Hub,
  terminals: &dyn Terminals,
  repo: &str,
  branch: &str,
) -> Option<String> {
  hub
    .sessions()
    .into_iter()
    .filter(|s| s.ledger.is_none() && s.repo == repo && s.workspace.as_deref() == Some(branch))
    .find(|s| {
      Harness::parse(&s.harness)
        .and_then(|harness| terminals.screen(&s.pty_id, harness))
        .is_some_and(|screen| {
          delivery::decide(screen, terminals.since_last_key(&s.pty_id)) == Action::Wake
        })
    })
    .map(|s| s.pty_id)
}

/// `text` as typed: control characters could press keys, so they go, and
/// several lines are pasted so that only the last Enter submits.
pub fn keystrokes(text: &str) -> String {
  let clean: String = text
    .replace("\r\n", "\n")
    .chars()
    .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
    .collect();
  let clean = clean.trim();
  if clean.contains('\n') {
    format!("\x1b[200~{clean}\x1b[201~")
  } else {
    clean.to_string()
  }
}

#[derive(Default)]
struct Seen {
  /// It showed that it was working since the last event.
  worked: bool,
  /// How its last screen read, once it had worked.
  last: Option<Screen>,
}

/// Turns the screens read on each tick into `agent.idle` and `agent.asking`.
/// A screen must read the same twice, since a redraw can hide the hint that
/// says the agent works.
#[derive(Default)]
pub struct Watcher {
  seen: HashMap<String, Seen>,
}

impl Watcher {
  /// `working` is whether the screen shows the harness's working hint.
  /// A screen treq cannot read also counts as busy, but starting up is not
  /// work, so it must not lead to an idle event.
  pub fn observe(&mut self, pty: &str, screen: Screen, working: bool) -> Option<&'static str> {
    let seen = self.seen.entry(pty.to_string()).or_default();
    if working {
      *seen = Seen {
        worked: true,
        last: None,
      };
      return None;
    }
    let state = match screen {
      Screen::Busy => {
        seen.last = None;
        return None;
      }
      Screen::IdleTyped => Screen::IdleEmpty,
      other => other,
    };
    if !seen.worked || seen.last.replace(state) != Some(state) {
      return None;
    }
    seen.last = None;
    seen.worked = false;
    Some(if state == Screen::Asking {
      "agent.asking"
    } else {
      "agent.idle"
    })
  }

  /// Forgets the terminals `keep` turns down.
  pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
    self.seen.retain(|pty, _| keep(pty));
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_agent_is_idle_once_after_it_worked() {
    let mut watcher = Watcher::default();
    // Starting up: unreadable, then an empty prompt. It never worked.
    assert_eq!(watcher.observe("p", Screen::Busy, false), None);
    assert_eq!(watcher.observe("p", Screen::IdleEmpty, false), None);
    assert_eq!(watcher.observe("p", Screen::IdleEmpty, false), None);

    assert_eq!(watcher.observe("p", Screen::Busy, true), None);
    assert_eq!(watcher.observe("p", Screen::IdleEmpty, false), None);
    assert_eq!(
      watcher.observe("p", Screen::IdleTyped, false),
      Some("agent.idle")
    );
    assert_eq!(watcher.observe("p", Screen::IdleEmpty, false), None);
  }

  #[test]
  fn one_misread_screen_is_no_event() {
    let mut watcher = Watcher::default();
    watcher.observe("p", Screen::Busy, true);
    assert_eq!(watcher.observe("p", Screen::IdleEmpty, false), None);
    assert_eq!(watcher.observe("p", Screen::Busy, true), None);
    assert_eq!(watcher.observe("p", Screen::Asking, false), None);
    assert_eq!(
      watcher.observe("p", Screen::Asking, false),
      Some("agent.asking")
    );
  }

  #[test]
  fn keystrokes_paste_several_lines_and_drop_control_characters() {
    assert_eq!(keystrokes("fix it\n"), "fix it");
    assert_eq!(keystrokes("a\x1b[201~\x03b"), "a[201~b");
    assert_eq!(keystrokes("a\r\nb"), "\x1b[200~a\nb\x1b[201~");
  }
}
