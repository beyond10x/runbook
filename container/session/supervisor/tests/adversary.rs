//! Cases of the adversary pass: the supervisor on a pod stop, on a harness that leaves a process behind, and on a
//! brief of a whitespace byte `is_ascii_whitespace` does not count. The `claude` of the first two is a POSIX sh
//! program each case writes into its own scratch directory (none is committed); it needs `sh`, `cat` and `sleep`.

use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// One supervisor of a case, its `claude` either `script` or the Rust stand-in.
struct Run {
    dir: PathBuf,
    child: Child,
    _model: TcpListener,
}

fn start(name: &str, script: Option<&str>, brief: &str) -> Run {
    let dir = crate::scratch(name);
    for d in ["bin", "status", "mark"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let claude = dir.join("bin/claude");
    match script {
        Some(text) => {
            std::fs::write(&claude, text).unwrap();
            std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        None => {
            std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_session-harness-standin"), &claude)
                .unwrap();
        }
    }
    std::fs::write(dir.join("brief.md"), brief).unwrap();
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_session-supervisor"))
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/local/bin:/usr/bin:/bin", dir.join("bin").display()),
        )
        .env("HOME", dir.join("home"))
        .env("CLAUDE_CONFIG_DIR", dir.join("home/.claude"))
        .env("TMPDIR", dir.join("tmp"))
        .env("SESSION_WORK_DIR", dir.join("work"))
        .env("SESSION_STATUS_FILE", dir.join("status/status.json"))
        .env("SESSION_BRIEF_FILE", dir.join("brief.md"))
        .env(
            "ANTHROPIC_BASE_URL",
            format!("http://{}", model.local_addr().unwrap()),
        )
        .env("STANDIN_RECORD", dir.join("harness.jsonl"))
        .env("MARK", dir.join("mark"))
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(dir.join("stdout")).unwrap())
        .stderr(std::fs::File::create(dir.join("stderr")).unwrap())
        .spawn()
        .expect("start session-supervisor");
    Run {
        dir,
        child,
        _model: model,
    }
}

impl Run {
    /// The exit code of the supervisor if it ends within `bound`, else `None`.
    fn wait_for(&mut self, bound: Duration) -> Option<Option<i32>> {
        let until = Instant::now() + bound;
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().unwrap() {
                return Some(s.code());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    fn status(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.dir.join("status/status.json")).ok()?;
        Some(
            serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("status file is no JSON ({e}): {text}")),
        )
    }

    fn log(&self) -> String {
        format!(
            "stdout: {}\nstderr: {}",
            std::fs::read_to_string(self.dir.join("stdout")).unwrap_or_default(),
            std::fs::read_to_string(self.dir.join("stderr")).unwrap_or_default()
        )
    }
}

/// Waits until the file `path` exists, at most 10 s.
fn wait_file(path: &Path) {
    let until = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(Instant::now() < until, "{} never appeared", path.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Kills the processes whose pids the files of `mark` hold, and the supervisor.
impl Drop for Run {
    fn drop(&mut self) {
        for f in ["pid", "sleep", "orphan"] {
            if let Ok(pid) = std::fs::read_to_string(self.dir.join("mark").join(f)) {
                let _ = Command::new("kill").args(["-KILL", pid.trim()]).status();
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A `claude` that waits for a signal; on SIGTERM it notes it and exits 143.
const WAITS_FOR_TERM: &str = r#"#!/bin/sh
trap 'echo term > "$MARK/got-term"; exit 143' TERM
cat > /dev/null
sleep 30 </dev/null >/dev/null 2>&1 &
echo $! > "$MARK/sleep"
echo $$ > "$MARK/pid"
wait $!
"#;

/// A cluster stops a pod with SIGTERM to the container's first process, the supervisor. It must pass the signal on
/// to the harness and still write the status file, naming the signal, so the orchestrator learns why the session
/// ended. Found: the supervisor installs no handler, so outside a container it dies at once (no status file, the
/// harness keeps running as an orphan) and as PID 1 of a container the kernel drops SIGTERM, the grace period runs
/// out and SIGKILL leaves no status file either.
#[test]
fn a_sigterm_to_the_supervisor_reaches_the_harness_and_the_status_file_names_it() {
    let mut run = start("adv-sigterm", Some(WAITS_FOR_TERM), "a brief");
    wait_file(&run.dir.join("mark/pid"));
    let pid = run.child.id().to_string();
    assert!(Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .unwrap()
        .success());
    let code = run.wait_for(Duration::from_secs(10));
    assert!(
        code.is_some(),
        "the supervisor did not end within 10 s of SIGTERM"
    );
    let status = run.status().unwrap_or_else(|| {
        panic!(
            "SIGTERM to the supervisor left no status file (supervisor exit {code:?}, harness got TERM: {})\n{}",
            run.dir.join("mark/got-term").exists(),
            run.log()
        )
    });
    assert_eq!(status["state"], "failed", "{status}");
    assert_eq!(status["exit_code"], 143, "128 + SIGTERM: {status}");
    let reason = status["reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("SIGTERM") || reason.contains("signal 15"),
        "the reason names the signal: {status}"
    );
    assert!(
        run.dir.join("mark/got-term").exists(),
        "the harness was not sent SIGTERM"
    );
    assert_eq!(code, Some(Some(143)));
}

/// A `claude` that starts a process which keeps its standard output open, prints its result and exits 0.
const LEAVES_AN_ORPHAN: &str = r#"#!/bin/sh
cat > /dev/null
sleep 20 &
echo $! > "$MARK/orphan"
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done"}'
exit 0
"#;

/// A harness that exits while a process it started still holds its standard output (a background command of a tool,
/// a server the session started) must not hold the supervisor: the harness's exit ends the session. Found: the
/// supervisor reads the harness's standard output to its end before it waits, so it waits for the orphan, here 20 s,
/// in a cluster as long as the orphan lives, and writes no status file meanwhile.
#[test]
fn a_harness_whose_orphan_holds_its_standard_output_still_ends_the_session() {
    let mut run = start("adv-orphan", Some(LEAVES_AN_ORPHAN), "a brief");
    let code = run.wait_for(Duration::from_secs(3));
    assert!(
        code.is_some(),
        "the harness exited 0, and 3 s later the supervisor still waits for the process holding its standard output (status file: {:?})\n{}",
        run.status(),
        run.log()
    );
    assert_eq!(code, Some(Some(0)), "{}", run.log());
    let status = run.status().expect("a status file");
    assert_eq!(status["state"], "succeeded", "{status}");
    assert_eq!(status["final_message"], "done", "{status}");
}

/// A brief of only whitespace is `brief-empty` (story, README). U+000B (vertical tab) is whitespace to C's
/// `isspace`, to Rust's `str::trim` and to Unicode; `u8::is_ascii_whitespace` leaves it out, so the brief is sent to
/// the harness.
#[test]
fn a_brief_of_only_a_vertical_tab_and_a_newline_is_brief_empty() {
    let mut run = start("adv-vt", None, "\u{0B}\n");
    let code = run.wait_for(Duration::from_secs(10));
    assert_eq!(code, Some(Some(71)), "{}", run.log());
    let status = run.status().expect("a status file");
    assert_eq!(status["reason"], "brief-empty", "{status}");
    assert!(
        !run.dir.join("harness.jsonl").exists(),
        "the harness ran on a blank brief"
    );
}
