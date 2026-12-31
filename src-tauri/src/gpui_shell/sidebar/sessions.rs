//! The SESSIONS section above the workspaces: every agent session open in
//! the window, over the workspaces and homes it works on.

use super::*;
use crate::gpui_shell::web_link::WebLink;
use crate::local_db::SessionLink;

/// An agent session, and what it links to.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionItem {
  /// The session's id in the terminal pane.
  pub id: i64,
  pub name: String,
  /// It is the active terminal.
  pub selected: bool,
  /// Its agent is streaming output.
  pub streaming: bool,
  pub collapsed: bool,
  /// The issues and pull requests it links to.
  pub web_links: Vec<SessionLink>,
  /// The repositories it links to, each with only its linked workspaces.
  /// `home_ref` is `None` where the home is not linked.
  pub groups: Vec<RepoSection>,
}

/// The rows of `ids` out of a repository's `rows`, each nested under the
/// nearest linked workspace it stacks on.
pub fn linked_rows(rows: &[SidebarRow], ids: &[i64]) -> Vec<SidebarRow> {
  let mut above: Vec<u32> = Vec::new();
  let mut linked = Vec::new();
  for row in rows {
    above.retain(|depth| *depth < row.depth);
    if ids.contains(&row.id) {
      linked.push(SidebarRow {
        depth: above.len() as u32,
        ..row.clone()
      });
      above.push(row.depth);
    }
  }
  linked
}

/// How far a session's workspaces sit right of the WORKSPACES list's: their
/// icons start under the session's name.
const SESSION_INDENT: f32 = 16.;

impl Sidebar {
  /// The section, or `None` with no session open.
  pub(super) fn sessions_section(
    &self,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<impl IntoElement> {
    let sessions = &self.snapshot.sessions;
    if sessions.is_empty() {
      return None;
    }
    let items: Vec<AnyElement> = sessions
      .iter()
      .map(|session| self.session_item(session, palette, cx).into_any_element())
      .collect();
    Some(
      div()
        .flex()
        .flex_col()
        .flex_none()
        // The workspaces keep most of the sidebar, however many sessions run.
        .max_h(gpui::relative(0.4))
        .child(div().flex_none().mx_2().mt_2().h_px().bg(palette.border))
        .child(section_heading("SESSIONS", palette))
        .child(
          div()
            .selector("sessions")
            .role(Role::Group)
            .aria_label("Sessions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .children(items),
        ),
    )
  }

  fn session_item(
    &self,
    session: &SessionItem,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let id = session.id;
    let fold = ui::FoldToggle::new(
      format!("session-{id}-fold"),
      session.name.clone(),
      session.collapsed,
      palette,
    )
    .open_icon(theme::ICON_BOT)
    .on_toggle(self.on_action(SidebarAction::ToggleSession { id }));
    let header = ui::Row::new(format!("session-{id}"), palette)
      .role(Role::Button)
      .label(session.name.clone())
      .density(ui::RowDensity::Compact)
      .selected(session.selected)
      .gap_1()
      .pl_1()
      .pr_2()
      .rounded_md()
      .text_color(palette.sidebar_foreground)
      .leading(fold)
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .child(session.name.clone()),
      )
      .when(session.streaming, |this| {
        this.child(ui::spinner(
          ("session-spin", id as u64),
          14.,
          palette.muted_foreground,
        ))
      })
      .on_click(self.on_action(SidebarAction::OpenSession { id }));
    let mut item = div()
      .id(SharedString::from(format!("session-item-{id}")))
      .child(header);
    if !session.collapsed {
      for link in session.web_links.iter().filter_map(WebLink::of) {
        item = item.child(self.session_web_link(id, link, palette));
      }
      for (index, group) in session.groups.iter().enumerate() {
        item = item.child(self.session_group(id, index, group, palette, cx));
      }
    }
    item
  }

  /// A linked issue or pull request, which opens on the web.
  fn session_web_link(&self, session: i64, link: WebLink, palette: &Palette) -> impl IntoElement {
    ui::Row::new(format!("session{session}-link-{}", link.url), palette)
      .role(Role::Link)
      .label(link.label)
      .density(ui::RowDensity::Compact)
      .gap_1p5()
      .pl(zpx(row_indent(0) + SESSION_INDENT))
      .pr_2()
      .rounded_md()
      .text_color(palette.sidebar_foreground)
      .leading(icon(link.icon, 12., palette.muted_foreground))
      .child(div().flex_1().min_w_0().truncate().child(link.name))
      .on_click(self.on_action(SidebarAction::OpenUrl { url: link.url }))
  }

  /// One repository's linked home and workspaces, under its name in a window
  /// with several.
  fn session_group(
    &self,
    session: i64,
    index: usize,
    group: &RepoSection,
    palette: &Palette,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let prefix = format!("session{session}-repo{index}-");
    let rows: Vec<AnyElement> = group
      .workspaces
      .iter()
      .map(|row| {
        self
          .workspace_row(
            row,
            group,
            RowPlace {
              prefix: &prefix,
              indent: SESSION_INDENT,
              nested: true,
            },
            palette,
            cx,
          )
          .into_any_element()
      })
      .collect();
    let left = zpx(row_indent(0) + SESSION_INDENT);
    div()
      .id(SharedString::from(format!("{prefix}group")))
      .when_some(group.label.clone(), |this, label| {
        this.child(
          ui::text(div(), TextSize::Sm)
            .pl(left)
            .pr_2()
            .truncate()
            .text_color(palette.muted_foreground)
            .child(label),
        )
      })
      .when_some(group.home_ref.clone(), |this, home| {
        this.child(
          ui::Row::new(format!("{prefix}home"), palette)
            .role(Role::Button)
            .label(home.clone())
            .density(ui::RowDensity::Compact)
            .selected(group.home_selected)
            .muted(true)
            .gap_1p5()
            .pl(left)
            .pr_2()
            .rounded_md()
            .text_color(palette.sidebar_foreground)
            .leading(icon(theme::ICON_HOUSE, 12., palette.muted_foreground))
            .child(div().flex_1().min_w_0().truncate().child(home))
            .on_click(self.on_action(SidebarAction::SelectHome {
              repo_path: group.path.clone(),
            })),
        )
      })
      .children(rows)
  }
}
