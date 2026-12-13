//! Help › Contact Support: files a support ticket as the signed-in account
//! (`core::support`), or points a signed-out user at sign-in and email.
//!
//! Logs and telemetry are read once, when the dialog opens. Each one the
//! user checks shows in full, and Send files exactly that text.

use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use serde::Deserialize;
use serde_json::Value;
use tauri_plugin_gpui::gpui::{
  self, div, prelude::*, Context, Entity, FocusHandle, FontWeight, SharedString, Subscription,
  Window,
};
use treq_ui::SelectorExt as _;

use super::{
  workspace_data::WorkspaceHost, workspace_dialog_data::WorkspaceDialogHost,
  workspace_modal::press, ActionSink,
};
use crate::core::{
  auth::sign_in_url,
  supabase::desktop_env,
  support::{self, Source, Ticket, SUPPORT_EMAIL},
};
use crate::gpui_shell::{
  native::{NativeEvent, ToastTone},
  theme,
  ui::{self, radius, zpx, Button, TextSize, Variant},
};
use crate::result_ext::ResultExt;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SupportRoute {}

/// The app log lines, read in the background when the dialog opens.
enum Logs {
  Loading,
  Loaded(Option<String>),
}

pub struct SupportDialog {
  host: Arc<dyn WorkspaceDialogHost>,
  sink: ActionSink,
  dark: bool,
  focus: FocusHandle,
  signed_in: bool,
  input: Option<Entity<TextareaState>>,
  description: String,
  include_logs: bool,
  include_telemetry: bool,
  logs: Logs,
  telemetry: Value,
  pending: bool,
  error: String,
  pub(super) dismissed: bool,
  _subscriptions: Vec<Subscription>,
}

impl SupportDialog {
  pub fn new(
    _route: SupportRoute,
    host: Arc<dyn WorkspaceDialogHost>,
    sink: ActionSink,
    dark: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    let signed_in = host.support_signed_in();
    if signed_in {
      let reader = host.clone();
      cx.spawn(async move |this, cx| {
        let logs = cx
          .background_spawn(async move { reader.support_logs() })
          .await;
        this
          .update(cx, |view, cx| {
            view.logs = Logs::Loaded(logs);
            cx.notify();
          })
          .ignore_closed();
      })
      .detach();
    }
    Self {
      host,
      sink,
      dark,
      focus: cx.focus_handle(),
      signed_in,
      input: None,
      description: String::new(),
      include_logs: false,
      include_telemetry: false,
      logs: Logs::Loading,
      telemetry: support::telemetry(),
      pending: false,
      error: String::new(),
      dismissed: false,
      _subscriptions: Vec::new(),
    }
  }

  pub fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
    if self.dark != dark {
      self.dark = dark;
      cx.notify();
    }
  }

  fn close(&mut self, cx: &mut Context<Self>) {
    self.dismissed = true;
    press(&self.sink, "supportTicket.close", cx);
    cx.notify();
  }

  fn open(&mut self, url: String, cx: &mut Context<Self>) {
    let host = self.host.clone();
    cx.background_spawn(async move { host.open_url(&url) })
      .detach();
    self.close(cx);
  }

  /// What Send files: the attachments exactly as the previews show them.
  fn ticket(&self) -> Ticket {
    let logs = match &self.logs {
      Logs::Loaded(logs) if self.include_logs => logs.clone(),
      _ => None,
    };
    Ticket {
      source: Source::App,
      body: self.description.trim().to_string(),
      logs,
      telemetry: self.include_telemetry.then(|| self.telemetry.clone()),
    }
  }

  fn submit(&mut self, cx: &mut Context<Self>) {
    if self.pending || self.description.trim().is_empty() {
      return;
    }
    self.pending = true;
    self.error.clear();
    cx.notify();
    let (host, ticket) = (self.host.clone(), self.ticket());
    cx.spawn(async move |this, cx| {
      let result = cx
        .background_spawn({
          let host = host.clone();
          async move { host.file_support_ticket(&ticket) }
        })
        .await;
      this
        .update(cx, |view, cx| {
          view.pending = false;
          match result {
            Ok(_) => {
              WorkspaceHost::notify(
                &*view.host,
                NativeEvent::Toast {
                  title: "Support ticket sent".into(),
                  description: "We'll reply to your account's email.".into(),
                  tone: ToastTone::Success,
                  action: None,
                },
              );
              view.close(cx);
            }
            Err(error) => view.error = error,
          }
          cx.notify();
        })
        .ignore_closed();
    })
    .detach();
  }

  fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
    if let Some(input) = &self.input {
      return input.clone();
    }
    let input = cx.new(|cx| {
      TextareaState::new(window, cx)
        .auto_grow(5, 12)
        .placeholder("What happened, and what did you expect?")
    });
    input.update(cx, |input, cx| input.focus(window, cx));
    self
      ._subscriptions
      .push(cx.subscribe(&input, |view, input, event: &InputEvent, cx| {
        if let InputEvent::Change = event {
          view.description = input.read(cx).value().to_string();
          cx.notify();
        }
      }));
    self.input = Some(input.clone());
    input
  }

  fn signed_out(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
    let p = theme::palette(self.dark);
    let web = desktop_env().web_url.clone();
    ui::Dialog::new("support-dialog", &p)
      .overlay(window.viewport_size())
      .width(480.)
      .title("Contact support")
      .child(
        div().py_2().child(
          label("support-signed-out", support::signed_out_message().into())
            .text_color(p.muted_foreground),
        ),
      )
      .focus(&self.focus)
      .on_close(ui::handler(cx, |view, _, cx| view.close(cx)))
      .footer([
        Button::new("support-email", &p)
          .variant(Variant::Outline)
          .label("Email support")
          .on_click(cx.listener(|view, _, _, cx| view.open(format!("mailto:{SUPPORT_EMAIL}"), cx)))
          .into_any_element(),
        Button::new("support-sign-in", &p)
          .label("Sign in")
          .on_click(cx.listener(move |view, _, _, cx| view.open(sign_in_url(&web), cx)))
          .into_any_element(),
      ])
      .into_any_element()
  }
}

/// Body text the screen tests find by its words.
fn label(id: &'static str, text: SharedString) -> impl Styled + IntoElement {
  ui::text(div(), TextSize::Sm)
    .id(id)
    .role(gpui::Role::Label)
    .aria_label(text.clone())
    .test_support()
    .child(text)
}

/// A read-only box with the exact text an attachment sends.
fn preview(
  id: &'static str,
  label: &'static str,
  text: SharedString,
  p: &theme::Palette,
) -> gpui::Div {
  div().child(
    div()
      .id(id)
      .selector(id)
      .role(gpui::Role::Group)
      .aria_label(label)
      .max_h(zpx(160.))
      .overflow_y_scroll()
      .p_2()
      .border_1()
      .border_color(p.border)
      .rounded(radius::MD)
      .bg(p.muted)
      .child(
        ui::text(div(), TextSize::Code)
          .id(SharedString::from(format!("{id}-text")))
          .role(gpui::Role::Label)
          .aria_label(text.clone())
          .test_support()
          .font_family(theme::MONO_FONT)
          .whitespace_normal()
          .child(text),
      ),
  )
}

impl Render for SupportDialog {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    if self.dismissed {
      return div().into_any_element();
    }
    if !self.signed_in {
      return self.signed_out(window, cx);
    }
    let p = theme::palette(self.dark);
    let input = self.input(window, cx);
    let blank = self.description.trim().is_empty();
    let pending = self.pending;
    let logs_text: SharedString = match &self.logs {
      Logs::Loading => "Reading the log…".into(),
      Logs::Loaded(None) => "The app has written no log lines yet.".into(),
      Logs::Loaded(Some(text)) => text.clone().into(),
    };
    let telemetry_text: SharedString = serde_json::to_string_pretty(&self.telemetry)
      .unwrap_or_default()
      .into();
    ui::Dialog::new("support-dialog", &p)
      .overlay(window.viewport_size())
      .width(560.)
      .title("Contact support")
      .description("Describe the problem. Attach logs or telemetry if you choose; you see exactly what is sent.")
      .focus(&self.focus)
      .on_close(ui::handler(cx, |view, _, cx| view.close(cx)))
      .child(
        div()
          .flex()
          .flex_col()
          .gap_3()
          .py_4()
          .child(
            ui::text(div(), TextSize::Sm)
              .font_weight(FontWeight::MEDIUM)
              .child("Description"),
          )
          .child(
            div()
              .selector("support-description")
              .min_h(zpx(100.))
              .child(ui::text(Textarea::new(&input), TextSize::Sm)),
          )
          .child(
            ui::text(ui::Checkbox::new("support-include-logs", &p), TextSize::Sm)
              .checked(self.include_logs)
              .label("Include recent logs")
              .on_click(cx.listener(|view, _, _, cx| {
                view.include_logs = !view.include_logs;
                cx.notify();
              })),
          )
          .when(self.include_logs, |this| {
            this.child(preview("support-logs-preview", "Logs to send", logs_text, &p))
          })
          .child(
            ui::text(ui::Checkbox::new("support-include-telemetry", &p), TextSize::Sm)
              .checked(self.include_telemetry)
              .label("Include telemetry")
              .on_click(cx.listener(|view, _, _, cx| {
                view.include_telemetry = !view.include_telemetry;
                cx.notify();
              })),
          )
          .when(self.include_telemetry, |this| {
            this.child(preview(
              "support-telemetry-preview",
              "Telemetry to send",
              telemetry_text,
              &p,
            ))
          })
          .when(!self.error.is_empty(), |this| {
            this.child(label("support-error", self.error.clone().into()).text_color(p.destructive))
          }),
      )
      .footer([Button::new("support-send", &p)
        .disabled(pending || blank)
        .label(if pending { "Sending…" } else { "Send" })
        .on_click(cx.listener(|view, _, _, cx| view.submit(cx)))
        .into_any_element()])
      .into_any_element()
  }
}
