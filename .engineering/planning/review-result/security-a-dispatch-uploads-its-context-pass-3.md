---
format: aep.planning-md/3
id: review-result:security-a-dispatch-uploads-its-context-pass-3
kind: review-result
status: active
title: 'Security pass 3 of the unit a-dispatch-uploads-its-context at 499e2344: needs-change, 1 warning introduced'
summary: cancel-run on an HTTP worker waited for the walk lock and stalled the API during a long write. Fixed at 72fe70b7 by running it on the blocking pool; the guard keeps 147 synthesized scenarios.
relations:
- reviews: story:a-dispatch-uploads-its-context
revision: 1
---
verdict: needs-change

unit: `story:a-dispatch-uploads-its-context` at `499e2344`

cases: one new case on branch `sec/context-upload-3` (`2704ef80`).

origin: introduced 1 / pre-existing 0 / undecided 0, counted from the findings block.

What held: the lock order is walk then state everywhere; the lock is never held across an await or a body read; a panic does not poison it; a sweep never removes a taken upload or an in-flight write; a copy needs about 2 descriptors.

What did not hold: cancel-run on an HTTP worker waits for the walk lock (`remove_upload` in `commands.rs`), so a cancel during a long write stalls the API. Note: the guard change dropped 8 synthesized scenarios.

coordinator: fixed at `72fe70b7`: cancel-run runs on the blocking pool; the guard form `{all: [defined(context_known), context_known == false]}` keeps 147 synthesized scenarios (146 before).

```findings
[
 {"file":"runbook/src/api/mod.rs","line":77,"category":"concurrency","severity":"warning","verdict":"NEEDS-CHANGE","origin":"introduced","message":"cancel-run on an HTTP worker waits for the walk lock (remove_upload in commands.rs); a cancel during a long write stalls the API. The guard change also dropped 8 synthesized scenarios."}
]
```
