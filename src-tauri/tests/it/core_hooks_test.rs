//! Lua hooks around real workspace operations.
#![cfg(desktop)]

use crate::common::TestRepo;
use serde_json::Value;
use treq_lib::core::hooks::{self, loader};
use treq_lib::core::workspaces::WorkspaceMetadata;
use treq_lib::core::{
  archive_workspace, commit_repo, commit_workspace, create_new_workspace, get_repo_default_branch,
  merge_workspace, open_or_create_workspace_from_issue, push_workspace_to_remote,
  split_working_copy, MergeCommit,
};
use treq_lib::local_db::{self, Workspace};

/// Writes the approved hook `source` into `repo`.
fn hook(repo: &TestRepo, source: &str) {
  repo.create_file(".treq/hooks/t.lua", source).unwrap();
  let digest = loader::repo_hooks(&repo.repo_path).unwrap().digest;
  loader::approve(&repo.repo_path, &digest).unwrap();
}

/// Records every event in `events`, in order, as `name:branch`.
const RECORD: &str = r#"
  for _, name in { "workspace.created", "workspace.rebased", "workspace.conflicted",
      "workspace.merged", "workspace.archived", "commit.created", "push.finished" } do
    treq.on(name, function(e)
      local seen = treq.store.get("events") or {}
      table.insert(seen, name .. ":" .. (e.workspace and e.workspace.branch or "home"))
      treq.store.set("events", seen)
      treq.store.set(name, e)
    end)
  end
"#;

fn stored(repo: &TestRepo, key: &str) -> Value {
  hooks::drain();
  local_db::hook_store_get(&repo.repo_path, key)
    .unwrap()
    .map_or(Value::Null, |json| serde_json::from_str(&json).unwrap())
}

fn events(repo: &TestRepo) -> Vec<String> {
  serde_json::from_value(stored(repo, "events")).unwrap_or_default()
}

fn create(repo: &TestRepo, branch: &str, source: Option<&str>) -> Result<Workspace, String> {
  create_new_workspace(
    &repo.repo_path,
    branch,
    source,
    WorkspaceMetadata {
      title: Some("Fix login".into()),
      exact_branch: true,
      ..Default::default()
    },
    None,
  )
}

fn commit(repo: &TestRepo, workspace: &Workspace, file: &str, text: &str, message: &str) {
  TestRepo::write_workspace_file(&repo.workspace_full_path(workspace), file, text).unwrap();
  commit_workspace(&repo.repo_path, workspace.id, message).unwrap();
}

#[test]
fn creating_hook_renames_the_branch_and_created_sees_the_result() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    &format!(
      r#"{RECORD}
      treq.on("workspace.creating", function(e)
        return {{ branch = "team/" .. e.branch, title = e.title .. "!", description = "why" }}
      end)"#
    ),
  );
  let workspace = create(&repo, "login", None).unwrap();
  assert_eq!(workspace.branch_name, "team/login");
  assert_eq!(workspace.title, "Fix login!");
  assert_eq!(workspace.description.as_deref(), Some("why"));
  assert_eq!(events(&repo), ["workspace.created:team/login"]);
  let event = stored(&repo, "workspace.created");
  assert_eq!(event["workspace"]["title"], "Fix login!");
  assert_eq!(event["origin"], "treq");
}

#[test]
fn a_veto_leaves_no_workspace_behind() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    r#"treq.on("workspace.creating", function() treq.veto("freeze") end)"#,
  );
  let error = create(&repo, "login", None).unwrap_err();
  assert!(error.contains("t.lua: freeze"), "{error}");
  assert!(local_db::get_workspaces(&repo.repo_path)
    .unwrap()
    .is_empty());
}

#[test]
fn commit_hook_reads_the_files_and_changes_the_message() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    &format!(
      r#"{RECORD}
      treq.on("commit.creating", function(e)
        for _, file in e.files do
          if file == ".env" then treq.veto(file .. " holds secrets") end
        end
        return {{ message = "fix: " .. e.message }}
      end)"#
    ),
  );
  let workspace = create(&repo, "login", None).unwrap();
  commit(&repo, &workspace, "a.txt", "a", "login");
  assert_eq!(stored(&repo, "commit.created")["message"], "fix: login");
  let path = repo.workspace_full_path(&workspace);
  let log = TestRepo::jj_log_descriptions(&path, "::@", Some(5)).unwrap();
  assert!(
    log.iter().any(|(text, _)| text.trim() == "fix: login"),
    "{log:?}"
  );

  TestRepo::write_workspace_file(&path, ".env", "KEY=1").unwrap();
  let error = commit_workspace(&repo.repo_path, workspace.id, "oops").unwrap_err();
  assert!(error.contains(".env holds secrets"), "{error}");
}

#[test]
fn home_commits_run_hooks_without_a_workspace() {
  let repo = TestRepo::new().unwrap();
  hook(&repo, RECORD);
  repo.create_file("a.txt", "a").unwrap();
  commit_repo(&repo.repo_path, "home").unwrap();
  assert_eq!(events(&repo), ["commit.created:home"]);
}

#[test]
fn push_hook_blocks_the_push_until_it_agrees() {
  let repo = TestRepo::with_remote().unwrap();
  hook(
    &repo,
    &format!(
      r#"{RECORD}
      treq.on("push.starting", {{ on_error = "block" }}, function(e)
        assert(treq.workspace.get(e.workspace).title == "Ready", "not ready")
      end)"#
    ),
  );
  let workspace = create(&repo, "login", None).unwrap();
  commit(&repo, &workspace, "a.txt", "a", "login");
  let error = push_workspace_to_remote(&repo.repo_path, Some(workspace.id)).unwrap_err();
  assert!(error.contains("not ready"), "{error}");
  assert!(!events(&repo).contains(&"push.finished:login".to_string()));

  local_db::update_workspace_title(&repo.repo_path, workspace.id, "Ready").unwrap();
  push_workspace_to_remote(&repo.repo_path, Some(workspace.id)).unwrap();
  assert!(events(&repo).contains(&"push.finished:login".to_string()));
}

#[test]
fn merging_rewrites_the_message_and_reports_the_children_left_behind() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    &format!(
      r#"{RECORD}
      treq.on("workspace.merging", function(e)
        assert(e.strategy == "merge" and not e.github)
        return {{ message = e.message .. " (hooked)", strategy = "squash" }}
      end)"#
    ),
  );
  // A merge checks out the target at home, which drops uncommitted files.
  commit_repo(&repo.repo_path, "add hooks").unwrap();
  let parent = create(&repo, "parent", None).unwrap();
  commit(&repo, &parent, "a.txt", "a", "parent work");
  let child = create(&repo, "child", Some("parent")).unwrap();
  commit(&repo, &child, "b.txt", "b", "child work");
  merge_workspace(&repo.repo_path, parent.id, "Land it", MergeCommit::Merge).unwrap();

  let merged = stored(&repo, "workspace.merged");
  assert_eq!(merged["workspace"]["branch"], "parent");
  assert_eq!(merged["target"], repo.default_branch());
  assert_eq!(merged["children"][0]["branch"], "child", "{merged}");
  let log = TestRepo::jj_log_descriptions(&repo.repo_path, "::@", Some(10)).unwrap();
  assert!(
    log
      .iter()
      .any(|(text, _)| text.contains("Land it (hooked)")),
    "{log:?}"
  );
  assert!(
    !log.iter().any(|(text, _)| text.contains("parent work")),
    "squashed: {log:?}"
  );
}

#[test]
fn a_rebase_that_conflicts_is_reported_once() {
  let repo = TestRepo::new().unwrap();
  repo.create_file("a.txt", "base\n").unwrap();
  commit_repo(&repo.repo_path, "base").unwrap();
  let workspace = create(&repo, "login", None).unwrap();
  commit(&repo, &workspace, "a.txt", "mine\n", "mine");
  hook(&repo, RECORD);
  repo.create_file("a.txt", "theirs\n").unwrap();
  commit_repo(&repo.repo_path, "theirs").unwrap();
  for _ in 0..2 {
    treq_lib::auto_rebase::rebase_single_workspace(
      &repo.repo_path,
      workspace.id,
      repo.default_branch(),
      false,
      "diff",
    )
    .unwrap();
  }
  let events = events(&repo);
  let count = |name: &str| events.iter().filter(|event| *event == name).count();
  assert_eq!(count("workspace.rebased:login"), 1, "{events:?}");
  assert_eq!(count("workspace.conflicted:login"), 1, "{events:?}");
  assert_eq!(
    stored(&repo, "workspace.conflicted")["files"],
    serde_json::json!(["a.txt"])
  );
}

#[test]
fn an_after_hook_acts_through_treq_and_its_events_say_so() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    &format!(
      r#"{RECORD}
      treq.on("workspace.created", function(e)
        if e.origin == "hook" then return end
        local child = treq.workspace.create({{ branch = "docs", source_branch = e.workspace.branch }})
        treq.workspace.set(child, {{ description = "docs for " .. e.workspace.branch }})
        local out = treq.exec("printf hi > note.txt; printf \"$WHO\"", {{ workspace = child, env = {{ WHO = "me" }} }})
        assert(out.ok and out.stdout == "me\n", out.stdout)
        assert(treq.workspace.has_changes(child))
        treq.commit(child, "add note")
        treq.store.set("children", #treq.workspace.children(e.workspace))
      end)"#
    ),
  );
  create(&repo, "feat", None).unwrap();
  // A hook's own branch gets the usual random suffix.
  hooks::drain();
  let docs = local_db::get_workspaces(&repo.repo_path)
    .unwrap()
    .into_iter()
    .find(|workspace| workspace.branch_name.starts_with("docs-"))
    .unwrap();
  let name = &docs.branch_name;
  assert_eq!(
    events(&repo),
    [
      "workspace.created:feat".to_string(),
      format!("workspace.created:{name}"),
      format!("commit.created:{name}"),
    ]
  );
  assert_eq!(stored(&repo, "commit.created")["origin"], "hook");
  assert_eq!(stored(&repo, "children"), 1);
  assert_eq!(docs.description.as_deref(), Some("docs for feat"));
}

#[test]
fn archived_hooks_see_the_workspace_that_went() {
  let repo = TestRepo::new().unwrap();
  hook(&repo, RECORD);
  let workspace = create(&repo, "login", None).unwrap();
  archive_workspace(&repo.repo_path, &workspace.id).unwrap();
  assert_eq!(
    events(&repo),
    ["workspace.created:login", "workspace.archived:login"]
  );
}

#[test]
fn a_new_hook_does_nothing_until_it_is_approved() {
  let repo = TestRepo::new().unwrap();
  hook(&repo, RECORD);
  repo
    .create_file(
      ".treq/hooks/t.lua",
      r#"treq.on("workspace.creating", function() treq.veto("no") end)"#,
    )
    .unwrap();
  create(&repo, "login", None).unwrap();
  assert!(events(&repo).is_empty());
}

#[test]
fn an_issue_reopens_the_workspace_a_hook_renamed() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    r#"treq.on("workspace.creating", function(e) return { branch = "team/" .. e.branch } end)"#,
  );
  let base = get_repo_default_branch(&repo.repo_path).unwrap();
  let linear = WorkspaceMetadata {
    linear_issue_key: Some("ENG-1".into()),
    ..Default::default()
  };
  let github = WorkspaceMetadata {
    tracker_provider: Some("github".into()),
    tracker_item_key: Some("#1".into()),
    ..Default::default()
  };
  for (branch, issue) in [("eng-1", linear), ("github-1", github)] {
    let open = || {
      open_or_create_workspace_from_issue(
        &repo.repo_path,
        branch,
        &base,
        "Fix login",
        None,
        issue.clone(),
      )
      .unwrap()
    };
    let (first, created) = open();
    assert!(created);
    assert_eq!(first.branch_name, format!("team/{branch}"));
    let (again, created) = open();
    assert_eq!((again.id, created), (first.id, false));
  }
}

#[test]
fn committing_selected_files_runs_the_commit_hooks() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    &format!(
      r#"{RECORD}
      treq.on("commit.creating", function(e)
        if table.find(e.files, "keys/.env") then treq.veto("secrets") end
        return {{ message = "fix: " .. e.message }}
      end)"#
    ),
  );
  let workspace = create(&repo, "login", None).unwrap();
  let path = repo.workspace_full_path(&workspace);
  for file in ["keys/.env", "a.txt"] {
    TestRepo::write_workspace_file(&path, file, "x").unwrap();
  }
  for selected in ["keys/.env", "keys"] {
    let error = split_working_copy(&path, "keys", vec![selected.into()]).unwrap_err();
    assert!(error.contains("secrets"), "{error}");
  }
  split_working_copy(&path, "login", vec!["a.txt".into()]).unwrap();
  let event = stored(&repo, "commit.created");
  assert_eq!(event["message"], "fix: login");
  assert_eq!(event["workspace"]["id"], workspace.id);
}

#[test]
fn exec_never_moves_to_the_home_checkout_from_a_missing_workspace() {
  let repo = TestRepo::new().unwrap();
  hook(
    &repo,
    r#"
    treq.on("commit.created", function(e)
      treq.store.set("ran", (pcall(treq.exec, "true", { workspace = 999 })))
    end)
    treq.on("workspace.archived", function(e)
      treq.store.set("cwd", treq.exec("basename $PWD").stdout)
    end)"#,
  );
  let workspace = create(&repo, "login", None).unwrap();
  commit(&repo, &workspace, "a.txt", "a", "login");
  assert_eq!(stored(&repo, "ran"), false);
  archive_workspace(&repo.repo_path, &workspace.id).unwrap();
  let home = std::path::Path::new(&repo.repo_path).file_name().unwrap();
  assert_eq!(
    stored(&repo, "cwd"),
    format!("{}\n", home.to_str().unwrap())
  );
}
