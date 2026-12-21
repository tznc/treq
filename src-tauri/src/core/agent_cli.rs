use crate::result_ext::ResultExt;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

const FILE_PREFIX: &str = "treq-agent-";
const TREQ_SKILL_MD: &str = include_str!("../../resources/agent-skill/SKILL.md");
const TREQ_REVIEW_SKILL_MD: &str = include_str!("../../resources/agent-review-skill/SKILL.md");
const PROJECT_SKILL_MARKER: &str = ".treq-generated";
const AGENTS_SKILL_RELATIVE: &str = ".agents/skills/treq";
const CLAUDE_SKILL_RELATIVE: &str = ".claude/skills/treq";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCliFiles {
  /// Holds every temp file of one launch, so cleanup names one path.
  pub dir: String,
  pub prompt_path: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub settings_path: Option<String>,
  pub skill_dir: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub agents_skill_path: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub claude_skill_path: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub skill_write_warning: Option<String>,
  /// The task prompt, kept out of the typed command (see [`write_agent_task_file`]).
  #[serde(skip_serializing_if = "Option::is_none")]
  pub task_path: Option<String>,
}

/// The treq-review skill a review session loads, with the repository's
/// review instructions, if any, as its last section.
pub fn review_skill_md(instructions: Option<&str>) -> String {
  match instructions.map(str::trim).filter(|i| !i.is_empty()) {
    Some(text) => format!(
      "{TREQ_REVIEW_SKILL_MD}\n## Repository instructions\n\nThe repository adds these instructions. Follow them where they differ from the steps above.\n\n{text}\n"
    ),
    None => TREQ_REVIEW_SKILL_MD.to_string(),
  }
}

/// Write the agent system prompt, optional Claude settings, and bundled Treq
/// skill pack, plus `review_skill` for a review session.
pub fn write_agent_cli_files(
  prompt: &str,
  settings_json: Option<&str>,
  cwd: Option<&str>,
  review_skill: Option<&str>,
) -> Result<AgentCliFiles, String> {
  let dir = std::env::temp_dir().join(format!("{FILE_PREFIX}{}", uuid::Uuid::new_v4()));
  create_private_dir(&dir).map_err(|e| format!("Failed to create agent temp dir: {e}"))?;
  let dir = resolve_symlinks(dir);

  let skill_dir = write_treq_skill_pack(&dir)?;
  let mut skill_write_warnings = Vec::new();
  let (agents_skill_path, claude_skill_path) = match cwd {
    Some(path) => {
      let cwd = Path::new(path);
      (
        install_project_treq_skill(cwd, AGENTS_SKILL_RELATIVE, &mut skill_write_warnings),
        install_project_treq_skill(cwd, CLAUDE_SKILL_RELATIVE, &mut skill_write_warnings),
      )
    }
    None => (None, None),
  };

  // Agents may read the workspace copy without a permission prompt.
  let skill_md = claude_skill_path
    .as_ref()
    .or(agents_skill_path.as_ref())
    .map(|path| Path::new(path).join("SKILL.md"))
    .unwrap_or_else(|| skill_dir.join("skills/treq/SKILL.md"));
  let mut prompt_with_skill = format!(
    "{prompt} The Treq skill file is at {}.",
    skill_md.to_string_lossy()
  );
  if let Some(review_skill) = review_skill {
    let path = skill_dir.join("skills/treq-review/SKILL.md");
    write_skill_file(&path, review_skill)?;
    prompt_with_skill.push_str(&format!(
      " This is a Treq review session: before anything else, load the treq-review skill from {} and follow it.",
      path.to_string_lossy()
    ));
  }
  let prompt_path = dir.join("prompt.txt");
  write_private(&prompt_path, &prompt_with_skill)
    .map_err(|e| format!("Failed to write agent prompt file: {e}"))?;

  let settings_path = match settings_json {
    Some(json) => {
      let merged = with_skill_dir_filesystem_access(json, &skill_dir)?;
      let path = dir.join("settings.json");
      fs::write(&path, merged).map_err(|e| format!("Failed to write agent settings file: {e}"))?;
      Some(path_to_string(&path))
    }
    None => None,
  };

  Ok(AgentCliFiles {
    dir: path_to_string(&dir),
    prompt_path: path_to_string(&prompt_path),
    settings_path,
    skill_dir: path_to_string(&skill_dir),
    agents_skill_path,
    claude_skill_path,
    skill_write_warning: if skill_write_warnings.is_empty() {
      None
    } else {
      Some(skill_write_warnings.join(" "))
    },
    task_path: None,
  })
}

/// Writes an agent's task prompt into the launch's temp `dir`. A fresh shell
/// reads the typed command in canonical mode, which caps a line (1024 bytes
/// on macOS, where the Enter is then dropped), so long prompts are never typed.
pub fn write_agent_task_file(dir: &str, task: &str) -> Result<String, String> {
  let path = Path::new(dir).join("task.txt");
  write_private(&path, task).map_err(|e| format!("Failed to write agent task file: {e}"))?;
  Ok(path_to_string(&path))
}

/// Writes the agent's full start command into the launch's temp `dir`, so the
/// terminal types only a short `.` line: paths, profile env and flags would
/// otherwise push it past the canonical-mode cap (see [`write_agent_task_file`]).
pub fn write_agent_start_script(dir: &str, command: &str) -> Result<String, String> {
  let path = Path::new(dir).join("start.sh");
  write_private(&path, &format!("{command}\n"))
    .map_err(|e| format!("Failed to write agent start script: {e}"))?;
  Ok(path_to_string(&path))
}

/// Writes a new file only its owner can read (0600 on Unix): prompts can
/// carry diffs and secrets, and the temp dir is shared.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
  use std::io::Write;
  let mut options = fs::OpenOptions::new();
  options.write(true).create_new(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  options.open(path)?.write_all(contents.as_bytes())
}

/// Creates a new dir only its owner can enter (0700 on Unix), so the
/// settings and skill files inside are private too.
fn create_private_dir(path: &Path) -> std::io::Result<()> {
  let mut builder = fs::DirBuilder::new();
  #[cfg(unix)]
  std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
  builder.create(path)
}

/// Resolves symlinks in the temp dir path: macOS TMPDIR is /var/folders/...,
/// a symlink to /private/var/..., and agents check access against the resolved
/// path. Skipped on Windows, where canonicalize returns a `\\?\` path.
fn resolve_symlinks(dir: PathBuf) -> PathBuf {
  #[cfg(unix)]
  if let Ok(resolved) = dir.canonicalize() {
    return resolved;
  }
  dir
}

/// Delete temp files previously created by [`write_agent_cli_files`].
/// Refuses paths that are not `treq-agent-*` files or dirs under the process
/// temp dir, or paths inside one.
pub fn cleanup_agent_cli_files(paths: &[String]) -> Result<(), String> {
  let temp_dir = std::env::temp_dir()
    .canonicalize()
    .map_err(|e| format!("Failed to resolve temp dir: {e}"))?;

  for path in paths {
    if path.is_empty() {
      continue;
    }
    let candidate = Path::new(path);
    let Ok(canonical) = candidate.canonicalize() else {
      continue;
    };
    if !is_safe_agent_cli_temp_path(&canonical, &temp_dir) && !is_safe_project_skill_dir(&canonical)
    {
      return Err(format!(
        "Refusing to delete path outside treq agent temp files: {path}"
      ));
    }
    if canonical.is_dir() {
      fs::remove_dir_all(&canonical).best_effort();
    } else {
      fs::remove_file(&canonical).best_effort();
    }
  }
  Ok(())
}

fn write_treq_skill_pack(dir: &Path) -> Result<PathBuf, String> {
  let skill_dir = dir.join("skills");
  let copies = [
    skill_dir.join("skills/treq/SKILL.md"),
    skill_dir.join(".claude/skills/treq/SKILL.md"),
    skill_dir.join(".agents/skills/treq/SKILL.md"),
  ];
  for path in &copies {
    write_skill_file(path, TREQ_SKILL_MD)?;
  }
  Ok(skill_dir)
}

fn write_skill_file(path: &Path, contents: &str) -> Result<(), String> {
  let parent = path
    .parent()
    .ok_or_else(|| "Invalid skill pack path".to_string())?;
  fs::create_dir_all(parent).map_err(|e| format!("Failed to create skill pack dir: {e}"))?;
  fs::write(path, contents).map_err(|e| format!("Failed to write Treq skill: {e}"))
}

fn install_project_treq_skill(
  cwd: &Path,
  relative: &str,
  warnings: &mut Vec<String>,
) -> Option<String> {
  let skill_dir = cwd.join(relative);
  let marker = skill_dir.join(PROJECT_SKILL_MARKER);
  if skill_dir.exists() && !marker.exists() {
    return None;
  }
  if let Err(e) = fs::create_dir_all(&skill_dir) {
    warnings.push(format!("Failed to create {relative}: {e}"));
    return None;
  }
  if let Err(e) = fs::write(skill_dir.join("SKILL.md"), TREQ_SKILL_MD) {
    warnings.push(format!("Failed to write Treq skill at {relative}: {e}"));
    return None;
  }
  if let Err(e) = fs::write(&marker, "treq\n") {
    warnings.push(format!("Failed to write Treq skill marker: {e}"));
    return None;
  }
  if let Err(e) = super::ignore_generated_dir(&skill_dir) {
    warnings.push(format!("Failed to ignore Treq skill at {relative}: {e}"));
  }
  Some(path_to_string(&skill_dir))
}

fn is_safe_project_skill_dir(canonical: &Path) -> bool {
  let is_known_skill_dir = canonical.ends_with(Path::new(AGENTS_SKILL_RELATIVE))
    || canonical.ends_with(Path::new(CLAUDE_SKILL_RELATIVE));
  is_known_skill_dir && canonical.join(PROJECT_SKILL_MARKER).is_file()
}

fn with_skill_dir_filesystem_access(
  settings_json: &str,
  skill_dir: &Path,
) -> Result<String, String> {
  let mut value: Value = serde_json::from_str(settings_json)
    .map_err(|e| format!("Failed to parse agent settings JSON: {e}"))?;
  value.as_object_mut().and_then(|obj| obj.remove("sandbox"));
  let skill_dir = skill_dir.to_string_lossy().into_owned();
  let filesystem = value
    .pointer_mut("/filesystem")
    .and_then(Value::as_object_mut)
    .ok_or_else(|| "Agent settings JSON is missing filesystem".to_string())?;
  push_unique_path(filesystem, "allowRead", &skill_dir, false)?;
  push_unique_path(filesystem, "allowWrite", &skill_dir, true)?;
  serde_json::to_string_pretty(&value).map_err(|e| format!("Failed to serialize settings: {e}"))
}

fn push_unique_path(
  filesystem: &mut serde_json::Map<String, Value>,
  key: &str,
  path: &str,
  create: bool,
) -> Result<(), String> {
  match filesystem.get_mut(key).and_then(Value::as_array_mut) {
    Some(paths) => {
      if !paths.iter().any(|p| p.as_str() == Some(path)) {
        paths.push(json!(path));
      }
      Ok(())
    }
    None if create => {
      filesystem.insert(key.to_string(), json!([path]));
      Ok(())
    }
    None => Err(format!("Agent settings JSON is missing filesystem.{key}")),
  }
}

fn is_safe_agent_cli_temp_path(canonical: &Path, temp_dir: &Path) -> bool {
  canonical
    .strip_prefix(temp_dir)
    .ok()
    .and_then(|rest| rest.components().next())
    .and_then(|top| top.as_os_str().to_str())
    .is_some_and(|name| name.starts_with(FILE_PREFIX))
}

fn path_to_string(path: &Path) -> String {
  path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::Value;

  #[test]
  fn skill_sends_address_comments_to_treq_before_github() {
    let (frontmatter, body) = TREQ_SKILL_MD
      .split_once("\n---\n")
      .expect("skill frontmatter");
    assert!(
      frontmatter.contains("review comments"),
      "description must trigger on comments"
    );
    assert!(body.contains("treq agent-review list"));
    assert!(body.contains("treq agent-review resolve"));
  }

  /// A child workspace builds on its parent's commits, so the agent may
  /// commit the parent without asking when a stack needs it.
  #[test]
  fn skill_allows_committing_a_parent_to_stack_on_it() {
    let (frontmatter, body) = TREQ_SKILL_MD
      .split_once("\n---\n")
      .expect("skill frontmatter");
    assert!(frontmatter.contains("stack"), "description omits stacking commits");
    assert!(body.contains("### Commit to stack"));
    assert!(body.contains("treq commit <parent_workspace>"));
  }

  #[test]
  fn writes_prompt_settings_and_skill_pack() {
    let files = write_agent_cli_files(
      "you are in a workspace",
      Some(r#"{"filesystem":{"allowRead":["/ws"],"allowWrite":["/ws"]}}"#),
      None,
      None,
    )
    .expect("write files");

    let prompt = fs::read_to_string(&files.prompt_path).expect("read prompt");
    assert!(prompt.starts_with("you are in a workspace"));
    assert!(prompt.contains("/skills/treq/SKILL.md"));
    assert!(Path::new(&files.prompt_path).starts_with(&files.dir));

    let settings_path = files.settings_path.expect("settings path");
    let settings = fs::read_to_string(&settings_path).expect("read settings");
    // JSON escapes Windows backslashes in skill_dir, so compare against its JSON-encoded form.
    let skill_dir_json = serde_json::to_string(&files.skill_dir).expect("encode skill_dir");
    assert!(settings.contains(skill_dir_json.trim_matches('"')));
    assert!(settings.contains("/ws"));
    assert!(!settings.contains("sandbox"));
    let value: Value = serde_json::from_str(&settings).expect("parse settings");
    assert!(value.get("sandbox").is_none());
    let allow_write = value
      .pointer("/filesystem/allowWrite")
      .and_then(Value::as_array)
      .unwrap();
    assert!(allow_write
      .iter()
      .any(|p| p.as_str() == Some(files.skill_dir.as_str())));

    let skill_md = Path::new(&files.skill_dir).join("skills/treq/SKILL.md");
    let body = fs::read_to_string(skill_md).expect("read skill");
    assert!(body.contains("name: treq"));
    assert!(body.contains("treq send"));
    assert!(body.contains("treq commit"));
    assert!(body.contains("treq add"));
    assert!(
      body.contains("Workspaces you create must be nested under the branch they are based on")
    );
    assert!(Path::new(&files.skill_dir)
      .join(".claude/skills/treq/SKILL.md")
      .exists());
    assert!(Path::new(&files.skill_dir)
      .join(".agents/skills/treq/SKILL.md")
      .exists());
    assert!(!Path::new(&files.skill_dir)
      .join(".cursor/skills/treq/SKILL.md")
      .exists());
    assert!(!Path::new(&files.skill_dir).join("plugin.json").exists());

    assert!(files.agents_skill_path.is_none());
    assert!(files.claude_skill_path.is_none());
    cleanup_agent_cli_files(&[files.prompt_path, settings_path, files.skill_dir]).expect("cleanup");
  }

  /// Claude reads only the description until it invokes the skill, so the
  /// description must match a status or diff check.
  #[test]
  fn skill_description_matches_status_and_diff_checks() {
    let description = TREQ_SKILL_MD.split("---").nth(1).expect("frontmatter");
    for phrase in ["treq diff", "git status", "git diff"] {
      assert!(description.contains(phrase), "description omits {phrase}");
    }
  }

  #[test]
  fn writes_the_review_skill_and_points_the_prompt_at_it() {
    let skill = review_skill_md(None);
    let files = write_agent_cli_files("prompt", None, None, Some(&skill)).expect("write");
    let path = Path::new(&files.skill_dir).join("skills/treq-review/SKILL.md");
    let body = fs::read_to_string(&path).expect("read review skill");
    assert!(body.contains("name: treq-review"));
    assert!(body.contains("treq agent-review add"));
    let prompt = fs::read_to_string(&files.prompt_path).expect("read prompt");
    assert!(
      prompt.contains(&format!(
        "load the treq-review skill from {} and follow it",
        path.display()
      )),
      "{prompt}"
    );
    cleanup_agent_cli_files(&[files.dir]).expect("cleanup");
  }

  #[test]
  fn leaves_the_review_skill_out_of_other_sessions() {
    let files = write_agent_cli_files("prompt", None, None, None).expect("write");
    assert!(!Path::new(&files.skill_dir)
      .join("skills/treq-review")
      .exists());
    let prompt = fs::read_to_string(&files.prompt_path).expect("read prompt");
    assert!(!prompt.contains("treq-review"), "{prompt}");
    cleanup_agent_cli_files(&[files.dir]).expect("cleanup");
  }

  #[test]
  fn review_skill_holds_findings_to_a_reporting_bar() {
    let skill = review_skill_md(None);
    for rule in [
      // Scope: only what the change introduces.
      "Flag only problems the change introduces",
      // Each finding is checked before it is recorded.
      "Before you record a finding, check it",
      // Severity tags and the closing verdict.
      "[P0]",
      "Verdict:",
      // Project rules scoped to the changed files.
      "AGENTS.md",
    ] {
      assert!(skill.contains(rule), "missing {rule:?}");
    }
  }

  #[test]
  fn adds_repository_instructions_to_the_review_skill() {
    assert_eq!(review_skill_md(None), TREQ_REVIEW_SKILL_MD);
    assert_eq!(review_skill_md(Some(" \n")), TREQ_REVIEW_SKILL_MD);
    let skill = review_skill_md(Some("Flag N+1 queries.\n"));
    assert!(skill.starts_with(TREQ_REVIEW_SKILL_MD));
    assert!(
      skill.ends_with("## Repository instructions\n\nThe repository adds these instructions. Follow them where they differ from the steps above.\n\nFlag N+1 queries.\n"),
      "{skill}"
    );
  }

  #[test]
  fn omits_settings_file_when_not_requested() {
    let files = write_agent_cli_files("prompt only", None, None, None).expect("write");
    assert!(files.settings_path.is_none());
    assert!(Path::new(&files.prompt_path).exists());
    assert!(Path::new(&files.skill_dir).is_dir());
    cleanup_agent_cli_files(&[files.prompt_path, files.skill_dir]).expect("cleanup");
  }

  #[test]
  fn cleanup_deletes_written_files_and_skill_dir() {
    let files = write_agent_cli_files(
      "tmp",
      Some(r#"{"filesystem":{"allowRead":[]}}"#),
      None,
      None,
    )
    .expect("write");
    let settings_path = files.settings_path.clone().unwrap();
    cleanup_agent_cli_files(&[
      files.prompt_path.clone(),
      settings_path.clone(),
      files.skill_dir.clone(),
    ])
    .expect("cleanup");
    assert!(!Path::new(&files.prompt_path).exists());
    assert!(!Path::new(&settings_path).exists());
    assert!(!Path::new(&files.skill_dir).exists());
  }

  #[test]
  fn cleanup_refuses_paths_outside_temp_prefix() {
    // The test binary exists on every OS, unlike /etc/passwd, so the temp-prefix check really runs.
    let outside_path = std::env::current_exe()
      .expect("current_exe")
      .to_string_lossy()
      .into_owned();
    let result = cleanup_agent_cli_files(&[outside_path]);
    result.unwrap_err();
  }

  #[test]
  fn with_skill_dir_filesystem_access_appends_read_and_write() {
    let json =
      r#"{"filesystem":{"allowRead":["/ws"],"allowWrite":["/ws"]},"sandbox":{"enabled":true}}"#;
    let merged =
      with_skill_dir_filesystem_access(json, Path::new("/tmp/treq-agent-skills-1")).unwrap();
    let value: Value = serde_json::from_str(&merged).unwrap();
    assert!(value.get("sandbox").is_none());
    let allow_read = value
      .pointer("/filesystem/allowRead")
      .and_then(Value::as_array)
      .unwrap();
    let allow_write = value
      .pointer("/filesystem/allowWrite")
      .and_then(Value::as_array)
      .unwrap();
    assert_eq!(
      allow_read,
      &vec![json!("/ws"), json!("/tmp/treq-agent-skills-1")]
    );
    assert_eq!(
      allow_write,
      &vec![json!("/ws"), json!("/tmp/treq-agent-skills-1")]
    );
  }

  #[test]
  fn installs_project_skills_under_cwd_for_codex_and_claude_discovery() {
    let cwd = tempfile::TempDir::new().expect("cwd");
    let files = write_agent_cli_files("prompt", None, cwd.path().to_str(), None).expect("write");
    let agents_dir = files.agents_skill_path.expect("agents skill path");
    let claude_dir = files.claude_skill_path.expect("claude skill path");
    assert_eq!(
      Path::new(&agents_dir),
      cwd.path().join(".agents/skills/treq")
    );
    assert_eq!(
      Path::new(&claude_dir),
      cwd.path().join(".claude/skills/treq")
    );
    assert!(Path::new(&agents_dir).join("SKILL.md").exists());
    assert!(Path::new(&claude_dir).join("SKILL.md").exists());
    assert!(Path::new(&agents_dir).join(".treq-generated").exists());
    assert!(Path::new(&claude_dir).join(".treq-generated").exists());
    assert!(Path::new(&agents_dir).join(".gitignore").exists());
    assert!(Path::new(&claude_dir).join(".gitignore").exists());

    cleanup_agent_cli_files(&[
      files.prompt_path,
      files.skill_dir,
      agents_dir.clone(),
      claude_dir.clone(),
    ])
    .expect("cleanup");
    assert!(!Path::new(&agents_dir).exists());
    assert!(!Path::new(&claude_dir).exists());
  }

  #[test]
  fn prompt_points_at_project_skill_inside_cwd_when_installed() {
    let cwd = tempfile::TempDir::new().expect("cwd");
    let files = write_agent_cli_files("prompt", None, cwd.path().to_str(), None).expect("write");
    let prompt = fs::read_to_string(&files.prompt_path).expect("read prompt");
    let skill_md = cwd.path().join(".claude/skills/treq/SKILL.md");
    assert!(prompt.contains(&*skill_md.to_string_lossy()));
    assert!(!prompt.contains(&files.skill_dir));
    cleanup_agent_cli_files(&[
      files.dir,
      files.agents_skill_path.unwrap(),
      files.claude_skill_path.unwrap(),
    ])
    .expect("cleanup");
  }

  #[cfg(unix)]
  #[test]
  fn temp_dir_paths_are_canonical() {
    // macOS TMPDIR /var/folders/... links to /private/var/...; agents resolve it, so rules use that path.
    let files = write_agent_cli_files("prompt", None, None, None).expect("write");
    let canonical = Path::new(&files.dir).canonicalize().expect("canonicalize");
    assert_eq!(Path::new(&files.dir), canonical);
    assert!(Path::new(&files.skill_dir).starts_with(&canonical));
    cleanup_agent_cli_files(&[files.dir]).expect("cleanup");
  }

  #[test]
  fn does_not_overwrite_existing_user_project_skills() {
    let cwd = tempfile::TempDir::new().expect("cwd");
    let agents_dir = cwd.path().join(".agents/skills/treq");
    let claude_dir = cwd.path().join(".claude/skills/treq");
    fs::create_dir_all(&agents_dir).expect("mkdir agents");
    fs::create_dir_all(&claude_dir).expect("mkdir claude");
    fs::write(agents_dir.join("SKILL.md"), "user agents skill\n").expect("write agents");
    fs::write(claude_dir.join("SKILL.md"), "user claude skill\n").expect("write claude");

    let files = write_agent_cli_files("prompt", None, cwd.path().to_str(), None).expect("write");
    assert!(files.agents_skill_path.is_none());
    assert!(files.claude_skill_path.is_none());
    assert!(files.skill_write_warning.is_none());
    assert_eq!(
      fs::read_to_string(agents_dir.join("SKILL.md")).expect("read agents"),
      "user agents skill\n"
    );
    assert_eq!(
      fs::read_to_string(claude_dir.join("SKILL.md")).expect("read claude"),
      "user claude skill\n"
    );
    cleanup_agent_cli_files(&[files.prompt_path, files.skill_dir]).expect("cleanup");
  }

  // Windows' read-only dir attribute doesn't block creating files, so this can't simulate denial.
  #[cfg(not(windows))]
  #[test]
  fn skips_project_skills_when_cwd_is_not_writable() {
    let cwd = tempfile::TempDir::new().expect("cwd");
    let cwd_path = cwd.path().to_path_buf();
    let mut perms = fs::metadata(&cwd_path).expect("metadata").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&cwd_path, perms).expect("chmod");

    let result = write_agent_cli_files("prompt", None, cwd_path.to_str(), None);

    let mut perms = fs::metadata(&cwd_path).expect("metadata").permissions();
    // Restore write access so the tempdir can clean up. This is teardown, not a security change.
    #[expect(
      clippy::permissions_set_readonly_false,
      reason = "test teardown restores write access so the tempdir can clean up"
    )]
    perms.set_readonly(false);
    let _ = fs::set_permissions(&cwd_path, perms);

    let files = result.expect("agent CLI files should still be written");
    assert!(files.agents_skill_path.is_none());
    assert!(files.claude_skill_path.is_none());
    let warning = files.skill_write_warning.expect("skill write warning");
    assert!(warning.contains("Failed to create .agents/skills/treq"));
    assert!(Path::new(&files.prompt_path).exists());
    assert!(Path::new(&files.skill_dir).is_dir());
    cleanup_agent_cli_files(&[files.prompt_path, files.skill_dir]).expect("cleanup");
  }
}
