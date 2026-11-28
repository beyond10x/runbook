//! `session-supervisor`: the entry point of the session image. It runs one headless Claude Code session (`claude -p`)
//! from a brief file, writes a status file and exits with the harness's exit code. `container/session/README.md`
//! describes the variables, the exit codes and the status file.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The supervisor's own exit codes: 70 to 77. A harness could exit with one of them too; the status file's `state`
/// tells the two apart.
const BRIEF_MISSING: i32 = 70;
const BRIEF_EMPTY: i32 = 71;
const TOKEN_FILE: i32 = 72;
const BASE_URL: i32 = 73;
const MODEL_UNREACHABLE: i32 = 74;
const HARNESS_NOT_STARTED: i32 = 75;
const STATUS_FILE: i32 = 76;
const DIR_UNWRITABLE: i32 = 77;

/// How long the probe of the model address waits for each of its addresses.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the harness has to end after a SIGTERM or SIGINT was passed on to it; then it gets SIGKILL. Shorter than
/// the 10 s of `docker stop` and the 30 s of a cluster's grace period, so the status file is written before either
/// kills the supervisor.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// How long the supervisor reads the harness's standard output after the harness exited: a process the harness left
/// behind can hold it open for as long as it lives.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// The few calls of the C library the supervisor needs beyond std (Linux signal numbers, the same on x86_64 and
/// aarch64).
mod sys {
    use std::os::raw::c_int;
    use std::sync::atomic::{AtomicI32, Ordering};

    pub const SIGINT: c_int = 2;
    pub const SIGKILL: c_int = 9;
    pub const SIGTERM: c_int = 15;
    const WNOHANG: c_int = 1;

    extern "C" {
        fn signal(signum: c_int, handler: usize) -> usize;
        fn kill(pid: i32, sig: c_int) -> c_int;
        fn waitpid(pid: i32, status: *mut c_int, options: c_int) -> i32;
    }

    /// The last stop signal received, 0 before any.
    static RECEIVED: AtomicI32 = AtomicI32::new(0);

    extern "C" fn on_stop(sig: c_int) {
        RECEIVED.store(sig, Ordering::SeqCst);
    }

    /// Catches SIGTERM and SIGINT: as PID 1 of a container the kernel would drop them, outside one they would end the
    /// supervisor before it writes the status file.
    pub fn catch_stop_signals() {
        // SAFETY: the handler only stores into an atomic, which is async-signal-safe.
        unsafe {
            signal(SIGTERM, on_stop as extern "C" fn(c_int) as usize);
            signal(SIGINT, on_stop as extern "C" fn(c_int) as usize);
        }
    }

    /// The stop signal received so far, if any.
    pub fn received() -> Option<c_int> {
        Some(RECEIVED.load(Ordering::SeqCst)).filter(|s| *s != 0)
    }

    /// Sends `sig` to the process group `group`.
    pub fn signal_group(group: u32, sig: c_int) {
        // SAFETY: kill takes plain integers.
        unsafe {
            kill(-(group as i32), sig);
        }
    }

    /// Reaps every child that has ended: as PID 1 the supervisor inherits the processes the harness left behind.
    pub fn reap() {
        let mut status: c_int = 0;
        // SAFETY: waitpid writes one c_int into a local.
        while unsafe { waitpid(-1, &mut status, WNOHANG) } > 0 {}
    }

    pub fn name(sig: c_int) -> String {
        match sig {
            SIGTERM => "SIGTERM".to_owned(),
            SIGINT => "SIGINT".to_owned(),
            other => format!("signal {other}"),
        }
    }
}

/// The arguments of the harness ahead of the supervisor's own: print mode, the result as JSON, the prompt read as
/// text from standard input (`claude --help`: `--input-format <format>`, "text" (default), only with `--print`).
const HARNESS_ARGS: [&str; 5] = ["-p", "--output-format", "json", "--input-format", "text"];

/// What the status file says.
struct Outcome {
    state: &'static str,
    exit_code: i32,
    final_message: Option<String>,
    reason: Option<String>,
}

impl Outcome {
    fn refused(state: &'static str, exit_code: i32, reason: impl Into<String>) -> Outcome {
        Outcome {
            state,
            exit_code,
            final_message: None,
            reason: Some(reason.into()),
        }
    }
}

fn log(line: &str) {
    eprintln!("session-supervisor: {line}");
}

/// The value of `key`, `None` when unset or empty.
fn var(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

fn main() -> ExitCode {
    sys::catch_stop_signals();
    let Some(status) = var("SESSION_STATUS_FILE").map(PathBuf::from) else {
        log("SESSION_STATUS_FILE is unset, so no status file can be written; nothing is started");
        return ExitCode::from(STATUS_FILE as u8);
    };
    let outcome = session(std::env::args().skip(1).collect());
    if let Err(e) = write_status(&status, &outcome) {
        log(&format!(
            "the status file {} cannot be written: {e}",
            status.display()
        ));
        return ExitCode::from(STATUS_FILE as u8);
    }
    ExitCode::from(outcome.exit_code.clamp(0, 255) as u8)
}

/// Checks the brief, the token and the model address, then runs the harness once with `extra` after its own
/// arguments.
fn session(extra: Vec<String>) -> Outcome {
    let brief = match brief() {
        Ok(b) => b,
        Err(o) => return o,
    };
    let token = match token() {
        Ok(t) => t,
        Err(o) => return o,
    };
    let (host, port) = match model_address() {
        Ok(a) => a,
        Err(o) => return o,
    };
    if let Err(o) = probe(&host, port) {
        return o;
    }
    let home = var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/session/home"));
    let config = var("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"));
    let tmp = var("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/session/tmp"));
    let work = var("SESSION_WORK_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/session/work"));
    for (key, dir) in [
        ("HOME", &home),
        ("CLAUDE_CONFIG_DIR", &config),
        ("TMPDIR", &tmp),
        ("SESSION_WORK_DIR", &work),
    ] {
        if let Err(e) = std::fs::create_dir_all(dir) {
            log(&format!(
                "{key} names {}, which cannot be made: {e}",
                dir.display()
            ));
            return Outcome::refused(
                "not-started",
                DIR_UNWRITABLE,
                format!("dir-unwritable: {key}"),
            );
        }
    }
    let mut cmd = Command::new("claude");
    cmd.args(HARNESS_ARGS)
        .args(&extra)
        .current_dir(&work)
        .env("HOME", &home)
        .env("CLAUDE_CONFIG_DIR", &config)
        .env("TMPDIR", &tmp)
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if let Some(t) = &token {
        cmd.env("ANTHROPIC_AUTH_TOKEN", t);
    }
    run(cmd, brief)
}

/// The brief: the bytes of the file `SESSION_BRIEF_FILE` names, refused when absent or blank.
fn brief() -> Result<Vec<u8>, Outcome> {
    let Some(path) = var("SESSION_BRIEF_FILE") else {
        log("SESSION_BRIEF_FILE is unset");
        return Err(Outcome::refused(
            "not-started",
            BRIEF_MISSING,
            "brief-missing",
        ));
    };
    let bytes = std::fs::read(&path).map_err(|e| {
        log(&format!(
            "SESSION_BRIEF_FILE names {path}, which cannot be read: {e}"
        ));
        Outcome::refused("not-started", BRIEF_MISSING, "brief-missing")
    })?;
    if String::from_utf8_lossy(&bytes)
        .chars()
        .all(char::is_whitespace)
    {
        log(&format!(
            "SESSION_BRIEF_FILE names {path}, which holds {} bytes and no text",
            bytes.len()
        ));
        return Err(Outcome::refused("not-started", BRIEF_EMPTY, "brief-empty"));
    }
    Ok(bytes)
}

/// The token: the first line of the file `SESSION_TOKEN_FILE` names when it is set, else `ANTHROPIC_AUTH_TOKEN`.
fn token() -> Result<Option<String>, Outcome> {
    let Some(path) = var("SESSION_TOKEN_FILE") else {
        return Ok(var("ANTHROPIC_AUTH_TOKEN"));
    };
    let text = std::fs::read_to_string(&path).map_err(|e| {
        log(&format!(
            "SESSION_TOKEN_FILE names {path}, which cannot be read: {}",
            e.kind()
        ));
        Outcome::refused(
            "not-started",
            TOKEN_FILE,
            "token-file-unreadable: SESSION_TOKEN_FILE",
        )
    })?;
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        log(&format!(
            "SESSION_TOKEN_FILE names {path}, whose first line is empty"
        ));
        return Err(Outcome::refused(
            "not-started",
            TOKEN_FILE,
            "token-file-empty: SESSION_TOKEN_FILE",
        ));
    }
    Ok(Some(line.to_owned()))
}

/// The host and port of `ANTHROPIC_BASE_URL`; a user part of the address is dropped and never shown.
fn model_address() -> Result<(String, u16), Outcome> {
    let Some(url) = var("ANTHROPIC_BASE_URL") else {
        log("ANTHROPIC_BASE_URL is unset");
        return Err(Outcome::refused(
            "not-started",
            BASE_URL,
            "base-url-unset: ANTHROPIC_BASE_URL",
        ));
    };
    parse_address(&url).ok_or_else(|| {
        log("ANTHROPIC_BASE_URL is no http:// or https:// address with a host");
        Outcome::refused(
            "not-started",
            BASE_URL,
            "base-url-invalid: ANTHROPIC_BASE_URL",
        )
    })
}

fn parse_address(url: &str) -> Option<(String, u16)> {
    let (rest, default) = match url.strip_prefix("http://") {
        Some(r) => (r, 80),
        None => (url.strip_prefix("https://")?, 443),
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None => default,
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}

/// `host:port`, an IPv6 host in brackets.
fn shown(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// One TCP connection to the model address before the harness starts; no request is sent.
fn probe(host: &str, port: u16) -> Result<(), Outcome> {
    let at = shown(host, port);
    let unreachable = |why: String| {
        log(&format!(
            "the model address {at} of ANTHROPIC_BASE_URL {why}"
        ));
        Outcome::refused(
            "model-unreachable",
            MODEL_UNREACHABLE,
            format!("model-unreachable: {at} {why}"),
        )
    };
    let addrs: Vec<_> = match (host, port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => return Err(unreachable("could not be resolved".to_owned())),
    };
    let mut last = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, PROBE_TIMEOUT) {
            Ok(_) => return Ok(()),
            Err(e) => last = Some(e),
        }
    }
    let why = match last {
        Some(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            "refused the connection".to_owned()
        }
        Some(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            format!("did not answer within {} s", PROBE_TIMEOUT.as_secs())
        }
        Some(e) => format!("could not be reached: {}", e.kind()),
        None => "resolved to no address".to_owned(),
    };
    Err(unreachable(why))
}

/// Runs the harness once with `brief` on its standard input; its standard output is passed on after it ended.
fn run(mut cmd: Command, brief: Vec<u8>) -> Outcome {
    // its own process group, so a stop signal passed on reaches the processes it started too
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            log("no claude on PATH");
            return Outcome::refused(
                "not-started",
                HARNESS_NOT_STARTED,
                "harness-missing: no claude on PATH",
            );
        }
        Err(e) => {
            log(&format!("claude did not start: {e}"));
            return Outcome::refused(
                "not-started",
                HARNESS_NOT_STARTED,
                format!("harness-not-started: {}", e.kind()),
            );
        }
    };
    let group = child.id();
    let mut stdin = child.stdin.take().expect("piped stdin");
    std::thread::spawn(move || {
        let _ = stdin.write_all(&brief);
    });
    let read = Arc::new(Mutex::new(Vec::new()));
    let (read_all, all_read) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        let read = read.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(n @ 1..) = stdout.read(&mut chunk) {
                read.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
            let _ = read_all.send(());
        });
    }
    let (exited, exit) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = exited.send(child.wait());
    });
    let mut stop: Option<(i32, Instant)> = None;
    let mut killed = false;
    let status = loop {
        match exit.recv_timeout(Duration::from_millis(50)) {
            Ok(s) => break s,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                break Err(std::io::Error::other("the waiter of claude ended"))
            }
        }
        if let (None, Some(sig)) = (stop, sys::received()) {
            log(&format!(
                "{} received: passed on to claude, which gets SIGKILL after {} s",
                sys::name(sig),
                STOP_GRACE.as_secs()
            ));
            sys::signal_group(group, sig);
            stop = Some((sig, Instant::now() + STOP_GRACE));
        }
        if let Some((_, until)) = stop {
            if !killed && Instant::now() >= until {
                log("claude did not end within the grace: SIGKILL");
                sys::signal_group(group, sys::SIGKILL);
                killed = true;
            }
        }
    };
    let _ = all_read.recv_timeout(OUTPUT_GRACE);
    let out = read.lock().unwrap().clone();
    sys::reap();
    let _ = std::io::stdout().write_all(&out);
    let final_message = final_message(&out);
    if let Some((sig, _)) = stop {
        return Outcome {
            state: "failed",
            exit_code: 128 + sig,
            final_message,
            reason: Some(format!("stopped: {}", sys::name(sig))),
        };
    }
    let status = match status {
        Ok(s) => s,
        Err(e) => {
            log(&format!("waiting for claude failed: {e}"));
            return Outcome {
                state: "failed",
                exit_code: HARNESS_NOT_STARTED,
                final_message,
                reason: Some(format!("harness-lost: {}", e.kind())),
            };
        }
    };
    match (
        status.code(),
        std::os::unix::process::ExitStatusExt::signal(&status),
    ) {
        (Some(0), _) => Outcome {
            state: "succeeded",
            exit_code: 0,
            final_message,
            reason: None,
        },
        (Some(c), _) => Outcome {
            state: "failed",
            exit_code: c,
            final_message,
            reason: Some(format!("harness-exit: claude exited with {c}")),
        },
        (None, Some(s)) => Outcome {
            state: "failed",
            exit_code: 128 + s,
            final_message,
            reason: Some(format!("harness-signal: claude ended by signal {s}")),
        },
        (None, None) => Outcome {
            state: "failed",
            exit_code: HARNESS_NOT_STARTED,
            final_message,
            reason: Some("harness-lost: no exit code".to_owned()),
        },
    }
}

/// The `result` of the harness's JSON result, if it printed one.
fn final_message(out: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(out);
    let parse = |s: &str| {
        serde_json::from_str::<serde_json::Value>(s.trim())
            .ok()
            .and_then(|v| v.get("result").and_then(|r| r.as_str()).map(str::to_owned))
    };
    parse(&text).or_else(|| {
        text.lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .and_then(parse)
    })
}

/// Writes the status file once: a temporary file beside it, renamed over it.
fn write_status(path: &Path, o: &Outcome) -> std::io::Result<()> {
    let body = serde_json::json!({
        "state": o.state,
        "exit_code": o.exit_code,
        "final_message": o.final_message,
        "reason": o.reason,
    });
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "status".to_owned());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written =
        std::fs::write(&tmp, format!("{body}\n")).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}
