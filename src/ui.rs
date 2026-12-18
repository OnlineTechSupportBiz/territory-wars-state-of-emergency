// Copyright 2026 Online Tech Support LLC
// Native presentation layer: a fixed 1080x1920 stage scaled to the window. The map is composited
// on the GPU (gpu.rs); every HUD, animation and overlay here is painted directly with egui's
// painter in stage coordinates, mirroring the web build's CSS/Canvas design.
use crate::api::{ApiShared, Inbound};
use crate::audio::{Audio, Sound};
use crate::config::Config;
use crate::demo::DemoFeed;
use crate::engine::{Game, GiftTier, Phase, Popup, RoundResult, Snapshot};
use crate::gpu::MapGpu;
use crate::map::{LabelInfo, Map};
use crate::rng::clamp_f32;
use crate::wins::WinsStore;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter, Pos2, Rect,
    Shape, Stroke, StrokeKind, UserData, Vec2, ViewportCommand,
};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const STAGE_W: f32 = 1080.0;
pub const STAGE_H: f32 = 1920.0;
const MAP_X: f32 = 22.0;
const MAP_Y: f32 = 486.0;
const MAP_W: f32 = 1036.0;
const MAP_H: f32 = 820.0;
const MATCH_Y: f32 = 352.0;
const MATCH_H: f32 = 126.0;
const DASH_Y: f32 = 1316.0;
const DASH_H: f32 = 540.0;

// ---- palette (matches the web build) ---------------------------------------------------------
const INK: Color32 = Color32::from_rgb(246, 241, 230);
const MUTED: Color32 = Color32::from_rgb(164, 177, 198);
const DIM: Color32 = Color32::from_rgb(112, 128, 152);
const GOLD: Color32 = Color32::from_rgb(255, 209, 102);
const EMBER: Color32 = Color32::from_rgb(255, 90, 54);
const CYAN: Color32 = Color32::from_rgb(79, 227, 255);
const RED: Color32 = Color32::from_rgb(255, 70, 50);
const PANEL: Color32 = Color32::from_rgb(14, 22, 40);
const OUTLINE: Color32 = Color32::from_rgb(8, 13, 25);

const F_T5: &str = "t5"; const F_T6: &str = "t6"; const F_T7: &str = "t7";
const F_B5: &str = "b5"; const F_B6: &str = "b6"; const F_B7: &str = "b7"; const F_B8: &str = "b8";
const F_M4: &str = "m4"; const F_M7: &str = "m7";

fn rgb(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }
fn a(c: Color32, alpha: f32) -> Color32 { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8) }
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
    )
}

fn famf(name: &'static str) -> FontFamily { FontFamily::Name(name.into()) }
fn font(name: &'static str, px: f32) -> FontId { FontId::new(px.max(1.0), famf(name)) }

#[derive(Clone, Copy, Debug)]
struct Geo { ox: f32, oy: f32, s: f32 }
impl Geo {
    fn pt(&self, x: f32, y: f32) -> Pos2 { Pos2::new(self.ox + x * self.s, self.oy + y * self.s) }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect { Rect::from_min_size(self.pt(x, y), Vec2::new(w * self.s, h * self.s)) }
    fn cr(&self, radius: f32) -> CornerRadius { CornerRadius::same((radius * self.s).round().clamp(0.0, 255.0) as u8) }
    /// Convert a painted pixel position back into stage design coordinates (for text anchored to a rect).
    fn inv(&self, p: Pos2) -> (f32, f32) { ((p.x - self.ox) / self.s, (p.y - self.oy) / self.s) }
}

fn txt(p: &Painter, g: Geo, x: f32, y: f32, align: Align2, text: &str, family: &'static str, size: f32, color: Color32) -> Rect {
    p.text(g.pt(x, y), align, text, font(family, size * g.s), color)
}
/// Draw text with a solid outline: a full ring of outline-coloured copies under the fill.
fn txt_outlined(p: &Painter, g: Geo, x: f32, y: f32, align: Align2, text: &str, family: &'static str, size: f32, fill: Color32, outline: Color32, width: f32) {
    for ring in [width, width * 0.55] {
        for k in 0..16 {
            let ang = k as f32 * std::f32::consts::TAU / 16.0;
            txt(p, g, x + ang.cos() * ring, y + ang.sin() * ring, align, text, family, size, outline);
        }
    }
    txt(p, g, x, y, align, text, family, size, fill);
}
fn measure(p: &Painter, text: &str, family: &'static str, size: f32, g: Geo) -> f32 {
    p.layout_no_wrap(text.to_string(), font(family, size * g.s), Color32::WHITE).size().x / g.s
}
fn fit_text(p: &Painter, text: &str, family: &'static str, size: f32, g: Geo, max_w: f32) -> String {
    if measure(p, text, family, size, g) <= max_w { return text.to_string(); }
    let mut s: Vec<char> = text.chars().collect();
    while !s.is_empty() {
        s.pop();
        let cand: String = s.iter().collect::<String>() + "…";
        if measure(p, &cand, family, size, g) <= max_w { return cand; }
    }
    "…".to_string()
}
/// Greedy word wrap into at most `max_lines` lines; the last line is fitted with an ellipsis.
fn wrap_lines(p: &Painter, text: &str, family: &'static str, size: f32, g: Geo, max_w: f32, max_lines: usize) -> Vec<String> {
    let max_lines = max_lines.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if measure(p, &cand, family, size, g) <= max_w || cur.is_empty() {
            cur = cand;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() { lines.push(cur); }
    if lines.len() > max_lines {
        let tail = lines.split_off(max_lines - 1).join(" ");
        lines.push(fit_text(p, &tail, family, size, g, max_w));
    }
    lines
}
fn panel(p: &Painter, g: Geo, r: Rect, fill: Color32, radius: f32, border: Color32) {
    p.rect_filled(r, g.cr(radius), fill);
    p.rect_stroke(r, g.cr(radius), Stroke::new((1.0 * g.s).max(1.0), border), StrokeKind::Inside);
}
fn filled_poly(p: &Painter, pts: Vec<Pos2>, fill: Color32, stroke: Stroke) {
    p.add(Shape::convex_polygon(pts, fill, stroke));
}

fn fmt_num(n: i64) -> String {
    let neg = n < 0;
    let digits = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    if neg { format!("-{out}") } else { out }
}
fn fmt_clock(ms: i64) -> String {
    let total = ((ms.max(0) as f64) / 1000.0).ceil() as i64;
    format!("{}:{:02}", total / 60, total % 60)
}
fn ease_out(x: f32) -> f32 { let t = x.clamp(0.0, 1.0); 1.0 - (1.0 - t).powi(3) }
fn smooth(x: f32) -> f32 { let t = x.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
fn frac(x: f32) -> f32 { x - x.floor() }
fn unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn hash01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 13; x = x.wrapping_mul(0xc2b2_ae35); x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 / 16_777_215.0
}

// ---- fonts -----------------------------------------------------------------------------------
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let files: [(&str, &'static [u8]); 9] = [
        (F_B5, include_bytes!("../assets/fonts/barlow-condensed-500.ttf")),
        (F_B6, include_bytes!("../assets/fonts/barlow-condensed-600.ttf")),
        (F_B7, include_bytes!("../assets/fonts/barlow-condensed-700.ttf")),
        (F_B8, include_bytes!("../assets/fonts/barlow-condensed-800.ttf")),
        (F_M4, include_bytes!("../assets/fonts/space-mono-400.ttf")),
        (F_M7, include_bytes!("../assets/fonts/space-mono-700.ttf")),
        (F_T5, include_bytes!("../assets/fonts/teko-500.ttf")),
        (F_T6, include_bytes!("../assets/fonts/teko-600.ttf")),
        (F_T7, include_bytes!("../assets/fonts/teko-700.ttf")),
    ];
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallback_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    for (name, data) in files {
        fonts.font_data.insert(name.to_string(), Arc::new(FontData::from_static(data)));
        let mut list = vec![name.to_string()];
        if name.starts_with('m') { list.extend(fallback_mono.clone()); } else { list.extend(fallback.clone()); }
        fonts.families.insert(famf(name), list);
    }
    ctx.set_fonts(fonts);
    egui_extras::install_image_loaders(ctx);
}

// ---- timing / fx / toasts --------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Eq)]
enum FxKind { Spark, Blast, Nuke, Revive, Block, ShieldPulse }
#[derive(Clone)]
struct Fx { kind: FxKind, x: f32, y: f32, start: i64, dur: f32, radius: f32, color: Color32, seed: f32 }

#[derive(Clone)]
struct Toast {
    start: i64,
    name: String,
    big: String,
    accent: Color32,
    seed: u32,
    avatar: Option<String>,
}

const THANKS_DUR: f32 = 3.4;

/// The gift thank-you banner: "<user> sent <gift>" over "<N> troops for <State>".
#[derive(Clone)]
struct Thanks {
    start: i64,
    name: String,
    initials: String,
    gift_name: String,
    troops: i64,
    state_name: String,
    accent: Color32,
    seed: u32,
    avatar: Option<String>,
}

#[derive(Clone, Copy)]
struct Cam { x: f32, y: f32, z: f32 }
#[derive(Clone, Copy)]
struct CamView { g: Geo, map_rect: Rect, cx: f32, cy: f32, scale_px: f32 }
impl CamView {
    fn new(g: Geo, map_rect: Rect, cam: Cam, map: &Map) -> Self {
        let base_scale = (MAP_W / map.width).min(MAP_H / map.height);
        let scale_px = base_scale * cam.z;
        Self { g, map_rect, cx: cam.x, cy: cam.y, scale_px }
    }
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(
            self.map_rect.center().x + self.g.s * (x - self.cx) * self.scale_px,
            self.map_rect.center().y + self.g.s * (y - self.cy) * self.scale_px,
        )
    }
    fn len(&self, v: f32) -> f32 { v * self.scale_px * self.g.s }
    fn stroke(&self, world_w: f32, color: Color32) -> Stroke { Stroke::new((world_w * self.scale_px * self.g.s).max(1.0), color) }
}

#[derive(Clone, Copy)]
struct StateViz { land: i32, sx: f32, sy: f32, minx: f32, miny: f32, maxx: f32, maxy: f32 }
impl StateViz { fn empty() -> Self { Self { land: 0, sx: 0.0, sy: 0.0, minx: 1e9, miny: 1e9, maxx: -1e9, maxy: -1e9 } } }

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShotMode { Full, Map }
struct ShotCfg { path: String, delay: f32, mode: ShotMode, exit_after: bool }

pub struct TerritoryWarsApp {
    pub map: Arc<Map>,
    cfg: Config,
    game: Game,
    demo: Option<DemoFeed>,
    wins: WinsStore,
    gpu: MapGpu,
    labels: Vec<LabelInfo>,
    rx: Receiver<Inbound>,
    shared: Arc<ApiShared>,
    cam: Cam,
    cam_ready: bool,
    last_now: i64,
    last_api: i64,
    last_wins_check: i64,
    last_tick_cpu_ms: f32,
    fx: Vec<Fx>,
    toasts: Vec<Toast>,
    thanks: Option<Thanks>,
    feed_ids_seen: HashSet<u64>,
    feed_slide: HashMap<u64, i64>,
    overlay_round: Option<u32>,
    overlay_start: i64,
    started: Instant,
    shot: Option<ShotCfg>,
    shot_sent: bool,
    shot_saved: bool,
    bench: Option<Bench>,
    audio: Audio,
    last_likes_total: u64,
    last_tick_sec: i32,
}

struct Bench { frames: u32, cpu_ms_total: f64, draw_ms_total: f64, started: Instant, target: u32 }

impl TerritoryWarsApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        map: Arc<Map>, mut cfg: Config, mut game: Game, demo: Option<DemoFeed>, mut wins: WinsStore,
        rx: Receiver<Inbound>, shared: Arc<ApiShared>,
    ) -> Self {
        install_fonts(&cc.egui_ctx);
        let rs = cc.wgpu_render_state.as_ref().expect("eframe must run with the wgpu backend");
        let gpu = MapGpu::new(rs, &map);
        let labels = map.labels();
        wins.ensure_today(&mut game);
        let now = unix_ms();
        let _ = &mut cfg;

        let shot = std::env::var("TW_SCREENSHOT").ok().filter(|s| !s.is_empty()).map(|path| ShotCfg {
            path,
            delay: std::env::var("TW_SCREENSHOT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(8.0),
            mode: if std::env::var("TW_SCREENSHOT_MODE").map(|v| v == "map").unwrap_or(false) { ShotMode::Map } else { ShotMode::Full },
            exit_after: std::env::var("TW_EXIT_AFTER_SHOT").map(|v| v == "1" || v.eq_ignore_ascii_case("true")).unwrap_or(false),
        });
        let bench = std::env::var("TW_BENCH").ok().and_then(|v| v.parse::<u32>().ok()).map(|n| Bench {
            frames: 0, cpu_ms_total: 0.0, draw_ms_total: 0.0, started: Instant::now(), target: n.max(10),
        });
        let audio = Audio::new(cfg.audio.enabled, cfg.audio.volume);

        Self {
            map, cfg, game, demo, wins, gpu, labels, rx, shared, cam: Cam { x: 500.0, y: 310.0, z: 1.0 }, cam_ready: false,
            last_now: now, last_api: 0, last_wins_check: now, last_tick_cpu_ms: 0.0,
            fx: Vec::new(), toasts: Vec::new(), thanks: None, feed_ids_seen: HashSet::new(), feed_slide: HashMap::new(),
            overlay_round: None, overlay_start: now, started: Instant::now(),
            shot, shot_sent: false, shot_saved: false, bench, audio,
            last_likes_total: 0, last_tick_sec: -1,
        }
    }

    fn ingest(&mut self, snap: &Snapshot, now: i64) {
        if self.last_now == 0 { self.last_now = now; }
        let state_color = |i: usize| -> Color32 {
            self.map.states.get(i).map(|s| rgb(s.color[0], s.color[1], s.color[2])).unwrap_or(EMBER)
        };

        // Events -> transient FX.
        for ev in &snap.events {
            match ev {
                crate::engine::GameEvent::RoundStart { round_no, .. } => {
                    self.toasts.clear(); self.fx.clear(); self.feed_slide.clear(); self.thanks = None;
                    self.overlay_round = None;
                    self.audio.play(Sound::RoundStart, 1.0);
                    let _ = round_no;
                    self.audio.narrate("The round begins! Claim your state!", now);
                }
                crate::engine::GameEvent::BattleStart => {
                    self.audio.play(Sound::BattleStart, 1.0);
                    self.audio.narrate("The battle is on! Every heart counts!", now);
                }
                crate::engine::GameEvent::RoundEnd { result } => {
                    self.audio.play(Sound::RoundEnd, 1.0);
                    let line = if result.winner >= 0 {
                        let name = self.map.states.get(result.winner as usize).map(|s| s.name.as_str()).unwrap_or("The winner");
                        format!("{name} takes the round!")
                    } else { "Round over! The map stays gray!".to_string() };
                    self.audio.narrate(&line, now);
                }
                crate::engine::GameEvent::Eliminated { state, .. } => {
                    self.audio.play(Sound::Eliminated, 0.9);
                    if let Some(s) = self.map.states.get(*state) {
                        let line = if hash01(*state as u32 ^ (now as u32) << 2) > 0.5 {
                            format!("{} has had a heart attack!", s.name)
                        } else { format!("{} has fallen!", s.name) };
                        self.audio.narrate(&line, now);
                    }
                }
                crate::engine::GameEvent::Strike { id, kind, from, target_state, .. } => {
                    if kind == "nuke" { self.audio.play(Sound::NukeLaunch, 0.9); }
                    else { self.audio.play(Sound::JetLaunch, 0.8); }
                    if let Some(t) = self.map.states.get(*target_state) {
                        let an = self.map.states.get(*from).map(|a| a.name.as_str()).unwrap_or("");
                        let roll = (hash01(*id as u32 ^ (now as u32) << 4) * 100.0) as u32;
                        let line = if roll % 2 == 0 && !an.is_empty() {
                            match (roll / 2) % 3 {
                                0 => format!("{an} is attacking {}!", t.name),
                                1 => format!("{an} is putting the smack down on {}!", t.name),
                                _ => format!("{an} is launching a strike on {}!", t.name),
                            }
                        } else if kind == "nuke" { format!("{} is being attacked by a nuke!", t.name) }
                        else { format!("{} is under jet attack!", t.name) };
                        self.audio.narrate(&line, now);
                    }
                }
                crate::engine::GameEvent::Milestone { .. } => {
                    self.audio.play(Sound::Milestone, 0.85);
                }
                crate::engine::GameEvent::Capture { cell, x, y, by, from, source, .. } => {
                    self.fx.push(Fx { kind: FxKind::Spark, x: *x, y: *y, start: now, dur: 0.45, radius: 2.2, color: state_color(*by), seed: hash01(*x as u32 ^ (*y as u32) << 8) });
                    self.audio.play_capture(now, 0.52);
                    // Announce home soil being lost to a ground front, not every county flip.
                    if *from >= 0 && source == "front" && self.map.counties.get(*cell).map(|c| c.s) == Some(*from as usize) {
                        if let Some(target) = self.map.states.get(*from as usize) {
                            let attacker = self.map.states.get(*by);
                            let adjacent = attacker.is_some() && target.adj.contains(by);
                            // Rotate through varied phrasing so repeated county flips never sound identical.
                            let pick = (hash01(*cell as u32 ^ ((now as u32) << 3) ^ (*by as u32) << 7) * 100.0) as u32 % 7;
                            let tn = target.name.as_str();
                            let an = attacker.map(|a| a.name.as_str()).unwrap_or("");
                            let line = match pick {
                                0 if adjacent => format!("{tn} has been infiltrated by {an}!"),
                                1 if adjacent => format!("{tn} has succumbed to {an}!"),
                                2 => format!("{tn} is being taken!"),
                                3 => format!("{tn} is being chipped away at!"),
                                4 => format!("{tn} is being overrun by troops!"),
                                5 => format!("{tn} is being destroyed from the inside out!"),
                                _ => format!("{tn} is losing ground!"),
                            };
                            self.audio.narrate(&line, now);
                        }
                    }
                }
                crate::engine::GameEvent::Impact { kind, x, y, captures, radius, from, target_state, .. } => {
                    let nuke = kind == "nuke";
                    self.fx.push(Fx {
                        kind: if nuke { FxKind::Nuke } else { FxKind::Blast }, x: *x, y: *y, start: now,
                        dur: if nuke { 2.4 } else { 0.75 }, radius: if nuke { *radius } else { 5.5 },
                        color: state_color(*from), seed: hash01((*x * 31.0) as u32 ^ (*captures as u32) << 16),
                    });
                    if nuke { self.audio.play(Sound::NukeImpact, 1.0); }
                    else { self.audio.play(Sound::JetImpact, 0.9); }
                    if let Some(t) = self.map.states.get(*target_state) {
                        let line = if nuke { format!("{} is being burned to the ground!", t.name) }
                            else { format!("{} is under jet attack!", t.name) };
                        self.audio.narrate(&line, now);
                    }
                }
                crate::engine::GameEvent::Revive { state, x, y, .. } => {
                    self.fx.push(Fx { kind: FxKind::Revive, x: *x, y: *y, start: now, dur: 0.85, radius: 7.0, color: CYAN, seed: 0.3 });
                    self.audio.play(Sound::Revive, 0.8);
                    if let Some(s) = self.map.states.get(*state) {
                        let line = match ((hash01(*state as u32 ^ (now as u32) << 5) * 100.0) as u32) % 3 {
                            0 => format!("{} is coming back to life!", s.name),
                            1 => format!("{} is being revived from the dead!", s.name),
                            _ => format!("{} is back in the fight!", s.name),
                        };
                        self.audio.narrate(&line, now);
                    }
                }
                crate::engine::GameEvent::Blocked { x, y, .. } => {
                    self.fx.push(Fx { kind: FxKind::Block, x: *x, y: *y, start: now, dur: 0.95, radius: 7.0, color: CYAN, seed: 0.7 });
                    self.audio.play(Sound::Blocked, 0.9);
                }
                crate::engine::GameEvent::Shield { state, .. } => {
                    let p = self.map.states[*state].c;
                    self.fx.push(Fx { kind: FxKind::ShieldPulse, x: p[0], y: p[1], start: now, dur: 1.0, radius: 9.0, color: CYAN, seed: 0.2 });
                    self.audio.play(Sound::Shield, 0.75);
                }
            }
        }
        // Hearts: a soft tick while likes are landing, throttled so a like storm stays musical.
        if snap.likes.total > self.last_likes_total {
            if self.last_likes_total > 0 || snap.likes.total < 100 {
                self.audio.play_throttled(Sound::Like, 0.42, now, 70);
            }
            self.last_likes_total = snap.likes.total;
        } else if snap.likes.total < self.last_likes_total {
            self.last_likes_total = snap.likes.total;
        }
        // Final ten seconds of battle: quiet clock ticks, louder in the last three.
        if snap.phase == Phase::Battle && snap.phase_remaining_ms > 0 {
            let secs = ((snap.phase_remaining_ms + 999) / 1000) as i32;
            if secs <= 10 {
                if secs != self.last_tick_sec {
                    self.last_tick_sec = secs;
                    self.audio.play(Sound::Tick, if secs <= 3 { 0.62 } else { 0.38 });
                }
            } else {
                self.last_tick_sec = -1;
            }
        } else {
            self.last_tick_sec = -1;
        }

        self.fx.retain(|f| ((now - f.start) as f32 / 1000.0) < f.dur + 0.05);

        // Popups -> thank-you banner (for applied gifts) or toast stack.
        for pop in &snap.popups {
            if let Popup::Gift { user, tier, gift_name, state: Some(si), banked: false, .. } = pop {
                match tier {
                    GiftTier::Small => self.audio.play(Sound::GiftSmall, 0.72),
                    GiftTier::Medium => self.audio.play(Sound::GiftMedium, 0.80),
                    GiftTier::Large => self.audio.play(Sound::GiftLarge, 0.92),
                }
                let info = &self.map.states[*si];
                let tier_troops = match tier { GiftTier::Small => self.cfg.gifts.small.troops, GiftTier::Medium => self.cfg.gifts.medium.troops, GiftTier::Large => self.cfg.gifts.large.troops };
                let initials: String = user.name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
                self.thanks = Some(Thanks {
                    start: now,
                    name: user.name.clone(),
                    initials: if initials.is_empty() { "?".to_string() } else { initials },
                    gift_name: gift_name.clone(),
                    troops: tier_troops.round() as i64,
                    state_name: info.name.clone(),
                    accent: rgb(info.color[0], info.color[1], info.color[2]),
                    seed: hash_str(&user.id),
                    avatar: user.avatar.clone().filter(|u| u.starts_with("http")),
                });
                continue;
            }
            let toast = match pop {
                Popup::Join { user, state, claimed, troops, .. } => {
                    if *claimed { self.audio.play_throttled(Sound::JoinClaimed, 0.70, now, 80); }
                    else { self.audio.play_throttled(Sound::Join, 0.55, now, 35); }
                    let s = &self.map.states[*state];
                    if *claimed {
                        let line = format!("{} has joined the fight!", s.name);
                        self.audio.narrate(&line, now);
                    }
                    Toast {
                        start: now, name: user.name.clone(),
                        big: if *claimed { format!("{} JOINS!", s.name.to_uppercase()) } else { format!("{} +{}", s.name.to_uppercase(), fmt_num(*troops as i64)) },
                        accent: rgb(s.color[0], s.color[1], s.color[2]), seed: hash_str(&user.id),
                        avatar: user.avatar.clone().filter(|u| u.starts_with("http")),
                    }
                }
                Popup::Gift { user, tier, gift_name, state, action, banked, .. } => {
                    if *banked { self.audio.play_throttled(Sound::GiftBanked, 0.55, now, 80); }
                    else {
                        match tier {
                            GiftTier::Small => self.audio.play(Sound::GiftSmall, 0.72),
                            GiftTier::Medium => self.audio.play(Sound::GiftMedium, 0.80),
                            GiftTier::Large => self.audio.play(Sound::GiftLarge, 0.92),
                        }
                    }
                    let sname = state.map(|i| self.map.states[i].name.to_uppercase()).unwrap_or_default();
                    let tier_troops = match tier { GiftTier::Small => self.cfg.gifts.small.troops, GiftTier::Medium => self.cfg.gifts.medium.troops, GiftTier::Large => self.cfg.gifts.large.troops };
                    let big = if *banked {
                        "GIFT SAVED FOR LATER".to_string()
                    } else {
                        match action.as_str() {
                            "revive" => format!("{sname} REVIVES!"),
                            "shieldJet" => format!("{sname} SHIELD + JET"),
                            "shield" => format!("{sname} SHIELD WALL UP"),
                            "nukeBlock" => format!("{sname} BLOCKS THE NUKE"),
                            "nuke" => format!("{sname} LAUNCHES A NUKE"),
                            _ => format!("{sname} +{} TROOPS", fmt_num(tier_troops.round() as i64)),
                        }
                    };
                    let accent = match (state, tier) {
                        (Some(i), _) => { let s = &self.map.states[*i]; rgb(s.color[0], s.color[1], s.color[2]) }
                        (None, GiftTier::Small) => EMBER, (None, GiftTier::Medium) => CYAN, (None, GiftTier::Large) => GOLD,
                    };
                    Toast { start: now, name: format!("{} sent {}", user.name, gift_name), big, accent, seed: hash_str(&user.id), avatar: user.avatar.clone().filter(|u| u.starts_with("http")) }
                }
                Popup::Notice { text, user, state } => {
                    // Heart milestones also emit a Milestone event; only play this ping for other notices.
                    if user.is_some() { self.audio.play_throttled(Sound::Notice, 0.50, now, 80); }
                    let accent = state.map(|i| { let s = &self.map.states[i]; rgb(s.color[0], s.color[1], s.color[2]) }).unwrap_or(DIM);
                    // Heart milestone notices arrive as "100 hearts! Texas +100 troops."; split them
                    // into a headline and a big line so they stack like every other toast.
                    let (name, big) = if user.is_none() {
                        match text.split_once('!') {
                            Some((head, tail)) if !tail.trim().is_empty() => (format!("{}!", head.trim()), tail.trim().to_uppercase()),
                            _ => (String::new(), text.to_uppercase()),
                        }
                    } else {
                        (user.as_ref().map(|u| u.name.clone()).unwrap_or_default(), text.to_uppercase())
                    };
                    Toast { start: now, name, big, accent, seed: user.as_ref().map(|u| hash_str(&u.id)).unwrap_or(1), avatar: user.as_ref().and_then(|u| u.avatar.clone()).filter(|u| u.starts_with("http")) }
                }
            };
            self.toasts.push(toast);
        }
        if self.toasts.len() > 8 { let n = self.toasts.len() - 8; self.toasts.drain(..n); }
        self.toasts.retain(|t| (now - t.start) < 4400);
        // Keep only the newest four so the stack cannot run down the map.
        if self.toasts.len() > 4 { let n = self.toasts.len() - 4; self.toasts.drain(..n); }

        // Feed "new" tracking for the slide-in animation.
        for item in &snap.feed {
            if self.feed_ids_seen.insert(item.id) { self.feed_slide.insert(item.id, now); }
        }
        if self.feed_slide.len() > 80 {
            let keep: HashSet<u64> = snap.feed.iter().map(|f| f.id).collect();
            self.feed_slide.retain(|k, _| keep.contains(k));
        }
    }

    fn camera_target(&self, snap: &Snapshot) -> Cam {
        let Some(f) = &snap.featured else { return Cam { x: self.map.width / 2.0, y: self.map.height / 2.0, z: 1.0 }; };
        let tp = self.map.counties[f.target_cell].c;
        let op = self.map.counties[f.origin_cell].c;
        let z = if f.neutral { 1.4 } else { 1.62 };
        let margin = 26.0;
        // Visible world half extents for this zoom, using the same base scale as CamView.
        let base_scale = (MAP_W / self.map.width).min(MAP_H / self.map.height);
        let hw = (MAP_W / base_scale) * 0.5 / z;
        let hh = (MAP_H / base_scale) * 0.5 / z;
        let x = ((tp[0] + op[0]) * 0.5).clamp(hw - margin, self.map.width - hw + margin).clamp(0.0, self.map.width);
        let y = ((tp[1] + op[1]) * 0.5).clamp(hh - margin, self.map.height - hh + margin).clamp(0.0, self.map.height);
        Cam { x, y, z }
    }

    /// Object-safe-free entry point from eframe.
    pub fn frame(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        ctx.request_repaint();
        let now = unix_ms();

        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Inbound::Action(v) => { self.game.action(&v, now); }
                Inbound::Skip => { self.game.skip_phase(now); }
            }
        }
        self.game.tick(now);
        if let Some(demo) = &mut self.demo { demo.tick(now, &mut self.game); }
        if now - self.last_wins_check > 5000 {
            self.last_wins_check = now;
            self.wins.ensure_today(&mut self.game);
        }
        self.wins.save_if_changed(&self.game.wins);
        let snap = self.game.snapshot(now);
        if self.last_api == 0 { self.last_api = now - 1000; }
        if now - self.last_api >= 125 {
            self.last_api = now;
            if let Ok(mut slot) = self.shared.state_json.lock() {
                if let Ok(json) = serde_json::to_string(&snap) { *slot = json; }
            }
        }
        self.ingest(&snap, now);

        // Camera: ease toward the featured fight.
        let target = self.camera_target(&snap);
        let dt = clamp_f32((now - self.last_now) as f32 / 1000.0, 0.0, 0.25);
        self.last_now = now;
        if !self.cam_ready { self.cam = target; self.cam_ready = true; }
        else {
            let k = 1.0 - (-dt * 2.6).exp();
            self.cam.x += (target.x - self.cam.x) * k;
            self.cam.y += (target.y - self.cam.y) * k;
            self.cam.z += (target.z - self.cam.z) * k;
        }

        self.gpu.render(&snap.owners, &snap.states, &self.map, self.cam.x, self.cam.y, self.cam.z);
        let td = Instant::now();
        self.draw(ctx, &snap, now);
        let draw_ms = td.elapsed().as_secs_f64() * 1000.0;
        self.last_tick_cpu_ms = t0.elapsed().as_secs_f32() * 1000.0;

        if let Some(b) = &mut self.bench {
            b.frames += 1; b.cpu_ms_total += t0.elapsed().as_secs_f64() * 1000.0; b.draw_ms_total += draw_ms;
            if b.frames == b.target {
                let elapsed = b.started.elapsed().as_secs_f64();
                println!("bench: {} frames in {:.2}s ({:.1} fps incl. vsync), update+cpu avg {:.2} ms, draw avg {:.2} ms",
                    b.frames, elapsed, b.frames as f64 / elapsed.max(0.001), b.cpu_ms_total / b.frames as f64, b.draw_ms_total / b.frames as f64);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        // Optional screenshot hook (headless visual regression / docs).
        if let Some(shot) = &self.shot {
            if !self.shot_sent && self.started.elapsed().as_secs_f32() >= shot.delay {
                self.shot_sent = true;
                let ud = UserData::default();
                if shot.mode == ShotMode::Map {
                    // Native map-only capture is produced by the offscreen GPU target; in window mode we grab the full frame.
                }
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(ud));
            }
        }
        if self.shot_saved {
            if let Some(shot) = &self.shot {
                if shot.exit_after { ctx.send_viewport_cmd(ViewportCommand::Close); }
            }
        }
    }
}

fn hash_str(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for b in s.bytes() { h ^= b as u32; h = h.wrapping_mul(16777619); }
    h
}

/// Truncate a display name to `max` characters (ellipsis included), as used on gift banners.
fn truncate_name(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max.saturating_sub(1)).collect::<String>() + "…" }
}

pub fn save_shot(path: &str, img: &egui::ColorImage) {
    let [w, h] = img.size;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for px in &img.pixels { rgba.extend_from_slice(&[px.r(), px.g(), px.b(), px.a()]); }
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() { let _ = std::fs::create_dir_all(parent); }
    }
    match image::save_buffer(path, &rgba, w as u32, h as u32, image::ColorType::Rgba8) {
        Ok(_) => println!("screenshot saved: {path} ({w}x{h})"),
        Err(e) => eprintln!("screenshot save failed: {e}"),
    }
}

impl eframe::App for TerritoryWarsApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.012, 0.018, 0.034, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Save a screenshot when eframe delivers one.
        let shots: Vec<egui::ColorImage> = ctx.input(|i| {
            i.events.iter().filter_map(|e| match e { egui::Event::Screenshot { image, .. } => Some((**image).clone()), _ => None }).collect()
        });
        if !shots.is_empty() {
            if let Some(shot) = &self.shot {
                save_shot(&shot.path, &shots[0]);
                self.shot_saved = true;
            }
        }
        self.frame(ctx, frame);
    }
}

// ================================================================================================
// Painting
// ================================================================================================
impl TerritoryWarsApp {
    fn state_color(&self, i: usize) -> Color32 {
        self.map.states.get(i).map(|s| rgb(s.color[0], s.color[1], s.color[2])).unwrap_or(EMBER)
    }

    fn draw(&mut self, ctx: &egui::Context, snap: &Snapshot, now: i64) {
        let screen = ctx.screen_rect();
        let s = (screen.width() / STAGE_W).min(screen.height() / STAGE_H).max(0.05);
        let size = Vec2::new(STAGE_W * s, STAGE_H * s);
        let origin = screen.center() - size * 0.5;
        let stage = Rect::from_min_size(origin, size);
        let g = Geo { ox: origin.x, oy: origin.y, s };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("cc-stage")));

        self.draw_backdrop(&painter, g, stage);
        let sp = painter.with_clip_rect(stage.intersect(screen));
        self.draw_header(&sp, g, snap, now);
        self.draw_legend(&sp, g);
        self.draw_matchup(&sp, g, snap, now);
        self.draw_map(ctx, &sp, g, snap, now);
        self.draw_dashboard(&sp, g, snap, now);
        self.draw_ticker(&sp, g, snap, now);
    }

    fn draw_backdrop(&self, p: &Painter, _g: Geo, stage: Rect) {
        // The tactical grid belongs to the map panel only; everywhere else the app sits on plain black.
        p.rect_filled(stage, CornerRadius::ZERO, Color32::BLACK);
    }

    fn draw_header(&self, p: &Painter, g: Geo, snap: &Snapshot, now: i64) {
        // Top banner: the one thing every viewer should read first.
        let banner = g.rect(22.0, 16.0, 1036.0, 96.0);
        let pulse = 0.5 + 0.5 * ((now as f32 / 1000.0 * 1.8).sin() * 0.5 + 0.5);
        p.rect_filled(banner.translate(Vec2::new(0.0, 3.0 * g.s)), g.cr(22.0), a(Color32::BLACK, 0.22));
        p.rect_filled(banner, g.cr(22.0), mix(PANEL, EMBER, 0.11));
        p.rect_stroke(banner, g.cr(22.0), Stroke::new((1.5 * g.s).max(1.0), a(EMBER, 0.42 + 0.22 * pulse)), StrokeKind::Inside);
        // Thin inner top highlight for a raised, glassy edge.
        p.line_segment([g.pt(48.0, 19.0), g.pt(1032.0, 19.0)], Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.10)));

        let size = 58.0;
        let parts: [(&str, Color32); 3] = [("Comment your ", INK), ("State", GOLD), (" to join", INK)];
        let widths: Vec<f32> = parts.iter().map(|(t, _)| measure(p, t, F_T7, size, g)).collect();
        let total: f32 = widths.iter().sum();
        let mut x = 540.0 - total * 0.5;
        for ((t, col), w) in parts.iter().zip(widths.iter()) {
            txt(p, g, x, 16.0 + 48.0, Align2::LEFT_CENTER, t, F_T7, size, *col);
            x += *w;
        }

        // Open status row: no boxes, big type, and just enough height to stay readable on a phone.
        let ry = 260.0;
        // Left: round and phase.
        let big_round = format!("ROUND {}", snap.round_no);
        txt(p, g, 22.0, ry + 38.0, Align2::LEFT_CENTER, &big_round, F_B8, 44.0, INK);
        let rw = measure(p, &big_round, F_B8, 44.0, g);
        let (phase_label, phase_col) = match snap.phase {
            Phase::Mustering => ("MUSTERING", CYAN),
            Phase::Battle => ("BATTLE", GOLD),
            Phase::Ended => ("PODIUM", EMBER),
        };
        txt(p, g, 22.0 + rw + 14.0, ry + 38.0, Align2::LEFT_CENTER, phase_label, F_B8, 29.0, phase_col);

        // Center: clock.
        let (label, col) = match snap.phase {
            Phase::Mustering => ("OPENING BELL", INK),
            Phase::Battle => ("TIME LEFT", MUTED),
            Phase::Ended => ("NEXT ROUND", MUTED),
        };
        let soft = mix(MUTED, INK, 0.35);
        txt(p, g, 540.0, ry + 9.5, Align2::CENTER_CENTER, label, F_B8, 20.0, soft);
        let clock_col = if snap.phase == Phase::Battle && snap.phase_remaining_ms <= 10_000 { GOLD } else { col };
        txt(p, g, 540.0, ry + 45.0, Align2::CENTER_CENTER, &fmt_clock(snap.phase_remaining_ms), F_T7, 60.0, clock_col);

        // Right: hearts and progress.
        let right = 1058.0;
        let left_g = right - 210.0;
        txt(p, g, left_g, ry + 9.5, Align2::LEFT_CENTER, "LIKES", F_B8, 21.0, soft);
        let per_like = snap.likes.per_like as i64;
        txt(p, g, right, ry + 9.5, Align2::RIGHT_CENTER, &format!("+{} TROOP{} EACH", fmt_num(per_like), if per_like == 1 { "" } else { "S" }), F_B8, 21.0, mix(GOLD, INK, 0.35));
        let total_s = fmt_num(snap.likes.total as i64);
        let nw = measure(p, &total_s, F_T7, 58.0, g);
        txt(p, g, right, ry + 42.0, Align2::RIGHT_CENTER, &total_s, F_T7, 58.0, INK);
        let hx = right - nw - 24.0;
        let hy = ry + 41.0;
        let hc = rgb(255, 99, 99);
        p.circle_filled(g.pt(hx - 7.8, hy - 5.0), 8.4 * g.s, hc);
        p.circle_filled(g.pt(hx + 7.8, hy - 5.0), 8.4 * g.s, hc);
        p.add(Shape::convex_polygon(vec![g.pt(hx - 15.6, hy), g.pt(hx + 15.6, hy), g.pt(hx, hy + 16.0)], hc, Stroke::NONE));
        let bar = g.rect(right - 210.0, ry + 64.0, 210.0, 6.0);
        p.rect_filled(bar, g.cr(4.0), a(Color32::WHITE, 0.10));
        let frac = if snap.likes.every > 0 { (snap.likes.meter as f32 / snap.likes.every as f32).clamp(0.0, 1.0) } else { 0.0 };
        if frac > 0.0 {
            let fill = Rect::from_min_size(bar.min, Vec2::new(bar.width() * frac, bar.height()));
            p.rect_filled(fill, g.cr(4.0), GOLD);
        }
        // Faint dividers group the three readouts without drawing boxes.
        for dx in [342.0_f32, 738.0] {
            p.line_segment([g.pt(dx, ry + 8.0), g.pt(dx, ry + 64.0)], Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.10)));
        }
    }

    fn draw_matchup(&self, p: &Painter, g: Geo, snap: &Snapshot, now: i64) {
        let y0 = MATCH_Y;
        let r = g.rect(22.0, y0, 1036.0, MATCH_H);
        panel(p, g, r, a(rgb(14, 22, 40), 0.94), 22.0, a(Color32::WHITE, 0.09));

        let Some(f) = &snap.featured else {
            let (title, sub, tcol) = match snap.phase {
                Phase::Mustering => ("THE MAP IS WIDE OPEN".to_string(), "Join now and your troops will be ready when the battle starts.".to_string(), INK),
                Phase::Battle => ("THE BATTLE FOR THE MAP IS UNDERWAY".to_string(), "Armies are marching. Watch the counties change hands.".to_string(), INK),
                Phase::Ended => {
                    if let Some(res) = &snap.round_result {
                        if res.winner >= 0 {
                            let n = self.map.states[res.winner as usize].name.to_uppercase();
                            (format!("{n} TAKES THE MAP"), "The next war starts in a moment.".to_string(), self.state_color(res.winner as usize))
                        } else { ("NO LAND CLAIMED".to_string(), "The next war starts in a moment.".to_string(), INK) }
                    } else { ("ROUND COMPLETE".to_string(), "The next war starts in a moment.".to_string(), INK) }
                }
            };
            txt(p, g, 540.0, y0 + 48.0, Align2::CENTER_CENTER, &title, F_T6, 46.0, tcol);
            txt(p, g, 540.0, y0 + 92.0, Align2::CENTER_CENTER, &sub, F_B6, 19.0, MUTED);
            return;
        };
        let atk = &self.map.states[f.attacker];
        let ac = self.state_color(f.attacker);
        let (dname, dcol) = if f.defender >= 0 {
            let di = f.defender as usize;
            (self.map.states[di].name.clone(), self.state_color(di))
        } else {
            (self.map.states[f.target_state].name.clone(), rgb(176, 188, 205))
        };
        let cx = 540.0;

        // Diagonal split: attacker colour on the left, defender colour on the right, both very quiet.
        let split_top = cx + 46.0;
        let split_bot = cx - 46.0;
        let inner = r.shrink(1.0 * g.s);
        let cp = p.with_clip_rect(inner);
        let left_poly = vec![inner.left_top(), g.pt(split_top, y0), g.pt(split_bot, y0 + MATCH_H), inner.left_bottom()];
        let right_poly = vec![g.pt(split_top, y0), inner.right_top(), inner.right_bottom(), g.pt(split_bot, y0 + MATCH_H)];
        cp.add(Shape::convex_polygon(left_poly, a(mix(ac, INK, 0.10), 0.14), Stroke::NONE));
        cp.add(Shape::convex_polygon(right_poly, a(mix(dcol, INK, 0.10), 0.14), Stroke::NONE));
        p.line_segment([g.pt(split_top, y0 + 1.0), g.pt(split_bot, y0 + MATCH_H - 1.0)], Stroke::new((1.4 * g.s).max(1.0), a(mix(mix(ac, dcol, 0.5), INK, 0.25), 0.30)));

        // Role words live in the background: very large and barely there.
        txt(p, g, 48.0, y0 + 62.0, Align2::LEFT_CENTER, "ATTACKER", F_T7, 112.0, a(mix(ac, INK, 0.45), 0.09));
        txt(p, g, 1032.0, y0 + 62.0, Align2::RIGHT_CENTER, "DEFENDER", F_T7, 112.0, a(mix(dcol, INK, 0.45), 0.09));

        // Main content: state names and troop counts, no tiny labels.
        let atk_name = fit_text(p, &atk.name.to_uppercase(), F_T6, 64.0, g, 430.0);
        txt_outlined(p, g, 42.0, y0 + 38.0, Align2::LEFT_CENTER, &atk_name, F_T6, 64.0, Color32::BLACK, Color32::WHITE, 2.4);
        txt(p, g, 42.0, y0 + 94.0, Align2::LEFT_CENTER, &fmt_num(f.troops_a), F_T6, 46.0, INK);

        let def_name = fit_text(p, &dname.to_uppercase(), F_T6, 64.0, g, 430.0);
        txt_outlined(p, g, 1038.0, y0 + 38.0, Align2::RIGHT_CENTER, &def_name, F_T6, 64.0, Color32::BLACK, Color32::WHITE, 2.4);
        txt(p, g, 1038.0, y0 + 94.0, Align2::RIGHT_CENTER, &fmt_num(f.troops_d), F_T6, 46.0, INK);

        // VS in the middle, bright against the split.
        txt(p, g, cx, y0 + 62.0, Align2::CENTER_CENTER, "VS", F_T7, 78.0, INK);

        // Progress bar.
        let bar = g.rect(42.0, y0 + 116.0, 996.0, 5.0);
        p.rect_filled(bar, g.cr(4.0), a(Color32::WHITE, 0.09));
        let frac = f.progress.clamp(0.0, 1.0);
        if frac > 0.001 {
            let fill = Rect::from_min_size(bar.min, Vec2::new(bar.width() * frac.max(0.02), bar.height()));
            p.rect_filled(fill, g.cr(4.0), ac);
        }
        let _ = now;
    }

    // ---- dashboard ---------------------------------------------------------------------------
    fn draw_dashboard(&self, p: &Painter, g: Geo, snap: &Snapshot, now: i64) {
        // Bottom section: taller type, fewer sub-labels, and 212px less overall height than before.
        let board_h = DASH_H - 10.0 - 92.0;
        let board = g.rect(22.0, DASH_Y, 513.0, board_h);
        panel(p, g, board, a(PANEL, 0.94), 22.0, a(Color32::WHITE, 0.09));
        txt(p, g, 22.0 + 16.0, DASH_Y + 11.0 + 14.0, Align2::LEFT_CENTER, "TOP 5", F_B8, 30.0, INK);
        let tw = measure(p, "TOP 5", F_B8, 30.0, g);
        txt(p, g, 22.0 + 16.0 + tw + 10.0, DASH_Y + 11.0 + 17.0, Align2::LEFT_CENTER, "BY LAND", F_B6, 20.0, MUTED);
        txt(p, g, 22.0 + 513.0 - 16.0, DASH_Y + 11.0 + 15.0, Align2::RIGHT_CENTER, "COUNTIES", F_M4, 12.5, a(MUTED, 0.85));
        let hy = DASH_Y + 11.0 + 28.0 + 9.0;
        p.line_segment([g.pt(22.0 + 16.0, hy), g.pt(22.0 + 513.0 - 16.0, hy)], Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.09)));

        let mut rows: Vec<usize> = snap.states.iter().filter(|s| s.land > 0 && s.joined && s.alive).map(|s| s.i).collect();
        rows.sort_by(|&x, &y| {
            let (a, b) = (&snap.states[x], &snap.states[y]);
            b.land.cmp(&a.land).then(b.troops.cmp(&a.troops))
        });
        rows.truncate(5);
        let max_land = rows.first().map(|&i| snap.states[i].land).unwrap_or(1).max(1);
        let top = hy + 8.0;
        let gap = 6.0;
        let row_h = (board_h - (top - DASH_Y) - 10.0 - gap * 4.0) / 5.0;
        for k in 0..5 {
            let ry = top + k as f32 * (row_h + gap);
            let rr = g.rect(22.0 + 12.0, ry, 513.0 - 24.0, row_h);
            if let Some(&si) = rows.get(k) {
                let st = &snap.states[si];
                let info = &self.map.states[si];
                let col = rgb(info.color[0], info.color[1], info.color[2]);
                let lead = k == 0;
                let bg = mix(PANEL, col, if lead { 0.155 } else { 0.085 });
                p.rect_filled(rr, g.cr(14.0), bg);
                p.rect_stroke(rr, g.cr(14.0), Stroke::new((1.0 * g.s).max(1.0), a(col, if lead { 0.55 } else { 0.28 })), StrokeKind::Inside);
                let cy = ry + row_h * 0.5;
                txt(p, g, 22.0 + 12.0 + 26.0, cy - 1.0, Align2::CENTER_CENTER, &format!("{}", k + 1), F_T5, 50.0, a(col, 0.92));
                p.circle_filled(g.pt(22.0 + 12.0 + 60.0, cy), 7.0 * g.s, col);
                let info_x = 22.0 + 12.0 + 76.0;
                let right = 22.0 + 12.0 + 513.0 - 24.0 - 12.0;
                let avail = (right - 100.0) - info_x;
                txt(p, g, info_x, cy, Align2::LEFT_CENTER, &fit_text(p, &info.name.to_uppercase(), F_B8, 37.0, g, avail.max(80.0)), F_B8, 37.0, INK);
                txt(p, g, right, cy, Align2::RIGHT_CENTER, &fmt_num(st.land as i64), F_T6, 54.0, INK);
                let bw = (rr.width() - 2.0 * g.s) * (st.land as f32 / max_land as f32).clamp(0.02, 1.0);
                let bar = Rect::from_min_size(Pos2::new(rr.min.x + 1.0 * g.s, rr.max.y - 4.0 * g.s), Vec2::new(bw.max(3.0 * g.s), 2.5 * g.s));
                p.rect_filled(bar, g.cr(2.0), col);
            } else {
                p.rect_filled(rr, g.cr(14.0), a(Color32::WHITE, 0.022));
                p.rect_stroke(rr, g.cr(14.0), Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.07)), StrokeKind::Inside);
                let cy = ry + row_h * 0.5;
                txt(p, g, 22.0 + 12.0 + 26.0, cy - 1.0, Align2::CENTER_CENTER, &format!("{}", k + 1), F_T5, 50.0, a(DIM, 0.55));
                txt(p, g, 22.0 + 12.0 + 76.0, cy - 12.0, Align2::LEFT_CENTER, "OPEN SLOT", F_B8, 31.0, a(MUTED, 0.55));
                txt(p, g, 22.0 + 12.0 + 76.0, cy + 17.0, Align2::LEFT_CENTER, "Comment a state to claim it", F_M4, 13.5, a(DIM, 0.75));
            }
        }

        // Wins today.
        let wins_h = 92.0;
        let wins = g.rect(22.0, DASH_Y + board_h + 10.0, 513.0, wins_h);
        panel(p, g, wins, a(PANEL, 0.94), 22.0, a(Color32::WHITE, 0.09));
        let wins_y = (wins.min.y - g.oy) / g.s;
        txt(p, g, 22.0 + 16.0, wins_y + 11.0 + 12.0, Align2::LEFT_CENTER, "WINS TODAY", F_B8, 23.0, INK);
        txt(p, g, 22.0 + 513.0 - 16.0, wins_y + 11.0 + 13.0, Align2::RIGHT_CENTER, &format!("ROUND {}", snap.round_no), F_M4, 11.5, a(MUTED, 0.85));
        let wy = wins_y + 11.0 + 24.0 + 8.0;
        p.line_segment([g.pt(22.0 + 16.0, wy), g.pt(22.0 + 513.0 - 16.0, wy)], Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.09)));
        if snap.wins_today.is_empty() {
            txt(p, g, 22.0 + 256.5, wins_y + 64.0, Align2::CENTER_CENTER, "No winners yet. First round is wide open.", F_B6, 21.0, a(MUTED, 0.85));
        } else {
            let mut x = 22.0 + 16.0;
            let y = wy + 7.0;
            for w in &snap.wins_today {
                let info = &self.map.states[w.state];
                let col = rgb(info.color[0], info.color[1], info.color[2]);
                let ab = &info.abbr;
                let cnt = format!("×{}", w.wins);
                let tw = measure(p, ab, F_B8, 21.0, g) + 13.0 + measure(p, &cnt, F_T6, 25.0, g);
                let cw = 10.0 + 10.0 + 8.0 + tw + 10.0;
                if x + cw > 22.0 + 513.0 - 16.0 { break; }
                let chip = g.rect(x, y, cw, 34.0);
                p.rect_filled(chip, g.cr(11.0), a(col, 0.13));
                p.rect_stroke(chip, g.cr(11.0), Stroke::new((1.0 * g.s).max(1.0), a(col, 0.46)), StrokeKind::Inside);
                p.circle_filled(g.pt(x + 10.0 + 5.0, y + 17.0), 5.0 * g.s, col);
                txt(p, g, x + 10.0 + 10.0 + 8.0, y + 16.0, Align2::LEFT_CENTER, ab, F_B8, 21.0, INK);
                let abw = measure(p, ab, F_B8, 21.0, g);
                txt(p, g, x + 10.0 + 10.0 + 8.0 + abw + 6.0, y + 16.0, Align2::LEFT_CENTER, &cnt, F_T6, 25.0, GOLD);
                x += cw + 8.0;
            }
        }

        // Right column: event feed, full column, big type and no timestamp gutter.
        let feed = g.rect(545.0, DASH_Y, 513.0, DASH_H);
        panel(p, g, feed, a(PANEL, 0.94), 22.0, a(Color32::WHITE, 0.09));
        let header_y = DASH_Y + 11.0 + 14.0;
        txt(p, g, 545.0 + 16.0, header_y, Align2::LEFT_CENTER, "EVENT FEED", F_B8, 30.0, INK);
        let pulse = 0.55 + 0.45 * ((now as f32 / 1000.0 * 4.0).sin() * 0.5 + 0.5);
        let live_w = measure(p, "LIVE", F_M7, 12.5, g);
        let live_x = 545.0 + 513.0 - 16.0;
        p.circle_filled(g.pt(live_x - live_w - 11.0, header_y), 4.2 * g.s, a(CYAN, pulse));
        txt(p, g, live_x, header_y, Align2::RIGHT_CENTER, "LIVE", F_M7, 12.5, a(CYAN, 0.95));
        let fhy = DASH_Y + 11.0 + 28.0 + 9.0;
        p.line_segment([g.pt(545.0 + 16.0, fhy), g.pt(545.0 + 513.0 - 16.0, fhy)], Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.09)));
        let mut fy = fhy + 10.0;
        if snap.feed.is_empty() {
            txt(p, g, 545.0 + 256.5, fhy + 150.0, Align2::CENTER_CENTER, "The feed lights up when the war begins.", F_B6, 26.0, a(MUTED, 0.8));
        }
        let row_h = 94.0;
        let feed_rows = (((DASH_H - (fhy - DASH_Y) - 18.0) / row_h).floor() as usize).max(1);
        let text_x = 545.0 + 40.0;
        let max_w = 545.0 + 513.0 - 16.0 - text_x;
        for item in snap.feed.iter().take(feed_rows) {
            let started = self.feed_slide.get(&item.id).copied().unwrap_or(now - 1000);
            let k = smooth((now - started) as f32 / 220.0);
            let dy = (1.0 - k) * 14.0;
            let col = item.state.map(|i| self.state_color(i)).unwrap_or(CYAN);
            let lines = wrap_lines(p, &item.text, F_B6, 36.0, g, max_w, 2);
            let two = lines.len() > 1;
            p.circle_filled(g.pt(545.0 + 19.0, fy + row_h * 0.5 + dy), 7.0 * g.s, a(col, 0.55 + 0.45 * k));
            let text_col = if item.kind == "eliminate" { rgb(255, 154, 140) } else if item.kind == "win" { GOLD } else { INK };
            for (li, line) in lines.iter().enumerate() {
                let ly = if two { fy + 24.0 + li as f32 * 42.0 } else { fy + row_h * 0.5 };
                txt(p, g, text_x, ly + dy, Align2::LEFT_CENTER, line, F_B6, 36.0, a(text_col, k));
            }
            fy += row_h;
        }
    }

    /// Legend entries built from config: icon, title and the icon's own colour. No descriptions.
    fn legend_rows(&self) -> Vec<(Color32, String, u8)> {
        let g_cfg = &self.cfg.gifts;
        let like_each = self.cfg.likes.troops_per_like.round().max(0.0) as i64;
        let heart = rgb(255, 99, 99);
        let mut rows: Vec<(Color32, String, u8)> = Vec::new();
        rows.push((heart, format!("{} TROOP{}", fmt_num(like_each), if like_each == 1 { "" } else { "S" }), 0));
        for m in &self.cfg.likes.heart_milestones {
            let kind = m.kind.to_ascii_lowercase();
            if kind == "nuke" || kind == "jet" {
                rows.push((heart, format!("{} {}", fmt_num(m.every as i64), if kind == "nuke" { "NUKE" } else { "JET STRIKE" }), 0));
            } else {
                rows.push((heart, format!("{} TROOPS", fmt_num(m.amount.round() as i64)), 0));
            }
        }
        let gift_name_of = |names: &[String], fallback: &str| -> String { names.first().cloned().unwrap_or_else(|| fallback.to_string()) };
        let _ = gift_name_of(&g_cfg.small.names, "Small gift");
        rows.push((rgb(236, 76, 122), "REVIVE A STATE".to_string(), 1));
        rows.push((CYAN, "JET STRIKE".to_string(), 2));
        rows.push((GOLD, "NUKE OR COUNTER".to_string(), 3));
        rows.truncate(6);
        rows
    }

    /// Borderless legend under the banner: 2 rows of 3 icon-plus-title entries with big type.
    fn draw_legend(&self, p: &Painter, g: Geo) {
        let rows = self.legend_rows();
        let cols = 3usize;
        let col_w = 1036.0 / cols as f32;
        let row_h = 60.0;
        for (i, (col, title, icon)) in rows.iter().enumerate() {
            let cx = 22.0 + (i % cols) as f32 * col_w;
            let y0 = 116.0 + (i / cols) as f32 * row_h;
            draw_key_icon(p, g, g.pt(cx + 24.0, y0 + 30.0), 14.0 * g.s, *col, *icon);
            txt(p, g, cx + 58.0, y0 + 30.0, Align2::LEFT_CENTER, title, F_B8, 42.0, INK);
        }
    }

    fn draw_ticker(&self, p: &Painter, g: Geo, snap: &Snapshot, now: i64) {
        let r = g.rect(22.0, 1866.0, 1036.0, 40.0);
        let cp = p.with_clip_rect(r);
        let mut line = String::new();
        for item in snap.feed.iter().take(5) { line.push_str(&item.text); line.push_str("   •   "); }
        if line.is_empty() { line.push_str("Comment your state to join the war. Keep commenting your state to rally 50 hearts of troops each time.   •   "); }
        let w = measure(&cp, &line, F_B6, 18.0, g);
        let gap = 80.0;
        let cycle = w + gap;
        let speed = 52.0; // stage px per second
        let off = ((now as f64 / 1000.0 * speed as f64) % cycle as f64) as f32;
        let base_x = 22.0 - off;
        let y = 1866.0 + 19.0;
        let mut x = base_x;
        while x < 22.0 + 1036.0 {
            txt(&cp, g, x, y, Align2::LEFT_CENTER, &line, F_B6, 18.0, a(MUTED, 0.88));
            x += cycle;
        }
        // Fade the edges into the backdrop.
        let bgc = rgb(8, 13, 25);
        for k in 0..12 {
            let t = k as f32 / 12.0;
            let w_edge = 26.0;
            let col = a(bgc, t * t);
            p.rect_filled(g.rect(22.0 + k as f32 * (w_edge / 12.0), 1866.0, w_edge / 12.0 + 0.6, 40.0), CornerRadius::ZERO, col);
            p.rect_filled(g.rect(1058.0 - (k as f32 + 1.0) * (w_edge / 12.0), 1866.0, w_edge / 12.0 + 0.6, 40.0), CornerRadius::ZERO, col);
        }
        let _ = t_fade_unused();
    }
}

fn t_fade_unused() {}

fn draw_key_icon(p: &Painter, _g: Geo, c: Pos2, u: f32, col: Color32, icon: u8) {
    match icon {
        0 => {
            // heart
            let hc = col;
            p.circle_filled(Pos2::new(c.x - 0.42 * u, c.y - 0.26 * u), 0.46 * u, hc);
            p.circle_filled(Pos2::new(c.x + 0.42 * u, c.y - 0.26 * u), 0.46 * u, hc);
            filled_poly(p, vec![Pos2::new(c.x - 0.86 * u, c.y - 0.03 * u), Pos2::new(c.x + 0.86 * u, c.y - 0.03 * u), Pos2::new(c.x, c.y + 0.82 * u)], hc, Stroke::NONE);
        }
        1 => {
            // rose (revive)
            for k in 0..3 {
                let ang = k as f32 * std::f32::consts::TAU / 3.0 - 0.5;
                p.circle_filled(Pos2::new(c.x + ang.cos() * 0.38 * u, c.y - 0.18 * u + ang.sin() * 0.32 * u), 0.42 * u, a(col, 0.85));
            }
            p.circle_filled(Pos2::new(c.x, c.y - 0.16 * u), 0.29 * u, mix(col, INK, 0.38));
            p.line_segment([Pos2::new(c.x, c.y + 0.18 * u), Pos2::new(c.x + 0.08 * u, c.y + 0.95 * u)], Stroke::new((0.15 * u).max(1.0), rgb(92, 196, 112)));
            filled_poly(p, vec![Pos2::new(c.x + 0.08 * u, c.y + 0.58 * u), Pos2::new(c.x + 0.64 * u, c.y + 0.36 * u), Pos2::new(c.x + 0.5 * u, c.y + 0.76 * u)], a(rgb(92, 196, 112), 0.95), Stroke::NONE);
        }
        2 => {
            // origami paper crane (jet strike)
            let wing_hi = mix(col, INK, 0.55);
            let wing_mid = mix(col, INK, 0.22);
            filled_poly(p, vec![Pos2::new(c.x - 0.2 * u, c.y + 0.05 * u), Pos2::new(c.x + 0.1 * u, c.y - 1.0 * u), Pos2::new(c.x + 0.28 * u, c.y + 0.08 * u)], a(wing_hi, 0.92), Stroke::new((0.12 * u).max(1.0), col));
            filled_poly(p, vec![Pos2::new(c.x - 0.2 * u, c.y + 0.1 * u), Pos2::new(c.x - 0.95 * u, c.y + 0.62 * u), Pos2::new(c.x + 0.25 * u, c.y + 0.44 * u)], a(wing_mid, 0.9), Stroke::new((0.12 * u).max(1.0), col));
            filled_poly(p, vec![Pos2::new(c.x - 0.28 * u, c.y + 0.12 * u), Pos2::new(c.x + 0.72 * u, c.y + 0.02 * u), Pos2::new(c.x + 0.3 * u, c.y + 0.48 * u)], col, Stroke::new((0.1 * u).max(1.0), a(mix(col, INK, 0.4), 0.9)));
            // neck and head
            p.line_segment([Pos2::new(c.x + 0.66 * u, c.y + 0.04 * u), Pos2::new(c.x + 1.18 * u, c.y - 0.84 * u)], Stroke::new((0.2 * u).max(1.0), col));
            filled_poly(p, vec![Pos2::new(c.x + 1.08 * u, c.y - 0.72 * u), Pos2::new(c.x + 1.42 * u, c.y - 0.98 * u), Pos2::new(c.x + 1.2 * u, c.y - 0.56 * u)], col, Stroke::NONE);
            // tail
            p.line_segment([Pos2::new(c.x - 0.24 * u, c.y + 0.2 * u), Pos2::new(c.x - 1.05 * u, c.y - 0.28 * u)], Stroke::new((0.18 * u).max(1.0), col));
        }
        _ => {
            // galaxy (nuke or counter): disc, spiral, stars
            p.circle_filled(c, 0.95 * u, a(col, 0.22));
            p.circle_stroke(c, 0.95 * u, Stroke::new((0.13 * u).max(1.0), a(col, 0.8)));
            let mut pts = Vec::new();
            for k in 0..=28 {
                let t = k as f32 / 28.0;
                let ang = t * std::f32::consts::TAU * 1.35 - 0.7;
                let rr = (0.12 + 0.68 * t) * u;
                pts.push(Pos2::new(c.x + ang.cos() * rr, c.y + ang.sin() * rr));
            }
            p.add(Shape::line(pts, Stroke::new((0.17 * u).max(1.2), mix(col, INK, 0.35))));
            p.circle_filled(c, 0.16 * u, INK);
            for (sx, sy, r) in [(0.56, -0.5, 0.10), (-0.58, -0.34, 0.085), (-0.46, 0.55, 0.075), (0.5, 0.55, 0.07)] {
                p.circle_filled(Pos2::new(c.x + sx * u, c.y + sy * u), r * u, a(INK, 0.95));
            }
        }
    }
}

// ================================================================================================
// Map compositing (glows, shields, labels, arrows, units, strikes, FX, minimap, toasts, podium)
// ================================================================================================
fn compute_viz(map: &Map, owners: &[i32], _snap: &Snapshot) -> Vec<StateViz> {
    let mut viz = vec![StateViz::empty(); map.states.len()];
    for (ci, &o) in owners.iter().enumerate() {
        if o < 0 || o as usize >= viz.len() { continue; }
        let c = map.counties[ci].c;
        let v = &mut viz[o as usize];
        v.land += 1; v.sx += c[0]; v.sy += c[1];
        v.minx = v.minx.min(c[0]); v.miny = v.miny.min(c[1]); v.maxx = v.maxx.max(c[0]); v.maxy = v.maxy.max(c[1]);
    }
    viz
}
fn viz_center(v: &StateViz) -> Option<[f32; 2]> {
    if v.land <= 0 { None } else { Some([v.sx / v.land as f32, v.sy / v.land as f32]) }
}
fn viz_radius(v: &StateViz) -> f32 {
    if v.land <= 0 { return 8.0; }
    let r = 0.5 * ((v.maxx - v.minx).powi(2) + (v.maxy - v.miny).powi(2)).sqrt();
    r.max(8.0)
}

#[derive(Clone, Copy)]
struct CurveW { o: [f32; 2], c: [f32; 2], t: [f32; 2] }
fn make_curve(o: [f32; 2], t: [f32; 2], air: bool, time: f32, seed: f32) -> CurveW {
    let dx = t[0] - o[0]; let dy = t[1] - o[1];
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let base = if air { 0.22 } else { 0.11 };
    let bend = base * (1.0 + 0.18 * (time * 0.8 + seed).sin());
    let mx = (o[0] + t[0]) * 0.5; let my = (o[1] + t[1]) * 0.5;
    let cx = mx + (-dy / len) * len * bend; let cy = my + (dx / len) * len * bend;
    CurveW { o, c: [cx, cy], t }
}
fn curve_w(c: &CurveW, u: f32) -> [f32; 2] {
    let v = 1.0 - u;
    [v * v * c.o[0] + 2.0 * v * u * c.c[0] + u * u * c.t[0], v * v * c.o[1] + 2.0 * v * u * c.c[1] + u * u * c.t[1]]
}
fn curve_tan_w(c: &CurveW, u: f32) -> [f32; 2] {
    let v = 1.0 - u;
    [2.0 * v * (c.c[0] - c.o[0]) + 2.0 * u * (c.t[0] - c.c[0]), 2.0 * v * (c.c[1] - c.o[1]) + 2.0 * u * (c.t[1] - c.c[1])]
}
fn curve_screen(view: &CamView, c: &CurveW, u: f32) -> Pos2 { let w = curve_w(c, u); view.pt(w[0], w[1]) }
fn curve_pts(view: &CamView, c: &CurveW, n: usize) -> Vec<Pos2> {
    (0..=n).map(|k| curve_screen(view, c, k as f32 / n as f32)).collect()
}
fn circle_pts(c: Pos2, r: f32, n: usize, rot: f32) -> Vec<Pos2> {
    (0..=n).map(|k| { let ang = rot + k as f32 * std::f32::consts::TAU / n as f32; Pos2::new(c.x + ang.cos() * r, c.y + ang.sin() * r) }).collect()
}
fn dashed_ring(_p: &Painter, c: Pos2, r: f32, stroke: Stroke, dash: f32, gap: f32, rot: f32) -> Vec<Shape> {
    let pts = circle_pts(c, r, 48, rot);
    Shape::dashed_line(&pts, stroke, dash.max(1.0), gap.max(1.0))
}
fn rounded_rect_pts(w: f32, h: f32, r: f32) -> Vec<[f32; 2]> {
    let (hw, hh) = (w * 0.5, h * 0.5);
    let rr = r.min(hw).min(hh);
    let mut pts = Vec::new();
    let corners = [(hw - rr, -hh + rr, -std::f32::consts::FRAC_PI_2), (hw - rr, hh - rr, 0.0), (-hw + rr, hh - rr, std::f32::consts::FRAC_PI_2), (-hw + rr, -hh + rr, std::f32::consts::PI)];
    for (cx, cy, start) in corners {
        for k in 0..=4 {
            let ang = start + k as f32 * std::f32::consts::FRAC_PI_2 / 4.0;
            pts.push([cx + ang.cos() * rr, cy + ang.sin() * rr]);
        }
    }
    pts
}

impl TerritoryWarsApp {
    fn draw_map(&mut self, ctx: &egui::Context, p: &Painter, g: Geo, snap: &Snapshot, now: i64) {
        let map_rect = g.rect(MAP_X, MAP_Y, MAP_W, MAP_H);
        panel(p, g, map_rect, a(rgb(11, 20, 37), 0.96), 22.0, a(Color32::WHITE, 0.09));
        let gp = p.with_clip_rect(map_rect);
        // Faint tactical grid behind the transparent parts of the map texture.
        let gl = Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.03));
        let mut gx = MAP_X + 20.0;
        while gx < MAP_X + MAP_W { gp.line_segment([g.pt(gx, MAP_Y), g.pt(gx, MAP_Y + MAP_H)], gl); gx += 42.0; }
        let mut gy = MAP_Y + 20.0;
        while gy < MAP_Y + MAP_H { gp.line_segment([g.pt(MAP_X, gy), g.pt(MAP_X + MAP_W, gy)], gl); gy += 42.0; }

        // Keep the map texture at its native aspect ratio inside the taller panel.
        let map_base = (MAP_W / self.map.width).min(MAP_H / self.map.height);
        let map_img = Rect::from_center_size(
            map_rect.center(),
            Vec2::new(self.map.width * map_base * g.s, self.map.height * map_base * g.s),
        );
        gp.image(self.gpu.texture_id(), map_img, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

        let mp = p.with_clip_rect(map_rect);
        let view = CamView::new(g, map_rect, self.cam, &self.map);
        let time = now as f32 / 1000.0;
        let viz = compute_viz(&self.map, &snap.owners, snap);
        let centers: Vec<[f32; 2]> = self.map.counties.iter().map(|c| c.c).collect();

        // 1. Glows: additive-looking fans that brighten with troop count.
        for st in &snap.states {
            if !st.alive || st.land <= 0 { continue; }
            let v = &viz[st.i];
            let Some(cw) = viz_center(v) else { continue; };
            let col = self.state_color(st.i);
            let power = (((st.troops.max(1) as f32) / 300.0).log10() / 1.5).clamp(0.0, 1.0);
            let alpha = 0.10 + 0.24 * power;
            let r = view.len(viz_radius(v) * 1.08) + 10.0 * g.s;
            let c = view.pt(cw[0], cw[1]);
            let mut mesh = Mesh::default();
            mesh.vertices.push(egui::epaint::Vertex { pos: c, uv: Pos2::ZERO, color: a(col, alpha) });
            let n = 24;
            for k in 0..n {
                let ang = k as f32 * std::f32::consts::TAU / n as f32;
                mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(c.x + ang.cos() * r, c.y + ang.sin() * r), uv: Pos2::ZERO, color: a(col, 0.0) });
            }
            for k in 0..n {
                let i1 = 1 + k as u32; let i2 = 1 + ((k + 1) % n) as u32;
                mesh.indices.extend_from_slice(&[0, i1, i2]);
            }
            mp.add(Shape::mesh(mesh));
        }

        // 2. Shield walls: glowing cyan county outlines plus a dashed dome.
        let shield_cells: Vec<usize> = snap.owners.iter().enumerate().filter(|(_, &o)| o >= 0 && snap.states[o as usize].shield_ms > 0).map(|(c, _)| c).collect();
        for &c in &shield_cells {
            let pulse = 0.62 + 0.38 * (time * 8.0 + c as f32 * 0.7).sin();
            for ring in &self.map.counties[c].r {
                if ring.len() < 6 { continue; }
                let pts: Vec<Pos2> = (0..ring.len() / 2).map(|k| view.pt(ring[k * 2], ring[k * 2 + 1])).collect();
                mp.add(Shape::closed_line(pts.clone(), view.stroke(2.8, a(CYAN, 0.20 * pulse))));
                mp.add(Shape::closed_line(pts, view.stroke(1.15, a(rgb(190, 248, 255), 0.72 * pulse))));
            }
        }
        for st in &snap.states {
            if st.shield_ms <= 0 || !st.alive { continue; }
            let v = &viz[st.i];
            let Some(cw) = viz_center(v) else { continue; };
            let c = view.pt(cw[0], cw[1]);
            let r = view.len(viz_radius(v) * 1.12) + 12.0 * g.s;
            let pulse = 0.6 + 0.3 * (time * 5.0).sin();
            mp.extend(dashed_ring(&mp, c, r, view.stroke(1.9, a(CYAN, 0.55 + 0.25 * pulse)), 15.0 * g.s, 9.0 * g.s, time * 0.35));
            mp.circle_stroke(c, r * 0.82, view.stroke(1.0, a(CYAN, 0.18 * pulse)));
            if r > 34.0 * g.s {
                let label = "SHIELD";
                for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                    mp.text(Pos2::new(c.x + dx * g.s, c.y - r - 8.0 * g.s + dy * g.s), Align2::CENTER_CENTER, label, font(F_M7, 9.0 * g.s), a(OUTLINE, 0.8));
                }
                mp.text(Pos2::new(c.x, c.y - r - 8.0 * g.s), Align2::CENTER_CENTER, label, font(F_M7, 9.0 * g.s), CYAN);
            }
        }

        // 3. State labels (halo first, then fill).
        for lab in &self.labels {
            let px = lab.size * view.scale_px * g.s;
            if px < 5.0 { continue; }
            let owner = snap.owners.get(lab.cell).copied().unwrap_or(-1);
            let pos = view.pt(lab.x, lab.y);
            let (main, halo) = if owner >= 0 { (INK, a(OUTLINE, 0.86)) } else { (rgb(24, 35, 57), a(Color32::WHITE, 0.55)) };
            let h = (px * 0.055).max(0.8);
            let fid = font(F_B8, px);
            for (dx, dy) in [(-h, 0.0), (h, 0.0), (0.0, -h), (0.0, h), (-h * 0.7, -h * 0.7), (h * 0.7, h * 0.7), (-h * 0.7, h * 0.7), (h * 0.7, -h * 0.7)] {
                mp.text(Pos2::new(pos.x + dx, pos.y + dy), Align2::CENTER_CENTER, &lab.text, fid.clone(), halo);
            }
            mp.text(pos, Align2::CENTER_CENTER, &lab.text, fid, main);
        }

        // 4. Attack arrows (red over cream over dark, dashed for air routes).
        for (idx, atk) in snap.attacks.iter().enumerate() {
            let o = centers[atk.o]; let t = centers[atk.c];
            let air = atk.air == 1;
            let cw = make_curve(o, t, air, time, atk.id as f32 * 0.37 + idx as f32);
            let pts = curve_pts(&view, &cw, 18);
            if pts.len() < 2 { continue; }
            let dark = a(OUTLINE, 0.94); let cream = a(rgb(255, 246, 220), 0.96);
            if air {
                let dash = 16.0 * if view.scale_px > 1.25 { view.scale_px * 0.85 } else { 1.0 } * g.s;
                let gap = 9.0 * if view.scale_px > 1.25 { view.scale_px * 0.85 } else { 1.0 } * g.s;
                mp.extend(Shape::dashed_line(&pts, view.stroke(9.8, dark), dash, gap));
                mp.extend(Shape::dashed_line(&pts, view.stroke(6.4, cream), dash, gap));
                mp.extend(Shape::dashed_line(&pts, view.stroke(3.9, RED), dash, gap));
            } else {
                mp.add(Shape::line(pts.clone(), view.stroke(11.2, dark)));
                mp.add(Shape::line(pts.clone(), view.stroke(8.0, cream)));
                mp.add(Shape::line(pts.clone(), view.stroke(5.0, RED)));
            }
            let tip = pts[pts.len() - 1]; let prev = pts[pts.len() - 2];
            let mut dir = tip - prev;
            if dir.length() < 0.001 { continue; }
            dir = dir.normalized();
            let perp = Vec2::new(-dir.y, dir.x);
            let hs = (if air { 22.0 } else { 24.0 }) * view.scale_px * g.s;
            for (sc, col) in [(1.24, dark), (1.0, cream), (0.70, RED)] {
                let base = tip - dir * hs * sc * 0.52;
                filled_poly(&mp, vec![tip + dir * hs * sc * 0.26, base + perp * hs * sc * 0.56, base - perp * hs * sc * 0.56], col, Stroke::NONE);
            }
        }

        // 5. Moving units: tanks on ground fronts, jets on jet fronts and air routes.
        for (idx, atk) in snap.attacks.iter().enumerate() {
            let o = centers[atk.o]; let t = centers[atk.c];
            let air = atk.air == 1;
            let cw = make_curve(o, t, air, time, atk.id as f32 * 0.37 + idx as f32);
            let col = self.state_color(atk.a);
            let local = frac(atk.p * 1.3 + 0.12 + idx as f32 * 0.21);
            if air {
                let u = frac(local + 0.1);
                if (0.04..0.94).contains(&u) {
                    let pos = curve_screen(&view, &cw, u);
                    let tan = curve_tan_w(&cw, u);
                    let alpha = smooth((u - 0.04) / 0.08).min(smooth((0.94 - u) / 0.08));
                    self.draw_jet(&mp, &view, g, pos, tan[1].atan2(tan[0]), col, 1.55, alpha, time, idx as f32);
                }
            } else if (0.16..0.86).contains(&local) {
                let pos = curve_screen(&view, &cw, local);
                let tan = curve_tan_w(&cw, local);
                self.draw_tank(&mp, &view, g, pos, tan[1].atan2(tan[0]), col, atk.p, time, idx as f32);
            }
        }

        // 6. Strikes: dashed trail, warning rings, missile/jet sprite.
        let strike_px = view.scale_px * g.s;
        for s in &snap.strikes {
            let from = viz_center(&viz[s.from]).unwrap_or(self.map.states[s.from].c);
            let target = centers[s.target_cell];
            let nuke = s.kind == "nuke";
            let total = (s.impact_at - s.launch_at).max(1) as f32;
            let prog = ((now - s.launch_at) as f32 / total).clamp(0.0, 1.0);
            let cw = make_curve(from, target, true, time, s.id as f32 * 0.53);
            let col = if nuke { GOLD } else { RED };
            let n_trail = 16usize;
            let trail: Vec<Pos2> = (0..=n_trail).map(|k| { let u = prog * k as f32 / n_trail as f32; curve_screen(&view, &cw, u) }).collect();
            let dash = 18.0 * strike_px; let gap = 10.0 * strike_px;
            if trail.len() >= 2 {
                mp.extend(Shape::dashed_line(&trail, view.stroke(10.0, a(OUTLINE, 0.72)), dash, gap));
                mp.extend(Shape::dashed_line(&trail, view.stroke(5.6, a(col, 0.86)), dash, gap));
            }
            // Target warning.
            let tp = view.pt(target[0], target[1]);
            let pulse = 0.5 + 0.5 * ((time * 6.0).sin() * 0.5 + 0.5);
            let wr = (if nuke { 36.0 } else { 22.0 }) * strike_px * (1.0 + 0.10 * pulse);
            mp.extend(dashed_ring(&mp, tp, wr, view.stroke(if nuke { 2.4 } else { 1.8 }, a(col, 0.45 + 0.4 * pulse)), 12.0 * strike_px, 7.0 * strike_px, time * 1.2));
            mp.circle_stroke(tp, wr * 0.55, view.stroke(1.4, a(col, 0.35 + 0.3 * pulse)));
            for k in 0..4 {
                let ang = k as f32 * std::f32::consts::FRAC_PI_2 + time * 0.8;
                let inner = Pos2::new(tp.x + ang.cos() * wr * 0.74, tp.y + ang.sin() * wr * 0.74);
                let outer = Pos2::new(tp.x + ang.cos() * wr * 0.95, tp.y + ang.sin() * wr * 0.95);
                mp.line_segment([inner, outer], view.stroke(2.0, a(col, 0.75)));
            }
            if prog < 0.985 {
                let pos = curve_screen(&view, &cw, prog);
                let tan = curve_tan_w(&cw, prog);
                let ang = tan[1].atan2(tan[0]);
                if nuke { self.draw_nuke_missile(&mp, &view, g, pos, ang, col, time); }
                else { self.draw_jet(&mp, &view, g, pos, ang, col, 1.3, 1.0, time, s.id as f32); }
            }
        }

        // 7. Featured target reticle.
        let show_overlay = snap.phase == Phase::Ended && snap.round_result.is_some();
        if let (Some(f), false) = (&snap.featured, show_overlay) {
            if let Some(orig) = centers.get(f.target_cell) {
                let c = view.pt(orig[0], orig[1]);
                let r = 50.0 * strike_px;
                let rot = time * 0.85;
                for k in 0..4 {
                    let a0 = rot + k as f32 * std::f32::consts::FRAC_PI_2;
                    let pts: Vec<Pos2> = (0..=10).map(|j| { let ang = a0 + j as f32 * 0.13; Pos2::new(c.x + ang.cos() * r, c.y + ang.sin() * r) }).collect();
                    mp.add(Shape::line(pts, view.stroke(3.0, a(INK, 0.95))));
                    let t0 = a0 + 0.09;
                    let inner = Pos2::new(c.x + (t0 + 0.35).cos() * (r + 9.0 * strike_px), c.y + (t0 + 0.35).sin() * (r + 9.0 * strike_px));
                    let outer = Pos2::new(c.x + (t0 + 0.35).cos() * (r + 19.0 * strike_px), c.y + (t0 + 0.35).sin() * (r + 19.0 * strike_px));
                    mp.line_segment([inner, outer], view.stroke(3.0, a(INK, 0.95)));
                }
            }
        }

        // 8. Effects.
        self.draw_fx(&mp, &view, g, now);

        // 9. Hint pill.
        let hint = "COUNTY LINES SHIFT AS LAND CHANGES HANDS";
        let hw = measure(&mp, hint, F_M4, 8.8, g) + 38.0;
        let hint_rect = g.rect(MAP_X + 16.0, MAP_Y + MAP_H - 16.0 - 27.0, hw, 27.0);
        panel(&mp, g, hint_rect, a(rgb(6, 11, 23), 0.84), 14.0, a(Color32::WHITE, 0.10));
        let hdot = 0.55 + 0.45 * ((time * 3.6).sin() * 0.5 + 0.5);
        mp.circle_filled(g.pt(MAP_X + 16.0 + 13.0, MAP_Y + MAP_H - 16.0 - 13.5), 3.2 * g.s, a(CYAN, hdot));
        txt(&mp, g, MAP_X + 16.0 + 23.0, MAP_Y + MAP_H - 16.0 - 13.0, Align2::LEFT_CENTER, hint, F_M4, 8.8, a(rgb(206, 216, 230), 0.92));

        // 10. Minimap.
        self.draw_minimap(&mp, g, snap, &viz);

        // 11. Join / notice toasts and the gift thank-you banner.
        self.draw_toasts(ctx, &mp, g, snap, now, map_rect);
        self.draw_thanks(ctx, &mp, g, now);

        // 12. Winner podium overlay.
        if snap.phase == Phase::Ended {
            if let Some(res) = &snap.round_result {
                if res.winner >= 0 { self.draw_winner(&mp, g, snap, res, now, map_rect, time); }
                else { self.overlay_round = None; }
            }
        } else {
            self.overlay_round = None;
        }
    }

    fn draw_tank(&self, p: &Painter, view: &CamView, _g: Geo, pos: Pos2, ang: f32, col: Color32, prog: f32, t: f32, seed: f32) {
        let u = 1.55 * view.scale_px * _g.s;
        let cs = ang.cos(); let sn = ang.sin();
        let tr = |lx: f32, ly: f32| Pos2::new(pos.x + (lx * cs - ly * sn) * u, pos.y + (lx * sn + ly * cs) * u);
        let w = |world: f32| Stroke::new((world * view.scale_px * _g.s).max(1.0), OUTLINE);
        let hull_hi = mix(col, rgb(255, 245, 220), 0.42);
        let hull = col;
        // Shadow.
        let sh = rounded_rect_pts(27.0, 19.0, 5.0).iter().map(|q| tr(q[0] + 0.8, q[1] + 2.4)).collect();
        filled_poly(p, sh, a(Color32::BLACK, 0.22), Stroke::NONE);
        // Tracks.
        let tracks: Vec<Pos2> = rounded_rect_pts(24.0, 15.0, 5.0).iter().map(|q| tr(q[0], q[1])).collect();
        filled_poly(p, tracks, rgb(20, 29, 46), w(1.0));
        for k in -2..=2 {
            let c = tr(k as f32 * 4.5, 0.0);
            p.circle_filled(c, 2.7 * u, rgb(62, 80, 110));
            p.circle_stroke(c, 2.7 * u, Stroke::new((0.55 * view.scale_px * _g.s).max(1.0), OUTLINE));
            p.circle_filled(c, 1.05 * u, rgb(18, 27, 44));
        }
        // Hull.
        let hull_pts: Vec<Pos2> = rounded_rect_pts(20.0, 9.4, 2.6).iter().map(|q| tr(q[0] - 0.2, q[1])).collect();
        filled_poly(p, hull_pts, hull_hi, w(1.15));
        // Rear deck strip for a little depth.
        let deck: Vec<Pos2> = rounded_rect_pts(5.5, 7.0, 1.2).iter().map(|q| tr(q[0] - 6.6, q[1])).collect();
        filled_poly(p, deck, mix(hull, OUTLINE, 0.28), Stroke::NONE);
        // Barrel with dark underlay and light core.
        p.line_segment([tr(1.4, 0.0), tr(12.4, 0.0)], w(2.6));
        p.line_segment([tr(1.4, 0.0), tr(12.0, 0.0)], Stroke::new((1.2 * view.scale_px * _g.s).max(1.0), hull_hi));
        // Muzzle brake.
        let brake: Vec<Pos2> = rounded_rect_pts(2.2, 3.0, 0.7).iter().map(|q| tr(q[0] + 11.6, q[1])).collect();
        filled_poly(p, brake, hull, w(0.8));
        // Turret.
        let tc = tr(-0.8, 0.0);
        p.circle_filled(tc, 4.1 * u, w(1.15).color); // dark rim
        p.circle_filled(tc, 3.45 * u, mix(col, rgb(255, 245, 220), 0.32));
        p.circle_filled(tr(-2.0, 0.0), 1.25 * u, a(OUTLINE, 0.55));
        p.circle_stroke(tc, 3.45 * u, Stroke::new((0.7 * view.scale_px * _g.s).max(1.0), a(OUTLINE, 0.8)));
        // Muzzle flash when the front is about to capture.
        if prog > 0.74 {
            let k = ((prog - 0.74) / 0.26).clamp(0.0, 1.0);
            let flick = 0.7 + 0.3 * ((t * 30.0 + seed).sin() * 0.5 + 0.5);
            let m = tr(13.6, 0.0);
            let sc = (0.6 + k * 1.1) * flick;
            let mut star = Vec::new();
            for i in 0..8 {
                let aa = i as f32 * std::f32::consts::PI / 4.0;
                let rr = if i % 2 == 0 { 3.4 } else { 1.4 } * sc * u;
                star.push(Pos2::new(m.x + aa.cos() * rr, m.y + aa.sin() * rr));
            }
            filled_poly(p, star, a(rgb(255, 204, 70), 0.92), Stroke::new((0.6 * view.scale_px * _g.s).max(1.0), RED));
            p.circle_filled(m, 1.3 * sc * u, rgb(255, 248, 220));
        }
    }

    fn draw_jet(&self, p: &Painter, view: &CamView, g: Geo, pos: Pos2, ang: f32, col: Color32, size: f32, alpha: f32, t: f32, seed: f32) {
        let u = size * view.scale_px * g.s;
        let cs = ang.cos(); let sn = ang.sin();
        let tr = |lx: f32, ly: f32| Pos2::new(pos.x + (lx * cs - ly * sn) * u, pos.y + (lx * sn + ly * cs) * u);
        let wpx = view.scale_px * g.s;
        let stroke = Stroke::new((1.0 * wpx).max(1.0), a(OUTLINE, alpha));
        let hull = mix(col, rgb(255, 246, 222), 0.38);
        // Shadow.
        let sh: Vec<Pos2> = [(-11.0, 0.0), (2.0, -11.0), (-5.0, 0.0), (-12.5, -6.8), (-13.0, 0.0), (-12.5, 6.8), (-5.0, 0.0), (2.0, 11.0)].iter().map(|q: &(f32, f32)| tr(q.0 + 0.8, q.1 + 2.6)).collect();
        filled_poly(p, sh, a(Color32::BLACK, 0.20 * alpha), Stroke::NONE);
        // Flame.
        let flick = 1.0 + 0.16 * ((t * 26.0 + seed).sin());
        filled_poly(p, vec![tr(-11.0, -2.5), tr(-20.5 * flick, 0.0), tr(-11.0, 2.5)], a(GOLD, 0.9 * alpha), Stroke::NONE);
        filled_poly(p, vec![tr(-11.0, -1.3), tr(-16.5 * flick, 0.0), tr(-11.0, 1.3)], a(rgb(255, 248, 220), 0.95 * alpha), Stroke::NONE);
        // Tail fins.
        filled_poly(p, vec![tr(-8.2, -1.6), tr(-12.4, -6.8), tr(-13.6, -6.4), tr(-11.4, -1.2)], mix(col, OUTLINE, 0.2), stroke);
        filled_poly(p, vec![tr(-8.2, 1.6), tr(-12.4, 6.8), tr(-13.6, 6.4), tr(-11.4, 1.2)], mix(col, OUTLINE, 0.2), stroke);
        // Main wings.
        filled_poly(p, vec![tr(2.0, -1.7), tr(-3.6, -11.4), tr(-6.8, -11.4), tr(-3.0, -1.4)], hull, stroke);
        filled_poly(p, vec![tr(2.0, 1.7), tr(-3.6, 11.4), tr(-6.8, 11.4), tr(-3.0, 1.4)], hull, stroke);
        // Fuselage.
        filled_poly(p, vec![tr(12.0, 0.0), tr(4.6, -2.3), tr(-7.6, -2.1), tr(-11.0, 0.0), tr(-7.6, 2.1), tr(4.6, 2.3)], hull, stroke);
        // Canopy.
        p.add(Shape::ellipse_filled(tr(4.4, 0.0), Vec2::new(2.7 * u, 1.35 * u), a(rgb(14, 32, 62), 0.92 * alpha)));
        p.add(Shape::ellipse_filled(tr(5.0, -0.3), Vec2::new(1.3 * u, 0.5 * u), a(CYAN, 0.45 * alpha)));
    }

    fn draw_nuke_missile(&self, p: &Painter, view: &CamView, g: Geo, pos: Pos2, ang: f32, col: Color32, _t: f32) {
        let u = 1.7 * view.scale_px * g.s;
        let cs = ang.cos(); let sn = ang.sin();
        let tr = |lx: f32, ly: f32| Pos2::new(pos.x + (lx * cs - ly * sn) * u, pos.y + (lx * sn + ly * cs) * u);
        let wpx = view.scale_px * g.s;
        let stroke = Stroke::new((1.0 * wpx).max(1.0), OUTLINE);
        // Exhaust.
        filled_poly(p, vec![tr(-8.0, -2.6), tr(-16.0, 0.0), tr(-8.0, 2.6)], a(GOLD, 0.85), Stroke::NONE);
        filled_poly(p, vec![tr(-8.0, -1.3), tr(-12.5, 0.0), tr(-8.0, 1.3)], a(rgb(255, 246, 214), 0.95), Stroke::NONE);
        // Fins.
        filled_poly(p, vec![tr(-5.6, -2.2), tr(-9.8, -5.8), tr(-9.8, -1.8), tr(-6.8, -1.6)], col, stroke);
        filled_poly(p, vec![tr(-5.6, 2.2), tr(-9.8, 5.8), tr(-9.8, 1.8), tr(-6.8, 1.6)], col, stroke);
        // Body.
        filled_poly(p, vec![tr(11.8, 0.0), tr(6.4, -2.7), tr(-7.4, -2.7), tr(-8.6, 0.0), tr(-7.4, 2.7), tr(6.4, 2.7)], rgb(245, 239, 224), stroke);
        // Nose cone and band.
        filled_poly(p, vec![tr(11.8, 0.0), tr(6.4, -2.7), tr(6.4, 2.7)], RED, stroke);
        p.line_segment([tr(1.6, -2.7), tr(1.6, 2.7)], Stroke::new((1.3 * wpx).max(1.0), col));
        p.line_segment([tr(-2.6, -2.5), tr(-2.6, 2.5)], Stroke::new((0.8 * wpx).max(1.0), a(OUTLINE, 0.6)));
    }

    fn draw_fx(&self, p: &Painter, view: &CamView, g: Geo, now: i64) {
        for f in &self.fx {
            let age = (now - f.start) as f32 / 1000.0;
            let k = (age / f.dur).clamp(0.0, 1.0);
            if k >= 1.0 { continue; }
            let c = view.pt(f.x, f.y);
            let fade = 1.0 - k;
            match f.kind {
                FxKind::Spark => {
                    let r = view.len(f.radius * (0.5 + 1.6 * ease_out(k))) + 2.0 * g.s;
                    p.circle_filled(c, (1.8 * fade).max(0.4) * view.scale_px * g.s, a(mix(f.color, rgb(255, 245, 210), 0.65), 0.9 * fade));
                    p.circle_stroke(c, r, view.stroke(1.0, a(mix(f.color, rgb(255, 226, 150), 0.5), 0.75 * fade)));
                }
                FxKind::Blast => {
                    let r = view.len(f.radius * (0.35 + 1.2 * ease_out(k))) + 3.0 * g.s;
                    p.circle_filled(c, r * 0.62 * (1.0 - 0.25 * k), a(rgb(255, 214, 118), 0.34 * fade));
                    p.circle_filled(c, r * 0.28 * (1.0 - 0.4 * k), a(rgb(255, 250, 226), 0.55 * fade));
                    p.circle_stroke(c, r * (0.9 + 0.4 * k), view.stroke(2.4, a(rgb(255, 190, 90), 0.8 * fade)));
                    for j in 0..8 {
                        let ang = j as f32 * std::f32::consts::TAU / 8.0 + f.seed * 6.28;
                        let r1 = r * (0.4 + 0.9 * ease_out(k));
                        p.circle_filled(Pos2::new(c.x + ang.cos() * r1, c.y + ang.sin() * r1), 1.7 * view.scale_px * g.s * (0.4 + fade), a(rgb(255, 156, 60), 0.8 * fade));
                    }
                }
                FxKind::Nuke => {
                    let s = view.len(f.radius) + 4.0 * g.s;
                    let e = ease_out(k);
                    let ling = (1.0 - (k * 1.45).clamp(0.0, 1.0)).powf(1.3);
                    let cap_r = s * (0.12 + 0.36 * e);
                    let cap_y = c.y - s * (0.08 + 0.72 * e) * (1.0 - 0.78 * k);
                    // Shock rings.
                    p.circle_stroke(c, s * (0.2 + 1.1 * e), view.stroke(2.2, a(rgb(255, 204, 150), 0.55 * (1.0 - k))));
                    p.circle_stroke(c, s * (0.1 + 0.7 * e), view.stroke(1.4, a(GOLD, 0.35 * (1.0 - k))));
                    // Stem.
                    let sw = s * 0.1 * (0.55 + 0.45 * e);
                    filled_poly(p, vec![
                        Pos2::new(c.x - sw, c.y + s * 0.05), Pos2::new(c.x - sw * 0.5, c.y + s * 0.04),
                        Pos2::new(c.x - sw * 0.55, cap_y), Pos2::new(c.x + sw * 0.55, cap_y),
                        Pos2::new(c.x + sw * 0.5, c.y + s * 0.04), Pos2::new(c.x + sw, c.y + s * 0.05),
                    ], a(rgb(236, 112, 52), 0.88 * ling), Stroke::new((1.0 * view.scale_px * g.s).max(1.0), a(OUTLINE, 0.5 * ling)));
                    // Base flare.
                    p.circle_filled(c, sw * 1.5, a(rgb(255, 160, 80), 0.6 * ling));
                    // Rolling cap lobes (solid, layered for volume).
                    let lobes = [(-0.72, 0.10, 0.56), (-0.36, -0.16, 0.72), (0.0, -0.26, 0.86), (0.36, -0.16, 0.72), (0.72, 0.10, 0.56), (-0.18, 0.18, 0.62), (0.20, 0.18, 0.60)];
                    let dark = rgb(188, 70, 34); let mid = rgb(244, 124, 50); let light = rgb(255, 184, 92); let crown = rgb(255, 232, 168);
                    for (lx, ly, lr) in lobes {
                        p.circle_filled(Pos2::new(c.x + lx * cap_r, cap_y + ly * cap_r), lr * cap_r * 1.06, a(dark, 0.95 * ling));
                    }
                    for (lx, ly, lr) in lobes {
                        p.circle_filled(Pos2::new(c.x + lx * cap_r, cap_y + (ly - 0.06) * cap_r), lr * cap_r * 0.9, a(mid, 0.96 * ling));
                    }
                    for (lx, ly, lr) in lobes {
                        p.circle_filled(Pos2::new(c.x + lx * cap_r * 0.84, cap_y + (ly - 0.16) * cap_r), lr * cap_r * 0.62, a(light, 0.9 * ling));
                    }
                    for (lx, ly, lr) in [(-0.28, -0.30, 0.42), (0.12, -0.36, 0.48), (0.48, -0.16, 0.34)] {
                        p.circle_filled(Pos2::new(c.x + lx * cap_r, cap_y + ly * cap_r), lr * cap_r, a(crown, 0.86 * ling * (1.0 - 0.5 * k)));
                    }
                    let hot = (1.0 - (age * 5.0)).clamp(0.0, 1.0);
                    if hot > 0.0 {
                        p.circle_filled(Pos2::new(c.x, cap_y), cap_r * 0.5, a(rgb(255, 250, 228), 0.85 * hot));
                        p.circle_stroke(Pos2::new(c.x, cap_y), cap_r * 1.25, view.stroke(2.0, a(rgb(255, 238, 190), 0.5 * hot)));
                    }
                    // Late dust ring.
                    if k > 0.45 {
                        let dk = (k - 0.45) / 0.55;
                        p.circle_stroke(c, s * (0.55 + 0.7 * dk), view.stroke(3.0, a(rgb(225, 190, 160), 0.3 * (1.0 - dk))));
                    }
                }
                FxKind::Revive => {
                    let r = view.len(f.radius * (0.3 + 1.2 * ease_out(k))) + 6.0 * g.s;
                    p.circle_stroke(c, r, view.stroke(2.6, a(CYAN, 0.9 * fade)));
                    p.circle_stroke(c, r * 0.62, view.stroke(1.6, a(rgb(210, 250, 255), 0.7 * fade)));
                    for j in 0..10 {
                        let ang = j as f32 * std::f32::consts::TAU / 10.0 + f.seed;
                        let r1 = r * 0.45; let r2 = r * 1.05;
                        p.line_segment([Pos2::new(c.x + ang.cos() * r1, c.y + ang.sin() * r1), Pos2::new(c.x + ang.cos() * r2, c.y + ang.sin() * r2)], view.stroke(1.9, a(CYAN, 0.8 * fade)));
                    }
                    p.circle_filled(c, 3.2 * view.scale_px * g.s * fade, a(rgb(235, 252, 255), 0.9 * fade));
                }
                FxKind::Block => {
                    let r = view.len(f.radius * (0.6 + 0.7 * ease_out(k))) + 8.0 * g.s;
                    let pulse = 0.65 + 0.35 * ((now as f32 / 1000.0 * 22.0).sin() * 0.5 + 0.5);
                    let hex: Vec<Pos2> = (0..6).map(|j| { let ang = j as f32 * std::f32::consts::TAU / 6.0 + std::f32::consts::FRAC_PI_6; Pos2::new(c.x + ang.cos() * r, c.y + ang.sin() * r) }).collect();
                    filled_poly(p, hex.clone(), a(CYAN, 0.2 * pulse * fade), view.stroke(4.0, a(CYAN, 0.4 * pulse * fade)));
                    p.add(Shape::closed_line(hex.clone(), view.stroke(1.7, a(rgb(215, 250, 255), 0.95 * fade))));
                    p.extend(dashed_ring(p, c, r * 1.28, view.stroke(2.4, a(CYAN, 0.7 * pulse * fade)), 12.0 * g.s, 8.0 * g.s, now as f32 / 1000.0));
                    p.circle_filled(c, r * 0.24, a(rgb(220, 250, 255), 0.65 * fade));
                }
                FxKind::ShieldPulse => {
                    let r = view.len(f.radius * (0.5 + 1.1 * ease_out(k))) + 10.0 * g.s;
                    p.extend(dashed_ring(p, c, r, view.stroke(2.4, a(CYAN, 0.8 * fade)), 14.0 * g.s, 8.0 * g.s, age * 0.8));
                }
            }
        }
    }

    fn draw_minimap(&self, p: &Painter, g: Geo, snap: &Snapshot, _viz: &[StateViz]) {
        let mw = 230.0; let mh = 148.0;
        let r = g.rect(MAP_X + MAP_W - 16.0 - mw, MAP_Y + MAP_H - 16.0 - mh, mw, mh);
        panel(p, g, r, a(rgb(6, 11, 23), 0.93), 14.0, a(Color32::WHITE, 0.16));
        let inner = r.shrink(3.0 * g.s);
        let cp = p.with_clip_rect(inner);
        let s = ((mw - 14.0) / self.map.width).min((mh - 10.0) / self.map.height);
        let ox = MAP_X + MAP_W - 16.0 - mw + (mw - self.map.width * s) * 0.5;
        let oy = MAP_Y + MAP_H - 16.0 - mh + (mh - self.map.height * s) * 0.5;
        let mm = |x: f32, y: f32| g.pt(ox + x * s, oy + y * s);

        // Dominant owner among each state's home counties.
        let mut dom: Vec<HashMap<i32, usize>> = vec![HashMap::new(); self.map.states.len()];
        for (ci, &o) in snap.owners.iter().enumerate() {
            if o >= 0 { *dom[self.map.counties[ci].s].entry(o).or_insert(0) += 1; }
        }
        let mini_owner: Vec<i32> = dom.iter().map(|m| m.iter().max_by_key(|(_, &c)| c).map(|(&o, _)| o).unwrap_or(-1)).collect();

        for (si, info) in self.map.states.iter().enumerate() {
            let o = mini_owner[si];
            let (fill, bil) = if o >= 0 {
                let c = self.state_color(o as usize);
                (a(c, 0.9), c)
            } else { (a(rgb(126, 138, 156), 0.62), rgb(150, 160, 176)) };
            for ring in &info.poly {
                if ring.len() < 6 { continue; }
                let pts: Vec<Pos2> = (0..ring.len() / 2).map(|k| mm(ring[k * 2], ring[k * 2 + 1])).collect();
                cp.add(Shape::Path(egui::epaint::PathShape {
                    points: pts, closed: true, fill,
                    stroke: Stroke::new((0.8 * g.s).max(1.0), a(OUTLINE, 0.7)).into(),
                }));
            }
            let _ = bil;
        }
        // A subtle state border pass.
        for info in &self.map.states {
            for ring in &info.poly {
                if ring.len() < 6 { continue; }
                let pts: Vec<Pos2> = (0..ring.len() / 2).map(|k| mm(ring[k * 2], ring[k * 2 + 1])).collect();
                cp.add(Shape::closed_line(pts, Stroke::new((0.9 * g.s).max(1.0), a(rgb(8, 14, 27), 0.72))));
            }
        }

        // Camera viewport.
        let hw_world = (MAP_W * 0.5) / (_viz.len().max(1) as f32 * 0.0 + 1.0); // replaced just below
        let _ = hw_world;
        // World half extents of the map panel at the current zoom.
        let base_scale = (MAP_W / self.map.width).min(MAP_H / self.map.height);
        let hw = (MAP_W / base_scale) * 0.5 / self.cam.z;
        let hh = (MAP_H / base_scale) * 0.5 / self.cam.z;
        let x0 = (self.cam.x - hw).clamp(0.0, self.map.width);
        let x1 = (self.cam.x + hw).clamp(0.0, self.map.width);
        let y0 = (self.cam.y - hh).clamp(0.0, self.map.height);
        let y1 = (self.cam.y + hh).clamp(0.0, self.map.height);
        let vr = Rect::from_two_pos(mm(x0, y0), mm(x1, y1));
        cp.rect_filled(vr, CornerRadius::ZERO, a(Color32::WHITE, 0.09));
        let edges = [[vr.left_top(), vr.right_top()], [vr.right_top(), vr.right_bottom()], [vr.right_bottom(), vr.left_bottom()], [vr.left_bottom(), vr.left_top()]];
        for e in edges {
            cp.extend(Shape::dashed_line(&e, Stroke::new((1.6 * g.s).max(1.0), a(Color32::WHITE, 0.95)), 6.0 * g.s, 4.0 * g.s));
        }
        // Focus dot.
        if let Some(f) = &snap.featured {
            let c = self.map.counties[f.target_cell].c;
            let sp = mm(c[0], c[1]);
            cp.circle_filled(sp, 4.2 * g.s, a(INK, 0.95));
            cp.circle_filled(sp, 2.7 * g.s, RED);
        }

        // "CAMERA" tag.
        let tag = g.rect(MAP_X + MAP_W - 16.0 - mw + 8.0, MAP_Y + MAP_H - 16.0 - mh + 7.0, 66.0, 17.0);
        panel(p, g, tag, a(rgb(5, 9, 19), 0.86), 8.0, a(Color32::WHITE, 0.10));
        txt(p, g, MAP_X + MAP_W - 16.0 - mw + 8.0 + 33.0, MAP_Y + MAP_H - 16.0 - mh + 7.0 + 8.0, Align2::CENTER_CENTER, "CAMERA", F_M4, 8.4, a(MUTED, 0.95));
        let _ = snap.total_cells;
    }

    fn draw_toasts(&mut self, ctx: &egui::Context, p: &Painter, g: Geo, _snap: &Snapshot, now: i64, map_rect: Rect) {
        self.toasts.retain(|t| (now - t.start) < 4400);
        let x0 = MAP_X + 16.0;
        // While the thank-you banner is on screen, the toast stack slides below it.
        let thanks_on = self.thanks.as_ref().map(|t| ((now - t.start) as f32 / 1000.0) < THANKS_DUR).unwrap_or(false);
        let y = MAP_Y + 16.0 + if thanks_on { 94.0 } else { 0.0 };
        let h = 68.0;
        let palette = [EMBER, CYAN, GOLD, rgb(112, 220, 140), rgb(170, 132, 255), rgb(255, 128, 166), rgb(90, 170, 255)];
        for (slot, toast) in self.toasts.iter().rev().take(4).enumerate() {
            let age = (now - toast.start) as f32 / 1000.0;
            if age > 4.35 { continue; }
            let kin = ease_out((age / 0.24).clamp(0.0, 1.0));
            let kout = (1.0 - ((age - 3.95) / 0.4).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let alpha = kin * kout;
            if alpha <= 0.01 { continue; }
            let slide = (1.0 - kin) * -70.0;
            let name_px = 17.0; let big_px = if toast.name.is_empty() { 31.0 } else { 33.0 };
            let name_fit = fit_text(p, &toast.name, F_B6, name_px, g, 300.0);
            let big_fit = fit_text(p, &toast.big, F_T6, big_px, g, 360.0);
            let tw = measure(p, &name_fit, F_B6, name_px, g).max(measure(p, &big_fit, F_T6, big_px, g));
            let w = (5.0 + 12.0 + 52.0 + 10.0 + tw + 22.0).min(470.0);
            let ty = y + slot as f32 * (h + 8.0);
            let r = g.rect(x0 + slide, ty, w, h);
            // shadow + body
            let sh = r.translate(Vec2::new(0.0, 4.0 * g.s));
            p.rect_filled(sh, g.cr(17.0), a(Color32::BLACK, 0.28 * alpha));
            p.rect_filled(r, g.cr(17.0), a(rgb(7, 12, 24), 0.93 * alpha));
            p.rect_stroke(r, g.cr(17.0), Stroke::new((1.0 * g.s).max(1.0), a(toast.accent, 0.58 * alpha)), StrokeKind::Inside);
            // left accent bar
            p.rect_filled(g.rect(x0 + slide, ty + 8.0, 5.0, h - 16.0), g.cr(3.0), a(toast.accent, alpha));
            // avatar
            let ac = palette[(toast.seed as usize) % palette.len()];
            let center = g.pt(x0 + slide + 5.0 + 12.0 + 26.0, ty + h * 0.5);
            p.circle_filled(center, 26.0 * g.s, a(ac, alpha));
            p.circle_stroke(center, 26.0 * g.s, Stroke::new((2.0 * g.s).max(1.0), a(rgb(7, 12, 24), alpha)));
            let loaded = toast.avatar.as_deref().filter(|u| u.starts_with("http")).and_then(|u| {
                match ctx.try_load_texture(u, egui::TextureOptions::LINEAR, egui::load::SizeHint::Size(104, 104)) {
                    Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.id),
                    Ok(_) => { ctx.request_repaint(); None }
                    Err(_) => None,
                }
            });
            if let Some(tex) = loaded {
                // Real TikTok profile picture when the URL has loaded; the initials disc stays as fallback.
                let ir = Rect::from_center_size(center, Vec2::splat(48.0 * g.s));
                p.image(tex, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_white_alpha((alpha * 255.0) as u8));
                p.rect_stroke(ir, g.cr(12.0), Stroke::new((2.0 * g.s).max(1.0), a(rgb(7, 12, 24), alpha)), StrokeKind::Inside);
            } else {
                let initials: String = toast.name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
                let initials = if initials.is_empty() { "?".to_string() } else { initials };
                p.text(center, Align2::CENTER_CENTER, initials, font(F_T6, 24.0 * g.s), a(rgb(10, 18, 34), alpha));
            }
            let tx = x0 + slide + 5.0 + 12.0 + 52.0 + 10.0;
            if toast.name.is_empty() {
                txt(p, g, tx, ty + h * 0.5 - 1.0, Align2::LEFT_CENTER, &big_fit, F_T6, big_px, a(INK, alpha));
            } else {
                txt(p, g, tx, ty + 19.0, Align2::LEFT_CENTER, &name_fit, F_B6, name_px, a(INK, 0.92 * alpha));
                txt(p, g, tx, ty + 46.0, Align2::LEFT_CENTER, &big_fit, F_T6, big_px, a(INK, alpha));
            }
            let _ = map_rect;
        }
    }

    fn draw_thanks(&mut self, ctx: &egui::Context, p: &Painter, g: Geo, now: i64) {
        let Some(t) = self.thanks.clone() else { return; };
        let age = (now - t.start) as f32 / 1000.0;
        if age >= THANKS_DUR { self.thanks = None; return; }
        let kin = ease_out((age / 0.22).clamp(0.0, 1.0));
        let kout = 1.0 - ((age - (THANKS_DUR - 0.35)) / 0.35).clamp(0.0, 1.0);
        let alpha = kin * kout;
        if alpha <= 0.01 { return; }
        let slide = (1.0 - kin) * -24.0 + (1.0 - kout) * -10.0;
        let bx = MAP_X + 12.0;
        let by = MAP_Y + 12.0 + slide;
        let bw = MAP_W - 24.0;
        let bh = 84.0;
        let r = g.rect(bx, by, bw, bh);
        let border_col = mix(t.accent, GOLD, 0.35);

        // Drop shadow, warm body, glowing border and the initial white flash.
        p.rect_filled(r.translate(Vec2::new(0.0, 5.0 * g.s)), g.cr(18.0), a(Color32::BLACK, 0.34 * alpha));
        p.rect_filled(r, g.cr(18.0), a(mix(rgb(9, 15, 29), t.accent, 0.20), 0.975 * alpha));
        let pulse = 0.55 + 0.45 * ((age * 14.0).sin() * 0.5 + 0.5);
        p.rect_stroke(r, g.cr(18.0), Stroke::new((2.0 * g.s).max(1.0), a(border_col, (0.60 + 0.30 * pulse) * alpha)), StrokeKind::Inside);
        let flash = (1.0 - (age / 0.32).clamp(0.0, 1.0)).powf(1.4);
        if flash > 0.0 { p.rect_filled(r, g.cr(18.0), a(INK, 0.20 * flash * alpha)); }
        // Left accent bar.
        p.rect_filled(g.rect(bx + 14.0, by + 15.0, 6.0, bh - 30.0), g.cr(3.0), a(t.accent, alpha));

        // Avatar: real image when loaded, initials disc otherwise.
        let ac = g.pt(bx + 14.0 + 6.0 + 14.0 + 28.0, by + bh * 0.5);
        let palette = [EMBER, CYAN, GOLD, rgb(112, 220, 140), rgb(170, 132, 255), rgb(255, 128, 166), rgb(90, 170, 255)];
        let avc = palette[(t.seed as usize) % palette.len()];
        p.circle_filled(ac, 29.0 * g.s, a(avc, alpha));
        p.circle_stroke(ac, 29.0 * g.s, Stroke::new((2.2 * g.s).max(1.0), a(rgb(7, 12, 24), alpha)));
        let loaded = t.avatar.as_deref().filter(|u| u.starts_with("http")).and_then(|u| {
            match ctx.try_load_texture(u, egui::TextureOptions::LINEAR, egui::load::SizeHint::Size(116, 116)) {
                Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.id),
                Ok(_) => { ctx.request_repaint(); None }
                Err(_) => None,
            }
        });
        if let Some(tex) = loaded {
            let ir = Rect::from_center_size(ac, Vec2::splat(54.0 * g.s));
            p.image(tex, ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_white_alpha((alpha * 255.0) as u8));
            p.rect_stroke(ir, g.cr(13.0), Stroke::new((2.2 * g.s).max(1.0), a(rgb(7, 12, 24), alpha)), StrokeKind::Inside);
        } else {
            p.text(ac, Align2::CENTER_CENTER, &t.initials, font(F_T6, 26.0 * g.s), a(rgb(10, 18, 34), alpha));
        }

        let tx = bx + 14.0 + 6.0 + 14.0 + 56.0 + 14.0;
        // Line 1: truncated username + " sent " + gift name.
        let uname = truncate_name(&t.name, 18);
        let mut x = tx;
        let ucol = a(INK, alpha);
        let scol = a(MUTED, 0.95 * alpha);
        let gcol = a(mix(t.accent, INK, 0.30), alpha);
        let wu = measure(p, &uname, F_B8, 20.0, g);
        txt(p, g, x, by + 25.0, Align2::LEFT_CENTER, &uname, F_B8, 20.0, ucol);
        x += wu;
        txt(p, g, x, by + 25.5, Align2::LEFT_CENTER, " sent ", F_B6, 19.0, scol);
        x += measure(p, " sent ", F_B6, 19.0, g);
        let gift_txt = fit_text(p, &t.gift_name, F_B8, 20.0, g, 260.0);
        txt(p, g, x, by + 25.0, Align2::LEFT_CENTER, &gift_txt, F_B8, 20.0, gcol);
        // Line 2: "<N> troops for <State>".
        let mut x2 = tx;
        let num_txt = fmt_num(t.troops);
        let for_txt = " troops for ";
        let state_txt = &t.state_name;
        txt(p, g, x2, by + 56.0, Align2::LEFT_CENTER, &num_txt, F_T6, 38.0, a(GOLD, alpha));
        x2 += measure(p, &num_txt, F_T6, 38.0, g);
        txt(p, g, x2, by + 57.0, Align2::LEFT_CENTER, for_txt, F_B7, 22.0, a(INK, 0.92 * alpha));
        x2 += measure(p, for_txt, F_B7, 22.0, g);
        txt(p, g, x2, by + 57.0, Align2::LEFT_CENTER, state_txt, F_B8, 24.0, a(mix(t.accent, INK, 0.25), alpha));

        // Right-side "THANK YOU!" pill.
        let label = "THANK YOU!";
        let lw = measure(p, label, F_T6, 27.0, g);
        let pw = lw + 42.0;
        let pill = g.rect(bx + bw - 16.0 - pw, by + bh * 0.5 - 19.0, pw, 38.0);
        // Solid gold pill with near-black text so the label stays readable on every gift color.
        p.rect_filled(pill, g.cr(12.0), a(GOLD, 0.97 * alpha));
        p.rect_stroke(pill, g.cr(12.0), Stroke::new((1.2 * g.s).max(1.0), a(rgb(255, 241, 196), 0.85 * alpha)), StrokeKind::Inside);
        // Anchor in stage coordinates (subtract the letterbox origin) so the label centers even when the window is not exactly 9:16.
        let pc = g.inv(pill.center());
        // Teko's ink sits a little above and left of its layout box; nudge so the badge padding is even on all sides.
        txt(p, g, pc.0 + 0.5, pc.1 + 2.0, Align2::CENTER_CENTER, label, F_T6, 27.0, a(rgb(20, 17, 10), alpha));
    }

    fn draw_winner(&mut self, p: &Painter, g: Geo, snap: &Snapshot, res: &RoundResult, now: i64, map_rect: Rect, time: f32) {
        if self.overlay_round != Some(snap.round_no) {
            self.overlay_round = Some(snap.round_no);
            self.overlay_start = now;
        }
        let age = (now - self.overlay_start) as f32 / 1000.0;
        let appear = ease_out((age / 0.35).clamp(0.0, 1.0));
        let alpha = appear;
        let win = res.winner.max(0) as usize;
        let info = &self.map.states[win];
        let wc = self.state_color(win);
        // Backdrop.
        p.rect_filled(map_rect.shrink(1.0 * g.s), g.cr(21.0), a(rgb(2, 5, 11), 0.86 * alpha));

        // Confetti behind the card.
        let palette = [EMBER, CYAN, GOLD, rgb(112, 220, 140), rgb(255, 128, 166), INK, rgb(170, 132, 255)];
        for i in 0..34u32 {
            let h1 = hash01(i * 7 + 1); let h2 = hash01(i * 13 + 5); let h3 = hash01(i * 29 + 11);
            let speed = 0.085 + h2 * 0.09;
            let life = ((age * speed + h1) % 1.0).clamp(0.0, 1.0);
            let sway = ((age * 1.7 + h3 * 6.28).sin()) * (14.0 + h2 * 18.0);
            let cx = MAP_X + 18.0 + h2 * (MAP_W - 36.0) + sway;
            let cy = MAP_Y + 10.0 + life * (MAP_H - 20.0);
            if cx < MAP_X || cx > MAP_X + MAP_W { continue; }
            let ang = age * (1.4 + h3 * 2.2) + h1 * 6.28;
            let half = (5.0 + h3 * 4.0) * g.s;
            let dir = Vec2::new(ang.cos(), ang.sin()) * half;
            let col = palette[(h1 * palette.len() as f32) as usize % palette.len()];
            let fa = alpha * (1.0 - (life * life * life)).clamp(0.0, 1.0) * 0.92;
            p.line_segment([g.pt(cx, cy) - dir, g.pt(cx, cy) + dir], Stroke::new((3.2 * g.s).max(1.5), a(col, fa)));
        }

        // Card geometry, computed from the same stacking rules as the web card.
        let top_n = res.top.len();
        let name_size: f32 = if info.name.len() <= 8 { 150.0 } else if info.name.len() <= 11 { 122.0 } else { 96.0 };
        let card_h = 34.0 + 15.0 + 22.0 + 24.0 + 6.0 + name_size * 0.8 + 14.0 + 84.0 + 20.0 + 8.0 + 20.0 + 13.0 + 10.0
            + if top_n == 0 { 46.0 } else { top_n as f32 * 60.0 + (top_n as f32 - 1.0) * 8.0 } + 20.0 + 52.0 + 30.0 + 8.0;
        let card_w = 900.0;
        let card = g.rect(MAP_X + (MAP_W - card_w) * 0.5, MAP_Y + (MAP_H - card_h) * 0.5 + (1.0 - appear) * 26.0, card_w, card_h);
        let cx = MAP_X + MAP_W * 0.5;
        // Card bg + border.
        let cp = p.with_clip_rect(card.expand(4.0 * g.s));
        cp.rect_filled(card.translate(Vec2::new(0.0, 10.0 * g.s)), g.cr(28.0), a(Color32::BLACK, 0.35 * alpha));
        cp.rect_filled(card, g.cr(28.0), a(rgb(13, 21, 39), 0.985 * alpha));
        cp.rect_stroke(card, g.cr(28.0), Stroke::new((1.5 * g.s).max(1.0), a(mix(wc, INK, 0.18), 0.62 * alpha)), StrokeKind::Inside);
        // Top accent strip.
        let card_pos = g.inv(card.min);
        cp.rect_filled(g.rect(card_pos.0 + 1.0, card_pos.1, card.width() / g.s - 2.0, 7.0), g.cr(4.0), a(wc, alpha * 0.95));

        let mut y = card_pos.1 + 34.0 + 7.0;
        let fp = p.with_clip_rect(card.shrink(2.0 * g.s));
        txt(&fp, g, cx, y + 7.0, Align2::CENTER_CENTER, &format!("ROUND {}  •  FINAL STANDINGS", snap.round_no), F_M4, 12.0, a(MUTED, 0.9 * alpha));
        y += 15.0 + 24.0;
        let label = "WINNER";
        let lw = measure(&fp, label, F_B8, 21.0, g);
        let dotx = cx - lw * 0.5 - 13.0;
        fp.circle_filled(g.pt(dotx, y + 9.0), 5.0 * g.s, a(wc, alpha));
        fp.circle_stroke(g.pt(dotx, y + 9.0), 9.0 * g.s, Stroke::new((1.5 * g.s).max(1.0), a(wc, 0.4 * alpha)));
        txt(&fp, g, cx, y + 9.0, Align2::CENTER_CENTER, label, F_B8, 21.0, a(wc, alpha));
        y += 24.0 + 6.0 + name_size * 0.8 * 0.5;
        // Winner name with a coloured offset copy for the glow/shadow.
        let name = info.name.to_uppercase();
        let nfit = fit_text(&fp, &name, F_T7, name_size, g, card_w - 60.0);
        let nfont = font(F_T7, name_size * g.s);
        fp.text(g.pt(cx + 2.0, y + 3.0), Align2::CENTER_CENTER, &nfit, nfont.clone(), a(wc, 0.55 * alpha));
        fp.text(g.pt(cx, y), Align2::CENTER_CENTER, &nfit, nfont, a(INK, alpha));
        y += name_size * 0.8 * 0.5 + 14.0;
        // Land held.
        txt(&fp, g, cx, y + 34.0, Align2::CENTER_CENTER, &fmt_num(res.land as i64), F_T7, 84.0, a(wc, alpha));
        let land_w = measure(&fp, &fmt_num(res.land as i64), F_T7, 84.0, g);
        let share = if res.total_cells > 0 { res.land as f32 / res.total_cells as f32 * 100.0 } else { 0.0 };
        let held = "COUNTIES HELD";
        let held_w = measure(&fp, held, F_B8, 25.0, g);
        let share_s = format!("{share:.1}% OF THE MAP");
        let share_w = measure(&fp, &share_s, F_M4, 11.5, g);
        let line_w = held_w + 16.0 + share_w;
        let line_x = cx - line_w * 0.5;
        txt(&fp, g, line_x, y + 84.0, Align2::LEFT_CENTER, held, F_B8, 25.0, a(INK, alpha));
        txt(&fp, g, line_x + held_w + 16.0, y + 88.0, Align2::LEFT_CENTER, &share_s, F_M4, 11.5, a(MUTED, 0.9 * alpha));
        let _ = land_w;
        y += 84.0 + 20.0;
        // Land bar.
        let bar = g.rect(cx - 200.0, y, 400.0, 8.0);
        fp.rect_filled(bar, g.cr(4.0), a(Color32::WHITE, 0.09 * alpha));
        let frac = (res.land as f32 / res.total_cells.max(1) as f32).clamp(0.0, 1.0);
        if frac > 0.0 {
            let fill = Rect::from_min_size(bar.min, Vec2::new((bar.width() * frac).max(6.0 * g.s), bar.height()));
            fp.rect_filled(fill, g.cr(4.0), a(wc, alpha));
        }
        y += 8.0 + 20.0;
        txt(&fp, g, cx, y + 6.5, Align2::CENTER_CENTER, "TOP CONTRIBUTORS", F_M4, 11.5, a(MUTED, 0.9 * alpha));
        y += 13.0 + 10.0;
        if res.top.is_empty() {
            txt(&fp, g, cx, y + 23.0, Align2::CENTER_CENTER, "No contributors on record.", F_B6, 20.0, a(MUTED, 0.8 * alpha));
            y += 46.0;
        } else {
            for (k, c) in res.top.iter().enumerate() {
                let rr = g.rect(cx - 330.0, y, 660.0, 60.0);
                fp.rect_filled(rr, g.cr(13.0), a(Color32::WHITE, 0.055 * alpha));
                fp.rect_stroke(rr, g.cr(13.0), Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.07 * alpha)), StrokeKind::Inside);
                let cy = y + 30.0;
                txt(&fp, g, cx - 330.0 + 24.0, cy - 1.0, Align2::CENTER_CENTER, &format!("{}", k + 1), F_T5, 30.0, a(wc, alpha));
                // avatar
                let avc = palette[(hash_str(&c.id) as usize) % palette.len()];
                let ac = g.pt(cx - 330.0 + 56.0, cy);
                fp.circle_filled(ac, 22.0 * g.s, a(avc, alpha));
                let ini: String = c.name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
                fp.text(ac, Align2::CENTER_CENTER, if ini.is_empty() { "?" } else { &ini }, font(F_T6, 21.0 * g.s), a(rgb(10, 18, 34), alpha));
                let name_x = cx - 330.0 + 90.0;
                txt(&fp, g, name_x, cy - 1.0, Align2::LEFT_CENTER, &fit_text(&fp, &c.name, F_B7, 25.0, g, 330.0), F_B7, 25.0, a(INK, alpha));
                txt(&fp, g, cx + 330.0 - 20.0, cy - 8.0, Align2::RIGHT_CENTER, &fmt_num(c.points.round() as i64), F_T6, 30.0, a(wc, alpha));
                txt(&fp, g, cx + 330.0 - 20.0, cy + 13.0, Align2::RIGHT_CENTER, "POINTS", F_M4, 8.5, a(MUTED, 0.8 * alpha));
                y += 60.0 + 8.0;
            }
        }
        y += 20.0;
        // Next-war pill.
        let left = fmt_clock(snap.phase_remaining_ms);
        let lw2 = measure(&fp, "NEXT WAR IN", F_M4, 12.0, g);
        let tw2 = measure(&fp, &left, F_T6, 38.0, g);
        let pw = 24.0 + lw2 + 14.0 + tw2 + 24.0;
        let pill = g.rect(cx - pw * 0.5, y, pw, 52.0);
        fp.rect_filled(pill, g.cr(15.0), a(rgb(6, 11, 23), 0.72 * alpha));
        fp.rect_stroke(pill, g.cr(15.0), Stroke::new((1.0 * g.s).max(1.0), a(Color32::WHITE, 0.10 * alpha)), StrokeKind::Inside);
        txt(&fp, g, cx - pw * 0.5 + 24.0, y + 25.0, Align2::LEFT_CENTER, "NEXT WAR IN", F_M4, 12.0, a(MUTED, 0.95 * alpha));
        txt(&fp, g, cx - pw * 0.5 + 24.0 + lw2 + 14.0, y + 24.0, Align2::LEFT_CENTER, &left, F_T6, 38.0, a(GOLD, alpha));
        let _ = time;
    }
}
