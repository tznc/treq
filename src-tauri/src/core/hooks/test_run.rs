//! `treq hooks test`: runs the hooks of one event with sample data. Reads
//! are real, actions are only listed.

use super::actions::TreqHost;
use super::events::EventDef;
use super::loader::Script;
use super::runtime::{self, Host, Outcome};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::rc::Rc;

struct Rehearsal {
  reads: TreqHost,
  lines: RefCell<Vec<String>>,
}

impl Host for Rehearsal {
  fn call(&self, name: &str, args: &[Value]) -> Result<Value, String> {
    if !runtime::ACTIONS.contains(&name) {
      return self.reads.call(name, args);
    }
    let shown: Vec<String> = args
      .iter()
      .map(|arg| match arg {
        // The sample workspace in full would bury the rest.
        Value::Object(map) if map.contains_key("path") => format!("<{}>", map["branch"]),
        other => other.to_string(),
      })
      .collect();
    self
      .lines
      .borrow_mut()
      .push(format!("would call treq.{name}({})", shown.join(", ")));
    Ok(match name {
      "workspace.create" | "workspace.set" => {
        super::events::sample(super::events::find("commit.created").ok_or("no sample")?)
          ["workspace"]
          .take()
      }
      "checks.run" => json!({ "status": "passed", "workflows": [] }),
      "pr.open" => json!({ "number": 42 }),
      "exec" => json!({ "ok": true, "code": 0, "stdout": "", "stderr": "" }),
      _ => Value::Null,
    })
  }

  fn log(&self, _level: &str, message: &str) {
    self.lines.borrow_mut().push(message.to_string());
  }
}

/// What each script did with `event`, and the fields they changed.
pub struct Report {
  pub scripts: Vec<(String, Vec<String>)>,
  pub changes: Map<String, Value>,
  pub stopped: Option<String>,
}

pub fn run(repo: &str, scripts: &[Script], event: &'static EventDef, payload: Value) -> Report {
  let mut report = Report {
    scripts: Vec::new(),
    changes: Map::new(),
    stopped: None,
  };
  let mut payload = match payload {
    Value::Object(map) => map,
    _ => Map::new(),
  };
  payload.insert("event".into(), json!(event.name));
  payload.insert("repo".into(), json!(repo));
  payload.insert("origin".into(), json!("treq"));
  for script in scripts {
    let host = Rc::new(Rehearsal {
      reads: TreqHost::new(repo, &script.name, event, &payload),
      lines: RefCell::default(),
    });
    let outcome = runtime::run(
      script,
      event,
      &mut payload,
      &mut report.changes,
      host.clone(),
    );
    let lines = host.lines.take();
    if !lines.is_empty() {
      report.scripts.push((script.name.clone(), lines));
    }
    if let Outcome::Stop(reason) = outcome {
      report.stopped = Some(reason);
      break;
    }
  }
  report
}

#[cfg(test)]
mod tests {
  use super::super::events;
  use super::*;

  fn rehearse(source: &str, event: &str) -> Report {
    let dir = tempfile::TempDir::new().unwrap();
    let event = events::find(event).unwrap();
    let script = Script {
      name: "t.lua".into(),
      source: source.into(),
    };
    run(
      &dir.path().to_string_lossy(),
      &[script],
      event,
      events::sample(event),
    )
  }

  #[test]
  fn lists_actions_without_doing_them() {
    let report = rehearse(
      r#"treq.on("check.finished", function(e)
        treq.store.set("n", 1)
        assert(treq.store.get("n") == nil)
        treq.agent.send(e.workspace, e.log_tail)
      end)"#,
      "check.finished",
    );
    let (_, lines) = &report.scripts[0];
    assert_eq!(lines[0], r#"would call treq.store.set("n", 1)"#);
    assert_eq!(
      lines[1],
      r#"would call treq.agent.send(<"eng-142-login">, "1 test failed")"#
    );
    assert!(lines[2].starts_with("ran in"), "{lines:?}");
  }

  #[test]
  fn reports_changes_and_a_veto() {
    let changed = rehearse(
      r#"treq.on("commit.creating", function(e) return { message = e.message .. "!" } end)"#,
      "commit.creating",
    );
    assert_eq!(changed.changes["message"], "fix login!");
    let stopped = rehearse(
      r#"treq.on("commit.creating", function(e) treq.veto("no " .. e.files[2]) end)"#,
      "commit.creating",
    );
    assert_eq!(stopped.stopped.as_deref(), Some("no .env"));
  }
}
