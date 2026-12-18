// Copyright 2026 Online Tech Support LLC
// Config loading and merging. Defaults are embedded from assets/config.json, then an optional
// external config.json (current directory, next to the executable, or TW_CONFIG) is deep-merged
// over them, then environment overrides are applied.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub round_seconds: f64,
    pub mustering_seconds: f64,
    pub end_countdown_seconds: f64,
    pub join: JoinCfg,
    pub battle: BattleCfg,
    pub likes: LikesCfg,
    pub gifts: GiftsCfg,
    pub strikes: StrikesCfg,
    pub demo: DemoCfg,
    pub tiktok: TiktokCfg,
    #[serde(default)]
    pub audio: AudioCfg,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AudioCfg {
    pub enabled: bool,
    pub volume: f32,
}

impl Default for AudioCfg {
    fn default() -> Self { Self { enabled: true, volume: 0.85 } }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinCfg {
    pub base_troops: f64,
    pub troops_per_join: f64,
    pub max_troops: f64,
    pub min_home_cells: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BattleCfg {
    pub max_fronts: usize,
    pub max_fronts_per_attacker: usize,
    pub max_fronts_per_defender: usize,
    pub spawn_interval_ms: f64,
    pub min_attacker_troops: f64,
    pub front_max_seconds: f64,
    pub capture_speed: f64,
    pub loss_factor: f64,
    pub neutral_defense: f64,
    pub attacker_weight_power: f64,
    pub enemy_target_weight: f64,
    pub neutral_target_weight: f64,
    pub jet_front_chance: f64,
    pub jet_front_speed_multiplier: f64,
    pub jet_front_cells: i32,
    pub camera_hold_seconds: f64,
    pub air_routes: Vec<[String; 2]>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LikesCfg {
    pub troops_per_like: f64,
    #[serde(default = "default_comment_likes")]
    pub comment_likes: u64,
    pub heart_milestones: Vec<HeartMilestoneCfg>,
}

fn default_comment_likes() -> u64 { 50 }

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HeartMilestoneCfg {
    pub every: u64,
    pub kind: String,
    pub amount: f64,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GiftsCfg {
    pub small: SmallGiftCfg,
    pub medium: MediumGiftCfg,
    pub large: LargeGiftCfg,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmallGiftCfg {
    #[serde(default)]
    pub names: Vec<String>,
    pub max_coins: f64,
    pub troops: f64,
    pub revive_cells: usize,
    pub revive_troops: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediumGiftCfg {
    #[serde(default)]
    pub names: Vec<String>,
    pub min_coins: f64,
    pub max_coins: f64,
    pub troops: f64,
    pub shield_seconds: f64,
    pub shield_defense_boost: f64,
    pub shield_slow: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeGiftCfg {
    #[serde(default)]
    pub names: Vec<String>,
    pub min_coins: f64,
    pub troops: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StrikesCfg {
    pub jet: StrikeCfg,
    pub nuke: StrikeCfg,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrikeCfg {
    pub flight_seconds: f64,
    pub damage: f64,
    pub damage_fraction: f64,
    pub captures: usize,
    pub radius: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoCfg {
    pub enabled: bool,
    pub seed: u32,
    pub initial_viewers: usize,
    pub join_every_seconds: f64,
    pub likes_per_second: f64,
    pub small_gift_every_seconds: f64,
    pub medium_gift_every_seconds: f64,
    pub large_gift_every_seconds: f64,
    pub pending_gift_at_battle_seconds: f64,
    pub pending_join_at_battle_seconds: f64,
    /// Seconds between bot state comments during battle (0 disables bot chatter).
    #[serde(default)]
    pub chat_every_seconds: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TiktokCfg {
    pub username: String,
}

const DEFAULT_CONFIG: &str = include_str!("../assets/config.json");

fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(existing) if existing.is_object() && v.is_object() => merge(existing, v),
                    _ => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (b, o) => *b = o,
    }
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|x| x.to_path_buf()))
}

/// Locate an external config file, if one exists.
fn find_external() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("TW_CONFIG") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let cwd = PathBuf::from("config.json");
    if cwd.is_file() {
        return Some(cwd);
    }
    if let Some(dir) = exe_dir() {
        let p = dir.join("config.json");
        if p.is_file() {
            return Some(p);
        }
        // When run from target/release, also look two levels up in the project root.
        let up = dir.join("../..").join("config.json");
        if up.is_file() {
            return Some(up);
        }
    }
    None
}

impl Config {
    pub fn load() -> Result<Self, String> {
        let mut base: Value = serde_json::from_str(DEFAULT_CONFIG)
            .map_err(|e| format!("embedded config is invalid: {e}"))?;
        if let Some(path) = find_external() {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("could not read {}: {e}", path.display()))?;
            let over: Value = serde_json::from_str(&text)
                .map_err(|e| format!("could not parse {}: {e}", path.display()))?;
            merge(&mut base, over);
        }
        let mut cfg: Config = serde_json::from_value(base).map_err(|e| format!("config error: {e}"))?;
        cfg.apply_env();
        Ok(cfg)
    }

    fn apply_env(&mut self) {
        if let Ok(v) = std::env::var("ROUND_SECONDS") {
            if let Ok(n) = v.parse::<f64>() { self.round_seconds = n.max(10.0); }
        }
        if let Ok(v) = std::env::var("MUSTER_SECONDS") {
            if let Ok(n) = v.parse::<f64>() { self.mustering_seconds = n.max(0.0); }
        }
        if let Ok(v) = std::env::var("END_COUNTDOWN_SECONDS") {
            if let Ok(n) = v.parse::<f64>() { self.end_countdown_seconds = n.max(2.0); }
        }
        if let Ok(v) = std::env::var("TIKTOK_USERNAME") {
            self.tiktok.username = v;
        }
    }

    /// The --fast testing profile: a whole round in roughly 85 seconds.
    pub fn apply_fast(&mut self) {
        let env_round = std::env::var("ROUND_SECONDS").is_ok();
        let env_muster = std::env::var("MUSTER_SECONDS").is_ok();
        let env_end = std::env::var("END_COUNTDOWN_SECONDS").is_ok();
        if !env_muster { self.mustering_seconds = 2.0; }
        if !env_round { self.round_seconds = 75.0; }
        if !env_end { self.end_countdown_seconds = 8.0; }
        self.battle.max_fronts = self.battle.max_fronts.max(9);
        self.demo.initial_viewers = 24;
        self.demo.join_every_seconds = 3.0;
        self.demo.likes_per_second = 80.0;
        self.demo.small_gift_every_seconds = 8.0;
        self.demo.medium_gift_every_seconds = 14.0;
        self.demo.large_gift_every_seconds = 30.0;
        self.demo.pending_gift_at_battle_seconds = 6.0;
        self.demo.pending_join_at_battle_seconds = 11.0;
    }

    /// The --bots profile: a small, slower fake crowd for live streams. Real TikTok viewers
    /// count alongside the bots, so the map has visible action even during quiet moments.
    pub fn apply_live_bots(&mut self) {
        self.demo.enabled = true;
        self.demo.initial_viewers = 12;
        self.demo.join_every_seconds = 24.0;
        self.demo.likes_per_second = 8.0;
        self.demo.small_gift_every_seconds = 35.0;
        self.demo.medium_gift_every_seconds = 60.0;
        self.demo.large_gift_every_seconds = 120.0;
        self.demo.pending_gift_at_battle_seconds = 20.0;
        self.demo.pending_join_at_battle_seconds = 35.0;
        self.demo.chat_every_seconds = 9.0;
    }

    pub fn sample_interval_ms(&self) -> f64 {
        // UI snapshot cadence for the HTTP API cache and wins persistence.
        125.0
    }
}

pub fn read_external_compat() -> Option<PathBuf> {
    let _ = Path::new("config.json");
    find_external()
}
