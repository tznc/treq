//! The open pull request's title and description, edited in place with the
//! Code tab's editors. With a workspace on the PR's branch, Save writes the
//! workspace and sends it to the PR, as the Code tab does, and "Save as
//! local draft" keeps it there; without one, Save edits the PR on GitHub.

use tauri_plugin_gpui::gpui::{prelude::*, Context, Entity, Subscription};

use super::super::github_data::{PrChange, PrText};
use super::super::text_editor::{TextEditor, TextEditorEvent, TextKind, TextLabels};
use super::GithubView;
use crate::github::GhPullRequest;
use crate::gpui_shell::native::{NativeEvent, Toast};

/// One pull request's title and description editors.
pub(in crate::gpui_shell::screen) struct PrTextEditors {
  number: u64,
  pub title: Entity<TextEditor>,
  pub body: Entity<TextEditor>,
  _subscriptions: [Subscription; 2],
}

impl GithubView {
  /// `pr`'s editors, made the first time it shows, and kept up with what
  /// was read unless open.
  pub(super) fn pr_text_editors(
    &mut self,
    pr: &GhPullRequest,
    cx: &mut Context<Self>,
  ) -> (Entity<TextEditor>, Entity<TextEditor>) {
    let (dark, offers_draft) = (self.dark, self.pr_workspace().is_some());
    let (title, body) = (pr.title.clone(), pr.body.clone().unwrap_or_default());
    if let Some(editors) = self.pr_text.as_ref().filter(|e| e.number == pr.number) {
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
    let make = |key: &str, kind, labels, text, cx: &mut Context<Self>| {
      let popups = self.popups.clone();
      let key = key.to_string();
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
      "github-pr-title",
      TextKind::Title,
      TextLabels {
        input: "Pull request title".into(),
        edit: "Edit title".into(),
        tooltip: Some("Edit title".into()),
        cancel: Some("Cancel title edit".into()),
        save: Some("Save title".into()),
      },
      title,
      cx,
    );
    let body_editor = make(
      "github-pr-description",
      TextKind::Description,
      TextLabels {
        input: "Pull request description".into(),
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
          view.save_pr_text(editor, field(text.clone()), *local, cx);
        }
      }
    };
    let subscriptions = [
      cx.subscribe(&title_editor, on_save(PrText::Title)),
      cx.subscribe(&body_editor, on_save(PrText::Body)),
    ];
    self.pr_text = Some(PrTextEditors {
      number: pr.number,
      title: title_editor.clone(),
      body: body_editor.clone(),
      _subscriptions: subscriptions,
    });
    (title_editor, body_editor)
  }

  fn save_pr_text(
    &mut self,
    editor: Entity<TextEditor>,
    text: PrText,
    local: bool,
    cx: &mut Context<Self>,
  ) {
    let (Some(key), Some(pr)) = (self.detail.key.clone(), self.detail.pr.as_ref()) else {
      return;
    };
    let head = pr.head_ref_name.clone();
    let repo_path = self.route.repo_path.clone();
    let workspace = self.pr_workspace().map(|ws| ws.id);
    let saved = match &text {
      PrText::Title(t) | PrText::Body(t) => t.clone(),
    };
    self.run(
      cx,
      move |host| match workspace {
        Some(id) => host.save_workspace_text(&repo_path, id, &text, !local),
        None => host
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
            view.pr_status_changed(&head);
            true
          }
          Err(err) => {
            view.host.notify(
              Toast::error("Failed to update the pull request")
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
