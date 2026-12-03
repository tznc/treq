//! The open issue's or pull request's title and description, edited in
//! place with the Code tab's editors. On a PR with a workspace on its
//! branch, Save writes the workspace and sends it to the PR, as the Code tab
//! does, and "Save as local draft" keeps it there; otherwise Save edits the
//! issue or PR on GitHub.

use tauri_plugin_gpui::gpui::{prelude::*, Context, Entity, Subscription};

use super::super::github_data::{IssueChange, PrChange, PrText, Tab};
use super::super::text_editor::{TextEditor, TextEditorEvent, TextKind, TextLabels};
use super::GithubView;
use crate::gpui_shell::native::{NativeEvent, Toast};

/// One issue's or pull request's title and description editors.
pub(in crate::gpui_shell::screen) struct DetailTextEditors {
  key: (Tab, u64),
  pub title: Entity<TextEditor>,
  pub body: Entity<TextEditor>,
  _subscriptions: [Subscription; 2],
}

impl GithubView {
  /// The editors of the open issue or PR `number` on `tab`, made the first
  /// time it shows, and kept up with what was read unless open.
  pub(super) fn detail_text_editors(
    &mut self,
    tab: Tab,
    number: u64,
    title: String,
    body: String,
    cx: &mut Context<Self>,
  ) -> (Entity<TextEditor>, Entity<TextEditor>) {
    let dark = self.dark;
    let offers_draft = tab == Tab::Prs && self.pr_workspace().is_some();
    if let Some(editors) = self.detail_text.as_ref().filter(|e| e.key == (tab, number)) {
      for (editor, text) in [(&editors.title, title), (&editors.body, body)] {
        editor.update(cx, |editor, cx| {
          if !editor.is_editing() {
            editor.set_text(text, dark, cx);
          }
          editor.set_offers_draft(offers_draft, cx);
        });
      }
      return (editors.title.clone(), editors.body.clone());
    }
    let (prefix, noun) = match tab {
      Tab::Issues => ("github-issue", "Issue"),
      Tab::Prs => ("github-pr", "Pull request"),
    };
    let make = |key: String, kind, labels, text, cx: &mut Context<Self>| {
      let popups = self.popups.clone();
      cx.new(|cx| {
        let mut editor = TextEditor::new(key, kind, labels, text, dark, popups, cx);
        if kind == TextKind::Title {
          editor = editor.heading();
        }
        editor.set_offers_draft(offers_draft, cx);
        editor
      })
    };
    let title_editor = make(
      format!("{prefix}-title"),
      TextKind::Title,
      TextLabels {
        input: format!("{noun} title").into(),
        edit: "Edit title".into(),
        tooltip: Some("Edit title".into()),
        cancel: Some("Cancel title edit".into()),
        save: Some("Save title".into()),
      },
      title,
      cx,
    );
    let body_editor = make(
      format!("{prefix}-description"),
      TextKind::Description,
      TextLabels {
        input: format!("{noun} description").into(),
        edit: "Edit description".into(),
        tooltip: None,
        cancel: None,
        save: None,
      },
      body,
      cx,
    );
    let on_save = |field: fn(String) -> PrText| {
      move |view: &mut Self, editor, event: &TextEditorEvent, cx: &mut Context<Self>| {
        if let TextEditorEvent::Save { text, local } = event {
          view.save_detail_text(editor, field(text.clone()), *local, cx);
        }
      }
    };
    let subscriptions = [
      cx.subscribe(&title_editor, on_save(PrText::Title)),
      cx.subscribe(&body_editor, on_save(PrText::Body)),
    ];
    self.detail_text = Some(DetailTextEditors {
      key: (tab, number),
      title: title_editor.clone(),
      body: body_editor.clone(),
      _subscriptions: subscriptions,
    });
    (title_editor, body_editor)
  }

  fn save_detail_text(
    &mut self,
    editor: Entity<TextEditor>,
    text: PrText,
    local: bool,
    cx: &mut Context<Self>,
  ) {
    let Some(key) = self.detail.key.clone() else {
      return;
    };
    let saved = match &text {
      PrText::Title(t) | PrText::Body(t) => t.clone(),
    };
    // An issue's edit sends both fields: the other one goes back as it was.
    let issue_edit = self.detail.issue.as_ref().map(|issue| {
      let (title, body) = (issue.title.clone(), issue.body.clone().unwrap_or_default());
      match text.clone() {
        PrText::Title(title) => IssueChange::Edit { title, body },
        PrText::Body(body) => IssueChange::Edit { title, body },
      }
    });
    let head = self.detail.pr.as_ref().map(|pr| pr.head_ref_name.clone());
    let repo_path = self.route.repo_path.clone();
    let workspace = self.pr_workspace().map(|ws| ws.id);
    self.run(
      cx,
      move |host| match (issue_edit, workspace) {
        (Some(edit), _) => host
          .change_issue(&key.repo, key.number, &edit)
          .map(|()| None),
        (None, Some(id)) => host.save_workspace_text(&repo_path, id, &text, !local),
        (None, None) => host
          .change_pr(&key.repo, key.number, &PrChange::Edit(text))
          .map(|()| None),
      },
      move |view, result, cx| {
        let ok = match result {
          Ok(pr_error) => {
            if workspace.is_some() {
              view.host.notify(NativeEvent::WorkspaceChanged {
                repo_path: view.route.repo_path.clone(),
              });
            }
            if let Some(err) = pr_error {
              view.host.notify(
                Toast::error("Saved as a local draft")
                  .description(format!("The pull request wasn't updated: {err}"))
                  .into(),
              );
            }
            view.load_detail(cx);
            view.reload_list(false, cx);
            if let Some(head) = &head {
              view.pr_status_changed(head);
            }
            true
          }
          Err(err) => {
            let what = if head.is_some() {
              "pull request"
            } else {
              "issue"
            };
            view.host.notify(
              Toast::error(format!("Failed to update the {what}"))
                .description(err)
                .into(),
            );
            false
          }
        };
        editor.update(cx, |editor, cx| editor.saved(ok.then_some(saved), cx));
      },
    );
  }
}
