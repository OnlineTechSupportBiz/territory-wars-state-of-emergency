// Copyright 2026 Online Tech Support LLC
// Tiny local HTTP control API. It is intentionally dependency-free: the TikTok bridge,
// demo controls and external chat adapters POST normalized actions here, and the UI thread
// drains them through an mpsc channel. Binds to 127.0.0.1 only.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum Inbound {
    Action(Value),
    Skip,
}

pub struct ApiShared {
    pub tx: Sender<Inbound>,
    pub state_json: Arc<Mutex<String>>,
    pub config_json: Arc<Mutex<String>>,
}

fn manual_user(name: &str) -> Value {
    let clean: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().chars().take(24).collect();
    let clean = if clean.is_empty() { "Demo Viewer".to_string() } else { clean };
    let slug_raw: String = clean.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mut slug = String::new();
    for c in slug_raw.chars() {
        if c == '-' { if !slug.ends_with('-') && !slug.is_empty() { slug.push('-'); } } else { slug.push(c); }
    }
    let slug = slug.trim_matches('-').to_string();
    let slug = if slug.is_empty() { "viewer".to_string() } else { slug };
    json!({"id": format!("manual-{slug}"), "name": clean, "avatar": Value::Null})
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) {
    let reason = match status { 200 => "OK", 400 => "Bad Request", 404 => "Not Found", 405 => "Method Not Allowed", 413 => "Payload Too Large", _ => "Error" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 { return None; }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_headers_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 { return None; }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.split('?').next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    if content_length > 32768 { return Some((method, path, vec![0; content_length])); }
    let body_start = header_end + 4;
    let mut body = buf[body_start..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 { break; }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);
    Some((method, path, body))
}

fn find_headers_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn handle_conn(mut stream: TcpStream, shared: Arc<ApiShared>) {
    let Some((method, path, body)) = read_request(&mut stream) else { return; };
    if method == "OPTIONS" {
        return respond(&mut stream, 200, "{}");
    }
    if method == "GET" {
        match path.as_str() {
            "/api/state" => {
                let s = shared.state_json.lock().map(|x| x.clone()).unwrap_or_else(|_| "{}".to_string());
                return respond(&mut stream, 200, &s);
            }
            "/api/config" => {
                let s = shared.config_json.lock().map(|x| x.clone()).unwrap_or_else(|_| "{}".to_string());
                return respond(&mut stream, 200, &s);
            }
            "/health" => return respond(&mut stream, 200, r#"{"ok":true}"#),
            _ => return respond(&mut stream, 404, r#"{"ok":false,"error":"Not found"}"#),
        }
    }
    if method != "POST" {
        return respond(&mut stream, 405, r#"{"ok":false,"error":"Method not allowed"}"#);
    }
    if body.len() > 32768 {
        return respond(&mut stream, 413, r#"{"ok":false,"error":"Request body too large"}"#);
    }
    let parsed: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice::<Value>(&body) {
            Ok(v) if v.is_object() => v,
            _ => return respond(&mut stream, 400, r#"{"ok":false,"error":"Invalid JSON body"}"#),
        }
    };

    let result: Value = match path.as_str() {
        "/api/action" => {
            let _ = shared.tx.send(Inbound::Action(parsed));
            json!({"ok": true, "result": null})
        }
        "/api/demo/join" => {
            let state = parsed.get("state").map(|v| match v { Value::String(s) => s.clone(), other => other.to_string() }).unwrap_or_default();
            let state = state.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').collect::<String>().trim().chars().take(40).collect::<String>();
            if state.is_empty() {
                return respond(&mut stream, 400, r#"{"ok":false,"error":"state is required"}"#);
            }
            let user = manual_user(parsed.get("name").and_then(Value::as_str).unwrap_or("Demo Viewer"));
            let _ = shared.tx.send(Inbound::Action(json!({"type": "chat", "user": user, "text": state})));
            json!({"ok": true, "result": null})
        }
        "/api/demo/like" => {
            let count = parsed.get("count").and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64))).unwrap_or(1).clamp(1, 10_000);
            let user = manual_user(parsed.get("name").and_then(Value::as_str).unwrap_or("Demo Viewer"));
            let _ = shared.tx.send(Inbound::Action(json!({"type": "like", "user": user, "count": count})));
            json!({"ok": true})
        }
        "/api/demo/gift" => {
            let coins = parsed.get("coins").and_then(|v| v.as_f64().or_else(|| v.as_u64().map(|u| u as f64))).unwrap_or(0.0).max(0.0);
            let gift_name = parsed.get("giftName").and_then(Value::as_str).unwrap_or("Gift").chars().take(40).collect::<String>();
            let user = manual_user(parsed.get("name").and_then(Value::as_str).unwrap_or("Demo Viewer"));
            let _ = shared.tx.send(Inbound::Action(json!({"type": "gift", "user": user, "coins": coins, "giftName": gift_name})));
            json!({"ok": true, "result": null})
        }
        "/api/demo/skip" => {
            let _ = shared.tx.send(Inbound::Skip);
            json!({"ok": true})
        }
        _ => {
            return respond(&mut stream, 404, r#"{"ok":false,"error":"Unknown API route"}"#);
        }
    };
    respond(&mut stream, 200, &result.to_string());
}

/// Bind and start the API thread. 127.0.0.1 only, so it is never exposed by default.
pub fn spawn(port: u16, shared: Arc<ApiShared>) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let actual = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    thread::Builder::new().name("cc-api".into()).spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue; };
            let shared = shared.clone();
            let _ = thread::Builder::new().name("cc-api-conn".into()).spawn(move || handle_conn(stream, shared));
        }
    })?;
    Ok(actual)
}
