//! Built-in stdio Model Context Protocol (MCP) server (`grim mcp`).
//!
//! Reads Grim's local meeting notes (`notes/*.md`) and dictation history (`history.jsonl`)
//! read-only without needing the tray daemon to be running.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{json, Value};

use crate::{history, notes};

pub fn run_stdio(config_path: &Path) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[grim-mcp] stdin error: {e}");
                break;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {e}") }
                });
                writeln!(out, "{err}")?;
                out.flush()?;
                continue;
            }
        };
        if let Some(resp) = handle_request(&req, config_path) {
            writeln!(out, "{resp}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn history_path(config_path: &Path) -> PathBuf {
    let base = config_path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    base.join("history.jsonl")
}

pub fn handle_request(req: &Value, config_path: &Path) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").unwrap_or(&Value::Null);

    // JSON-RPC notifications have no id and expect no reply.
    let id = id?;

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {
                "tools": {},
                "resources": {}
            },
            "serverInfo": {
                "name": "grim",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "list_meetings",
                    "description": "List saved meeting notes recorded by Grim, newest first.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "limit": { "type": "integer", "description": "Max meetings to return (default 20)" }
                        }
                    }
                },
                {
                    "name": "search_transcripts",
                    "description": "Keyword search across Grim meeting transcripts and notes.",
                    "inputSchema": {
                        "type": "object",
                        "required": ["query"],
                        "properties": {
                            "query": { "type": "string", "description": "Search words or phrase" },
                            "limit": { "type": "integer", "description": "Max hits to return (default 25)" }
                        }
                    }
                },
                {
                    "name": "get_transcript",
                    "description": "Read a meeting transcript Markdown file, optionally filtered to speaker You or Remote.",
                    "inputSchema": {
                        "type": "object",
                        "required": ["filename"],
                        "properties": {
                            "filename": { "type": "string", "description": "Meeting filename, e.g. meeting-2026-12-24-1255.md" },
                            "speaker": { "type": "string", "description": "Optional speaker filter: You or Remote" }
                        }
                    }
                },
                {
                    "name": "search_history",
                    "description": "Search Grim voice dictation history entries stored locally.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "query": { "type": "string", "description": "Optional keyword filter" },
                            "limit": { "type": "integer", "description": "Max entries to return (default 20)" }
                        }
                    }
                }
            ]
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").unwrap_or(&Value::Null);
            call_tool(name, args, config_path)
        }
        "resources/list" => {
            let res: Vec<Value> = notes::list_notes(config_path)
                .into_iter()
                .map(|n| {
                    json!({
                        "uri": format!("grim-meeting://{}", n.filename),
                        "name": n.title,
                        "mimeType": "text/markdown"
                    })
                })
                .collect();
            Ok(json!({ "resources": res }))
        }
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            let file = uri.strip_prefix("grim-meeting://").unwrap_or(uri);
            match notes::read_note(config_path, file, None) {
                Ok(text) => Ok(json!({
                    "contents": [{
                        "uri": uri,
                        "mimeType": "text/markdown",
                        "text": text
                    }]
                })),
                Err(e) => Err((-32602, format!("{e:#}"))),
            }
        }
        other => Err((-32601, format!("method not found: {other}"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, msg)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": msg }
        }),
    })
}

fn call_tool(name: &str, args: &Value, config_path: &Path) -> std::result::Result<Value, (i32, String)> {
    match name {
        "list_meetings" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 100) as usize;
            let list: Vec<_> = notes::list_notes(config_path).into_iter().take(limit).collect();
            let text = serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".into());
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        "search_transcripts" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(25)
                .clamp(1, 100) as usize;
            let hits = notes::search_notes(config_path, query, limit);
            let text = serde_json::to_string_pretty(&hits).unwrap_or_else(|_| "[]".into());
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        "get_transcript" => {
            let filename = args.get("filename").and_then(Value::as_str).unwrap_or("");
            let speaker = args.get("speaker").and_then(Value::as_str);
            match notes::read_note(config_path, filename, speaker) {
                Ok(text) => Ok(json!({ "content": [{ "type": "text", "text": text }] })),
                Err(e) => Err((-32602, format!("{e:#}"))),
            }
        }
        "search_history" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 100) as usize;
            let mut entries = history::load(&history_path(config_path));
            entries.reverse();
            let matched: Vec<_> = entries
                .into_iter()
                .filter(|e| {
                    query.is_empty()
                        || e.text.to_ascii_lowercase().contains(&query)
                        || e.app.to_ascii_lowercase().contains(&query)
                })
                .take(limit)
                .collect();
            let text = serde_json::to_string_pretty(&matched).unwrap_or_else(|_| "[]".into());
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        }
        _ => Err((-32602, format!("unknown tool '{name}'"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_tools_list() {
        let cfg = std::env::temp_dir().join("grim-mcp-dummy.toml");
        let init = handle_request(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            &cfg,
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "grim");

        let tools = handle_request(
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
            &cfg,
        )
        .unwrap();
        let arr = tools["result"]["tools"].as_array().unwrap();
        assert!(arr.iter().any(|t| t["name"] == "list_meetings"));
        assert!(arr.iter().any(|t| t["name"] == "search_transcripts"));
    }
}
