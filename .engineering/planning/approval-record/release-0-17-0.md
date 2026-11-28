---
format: aep.planning-md/3
id: approval-record:release-0-17-0
kind: approval-record
status: draft
title: Release 0.17.0
summary: The operator's approval of 2026-11-28 of release 0.17.0, relayed by the host's operator session. Covers pull request 149, release preparation pull request 150, the tag 0.17.0 at ecfeadb5, its GitHub Release and its checks.
revision: 2
---
# Approval: release 0.17.0

## Decision

The operator approved release 0.17.0 on 2026-11-28: the operator's word "GO" typed in this repository's session, and
the host's operator session relaying the operator's go for the merge of pull request 149 and for release 0.17.0 on the
merge commit. Runbook 0.17.0 is a minor release of 0.16.0 with no change marked breaking (`docs/releases/0.17.0.md`).
The bot `b10x-bot[bot]` merged both pull requests, tagged `main` at the merge commit of the preparation and published
the GitHub Release.

## What it covers

- Pull request 149 (`integration/2026-11-28-2`, head `b55afd8c329842db7025fcb1095ee919c4d535ef`), merged by the bot's
  merge commit `2723c5f0fb3394a7afee5195497a31f722339cd2` onto `main` at `276a8b4f582b9acb8b40e77b63d9f3cb88851649`,
  made 2026-11-28T19:58:00Z.
- The release preparation, pull request 150 (`release/0.17.0`, head `f7bdae1f5e1cfe59fea5bf5b25db4c128f6e03ec`),
  merged by the bot's merge commit `ecfeadb5b200217071d34cc2f27e886f92adee61`, made 2026-11-28T20:33:38Z. Release 0.17.0
  is `main` at that commit. Its forge checks ended success before the merge: `Build documentation`,
  `Security and privacy`, `Archive x86_64-unknown-linux-musl` and `Protocol checks, slow lane`.
- What is in it: `docs/releases/0.17.0.md` and the `[0.17.0]` section of `CHANGELOG.md`.
- The annotated tag `0.17.0` by `b10x-bot[bot]` (tag object `3abd7bdcec7c335e41f27b0fe52a9b3c3087672d`, peeled
  `ecfeadb5b200217071d34cc2f27e886f92adee61`, message "SDC 0.17.0"), made 2026-11-28T20:33:39Z.
- The GitHub Release `0.17.0` with the notes `docs/releases/0.17.0.md`, published 2026-11-28T20:34:53Z
  (https://github.com/beyond10x/runbook/releases/tag/0.17.0).
- The runs on commit `ecfeadb5`, all completed success: `Release archives` (push of the tag), `Shared source gates`
  (push of the tag), `Shared source gates` (push to `main`), `Protocol checks`, `Documentation validation` and
  `Documentation site`.
- Four assets, uploaded by the release workflow at 2026-11-28T20:55:52Z:
  `runbook-0.17.0-x86_64-unknown-linux-gnu.tar.gz` (23175692 bytes), its `.sha256`,
  `runbook-0.17.0-x86_64-unknown-linux-musl.tar.gz` (23596865 bytes) and its `.sha256`. Downloaded, `sha256sum -c`
  reported both archives OK, and the musl archive's `bin/runbook --version` printed `runbook 0.17.0 (ecfeadb5b200)`.

## Not covered

The running daemon of the host is not updated by this release. That stays with the host's operator session.

## Gates of the preparation

On the preparation tree (`docs/releasing.md` step 2): `task check` exit 0; `task release:check VERSION=0.17.0` valid;
`b10x-gates check` passed.
