---
format: aep.planning-md/3
id: story:binding-names-a-port-operation-and-carries-caps
kind: story
status: draft
title: A loom binding names a port operation natively and carries run caps
summary: An action names a port operation (port and operation, typed input and output) and a binding carries run caps at the top level; today both are refused as members the format does not know.
relations:
- informed_by: story:daemon-caps-are-keys-of-one-file
- informed_by: story:caps-are-optional
revision: 2
---
## Outcome

A binding in `loom.bindings/1` can name a port operation natively and can carry run caps. An action names
`port: <port>` and `operation: <operation>` with a typed input and a typed output, and the top level of a
binding carries `caps` (wall time, run spend, model calls). `runbook check` validates both and refuses an
unknown port, an unknown operation or a negative cap by naming the member.

## Source

An adopter writes its runbooks against a protocol catalog of 41 protocols and 118 port operations. It wants
an action to name one of those operations as such, not as a program whose argv happens to call it, and it
wants the run's caps to travel with the binding that the run uses, not only in the daemon's file or on the
submit. Neither can be written today:

- An action with `port:` is refused: `UndeclaredMember: action mr.read, member port: is not a member here`.
- A binding with `caps:` is refused: `member caps: is not a member here`.
- The routes file refuses `caps` too (`known: format, model_routes, routes_allowed`).

Runbook already keeps members Loom does not know: a `max_budget_usd` member is taken out of the run's copy
of the bindings and kept beside it (`docs/loom-bindings.md`, "The per-call budget of a program"; `budget::seal`). The caps
that a run honours today are `max_wall_seconds`, `max_llm_calls` and `cap_micro_usd`
(`docs/daemon-api.md`, "Caps of a run"; a submit names them in its `settings`); money caps are optional (`story:caps-are-optional`) and the daemon's caps are
keys of one file (`story:daemon-caps-are-keys-of-one-file`). This story adds the place in a binding where a
runbook states them; it does not change what a cap does.

No existing story covers either member: the planning store was searched for `port`, `operation:`, `caps`,
`routes_allowed` and the binding stories (`bindings-to-loom-bindings-1`, `caps-are-optional`,
`daemon-run-names-its-caps`, `protocol-declares-the-routes-it-needs`).

## Scope

- The binding format as `runbook check`, `scripts/check-bindings.sh` and the daemon's submit check it: the
  members `port`, `operation` and `caps`, their typing and their refusals.
- Whether Loom's loader takes the members or Runbook seals them as it does `max_budget_usd`; if Loom must
  declare them, the request is recorded as an upstream blocker (`docs/loom-bindings.md`, "Pending").
- A run's effective caps: how a binding's `caps` combine with the daemon's keys and a submit's override
  (the lower of the stated caps wins; a binding never raises a daemon cap).
- `docs/loom-bindings.md`, `docs/driver.md`, `docs/daemon-api.md`, `CHANGELOG.md`, and a worked example.

## Acceptance

- A binding with an action `port: forge`, `operation: mr.get` and a top-level `caps: {wall_s: 600}` passes
  `runbook check`.
- A binding whose action names a port the protocol catalog does not declare is refused by `runbook check`,
  and the message names the member (`port`) and the action.
- A binding whose action names an operation the named port does not declare is refused, naming `operation`.
- A binding with a negative cap (`caps: {wall_s: -1}`) is refused, naming `caps.wall_s`; so is an unknown
  cap name, naming it.
- A run of a binding with `caps: {wall_s: N}` ends with the outcome of a reached wall time after N seconds,
  as a submit that names `max_wall_seconds: N` does; a binding with no `caps` runs as today.
- A binding without `port` and `caps` validates and runs unchanged.

## Not in this story

- Running a port operation (the effect behind `port` and `operation`): what the member means at run time is
  the next story; this one fixes how it is written and checked.
- A new kind of cap, and any change to how a cap stops a run.
