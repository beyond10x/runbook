//! The checks of the image, `#[ignore]`d: `task test:session-image` builds the image and runs them with its tag in
//! `SESSION_IMAGE`. Each runs `docker` on the host; the model is `session-stub-model` on loopback, reached with
//! `--network host`, and every other request of the session goes to a proxy address that refuses connections.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

use crate::{refusing_port, scratch, Stub, FIXED_COMPLETION};

/// The token of the runs that pass it in `ANTHROPIC_AUTH_TOKEN`.
const TOKEN_OF_ENV: &str = "tok-image-env-5e0c7a92d4";
/// The token of the run that passes it only in the file of `SESSION_TOKEN_FILE`.
const TOKEN_OF_FILE: &str = "tok-image-file-91f3b6c08e";
/// Every token these checks invent: none of them may be in the image.
const TOKENS: [&str; 2] = [TOKEN_OF_ENV, TOKEN_OF_FILE];

fn image() -> String {
    std::env::var("SESSION_IMAGE").expect(
        "SESSION_IMAGE names the image under test: run these through `task test:session-image`",
    )
}

fn docker(args: &[&str]) -> Output {
    Command::new("docker")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run docker")
}

fn ok(out: Output, what: &str) -> String {
    assert!(
        out.status.success(),
        "{what} failed ({:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// One container run of the image: a brief, a status directory the session's user may write, and the arguments of
/// `docker run`.
struct Session {
    dir: PathBuf,
    args: Vec<String>,
}

impl Session {
    /// A session named `name` whose brief file holds `brief` (none when `None`), on the model at `base_url`, with
    /// `--network host` and the proxy variables pointed at a refusing port.
    fn new(name: &str, brief: Option<&str>, base_url: &str) -> Session {
        let dir = scratch(&format!("image-{name}"));
        for d in ["brief", "status", "secret"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        chmod(&dir.join("status"), 0o777);
        let proxy = format!("http://127.0.0.1:{}", refusing_port());
        let mut args: Vec<String> = ["run", "--network", "host"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mount = |src: &Path, dst: &str, ro: bool| {
            format!(
                "type=bind,source={},target={dst}{}",
                src.display(),
                if ro { ",readonly" } else { "" }
            )
        };
        args.extend([
            "--mount".into(),
            mount(&dir.join("brief"), "/session/brief", true),
        ]);
        args.extend([
            "--mount".into(),
            mount(&dir.join("status"), "/session/status", false),
        ]);
        args.extend([
            "--mount".into(),
            mount(&dir.join("secret"), "/run/session", true),
        ]);
        for (k, v) in [
            ("ANTHROPIC_BASE_URL", base_url),
            ("HTTPS_PROXY", &proxy),
            ("HTTP_PROXY", &proxy),
            ("NO_PROXY", "127.0.0.1,localhost"),
        ] {
            args.extend(["--env".into(), format!("{k}={v}")]);
        }
        if let Some(text) = brief {
            std::fs::write(dir.join("brief/brief.md"), text).unwrap();
            args.extend([
                "--env".into(),
                "SESSION_BRIEF_FILE=/session/brief/brief.md".into(),
            ]);
        }
        Session { dir, args }
    }

    fn arg(&mut self, a: impl Into<String>) -> &mut Session {
        self.args.push(a.into());
        self
    }

    fn env(&mut self, k: &str, v: &str) -> &mut Session {
        self.arg("--env").arg(format!("{k}={v}"))
    }

    fn run(&mut self) -> Output {
        let mut args = self.args.clone();
        args.push(image());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = docker(&refs);
        println!(
            "docker {}\nexit {:?}\n{}",
            refs.join(" "),
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn status_text(&self) -> String {
        let path = self.dir.join("status/status.json");
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("no status file {}: {e}", path.display()))
    }

    fn status(&self) -> Value {
        serde_json::from_str(&self.status_text()).unwrap()
    }
}

fn a_brief() -> &'static str {
    "Answer with one short sentence.\n"
}

/// (a) The image with a brief file and the stub as its model ends 0 with the stub's completion.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn a_succeeds_with_the_stubs_completion() {
    let dir = scratch("image-a-stub");
    let stub = Stub::start(Some(dir.join("record.jsonl")));
    let mut s = Session::new("a", Some(a_brief()), &stub.base_url());
    s.arg("--rm").env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV);
    let out = s.run();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(
        s.status(),
        json!({"state": "succeeded", "exit_code": 0, "final_message": FIXED_COMPLETION, "reason": null})
    );
    assert!(
        stub.recorded().iter().any(|r| r["method"] == "POST"
            && r["path"].as_str().unwrap_or("").starts_with("/v1/messages")),
        "{:?}",
        stub.recorded()
    );
}

/// (b) A model address that refuses connections ends `model-unreachable`, naming the address and no token.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn b_a_refused_model_address_is_model_unreachable() {
    let port = refusing_port();
    let mut s = Session::new("b", Some(a_brief()), &format!("http://127.0.0.1:{port}"));
    s.arg("--rm").env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV);
    let out = s.run();
    assert_ne!(out.status.code(), Some(0));
    let status = s.status();
    assert_eq!(status["state"], "model-unreachable", "{status}");
    assert!(
        status["reason"]
            .as_str()
            .unwrap()
            .contains(&format!("127.0.0.1:{port}")),
        "{status}"
    );
    assert!(!s.status_text().contains(TOKEN_OF_ENV));
}

fn assert_not_started(s: &Session, out: &Output, reason: &str, stub: &Stub) {
    assert_ne!(out.status.code(), Some(0));
    let status = s.status();
    assert_eq!(status["state"], "not-started", "{status}");
    assert_eq!(status["reason"], reason, "{status}");
    assert!(
        stub.recorded().is_empty(),
        "the stub received {:?}",
        stub.recorded()
    );
}

/// A brief file that does not exist, and an unset `SESSION_BRIEF_FILE`: `brief-missing`, no request to the stub.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn a_missing_brief_is_brief_missing_and_calls_no_model() {
    let dir = scratch("image-missing-stub");
    let stub = Stub::start(Some(dir.join("record.jsonl")));
    let mut absent = Session::new("missing-file", None, &stub.base_url());
    absent
        .arg("--rm")
        .env("SESSION_BRIEF_FILE", "/session/brief/no-such-brief.md");
    let out = absent.run();
    assert_not_started(&absent, &out, "brief-missing", &stub);

    let mut unset = Session::new("missing-var", None, &stub.base_url());
    unset.arg("--rm");
    let out = unset.run();
    assert_not_started(&unset, &out, "brief-missing", &stub);
}

/// A brief file of zero bytes, and one of whitespace only: `brief-empty`, no request to the stub.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn an_empty_brief_is_brief_empty_and_calls_no_model() {
    let dir = scratch("image-empty-stub");
    let stub = Stub::start(Some(dir.join("record.jsonl")));
    for (name, brief) in [("empty-zero", ""), ("empty-blank", "  \n\t \n")] {
        let mut s = Session::new(name, Some(brief), &stub.base_url());
        s.arg("--rm");
        let out = s.run();
        assert_not_started(&s, &out, "brief-empty", &stub);
    }
}

/// Removes the container `name` when dropped.
struct Container(String);

impl Drop for Container {
    fn drop(&mut self) {
        let _ = docker(&["rm", "--force", &self.0]);
    }
}

/// The count of occurrences of `needle` in the bytes of the file `path` (`grep -c -F -a` counts lines that hold it).
fn grep_count(path: &Path, needle: &str) -> u64 {
    let out = Command::new("grep")
        .args(["-c", "-F", "-a", "--", needle])
        .arg(path)
        .output()
        .expect("run grep");
    assert!(
        matches!(out.status.code(), Some(0 | 1)),
        "grep over {} failed: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

/// The token reaches the stub from the token file alone, and is in no status, log, inspect output, diff or file of
/// the container's writable layer.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn the_token_of_the_token_file_reaches_the_stub_and_nowhere_else() {
    let dir = scratch("image-token-stub");
    let stub = Stub::start(Some(dir.join("record.jsonl")));
    let mut s = Session::new("token", Some(a_brief()), &stub.base_url());
    std::fs::write(s.dir.join("secret/token"), format!("{TOKEN_OF_FILE}\n")).unwrap();
    let name = format!("session-image-token-{}", std::process::id());
    let _ = docker(&["rm", "--force", &name]);
    let container = Container(name.clone());
    s.arg("--name")
        .arg(name.as_str())
        .env("SESSION_TOKEN_FILE", "/run/session/token");
    let out = s.run();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(s.status()["state"], "succeeded");

    let posts: Vec<Value> = stub
        .recorded()
        .into_iter()
        .filter(|r| {
            r["method"] == "POST" && r["path"].as_str().unwrap_or("").starts_with("/v1/messages")
        })
        .collect();
    assert!(
        !posts.is_empty(),
        "the stub got no POST /v1/messages: {:?}",
        stub.recorded()
    );
    let bearer = format!("Bearer {TOKEN_OF_FILE}");
    let by_authorization = posts.iter().any(|r| r["authorization"] == bearer.as_str());
    let by_api_key = posts.iter().any(|r| r["x_api_key"] == TOKEN_OF_FILE);
    println!(
        "the token arrived in the header {}",
        match (by_authorization, by_api_key) {
            (true, true) => "Authorization (Bearer) and x-api-key",
            (true, false) => "Authorization (Bearer)",
            (false, true) => "x-api-key",
            (false, false) => "none",
        }
    );
    assert!(
        by_authorization || by_api_key,
        "no POST /v1/messages carried the token: {posts:?}"
    );

    // (1) the status file, the container's log and `docker inspect` of the container
    let logs = docker(&["logs", &name]);
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&logs.stdout),
        String::from_utf8_lossy(&logs.stderr)
    );
    let inspect = ok(docker(&["inspect", &name]), "docker inspect");
    for (what, text) in [
        ("status file", s.status_text()),
        ("log", log),
        ("docker inspect", inspect),
    ] {
        assert_eq!(
            text.matches(TOKEN_OF_FILE).count(),
            0,
            "the token is in the {what}:\n{text}"
        );
    }
    // (2) the writable layer: `docker diff` and the files of `docker export`
    let diff = ok(docker(&["diff", &name]), "docker diff");
    println!("docker diff:\n{diff}");
    assert_eq!(
        diff.matches(TOKEN_OF_FILE).count(),
        0,
        "the token is in docker diff"
    );
    let export = dir.join("export.tar");
    ok(
        docker(&["export", "--output", &export.display().to_string(), &name]),
        "docker export",
    );
    assert_eq!(
        grep_count(&export, TOKEN_OF_FILE),
        0,
        "the token is in a file of docker export"
    );
    std::fs::remove_file(&export).unwrap();
    drop(container);
}

/// The image's `Config.User` and the user its process runs as: numeric, not root.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn the_process_runs_as_a_numeric_user_that_is_not_root() {
    let user = ok(
        docker(&["image", "inspect", "--format", "{{.Config.User}}", &image()]),
        "docker image inspect",
    );
    let user = user.trim();
    println!("Config.User {user}");
    assert!(
        !user.is_empty()
            && user
                .split(':')
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
        "numeric user: {user:?}"
    );
    let id = ok(
        docker(&["run", "--rm", "--entrypoint", "id", &image(), "-u"]),
        "docker run id -u",
    );
    println!("id -u: {}", id.trim());
    assert_ne!(id.trim(), "0");
    assert!(id.trim().parse::<u32>().is_ok());
}

/// The image's Claude Code is the Dockerfile's pin, and its help documents the input format of `--print`, which
/// the supervisor uses to pass the brief on standard input.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn the_image_runs_the_pinned_claude_code_whose_print_mode_reads_its_input() {
    let pin = crate::pin::pinned_claude_code();
    let run = |arg: &str| {
        ok(
            docker(&[
                "run",
                "--rm",
                "--read-only",
                "--tmpfs",
                "/session/home",
                "--entrypoint",
                "claude",
                &image(),
                arg,
            ]),
            "docker run claude",
        )
    };
    let version = run("--version");
    println!("claude --version: {}", version.trim());
    assert!(version.starts_with(&format!("{pin} ")), "{version}");
    let help = run("--help");
    assert!(
        help.contains("--input-format <format>") && help.contains("only works with --print"),
        "{help}"
    );
}

/// The writable paths of the README's list `## Writable paths`, each `- `<path>``.
fn writable_paths() -> Vec<String> {
    let readme =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../README.md"))
            .unwrap();
    let section = readme
        .split("\n## Writable paths\n")
        .nth(1)
        .expect("the README has a section `## Writable paths`");
    let section = section.split("\n## ").next().unwrap();
    let paths: Vec<String> = section
        .lines()
        .filter_map(|l| l.strip_prefix("- `"))
        .filter_map(|l| l.split('`').next())
        .map(str::to_owned)
        .collect();
    assert!(!paths.is_empty(), "the list of writable paths is empty");
    paths
}

/// (d) With `--read-only` and only the README's writable paths mounted (tmpfs owned by the image's user, the status directory a bind mount the
/// case reads), the run ends 0 as in (a).
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn d_succeeds_on_a_read_only_root_with_only_the_listed_paths_writable() {
    let stub = Stub::start(None);
    let mut s = Session::new("d", Some(a_brief()), &stub.base_url());
    s.arg("--rm")
        .arg("--read-only")
        .env("ANTHROPIC_AUTH_TOKEN", TOKEN_OF_ENV);
    let user = ok(
        docker(&["image", "inspect", "--format", "{{.Config.User}}", &image()]),
        "docker image inspect",
    );
    let (uid, gid) = user
        .trim()
        .split_once(':')
        .expect("Config.User is <uid>:<gid>");
    let paths = writable_paths();
    println!("writable: {paths:?}");
    assert!(
        paths.iter().any(|p| p == "/session/status"),
        "the status file's directory is listed: {paths:?}"
    );
    for p in paths.iter().filter(|p| *p != "/session/status") {
        s.arg("--tmpfs").arg(format!("{p}:uid={uid},gid={gid}"));
    }
    let out = s.run();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(
        s.status(),
        json!({"state": "succeeded", "exit_code": 0, "final_message": FIXED_COMPLETION, "reason": null})
    );
}

/// Every regular file under `root`, not following links.
fn files_under(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            files_under(&e.path(), out);
        } else if kind.is_file() {
            out.push(e.path());
        }
    }
}

/// (c) `docker image inspect` (env, command, entrypoint, labels, history) and every layer of `docker save` hold no
/// token, no `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY` entry, no `.credentials.json` and no `.claude.json` with
/// an account or a key; the token strings of these checks are in no file of any layer.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn c_the_image_and_every_layer_hold_no_credential() {
    let refused = ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"];
    let inspect: Value = serde_json::from_str(&ok(
        docker(&["image", "inspect", &image()]),
        "docker image inspect",
    ))
    .unwrap();
    let config = &inspect[0]["Config"];
    let env: Vec<&str> = config["Env"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        env.iter().all(|e| !e.starts_with("ANTHROPIC_")),
        "an ANTHROPIC_ variable in Config.Env: {env:?}"
    );
    let history = ok(
        docker(&[
            "history",
            "--no-trunc",
            "--format",
            "{{.CreatedBy}}",
            &image(),
        ]),
        "docker history",
    );
    for (what, text) in [
        ("Config.Env", config["Env"].to_string()),
        ("Config.Cmd", config["Cmd"].to_string()),
        ("Config.Entrypoint", config["Entrypoint"].to_string()),
        ("Config.Labels", config["Labels"].to_string()),
        ("history", history),
    ] {
        for s in refused.iter().chain(TOKENS.iter()) {
            assert!(!text.contains(s), "{what} holds {s}: {text}");
        }
    }

    let dir = scratch("image-c-save");
    let save = dir.join("image.tar");
    ok(
        docker(&["save", "--output", &save.display().to_string(), &image()]),
        "docker save",
    );
    let unpacked = dir.join("save");
    std::fs::create_dir_all(&unpacked).unwrap();
    ok(
        Command::new("tar")
            .arg("-xf")
            .arg(&save)
            .arg("-C")
            .arg(&unpacked)
            .output()
            .unwrap(),
        "tar -x of docker save",
    );
    std::fs::remove_file(&save).unwrap();
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(unpacked.join("manifest.json")).unwrap())
            .unwrap();
    let layers: Vec<&str> = manifest[0]["Layers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!layers.is_empty(), "{manifest}");
    for (i, layer) in layers.iter().enumerate() {
        let names = ok(
            Command::new("tar")
                .arg("-tf")
                .arg(unpacked.join(layer))
                .output()
                .unwrap(),
            "tar -t of a layer",
        );
        for name in names.lines() {
            let base = name.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            assert_ne!(base, ".credentials.json", "layer {layer} holds {name}");
        }
        let into = dir.join("layers").join(i.to_string());
        std::fs::create_dir_all(&into).unwrap();
        ok(
            Command::new("tar")
                .arg("-xf")
                .arg(unpacked.join(layer))
                .arg("-C")
                .arg(&into)
                .arg("--no-same-owner")
                .arg("--exclude=dev/*")
                .output()
                .unwrap(),
            "tar -x of a layer",
        );
        std::fs::remove_file(unpacked.join(layer)).unwrap();
    }
    ok(
        Command::new("chmod")
            .args(["-R", "u+rwX"])
            .arg(&dir)
            .output()
            .unwrap(),
        "chmod",
    );
    println!("{} layers", layers.len());

    let mut files = Vec::new();
    files_under(&dir, &mut files);
    let env_like = |p: &Path| {
        let s = p.to_string_lossy();
        let base = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        s.ends_with("/etc/environment")
            || s.ends_with("/etc/profile")
            || s.contains("/etc/profile.d/")
            || s.ends_with("/etc/bash.bashrc")
            || [".bashrc", ".profile", ".npmrc", ".env", ".credentials.json"]
                .contains(&base.as_str())
            || (s.contains("/.claude/") && base.ends_with(".json"))
    };
    let mut claude_json = 0;
    for f in &files {
        let base = f.file_name().unwrap().to_string_lossy();
        if base == ".claude.json" {
            claude_json += 1;
            let text = std::fs::read_to_string(f).unwrap_or_default();
            for key in [
                "oauthAccount",
                "primaryApiKey",
                "customApiKeyResponses",
                "apiKey",
            ] {
                assert!(!text.contains(key), "{} holds {key}", f.display());
            }
        }
        if env_like(f) {
            let text = std::fs::read_to_string(f).unwrap_or_default();
            for s in refused.iter().chain(["apiKeyHelper"].iter()) {
                assert!(!text.contains(s), "{} holds {s}", f.display());
            }
        }
    }
    println!("{} files, {claude_json} named .claude.json", files.len());

    let patterns = dir.join("tokens.txt");
    std::fs::write(&patterns, TOKENS.join("\n") + "\n").unwrap();
    let out = Command::new("grep")
        .args(["-r", "-l", "-F", "-a", "-f"])
        .arg(&patterns)
        .arg(dir.join("layers"))
        .arg(&unpacked)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "grep found a token or failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_dir_all(dir.join("layers")).unwrap();
}
