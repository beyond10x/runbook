---
format: aep.planning-md/3
id: story:a-dispatch-uploads-its-context
kind: story
status: active
title: A dispatch uploads its context as a tar archive and submits a run or a delegation with its id
summary: upload-context stores a checked tar under the state directory; submit-run and delegate take context_id; the upload is removed after the copy or one hour after it was made
tags:
- consumer-asks-2026-11-28-batch-2
relations:
- informed_by: story:context-roots-are-keys-of-runbook-toml
- depends_on: story:pod-time-is-booked-per-utc-day
scope:
- confidence: cited
  path: docs/daemon-api.md
- confidence: cited
  path: ess/domains/daemon.yaml
- confidence: cited
  path: ess/generated
- confidence: inferred
  path: runbook/Cargo.toml
- confidence: cited
  path: runbook/src/api/mod.rs
- confidence: cited
  path: runbook/src/api/routes.rs
- confidence: cited
  path: runbook/src/commands.rs
- confidence: cited
  path: runbook/src/config.rs
- confidence: inferred
  path: runbook/src/context_upload.rs
- confidence: cited
  path: runbook/src/state.rs
- confidence: inferred
  path: runbook/tests/daemon
revision: 6
transitions:
- {from: "draft", to: "proposed", at: "2026-11-28T15:28:47Z", actor: "human:operator", revision: 2, executor: "agent:runbook"}
- {from: "proposed", to: "active", at: "2026-11-28T15:39:54Z", actor: "human:operator", revision: 6, executor: "agent:runbook"}
---
## Outcome

A client that has no directory on the daemon's host sends its context as an upload, gets a context id, and submits a run
or a delegation with that id. The daemon stores the upload under its state directory, unpacks it with checks, copies it
into the run's workspace as it copies a `context_path`, and removes it afterwards.

## Context

A consumer repository (a dev operator's dispatcher) and a consumer that runs agent sessions on a cluster, 2026-11-28,
relayed by the operator session. Both run on a machine that is not the daemon's host, so a `context_path` under a
context root is no option for them. Sizes: review contexts are 36 to 64 KB, workspace archives up to some MB. A
reference the daemon fetches was declined: it would need source credentials in the daemon.

What runbook has on this branch (`276a8b4f`; read):

- A run's context is a directory on the daemon's host. `submit-run` takes `context_path` (`runbook/src/commands.rs:499-506`)
  and `delegate` takes `workspace` (`runbook/src/commands.rs:769`; the ESS members `ess/domains/daemon.yaml:1054` and
  `:1160`); the delegate member is named `workspace`, so "context id as an alternative to `context_path`" is, for
  delegate, an alternative to `workspace`.
- The path is admitted only when it is an existing directory under a context root, symbolic links and `..` resolved first
  (`Daemon::context_under_roots`, `runbook/src/commands.rs:2915-2922`); a refusal is `context-outside-roots` 422
  (`runbook/src/commands.rs:1692`, `:2013`, `:272`, `:283`; `docs/daemon-api.md:1064`).
- Before the run starts the daemon copies the directory into `<state dir>/workspaces/<run_id>/`
  (`crate::context_copy::copy`, `runbook/src/commands.rs:3239-3243`; `docs/daemon-api.md:520-545`, `:1288`): directories
  and regular files only, `.git` and the exclude list left out, symbolic links skipped, every directory opened below the
  root one name at a time without following a link, bounds `copy_max_entries` (default 50,000) and `copy_max_bytes`
  (default 256 MiB) checked before the first write (`runbook/src/context_copy.rs:32-36`, `:179`).
- Commands are `POST /daemon/commands/<name>` with a JSON body, views `GET /daemon/views/<name>`
  (`runbook/src/api/routes.rs:1-3`, `:46-52`; the command list is `COMMANDS`, `:14`). Every command route reads its body
  through `read_body`, at most `MAX_BODY_BYTES` = 6 MiB + 64 KiB, a longer declared length or stream refused `413` before it
  is read whole (`runbook/src/api/mod.rs:33`, `:55-62`, `:64-76`; `docs/daemon-api.md:1050-1052`). One middleware,
  `auth::guard`, wraps every route (`runbook/src/api/mod.rs:163`; `runbook/src/api/auth.rs:179-`).
- The daemon's file reads the top-level key `context_roots` (`runbook/src/config.rs:42`, `:745`) and `[delegation]`
  `copy_max_*` (`runbook/src/config.rs:636`).
- Ids of runs are `uuid` v7 (`runbook/src/commands.rs:1674`).
- The MCP tools carry JSON; the daemon's MCP list does not include a binary body (`runbook/src/mcp/tools.rs`,
  `runbook/src/mcp/rpc.rs:24`).
- No tar reader is among the first thirty lines of `runbook/Cargo.toml` (`:11-30`) nor in `driver/Cargo.toml` (grep for
  `tar`: no hit); a dependency is the implementor's choice and is timed (inferred: the rest of the lock file was not
  read). No gzip reader is wanted: the body is a plain tar.

## What this story does

ESS first (`ess/domains/daemon.yaml`: the commands `SubmitRun` at `:1048` and `Delegate` at `:1154`, a new command for the
upload with its errors, a member `context_id` on `sdc.daemon.Run` at `:515`, and the type `ContextId`), then the code,
then `docs/daemon-api.md` and the state-directory table (`:1280-1288`). Where ESS holds no raw body (inferred, not
checked), the upload route is documented in `docs/daemon-api.md` only, as the floor's `401`, `403` and `415` are
(`docs/daemon-api.md:1055-1059`), and the commands that take the id are in ESS.

1. A new client command route, `POST /daemon/commands/upload-context`, authenticated as every client command is (it goes
   through `auth::guard` like the others; no route is added outside the guard). The body is a tar archive, as
   `git archive --format=tar` makes it, and only a plain tar: no gzip. A body that is not a tar is refused `400`
   `context-not-tar`, and a gzip body (its first two bytes are `1f 8b`) is the case the reason names; no gzip reader is
   added and none is a dependency. The first 512-byte block decides: a body whose first block is no tar header (a
   checksum that does not hold, no `ustar` magic and no empty block, or an empty body) is `context-not-tar`; an archive
   that starts well and then fails (a truncated block, a bad checksum later) is `context-archive-unreadable`. The answer
   is `{ "context_id": "<id>" }`; the id is an unguessable text (a uuid as the run ids are).
2. The daemon stores it under `<state dir>/contexts/<id>/`: first into a temporary directory of its own beside it, then
   renamed once every check passed, so a refusal leaves nothing. Directories are `0700`, files `0600` plus the owner's
   execute bit when the archive had one; setuid, setgid and sticky bits are dropped.
3. The unpack checks, each a refusal (`400`, a named code, the entry named, nothing written):
   - an absolute path, or a path with a `..` part, an empty part, a NUL, or one longer than 4096 bytes;
   - a symbolic link or a hard link whose target is absolute or, resolved against the entry's place in the archive, leaves
     the tree; a hard link whose target is not an earlier entry of the archive;
   - an entry whose path passes through an earlier link of the archive (no write through a link);
   - a device, a character or block special file, a fifo or a socket; any other entry type; a sparse entry;
   - a path twice in the archive;
   - more entries than `[delegation] copy_max_entries`, or more unpacked bytes than `[delegation] copy_max_bytes` (the
     bounds of the copy into the workspace, so an accepted upload cannot fail at the copy for size). The count is of the
     bytes actually unpacked, never of the sizes the headers declare, and it stops the unpack at the bound.
   An unreadable archive (a truncated header, a bad checksum) is a refusal with its own code. The codes are named in
   ESS and the documentation (`context-not-tar`, `context-archive-unreadable`, `context-entry-refused` with the entry
   kind named, `context-upload-over-bound`, `context-given-twice`, `context-taken`, `no-such-context`); the exact
   spelling of the others is the implementor's, fixed in ESS first. `context-not-tar` is spelled as here because the
   gzip refusal is named by it in this story's acceptance.
4. The body limit: the route has its own, the key `context_upload_limit_bytes` of `runbook.toml` (default 64 MiB), checked
   on the declared length and while the body streams, `413` as the other commands refuse an over-long body. The 6 MiB +
   64 KiB limit of the other commands stays for them (`runbook/src/api/mod.rs:33`, `docs/daemon-api.md:1050`); the key
   is documented with the file's other keys. The key stays (the body is a plain tar, so it is no smaller than the
   files): a workspace archive is a `git archive` of one commit and is sized like the repository. Measured in this
   worktree at `276a8b4f`, `git archive HEAD | wc -c` is 36,239,360 bytes (34.6 MiB; the plain tar, 512-byte blocks);
   the shared limit is 6 MiB + 64 KiB = 6,356,992 bytes, so any repository above 6 MiB is refused by it, and this one is
   5.7 times over it. The default 64 MiB takes this repository and is no more than the copy's own `copy_max_bytes`
   default (256 MiB), so an accepted upload is not refused at the copy for size.
5. `submit-run` takes `context_id` and `delegate` takes `context_id`, each as an alternative to `context_path` and
   `workspace`. Both given is refused by name (`context-given-twice`, `400`). Neither given is no context, as today: the
   request said "exactly one; neither refused", which would refuse every run without a context, so the story keeps
   today's behaviour and says so here. A context id is not subject to the context roots (it is the daemon's own
   directory); an unknown, expired or already taken id is refused `422` `no-such-context`, or `context-taken` when a run
   holds it, naming the id. The run's row answers `context_id` and no `context_path`; the daemon's directory is not an
   address a client reads.
6. Lifetime. A submit or delegation that names an id takes the upload for its run when it is admitted: the id is held by
   that run and the sweep leaves it alone. The upload is removed once the run copied it into its workspace
   (`runbook/src/commands.rs:3243`, the copy that exists), also when the copy failed, and when the run ended or was
   cancelled before it copied (the cancel before the copy removes it at once). An upload no run took is removed one hour of the daemon's clock after it was made. The
   sweep runs at each upload and at the daemon's start (no thread), and an expired id is refused whether or not the sweep
   has run, so a test on a `SetClock` proves it without a sleep. At start the sweep also removes the uploads that a run no
   longer live had taken.
7. MCP gets no tool for it: the body is binary (the tool results and arguments are JSON); the MCP tools `submit_run` and
   `delegate` take `context_id` as members of the JSON they already pass (inferred: the tool schemas follow the
   OpenAPI members; not read). The documentation says so.
8. `docs/daemon-api.md`: the route, the checks, the codes, the limit, the lifetime, the new member of the two commands,
   and the state directory table gets a row for `contexts/<id>/` (`docs/daemon-api.md:1280-1288`).

Security review is required before merge: an archive from a client is parsed and written on the daemon's host, with
links, paths and bounds as the attack surface. The review reads the unpack, the rename, the sweep and the copy that
follows, and writes a failing case for each unsafe entry kind it can think of. Its findings are recorded (see
Acceptance, "Security review record").

## Acceptance

Cases run on `Daemon::start_with_clock` with a `SetClock` and a stub runtime where the daemon's own runtime is not the
subject; archives are built by the test in memory. Each case runs under 5 s and uses no network beyond loopback.

- A round trip: upload a plain tar of a few files, get an id, `submit-run` with `context_id`, and the run's workspace
  holds the files without `.git`, the exclude list applied as for a `context_path`; the upload's directory is gone after
  the copy; the same id submitted again is refused `no-such-context`.
- The same round trip through `delegate` with `context_id`.
- A gzip body is refused: a gzip-compressed tar (or the two bytes `1f 8b` and filler) is refused `400` `context-not-tar`,
  and nothing is under `contexts/` afterwards. There is no gzip round trip.
- File modes: after an accepted upload the directories under `contexts/<id>/` are `0700` and the files `0600` (plus the
  owner's execute bit for an entry that had one); an entry with the setuid, setgid or sticky bit set arrives with
  those bits dropped. Read from the stored tree, `stat` mode by mode.
- The upload is removed after a failed copy: a run that takes the id and whose copy fails (the case makes the workspace
  directory unwritable, or the copy's bound refuse, with a low `copy_max_bytes` set after the upload's own check)
  leaves no `contexts/<id>/`.
- The upload is removed after a cancel before the copy: a run that holds the id and is cancelled before its copy
  leaves no `contexts/<id>/`.
- The start-time sweep: a daemon restarted over a state directory that holds (a) an upload whose run is gone (no live
  run holds it) and (b) an upload older than one hour of the clock removes both at start, and keeps an upload that a
  live run holds and one younger than an hour that no run took. The case builds the second daemon on the first's state
  directory with a `SetClock` and asserts the directory listing.
- A second run naming a taken id is refused: while a first run holds `context_id` and has not copied (its start waits,
  for instance on a route that is not ready within `start_wait_seconds`), a `submit-run` naming the same id is refused
  `422` `context-taken`, naming the id; the first run is unaffected.
- The run's row: the views `run` and `runs` answer `context_id` for a run that took an upload and no `context_path`
  member for it (the member is absent, not null); a run with a `context_path` answers `context_path` and no
  `context_id`.
- Refusals, each its own case, each a `400` with its named code and no file under `contexts/` afterwards (the directory
  listing is asserted empty):
  - an absolute path;
  - a `..` path;
  - a path longer than 4096 bytes (4097 refused, 4096 accepted);
  - a path with a NUL byte;
  - a path with an empty part (`a//b`, and a trailing `/` on a file entry);
  - a symbolic link whose target is absolute;
  - a symbolic link whose target is `..`-relative out of the tree (the "symlink leaving the tree");
  - a hard link to a path outside the archive;
  - a hard link to an entry that is not earlier in the archive (a later one);
  - an entry written through an earlier symbolic link of the archive;
  - a sparse entry (a GNU sparse typeflag `S`, and a pax sparse record);
  - a character device, a block device and a fifo, each its own case; and any other typeflag that is not a regular
    file, a directory, a symbolic link or a hard link (for example `7`, or an unknown letter);
  - a duplicate path;
  - too many entries (with a low `copy_max_entries`);
  - too many unpacked bytes (a low `copy_max_bytes`; the count is of the bytes unpacked, and the refusal comes when
    the bound is passed);
  - a truncated archive, `context-archive-unreadable`.
- A symbolic link or a hard link that stays inside the tree is accepted, and the workspace copy skips the symbolic link
  as it does (`docs/daemon-api.md:527-531`).
- The route's body limit: a body over `context_upload_limit_bytes` (set low) is refused `413`; one under it passes; a
  submit with the 6 MiB + 64 KiB limit unchanged still refuses a larger body. The default of the key is 64 MiB (read
  from the configuration's defaults), and the documentation gives the reason of item 4.
- Both `context_id` and `context_path` (or `workspace`) given: refused `context-given-twice`, nothing submitted. Neither:
  as today.
- A context id is accepted with no context root set; a `context_path` still needs one.
- Expiry under `SetClock`: upload, move the clock 59 minutes: the id is still usable; upload another and move to 61
  minutes after the first: the first directory is gone after the second upload (sweep), and a submit naming it is refused
  `no-such-context`; an id a submit took is not removed at 61 minutes while its run waits.
- A request without the daemon's token is refused as the other commands are.
- The docs rows of item 8 exist in `docs/daemon-api.md`: a grep finds the route `POST /daemon/commands/upload-context`,
  each code of item 3 (`context-not-tar`, `context-archive-unreadable`, `context-entry-refused`,
  `context-upload-over-bound`, `context-given-twice`, `context-taken`, `no-such-context`), the key
  `context_upload_limit_bytes` with its default and the 36,239,360-byte measurement of item 4 (or the implementor's
  recomputed number, stated), the lifetime (one hour, taken by a run, removed after the copy, the sweep at upload and at
  start), the member `context_id` of the two commands and of the run row, and the row for `contexts/<id>/` in the
  state-directory table.
- The OpenAPI document and the generated files under `ess/generated/` carry what ESS holds (generated, never edited by
  hand).
- Security review record: the security reviewer's findings are recorded as a `review-result` artifact in this planning
  store, with the relation `reviews` to this story (an id of the form
  `review-result:security-a-dispatch-uploads-its-context-pass-1`; its body has a findings block), and it lists the
  failing cases the reviewer added (test names and the entry kind each attacks). The story is moved to `implemented`
  only with that artifact present and linked; the reviewer writes no artifact itself, the integration records it from
  the reviewer's findings.
- Timing: each case runs under 5 s (the whole of this story's cases are a module of the one test binary, so the
  step's 120 s budget is shared; the implementor times them and names any case over 5 s).

## Scope

Cited unless marked inferred.

- Crate `runbook`: `runbook/src/api/mod.rs` (the route and its own body limit, `read_body` `:55-62`), `runbook/src/api/routes.rs`
  (`COMMANDS` `:14`, a new route that is not a JSON command: inferred a separate handler), `runbook/src/commands.rs`
  (`SubmitRun` `:499`, `Delegate` `:769`, the admission at `:1692` and `:2013`, `context_under_roots` `:2915`, the copy at
  `:3243`, the sweep at daemon start `:1377-1405`), `runbook/src/config.rs` (the new key beside `context_roots` `:42`,
  `:745`), a new module for the unpack (inferred: `runbook/src/context_upload.rs`), `runbook/src/state.rs` (the `contexts/`
  directory beside `workspaces/`, `:292-293`; the run's `context_id`, beside `context_path` `:107`),
  `runbook/Cargo.toml` (a tar reader, no gzip reader; inferred). Tests under `runbook/tests/daemon/` (a new module with a
  `mod` line in the one binary; inferred).
- `ess/domains/daemon.yaml` and its generated output under `ess/generated/`; `docs/daemon-api.md`;
  `docs/model-routes.md` is not touched.
- Parallel safety: this story shares `ess/domains/daemon.yaml`, `ess/generated/` and `docs/daemon-api.md` with
  `story:pod-time-is-booked-per-utc-day`, `story:the-routes-row-answers-the-declared-route-keys` and
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`, and `runbook/src/commands.rs` (the submit and
  delegate commands) with the first two, whose changes are in other functions.
- The shared `run_row` and `sdc.daemon.Run` with `story:pod-time-is-booked-per-utc-day`: that story gives `run_row` its
  route table and adds `pod_time` to the member list of `sdc.daemon.Run` and the views `runs` and `run`; this story
  adds `context_id` to the same `sdc.daemon.Run` and the same row function (and the `context_path` member's
  absence). Both edit the same function and the same entity in `ess/domains/daemon.yaml`.
- Merge order into the integration branch (the batch's, decided): `story:an-agent-session-runs-in-a-container-image`,
  `story:the-routes-row-answers-the-declared-route-keys`, `story:pod-time-is-booked-per-utc-day`, this story,
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`. This story merges after
  `story:pod-time-is-booked-per-utc-day` and before the last; it `depends_on` `story:pod-time-is-booked-per-utc-day` (the shared `run_row`,
  `sdc.daemon.Run` and `runbook/src/commands.rs`; the line cites of this story are those of `276a8b4f` and move when
  the first two merge: the implementor finds each by its symbol), and
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling` `depends_on` this one.
- The integration branch owns the regeneration of `ess/generated/` after each merge and writes the `CHANGELOG.md`
  `[Unreleased]` lines; an implementor does not edit `CHANGELOG.md`. `docs/model-routes.md` is not touched.

## Out of scope

- A reference the daemon fetches (a repository URL, a bucket): declined; it would need source credentials in the daemon.
- A tool of the MCP server for the upload.
- A resumable or chunked upload, an upload of a path by the client's own tool, deleting an upload by hand.
- Changing the copy into the workspace, its exclude list or its bounds.
- Encryption of an upload at rest.
