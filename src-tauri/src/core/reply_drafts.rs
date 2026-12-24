//! Replies an agent drafts for GitHub review threads. A draft stays in the
//! local database until the user sends or discards it; nothing here posts
//! to GitHub.

use crate::local_db::{self, AgentReviewComment};

/// The review comment target of a drafted reply; its target id is the
/// GitHub thread's id.
pub const TARGET_TYPE: &str = "github_thread_reply";

/// Keeps `body` as the draft reply to `thread_id`, replacing the last one.
pub fn save(repo_path: &str, thread_id: &str, body: &str) -> Result<AgentReviewComment, String> {
  // A comment's id (PRRC_) would save a draft that no thread shows.
  if !thread_id.starts_with("PRRT_") {
    return Err(format!(
      "invalid_arguments: '{thread_id}' is not a GitHub review thread. Use the id of a `github` comment from `treq agent-review list`"
    ));
  }
  let body = body.trim();
  if body.is_empty() {
    return Err("invalid_arguments: the reply is empty".to_string());
  }
  let previous = local_db::list_agent_review_comments(repo_path, TARGET_TYPE, thread_id)?;
  let draft = local_db::create_agent_review_comment(
    repo_path,
    TARGET_TYPE,
    thread_id,
    "",
    None,
    0,
    0,
    None,
    body,
    None,
    crate::review_aggregate::SOURCE_LOCAL_AGENT,
    None,
  )?;
  for old in previous {
    local_db::delete_agent_review_comment(repo_path, &old.id)?;
  }
  Ok(draft)
}

/// Every reply drafted in the repository, oldest first.
pub fn list(repo_path: &str) -> Result<Vec<AgentReviewComment>, String> {
  local_db::list_agent_review_comments_of_type(repo_path, TARGET_TYPE)
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  #[test]
  fn drafting_again_replaces_the_thread_s_draft() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    save(repo, "PRRT_a", "Fixed").unwrap();
    save(repo, "PRRT_b", "Won't fix").unwrap();
    let second = save(repo, "PRRT_a", " Fixed in search.rs \n").unwrap();

    let drafts = list(repo).unwrap();
    assert_eq!(drafts.len(), 2);
    let a = drafts.iter().find(|d| d.target_id == "PRRT_a").unwrap();
    assert_eq!(a.id, second.id);
    assert_eq!(a.comment_text, "Fixed in search.rs");
  }

  #[test]
  fn refuses_an_id_that_is_not_a_thread_and_an_empty_reply() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    let err = save(repo, "PRRC_comment", "Fixed").unwrap_err();
    assert!(err.contains("treq agent-review list"), "{err}");
    save(repo, "PRRT_a", " \n").unwrap_err();
    assert!(list(repo).unwrap().is_empty());
  }

  #[test]
  fn drafts_stay_out_of_the_code_review_history() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().to_str().unwrap();
    save(repo, "PRRT_a", "Fixed").unwrap();
    assert!(local_db::list_review_history(repo, 10).unwrap().is_empty());
  }
}
