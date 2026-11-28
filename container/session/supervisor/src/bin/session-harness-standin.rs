//! A stand-in of `claude` for the fast tests of the supervisor: the tests put it first on `PATH` as `claude`. It is
//! no part of the image.
//!
//! It reads its standard input to the end and, when `STANDIN_RECORD` names a file, appends one JSON line to it: its
//! arguments, the input, its working directory and the variables the supervisor sets. Then it prints the result
//! `{"type": "result", "result": <STANDIN_RESULT>}` when `STANDIN_RESULT` is set (`STANDIN_PLAIN` prints a line that
//! is no JSON instead), aborts itself when `STANDIN_ABORT` is set, and exits with `STANDIN_EXIT` (0 when unset).

use std::io::{Read, Write};

const SEEN: [&str; 8] = [
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CONFIG_DIR",
    "HOME",
    "TMPDIR",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "DISABLE_AUTOUPDATER",
    "SESSION_TOKEN_FILE",
];

fn main() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    if let Some(path) = std::env::var_os("STANDIN_RECORD") {
        let env: serde_json::Map<String, serde_json::Value> = SEEN
            .iter()
            .filter_map(|k| {
                std::env::var(k)
                    .ok()
                    .map(|v| ((*k).to_owned(), serde_json::Value::String(v)))
            })
            .collect();
        let line = serde_json::json!({
            "args": std::env::args().skip(1).collect::<Vec<_>>(),
            "stdin": input,
            "cwd": std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default(),
            "env": env,
        });
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open STANDIN_RECORD");
        writeln!(file, "{line}").expect("write STANDIN_RECORD");
    }
    if std::env::var_os("STANDIN_PLAIN").is_some() {
        println!("a line that is no JSON");
    } else if let Ok(result) = std::env::var("STANDIN_RESULT") {
        println!(
            "{}",
            serde_json::json!({"type": "result", "subtype": "success", "is_error": false, "result": result})
        );
    }
    if std::env::var_os("STANDIN_ABORT").is_some() {
        std::process::abort();
    }
    let code = std::env::var("STANDIN_EXIT")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    std::process::exit(code);
}
