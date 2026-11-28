//! A context a client uploads as a tar archive (story a-dispatch-uploads-its-context): `POST
//! /daemon/commands/upload-context` checks every entry before it keeps the upload under `contexts/<id>/`, a submit
//! or a delegation names it by `context_id`, the run copies it into its workspace as it copies a `context_path`, and
//! the daemon removes it after the copy, after a cancel before the copy, and one hour of its clock after it was made
//! when no run took it. Every archive is built here in memory; every daemon reads a `SetClock`.

use super::commands::{config, routes};
use super::http::{send, Resp};
use super::state::scratch;
use runbook::api;
use runbook::clock::SetClock;
use runbook::commands::{CancelRun, Daemon, Delegate, Fault, Outcome, Policy, SubmitRun};
use runbook::context_copy::CopyRules;
use runbook::runtime::Confinement;
use runbook::state::{Fact, Run, RunState, State};
use runbook::stub::{Script, Step, StubRuntime};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const TOKEN: &str = "upload-token-0123456789-abcdefghijklmnop";
const PATH: &str = "/daemon/commands/upload-context";
const T0: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;

// ---- a tar archive in memory ----

fn octal(field: &mut [u8], value: u64) {
    let text = format!("{:0width$o}\0", value, width = field.len() - 1);
    field.copy_from_slice(text.as_bytes());
}

/// Writes the checksum of a header block: the sum of its bytes with the checksum field as spaces.
pub fn seal(h: &mut [u8; 512]) {
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

/// A ustar header block (`ustar\0` `00`), sealed.
pub fn header(name: &[u8], typeflag: u8, size: u64, mode: u32, link: &[u8]) -> [u8; 512] {
    assert!(name.len() <= 100 && link.len() <= 100, "a name over 100 bytes goes in a pax record");
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name);
    octal(&mut h[100..108], u64::from(mode));
    octal(&mut h[108..116], 0);
    octal(&mut h[116..124], 0);
    octal(&mut h[124..136], size);
    octal(&mut h[136..148], 0);
    h[156] = typeflag;
    h[157..157 + link.len()].copy_from_slice(link);
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    seal(&mut h);
    h
}

/// One pax record: `<length> <key>=<value>\n`, the length counting itself.
fn pax_record(key: &str, value: &[u8]) -> Vec<u8> {
    let body = key.len() + value.len() + 3;
    let mut len = body + 1;
    while len.to_string().len() + body != len {
        len = len.to_string().len() + body;
    }
    let mut out = format!("{len} {key}=").into_bytes();
    out.extend_from_slice(value);
    out.push(b'\n');
    out
}

#[derive(Default)]
pub struct Tar(pub Vec<u8>);

impl Tar {
    pub fn new() -> Tar {
        Tar::default()
    }

    fn data(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
        let pad = (512 - data.len() % 512) % 512;
        self.0.extend(std::iter::repeat_n(0u8, pad));
    }

    /// An entry of any type; a name over 100 bytes is given in a pax record before it.
    pub fn entry(mut self, name: &[u8], typeflag: u8, data: &[u8], mode: u32, link: &[u8]) -> Tar {
        let short: &[u8] = if name.len() > 100 {
            self = self.pax(&[("path", name)]);
            b"long-name-in-pax"
        } else {
            name
        };
        self.0.extend_from_slice(&header(short, typeflag, data.len() as u64, mode, link));
        self.data(data);
        self
    }

    pub fn file(self, name: &str, data: &[u8]) -> Tar {
        self.entry(name.as_bytes(), b'0', data, 0o644, b"")
    }

    pub fn file_mode(self, name: &str, data: &[u8], mode: u32) -> Tar {
        self.entry(name.as_bytes(), b'0', data, mode, b"")
    }

    pub fn dir(self, name: &str) -> Tar {
        self.entry(format!("{name}/").as_bytes(), b'5', b"", 0o755, b"")
    }

    pub fn dir_mode(self, name: &str, mode: u32) -> Tar {
        self.entry(format!("{name}/").as_bytes(), b'5', b"", mode, b"")
    }

    pub fn symlink(self, name: &str, target: &str) -> Tar {
        self.entry(name.as_bytes(), b'2', b"", 0o777, target.as_bytes())
    }

    pub fn hardlink(self, name: &str, target: &str) -> Tar {
        self.entry(name.as_bytes(), b'1', b"", 0o644, target.as_bytes())
    }

    pub fn special(self, name: &str, typeflag: u8) -> Tar {
        self.entry(name.as_bytes(), typeflag, b"", 0o644, b"")
    }

    /// A pax extended header (`x`) that applies to the next entry.
    pub fn pax(mut self, records: &[(&str, &[u8])]) -> Tar {
        let data: Vec<u8> = records.iter().flat_map(|(k, v)| pax_record(k, v)).collect();
        self.0.extend_from_slice(&header(b"PaxHeaders/x", b'x', data.len() as u64, 0o644, b""));
        self.data(&data);
        self
    }

    /// The end of the archive: two zero blocks.
    pub fn end(mut self) -> Vec<u8> {
        self.0.extend(std::iter::repeat_n(0u8, 1024));
        self.0
    }
}

// ---- the daemon ----

pub struct Opts {
    pub copy: CopyRules,
    pub limit: Option<u64>,
    pub roots: bool,
    pub http: bool,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts { copy: CopyRules::default(), limit: None, roots: true, http: false }
    }
}

pub struct Rig {
    pub dir: PathBuf,
    pub clock: Arc<SetClock>,
    pub stub: Arc<StubRuntime>,
    d: Option<Daemon>,
    rt: Option<tokio::runtime::Runtime>,
    addr: Option<SocketAddr>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Rig {
    pub fn new(tag: &str, opts: Opts) -> Rig {
        let dir = scratch(tag);
        std::fs::create_dir_all(dir.join("ctx")).unwrap();
        std::fs::create_dir_all(dir.join("runbooks")).unwrap();
        let stub = Arc::new(StubRuntime::new());
        stub.script("quick", Script::new(vec![Step::End("done".into())]));
        stub.script("hold", Script::new(vec![Step::Sleep(60_000)]));
        let mut r = Rig { dir, clock: Arc::new(SetClock::at_millis(T0)), stub, d: None, rt: None, addr: None };
        r.start(&opts);
        r
    }

    pub fn start(&mut self, opts: &Opts) {
        let mut cfg = config(&self.dir);
        if !opts.roots {
            cfg.context_roots = vec![];
        }
        let policy = Policy { default_confinement: Some(Confinement::Linux), routes: routes(), copy: opts.copy.clone(), context_upload_limit_bytes: opts.limit, ..Policy::default() };
        let d = Daemon::start_full(cfg, policy, self.stub.clone(), self.clock.clone()).unwrap();
        if opts.http {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            self.addr = Some(listener.local_addr().unwrap());
            let daemon = d.clone();
            rt.spawn(async move {
                let _ = api::serve(listener, daemon, Some(TOKEN), std::future::pending()).await;
            });
            self.rt = Some(rt);
        }
        self.d = Some(d);
    }

    pub fn stop(&mut self) {
        if let Some(rt) = self.rt.take() {
            rt.shutdown_timeout(Duration::from_secs(2));
        }
        if let Some(d) = self.d.take() {
            d.stop();
        }
    }

    /// The address of the rig's HTTP server (a rig with http).
    pub fn addr(&self) -> SocketAddr {
        self.addr.expect("a rig with http")
    }

    pub fn d(&self) -> &Daemon {
        self.d.as_ref().unwrap()
    }

    pub fn post(&self, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Resp {
        send(self.addr.expect("a rig with http"), "POST", path, headers, Some(body))
    }

    /// The upload through the route, with the token and the tar media type.
    pub fn upload(&self, body: &[u8]) -> Resp {
        let auth = format!("Bearer {TOKEN}");
        self.post(PATH, &[("Authorization", &auth), ("Content-Type", "application/x-tar")], body)
    }

    pub fn upload_ok(&self, body: &[u8]) -> String {
        let r = self.upload(body);
        assert_eq!(r.status, 201, "{}", r.text());
        r.json()["context_id"].as_str().expect("an answer with context_id").to_owned()
    }

    /// The upload refused 400 with `code`, and nothing under `contexts/` afterwards.
    pub fn refused(&self, body: &[u8], code: &str) -> Value {
        let r = self.upload(body);
        assert_eq!(r.status, 400, "{}", r.text());
        let answer = r.json();
        assert_eq!(answer["refused"], json!(code), "{answer}");
        assert_eq!(self.contexts(), Vec::<String>::new(), "a refused upload leaves nothing under contexts/");
        answer
    }

    /// The names under `contexts/` of the state directory, sorted (none when it does not exist).
    pub fn contexts(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.dir.join("state/contexts")).map(|rd| rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        out.sort();
        out
    }

    pub fn upload_dir(&self, id: &str) -> PathBuf {
        self.dir.join("state/contexts").join(id)
    }

    pub fn submit(&self, f: impl FnOnce(&mut SubmitRun)) -> Result<Outcome, Fault> {
        let mut s = SubmitRun { runbook_id: "quick".into(), intake: "x".into(), ..SubmitRun::default() };
        f(&mut s);
        self.d().submit_run(s)
    }

    pub fn submitted(&self, f: impl FnOnce(&mut SubmitRun)) -> String {
        let o = self.submit(f).unwrap();
        assert_eq!(o.name, "submitted", "{o:?}");
        o.run_id.unwrap()
    }

    pub fn wait(&self, run: &str, want: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let row = self.d().run_detail(run)[0].clone();
            if row["state"] == want {
                return row;
            }
            assert!(Instant::now() < until, "run {run} is {} and not {want}: {row}", row["state"]);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn workspace(&self, run: &str) -> PathBuf {
        self.dir.join("state/workspaces").join(run)
    }

    /// A run that holds the serial key `key` and sleeps, and a second run of that key that names `context_id` and waits
    /// behind it, not copied: the second run's id.
    pub fn held(&self, key: &str, context_id: &str) -> (String, String) {
        let first = self.submitted(|s| {
            s.runbook_id = "hold".into();
            s.serial_key = Some(key.into());
        });
        self.wait(&first, "Running");
        let second = self.submitted(|s| {
            s.serial_key = Some(key.into());
            s.context_id = Some(context_id.into());
        });
        self.wait(&second, "WaitingOnKey");
        (first, second)
    }
}

/// Every path under `root`, relative, sorted; a directory ends in `/`.
fn tree(root: &Path) -> Vec<String> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(at).unwrap() {
            let e = e.unwrap();
            let rel = e.path().strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if e.file_type().unwrap().is_dir() {
                out.push(format!("{rel}/"));
                walk(root, &e.path(), out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn files(root: &Path) -> Vec<String> {
    tree(root).into_iter().filter(|p| !p.ends_with('/')).collect()
}

fn a_project() -> Vec<u8> {
    Tar::new()
        .dir("src")
        .file("src/lib.rs", b"pub fn f() {}\n")
        .file("README.md", b"read me\n")
        .dir(".git")
        .file(".git/HEAD", b"ref: refs/heads/main\n")
        .dir("target")
        .file("target/app", b"binary")
        .end()
}

fn refusal_of(o: &Outcome) -> (&'static str, u16, Option<&'static str>, Value) {
    (o.name, o.status, o.error, o.payload.clone().unwrap_or(Value::Null))
}

pub const UNKNOWN: &str = "01900000-0000-7000-8000-000000000000";

// ---- the round trips ----

#[test]
fn an_upload_submitted_by_id_lands_in_the_workspace_without_git_and_the_excluded_and_is_removed_after_the_copy() {
    let r = Rig::new("cu-round", Opts { http: true, ..Opts::default() });
    let id = r.upload_ok(&a_project());
    assert!(uuid_like(&id), "{id}");
    let run = r.submitted(|s| s.context_id = Some(id.clone()));
    r.wait(&run, "Ended");
    assert_eq!(files(&r.workspace(&run)), vec!["README.md", "src/lib.rs"], "no .git, no target/");
    assert!(!r.upload_dir(&id).exists(), "the upload is removed after the copy");
    let again = r.submit(|s| s.context_id = Some(id.clone())).unwrap();
    assert_eq!(refusal_of(&again), ("no-such-context", 422, Some("NoSuchContext"), json!({"context_id": id})));
}

#[test]
fn an_upload_delegated_by_id_lands_in_the_workspace_and_is_removed_after_the_copy() {
    let r = Rig::new("cu-delegate", Opts { http: true, ..Opts::default() });
    let id = r.upload_ok(&a_project());
    let o = r.d().delegate(Delegate { request: "x".into(), model_route: Some("default".into()), protocol: Some("quick".into()), context_id: Some(id.clone()), ..Delegate::default() }).unwrap();
    assert_eq!(o.name, "delegated", "{o:?}");
    let run = o.run_id.unwrap();
    r.wait(&run, "Ended");
    assert_eq!(files(&r.workspace(&run)), vec!["README.md", "src/lib.rs"]);
    assert!(!r.upload_dir(&id).exists());
    let again = r.d().delegate(Delegate { request: "x".into(), model_route: Some("default".into()), protocol: Some("quick".into()), context_id: Some(id.clone()), ..Delegate::default() }).unwrap();
    assert_eq!(refusal_of(&again), ("no-such-context", 422, Some("NoSuchContext"), json!({"context_id": id})));
}

fn uuid_like(id: &str) -> bool {
    id.len() == 36 && id.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() && !c.is_ascii_uppercase() })
}

#[test]
fn a_gzip_body_is_refused_context_not_tar_and_nothing_is_kept() {
    let r = Rig::new("cu-gzip", Opts { http: true, ..Opts::default() });
    let mut gzip = vec![0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03];
    gzip.extend(std::iter::repeat_n(0x55u8, 2000));
    let answer = r.refused(&gzip, "context-not-tar");
    assert!(answer["message"].as_str().unwrap().contains("gzip"), "the reason names gzip: {answer}");
    // and a body whose first block is no tar header, and an empty one
    r.refused(&[b'x'; 1024], "context-not-tar");
    r.refused(b"", "context-not-tar");
    let mut bad = Tar::new().file("a", b"x").end();
    bad[148] ^= 1;
    r.refused(&bad, "context-not-tar");
}

#[test]
fn the_stored_tree_is_0700_and_0600_with_the_owners_execute_bit_and_no_set_id_or_sticky_bit() {
    let r = Rig::new("cu-modes", Opts { http: true, ..Opts::default() });
    let body = Tar::new()
        .dir_mode("d", 0o755)
        .file_mode("d/plain", b"p", 0o644)
        .file_mode("d/run.sh", b"#!/bin/sh\n", 0o755)
        .file_mode("setuid", b"s", 0o4755)
        .file_mode("setgid", b"g", 0o2640)
        .dir_mode("sticky", 0o1777)
        .file_mode("sticky/f", b"f", 0o666)
        .file("implicit/deep/f", b"i")
        .end();
    let id = r.upload_ok(&body);
    let root = r.upload_dir(&id);
    let mut seen = BTreeMap::new();
    for rel in tree(&root) {
        let mode = std::fs::symlink_metadata(root.join(rel.trim_end_matches('/'))).unwrap().permissions().mode() & 0o7777;
        seen.insert(rel, mode);
    }
    for (rel, mode) in &seen {
        // a directory, and a file the archive made executable (set-id bits dropped): the owner's bits alone
        let want = if rel.ends_with('/') || rel.ends_with("run.sh") || rel.ends_with("setuid") { 0o700 } else { 0o600 };
        assert_eq!(*mode, want, "{rel}: {mode:o}; every mode: {seen:?}");
    }
    assert!(seen.keys().any(|k| k.ends_with("d/run.sh")) && seen.keys().any(|k| k.ends_with("implicit/deep/")), "{seen:?}");
}

#[test]
fn an_upload_whose_copy_fails_is_removed() {
    let mut r = Rig::new("cu-copy-fails", Opts::default());
    let id = r.d().upload_context(&Tar::new().file("big", &[b'b'; 200]).end()).unwrap();
    // the same state directory, the copy's byte bound now under the upload
    r.stop();
    r.start(&Opts { copy: CopyRules { max_bytes: 100, ..CopyRules::default() }, ..Opts::default() });
    assert_eq!(r.contexts(), vec![id.clone()], "a young upload no run took survives the start");
    let run = r.submitted(|s| s.context_id = Some(id.clone()));
    let row = r.wait(&run, "FailedToStart");
    assert!(row["failure"].as_str().unwrap_or_default().starts_with("context-over-bound: "), "{row}");
    assert_eq!(r.contexts(), Vec::<String>::new(), "the upload is removed after the failed copy");
}

#[test]
fn an_upload_held_by_a_run_cancelled_before_its_copy_is_removed_at_once() {
    let r = Rig::new("cu-cancel", Opts::default());
    let id = r.d().upload_context(&a_project()).unwrap();
    let (first, second) = r.held("k", &id);
    assert!(r.upload_dir(&id).exists());
    let o = r.d().cancel_run(CancelRun { run_id: second.clone() }).unwrap();
    assert_eq!(o.name, "cancelled");
    assert!(!r.upload_dir(&id).exists(), "the cancel before the copy removes the upload at once");
    r.d().cancel_run(CancelRun { run_id: first }).unwrap();
}

#[test]
fn the_start_removes_an_upload_no_live_run_holds_and_one_over_an_hour_and_keeps_a_held_one_and_a_young_one() {
    let mut r = Rig::new("cu-start-sweep", Opts::default());
    let gone_run = r.d().upload_context(&Tar::new().file("a", b"a").end()).unwrap();
    let old = r.d().upload_context(&Tar::new().file("b", b"b").end()).unwrap();
    let held = r.d().upload_context(&Tar::new().file("c", b"c").end()).unwrap();
    // the queue of the key k: a sleeping run, a second that sleeps once it has the key, a third that holds `held`
    let head = r.submitted(|s| {
        s.runbook_id = "hold".into();
        s.serial_key = Some("k".into());
    });
    r.wait(&head, "Running");
    let next = r.submitted(|s| {
        s.runbook_id = "hold".into();
        s.serial_key = Some("k".into());
    });
    r.wait(&next, "WaitingOnKey");
    let holder = r.submitted(|s| {
        s.serial_key = Some("k".into());
        s.context_id = Some(held.clone());
    });
    r.wait(&holder, "WaitingOnKey");
    r.clock.set_millis(T0 + 30 * MINUTE);
    let young = r.d().upload_context(&Tar::new().file("d", b"d").end()).unwrap();
    r.stop();
    // a run that took `gone_run` and was only Submitted when the daemon stopped: the start fails it, so no live run holds it
    {
        let mut st = State::open(&r.dir.join("state")).unwrap();
        st.commit(Fact::RunSubmitted(Run {
            run_id: "taken-then-stopped".into(),
            runbook_id: "quick".into(),
            runbook_version: None,
            intake: "x".into(),
            context_path: None,
            context_id: Some(gone_run.clone()),
            settings: BTreeMap::new(),
            confinement: Confinement::Linux,
            confinement_source: None,
            terms: Default::default(),
            model_route: None,
            route_phase: None,
            serial_key: None,
            session_id: None,
            idempotency_key: None,
            submitted_at: "2027-01-15T08:00:00.000Z".into(),
            started_at: None,
            ended_at: None,
            outcome: None,
            failure: None,
            state: RunState::Submitted,
        }))
        .unwrap();
    }
    r.clock.set_millis(T0 + 61 * MINUTE);
    r.start(&Opts::default());
    let mut want = vec![held.clone(), young.clone()];
    want.sort();
    assert_eq!(r.contexts(), want, "removed: {gone_run} (its run is gone) and {old} (over an hour)");
    assert_eq!(r.d().run_detail(&holder)[0]["state"], "WaitingOnKey", "the holder waits behind the run that took the key");
    for run in [&next, &holder] {
        r.d().cancel_run(CancelRun { run_id: run.clone() }).unwrap();
    }
}

#[test]
fn a_second_run_naming_a_taken_id_is_refused_context_taken_and_the_first_is_unaffected() {
    let r = Rig::new("cu-taken", Opts::default());
    let id = r.d().upload_context(&a_project()).unwrap();
    let (first, second) = r.held("k", &id);
    let o = r.submit(|s| s.context_id = Some(id.clone())).unwrap();
    assert_eq!(refusal_of(&o), ("context-taken", 422, Some("ContextTaken"), json!({"context_id": id})));
    let o = r.d().delegate(Delegate { request: "x".into(), model_route: Some("default".into()), protocol: Some("quick".into()), context_id: Some(id.clone()), ..Delegate::default() }).unwrap();
    assert_eq!(refusal_of(&o), ("context-taken", 422, Some("ContextTaken"), json!({"context_id": id})));
    assert_eq!(r.d().run_detail(&second)[0]["state"], "WaitingOnKey");
    assert!(r.upload_dir(&id).exists(), "the first run's upload is untouched");
    // the first run goes on: once the key is free it copies the upload
    r.d().cancel_run(CancelRun { run_id: first }).unwrap();
    r.wait(&second, "Ended");
    assert_eq!(files(&r.workspace(&second)), vec!["README.md", "src/lib.rs"]);
    assert!(!r.upload_dir(&id).exists());
}

#[test]
fn a_retry_of_a_submit_that_took_an_upload_answers_its_first_run() {
    let r = Rig::new("cu-retry", Opts::default());
    let id = r.d().upload_context(&a_project()).unwrap();
    let first = r.submitted(|s| {
        s.context_id = Some(id.clone());
        s.idempotency_key = Some("once".into());
    });
    r.wait(&first, "Ended");
    let o = r.submit(|s| {
        s.context_id = Some(id.clone());
        s.idempotency_key = Some("once".into());
    })
    .unwrap();
    assert_eq!((o.name, o.run_id.as_deref()), ("already-submitted", Some(first.as_str())));
}

#[test]
fn the_run_views_answer_context_id_and_no_context_path_for_an_upload_and_the_other_way_round() {
    let r = Rig::new("cu-row", Opts::default());
    let id = r.d().upload_context(&a_project()).unwrap();
    let up = r.submitted(|s| s.context_id = Some(id.clone()));
    let proj = r.dir.join("ctx/proj");
    std::fs::create_dir_all(&proj).unwrap();
    let path = r.submitted(|s| s.context_path = Some(proj.to_string_lossy().into_owned()));
    r.wait(&up, "Ended");
    r.wait(&path, "Ended");
    let detail = r.d().run_detail(&up)[0].clone();
    assert_eq!(detail["context_id"], json!(id), "{detail}");
    assert!(detail.get("context_path").is_none(), "absent, not null: {detail}");
    let rows = r.d().runs();
    let row = rows.iter().find(|row| row["run_id"] == json!(up)).unwrap();
    assert_eq!(row["context_id"], json!(id), "{row}");
    assert!(row.get("context_path").is_none(), "{row}");
    let detail = r.d().run_detail(&path)[0].clone();
    assert_eq!(detail["context_path"], json!(proj.to_string_lossy()));
    assert!(detail.get("context_id").is_none(), "{detail}");
    let row = rows.iter().find(|row| row["run_id"] == json!(path)).unwrap();
    assert!(row.get("context_id").is_none(), "{row}");
}

// ---- the refusals of the unpack: each a 400 with its code, and nothing under contexts/ ----

fn entry_refused(r: &Rig, body: &[u8], kind: &str) {
    let answer = r.refused(body, "context-entry-refused");
    assert_eq!(answer["kind"], json!(kind), "{answer}");
    assert!(answer["entry"].is_string(), "the entry is named: {answer}");
}

fn http_rig(tag: &str) -> Rig {
    Rig::new(tag, Opts { http: true, ..Opts::default() })
}

#[test]
fn an_absolute_path_is_refused() {
    let r = http_rig("cu-abs");
    entry_refused(&r, &Tar::new().file("/etc/x", b"x").end(), "file");
    let answer = r.refused(&Tar::new().file("/etc/x", b"x").end(), "context-entry-refused");
    assert_eq!(answer["entry"], json!("/etc/x"));
    assert!(answer["message"].as_str().unwrap().contains("absolute"), "{answer}");
}

#[test]
fn a_dot_dot_path_is_refused() {
    let r = http_rig("cu-dotdot");
    entry_refused(&r, &Tar::new().file("../x", b"x").end(), "file");
    entry_refused(&r, &Tar::new().dir("a").file("a/../../x", b"x").end(), "file");
    entry_refused(&r, &Tar::new().dir("a").file("a/../b", b"x").end(), "file");
}

#[test]
fn a_path_of_4097_bytes_is_refused_and_one_of_4096_is_taken() {
    let r = http_rig("cu-long");
    // 15 names of 255 bytes, one of 254 and a last of 1, 16 slashes: 4096 bytes, no name over 255
    let mut names: Vec<String> = (0..15u8).map(|i| ((b'a' + i) as char).to_string().repeat(255)).collect();
    names.push("p".repeat(254));
    let at_4096 = format!("{}/q", names.join("/"));
    assert_eq!(at_4096.len(), 4096);
    let at_4097 = format!("{}/qq", names.join("/"));
    entry_refused(&r, &Tar::new().file(&at_4097, b"x").end(), "file");
    let id = r.upload_ok(&Tar::new().file(&at_4096, b"x").end());
    assert!(r.upload_dir(&id).exists());
}

#[test]
fn a_path_with_a_nul_byte_is_refused() {
    let r = http_rig("cu-nul");
    let body = Tar::new().pax(&[("path", b"a\0b")]).file("short", b"x").end();
    entry_refused(&r, &body, "file");
}

#[test]
fn a_path_with_an_empty_part_or_a_file_with_a_trailing_slash_is_refused() {
    let r = http_rig("cu-empty");
    entry_refused(&r, &Tar::new().dir("a").file("a//b", b"x").end(), "file");
    entry_refused(&r, &Tar::new().dir("a").file("a/b/", b"x").end(), "file");
}

#[test]
fn a_symbolic_link_with_an_absolute_target_is_refused() {
    let r = http_rig("cu-sym-abs");
    entry_refused(&r, &Tar::new().symlink("l", "/etc/passwd").end(), "symlink");
}

#[test]
fn a_symbolic_link_that_leaves_the_tree_is_refused() {
    let r = http_rig("cu-sym-out");
    entry_refused(&r, &Tar::new().dir("a").symlink("a/l", "../../x").end(), "symlink");
    entry_refused(&r, &Tar::new().symlink("l", "..").end(), "symlink");
    // through a link of the archive: `s` is the root, so `s/..` is above it, whatever the order of the two
    entry_refused(&r, &Tar::new().symlink("s", ".").symlink("t", "s/..").end(), "symlink");
    entry_refused(&r, &Tar::new().symlink("t", "s/..").symlink("s", ".").end(), "symlink");
}

#[test]
fn a_hard_link_to_a_path_outside_the_archive_is_refused() {
    let r = http_rig("cu-hard-out");
    entry_refused(&r, &Tar::new().hardlink("h", "/etc/passwd").end(), "hardlink");
    entry_refused(&r, &Tar::new().hardlink("h", "../x").end(), "hardlink");
    entry_refused(&r, &Tar::new().file("a", b"a").hardlink("h", "not-in-the-archive").end(), "hardlink");
}

#[test]
fn a_hard_link_to_a_later_entry_is_refused() {
    let r = http_rig("cu-hard-later");
    entry_refused(&r, &Tar::new().hardlink("h", "b").file("b", b"b").end(), "hardlink");
}

#[test]
fn an_entry_written_through_an_earlier_link_is_refused() {
    let r = http_rig("cu-through");
    entry_refused(&r, &Tar::new().dir("d").symlink("l", "d").file("l/x", b"x").end(), "file");
    entry_refused(&r, &Tar::new().symlink("l", "d").dir("l/sub").end(), "directory");
    entry_refused(&r, &Tar::new().file("f", b"f").hardlink("h", "f").file("h/x", b"x").end(), "file");
}

#[test]
fn a_sparse_entry_is_refused() {
    let r = http_rig("cu-sparse");
    entry_refused(&r, &Tar::new().special("s", b'S').end(), "sparse");
    let body = Tar::new().pax(&[("GNU.sparse.major", b"1"), ("GNU.sparse.minor", b"0"), ("GNU.sparse.name", b"s"), ("GNU.sparse.realsize", b"10")]).file("GNUSparseFile.0/s", b"x").end();
    entry_refused(&r, &body, "sparse");
}

#[test]
fn a_character_device_is_refused() {
    let r = http_rig("cu-char");
    entry_refused(&r, &Tar::new().special("c", b'3').end(), "character-device");
}

#[test]
fn a_block_device_is_refused() {
    let r = http_rig("cu-block");
    entry_refused(&r, &Tar::new().special("b", b'4').end(), "block-device");
}

#[test]
fn a_fifo_is_refused() {
    let r = http_rig("cu-fifo");
    entry_refused(&r, &Tar::new().special("p", b'6').end(), "fifo");
}

#[test]
fn any_other_type_is_refused() {
    let r = http_rig("cu-other");
    entry_refused(&r, &Tar::new().special("c7", b'7').end(), "other");
    entry_refused(&r, &Tar::new().special("z", b'Z').end(), "other");
    entry_refused(&r, &Tar::new().special("v", b'V').end(), "other");
}

#[test]
fn a_path_twice_is_refused() {
    let r = http_rig("cu-twice");
    entry_refused(&r, &Tar::new().file("a", b"1").file("a", b"2").end(), "file");
    entry_refused(&r, &Tar::new().dir("d").dir("d").end(), "directory");
    entry_refused(&r, &Tar::new().file("x/f", b"1").file("x", b"2").end(), "file");
}

#[test]
fn more_entries_than_copy_max_entries_are_refused() {
    let r = Rig::new("cu-entries", Opts { http: true, copy: CopyRules { max_entries: 3, ..CopyRules::default() }, ..Opts::default() });
    let answer = r.refused(&Tar::new().file("a", b"").file("b", b"").file("c", b"").file("d", b"").end(), "context-upload-over-bound");
    assert!(answer["message"].as_str().unwrap().contains("copy_max_entries"), "{answer}");
    // an implicit directory is an entry, as the copy counts it
    r.refused(&Tar::new().file("x/a", b"").file("x/b", b"").file("x/c", b"").end(), "context-upload-over-bound");
    r.upload_ok(&Tar::new().file("a", b"").file("b", b"").file("c", b"").end());
}

#[test]
fn more_unpacked_bytes_than_copy_max_bytes_are_refused_when_the_bound_is_passed() {
    let r = Rig::new("cu-bytes", Opts { http: true, copy: CopyRules { max_bytes: 100, ..CopyRules::default() }, ..Opts::default() });
    let answer = r.refused(&Tar::new().file("a", &[1; 60]).file("b", &[2; 41]).end(), "context-upload-over-bound");
    assert!(answer["message"].as_str().unwrap().contains("copy_max_bytes"), "{answer}");
    // a hard link counts its target's bytes again, as the copy reads it again
    r.refused(&Tar::new().file("a", &[1; 60]).hardlink("h", "a").end(), "context-upload-over-bound");
    r.upload_ok(&Tar::new().file("a", &[1; 60]).file("b", &[2; 40]).end());
}

#[test]
fn a_truncated_archive_is_refused_context_archive_unreadable() {
    let r = http_rig("cu-truncated");
    let whole = Tar::new().file("a", &[7; 1000]).end();
    r.refused(&whole[..512 + 600], "context-archive-unreadable");
    // no end of the archive
    r.refused(&whole[..512 + 1024], "context-archive-unreadable");
    // a bad checksum after a good first block
    let mut bad = Tar::new().file("a", b"a").file("b", b"b").end();
    bad[1024 + 148] ^= 1;
    r.refused(&bad, "context-archive-unreadable");
}

#[test]
fn links_that_stay_inside_are_taken_and_the_copy_skips_the_symbolic_link() {
    let r = http_rig("cu-inside");
    let body = Tar::new().dir("a").file("b", b"bee").symlink("a/l", "../b").hardlink("c", "b").symlink("a/m", "l").end();
    let id = r.upload_ok(&body);
    let tree_dir = r.upload_dir(&id).join("tree");
    assert!(std::fs::symlink_metadata(tree_dir.join("a/l")).unwrap().file_type().is_symlink());
    let run = r.submitted(|s| s.context_id = Some(id.clone()));
    r.wait(&run, "Ended");
    assert_eq!(files(&r.workspace(&run)), vec!["b", "c"], "the copy skips a symbolic link");
    assert_eq!(std::fs::read(r.workspace(&run).join("c")).unwrap(), b"bee");
}

// ---- the route ----

#[test]
fn the_route_has_its_own_body_limit_and_a_submit_keeps_the_commands_limit() {
    let r = Rig::new("cu-limit", Opts { http: true, limit: Some(4096), ..Opts::default() });
    let small = Tar::new().file("a", &[1; 1000]).end();
    assert!(small.len() < 4096);
    r.upload_ok(&small);
    let big = Tar::new().file("a", &[1; 5000]).end();
    let resp = r.upload(&big);
    assert_eq!(resp.status, 413, "{}", resp.text());
    assert_eq!(runbook::context_upload::DEFAULT_LIMIT_BYTES, 64 << 20);
    // the default daemon takes a body over the commands' limit on this route and refuses it on a command's
    let d = Rig::new("cu-limit-default", Opts { http: true, ..Opts::default() });
    let over = Tar::new().file("big", &vec![3u8; api::MAX_BODY_BYTES]).end();
    d.upload_ok(&over);
    let auth = format!("Bearer {TOKEN}");
    let resp = d.post("/daemon/commands/submit-run", &[("Authorization", &auth), ("Content-Type", "application/json")], &vec![b' '; api::MAX_BODY_BYTES + 1]);
    assert_eq!(resp.status, 413, "{}", resp.text());
}

#[test]
fn the_route_takes_the_token_and_the_tar_media_type() {
    let r = http_rig("cu-token");
    let body = a_project();
    let resp = r.post(PATH, &[("Content-Type", "application/x-tar")], &body);
    assert_eq!(resp.status, 401, "{}", resp.text());
    let resp = r.post(PATH, &[("Authorization", "Bearer wrong"), ("Content-Type", "application/x-tar")], &body);
    assert_eq!(resp.status, 401, "{}", resp.text());
    let auth = format!("Bearer {TOKEN}");
    let resp = r.post(PATH, &[("Authorization", &auth), ("Content-Type", "application/json")], &body);
    assert_eq!(resp.status, 415, "{}", resp.text());
    assert_eq!(r.contexts(), Vec::<String>::new());
    let resp = send(r.addr.unwrap(), "GET", PATH, &[("Authorization", &auth)], None);
    assert_eq!(resp.status, 405, "{}", resp.text());
}

// ---- the submit and the delegation ----

#[test]
fn context_id_beside_context_path_or_workspace_is_refused_context_given_twice() {
    let r = Rig::new("cu-twice-given", Opts::default());
    let id = r.d().upload_context(&a_project()).unwrap();
    let proj = r.dir.join("ctx/proj");
    std::fs::create_dir_all(&proj).unwrap();
    let out = r.submit(|s| {
        s.context_id = Some(id.clone());
        s.context_path = Some(proj.to_string_lossy().into_owned());
    });
    assert!(matches!(&out, Err(Fault::Refused { status: 400, what: "context-given-twice", .. })), "{out:?}");
    let out = r.d().delegate(Delegate { request: "x".into(), model_route: Some("default".into()), protocol: Some("quick".into()), context_id: Some(id.clone()), workspace: Some(proj.to_string_lossy().into_owned()), ..Delegate::default() });
    assert!(matches!(&out, Err(Fault::Refused { status: 400, what: "context-given-twice", .. })), "{out:?}");
    assert!(r.d().runs().is_empty(), "nothing submitted");
    assert!(r.upload_dir(&id).exists(), "the upload is untouched");
    // neither: a run without a context, as before
    let run = r.submitted(|_| {});
    r.wait(&run, "Ended");
}

#[test]
fn a_context_id_needs_no_context_root_and_a_context_path_still_does() {
    let r = Rig::new("cu-no-roots", Opts { roots: false, ..Opts::default() });
    let id = r.d().upload_context(&a_project()).unwrap();
    let run = r.submitted(|s| s.context_id = Some(id.clone()));
    r.wait(&run, "Ended");
    assert_eq!(files(&r.workspace(&run)), vec!["README.md", "src/lib.rs"]);
    let proj = r.dir.join("ctx/proj");
    std::fs::create_dir_all(&proj).unwrap();
    let o = r.submit(|s| s.context_path = Some(proj.to_string_lossy().into_owned())).unwrap();
    assert_eq!(o.name, "context-outside-roots");
    let o = r.submit(|s| s.context_id = Some(UNKNOWN.into())).unwrap();
    assert_eq!(refusal_of(&o), ("no-such-context", 422, Some("NoSuchContext"), json!({"context_id": UNKNOWN})));
    let o = r.submit(|s| s.context_id = Some("../../etc".into())).unwrap();
    assert_eq!(o.name, "no-such-context", "an id that is no upload id names nothing");
}

#[test]
fn an_upload_expires_an_hour_after_it_was_made_and_one_a_run_took_does_not() {
    let r = Rig::new("cu-expiry", Opts { http: true, ..Opts::default() });
    let used_at_59 = r.upload_ok(&a_project());
    let swept = r.upload_ok(&a_project());
    let unswept = r.upload_ok(&a_project());
    let taken = r.upload_ok(&a_project());
    let (first, waiting) = r.held("k", &taken);
    r.clock.set_millis(T0 + 59 * MINUTE);
    let run = r.submitted(|s| s.context_id = Some(used_at_59.clone()));
    r.wait(&run, "Ended");
    r.clock.set_millis(T0 + 61 * MINUTE);
    // expired before any sweep ran
    assert!(r.upload_dir(&unswept).exists());
    let o = r.submit(|s| s.context_id = Some(unswept.clone())).unwrap();
    assert_eq!(refusal_of(&o), ("no-such-context", 422, Some("NoSuchContext"), json!({"context_id": unswept})));
    // the sweep of the next upload removes what expired, and keeps what a waiting run took
    let fresh = r.upload_ok(&a_project());
    assert!(!r.upload_dir(&swept).exists() && !r.upload_dir(&unswept).exists(), "{:?}", r.contexts());
    let o = r.submit(|s| s.context_id = Some(swept.clone())).unwrap();
    assert_eq!(o.name, "no-such-context");
    assert!(r.upload_dir(&taken).exists(), "the run that took it waits and holds it");
    let mut want = vec![taken.clone(), fresh];
    want.sort();
    assert_eq!(r.contexts(), want);
    r.d().cancel_run(CancelRun { run_id: first }).unwrap();
    r.wait(&waiting, "Ended");
    assert!(!r.upload_dir(&taken).exists());
}

/// The key `context_upload_limit_bytes` of `runbook.toml` reaches the daemon `runbook serve` starts.
#[test]
fn context_upload_limit_bytes_of_runbook_toml_bounds_the_route() {
    use super::default_confinement::live;
    let l = live("cu-file-limit", &["--default-confinement", "linux"], Some("context_upload_limit_bytes = 2048\n"));
    let small = Tar::new().file("a", b"a").end();
    let big = Tar::new().file("a", &[1; 4000]).end();
    let post = |body: &[u8]| send(l.addr, "POST", PATH, &[("Content-Type", "application/x-tar")], Some(body));
    let r = post(&small);
    assert_eq!(r.status, 201, "{}", r.text());
    let r = post(&big);
    assert_eq!(r.status, 413, "{}", r.text());
}
