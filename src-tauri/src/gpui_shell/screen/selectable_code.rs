//! A highlighted line of code that joins the window's text selection.
//!
//! gpui-kit's `SelectableText` lays out plain text only. This is the same
//! element over a `StyledText` that already carries its highlights.

use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

use gpui_kit::base::{
  TextSelection, TextSelectionEvent, TextSelectionHandle, TextSelectionRegistration,
  TextSelectionRun, Theme,
};
use tauri_plugin_gpui::gpui::{
  point, transparent_black, App, BorderStyle, Bounds, Corners, Edges, Element, ElementId,
  GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
  PaintQuad, Pixels, SharedString, StyledText, Subscription, TextLayout, Window,
};

/// Each line's selected byte range, by `order`. The window's copy joins the
/// lines' texts and skips blank ones; this keeps what a copy of code needs.
pub(super) type Picked = Rc<RefCell<BTreeMap<u64, Range<usize>>>>;

/// `text` drawn as `styled`, selectable across neighbouring lines, which
/// read in `order`.
pub(super) struct SelectableCode {
  id: ElementId,
  text: SharedString,
  styled: StyledText,
  order: u64,
  picked: Picked,
}

/// A line's handle, and the subscription that forgets its range once the
/// selection leaves it.
#[derive(Clone)]
pub(super) struct Kept {
  handle: TextSelectionHandle,
  _cleared: Rc<Subscription>,
}

impl SelectableCode {
  pub(super) fn new(
    id: impl Into<ElementId>,
    text: SharedString,
    styled: StyledText,
    order: u64,
    picked: Picked,
  ) -> Self {
    Self {
      id: id.into(),
      text,
      styled,
      order,
      picked,
    }
  }

  fn keep(&self, cx: &mut App) -> Kept {
    let handle = TextSelectionHandle::new(self.text.to_string(), cx);
    let (picked, order) = (self.picked.clone(), self.order);
    let cleared = handle.subscribe(
      move |event, _| {
        if matches!(event, TextSelectionEvent::SelectionChanged(None)) {
          picked.borrow_mut().remove(&order);
        }
      },
      cx,
    );
    Kept {
      handle,
      _cleared: Rc::new(cleared),
    }
  }
}

impl IntoElement for SelectableCode {
  type Element = Self;

  fn into_element(self) -> Self {
    self
  }
}

impl Element for SelectableCode {
  type RequestLayoutState = Kept;
  type PrepaintState = Hitbox;

  fn id(&self) -> Option<ElementId> {
    Some(self.id.clone())
  }

  fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
    None
  }

  fn request_layout(
    &mut self,
    id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    window: &mut Window,
    cx: &mut App,
  ) -> (LayoutId, Kept) {
    // `id` always gives a global id; the handle lives in its element state.
    let kept = match id {
      Some(id) => window.with_element_state(id, |kept: Option<Kept>, _| {
        let kept = kept.unwrap_or_else(|| self.keep(cx));
        (kept.clone(), kept)
      }),
      None => self.keep(cx),
    };
    let (layout, ()) = self.styled.request_layout(id, inspector_id, window, cx);
    (layout, kept)
  }

  fn prepaint(
    &mut self,
    id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    bounds: Bounds<Pixels>,
    kept: &mut Kept,
    window: &mut Window,
    cx: &mut App,
  ) -> Hitbox {
    let handle = &kept.handle;
    self
      .styled
      .prepaint(id, inspector_id, bounds, &mut (), window, cx);
    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
    let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
      .with_document_order(self.order)
      .with_text_bounds(vec![bounds])
      .with_rendered_element(handle, window, cx);
    handle.register(registration, window, cx);
    hitbox
  }

  fn paint(
    &mut self,
    id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    bounds: Bounds<Pixels>,
    kept: &mut Kept,
    _: &mut Hitbox,
    window: &mut Window,
    cx: &mut App,
  ) {
    let handle = &kept.handle;
    let layout = self.styled.layout().clone();
    let before = TextSelection::selected_text(window, cx);
    let run = TextSelectionRun::new(self.text.clone(), layout.clone(), bounds)
      .with_document_order(self.order);
    let projection = handle.update_runs(&[run], cx);
    if before != TextSelection::selected_text(window, cx) {
      window.refresh();
    }
    let range = projection
      .ranges()
      .iter()
      .flatten()
      .find(|r| !r.is_empty())
      .cloned();
    let mut picked = self.picked.borrow_mut();
    match range {
      Some(range) => picked.insert(self.order, range),
      None => picked.remove(&self.order),
    };
    drop(picked);
    let color = Theme::global(cx).tokens.colors.selection;
    for range in projection.ranges().iter().flatten().cloned() {
      paint_selection(&layout, range, color, window);
    }
    self
      .styled
      .paint(id, inspector_id, bounds, &mut (), &mut (), window, cx);
  }
}

/// The selected part of a line: one quad per row it wraps onto.
fn paint_selection(layout: &TextLayout, range: Range<usize>, color: Hsla, window: &mut Window) {
  let (Some(start), Some(end)) = (
    layout.position_for_index(range.start),
    layout.position_for_index(range.end),
  ) else {
    return;
  };
  // Reads the laid-out row height. ast-grep-ignore: gpui-no-raw-text-size
  let (row, b) = (layout.line_height(), layout.bounds());
  let quads = if start.y == end.y {
    vec![Bounds::from_corners(start, point(end.x, end.y + row))]
  } else {
    vec![
      Bounds::from_corners(start, point(b.right(), start.y + row)),
      Bounds::from_corners(point(b.left(), start.y + row), point(b.right(), end.y)),
      Bounds::from_corners(point(b.left(), end.y), point(end.x, end.y + row)),
    ]
  };
  for bounds in quads {
    window.paint_quad(PaintQuad {
      bounds,
      background: color.into(),
      corner_radii: Corners::default(),
      border_widths: Edges::default(),
      border_color: transparent_black(),
      border_style: BorderStyle::default(),
    });
  }
}
