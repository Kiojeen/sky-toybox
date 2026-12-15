//! The Model Context Protocol over standard input and output: one JSON-RPC message a line.

use super::{Director, guide, tools};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

/// Versions of the protocol this server can speak, newest first. They differ in nothing it uses.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// A longer message is not read: films are small, and a runaway client should not fill the memory.
const LONGEST: usize = 8 << 20;

/// What a tool gives back.
#[derive(Default)]
pub struct Reply {
    pub text: String,
    /// JPEG files.
    pub pictures: Vec<Vec<u8>>,
}

impl From<String> for Reply {
    fn from(text: String) -> Self {
        Self { text, pictures: Vec::new() }
    }
}

/// Answers until the client closes the input.
pub fn run(director: &mut Director) {
    let (tx, rx) = channel();
    // Reading blocks, and a film is written between two requests, so it has a thread of its own.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().split(b'\n') {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut out = std::io::stdout().lock();
    loop {
        let wait = if director.is_writing() { Duration::ZERO } else { Duration::from_secs(60) };
        match rx.recv_timeout(wait) {
            Ok(line) => {
                if let Some(answer) = handle(director, &line)
                    && writeln!(out, "{answer}").and_then(|()| out.flush()).is_err()
                {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => director.write_on(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    director.close();
}

pub(super) fn handle(director: &mut Director, line: &[u8]) -> Option<Value> {
    let fail = |id: Value, code: i32, why: &str| Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": why}}));
    if line.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    if line.len() > LONGEST {
        return fail(Value::Null, -32600, "the message is too long");
    }
    let Ok(m) = serde_json::from_slice::<Value>(line) else { return fail(Value::Null, -32700, "that is not JSON") };
    let Some(method) = m["method"].as_str() else {
        // Answers to requests; this server sends none.
        return if m.is_object() && (m.get("result").is_some() || m.get("error").is_some()) { None } else { fail(m["id"].clone(), -32600, "no method") };
    };
    // Notifications want no answer.
    let id = m.get("id").cloned()?;
    let p = &m["params"];
    let result = match method {
        "initialize" => {
            let asked = p["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "sky-toybox", "title": "Sky Toybox", "version": env!("CARGO_PKG_VERSION")},
                "instructions": guide::SHORT,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools::list()}),
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or_default();
            if !tools::is_known(name) {
                return fail(id, -32602, &format!("there is no tool called {name}"));
            }
            let args = if p["arguments"].is_null() { json!({}) } else { p["arguments"].clone() };
            match director.call(name, args) {
                Ok(r) => {
                    let mut content = vec![json!({"type": "text", "text": r.text})];
                    content.extend(r.pictures.iter().map(|j| {
                        use base64::Engine;
                        json!({"type": "image", "mimeType": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(j)})
                    }));
                    json!({"content": content})
                }
                // Told to the model, which can mend its request; a protocol error would not be.
                Err(e) => json!({"content": [{"type": "text", "text": format!("{e:#}")}], "isError": true}),
            }
        }
        _ => return fail(id, -32601, &format!("{method} is not supported")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}
