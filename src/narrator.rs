// Copyright 2026 Online Tech Support LLC
// Human-voice narrator: turns short event blurbs into speech with KIE's Seed Audio 1.5 model
// and plays each clip through the same mixer as the procedural sound effects.
use rodio::buffer::SamplesBuffer;
use rodio::mixer::Mixer;
use rodio::source::UniformSourceIterator;
use rodio::{Decoder, Source};
use serde_json::{json, Value};
use std::fs;
use std::io::{Cursor, Read};
use std::num::NonZero;
use std::path::PathBuf;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const API_BASE: &str = "https://api.kie.ai/api/v1";
const UPLOAD_URL: &str = "https://kieai.redpandaai.co/api/file-base64-upload";
const MODEL: &str = "bytedance/seed-audio-1-5-text-to-audio";
const REFERENCE_VOICE: &[u8] = include_bytes!("../assets/narrator_voice.mp3");
const MAX_SECONDS: f32 = 6.0;
const SAMPLE_RATE: u32 = 48_000;

pub struct Narrator {
    tx: Option<mpsc::Sender<String>>,
    debug: bool,
    recent: Vec<(String, i64)>,
    last_any_ms: i64,
    min_gap_ms: i64,
}

impl Narrator {
    pub fn new(enabled: bool, mixer: Mixer, volume: f32, speaking: Arc<AtomicBool>) -> Self {
        let debug = env_flag("TW_NARRATOR_DEBUG");
        let env_off = std::env::var("TW_NARRATOR").map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off")).unwrap_or(false);
        let key = find_key();
        let mut tx = None;
        if enabled && !env_off {
            let gain = std::env::var("TW_NARRATOR_VOLUME").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.2, 3.0);
            let (send, rx) = mpsc::channel::<String>();
            let spawned = thread::Builder::new().name("narrator".into()).spawn(move || worker(rx, mixer, volume * gain, speaking, key.unwrap_or_default(), debug));
            match spawned {
                Ok(_) => tx = Some(send),
                Err(e) => { if debug { eprintln!("narrator thread failed: {e}"); } }
            }
        } else if debug {
            if env_off { eprintln!("narrator off: TW_NARRATOR={:?}", std::env::var("TW_NARRATOR").unwrap_or_default()); }
            else if !enabled { eprintln!("narrator off: audio disabled"); }
        }
        let min_gap_ms = std::env::var("TW_NARRATOR_MIN_GAP_MS").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or(2000).max(0);
        Self { tx, debug, recent: Vec::new(), last_any_ms: 0, min_gap_ms }
    }

    /// Queue a short event blurb. Calls are throttled and repeated lines are skipped for a while.
    pub fn say(&mut self, text: &str, now: i64) {
        let Some(tx) = &self.tx else { return; };
        let clean = clean_line(text);
        if clean.is_empty() { return; }
        if now.saturating_sub(self.last_any_ms) < self.min_gap_ms { return; }
        self.recent.retain(|(_, at)| now.saturating_sub(*at) < 22_000);
        if self.recent.iter().any(|(t, _)| t == &clean) { return; }
        if tx.send(clean.clone()).is_ok() {
            if self.debug { eprintln!("narrator queued: {clean}"); }
            self.last_any_ms = now;
            self.recent.push((clean, now));
            if self.recent.len() > 12 { self.recent.remove(0); }
        }
    }
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "false" | "off")).unwrap_or(false)
}

fn find_key() -> Option<String> {
    if let Ok(k) = std::env::var("KIE_API_KEY") {
        let k = k.trim().trim_matches('"').to_string();
        if !k.is_empty() { return Some(k); }
    }
    let project_env = PathBuf::from(".env");
    let home_env = std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".hermes").join(".env"));
    for path in std::iter::once(project_env).chain(home_env) {
        let Ok(contents) = fs::read_to_string(path) else { continue; };
        for line in contents.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("KIE_API_KEY=") else { continue; };
            let key = rest.trim().trim_matches('"').trim_matches('\'');
            if !key.is_empty() { return Some(key.to_string()); }
        }
    }
    None
}

fn clean_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let joined = joined.replace('"', "'").replace(['\n', '\r'], " ");
    if joined.chars().count() <= 110 { return joined; }
    let mut out = String::new();
    for word in joined.split_whitespace() {
        if out.chars().count() + word.chars().count() + 1 > 110 { break; }
        if !out.is_empty() { out.push(' '); }
        out.push_str(word);
    }
    out
}

fn worker(rx: Receiver<String>, mixer: Mixer, volume: f32, speaking: Arc<AtomicBool>, key: String, debug: bool) {
    if debug { eprintln!("narrator ready (baked library; KIE fallback: {}; volume {volume:.2})", if key.is_empty() { "no key" } else { "on" }); }
    let (gen_tx, gen_rx) = mpsc::channel::<(String, Result<Vec<u8>, String>)>();
    let reference = Arc::new(Mutex::new((false, Option::<String>::None)));
    let mut pending: HashSet<String> = HashSet::new();
    loop {
        // A freshly generated clip takes the next slot as soon as it arrives.
        if let Ok((text, result)) = gen_rx.try_recv() {
            pending.remove(&text);
            match result {
                Ok(bytes) => {
                    save_cached(&text, &bytes);
                    if let Some(samples) = decode_clip(&bytes) { play_samples(&mixer, volume, &speaking, &text, samples, debug); }
                }
                Err(e) => { if debug { eprintln!("narrator failed: {e} ({text})"); } }
            }
            continue;
        }
        // Pre-rendered and cached lines are ready immediately; keep only the newest queued line.
        let text = match rx.try_recv() {
            Ok(mut text) => { while let Ok(newer) = rx.try_recv() { text = newer; } text }
            Err(TryRecvError::Empty) => match rx.recv_timeout(Duration::from_millis(35)) {
                Ok(text) => text,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            Err(TryRecvError::Disconnected) => break,
        };
        if let Some(baked) = crate::narrator_clips::baked(&text) {
            if debug { eprintln!("narrator baked: {text}"); }
            if let Some(samples) = decode_clip(baked) { play_samples(&mixer, volume, &speaking, &text, samples, debug); }
            continue;
        }
        if let Some(bytes) = load_cached(&text) {
            if debug { eprintln!("narrator cache hit: {text}"); }
            if let Some(samples) = decode_clip(&bytes) { play_samples(&mixer, volume, &speaking, &text, samples, debug); }
            continue;
        }
        if key.is_empty() { if debug { eprintln!("narrator skipped (no KIE_API_KEY): {text}"); } continue; }
        if pending.insert(text.clone()) {
            if debug { eprintln!("narrator generate: {text}"); }
            let key = key.clone(); let gen_tx = gen_tx.clone(); let reference = reference.clone(); let text2 = text.clone();
            thread::spawn(move || {
                let url = get_reference(&key, &reference, debug);
                let result = synthesize(&key, &text2, url.as_deref());
                let _ = gen_tx.send((text2, result));
            });
        }
    }
}

fn get_reference(key: &str, state: &Mutex<(bool, Option<String>)>, debug: bool) -> Option<String> {
    let mut guard = state.lock().unwrap();
    if !guard.0 {
        guard.0 = true;
        guard.1 = upload_reference(key, debug);
    }
    guard.1.clone()
}

fn play_samples(mixer: &Mixer, volume: f32, speaking: &Arc<AtomicBool>, text: &str, samples: Vec<f32>, debug: bool) {
    let secs = samples.len() as f32 / (SAMPLE_RATE as f32 * 2.0);
    let channels = NonZero::new(2).unwrap();
    let rate = NonZero::new(SAMPLE_RATE).unwrap();
    let buffer = SamplesBuffer::new(channels, rate, samples).amplify(volume.clamp(0.0, 3.0));
    speaking.store(true, Ordering::Relaxed);
    mixer.add(buffer);
    if debug { eprintln!("narrator playing {secs:.2}s: {text}"); }
    // Hold the clip so the next line never overlaps it, and let the UI duck effects meanwhile.
    thread::sleep(Duration::from_secs_f32(secs.max(0.2)));
    speaking.store(false, Ordering::Relaxed);
}

/// Decode MP3 bytes into 48 kHz stereo f32 samples, trimmed to a hard six-second ceiling.
fn decode_clip(bytes: &[u8]) -> Option<Vec<f32>> {
    let decoder = Decoder::new(Cursor::new(bytes.to_vec())).ok()?;
    let limited = decoder.take_duration(Duration::from_secs_f32(MAX_SECONDS));
    let channels = NonZero::new(2).unwrap();
    let rate = NonZero::new(SAMPLE_RATE).unwrap();
    let mut samples: Vec<f32> = UniformSourceIterator::new(limited, channels, rate).collect();
    let max_len = (MAX_SECONDS * SAMPLE_RATE as f32 * 2.0) as usize;
    if samples.len() > max_len { samples.truncate(max_len); }
    if samples.len() < 2 * SAMPLE_RATE as usize / 10 { return None; }
    // Soft compression so the voice cuts through the music of battle effects without hard clipping.
    for s in &mut samples { *s = (*s * 2.8).tanh() * 0.98; }
    Some(samples)
}

fn synthesize(key: &str, text: &str, reference_url: Option<&str>) -> Result<Vec<u8>, String> {
    let prompt = match reference_url {
        Some(_) => format!("Speaker 1 uses the reference voice, a deep dramatic male live event announcer, urgent and forceful, clean close microphone, speaking quickly and finishing within six seconds: \"{text}\""),
        None => format!("A deep dramatic male live event announcer, urgent and forceful, clean close microphone, speaking quickly and finishing within six seconds: \"{text}\""),
    };
    let mut input = json!({ "prompt": prompt, "output_format": "mp3" });
    if let Some(url) = reference_url {
        input["reference_audio_urls"] = json!([url]);
    }
    let body = json!({ "model": MODEL, "input": input });
    let created = post_json(&format!("{API_BASE}/jobs/createTask"), key, &body)?;
    let task_id = created["data"]["taskId"].as_str().ok_or_else(|| "missing taskId".to_string())?.to_string();
    let deadline = Instant::now() + Duration::from_secs(75);
    loop {
        thread::sleep(Duration::from_millis(1600));
        let status = get_json(&format!("{API_BASE}/jobs/recordInfo?taskId={task_id}"), key)?;
        let data = &status["data"];
        match data["state"].as_str().unwrap_or("") {
            "success" => {
                let url = data["response"]["resultUrls"][0].as_str().map(str::to_string)
                    .or_else(|| {
                        let raw = data["resultJson"].as_str()?;
                        let parsed: Value = serde_json::from_str(raw).ok()?;
                        parsed["resultUrls"][0].as_str().map(str::to_string)
                    })
                    .ok_or_else(|| "missing result url".to_string())?;
                return download(&url);
            }
            "fail" => {
                let msg = data["failMsg"].as_str().unwrap_or("generation failed");
                return Err(msg.to_string());
            }
            _ => {}
        }
        if Instant::now() >= deadline { return Err("task timed out".to_string()); }
    }
}

fn upload_reference(key: &str, debug: bool) -> Option<String> {
    let encoded = base64_encode(REFERENCE_VOICE);
    let body = json!({
        "base64Data": format!("data:audio/mpeg;base64,{encoded}"),
        "uploadPath": "audio/narrator",
        "fileName": "narrator_voice.mp3"
    });
    match post_json(UPLOAD_URL, key, &body) {
        Ok(v) => {
            let url = v["data"]["downloadUrl"].as_str().map(|s| s.to_string());
            if debug { eprintln!("narrator reference upload: {}", if url.is_some() { "ok" } else { "missing url" }); }
            url
        }
        Err(e) => { if debug { eprintln!("narrator reference upload failed: {e}"); } None }
    }
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(seconds)).build()
}

fn post_json(url: &str, key: &str, body: &Value) -> Result<Value, String> {
    let response = agent(35).post(url).set("Authorization", &format!("Bearer {key}")).set("Content-Type", "application/json").send_string(&body.to_string());
    read_api(response)
}

fn get_json(url: &str, key: &str) -> Result<Value, String> {
    let response = agent(35).get(url).set("Authorization", &format!("Bearer {key}")).call();
    read_api(response)
}

fn read_api(result: Result<ureq::Response, ureq::Error>) -> Result<Value, String> {
    let text = match result {
        Ok(resp) => resp.into_string().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            return Err(format!("HTTP {code}: {}", body.chars().take(200).collect::<String>()));
        }
        Err(e) => return Err(e.to_string()),
    };
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("bad JSON: {e}"))?;
    let code = value["code"].as_i64().unwrap_or(0);
    if code != 200 {
        return Err(format!("KIE code {code}: {}", value["msg"].as_str().unwrap_or("unknown error")));
    }
    Ok(value)
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let resp = agent(70).get(url).call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    resp.into_reader().take(12 * 1024 * 1024).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.is_empty() { return Err("empty audio download".to_string()); }
    Ok(bytes)
}

fn cache_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("TW_NARRATOR_CACHE") {
        if !dir.trim().is_empty() { return Some(PathBuf::from(dir)); }
    }
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".cache").join("territory-wars").join("narrator"))
}

fn cache_path(text: &str) -> Option<PathBuf> {
    let dir = cache_dir()?;
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes().iter().chain(b"|seed-audio-1.5") {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Some(dir.join(format!("{hash:016x}.mp3")))
}

fn load_cached(text: &str) -> Option<Vec<u8>> {
    let path = cache_path(text)?;
    let bytes = fs::read(path).ok()?;
    if bytes.len() > 512 { Some(bytes) } else { None }
}

fn save_cached(text: &str, bytes: &[u8]) {
    let Some(path) = cache_path(text) else { return; };
    if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
    let _ = fs::write(path, bytes);
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}
