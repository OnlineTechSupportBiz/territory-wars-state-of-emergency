// Copyright 2026 Online Tech Support LLC
// Daily wins tally stored as JSON next to the executable (or TW_WINS_FILE).
use crate::config::exe_dir;
use crate::engine::Game;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct WinsStore {
    pub path: PathBuf,
    pub date: String,
    pub by_state: BTreeMap<usize, u32>,
    pub total: u32,
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn default_path() -> PathBuf {
    if let Ok(p) = std::env::var("TW_WINS_FILE") {
        if !p.is_empty() { return PathBuf::from(p); }
    }
    let base = exe_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("data").join("wins.json")
}

impl WinsStore {
    pub fn load() -> Self {
        let path = default_path();
        let date = today();
        let mut store = Self { path, date, by_state: BTreeMap::new(), total: 0 };
        if let Ok(text) = std::fs::read_to_string(&store.path) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if v.get("date").and_then(Value::as_str) == Some(store.date.as_str()) {
                    if let Some(map) = v.get("byState").and_then(Value::as_object) {
                        for (k, val) in map {
                            if let (Ok(si), Some(w)) = (k.parse::<usize>(), val.as_u64()) {
                                if w > 0 { store.by_state.insert(si, w as u32); }
                            }
                        }
                    }
                    store.total = store.by_state.values().sum();
                }
            }
        }
        store
    }

    pub fn apply_to_game(&self, game: &mut Game) {
        game.wins = self.by_state.clone();
    }

    pub fn ensure_today(&mut self, game: &mut Game) {
        let now = today();
        if now != self.date {
            self.date = now;
            self.by_state.clear();
            self.total = 0;
            game.wins.clear();
            self.save(&game.wins);
        }
    }

    pub fn save_if_changed(&mut self, wins: &BTreeMap<usize, u32>) -> bool {
        if *wins == self.by_state { return false; }
        self.by_state = wins.clone();
        self.total = wins.values().sum();
        self.save(wins);
        true
    }

    fn save(&self, wins: &BTreeMap<usize, u32>) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let map: serde_json::Map<String, Value> = wins.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let body = json!({"date": self.date, "byState": map, "total": wins.values().sum::<u32>()});
        if let Err(err) = std::fs::write(&self.path, body.to_string()) {
            eprintln!("wins save failed: {err}");
        }
    }
}
