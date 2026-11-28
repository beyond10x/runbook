//! The one integration-test binary of the crate. `supervisor`, `stub` and `pin` are the fast tests of `task check`;
//! `image` holds the `#[ignore]`d checks of the image that `task test:session-image` runs.

mod adversary;
mod adversary_image;
mod image;
mod pin;
mod stub;
mod supervisor;

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// The completion `session-stub-model` answers every Messages call with.
pub const FIXED_COMPLETION: &str = "the fixed completion of session-stub-model";

/// A fresh directory of the case `name` under the target directory of the tests.
pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("session")
        .join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap_or_else(|e| panic!("remove {}: {e}", dir.display()));
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `session-stub-model` on a loopback port of its own; killed when dropped.
pub struct Stub {
    child: Child,
    pub port: u16,
    pub record: Option<PathBuf>,
}

impl Stub {
    pub fn start(record: Option<PathBuf>) -> Stub {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_session-stub-model"));
        cmd.args(["--port", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(r) = &record {
            cmd.arg("--record").arg(r);
        }
        let mut child = cmd.spawn().expect("start session-stub-model");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port = line
            .trim()
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| {
                panic!("session-stub-model printed no `listening <host>:<port>` line: {line:?}")
            });
        Stub {
            child,
            port,
            record,
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The requests the stub recorded, one JSON object each.
    pub fn recorded(&self) -> Vec<serde_json::Value> {
        let path = self
            .record
            .as_ref()
            .expect("the stub was started with --record");
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("record line {l:?}: {e}")))
            .collect()
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A loopback port nothing listens on: one the kernel gave a listener that is closed again, checked to refuse.
pub fn refusing_port() -> u16 {
    for _ in 0..20 {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            return port;
        }
    }
    panic!("found no loopback port that refuses connections");
}
