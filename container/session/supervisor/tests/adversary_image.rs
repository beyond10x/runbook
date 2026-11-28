//! An `#[ignore]`d check of the image from the adversary pass, run by `task test:session-image` (its filter
//! `test(image::)` holds this module): `docker stop` of a running session, the way a cluster stops a pod.

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::{refusing_port, scratch};

fn docker(args: &[&str]) -> Output {
    Command::new("docker")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run docker")
}

struct Container(String);

impl Drop for Container {
    fn drop(&mut self) {
        let _ = docker(&["rm", "--force", &self.0]);
    }
}

fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// The model is a listener that never accepts, so the harness waits on its first request; `docker stop -t 5` sends
/// SIGTERM to the supervisor (PID 1) and SIGKILL 5 s later. The status file must say the session was stopped.
#[test]
#[ignore = "needs docker and the image of `task test:session-image`"]
fn docker_stop_of_a_running_session_leaves_a_status_file_naming_the_signal() {
    let image = std::env::var("SESSION_IMAGE").expect("SESSION_IMAGE names the image under test");
    let dir = scratch("image-adv-stop");
    for d in ["brief", "status"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    chmod(&dir.join("status"), 0o777);
    std::fs::write(
        dir.join("brief/brief.md"),
        "Answer with one short sentence.\n",
    )
    .unwrap();
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", silent.local_addr().unwrap());
    let proxy = format!("http://127.0.0.1:{}", refusing_port());
    let name = format!("session-image-adv-stop-{}", std::process::id());
    let _ = docker(&["rm", "--force", &name]);
    let container = Container(name.clone());
    let brief_mount = format!(
        "type=bind,source={},target=/session/brief,readonly",
        dir.join("brief").display()
    );
    let status_mount = format!(
        "type=bind,source={},target=/session/status",
        dir.join("status").display()
    );
    let envs = [
        format!("ANTHROPIC_BASE_URL={base_url}"),
        "ANTHROPIC_AUTH_TOKEN=tok-image-adv-stop-3c7e".to_owned(),
        format!("HTTPS_PROXY={proxy}"),
        format!("HTTP_PROXY={proxy}"),
        "NO_PROXY=127.0.0.1,localhost".to_owned(),
        "SESSION_BRIEF_FILE=/session/brief/brief.md".to_owned(),
    ];
    let mut args: Vec<&str> = vec![
        "run",
        "--detach",
        "--name",
        &name,
        "--network",
        "host",
        "--mount",
        &brief_mount,
        "--mount",
        &status_mount,
    ];
    for e in &envs {
        args.extend(["--env", e.as_str()]);
    }
    args.push(&image);
    let out = docker(&args);
    assert!(
        out.status.success(),
        "docker run: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let top = docker(&["top", &name]);
        let rows = String::from_utf8_lossy(&top.stdout).lines().count();
        if rows >= 3 {
            println!("docker top:\n{}", String::from_utf8_lossy(&top.stdout));
            break;
        }
        assert!(
            Instant::now() < until,
            "the harness did not start within 30 s: {}{}",
            String::from_utf8_lossy(&top.stdout),
            String::from_utf8_lossy(&docker(&["logs", &name]).stderr)
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    let began = Instant::now();
    let stop = docker(&["stop", "--time", "5", &name]);
    let took = began.elapsed();
    assert!(
        stop.status.success(),
        "docker stop: {}",
        String::from_utf8_lossy(&stop.stderr)
    );
    let code = String::from_utf8_lossy(
        &docker(&["inspect", "--format", "{{.State.ExitCode}}", &name]).stdout,
    )
    .trim()
    .to_owned();
    let logs = docker(&["logs", &name]);
    println!(
        "docker stop took {:.1} s, exit code {code}\nlog: {}",
        took.as_secs_f64(),
        String::from_utf8_lossy(&logs.stderr)
    );
    let status = std::fs::read_to_string(dir.join("status/status.json")).unwrap_or_else(|_| {
        panic!(
            "docker stop left no status file: stop took {:.1} s, container exit code {code} (137 is SIGKILL after the grace period)",
            took.as_secs_f64()
        )
    });
    let status: serde_json::Value = serde_json::from_str(&status).unwrap();
    assert_eq!(status["state"], "failed", "{status}");
    let reason = status["reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("SIGTERM") || reason.contains("signal 15"),
        "{status}"
    );
    assert_ne!(
        code, "137",
        "the supervisor was killed after the grace period"
    );
    drop(container);
    drop(silent);
}
