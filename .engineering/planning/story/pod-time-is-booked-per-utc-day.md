---
format: aep.planning-md/3
id: story:pod-time-is-booked-per-utc-day
kind: story
status: active
title: A run's pod time is booked per UTC day and a live run answers its pod time so far
summary: runbook.route-pod-time gains days (the cap's day arithmetic), and the runs rows answer a live run's pod time up to now
tags:
- consumer-asks-2026-11-28-batch-2
relations:
- informed_by: story:a-managed-route-books-its-pods-measured-time
- depends_on: story:the-routes-row-answers-the-declared-route-keys
scope:
- confidence: cited
  path: docs/daemon-api.md
- confidence: cited
  path: docs/model-routes.md
- confidence: cited
  path: ess/domains/daemon.yaml
- confidence: cited
  path: ess/generated
- confidence: cited
  path: runbook/src/commands.rs
- confidence: inferred
  path: runbook/src/pod_time.rs
- confidence: inferred
  path: runbook/tests/daemon/route_wake.rs
revision: 8
transitions:
- {from: "draft", to: "proposed", at: "2026-11-28T15:25:21Z", actor: "human:operator", revision: 2, executor: "agent:runbook"}
- {from: "proposed", to: "active", at: "2026-11-28T15:39:53Z", actor: "human:operator", revision: 8, executor: "agent:runbook"}
---
## Outcome

A run's pod time is booked per UTC day in its run event, and the runs view answers a live run's pod time so far, so a
client can reconcile the day's cap figure (`pod_booked_micro_usd`) with the runs that made it, and can read what a
running run has used without waiting for its end.

## Context

A consumer repository (a dev operator's dispatcher), 2026-11-28, relayed by the operator session. The event
`runbook.route-pod-time` holds one total per run and route. The day's cap counts the pod's time per UTC day, so a run
that spans midnight UTC cannot be matched to the day's `pod_booked_micro_usd` from the event, and a live run shows no
pod time at all until it ends.

What runbook has on this branch (`276a8b4f`; each line read):

- The event is written by `record_pod_time_locked` (`runbook/src/commands.rs:1182-1199`): per priced managed route of
  the run, `pod_uses` over `[started_at, until)`, the run's share by `crate::pod_time::shares` over the whole window and
  `crate::pod_time::cost(share, price)`; the record is `{route, pod_millis, share_millis, price_per_hour_micro_usd,
  cost_micro_usd}` (`runbook/src/commands.rs:1196`). Its kind constant and record are documented at
  `runbook/src/commands.rs:1032-1034`.
- Its callers write it just before the run's end fact: `cancel_run` (`runbook/src/commands.rs:2125`), `end_run`
  (`runbook/src/commands.rs:2325`) and the orphan path (`runbook/src/commands.rs:3502`), each with `until` the daemon
  clock's now.
- The day's cap figure is `pod_booked` (`runbook/src/commands.rs:1072-1080`): the day window is `[day 00:00 UTC, +86,400,000
  ms)` clipped at now, `pod_uses` over that window, `shares` over that window, `cost` per run, summed. A run's share
  inside a day therefore depends on the window it is split in, not only on the run.
- `pod_uses` (`runbook/src/commands.rs:1051-1068`) returns each run's uses clipped to the window; a live run counts up to
  the window's end, any other run up to its end.
- `shares` cuts at every start and end of a use and at the window's ends; a millisecond a piece cannot split equally goes
  to the runs first in submit order (`runbook/src/pod_time.rs:45-64`). `cost` rounds up per call (`runbook/src/pod_time.rs:65-69`).
- The documented event is `docs/daemon-api.md:431-434`; the day's cap counting is `docs/daemon-api.md:435-439`. ESS names
  the event nowhere (no hit for `route-pod-time` in `ess/domains/daemon.yaml`); the view `routes` carries
  `pod_booked_micro_usd` (`ess/domains/daemon.yaml:489`, `:1936`).
- The rows of the views `runs`, `runs-of-session`, `runs-in-state` and `runs-of-session-in-state` come from `run_rows`
  (`runbook/src/commands.rs:2338-2355`, `:3692-3694`) over `run_row` (`runbook/src/commands.rs:3640-3670`); the view `run`
  builds on `run_row` too (`runbook/src/commands.rs:2365`). `run_row` takes the state and the run only: it has no route
  table, so the change gives the views the daemon's table (`self.inner.policy.routes`, as `record_pod_time_locked`'s
  callers have it).
- A test of pod time across midnight exists for the day figure
  (`runbook/tests/daemon/adversary_route_figures.rs:251-274`); no test reads a day entry of the event.

## What this story does

ESS first (`ess/domains/daemon.yaml`: the view `sdc.daemon.Runs` and the entity `sdc.daemon.Run`, the summary of the
commands that write the event, the `EventKind` summary), then the code, then `docs/daemon-api.md`.

1. One pure function reads a run's pod time per priced managed route it took up to an instant (`until`), built from the
   code of `record_pod_time_locked` and `pod_booked`. The event writer and the views call it, so the event, the views and
   the cap never differ.
2. `runbook.route-pod-time` gains the member `days`: a list, oldest day first, of `{day, pod_millis, share_millis,
   cost_micro_usd}`, one entry for each UTC day (`YYYY-MM-DD`) in which the run's use of the pod has at least 1 ms. An
   entry is computed with the arithmetic of `pod_booked`: the window is `[day 00:00 UTC, day 24:00 UTC)` clipped to the
   run's window `[started_at, until)`, `pod_uses` and `shares` over that window, `cost` at the route's price. The members
   `route`, `pod_millis`, `share_millis`, `price_per_hour_micro_usd` and `cost_micro_usd` stay, and stay computed over the
   whole window as today.
3. Rounding, decided: the total `cost_micro_usd` stays computed over the whole window; each day entry is rounded up on its
   own. The sum of the day entries may exceed the total by at most 1 micro-USD per day entry. The documentation says so.
   The milliseconds differ the same way: the whole-window split and the day split cut the time into pieces differently,
   so the sum of the days' `share_millis` can differ from the total `share_millis` by less than the number of runs that
   shared a piece, for each midnight; the day's figure is the one the cap counts. The documentation says so too.
4. The rows of the four runs views and the view `run` answer `pod_time` for a live run that has started and takes a
   managed route with a `price_per_hour_micro_usd`: a list with one entry per such route, in order of route name, each with
   `route`, `pod_millis`, `share_millis` and `cost_micro_usd` up to the daemon's now (the same function with `until` =
   now), and `days` as in the event. The member is absent for a run that is not live, has not started, or takes no priced
   managed route (an ended run's figures are its event). Each figure is read when the view is asked.
5. `docs/daemon-api.md` (the event at `:431-434`, the day's cap at `:435-439`, the runs rows and the view `run`) and
   `docs/model-routes.md` (the pod-time paragraph at `:395-402`) describe `days` and `pod_time`, the rounding of item 3 and
   that a day entry is the cap's figure.

## Acceptance

Every case uses `Daemon::start_with_clock` with a `SetClock` (`runbook/tests/daemon/route_wake.rs:186-215` is the
harness) and a stand-in gateway on loopback; the clock is set, never slept on. No model call, no money, no network beyond
loopback. Each case runs under 5 s (time it and name it in the report if over).

- A run whose use spans midnight UTC (started 23:30, ended 00:30 the next day, one priced route at 3,000,000 per hour)
  ends with a `runbook.route-pod-time` that has two `days` entries, `2026-11-27` and `2026-11-28`, each 30 minutes, each
  `cost_micro_usd` 1,500,000, and the total `pod_millis` 3,600,000.
- Two runs of one route that overlap across midnight, read through the HTTP surface only (no call of the private
  `pod_booked`): the daemon is built with `Daemon::start_with_clock`; the case reads the view `routes`, member
  `pod_booked_micro_usd` of the route, with the clock set at 23:59:59.999 of day 1 (after the runs' day-1 uses; the
  uses end before that millisecond, so the clipped window of a live run does not cut a use and the equality is exact;
  if a use must run into it, the case states the tolerance) and again on day 2 at its end, after both runs ended.
  After the runs ended, each read figure equals the sum over the two runs of that day's `days` entry
  `cost_micro_usd` of their `runbook.route-pod-time` events (read through the view `events` of each run or the events the case
  already reads), allowing the documented rounding of item 3 only where the case names it.
- A run inside one day has one entry, equal to the total.
- A rounding case with concrete inputs: `price_per_hour_micro_usd` 1_000_900 and one run that uses the pod from
  23:59:59.000 to 00:00:01.000 UTC (2000 ms, 1000 ms on each day). Each day entry is
  ceil(1000 * 1_000_900 / 3_600_000) = 279 micro-USD; the total over the whole window is
  ceil(2000 * 1_000_900 / 3_600_000) = 557. The two entries sum to 558, the total is 557: the case asserts 279, 279 and
  557 as documented (the total from the whole window, each day rounded up, the sum exceeding the total by 1). The
  implementor recomputes the numbers and states them in the test. The inputs first named for this case,
  price 1_000_001 with the same 2000 ms (278 per day, 556 total), show no difference (278 + 278 = 556) and are not used;
  another split, 1500 ms and 500 ms at 1_000_001 (417 + 139 = 556 against 556), does not either. A change of inputs
  keeps the rule: pick ones whose entries sum to more than the total and write them in the test.
- The runs row of a live run (`runs` and `run`) shows `pod_time` with `pod_millis`, `share_millis` and `cost_micro_usd`
  that grow when the `SetClock` moves forward, and equal the figures the event writes when the run is ended at that
  instant. A run that is not live, one that has not started and one that takes no priced route have no `pod_time`.
- The existing midnight case (`runbook/tests/daemon/adversary_route_figures.rs:251-274`) and the pod-time cases that
  read the event keep passing: the old members are unchanged.
- The OpenAPI document and the conformance files under `ess/generated/` are regenerated from ESS, never edited by hand
  (`Taskfile.yml:575`, `check:ess-generated`).
- Timing, a bound: each test added runs under 5 s; and the view `runs` with 50 live runs on one priced route answers in
  under 200 ms in a test (the function walks the runs once per live run and route). The implementor times the answer
  first and names the measured time in the report; if the bound cannot be held without host noise (the test step runs 4
  threads on the forge), the bullet is dropped and the report says "dropped" with the measured times, never a raised
  bound.

## Scope

Cited (read) unless marked inferred.

- Crate `runbook` (`runbook/Cargo.toml`): `runbook/src/commands.rs` (`record_pod_time_locked`, `pod_booked`, `pod_uses`,
  `run_row`, `run_rows`, the view bodies at `:2338-2365`), possibly `runbook/src/pod_time.rs` (a day-window helper).
  Tests in `runbook/tests/daemon/` (a new section of `route_wake.rs`, or a new module with a `mod` line in the one test
  binary; inferred from the layout).
- `ess/domains/daemon.yaml` (`sdc.daemon.Runs`, `sdc.daemon.Run`, the `EventKind` summary) and its generated output under
  `ess/generated/` (openapi, schema, conformance suite and `DIGEST`), `ess/scenarios/` where a scenario needs the member
  (inferred).
- `docs/daemon-api.md`, `docs/model-routes.md` (the pod-time paragraph; the story edits it; `story:the-routes-row-answers-the-declared-route-keys`
  edits section 10 of the same file, another part).
- `CHANGELOG.md` is not edited by the implementor: the integration branch writes the `[Unreleased]` lines.
- Parallel safety: this story shares `ess/domains/daemon.yaml`, the generated files under `ess/generated/` and
  `docs/daemon-api.md` with `story:the-routes-row-answers-the-declared-route-keys`,
  `story:a-dispatch-uploads-its-context` and
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`; it shares `runbook/src/commands.rs` with the
  first two (the routes and catalog views, and the submit and delegate commands). They do not land at once without a
  merge order.
- Merge order into the integration branch (the batch's, decided): `story:an-agent-session-runs-in-a-container-image`,
  `story:the-routes-row-answers-the-declared-route-keys`, this story, `story:a-dispatch-uploads-its-context`,
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`. The integration branch owns the regeneration
  of `ess/generated/` after each merge and writes the `CHANGELOG.md` `[Unreleased]` lines; an implementor does not edit
  `CHANGELOG.md`.
- Order edges: this story `depends_on` `story:the-routes-row-answers-the-declared-route-keys` (shared ess types and
  `ModelRoute`/`CatalogRoute` summaries, `wake_figures` and `run_row` neighbours in `runbook/src/commands.rs`, the line
  cites of this story, which are the lines of `276a8b4f` and move when that story merges: the implementor finds each by
  its symbol). `story:a-dispatch-uploads-its-context` `depends_on` this story (the shared `run_row` and `sdc.daemon.Run`).
  In aep the edge makes `aep plan artifact waves` place a story after the one it depends on; it blocks no status move.

## Out of scope

- A change of the cap, the split rule or the price: the figures are the cap's, not new ones.
- A day figure for a run that has no pod time (no entry is written).
- A figure for an ended run on the runs row: its event holds it.
- The gateway's own spend figures.
