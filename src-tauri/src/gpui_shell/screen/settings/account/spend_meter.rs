//! The spend meter on the Account tab's cap row: this period's cloud spend
//! against the cap, where "now" sits in the period, and whether the spend
//! is on pace to reach the cap before the period resets.
//!
//! The period starts at `SpendStatus::month_start` (the Stripe billing
//! period, else the UTC calendar month) and lasts one calendar month.

use crate::core::cloud_catalog::{SpendState, SpendStatus};
use chrono::{DateTime, Datelike, Duration, Months, TimeZone, Utc};

/// The meter as drawn: every string is ready to show.
#[derive(Debug, Clone, PartialEq)]
pub struct SpendMeter {
  /// "On track. You should reach tomorrow's reset with room to spare."
  pub headline: String,
  /// "Resets Sunday, Nov 1, 12:00 AM".
  pub resets: String,
  /// "$12.35 of $50.00".
  pub amount: String,
  /// "24%".
  pub percent: String,
  /// Spend as a fraction of the cap, 0 to 1.
  pub fill: f32,
  /// Time gone in the period, 0 to 1.
  pub elapsed: f32,
  /// "Now: day 12 of 31".
  pub day: String,
  /// The plan's free allowance as a fraction of the cap, when it has one.
  pub allowance: Option<f32>,
  pub state: SpendState,
}

pub fn spend_meter<Tz: TimeZone>(
  status: &SpendStatus,
  allowance_usd: Option<f64>,
  now: DateTime<Tz>,
) -> SpendMeter
where
  Tz::Offset: std::fmt::Display,
{
  let tz = now.timezone();
  let start = DateTime::parse_from_rfc3339(&status.month_start)
    .map(|t| t.with_timezone(&Utc))
    .unwrap_or_else(|e| {
      log::debug!(
        "Spend window start {:?} unreadable, using the calendar month: {e}",
        status.month_start
      );
      calendar_month_start(now.with_timezone(&Utc))
    });
  let end = start + Months::new(1);
  let period = (end - start).num_seconds().max(1) as f64;
  let gone = ((now.with_timezone(&Utc) - start).num_seconds() as f64).clamp(0., period);
  let days = (period / DAY).round() as i64;
  let day = ((gone / DAY).floor() as i64 + 1).min(days);
  let share = |usd: f64| (usd / status.cap_usd).clamp(0., 1.) as f32;
  let fill = share(status.spent_usd);
  let local = |t: DateTime<Utc>| t.with_timezone(&tz);
  let reset_date = local(end).date_naive();
  let today = now.date_naive();
  let headline = if status.state == SpendState::Capped {
    "Cap reached. Cloud workspaces stay stopped until you raise the cap or it resets.".to_string()
  } else {
    // Below a day in, the pace is a guess: extrapolate from one day.
    let paced = status.spent_usd / gone.max(DAY) * period;
    if status.spent_usd > 0. && paced >= status.cap_usd {
      let reach = start + Duration::seconds((status.cap_usd / status.spent_usd * gone) as i64);
      format!(
        "At this pace you'll reach the cap around {}, before it resets.",
        local(reach).format("%b %-d")
      )
    } else {
      let reset = if reset_date == today {
        "today's reset".to_string()
      } else if Some(reset_date) == today.succ_opt() {
        "tomorrow's reset".to_string()
      } else {
        format!("the {} reset", local(end).format("%b %-d"))
      };
      format!("On track. You should reach {reset} with room to spare.")
    }
  };
  SpendMeter {
    headline,
    resets: format!("Resets {}", local(end).format("%A, %b %-d, %-I:%M %p")),
    amount: format!("${:.2} of ${:.2}", status.spent_usd, status.cap_usd),
    percent: format!("{}%", (fill * 100.).floor()),
    fill,
    elapsed: (gone / period) as f32,
    day: format!("Now: day {day} of {days}"),
    allowance: allowance_usd.map(share),
    state: status.state,
  }
}

const DAY: f64 = 86_400.;

fn calendar_month_start(now: DateTime<Utc>) -> DateTime<Utc> {
  Utc
    .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
    .single()
    .unwrap_or(now)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn status(cap: f64, spent: f64, start: &str, state: SpendState) -> SpendStatus {
    SpendStatus {
      cap_usd: cap,
      spent_usd: spent,
      month_start: start.into(),
      state,
    }
  }

  fn at(t: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(t).unwrap().with_timezone(&Utc)
  }

  const OCT: &str = "2026-10-01T00:00:00+00:00";

  #[test]
  fn shows_spend_and_time_through_a_calendar_month() {
    let m = spend_meter(
      &status(50., 12.345, OCT, SpendState::Ok),
      None,
      at("2026-10-12T12:00:00Z"),
    );
    assert_eq!(m.amount, "$12.35 of $50.00");
    assert_eq!(m.percent, "24%");
    assert!((m.fill - 0.2469).abs() < 1e-4);
    assert!((m.elapsed - 11.5 / 31.).abs() < 1e-4);
    assert_eq!(m.day, "Now: day 12 of 31");
    assert_eq!(m.resets, "Resets Sunday, Nov 1, 12:00 AM");
    assert_eq!(
      m.headline,
      "On track. You should reach the Nov 1 reset with room to spare."
    );
    assert_eq!(m.allowance, None);
    assert_eq!(m.state, SpendState::Ok);
  }

  #[test]
  fn names_tomorrows_reset_on_the_last_day() {
    let m = spend_meter(
      &status(50., 15., OCT, SpendState::Ok),
      None,
      at("2026-10-31T10:00:00Z"),
    );
    assert_eq!(m.day, "Now: day 31 of 31");
    assert_eq!(
      m.headline,
      "On track. You should reach tomorrow's reset with room to spare."
    );
  }

  #[test]
  fn warns_when_the_pace_reaches_the_cap_before_the_reset() {
    // $30 in 10 days is $3 a day: $50 on Oct 17.
    let m = spend_meter(
      &status(50., 30., OCT, SpendState::Ok),
      None,
      at("2026-10-11T00:00:00Z"),
    );
    assert_eq!(
      m.headline,
      "At this pace you'll reach the cap around Oct 17, before it resets."
    );
  }

  #[test]
  fn does_not_extrapolate_from_the_first_hours() {
    let m = spend_meter(
      &status(50., 1., OCT, SpendState::Ok),
      None,
      at("2026-10-01T01:00:00Z"),
    );
    assert_eq!(m.day, "Now: day 1 of 31");
    assert!(m.headline.starts_with("On track."), "{}", m.headline);
  }

  #[test]
  fn a_reached_cap_fills_the_bar_and_says_so() {
    let m = spend_meter(
      &status(50., 50.2, OCT, SpendState::Capped),
      None,
      at("2026-10-20T00:00:00Z"),
    );
    assert_eq!(m.fill, 1.);
    assert_eq!(m.percent, "100%");
    assert_eq!(
      m.headline,
      "Cap reached. Cloud workspaces stay stopped until you raise the cap or it resets."
    );
  }

  #[test]
  fn a_stripe_period_resets_a_month_after_it_starts() {
    let m = spend_meter(
      &status(50., 5., "2026-10-15T13:00:00+00:00", SpendState::Ok),
      None,
      at("2026-10-16T14:00:00Z"),
    );
    assert_eq!(m.resets, "Resets Sunday, Nov 15, 1:00 PM");
    assert_eq!(m.day, "Now: day 2 of 31");
  }

  #[test]
  fn an_unreadable_start_falls_back_to_the_calendar_month() {
    let m = spend_meter(
      &status(50., 5., "", SpendState::Ok),
      None,
      at("2026-10-12T12:00:00Z"),
    );
    assert_eq!(m.day, "Now: day 12 of 31");
    assert_eq!(m.resets, "Resets Sunday, Nov 1, 12:00 AM");
  }

  #[test]
  fn marks_the_free_allowance_against_the_cap() {
    let s = status(50., 5., OCT, SpendState::Ok);
    let now = at("2026-10-12T00:00:00Z");
    assert_eq!(spend_meter(&s, Some(10.), now).allowance, Some(0.2));
    assert_eq!(spend_meter(&s, Some(80.), now).allowance, Some(1.));
  }
}
