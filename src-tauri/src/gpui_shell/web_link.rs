//! How the sidebar and the terminal header show an issue or pull request a
//! session links to.

use super::ui::theme;
use crate::local_db::SessionLink;

pub(super) struct WebLink {
  pub icon: &'static str,
  /// Its short name: ENG-12 or web#8.
  pub name: String,
  /// What a press does, for a screen reader.
  pub label: String,
  /// Its page on the web.
  pub url: String,
}

impl WebLink {
  /// `None` for a link to a workspace or home.
  pub fn of(link: &SessionLink) -> Option<Self> {
    let short = |repo: &str, number: i64| {
      let name = repo.rsplit('/').next().unwrap_or(repo);
      format!("{name}#{number}")
    };
    let (icon, what, name, url) = match link {
      SessionLink::LinearIssue { key } => (
        theme::ICON_LINEAR,
        "Linear issue",
        key.clone(),
        format!("https://linear.app/issue/{key}"),
      ),
      SessionLink::GithubIssue { repo, number } => (
        theme::ICON_GITHUB,
        "GitHub issue",
        short(repo, *number),
        format!("https://github.com/{repo}/issues/{number}"),
      ),
      SessionLink::GithubPr { repo, number } => (
        theme::ICON_PR,
        "GitHub PR",
        short(repo, *number),
        format!("https://github.com/{repo}/pull/{number}"),
      ),
      SessionLink::Workspace { .. } | SessionLink::Home { .. } => return None,
    };
    let label = format!("Open {what} {name}");
    Some(Self {
      icon,
      name,
      label,
      url,
    })
  }
}
