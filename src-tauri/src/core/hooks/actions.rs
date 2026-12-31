//! What a script's `treq` calls do, through the same functions the app and
//! the CLI use.

use super::events::EventDef;
use super::runtime::Host;
use super::{engine, run_log, workspace_value};
use crate::core::workspaces::{self, MaybeEmptyParam, WorkspaceMetadata};
use crate::local_db::{self, Workspace};
use crate::lock_ext::LockExt;
use crate::result_ext::ResultExt;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Agents one workspace's hooks can start or message per hour, so a hook
/// that answers every idle agent cannot run up a bill overnight.
const AGENT_ACTIONS_PER_HOUR: i64 = 10;
const HOUR_MS: u64 = 60 * 60 * 1000;
const EXEC_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of each output stream `treq.exec` returns.
const EXEC_OUTPUT_LIMIT: usize = 64 * 1024;

pub struct TreqHost {
  repo: String,
  script: String,
  event: &'static EventDef,
  /// The event's workspace, where `treq.exec` starts.
  workspace_id: Option<i64>,
}

fn text<'a>(options: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
  match options.get(key) {
    None | Some(Value::Null) => Ok(None),
    Some(Value::String(text)) => Ok(Some(text)),
    Some(_) => Err(format!("'{key}' must be text")),
  }
}

fn text_arg<'a>(args: &'a [Value], index: usize, name: &str) -> Result<&'a str, String> {
  args
    .get(index)
    .and_then(Value::as_str)
    .ok_or_else(|| format!("{name} must be text"))
}

/// The options table at `index`, with only `known` keys.
fn options(args: &[Value], index: usize, known: &[&str]) -> Result<Value, String> {
  match args.get(index) {
    None | Some(Value::Null) => Ok(json!({})),
    Some(Value::Object(map)) => match map.keys().find(|key| !known.contains(&key.as_str())) {
      Some(key) => Err(format!(
        "unknown option '{key}'. It takes: {}",
        known.join(", ")
      )),
      None => Ok(Value::Object(map.clone())),
    },
    Some(_) => Err("the options must be a table".into()),
  }
}

fn workspace_id(value: Option<&Value>) -> Result<i64, String> {
  let id = match value {
    Some(Value::Object(workspace)) => workspace.get("id"),
    other => other,
  };
  id.and_then(|id| {
    id.as_i64()
      .or_else(|| id.as_f64().filter(|n| n.fract() == 0.0).map(|n| n as i64))
  })
  .ok_or_else(|| "the first argument must be a workspace or its id".to_string())
}

impl TreqHost {
  pub fn new(
    repo: &str,
    script: &str,
    event: &'static EventDef,
    payload: &Map<String, Value>,
  ) -> Self {
    Self {
      repo: repo.to_string(),
      script: script.to_string(),
      event,
      workspace_id: payload
        .get("workspace")
        .and_then(|workspace| workspace["id"].as_i64()),
    }
  }

  fn workspace(&self, args: &[Value]) -> Result<Workspace, String> {
    let id = workspace_id(args.first())?;
    local_db::get_workspace_by_id(&self.repo, id)?
      .filter(|workspace| !workspace.archived)
      .ok_or_else(|| format!("there is no workspace {id}"))
  }

  fn create(&self, args: &[Value]) -> Result<Value, String> {
    let options = options(
      args,
      0,
      &["branch", "title", "description", "source_branch"],
    )?;
    let branch = text(&options, "branch")?.ok_or("'branch' is required")?;
    let workspace = workspaces::create_new_workspace(
      &self.repo,
      branch,
      text(&options, "source_branch")?,
      WorkspaceMetadata {
        title: text(&options, "title")?.map(str::to_string),
        description: text(&options, "description")?.map(str::to_string),
        ..Default::default()
      },
      None,
    )?;
    crate::core::checks::run_new_workspace_setup(&workspace)?;
    Ok(workspace_value(&workspace))
  }

  fn set(&self, args: &[Value]) -> Result<Value, String> {
    let workspace = self.workspace(args)?;
    let options = options(args, 1, &["title", "description", "target"])?;
    let field = |key| -> Result<MaybeEmptyParam<String>, String> {
      Ok(match text(&options, key)? {
        None => MaybeEmptyParam::Omitted,
        Some("") => MaybeEmptyParam::EmptyValue,
        Some(value) => MaybeEmptyParam::Some(value.to_string()),
      })
    };
    let updated = workspaces::update_workspace_with_title(
      &self.repo,
      workspace.id,
      field("target")?,
      field("title")?,
      field("description")?,
    )?;
    Ok(workspace_value(&updated))
  }

  /// Counts an agent start or message, and tells the user when a workspace
  /// runs out.
  fn claim_agent_action(&self, workspace: &Workspace) -> Result<(), String> {
    let claimed = local_db::claim_hook_agent_action(
      &self.repo,
      workspace.id,
      crate::agent_dispatch::now_millis(),
      HOUR_MS,
      AGENT_ACTIONS_PER_HOUR,
    )?;
    if claimed.is_some() {
      return Ok(());
    }
    let message =
      format!("Hooks used all {AGENT_ACTIONS_PER_HOUR} agent starts and messages of this hour");
    self
      .notify(Some(&workspace.branch_name), &message)
      .warn_on_err("notify about the hook agent limit");
    Err(message)
  }

  fn agent_start(&self, args: &[Value]) -> Result<Value, String> {
    let workspace = self.workspace(args)?;
    let options = options(args, 1, &["prompt", "agent", "mode"])?;
    let prompt = text(&options, "prompt")?.ok_or("'prompt' is required")?;
    let mode = crate::cli::parse_agent_mode_or_default(text(&options, "mode")?)?;
    let agent = match text(&options, "agent")? {
      Some(agent) => agent.to_string(),
      None => crate::cli::resolve_default_agent(&self.repo),
    };
    self.claim_agent_action(&workspace)?;
    crate::cli::dispatch_agent_request(
      &self.repo,
      &workspace.branch_name,
      prompt,
      mode,
      &agent,
      None,
      &uuid::Uuid::new_v4().to_string(),
    )?;
    Ok(Value::Null)
  }

  fn agent_send(&self, args: &[Value]) -> Result<Value, String> {
    let workspace = self.workspace(args)?;
    let message = text_arg(args, 1, "the message")?;
    self.claim_agent_action(&workspace)?;
    crate::cli::dispatch_agent_type(&self.repo, &workspace.branch_name, message)?;
    Ok(Value::Null)
  }

  fn checks_last(&self, args: &[Value]) -> Result<Value, String> {
    let workspace = self.workspace(args)?;
    let filenames = self.workflows(args.get(1).and_then(Value::as_str))?;
    let mut newest: Option<(i64, String, String)> = None;
    for filename in filenames {
      if let Some((id, status)) =
        crate::core::latest_workflow_run_sync(&self.repo, workspace.id, &filename)?
      {
        if newest.as_ref().is_none_or(|(newest, _, _)| id > *newest) {
          newest = Some((id, filename, status));
        }
      }
    }
    Ok(newest.map_or(
      Value::Null,
      |(_, workflow, status)| json!({ "workflow": workflow, "status": status }),
    ))
  }

  /// The repository's workflow files, or the one named.
  fn workflows(&self, named: Option<&str>) -> Result<Vec<String>, String> {
    let all: Vec<String> = crate::core::list_workflows_sync(&self.repo)?
      .into_iter()
      .map(|workflow| workflow.filename)
      .collect();
    match named {
      None => Ok(all),
      Some(named) => all
        .into_iter()
        .find(|filename| filename == named)
        .map(|filename| vec![filename])
        .ok_or_else(|| format!("there is no workflow '{named}'")),
    }
  }

  fn checks_run(&self, args: &[Value]) -> Result<Value, String> {
    let workspace = self.workspace(args)?;
    if !crate::core::is_repo_trusted(&self.repo) {
      return Err("checks need this repository's trust. Run one from the app first.".into());
    }
    let path = crate::auto_rebase::get_full_workspace_path(&workspace);
    let mut ran = Vec::new();
    for filename in self.workflows(args.get(1).and_then(Value::as_str))? {
      let jobs = crate::core::run_workflow_sync(&self.repo, &filename, workspace.id, &path)?;
      let passed = jobs.iter().all(|job| job.success);
      ran.push((
        passed,
        json!({ "workflow": filename, "status": status(passed) }),
      ));
    }
    let passed = ran.iter().all(|(passed, _)| *passed);
    let workflows: Vec<Value> = ran.into_iter().map(|(_, value)| value).collect();
    Ok(json!({ "status": status(passed), "workflows": workflows }))
  }

  fn pr_get(&self, args: &[Value]) -> Result<Value, String> {
    let workspace = self.workspace(args)?;
    let pr = crate::github::get_pr_info_via_gh_impl(
      &crate::core::github_cli::gh_path()?,
      &self.repo,
      &workspace.branch_name,
      &crate::binary_paths::get_extended_path(),
    )?;
    Ok(pr.as_ref().map_or(Value::Null, crate::github::pr_value))
  }

  fn pr_open(&self, args: &[Value]) -> Result<Value, String> {
    use crate::core::github_cli;
    let workspace = self.workspace(args)?;
    let options = options(args, 1, &["title", "body", "draft"])?;
    let draft = match options.get("draft") {
      None => true,
      Some(Value::Bool(draft)) => *draft,
      Some(_) => return Err("'draft' must be true or false".into()),
    };
    let remote = github_cli::remote(&self.repo)?.ok_or("this repository is not on GitHub")?;
    let title = text(&options, "title")?.unwrap_or(&workspace.title);
    let title = if title.trim().is_empty() {
      &workspace.branch_name
    } else {
      title
    };
    let base = match &workspace.target_branch {
      Some(target) => target.clone(),
      None => crate::core::get_repo_default_branch(&self.repo)?,
    };
    workspaces::push_workspace_to_remote(&self.repo, Some(workspace.id))?;
    let number = github_cli::create_pr(
      &remote.full_name,
      title,
      text(&options, "body")?
        .or(workspace.description.as_deref())
        .unwrap_or_default(),
      &base,
      &github_cli::pr_head(&self.repo, &workspace.branch_name),
      draft,
    )?;
    Ok(json!({ "number": number }))
  }

  /// Where `treq.exec` runs for workspace `id`: its directory, or the home
  /// checkout when this event says it went. Any other missing workspace is an
  /// error, so a command meant for it never touches the home checkout.
  fn exec_dir(&self, id: i64) -> Result<String, String> {
    let path = local_db::get_workspace_by_id(&self.repo, id)?
      .map(|workspace| crate::auto_rebase::get_full_workspace_path(&workspace))
      .filter(|path| std::path::Path::new(path).is_dir());
    let went = matches!(
      self.event.name,
      "workspace.archived" | "workspace.deleted" | "workspace.merged"
    );
    match path {
      Some(path) => Ok(path),
      None if went && self.workspace_id == Some(id) => Ok(self.repo.clone()),
      None => Err(format!("workspace {id} is gone")),
    }
  }

  fn exec(&self, args: &[Value]) -> Result<Value, String> {
    let script = text_arg(args, 0, "the command")?;
    let options = options(args, 1, &["workspace", "env", "timeout"])?;
    let timeout = match options.get("timeout") {
      None => EXEC_TIMEOUT,
      Some(seconds) => match seconds.as_f64() {
        Some(seconds) if seconds > 0.0 && seconds <= EXEC_TIMEOUT.as_secs_f64() => {
          Duration::from_secs_f64(seconds)
        }
        _ => {
          return Err(format!(
            "'timeout' must be 1 to {} seconds",
            EXEC_TIMEOUT.as_secs()
          ))
        }
      },
    };
    let mut env: HashMap<String, String> = match options.get("env") {
      None => HashMap::new(),
      Some(env) => serde_json::from_value(env.clone())
        .map_err(|e| format!("'env' must be a table of text values: {e}"))?,
    };
    env.insert(engine::DEPTH_VAR.into(), engine::depth().to_string());
    let cwd = match options.get("workspace") {
      Some(workspace) => self.exec_dir(workspace_id(Some(workspace))?)?,
      None => self
        .workspace_id
        .map_or_else(|| Ok(self.repo.clone()), |id| self.exec_dir(id))?,
    };

    let output: Arc<Mutex<[String; 2]>> = Arc::default();
    let sink = output.clone();
    let outcome = crate::core::shell_step::run(
      &crate::core::shell_step::ShellStep {
        script,
        cwd: std::path::Path::new(&cwd),
        env: Some(&env),
        timeout,
      },
      Arc::new(move |stream, line| {
        let mut output = sink.lock_or_recover();
        let into = &mut output[usize::from(stream == "stderr")];
        if into.len() + line.len() < EXEC_OUTPUT_LIMIT {
          into.push_str(line);
          into.push('\n');
        }
      }),
    )?;
    let code = match &outcome {
      crate::core::shell_step::StepOutcome::Exited(status) => status.code(),
      crate::core::shell_step::StepOutcome::TimedOut => {
        return Err(format!("stopped after {} seconds", timeout.as_secs_f64()))
      }
    };
    let [stdout, stderr] = std::mem::take(&mut *output.lock_or_recover());
    Ok(json!({ "ok": outcome.success(), "code": code, "stdout": stdout, "stderr": stderr }))
  }

  fn notify(&self, branch: Option<&str>, message: &str) -> Result<(), String> {
    let message =
      crate::notify_dispatch::normalize_message(message).ok_or("the message is empty")?;
    crate::cli::dispatch_notify_request(&crate::notify_dispatch::NotifyDispatchRequest {
      kind: crate::notify_dispatch::NOTIFY_KIND.to_string(),
      request_id: uuid::Uuid::new_v4().to_string(),
      repo: self.repo.clone(),
      workspace: branch.map(str::to_string),
      event: crate::notify_dispatch::NotifyEvent::Message,
      message: Some(message),
    })
    .map(drop)
  }

  /// The branch of the event's workspace, which a notification names.
  fn event_branch(&self) -> Option<String> {
    local_db::get_workspace_by_id(&self.repo, self.workspace_id?)
      .ok()
      .flatten()
      .map(|workspace| workspace.branch_name)
  }
}

fn status(passed: bool) -> &'static str {
  if passed {
    "passed"
  } else {
    "failed"
  }
}

impl Host for TreqHost {
  fn call(&self, name: &str, args: &[Value]) -> Result<Value, String> {
    let values = |list: Vec<Workspace>| list.iter().map(workspace_value).collect::<Value>();
    match name {
      "workspace.get" => Ok(
        local_db::get_workspace_by_id(&self.repo, workspace_id(args.first())?)?
          .as_ref()
          .map_or(Value::Null, workspace_value),
      ),
      "workspace.list" => Ok(values(workspaces::list_workspaces(&self.repo)?)),
      "workspace.children" => {
        // The parent may be merged and gone, so an event's table is enough.
        let branch = match args.first().and_then(|ws| ws["branch"].as_str()) {
          Some(branch) => branch.to_string(),
          None => self.workspace(args)?.branch_name,
        };
        Ok(values(local_db::get_workspaces_by_target_branch(
          &self.repo, &branch,
        )?))
      }
      "workspace.has_changes" => {
        workspaces::workspace_has_changes(&self.repo, workspace_id(args.first())?).map(Value::Bool)
      }
      "workspace.create" => self.create(args),
      "workspace.set" => self.set(args),
      "workspace.archive" => {
        workspaces::archive_workspace(&self.repo, &self.workspace(args)?.id).map(|_| Value::Null)
      }
      "commit" => workspaces::commit_workspace_changes_with_auto_push(
        &self.repo,
        Some(self.workspace(args)?.id),
        text_arg(args, 1, "the message")?,
      )
      .map(|_| Value::Null),
      "push" => workspaces::push_workspace_to_remote(&self.repo, Some(self.workspace(args)?.id))
        .map(|_| Value::Null),
      "agent.start" => self.agent_start(args),
      "agent.send" => self.agent_send(args),
      "checks.last" => self.checks_last(args),
      "checks.run" => self.checks_run(args),
      "pr.get" => self.pr_get(args),
      "pr.open" => self.pr_open(args),
      "exec" => self.exec(args),
      "notify" => self
        .notify(
          self.event_branch().as_deref(),
          text_arg(args, 0, "the message")?,
        )
        .map(|()| Value::Null),
      "store.get" => match local_db::hook_store_get(&self.repo, text_arg(args, 0, "the key")?)? {
        Some(json) => serde_json::from_str(&json).map_err(|e| e.to_string()),
        None => Ok(Value::Null),
      },
      "store.set" => {
        let value = args
          .get(1)
          .filter(|value| !value.is_null())
          .map(Value::to_string);
        local_db::hook_store_set(&self.repo, text_arg(args, 0, "the key")?, value.as_deref())
          .map(|()| Value::Null)
      }
      "store.delete" => local_db::hook_store_set(&self.repo, text_arg(args, 0, "the key")?, None)
        .map(|()| Value::Null),
      _ => Err("unknown call".into()),
    }
  }

  fn log(&self, level: &str, message: &str) {
    run_log::write(&self.repo, &self.script, self.event.name, level, message);
    // A stopped operation already reports why.
    if level == "error" && self.event.before {
      engine::warn(format!(
        "Hook {} ({}) {message}",
        self.script, self.event.name
      ));
    }
  }
}
