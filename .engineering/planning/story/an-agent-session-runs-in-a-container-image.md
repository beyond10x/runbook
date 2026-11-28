---
format: aep.planning-md/3
id: story:an-agent-session-runs-in-a-container-image
kind: story
status: active
title: A container image runs one headless agent session from a brief file and reports its result
summary: 'container/session: a Dockerfile and a Rust supervisor that runs claude -p once, writes a status file and exits with the harness''s code; no credential in the image; checked by a slow-lane task'
tags:
- consumer-asks-2026-11-28-batch-2
relations:
- informed_by: story:claude-plugin-serves-delegation
scope:
- confidence: inferred
  path: .dockerignore
- confidence: inferred
  path: AGENTS.md
- confidence: cited
  path: Taskfile.yml
- confidence: inferred
  path: container
revision: 6
transitions:
- {from: "draft", to: "proposed", at: "2026-11-28T15:30:10Z", actor: "human:operator", revision: 2, executor: "agent:runbook"}
- {from: "proposed", to: "active", at: "2026-11-28T15:39:54Z", actor: "human:operator", revision: 6, executor: "agent:runbook"}
---
## Outcome

A container image runs one headless Claude Code session from a brief file and ends with the harness's exit code and a
status file. The image holds no credential, runs as a non-root user and works with a read-only root filesystem. A
consumer's orchestrator starts it as one container per session; the daemon does not.

## Context

A consumer that runs agent sessions on a cluster, 2026-11-28, relayed by the operator session. It starts one container per
agent session, hands it the brief, the address of the model and a token, and wants the session's result and exit code.
Today the repository runs Claude Code only as a stand-in on a developer's machine: the delegate path starts the session
the daemon's run needs through the `claude-cli` adapter, and the tests start a headless `claude` against a stand-in model.
There is no image.

What runbook has on this branch (`276a8b4f`; read):

- No Dockerfile and no `container/` directory (a find over the tree, excluding `target/` and `node_modules/`, found
  none).
- A headless session is started in `runbook/tests/daemon/plugin_session.rs:267-306`: `claude` with `-p <prompt>
  --output-format json --setting-sources user`, its environment cleared and set to `HOME`, `CLAUDE_CONFIG_DIR`, `TMPDIR`,
  `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and `DISABLE_AUTOUPDATER=1`,
  its JSON result read from stdout (`runbook/tests/daemon/plugin_session.rs:282-306`). That test skips with its reason when
  no `claude` is on `PATH` (`:246`, `:270`).
- A stand-in model for the Messages API exists as a thread of a test (`Standin`, `runbook/tests/daemon/plugin_session.rs:63-140`):
  it answers `GET /v1/models`, and `POST /v1/messages` both streamed (`text/event-stream`) and as one JSON message. It is
  inside the test binary, so an image check cannot run it; the new stub follows it.
- The host's `claude --version` printed `2.1.332 (Claude Code)` when this story was written (observed); the pin is the
  implementor's choice and is written once, in the Dockerfile.
- The rules for new code: Rust, no Python, no new bash tool (`AGENTS.md:71-73`); each Rust crate here has its own manifest
  and is built with `--manifest-path` (`Taskfile.yml:151-153`, the slow lane `test:install`, which is not part of `task
  check` and runs `#[ignore]`d tests with `cargo test ... -- --ignored`, `Taskfile.yml:148-158`). The driver tests build a
  static musl binary for Linux (`Taskfile.yml:194`, the description of `test:driver`). One compile cache and the slot
  pool apply to every `cargo` (`AGENTS.md:74-75`).
- The pinned rustc is `rust-toolchain.toml` (`channel = "1.99.1"`).

## What this story does

1. `container/session/Dockerfile`: a node base image pinned by digest (Claude Code is installed from npm at a pinned
   version, `@anthropic-ai/claude-code@<pin>`), the supervisor binary copied in (a static musl build made on the host with
   `cargo`, so the compile goes through the shared compile cache and the slot pool and not through a build inside the
   image), a non-root user with a numeric id, no `ANTHROPIC_*` variable, no login, no `.claude.json`, no config
   file with a credential, and a label with the commit the image was built from. `ENTRYPOINT` is the supervisor.
2. The supervisor, Rust, a new crate at `container/session/supervisor/` (own manifest, std and `serde_json` only, a
   single integration-test binary `tests/main.rs`), binary `session-supervisor`:
   - reads the brief from the file named by `SESSION_BRIEF_FILE`; refuses an unset variable, a missing or unreadable
     file with the reason `brief-missing`, and an empty file (zero bytes, or only whitespace) with the reason
     `brief-empty`, each with the state `not-started`;
   - takes the model address from `ANTHROPIC_BASE_URL` and the token from `ANTHROPIC_AUTH_TOKEN`, or, when
     `SESSION_TOKEN_FILE` names a file, from that file (read once, one line); the token goes into the child's
     environment only, never into the status file, the log or an argument;
   - before it starts the harness it opens a TCP connection to the host and port of `ANTHROPIC_BASE_URL`; a refused
     connection ends it at once with the state `model-unreachable`, a named reason and a non-zero exit code (no model is
     called);
   - runs `claude -p` once with the brief (on its standard input, so a large brief is no argument and no line of a
     process list; *inferred*: that `claude -p` reads the prompt from standard input was not read in this repository).
     The implementor checks the pinned Claude Code's CLI help (`claude --help` of the pinned version, run in the image
     build or on the pinned package) and uses the documented way to pass the prompt, an argument or standard input; if
     only an argument is documented, the brief goes as the argument, and the README drops the claim of "no line of a
     process list" and says what a process list shows. The harness is `claude` found on `PATH`, so the fast tests put a
     stand-in of their own first on it; `--output-format json`, `CLAUDE_CONFIG_DIR`, `HOME`, `TMPDIR` and the working directory
     `SESSION_WORK_DIR` set, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and `DISABLE_AUTOUPDATER=1`;
   - writes the status file at `SESSION_STATUS_FILE` as JSON, once, by writing a temporary file beside it and renaming:
     `{state, exit_code, final_message, reason}`; `state` is `succeeded`, `failed`, `not-started` (the harness cannot
     start: missing binary, a refused spawn) or `model-unreachable`; `final_message` is the `result` of the harness's JSON
     where it printed one; `reason` is the named cause for any state but `succeeded` (a refusal names the variable or
     the address, never a token);
   - exits with the harness's exit code; for its own reasons it exits with codes from a documented range (the status
     file's `state` is authoritative where a harness code and a supervisor code could be confused).
3. `container/session/README.md` (for humans): the variables above, the exit codes, the status file's shape, and every
   path the session writes: the Claude config home (`CLAUDE_CONFIG_DIR`), `HOME` (Claude Code writes beside the config
   home), `TMPDIR`, the working directory, the status file. With those as scratch mounts the root filesystem is read-only
   (`docker run --read-only`, `--tmpfs`, or volumes in a cluster).
4. A stub model, Rust, a second binary of the same crate (`session-stub-model`) that listens on a loopback port of the
   caller's choosing and answers `GET /v1/models` and `POST /v1/messages` (streamed and not) with one fixed completion, as
   the test stand-in does; it holds no token. Only when started with `--record <file>` it appends, for each request, the
   method, the path and the values of the `Authorization` and `x-api-key` headers (the case's evidence of which token
   arrived; the token is one the case invents).
5. A task in `Taskfile.yml`, `test:session-image`, a slow lane that is not a dependency of `task check`, with the
   description of its needs (docker and a network fetch at build time): it builds the supervisor (musl, through the cargo
   shim), builds the image locally, and runs the four checks as `#[ignore]`d tests of the crate (the same shape as
   `test:install`). The task prints the image tag and the commit of the build. The docker commands run without the `slot`
   prefix (they compile nothing on the host); the cargo calls take their slot through the shim and name their time
   (`SLOT_TIMEOUT`).
6. The new crate joins the fast gate. At `276a8b4f`, `Taskfile.yml:37` (the loop of `check:crates:lint`: `for c in
   driver watch goals runbook`) gets `container/session/supervisor` and `Taskfile.yml:42` (the loop of
   `check:crates:test`: `for c in watch goals`) gets it too, each `(cd "$c" && ...)` as the loops are written, and the
   two `desc` lines (`:35`, `:40`) and the description of `check` (`:10`) name it. So `task check` builds the crate,
   runs clippy over it with warnings denied and runs its fast tests, each under 5 s, with `cargo nextest run --locked
   --color never`; the crate has its own `Cargo.lock` (the loops pass `--locked`) and its own `[workspace]` table as
   `runbook/Cargo.toml` has. The image build and checks (a) to (d) stay in `test:session-image` and are no part of
   `task check`. The stand-ins of `check:task-output:forge` follow: `Taskfile.yml:448` makes the sandbox directory
   `$sb/container/session/supervisor`, `:531` counts `(driver|watch|goals|runbook|supervisor)` build and clippy lines
   (8 become 10) and `:533` counts `(watch|goals|supervisor)` runner lines (1000 become 1500); the implementor runs
   `slot task check:task-output:forge` after the change, as `AGENTS.md` says for a changed shell block.
   The forge: its test steps are `task test:runbook` and `task test:driver` (`.github/workflows/pages.yml`); no forge
   step runs `check:crates:test` (the tests of `watch` and `goals` run on no forge step either), and
   `task check:ci-paths` reads only the `test:` dependencies of `task check`, of which this story adds none
   (`check:crates:lint` and `check:crates:test` are steps of `check:steps`). Decided: the fast tests of the new crate run
   in `task check` through the existing crate loop and not on the forge, the same as `watch` and `goals`; no forge step
   and no `OUTSIDE` line is added (an `OUTSIDE` line is read only for a `test:` dependency, so it would be read by
   nothing); the reason goes into the `desc` of `check:crates:test` ("the forge runs none of these"). It is a gap of the
   local gate against the forge that `watch` and `goals` already have, named, not widened by a step here.
   `release:check` (`Taskfile.yml:719`) is unchanged: the crate has its own version, which the image tag carries.
7. No push to a registry: a release step, out of scope.

## Acceptance

Every case below except the one on `task check` runs by `task test:session-image` on a host with docker, and none of these runs in `task check` or on the forge. The supervisor's own fast tests run in `task check` (that bullet). No real model
call: the model address is the stub, on loopback, with `--network host`.

- (a) The image runs with a brief file and `ANTHROPIC_BASE_URL` of the stub: exit 0, and the status file holds
  `state: succeeded`, `exit_code: 0` and the stub's fixed completion as `final_message`.
- (b) The same with `ANTHROPIC_BASE_URL` on a port that refuses connections: a non-zero exit, and the status file holds
  `state: model-unreachable` with a reason that names the address and holds no token.
- A missing brief file: the image runs with `SESSION_BRIEF_FILE` naming a file that does not exist (and, as a second
  case, the variable unset). Pass: a non-zero exit, the status file holds `state: not-started` and `reason:
  brief-missing`, and the stub received no request.
- An empty brief: the file exists with zero bytes (and, as a second case, only whitespace). Pass: a non-zero exit, the
  status file holds `state: not-started` and `reason: brief-empty`, and the stub received no request.
- The token reaches the stub: the image runs with the token only in the file named by `SESSION_TOKEN_FILE` (a string the
  case invents; `ANTHROPIC_AUTH_TOKEN` unset) and the stub started with `--record <file>`. Pass: the record shows a
  `POST /v1/messages` whose `Authorization` header (`Bearer <token>`) or `x-api-key` header holds that token; the case
  states which header it read.
- The token is in no file of the image and no layer, and nowhere it must not be: after that run, (1) the status file, the
  container's log and `docker inspect` of the container hold no occurrence of the token; (2) the container was run
  without `--rm` and without the tmpfs mounts of (d), and neither `docker diff` nor the files of `docker export` of it
  hold the token (the files the session wrote into its own writable layer); (3) the scan of (c) of the image and every
  layer, with the token among its strings, finds none. Pass: zero occurrences in each of the three.
- (c) `docker image inspect` of the image (its `Config.Env`, `Cmd`, `Entrypoint`, labels and history) and every layer
  (`docker save`, each layer's file list and the contents of files that could hold a credential) hold no token, no
  `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY` entry, no `.credentials.json`, no `.claude.json` with an account or a key,
  and none of the test's token strings.
- (d) The container runs with `--read-only` and only the paths the README lists mounted writable (tmpfs): exit 0 as in
  (a). The list is the proof that it is complete.
- The container's process runs as a non-root numeric user (`id -u` printed by a case is not 0).
- The supervisor's own tests run in `task check`, not in the slow lane: `container/session/supervisor` is in the loops of
  `check:crates:lint` (build and clippy with warnings denied) and `check:crates:test` (`Taskfile.yml:37` and `:42` at
  `276a8b4f`), so `task check` runs them, each test under 5 s (the implementor times the crate's step and names any test
  over 5 s). They cover the status file, the token handling, the reasons `brief-missing` and `brief-empty`, the
  refused-connection check and the exit-code mapping with a stand-in program written in Rust put first on `PATH` as
  `claude` (no fake `claude` script is added; the real harness runs only in the slow lane). `check:task-output:forge`
  holds with the new crate (`slot task check:task-output:forge`, the counts of item 6). The forge does not run these
  tests (item 6: decided, named, no forge step and no `OUTSIDE` line).
- The task's report names the image tag and the commit of the build; a tag made of the crate's name, version and the short
  commit.
- The pinned Claude Code version is stated once, in the Dockerfile, and the README repeats it by reading it (the same
  number, checked by a case).

## Scope

- New: `container/session/Dockerfile`, `container/session/README.md`, `container/session/supervisor/` (crate with the two
  binaries and `tests/main.rs`), a `.dockerignore` (inferred: a dockerignore so `target/` is not sent as build context).
- `Taskfile.yml`: the new task `test:session-image` (a block added), and the edits of item 6: `container/session/supervisor`
  in the loops of `check:crates:lint` (`:37`) and `check:crates:test` (`:42`), their `desc` lines (`:35`, `:40`) and
  the `desc` of `check` (`:10`), and the stand-ins of `check:task-output:forge` (`:448`, `:531`, `:533`; line numbers of
  `276a8b4f`). The file is shared: other stories that add a task touch it.
- `AGENTS.md` (the repository map lists the new directory; inferred: the directory map is `AGENTS.md:45-67`, one line is added).
- Not touched: `runbook/src/`, `ess/`, `docs/daemon-api.md`, `docs/model-routes.md`, `.github/workflows/pages.yml`,
  and `CHANGELOG.md`: the integration branch writes its `[Unreleased]` lines, an implementor does not edit it.
- Parallel safety: this story shares no source file with `story:pod-time-is-booked-per-utc-day`,
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`,
  `story:the-routes-row-answers-the-declared-route-keys` and `story:a-dispatch-uploads-its-context`; it shares
  `Taskfile.yml` and `AGENTS.md` (one added block, edited loop lines, one added line) with any story that adds a task or
  a map line.
- Merge order into the integration branch (the batch's, decided): this story first, then
  `story:the-routes-row-answers-the-declared-route-keys`, `story:pod-time-is-booked-per-utc-day`,
  `story:a-dispatch-uploads-its-context`, `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`. The
  integration branch owns the regeneration of `ess/generated/` after each merge (this story changes no ESS source) and
  writes the `CHANGELOG.md` `[Unreleased]` lines. No order edge is recorded for this story: it shares nothing with the
  others, so it is first by the merge order alone.

## Out of scope

- The daemon starting the container: the consumer's orchestrator starts it as one container.
- A push to a registry, signing, a multi-architecture build.
- A model call, a login flow or a Claude config with a credential in the image.
- The plugin, the MCP server or the delegate path inside the session; what the session does with the brief.
- A supervisor that restarts the harness, runs it twice or streams its output to a client.
