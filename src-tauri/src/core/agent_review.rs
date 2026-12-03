use crate::result_ext::ResultExt;
use std::path::{Path, PathBuf};

use crate::local_db::{self, AgentReviewComment};

/// The comments left on a reviewed target (a PR, a workspace diff, a Linear
/// issue), ordered by file and line.
pub fn list_comments(
  repo_path: &str,
  target_type: &str,
  target_id: &str,
) -> Result<Vec<AgentReviewComment>, String> {
  local_db::list_agent_review_comments(repo_path, target_type, target_id)
}

/// The comments on a workspace's diff plus those an AI review left on the
/// pull request the workspace was opened from, ordered by file and line.
pub fn workspace_comments(
  repo_path: &str,
  workspace_id: i64,
) -> Result<Vec<AgentReviewComment>, String> {
  let id = workspace_id.to_string();
  let mut comments = list_comments(repo_path, crate::core::agent_launch::REVIEW_TARGET, &id)?;
  if let Some(pr) = local_db::get_workspace_pr_sync(repo_path, workspace_id)? {
    comments.extend(list_comments(
      repo_path,
      "github_pr",
      &pr.pr_number.to_string(),
    )?);
    comments.sort_by(|a, b| {
      (&a.file_path, a.start_line, &a.created_at).cmp(&(&b.file_path, b.start_line, &b.created_at))
    });
  }
  Ok(comments)
}

/// `source` of a comment the user wrote in a review and sent to an agent.
pub const SENT_REVIEW_SOURCE: &str = "sent-review";

/// Keeps the line comments of a review sent to an agent on the workspace's
/// diff, so they show until resolved. File-level comments have no line and
/// are left out.
pub fn keep_sent_comments(
  repo_path: &str,
  workspace_id: i64,
  comments: &[crate::core::review::LineComment],
) -> Result<(), String> {
  let id = workspace_id.to_string();
  for c in comments.iter().filter(|c| !c.is_file()) {
    let side = match c.line_side {
      Some(crate::core::review::Side::Old) => "old",
      _ => "new",
    };
    local_db::create_agent_review_comment(
      repo_path,
      crate::core::agent_launch::REVIEW_TARGET,
      &id,
      &c.file_path,
      Some(&c.hunk_id),
      i64::from(c.start_line),
      i64::from(c.end_line),
      Some(side),
      &c.text,
      None,
      SENT_REVIEW_SOURCE,
      Some(&c.line_content.join("\n")),
    )?;
  }
  Ok(())
}

pub fn resolve_comment(repo_path: &str, id: &str) -> Result<(), String> {
  local_db::resolve_agent_review_comment(repo_path, id)
}

pub fn delete_comment(repo_path: &str, id: &str) -> Result<(), String> {
  local_db::delete_agent_review_comment(repo_path, id)
}

/// The text of `start_line..=end_line` of `file` as the reviewed target has
/// it now, stored with a comment so applying its suggestion later can tell
/// whether those lines moved. `None` for targets read from elsewhere.
pub fn quote_target_lines(
  repo_path: &str,
  target_type: &str,
  target_id: &str,
  file: &str,
  start_line: i64,
  end_line: i64,
) -> Result<Option<String>, String> {
  let Some(root) = workspace_root(repo_path, target_type, target_id)? else {
    return Ok(None);
  };
  let path = contained_path(Path::new(&root), file)?;
  let text = std::fs::read_to_string(&path)
    .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
  let lines: Vec<&str> = text.lines().collect();
  let (start, end) = (start_line.max(1) as usize - 1, end_line.max(0) as usize);
  if start >= end || end > lines.len() {
    return Ok(None);
  }
  Ok(Some(lines[start..end].join("\n")))
}

/// The workspace folder a `workspace_diff` target's files live in.
fn workspace_root(
  repo_path: &str,
  target_type: &str,
  target_id: &str,
) -> Result<Option<String>, String> {
  match target_id.parse() {
    Ok(id) if target_type == crate::core::agent_launch::REVIEW_TARGET => {
      crate::core::changes::resolve_workspace_dir(repo_path, Some(id)).map(Some)
    }
    _ => Ok(None),
  }
}

/// Replace `start_line..=end_line` of the comment's file with its suggested
/// text. Deliberately not the generic patch-file path: a suggestion already
/// carries an exact line range, so applying it is a splice, not a diff apply.
pub fn apply_agent_review_suggestion(repo_path: String, comment_id: String) -> Result<(), String> {
  let comment = local_db::get_agent_review_comment(&repo_path, &comment_id)?
    .ok_or_else(|| format!("Review comment '{}' not found", comment_id))?;

  let replacement = comment
    .suggested_replacement
    .as_deref()
    .ok_or_else(|| "Review comment has no suggested change".to_string())?;

  // A workspace diff's file lives in that workspace. Refuse if its quoted lines have moved since.
  let workspace = workspace_root(&repo_path, &comment.target_type, &comment.target_id)?;
  let expected: Option<Vec<String>> = workspace
    .as_ref()
    .and(comment.quoted_text.as_ref())
    .map(|quoted| quoted.split('\n').map(str::to_string).collect());
  splice_lines(
    workspace.as_deref().unwrap_or(&repo_path),
    &comment.file_path,
    comment.start_line,
    comment.end_line,
    expected.as_deref(),
    replacement,
  )?;
  local_db::resolve_agent_review_comment(&repo_path, &comment.id)?;
  local_db::mark_review_history_applied(&repo_path, &comment.id)
}

/// Replaces lines `start_line..=end_line` (1-based) of `file_path` with
/// `replacement`. `file_path` is relative to `root`, or absolute inside it; a
/// path that leaves `root` (through `..`, an absolute path or a symlink) or
/// names `.jj`/`.git` is refused. With `expected`, refuses when those lines no
/// longer read so: the file changed since. Keeps the file's line endings and
/// writes through a temporary file, so a failed write leaves it intact.
pub fn splice_lines(
  root: &str,
  file_path: &str,
  start_line: i64,
  end_line: i64,
  expected: Option<&[String]>,
  replacement: &str,
) -> Result<(), String> {
  let path = contained_path(Path::new(root), file_path)?;

  let original = std::fs::read_to_string(&path)
    .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
  let had_trailing_newline = original.ends_with('\n');
  let newline = if original.contains("\r\n") {
    "\r\n"
  } else {
    "\n"
  };
  let mut lines: Vec<String> = original.lines().map(|line| line.to_string()).collect();

  if start_line < 1 || end_line < start_line {
    return Err(format!(
      "Invalid suggestion range {}..{}",
      start_line, end_line
    ));
  }
  let start = (start_line - 1) as usize;
  let end = end_line as usize;
  if end > lines.len() {
    return Err(format!(
      "Suggestion range {}..{} is outside {} ({} lines)",
      start_line,
      end_line,
      path.display(),
      lines.len()
    ));
  }
  if expected.is_some_and(|expected| lines[start..end] != *expected) {
    return Err(format!(
      "{} changed since the suggestion was written",
      path.display()
    ));
  }

  let replacement_lines: Vec<String> = match replacement.strip_suffix('\n').unwrap_or(replacement) {
    "" if expected.is_some() => Vec::new(),
    text => text
      .split('\n')
      .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
      .collect(),
  };
  lines.splice(start..end, replacement_lines);

  let mut updated = lines.join(newline);
  if had_trailing_newline {
    updated.push_str(newline);
  }
  write_atomically(&path, &updated)
}

/// Replaces all of `file_path` (contained in `root` as for [`splice_lines`])
/// with `text`, refused when the file no longer reads as `expected`: it
/// changed since the caller read it. Writes through a temporary file.
pub fn replace_file(root: &str, file_path: &str, expected: &str, text: &str) -> Result<(), String> {
  let path = contained_path(Path::new(root), file_path)?;
  let original = std::fs::read_to_string(&path)
    .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
  if original != expected {
    return Err(format!("{} changed since it was opened", path.display()));
  }
  write_atomically(&path, text)
}

/// Resolves `file_path` under `root`, refusing anything that ends up outside it.
fn contained_path(root: &Path, file_path: &str) -> Result<PathBuf, String> {
  let root = root
    .canonicalize()
    .map_err(|e| format!("Failed to resolve {}: {}", root.display(), e))?;
  let requested = Path::new(file_path);
  let relative = if requested.is_absolute() {
    // Resolved like the root, so a path through a symlink still matches it.
    let requested = requested
      .canonicalize()
      .map_err(|e| format!("Failed to read {file_path}: {e}"))?;
    requested
      .strip_prefix(&root)
      .map_err(|e| format!("'{file_path}' is outside the workspace: {e}"))?
      .to_string_lossy()
      .into_owned()
  } else {
    file_path.to_string()
  };
  let repo_path = crate::jj::workspace_file_path(&relative)?;
  let path = repo_path
    .to_fs_path(&root)
    .map_err(|e| format!("'{file_path}': {e}"))?;
  // A symlink inside the workspace can still point out of it.
  let resolved = path
    .canonicalize()
    .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
  if !resolved.starts_with(&root) {
    return Err(format!("'{file_path}' is outside the workspace"));
  }
  Ok(resolved)
}

fn write_atomically(path: &Path, contents: &str) -> Result<(), String> {
  let write_err = |e: std::io::Error| format!("Failed to write {}: {}", path.display(), e);
  let file_name = path.file_name().unwrap_or_default().to_string_lossy();
  let temp = path.with_file_name(format!(".{file_name}.treq-{}", std::process::id()));
  let result = std::fs::write(&temp, contents)
    .and_then(|()| {
      let permissions = std::fs::metadata(path)?.permissions();
      std::fs::set_permissions(&temp, permissions)
    })
    .and_then(|()| std::fs::rename(&temp, path));
  if result.is_err() {
    std::fs::remove_file(&temp).best_effort();
  }
  result.map_err(write_err)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn comment(repo: &str, target_type: &str, target_id: &str, file: &str) {
    local_db::create_agent_review_comment(
      repo,
      target_type,
      target_id,
      file,
      None,
      1,
      1,
      Some("new"),
      "Note",
      None,
      "local-agent",
      None,
    )
    .unwrap();
  }

  #[test]
  fn workspace_comments_include_its_pull_requests_review() {
    let root = tempfile::TempDir::new().unwrap();
    let repo = root.path().to_str().unwrap();
    let ws = local_db::add_workspace(
      repo,
      "w".into(),
      format!("{repo}/w"),
      "b".into(),
      None,
      None,
      None,
    )
    .unwrap();
    comment(repo, "workspace_diff", &ws.to_string(), "a.rs");
    comment(repo, "github_pr", "42", "b.rs");
    comment(repo, "github_pr", "7", "c.rs");
    let record = local_db::PrSyncRecord {
      pr_number: 42,
      title: None,
      description: None,
    };
    local_db::set_workspace_pr_sync(repo, ws, &record).unwrap();

    let files: Vec<String> = workspace_comments(repo, ws)
      .unwrap()
      .into_iter()
      .map(|c| c.file_path)
      .collect();
    assert_eq!(files, ["a.rs", "b.rs"]);
  }

  fn line(file: &str, hunk: &str) -> crate::core::review::LineComment {
    crate::core::review::LineComment {
      id: "c".into(),
      file_path: file.into(),
      hunk_id: hunk.into(),
      start_line: 2,
      end_line: 3,
      line_content: vec!["a".into(), "b".into()],
      text: "Rename this".into(),
      created_at: String::new(),
      line_side: Some(crate::core::review::Side::Old),
      source: None,
      github_author: None,
      github_avatar_url: None,
      github_comment_url: None,
    }
  }

  #[test]
  fn sent_comments_show_on_the_workspace_diff_until_resolved() {
    let root = tempfile::TempDir::new().unwrap();
    let repo = root.path().to_str().unwrap();
    let file = line("b.rs", crate::core::review::FILE_HUNK);
    keep_sent_comments(repo, 3, &[line("a.rs", "h1"), file]).unwrap();

    let kept = workspace_comments(repo, 3).unwrap();
    assert_eq!(kept.len(), 1);
    let c = &kept[0];
    assert_eq!(c.source, SENT_REVIEW_SOURCE);
    assert_eq!(
      (c.file_path.as_str(), c.start_line, c.end_line),
      ("a.rs", 2, 3)
    );
    assert_eq!(c.side.as_deref(), Some("old"));
    assert_eq!(c.comment_text, "Rename this");
    assert_eq!(c.quoted_text.as_deref(), Some("a\nb"));

    resolve_comment(repo, &c.id).unwrap();
    assert_eq!(workspace_comments(repo, 3).unwrap()[0].status, "resolved");
  }

  #[test]
  fn sent_comments_are_not_counted_as_agent_comments_in_review_history() {
    let root = tempfile::TempDir::new().unwrap();
    let repo = root.path().to_str().unwrap();
    keep_sent_comments(repo, 3, &[line("a.rs", "h1")]).unwrap();
    assert!(local_db::list_review_history(repo, 10).unwrap().is_empty());
  }

  #[test]
  fn workspace_without_a_pull_request_reads_only_its_own_comments() {
    let root = tempfile::TempDir::new().unwrap();
    let repo = root.path().to_str().unwrap();
    comment(repo, "workspace_diff", "3", "a.rs");
    comment(repo, "github_pr", "42", "b.rs");
    let files: Vec<String> = workspace_comments(repo, 3)
      .unwrap()
      .into_iter()
      .map(|c| c.file_path)
      .collect();
    assert_eq!(files, ["a.rs"]);
  }

  #[test]
  fn applying_a_suggestion_records_it_as_applied() {
    let root = tempfile::TempDir::new().unwrap();
    let repo = root.path().to_str().unwrap();
    std::fs::write(root.path().join("a.rs"), "a\nb\n").unwrap();
    let comment = local_db::create_agent_review_comment(
      repo,
      "github_pr",
      "7",
      "a.rs",
      None,
      2,
      2,
      Some("new"),
      "Use B",
      Some("B\n"),
      "local-agent",
      None,
    )
    .unwrap();
    apply_agent_review_suggestion(repo.into(), comment.id.clone()).unwrap();
    let history = local_db::list_review_history(repo, 10).unwrap();
    assert_eq!(history[0].comment_id.as_deref(), Some(comment.id.as_str()));
    assert_eq!(history[0].outcome, "applied");
  }

  #[test]
  fn splices_lines_only_while_they_still_read_as_expected() {
    let dir = std::env::temp_dir().join(format!("treq-splice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.to_str().unwrap();
    std::fs::write(dir.join("a.rs"), "a\nb\nc\n").unwrap();
    let expected = vec!["b".to_string(), "c".to_string()];
    splice_lines(root, "a.rs", 2, 3, Some(&expected), "B\n").unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("a.rs")).unwrap(), "a\nB\n");
    let err = splice_lines(root, "a.rs", 2, 2, Some(&expected[..1]), "x").unwrap_err();
    assert!(err.contains("changed since"), "{err}");
    splice_lines(root, "a.rs", 2, 2, Some(&["B".to_string()]), "").unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("a.rs")).unwrap(), "a\n");
    std::fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn replaces_a_file_only_while_it_still_reads_as_expected() {
    let root = tempfile::TempDir::new().unwrap();
    let path = root.path().join("new.rs");
    std::fs::write(&path, "").unwrap();
    let root = root.path().to_str().unwrap();
    replace_file(root, "new.rs", "", "fn main() {}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fn main() {}\n");
    let err = replace_file(root, "new.rs", "", "x").unwrap_err();
    assert!(err.contains("changed since"), "{err}");
    assert!(replace_file(root, "../out.rs", "", "x").is_err());
  }

  #[test]
  fn refuses_paths_outside_the_workspace() {
    let root = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    std::fs::write(outside.path().join("x.rs"), "x\n").unwrap();
    std::fs::create_dir(root.path().join(".git")).unwrap();
    std::fs::write(root.path().join(".git/config"), "c\n").unwrap();
    let root_str = root.path().to_str().unwrap();
    let escape = format!(
      "../{}/x.rs",
      outside.path().file_name().unwrap().to_string_lossy()
    );
    let absolute = outside.path().join("x.rs");

    for bad in [escape.as_str(), absolute.to_str().unwrap(), ".git/config"] {
      assert!(
        splice_lines(root_str, bad, 1, 1, None, "y").is_err(),
        "'{bad}' should be refused"
      );
    }
    assert_eq!(std::fs::read_to_string(&absolute).unwrap(), "x\n");
    assert_eq!(
      std::fs::read_to_string(root.path().join(".git/config")).unwrap(),
      "c\n"
    );
  }

  #[cfg(unix)]
  #[test]
  fn refuses_a_symlink_that_leaves_the_workspace() {
    let root = tempfile::TempDir::new().unwrap();
    let outside = tempfile::TempDir::new().unwrap();
    std::fs::write(outside.path().join("x.rs"), "x\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();

    let result = splice_lines(root.path().to_str().unwrap(), "link/x.rs", 1, 1, None, "y");

    assert!(result.is_err());
    assert_eq!(
      std::fs::read_to_string(outside.path().join("x.rs")).unwrap(),
      "x\n"
    );
  }

  #[test]
  fn accepts_an_absolute_path_inside_the_workspace() {
    let root = tempfile::TempDir::new().unwrap();
    let file = root.path().join("a.rs");
    std::fs::write(&file, "a\n").unwrap();

    splice_lines(
      root.path().to_str().unwrap(),
      file.to_str().unwrap(),
      1,
      1,
      None,
      "A",
    )
    .unwrap();

    assert_eq!(std::fs::read_to_string(&file).unwrap(), "A\n");
  }

  // macOS temp dirs live under /var, a symlink to /private/var.
  #[cfg(unix)]
  #[test]
  fn accepts_an_absolute_path_under_a_symlinked_root() {
    let real = tempfile::TempDir::new().unwrap();
    std::fs::write(real.path().join("a.rs"), "a\n").unwrap();
    let links = tempfile::TempDir::new().unwrap();
    let root = links.path().join("root");
    std::os::unix::fs::symlink(real.path(), &root).unwrap();

    splice_lines(
      root.to_str().unwrap(),
      root.join("a.rs").to_str().unwrap(),
      1,
      1,
      None,
      "A",
    )
    .unwrap();

    assert_eq!(
      std::fs::read_to_string(real.path().join("a.rs")).unwrap(),
      "A\n"
    );
  }

  #[test]
  fn keeps_crlf_line_endings() {
    let root = tempfile::TempDir::new().unwrap();
    let file = root.path().join("a.rs");
    std::fs::write(&file, "a\r\nb\r\nc\r\n").unwrap();
    let expected = vec!["b".to_string()];

    splice_lines(
      root.path().to_str().unwrap(),
      "a.rs",
      2,
      2,
      Some(&expected),
      "B1\nB2",
    )
    .unwrap();

    assert_eq!(
      std::fs::read_to_string(&file).unwrap(),
      "a\r\nB1\r\nB2\r\nc\r\n"
    );
  }
}
