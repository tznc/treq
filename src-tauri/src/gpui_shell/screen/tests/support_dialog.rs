//! The Help menu's Contact Support dialog: signed out it offers sign-in and
//! email; signed in it files a ticket, previewing every attachment first.

use gpui::{Role, TestAppContext};
use gpui_testing_library::{prelude::*, TextMatch};

use super::*;
use crate::core::support;

const LOGS: &str = "{\"message\":\"agent crashed\"}";

fn support_screen() -> ScreenSnapshot {
  serde_json::from_value(serde_json::json!({
    "kind": "projectHome",
    "dark": false,
    "name": "Checkout",
    "repos": [
      {"path": "/r/web", "label": "web", "homeRef": "main", "missing": false, "workspaces": []},
    ],
    "revision": 1,
    "modal": {"kind": "supportTicket"},
  }))
  .expect("snapshot")
}

fn signed_in() -> Arc<FakeHost> {
  Arc::new(FakeHost {
    support_signed_in: true,
    support_logs: Some(LOGS.into()),
    ..FakeHost::default()
  })
}

fn tickets(host: &FakeHost) -> Vec<String> {
  host
    .writes()
    .into_iter()
    .filter(|w| w.starts_with("support ticket "))
    .collect()
}

/// Signed out, clicks `button` in a fresh dialog; what the host opened.
fn signed_out_click(cx: &mut TestAppContext, button: &str) -> Vec<String> {
  let host = Arc::new(FakeHost::default());
  let mut h = Harness::with_host(cx, support_screen(), host.clone());
  let screen = h.rendered();
  expect(screen.get_by_text(TextMatch::contains(support::SUPPORT_EMAIL))).to_be_visible();
  assert!(screen
    .query_by_role(by::role(Role::Button).name("Send"))
    .is_none());
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name(button)));
  h.cx.run_until_parked();
  host.writes()
}

#[gpui::test]
fn signed_out_it_offers_email_instead_of_a_form(cx: &mut TestAppContext) {
  let writes = signed_out_click(cx, "Email support");
  assert_eq!(writes, ["open mailto:support@treq.dev"]);
}

#[gpui::test]
fn signed_out_it_offers_sign_in(cx: &mut TestAppContext) {
  let writes = signed_out_click(cx, "Sign in");
  assert!(
    writes
      .iter()
      .any(|w| w.ends_with("/sign-in?source=desktop")),
    "{writes:?}"
  );
}

#[gpui::test]
fn send_waits_for_a_description(cx: &mut TestAppContext) {
  let mut h = Harness::with_host(cx, support_screen(), signed_in());
  let screen = h.rendered();
  let send = || screen.get_by_role(by::role(Role::Button).name("Send"));
  expect(send()).to_be_disabled();
  screen.user().keyboard("It froze");
  expect(send()).to_be_enabled();
}

#[gpui::test]
fn nothing_is_attached_unless_checked(cx: &mut TestAppContext) {
  let host = signed_in();
  let mut h = Harness::with_host(cx, support_screen(), host.clone());
  let screen = h.rendered();
  let user = screen.user();
  assert!(screen
    .query_by_text(TextMatch::contains("agent crashed"))
    .is_none());

  user.keyboard("It froze");
  user.click(&screen.get_by_role(by::role(Role::Button).name("Send")));
  h.cx.run_until_parked();

  assert_eq!(tickets(&host), ["support ticket \"It froze\" None None"]);
}

#[gpui::test]
fn checking_an_attachment_previews_exactly_what_is_sent(cx: &mut TestAppContext) {
  let host = signed_in();
  let mut h = Harness::with_host(cx, support_screen(), host.clone());
  h.cx.run_until_parked();
  let screen = h.rendered();
  let user = screen.user();

  user.keyboard("It froze");
  user.click(&screen.get_by_role(by::role(Role::CheckBox).name("Include recent logs")));
  user.click(&screen.get_by_role(by::role(Role::CheckBox).name("Include telemetry")));
  let screen = h.rendered();
  expect(screen.get_by_text(TextMatch::contains("agent crashed"))).to_be_visible();
  let os = format!("\"os\": \"{}\"", std::env::consts::OS);
  expect(screen.get_by_text(TextMatch::contains(os))).to_be_visible();

  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Send")));
  h.cx.run_until_parked();

  assert_eq!(
    tickets(&host),
    [format!(
      "support ticket \"It froze\" Some({LOGS:?}) Some({})",
      support::telemetry()
    )]
  );
}

#[gpui::test]
fn a_failed_send_keeps_the_dialog_open_with_the_error(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    support_signed_in: true,
    failing: vec!["file_support_ticket"],
    ..FakeHost::default()
  });
  let mut h = Harness::with_host(cx, support_screen(), host);
  let screen = h.rendered();
  screen.user().keyboard("It froze");
  screen
    .user()
    .click(&screen.get_by_role(by::role(Role::Button).name("Send")));
  h.cx.run_until_parked();

  let screen = h.rendered();
  expect(screen.get_by_text(TextMatch::contains("send failed"))).to_be_visible();
  expect(screen.get_by_role(by::role(Role::Button).name("Send"))).to_be_enabled();
}
