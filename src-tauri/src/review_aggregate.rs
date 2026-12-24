//! Merges everything that already comments on a diff — this tool's own local
//! review comments, the user's local draft comments, and the review threads on
//! the branch's GitHub PR — into one normalized list.
//!
//! A review agent reads this before it writes anything, so it can skip a
//! finding somebody has already raised. When the GitHub half cannot be read the
//! local comments still list, next to the reason the threads are missing.

use crate::github::GhReviewThread;
use crate::local_db::{self, AgentReviewComment, Workspace};

/// Source tag on a normalized comment: this tool's review agent.
pub const SOURCE_LOCAL_AGENT: &str = "local-agent";
/// Source tag on a normalized comment: the user's own local draft comment.
pub const SOURCE_LOCAL_HUMAN: &str = "local-human";
/// Source tag on a normalized comment: a review thread on the GitHub PR.
pub const SOURCE_GITHUB: &str = "github";

/// Target type that carries human and GitHub comments as well as agent ones.
const TARGET_WORKSPACE_DIFF: &str = "workspace_diff";

/// One review comment from any source, with the field names normalized so a
/// caller never has to know which source it came from.
#[derive(Debug, serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq)]
pub struct NormalizedReviewComment {
  /// `"local-agent"`, `"local-human"` or `"github"`.
  pub source: String,
  /// Identifier within the source. Stable enough to resolve or delete a
  /// `local-agent` comment; opaque for the other two.
  pub id: String,
  /// Path relative to the repo root, as the source recorded it.
  pub file_path: String,
  pub start_line: i64,
  pub end_line: i64,
  /// `"old"` or `"new"` when the source records a side.
  pub side: Option<String>,
  /// The comment text itself.
  pub body: String,
  /// Raw suggested replacement, when the source carries one.
  pub suggested_replacement: Option<String>,
  /// True when the source says the comment is dealt with, false when it says
  /// it is not, and None when the source does not track resolution at all
  /// (local draft comments).
  pub resolved: Option<bool>,
  /// The reply an agent drafted for a GitHub thread, not sent yet.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub draft_reply: Option<String>,
}

/// The frontend's `LineComment`, as stored in `pending_reviews.comments`. Only
/// the fields needed for a normalized listing are read; the rest are ignored so
/// a newer frontend shape cannot break the CLI.
#[derive(serde::Deserialize)]
struct StoredLineComment {
  #[serde(default)]
  id: String,
  file_path: String,
  start_line: i64,
  #[serde(default)]
  end_line: Option<i64>,
  text: String,
  #[serde(default)]
  line_side: Option<String>,
}

/// Map this tool's own review comments into the normalized shape.
pub fn normalize_agent_comments(comments: Vec<AgentReviewComment>) -> Vec<NormalizedReviewComment> {
  comments
    .into_iter()
    .map(|comment| NormalizedReviewComment {
      // PR review drafts the user wrote are stored here as `local-human`.
      source: comment.source,
      id: comment.id,
      file_path: comment.file_path,
      start_line: comment.start_line,
      end_line: comment.end_line,
      side: comment.side,
      body: comment.comment_text,
      suggested_replacement: comment.suggested_replacement,
      resolved: Some(comment.status == "resolved"),
      draft_reply: None,
    })
    .collect()
}

/// Map the JSON array stored in `pending_reviews.comments` into the normalized
/// shape. Unparseable JSON yields an empty list rather than an error: a broken
/// draft review must not stop an agent from listing everything else.
pub fn normalize_human_comments(comments_json: &str) -> Vec<NormalizedReviewComment> {
  let Ok(stored) = serde_json::from_str::<Vec<StoredLineComment>>(comments_json) else {
    return Vec::new();
  };
  stored
    .into_iter()
    .map(|comment| NormalizedReviewComment {
      source: SOURCE_LOCAL_HUMAN.to_string(),
      id: comment.id,
      file_path: comment.file_path,
      start_line: comment.start_line,
      end_line: comment.end_line.unwrap_or(comment.start_line),
      side: comment.line_side,
      body: comment.text,
      suggested_replacement: None,
      // Draft line comments have no resolved state to report.
      resolved: None,
      draft_reply: None,
    })
    .collect()
}

/// Map GitHub review threads into the normalized shape, one entry per thread.
/// A thread's comments are joined so the agent reads the whole exchange, and
/// the thread's single `line` becomes both ends of the range.
pub fn normalize_github_threads(threads: Vec<GhReviewThread>) -> Vec<NormalizedReviewComment> {
  threads
    .into_iter()
    .map(|thread| {
      let line = thread.line.unwrap_or(0);
      let body = thread
        .comments
        .iter()
        .map(|comment| format!("@{}: {}", comment.author.login, comment.body))
        .collect::<Vec<_>>()
        .join("\n\n");
      NormalizedReviewComment {
        source: SOURCE_GITHUB.to_string(),
        id: thread.id,
        file_path: thread.path,
        start_line: line,
        end_line: line,
        side: Some(if thread.diff_side.eq_ignore_ascii_case("LEFT") {
          "old".to_string()
        } else {
          "new".to_string()
        }),
        body,
        suggested_replacement: None,
        resolved: Some(thread.is_resolved),
        draft_reply: None,
      }
    })
    .collect()
}

/// Review threads on the GitHub PR for a workspace's branch; none when the
/// repository has no GitHub remote or the branch no PR.
fn github_comments(
  repo_path: &str,
  workspace: &Workspace,
  gh_path: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<NormalizedReviewComment>, String> {
  let Some(remote) = crate::github::get_git_remote_url_impl(repo_path)? else {
    return Ok(Vec::new());
  };
  let gh = gh_path()?;
  let extended_path = crate::binary_paths::get_extended_path();
  let pr =
    crate::github::get_pr_info_via_gh_impl(&gh, repo_path, &workspace.branch_name, &extended_path)?;
  let Some(pr) = pr else {
    return Ok(Vec::new());
  };
  crate::github::gh_list_pr_review_threads_impl(
    &gh,
    &remote.owner,
    &remote.repo,
    pr.number,
    &extended_path,
  )
  .map(normalize_github_threads)
}

/// Sets each thread's drafted reply, so an agent does not draft it twice.
fn attach_draft_replies(
  repo_path: &str,
  threads: &mut [NormalizedReviewComment],
) -> Result<(), String> {
  for draft in crate::core::reply_drafts::list(repo_path)? {
    if let Some(thread) = threads.iter_mut().find(|t| t.id == draft.target_id) {
      thread.draft_reply = Some(draft.comment_text);
    }
  }
  Ok(())
}

/// What [`aggregate_review_comments`] found.
#[derive(Debug)]
pub struct AggregatedComments {
  pub comments: Vec<NormalizedReviewComment>,
  /// Why the GitHub PR threads are missing from `comments`, when they could
  /// not be read.
  pub github_error: Option<String>,
}

/// Every review comment on one reviewed target, normalized and tagged by
/// source. For `workspace_diff` targets this is the agent's own comments plus
/// the user's local draft comments plus the GitHub PR threads; every other
/// target type has only agent comments today, so only those are returned.
pub fn aggregate_review_comments(
  repo_path: &str,
  target_type: &str,
  target_id: &str,
) -> Result<AggregatedComments, String> {
  aggregate_with_gh(
    repo_path,
    target_type,
    target_id,
    crate::core::github_cli::gh_path,
  )
}

fn aggregate_with_gh(
  repo_path: &str,
  target_type: &str,
  target_id: &str,
  gh_path: impl FnOnce() -> Result<String, String>,
) -> Result<AggregatedComments, String> {
  let list_stored = |id: &str| {
    local_db::list_agent_review_comments(repo_path, target_type, id).map(normalize_agent_comments)
  };

  if target_type != TARGET_WORKSPACE_DIFF {
    return Ok(AggregatedComments {
      comments: list_stored(target_id)?,
      github_error: None,
    });
  }

  let workspace = match target_id.trim().parse::<i64>() {
    Ok(id) => local_db::get_workspace_by_id(repo_path, id)?,
    Err(_) => None,
  }
  .ok_or_else(|| format!("workspace_not_found: workspace {target_id} not found"))?;

  let mut comments = list_stored(&workspace.id.to_string())?;
  if let Some(review) = local_db::get_pending_review(repo_path, workspace.id)? {
    comments.extend(normalize_human_comments(&review.comments));
  }
  let github_error = match github_comments(repo_path, &workspace, gh_path) {
    Ok(mut threads) => {
      attach_draft_replies(repo_path, &mut threads)?;
      comments.extend(threads);
      None
    }
    Err(error) => Some(error),
  };

  comments.sort_by(|a, b| {
    a.file_path
      .cmp(&b.file_path)
      .then(a.start_line.cmp(&b.start_line))
      .then(a.source.cmp(&b.source))
  });
  Ok(AggregatedComments {
    comments,
    github_error,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::github::{GhAuthor, GhReviewComment};

  fn agent_comment(id: &str, status: &str) -> AgentReviewComment {
    AgentReviewComment {
      id: id.to_string(),
      repo_path: "/repo".to_string(),
      target_type: "workspace_diff".to_string(),
      target_id: "1".to_string(),
      file_path: "src/main.rs".to_string(),
      hunk_id: None,
      start_line: 10,
      end_line: 12,
      side: Some("new".to_string()),
      comment_text: "unchecked unwrap".to_string(),
      suggested_replacement: Some("let x = y?;".to_string()),
      status: status.to_string(),
      source: "local-agent".to_string(),
      created_at: "2024-01-01T00:00:00Z".to_string(),
      resolved_at: None,
      quoted_text: None,
      line_hash: None,
    }
  }

  #[test]
  fn keeps_the_source_of_a_stored_human_draft() {
    let mut draft = agent_comment("h", "open");
    draft.source = SOURCE_LOCAL_HUMAN.to_string();
    let normalized = normalize_agent_comments(vec![draft]);
    assert_eq!(normalized[0].source, SOURCE_LOCAL_HUMAN);
  }

  #[test]
  fn normalizes_agent_comments_with_resolved_state() {
    let normalized = normalize_agent_comments(vec![
      agent_comment("a", "open"),
      agent_comment("b", "resolved"),
    ]);
    assert_eq!(normalized[0].source, SOURCE_LOCAL_AGENT);
    assert_eq!(normalized[0].resolved, Some(false));
    assert_eq!(normalized[1].resolved, Some(true));
    assert_eq!(normalized[0].body, "unchecked unwrap");
    assert_eq!(
      normalized[0].suggested_replacement.as_deref(),
      Some("let x = y?;")
    );
  }

  #[test]
  fn normalizes_stored_human_line_comments() {
    let json = r#"[
      {
        "id": "c1",
        "file_path": "src/lib.rs",
        "hunk_id": "h1",
        "start_line": 4,
        "end_line": 6,
        "line_content": ["a", "b", "c"],
        "text": "this loop is quadratic",
        "created_at": "2024-01-01T00:00:00Z",
        "line_side": "new"
      }
    ]"#;
    let normalized = normalize_human_comments(json);
    assert_eq!(normalized.len(), 1);
    assert_eq!(normalized[0].source, SOURCE_LOCAL_HUMAN);
    assert_eq!(normalized[0].file_path, "src/lib.rs");
    assert_eq!(normalized[0].start_line, 4);
    assert_eq!(normalized[0].end_line, 6);
    assert_eq!(normalized[0].body, "this loop is quadratic");
    assert_eq!(normalized[0].side.as_deref(), Some("new"));
    // Draft comments carry no resolution state.
    assert_eq!(normalized[0].resolved, None);
  }

  #[test]
  fn falls_back_to_start_line_when_end_line_is_absent() {
    let json = r#"[{"id":"c1","file_path":"a.ts","start_line":9,"text":"nit"}]"#;
    let normalized = normalize_human_comments(json);
    assert_eq!(normalized[0].end_line, 9);
  }

  #[test]
  fn treats_unparseable_human_comment_json_as_empty() {
    assert!(normalize_human_comments("not json").is_empty());
    assert!(normalize_human_comments("").is_empty());
  }

  #[test]
  fn normalizes_github_threads_including_resolved_state() {
    let thread = GhReviewThread {
      id: "T1".to_string(),
      is_resolved: true,
      is_outdated: false,
      path: "src/main.rs".to_string(),
      line: Some(10),
      start_line: None,
      original_line: None,
      original_start_line: None,
      diff_side: "RIGHT".to_string(),
      comments: vec![GhReviewComment {
        author_id: None,
        id: "C1".to_string(),
        body: "same unwrap problem".to_string(),
        author: GhAuthor {
          login: "octocat".to_string(),
          avatar_url: None,
        },
        created_at: "2024-01-01T00:00:00Z".to_string(),
        diff_hunk: String::new(),
        url: "https://github.com/o/r/pull/1#discussion_r1".to_string(),
        reactions: Vec::new(),
      }],
    };
    let normalized = normalize_github_threads(vec![thread]);
    assert_eq!(normalized.len(), 1);
    assert_eq!(normalized[0].source, SOURCE_GITHUB);
    assert_eq!(normalized[0].start_line, 10);
    assert_eq!(normalized[0].end_line, 10);
    assert_eq!(normalized[0].side.as_deref(), Some("new"));
    assert_eq!(normalized[0].resolved, Some(true));
    assert!(normalized[0].body.contains("same unwrap problem"));
    assert!(normalized[0].body.contains("@octocat"));
  }

  #[test]
  fn a_thread_carries_the_reply_drafted_for_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let repo = dir.path().to_str().unwrap();
    crate::core::reply_drafts::save(repo, "PRRT_a", "Fixed").unwrap();
    let mut threads = normalize_agent_comments(vec![
      agent_comment("PRRT_a", "open"),
      agent_comment("PRRT_b", "open"),
    ]);
    attach_draft_replies(repo, &mut threads).unwrap();
    assert_eq!(threads[0].draft_reply.as_deref(), Some("Fixed"));
    assert_eq!(threads[1].draft_reply, None);
  }

  #[test]
  fn maps_a_left_side_thread_to_the_old_side() {
    let thread = GhReviewThread {
      id: "T2".to_string(),
      is_resolved: false,
      is_outdated: false,
      path: "a.ts".to_string(),
      line: None,
      start_line: None,
      original_line: None,
      original_start_line: None,
      diff_side: "LEFT".to_string(),
      comments: vec![],
    };
    let normalized = normalize_github_threads(vec![thread]);
    assert_eq!(normalized[0].side.as_deref(), Some("old"));
    // A thread with no line still lists, anchored at 0.
    assert_eq!(normalized[0].start_line, 0);
  }

  /// A repo with a GitHub remote and one workspace, plus the workspace's id.
  fn github_repo() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    std::fs::write(
      dir.path().join(".git/config"),
      "[remote \"origin\"]\n\turl = https://github.com/o/r.git\n",
    )
    .unwrap();
    let id = local_db::add_workspace(
      dir.path().to_str().unwrap(),
      "feat".into(),
      "feat".into(),
      "feat".into(),
      None,
      None,
      None,
    )
    .unwrap();
    (dir, id.to_string())
  }

  #[cfg(unix)]
  #[test]
  fn lists_the_github_threads_of_a_workspaces_pull_request() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, id) = github_repo();
    let gh = dir.path().join("gh");
    std::fs::write(
      &gh,
      r#"#!/bin/sh
if [ "$1" = pr ]; then
  echo '{"number":7,"title":"t","state":"OPEN","url":"u","headRefName":"feat","baseRefName":"main"}'
else
  echo '{"data":{"repository":{"pullRequest":{"reviewThreads":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"id":"T1","isResolved":false,"isOutdated":false,"path":"a.rs","line":3,"diffSide":"RIGHT","comments":{"nodes":[]}}]}}}}}'
fi
"#,
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let found = aggregate_with_gh(
      dir.path().to_str().unwrap(),
      TARGET_WORKSPACE_DIFF,
      &id,
      || Ok(gh.to_str().unwrap().to_string()),
    )
    .unwrap();

    assert_eq!(found.github_error, None);
    assert_eq!(found.comments.len(), 1);
    assert_eq!(found.comments[0].source, SOURCE_GITHUB);
    assert_eq!(found.comments[0].id, "T1");
  }

  #[test]
  fn keeps_local_comments_and_reports_why_github_threads_are_missing() {
    let (dir, id) = github_repo();
    let repo = dir.path().to_str().unwrap();
    local_db::create_agent_review_comment(
      repo,
      TARGET_WORKSPACE_DIFF,
      &id,
      "a.rs",
      None,
      1,
      1,
      None,
      "body",
      None,
      SOURCE_LOCAL_AGENT,
      None,
    )
    .unwrap();
    let found =
      aggregate_with_gh(repo, TARGET_WORKSPACE_DIFF, &id, || Err("no gh".into())).unwrap();
    assert_eq!(found.comments.len(), 1);
    assert_eq!(found.github_error.as_deref(), Some("no gh"));
  }

  #[test]
  fn an_unknown_workspace_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().to_str().unwrap();
    for id in ["99999999", "feat"] {
      let error = aggregate_review_comments(repo, TARGET_WORKSPACE_DIFF, id).unwrap_err();
      assert!(error.starts_with("workspace_not_found"), "{error}");
    }
  }
}
