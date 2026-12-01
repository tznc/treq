//! A highlighted line of code that joins the window's text selection.
//!
//! gpui-kit's `SelectableText` lays out plain text only. This is the same
//! element over a `StyledText` that already carries its highlights.

use std::ops::Range;

use gpui_kit::base::{
  TextSelection, TextSelectionHandle, TextSelectionRegistration, TextSelectionRun, Theme,
};
use tauri_plugin_gpui::gpui::{
  point, transparent_black, App, BorderStyle, Bounds, Corners, Edges, Element, ElementId,
  GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
  PaintQuad, Pixels, SharedString, StyledText, TextLayout, Window,
};

/// `text` drawn as `styled`, selectable across neighbouring lines, which
/// read in `order`.
pub(super) struct SelectableCode {
  id: ElementId,
  text: SharedString,
  styled: StyledText,
  order: u64,
}

impl SelectableCode {
  pub(super) fn new(
    id: impl Into<ElementId>,
    text: SharedString,
    styled: StyledText,
    order: u64,
  ) -> Self {
    Self {
      id: id.into(),
      text,
      styled,
      order,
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
  type RequestLayoutState = TextSelectionHandle;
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
  ) -> (LayoutId, TextSelectionHandle) {
    let text = self.text.to_string();
    // `id` always gives a global id; the handle lives in its element state.
    let handle = match id {
      Some(id) => window.with_element_state(id, |kept: Option<TextSelectionHandle>, _| {
        let handle = kept.unwrap_or_else(|| TextSelectionHandle::new(text, cx));
        (handle.clone(), handle)
      }),
      None => TextSelectionHandle::new(text, cx),
    };
    let (layout, ()) = self.styled.request_layout(id, inspector_id, window, cx);
    (layout, handle)
  }

  fn prepaint(
    &mut self,
    id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    bounds: Bounds<Pixels>,
    handle: &mut TextSelectionHandle,
    window: &mut Window,
    cx: &mut App,
  ) -> Hitbox {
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
    handle: &mut TextSelectionHandle,
    _: &mut Hitbox,
    window: &mut Window,
    cx: &mut App,
  ) {
    let layout = self.styled.layout().clone();
    let before = TextSelection::selected_text(window, cx);
    let run = TextSelectionRun::new(self.text.clone(), layout.clone(), bounds)
      .with_document_order(self.order);
    let projection = handle.update_runs(&[run], cx);
    if before != TextSelection::selected_text(window, cx) {
      window.refresh();
    }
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
