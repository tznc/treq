//! The Account tab's Teams section (the web dashboard's `TeamTab`).

use gpui::TestAppContext;
use gpui_testing_library::prelude::*;

use super::*;
use crate::core::{supabase::ApiError, teams::TeamData};
use settings::{InviteRow, MemberRow, OrgCard, TeamSection};

/// Ada in Acme as `role`, with Bob, a pending invite for Cy, and Team.
fn acme(role: &str) -> TeamData {
  let membership = |user: &str, role: &str| {
    serde_json::from_value(serde_json::json!({
      "org_id": "o1", "user_id": user, "role": role,
      "organizations": { "id": "o1", "name": "Acme" },
    }))
    .unwrap()
  };
  TeamData {
    user_id: "u1".into(),
    memberships: vec![membership("u1", role), membership("u2", "admin")],
    profiles: serde_json::from_value(serde_json::json!([
      { "id": "u1", "email": "ada@example.com", "full_name": "Ada" },
      { "id": "u2", "email": "bob@example.com", "full_name": null },
    ]))
    .unwrap(),
    invites: serde_json::from_value(serde_json::json!([
      { "id": "i1", "org_id": "o1", "email": "cy@example.com", "expires_at": "2026-11-16T12:00:00Z" },
    ]))
    .unwrap(),
    subscriptions: serde_json::from_value(serde_json::json!([
      { "owner_id": "o1", "status": "active", "current_period_end": null, "cancel_at_period_end": false },
    ]))
    .unwrap(),
    // Ada may own a team; no owner of Acme is flagged, so its invites
    // follow the `teams` build flag.
    can_own_team: true,
  }
}

fn team_section(
  cx: &mut TestAppContext,
  team: Result<TeamData, ApiError>,
) -> (Harness, TeamSection) {
  let host = Arc::new(FakeHost {
    team: Some(team),
    ..FakeHost::default()
  });
  let mut h = signed_in_as_ada(cx, host);
  let section = match drawn_settings(&mut h).account {
    Some(settings::AccountTab::SignedIn(signed_in)) => signed_in.team.expect("team section"),
    other => panic!("signed in: {other:?}"),
  };
  (h, section)
}

#[gpui::test]
fn an_owner_sees_the_team_its_members_seats_and_invites(cx: &mut TestAppContext) {
  let (mut h, section) = team_section(cx, Ok(acme("owner")));
  assert_eq!(
    section,
    TeamSection::Loaded(vec![OrgCard {
      id: "o1".into(),
      name: "Acme".into(),
      role: "Owner",
      plan: "Team · Active".into(),
      renews: None,
      seats: "2 of 5 included".into(),
      members: vec![
        MemberRow {
          user_id: "u1".into(),
          name: "Ada (you)".into(),
          email: Some("ada@example.com".into()),
          role: "Owner",
          admin_toggle: None,
          removable: false,
        },
        MemberRow {
          user_id: "u2".into(),
          name: "bob@example.com".into(),
          email: Some("bob@example.com".into()),
          role: "Admin",
          admin_toggle: Some("Remove admin"),
          removable: true,
        },
      ],
      invites: Some(vec![InviteRow {
        id: "i1".into(),
        email: "cy@example.com".into(),
        expires: "Expires Nov 16, 2026".into(),
        link: None,
      }]),
      invite_draft: Some(String::new()),
      pending: false,
      error: None,
    }])
  );
  let screen = h.rendered();
  let org = screen.get_by_role(by::role(gpui::Role::Group).name("Acme"));
  within(&org).get_by_role(by::role(gpui::Role::ListItem).name("cy@example.com"));
}

#[gpui::test]
fn a_member_sees_the_member_count_and_no_invites(cx: &mut TestAppContext) {
  let (_, section) = team_section(cx, Ok(acme("member")));
  let TeamSection::Loaded(orgs) = section else {
    panic!("loaded: {section:?}");
  };
  assert_eq!(orgs[0].role, "Member");
  assert_eq!(orgs[0].seats, "2 members");
  assert_eq!(orgs[0].invites, None);
}

#[gpui::test]
fn extra_seats_are_priced(cx: &mut TestAppContext) {
  let mut team = acme("owner");
  for n in 3..=7 {
    let mut extra = team.memberships[1].clone();
    extra.user_id = format!("u{n}");
    team.memberships.push(extra);
  }
  let (_, section) = team_section(cx, Ok(team));
  let TeamSection::Loaded(orgs) = section else {
    panic!("loaded: {section:?}");
  };
  assert_eq!(
    orgs[0].seats,
    "7 of 5 included, 2 extra at US$8 per month each"
  );
}

#[gpui::test]
fn a_team_that_fails_to_load_says_so(cx: &mut TestAppContext) {
  let (_, section) = team_section(cx, Err(ApiError::new("network", "offline")));
  assert_eq!(
    section,
    TeamSection::Failed("Couldn't load your teams. Reopen Settings to try again.".into())
  );
}

fn signed_in(h: &mut Harness) -> settings::SignedIn {
  match drawn_settings(h).account {
    Some(settings::AccountTab::SignedIn(signed_in)) => *signed_in,
    other => panic!("signed in: {other:?}"),
  }
}

/// Without a team that has Team, the page offers it (`GetTeamCard`); the
/// website creates the team and takes the payment.
#[gpui::test]
fn a_user_without_team_is_offered_it(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost {
    team: Some(Ok(TeamData {
      user_id: "u1".into(),
      can_own_team: true,
      ..TeamData::default()
    })),
    ..FakeHost::default()
  });
  let mut h = signed_in_as_ada(cx, host.clone());
  assert!(signed_in(&mut h).team_upsell);
  h.click("team-start");
  h.click("team-compare");
  h.cx.run_until_parked();
  assert_eq!(
    host.writes(),
    [
      "open http://localhost:3001/dashboard",
      "open http://localhost:3001/pricing#feature-comparison",
    ]
  );
}

#[gpui::test]
fn a_member_of_a_team_with_team_is_not_offered_it(cx: &mut TestAppContext) {
  let (mut h, _) = team_section(cx, Ok(acme("member")));
  assert!(!signed_in(&mut h).team_upsell);
  assert!(h
    .rendered()
    .query_by_role(by::role(gpui::Role::Group).name("Team plan"))
    .is_none());
}

#[gpui::test]
fn a_team_without_a_subscription_still_gets_the_offer(cx: &mut TestAppContext) {
  let mut team = acme("owner");
  team.subscriptions.clear();
  let (mut h, _) = team_section(cx, Ok(team));
  assert!(signed_in(&mut h).team_upsell);
}

/// `SubscriptionTab`'s notes for a failed payment and a cancellation.
#[gpui::test]
fn the_subscription_explains_a_failed_payment_and_a_cancellation(cx: &mut TestAppContext) {
  let mut h = signed_in_as_ada(cx, Arc::new(FakeHost::default()));
  assert_eq!(signed_in(&mut h).billing_note, None);
  h.set_account(account_state(serde_json::json!({
    "user": ada(),
    "subscription": { "plan": "pro", "status": "past_due", "currentPeriodEnd": "2026-11-01T12:00:00Z" },
  })));
  assert_eq!(
    signed_in(&mut h).billing_note.as_deref(),
    Some("Your last payment failed. Update your payment method to keep Pro.")
  );
  h.set_account(account_state(serde_json::json!({
    "user": ada(),
    "subscription": { "plan": "pro", "status": "canceled", "currentPeriodEnd": "2026-11-01T12:00:00Z" },
  })));
  assert_eq!(
    signed_in(&mut h).billing_note.as_deref(),
    Some("Your subscription is set to cancel. Pro stays on until 11/1/2026.")
  );
}

/// Ada's team as `role`, with the organizations function answering
/// `reply`.
fn acting_as(
  cx: &mut TestAppContext,
  role: &str,
  reply: Result<serde_json::Value, ApiError>,
) -> (Harness, Arc<FakeHost>) {
  let host = Arc::new(FakeHost {
    team: Some(Ok(acme(role))),
    organization_reply: Some(reply),
    ..FakeHost::default()
  });
  let h = signed_in_as_ada(cx, host.clone());
  (h, host)
}

fn org(h: &mut Harness) -> OrgCard {
  match signed_in(h).team {
    Some(TeamSection::Loaded(mut orgs)) => orgs.remove(0),
    other => panic!("loaded: {other:?}"),
  }
}

fn sent(body: serde_json::Value) -> String {
  format!("organizations {body}")
}

/// An invite answers with its accept link once (the server keeps only a
/// hash): it shows on the invite's row until copied.
#[gpui::test]
fn an_owner_invites_by_email_and_copies_the_link(cx: &mut TestAppContext) {
  let url = "https://treq.dev/invite#invite=abc";
  let (mut h, host) = acting_as(
    cx,
    "owner",
    Ok(serde_json::json!({ "invite": { "id": "i1" }, "accept_url": url })),
  );
  settings_act(
    &mut h,
    field("teams.inviteEmail.o1", "cy@example.com".into()),
  );
  settings_act(&mut h, press("teams.invite.o1"));
  assert_eq!(
    host.writes(),
    [sent(serde_json::json!({
      "action": "invite", "organization_id": "o1", "email": "cy@example.com",
    }))]
  );
  let card = org(&mut h);
  assert_eq!(card.invite_draft.as_deref(), Some(""));
  assert_eq!(card.invites.unwrap()[0].link.as_deref(), Some(url));
  settings_act(&mut h, press("teams.copy.i1"));
  assert_eq!(h.clipboard().as_deref(), Some(url));
}

#[gpui::test]
fn an_owner_revokes_an_invite_and_toggles_admin(cx: &mut TestAppContext) {
  let (mut h, host) = acting_as(cx, "owner", Ok(serde_json::json!({})));
  settings_act(&mut h, press("teams.revoke.i1"));
  settings_act(&mut h, press("teams.role.o1.u2"));
  assert_eq!(
    host.writes(),
    [
      sent(serde_json::json!({ "action": "revoke_invite", "invite_id": "i1" })),
      sent(serde_json::json!({
        "action": "set_role", "organization_id": "o1", "user_id": "u2", "role": "member",
      })),
    ]
  );
}

/// Removing a member and leaving lose Team at once, so both confirm first.
#[gpui::test]
fn removing_a_member_asks_first(cx: &mut TestAppContext) {
  let (mut h, host) = acting_as(cx, "owner", Ok(serde_json::json!({})));
  settings_act(&mut h, press("teams.remove.o1.u2"));
  let remove_bob = || by::role(gpui::Role::Dialog).name("Remove bob@example.com?");
  assert!(h.rendered().query_by_role(remove_bob()).is_some());
  assert!(host.writes().is_empty());
  h.click("teams-confirm-dialog-cancel");
  assert!(h.rendered().query_by_role(remove_bob()).is_none());
  settings_act(&mut h, press("teams.remove.o1.u2"));
  h.click("teams-confirm-dialog-confirm");
  assert_eq!(
    host.writes(),
    [sent(serde_json::json!({
      "action": "remove_member", "organization_id": "o1", "user_id": "u2",
    }))]
  );
}

#[gpui::test]
fn a_member_can_leave_but_not_manage(cx: &mut TestAppContext) {
  let (mut h, host) = acting_as(cx, "member", Ok(serde_json::json!({})));
  let card = org(&mut h);
  assert_eq!(card.invite_draft, None);
  assert!(card
    .members
    .iter()
    .all(|m| m.admin_toggle.is_none() && !m.removable));
  settings_act(&mut h, press("teams.leave.o1"));
  h.click("teams-confirm-dialog-confirm");
  assert_eq!(
    host.writes(),
    [sent(
      serde_json::json!({ "action": "leave", "organization_id": "o1" })
    )]
  );
}

#[gpui::test]
fn a_refused_action_shows_why_on_its_team(cx: &mut TestAppContext) {
  let (mut h, _) = acting_as(
    cx,
    "owner",
    Err(ApiError::new("http_400", "That email is already a member.")),
  );
  settings_act(
    &mut h,
    field("teams.inviteEmail.o1", "bob@example.com".into()),
  );
  settings_act(&mut h, press("teams.invite.o1"));
  let card = org(&mut h);
  assert_eq!(
    card.error.as_deref(),
    Some("That email is already a member.")
  );
  assert_eq!(card.invite_draft.as_deref(), Some("bob@example.com"));
}

#[gpui::test]
fn with_teams_off_an_owner_sees_no_invites(cx: &mut TestAppContext) {
  settings::set_test_invites_enabled(false);
  let (mut h, section) = team_section(cx, Ok(acme("owner")));
  let TeamSection::Loaded(orgs) = section else {
    panic!("loaded: {section:?}");
  };
  assert_eq!(orgs[0].role, "Owner");
  assert_eq!(orgs[0].invites, None);
  assert_eq!(orgs[0].invite_draft, None);
  let screen = h.rendered();
  let org = screen.get_by_role(by::role(gpui::Role::Group).name("Acme"));
  assert!(within(&org)
    .query_by_role(by::role(gpui::Role::ListItem).name("cy@example.com"))
    .is_none());
}

#[gpui::test]
fn with_teams_off_invite_actions_send_nothing(cx: &mut TestAppContext) {
  settings::set_test_invites_enabled(false);
  let (mut h, host) = acting_as(cx, "owner", Ok(serde_json::json!({})));
  settings_act(
    &mut h,
    field("teams.inviteEmail.o1", "cy@example.com".into()),
  );
  settings_act(&mut h, press("teams.invite.o1"));
  settings_act(&mut h, press("teams.renew.i1"));
  settings_act(&mut h, press("teams.revoke.i1"));
  assert_eq!(host.writes(), Vec::<String>::new());
}

/// An account an admin has not flagged to own a team is asked to get in
/// touch instead of being sold Team.
#[gpui::test]
fn an_account_that_cannot_own_a_team_is_asked_to_contact_us(cx: &mut TestAppContext) {
  let host = Arc::new(FakeHost::default());
  let mut h = signed_in_as_ada(cx, host.clone());
  let account = signed_in(&mut h);
  assert!(account.team_contact);
  assert!(!account.team_upsell);
  let screen = h.rendered();
  assert!(screen
    .query_by_role(by::role(gpui::Role::Group).name("Team plan"))
    .is_none());
  let card = screen.get_by_role(by::role(gpui::Role::Group).name("Need team features?"));
  let contact = within(&card).get_by_role(by::role(gpui::Role::Button).name("Contact us"));
  screen.user().click(&contact);
  h.cx.run_until_parked();
  assert_eq!(host.writes(), ["open mailto:support@treq.dev"]);
}

#[gpui::test]
fn a_member_who_cannot_own_a_team_is_asked_to_contact_us(cx: &mut TestAppContext) {
  let mut team = acme("member");
  team.can_own_team = false;
  let (mut h, _) = team_section(cx, Ok(team));
  assert!(signed_in(&mut h).team_contact);
}

#[gpui::test]
fn a_flagged_owner_sees_invites_with_teams_off(cx: &mut TestAppContext) {
  settings::set_test_invites_enabled(false);
  let mut team = acme("owner");
  team.profiles[0].can_own_team = true;
  let (_, section) = team_section(cx, Ok(team));
  let TeamSection::Loaded(orgs) = section else {
    panic!("loaded: {section:?}");
  };
  assert_eq!(orgs[0].invites.as_ref().map(Vec::len), Some(1));
  assert_eq!(orgs[0].invite_draft.as_deref(), Some(""));
}
