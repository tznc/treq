//! Copy items of the multi-select workspace menu: picking one puts the
//! selected workspaces' texts on the clipboard.

use super::*;
use crate::core::context_menu::{workspaces_items, EditorApps};
use crate::local_db::Workspace;

fn workspace(id: i64, branch: &str) -> Workspace {
  Workspace {
    id,
    repo_path: "/r".into(),
    workspace_name: branch.replace('/', "-"),
    workspace_path: format!("/r/.treq/workspaces/{}", branch.replace('/', "-")),
    branch_name: branch.into(),
    created_at: String::new(),
    refreshed_at: None,
    metadata: None,
    target_branch: None,
    title: String::new(),
    description: None,
    moved_files: None,
    not_on_remote: false,
    sparse_patterns: None,
    archived: false,
  }
}

/// Builds the menu as the sidebar shows it, picks `text` as a click on it
/// would, and returns what is then on the clipboard.
fn pick_and_read_clipboard(
  cx: &mut TestAppContext,
  pr_urls: &[String],
  text: &str,
) -> Option<String> {
  let host: Arc<FakeHost> = Arc::new(FakeHost::default());
  let items = workspaces_items(
    &[
      ("/r", workspace(4, "feat/a")),
      ("/r", workspace(5, "feat/b")),
    ],
    pr_urls,
    EditorApps::default(),
  );
  cx.update(|cx| {
    let entries = crate::gpui_shell::menus::entries(
      items,
      Rc::new(move |action, cx: &mut gpui::App| {
        crate::gpui_shell::menus::run_common(action, &*host, cx);
      }),
    );
    let id = entries
      .iter()
      .find_map(|e| match e {
        crate::gpui_shell::popup::MenuEntry::Item { id, text: t, .. } if t == text => Some(*id),
        _ => None,
      })
      .unwrap_or_else(|| panic!("{text} is not in the menu"));
    crate::gpui_shell::popup::pick_native(id, cx);
  });
  cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui::test]
fn copy_links_to_github_prs_puts_every_pr_link_on_the_clipboard(cx: &mut TestAppContext) {
  let urls = [
    "https://github.com/o/r/pull/1".to_string(),
    "https://github.com/o/r/pull/2".to_string(),
  ];
  assert_eq!(
    pick_and_read_clipboard(cx, &urls, "Copy links to GitHub PRs").as_deref(),
    Some("https://github.com/o/r/pull/1\nhttps://github.com/o/r/pull/2")
  );
}

#[gpui::test]
fn copy_branch_names_puts_every_branch_on_the_clipboard(cx: &mut TestAppContext) {
  assert_eq!(
    pick_and_read_clipboard(cx, &[], "Copy branch names").as_deref(),
    Some("feat/a\nfeat/b")
  );
}
