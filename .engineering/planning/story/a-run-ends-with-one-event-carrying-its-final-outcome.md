---
format: aep.planning-md/3
id: story:a-run-ends-with-one-event-carrying-its-final-outcome
kind: story
status: draft
title: A run's end is one event of daemon-events carrying its final outcome
summary: A follower of daemon-events receives one end event per run with the run id and final outcome (succeeded, failed with reason, terminated), without reading the run again.
relations:
- informed_by: story:a-runs-end-is-a-commit-status-on-the-forge
revision: 1
---
## Outcome

A follower of the view `daemon-events` learns that a run ended, and how, from one event of that stream. When a
run ends the daemon publishes one end event per run carrying the run id and the run's final outcome:
succeeded, failed with its reason, or terminated. The follower does not read the run again.

## Source

An adopter's client follows `daemon-events` to act on runs (post a status, wake a session, release a lock). It
cannot tell from the stream alone that a run is over, or whether it succeeded:

- A run ends by its state and outcome (`Ended`, `Cancelled`), never by a `Stopped` line of the run log
  (`docs/daemon-api.md`, "Events"). The state and the `outcome` are read from the view `run`, not from an event
  of `daemon-events`.
- The stream shows the run-log lines and the daemon's own `runbook.*` events: `runbook.step-failed` and
  `runbook.runtime-failed` come before the run ends with its outcome, `runbook.cancel-requested` at a cancel,
  and a `Terminated` line of the run log shows that a program ended. None of them says that the run is over or
  how it ended: a follower that sees one reads the run again to learn it.
- The domain event `RunEnded` (`run_id`, `outcome`) exists in the specification
  (`ess/scenarios/daemon-submit-and-run-to-an-outcome.yaml`), and the story
  `story:a-runs-end-is-a-commit-status-on-the-forge` needs an end per run from a follower.

No existing story covers it: the planning store was searched for `daemon-events`, `RunEnded`, `final outcome`,
`end event` and `follower`; the story above is a consumer of this one, not a duplicate.

## Scope

- The daemon's event stream: which event or view carries the end, its payload (run id, outcome, and the reason
  for a failure), and that it is written once per run, at the end, in position order after the run's last
  other event.
- The three ends: a run that succeeds, a run that fails (the reason as `runbook.step-failed` or
  `runbook.runtime-failed` give it today), and a run that is terminated (a cancel, a cap, an orphaned run).
- `docs/daemon-api.md`, the specification under `ess/`, `CHANGELOG.md`.
- A decision for the implementer: an event on `daemon-events`, or a view that answers the final outcome; the
  acceptance below holds for the event.

## Acceptance

- A follower of `daemon-events` receives exactly one end event per run, carrying the run id and the final
  outcome (succeeded, failed with its reason, terminated), without a second read of the run.
- A scenario covers each outcome: a run that succeeds, a run that fails with a reason, a run that is
  terminated.
- A run that has not ended has no end event; a resumed follower (by `after_position`) receives the end event
  once, never twice.

## Not in this story

- Changing the outcome names or when a run ends.
- A client that acts on the end (a commit status, a wake): that is `story:a-runs-end-is-a-commit-status-on-the-forge`.
