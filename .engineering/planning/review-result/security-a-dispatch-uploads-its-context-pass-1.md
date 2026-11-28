---
format: aep.planning-md/3
id: review-result:security-a-dispatch-uploads-its-context-pass-1
kind: review-result
status: active
title: 'Security pass 1 of the unit a-dispatch-uploads-its-context at d81e1639: needs-change, 1 blocker and 2 warnings, all introduced'
summary: Plan memory grew with the square of the path depth, a chain of archive links escaped through a symlink, and a 2048-deep upload was never removed under a 1024 descriptor limit. All three were fixed at e01af3a6.
relations:
- reviews: story:a-dispatch-uploads-its-context
revision: 1
---
verdict: needs-change

unit: `story:a-dispatch-uploads-its-context` at `d81e1639`

cases: 15 on branch `sec/context-upload` (`ae18304b`), 4 red.

origin: introduced 3 / pre-existing 0 / undecided 0, counted from the findings block.

What held: absolute paths, `..`, NUL and an overlong path are refused; pax and GNU long names are checked alike; base-256 sizes, oversize entries and a bad checksum are refused; the upload goes into a fresh directory and every write uses O_NOFOLLOW and O_EXCL; modes are 0700 for directories and 0600 for files; the upload route has the same auth guard as its neighbours; the uuid v7 id is checked before it is joined to a path; one run takes one upload, under the state lock; the FFI signatures are correct.

What did not hold: the plan memory of an upload grows with the square of the path depth (226 MiB from a 7 KB body, about 5 GB within the default entry bound); a symlink can escape through a chain of archive links (`d -> .`, `x -> d/d/..`); an upload 2048 levels deep is never removed under a 1024 descriptor limit, and the error is dropped.

coordinator: fixed at `e01af3a6`: plan memory is linear, the depth is bounded at 256 (`context-path-too-deep`), symlinks are resolved lexically and a target through an archive link is refused, removal errors are reported and retried. Also from the adversary findings: the counts are documented as including excluded paths, and the exec bit is kept (0700).

```findings
[
 {"file":"runbook/src/context_upload.rs","line":448,"category":"resource","severity":"blocker","verdict":"NEEDS-CHANGE","origin":"introduced","message":"Plan memory grows with the square of the path depth: 226 MiB from a 7 KB body, about 5 GB within the default entry bound."},
 {"file":"runbook/src/context_upload.rs","line":337,"category":"path-escape","severity":"warning","verdict":"NEEDS-CHANGE","origin":"introduced","message":"A symlink escapes through a chain of archive links (d -> ., x -> d/d/..)."},
 {"file":"runbook/src/context_upload.rs","line":731,"category":"resource","severity":"warning","verdict":"NEEDS-CHANGE","origin":"introduced","message":"An upload 2048 levels deep is never removed under a 1024 descriptor limit, and the removal error is dropped."}
]
```
