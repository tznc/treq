//! The pull request's GitHub review threads and the review agent's local
//! comments, drawn in the Changes tab's diff (`GithubCommentCard`,
//! `GithubThreadsInlineList`, `AgentReviewCommentCard`).

use crate::gpui_shell::native::Toast;
use crate::gpui_shell::ui::radius;
use crate::gpui_shell::ui::zpx;
use gpui_kit::base::ObservedElement;
use gpui_kit::base::TestSupportExt as _;
use std::time::Duration;
use treq_ui::SelectorExt as _;

use gpui::{AnyElement, StrikethroughStyle, StyledText, Task};

use crate::gpui_shell::screen::changes_threads::quoted_text;

use super::*;

/// Comment cards cap their width so lines stay readable on wide screens.
pub(super) const CARD_MAX_W: f32 = 820.;
use crate::{
  github::{GhReviewComment, GhReviewThread},
  gpui_shell::screen::{
    changes_review::{
      carry_lines, count_label, number_and_side, LineComment, Pending, Quote, Side,
    },
    changes_threads::{
      agent_carry, by_line, comment_date, github_suggestion, github_suggestion_original,
      line_label, original_text, place_agent, place_threads, preview, suggestion_diff,
      suggestion_span, AgentCarry, AgentPlaced, LineKey, Placed, RowKind,
    },
    commits_data::LineRef,
    reactions::{self, Reacts},
  },
  local_db::AgentReviewComment,
};

/// How often the agent's comments are read again (`refreshMs`).
const AGENT_POLL: Duration = Duration::from_secs(10);
/// The GitHub threads are read every this many agent polls (2 minutes).
const GITHUB_EVERY: u32 = 12;

#[derive(Default)]
pub(in crate::gpui_shell::screen) struct Threads {
  github: Vec<GhReviewThread>,
  /// Threads folded; a thread folds when it is first read resolved.
  collapsed: HashSet<String>,
  /// Threads resolved when last read.
  resolved: HashSet<String>,
  pub(in crate::gpui_shell::screen) agent: Vec<AgentReviewComment>,
  /// Resolved sent comments unfolded.
  expanded: HashSet<String>,
  /// Agent comments with an action running.
  busy: HashSet<String>,
  placed: Placed,
  agent_placed: AgentPlaced,
  /// Agent comments are being carried to their files' versions.
  carrying: bool,
  /// Bumped when `github` or `agent` reads back changed.
  pub(in crate::gpui_shell::screen) revision: u64,
  /// The rows' and the threads' revisions `placed` was derived from.
  placed_for: Option<(u64, u64)>,
  poll: Option<Task<()>>,
  /// The review comment whose reaction picker is open.
  reaction_picker: Option<String>,
  /// The text selected when the pointer was last let go: a press clears
  /// the selection before Quote's click reads it.
  pub(super) selected: String,
}

impl ChangesView {
  /// Reads the threads and agent comments now and on a timer.
  pub(super) fn watch_threads(&mut self, cx: &mut Context<Self>) {
    self.threads = Threads::default();
    self.poll_threads(cx);
  }

  /// Reads the threads and agent comments now and on a timer, keeping
  /// what was read.
  pub(super) fn poll_threads(&mut self, cx: &mut Context<Self>) {
    if self.parent.workspace.is_none() {
      return;
    }
    self.threads.poll = Some(cx.spawn(async move |this, cx| {
      let mut tick = 0u32;
      loop {
        let github = tick.is_multiple_of(GITHUB_EVERY);
        if this
          .update(cx, |view, cx| view.read_threads(github, cx))
          .is_err()
        {
          return;
        }
        cx.background_executor().timer(AGENT_POLL).await;
        tick = tick.wrapping_add(1);
      }
    }));
  }

  pub(super) fn stop_threads(&mut self) {
    self.threads.poll = None;
  }

  /// The pointer let go: ends a drag over the diff, and keeps what is
  /// selected for Quote.
  pub(super) fn end_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.end_drag(cx);
    self.threads.selected = gpui_kit::base::TextSelection::selected_text(window, cx);
    // Selected text without a copy of its own (a local comment's) copies
    // through the diff's keys.
    if !self.threads.selected.trim().is_empty() {
      window.focus(&self.focus, cx);
    }
  }

  fn read_threads(&mut self, github: bool, cx: &mut Context<Self>) {
    self.read_agent(cx);
    if !github {
      return;
    }
    let branch = self
      .parent
      .workspace
      .as_ref()
      .map(|w| w.branch_name.clone())
      .unwrap_or_default();
    // Each poll redraws only when it read something new.
    self.run_changed(
      move |host, parent| host.review_threads(&parent.repo_path, &branch),
      |view, result, _| match result {
        Ok(threads) if threads == view.threads.github => false,
        Ok(threads) => {
          view.set_github_threads(threads);
          true
        }
        Err(err) => {
          log::warn!("Failed to read review threads: {err}");
          false
        }
      },
      cx,
    );
  }

  pub(super) fn set_github_threads(&mut self, threads: Vec<GhReviewThread>) {
    let t = &mut self.threads;
    fold_resolved(&mut t.collapsed, &mut t.resolved, &threads);
    self.threads.github = threads;
    self.threads.revision += 1;
  }

  pub(super) fn read_agent(&mut self, cx: &mut Context<Self>) {
    let Some(id) = self.parent.workspace_id() else {
      return;
    };
    self.run_changed(
      move |host, parent| host.agent_comments(&parent.repo_path, id),
      |view, result, cx| match result {
        Ok(comments) if comments == view.threads.agent => false,
        Ok(comments) => {
          view.threads.agent = comments;
          view.threads.revision += 1;
          view.carry_agent(cx);
          true
        }
        Err(err) => {
          log::warn!("Failed to read agent review comments: {err}");
          false
        }
      },
      cx,
    );
  }

  /// GitHub's carry-forward for agent and sent comments, as
  /// `carry_comments` for the review's own: each kept on an older version of
  /// a file shown at another moves to its lines in it, or goes outdated.
  pub(super) fn carry_agent(&mut self, cx: &mut Context<Self>) {
    let due: Vec<(AgentReviewComment, AgentCarry)> = self
      .threads
      .agent
      .iter()
      .filter_map(|c| {
        let shown = self.shown_hunks(&c.file_path).filter(|d| !d.loading)?;
        let side = Some(if c.side.as_deref() == Some("old") {
          Side::Old
        } else {
          Side::New
        });
        let carry = agent_carry(c, &shown.hunks, self.content_id_for(&c.file_path, side)?)?;
        Some((c.clone(), carry))
      })
      .collect();
    if due.is_empty() || std::mem::replace(&mut self.threads.carrying, true) {
      return;
    }
    self.run(
      move |host, parent| {
        let repo = parent.repo_path.as_str();
        for (c, carry) in due {
          let lines = (c.start_line, c.end_line);
          let done = match carry {
            AgentCarry::Adopt(to) => host.carry_agent_comment(repo, &c.id, lines, Some(&to), false),
            AgentCarry::Outdate => host.carry_agent_comment(repo, &c.id, lines, None, true),
            AgentCarry::Read { from, to } => {
              let read = |v: &str| host.file_version(repo, parent.workspace_id(), &c.file_path, v);
              // Read where it cannot be (a remote host): its quote decides.
              let (Ok(from_text), Ok(Some(to_text))) = (read(&from), read(&to)) else {
                continue;
              };
              let at = u32::try_from(c.start_line)
                .ok()
                .zip(u32::try_from(c.end_line).ok());
              let moved = from_text
                .zip(at)
                .and_then(|(text, at)| carry_lines(&text, &to_text, at));
              match moved {
                Some((start, end)) => {
                  let lines = (i64::from(start), i64::from(end));
                  host.carry_agent_comment(repo, &c.id, lines, Some(&to), false)
                }
                None => host.carry_agent_comment(repo, &c.id, lines, Some(&from), true),
              }
            }
          };
          if let Err(err) = done {
            log::warn!("Failed to carry review comment {}: {err}", c.id);
          }
        }
      },
      |view, (), cx| {
        view.threads.carrying = false;
        view.read_agent(cx);
      },
      cx,
    );
  }

  /// Anchors the threads and comments on the diff as it is now.
  pub(super) fn place_threads(&mut self) {
    // The rows' revision follows the hunks and the snapshot.
    let key = (self.diff.revision, self.threads.revision);
    if self.threads.placed_for == Some(key) {
      return;
    }
    self.threads.placed_for = Some(key);
    // Only the files a thread or comment is on are looked at.
    let paths: HashSet<&str> = self
      .threads
      .github
      .iter()
      .map(|t| t.path.as_str())
      .chain(self.threads.agent.iter().map(|c| c.file_path.as_str()))
      .collect();
    fn on<'a>(
      files: &'a HashMap<String, FileHunks>,
      paths: &HashSet<&str>,
    ) -> HashMap<String, &'a [JjDiffHunk]> {
      files
        .iter()
        .filter(|(p, _)| paths.contains(p.as_str()))
        .map(|(p, d)| (p.clone(), &d.hunks[..]))
        .collect()
    }
    let mut working = on(&self.hunks, &paths);
    // Files shown as their branch diff anchor on it alone.
    if let Some(s) = &self.snapshot {
      working.retain(|p, _| !s.shows_branch_diff(p));
    }
    let committed = self
      .snapshot
      .as_ref()
      .map(|s| on(&s.committed_hunks, &paths))
      .unwrap_or_default();
    self.threads.placed = place_threads(&self.threads.github, &[&working, &committed]);
    // The working copy's file versions, which carried agent comments name.
    let ids: HashMap<String, String> = working
      .keys()
      .filter_map(|p| Some((p.clone(), self.hunks.get(p)?.content_id.clone()?)))
      .collect();
    self.threads.agent_placed = place_agent(&self.threads.agent, &[&working, &committed], &ids);
  }

  /// Resolve, Delete or Apply, then a fresh read.
  fn agent_action(&mut self, id: &str, action: AgentAction, cx: &mut Context<Self>) {
    if !self.threads.busy.insert(id.to_string()) {
      return;
    }
    let comment = id.to_string();
    self.run(
      move |host, parent| match action {
        AgentAction::Resolve => host.resolve_agent_comment(&parent.repo_path, &comment),
        AgentAction::Delete => host.delete_agent_comment(&parent.repo_path, &comment),
        AgentAction::Apply => host.apply_agent_suggestion(&parent.repo_path, &comment),
      },
      {
        let id = id.to_string();
        move |view, result, cx| {
          view.threads.busy.remove(&id);
          match result {
            Ok(()) => {
              if action == AgentAction::Apply {
                view.load(cx);
              }
            }
            Err(err) => super::tell(
              view.host.as_ref(),
              Toast::error("Review comment action failed")
                .description(err)
                .into(),
            ),
          }
          view.read_agent(cx);
        }
      },
      cx,
    );
    cx.notify();
  }

  /// `onSendAgentReviewCommentToAgent`: React starts the agent.
  fn send_agent_comment(&self, comment: &AgentReviewComment, cx: &mut App) {
    self.field(
      "changes.agentComment",
      serde_json::to_value(comment).unwrap_or_default(),
      cx,
    );
  }

  /// Marks a GitHub thread resolved and folds it; undone if GitHub refuses.
  fn resolve_thread(&mut self, id: &str, cx: &mut Context<Self>) {
    if !self.set_thread_resolved(id, true) || !self.threads.busy.insert(id.to_string()) {
      return;
    }
    self.threads.collapsed.insert(id.to_string());
    cx.notify();
    let id = id.to_string();
    self.run(
      {
        let id = id.clone();
        move |host, _| host.resolve_thread(&id)
      },
      move |view, result, cx| {
        view.threads.busy.remove(&id);
        if let Err(err) = result {
          view.set_thread_resolved(&id, false);
          view.threads.collapsed.remove(&id);
          super::tell(
            view.host.as_ref(),
            Toast::error("Failed to resolve thread")
              .description(err)
              .into(),
          );
        }
        cx.notify();
      },
      cx,
    );
  }

  /// Apply and Apply & commit, beside a suggestion's reactions. Committing
  /// is off while the file has other uncommitted edits, so the commit holds
  /// only the suggestion.
  fn suggestion_actions(
    &self,
    thread: &GhReviewThread,
    comment: &GhReviewComment,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<Div> {
    if thread.is_resolved {
      return None;
    }
    github_suggestion(thread, comment)?;
    let busy = self.threads.busy.contains(&thread.id);
    let dirty = self.hunks.contains_key(&thread.path);
    let button = |action: &str, label: &'static str, commit: bool, disabled: bool| {
      let (t, c) = (thread.id.clone(), comment.id.clone());
      Button::new(SharedString::from(format!("gh-{action}-{}", comment.id)), p)
        .variant(if commit {
          Variant::Outline
        } else {
          Variant::Default
        })
        .size(Size::Xs)
        .gap_1p5()
        .disabled(busy || disabled)
        .icon(
          if commit {
            theme::ICON_CHECK
          } else {
            theme::ICON_WAND
          },
          12.,
        )
        .label(label)
        .on_click(cx.listener(move |view, _, _, cx| view.apply_github(&t, &c, commit, cx)))
    };
    Some(
      div()
        .ml_auto()
        .flex()
        .items_center()
        .gap_2()
        .child(button("commit", "Apply & commit", true, dirty))
        .child(button("apply", "Apply", false, false)),
    )
  }

  /// Writes a GitHub suggestion into the checkout, commits that file alone
  /// when asked (crediting the reviewer), then resolves the thread.
  fn apply_github(
    &mut self,
    thread_id: &str,
    comment_id: &str,
    commit: bool,
    cx: &mut Context<Self>,
  ) {
    let Some(thread) = self
      .threads
      .github
      .iter()
      .find(|t| t.id == thread_id)
      .cloned()
    else {
      return;
    };
    let Some(comment) = thread.comments.iter().find(|c| c.id == comment_id).cloned() else {
      return;
    };
    let Some(s) = github_suggestion(&thread, &comment) else {
      return;
    };
    if commit && self.hunks.contains_key(&thread.path) {
      return;
    }
    if !self.threads.busy.insert(thread.id.clone()) {
      return;
    }
    cx.notify();
    let workspace = self.parent.working_directory();
    let id = thread.id.clone();
    self.run(
      move |host, _| {
        host.apply_suggestion(&workspace, &thread.path, s.lines, &s.original, &s.suggested)?;
        if commit {
          let message = crate::core::github_cli::suggestion_commit_message(
            &comment.author.login,
            comment.author_id,
          );
          host.split(&workspace, &message, vec![thread.path.clone()])?;
        }
        host.resolve_thread(&thread.id)
      },
      move |view, result, cx| {
        view.threads.busy.remove(&id);
        match result {
          Ok(()) => {
            view.set_thread_resolved(&id, true);
            view.threads.collapsed.insert(id.clone());
            super::tell(
              view.host.as_ref(),
              Toast::success(if commit {
                "Suggestion committed"
              } else {
                "Suggestion applied"
              })
              .into(),
            );
            view.load(cx);
          }
          Err(err) => super::tell(
            view.host.as_ref(),
            Toast::error("Could not apply suggestion")
              .description(err)
              .into(),
          ),
        }
        cx.notify();
      },
      cx,
    );
  }

  /// Sets a thread's resolved flag; false when it is unknown or already so.
  fn set_thread_resolved(&mut self, id: &str, resolved: bool) -> bool {
    let Some(t) = self.threads.github.iter_mut().find(|t| t.id == id) else {
      return false;
    };
    if t.is_resolved == resolved {
      return false;
    }
    t.is_resolved = resolved;
    self.threads.revision += 1;
    true
  }

  fn toggle_sent(&mut self, id: &str, cx: &mut Context<Self>) {
    if !self.threads.expanded.remove(id) {
      self.threads.expanded.insert(id.to_string());
    }
    cx.notify();
  }

  fn toggle_thread(&mut self, id: &str, cx: &mut Context<Self>) {
    if !self.threads.collapsed.remove(id) {
      self.threads.collapsed.insert(id.to_string());
    }
    cx.notify();
  }

  /// A thread's quote seeds a comment on its line (`buildQuotedPendingComment`).
  fn quote(
    &mut self,
    comment: &GhReviewComment,
    path: &str,
    hunk: Option<(String, LineRef)>,
    line: u32,
    side: Side,
    cx: &mut Context<Self>,
  ) {
    let (hunk_id, at) = match hunk {
      Some((id, at)) => (id, Some(at)),
      None => (String::new(), None),
    };
    self.open_draft(
      Pending {
        file_path: path.into(),
        hunk_id,
        at,
        start_line: line,
        end_line: line,
        line_content: vec![quoted_text(&comment.body, &self.threads.selected)],
        side,
        quote: Some(Quote {
          author: comment.author.login.clone(),
          avatar_url: comment.author.avatar_url.clone(),
          url: comment.url.clone(),
        }),
      },
      cx,
    );
  }

  /// Whether a saved local review comment quotes the GitHub comment at `url`.
  fn quoted_in_review(&self, url: &str) -> bool {
    self
      .review
      .comments
      .iter()
      .any(|c| c.github_comment_url.as_deref() == Some(url))
  }

  /// Whether `c` quotes a comment of one of the threads on `key`'s line.
  pub(super) fn quotes_a_thread(&self, c: &LineComment, key: &LineKey) -> bool {
    (self.threads.placed.by_line.get(key).into_iter().flatten())
      .filter_map(|&i| self.threads.github.get(i))
      .any(|t| quotes(c, t))
  }

  /// The saved quotes of `thread` among `comments`, drawn as its replies.
  fn quote_cards(
    &self,
    thread: &GhReviewThread,
    comments: &[&LineComment],
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    comments
      .iter()
      .filter(|c| quotes(c, thread))
      .map(|c| {
        // Sans like the line's own comment list; the thread list sits in the mono diff.
        div()
          .font_family(theme::SANS_FONT)
          .child(self.comment_card(&c.id, &c.text, "inline-comment-card", p, cx))
          .into_any_element()
      })
      .collect()
  }

  /// The thread on `key`'s line, or above `path` when `key` is `None`,
  /// whose comment the open comment box quotes.
  pub(super) fn quoted_thread(&self, path: &str, key: Option<&LineKey>) -> Option<&str> {
    let url = &self.review.draft.as_ref()?.quote.as_ref()?.url;
    let placed = &self.threads.placed;
    let on = match key {
      Some(key) => placed.by_line.get(key)?,
      None => placed.unplaced.get(path)?,
    };
    on.iter()
      .filter_map(|&i| self.threads.github.get(i))
      .find(|t| t.comments.iter().any(|c| &c.url == url))
      .map(|t| t.id.as_str())
  }

  // Drawing.

  /// How many review threads and PR drafts each file has.
  pub(in crate::gpui_shell::screen) fn comment_counts(&self) -> HashMap<String, usize> {
    let drafts = self
      .pr_mode()
      .map(|pr| pr.drafts.iter().map(|d| d.row.file_path.as_str()));
    let mut counts = HashMap::new();
    for path in
      (self.threads.github.iter().map(|t| t.path.as_str())).chain(drafts.into_iter().flatten())
    {
      *counts.entry(path.to_string()).or_default() += 1;
    }
    counts
  }

  /// What a diff line carries from others: agent comments, then threads.
  /// `ReviewActionBar`'s count of the open local agent comments.
  pub(super) fn agent_count(&self, p: &Palette) -> Option<impl IntoElement> {
    let open = self
      .threads
      .agent
      .iter()
      .filter(|c| c.status != "resolved")
      .count();
    (open > 0).then(|| {
      // Short label (count). ast-grep-ignore: gpui-text-xs-short-label-only
      ui::text(div(), TextSize::Xs)
        .selector("agent-review-comment-count")
        .role(gpui::Role::Label)
        .aria_label(count_label(open, "local review comment"))
        .text_color(Tone::GitMerged.color(p))
        .child(count_label(open, "local review comment"))
        .test_support()
    })
  }

  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  pub(super) fn line_threads(
    &self,
    path: &str,
    hunks: &[JjDiffHunk],
    h: usize,
    l: usize,
    numbers: (Option<u32>, Option<u32>),
    quotes: &[&LineComment],
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    let hunk = &hunks[h];
    let (number, side) = number_and_side(numbers, l);
    let mut out = Vec::new();
    if let Some(comments) = self
      .threads
      .agent_placed
      .by_line
      .get(&(path.to_string(), number, side))
    {
      let mut list = div()
        .selector("agent-review-inline-list")
        .border_y_1()
        .border_color(violet(p, 0.3))
        .bg(violet(p, 0.03))
        .px_4()
        .py_2()
        .flex()
        .flex_col()
        .gap_2()
        .font_family(theme::SANS_FONT);
      for c in comments.iter().filter_map(|&i| self.threads.agent.get(i)) {
        list = list.child(self.agent_card(c, original_text(c, hunk), None, p, cx));
      }
      out.push(list.into_any_element());
    }
    let key = (path.to_string(), hunk.id.clone(), number, side);
    let here = self
      .review
      .draft
      .as_ref()
      .is_some_and(|d| d.file_path == path && d.at == Some((h, l)) && d.hunk_id == hunk.id);
    let quoted = self.quoted_thread(path, Some(&key)).filter(|_| here);
    if let Some(threads) = self.threads.placed.by_line.get(&key) {
      let mut list = div()
        .border_y_1()
        .border_color(p.border.opacity(0.4))
        .px_4()
        .py_2()
        .flex()
        .flex_col()
        .gap_2();
      for t in threads.iter().filter_map(|&i| self.threads.github.get(i)) {
        let anchor = Some((hunk.id.clone(), (h, l)));
        list = list.child(self.thread_card(t, path, anchor, number, side, p, cx));
        list = list.children(self.quote_cards(t, quotes, p, cx));
        if quoted == Some(t.id.as_str()) {
          list = list.child(self.comment_input(p, cx));
        }
      }
      out.push(list.into_any_element());
    }
    out
  }

  /// Threads whose line is not in the diff, and agent comments whose code
  /// changed, at the top of the file.
  pub(super) fn unplaced_threads(
    &self,
    path: &str,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<impl IntoElement> {
    let none = Vec::new();
    let threads = self.threads.placed.unplaced.get(path);
    let agent = self.threads.agent_placed.outdated.get(path);
    let off_diff = self.threads.agent_placed.off_diff.get(path);
    if threads.is_none() && agent.is_none() && off_diff.is_none() {
      return None;
    }
    let mut section = div()
      .selector(SharedString::from(format!(
        "github-outdated-threads-{path}"
      )))
      .role(gpui::Role::Group)
      .aria_label(format!("Outdated threads on {path}"))
      .border_b_1()
      .border_color(sky(p, 0.4))
      .bg(sky(p, 0.05))
      .px_4()
      .py_3()
      .flex()
      .flex_col()
      .gap_3();
    let drafting = self
      .review
      .draft
      .as_ref()
      .is_some_and(|d| d.file_path == path && d.hunk_id.is_empty());
    let quoted = self.quoted_thread(path, None).filter(|_| drafting);
    // Quotes saved from these threads have no hunk, so only here draws them.
    let saved: Vec<&LineComment> = (self.review.comments.iter())
      .filter(|c| c.file_path == path && c.hunk_id.is_empty())
      .collect();
    // Threads left on one line sit together under its label.
    for group in by_line(
      threads
        .unwrap_or(&none)
        .iter()
        .filter_map(|&i| self.threads.github.get(i)),
    ) {
      let first = group[0];
      let label = line_label(first).map(|label| {
        // Short label (line number). ast-grep-ignore: gpui-text-xs-short-label-only
        ui::text(div(), TextSize::Xs)
          .selector(SharedString::from(format!(
            "github-thread-line-{}",
            first.id
          )))
          .role(gpui::Role::Label)
          .aria_label(label.clone())
          .text_color(p.muted_foreground)
          .child(label)
          .test_support()
      });
      let mut line = div()
        .selector(SharedString::from(format!(
          "github-line-threads-{}",
          first.id
        )))
        .flex()
        .flex_col()
        .gap_1p5()
        .children(label);
      if let Some(n) = first.line.or(first.original_line) {
        line = line
          .role(gpui::Role::Group)
          .aria_label(format!("Threads on line {n}"));
      }
      for t in group {
        let n = t.line.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        line = line.child(self.thread_card(t, path, None, n, Side::New, p, cx));
        line = line.children(self.quote_cards(t, &saved, p, cx));
        if quoted == Some(t.id.as_str()) {
          line = line.child(self.comment_input(p, cx));
        }
      }
      section = section.child(line.test_support());
    }
    for c in agent
      .unwrap_or(&none)
      .iter()
      .filter_map(|&i| self.threads.agent.get(i))
    {
      section = section.child(self.agent_card(c, None, Some("Outdated"), p, cx));
    }
    for c in off_diff
      .unwrap_or(&none)
      .iter()
      .filter_map(|&i| self.threads.agent.get(i))
    {
      section = section.child(self.agent_card(c, None, Some("Not in diff"), p, cx));
    }
    if drafting && quoted.is_none() {
      section = section.child(self.comment_input(p, cx));
    }
    Some(section.test_support())
  }

  /// `GithubCommentCard`.
  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  fn thread_card(
    &self,
    thread: &GhReviewThread,
    path: &str,
    anchor: Option<(String, LineRef)>,
    line: u32,
    side: Side,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let collapsed = self.threads.collapsed.contains(&thread.id);
    let first = thread.comments.first();
    let id = thread.id.clone();
    let mut toggle = fold_toggle(
      format!("github-thread-{}", thread.id),
      "review thread",
      collapsed,
      Tone::Primary,
      p,
    )
    .on_click(cx.listener(move |view, _, _, cx| view.toggle_thread(&id, cx)));
    if let (true, Some(first)) = (collapsed, first) {
      toggle = toggle
        .child(avatar(&first.author.login, 20., p))
        .child(profile_link(&first.author.login, p, cx));
    }
    // Expanded threads show the badge beside the pill rather than inside it.
    let resolved = thread.is_resolved.then(|| resolved_badge(p));
    let resolved = if collapsed {
      toggle = toggle.children(resolved);
      None
    } else {
      resolved
    };
    if let (true, Some(first)) = (collapsed, first) {
      toggle = toggle.child(
        ui::text(div(), TextSize::Sm)
          .selector("github-thread-collapsed-preview")
          .role(gpui::Role::Paragraph)
          .aria_label(preview(&first.body))
          .min_w_0()
          .truncate()
          .text_color(p.muted_foreground.opacity(0.7))
          .child(preview(&first.body))
          .test_support(),
      );
    }
    let n = thread.comments.len();
    let count = format!("{n} comment{}", if n == 1 { "" } else { "s" });
    if collapsed {
      toggle = toggle.child(
        div()
          .selector("github-thread-comment-count")
          .role(gpui::Role::Label)
          .aria_label(count)
          .ml_auto()
          .flex_none()
          .flex()
          .items_center()
          .gap_1()
          .text_color(p.muted_foreground)
          // Short label (count). ast-grep-ignore: gpui-text-xs-short-label-only
          .child(ui::text(div(), TextSize::Xs).child(n.to_string()))
          .child(ui::icon(theme::ICON_MESSAGE, 12., p.muted_foreground))
          .test_support(),
      );
    } else {
      toggle = toggle.child(
        // Short label (count). ast-grep-ignore: gpui-text-xs-short-label-only
        ui::text(div(), TextSize::Xs)
          .text_color(Tone::Primary.text(p))
          .child(count),
      );
    }
    let mut card = fold_frame(collapsed, Tone::Primary, p).child(
      div()
        .flex()
        .items_center()
        .gap_2()
        .child(toggle.test_support())
        .children(resolved),
    );
    if !collapsed {
      // One card per thread; replies follow flush, split by a rule.
      let mut comments = div()
        .selector("github-thread-comments")
        .min_w_0()
        .flex()
        .flex_col()
        .bg(p.background)
        .rounded(radius::MD)
        .border_1()
        .border_color(p.border.opacity(0.6));
      let lines = suggestion_span(thread);
      for (i, comment) in thread.comments.iter().enumerate() {
        let id = comment.id.clone();
        let mut c = div()
          .selector(format!("github-comment-{id}"))
          .child(self.thread_comment(
            thread,
            comment,
            lines,
            path,
            anchor.clone(),
            line,
            side,
            p,
            cx,
          ));
        if i > 0 {
          c = c.border_t_1().border_color(p.border.opacity(0.6));
        }
        comments = comments.child(c);
      }
      let mut body = div().w_full().flex().flex_col().gap_2().child(comments);
      if !thread.is_resolved {
        let id = thread.id.clone();
        body = body.child(
          div().flex().child(
            Button::new(SharedString::from(format!("gh-resolve-{id}")), p)
              .variant(Variant::Outline)
              .size(Size::Sm)
              .gap_1p5()
              .disabled(self.threads.busy.contains(&id))
              .icon(theme::ICON_CHECK, 12.)
              .label("Resolve")
              .on_click(cx.listener(move |view, _, _, cx| view.resolve_thread(&id, cx))),
          ),
        );
      }
      card = card.child(body.children(self.thread_reply(thread, p, cx)));
    }
    card.into_any_element()
  }

  /// A GitHub comment's text, its ```` ```suggestion ```` block drawn as a
  /// diff against the line it replaces rather than as a code block.
  fn github_comment_body(
    &self,
    comment: &GhReviewComment,
    lines: usize,
    p: &Palette,
  ) -> ObservedElement<gpui::Stateful<Div>> {
    let md = |key: &str, text: &str| {
      super::super::code::markdown(
        format!("github-comment-{}{key}", comment.id),
        text,
        self.dark,
      )
    };
    let body = div()
      .selector("github-comment-body")
      .role(gpui::Role::Article)
      .aria_label(preview(&comment.body));
    let Some(s) = crate::core::review::parse_suggestion(&comment.body) else {
      return body.child(md("", &comment.body));
    };
    let original = github_suggestion_original(&comment.diff_hunk, lines);
    body
      .flex()
      .flex_col()
      .gap_2()
      .when(!s.before.is_empty(), |b| b.child(md("-before", &s.before)))
      .child(suggestion_box(original.as_deref(), &s.suggested, p))
      .when(!s.after.is_empty(), |b| b.child(md("-after", &s.after)))
  }

  /// `GithubCommentBody`: author, date and text, with a Quote button.
  #[expect(
    clippy::too_many_arguments,
    reason = "flat argument list kept to match callers"
  )]
  fn thread_comment(
    &self,
    thread: &GhReviewThread,
    comment: &GhReviewComment,
    lines: usize,
    path: &str,
    anchor: Option<(String, LineRef)>,
    line: u32,
    side: Side,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    use chrono::Datelike;
    let this_year = chrono::Local::now().year();
    let quoted = comment.clone();
    let file = path.to_string();
    div()
      .selector(SharedString::from(format!(
        "github-comment-card-{}",
        comment.id
      )))
      .role(gpui::Role::Group)
      .aria_label(format!("Comment by {}", comment.author.login))
      .min_w_0()
      .p_2p5()
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .mb_1p5()
          .child(avatar(&comment.author.login, 32., p))
          .child(profile_link(&comment.author.login, p, cx))
          .child(
            // Short label (timestamp). ast-grep-ignore: gpui-text-xs-short-label-only
            ui::text(div(), TextSize::Xs)
              .text_color(p.muted_foreground)
              .child(comment_date(&comment.created_at, this_year)),
          )
          .child(ui::icon(theme::ICON_GITHUB, 14., Tone::Primary.text(p)))
          .children(self.quoted_in_review(&comment.url).then(|| quoted_badge(p))),
      )
      .child(self.github_comment_body(comment, lines, p))
      .child(
        reactions::bar(
          &self.tips,
          self.threads.reaction_picker.as_deref(),
          &comment.id,
          &comment.reactions,
          p,
          cx,
        )
        .child(
          div().selector("github-comment-quote").child(
            self.tip(
              format!("quote-{}", comment.id),
              "Quote this comment",
              Button::new(SharedString::from(format!("quote-{}", comment.id)), p)
                .variant(Variant::Outline)
                .size(Size::Xs)
                .icon(theme::ICON_BOT, 12.)
                .label("Quote")
                .on_click(cx.listener(move |view, _, _, cx| {
                  view.quote(&quoted, &file, anchor.clone(), line, side, cx)
                })),
              cx,
            ),
          ),
        )
        .children(self.suggestion_actions(thread, comment, p, cx)),
      )
      .test_support()
  }

  /// `AgentReviewCommentCard`.
  fn agent_card(
    &self,
    comment: &AgentReviewComment,
    original: Option<String>,
    state: Option<&'static str>,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let busy = self.threads.busy.contains(&comment.id);
    let muted = p.muted_foreground;
    // A comment from a review the user sent to an agent, not the agent's.
    let sent = comment.source == crate::core::agent_review::SENT_REVIEW_SOURCE;
    let resolved = comment.status == "resolved";
    if sent && resolved && !self.threads.expanded.contains(&comment.id) {
      return self.resolved_sent_card(comment, None, p, cx);
    }
    let (tone, label) = if sent {
      (Tone::Primary, "Sent to agent")
    } else {
      (Tone::GitMerged, "Local")
    };
    let range = if comment.end_line != comment.start_line {
      format!("{}-{}", comment.start_line, comment.end_line)
    } else {
      comment.start_line.to_string()
    };
    let mut card = div()
      .selector(SharedString::from(format!(
        "agent-review-comment-card-{}",
        comment.id
      )))
      .max_w(zpx(CARD_MAX_W))
      .role(gpui::Role::Group)
      .aria_label(format!(
        "{} comment on {} line {range}",
        if sent { "Sent" } else { "Agent" },
        comment.file_path
      ))
      .rounded(radius::MD)
      .border_1()
      .border_color(violet(p, 0.4))
      .bg(violet(p, 0.05))
      .p_3()
      .flex()
      .flex_col()
      .gap_2()
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          // Resolved, the tag sits on the fold toggle's row instead.
          .when(!resolved, |row| {
            row.child(
              div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::icon(theme::ICON_BOT, 14., tone.color(p)))
                .child(
                  // Short label (tag). ast-grep-ignore: gpui-text-xs-short-label-only
                  ui::text(div(), TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tone.color(p))
                    .child(label),
                ),
            )
          })
          .child(
            ui::text(div(), TextSize::Sm)
              .text_color(muted)
              .child(format!("{}:{range}", comment.file_path)),
          )
          .children(state.map(|state| {
            // Short label (badge). ast-grep-ignore: gpui-text-xs-short-label-only
            ui::text(div(), TextSize::Xs)
              .px_1p5()
              .py_0p5()
              .rounded(radius::SM)
              .bg(Tone::Warning.tint(p))
              .text_color(Tone::Warning.text(p))
              .font_weight(FontWeight::MEDIUM)
              .child(state)
          })),
      )
      .child({
        let id = SharedString::from(format!("agent-review-comment-text-{}", comment.id));
        ui::text(div(), TextSize::Sm)
          .selector(id.clone())
          .role(gpui::Role::Paragraph)
          .aria_label(comment.comment_text.clone())
          .whitespace_normal()
          .child(gpui_kit::base::SelectableText::new(
            id,
            comment.comment_text.clone(),
          ))
      });
    if let Some(suggested) = &comment.suggested_replacement {
      card = card.child(suggestion_box(original.as_deref(), suggested, p));
    }
    let id = comment.id.clone();
    // Buttons read in the UI font, not the card's mono.
    let mut actions = div()
      .flex()
      .flex_wrap()
      .items_center()
      .gap_2()
      .font_family(theme::SANS_FONT);
    if comment.suggested_replacement.is_some() {
      let id = id.clone();
      actions = actions.child(
        Button::new(SharedString::from(format!("agent-apply-{id}")), p)
          .size(Size::Sm)
          .gap_1p5()
          .disabled(busy)
          .icon(theme::ICON_WAND, 12.)
          .label("Apply")
          .on_click(
            cx.listener(move |view, _, _, cx| view.agent_action(&id, AgentAction::Apply, cx)),
          ),
      );
    }
    let comment_sent = comment.clone();
    actions = actions
      .when(!sent, |a| {
        a.child(
          Button::new(SharedString::from(format!("agent-send-{id}")), p)
            .variant(Variant::Outline)
            .size(Size::Sm)
            .gap_1p5()
            .disabled(busy)
            .icon(theme::ICON_SEND, 12.)
            .label("Send to agent")
            .on_click(
              cx.listener(move |view, _, _, cx| view.send_agent_comment(&comment_sent, cx)),
            ),
        )
      })
      .child({
        let id = id.clone();
        Button::new(SharedString::from(format!("agent-resolve-{id}")), p)
          .variant(Variant::Outline)
          .size(Size::Sm)
          .gap_1p5()
          .disabled(busy)
          .icon(theme::ICON_CHECK, 12.)
          .label("Resolve")
          .on_click(
            cx.listener(move |view, _, _, cx| view.agent_action(&id, AgentAction::Resolve, cx)),
          )
      })
      .when(!sent, |a| {
        a.child(
          Button::new(SharedString::from(format!("agent-delete-{id}")), p)
            .variant(Variant::Ghost)
            .size(Size::Sm)
            .gap_1p5()
            .disabled(busy)
            .icon(theme::ICON_TRASH, 12.)
            .label("Delete")
            .on_click(
              cx.listener(move |view, _, _, cx| view.agent_action(&id, AgentAction::Delete, cx)),
            ),
        )
      });
    if resolved {
      // A resolved sent comment, unfolded: no actions, only its fold toggle.
      let card = card.test_support().into_any_element();
      return self.resolved_sent_card(comment, Some(card), p, cx);
    }
    card.child(actions).test_support().into_any_element()
  }

  /// A resolved sent comment, folded like a review thread: a row with its
  /// text's preview, or `card` under a separate toggle that folds it again.
  fn resolved_sent_card(
    &self,
    comment: &AgentReviewComment,
    card: Option<AnyElement>,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let collapsed = card.is_none();
    let id = comment.id.clone();
    let mut toggle = fold_toggle(
      format!("sent-review-toggle-{id}"),
      "resolved comment",
      collapsed,
      Tone::GitMerged,
      p,
    )
    .on_click(cx.listener(move |view, _, _, cx| view.toggle_sent(&id, cx)));
    toggle = if collapsed {
      toggle.child(sent_tag(p)).child(resolved_badge(p)).child(
        ui::text(div(), TextSize::Sm)
          .min_w_0()
          .truncate()
          .text_color(p.muted_foreground.opacity(0.7))
          .child(preview(&comment.comment_text)),
      )
    } else {
      toggle.child(
        // Short label (count). ast-grep-ignore: gpui-text-xs-short-label-only
        ui::text(div(), TextSize::Xs)
          .text_color(Tone::GitMerged.text(p))
          .child("1 comment"),
      )
    };
    fold_frame(collapsed, Tone::GitMerged, p)
      .child(
        div()
          .flex()
          .items_center()
          .gap_2()
          .child(toggle.test_support())
          .when(!collapsed, |row| {
            row.child(resolved_badge(p)).child(sent_tag(p))
          }),
      )
      .children(card.map(|card| div().w_full().child(card)))
      .into_any_element()
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentAction {
  Resolve,
  Delete,
  Apply,
}

/// Folds the threads resolved now that were not when last read, so a thread
/// resolved while on screen folds too, and one the user opened stays open.
fn fold_resolved(
  collapsed: &mut HashSet<String>,
  resolved: &mut HashSet<String>,
  threads: &[GhReviewThread],
) {
  for t in threads {
    if !t.is_resolved {
      resolved.remove(&t.id);
    } else if resolved.insert(t.id.clone()) {
      collapsed.insert(t.id.clone());
    }
  }
}

/// A comment card's fold toggle, named for what a click does ("Show
/// {what}", "Hide {what}"). Folded, a full-width row inside the card's
/// border; open, a `tone` pill above the card.
fn fold_toggle(
  selector: String,
  what: &str,
  collapsed: bool,
  tone: Tone,
  p: &Palette,
) -> ObservedElement<gpui::Stateful<Div>> {
  let verb = if collapsed { "Show" } else { "Hide" };
  let toggle = div()
    .selector(SharedString::from(selector))
    .role(gpui::Role::Button)
    .aria_label(format!("{verb} {what}"))
    .aria_expanded(!collapsed)
    .min_w_0()
    .flex()
    .items_center()
    .gap_2()
    .cursor_pointer()
    .hover(move |s| s.bg(p.hover()));
  if collapsed {
    toggle.w_full().px_3().py_1p5().child(ui::icon(
      theme::ICON_CHEVRON_RIGHT,
      12.,
      p.muted_foreground,
    ))
  } else {
    toggle
      .flex_none()
      .gap_1()
      .px_2()
      .py_0p5()
      .rounded(radius::SM)
      .bg(tone.color(p).opacity(0.1))
      .child(ui::icon(theme::ICON_CHEVRON_DOWN, 12., tone.text(p)))
  }
}

/// A foldable comment card's frame. Folded, a `tone`-bordered box around
/// the toggle's row; open, a column with the toggle above the card.
fn fold_frame(collapsed: bool, tone: Tone, p: &Palette) -> Div {
  let frame = div()
    .min_w_0()
    .max_w(zpx(CARD_MAX_W))
    .font_family(theme::SANS_FONT);
  if collapsed {
    frame
      .rounded(radius::MD)
      .border_1()
      .border_color(tone.color(p).opacity(0.3))
      .bg(tone.color(p).opacity(0.05))
      .overflow_hidden()
  } else {
    frame.flex().flex_col().items_start().gap_1p5()
  }
}

/// A sent comment's tag: the robot icon and "Sent to agent".
fn sent_tag(p: &Palette) -> impl IntoElement {
  let sent = Tone::Primary.color(p);
  div()
    .flex_none()
    .flex()
    .items_center()
    .gap_2()
    .child(ui::icon(theme::ICON_BOT, 14., sent))
    .child(
      // Short label (tag). ast-grep-ignore: gpui-text-xs-short-label-only
      ui::text(div(), TextSize::Xs)
        .font_weight(FontWeight::MEDIUM)
        .text_color(sent)
        .child("Sent to agent"),
    )
}

/// A resolved comment's "Resolved" badge.
/// Whether local comment `c` quotes a comment of `thread`.
fn quotes(c: &LineComment, thread: &GhReviewThread) -> bool {
  let url = c.github_comment_url.as_deref();
  url.is_some() && thread.comments.iter().any(|g| Some(g.url.as_str()) == url)
}

/// Marks a GitHub comment that a local review comment quotes.
fn quoted_badge(p: &Palette) -> impl IntoElement {
  let label = "Quoted in your review";
  // Short label (status pill). ast-grep-ignore: gpui-text-xs-short-label-only
  ui::text(div(), TextSize::Xs)
    .selector("github-comment-quoted")
    .role(gpui::Role::Label)
    .aria_label(label)
    .flex_none()
    .px_1p5()
    .py_0p5()
    .rounded(radius::SM)
    .bg(violet(p, 0.1))
    .text_color(Tone::GitMerged.text(p))
    .font_weight(FontWeight::MEDIUM)
    .child(label)
    .test_support()
}

fn resolved_badge(p: &Palette) -> impl IntoElement {
  let grey = p.muted_foreground;
  // Short label (status pill). ast-grep-ignore: gpui-text-xs-short-label-only
  ui::text(div(), TextSize::Xs)
    .flex_none()
    .flex()
    .items_center()
    .gap_1()
    .px_1p5()
    .py_0p5()
    .rounded(radius::SM)
    .bg(p.muted)
    .text_color(grey)
    .font_weight(FontWeight::MEDIUM)
    .child(ui::icon(theme::ICON_CIRCLE_CHECK, 12., grey))
    .child("Resolved")
}

fn sky(p: &Palette, alpha: f32) -> Hsla {
  Tone::Primary.color(p).opacity(alpha)
}

fn violet(p: &Palette, alpha: f32) -> Hsla {
  Tone::GitMerged.color(p).opacity(alpha)
}

/// `AuthorAvatar`'s fallback: the login's initial in a circle.
fn avatar(login: &str, size: f32, p: &Palette) -> impl IntoElement {
  // Short label (avatar initial). ast-grep-ignore: gpui-text-xs-short-label-only
  ui::text(div(), TextSize::Xs)
    .size(zpx(size))
    .flex_none()
    .rounded_full()
    .bg(p.muted)
    .flex()
    .items_center()
    .justify_center()
    .font_weight(FontWeight::MEDIUM)
    .text_color(p.muted_foreground)
    .child(
      login
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default(),
    )
}

/// `AuthorProfileLink`: "@login", opening the GitHub profile.
fn profile_link(login: &str, p: &Palette, cx: &mut Context<ChangesView>) -> impl IntoElement {
  let url = format!("https://github.com/{login}");
  // Short label (username). ast-grep-ignore: gpui-text-xs-short-label-only
  ui::text(div(), TextSize::Xs)
    .id(SharedString::from(format!("profile-{login}")))
    .role(gpui::Role::Link)
    .aria_label(format!("@{login}"))
    .flex_none()
    .font_weight(FontWeight::MEDIUM)
    .text_color(p.foreground)
    .cursor_pointer()
    .hover(|s| s.underline())
    .child(format!("@{login}"))
    .on_mouse_down(MouseButton::Right, {
      let url = url.clone();
      cx.listener(move |view, e: &gpui::MouseDownEvent, _, cx| {
        cx.stop_propagation();
        view.copy_link(url.clone(), e.position, cx);
      })
    })
    .on_click(cx.listener(move |_, _, _, cx| {
      cx.stop_propagation();
      cx.open_url(&url);
    }))
}

/// "Suggested change", as a diff against the lines it replaces.
pub(in crate::gpui_shell::screen) fn suggestion_box(
  original: Option<&str>,
  suggested: &str,
  p: &Palette,
) -> impl IntoElement {
  // Short label (section heading). ast-grep-ignore: gpui-text-xs-short-label-only
  let header = ui::text(div(), TextSize::Xs)
    .id("suggested-change")
    .role(gpui::Role::Heading)
    .aria_label("Suggested change")
    .px_2()
    .py_1()
    .text_color(p.muted_foreground)
    .bg(p.muted.opacity(0.6))
    .border_b_1()
    .border_color(p.border.opacity(0.6))
    .child("Suggested change")
    .test_support();
  let body = match suggestion_diff(original, suggested) {
    Some(rows) => {
      let mut el = ui::text(div().font_family(theme::MONO_FONT), TextSize::Code)
        .selector("agent-review-suggestion")
        .role(gpui::Role::Group)
        .aria_label("Suggestion");
      for row in rows {
        let (marker, bg, mark) = match row.kind {
          RowKind::Removed => ("-", Some(Tone::DiffRemoved.tint(p)), Tone::DiffRemoved),
          RowKind::Added => ("+", Some(Tone::DiffAdded.tint(p)), Tone::DiffAdded),
          RowKind::Unchanged => (" ", None, Tone::DiffAdded),
        };
        let mut text = String::new();
        let mut highlights = Vec::new();
        for segment in &row.segments {
          let start = text.len();
          text.push_str(&segment.text);
          if segment.changed && row.kind != RowKind::Unchanged {
            highlights.push((
              start..text.len(),
              gpui::HighlightStyle {
                background_color: Some(mark.color(p).opacity(0.3)),
                strikethrough: (row.kind == RowKind::Removed).then(|| StrikethroughStyle {
                  thickness: px(1.),
                  color: None,
                }),
                ..Default::default()
              },
            ));
          }
        }
        el = el.child(
          div()
            .flex()
            .items_start()
            .px_2()
            .py_px()
            .when_some(bg, |this, bg| this.bg(bg))
            .child(
              div()
                .w_3()
                .flex_none()
                .text_color(p.muted_foreground)
                .child(marker),
            )
            .child(
              div()
                .flex_1()
                .min_w_0()
                .child(StyledText::new(text).with_highlights(highlights)),
            ),
        );
      }
      el.test_support().into_any_element()
    }
    None => ui::text(div(), TextSize::Code)
      .selector("agent-review-suggestion")
      .role(gpui::Role::Group)
      .aria_label("Suggestion")
      .font_family(theme::MONO_FONT)
      .px_2()
      .py_1p5()
      .bg(Tone::DiffAdded.tint(p))
      .child(suggested.to_string())
      .test_support()
      .into_any_element(),
  };
  div()
    .rounded(radius::SM)
    .border_1()
    .border_color(p.border.opacity(0.6))
    .overflow_hidden()
    .child(header)
    .child(body)
}

impl ChangesView {
  /// The GitHub review comment `id`.
  fn review_comment_mut(&mut self, id: &str) -> Option<&mut GhReviewComment> {
    self
      .threads
      .github
      .iter_mut()
      .flat_map(|t| t.comments.iter_mut())
      .find(|c| c.id == id)
  }
}

impl Reacts for ChangesView {
  fn reaction_picker(&mut self) -> &mut Option<String> {
    &mut self.threads.reaction_picker
  }

  fn react(&mut self, id: &str, content: &'static str, cx: &mut Context<Self>) {
    let Some(comment) = self.review_comment_mut(id) else {
      return;
    };
    let on = reactions::toggle(&mut comment.reactions, content);
    cx.notify();
    let id = id.to_string();
    self.run(
      {
        let id = id.clone();
        move |host, _| host.react(&id, content, on)
      },
      move |view, result, _| {
        if let Err(err) = result {
          if let Some(comment) = view.review_comment_mut(&id) {
            reactions::toggle(&mut comment.reactions, content);
          }
          super::tell(
            view.host.as_ref(),
            Toast::error("Failed to react").description(err).into(),
          );
        }
      },
      cx,
    );
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn thread(id: &str, is_resolved: bool) -> GhReviewThread {
    GhReviewThread {
      id: id.into(),
      is_resolved,
      is_outdated: false,
      path: "a.rs".into(),
      line: Some(1),
      start_line: None,
      original_line: None,
      original_start_line: None,
      diff_side: "RIGHT".into(),
      comments: Vec::new(),
    }
  }

  #[test]
  fn a_thread_folds_when_it_becomes_resolved() {
    let (mut collapsed, mut resolved) = (HashSet::new(), HashSet::new());
    fold_resolved(&mut collapsed, &mut resolved, &[thread("t", false)]);
    assert!(collapsed.is_empty());
    fold_resolved(&mut collapsed, &mut resolved, &[thread("t", true)]);
    assert!(collapsed.contains("t"));
  }

  #[test]
  fn a_resolved_thread_the_user_opened_stays_open() {
    let (mut collapsed, mut resolved) = (HashSet::new(), HashSet::new());
    fold_resolved(&mut collapsed, &mut resolved, &[thread("t", true)]);
    collapsed.remove("t");
    fold_resolved(&mut collapsed, &mut resolved, &[thread("t", true)]);
    assert!(collapsed.is_empty());
  }
}
