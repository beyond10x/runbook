//! Adversary cases of story `pod-time-is-booked-per-utc-day`: the `days` of the run event `runbook.route-pod-time` and
//! the member `pod_time` of a live run's row, read against the story's items 2 and 4 and its Acceptance, and against
//! the day's figure `pod_booked_micro_usd` of the view `routes`.
//!
//! In process, on the daemon's test clock (`SetClock`, set and never slept on), with the stub runtime and the stand-in
//! gateway of `route_wake.rs` on loopback: no model call, nothing leaves loopback.

use super::route_wake::{answer, daemon_in, priced, records, route_row, submit_held, Gateway};
use runbook::clock::SetClock;
use runbook::commands::Daemon;
use serde_json::{json, Value};
use std::sync::Arc;

const POD_TIME: &str = "runbook.route-pod-time";

fn runs_row(d: &Daemon, run: &str) -> Value {
    d.runs().into_iter().find(|r| r["run_id"] == run).unwrap_or_else(|| panic!("no row {run}"))
}

fn pod_booked(d: &Daemon) -> u64 {
    route_row(d, "qwen")["pod_booked_micro_usd"].as_u64().unwrap()
}

/// The `cost_micro_usd` of the day entry `on` of a record (the event, or an entry of `pod_time`); 0 when it has none.
fn cost_on(rec: &Value, on: &str) -> u64 {
    rec["days"].as_array().unwrap().iter().find(|x| x["day"] == on).map_or(0, |x| x["cost_micro_usd"].as_u64().unwrap())
}

/// Story item 4: the rows "answer `pod_time` for a live run that has started and takes a managed route with a
/// `price_per_hour_micro_usd`"; the member "is absent for a run that is not live, has not started, or takes no priced
/// managed route". A run read in the millisecond it started has started, is live and takes a priced route: its row
/// answers `pod_time` with 0 ms (as a started run whose pod read not ready does). The row answers none.
#[test]
fn adversary_pod_days_a_run_read_in_the_millisecond_it_started_answers_pod_time() {
    let gw = Gateway::start("ready", (202, json!({})));
    let clock = Arc::new(SetClock::at("2026-11-27T10:00:00Z").unwrap());
    let d = daemon_in(&super::state::scratch("adv-pod-days-start-ms"), &gw, priced(10_000_000, 500_000), clock.clone());
    let run = submit_held(&d, "qwen");
    let row = runs_row(&d, &run);
    assert!(row["started_at"].is_string(), "{row}");
    assert_eq!(row["pod_time"], json!([{"route": "qwen", "pod_millis": 0, "share_millis": 0, "cost_micro_usd": 0, "days": []}]), "{row}");
    gw.no_call();
}

/// `docs/daemon-api.md` (this story): "After the runs of a day ended, the day's figure is the sum over its runs of their
/// `days` entry of that day", with the exception documented beside it (the coordinator's decision): the day's figure is
/// computed at the price the daemon read at its start, so after a restart with another `price_per_hour_micro_usd` it
/// reprices the whole day, while a run's event keeps the price it was booked at. A run books 30 min at 3.00 USD per hour
/// (1.50 USD on its day entry); the daemon is started again the same day with the route's price at 6.00 USD per hour:
/// the day's figure is the day's 30 min at the new price, 3.00 USD, and the run's event still holds 1.50 USD.
#[test]
fn adversary_pod_days_a_restart_with_a_new_price_keeps_the_days_figure_equal_to_its_runs_day_entries() {
    let gw = Gateway::start("ready", (202, json!({})));
    let dir = super::state::scratch("adv-pod-days-price");
    let clock = Arc::new(SetClock::at("2026-11-27T10:00:00Z").unwrap());
    let d = daemon_in(&dir, &gw, priced(1_000_000_000, 500_000), clock.clone());
    let run = submit_held(&d, "qwen");
    clock.set("2026-11-27T10:30:00Z");
    answer(&d, &run);
    let ev = records(&d, &run, POD_TIME)[0].clone();
    assert_eq!(cost_on(&ev, "2026-11-27"), 1_500_000, "{ev}");
    assert_eq!(pod_booked(&d), 1_500_000);
    d.stop();
    drop(d);
    clock.set("2026-11-27T11:00:00Z");
    let mut dearer = priced(1_000_000_000, 500_000);
    dearer["price_per_hour_micro_usd"] = json!(6_000_000);
    let d = daemon_in(&dir, &gw, dearer, clock.clone());
    let ev = records(&d, &run, POD_TIME)[0].clone();
    assert_eq!((cost_on(&ev, "2026-11-27"), ev["price_per_hour_micro_usd"].clone()), (1_500_000, json!(3_000_000)), "the event changed: {ev}");
    // 1,800,000 ms at 6,000,000 micro-USD per hour
    assert_eq!(pod_booked(&d), 3_000_000, "the day's figure is not the day's pod time at the new price");
    gw.no_call();
}
