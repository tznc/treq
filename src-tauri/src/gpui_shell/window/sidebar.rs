//! The sidebar a window draws, from its model and what it read:
//! `useGpuiSidebar` and `buildGpuiSidebarSnapshot`, with
//! `getWorkspaceStatusIndicator` for each row's dot.

use std::collections::{HashMap, HashSet};

use super::{
  data::Data,
  model::{Model, Page, TerminalSummary},
  tree,
};
use crate::{
  core::agent_launch::pane_session_id,
  github::PrInfo,
  gpui_shell::screen::{agent_column_id, display_title},
  gpui_shell::sidebar::{
    linked_rows, open_pr_first, stacks, PrState, RepoSection, ReviewPip, RowStatus, SessionItem,
    SidebarRow, SidebarSnapshot, StatusColor,
  },
  local_db::Workspace,
};

/// The workspace's title for its sidebar row, or `None` to show the branch:
/// a blank title, or one that repeats the branch, adds nothing.
pub fn row_name(workspace: &Workspace) -> Option<String> {
  let title = display_title(workspace);
  let title = title.trim();
  (!title.is_empty() && title != workspace.branch_name).then(|| title.to_string())
}

/// `getWorkspaceStatusIndicator`: red for conflicts, yellow for changes,
/// spinning while an agent in the workspace streams.
pub fn status_indicator(conflicted: bool, has_changes: bool, streaming: bool) -> Option<RowStatus> {
  let color = if conflicted {
    StatusColor::Red
  } else if has_changes {
    StatusColor::Yellow
  } else if streaming {
    StatusColor::Neutral
  } else {
    return None;
  };
  Some(RowStatus {
    color,
    spin: streaming,
  })
}

fn pr_state(pr: &PrInfo) -> PrState {
  match pr.state.to_uppercase().as_str() {
    "OPEN" if pr.is_draft => PrState::Draft,
    "OPEN" => PrState::Open,
    "MERGED" => PrState::Merged,
    _ => PrState::Closed,
  }
}

/// The pip an open, non-draft PR's review decision earns: approved or
/// changes requested. Pending reviews earn none.
pub fn review_pip(pr: &PrInfo) -> Option<ReviewPip> {
  if pr_state(pr) != PrState::Open {
    return None;
  }
  match pr.review_decision.as_deref()?.to_uppercase().as_str() {
    "APPROVED" => Some(ReviewPip::Approved),
    "CHANGES_REQUESTED" => Some(ReviewPip::ChangesRequested),
    _ => None,
  }
}

/// `repoDisplayLabels`: each repository's directory name, or `parent/name`
/// where two share a name.
pub fn display_labels(paths: &[String]) -> HashMap<String, String> {
  let parts = |path: &str| -> Vec<String> {
    path
      .split(['/', '\\'])
      .filter(|p| !p.is_empty())
      .map(str::to_string)
      .collect()
  };
  let mut counts: HashMap<String, usize> = HashMap::new();
  for path in paths {
    let name = parts(path).last().cloned().unwrap_or_else(|| path.clone());
    *counts.entry(name).or_default() += 1;
  }
  paths
    .iter()
    .map(|path| {
      let parts = parts(path);
      let name = parts.last().cloned().unwrap_or_else(|| path.clone());
      let label = if counts.get(&name).copied().unwrap_or(0) > 1 && parts.len() > 1 {
        parts[parts.len() - 2..].join("/")
      } else {
        name
      };
      (path.clone(), label)
    })
    .collect()
}

/// The repositories the sidebar lists, the main one first; one alone for a
/// window without supporting repositories.
pub fn order(model: &Model, data: &Data) -> Vec<String> {
  if data.supporting().is_empty() {
    return vec![model.repo().to_string()];
  }
  std::iter::once(model.main_repo.clone())
    .chain(data.supporting().iter().map(|r| r.path.clone()))
    .collect()
}

/// The sidebar's rows of repository `path`, in display order.
pub fn nodes(data: &Data, path: &str) -> Vec<tree::Node> {
  let Some(repo) = data.repo(path) else {
    return Vec::new();
  };
  // Archived bases ride along so the stacks under them stay whole.
  let workspaces: Vec<Workspace> = repo
    .workspaces
    .iter()
    .flatten()
    .chain(&repo.stack.archived)
    .cloned()
    .collect();
  let mut rows = tree::rows(&workspaces, &repo.statuses, &repo.has_changes);
  for row in &mut rows {
    row.stacked_under = repo.stack.parents.get(&row.status.current.id).cloned();
  }
  tree::flatten(&rows, |branch| {
    repo
      .prs
      .get(branch)
      .and_then(Option::as_ref)
      .is_some_and(|pr| pr.state == "MERGED")
  })
}

/// The workspaces of the repository on screen, in the sidebar's order
/// (`visibleWorkspaces`, the rows Shift ranges run over).
pub fn visible(data: &Data, path: &str) -> Vec<Workspace> {
  nodes(data, path)
    .into_iter()
    .map(|n| n.workspace)
    .filter(|w| !w.archived)
    .collect()
}

/// Agents carry their repository; shells belong to the one on screen.
fn streaming_by_branch(
  terminals: &[TerminalSummary],
  path: &str,
  on_screen: &str,
  multi: bool,
) -> HashMap<String, bool> {
  let mut branches = HashMap::new();
  for summary in terminals {
    let ours = !multi
      || match &summary.repo_path {
        Some(repo) => repo == path,
        None => path == on_screen,
      };
    if !ours || !summary.agent {
      continue;
    }
    let Some(branch) = &summary.branch else {
      continue;
    };
    let entry = branches.entry(branch.clone()).or_insert(false);
    *entry |= summary.streaming;
  }
  branches
}

/// `buildGpuiSidebarSnapshot` for the window, or `None` with no
/// repository open.
pub fn snapshot(model: &Model, data: &Data) -> Option<SidebarSnapshot> {
  if !model.has_repo() {
    return model
      .empty_project
      .as_ref()
      .map(|name| without_repos(model, data, name));
  }
  let on_screen = model.repo().to_string();
  let multi = !data.supporting().is_empty();
  let order = order(model, data);
  // Every window groups its repositories under WORKSPACES, a single one included.
  let labels = display_labels(&order);
  let page_selects = !matches!(
    model.page,
    Page::Github(_) | Page::Linear | Page::Settings { .. } | Page::ProjectHome
  );
  let mut repos: Vec<RepoSection> = order
    .iter()
    .map(|path| {
      let missing = data
        .supporting()
        .iter()
        .any(|r| &r.path == path && !r.exists);
      let active = *path == on_screen;
      let repo = data.repo(path);
      let streaming = streaming_by_branch(&model.terminals, path, &on_screen, multi);
      let has_remote = repo.is_some_and(|r| r.remote.is_some());
      let workspaces = if missing {
        Vec::new()
      } else {
        open_pr_first(
          nodes(data, path)
            .into_iter()
            .map(|node| {
              let workspace = &node.workspace;
              let branch = &workspace.branch_name;
              let selected = active
                && (model.multi.contains(&workspace.id)
                  || (page_selects && model.selected == Some(workspace.id)));
              let info = repo
                .and_then(|r| r.prs.get(branch))
                .and_then(Option::as_ref)
                .filter(|_| has_remote);
              let pr = info.map(pr_state);
              SidebarRow {
                id: workspace.id,
                title: branch.clone(),
                name: row_name(workspace),
                depth: node.depth,
                selected,
                conflicted: node.conflicted,
                status: status_indicator(
                  node.conflicted,
                  node.has_changes,
                  streaming.get(branch).copied().unwrap_or(false),
                ),
                pr,
                review: info.and_then(review_pip),
                target: workspace.target_branch.clone(),
                archiving: false,
                archived: workspace.archived,
                exiting: false,
                path: workspace.workspace_path.clone(),
              }
            })
            .collect(),
        )
      };
      let loaded = data.loaded(path);
      RepoSection {
        path: path.clone(),
        // A group header shows every repository's branch under its name.
        home_ref: data.home_ref(path),
        home_selected: page_selects && active && model.selected.is_none(),
        active,
        loading: !missing && !loaded && workspaces.is_empty(),
        workspaces,
        // A GitHub origin names the repository as GitHub does: owner/name.
        label: repo
          .and_then(|r| r.remote.as_ref())
          .map(|remote| remote.full_name.clone())
          .or_else(|| labels.get(path).cloned()),
        missing,
        collapsed: !missing && model.collapsed.contains(path),
      }
    })
    .collect();
  let sessions = sessions(model, data, &repos, page_selects);
  hide_shown(&mut repos, &sessions);
  let main = if model.main_repo.is_empty() {
    on_screen
  } else {
    model.main_repo.clone()
  };
  Some(SidebarSnapshot {
    repo_name: main
      .split('/')
      .rfind(|p| !p.is_empty())
      .unwrap_or("Repository")
      .to_string(),
    settings_open: matches!(model.page, Page::Settings { .. }),
    github: matches!(model.page, Page::Github(_)),
    linear: data
      .flags
      .linear
      .then_some(matches!(model.page, Page::Linear)),
    dark: model.prefs.dark(),
    width: model.prefs.sidebar_width,
    agent_unavailable: None,
    shell_unavailable: None,
    bulk_archive: (!model.multi.is_empty()).then_some(model.multi.len() as u32),
    project: data.project().map(|p| p.name.clone()),
    project_home: Some(matches!(model.page, Page::ProjectHome)),
    repos,
    sessions,
    modal: None,
    can_back: model.history.can_go(true),
    can_forward: model.history.can_go(false),
  })
}

/// Takes the stacks that unfolded sessions already show whole out of
/// `repos`. An archived base only carries its stack, so it needs no link.
fn hide_shown(repos: &mut [RepoSection], sessions: &[SessionItem]) {
  for repo in repos {
    let shown: HashSet<i64> = sessions
      .iter()
      .filter(|session| !session.collapsed)
      .flat_map(|session| &session.groups)
      .filter(|group| group.path == repo.path)
      .flat_map(|group| group.workspaces.iter().map(|row| row.id))
      .collect();
    let mut listed = stacks(std::mem::take(&mut repo.workspaces));
    listed.retain(|stack| {
      !stack
        .iter()
        .all(|row| row.archived || shown.contains(&row.id))
    });
    repo.workspaces = listed.into_iter().flatten().collect();
  }
}

/// The workspaces that WORKSPACES lists of repository `path`.
pub fn listed(model: &Model, data: &Data, path: &str) -> Vec<i64> {
  let repos = snapshot(model, data).map(|s| s.repos).unwrap_or_default();
  let repo = repos.iter().find(|repo| repo.path == path);
  repo.map_or_else(Vec::new, |repo| {
    repo.workspaces.iter().map(|row| row.id).collect()
  })
}

/// The agent sessions open in the window, in the terminal pane's order, each
/// with what it links to out of `repos`.
fn sessions(
  model: &Model,
  data: &Data,
  repos: &[RepoSection],
  page_selects: bool,
) -> Vec<SessionItem> {
  let item = |terminal: &TerminalSummary| {
    let own = terminal.repo_path.as_deref().filter(|_| terminal.agent)?;
    let (id, session) = data.sessions(own).iter().find_map(|session| {
      let id = pane_session_id(own, &model.main_repo, session.id);
      (terminal.id.as_deref() == Some(agent_column_id(id).as_str())).then_some((id, session))
    })?;
    let links = session.linked(own);
    let groups = repos
      .iter()
      .filter_map(|repo| {
        let places = links.iter().filter_map(|link| link.as_place());
        let (mut home, mut ids) = (false, Vec::new());
        for (_, id) in places.filter(|(path, _)| *path == repo.path) {
          match id {
            Some(id) => ids.push(id),
            None => home = true,
          }
        }
        let workspaces = linked_rows(&repo.workspaces, &ids);
        (home || !workspaces.is_empty()).then(|| RepoSection {
          path: repo.path.clone(),
          home_ref: home.then(|| repo.home_ref.clone().unwrap_or_else(|| "…".into())),
          label: repo.label.clone().filter(|_| repos.len() > 1),
          workspaces,
          ..*repo
        })
      })
      .collect();
    Some(SessionItem {
      id,
      name: session.name.clone(),
      selected: page_selects && model.active_session == Some(id),
      streaming: terminal.streaming,
      collapsed: model.collapsed_sessions.contains(&id),
      web_links: links
        .iter()
        .filter(|link| link.as_place().is_none())
        .cloned()
        .collect(),
      groups,
    })
  };
  model.terminals.iter().filter_map(item).collect()
}

/// The sidebar of a project with no repository: its name, its Home and the
/// pages that need none; the list says it is empty.
fn without_repos(model: &Model, data: &Data, name: &str) -> SidebarSnapshot {
  SidebarSnapshot {
    repo_name: name.to_string(),
    settings_open: matches!(model.page, Page::Settings { .. }),
    github: matches!(model.page, Page::Github(_)),
    linear: data
      .flags
      .linear
      .then_some(matches!(model.page, Page::Linear)),
    dark: model.prefs.dark(),
    width: model.prefs.sidebar_width,
    agent_unavailable: None,
    shell_unavailable: None,
    bulk_archive: None,
    project: Some(name.to_string()),
    project_home: Some(matches!(model.page, Page::ProjectHome)),
    repos: Vec::new(),
    sessions: Vec::new(),
    modal: None,
    can_back: model.history.can_go(true),
    can_forward: model.history.can_go(false),
  }
}

#[cfg(test)]
mod tests {
  use super::{
    super::{
      data::{RepoRead, StackLinks},
      tree::tests::workspace,
    },
    *,
  };
  use crate::{
    core::WorkspaceSidebarStatus,
    local_db::{Session, SessionLink},
  };

  fn data_with(workspaces: Vec<Workspace>) -> Data {
    let mut data = Data::default();
    let statuses = workspaces
      .iter()
      .map(|w| WorkspaceSidebarStatus {
        current: w.clone(),
        has_conflicts: w.id == 2,
        last_activity_at: None,
      })
      .collect();
    data.apply(
      "/repo",
      RepoRead {
        workspaces: Some(workspaces),
        statuses: Some(statuses),
        has_changes: Some(HashMap::from([(1, true)])),
        ..RepoRead::default()
      },
    );
    data
  }

  #[test]
  fn indicator_matches_react() {
    assert_eq!(status_indicator(false, false, false), None);
    let red = status_indicator(true, true, true).unwrap();
    assert_eq!((red.color, red.spin), (StatusColor::Red, true));
    let yellow = status_indicator(false, true, false).unwrap();
    assert_eq!((yellow.color, yellow.spin), (StatusColor::Yellow, false));
    let neutral = status_indicator(false, false, true).unwrap();
    assert_eq!((neutral.color, neutral.spin), (StatusColor::Neutral, true));
  }

  #[test]
  fn review_pip_shows_an_open_prs_review_decision() {
    let pr = |state: &str, draft: bool, decision: Option<&str>| PrInfo {
      number: 1,
      title: String::new(),
      state: state.into(),
      url: String::new(),
      head_ref_name: "feat/a".into(),
      base_ref_name: "main".into(),
      merge_state_status: None,
      is_draft: draft,
      body: String::new(),
      review_decision: decision.map(Into::into),
    };
    assert_eq!(
      review_pip(&pr("OPEN", false, Some("APPROVED"))),
      Some(ReviewPip::Approved)
    );
    assert_eq!(
      review_pip(&pr("OPEN", false, Some("CHANGES_REQUESTED"))),
      Some(ReviewPip::ChangesRequested)
    );
    assert_eq!(
      review_pip(&pr("OPEN", false, Some("REVIEW_REQUIRED"))),
      None
    );
    assert_eq!(review_pip(&pr("OPEN", false, None)), None);
    assert_eq!(review_pip(&pr("OPEN", true, Some("APPROVED"))), None);
    assert_eq!(review_pip(&pr("MERGED", false, Some("APPROVED"))), None);
    assert_eq!(
      review_pip(&pr("CLOSED", false, Some("CHANGES_REQUESTED"))),
      None
    );
  }

  #[test]
  fn labels_repositories_that_share_a_name_with_their_parent() {
    let labels = display_labels(&["/a/app".into(), "/b/app".into(), "/c/lib".into()]);
    assert_eq!(labels["/a/app"], "a/app");
    assert_eq!(labels["/b/app"], "b/app");
    assert_eq!(labels["/c/lib"], "lib");
  }

  #[test]
  fn labels_github_repositories_owner_slash_name() {
    let mut data = data_with(vec![workspace(1, "login", Some("main"))]);
    data.set_supporting(vec![crate::core::supporting_repos::SupportingRepo {
      path: "/src/lib".into(),
      exists: true,
    }]);
    data.apply(
      "/repo",
      RepoRead {
        remote: Some(Some(crate::github::GitRemoteInfo {
          owner: "tznc".into(),
          repo: "my-repo".into(),
          full_name: "tznc/my-repo".into(),
        })),
        ..RepoRead::default()
      },
    );
    let model = Model::new(Some("/repo".into()));
    let snapshot = snapshot(&model, &data).unwrap();
    assert_eq!(snapshot.repos[0].label.as_deref(), Some("tznc/my-repo"));
    // Without a GitHub origin, the folder name.
    assert_eq!(snapshot.repos[1].label.as_deref(), Some("lib"));
  }

  #[test]
  fn an_archived_merged_base_stays_atop_its_stack_in_archived_mode() {
    let mut data = data_with(vec![
      workspace(1, "login", Some("main")),
      workspace(3, "fix", Some("main")),
    ]);
    let mut base = workspace(2, "auth", Some("main"));
    base.archived = true;
    data.apply(
      "/repo",
      RepoRead {
        stack: Some(StackLinks {
          parents: HashMap::from([(3, "auth".to_string())]),
          archived: vec![base],
        }),
        ..RepoRead::default()
      },
    );
    let model = Model::new(Some("/repo".into()));
    let rows = &snapshot(&model, &data).unwrap().repos[0].workspaces;
    let shape: Vec<_> = rows.iter().map(|r| (r.id, r.depth, r.archived)).collect();
    assert_eq!(shape, [(2, 0, true), (3, 1, false), (1, 0, false)]);
    // Archived rows are not part of selection ranges.
    let visible: Vec<i64> = visible(&data, "/repo").iter().map(|w| w.id).collect();
    assert_eq!(visible, [3, 1]);
  }

  #[test]
  fn builds_rows_with_selection_and_status() {
    let data = data_with(vec![
      workspace(1, "login", Some("main")),
      workspace(2, "fix", Some("login")),
    ]);
    let mut model = Model::new(Some("/repo".into()));
    model.selected = Some(2);
    model.terminals = vec![TerminalSummary {
      id: None,
      name: None,
      agent: true,
      branch: Some("login".into()),
      repo_path: Some("/repo".into()),
      streaming: true,
    }];
    let snapshot = snapshot(&model, &data).unwrap();
    assert_eq!(snapshot.repo_name, "repo");
    assert_eq!(snapshot.width, 280.);
    let repo = &snapshot.repos[0];
    assert!(repo.active && !repo.home_selected && !repo.loading);
    assert_eq!(
      repo.label.as_deref(),
      Some("repo"),
      "one repository is grouped under its label too"
    );
    assert_eq!(snapshot.project_home, Some(false));
    let rows: Vec<_> = repo
      .workspaces
      .iter()
      .map(|r| (r.id, r.depth, r.selected))
      .collect();
    assert_eq!(rows, [(1, 0, false), (2, 1, true)]);
    let login = repo.workspaces[0].status.as_ref().unwrap();
    assert_eq!((login.color, login.spin), (StatusColor::Yellow, true));
    let fix = repo.workspaces[1].status.as_ref().unwrap();
    assert_eq!(fix.color, StatusColor::Red);
    assert_eq!(snapshot.bulk_archive, None);
  }

  fn agent(id: &str, repo: &str, streaming: bool) -> TerminalSummary {
    TerminalSummary {
      id: Some(id.into()),
      name: None,
      agent: true,
      branch: None,
      repo_path: Some(repo.into()),
      streaming,
    }
  }

  fn link(repo: &str, workspace_id: Option<i64>) -> SessionLink {
    SessionLink::place(repo, workspace_id)
  }

  /// A session started in workspace 2.
  fn session(id: i64, name: &str, links: Vec<SessionLink>) -> Session {
    Session {
      id,
      workspace_id: Some(2),
      name: name.into(),
      created_at: String::new(),
      last_accessed: String::new(),
      model: None,
      link_url: None,
      links,
    }
  }

  #[test]
  fn lists_open_sessions_with_what_they_link_to() {
    let mut data = data_with(vec![
      workspace(1, "login", Some("main")),
      workspace(2, "fix", Some("login")),
      workspace(3, "other", Some("main")),
    ]);
    data.set_supporting(vec![crate::core::supporting_repos::SupportingRepo {
      path: "/src/lib".into(),
      exists: true,
    }]);
    let issue = SessionLink::LinearIssue {
      key: "ENG-12".into(),
    };
    data.apply(
      "/repo",
      RepoRead {
        sessions: Some(vec![
          session(4, "Closed", vec![]),
          session(
            5,
            "Claude",
            vec![
              link("/repo", Some(1)),
              issue.clone(),
              link("/src/lib", None),
            ],
          ),
        ]),
        ..RepoRead::default()
      },
    );
    let mut model = Model::new(Some("/repo".into()));
    model.active_session = Some(5);
    let mut shell = agent("agent-4", "/repo", false);
    shell.agent = false;
    model.terminals = vec![shell, agent("agent-5", "/repo", true)];

    let sessions = snapshot(&model, &data).unwrap().sessions;
    assert_eq!(sessions.len(), 1, "a session with no terminal is not open");
    let session = &sessions[0];
    assert_eq!((session.id, session.name.as_str()), (5, "Claude"));
    assert!(session.selected && session.streaming && !session.collapsed);
    assert_eq!(session.web_links, [issue]);
    let groups: Vec<_> = session
      .groups
      .iter()
      .map(|g| {
        let rows: Vec<_> = g.workspaces.iter().map(|r| (r.id, r.depth)).collect();
        (g.label.as_deref(), g.home_ref.is_some(), rows)
      })
      .collect();
    assert_eq!(
      groups,
      [
        (Some("repo"), false, vec![(1, 0), (2, 1)]),
        (Some("lib"), true, vec![]),
      ]
    );
  }

  /// The workspaces listed with session 5 open on 2 and `links`, over the
  /// stack 1 ─ 2 and a lone 3.
  fn listed_with(links: Vec<SessionLink>, collapsed: bool) -> Vec<i64> {
    let mut data = data_with(vec![
      workspace(1, "login", Some("main")),
      workspace(2, "fix", Some("login")),
      workspace(3, "other", Some("main")),
    ]);
    data.apply(
      "/repo",
      RepoRead {
        sessions: Some(vec![session(5, "Claude", links)]),
        ..RepoRead::default()
      },
    );
    let mut model = Model::new(Some("/repo".into()));
    model.terminals = vec![agent("agent-5", "/repo", false)];
    if collapsed {
      model.collapsed_sessions.insert(5);
    }
    listed(&model, &data, "/repo")
  }

  #[test]
  fn a_stack_leaves_the_workspaces_once_sessions_show_all_of_it() {
    // Part of a stack keeps the whole stack listed.
    assert_eq!(listed_with(vec![], false), [3, 1, 2]);
    assert_eq!(listed_with(vec![link("/repo", Some(1))], false), [3]);
    assert_eq!(listed_with(vec![link("/repo", Some(3))], false), [1, 2]);
    // A folded session shows none of its workspaces.
    assert_eq!(listed_with(vec![link("/repo", Some(1))], true), [3, 1, 2]);
  }

  #[test]
  fn an_archived_base_does_not_keep_a_shown_stack_listed() {
    let mut data = data_with(vec![workspace(2, "fix", Some("main"))]);
    let mut base = workspace(1, "auth", Some("main"));
    base.archived = true;
    data.apply(
      "/repo",
      RepoRead {
        sessions: Some(vec![session(5, "Claude", vec![])]),
        stack: Some(StackLinks {
          parents: HashMap::from([(2, "auth".to_string())]),
          archived: vec![base],
        }),
        ..RepoRead::default()
      },
    );
    let mut model = Model::new(Some("/repo".into()));
    assert_eq!(listed(&model, &data, "/repo"), [1, 2]);
    model.terminals = vec![agent("agent-5", "/repo", false)];
    assert!(listed(&model, &data, "/repo").is_empty());
  }

  #[test]
  fn other_pages_deselect_the_workspace_but_keep_the_multi_selection() {
    let data = data_with(vec![workspace(1, "a", None), workspace(3, "b", None)]);
    let mut model = Model::new(Some("/repo".into()));
    model.selected = Some(1);
    model.multi.insert(3);
    model.open_settings();
    let snapshot = snapshot(&model, &data).unwrap();
    assert!(snapshot.settings_open);
    let selected: Vec<_> = snapshot.repos[0]
      .workspaces
      .iter()
      .filter(|r| r.selected)
      .map(|r| r.id)
      .collect();
    assert_eq!(selected, [3]);
    assert_eq!(snapshot.bulk_archive, Some(1));
  }

  #[test]
  fn names_a_row_by_its_title_and_falls_back_to_the_branch() {
    let mut ws = workspace(1, "zn/blissful-shannon", None);
    assert_eq!(row_name(&ws), None, "no title shows the branch");
    ws.title = "  ".into();
    assert_eq!(row_name(&ws), None, "a blank title shows the branch");
    ws.title = "zn/blissful-shannon".into();
    assert_eq!(
      row_name(&ws),
      None,
      "a title that repeats the branch adds nothing"
    );
    ws.title = " feat(spool): fail readiness ".into();
    assert_eq!(
      row_name(&ws).as_deref(),
      Some("feat(spool): fail readiness")
    );
    ws.title = String::new();
    ws.metadata = Some(r#"{"title":"From the PR"}"#.into());
    assert_eq!(
      row_name(&ws).as_deref(),
      Some("From the PR"),
      "the metadata's title"
    );
  }

  #[test]
  fn rows_carry_the_workspace_title() {
    let mut titled = workspace(1, "login", None);
    titled.title = "Add login".into();
    let data = data_with(vec![titled, workspace(3, "fix", None)]);
    let snapshot = snapshot(&Model::new(Some("/repo".into())), &data).unwrap();
    let rows: Vec<_> = snapshot.repos[0]
      .workspaces
      .iter()
      .map(|r| (r.title.as_str(), r.name.as_deref()))
      .collect();
    assert_eq!(rows, [("fix", None), ("login", Some("Add login"))]);
  }

  #[test]
  fn waits_for_the_first_read() {
    let model = Model::new(Some("/repo".into()));
    let snapshot = snapshot(&model, &Data::default()).unwrap();
    assert!(snapshot.repos[0].loading);
    assert!(super::snapshot(&Model::new(None), &Data::default()).is_none());
  }
}
