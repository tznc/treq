//! How the sidebar and the terminal header show an issue a session links to.

use super::ui::theme;
use crate::local_db::SessionLink;

pub(super) struct IssueLink {
  pub icon: &'static str,
  /// Its short name: ENG-12 or web#8.
  pub name: String,
  /// What a press does, for a screen reader.
  pub label: String,
  /// Its page on the web.
  pub url: String,
}

impl IssueLink {
  /// `None` for a link to a workspace or home.
  pub fn of(link: &SessionLink) -> Option<Self> {
    let (icon, tracker, name, url) = match link {
      SessionLink::LinearIssue { key } => (
        theme::ICON_LINEAR,
        "Linear",
        key.clone(),
        format!("https://linear.app/issue/{key}"),
      ),
      SessionLink::GithubIssue { repo, number } => (
        theme::ICON_GITHUB,
        "GitHub",
        format!("{}#{number}", repo.rsplit('/').next().unwrap_or(repo)),
        format!("https://github.com/{repo}/issues/{number}"),
      ),
      SessionLink::Workspace { .. } | SessionLink::Home { .. } => return None,
    };
    let label = format!("Open {tracker} issue {name}");
    Some(Self {
      icon,
      name,
      label,
      url,
    })
  }
}
