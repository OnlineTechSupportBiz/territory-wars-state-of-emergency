#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Copyright 2026 Online Tech Support LLC
//! Territory Wars - State of Emergency: GPU-accelerated TikTok LIVE territory war for 9:16 screens.
//! Usage: territory-wars [--demo] [--fast] [--port 4131] [--size 1080x1920] [--headless] [--seconds 30]

use territory_wars::api::{self, ApiShared};
use territory_wars::config::Config;
use territory_wars::demo::DemoFeed;
use territory_wars::engine::Game;
use territory_wars::map::Map;
use territory_wars::ui::TerritoryWarsApp;
use territory_wars::wins::WinsStore;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

struct Args {
    demo: bool,
    bots: bool,
    fast: bool,
    headless: bool,
    seconds: f64,
    port: u16,
    no_api: bool,
    size: (f32, f32),
}

fn parse_args() -> Args {
    let mut a = Args { demo: false, bots: false, fast: false, headless: false, seconds: 30.0, port: 4131, no_api: false, size: (1080.0, 1920.0) };
    if let Ok(v) = std::env::var("TW_WINDOW") {
        if let Some(sz) = parse_size(&v) { a.size = sz; }
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--demo" => a.demo = true,
            "--bots" | "--live-bots" => a.bots = true,
            "--fast" => a.fast = true,
            "--headless" => a.headless = true,
            "--no-api" => a.no_api = true,
            "--seconds" => { if let Some(v) = args.get(i + 1).and_then(|v| v.parse::<f64>().ok()) { a.seconds = v; i += 1; } }
            "--port" => { if let Some(v) = args.get(i + 1).and_then(|v| v.parse::<u16>().ok()) { a.port = v; i += 1; } }
            "--size" => { if let Some(v) = args.get(i + 1).and_then(|v| parse_size(v)) { a.size = v; i += 1; } }
            other => {
                if let Some(v) = other.strip_prefix("--port=") { if let Ok(p) = v.parse() { a.port = p; } }
                else if let Some(v) = other.strip_prefix("--size=") { if let Some(sz) = parse_size(v) { a.size = sz; } }
                else if let Some(v) = other.strip_prefix("--seconds=") { if let Ok(s) = v.parse() { a.seconds = s; } }
            }
        }
        i += 1;
    }
    a
}

fn parse_size(s: &str) -> Option<(f32, f32)> {
    let (w, h) = s.split_once('x').or_else(|| s.split_once('X'))?;
    let w: f32 = w.trim().parse().ok()?; let h: f32 = h.trim().parse().ok()?;
    if w >= 200.0 && h >= 200.0 { Some((w, h)) } else { None }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn main() {
    let args = parse_args();
    let mut cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => { eprintln!("Territory Wars: {e}"); std::process::exit(2); }
    };
    if args.fast { cfg.apply_fast(); }
    if args.demo { cfg.demo.enabled = true; }
    if args.bots { cfg.apply_live_bots(); }
    let map = match Map::load() {
        Ok(m) => Arc::new(m),
        Err(e) => { eprintln!("Territory Wars: {e}"); std::process::exit(2); }
    };
    let now = now_ms();
    let mut demo = if cfg.demo.enabled { Some(DemoFeed::new(&cfg)) } else { None };

    if args.headless {
        run_headless(&map, &cfg, args.seconds, demo.take());
        return;
    }

    // Persistent wins, applied to the engine before the first round starts.
    let mut wins = WinsStore::load();
    let mut game = Game::new(map.clone(), cfg.clone(), now, Default::default(), None);
    wins.apply_to_game(&mut game);
    wins.ensure_today(&mut game);

    let (tx, rx) = mpsc::channel();
    let config_json = serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".to_string());
    let shared = Arc::new(ApiShared {
        tx,
        state_json: Arc::new(Mutex::new("{}".to_string())),
        config_json: Arc::new(Mutex::new(config_json.clone())),
    });
    let shared_for_api = shared.clone();
    let api_port = if args.no_api { None } else {
        match api::spawn(args.port, shared_for_api) {
            Ok(p) => {
                println!("Territory Wars - State of Emergency | API http://127.0.0.1:{p} | demo: {}", if args.bots { "live bots" } else if cfg.demo.enabled { "on" } else { "off" });
                Some(p)
            }
            Err(e) => { eprintln!("API disabled (port {}: {e}). Pass --port to change it.", args.port); None }
        }
    };
    let _ = api_port;

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Territory Wars - State of Emergency  •  Comment your State to join")
        .with_inner_size([args.size.0, args.size.1])
        .with_min_inner_size([300.0, 533.0])
        .with_app_id("territory-wars");
    if let Ok(x) = std::env::var("TW_WINDOW_POS") {
        if let Some((sx, sy)) = x.split_once(',') {
            if let (Ok(px), Ok(py)) = (sx.trim().parse::<f32>(), sy.trim().parse::<f32>()) { viewport = viewport.with_position([px, py]); }
        }
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Wgpu, vsync: true, ..Default::default() };

    let cfg_for_ui = cfg.clone();
    let map_for_ui = map.clone();
    let result = eframe::run_native(
        "Territory Wars - State of Emergency",
        options,
        Box::new(move |cc| {
            let app = TerritoryWarsApp::new(cc, map_for_ui, cfg_for_ui, game, demo, wins, rx, shared);
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = result {
        eprintln!("Territory Wars: could not open the window: {e}");
        std::process::exit(1);
    }
}

fn run_headless(map: &Arc<Map>, cfg: &Config, seconds: f64, demo: Option<DemoFeed>) {
    let start = now_ms();
    let mut game = Game::new(map.clone(), cfg.clone(), start, Default::default(), Some(cfg.demo.seed));
    let mut demo = demo;
    let mut t = start;
    let end = start + (seconds.max(1.0) * 1000.0) as i64;
    let mut captures = 0usize; let mut strikes = 0usize; let mut eliminations = 0usize;
    while t < end {
        t += 50;
        game.tick(t);
        if let Some(d) = &mut demo { d.tick(t, &mut game); }
        let s = game.snapshot(t);
        for ev in &s.events {
            match ev {
                territory_wars::engine::GameEvent::Capture { .. } => captures += 1,
                territory_wars::engine::GameEvent::Strike { .. } => strikes += 1,
                territory_wars::engine::GameEvent::Eliminated { .. } => eliminations += 1,
                _ => {}
            }
        }
    }
    let s = game.snapshot(t);
    let mut rows: Vec<(i32, String, i64, usize)> = s.states.iter().filter(|st| st.joined).map(|st| (st.land, map.states[st.i].name.clone(), st.troops, s.states[st.i].viewers)).collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.cmp(&a.2)));
    println!("headless {:.0}s | round {} | phase {:?} | joined {} | captures {} | strikes {} | eliminations {} | winners today {}",
        seconds, s.round_no, s.phase, rows.len(), captures, strikes, eliminations, s.wins_total);
    for (land, name, troops, viewers) in rows.iter().take(5) {
        println!("  {name:<16} land {land:>4}  troops {troops:>7}  viewers {viewers}");
    }
    if let Some(res) = &s.round_result {
        let wn = if res.winner >= 0 { map.states[res.winner as usize].name.clone() } else { "(none)".to_string() };
        println!("  last round result: {wn} with {} counties", res.land);
    }
}
