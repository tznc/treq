//! The workspace header's title: the workspace's name in place of its
//! branch, edited in place with the pencil. On a workspace that follows its
//! pull request, Save writes the title to the PR too, unless "Save as local
//! draft" keeps it here until the next push.

use crate::gpui_shell::native::Toast;
use std::sync::Arc;

use tauri_plugin_gpui::gpui::{prelude::*, Context, Entity, Subscription, Window};

use super::code_data::CodeHost;
use super::text_editor::{TextEditor, TextEditorEvent, TextKind, TextLabels};
use crate::gpui_shell::{native::NativeEvent, popup::PopupSink};

/// One workspace's title, and its editor while open.
pub struct TitleEditor {
  host: Arc<dyn CodeHost>,
  repo_path: String,
  workspace_id: i64,
  editor: Entity<TextEditor>,
  _subscription: Subscription,
}

impl TitleEditor {
  pub fn new(
    host: Arc<dyn CodeHost>,
    repo_path: String,
    workspace_id: i64,
    title: String,
    dark: bool,
    popups: PopupSink,
    cx: &mut Context<Self>,
  ) -> Self {
    let labels = TextLabels {
      input: "Workspace title".into(),
      edit: "Edit workspace title".into(),
      tooltip: Some("Edit title".into()),
      // A comment open beside it has its own Cancel.
      cancel: Some("Cancel title edit".into()),
      save: Some("Save title".into()),
    };
    let editor = cx.new(|cx| {
      TextEditor::new(
        "workspace-title",
        TextKind::Title,
        labels,
        title,
        dark,
        popups,
        cx,
      )
    });
    let _subscription = cx.subscribe(&editor, |view, editor, event, cx| match event {
      TextEditorEvent::Opened => view.read_follows_pr(editor, cx),
      TextEditorEvent::Save { text, local } => view.save(editor, text.clone(), *local, cx),
    });
    Self {
      host,
      repo_path,
      workspace_id,
      editor,
      _subscription,
    }
  }

  pub fn workspace(&self) -> (&str, i64) {
    (&self.repo_path, self.workspace_id)
  }

  /// Shows `title` as read anew; an open editor keeps what is typed.
  pub fn set_title(&mut self, title: String, dark: bool, cx: &mut Context<Self>) {
    self
      .editor
      .update(cx, |editor, cx| editor.set_text(title, dark, cx));
  }

  /// Whether the workspace follows a pull request, read as the editor opens.
  fn read_follows_pr(&self, editor: Entity<TextEditor>, cx: &mut Context<Self>) {
    let (host, repo, id) = (self.host.clone(), self.repo_path.clone(), self.workspace_id);
    cx.spawn(async move |_, cx| {
      let follows = cx
        .background_spawn(async move { host.pr_sync(&repo, id).is_some() })
        .await;
      editor.update(cx, |editor, cx| editor.set_offers_draft(follows, cx));
    })
    .detach();
  }

  /// Saves the title; to the pull request too unless `local`.
  fn save(&self, editor: Entity<TextEditor>, text: String, local: bool, cx: &mut Context<Self>) {
    let to_pr = !local && editor.read(cx).offers_draft();
    let (host, repo, id) = (self.host.clone(), self.repo_path.clone(), self.workspace_id);
    cx.spawn(async move |this, cx| {
      let result = cx
        .background_spawn({
          let (host, repo, text) = (host.clone(), repo.clone(), text.clone());
          async move {
            host.set_title(&repo, id, &text)?;
            Ok::<_, String>(to_pr.then(|| host.push_to_pr(&repo, id).err()).flatten())
          }
        })
        .await;
      this
        .update(cx, |view, cx| {
          let saved = match result {
            Ok(pr_error) => {
              view.tell(NativeEvent::WorkspaceChanged {
                repo_path: view.repo_path.clone(),
              });
              if let Some(err) = pr_error {
                view.tell(
                  Toast::error("Saved as a local draft")
                    .description(format!("The pull request wasn't updated: {err}"))
                    .into(),
                );
              }
              Some(text)
            }
            Err(err) => {
              view.tell(Toast::error("Failed to save title").description(err).into());
              None
            }
          };
          editor.update(cx, |editor, cx| editor.saved(saved, cx));
        })
        .ok();
    })
    .detach();
  }

  fn tell(&self, event: NativeEvent) {
    super::workspace_data::WorkspaceHost::notify(self.host.as_ref(), event);
  }
}

impl Render for TitleEditor {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    self.editor.clone()
  }
}
