//! The supervisor with the Rust stand-in `session-harness-standin` first on `PATH` as `claude`.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

const TOKEN_OF_ENV: &str = "tok-env-4b1d9e7c";
const TOKEN_OF_FILE: &str = "tok-file-8c2a5f31";

/// One run of the supervisor in a directory of its own.
struct Case {
    dir: PathBuf,
    cmd: Command,
    /// a listener the model address points at while it lives; the kernel accepts the supervisor's probe
    _model: Option<TcpListener>,
}

impl Case {
    /// A case whose model address accepts connections, whose `PATH` holds the stand-in as `claude` and whose brief
    /// is `brief`.
    fn new(name: &str, brief: Option<&str>) -> Case {
        let dir = crate::scratch(name);
        for d in ["bin", "status"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::os::unix::fs::symlink(
            env!("CARGO_BIN_EXE_session-harness-standin"),
            dir.join("bin/claude"),
        )
        .unwrap();
        let model = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_session-supervisor"));
        cmd.env_clear()
            .env("PATH", dir.join("bin"))
            .env("HOME", dir.join("home"))
            .env("CLAUDE_CONFIG_DIR", dir.join("home/.claude"))
            .env("TMPDIR", dir.join("tmp"))
            .env("SESSION_WORK_DIR", dir.join("work"))
            .env("SESSION_STATUS_FILE", dir.join("status/status.json"))
            .env(
                "ANTHROPIC_BASE_URL",
                format!("http://{}", model.local_addr().unwrap()),
            )
            .env("STANDIN_RECORD", dir.join("harness.jsonl"))
            .current_dir(&dir)
            .stdin(Stdio::null());
        if let Some(text) = brief {
            std::fs::write(dir.join("brief.md"), text).unwrap();
            cmd.env("SESSION_BRIEF_FILE", dir.join("brief.md"));
        }
        Case {
            dir,
            cmd,
            _model: Some(model),
        }
    }

    fn env(&mut self, key: &str, value: impl AsRef<std::ffi::OsStr>) -> &mut Case {
        self.cmd.env(key, value);
        self
    }

    fn run(&mut self) -> Output {
        self.cmd.output().expect("run session-supervisor")
    }

    fn status(&self) -> Value {
        let path = self.dir.join("status/status.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("no status file {}: {e}", path.display()));
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("status file is no JSON ({e}): {text}"))
    }

    fn status_text(&self) -> String {
        std::fs::read_to_string(self.dir.join("status/status.json")).unwrap()
    }

    /// The runs of the stand-in harness, one record each.
    fn harness_runs(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.join("harness.jsonl")).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn path(&self, rel: &str) -> String {
        self.dir.join(rel).display().to_string()
    }
}

fn text(out: &Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn assert_refused(case: &Case, out: &Output, code: i32, state: &str, reason: &str) {
    assert_eq!(out.status.code(), Some(code), "{}", text(out));
    let status = case.status();
    assert_eq!(status["state"], state, "{status}");
    assert_eq!(status["reason"], reason, "{status}");
    assert_eq!(status["exit_code"], code, "{status}");
    assert_eq!(status["final_message"], Value::Null, "{status}");
    assert!(
        case.harness_runs().is_empty(),
        "the harness ran: {:?}",
        case.harness_runs()
    );
}

fn status_dir_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_brief_runs_the_harness_once_on_its_standard_input_and_the_status_file_says_succeeded() {
    let brief = "Write the word tea into notes.md.\nThen stop.\n";
    let mut case = Case::new("succeeded", Some(brief));
    case.env("STANDIN_RESULT", "tea is written")
        .env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV);
    let out = case.run();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert_eq!(
        case.status(),
        json!({"state": "succeeded", "exit_code": 0, "final_message": "tea is written", "reason": null})
    );
    let runs = case.harness_runs();
    assert_eq!(runs.len(), 1, "the harness ran once: {runs:?}");
    let run = &runs[0];
    assert_eq!(
        run["stdin"], brief,
        "the brief is the harness's standard input"
    );
    let args: Vec<&str> = run["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(
        args,
        ["-p", "--output-format", "json", "--input-format", "text"]
    );
    assert_eq!(run["cwd"], case.path("work"));
    assert_eq!(run["env"]["HOME"], case.path("home"));
    assert_eq!(run["env"]["CLAUDE_CONFIG_DIR"], case.path("home/.claude"));
    assert_eq!(run["env"]["TMPDIR"], case.path("tmp"));
    assert_eq!(run["env"]["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"], "1");
    assert_eq!(run["env"]["DISABLE_AUTOUPDATER"], "1");
    assert_eq!(run["env"]["ANTHROPIC_AUTH_TOKEN"], TOKEN_OF_ENV);
    for d in ["home/.claude", "tmp", "work"] {
        assert!(
            case.dir.join(d).is_dir(),
            "the supervisor makes {d}, which a fresh scratch mount lacks"
        );
    }
    assert_eq!(
        status_dir_entries(&case.dir.join("status")),
        ["status.json"],
        "the temporary file is renamed, none is left"
    );
}

#[test]
fn the_supervisors_arguments_follow_the_harness_arguments() {
    let mut case = Case::new("arguments", Some("a brief"));
    case.cmd.args(["--allowedTools", "Read"]);
    let out = case.run();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let args: Vec<String> = case.harness_runs()[0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        args,
        [
            "-p",
            "--output-format",
            "json",
            "--input-format",
            "text",
            "--allowedTools",
            "Read"
        ]
    );
}

#[test]
fn the_harness_exit_code_is_the_supervisors_and_the_state_is_failed() {
    let mut case = Case::new("failed", Some("a brief"));
    case.env("STANDIN_EXIT", "3")
        .env("STANDIN_RESULT", "it went wrong");
    let out = case.run();
    assert_eq!(out.status.code(), Some(3), "{}", text(&out));
    let status = case.status();
    assert_eq!(status["state"], "failed");
    assert_eq!(status["exit_code"], 3);
    assert_eq!(status["final_message"], "it went wrong");
    assert_eq!(
        status["reason"], "harness-exit: claude exited with 3",
        "{status}"
    );
}

#[test]
fn a_harness_that_prints_no_json_leaves_the_final_message_empty() {
    let mut case = Case::new("no-json", Some("a brief"));
    case.env("STANDIN_PLAIN", "1");
    let out = case.run();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert_eq!(
        case.status(),
        json!({"state": "succeeded", "exit_code": 0, "final_message": null, "reason": null})
    );
}

#[test]
fn a_harness_ended_by_a_signal_exits_128_and_the_signal() {
    let mut case = Case::new("signal", Some("a brief"));
    case.env("STANDIN_ABORT", "1");
    let out = case.run();
    assert_eq!(
        out.status.code(),
        Some(128 + 6),
        "SIGABRT is 6: {}",
        text(&out)
    );
    let status = case.status();
    assert_eq!(status["state"], "failed");
    assert_eq!(status["exit_code"], 134);
    assert_eq!(
        status["reason"], "harness-signal: claude ended by signal 6",
        "{status}"
    );
}

#[test]
fn an_unset_brief_variable_and_an_absent_brief_file_are_brief_missing() {
    let mut unset = Case::new("brief-unset", None);
    let out = unset.run();
    assert_refused(&unset, &out, 70, "not-started", "brief-missing");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("SESSION_BRIEF_FILE"),
        "the log names the variable: {}",
        text(&out)
    );

    let mut absent = Case::new("brief-absent", None);
    let path = absent.dir.join("no-such-brief.md");
    absent.env("SESSION_BRIEF_FILE", &path);
    let out = absent.run();
    assert_refused(&absent, &out, 70, "not-started", "brief-missing");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&path.display().to_string()),
        "the log names the file: {}",
        text(&out)
    );
}

#[test]
fn a_brief_of_zero_bytes_or_only_whitespace_is_brief_empty() {
    let mut zero = Case::new("brief-zero", Some(""));
    let out = zero.run();
    assert_refused(&zero, &out, 71, "not-started", "brief-empty");

    let mut blank = Case::new("brief-blank", Some(" \n\t\n  "));
    let out = blank.run();
    assert_refused(&blank, &out, 71, "not-started", "brief-empty");
}

#[test]
fn a_refused_model_address_ends_model_unreachable_before_the_harness_starts() {
    let port = crate::refusing_port();
    let mut case = Case::new("unreachable", Some("a brief"));
    case.env(
        "ANTHROPIC_BASE_URL",
        format!("http://127.0.0.1:{port}/gateway"),
    )
    .env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV);
    let out = case.run();
    assert_eq!(out.status.code(), Some(74), "{}", text(&out));
    let status = case.status();
    assert_eq!(status["state"], "model-unreachable");
    assert_eq!(status["exit_code"], 74);
    let reason = status["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("model-unreachable: ") && reason.contains(&format!("127.0.0.1:{port}")),
        "the reason names the address: {reason}"
    );
    assert!(
        case.harness_runs().is_empty(),
        "no harness, so no model call"
    );
    assert!(
        !case.status_text().contains(TOKEN_OF_ENV) && !text(&out).contains(TOKEN_OF_ENV),
        "the token is in no status and no log"
    );
}

#[test]
fn the_token_of_the_token_file_reaches_the_harness_environment_only() {
    let mut case = Case::new("token-file", Some("a brief"));
    std::fs::write(
        case.dir.join("token"),
        format!("{TOKEN_OF_FILE}\nsecond line\n"),
    )
    .unwrap();
    let token_file = case.dir.join("token");
    case.env("SESSION_TOKEN_FILE", &token_file)
        .env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV)
        .env("STANDIN_RESULT", "done");
    let out = case.run();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let run = &case.harness_runs()[0];
    assert_eq!(
        run["env"]["ANTHROPIC_AUTH_TOKEN"], TOKEN_OF_FILE,
        "the file's first line wins over the environment"
    );
    assert!(
        !run["args"].to_string().contains(TOKEN_OF_FILE),
        "no argument holds the token"
    );
    assert!(
        !run["stdin"].to_string().contains(TOKEN_OF_FILE),
        "the input does not hold the token"
    );
    let status = case.status_text();
    let log = text(&out);
    for token in [TOKEN_OF_FILE, TOKEN_OF_ENV] {
        assert!(
            !status.contains(token) && !log.contains(token),
            "{token} is in the status or the log:\n{status}\n{log}"
        );
    }
}

#[test]
fn the_token_of_the_environment_reaches_the_harness_without_a_token_file() {
    let mut case = Case::new("token-env", Some("a brief"));
    case.env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV);
    let out = case.run();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert_eq!(
        case.harness_runs()[0]["env"]["ANTHROPIC_AUTH_TOKEN"],
        TOKEN_OF_ENV
    );
}

#[test]
fn an_unreadable_or_empty_token_file_is_refused_and_named() {
    let mut absent = Case::new("token-absent", Some("a brief"));
    let path = absent.dir.join("no-token");
    absent.env("SESSION_TOKEN_FILE", &path);
    let out = absent.run();
    assert_refused(
        &absent,
        &out,
        72,
        "not-started",
        "token-file-unreadable: SESSION_TOKEN_FILE",
    );

    let mut empty = Case::new("token-empty", Some("a brief"));
    std::fs::write(empty.dir.join("token"), "\n").unwrap();
    let path = empty.dir.join("token");
    empty.env("SESSION_TOKEN_FILE", &path);
    let out = empty.run();
    assert_refused(
        &empty,
        &out,
        72,
        "not-started",
        "token-file-empty: SESSION_TOKEN_FILE",
    );
}

#[test]
fn an_unset_or_unparsable_model_address_is_refused_and_named() {
    let mut unset = Case::new("base-unset", Some("a brief"));
    unset.cmd.env_remove("ANTHROPIC_BASE_URL");
    let out = unset.run();
    assert_refused(
        &unset,
        &out,
        73,
        "not-started",
        "base-url-unset: ANTHROPIC_BASE_URL",
    );

    let mut bad = Case::new("base-bad", Some("a brief"));
    bad.env("ANTHROPIC_BASE_URL", "ftp://somewhere");
    let out = bad.run();
    assert_refused(
        &bad,
        &out,
        73,
        "not-started",
        "base-url-invalid: ANTHROPIC_BASE_URL",
    );
}

#[test]
fn no_harness_on_path_ends_not_started() {
    let mut case = Case::new("no-harness", Some("a brief"));
    std::fs::remove_file(case.dir.join("bin/claude")).unwrap();
    let out = case.run();
    assert_eq!(out.status.code(), Some(75), "{}", text(&out));
    let status = case.status();
    assert_eq!(status["state"], "not-started");
    assert_eq!(
        status["reason"], "harness-missing: no claude on PATH",
        "{status}"
    );
}

#[test]
fn an_unset_status_file_variable_ends_before_anything_runs() {
    let mut case = Case::new("status-unset", Some("a brief"));
    case.cmd.env_remove("SESSION_STATUS_FILE");
    let out = case.run();
    assert_eq!(out.status.code(), Some(76), "{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("SESSION_STATUS_FILE"),
        "{}",
        text(&out)
    );
    assert!(case.harness_runs().is_empty());
}
