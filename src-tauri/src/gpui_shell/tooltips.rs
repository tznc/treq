//! Hover tooltips drawn in popup windows, as base-ui's `Tooltip` shows
//! them: after a delay, next to the hovered element, gone on a click.
//!
//! A view keeps a [`Tooltips`] and wraps elements with [`Tooltips::wrap`];
//! [`Tooltips::sync`] at the start of its render closes the popup once no
//! tooltip shows.

use crate::result_ext::ResultExt;
use std::{
  cell::{Cell, RefCell},
  rc::Rc,
  time::Duration,
};

use tauri_plugin_gpui::gpui::{
  self, anchored, deferred, div, prelude::*, px, relative, Anchor, App, Context, Div, SharedString,
  Stateful,
};

use treq_ui::SelectorExt as _;

use super::{
  popup::{self, PopupRequest, PopupSink, Side, TooltipContent},
  theme,
  ui::zpx,
};

/// React's base-ui tooltips open after 200ms (`TooltipProvider delay={200}`).
pub const DELAY: Duration = Duration::from_millis(200);

/// A view that shows tooltips.
pub trait HasTooltips: 'static + Sized {
  fn tooltips(&mut self) -> &mut Tooltips;
}

pub struct Tooltips {
  popups: PopupSink,
  pub dark: bool,
  /// The element whose tooltip is pending or shown (`true`).
  current: Option<(SharedString, bool)>,
  /// The tooltip whose popup is open.
  sent: Rc<RefCell<Option<SharedString>>>,
  /// A tooltip took this pointer move: the innermost hovered element runs
  /// first, so the elements around it keep their tooltips back.
  claimed: bool,
  /// The shown tooltip's element was drawn since the last [`Tooltips::sync`].
  drawn: Rc<Cell<bool>>,
}

impl Tooltips {
  pub fn new(popups: PopupSink, dark: bool) -> Self {
    Self {
      popups,
      dark,
      current: None,
      sent: Rc::default(),
      claimed: false,
      drawn: Rc::default(),
    }
  }

  /// Closes the tooltip popup once no tooltip shows. A shown tooltip
  /// whose element was not drawn last frame, as when a list scrolls it out
  /// of view, lost its hover with it and closes too.
  pub fn sync(&mut self, cx: &mut App) {
    if matches!(self.current, Some((_, true))) && !self.drawn.replace(false) {
      self.current = None;
    }
    let shown = matches!(self.current, Some((_, true)));
    if !shown && self.sent.borrow_mut().take().is_some() {
      (self.popups)(PopupRequest::HideTooltip, cx);
    }
  }

  fn hover<V: HasTooltips>(key: SharedString, hovered: bool, view: &mut V, cx: &mut Context<V>) {
    let tips = view.tooltips();
    if !hovered {
      if tips.current.as_ref().is_some_and(|(k, _)| *k == key) {
        tips.current = None;
        cx.notify();
      }
      return;
    }
    if tips.claimed || !enter(&mut tips.current, &key) {
      return;
    }
    tips.claimed = true;
    let this = cx.weak_entity();
    cx.defer(move |cx| {
      this
        .update(cx, |view, _| view.tooltips().claimed = false)
        .ignore_closed();
    });
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(DELAY).await;
      this
        .update(cx, |view, cx| {
          let tips = view.tooltips();
          if settle(&mut tips.current, &key, popup::menu_open()) {
            // Its element draws in the frame this notify starts.
            tips.drawn.set(true);
            cx.notify();
          }
        })
        .ignore_closed();
    })
    .detach();
  }

  /// Wraps `el` so hovering it shows `content` on `side` of it. `key`
  /// identifies the element among the view's tooltips.
  pub fn wrap<V: HasTooltips>(
    &self,
    key: impl Into<SharedString>,
    side: Side,
    content: Option<TooltipContent>,
    el: impl IntoElement,
    cx: &mut Context<V>,
  ) -> Stateful<Div> {
    let key: SharedString = key.into();
    let shown = matches!(&self.current, Some((k, true)) if *k == key);
    let wrapper = div()
      .id(SharedString::from(format!("{key}-tooltip")))
      .relative()
      .child(el);
    let Some(content) = content else {
      return wrapper;
    };
    let hover_key = key.clone();
    wrapper
      .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
        Self::hover(hover_key.clone(), *hovered, view, cx);
      }))
      .on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|view, _, _, cx| {
          if view.tooltips().current.take().is_some() {
            cx.notify();
          }
        }),
      )
      .when(shown, |this| {
        let (sent, popups, dark) = (self.sent.clone(), self.popups.clone(), self.dark);
        let drawn = self.drawn.clone();
        this.child(
          gpui::canvas(
            move |anchor, window, cx| {
              // Switching apps ends no hover: hide with the window's focus.
              if !window.is_window_active() {
                if sent.borrow_mut().take().is_some() {
                  popups(PopupRequest::HideTooltip, cx);
                }
                return;
              }
              drawn.set(true);
              if sent.borrow().as_ref() != Some(&key) {
                *sent.borrow_mut() = Some(key);
                popups(
                  PopupRequest::ShowTooltip {
                    anchor,
                    side,
                    content,
                    dark,
                  },
                  cx,
                );
              }
            },
            |_, _, _, _| {},
          )
          .absolute()
          .top_0()
          .left_0()
          .size_full(),
        )
      })
  }
}

/// A shown tooltip, drawn in the window on top of everything, on `side` of
/// its parent (which must be `relative`), `border` px wide borders
/// included. A tooltip has no hitbox: the pointer keeps hovering what is
/// under it, and a click goes through.
pub fn overlay(
  side: Side,
  content: &TooltipContent,
  dark: bool,
  border: f32,
  cx: &App,
) -> impl IntoElement {
  let gap = zpx(popup::TOOLTIP_OFFSET);
  // A point `gap` off the middle of the parent's `side`.
  let at = div().absolute().size_0();
  let (at, anchor) = match side {
    Side::Bottom => (at.left(relative(0.5)).top_full().mt(gap), Anchor::TopCenter),
    Side::Top => (
      at.left(relative(0.5)).top_0().mt(-gap),
      Anchor::BottomCenter,
    ),
    Side::Right => (
      at.top(relative(0.5)).left_full().ml(gap),
      Anchor::LeftCenter,
    ),
  };
  let tooltip = popup::tooltip_box(content, &theme::palette(dark), cx)
    .selector("tooltip")
    .role(gpui::Role::Tooltip)
    .aria_label(content.label());
  div()
    .absolute()
    .top(zpx(-border))
    .left(zpx(-border))
    .right(zpx(-border))
    .bottom(zpx(-border))
    .child(
      at.child(
        deferred(
          anchored()
            .anchor(anchor)
            .snap_to_window_with_margin(px(popup::EDGE_PADDING))
            .child(tooltip),
        )
        .with_priority(TOOLTIP_PRIORITY),
      ),
    )
}

/// Above the screen's popovers and dialogs (`deferred` priorities 1 to 3).
const TOOLTIP_PRIORITY: usize = 10;

/// Marks `key` pending on hover-enter. Returns `false` when `key` is already
/// pending or shown: a repeat enter (as the popup window opening sends) must
/// not reset a shown tooltip, which hides and re-shows it in a loop.
pub(crate) fn enter(current: &mut Option<(SharedString, bool)>, key: &SharedString) -> bool {
  if current.as_ref().is_some_and(|(k, _)| k == key) {
    return false;
  }
  *current = Some((key.clone(), false));
  true
}

/// `key`'s hover delay ran out: shows its pending tooltip, or drops it
/// while a menu is open, since the menu's popup window would cover it.
/// Returns whether `current` changed.
pub(crate) fn settle(
  current: &mut Option<(SharedString, bool)>,
  key: &SharedString,
  menu_open: bool,
) -> bool {
  match current {
    Some((k, shown)) if k == key && !*shown => {
      if menu_open {
        *current = None;
      } else {
        *shown = true;
      }
      true
    }
    _ => false,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn repeat_enter_keeps_shown_tooltip() {
    let key = SharedString::from("a");
    let mut current = Some((key.clone(), true));
    assert!(!enter(&mut current, &key));
    assert_eq!(current, Some((key, true)));
  }

  #[test]
  fn settle_shows_the_pending_tooltip() {
    let key = SharedString::from("a");
    let mut current = Some((key.clone(), false));
    assert!(settle(&mut current, &key, false));
    assert_eq!(current, Some((key, true)));
  }

  #[test]
  fn settle_drops_the_tooltip_while_a_menu_is_open() {
    let key = SharedString::from("a");
    let mut current = Some((key.clone(), false));
    assert!(settle(&mut current, &key, true));
    assert_eq!(current, None);
  }

  #[test]
  fn settle_leaves_another_key_alone() {
    let mut current = Some((SharedString::from("b"), false));
    assert!(!settle(&mut current, &SharedString::from("a"), true));
    assert_eq!(current, Some((SharedString::from("b"), false)));
  }

  #[test]
  fn enter_other_key_starts_pending() {
    let mut current = Some((SharedString::from("a"), true));
    assert!(enter(&mut current, &SharedString::from("b")));
    assert_eq!(current, Some((SharedString::from("b"), false)));
  }

  /// A view with one tooltipped element that a list can scroll out of view.
  struct Listed {
    tips: Tooltips,
    drawn: bool,
  }

  impl HasTooltips for Listed {
    fn tooltips(&mut self) -> &mut Tooltips {
      &mut self.tips
    }
  }

  impl gpui::Render for Listed {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
      use gpui_kit::base::TestSupportExt as _;
      self.tips.sync(cx);
      let tip = Some(TooltipContent::Text("Click to edit".into()));
      let el = div()
        .id("card")
        .role(gpui::Role::Button)
        .aria_label("Card")
        .test_support()
        .size(px(100.));
      div().size_full().when(self.drawn, |this| {
        this.child(self.tips.wrap("card", Side::Top, tip, el, cx))
      })
    }
  }

  type Sent = Rc<RefCell<Vec<PopupRequest>>>;

  /// The view in a window, its popup requests, and its screen.
  fn listed(
    cx: &mut gpui::TestAppContext,
  ) -> (
    gpui::Entity<Listed>,
    &mut gpui::VisualTestContext,
    Sent,
    gpui_testing_library::Screen,
  ) {
    let sent: Sent = Rc::default();
    let sink: PopupSink = {
      let sent = sent.clone();
      Rc::new(move |request, _| sent.borrow_mut().push(request))
    };
    let (view, cx) = cx.add_window_view(|_, _| Listed {
      tips: Tooltips::new(sink, false),
      drawn: true,
    });
    // As the app's own window is, until the user switches away.
    cx.update(|window, _| window.activate_window());
    let window = cx.update(|window, _| window.window_handle());
    let screen = gpui_testing_library::Screen::new(cx, window);
    (view, cx, sent, screen)
  }

  /// Rests the pointer on the card until its tooltip shows.
  fn rest_on_card(cx: &mut gpui::VisualTestContext, screen: &gpui_testing_library::Screen) {
    use gpui_testing_library::prelude::*;
    let card = screen.get_by_role(by::role(gpui::Role::Button).name("Card"));
    screen.user().hover(&card);
    cx.executor().advance_clock(DELAY * 2);
    cx.run_until_parked();
  }

  fn shown(sent: &Sent) -> usize {
    sent
      .borrow()
      .iter()
      .filter(|r| matches!(r, PopupRequest::ShowTooltip { .. }))
      .count()
  }

  /// A shown tooltip whose element scrolls out of a list loses its hover
  /// with it: it hides, and does not show again when the element scrolls back.
  #[gpui::test]
  fn a_tooltip_scrolled_out_of_view_hides(cx: &mut gpui::TestAppContext) {
    use gpui_testing_library::PointerAction;
    let (view, cx, sent, screen) = listed(cx);
    rest_on_card(cx, &screen);
    assert_eq!(shown(&sent), 1);
    // Each scroll step draws a frame; the card is out of the list's view.
    view.update(cx, |v, cx| {
      v.drawn = false;
      cx.notify();
    });
    cx.run_until_parked();
    let below = gpui::point(px(10.), px(300.));
    screen
      .user()
      .pointer([PointerAction::MoveToPosition(below)]);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(sent.borrow().last(), Some(&PopupRequest::HideTooltip));
    // Scrolled back into view, away from the pointer.
    view.update(cx, |v, cx| {
      v.drawn = true;
      cx.notify();
    });
    cx.executor().advance_clock(DELAY * 2);
    cx.run_until_parked();
    assert_eq!(shown(&sent), 1, "{:?}", sent.borrow());
  }

  /// Switching to another app (cmd+tab) leaves the pointer where it was,
  /// so no hover ends: the tooltip hides with the window's focus, and does
  /// not show again on switching back.
  #[gpui::test]
  fn a_tooltip_hides_when_its_window_deactivates(cx: &mut gpui::TestAppContext) {
    let (_, cx, sent, screen) = listed(cx);
    rest_on_card(cx, &screen);
    assert_eq!(shown(&sent), 1);
    cx.deactivate_window();
    cx.run_until_parked();
    assert_eq!(sent.borrow().last(), Some(&PopupRequest::HideTooltip));
    cx.update(|window, _| window.activate_window());
    cx.executor().advance_clock(DELAY * 2);
    cx.run_until_parked();
    assert_eq!(shown(&sent), 1, "{:?}", sent.borrow());
  }
}
