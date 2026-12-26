//! Runs one script against one event, in a fresh Luau VM with no access to
//! files, processes or the network. All it can reach is the `treq` table,
//! whose calls go to a [`Host`].

use super::events::{self, EventDef};
use super::loader::Script;
use mlua::{
  serde::{DeserializeOptions, SerializeOptions},
  Function, Lua, LuaSerdeExt, MultiValue, Table, VmState,
};
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Lua time each handler gets. Time inside a `treq` call does not count.
pub const TIME_LIMIT: Duration = Duration::from_millis(250);
const MEMORY_LIMIT: usize = 16 << 20;

/// Calls any handler can make.
const READS: &[&str] = &[
  "workspace.get",
  "workspace.list",
  "workspace.children",
  "workspace.has_changes",
  "checks.last",
  "store.get",
];

/// Calls only an after handler can make. In a before handler they could wait
/// on the lock of the operation that is waiting on them.
pub const ACTIONS: &[&str] = &[
  "workspace.create",
  "workspace.set",
  "workspace.archive",
  "commit",
  "push",
  "agent.start",
  "agent.send",
  "checks.run",
  "pr.get",
  "pr.open",
  "exec",
  "notify",
  "store.set",
  "store.delete",
];

/// Carries out what a script asks for.
pub trait Host {
  /// The clock handlers are timed by.
  fn now(&self) -> Instant {
    Instant::now()
  }
  fn call(&self, name: &str, args: &[Value]) -> Result<Value, String>;
  /// A line the script logged, or a handler's outcome, at `level`.
  fn log(&self, level: &str, message: &str);
}

/// How a script's handlers left the event.
#[derive(Debug, PartialEq)]
pub enum Outcome {
  Continue,
  /// `treq.veto`, or a failure under `on_error = "block"`.
  Stop(String),
}

struct Handler {
  event: String,
  block_on_error: bool,
  run: Function,
}

/// What the VM's callbacks share.
struct Shared {
  host: Rc<dyn Host>,
  deadline: Cell<Instant>,
  timed_out: Cell<bool>,
  veto: RefCell<Option<String>>,
  handlers: RefCell<Vec<Handler>>,
  /// The event being handled. None while the script loads.
  handling: Cell<Option<&'static EventDef>>,
}

impl Shared {
  fn restart_clock(&self) {
    self.deadline.set(self.host.now() + TIME_LIMIT);
    self.timed_out.set(false);
  }
}

fn error(message: impl std::fmt::Display) -> mlua::Error {
  mlua::Error::runtime(message)
}

/// An mlua error without its stack traceback, which names no user code.
fn message(error: &mlua::Error) -> String {
  let text = match error {
    mlua::Error::CallbackError { cause, .. } => return message(cause),
    mlua::Error::RuntimeError(text) | mlua::Error::SyntaxError { message: text, .. } => {
      text.clone()
    }
    other => other.to_string(),
  };
  text
    .split("\nstack traceback:")
    .next()
    .unwrap_or_default()
    .trim()
    .to_string()
}

fn to_lua(lua: &Lua, value: &Value) -> mlua::Result<mlua::Value> {
  lua.to_value_with(
    value,
    SerializeOptions::new()
      .set_array_metatable(false)
      .serialize_none_to_null(false)
      .serialize_unit_to_null(false),
  )
}

fn from_lua(lua: &Lua, value: mlua::Value) -> mlua::Result<Value> {
  lua
    .from_value_with(value, DeserializeOptions::new().deny_recursive_tables(true))
    .map_err(|e| error(format!("cannot pass that value to treq: {}", message(&e))))
}

/// A VM whose only non-standard global is `treq`.
fn new_vm(shared: &Rc<Shared>) -> mlua::Result<Lua> {
  let lua = Lua::new();
  let globals = lua.globals();
  for name in [
    "require",
    "loadstring",
    "collectgarbage",
    "getfenv",
    "setfenv",
  ] {
    globals.set(name, mlua::Value::Nil)?;
  }
  let log = {
    let shared = shared.clone();
    lua.create_function(move |lua, args: MultiValue| {
      let parts = args
        .into_iter()
        .map(|value| match value {
          mlua::Value::Table(_) => Ok(from_lua(lua, value)?.to_string()),
          other => other.to_string(),
        })
        .collect::<mlua::Result<Vec<String>>>()?;
      shared.host.log("info", &parts.join(" "));
      Ok(())
    })?
  };
  globals.set("print", &log)?;

  let treq = lua.create_table()?;
  treq.set("log", log)?;
  treq.set("on", on_function(&lua, shared)?)?;
  treq.set("veto", {
    let shared = shared.clone();
    lua.create_function(move |_, reason: String| -> mlua::Result<()> {
      if !shared.handling.get().is_some_and(|event| event.before) {
        return Err(error("treq.veto works only in a before hook"));
      }
      // Kept here too, so a script's own pcall cannot swallow the veto.
      shared.veto.borrow_mut().get_or_insert(reason.clone());
      Err(error(reason))
    })?
  })?;
  for name in READS.iter().chain(ACTIONS) {
    let call = call_function(&lua, shared, name)?;
    match name.split_once('.') {
      None => treq.set(*name, call)?,
      Some((group, method)) => {
        let table: Table = match treq.get::<Option<Table>>(group)? {
          Some(table) => table,
          None => {
            let table = lua.create_table()?;
            treq.set(group, &table)?;
            table
          }
        };
        table.set(method, call)?;
      }
    }
  }
  let json = lua.create_table()?;
  json.set(
    "encode",
    lua.create_function(|lua, value: mlua::Value| {
      serde_json::to_string(&from_lua(lua, value)?).map_err(error)
    })?,
  )?;
  json.set(
    "decode",
    lua.create_function(|lua, text: String| {
      let value: Value = serde_json::from_str(&text).map_err(error)?;
      to_lua(lua, &value)
    })?,
  )?;
  treq.set("json", json)?;
  // The sandbox makes the globals read-only, but not tables set on them.
  for group in treq.pairs::<String, mlua::Value>() {
    if let (_, mlua::Value::Table(table)) = group? {
      table.set_readonly(true);
    }
  }
  treq.set_readonly(true);
  globals.set("treq", treq)?;

  lua.sandbox(true)?;
  lua.set_memory_limit(MEMORY_LIMIT)?;
  let shared = shared.clone();
  lua.set_interrupt(move |_| {
    if shared.host.now() < shared.deadline.get() {
      return Ok(VmState::Continue);
    }
    shared.timed_out.set(true);
    Err(error(format!(
      "stopped after {} ms",
      TIME_LIMIT.as_millis()
    )))
  });
  Ok(lua)
}

/// `treq.on(event, [options], handler)`.
fn on_function(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Function> {
  let shared = shared.clone();
  lua.create_function(
    move |_, (event, second, third): (String, mlua::Value, Option<Function>)| {
      if shared.handling.get().is_some() {
        return Err(error("call treq.on at the top level, not inside a handler"));
      }
      if events::find(&event).is_none() {
        return Err(error(format!("there is no event '{event}'")));
      }
      let (options, run) = match (second, third) {
        (mlua::Value::Function(run), None) => (None, run),
        (mlua::Value::Table(options), Some(run)) => (Some(options), run),
        _ => {
          return Err(error(
            "usage: treq.on(event, [options], function(e) ... end)",
          ))
        }
      };
      let mut block_on_error = false;
      if let Some(options) = options {
        for pair in options.pairs::<String, String>() {
          match pair? {
            (key, value) if key == "on_error" && value == "block" => block_on_error = true,
            (key, value) => return Err(error(format!("unknown option {key} = \"{value}\""))),
          }
        }
      }
      shared.handlers.borrow_mut().push(Handler {
        event,
        block_on_error,
        run,
      });
      Ok(())
    },
  )
}

/// `treq.<name>(...)`, answered by the host.
fn call_function(lua: &Lua, shared: &Rc<Shared>, name: &'static str) -> mlua::Result<Function> {
  let shared = shared.clone();
  let action = ACTIONS.contains(&name);
  lua.create_function(move |lua, args: MultiValue| {
    match shared.handling.get() {
      None => return Err(error(format!("call treq.{name} inside a handler"))),
      Some(event) if event.before && action => {
        return Err(error(format!(
          "treq.{name} works only in an after hook, and {} is a before hook",
          event.name
        )))
      }
      Some(_) => {}
    }
    let args = args
      .into_iter()
      .map(|arg| from_lua(lua, arg))
      .collect::<mlua::Result<Vec<Value>>>()?;
    let started = shared.host.now();
    let result = shared.host.call(name, &args);
    shared
      .deadline
      .set(shared.deadline.get() + (shared.host.now() - started));
    to_lua(
      lua,
      &result.map_err(|e| error(format!("treq.{name}: {e}")))?,
    )
  })
}

fn load(script: &Script, shared: &Rc<Shared>) -> mlua::Result<Lua> {
  let lua = new_vm(shared)?;
  shared.restart_clock();
  lua
    .load(script.source.as_str())
    .set_name(format!("@{}", script.name))
    .set_mode(mlua::chunk::ChunkMode::Text)
    .exec()?;
  Ok(lua)
}

fn new_shared(host: Rc<dyn Host>) -> Rc<Shared> {
  Rc::new(Shared {
    host,
    deadline: Cell::new(Instant::now() + TIME_LIMIT),
    timed_out: Cell::new(false),
    veto: RefCell::new(None),
    handlers: RefCell::default(),
    handling: Cell::new(None),
  })
}

struct Silent;
impl Host for Silent {
  fn call(&self, _name: &str, _args: &[Value]) -> Result<Value, String> {
    Ok(Value::Null)
  }
  fn log(&self, _level: &str, _message: &str) {}
}

/// Loads `script` without running a handler. Returns the events it handles.
pub(crate) fn check_syntax(script: &Script) -> Result<Vec<String>, String> {
  let shared = new_shared(Rc::new(Silent));
  let lua = load(script, &shared).map_err(|e| message(&e))?;
  let events = shared
    .handlers
    .take()
    .into_iter()
    .map(|handler| handler.event)
    .collect();
  drop(lua);
  Ok(events)
}

/// Runs `script`'s handlers of `event` in the order it registered them.
/// Changes a before handler returns are written into `payload`, for the next
/// handler and the operation to see, and into `changes`.
pub fn run(
  script: &Script,
  event: &'static EventDef,
  payload: &mut Map<String, Value>,
  changes: &mut Map<String, Value>,
  host: Rc<dyn Host>,
) -> Outcome {
  let shared = new_shared(host.clone());
  let lua = match load(script, &shared) {
    Ok(lua) => lua,
    Err(e) => {
      host.log("error", &format!("did not load: {}", message(&e)));
      return Outcome::Continue;
    }
  };
  let handlers = shared.handlers.take();
  shared.handling.set(Some(event));
  for handler in handlers.into_iter().filter(|h| h.event == event.name) {
    shared.restart_clock();
    let started = Instant::now();
    let result = to_lua(&lua, &Value::Object(payload.clone()))
      .and_then(|e| handler.run.call::<mlua::Value>(e))
      .and_then(|returned| {
        if shared.timed_out.get() {
          // The script caught the timeout and returned anyway.
          return Err(error(format!(
            "stopped after {} ms",
            TIME_LIMIT.as_millis()
          )));
        }
        if !event.before {
          return Ok(Map::new());
        }
        events::check_changes(event, from_lua(&lua, returned)?).map_err(error)
      });
    if let Some(reason) = shared.veto.take() {
      host.log("warning", &format!("stopped it: {reason}"));
      return Outcome::Stop(reason);
    }
    match result {
      Ok(changed) => {
        let fields: Vec<&str> = changed.keys().map(String::as_str).collect();
        let what = if fields.is_empty() {
          "ran".to_string()
        } else {
          format!("changed {}", fields.join(", "))
        };
        host.log(
          "info",
          &format!("{what} in {} ms", started.elapsed().as_millis()),
        );
        for (name, value) in changed {
          payload.insert(name.clone(), value.clone());
          changes.insert(name, value);
        }
      }
      Err(e) => {
        let e = message(&e);
        host.log("error", &format!("failed: {e}"));
        if event.before && handler.block_on_error {
          return Outcome::Stop(format!("the hook failed: {e}"));
        }
      }
    }
  }
  Outcome::Continue
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[derive(Default)]
  struct Fake {
    calls: RefCell<Vec<String>>,
    logs: RefCell<Vec<String>>,
    /// How far a slow call moved the clock.
    ahead: Cell<Duration>,
  }

  impl Host for Fake {
    fn now(&self) -> Instant {
      Instant::now() + self.ahead.get()
    }
    fn call(&self, name: &str, args: &[Value]) -> Result<Value, String> {
      self
        .calls
        .borrow_mut()
        .push(format!("{name}{}", Value::from(args.to_vec())));
      match name {
        "store.get" => Ok(json!({ "tries": 2 })),
        "workspace.children" => Ok(json!([{ "branch": "a" }, { "branch": "b" }])),
        "push" => Err("no remote".into()),
        "exec" => {
          self.ahead.set(TIME_LIMIT * 2);
          Ok(json!({ "ok": true }))
        }
        _ => Ok(Value::Null),
      }
    }
    fn log(&self, level: &str, message: &str) {
      self.logs.borrow_mut().push(format!("{level}: {message}"));
    }
  }

  struct Ran {
    outcome: Outcome,
    changes: Value,
    calls: Vec<String>,
    logs: Vec<String>,
  }

  fn run_script(source: &str, event: &str, payload: Value) -> Ran {
    let host = Rc::new(Fake::default());
    let script = Script {
      name: "t.lua".into(),
      source: source.into(),
    };
    let Value::Object(mut payload) = payload else {
      panic!("payload must be an object")
    };
    let mut changes = Map::new();
    let outcome = run(
      &script,
      events::find(event).unwrap(),
      &mut payload,
      &mut changes,
      host.clone(),
    );
    Ran {
      outcome,
      changes: Value::Object(changes),
      calls: host.calls.take(),
      logs: host.logs.take(),
    }
  }

  fn commit(source: &str) -> Ran {
    run_script(source, "commit.creating", json!({ "message": "fix" }))
  }

  fn has_log(ran: &Ran, text: &str) -> bool {
    ran.logs.iter().any(|line| line.contains(text))
  }

  #[test]
  fn before_handlers_see_each_others_changes() {
    let ran = commit(
      r#"
      treq.on("commit.creating", function(e) return { message = e.message .. "+1" } end)
      treq.on("commit.creating", function(e) return { message = e.message .. "+2" } end)
      treq.on("commit.created", function(e) error("not this event") end)
    "#,
    );
    assert_eq!(ran.outcome, Outcome::Continue);
    assert_eq!(ran.changes, json!({ "message": "fix+1+2" }));
    assert!(has_log(&ran, "changed message"));
  }

  #[test]
  fn veto_stops_the_operation_even_inside_pcall() {
    let ran = commit(
      r#"
      treq.on("commit.creating", function(e)
        pcall(function() treq.veto("no fixes on Friday") end)
        return { message = "sneaky" }
      end)
      treq.on("commit.creating", function() error("must not run") end)
    "#,
    );
    assert_eq!(ran.outcome, Outcome::Stop("no fixes on Friday".into()));
    assert_eq!(ran.changes, json!({}));
  }

  #[test]
  fn a_failing_handler_warns_and_the_next_one_still_runs() {
    let ran = commit(
      r#"
      treq.on("commit.creating", function(e) return e.nope.deeper end)
      treq.on("commit.creating", function(e) return { message = "ok" } end)
    "#,
    );
    assert_eq!(ran.outcome, Outcome::Continue);
    assert_eq!(ran.changes, json!({ "message": "ok" }));
    assert!(has_log(&ran, "error: failed: t.lua:2:"), "{:?}", ran.logs);
  }

  #[test]
  fn on_error_block_stops_the_operation() {
    let ran = commit(
      r#"treq.on("commit.creating", { on_error = "block" }, function(e) error("boom") end)"#,
    );
    let Outcome::Stop(reason) = ran.outcome else {
      panic!("not stopped: {:?}", ran.logs)
    };
    assert!(reason.contains("boom"), "{reason}");
  }

  #[test]
  fn endless_loops_stop_even_when_the_script_catches_the_error() {
    for body in [
      "while true do end",
      "while true do pcall(function() while true do end end) end",
      "pcall(function() while true do end end) return { message = 'late' }",
    ] {
      let started = Instant::now();
      let ran = commit(&format!(
        "treq.on('commit.creating', function(e) {body} end)"
      ));
      assert!(started.elapsed() < Duration::from_secs(5), "{body}");
      assert!(
        has_log(&ran, "stopped after 250 ms"),
        "{body}: {:?}",
        ran.logs
      );
      assert_eq!(ran.changes, json!({}), "{body}");
    }
  }

  #[test]
  fn too_much_memory_fails_the_handler_only() {
    let ran = commit(
      "treq.on('commit.creating', function(e) local t = {} \
       while true do t[#t + 1] = string.rep('x', 100000) .. #t end end)",
    );
    assert_eq!(ran.outcome, Outcome::Continue);
    assert!(has_log(&ran, "memory"), "{:?}", ran.logs);
  }

  #[test]
  fn time_inside_a_treq_call_does_not_count() {
    let ran = run_script(
      "treq.on('commit.created', function(e) \
         if treq.exec('slow').ok then treq.log('still running') end end)",
      "commit.created",
      json!({}),
    );
    assert!(has_log(&ran, "info: still running"), "{:?}", ran.logs);
  }

  #[test]
  fn scripts_reach_nothing_outside_the_sandbox() {
    let ran = commit(
      r#"
      treq.on("commit.creating", function(e)
        local open = {}
        for name, value in pairs({
          io = io or false, require = require or false, package = package or false,
          loadstring = loadstring or false, execute = os.execute or false,
          getenv = os.getenv or false, exit = os.exit or false, getfenv = getfenv or false,
        }) do
          if value then table.insert(open, name) end
        end
        for _, attack in { function() string.rep = nil end, function() treq.push = nil end,
          function() treq.store.get = nil end } do
          if pcall(attack) then table.insert(open, "write") end
        end
        return { message = table.concat(open, ",") }
      end)
    "#,
    );
    assert_eq!(ran.changes, json!({ "message": "" }), "{:?}", ran.logs);
  }

  #[test]
  fn before_hooks_can_read_but_not_act() {
    let ran = commit(
      r#"
      treq.on("commit.creating", function(e)
        assert(treq.store.get("k").tries == 2)
        treq.push(7)
      end)
    "#,
    );
    assert_eq!(ran.calls, [r#"store.get["k"]"#]);
    assert!(
      has_log(&ran, "treq.push works only in an after hook"),
      "{:?}",
      ran.logs
    );
  }

  #[test]
  fn after_hooks_act_and_can_catch_a_failed_call() {
    let ran = run_script(
      r#"
      treq.on("workspace.merged", function(e)
        for _, child in treq.workspace.children(e.workspace) do treq.notify(child.branch) end
        local ok, err = pcall(treq.push, e.workspace)
        if not ok then treq.log(err) end
        treq.store.set("last", { id = e.workspace.id })
      end)
    "#,
      "workspace.merged",
      json!({ "workspace": { "id": 7 } }),
    );
    assert_eq!(
      ran.calls,
      [
        r#"workspace.children[{"id":7}]"#,
        r#"notify["a"]"#,
        r#"notify["b"]"#,
        r#"push[{"id":7}]"#,
        r#"store.set["last",{"id":7}]"#,
      ]
    );
    assert!(has_log(&ran, "treq.push: no remote"), "{:?}", ran.logs);
  }

  #[test]
  fn missing_values_reach_the_script_as_nil() {
    let ran = run_script(
      r#"treq.on("commit.creating", function(e)
        return { message = tostring(e.workspace) .. tostring(e.issue.key) }
      end)"#,
      "commit.creating",
      json!({ "workspace": null, "issue": { "key": null } }),
    );
    assert_eq!(
      ran.changes,
      json!({ "message": "nilnil" }),
      "{:?}",
      ran.logs
    );
  }

  #[test]
  fn json_round_trips() {
    let ran = commit(
      r#"treq.on("commit.creating", function(e)
        return { message = treq.json.decode(treq.json.encode({ a = { 1, 2 } })).a[2] .. "" }
      end)"#,
    );
    assert_eq!(ran.changes, json!({ "message": "2" }), "{:?}", ran.logs);
  }

  #[test]
  fn load_errors_name_the_file_and_run_nothing() {
    let check = |source: &str| {
      check_syntax(&Script {
        name: "t.lua".into(),
        source: source.into(),
      })
    };
    assert_eq!(
      check("treq.on('agent.idle', function() end)").unwrap(),
      ["agent.idle"]
    );
    assert!(check("treq.on(").unwrap_err().starts_with("t.lua:1:"));
    assert!(check("treq.on('agent.sleepy', print)")
      .unwrap_err()
      .contains("no event"));
    assert!(check("treq.push(1)")
      .unwrap_err()
      .contains("inside a handler"));
    assert!(check("treq.on('agent.idle', { retries = '3' }, print)")
      .unwrap_err()
      .contains("unknown option"));
    let ran =
      commit("treq.on('commit.creating', function() return { message = 'x' } end) error('late')");
    assert_eq!(ran.changes, json!({}));
    assert!(has_log(&ran, "did not load"), "{:?}", ran.logs);
  }
}
