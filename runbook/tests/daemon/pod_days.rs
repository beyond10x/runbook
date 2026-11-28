//! A run's pod time per UTC day (story `pod-time-is-booked-per-utc-day`; `docs/daemon-api.md`, "Pod time"): the run
//! event `runbook.route-pod-time` holds `days`, one entry for each UTC day in which the run used the pod, each computed
//! as the day's cap figure `pod_booked_micro_usd` computes it; and the rows of the runs views and of the view `run`
//! answer `pod_time` for a live run, up to the daemon's clock.
//!
//! In process, on a test clock (`SetClock`, set and never slept on), with the stub runtime and the stand-in gateway of
//! `route_wake` on loopback: no model is called, nothing leaves loopback.

use super::route_wake::{answer, daemon_in, detail, priced, records, submit_held, until_state, Gateway};
use runbook::api::{self, routes};
use runbook::clock::SetClock;
use runbook::commands::{Daemon, SubmitRun};
use runbook::runtime::Autonomy;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

const POD_TIME: &str = "runbook.route-pod-time";

fn day(day: &str, pod_millis: u64, share_millis: u64, cost: u64) -> Value {
    json!({"day": day, "pod_millis": pod_millis, "share_millis": share_millis, "cost_micro_usd": cost})
}

fn ready_daemon(tag: &str, wake: Value, at: &str) -> (Daemon, Arc<SetClock>, Gateway) {
    let gw = Gateway::start("ready", (202, json!({})));
    let clock = Arc::new(SetClock::at(at).unwrap());
    let d = daemon_in(&super::state::scratch(tag), &gw, wake, clock.clone());
    (d, clock, gw)
}

/// The daemon served over HTTP in this process, on a port of 127.0.0.1.
fn serve(d: &Daemon) -> (tokio::runtime::Runtime, SocketAddr) {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    let daemon = d.clone();
    rt.spawn(async move {
        let _ = api::serve(listener, daemon, None, std::future::pending()).await;
    });
    (rt, addr)
}

fn view(addr: SocketAddr, name: &str, query: &str) -> Vec<Value> {
    let r = super::http::send(addr, "GET", &format!("{}?{query}", routes::view_path(name)), &[], None);
    assert_eq!(r.status, 200, "{name}: {}", r.text());
    r.json()["rows"].as_array().unwrap().clone()
}

/// A run on the ready pod from 23:30 to 00:30 UTC at 3.00 USD per hour books two days of 30 minutes, 1.50 USD each,
/// and its total stays the whole hour.
#[test]
fn a_run_across_midnight_books_one_day_entry_for_each_utc_day() {
    let (d, clock, gw) = ready_daemon("pod-days-midnight", priced(10_000_000, 500_000), "2026-11-27T23:30:00Z");
    let run = submit_held(&d, "qwen");
    clock.set("2026-11-28T00:30:00Z");
    assert_eq!(answer(&d, &run)["outcome"], "done");
    let days = vec![day("2026-11-27", 1_800_000, 1_800_000, 1_500_000), day("2026-11-28", 1_800_000, 1_800_000, 1_500_000)];
    let want = json!({"route": "qwen", "pod_millis": 3_600_000, "share_millis": 3_600_000, "price_per_hour_micro_usd": 3_000_000, "cost_micro_usd": 3_000_000, "days": days});
    assert_eq!(records(&d, &run, POD_TIME), vec![want]);
    gw.no_call();
}

/// A run inside one UTC day has one day entry, equal to its total.
#[test]
fn a_run_inside_one_day_has_one_day_entry_equal_to_its_total() {
    let (d, clock, gw) = ready_daemon("pod-days-one", priced(10_000_000, 500_000), "2026-11-27T10:00:00Z");
    let run = submit_held(&d, "qwen");
    clock.set("2026-11-27T10:20:00Z");
    answer(&d, &run);
    let rec = records(&d, &run, POD_TIME);
    assert_eq!(rec.len(), 1, "{rec:?}");
    assert_eq!(rec[0]["days"], json!([day("2026-11-27", 1_200_000, 1_200_000, 1_000_000)]), "{rec:?}");
    for key in ["pod_millis", "share_millis", "cost_micro_usd"] {
        assert_eq!(rec[0]["days"][0][key], rec[0][key], "{key}: {rec:?}");
    }
    gw.no_call();
}

/// Two runs of one route that overlap across midnight, read through HTTP only. Run A uses the pod from 23:00 to 00:30,
/// run B from 23:30 to 01:00, at 3.00 USD per hour.
///
/// Day 1 (2026-11-27): A alone 23:00-23:30 (1,800,000 ms), both 23:30-24:00 (1,800,000 ms, 900,000 each): A 2,700,000 ms
/// = 2,250,000 micro-USD, B 900,000 ms = 750,000; 3,000,000 together. The view is read at 23:59:59.999, while both runs
/// live, so its window misses the day's last millisecond: the piece 23:30-23:59:59.999 is 1,799,999 ms, 900,000 to A
/// (first submitted) and 899,999 to B, whose cost ceil(899,999 * 3,000,000 / 3,600,000) = ceil(749,999.17) = 750,000 is
/// the same. The tolerance of that read is 0 for these inputs: the rounding up absorbs the millisecond.
///
/// Day 2 (2026-11-28), read at its end after both runs ended: both 00:00-00:30 (900,000 each), B alone 00:30-01:00: A
/// 900,000 ms = 750,000, B 2,700,000 ms = 2,250,000; 3,000,000 together.
#[test]
fn the_days_cap_figure_equals_the_sum_of_the_runs_day_entries() {
    let (d, clock, gw) = ready_daemon("pod-days-sum", priced(100_000_000, 500_000), "2026-11-27T23:00:00Z");
    let (rt, addr) = serve(&d);
    let pod_booked = || view(addr, "routes", "").into_iter().find(|r| r["route"] == "qwen").unwrap()["pod_booked_micro_usd"].as_u64().unwrap();
    let a = submit_held(&d, "qwen");
    clock.set("2026-11-27T23:30:00Z");
    let b = submit_held(&d, "qwen");
    clock.set("2026-11-27T23:59:59.999Z");
    let day1 = pod_booked();
    clock.set("2026-11-28T00:30:00Z");
    answer(&d, &a);
    clock.set("2026-11-28T01:00:00Z");
    answer(&d, &b);
    clock.set("2026-11-28T23:59:59.999Z");
    let day2 = pod_booked();

    let event = |run: &str| {
        let rows = view(addr, "events", &format!("run_id={run}&after_position=0"));
        let pod: Vec<Value> = rows.into_iter().filter(|e| e["kind"] == POD_TIME).map(|e| e["record"].clone()).collect();
        assert_eq!(pod.len(), 1, "{pod:?}");
        pod[0].clone()
    };
    let (ea, eb) = (event(&a), event(&b));
    let cost_on = |e: &Value, on: &str| e["days"].as_array().unwrap().iter().find(|x| x["day"] == on).unwrap_or_else(|| panic!("no day {on}: {e}"))["cost_micro_usd"].as_u64().unwrap();
    assert_eq!((cost_on(&ea, "2026-11-27"), cost_on(&eb, "2026-11-27")), (2_250_000, 750_000), "{ea} {eb}");
    assert_eq!((cost_on(&ea, "2026-11-28"), cost_on(&eb, "2026-11-28")), (750_000, 2_250_000), "{ea} {eb}");
    assert_eq!(day1, cost_on(&ea, "2026-11-27") + cost_on(&eb, "2026-11-27"), "day 1: {ea} {eb}");
    assert_eq!(day2, cost_on(&ea, "2026-11-28") + cost_on(&eb, "2026-11-28"), "day 2: {ea} {eb}");
    rt.shutdown_background();
    gw.no_call();
}

/// Rounding: the total is rounded up over the whole window, each day entry on its own. At 1,000,900 micro-USD per hour,
/// a run that uses the pod from 23:59:59.000 to 00:00:01.000 (2,000 ms, 1,000 ms on each day) books
/// ceil(1,000 * 1,000,900 / 3,600,000) = ceil(278.03) = 279 on each day and ceil(2,000 * 1,000,900 / 3,600,000) =
/// ceil(556.06) = 557 in total: the two entries sum to 558, 1 above the total.
#[test]
fn each_day_entry_is_rounded_up_on_its_own_and_may_sum_above_the_total() {
    let (d, clock, gw) = ready_daemon("pod-days-round", json!({"price_per_hour_micro_usd": 1_000_900}), "2026-11-27T23:59:59Z");
    let run = submit_held(&d, "qwen");
    clock.set("2026-11-28T00:00:01Z");
    answer(&d, &run);
    let days = vec![day("2026-11-27", 1_000, 1_000, 279), day("2026-11-28", 1_000, 1_000, 279)];
    let want = json!({"route": "qwen", "pod_millis": 2_000, "share_millis": 2_000, "price_per_hour_micro_usd": 1_000_900, "cost_micro_usd": 557, "days": days});
    assert_eq!(records(&d, &run, POD_TIME), vec![want]);
    gw.no_call();
}

fn submit_keyed(d: &Daemon, route: &str, key: &str) -> String {
    let o = d.submit_run(SubmitRun { runbook_id: "held".into(), intake: "x".into(), autonomy: Some(Autonomy::A5), decider: Some("model".into()), model_route: Some(route.into()), serial_key: Some(key.into()), ..SubmitRun::default() }).unwrap();
    assert_eq!(o.name, "submitted", "{o:?}");
    o.run_id.unwrap()
}

fn runs_row(d: &Daemon, run: &str) -> Value {
    d.runs().into_iter().find(|r| r["run_id"] == run).unwrap_or_else(|| panic!("no row {run}"))
}

/// The row of a live run answers its pod time so far: it grows as the clock moves, the runs view and the view `run`
/// answer the same, and at the instant the run ends it equals the event (less the price, which no row carries). A run
/// that ended, one that has not started (it waits on its serial key) and one that takes no priced route answer none.
#[test]
fn a_live_runs_row_answers_its_pod_time_so_far() {
    let (d, clock, gw) = ready_daemon("pod-days-row", priced(100_000_000, 500_000), "2026-11-27T23:50:00Z");
    let live = submit_keyed(&d, "qwen", "k");
    until_state(&d, &live, "WaitingOnDecision");
    let waits = submit_keyed(&d, "qwen", "k");
    assert_eq!(until_state(&d, &waits, "WaitingOnKey")["state"], "WaitingOnKey");
    let hosted = submit_held(&d, "claude");

    clock.set("2026-11-27T23:55:00Z");
    let at_5 = runs_row(&d, &live)["pod_time"].clone();
    assert_eq!(at_5, json!([{"route": "qwen", "pod_millis": 300_000, "share_millis": 300_000, "cost_micro_usd": 250_000, "days": [day("2026-11-27", 300_000, 300_000, 250_000)]}]));
    assert_eq!(detail(&d, &live)["pod_time"], at_5, "the view run answers otherwise");

    clock.set("2026-11-28T00:10:00Z");
    let row = runs_row(&d, &live);
    let at_20 = row["pod_time"].clone();
    let days = [day("2026-11-27", 600_000, 600_000, 500_000), day("2026-11-28", 600_000, 600_000, 500_000)];
    assert_eq!(at_20, json!([{"route": "qwen", "pod_millis": 1_200_000, "share_millis": 1_200_000, "cost_micro_usd": 1_000_000, "days": days}]));
    assert_eq!(detail(&d, &live)["pod_time"], at_20);
    super::openapi::check_row("Runs", &row);
    super::openapi::check_row("RunDetail", &detail(&d, &live));
    for (name, run) in [("waits on its key", &waits), ("takes no priced route", &hosted)] {
        assert!(runs_row(&d, run).get("pod_time").is_none(), "a run that {name} answers pod_time: {}", runs_row(&d, run));
        assert!(detail(&d, run).get("pod_time").is_none(), "a run that {name} answers pod_time in the view run");
    }

    // ended at that instant, its event holds what the row answered
    answer(&d, &live);
    let mut event = records(&d, &live, POD_TIME)[0].clone();
    event.as_object_mut().unwrap().remove("price_per_hour_micro_usd");
    assert_eq!(json!([event]), at_20);
    assert!(runs_row(&d, &live).get("pod_time").is_none(), "an ended run answers pod_time: {}", runs_row(&d, &live));
    assert!(detail(&d, &live).get("pod_time").is_none());
    gw.no_call();
}

/// The view `runs` with 50 live runs on one priced route, read over HTTP across midnight (two days each), answers in
/// under 200 ms.
#[test]
fn the_runs_view_with_50_live_priced_runs_answers_within_200_ms() {
    let (d, clock, gw) = ready_daemon("pod-days-50", priced(100_000_000, 500_000), "2026-11-27T23:50:00Z");
    let runs: Vec<String> = (0..50).map(|_| submit_held(&d, "qwen")).collect();
    clock.set("2026-11-28T00:10:00Z");
    let (rt, addr) = serve(&d);
    let _ = view(addr, "runs", "");
    let mut best = u128::MAX;
    let mut rows = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        rows = view(addr, "runs", "");
        best = best.min(t.elapsed().as_millis());
    }
    eprintln!("runs view, 50 live priced runs: best of 3 {best} ms");
    assert_eq!(rows.iter().filter(|r| r.get("pod_time").is_some()).count(), runs.len());
    assert!(best < 200, "the view runs took {best} ms");
    rt.shutdown_background();
    gw.no_call();
}
