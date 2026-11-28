---
format: aep.planning-md/3
id: review-result:security-a-dispatch-uploads-its-context-pass-2
kind: review-result
status: active
title: 'Security pass 2 of the unit a-dispatch-uploads-its-context at e01af3a6: needs-change, 1 warning introduced'
summary: The depth bound limited descriptors per upload, not per daemon, and leftovers of a failed write were dropped. Fixed at 499e2344 with one process-wide lock and cleanup through Daemon::discard.
relations:
- reviews: story:a-dispatch-uploads-its-context
revision: 1
---
verdict: needs-change

unit: `story:a-dispatch-uploads-its-context` at `e01af3a6`

cases: one new case on branch `sec/context-upload-2` (`5660be00`).

origin: introduced 1 / pre-existing 0 / undecided 0, counted from the findings block.

What held: plan memory is linear (150 uploads of depth 256 stay under 64 MiB); the depth is counted alike in the plan, the writer and the removal; no step is quadratic; no descriptor leaks; the symlink resolver is sound.

What did not hold: the depth bound limits descriptors per upload, not per daemon: 4 concurrent deep uploads exhaust a limit of 1024. Leftovers of a failed write are dropped.

coordinator: fixed at `499e2344`: one process-wide lock around each upload write and every removal; cleanup goes through `Daemon::discard`; every sweep removes leftovers. Also a gate fix: the guards check that a context was given first.

```findings
[
 {"file":"runbook/src/context_upload.rs","line":59,"category":"resource","severity":"warning","verdict":"NEEDS-CHANGE","origin":"introduced","message":"The depth bound limits descriptors per upload, not per daemon: 4 concurrent deep uploads exhaust a limit of 1024; leftovers of a failed write are dropped."}
]
```
