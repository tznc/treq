//! Modes of an agent provider: named presets, such as `deep` and `fast` for
//! Claude, that start the agent with its own model, effort, permission mode
//! and extra instructions. Every profile of the provider can use them. Each
//! provider can mark one mode as its default.

use serde::{Deserialize, Serialize};

use super::agent_profiles::validate_name;

/// The app setting holding every provider's modes, as JSON.
pub const MODES_SETTING: &str = "agent_modes";

/// The permission modes a mode can start in.
pub const PERMISSION_MODES: [&str; 2] = ["acceptEdits", "plan"];

/// One preset of a provider. Unset fields keep the agent's own default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Mode {
  pub name: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub model: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub effort: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub permission_mode: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub instructions: Option<String>,
}

/// The modes of one provider, and which one it starts with. Unknown fields
/// are refused so the earlier per-profile modes are dropped, not merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderModes {
  pub agent: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub default: Option<String>,
  pub modes: Vec<Mode>,
}

/// Every provider's modes, as stored in [`MODES_SETTING`].
pub type Modes = Vec<ProviderModes>;

/// The modes stored in [`MODES_SETTING`]; nothing when unset or invalid.
pub fn parse(json: Option<&str>) -> Modes {
  json
    .and_then(|raw| serde_json::from_str(raw).ok())
    .unwrap_or_default()
}

pub fn to_json(modes: &Modes) -> String {
  serde_json::to_string(modes).unwrap_or_else(|e| {
    log::error!("Could not serialize agent modes: {e}");
    "[]".into()
  })
}

/// `agent`'s modes, in the order they were added.
pub fn modes_for<'a>(all: &'a Modes, agent: &str) -> &'a [Mode] {
  find(all, agent).map_or(&[], |p| p.modes.as_slice())
}

fn find<'a>(all: &'a Modes, agent: &str) -> Option<&'a ProviderModes> {
  all.iter().find(|p| p.agent == agent)
}

/// `all` with the provider's entry changed by `edit`, created if missing.
fn with_provider(
  all: &Modes,
  agent: &str,
  edit: impl FnOnce(&mut ProviderModes) -> Result<(), String>,
) -> Result<Modes, String> {
  let mut all = all.clone();
  let index = match all.iter().position(|p| p.agent == agent) {
    Some(index) => index,
    None => {
      all.push(ProviderModes {
        agent: agent.into(),
        ..Default::default()
      });
      all.len() - 1
    }
  };
  edit(&mut all[index])?;
  all.retain(|p| !p.modes.is_empty());
  Ok(all)
}

/// `None` for a blank value.
fn set(value: Option<String>) -> Option<String> {
  value
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
}

/// The name a mode saved with a blank name gets.
pub const DEFAULT_MODE: &str = "default";

/// `all` with `mode` saved for the provider: added, or replacing the mode
/// of the same name. Names follow profile names; empty fields are unset.
/// A blank name saves [`DEFAULT_MODE`], which becomes the provider's default
/// when it has none.
pub fn save(all: &Modes, agent: &str, mode: Mode) -> Result<Modes, String> {
  let blank = mode.name.trim().is_empty();
  let name = if blank { DEFAULT_MODE } else { &mode.name };
  let mode = Mode {
    name: validate_name(name)?,
    model: set(mode.model),
    effort: set(mode.effort),
    permission_mode: set(mode.permission_mode),
    instructions: set(mode.instructions),
  };
  if let Some(permission) = &mode.permission_mode {
    if !PERMISSION_MODES.contains(&permission.as_str()) {
      return Err(format!("Unknown permission mode {permission}"));
    }
  }
  with_provider(all, agent, |p| {
    if blank && p.default.is_none() {
      p.default = Some(mode.name.clone());
    }
    match p.modes.iter_mut().find(|m| m.name == mode.name) {
      Some(existing) => *existing = mode,
      None => p.modes.push(mode),
    }
    Ok(())
  })
}

/// `all` with the provider's mode `old` replaced by `mode`, which may have
/// a new name. A renamed default stays the default.
pub fn rename(all: &Modes, agent: &str, old: &str, mode: Mode) -> Result<Modes, String> {
  let new = match mode.name.trim() {
    "" => DEFAULT_MODE.to_string(),
    name => validate_name(name)?,
  };
  let saved = save(all, agent, mode)?;
  if new == old {
    return Ok(saved);
  }
  let was_default = find(all, agent).and_then(|p| p.default.as_deref()) == Some(old);
  let removed = remove(&saved, agent, old);
  if was_default {
    return set_default(&removed, agent, Some(&new));
  }
  Ok(removed)
}

/// `all` without the provider's mode `name`; it stops being the default.
pub fn remove(all: &Modes, agent: &str, name: &str) -> Modes {
  with_provider(all, agent, |p| {
    p.modes.retain(|m| m.name != name);
    if p.default.as_deref() == Some(name) {
      p.default = None;
    }
    Ok(())
  })
  .unwrap_or_else(|e| {
    log::warn!("Could not remove mode {name} from {agent}: {e}");
    all.clone()
  })
}

/// `all` with the provider's default mode set, or cleared with `None`.
pub fn set_default(all: &Modes, agent: &str, name: Option<&str>) -> Result<Modes, String> {
  if let Some(name) = name {
    if !modes_for(all, agent).iter().any(|m| m.name == name) {
      return Err(format!("{agent} has no mode named {name}"));
    }
  }
  with_provider(all, agent, |p| {
    p.default = name.map(str::to_string);
    Ok(())
  })
}

/// The mode a session of `agent` starts with: the chosen one, else the
/// provider's default. `None` keeps the agent's own settings.
pub fn resolve(all: &Modes, agent: &str, chosen: Option<&str>) -> Option<Mode> {
  let entry = find(all, agent)?;
  [chosen, entry.default.as_deref()]
    .into_iter()
    .flatten()
    .find_map(|name| entry.modes.iter().find(|m| m.name == name).cloned())
}

/// `profile` or `profile/mode`, as `@work/deep` and `--profile work/deep`
/// write it.
pub fn split_target(target: &str) -> (&str, Option<&str>) {
  match target.split_once('/') {
    Some((profile, mode)) => (profile, Some(mode).filter(|m| !m.is_empty())),
    None => (target, None),
  }
}

/// Typed launch arguments that start `agent` in `mode` (remote hosts); empty without modes.
pub fn cli_args(agent: &str, mode: &Mode) -> Vec<String> {
  let set = |flag: &str, value: &Option<String>| {
    value
      .iter()
      .flat_map(|v| [flag.to_string(), v.clone()])
      .collect::<Vec<_>>()
  };
  let config = |key: &str, value: &Option<String>| {
    value
      .iter()
      .flat_map(|v| ["-c".to_string(), format!("{key}={v}")])
      .collect::<Vec<_>>()
  };
  match agent {
    "claude" => [
      set("--model", &mode.model),
      set("--effort", &mode.effort),
      set("--permission-mode", &mode.permission_mode),
      set("--append-system-prompt", &mode.instructions),
    ]
    .concat(),
    "codex" => [
      set("-m", &mode.model),
      config("model_reasoning_effort", &mode.effort),
      config("developer_instructions", &mode.instructions),
    ]
    .concat(),
    // Gemini takes no effort or instructions at launch.
    "gemini" => {
      let approval = mode.permission_mode.as_ref().map(|p| match p.as_str() {
        "plan" => "plan".to_string(),
        _ => "auto_edit".to_string(),
      });
      [set("-m", &mode.model), set("--approval-mode", &approval)].concat()
    }
    _ => Vec::new(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn mode(name: &str) -> Mode {
    Mode {
      name: name.into(),
      ..Default::default()
    }
  }

  fn deep() -> Mode {
    Mode {
      name: "deep".into(),
      model: Some("opus".into()),
      effort: Some("high".into()),
      permission_mode: Some("plan".into()),
      instructions: Some("Think it through.".into()),
    }
  }

  #[test]
  fn round_trips_through_json_and_drops_bad_json() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    assert_eq!(parse(Some(&to_json(&all))), all);
    assert!(parse(None).is_empty());
    assert!(parse(Some("{not json")).is_empty());
    // Unset fields stay out of the stored JSON.
    let plain = save(&Vec::new(), "claude", mode("fast")).unwrap();
    assert_eq!(
      to_json(&plain),
      r#"[{"agent":"claude","modes":[{"name":"fast"}]}]"#
    );
  }

  #[test]
  fn saves_modes_per_provider() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    let all = save(&all, "claude", mode("fast")).unwrap();
    let all = save(&all, "codex", mode("fast")).unwrap();
    let names = |agent: &str| -> Vec<String> {
      modes_for(&all, agent)
        .iter()
        .map(|m| m.name.clone())
        .collect()
    };
    assert_eq!(names("claude"), ["deep", "fast"]);
    assert_eq!(names("codex"), ["fast"]);
    assert!(modes_for(&all, "gemini").is_empty());
  }

  #[test]
  fn a_blank_name_saves_the_default_mode() {
    let all = save(&Vec::new(), "claude", mode("  ")).unwrap();
    assert_eq!(modes_for(&all, "claude"), [mode("default")]);
    assert_eq!(resolve(&all, "claude", None), Some(mode("default")));
    // An existing default is kept.
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    let all = set_default(&all, "claude", Some("deep")).unwrap();
    let all = save(&all, "claude", mode("")).unwrap();
    assert_eq!(resolve(&all, "claude", None), Some(deep()));
  }

  #[test]
  fn renaming_a_mode_replaces_it_and_keeps_it_the_default() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    let all = save(&all, "claude", mode("fast")).unwrap();
    let all = set_default(&all, "claude", Some("deep")).unwrap();
    let renamed = Mode {
      name: "thorough".into(),
      ..deep()
    };
    let all = rename(&all, "claude", "deep", renamed.clone()).unwrap();
    assert_eq!(modes_for(&all, "claude"), [mode("fast"), renamed.clone()]);
    assert_eq!(resolve(&all, "claude", None), Some(renamed));
    // A bad new name changes nothing.
    rename(&all, "claude", "thorough", mode("Bad Name")).unwrap_err();
  }

  #[test]
  fn saving_a_mode_of_the_same_name_replaces_it() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    let edited = Mode {
      model: Some("sonnet".into()),
      ..deep()
    };
    let all = save(&all, "claude", edited.clone()).unwrap();
    assert_eq!(modes_for(&all, "claude"), [edited]);
  }

  #[test]
  fn blank_fields_are_unset_and_bad_values_refused() {
    let blank = Mode {
      name: " fast ".into(),
      model: Some("  ".into()),
      instructions: Some("".into()),
      ..Default::default()
    };
    let all = save(&Vec::new(), "claude", blank).unwrap();
    assert_eq!(modes_for(&all, "claude"), [mode("fast")]);
    save(&all, "claude", mode("Deep Work")).unwrap_err();
    let bad_permission = Mode {
      permission_mode: Some("yolo".into()),
      ..mode("x")
    };
    save(&all, "claude", bad_permission).unwrap_err();
  }

  #[test]
  fn removing_the_default_mode_clears_the_default() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    let all = save(&all, "claude", mode("fast")).unwrap();
    let all = set_default(&all, "claude", Some("deep")).unwrap();
    let all = remove(&all, "claude", "deep");
    assert_eq!(modes_for(&all, "claude"), [mode("fast")]);
    assert_eq!(resolve(&all, "claude", None), None);
  }

  #[test]
  fn the_default_must_be_one_of_the_providers_modes() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    set_default(&all, "claude", Some("fast")).unwrap_err();
    let all = set_default(&all, "claude", Some("deep")).unwrap();
    let cleared = set_default(&all, "claude", None).unwrap();
    assert_eq!(resolve(&cleared, "claude", None), None);
  }

  #[test]
  fn resolves_the_chosen_mode_then_the_default() {
    let all = save(&Vec::new(), "claude", deep()).unwrap();
    let all = save(&all, "claude", mode("fast")).unwrap();
    let all = set_default(&all, "claude", Some("fast")).unwrap();
    assert_eq!(resolve(&all, "claude", Some("deep")), Some(deep()));
    assert_eq!(resolve(&all, "claude", None), Some(mode("fast")));
    // A mode the provider doesn't have falls back to its default.
    assert_eq!(resolve(&all, "claude", Some("gone")), Some(mode("fast")));
    assert_eq!(resolve(&all, "codex", Some("deep")), None);
  }

  #[test]
  fn drops_the_earlier_per_profile_modes() {
    let old = r#"[{"agent":"claude","profile":"work","modes":[{"name":"deep"}]}]"#;
    assert!(parse(Some(old)).is_empty());
  }

  #[test]
  fn splits_profile_and_mode() {
    assert_eq!(split_target("work"), ("work", None));
    assert_eq!(split_target("work/deep"), ("work", Some("deep")));
    assert_eq!(split_target("work/"), ("work", None));
  }

  #[test]
  fn turns_a_mode_into_agent_arguments() {
    assert_eq!(
      cli_args("claude", &deep()),
      [
        "--model",
        "opus",
        "--effort",
        "high",
        "--permission-mode",
        "plan",
        "--append-system-prompt",
        "Think it through.",
      ]
    );
    assert_eq!(
      cli_args("codex", &deep()),
      [
        "-m",
        "opus",
        "-c",
        "model_reasoning_effort=high",
        "-c",
        "developer_instructions=Think it through.",
      ]
    );
    // Gemini: the model and approval mode; no effort or instructions flag.
    assert_eq!(
      cli_args("gemini", &deep()),
      ["-m", "opus", "--approval-mode", "plan"]
    );
    let edits = Mode {
      permission_mode: Some("acceptEdits".into()),
      ..mode("edits")
    };
    assert_eq!(cli_args("gemini", &edits), ["--approval-mode", "auto_edit"]);
    assert!(cli_args("claude", &mode("plain")).is_empty());
    assert!(cli_args("cursor", &deep()).is_empty());
  }
}
