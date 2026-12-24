//! Authenticated loopback HTTP JSON server (`127.0.0.1:<port>`) for local agents and scripts.
//!
//! Security model:
//! - Generates a fresh 256-bit random bearer token per launch (`<config_dir>/api.token`).
//! - Rejects any request carrying a browser `Origin` header or unexpected `Host` header.
//! - Caps concurrent handlers, socket read/write timeouts, and request line/header sizes.
//!
//! Endpoints:
//! - `GET  /status`          -> current phase, active model, weekly stats
//! - `GET  /history?limit=N` -> recent dictations (newest first, default 10)
//! - `POST /toggle`          -> starts or stops dictation
//! - `POST /meeting`         -> starts or stops meeting notes
//! - `POST /cancel`          -> cancels active dictation

use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crossbeam_channel::Sender;
use serde_json::json;

use crate::state::{lock, AppCommand, Phase, Shared};

const MAX_CONNS: usize = 16;
const MAX_LINE_BYTES: u64 = 4096;
const MAX_HEADERS: usize = 64;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(2);

pub fn token_path(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("api.token")
}

pub fn read_token(config_path: &Path) -> Result<String> {
    let path = token_path(config_path);
    let raw = std::fs::read_to_string(&path)
        .with_context(|| format!("reading API token {}", path.display()))?;
    let tok = raw.trim().to_string();
    if tok.is_empty() {
        anyhow::bail!("API token in {} is empty", path.display());
    }
    Ok(tok)
}

fn generate_token_hex() -> Result<String> {
    let mut bytes = [0u8; 32];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                h_algorithm: *mut core::ffi::c_void,
                pb_buffer: *mut u8,
                cb_buffer: u32,
                dw_flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        // SAFETY: `bytes` points to 32 writable stack bytes and BCRYPT_USE_SYSTEM_PREFERRED_RNG ignores hAlgorithm.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            anyhow::bail!("BCryptGenRandom failed with NTSTATUS 0x{status:08x}");
        }
    }
    #[cfg(unix)]
    {
        let mut f = std::fs::File::open("/dev/urandom").context("opening /dev/urandom")?;
        f.read_exact(&mut bytes)
            .context("reading random token bytes")?;
    }
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

fn write_token_file(config_path: &Path, token: &str) -> Result<PathBuf> {
    let path = token_path(config_path);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&path)
        .with_context(|| format!("writing API token {}", path.display()))?;
    f.write_all(token.as_bytes())?;
    Ok(path)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn validate_request_headers<'a, I>(headers: I, port: u16, expected_token: &str) -> bool
where
    I: IntoIterator<Item = &'a str>,
{
    let expected_ip = format!("127.0.0.1:{port}");
    let expected_localhost = format!("localhost:{port}");
    let mut host_ok = false;
    let mut auth_ok = false;
    let mut origin_present = false;

    for hdr in headers {
        if let Some((k, v)) = hdr.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("host") {
                host_ok = v == expected_ip || v == expected_localhost;
            } else if k.eq_ignore_ascii_case("origin") {
                origin_present = true;
            } else if k.eq_ignore_ascii_case("authorization") {
                auth_ok = v
                    .strip_prefix("Bearer ")
                    .map(|tok| constant_time_eq(tok.as_bytes(), expected_token.as_bytes()))
                    .unwrap_or(false);
            }
        }
    }
    host_ok && auth_ok && !origin_present
}

fn decode_query_value(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                    if let Ok(val) = u8::from_str_radix(hex, 16) {
                        out.push(val);
                        i += 3;
                        continue;
                    }
                }
                out.push(bytes[i]);
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn spawn(port: u16, shared: Arc<Shared>, app_tx: Sender<AppCommand>) {
    if port == 0 {
        return;
    }
    let token = match generate_token_hex() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("[grim] local server disabled (RNG failed: {e:#})");
            return;
        }
    };
    if let Err(e) = write_token_file(&shared.config_path, &token) {
        eprintln!("[grim] local server disabled (token file error: {e:#})");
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
    println!("[grim] authenticated local HTTP API listening on http://{addr}");
    let active = Arc::new(AtomicUsize::new(0));
    let token = Arc::new(token);
    let _ = thread::Builder::new().name("http-api".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONNS {
                active.fetch_sub(1, Ordering::AcqRel);
                continue;
            }
            let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
            let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
            let sh = shared.clone();
            let tx = app_tx.clone();
            let tok = token.clone();
            let active_guard = active.clone();
            thread::spawn(move || {
                handle_client(stream, port, &tok, &sh, &tx);
                active_guard.fetch_sub(1, Ordering::AcqRel);
            });
        }
    });
}

fn read_bounded_line<R: BufRead>(reader: &mut R, buf: &mut String) -> Result<bool> {
    buf.clear();
    let n = reader.take(MAX_LINE_BYTES).read_line(buf)?;
    if n == 0 {
        return Ok(false);
    }
    if n as u64 >= MAX_LINE_BYTES && !buf.ends_with('\n') {
        anyhow::bail!("HTTP header line too long");
    }
    Ok(true)
}

fn handle_client(
    mut stream: TcpStream,
    port: u16,
    expected_token: &str,
    shared: &Shared,
    app_tx: &Sender<AppCommand>,
) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut req_line = String::new();
    let Ok(true) = read_bounded_line(&mut reader, &mut req_line) else {
        return;
    };

    let mut headers: Vec<String> = Vec::new();
    let mut hdr = String::new();
    for _ in 0..MAX_HEADERS {
        let Ok(true) = read_bounded_line(&mut reader, &mut hdr) else {
            break;
        };
        if hdr.trim().is_empty() {
            break;
        }
        headers.push(hdr.trim_end().to_string());
    }

    if !validate_request_headers(headers.iter().map(String::as_str), port, expected_token) {
        let body = json!({ "error": "forbidden" }).to_string();
        let resp = format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        return;
    }

    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));

    let (status, body) = match (method, path) {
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
                .map(decode_query_value)
                .unwrap_or_default();
            let file = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("file="))
                .map(decode_query_value);
            if let Some(f) = file {
                match crate::notes::read_note(&shared.config_path, &f, None) {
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
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn validates_host_origin_and_bearer_token() {
        let tok = "0123456789abcdef";
        assert!(validate_request_headers(
            ["Host: 127.0.0.1:7865", "Authorization: Bearer 0123456789abcdef"],
            7865,
            tok
        ));
        assert!(validate_request_headers(
            ["Host: localhost:7865", "Authorization: Bearer 0123456789abcdef"],
            7865,
            tok
        ));
        // Browser cross-origin requests must be rejected.
        assert!(!validate_request_headers(
            [
                "Host: 127.0.0.1:7865",
                "Origin: https://evil.example",
                "Authorization: Bearer 0123456789abcdef",
            ],
            7865,
            tok
        ));
        // DNS rebinding Host must be rejected.
        assert!(!validate_request_headers(
            ["Host: evil.example:7865", "Authorization: Bearer 0123456789abcdef"],
            7865,
            tok
        ));
        // Missing/wrong bearer token must be rejected.
        assert!(!validate_request_headers(["Host: 127.0.0.1:7865"], 7865, tok));
        assert!(!validate_request_headers(
            ["Host: 127.0.0.1:7865", "Authorization: Bearer wrong"],
            7865,
            tok
        ));
    }

    #[test]
    fn decode_query_value_decodes_percent_escapes() {
        assert_eq!(decode_query_value("hello+%26world%21"), "hello &world!");
    }
}
