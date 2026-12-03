//! A title or description shown as text and edited in place behind its
//! pencil: the workspace header's title, the Code tab's description and the
//! GitHub pages' pull request and issue text. The editor only collects the
//! text; its owner saves it on [`TextEditorEvent::Save`] and calls
//! [`TextEditor::saved`] when done.

use gpui_kit::base::{SelectableText, TextSelection, TextSelectionHandle};
use gpui_kit::component::input::{Enter, Escape, InputEvent, Textarea, TextareaState};
use tauri_plugin_gpui::gpui::{
  self, deferred, div, prelude::*, AnyElement, ClipboardItem, Context, Entity, EventEmitter,
  FocusHandle, FontWeight, KeyDownEvent, SharedString, Subscription, Window,
};
use treq_ui::SelectorExt as _;

use super::code::{markdown, menu_panel};
use super::code_data::looks_like_markdown;
use crate::gpui_shell::{
  popup::{PopupSink, Side, TooltipContent},
  theme::{self, Palette},
  tooltips::{HasTooltips, Tooltips},
  ui::{self, zpx, Button, DismissExt as _, Size, TextSize, Variant},
};

/// What is edited: a one-line title, or a multi-line Markdown description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
  Title,
  Description,
}

/// What a [`TextEditor`] tells its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum TextEditorEvent {
  /// The pencil opened the editor.
  Opened,
  /// Save, or "Save as local draft" when `local`.
  Save { text: String, local: bool },
}

/// Labels a [`TextEditor`] reads out, by what it edits.
#[derive(Debug, Clone)]
pub struct TextLabels {
  /// The Textarea's accessible name, e.g. "Workspace description".
  pub input: SharedString,
  /// The pencil's accessible name, e.g. "Edit description".
  pub edit: SharedString,
  /// The pencil's tooltip.
  pub tooltip: Option<SharedString>,
  /// Cancel's accessible name, when another Cancel may be open beside it.
  pub cancel: Option<SharedString>,
  /// Save's accessible name, when not just "Save".
  pub save: Option<SharedString>,
}

/// One title or description, and its editor while open.
pub struct TextEditor {
  /// The selector prefix: `{key}`, `{key}-edit`, `{key}-save`, ...
  key: SharedString,
  kind: TextKind,
  labels: TextLabels,
  text: String,
  dark: bool,
  draft: Option<Entity<TextareaState>>,
  saving: bool,
  menu_open: bool,
  /// Save's menu offers "Save as local draft".
  offers_draft: bool,
  /// A page heading: a large title that wraps, its editor full width.
  heading: bool,
  tips: Tooltips,
  /// Focused as a drag selects in a title, so ⌘C / Ctrl+C reaches it.
  focus: FocusHandle,
  selection: TextSelectionHandle,
  _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TextEditorEvent> for TextEditor {}

impl HasTooltips for TextEditor {
  fn tooltips(&mut self) -> &mut Tooltips {
    &mut self.tips
  }
}

impl TextEditor {
  pub fn new(
    key: impl Into<SharedString>,
    kind: TextKind,
    labels: TextLabels,
    text: String,
    dark: bool,
    popups: PopupSink,
    cx: &mut Context<Self>,
  ) -> Self {
    let focus = cx.focus_handle();
    let selection = TextSelectionHandle::new(text.clone(), cx);
    selection.focus_with(
      {
        let focus = focus.clone();
        move |window, cx| focus.focus(window, cx)
      },
      cx,
    );
    Self {
      key: key.into(),
      kind,
      labels,
      text,
      dark,
      draft: None,
      saving: false,
      menu_open: false,
      offers_draft: false,
      heading: false,
      tips: Tooltips::new(popups, dark),
      focus,
      selection,
      _subscriptions: Vec::new(),
    }
  }

  pub fn text(&self) -> &str {
    &self.text
  }

  /// Shows a title as the page's heading.
  pub fn heading(mut self) -> Self {
    self.heading = true;
    self
  }

  pub fn offers_draft(&self) -> bool {
    self.offers_draft
  }

  pub fn is_editing(&self) -> bool {
    self.draft.is_some()
  }

  /// Shows `text` as read anew; an open editor keeps what is typed.
  pub fn set_text(&mut self, text: String, dark: bool, cx: &mut Context<Self>) {
    if self.text != text || self.dark != dark {
      self.text = text;
      self.dark = dark;
      self.tips.dark = dark;
      cx.notify();
    }
  }

  /// Whether Save's menu offers "Save as local draft".
  pub fn set_offers_draft(&mut self, offers: bool, cx: &mut Context<Self>) {
    if self.offers_draft != offers {
      self.offers_draft = offers;
      cx.notify();
    }
  }

  /// The owner finished saving: on success the editor closes on `text`.
  pub fn saved(&mut self, text: Option<String>, cx: &mut Context<Self>) {
    self.saving = false;
    if let Some(text) = text {
      self.text = text;
      self.draft = None;
    }
    cx.notify();
  }

  fn id(&self, suffix: &str) -> SharedString {
    format!("{}-{suffix}", self.key).into()
  }

  fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let (text, title) = (self.text.clone(), self.kind == TextKind::Title);
    let placeholder = self.labels.input.clone();
    let draft = cx.new(|cx| {
      let state = TextareaState::new(window, cx);
      let state = if title {
        state.auto_grow(1, 1).placeholder(placeholder)
      } else {
        state.auto_grow(1, 30)
      };
      state.default_value(text)
    });
    draft.update(cx, |d, cx| d.focus(window, cx));
    // Save is disabled while a title is blank.
    self._subscriptions = vec![cx.subscribe(&draft, |_, _, event: &InputEvent, cx| {
      if matches!(event, InputEvent::Change) {
        cx.notify();
      }
    })];
    self.draft = Some(draft);
    cx.emit(TextEditorEvent::Opened);
    cx.notify();
  }

  fn cancel(&mut self, cx: &mut Context<Self>) {
    self.draft = None;
    self.menu_open = false;
    cx.notify();
  }

  fn save(&mut self, local: bool, cx: &mut Context<Self>) {
    let Some(editor) = &self.draft else {
      return;
    };
    let value = editor.read(cx).value().to_string();
    let text = match self.kind {
      TextKind::Title => value.trim().to_string(),
      TextKind::Description => value,
    };
    if self.saving || (self.kind == TextKind::Title && text.is_empty()) {
      return;
    }
    self.saving = true;
    self.menu_open = false;
    cx.emit(TextEditorEvent::Save { text, local });
    cx.notify();
  }

  fn save_button(&self, disabled: bool, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    let id = self.id("save");
    if !self.offers_draft {
      let button = Button::new(id, p)
        .size(Size::Sm)
        .disabled(disabled)
        .label("Save");
      let button = match &self.labels.save {
        Some(label) => button.aria_label(label.clone()),
        None => button,
      };
      return button
        .on_click(cx.listener(|view, _, _, cx| view.save(false, cx)))
        .into_any_element();
    }
    let open = self.menu_open && !disabled;
    let panel = menu_panel(self.id("save-panel"), p)
      .top(zpx(32.))
      .right_0()
      .w(zpx(240.))
      .child(
        ui::MenuItem::new(self.id("save-draft"), "Save as local draft", p)
          .description("Keep it here; it goes to the pull request on your next push")
          .on_click(cx.listener(|view, _, _, cx| view.save(true, cx))),
      )
      .dismiss_with(self.id("menu"), cx, |view, cx| {
        let open = std::mem::take(&mut view.menu_open);
        if open {
          cx.notify();
        }
        open
      });
    div()
      .relative()
      .child(
        ui::SplitButton::new(id, "Save", p)
          .menu_label("More save options")
          .disabled(disabled)
          .open(open)
          .on_click(cx.listener(|view, _, _, cx| view.save(false, cx)))
          .on_menu(cx.listener(|view, _, _, cx| {
            view.menu_open = !view.menu_open;
            cx.notify();
          })),
      )
      .when(open, |this| this.child(deferred(panel).with_priority(1)))
      .into_any_element()
  }

  fn edit_button(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    let size = match self.kind {
      TextKind::Title => 14.,
      TextKind::Description => 16.,
    };
    let id = self.id("edit");
    let button = Button::new(id.clone(), p)
      .aria_label(self.labels.edit.clone())
      .variant(Variant::Ghost)
      .size(Size::Icon)
      .flex_none()
      .w(zpx(20.))
      .h(zpx(20.))
      .child(ui::icon(theme::ICON_PENCIL, size, p.muted_foreground))
      .on_click(cx.listener(|view, _, window, cx| view.edit(window, cx)));
    match self.labels.tooltip.clone() {
      Some(tip) => self
        .tips
        .wrap(
          id,
          Side::Bottom,
          Some(TooltipContent::Text(tip)),
          button,
          cx,
        )
        .into_any_element(),
      None => button.into_any_element(),
    }
  }

  fn shown_title(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    div()
      .selector(self.key.clone())
      .flex()
      .when(self.heading, |d| d.flex_1().items_start().gap_2())
      .when(!self.heading, |d| d.items_center().gap_1())
      .min_w_0()
      .child(
        heading(div(), p, self.heading)
          .min_w_0()
          .when(self.heading, |d| d.whitespace_normal())
          .when(!self.heading, |d| d.truncate())
          .selector(self.id("text"))
          .track_focus(&self.focus)
          .on_key_down(|e: &KeyDownEvent, window, cx| {
            let held = crate::gpui_shell::keys::held(e.keystroke.modifiers);
            let text = TextSelection::selected_text(window, cx);
            if e.keystroke.key == "c"
              && (held.platform || held.control)
              && !held.shift
              && !text.is_empty()
            {
              cx.write_to_clipboard(ClipboardItem::new_string(text));
              cx.stop_propagation();
            }
          })
          .child(SelectableText::with_handle(
            self.id("selectable"),
            self.selection.clone(),
            self.text.clone(),
          )),
      )
      .child(self.edit_button(p, cx))
      .into_any_element()
  }

  fn shown_description(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
    let shown = if self.text.is_empty() {
      ui::text(div(), TextSize::Sm)
        .text_color(p.muted_foreground)
        .child("No description")
        .into_any_element()
    } else if looks_like_markdown(&self.text) {
      div()
        .pr_8()
        .child(markdown(self.id("md"), &self.text, 14., self.dark))
        .into_any_element()
    } else {
      ui::text(div(), TextSize::Sm)
        .pr_8()
        .whitespace_normal()
        .child(self.text.clone())
        .into_any_element()
    };
    div()
      .selector(self.key.clone())
      .role(gpui::Role::Group)
      .aria_label("Description")
      .relative()
      .child(
        div()
          .absolute()
          .top_0()
          .right_0()
          .child(self.edit_button(p, cx)),
      )
      .child(shown)
      .into_any_element()
  }

  fn editor(
    &self,
    draft: Entity<TextareaState>,
    p: &Palette,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let title = self.kind == TextKind::Title;
    let disabled = self.saving || (title && draft.read(cx).value().trim().is_empty());
    let input = Textarea::new(&draft);
    let input = if title {
      heading(div(), p, self.heading)
        .when(self.heading, |d| d.flex_1().min_w_0())
        .when(!self.heading, |d| d.w(zpx(320.)))
        .selector(self.id("input"))
        .child(input)
    } else {
      ui::text(div(), TextSize::Sm)
        .selector(self.id("input"))
        .child(input.aria_label(self.labels.input.clone()))
    };
    let cancel = Button::new(self.id("cancel"), p)
      .variant(Variant::Ghost)
      .size(Size::Sm)
      .disabled(self.saving)
      .label("Cancel");
    let cancel = match &self.labels.cancel {
      Some(label) => cancel.aria_label(label.clone()),
      None => cancel,
    }
    .on_click(cx.listener(|view, _, _, cx| view.cancel(cx)));
    let save = self.save_button(disabled, p, cx);
    let panel =
      div()
        .id(self.id("editor"))
        .capture_action(cx.listener(|view, _: &Escape, _, cx| {
          view.cancel(cx);
          cx.stop_propagation();
        }));
    if title {
      return panel
        .debug_selector({
          let key = self.key.to_string();
          move || key
        })
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .when(self.heading, |d| d.flex_1().w_full())
        .capture_action(cx.listener(|view, _: &Enter, _, cx| {
          view.save(false, cx);
          cx.stop_propagation();
        }))
        .child(input)
        .child(cancel)
        .child(save)
        .into_any_element();
    }
    div()
      .selector(self.key.clone())
      .role(gpui::Role::Group)
      .aria_label("Description")
      .child(
        panel
          .flex()
          .flex_col()
          .gap_2()
          // ⌘/Ctrl+Enter is unbound in inputs (`treq_ui::theme`), so the key is read directly.
          .capture_key_down(cx.listener(|view, e: &KeyDownEvent, _, cx| {
            let k = &e.keystroke;
            if k.key == "enter" && k.modifiers.secondary() {
              view.save(false, cx);
              cx.stop_propagation();
            }
          }))
          .child(input)
          .child(div().flex().justify_end().gap_2().child(cancel).child(save)),
      )
      .test_support()
      .into_any_element()
  }
}

fn heading(el: gpui::Div, p: &Palette, large: bool) -> gpui::Div {
  ui::text(el, if large { TextSize::Xl } else { TextSize::Sm })
    .font_weight(FontWeight::SEMIBOLD)
    .text_color(p.foreground)
}

impl Render for TextEditor {
  fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.tips.sync(cx);
    let p = theme::palette(self.dark);
    match (self.draft.clone(), self.kind) {
      (Some(draft), _) => self.editor(draft, &p, cx),
      (None, TextKind::Title) => self.shown_title(&p, cx),
      (None, TextKind::Description) => self.shown_description(&p, cx),
    }
  }
}
