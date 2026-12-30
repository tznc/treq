//! Several workspaces from lines of text, as the New Workspaces dialog and
//! the remote CLI take them: a branch or a title per line, an indented line
//! stacked on the line above. [`plan`] says what each line would do;
//! [`run`] does it, in line order, so a stacked line's base exists first.

use crate::result_ext::ResultExt;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{workspaces, BranchWorkspaceRequest, WorkspaceMetadata};
use crate::{jj, local_db};

/// Why a link line can't be opened here.
const LINK_LINE: &str = "Paste the branch name; links open from the desktop app";

/// A title's branch until the repository sets its own pattern.
pub const DEFAULT_BRANCH_PATTERN: &str = "treq/{name}";

#[expect(clippy::expect_used, reason = "constant pattern")]
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("regex"));
#[expect(clippy::expect_used, reason = "constant pattern")]
static DASH_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new("-+").expect("regex"));
#[expect(clippy::expect_used, reason = "constant pattern")]
static TRAILING_DASH_LETTER: LazyLock<Regex> =
  LazyLock::new(|| Regex::new("-[a-z]$").expect("regex"));
#[expect(clippy::expect_used, reason = "constant pattern")]
static TRAILING_SEPARATOR_LETTER: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"[/.\-][a-z]$").expect("regex"));
#[expect(clippy::expect_used, reason = "constant pattern")]
static TRAILING_SEPARATORS: LazyLock<Regex> =
  LazyLock::new(|| Regex::new(r"[/.\-]+$").expect("regex"));

/// `sanitizeForBranchName`.
fn sanitize_for_branch_name(text: &str) -> String {
  let lower: String = text
    .to_lowercase()
    .chars()
    .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c.is_whitespace() || *c == '-')
    .collect();
  let dashed = WHITESPACE.replace_all(&lower, "-");
  let single = DASH_RUN.replace_all(&dashed, "-");
  let cut: String = single.chars().take(50).collect();
  let trimmed = cut.trim_matches('-');
  let sanitized = TRAILING_DASH_LETTER.replace(trimmed, "").to_string();
  if sanitized.is_empty() {
    "unnamed".into()
  } else {
    sanitized
  }
}

/// `cleanBranchNameTrailing`.
fn clean_branch_name_trailing(name: &str) -> String {
  let single = &*TRAILING_SEPARATOR_LETTER;
  let separators = &*TRAILING_SEPARATORS;
  let mut result = name.to_string();
  loop {
    let next = separators
      .replace(&single.replace(&result, ""), "")
      .to_string();
    if next == result {
      return result;
    }
    result = next;
  }
}

/// `applyBranchNamePattern`.
pub fn apply_branch_name_pattern(pattern: &str, name: &str) -> String {
  // Trim a trailing one-letter word before applying the pattern, so `treq/a` keeps its `a`.
  let name = clean_branch_name_trailing(&sanitize_for_branch_name(name));
  let result = TRAILING_SEPARATORS
    .replace(&pattern.replace("{name}", &name), "")
    .to_string();
  if result.is_empty() {
    "unnamed".into()
  } else {
    result
  }
}

/// What a pasted line names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
  /// A branch of the repository on screen.
  Branch(String),
  /// `github.com/{repo}/tree/{branch}`.
  RepoBranch { repo: String, branch: String },
  /// `github.com/{repo}/pull/{number}`.
  Pr { repo: String, number: u64 },
  /// A new workspace's title; its branch follows the repository's pattern.
  Title(String),
  /// Not a branch or a link the dialog reads, and why.
  Invalid(String),
}

/// The pasted text's lines, trimmed, without blanks or repeats.
pub fn parse_lines(text: &str) -> Vec<(String, Line)> {
  let mut seen = HashSet::new();
  text
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty() && seen.insert(line.to_string()))
    .map(|line| (line.to_string(), parse_line(line)))
    .collect()
}

/// Each indented line's parent, by trimmed line: the line above it, so an
/// indented run stacks in order on the line it follows.
pub fn stack_parents(text: &str) -> HashMap<String, String> {
  let mut parents = HashMap::new();
  let mut seen = HashSet::new();
  let mut above: Option<&str> = None;
  for line in text.lines().filter(|l| !l.trim().is_empty()) {
    let trimmed = line.trim();
    // A repeat is the first line again, so it keeps that line's parent.
    if seen.insert(trimmed) {
      if let Some(above) = above.filter(|_| line.starts_with(char::is_whitespace)) {
        parents.insert(trimmed.to_string(), above.to_string());
      }
    }
    above = Some(trimmed);
  }
  parents
}

pub fn parse_line(line: &str) -> Line {
  let line = line.trim();
  let bare = line
    .strip_prefix("https://")
    .or_else(|| line.strip_prefix("http://"))
    .unwrap_or(line);
  let bare = bare.strip_prefix("www.").unwrap_or(bare);
  if let Some(path) = bare.strip_prefix("github.com/") {
    return parse_github_path(path);
  }
  if line.contains("://") {
    return Line::Invalid("Not a GitHub link".into());
  }
  if line.chars().any(char::is_whitespace) {
    return Line::Title(line.to_string());
  }
  let branch = line.strip_prefix("refs/heads/").unwrap_or(line);
  let branch = branch.strip_suffix("@origin").unwrap_or(branch);
  Line::Branch(branch.to_string())
}

fn parse_github_path(path: &str) -> Line {
  let path = path.split(['?', '#']).next().unwrap_or_default();
  let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
  let [owner, name, rest @ ..] = parts.as_slice() else {
    return Line::Invalid("Not a GitHub repository link".into());
  };
  let repo = format!("{owner}/{}", name.trim_end_matches(".git"));
  match rest {
    ["pull", number, ..] => match number.parse() {
      Ok(number) => Line::Pr { repo, number },
      Err(_) => Line::Invalid(format!("'{number}' is not a pull request number")),
    },
    ["tree", branch @ ..] if !branch.is_empty() => Line::RepoBranch {
      repo,
      branch: branch.join("/"),
    },
    _ => Line::Invalid("Paste a pull request or branch link".into()),
  }
}

/// What a line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewWorkspaceStep {
  /// Makes the branch and its workspace.
  Create,
  /// Opens a workspace on a branch that exists.
  Open,
  /// The branch's workspace is open already.
  AlreadyOpen,
}

/// One line of the text, planned (and after [`run`], done).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWorkspaceRow {
  pub line: String,
  /// How many lines it stacks under.
  pub depth: usize,
  pub branch: Option<String>,
  pub title: Option<String>,
  /// The branch it stacks on.
  pub base: Option<String>,
  /// `None` when the line can't be opened; `error` says why.
  pub step: Option<NewWorkspaceStep>,
  pub error: Option<String>,
  /// The workspace the line opened or made, after a run.
  pub workspace_id: Option<i64>,
}

/// A line's branch, as checking it against the repository found it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Checked {
  branch: String,
  title: Option<String>,
  step: NewWorkspaceStep,
}

/// The plan's rows, from a check of each line. Pure, so it is tested without
/// a repository.
fn plan_rows(
  text: &str,
  stack_on: &str,
  check: impl Fn(&Line) -> Result<Checked, String>,
) -> Vec<NewWorkspaceRow> {
  let parents = stack_parents(text);
  let mut rows: Vec<NewWorkspaceRow> = Vec::new();
  let mut index: HashMap<String, usize> = HashMap::new();
  let lines = parse_lines(text);
  // Branch lines keep their names: reserve them before any title is planned.
  let reserved: HashSet<String> = lines
    .iter()
    .filter(|(_, parsed)| matches!(parsed, Line::Branch(_)))
    .filter_map(|(_, parsed)| check(parsed).ok().map(|c| c.branch))
    .collect();
  for (position, (line, parsed)) in lines.into_iter().enumerate() {
    let parent = parents
      .get(&line)
      .and_then(|p| index.get(p))
      .map(|&i| rows[i].clone());
    let checked = check(&parsed)
      .map(|checked| unique_title_branch(checked, position, &reserved, &rows, &check))
      .and_then(|checked| match &parent {
        Some(parent) if parent.step.is_none() => {
          Err("Stacks on a line that can't be opened".to_string())
        }
        _ => Ok(checked),
      });
    let base = parent
      .as_ref()
      .and_then(|p| p.branch.clone())
      .unwrap_or_else(|| stack_on.to_string());
    let depth = parent.as_ref().map_or(0, |p| p.depth + 1);
    let row = match checked {
      Ok(checked) => NewWorkspaceRow {
        line: line.clone(),
        depth,
        branch: Some(checked.branch),
        title: checked.title,
        base: Some(base),
        step: Some(checked.step),
        error: None,
        workspace_id: None,
      },
      Err(error) => NewWorkspaceRow {
        line: line.clone(),
        depth,
        branch: None,
        title: None,
        base: None,
        step: None,
        error: Some(error),
        workspace_id: None,
      },
    };
    index.insert(line, rows.len());
    rows.push(row);
  }
  rows
}

/// Six lowercase hex characters from a SHA-256 of the title, its line
/// position and a salt. Stable across runs, so the preview and the run agree.
fn title_suffix(title: &str, position: usize, salt: u32) -> String {
  use sha2::{Digest, Sha256};
  let digest = Sha256::new()
    .chain_update(title.as_bytes())
    .chain_update([0])
    .chain_update(position.to_le_bytes())
    .chain_update(salt.to_le_bytes())
    .finalize();
  digest[..3].iter().map(|b| format!("{b:02x}")).collect()
}

/// A new branch named after a title, with a short hash suffix so it never
/// takes a branch a line names, a row above already planned, or one that
/// exists. The suffix is re-hashed with the next salt until it is free.
fn unique_title_branch(
  checked: Checked,
  position: usize,
  reserved: &HashSet<String>,
  rows: &[NewWorkspaceRow],
  check: &impl Fn(&Line) -> Result<Checked, String>,
) -> Checked {
  let Some(title) = checked.title.clone() else {
    return checked;
  };
  let taken = |branch: &str| {
    reserved.contains(branch) || rows.iter().any(|r| r.branch.as_deref() == Some(branch))
  };
  (0..1000)
    .map(|salt| {
      format!(
        "{}-{}",
        checked.branch,
        title_suffix(&title, position, salt)
      )
    })
    .filter(|branch| !taken(branch))
    .find_map(|branch| {
      check(&Line::Branch(branch))
        .ok()
        .filter(|c| c.step == NewWorkspaceStep::Create)
    })
    .map(|c| Checked {
      title: Some(title.clone()),
      ..c
    })
    .unwrap_or(checked)
}

/// The repository's branch name pattern, from the app settings on this
/// machine, if it has them.
fn branch_pattern(repo_path: &str) -> String {
  let db_path = super::resolve_app_db_path(repo_path);
  db_path
    .exists()
    .then(|| crate::db::Database::new(db_path).ok())
    .flatten()
    .and_then(|db| {
      db.get_repo_setting(repo_path, "branch_name_pattern")
        .ok()
        .flatten()
    })
    .filter(|p| !p.trim().is_empty())
    .unwrap_or_else(|| DEFAULT_BRANCH_PATTERN.to_string())
}

/// The branch for a tracker issue: the provider's name for it (Linear's
/// branch name, `github-<n>-<slug>`) put into the repository's pattern.
pub fn issue_branch(repo_path: &str, provider_name: &str) -> String {
  apply_branch_name_pattern(&branch_pattern(repo_path), provider_name)
}

/// What each line of `text` would do in `repo_path`. New workspaces stack
/// on `stack_on`, or the default branch.
pub fn plan(
  repo_path: &str,
  text: &str,
  stack_on: Option<&str>,
) -> Result<Vec<NewWorkspaceRow>, String> {
  let default = super::get_repo_default_branch(repo_path)?;
  let stack_on = stack_on
    .map(str::trim)
    .filter(|b| !b.is_empty())
    .unwrap_or(&default)
    .to_string();
  let pattern = branch_pattern(repo_path);
  let open: HashSet<String> = workspaces::list_workspaces(repo_path)?
    .into_iter()
    .map(|w| w.branch_name)
    .collect();
  // `jj::check_branch_exists` opens the Git repo twice per call; a plan
  // checks each line once or more, on every keystroke.
  let git = gix::open(repo_path).ok();
  let exists = |branch: &str| -> Result<bool, String> {
    let Some(git) = &git else {
      return Ok(false);
    };
    Ok(
      [
        format!("refs/heads/{branch}"),
        format!("refs/remotes/origin/{branch}"),
      ]
      .iter()
      .any(|name| {
        gix::refs::FullName::try_from(name.as_str())
          .is_ok_and(|name| git.find_reference(&name).is_ok())
      }),
    )
  };
  let target = |branch: &str, title: Option<&str>| -> Result<Checked, String> {
    if branch == default {
      return Err(format!("'{branch}' is the default branch"));
    }
    let step = if open.contains(branch) {
      NewWorkspaceStep::AlreadyOpen
    } else if exists(branch)? {
      NewWorkspaceStep::Open
    } else {
      workspaces::validate_branch_name(branch).map_err(|err| {
        let prefix = format!("Invalid branch name '{branch}': ");
        format!(
          "Not a valid branch name: {}",
          err.strip_prefix(&prefix).unwrap_or(&err)
        )
      })?;
      NewWorkspaceStep::Create
    };
    Ok(Checked {
      branch: branch.to_string(),
      title: title.map(str::to_string),
      step,
    })
  };
  Ok(plan_rows(text, &stack_on, |line| match line {
    Line::Branch(branch) => {
      // `git branch -r` prints `origin/feat`.
      let short = branch
        .strip_prefix("origin/")
        .filter(|s| exists(s).unwrap_or(false));
      target(short.unwrap_or(branch), None)
    }
    Line::Title(title) => target(&apply_branch_name_pattern(&pattern, title), Some(title)),
    Line::RepoBranch { .. } | Line::Pr { .. } => Err(LINK_LINE.to_string()),
    Line::Invalid(reason) => Err(reason.clone()),
  }))
}

/// [`plan`] without a repository: every branch line is a new branch and a
/// title takes the default pattern. For hosts whose treq can't plan.
pub fn plan_unchecked(text: &str, stack_on: &str) -> Vec<NewWorkspaceRow> {
  plan_rows(text, stack_on, |line| {
    let (branch, title) = match line {
      Line::Branch(branch) => (branch.clone(), None),
      Line::Title(title) => (
        apply_branch_name_pattern(DEFAULT_BRANCH_PATTERN, title),
        Some(title.clone()),
      ),
      Line::RepoBranch { .. } | Line::Pr { .. } => return Err(LINK_LINE.to_string()),
      Line::Invalid(reason) => return Err(reason.clone()),
    };
    Ok(Checked {
      branch,
      title,
      step: NewWorkspaceStep::Create,
    })
  })
}

/// Does what [`plan`] says, line by line: each row gets its workspace, or the
/// error that stopped it. A row stacked on a failed one fails too.
pub fn run(
  repo_path: &str,
  text: &str,
  stack_on: Option<&str>,
) -> Result<Vec<NewWorkspaceRow>, String> {
  workspaces::sync_workspaces(repo_path)?;
  // Remote branches named in the text must be visible before they open.
  jj::jj_git_fetch_unless_recent(repo_path, workspaces::RECENT_FETCH)
    .warn_on_err("jj git fetch unless recent");
  let mut rows = plan(repo_path, text, stack_on)?;
  let default = super::get_repo_default_branch(repo_path)?;
  let copy_files = included_copy_files(repo_path);
  let mut failed: HashSet<String> = HashSet::new();
  // A created branch gets a suffix; lines stacked on it need the real name.
  let mut made: HashMap<String, String> = HashMap::new();
  for row in &mut rows {
    let (Some(step), Some(branch), Some(base)) = (row.step, row.branch.clone(), row.base.clone())
    else {
      continue;
    };
    if failed.contains(&base) {
      row.error = Some(format!("Not made: {base} failed"));
      failed.insert(branch);
      continue;
    }
    let base = made.get(&base).cloned().unwrap_or(base);
    let outcome = match step {
      NewWorkspaceStep::AlreadyOpen => local_db::get_workspace_by_branch(repo_path, &branch)
        .and_then(|w| w.ok_or_else(|| format!("No workspace for {branch}")))
        .map(|w| (w.id, branch.clone())),
      NewWorkspaceStep::Open => workspaces::open_or_create_synced(
        repo_path,
        &BranchWorkspaceRequest {
          head_branch: branch.clone(),
          base_branch: base,
          title: row.title.clone(),
          description: None,
          pr_number: None,
          fork: None,
        },
      )
      .map(|(w, _)| (w.id, branch.clone())),
      NewWorkspaceStep::Create => create(
        repo_path,
        &branch,
        &base,
        &default,
        row.title.clone(),
        copy_files.clone(),
      ),
    };
    match outcome {
      Ok((id, actual)) => {
        row.workspace_id = Some(id);
        row.branch = Some(actual.clone());
        made.insert(branch, actual);
      }
      Err(error) => {
        row.error = Some(error);
        failed.insert(branch);
      }
    }
  }
  Ok(rows)
}

/// Makes `branch` from `base` (the default branch's workspaces start there
/// already) and targets `base`.
fn create(
  repo_path: &str,
  branch: &str,
  base: &str,
  default: &str,
  title: Option<String>,
  copy_files: Option<Vec<String>>,
) -> Result<(i64, String), String> {
  let stacked = base != default;
  let metadata = WorkspaceMetadata {
    // A title's branch already carries the plan's suffix.
    exact_branch: title.is_some(),
    title,
    ..Default::default()
  };
  let workspace = workspaces::create_new_workspace(
    repo_path,
    branch,
    stacked.then_some(base),
    metadata,
    copy_files,
  )?;
  // A stacked workspace already targets its base. Only a plain branch base needs the retarget.
  if stacked && workspace.target_branch.as_deref() != Some(base) {
    workspaces::apply_workspace_target_branch_after(
      repo_path,
      workspace.id,
      base,
      workspaces::RECENT_FETCH,
    )?;
  }
  Ok((workspace.id, workspace.branch_name))
}

fn included_copy_files(repo_path: &str) -> Option<Vec<String>> {
  let db_path = super::resolve_app_db_path(repo_path);
  let db = db_path
    .exists()
    .then(|| crate::db::Database::new(db_path).ok())
    .flatten()?;
  let raw = db
    .get_repo_setting(repo_path, "included_copy_files")
    .ok()
    .flatten();
  workspaces::parse_included_copy_files(raw.as_deref())
}

#[cfg(test)]
mod tests {
  use super::*;

  /// `main` exists and `feat/open` has a workspace; anything else is new.
  fn fake(line: &Line) -> Result<Checked, String> {
    let (branch, title) = match line {
      Line::Branch(b) => (b.clone(), None),
      Line::Title(t) => (
        apply_branch_name_pattern(DEFAULT_BRANCH_PATTERN, t),
        Some(t.clone()),
      ),
      Line::Invalid(reason) => return Err(reason.clone()),
      _ => return Err("link".into()),
    };
    if branch == "main" {
      return Err("'main' is the default branch".into());
    }
    let step = if branch == "feat/open" {
      NewWorkspaceStep::AlreadyOpen
    } else {
      NewWorkspaceStep::Create
    };
    Ok(Checked {
      branch,
      title,
      step,
    })
  }

  fn summary(rows: &[NewWorkspaceRow]) -> Vec<(usize, Option<&str>, Option<&str>)> {
    rows
      .iter()
      .map(|r| (r.depth, r.branch.as_deref(), r.base.as_deref()))
      .collect()
  }

  /// `branch` is `base` plus a 6-hex-char suffix.
  fn is_suffixed(branch: &str, base: &str) -> bool {
    branch
      .strip_prefix(base)
      .and_then(|rest| rest.strip_prefix('-'))
      .is_some_and(|hex| {
        hex.len() == 6
          && hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
      })
  }

  fn branches(rows: &[NewWorkspaceRow]) -> Vec<&str> {
    rows.iter().filter_map(|r| r.branch.as_deref()).collect()
  }

  #[test]
  fn an_indented_run_stacks_in_order() {
    let text = "feat/api\n  Add the page\n  feat/tests\nfeat/open\n";
    let rows = plan_rows(text, "main", fake);
    let added = rows[1].branch.as_deref().unwrap();
    assert!(is_suffixed(added, "treq/add-the-page"), "{added}");
    assert_eq!(
      summary(&rows),
      vec![
        (0, Some("feat/api"), Some("main")),
        (1, Some(added), Some("feat/api")),
        (2, Some("feat/tests"), Some(added)),
        (0, Some("feat/open"), Some("main")),
      ]
    );
    assert_eq!(rows[1].title.as_deref(), Some("Add the page"));
    assert_eq!(rows[3].step, Some(NewWorkspaceStep::AlreadyOpen));
  }

  #[test]
  fn a_line_stacked_on_a_bad_line_cannot_open() {
    let rows = plan_rows("main\n  feat/child\n", "main", fake);
    assert_eq!(
      rows[0].error.as_deref(),
      Some("'main' is the default branch")
    );
    assert_eq!(rows[1].step, None);
    assert_eq!(
      rows[1].error.as_deref(),
      Some("Stacks on a line that can't be opened")
    );
  }

  #[test]
  fn titles_that_share_a_branch_get_different_suffixes() {
    // The branch name drops a trailing single letter, so both titles map to treq/fix-the-page.
    let rows = plan_rows(
      "Fix the page A\nFix the page B\n  Add tests\n",
      "main",
      fake,
    );
    let [first, second, tests] = branches(&rows)[..] else {
      panic!("{rows:?}")
    };
    assert!(is_suffixed(first, "treq/fix-the-page"), "{first}");
    assert!(is_suffixed(second, "treq/fix-the-page"), "{second}");
    assert_ne!(first, second);
    assert!(is_suffixed(tests, "treq/add-tests"), "{tests}");
    assert_eq!(rows[2].base.as_deref(), Some(second));
    assert_eq!(rows[1].title.as_deref(), Some("Fix the page B"));
    assert_eq!(rows[1].step, Some(NewWorkspaceStep::Create));
  }

  #[test]
  fn identical_titles_get_different_suffixes() {
    let rows = plan_rows("Fix it now\nfix it now\n", "main", fake);
    let [first, second] = branches(&rows)[..] else {
      panic!("{rows:?}")
    };
    assert!(is_suffixed(first, "treq/fix-it-now"), "{first}");
    assert!(is_suffixed(second, "treq/fix-it-now"), "{second}");
    assert_ne!(first, second);
  }

  #[test]
  fn a_branch_line_keeps_its_name_and_the_title_gets_a_suffix() {
    // `fix c` drops its trailing letter, so it would plan treq/fix too.
    for text in ["fix c\ntreq/fix\n", "treq/fix\nfix c\n"] {
      let rows = plan_rows(text, "main", fake);
      let line = rows.iter().find(|r| r.line == "treq/fix").unwrap();
      let title = rows.iter().find(|r| r.line == "fix c").unwrap();
      assert_eq!(line.branch.as_deref(), Some("treq/fix"), "{text}");
      let branch = title.branch.as_deref().unwrap();
      assert!(is_suffixed(branch, "treq/fix"), "{text}: {branch}");
    }
  }

  #[test]
  fn planning_twice_gives_the_same_branches() {
    let text = "Fix the page A\nfix c\ntreq/fix\n  Add tests\nFix it now\n";
    assert_eq!(plan_rows(text, "main", fake), plan_rows(text, "main", fake));
    assert_eq!(plan_unchecked(text, "main"), plan_unchecked(text, "main"));
  }

  #[test]
  fn a_title_skips_a_suffixed_branch_a_line_names() {
    // A branch line naming `fix c`'s first suffix, above or below, keeps it, so the title moves on.
    let first = plan_rows("fix c\n", "main", fake)[0]
      .branch
      .clone()
      .unwrap();
    for text in [format!("{first}\nfix c\n"), format!("fix c\n{first}\n")] {
      let rows = plan_rows(&text, "main", fake);
      let line = rows.iter().find(|r| r.line == first).unwrap();
      let title = rows.iter().find(|r| r.line == "fix c").unwrap();
      assert_eq!(line.branch.as_deref(), Some(first.as_str()));
      let branch = title.branch.as_deref().unwrap();
      assert_ne!(branch, first);
      assert!(is_suffixed(branch, "treq/fix"), "{branch}");
    }
  }

  #[test]
  fn a_hex_suffix_ending_in_a_letter_is_kept() {
    // `-a1b2c3`-style suffixes can end in a hex letter that trailing cleanup must keep.
    for n in 0..64 {
      let rows = plan_rows(&format!("Title number {n}\n"), "main", fake);
      let branch = rows[0].branch.as_deref().unwrap();
      assert!(
        is_suffixed(branch, &format!("treq/title-number-{n}")),
        "{branch}"
      );
    }
  }

  #[test]
  fn new_workspaces_stack_on_the_chosen_branch() {
    let rows = plan_rows("feat/x", "release", fake);
    assert_eq!(summary(&rows), vec![(0, Some("feat/x"), Some("release"))]);
  }
}

#[cfg(test)]
mod repo_tests {
  use super::*;
  use crate::test_repo::TestRepo;

  #[test]
  fn plan_reads_local_and_origin_branches_of_the_repo() {
    let repo = TestRepo::new().expect("test repo");
    TestRepo::run_git(&repo.repo_path, &["branch", "feat/local"]).expect("local branch");
    TestRepo::run_git(
      &repo.repo_path,
      &["update-ref", "refs/remotes/origin/feat/remote", "HEAD"],
    )
    .expect("remote branch");

    let rows = plan(
      &repo.repo_path,
      "feat/local\nfeat/remote\norigin/feat/remote\nfeat/new\norigin/feat/gone",
      None,
    )
    .expect("plan");

    let steps: Vec<(Option<&str>, Option<NewWorkspaceStep>)> = rows
      .iter()
      .map(|row| (row.branch.as_deref(), row.step))
      .collect();
    assert_eq!(
      steps,
      vec![
        (Some("feat/local"), Some(NewWorkspaceStep::Open)),
        (Some("feat/remote"), Some(NewWorkspaceStep::Open)),
        (Some("feat/remote"), Some(NewWorkspaceStep::Open)),
        (Some("feat/new"), Some(NewWorkspaceStep::Create)),
        (Some("origin/feat/gone"), Some(NewWorkspaceStep::Create)),
      ]
    );
  }
}

#[cfg(test)]
mod proptests {
  use super::*;
  use crate::test_repo::proptest_config;
  use proptest::prelude::*;

  proptest! {
    #![proptest_config(proptest_config(64))]

    /// A title always gives a usable branch name: not empty, only branch-safe
    /// characters, and no separator at the end.
    #[test]
    fn branch_from_title_is_never_empty_or_dangling(title in "\\PC{0,70}") {
      let branch = apply_branch_name_pattern(DEFAULT_BRANCH_PATTERN, &title);
      prop_assert!(!branch.is_empty());
      prop_assert!(branch.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '/'), "{}", branch);
      prop_assert!(!branch.ends_with(['/', '.', '-']), "{}", branch);
      prop_assert!(!branch.contains("--"), "{}", branch);
    }

    /// Parsed lines are trimmed, non-empty and distinct, in first-seen order.
    #[test]
    fn parse_lines_yields_distinct_trimmed_lines(text in "([ \t]{0,2}[a-z/:.]{0,6}[ \t]{0,2}\n){0,10}") {
      let parsed = parse_lines(&text);
      let mut seen = HashSet::new();
      for (line, _) in &parsed {
        prop_assert!(!line.is_empty());
        prop_assert_eq!(line.trim(), line.as_str());
        prop_assert!(seen.insert(line.clone()), "repeat {}", line);
      }
      let stacked = stack_parents(&text);
      for (child, parent) in &stacked {
        prop_assert!(seen.contains(child) && seen.contains(parent));
      }
    }

    /// A pull request link names that repository and number however it is written.
    #[test]
    fn pr_links_parse_to_repo_and_number(
      owner in "[a-zA-Z0-9][a-zA-Z0-9-]{0,8}",
      name in "[a-zA-Z0-9_.-]{0,8}[a-zA-Z0-9]",
      number in any::<u64>(),
      scheme in prop::sample::select(vec!["", "http://", "https://", "https://www."]),
      tail in prop::sample::select(vec!["", "/", "/files", "?w=1", "#top"]),
    ) {
      let link = format!("{scheme}github.com/{owner}/{name}/pull/{number}{tail}");
      prop_assert_eq!(
        parse_line(&link),
        Line::Pr { repo: format!("{owner}/{}", name.trim_end_matches(".git")), number }
      );
    }
  }
}
