---
format: aep.planning-md/3
id: story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling
kind: story
status: active
title: The daemon API says whose clock its instants are, which answer ends a spend ceiling and that it holds no gateway cap
summary: docs/daemon-api.md states the one clock of every instant, wake_last_answer by send order, and that no gateway spend-ceiling cap is held; docs only
tags:
- consumer-asks-2026-11-28-batch-2
relations:
- informed_by: story:the-routes-row-says-how-the-newest-wake-was-answered
- depends_on: story:a-dispatch-uploads-its-context
scope:
- confidence: cited
  path: docs/daemon-api.md
- confidence: cited
  path: ess/domains/daemon.yaml
- confidence: inferred
  path: ess/generated
revision: 6
transitions:
- {from: "draft", to: "proposed", at: "2026-11-28T15:26:12Z", actor: "human:operator", revision: 2, executor: "agent:runbook"}
- {from: "proposed", to: "active", at: "2026-11-28T15:39:53Z", actor: "human:operator", revision: 6, executor: "agent:runbook"}
---
## Outcome

`docs/daemon-api.md` states three things a client must know to read the routes row correctly: whose clock every instant
of a view is read from, which wake's answer `wake_last_answer` shows and which answer ends a spend ceiling, and that the
daemon holds no figure of a gateway's own spend-ceiling caps. No code changes.

## Context

A consumer repository (a dev operator's dispatcher), 2026-11-28, relayed by the operator session. The client compares
instants of the row with its own clock, decides from `wake_last_answer` and `ceiling_refused_at` whether a gateway's
ceiling still holds, and wants the cap that a ceiling answer refers to. The documentation is silent or too short on all
three. Every fact below was read in this checkout (`276a8b4f`) unless marked inferred.

Cites. The code of `runbook/src/` is cited by symbol, never by line: the three code stories of this batch edit
`runbook/src/commands.rs` and move every line before this story merges (it merges last). The documentation is cited by
heading or by the table's name, for the same reason: the three other stories edit `docs/daemon-api.md` first. A cite
that this story writes into the documentation is by symbol too (`runbook/src/commands.rs`, `wake_figures`), as the
neighbouring paragraphs do. A reviewer opens each symbol (see Acceptance).

C1, the clock:

- Every instant the daemon records is read from the `Clock` of its state, one clock for the daemon: the module
  documentation of `runbook/src/clock.rs` ("The one clock of the daemon"); production has `SystemClock`, tests
  `SetClock`, and no option, environment variable or HTTP input sets it (the same module documentation; a test builds the daemon with a `SetClock` through
  `Daemon::start_with_clock`).
- `wake_joinable_until` is computed from the clock's reading when the view is asked and the instant of the wake:
  `crate::clock::format_instant(at + wait_millis)` in `wake_figures` (`runbook/src/commands.rs`); `wake_figures` takes
  its `now` from `st.now_millis()`. The rows of `routes` read the gateways against the same clock (`gateway_rows`
  takes `now` from `self.st().now_millis()`, `runbook/src/commands.rs`).
- The view `configuration` answers `started_at`, the clock's reading when the daemon started
  (`Daemon::daemon_configuration`, `runbook/src/commands.rs`); it is not the clock's reading now. No view answers the
  clock's reading now (no hit for a member of that kind in the views read for this story).
- Whether the daemon sends an HTTP `Date` header: not found in the repository (grep of `runbook/src/api/` and
  `runbook/src/serve.rs` for a date header: no hit). The server is axum 0.8 over HTTP/1 (`runbook/Cargo.toml`); that
  library may add a `Date` header of the host's system time, which is not the daemon's `Clock` under a test clock.
  *Inferred, not observed.* The documentation therefore promises no header.

C2, which answer:

- `wake_last_answer` is the answer of the last element of `sent_wakes` (`wake_figures`, `runbook/src/commands.rs`);
  `sent_wakes` is the route's sent wakes in the order of the journal, each with its answer matched per run in first-in
  first-out order (`sent_wakes` and its doc comment), so the order is the order of sending, not of answering. It spans
  every day (the table "The day's figures of a route" in `docs/daemon-api.md` says "on any day" for it).
- A 2xx answered to an earlier-sent wake after a `spend-ceiling` answer to a later-sent one is shown nowhere on the row:
  the row shows the later wake's answer, `spend-ceiling`. `ceiling_refused_at` is the newest `spend-ceiling` answer of
  the daemon's day (`ceiling_refused_at`, `runbook/src/commands.rs`: its answers are the run event
  `runbook.route-wake-answered` and the daemon's line `route.wake-answered` of a run closed before the answer came,
  filtered to the day and the newest taken), and nothing on the row ends it.
- The paragraph that opens "Which answer ends a gateway's spend ceiling for a client" in `docs/daemon-api.md` (after
  the table "The day's figures of a route") says the newest wake's answer, "not the instant of a send", and that a wake
  sent after `ceiling_refused_at` answered `2xx` says the gateway took a wake again. It does not say: that "newest" is
  by send order; that a `2xx` to a wake sent before the ceiling wake does not end the ceiling; that `ceiling_refused_at`
  covers the daemon's day while `wake_last_answer` spans days.

C3, the cap:

- `RouteTable::wake` (`runbook/src/routes.rs`) keeps only `status` and the error `code` of the gateway's answer (the
  struct `WakeAnswer`); the message and any figure in the body are dropped (`serde_json` reads the body and
  `word(&body["error"]["code"])` keeps the code).
- The row has no member for a cap a gateway's ceiling refused with (the members of the row are those of
  `sdc.daemon.ModelRoute` in `ess/domains/daemon.yaml` and the table "The day's figures of a route";
  `wake_cap_refused_cap_micro_usd` is the daemon's own wake cap, in that table).
- The consumer's statement, relayed by the operator session and not read by runbook: the gateway's `/v1/limits` route
  is the source of its spend-ceiling caps. Runbook does not call that route; its contract lives in the gateway's own
  repository. This repository's gateway document names the refusal only: `spend-ceiling` 503, "a pod start would pass a
  cap" (`docs/model-routes.md`, "Refusals a dispatcher meets"), and says the gateway's own spend ceilings bound what the daemon's
  cap does not (`docs/model-routes.md`, the paragraph that ends "which the gateway's own spend ceilings bound"); it names no endpoint that serves the ceilings' caps
  (grep of `docs/model-routes.md` for limits: no hit).

## What this story does

In `docs/daemon-api.md`, and in the ESS member summaries of `ess/domains/daemon.yaml` only where they describe these
members (`wake_joinable_until`, `wake_last_answer`, `ceiling_refused_at`; the summaries of `sdc.daemon.ModelRoute` and
`sdc.daemon.CatalogRoute` carry them), with the generated files under `ess/generated/` regenerated for a changed summary
(by the integration branch, see Scope):

1. C1: every instant a view answers (`wake_joinable_until`, `wake_last_sent_at`, `wake_last_answered_at`,
   `ceiling_refused_at`, `wake_cap_refused_at`, `read_at`, `started_at`, ...) is read from the daemon's one clock; a client
   compares it with its own clock and allows for the skew of the two. The view `configuration` answers `started_at`, the
   clock's reading at the daemon's start, and no view answers its reading now; no `Date` header is promised. A client
   that needs the daemon's now reads an instant the daemon wrote at a moment it knows (the `submitted_at` of a run it
   just submitted).
2. C2: rewrite the paragraph "Which answer ends a gateway's spend ceiling for a client": `wake_last_answer` is the answer
   of the wake sent last by the order of sending (`sent_wakes`), not the newest answer. A `2xx` answered to an
   earlier-sent wake after a `spend-ceiling` to a later-sent one is shown nowhere on the row and ends nothing; a `2xx`
   answered before `ceiling_refused_at` (to an earlier wake) does not end the ceiling; only a wake sent after the
   ceiling wake and answered `2xx` does. `ceiling_refused_at` covers the daemon's day only; `wake_last_answer` spans
   days.
3. C3: the daemon holds no figure of a gateway's own spend-ceiling caps: the wake answer keeps `status` and `code` only,
   and no member of a row (nor an event) holds a gateway cap; the cap `wake_cap_refused_cap_micro_usd` is the daemon's
   own. The consumer names the gateway's `/v1/limits` route as the source of its spend-ceiling caps; that is the
   consumer's statement, runbook does not read that route and the contract is the gateway's, in its own repository.
   Runbook keeps only the status and the code of a refused wake and adds no member for a cap.
4. Each statement carries its symbol cite, as the neighbouring paragraphs do, and says *inferred* where a fact was not
   read.

## Acceptance

The three statements, each opening with a sentence a grep finds in `docs/daemon-api.md` (the implementor keeps these
starts; the rest of the sentence is theirs):

- C1: a sentence starting "Every instant a view answers is read from the daemon's one clock".
- C2: a sentence starting "`wake_last_answer` is the answer of the wake sent last" and, in the same paragraph, one
  starting "A `2xx` answered to an earlier-sent wake" and one starting "`ceiling_refused_at` covers the daemon's day".
- C3: a sentence starting "The daemon holds no figure of a gateway's own spend-ceiling caps" that names the gateway's
  `/v1/limits` route as the consumer's statement and says runbook does not read it.

Checks:

- Each start above is found once in `docs/daemon-api.md` by `grep -c`; the `Date` header is not promised and the text
  says so.
- The C2 text names the three cases (earlier-sent 2xx after a later ceiling; 2xx before `ceiling_refused_at`; later-sent
  2xx), and the day span of the two members.
- The review step of the integration: a reviewer opens each symbol the new text cites (`wake_figures`, `sent_wakes`,
  `ceiling_refused_at`, `RouteTable::wake`, `WakeAnswer`, `Daemon::daemon_configuration`, `gateway_rows`, the module
  documentation of `runbook/src/clock.rs`) and confirms that it holds the claim it is cited for. The integration records
  that review in its pull request (one line per symbol). No line numbers are written into the text.
- `task check` passes. It is the gate: it runs `check:names` (the lines this change adds) and `check:ess-generated`
  (the ESS sources against `ess/generated/`, which matters only if a summary changed). No task of `Taskfile.yml` reads
  the prose of `docs/daemon-api.md` (read: the files that name it are comments, `runbook/src/check.rs` and
  `driver/tests/check_bindings_exits.rs`; `check:cycles-suite` reads `docs/cycles-suite.md` only), so no docs task
  checks the cites; the review step does.
- No change to `runbook/src/`, no test change; the diff is `docs/daemon-api.md`, optionally `ess/domains/daemon.yaml`
  member summaries and, by the integration branch, `ess/generated/`.

## Scope

- `docs/daemon-api.md` (the table "The day's figures of a route" under the view `routes`, and the paragraph "Which answer
  ends a gateway's spend ceiling for a client").
- `ess/domains/daemon.yaml` member summaries only where they describe `wake_joinable_until`, `wake_last_answer`,
  `ceiling_refused_at` (`sdc.daemon.ModelRoute`, `sdc.daemon.CatalogRoute`, the view `sdc.daemon.Routes`), and the
  generated output under `ess/generated/`.
- `CHANGELOG.md` and `docs/model-routes.md`: not touched by the implementor (`docs/model-routes.md` is read for the C3
  cites only). The integration branch writes the `CHANGELOG.md` `[Unreleased]` lines; an implementor does not edit it.
- Shared with `story:the-routes-row-answers-the-declared-route-keys`: the table "The day's figures of a route" of
  `docs/daemon-api.md` (that story adds `wake_on_submit` beside the wake figures and a key-to-member table) and the
  summaries of `sdc.daemon.ModelRoute` and `sdc.daemon.CatalogRoute`; with `story:pod-time-is-booked-per-utc-day` the
  same file's day-cap paragraph; with `story:a-dispatch-uploads-its-context` the same file and the ESS file at other
  places. The edits are in different paragraphs and different members.
- Merge order into the integration branch (the batch's, decided): `story:an-agent-session-runs-in-a-container-image`,
  `story:the-routes-row-answers-the-declared-route-keys`, `story:pod-time-is-booked-per-utc-day`,
  `story:a-dispatch-uploads-its-context`, this story, last. The integration branch owns the regeneration of
  `ess/generated/` after each merge. This story `depends_on` `story:a-dispatch-uploads-its-context` (aep orders it
  after: shared `docs/daemon-api.md` and `ess/domains/daemon.yaml`; the line cites of the others move first, hence
  symbols here).

## Out of scope

- A member that answers the daemon's clock now, a `Date` header the daemon promises, a member for a gateway's cap, and
  reading the gateway's limits: each is a separate story if the consumer asks.
- A change of which answer `wake_last_answer` shows.
