//! Hunks marked reviewed, with the move-aware diff: a reviewed hunk folds
//! to one row until its lines change.

use gpui::AnyElement;
use treq_ui::SelectorExt as _;

use super::*;
use crate::core::review_decisions::{statuses, Decision, Fragment, Status};

impl ChangesView {
  /// The hunks kept as reviewed in this workspace.
  pub(super) fn hydrate_reviewed(&mut self, cx: &mut Context<Self>) {
    if self.read_only() {
      return;
    }
    let workspace = self.parent.working_directory();
    self.run(
      move |host, parent| host.reviewed_hunks(&parent.repo_path, &workspace),
      |view, result, _| match result {
        Ok(kept) => {
          view.reviewed = kept;
          view.layout_gen += 1;
        }
        Err(err) => log::warn!("Failed to load reviewed hunks: {err}"),
      },
      cx,
    );
  }

  /// Each shown hunk's review status, by path and hunk.
  pub(super) fn review_statuses(&self, paths: &[&str]) -> HashMap<(String, usize), Status> {
    let hunks: Vec<(&str, usize, &JjDiffHunk)> = paths
      .iter()
      .filter_map(|&path| Some((path, self.shown_hunks(path).filter(|d| !d.loading)?)))
      .flat_map(|(path, d)| {
        d.hunks
          .iter()
          .enumerate()
          .map(move |(h, hunk)| (path, h, hunk))
      })
      .collect();
    let pairs: Vec<(&str, &JjDiffHunk)> = hunks.iter().map(|&(p, _, h)| (p, h)).collect();
    let status = statuses(&self.reviewed, &pairs);
    hunks
      .iter()
      .zip(status)
      .map(|(&(path, h, _), s)| ((path.to_string(), h), s))
      .collect()
  }

  fn fragment(&self, path: &str, h: usize) -> Option<Fragment> {
    Fragment::of(path, self.shown_hunks(path)?.hunks.get(h)?)
  }

  fn mark_reviewed(&mut self, path: &str, h: usize, cx: &mut Context<Self>) {
    let Some(fragment) = self.fragment(path, h) else {
      return;
    };
    self.review_failed.remove(&fragment);
    let decision = Decision {
      fragment: fragment.clone(),
      comparison: self.hunks_token.clone().unwrap_or_default(),
      decided_at: chrono::Utc::now().timestamp_millis(),
    };
    let workspace = self.parent.working_directory();
    let kept = decision.clone();
    self.run(
      move |host, parent| host.mark_reviewed(&parent.repo_path, &workspace, &kept),
      move |view, result, cx| {
        let shown = view.shown_hunks(&fragment.path).is_some_and(|d| {
          d.hunks
            .iter()
            .any(|x| Fragment::of(&fragment.path, x).as_ref() == Some(&fragment))
        });
        match result {
          // The lines changed while it saved: the decision was on lines no longer shown.
          Ok(()) if !shown => view.undo(fragment, cx),
          Ok(()) => {
            view.reviewed.retain(|d| d.fragment != decision.fragment);
            view.reviewed.push(decision);
          }
          Err(err) => {
            log::warn!("Failed to mark a hunk reviewed: {err}");
            view.review_failed.insert(fragment);
          }
        }
        view.layout_gen += 1;
      },
      cx,
    );
  }

  fn undo(&mut self, fragment: Fragment, cx: &mut Context<Self>) {
    let workspace = self.parent.working_directory();
    let gone = fragment.clone();
    self.run(
      move |host, parent| host.undo_reviewed(&parent.repo_path, &workspace, &gone),
      move |view, result, _| match result {
        Ok(()) => {
          view.reviewed.retain(|d| d.fragment != fragment);
          view.layout_gen += 1;
        }
        Err(err) => log::warn!("Failed to undo a review: {err}"),
      },
      cx,
    );
  }

  /// The hunk header's review controls: Mark reviewed, why it reopened, or
  /// a retry after a failed save.
  pub(super) fn review_controls(
    &self,
    path: &str,
    h: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> Option<AnyElement> {
    let status = *self.diff.review.get(&(path.to_string(), h))?;
    let failed = self
      .fragment(path, h)
      .is_some_and(|f| self.review_failed.contains(&f));
    let name = format!("{path} change {}", h + 1);
    let file = path.to_string();
    let (label, aria) = if failed {
      ("Retry", format!("Retry marking reviewed: {name}"))
    } else {
      ("Mark reviewed", format!("Mark reviewed: {name}"))
    };
    let button = Button::new(SharedString::from(format!("mark-reviewed-{path}-{h}")), p)
      .variant(if failed {
        Variant::Destructive
      } else {
        Variant::Ghost
      })
      .size(Size::Xs)
      .label(label)
      .aria_label(aria)
      .on_click(cx.listener(move |view, _, _, cx| {
        // The header under it opens the lines above.
        cx.stop_propagation();
        view.mark_reviewed(&file, h, cx)
      }));
    Some(
      div()
        .ml_auto()
        .pl_2()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .when(status == Status::Changed && !failed, |this| {
          this.child(
            div()
              .selector(SharedString::from(format!(
                "changed-since-review-{path}-{h}"
              )))
              .role(gpui::Role::Status)
              .aria_label(format!("Changed since review: {name}"))
              .child(ui::Badge::new("Changed since review", p))
              .test_support(),
          )
        })
        .child(button)
        .into_any_element(),
    )
  }

  /// A reviewed hunk, folded: "✓ Reviewed · 2 lines" and Undo review.
  pub(super) fn reviewed_row(
    &self,
    path: &str,
    h: usize,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let Some(fragment) = self.fragment(path, h) else {
      return div().into_any_element();
    };
    let n = fragment.changed_lines();
    let name = format!("{path} change {}", h + 1);
    let muted = p.muted_foreground;
    div()
      .selector(SharedString::from(format!("reviewed-{path}-{h}")))
      .role(gpui::Role::Group)
      .aria_label(format!("Reviewed: {name}, {n} lines"))
      .flex()
      .items_center()
      .gap_2()
      .px_3()
      .py_0p5()
      .bg(p.muted.opacity(0.6))
      .child(ui::icon(theme::ICON_CHECK, 12., p.success))
      .child(
        div()
          .text_color(muted)
          .child(format!("Reviewed \u{b7} {n} lines")),
      )
      .child(
        div().ml_auto().child(
          Button::new(SharedString::from(format!("undo-review-{path}-{h}")), p)
            .variant(Variant::Ghost)
            .size(Size::Xs)
            .label("Undo review")
            .aria_label(format!("Undo review: {name}"))
            .on_click(cx.listener(move |view, _, _, cx| view.undo(fragment.clone(), cx))),
        ),
      )
      .test_support()
      .into_any_element()
  }
}
