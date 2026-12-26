//! The toast that asks the user to review a repository's Lua hooks.

use super::native::{register_toast_action, Backend, NativeEvent, OpenRequest, Toast, ToastAction};
use tauri::{AppHandle, Manager};

/// Shows it in every window that has `repo` open.
pub fn show(app: &AppHandle, repo: &str) {
  use crate::lock_ext::LockExt;
  let labels: Vec<String> = app
    .state::<crate::AppState>()
    .window_repo_paths
    .lock_or_recover()
    .iter()
    .filter(|(_, open)| open.as_str() == repo)
    .map(|(label, _)| label.clone())
    .collect();
  for label in labels {
    let backend = Backend::new(app.clone(), label);
    let (opener, repo_path) = (backend.clone(), repo.to_string());
    let id = register_toast_action(move || {
      opener.notify(NativeEvent::Open {
        what: OpenRequest::RepoSettings { repo_path },
      });
    });
    backend.notify(NativeEvent::from(
      Toast::warning("Lua hooks need your approval")
        .description(
          "The hooks in .treq/hooks are new or changed. They do not run until you approve them.",
        )
        .action(ToastAction {
          label: "Review".into(),
          id,
        }),
    ));
  }
}
