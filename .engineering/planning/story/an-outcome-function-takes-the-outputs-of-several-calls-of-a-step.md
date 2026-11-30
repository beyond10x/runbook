---
format: aep.planning-md/3
id: story:an-outcome-function-takes-the-outputs-of-several-calls-of-a-step
kind: story
status: draft
title: An outcome function takes the outputs of several calls of one step as a typed list
summary: A step called N times hands its outcome function the N outputs as a list in call order; a step called once keeps today's form.
revision: 1
---
## Outcome

A step that is called N times hands its outcome function the N outputs as a typed list, in call order. A step
called once keeps today's form: its outcome function gets the one output as is.

## Source

An outcome function maps what a step produced to the step's outcome. Today:

- It takes one output as is.
- When a step was called more than once, the several outputs arrive only inside a wrapper object
  `{"calls": [...]}`, and no outcome function reads that wrapper, so a step called more than once cannot have an
  outcome decided from its outputs.

An adopter's runbooks call one step several times (a retry, a poll, a fan-out over items) and want the outcome
to depend on all of the outputs, not on the first or the last.

The steps crate is the one named by the requester; the planning store was searched for `outcome function`,
`calls` wrapper, `multi-call` and `several outputs`, and no story covers it. Where the crate lives in this
checkout is for the scope step to settle; if it is an upstream crate, the request is recorded as an upstream
blocker.

## Scope

- The steps crate: how it hands a step's outputs to the outcome function, and the type of the list.
- The outcome functions that read a step's output today, which keep working for a step called once.
- The docs of the steps crate and `CHANGELOG.md`.

## Acceptance

- A step called N times hands its outcome function the N outputs as a typed list in call order.
- A step called once keeps today's form: the outcome function gets the one output as is, not a list of one.
- A test covers N = 0, 1 and 3: with 0 calls the list is empty, with 1 call the form is today's, with 3 calls
  the list holds the three outputs in the order of the calls.

## Not in this story

- A new kind of outcome function, and any change to how a step is called.
- The `{"calls":[...]}` wrapper's removal from other consumers, if any read it: that is found by the scope
  step and is its own story.
