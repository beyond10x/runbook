//! `session-stub-model`: the Messages API stand-in of the image checks.

use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::{json, Value};

use crate::{Stub, FIXED_COMPLETION};

/// One HTTP/1.1 request to the stub: the status line and the body of its answer.
fn call(
    stub: &Stub,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", stub.port)).unwrap();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes()).unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    (
        head.lines().next().unwrap_or("").to_owned(),
        body.to_owned(),
    )
}

#[test]
fn the_stub_answers_models_and_messages_plain_and_streamed_with_its_fixed_completion() {
    let stub = Stub::start(None);
    let (line, body) = call(&stub, "GET", "/v1/models", &[], "");
    assert!(line.contains(" 200 "), "{line}");
    let models: Value = serde_json::from_str(&body).unwrap();
    assert!(
        models["data"].as_array().is_some_and(|d| !d.is_empty()),
        "{models}"
    );

    let ask = json!({"model": "a-model", "max_tokens": 16, "messages": [{"role": "user", "content": "hi"}]});
    let (line, body) = call(
        &stub,
        "POST",
        "/v1/messages?beta=true",
        &[("Content-Type", "application/json")],
        &ask.to_string(),
    );
    assert!(line.contains(" 200 "), "{line}");
    let message: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(message["type"], "message");
    assert_eq!(message["model"], "a-model");
    assert_eq!(
        message["content"],
        json!([{"type": "text", "text": FIXED_COMPLETION}])
    );
    assert_eq!(message["stop_reason"], "end_turn");

    let mut streamed = ask.clone();
    streamed["stream"] = json!(true);
    let (line, body) = call(
        &stub,
        "POST",
        "/v1/messages",
        &[("Content-Type", "application/json")],
        &streamed.to_string(),
    );
    assert!(line.contains(" 200 "), "{line}");
    let events: Vec<&str> = body
        .lines()
        .filter_map(|l| l.strip_prefix("event: "))
        .collect();
    assert_eq!(
        events,
        [
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop"
        ]
    );
    assert!(
        body.contains(&json!(FIXED_COMPLETION).to_string()),
        "{body}"
    );
}

#[test]
fn with_record_the_stub_appends_method_path_and_the_two_credential_headers_of_each_request() {
    let dir = crate::scratch("stub-record");
    let stub = Stub::start(Some(dir.join("record.jsonl")));
    call(&stub, "GET", "/v1/models", &[], "");
    call(
        &stub,
        "POST",
        "/v1/messages",
        &[("Authorization", "Bearer tok-a"), ("x-api-key", "tok-b")],
        "{}",
    );
    let got = stub.recorded();
    assert_eq!(
        got,
        [
            json!({"method": "GET", "path": "/v1/models", "authorization": null, "x_api_key": null}),
            json!({"method": "POST", "path": "/v1/messages", "authorization": "Bearer tok-a", "x_api_key": "tok-b"}),
        ]
    );
}
