---
format: aep.planning-md/3
id: story:program-binding-environment
kind: story
status: draft
title: A program binding declares its environment variables or passes HOME through
summary: A program executor takes environment and pass members, so a bound program starts with PATH, LOOM_CASE, what the binding declares and what it passes; today it starts with PATH and LOOM_CASE alone.
relations:
- informed_by: story:loom-tools-program-contract
- informed_by: story:xdg-runtime-dir-in-step-env
revision: 1
---
## Outcome

A binding whose executor is a program can declare the environment variables its program starts with, and can pass
chosen variables of the caller's environment through. A binding states `environment: {NAME: value}` for fixed
values and `pass: [HOME]` for variables copied from the process that runs the case. The program starts with exactly
`PATH`, `LOOM_CASE`, the declared variables and the passed ones; a variable neither declared nor passed is absent.
`runbook check` validates both members and refuses an unknown member by name.

## Source

An adopter writes runbooks whose programs read their configuration from `$HOME/.config/...` or from a named
variable. Under Loom's program contract a bound program starts with a cleared environment holding `PATH` and
`LOOM_CASE` alone (`story:loom-tools-program-contract`, `story:loom-bindings-files`: "a bound program gets
`LOOM_CASE`, its arguments on standard input and `PATH` alone"). A program of that kind cannot find its
configuration: `HOME` is unset, and a variable it needs is not there. The adopter's workaround is a wrapper script
per program that exports what the program needs, which hides the dependency from the binding and from
`runbook check`.

The bindings decoder has no environment member for an executor, so a binding that writes one is refused as a
member the format does not know. Runbook already keeps members Loom does not know beside the run's copy of the
bindings (`max_budget_usd`, `docs/loom-bindings.md`, "The per-call budget of a program"), so whether Loom's
loader takes the member or Runbook seals it is part of this story.

Related, not covering: `story:xdg-runtime-dir-in-step-env` adds one variable to the environment of a check step
the runner starts; it gives no way for a binding to say what its own program needs. No existing story covers an
environment member of a program executor: the planning store was searched for `LOOM_CASE`, `environment`, `HOME`
and the bindings stories (`loom-bindings-files`, `loom-tools-program-contract`, `bindings-state-their-exits`,
`node-program-runs-steps-a-binding-names`).

## Scope

- The binding format as `runbook check`, `scripts/check-bindings.sh` and the daemon's submit check it: the members
  `environment` (a map of names to string values) and `pass` (a list of names) on a `program` executor, their
  typing and their refusals.
- Where the environment of a started program is built, so that `runbook run` and the daemon's engine start a
  program with the same environment.
- Whether Loom's loader takes the members or Runbook seals them as it does `max_budget_usd`; if Loom must declare
  them, the request is recorded as an upstream blocker (`docs/loom-bindings.md`, "Pending").
- `docs/loom-bindings.md`, `docs/loom-run.md`, `docs/engine.md`, `CHANGELOG.md`, and a worked example.

## Acceptance

- A binding that declares `environment: {NAME: value}` and `pass: [HOME]` on a program executor starts its
  program with exactly `PATH`, `LOOM_CASE`, `NAME` with that value, and `HOME` with the value of the process that
  runs the case. A test that prints the program's environment shows no other variable.
- A variable that is neither declared nor passed is absent from the program's environment, also when the process
  that runs the case has it set.
- A name in `pass` that the process that runs the case has not set is absent from the program's environment and
  the run says so once; it is not started with an empty value.
- A declared variable named `PATH` or `LOOM_CASE`, and a name both declared and passed, is refused by `runbook
  check`, naming the member and the variable.
- A binding that names an unknown member of the executor (for example `env:` or `passthrough:`) is refused,
  naming that member; `runbook check` validates `environment` and `pass` (a non-string value, a name that is not a
  valid variable name, a duplicate) and refuses each, naming the member.
- A binding without either member starts its program with `PATH` and `LOOM_CASE` alone, as today.

## Not in this story

- An environment member on any executor other than `program`.
- A secret store or a value read from a file; `environment` holds literal values and `pass` copies a variable.
- A wildcard or prefix in `pass`.
