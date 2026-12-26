//! The events a script can handle, the values a before hook may change, and
//! the sample each event is tested with.

use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
  Text,
  /// A list of text.
  List,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EventDef {
  pub name: &'static str,
  /// Runs before the operation, and can stop it.
  pub before: bool,
  pub fields: &'static [(&'static str, FieldKind)],
}

const fn before(name: &'static str, fields: &'static [(&'static str, FieldKind)]) -> EventDef {
  EventDef {
    name,
    before: true,
    fields,
  }
}

const fn after(name: &'static str) -> EventDef {
  EventDef {
    name,
    before: false,
    fields: &[],
  }
}

use FieldKind::{List, Text};

pub const EVENTS: &[EventDef] = &[
  before(
    "workspace.creating",
    &[
      ("branch", Text),
      ("title", Text),
      ("description", Text),
      ("source_branch", Text),
      ("sparse", List),
      ("symlinks", List),
    ],
  ),
  after("workspace.created"),
  after("workspace.ready"),
  after("workspace.rebased"),
  after("workspace.pulled"),
  after("workspace.conflicted"),
  before(
    "workspace.merging",
    &[("message", Text), ("strategy", Text)],
  ),
  after("workspace.merged"),
  after("workspace.archived"),
  after("workspace.deleted"),
  before("commit.creating", &[("message", Text)]),
  after("commit.created"),
  before("push.starting", &[]),
  after("push.finished"),
  before(
    "agent.starting",
    &[("prompt", Text), ("agent", Text), ("mode", Text)],
  ),
  after("agent.idle"),
  after("agent.asking"),
  after("agent.exited"),
  after("check.finished"),
  after("pr.opened"),
  after("pr.ci_changed"),
  after("pr.review_changed"),
];

pub fn find(name: &str) -> Option<&'static EventDef> {
  EVENTS.iter().find(|event| event.name == name)
}

/// The changes a before handler returned, checked against what `event`
/// lets it change.
pub fn check_changes(event: &EventDef, returned: Value) -> Result<Map<String, Value>, String> {
  let returned = match returned {
    Value::Null => return Ok(Map::new()),
    Value::Object(map) => map,
    _ => return Err("a handler must return nothing or a table of changed fields".into()),
  };
  returned
    .into_iter()
    .map(|(name, value)| {
      let Some((_, kind)) = event.fields.iter().find(|(field, _)| *field == name) else {
        let allowed: Vec<&str> = event.fields.iter().map(|(field, _)| *field).collect();
        return Err(if allowed.is_empty() {
          format!("{} has no fields to change, only treq.veto", event.name)
        } else {
          format!(
            "{} cannot change '{name}'. It can change: {}",
            event.name,
            allowed.join(", ")
          )
        });
      };
      let value = match (kind, value) {
        (Text, Value::String(text)) => Value::String(text),
        (List, Value::Array(items)) if items.iter().all(Value::is_string) => Value::Array(items),
        // An empty Lua table carries no hint that it is a list.
        (List, Value::Object(map)) if map.is_empty() => json!([]),
        (Text, _) => return Err(format!("'{name}' must be text")),
        (List, _) => return Err(format!("'{name}' must be a list of text")),
      };
      Ok((name, value))
    })
    .collect()
}

/// What `treq hooks test` sends for `event`.
pub fn sample(event: &EventDef) -> Value {
  let workspace = json!({
    "id": 7,
    "branch": "eng-142-login",
    "title": "Fix login",
    "description": "Users are signed out on refresh.",
    "target": "main",
    "path": "/code/app/.treq/workspaces/7-eng-142-login",
    "archived": false,
    "issue": { "key": "ENG-142", "url": "https://linear.app/acme/issue/ENG-142", "title": "Fix login" },
  });
  let pr = json!({
    "number": 42, "title": "Fix login", "url": "https://github.com/acme/app/pull/42",
    "state": "open", "draft": true,
  });
  let mut payload = match event.name {
    "workspace.creating" => {
      return json!({
        "branch": "login-fix", "title": "Fix login", "sparse": [], "symlinks": [],
        "issue": workspace["issue"],
      })
    }
    "workspace.ready" => json!({ "setup": "passed" }),
    "workspace.rebased" | "workspace.pulled" => json!({ "conflicts": false }),
    "workspace.conflicted" => json!({ "files": ["src/auth.rs"] }),
    "workspace.merging" => {
      json!({ "message": "Fix login", "strategy": "squash", "target": "main", "github": false })
    }
    "workspace.merged" => json!({ "target": "main", "github": false, "children": [] }),
    "commit.creating" => json!({ "message": "fix login", "files": ["src/auth.rs", ".env"] }),
    "commit.created" => json!({ "message": "fix login" }),
    "push.starting" | "push.finished" => json!({ "branch": "eng-142-login" }),
    "agent.starting" => json!({ "prompt": "Fix the login bug", "agent": "claude", "mode": "edit" }),
    "agent.idle" | "agent.asking" => json!({ "agent": "claude" }),
    "check.finished" => {
      json!({ "workflow": "test.yaml", "status": "failed", "log_tail": "1 test failed" })
    }
    "pr.opened" => json!({ "pr": pr }),
    "pr.ci_changed" => {
      json!({ "pr": pr, "ci": "failure", "previous": "pending", "failed": ["test"] })
    }
    "pr.review_changed" => {
      json!({ "pr": pr, "review": "changes_requested", "previous": "review_required" })
    }
    _ => json!({}),
  };
  payload["workspace"] = workspace;
  payload
}

#[cfg(test)]
mod tests {
  use super::*;

  fn creating() -> &'static EventDef {
    find("workspace.creating").unwrap()
  }

  #[test]
  fn before_events_are_exactly_the_ones_ending_in_ing() {
    for event in EVENTS {
      let looks_before = event.name.ends_with("ing") && event.name != "agent.asking";
      assert_eq!(event.before, looks_before, "{}", event.name);
      assert!(event.before || event.fields.is_empty(), "{}", event.name);
    }
  }

  #[test]
  fn check_changes_keeps_allowed_fields_of_the_right_type() {
    let changes = check_changes(creating(), json!({ "branch": "x", "sparse": ["src"] })).unwrap();
    assert_eq!(
      Value::Object(changes),
      json!({ "branch": "x", "sparse": ["src"] })
    );
    let emptied = check_changes(creating(), json!({ "symlinks": {} })).unwrap();
    assert_eq!(Value::Object(emptied), json!({ "symlinks": [] }));
    assert!(check_changes(creating(), Value::Null).unwrap().is_empty());
  }

  #[test]
  fn check_changes_names_what_is_wrong() {
    let error = |event: &str, value| check_changes(find(event).unwrap(), value).unwrap_err();
    assert!(error("commit.creating", json!({ "files": [] })).contains("It can change: message"));
    assert!(error("push.starting", json!({ "branch": "x" })).contains("only treq.veto"));
    assert!(error("commit.creating", json!({ "message": 3 })).contains("must be text"));
    assert!(error("workspace.creating", json!({ "sparse": [1] })).contains("list of text"));
    assert!(error("commit.creating", json!(true)).contains("table of changed fields"));
  }

  #[test]
  fn every_sample_holds_the_fields_its_event_can_change() {
    for event in EVENTS {
      let sample = sample(event);
      for (field, kind) in event.fields {
        if let Some(value) = sample.get(*field) {
          assert_eq!(value.is_array(), *kind == List, "{} {field}", event.name);
        }
      }
    }
  }
}
