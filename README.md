<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/runbook-logo-dark.svg">
  <img alt="Runbook" src="docs/img/runbook-logo.svg" width="320">
</picture>

Agentic runbooks: a fixed, checked way to handle a case.

[Docs](https://beyond10x.github.io/runbook/) ·
[How it works](https://beyond10x.github.io/runbook/docs/) ·
[Evaluation](https://beyond10x.github.io/runbook/evaluation) ·
[Releases](https://github.com/beyond10x/runbook/releases) ·
[Changelog](CHANGELOG.md)

</div>

## What it is

A runbook is a fixed, checked way to handle a case. A program decides the next step from recorded
facts; a model carries out single steps. The first runbook is the software delivery cycle (SDC):
it takes an idea to a built, tested product. Other runbooks are planned, not built: incident
handling, investigations and ticket triage.

Runbook is a prototype that runs on [Canon](https://github.com/beyond10x/canon) protocols.

## Progress

![Clean passes of ended runs per release and model setting, with the median cost and wall time of a clean pass](docs/img/progress.svg)

How often one idea runs with no person to a closed, delivered app, per release and model setting.
Each dot is one run. Every figure, its experiment and its limits are in
[docs/progress.md](docs/progress.md) and on the
[evaluation page](https://beyond10x.github.io/runbook/evaluation). The chart is written by
`sdc-experiment progress`; how an entry is added: [docs/improving.md](docs/improving.md).

## How it works

- **Eight stages.** An idea goes through idea, intake, direction, epic, spec, plan, story and
  release. Each stage is a Canon `protocol/1` case with child cases.
  [The flow](https://beyond10x.github.io/runbook/docs/flow)
- **No stored phase.** The stage is derived from facts: files in the case's repository and
  recorded check results.
  [The flow](https://beyond10x.github.io/runbook/docs/flow)
- **One runtime.** `runbook run` runs one case tree through Loom. It reads Canon's decision for the case, runs the
  tool bound to one admissible action, records the result as Canon evidence and evaluates again.
  [The LLM is not the runtime](https://beyond10x.github.io/runbook/llm-is-not-the-runtime)
- **The model is an executor.** An LLM only carries out one action. Its output is an artifact
  revision, never evidence and never the next state.
  [Context](https://beyond10x.github.io/runbook/docs/context)
- **People decide what is theirs.** A decision that belongs to a person stops the run.
  [docs/decisions.md](docs/decisions.md)
- **Built on layers.** Canon gives the semantics; Loom gives the runtime.
  [What it is built on](https://beyond10x.github.io/runbook/docs/built-on)
  and [docs/layers.md](docs/layers.md)

Every protocol drawn from its YAML is in the
[protocol browser](https://beyond10x.github.io/runbook/protocols). Start in the repository with
[docs/phases.md](docs/phases.md), [docs/loom-run.md](docs/loom-run.md) and
[docs/orchestration.md](docs/orchestration.md).

## Install the plugin

The repository is also a Claude Code and Codex plugin, `runbook`, with skills for building,
recording and hardening a runbook. In Claude Code:

```console
/plugin marketplace add beyond10x/runbook
/plugin install runbook@runbook
```

The skills and what each needs: [plugin/README.md](plugin/README.md).

## Try it

Canon is a library of the `runbook` crate (the pin is `runbook/Cargo.lock`); no `canon` binary is
installed. It needs Rust, `jq`, `yq`, and Node 22 for the live view in `ui/`.

Install `runbook`, the programs it starts and the files it reads under one directory you name (it must
exist; the script builds with `cargo build --locked --release`, which takes minutes):

```console
scripts/install.sh --prefix <dir>
```

It writes `<dir>/bin/runbook`, `<dir>/libexec/runbook/` (the helper programs), and `<dir>/share/runbook/` (the
protocols, bindings, instructions, views and the files of the page, `VERSION` and `MANIFEST`, the list of every
file it wrote). In a git work tree it copies the bytes of the work tree of the files git tracks (`VERSION` names
HEAD and ends in ` dirty` when `git status` reports a change of a tracked file, index or work tree); a checkout whose git cannot be asked is refused
and nothing is written; from a source archive (no `.git`), the regular files that are not dot-files. Nothing is written elsewhere and no shell profile is changed; run again over the same prefix to
update it (a file the old `MANIFEST` lists that the new one does not is removed, nothing else). While it runs,
`<dir>/share/runbook/INSTALLING` is there: a prefix that keeps it is half installed (`runbook doctor` says
`incomplete install`, and a `runbook` started from its `bin` runs nothing from a checkout), and running the script over it again finishes the job. At its end it prints three lines,
one per shell; add the one for yours to its profile to put `<dir>/bin` on `PATH`:

```console
bash (~/.bashrc):  export PATH="<dir>/bin:$PATH"
zsh (~/.zshrc):    export PATH="<dir>/bin:$PATH"
fish (config.fish): fish_add_path '<dir>/bin'
```

The installed `runbook` runs from any directory and needs no checkout (`runbook --version` prints the version and the
commit; `runbook doctor` lists what it found and what is missing). With your own `protocol/` and `bindings/`
directories, name them: `runbook run <name> --protocols <dir> --bindings <dir> ...`.

Or take a release archive instead of building: a release tag builds two archives of such a prefix
(`.github/workflows/release.yml`), each with a `.sha256` file, and puts them on the tag's GitHub Release:
`runbook-<version>-x86_64-unknown-linux-gnu.tar.gz` (needs glibc) and
`runbook-<version>-x86_64-unknown-linux-musl.tar.gz` (static: every program runs without a C library, such as in
an `alpine` container; its `runbook` allocates through mimalloc). Check one and unpack it where the prefix should
be; the directory holds `bin/`, `libexec/runbook/` and `share/runbook/` as the script writes them, and its `bin`
goes on `PATH` as above:

```console
sha256sum --check runbook-<version>-<triple>.tar.gz.sha256
tar -xzf runbook-<version>-<triple>.tar.gz
runbook-<version>-<triple>/bin/runbook --version
```

The dry run uses an idea text you give it (`--intake`) and stub executors that write the
artifacts, prints every LLM command and runs none, with scripted approvals. It is `runbook run`:

```console
runbook init
runbook run sdc --intake idea.txt --dry
```

`runbook init` writes this `runbook.toml` (mode 600, no comment) into the working directory; the
binary finds it there and in every directory below it:

```toml runbook.toml
runs_dir = "runs"
confinement = "substrate"
max_wall_seconds = 3600
```

`runbook config` prints every value of a run and the file or option it comes from. The run's name is
generated and printed; any option of `runbook run` still wins over the file. A `runbooks = ["dir", ...]`
list in the file adds directories runbooks are loaded from, before the built-in set; `runbook list` prints
each runbook's name, version and directory.

From a checkout without installing, build `runbook` and the programs it runs once, in the repository root, and
start `runbook/target/debug/runbook` in place of `runbook`, with `driver/target/debug` and `watch/target/debug`
on `PATH`:

```console
(cd driver && cargo build --locked --bins)
(cd watch && cargo build --locked)
(cd runbook && cargo build --locked --bin runbook)
PATH="$PWD/driver/target/debug:$PWD/watch/target/debug:$PATH" runbook/target/debug/runbook run sdc --dry --intake <idea file> <the other options as above>
```

The checkout build finds the programs it starts itself in `driver/target/{release,debug}` and
`watch/target/{release,debug}` of the checkout (`runbook doctor` shows where), but the tools of the bindings
(`bindings/tools/sdc-tool.sh`, `sdc-node`) start `sdc-reply`, `sdc-findings` and the others by name: without those
directories on `PATH` the dry run above ends after 6 steps with no stub call, with them after 11 steps, as the
installed one does. The installed prefix needs nothing on `PATH` beside `<dir>/bin`: `runbook` puts
`<dir>/libexec/runbook` in front of the `PATH` of the programs it starts.

The options and the file's keys are in [docs/loom-run.md](docs/loom-run.md). The scripted checks and a real run: [Run it](https://beyond10x.github.io/runbook/docs/run-it).

## Repository layout

| Path | Holds |
|---|---|
| `protocol/` | The eight SDC protocols and `sdc-bugfix` |
| `cases/` | Fixture cases with expected decisions, run by `scripts/evaluate-cases.sh` |
| `driver/` | The Rust crate `sdc-tools`: the programs the bindings run and the tools around runs, with the tool bindings in `driver/examples/sdc/` ([docs/driver.md](docs/driver.md)) |
| `runbook/` | `runbook`, the command people type: `run`, `runs`, `decide`, `test`, `check`, `serve`, `mcp`, `doctor`, `list`, `parity`, `canon` ([docs/cli.md](docs/cli.md), [docs/loom-run.md](docs/loom-run.md)) |
| `watch/` | `sdc-watch`: file changes of a run |
| `goals/` | `sdc-goals`: checks of `sdc.goals/1` documents ([docs/requester.md](docs/requester.md)) |
| `ui/` | A live web view of a run |
| `decision/`, `ess/`, `tools/` | The decision contract, its ESS specification and its shell tools |
| `eval/` | Eval runner, adversaries and personas |
| `experiments/` | Experiment records, run summaries and reports |
| `website/` | The documentation site; its protocol data is written by `sdc-protocol-site` |
| `docs/` | Design notes, results and release notes |
| `scripts/` | Check and evaluate scripts, and `install.sh` (the install of `runbook`: [Try it](#try-it)) |
| `plugin/`, `.claude-plugin/` | The `runbook` plugin (the skills `workflow-builder`, `harden` and `record`) and its marketplace |
| `.engineering/planning/` | The planning store (AEP) |

Recorded runs (`runs/`) are not in this repository. Agents: [AGENTS.md](AGENTS.md).

## Status

A prototype. No interface is stable. Releases are source releases at bare-version tags such as
`0.17.0`; nothing is published to crates.io. The latest is 0.17.0 (2026-11-28).

- Notes per release: [CHANGELOG.md](CHANGELOG.md), [docs/releases/](docs/releases/) and
  [docs/releasing.md](docs/releasing.md).
- New in 0.17.0 over 0.16.0 (nothing is unreleased): a client uploads a dispatch's context as a tar archive and names
  it by `context_id`; the run event `runbook.route-pod-time` answers each UTC day and a live run answers its pod time
  so far; the views `routes` and `catalog` answer `wake_on_submit`, and the catalog the price per hour and the
  gateways' base URLs; a container image runs one headless agent session (`container/session/`); the daemon API
  says whose clock its instants are and which wake answer ends a gateway's spend ceiling. No change is breaking. No
  evaluation run was made on this code ([docs/releases/0.17.0.md](docs/releases/0.17.0.md)).
- New in 0.16.0 over 0.15.0: the row of the view `routes` answers the route's
  `start_wait_seconds`, how and when its newest wake was answered, the day's newest refusal for the wake cap with the
  cap in force, and whether a run that wakes the route now would join a wake in flight. No change is breaking. No
  evaluation run was made on this code ([docs/releases/0.16.0.md](docs/releases/0.16.0.md)).
- New in 0.15.0 over 0.14.0: a delegation can change a repository the operator lists in
  `runbook.toml` on its own branch, a first slice at `--confinement local` only; a route of any kind takes a daily spend
  or call cap, and the view `routes` answers each route's figures of the day; a wake of a managed route is booked only
  when the gateway took it; the agent node of a delegation gets no more turns than its run has model calls left;
  `runbook.toml` names the daemon's context roots; the aep pin is aep 0.81.0 with static musl archives, and the driver
  tests run that static aep on every Linux host. Three changes are breaking: a missing context root is created with
  mode 0700 and a root with a group or other write bit stops the start, the copy of a run's context leaves out `.git`
  and excluded paths within a bound, and a managed route with a pod price counts the pod's time against its daily wake
  cap. No evaluation run was made on this code ([docs/releases/0.15.0.md](docs/releases/0.15.0.md)).
- New in 0.14.0 over 0.13.0: a release tag builds gnu and static musl archives of an installed
  prefix ([docs/releasing.md](docs/releasing.md), "The archives"); `runbook` links Loom 0.63.0; a failed model call
  booked after its step ended no longer fails a run, and a caller that hangs up ends its call at the gateway; a case of
  a run ended at a cap shows the cap and not `Stuck`; the bindings checks leave out route files. One change is
  breaking: a daemon run takes a model route, named or the default, only when it has a model step, so a run whose
  programs all name the budget 0 takes no route and wakes nothing. No evaluation run was made on this code
  ([docs/releases/0.14.0.md](docs/releases/0.14.0.md)).
- New in 0.13.0 over 0.12.0: the daemon declares named model routes, starts a run only on a
  route that can answer, relays and books every model call of a run on a route, takes a delegation and lists what a
  delegation may name; a Claude Code session with the plugin delegates through it; the daemon's run page watches a
  live run and shows its case tree, products, metrics and route; a command of a program step has its own deadline,
  retry and poll; `runbook` links Loom 0.62.1. Three changes are breaking: a daemon run with a `model` decider reaches
  its model only through the relay (its adapter reads `RUNBOOK_ROUTE_FILE`, and the daemon listens on loopback), a
  daemon run whose last program failed ends `failed: step ...` instead of `runtime-failure`, and the plugin denies a
  Claude Code session's Agent and Workflow calls. No evaluation run was made on this code
  ([docs/releases/0.13.0.md](docs/releases/0.13.0.md)).
- New in 0.12.0 over 0.11.0: a bug fix hands back only with a spec reference, as a check
  program says; the model programs of `runbook run` and of a daemon run with a `model` decider reach a model through
  a `[gateway]` address and token instead of a login; the forge runs the driver tests, and the UI test step costs
  less. One change is breaking: a bug-fix run ends `fixed` only when the check program says the description
  references a spec (a runbook of another repository binds its own check after `--` of `handback-check`). No
  evaluation run was made on this code ([docs/releases/0.12.0.md](docs/releases/0.12.0.md)).
- New in 0.11.0 over 0.10.0: `runbook` links Loom 0.61.0, so a program step may run up to
  14400 s (`timeout_seconds`), `runbook check` names a `timeout_seconds` out of its executor's range, a bug-fix check
  runs in a git tree and a check whose command is not found is a program error of the step, and the cycles suite
  answers build and test commands from recordings. One change is breaking: a `*` row of a binding's result table no
  longer matches a run killed at its timeout (add a `timeout` row with the result `*` gave). No evaluation run was
  made on this code ([docs/releases/0.11.0.md](docs/releases/0.11.0.md)).
- New in 0.10.0 over 0.9.3: a `runbook.toml` supplies the defaults of `runbook run` and names
  the directories runbooks are loaded from; a daemon run is never unbound, takes an autonomy level and a decider and
  records the step in flight; a binding names the per-call budget of its programs; the Products tab lists what the run
  wrote. Two changes are breaking: the daemon has no built-in confinement (start it with `--default-confinement`, or
  name `confinement` in the submit), and `runbook run` has no money limit built in. No evaluation run was made on this
  code ([docs/releases/0.10.0.md](docs/releases/0.10.0.md)).
- New in 0.9.3 over 0.9.2: Loom `d8944d49` is linked, in which a rejection gives an
  action a new allowance of runs (`budget.runs_per`, `budget.rework_limit`, `budget.rework_on`; `change.implement`
  of the story runbook uses it), `runbook check` and `scripts/check-bindings.sh` refuse by name what Loom refuses in
  a `budget`, and the inspector does no work while no page looks at it. Nothing is breaking. No evaluation run was
  made on this code ([docs/releases/0.9.3.md](docs/releases/0.9.3.md)).
- New in 0.9.2 over 0.9.1: `runbook run` writes `runner.json` and one `action_started`
  line when an action starts, the inspector shows the step in flight and tells a live runner from one that is
  gone, and the Now band no longer says "Stopped: step budget spent" between two steps. Nothing is breaking. No
  evaluation run was made on this code ([docs/releases/0.9.2.md](docs/releases/0.9.2.md)).
- New in 0.9.1 over 0.9.0: `scripts/install.sh --prefix <dir>` installs `runbook`,
  the programs it starts and the files it reads from a checkout ([Try it](#try-it); there is no binary to
  download), `runbook --version` prints the version and the commit of the build, and an installed `runbook`
  puts `<prefix>/libexec/runbook` in front of the `PATH` of the programs it starts. Nothing is breaking. No
  evaluation run was made on this code ([docs/releases/0.9.1.md](docs/releases/0.9.1.md)).
- New in 0.9.0 over 0.8.0: the settings file of a run is TOML (breaking: a JSON
  file is refused, `docs/loom-run-settings.md` has the new places), the daemon's page starts a run (a
  form with a runbook, an intake and a confinement level the person picks; the header says "watch" or
  "operate"), `scripts/check-bindings.sh --exits <root>` checks a runbook in another repository, and the
  ESS pin is 0.98.0. No evaluation run was made on this code
  ([docs/releases/0.9.0.md](docs/releases/0.9.0.md)).
- New in 0.8.0 over 0.7.0: the run inspector has a Products tab that lists the
  files a step left under `work/` and shows one as text, Loom `c9b4c177` is linked (a model node that
  was not called no longer counts against `budget.max_runs`), the bindings state their exits
  (`exits.error`, `exits.not_called`; `sdc-node` exits 79 where it prints "not called"), and `runbook
  test` takes `--cycle-timeout` and `--list`. No evaluation run was made on this code
  ([docs/releases/0.8.0.md](docs/releases/0.8.0.md)).
- New in 0.7.0 over 0.6.0: the old driver runtime is deleted (`sdc-drive`
  and the trial, cycle and watch scripts are gone; a run is `runbook run`, the package `sdc-drive`
  is `sdc-tools`), a refusal of Loom ends a run `refused` with exit 12 and a named `cause`, and
  `runbook test` takes `--workers` and `--only` through Loom's selection, and the daemon refuses a
  `submit-run` that names a missing session as `no-session` before `below-floor`. No evaluation run was
  made on this code ([docs/releases/0.7.0.md](docs/releases/0.7.0.md)).
- New in 0.6.0 over 0.5.0 (nothing is unreleased): `runbook run` routes decisions by autonomy level
  from `tools/autonomy-levels.json` and `runbook run --recorded <source>` re-drives a case tree from a
  recording, `runbook canon` runs the linked Canon library (`runbook doctor` needs no `canon`
  binary), and the run inspector is read-only; its acts and the options `--write`, `--write-only` and
  `--principal` are gone. The three evaluation runs of record `parity-loom-strong-4` delivered 0 of 3
  ([docs/releases/0.6.0.md](docs/releases/0.6.0.md)).
- New in 0.5.0 over 0.4.1: `runbook run <runbook>` runs a case in process on
  the Loom engine and the command `runbook loom-run` is gone, `runbook test <suite>` runs a tree
  suite, the decider and every model node are Rust programs, and `sdc-experiment run` starts runs
  only with `runbook run`; the replay options of `runbook run` are refused and no measured run has
  used this tree ([docs/releases/0.5.0.md](docs/releases/0.5.0.md)).
- New in 0.4.1 over 0.4.0: a fix (a model step of `runbook loom-run` that
  started no adapter costs nothing), the ESS specification and the product checks on ESS 0.97.3 with
  the daemon's synthesized suite committed, the reference check `sdc-check-unreferenced`, the two
  evaluation tools reading a loom-run directory, and UI test children that end with their parent; no
  protocol or behaviour change ([docs/releases/0.4.1.md](docs/releases/0.4.1.md)).
- New in 0.4.0 over 0.3.1: the daemon (`runbook serve`, its HTTP API, event
  streams, MCP and an embedded page, on a stub runtime that runs no real case) with `runbook run
  --detach`, `runbook runs` and `runbook decide` as its client, and `runbook loom-run`, which runs
  one case on a pinned `b10x-loom` binary
  ([docs/releases/0.4.0.md](docs/releases/0.4.0.md)).
- Three trials are written up: [Trial 1](docs/trial-1.md) (a real LLM; round 1 stopped, as
  designed, on three scope-changing questions for a person), [Trial 2](docs/trial-2.md) (a
  late-found ambiguity and the loop that repairs it; verified with stub executors, the real-LLM
  run is in its run notes) and [Trial 3](docs/trial-3.md) (autopilot runs of the to-do idea:
  five of the eight runs of the batch tree at `acd6f12` passed; the limits are in
  [docs/releases/0.1.0.md](docs/releases/0.1.0.md)).

## Licence

Apache-2.0, see [LICENSE](LICENSE).
