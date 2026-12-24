//! Optional loopback HTTP JSON server (`127.0.0.1:<port>`) for local agents and scripts.
//!
//! Endpoints:
//! - `GET  /status`          -> current phase, active model, weekly stats
//! - `GET  /history?limit=N` -> recent dictations (newest first, default 10)
//! - `POST /toggle`          -> starts or stops dictation
//! - `POST /meeting`         -> starts or stops meeting notes
//! - `POST /cancel`          -> cancels active dictation

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use crossbeam_channel::Sender;
use serde_json::json;

use crate::state::{lock, AppCommand, Phase, Shared};

pub fn spawn(port: u16, shared: Arc<Shared>, app_tx: Sender<AppCommand>) {
    if port == 0 {
        return;
    }
    let addr = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[grim] local server failed on {addr}: {e}");
            return;
        }
    };
    println!("[grim] local HTTP API listening on http://{addr}");
    let _ = thread::Builder::new().name("http-api".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let sh = shared.clone();
            let tx = app_tx.clone();
            thread::spawn(move || handle_client(stream, &sh, &tx));
        }
    });
}

fn handle_client(mut stream: TcpStream, shared: &Shared, app_tx: &Sender<AppCommand>) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
        return;
    }
    // Drain headers up to empty line.
    let mut hdr = String::new();
    loop {
        hdr.clear();
        if reader.read_line(&mut hdr).is_err() || hdr.trim().is_empty() {
            break;
        }
    }

    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));

    let (status, body) = match (method, path) {
        ("OPTIONS", _) => ("204 No Content", String::new()),
        ("GET", "/status") => {
            let phase_str = match &*lock(&shared.phase) {
                Phase::Idle => "idle",
                Phase::Recording { .. } => "recording",
                Phase::Meeting { .. } => "meeting",
                Phase::Transcribing { .. } => "transcribing",
            };
            let partial = lock(&shared.partial_text).clone();
            let model = shared
                .current_model()
                .map(|m| m.display)
                .unwrap_or_default();
            let stats = lock(&shared.history).stats.clone();
            let payload = json!({
                "phase": phase_str,
                "model": model,
                "partial": partial,
                "words_week": stats.words_week,
                "saved_secs_week": stats.saved_secs_week,
                "tray_status": shared.tray_status.load(Ordering::Acquire),
            });
            ("200 OK", payload.to_string())
        }
        ("GET", "/history") => {
            let limit = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("limit="))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(10)
                .clamp(1, 100);
            let hist = lock(&shared.history);
            let slice: Vec<_> = hist.entries.iter().take(limit).collect();
            ("200 OK", serde_json::to_string(&slice).unwrap_or_else(|_| "[]".into()))
        }
        ("GET", "/notes") => {
            let q = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("q="))
                .map(|v| v.replace('+', " "))
                .unwrap_or_default();
            let file = query.split('&').find_map(|kv| kv.strip_prefix("file="));
            if let Some(f) = file {
                match crate::notes::read_note(&shared.config_path, f, None) {
                    Ok(content) => ("200 OK", json!({ "filename": f, "content": content }).to_string()),
                    Err(e) => ("404 Not Found", json!({ "error": format!("{e:#}") }).to_string()),
                }
            } else if !q.trim().is_empty() {
                let hits = crate::notes::search_notes(&shared.config_path, &q, 30);
                ("200 OK", serde_json::to_string(&hits).unwrap_or_else(|_| "[]".into()))
            } else {
                let list = crate::notes::list_notes(&shared.config_path);
                ("200 OK", serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()))
            }
        }
        ("POST", "/toggle") => {
            let _ = app_tx.send(AppCommand::Toggle);
            ("200 OK", json!({ "ok": true, "action": "toggle" }).to_string())
        }
        ("POST", "/meeting") => {
            let _ = app_tx.send(AppCommand::ToggleMeeting);
            ("200 OK", json!({ "ok": true, "action": "meeting" }).to_string())
        }
        ("POST", "/cancel") => {
            let _ = app_tx.send(AppCommand::Cancel);
            ("200 OK", json!({ "ok": true, "action": "cancel" }).to_string())
        }
        _ => ("404 Not Found", json!({ "error": "not found" }).to_string()),
    };

    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

#[cfg(test)]
mod tests {
    #[test]
    fn query_limit_clamps() {
        let q = "foo=1&limit=25";
        let limit = q
            .split('&')
            .find_map(|kv| kv.strip_prefix("limit="))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(10)
            .clamp(1, 100);
        assert_eq!(limit, 25);
    }
}
