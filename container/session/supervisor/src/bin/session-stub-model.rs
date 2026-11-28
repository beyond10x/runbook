//! `session-stub-model`: a stand-in of the Messages API for the checks of the session image. It listens on
//! `127.0.0.1:<port>` (`--port`, 0 for one the kernel picks), prints `listening 127.0.0.1:<port>`, and answers
//! `GET /v1/models` and `POST /v1/messages` (streamed and not) with one fixed completion. It holds no token. With
//! `--record <file>` it appends one JSON line per request: the method, the path and the values of the
//! `Authorization` and `x-api-key` headers.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

const FIXED_COMPLETION: &str = "the fixed completion of session-stub-model";

fn main() {
    let mut port = 0u16;
    let mut record = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => {
                port = args
                    .next()
                    .and_then(|p| p.parse().ok())
                    .unwrap_or_else(|| usage("--port takes a port number"))
            }
            "--record" => {
                record = Some(
                    args.next()
                        .unwrap_or_else(|| usage("--record takes a file")),
                )
            }
            other => usage(&format!("unknown argument {other}")),
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|e| {
        eprintln!("session-stub-model: cannot listen on 127.0.0.1:{port}: {e}");
        std::process::exit(1)
    });
    println!("listening {}", listener.local_addr().unwrap());
    let _ = std::io::stdout().flush();
    let record = record.map(|path| {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap_or_else(|e| {
                eprintln!("session-stub-model: cannot open the record file {path}: {e}");
                std::process::exit(1)
            });
        Arc::new(Mutex::new(file))
    });
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let record = record.clone();
        std::thread::spawn(move || serve(stream, record.as_deref()));
    }
}

fn usage(why: &str) -> ! {
    eprintln!(
        "session-stub-model: {why}\nusage: session-stub-model [--port <port>] [--record <file>]"
    );
    std::process::exit(2)
}

/// The value of the header `name` in `head`, matched without case.
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn serve(mut stream: TcpStream, record: Option<&Mutex<std::fs::File>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        if raw.len() > 64 * 1024 {
            return;
        }
        match stream.read(&mut byte) {
            Ok(1) => raw.push(byte[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let length = header(&head, "content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if stream.read_exact(&mut body).is_err() {
        return;
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let line = head.lines().next().unwrap_or("");
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if let Some(file) = record {
        let entry = json!({"method": method, "path": path, "authorization": header(&head, "authorization"), "x_api_key": header(&head, "x-api-key")});
        let mut file = file.lock().unwrap();
        let _ = writeln!(file, "{entry}");
        let _ = file.flush();
    }
    let route = path.split('?').next().unwrap_or("");
    let (status, kind, payload) = match (method, route) {
        ("GET", "/v1/models") => ("200 OK", "application/json", json!({"object": "list", "data": [{"type": "model", "id": "stub-model", "display_name": "stub model"}], "has_more": false}).to_string()),
        ("POST", "/v1/messages/count_tokens") => ("200 OK", "application/json", json!({"input_tokens": 11}).to_string()),
        ("POST", "/v1/messages") if body["stream"] == json!(true) => ("200 OK", "text/event-stream", events(&body)),
        ("POST", "/v1/messages") => ("200 OK", "application/json", message(&body, &[json!({"type": "text", "text": FIXED_COMPLETION})], json!("end_turn")).to_string()),
        _ => ("404 Not Found", "application/json", json!({"type": "error", "error": {"type": "not_found_error", "message": "the stub model answers /v1/models and /v1/messages"}}).to_string()),
    };
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
}

fn message(body: &Value, content: &[Value], stop: Value) -> Value {
    json!({"id": "msg_stub", "type": "message", "role": "assistant", "model": body["model"], "content": content, "stop_reason": stop, "stop_sequence": null, "usage": {"input_tokens": 11, "output_tokens": 5}})
}

/// The fixed completion as the events of a Messages stream.
fn events(body: &Value) -> String {
    let out = [
        (
            "message_start",
            json!({"type": "message_start", "message": message(body, &[], Value::Null)}),
        ),
        (
            "content_block_start",
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        ),
        (
            "content_block_delta",
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": FIXED_COMPLETION}}),
        ),
        (
            "content_block_stop",
            json!({"type": "content_block_stop", "index": 0}),
        ),
        (
            "message_delta",
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": null}, "usage": {"output_tokens": 5}}),
        ),
        ("message_stop", json!({"type": "message_stop"})),
    ];
    out.iter()
        .map(|(name, data)| format!("event: {name}\ndata: {data}\n\n"))
        .collect()
}
