---
format: aep.planning-md/3
id: story:the-routes-row-answers-the-declared-route-keys
kind: story
status: active
title: The routes and catalog views answer the route keys a client otherwise reads from runbook.toml
summary: wake_on_submit on both rows, price_per_hour_micro_usd and the gateways by name with their base URL on the catalog; alias already answers model; no token in any view
tags:
- consumer-asks-2026-11-28-batch-2
relations:
- informed_by: story:daemon-catalog-lists-what-a-delegation-may-name
- informed_by: story:daemon-declares-model-routes
scope:
- confidence: cited
  path: docs/daemon-api.md
- confidence: inferred
  path: docs/model-routes.md
- confidence: cited
  path: ess/domains/daemon.yaml
- confidence: cited
  path: ess/generated
- confidence: cited
  path: runbook/src/commands.rs
- confidence: inferred
  path: runbook/src/mcp/tools.rs
- confidence: cited
  path: runbook/src/routes.rs
- confidence: inferred
  path: runbook/tests/daemon/catalog.rs
revision: 6
transitions:
- {from: "draft", to: "proposed", at: "2026-11-28T15:27:22Z", actor: "human:operator", revision: 2, executor: "agent:runbook"}
- {from: "proposed", to: "active", at: "2026-11-28T15:39:54Z", actor: "human:operator", revision: 6, executor: "agent:runbook"}
---
## Outcome

A client that has the daemon API alone reads every route key it otherwise reads from `runbook.toml`: the route names, the
model alias, `wake_on_submit`, the wake and daily caps, the costs and prices, and the address of each gateway. It needs no
copy of the daemon's file.

## Context

A consumer repository (a dev operator's dispatcher), 2026-11-28, relayed by the operator session. It keeps a second
copy of the route keys of the daemon's `runbook.toml` and wants to read them from the daemon, so the two cannot differ.

The keys of a route the file accepts: `gateway`, `model`, `kind`, `start_wait_seconds`, `price_in_micro_usd_per_mtok`,
`price_out_micro_usd_per_mtok`, `daily_cap_micro_usd`, `daily_max_llm_calls`, `wake_on_submit`,
`wake_daily_cap_micro_usd`, `wake_cost_micro_usd`, `price_per_hour_micro_usd` (`ROUTE_MEMBERS`,
`runbook/src/routes.rs:45`; the wake keys `runbook/src/routes.rs:47`); a gateway takes `base_url` and `token_file`
(`runbook/src/routes.rs:44`).

What the API answers now (each read on this branch, `276a8b4f`):

| Key of the file | Answered now | By |
|---|---|---|
| route name | yes | `route` of a row (`ess/domains/daemon.yaml:259-296`, `:460`) |
| `gateway` | by name, never an address | `gateway` (`ess/domains/daemon.yaml:265`, `:467`; `docs/daemon-api.md:271`) |
| `model` | yes | the member `alias` of both rows (`ess/domains/daemon.yaml:266`, `:468`; `docs/daemon-api.md:168`, `:727-728`) |
| `kind`, `start_wait_seconds` | yes | `kind`, `start_wait_seconds` |
| `price_in_micro_usd_per_mtok`, `price_out_micro_usd_per_mtok` | catalog only, when declared | `ess/domains/daemon.yaml:273-274`; `runbook/src/commands.rs:2716-2724`; `docs/daemon-api.md:728-733` |
| `daily_cap_micro_usd`, `daily_max_llm_calls` | yes, both views | `ess/domains/daemon.yaml:490-497`; `runbook/src/route_day.rs:31` and `:143` |
| `wake_daily_cap_micro_usd`, `wake_cost_micro_usd` | yes, as `wake_cap_micro_usd` and `wake_cost_micro_usd` | `wake_figures` (`runbook/src/commands.rs:1129-1170`; `docs/daemon-api.md:452-454`) |
| `wake_on_submit` | no: only its effects, `wake_needed` and `wake_joinable` | `docs/daemon-api.md:458-460` (`wake_needed` reads it, `runbook/src/commands.rs:1153`) |
| `price_per_hour_micro_usd` | no: only the day's `pod_booked_micro_usd` | `ess/domains/daemon.yaml:489`; `runbook/src/commands.rs:1174-1176` |
| a gateway's `base_url` | no, by design | `docs/daemon-api.md:271`; the catalog comment "No address, token or path" (`runbook/src/commands.rs:2704`); `ess/domains/daemon.yaml:1907` ("No address, token, token file or price is in a row") |

So the alias is answered already (as `alias`); nothing is added for `model`. Missing: `wake_on_submit`,
`price_per_hour_micro_usd`, the gateways' addresses.

An address cannot carry a credential in the file: the daemon refuses a `base_url` with user information, a query or a
fragment at start (`driver/src/gateway.rs:45-64`, called at `runbook/src/routes.rs:261-267`); the path of the URL is not
checked (the rest of that function, `driver/src/gateway.rs:65-78`, checks host and port only). The daemon holds the token
of a gateway apart from its address (`Gateway`, `runbook/src/routes.rs:118-145`; the gateways are a `BTreeMap` by name,
`runbook/src/routes.rs:201`; `Gateway::name()` and `Gateway::base_url()` are public, `runbook/src/routes.rs:139-145`).

## What this story does

ESS first (`ess/domains/daemon.yaml`: `sdc.daemon.ModelRoute` at `:460`, `sdc.daemon.CatalogRoute` at `:259`,
`sdc.daemon.DaemonCatalog` at `:500`, the views `sdc.daemon.Routes` at `:1903` and `sdc.daemon.Catalog` at `:1943`), then
the code, then the documentation (`docs/daemon-api.md:168`, `:171`, `:722-737`, `:452-465`; `docs/model-routes.md`
section 10 for the catalog).

1. `wake_on_submit` (Boolean): a member of the managed route's row in both views, next to the wake figures: present
   with `wake_cap_micro_usd` (the daemon refuses `wake_on_submit = true` without a cap and a cost above 0,
   `runbook/src/routes.rs:331-334`, so a route that wakes has them), `true` or `false`; absent where the wake figures are.
2. `price_per_hour_micro_usd` (Integer): a member of the catalog's route, beside `price_in_micro_usd_per_mtok` and
   `price_out_micro_usd_per_mtok`, for a managed route that declares it. It is not put on the row of `routes`, which keeps
   its rule that it names no price (`docs/daemon-api.md:271`, `:735-737`); the consumer reads prices from the catalog.
   (Reversible: it can be added to the row too if the operator wants prices on both.)
3. The catalog answers `gateways`: a list in order of name of `{name, base_url}`, the name the routes' `gateway` member
   gives and the `base_url` as the file declares it (validated at start). The member is a new field of
   `sdc.daemon.DaemonCatalog` and `sdc.daemon.Catalog`, and a type `CatalogGateway`. The row of `routes` keeps naming the
   gateway only by name. The `runbook catalog --json` command and the MCP tool `describe_catalog` carry it, as they
   carry the view.
4. Never answered, by any view: a token, the content of a token file, a token file's path, a reference to a credential.
   The documentation states the rule once for the catalog and rewrites the sentences that said "no address" for the
   catalog (`runbook/src/commands.rs:2704`, `docs/daemon-api.md:722-737`, the summary of `sdc.daemon.Catalog`); the
   routes row keeps its sentence.
5. The documentation names where a client reads each key of the file (a table of the keys above and the member that
   answers each), so the consumer maps its list to the API.

## Acceptance

- A test starts a daemon whose file declares two gateways (one lone `[gateway]` table counts as the gateway `default`) and
  routes of the kinds `hosted`, `managed` and `local`, with every key set, then reads `GET /daemon/views/catalog` and
  `GET /daemon/views/routes`. From these alone it reads: each route name; each `alias` equal to the file's `model`;
  `wake_on_submit` true on one managed route and false on another; `wake_cap_micro_usd`, `wake_cost_micro_usd`,
  `daily_cap_micro_usd`, `daily_max_llm_calls`, `price_in_micro_usd_per_mtok`, `price_out_micro_usd_per_mtok`,
  `price_per_hour_micro_usd`; and the `gateways` list with each name and `base_url`, in order of name.
- A route that declares none of the wake keys has no `wake_on_submit`; a hosted route has neither it nor
  `price_per_hour_micro_usd`; a gateway no route uses is still in `gateways`.
- A test asserts no gateway token appears in any view: the token of each gateway is a distinct string the case invents
  and writes to a token file; after reading every view in `VIEWS`, `runbook/src/api/routes.rs:17`, the MCP
  `describe_catalog` and `list_routes`, and `runbook catalog --json`, none of the answers' text holds a token, a token
  file's content, a token file's path, or the word `token_file`.
- A `base_url` with user information, a query or a fragment still stops the daemon at start (the existing refusal is
  unchanged).
- `gateways` reaches both other faces of the view, each with `base_url` and no token: the output of `runbook catalog
  --json` (it prints the view's body, `runbook/src/client/mod.rs`, `catalog_print`) and the answer of the MCP tool
  `describe_catalog` (`runbook/src/mcp/tools.rs`, the arm `Kind::DescribeCatalog`) each hold `gateways` in `rows[0]`,
  one `{name, base_url}` per declared gateway in order of name, with `base_url` equal to the file's, and no `token`
  member or token string in the entry. A case reads both and compares them with the answer of
  `GET /daemon/views/catalog`: the same `gateways`.
- Item 4, the rewritten sentences: the sentences that said the catalog holds no address no longer say it, and say what
  holds now (the addresses of the gateways are in `gateways`, by name; no token, token file or path of one, on any view).
  A grep names them before and after: `No address, token or path` (`runbook/src/commands.rs`, the doc comment of
  `Daemon::catalog`, and the description of `describe_catalog` in `runbook/src/mcp/tools.rs`), `No address, token, token
  file or path of the host is in the row` (`docs/daemon-api.md`, the end of "The catalog"), the same words in the summary
  of the view `sdc.daemon.Catalog` and in that of `sdc.daemon.DaemonCatalog` and `sdc.daemon.CatalogRoute`
  (`ess/domains/daemon.yaml`; a route of the catalog still holds no address: its summary says the addresses are in
  `gateways`). Not one of those places keeps the old sentence for the catalog; the sentences of the routes row
  (`docs/daemon-api.md`, "A row names the gateway by name"; `sdc.daemon.ModelRoute`; the view `sdc.daemon.Routes`;
  `list_routes`) are unchanged and a grep shows them still there.
- Item 5, the key-to-member table: `docs/daemon-api.md` has a table whose rows are every key a route and a gateway take
  in the daemon's file (`gateway`, `model`, `kind`, `start_wait_seconds`, `price_in_micro_usd_per_mtok`,
  `price_out_micro_usd_per_mtok`, `daily_cap_micro_usd`, `daily_max_llm_calls`, `wake_on_submit`,
  `wake_daily_cap_micro_usd`, `wake_cost_micro_usd`, `price_per_hour_micro_usd`; `base_url`, `token_file`), and for each
  the member and the view that answers it (`token_file`: never answered). A test reads the key lists of the file's
  parser (`ROUTE_MEMBERS` and `GATEWAY_MEMBERS`, `runbook/src/routes.rs`, made `pub` for the test) and the table, and
  fails for a key that has no row or a row with no member cell, so a key added to the parser without a row is red. The
  test reads `docs/daemon-api.md` as the other tests that read a tracked file do.
- The OpenAPI document and the other generated files under `ess/generated/` carry the new members (generated from ESS).
- Each case runs under 5 s. No model call, no money, no network beyond loopback.

## Scope

Cited unless marked inferred.

- Crate `runbook`: `runbook/src/commands.rs` (`wake_figures` `:1129`, `Daemon::catalog` `:2705`, the catalog loop at
  `:2711-2726`), `runbook/src/routes.rs` (an accessor for the gateways in order of name; `Gateway::name`,
  `Gateway::base_url`; inferred: a public iterator on `RouteTable`), the MCP tool text at `runbook/src/mcp/tools.rs:152`
  (the description of `describe_catalog` changes; the tool returns the view, `Kind::DescribeCatalog`), the `runbook
  catalog` printing (`runbook/src/client/mod.rs`, `catalog_print`: `--json` prints the view's body as it is, read; the
  text form `catalog_text` may list the gateways, not required).
  Tests in `runbook/tests/daemon/catalog.rs` (inferred from its name and the file list) and a view-wide token test.
- `ess/domains/daemon.yaml` and its generated output under `ess/generated/`; `docs/daemon-api.md`;
  `docs/model-routes.md` section 10.
- Parallel safety: this story shares `ess/domains/daemon.yaml`, `ess/generated/` and `docs/daemon-api.md` with
  `story:pod-time-is-booked-per-utc-day`, `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling` and
  `story:a-dispatch-uploads-its-context`, and `runbook/src/commands.rs` with the first and the last. The members it adds
  (`wake_on_submit` on `ModelRoute` and `CatalogRoute`, `price_per_hour_micro_usd` on `CatalogRoute`, `gateways` on
  `DaemonCatalog`) are on the same two types as the first story's `pod_time` is not (`Run` and `Runs`), so the types do
  not overlap, but the files do: a merge order.
- Merge order into the integration branch (the batch's, decided): `story:an-agent-session-runs-in-a-container-image`,
  this story, `story:pod-time-is-booked-per-utc-day`, `story:a-dispatch-uploads-its-context`,
  `story:the-daemon-api-says-whose-clock-and-which-answer-ends-a-ceiling`. This story merges second, after the image
  story (which shares no source file with it) and before the other three, which `depends_on` it in turn
  (`story:pod-time-is-booked-per-utc-day` `depends_on` this story). The integration branch owns the regeneration of
  `ess/generated/` after each merge and writes the `CHANGELOG.md` `[Unreleased]` lines; an implementor does not edit
  `CHANGELOG.md`.
- `docs/model-routes.md`: this story edits its section 10 (the catalog) and the pod-time paragraph is the first story's,
  another part of the file. `CHANGELOG.md`: not touched by the implementor.

## Out of scope

- A write: the file stays the only place a route is declared.
- An address or a price on the row of `routes`.
- A token, a token file, any credential reference, and a check of the path of a `base_url` for a secret (a separate
  story if wanted; named here as not done).
- A member that reports a gateway's own limits.
