# Session image

A container image that runs one headless Claude Code session from a brief file, writes a status file and exits with
the harness's exit code. An orchestrator starts one container per session; the runbook daemon does not start it.

- `Dockerfile`: a node base image pinned by digest, Claude Code installed from npm as
  `@anthropic-ai/claude-code@2.1.332` (the pin is the `ARG CLAUDE_CODE_VERSION` of the Dockerfile; a test of the crate
  fails when this line names another version), the static musl build of `session-supervisor` as the entry point, the
  numeric user `10001:10001`, and the label `org.opencontainers.image.revision` with the commit of the build.
- `supervisor/`: the Rust crate `session-supervisor` with the entry point `session-supervisor`, the stub model
  `session-stub-model` of the image checks and `session-harness-standin`, the `claude` of its fast tests (only the
  entry point is in the image).

The image holds no credential: no `ANTHROPIC_*` variable, no login, no `.claude.json` and no config file with a key.
The token comes at run time, in the environment or in a file.

## Build and check

`task test:session-image` (needs docker and a network fetch for the base image and the npm package) builds the
supervisor for `<arch>-unknown-linux-musl` with cargo, builds the image from a context that holds only that binary,
tags it `session-supervisor:<crate version>-<short commit>` (`-dirty` appended for a tree with uncommitted changes),
runs the `#[ignore]`d checks of `supervisor/tests/image.rs` against it and prints the tag and the commit. Nothing is
pushed to a registry.

The fast tests of the crate (`supervisor/tests/`) run in `task check`.

## Variables

| Variable | Use |
|---|---|
| `SESSION_BRIEF_FILE` | the file of the brief; required, no default. Unset, absent or unreadable: `brief-missing`; zero bytes or only whitespace (any Unicode whitespace, the vertical tab too): `brief-empty` |
| `ANTHROPIC_BASE_URL` | the model address, `http://` or `https://`; required. The supervisor opens one TCP connection to its host and port before it starts the harness and sends nothing on it |
| `ANTHROPIC_AUTH_TOKEN` | the token, when `SESSION_TOKEN_FILE` is unset |
| `SESSION_TOKEN_FILE` | a file whose first line is the token, read once; when set it wins over `ANTHROPIC_AUTH_TOKEN` |
| `SESSION_STATUS_FILE` | the status file; the image sets `/session/status/status.json` |
| `HOME` | the session's home; the image sets `/session/home` |
| `CLAUDE_CONFIG_DIR` | the Claude config home; the image sets `/session/home/.claude` |
| `TMPDIR` | temporary files; the image sets `/session/tmp` |
| `SESSION_WORK_DIR` | the working directory of the session; the image sets `/session/work` |

The supervisor makes `HOME`, `CLAUDE_CONFIG_DIR`, `TMPDIR` and `SESSION_WORK_DIR` when they are missing, so an empty
scratch mount serves. It sets `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and `DISABLE_AUTOUPDATER=1` for the harness.

The token goes into the harness's environment only (as `ANTHROPIC_AUTH_TOKEN`): never into an argument, the status
file or the log. Given in `SESSION_TOKEN_FILE`, it is in no variable of the container, so `docker inspect` does not
show it; given in `ANTHROPIC_AUTH_TOKEN`, it is in the container's configuration. Inside the container the harness's
environment is readable by its own user (`/proc/<pid>/environ`). A process list of the container shows `claude -p --output-format json --input-format text` and any
arguments given to the container; the brief is the harness's standard input (`--input-format text`, which
`claude --help` of the pinned version documents for `--print`), so it is no argument and no line of a process list.
Arguments given to the container (`docker run <image> --allowedTools Read`) follow those of the supervisor.

## Exit codes

The container exits with the harness's exit code. A harness ended by a signal gives 128 plus the signal. The
supervisor's own codes are 70 to 77; a harness could exit with one of them too, and the status file's `state` tells
the two apart.

| Code | State | Reason |
|---|---|---|
| 70 | `not-started` | `brief-missing` |
| 71 | `not-started` | `brief-empty` |
| 72 | `not-started` | `token-file-unreadable: SESSION_TOKEN_FILE`, `token-file-empty: SESSION_TOKEN_FILE` |
| 73 | `not-started` | `base-url-unset: ANTHROPIC_BASE_URL`, `base-url-invalid: ANTHROPIC_BASE_URL` |
| 74 | `model-unreachable` | `model-unreachable: <host>:<port> refused the connection` (or could not be resolved, did not answer within 5 s) |
| 75 | `not-started` | `harness-missing: no claude on PATH`, `harness-not-started: <error>` |
| 76 | none | `SESSION_STATUS_FILE` unset, or the status file cannot be written (named in the log) |
| 77 | `not-started` | `dir-unwritable: <variable>` |
| 143, 130 | `failed` | `stopped: SIGTERM`, `stopped: SIGINT` (see Stopping a session) |

The log (standard error) says which file or variable a refusal is about; it names no token.

## Stopping a session

The supervisor is the container's first process (PID 1), and it catches SIGTERM and SIGINT: `docker stop`, or a
cluster stopping the pod, ends the session with a status file. It passes the signal on to the harness's process
group (the harness and every process it started), waits up to 3 s for the harness to end, then sends that group
SIGKILL. It writes the status file with `state: failed` and `reason: stopped: SIGTERM` (or `SIGINT`) and exits with
128 plus the signal: 143 for SIGTERM, 130 for SIGINT. The 3 s fit within the 10 s of `docker stop` and the 30 s
grace period of a cluster; a grace period under 3 s can kill the supervisor first, and then no status file is
written.

A process the harness started and left running (a background command of a tool) does not hold the session: once
the harness exits, the supervisor reads what is left of its standard output for at most 2 s, writes the status file
and exits, and the container's processes end with it. Before it exits, the supervisor reaps the ended processes it
inherited as PID 1, so the image needs no `--init`.

## Status file

Written once, as a temporary file beside it that is renamed over it:

```json
{"state": "succeeded", "exit_code": 0, "final_message": "the result of the session", "reason": null}
```

- `state`: `succeeded` (the harness exited 0), `failed` (it exited with another code, was ended by a signal, or the
  session was stopped),
  `not-started` (the supervisor refused, or the harness could not start) or `model-unreachable`.
- `exit_code`: the code the container exits with.
- `final_message`: the `result` of the harness's JSON result, `null` where it printed none.
- `reason`: the named cause for every state but `succeeded`; it names a variable or an address, never a token.

## Writable paths

Every path the session writes. With these as scratch mounts writable by the image's user `10001:10001`
(`docker run --read-only --tmpfs <path>:uid=10001,gid=10001`, or volumes in a cluster) the root filesystem is
read-only; `supervisor/tests/image.rs` runs the image that way, with exactly this list. A tmpfs mount without the
`uid` belongs to root, and the session cannot write it.

- `/session/home` (`HOME`), which holds the Claude config home `/session/home/.claude` (`CLAUDE_CONFIG_DIR`):
  Claude Code writes beside its config home too.
- `/session/tmp` (`TMPDIR`).
- `/session/work` (`SESSION_WORK_DIR`), the working directory.
- `/session/status` holds the status file and its temporary file: mount a directory the orchestrator reads.
