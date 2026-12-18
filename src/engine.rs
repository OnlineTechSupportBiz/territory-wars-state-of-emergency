// Copyright 2026 Online Tech Support LLC
// Territory Wars engine. Pure simulation: no sockets, no rendering, no TikTok types.
// It consumes normalized viewer actions and is driven by tick(now_ms).
use crate::config::{Config, StrikeCfg};
use crate::map::Map;
use crate::rng::{clamp, Mulberry32};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

pub const MAX_FEED: usize = 14;

fn fmt_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}
const MAX_PENDING_GIFTS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Mustering,
    Battle,
    Ended,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self { Phase::Mustering => "mustering", Phase::Battle => "battle", Phase::Ended => "ended" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GiftTier {
    Small,
    Medium,
    Large,
}

impl GiftTier {
    pub fn as_str(self) -> &'static str {
        match self { GiftTier::Small => "small", GiftTier::Medium => "medium", GiftTier::Large => "large" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontKind {
    Ground,
    Jet,
}

impl FrontKind {
    pub fn as_str(self) -> &'static str {
        match self { FrontKind::Ground => "ground", FrontKind::Jet => "jet" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrikeKind {
    Jet,
    Nuke,
}

impl StrikeKind {
    pub fn as_str(self) -> &'static str {
        match self { StrikeKind::Jet => "jet", StrikeKind::Nuke => "nuke" }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Contributor {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub points: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    pub id: u64,
    pub t: i64,
    pub kind: String,
    pub text: String,
    pub state: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WinCount {
    pub state: usize,
    pub wins: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundResult {
    pub winner: i32,
    pub land: i32,
    pub total_cells: usize,
    pub troops: i64,
    pub top: Vec<Contributor>,
    pub at: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GameEvent {
    RoundStart { round_no: u32, phase: Phase },
    BattleStart,
    RoundEnd { result: RoundResult },
    Capture { cell: usize, x: f32, y: f32, by: usize, from: i32, source: String, kind: String },
    Eliminated { state: usize, by: i32 },
    Revive { state: usize, cells: usize, x: f32, y: f32 },
    Strike {
        id: u64, kind: String, from: usize, target_cell: usize, target_owner: i32,
        target_state: usize, launch_at: i64, impact_at: i64, reason: String,
    },
    Impact {
        id: u64, kind: String, from: usize, target_owner: i32, target_state: usize,
        target_cell: usize, x: f32, y: f32, captures: usize, radius: f32,
    },
    Blocked { by: usize, from: usize, target_cell: usize, x: f32, y: f32, strike_id: u64 },
    Shield { state: usize, until: i64 },
    Milestone { kind: String, from: usize, every: u32, strike_id: u64 },
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Popup {
    Join { user: User, state: usize, claimed: bool, troops: f64, land: i32 },
    Gift {
        user: User, tier: GiftTier, gift_name: String, coins: f64,
        state: Option<usize>, action: String, banked: bool,
    },
    Notice { text: String, state: Option<usize>, user: Option<User> },
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateSnap {
    pub i: usize,
    pub joined: bool,
    pub alive: bool,
    pub troops: i64,
    pub land: i32,
    pub joins: u32,
    pub shield_ms: i64,
    pub viewers: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttackSnap {
    pub id: u64,
    pub a: usize,
    pub d: i32,
    pub ds: usize,
    pub c: usize,
    pub o: usize,
    pub k: String,
    pub p: f32,
    pub air: u8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeaturedSnap {
    pub id: u64,
    pub attacker: usize,
    pub defender: i32,
    pub target_state: usize,
    pub target_cell: usize,
    pub origin_cell: usize,
    pub kind: String,
    pub progress: f32,
    pub neutral: bool,
    pub troops_a: i64,
    pub troops_d: i64,
    pub shield: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrikeSnap {
    pub id: u64,
    pub kind: String,
    pub from: usize,
    pub target_cell: usize,
    pub target_owner: i32,
    pub target_state: usize,
    pub launch_at: i64,
    pub impact_at: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LikesSnap {
    pub total: u64,
    pub meter: u64,
    pub every: u64,
    pub per_like: u32,
    pub next: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub t: i64,
    pub round_no: u32,
    pub phase: Phase,
    pub phase_ends_at: i64,
    pub phase_remaining_ms: i64,
    pub total_cells: usize,
    pub owners: Vec<i32>,
    pub states: Vec<StateSnap>,
    pub attacks: Vec<AttackSnap>,
    pub featured: Option<FeaturedSnap>,
    pub strikes: Vec<StrikeSnap>,
    pub likes: LikesSnap,
    pub feed: Vec<FeedItem>,
    pub wins_today: Vec<WinCount>,
    pub wins_total: u32,
    pub round_result: Option<RoundResult>,
    pub events: Vec<GameEvent>,
    pub popups: Vec<Popup>,
}

#[derive(Clone, Debug)]
pub struct St {
    pub i: usize,
    pub name: String,
    pub abbr: String,
    pub joined: bool,
    pub alive: bool,
    pub troops: f64,
    pub land: i32,
    pub joins: u32,
    pub shield_until: i64,
    pub contributors: Vec<Contributor>,
    pub cidx: HashMap<String, usize>,
    pub viewers: Vec<String>,
}

impl St {
    fn new(i: usize, name: &str, abbr: &str) -> Self {
        Self {
            i, name: name.to_string(), abbr: abbr.to_string(), joined: false, alive: false,
            troops: 0.0, land: 0, joins: 0, shield_until: 0,
            contributors: Vec::new(), cidx: HashMap::new(), viewers: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct Gift {
    name: String,
    coins: f64,
    tier: GiftTier,
}

#[derive(Clone, Debug)]
struct Pending {
    user: User,
    troops: f64,
    gifts: Vec<Gift>,
}

#[derive(Clone, Debug)]
pub struct Front {
    pub id: u64,
    pub attacker: usize,
    pub defender_owner: i32,
    pub target_state: usize,
    pub target_cell: usize,
    pub origin_cell: usize,
    pub progress: f64,
    pub kind: FrontKind,
    pub air: bool,
    pub captures_left: i32,
    pub started_at: i64,
    pub expires_at: i64,
}

#[derive(Clone, Debug)]
pub struct Strike {
    pub id: u64,
    pub kind: StrikeKind,
    pub from: usize,
    pub target_cell: usize,
    pub target_owner: i32,
    pub target_state: usize,
    pub launch_at: i64,
    pub impact_at: i64,
    pub silent_feed: bool,
}

#[derive(Clone, Debug)]
struct Target {
    cell: usize,
    owner: i32,
    state: usize,
}

#[derive(Clone, Debug)]
struct FrontOpt {
    cell: usize,
    from: usize,
    owner: i32,
    home: usize,
    air: bool,
}

#[derive(Clone, Debug)]
struct Group {
    key: (i32, usize),
    options: Vec<FrontOpt>,
    weight: f64,
}

pub struct Game {
    pub map: Arc<Map>,
    pub cfg: Config,
    pub rng: Mulberry32,
    pub now: i64,
    pub last_tick_at: i64,
    pub owner: Vec<i32>,
    pub states: Vec<St>,
    pub wins: BTreeMap<usize, u32>,
    pub viewer_state: HashMap<String, usize>,
    pending: HashMap<String, Pending>,
    pub fronts: Vec<Front>,
    pub strikes: Vec<Strike>,
    next_front_id: u64,
    next_strike_id: u64,
    pub feed: Vec<FeedItem>,
    feed_seq: u64,
    events: Vec<GameEvent>,
    popups: Vec<Popup>,
    like_meters: Vec<u64>,
    like_total: u64,
    pub round_no: u32,
    pub round_started_at: i64,
    pub battle_started_at: Option<i64>,
    pub phase: Phase,
    pub phase_ends_at: i64,
    featured_id: Option<u64>,
    featured_until: i64,
    pub round_result: Option<RoundResult>,
    last_front_spawn_at: i64,
    air_partner: Vec<Option<usize>>,
}

impl Game {
    pub fn new(map: Arc<Map>, cfg: Config, now: i64, wins: BTreeMap<usize, u32>, seed: Option<u32>) -> Self {
        let mut air_partner = vec![None; map.states.len()];
        for pair in &cfg.battle.air_routes {
            if let (Some(a), Some(b)) = (map.abbr_idx(&pair[0]), map.abbr_idx(&pair[1])) {
                if a != b {
                    air_partner[a] = Some(b);
                    air_partner[b] = Some(a);
                }
            }
        }
        let seed = seed.unwrap_or_else(|| (((now as u64) ^ 0x9e37_79b9) & 0x7fff_ffff) as u32);
        let n = map.counties.len();
        let like_meters = vec![0; cfg.likes.heart_milestones.len()];
        let mut g = Self {
            states: map.states.iter().map(|s| St::new(s.i, &s.name, &s.abbr)).collect(),
            map, cfg, rng: Mulberry32::new(seed), now, last_tick_at: now,
            owner: vec![-1; n], wins, viewer_state: HashMap::new(), pending: HashMap::new(),
            fronts: Vec::new(), strikes: Vec::new(), next_front_id: 1, next_strike_id: 1,
            feed: Vec::new(), feed_seq: 0, events: Vec::new(), popups: Vec::new(),
            like_meters, like_total: 0,
            round_no: 0, round_started_at: now, battle_started_at: None,
            phase: Phase::Mustering, phase_ends_at: now, featured_id: None, featured_until: 0,
            round_result: None, last_front_spawn_at: now, air_partner,
        };
        g.start_round(now);
        g
    }

    // ---- small utilities ---------------------------------------------------------------
    fn add_feed(&mut self, kind: &str, text: impl Into<String>, state: Option<usize>) {
        self.feed_seq += 1;
        self.feed.insert(0, FeedItem { id: self.feed_seq, t: self.now, kind: kind.to_string(), text: text.into(), state });
        self.feed.truncate(MAX_FEED);
    }

    fn emit(&mut self, event: GameEvent) {
        self.events.push(event);
    }

    fn popup(&mut self, p: Popup) {
        self.popups.push(p);
    }

    pub fn public_user(v: &Value) -> Option<User> {
        let obj = v.as_object()?;
        let raw = obj.get("id").or_else(|| obj.get("userId")).or_else(|| obj.get("uniqueId"))?;
        let id_raw = match raw {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return None,
        };
        let id: String = id_raw.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(64).collect();
        if id.is_empty() { return None; }
        let name_raw = obj.get("name").or_else(|| obj.get("nickname")).or_else(|| obj.get("uniqueId"));
        let name_src = name_raw.and_then(Value::as_str).unwrap_or("viewer");
        let name_clean = name_src.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
        let name: String = name_clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect();
        let name = if name.is_empty() { "viewer".to_string() } else { name };
        let avatar = obj.get("avatar").and_then(Value::as_str).filter(|s| s.len() <= 600).map(|s| s.to_string());
        Some(User { id, name, avatar })
    }

    fn add_contributor(&mut self, si: usize, user: &User, points: f64) {
        let pts = points.max(0.0);
        let st = &mut self.states[si];
        if let Some(&ci) = st.cidx.get(&user.id) {
            let c = &mut st.contributors[ci];
            if !user.name.is_empty() { c.name = user.name.clone(); }
            if user.avatar.is_some() { c.avatar = user.avatar.clone(); }
            c.points += pts;
        } else {
            let ci = st.contributors.len();
            st.contributors.push(Contributor { id: user.id.clone(), name: user.name.clone(), avatar: user.avatar.clone(), points: pts });
            st.cidx.insert(user.id.clone(), ci);
        }
    }

    fn add_troops(&mut self, si: usize, amount: f64, user: &User, points: f64) -> f64 {
        let add = if amount.is_finite() { amount.max(0.0) } else { 0.0 };
        if add <= 0.0 || !self.states[si].alive { return 0.0; }
        let room = (self.cfg.join.max_troops - self.states[si].troops).max(0.0);
        let applied = add.min(room);
        self.states[si].troops += applied;
        self.add_contributor(si, user, points);
        applied
    }

    fn pending_entry(&mut self, user: &User) -> &mut Pending {
        let uid = user.id.clone();
        let entry = self.pending.entry(uid).or_insert_with(|| Pending { user: user.clone(), troops: 0.0, gifts: Vec::new() });
        entry.user = user.clone();
        entry
    }

    fn flush_pending_for_state(&mut self, si: usize, _now: i64) {
        let viewers = self.states[si].viewers.clone();
        for uid in viewers {
            if let Some(mut p) = self.pending.remove(&uid) {
                if p.troops > 0.0 {
                    let t = p.troops;
                    self.add_troops(si, t, &p.user, t);
                    p.troops = 0.0;
                }
                if p.troops > 0.0 || !p.gifts.is_empty() {
                    self.pending.insert(uid, p);
                }
            }
        }
    }

    /// Test/debug helper: banked troop total and saved gift count for a viewer.
    pub fn pending_get(&self, uid: &str) -> Option<(f64, usize)> {
        self.pending.get(uid).map(|p| (p.troops, p.gifts.len()))
    }

    pub fn leading_state(&self, exclude: i32) -> Option<usize> {
        let mut best: Option<usize> = None;
        for st in &self.states {
            if !st.joined || !st.alive || st.land <= 0 || st.i as i32 == exclude { continue; }
            if let Some(bi) = best {
                let b = &self.states[bi];
                if st.land > b.land || (st.land == b.land && st.troops > b.troops) { best = Some(st.i); }
            } else {
                best = Some(st.i);
            }
        }
        best
    }

    // ---- round lifecycle ---------------------------------------------------------------
    pub fn start_round(&mut self, now: i64) {
        self.now = now;
        self.last_tick_at = now;
        self.round_no += 1;
        self.round_started_at = now;
        self.battle_started_at = None;
        self.owner.iter_mut().for_each(|o| *o = -1);
        self.states = self.map.states.iter().map(|s| St::new(s.i, &s.name, &s.abbr)).collect();
        self.fronts.clear();
        self.strikes.clear();
        self.viewer_state.clear();
        self.featured_id = None;
        self.featured_until = 0;
        self.round_result = None;
        self.like_meters = vec![0; self.cfg.likes.heart_milestones.len()];
        self.like_total = 0;
        self.events.clear();
        self.popups.clear();
        self.feed.clear();

        let muster = self.cfg.mustering_seconds.max(0.0);
        self.phase = if muster > 0.0 { Phase::Mustering } else { Phase::Battle };
        let secs = if self.phase == Phase::Mustering { muster } else { self.cfg.round_seconds };
        self.phase_ends_at = now + (secs * 1000.0) as i64;
        self.last_front_spawn_at = now - self.cfg.battle.spawn_interval_ms as i64;
        if self.phase == Phase::Battle { self.battle_started_at = Some(now); }

        let rn = self.round_no;
        self.add_feed("round", format!("Round {rn} is open. Comment your state to join."), None);
        self.emit(GameEvent::RoundStart { round_no: rn, phase: self.phase });
    }

    pub fn begin_battle(&mut self, now: i64) {
        self.phase = Phase::Battle;
        self.battle_started_at = Some(now);
        self.phase_ends_at = now + (self.cfg.round_seconds * 1000.0) as i64;
        self.last_front_spawn_at = now - self.cfg.battle.spawn_interval_ms as i64;
        self.add_feed("battle", "Battle is live. Most land at 0:00 wins the round.", None);
        self.emit(GameEvent::BattleStart);
    }

    pub fn tick(&mut self, now: i64) {
        self.now = now;
        let dt = clamp((now - self.last_tick_at) as f64 / 1000.0, 0.0, 0.5);
        self.last_tick_at = now;
        match self.phase {
            Phase::Mustering => {
                if now >= self.phase_ends_at { self.begin_battle(now); }
            }
            Phase::Battle => {
                if now >= self.phase_ends_at {
                    self.end_battle(now);
                    return;
                }
                let mut left = dt;
                while left > 1e-6 {
                    let step = left.min(0.1);
                    let sub_now = now - ((left - step) * 1000.0) as i64;
                    self.step_battle(sub_now, step);
                    left -= step;
                }
                self.update_featured(now);
            }
            Phase::Ended => {
                if now >= self.phase_ends_at { self.start_round(now); }
            }
        }
    }

    pub fn end_battle(&mut self, now: i64) {
        self.now = now;
        self.phase = Phase::Ended;
        self.phase_ends_at = now + (self.cfg.end_countdown_seconds * 1000.0) as i64;
        self.fronts.clear();
        self.strikes.clear();
        self.featured_id = None;
        self.featured_until = 0;

        let winner = self.leading_state(-1);
        let result = if let Some(wi) = winner {
            let w = &self.states[wi];
            let nw = self.wins.get(&wi).copied().unwrap_or(0) + 1;
            self.wins.insert(wi, nw);
            let mut top: Vec<Contributor> = w.contributors.clone();
            top.sort_by(|a, b| b.points.partial_cmp(&a.points).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.name.cmp(&b.name)));
            top.truncate(3);
            for c in &mut top { c.points = c.points.round(); }
            let result = RoundResult { winner: wi as i32, land: w.land, total_cells: self.owner.len(), troops: w.troops.round() as i64, top, at: now };
            let text = format!("{} wins round {} with {} counties.", w.name, self.round_no, w.land);
            self.add_feed("win", text, Some(wi));
            self.emit(GameEvent::RoundEnd { result: result.clone() });
            result
        } else {
            let result = RoundResult { winner: -1, land: 0, total_cells: self.owner.len(), troops: 0, top: Vec::new(), at: now };
            self.add_feed("win", "No land was claimed. The map stays gray.", None);
            self.emit(GameEvent::RoundEnd { result: result.clone() });
            result
        };
        self.round_result = Some(result);
    }

    pub fn skip_phase(&mut self, now: i64) -> Phase {
        match self.phase {
            Phase::Ended => self.start_round(now),
            Phase::Mustering => self.begin_battle(now),
            Phase::Battle => self.end_battle(now),
        }
        self.phase
    }

    // ---- viewer actions -----------------------------------------------------------------
    pub fn action(&mut self, evt: &Value, now: i64) -> Value {
        let Some(user) = Self::public_user(evt.get("user").unwrap_or(&Value::Null)) else {
            return json!({"ok": false, "reason": "missing-user"});
        };
        let typ = evt.get("type").and_then(Value::as_str).unwrap_or("");
        match typ {
            "chat" => {
                let text = evt.get("text").or_else(|| evt.get("comment")).and_then(Value::as_str).unwrap_or("");
                match self.map.parse_state(text) {
                    Some(si) => {
                        if let Some(&cur) = self.viewer_state.get(&user.id) {
                            let bonus = self.cfg.likes.comment_likes;
                            if cur == si && bonus > 0 {
                                // Repeated state comments count as a like rally for the viewer's
                                // current state, advancing the same heart milestones.
                                self.apply_like(&user, bonus, now);
                                json!({"ok": true, "type": "comment", "state": si, "likes": bonus})
                            } else {
                                json!({"ok": false, "reason": "already-joined", "state": cur})
                            }
                        } else {
                            self.join(&user, si, now, text)
                        }
                    }
                    None => json!({"ok": false, "reason": "no-state"}),
                }
            }
            "join" => {
                let si = match evt.get("state") {
                    Some(Value::Number(n)) => n.as_u64().map(|x| x as usize),
                    Some(Value::String(s)) => self.map.parse_state(s),
                    _ => None,
                };
                match si {
                    Some(si) if si < self.states.len() => self.join(&user, si, now, ""),
                    _ => json!({"ok": false, "reason": "bad-state"}),
                }
            }
            "like" => {
                let count = evt.get("count").and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64))).unwrap_or(1).max(1);
                self.apply_like(&user, count, now);
                json!({"ok": true, "type": "like"})
            }
            "gift" => self.apply_gift(&user, evt, now),
            other => json!({"ok": true, "type": other}),
        }
    }

    pub fn join(&mut self, user: &User, si: usize, now: i64, _source: &str) -> Value {
        self.now = now;
        if si >= self.states.len() { return json!({"ok": false, "reason": "bad-state"}); }
        if self.viewer_state.contains_key(&user.id) { return json!({"ok": false, "reason": "already-joined"}); }
        if self.phase == Phase::Ended {
            let text = "Ceasefire. The next war starts in a moment.".to_string();
            self.popup(Popup::Notice { text, state: Some(si), user: Some(user.clone()) });
            return json!({"ok": false, "reason": "ended"});
        }
        if self.states[si].joined && !self.states[si].alive {
            let text = format!("{} is out. Send a gift to revive it.", self.states[si].name);
            self.popup(Popup::Notice { text, state: Some(si), user: Some(user.clone()) });
            return json!({"ok": false, "reason": "eliminated"});
        }

        self.viewer_state.insert(user.id.clone(), si);
        self.states[si].viewers.push(user.id.clone());
        self.states[si].joins += 1;

        let claimed = !self.states[si].joined;
        let gain;
        if claimed {
            self.states[si].joined = true;
            self.states[si].alive = true;
            self.states[si].troops = 0.0;
            self.states[si].land = 0;
            let cells = self.map.home_cells[si].clone();
            for c in cells {
                if self.owner[c] == -1 {
                    self.owner[c] = si as i32;
                    self.states[si].land += 1;
                }
            }
            gain = self.cfg.join.base_troops;
            self.add_troops(si, gain, user, gain);
            self.seize_min_home(si, now);
        } else {
            gain = self.cfg.join.troops_per_join;
            self.add_troops(si, gain, user, gain);
        }

        let land = self.states[si].land;
        self.popup(Popup::Join { user: user.clone(), state: si, claimed, troops: gain.round(), land });
        if claimed {
            let text = format!("{} claims {}.", user.name, self.states[si].name);
            self.add_feed("join", text, Some(si));
        }
        self.apply_pending(si, user, now);
        json!({"ok": true, "state": si, "claimed": claimed, "land": self.states[si].land})
    }

    fn dist2_to_state(&self, cell: usize, si: usize) -> f32 {
        let p = self.map.states[si].c;
        let q = self.map.counties[cell].c;
        (p[0] - q[0]) * (p[0] - q[0]) + (p[1] - q[1]) * (p[1] - q[1])
    }

    fn seize_min_home(&mut self, si: usize, now: i64) {
        let have = self.states[si].land;
        let need = (self.cfg.join.min_home_cells.min(self.map.home_cells[si].len()) as i32 - have).max(0) as usize;
        if need == 0 { return; }
        let mut candidates: Vec<usize> = self.map.home_cells[si].iter().copied().filter(|&c| self.owner[c] != si as i32).collect();
        candidates.sort_by(|&a, &b| self.dist2_to_state(a, si).partial_cmp(&self.dist2_to_state(b, si)).unwrap_or(std::cmp::Ordering::Equal));
        for c in candidates.into_iter().take(need) {
            let old = self.owner[c];
            if old == si as i32 { continue; }
            self.owner[c] = si as i32;
            self.states[si].land += 1;
            if old >= 0 {
                let oi = old as usize;
                self.states[oi].land = (self.states[oi].land - 1).max(0);
                if self.states[oi].land <= 0 { self.eliminate(oi, now, si as i32); }
            }
        }
    }

    fn apply_pending(&mut self, si: usize, user: &User, now: i64) {
        let Some(mut p) = self.pending.remove(&user.id) else { return; };
        if p.troops > 0.0 {
            let t = p.troops;
            self.add_troops(si, t, &p.user, t);
            p.troops = 0.0;
        }
        let queue: Vec<Gift> = p.gifts.drain(..).collect();
        for gift in queue {
            if self.phase == Phase::Ended {
                p.gifts.push(gift);
            } else {
                let evt = json!({"coins": gift.coins, "giftName": gift.name});
                self.apply_gift(&p.user, &evt, now);
            }
        }
        if p.troops > 0.0 || !p.gifts.is_empty() {
            self.pending.insert(user.id.clone(), p);
        }
    }

    pub fn apply_like(&mut self, user: &User, count: u64, now: i64) {
        self.now = now;
        let likes = count.clamp(1, 10_000);
        let amount = self.cfg.likes.troops_per_like * likes as f64;
        let si = self.viewer_state.get(&user.id).copied();
        let has_alive = si.map(|s| self.states[s].alive).unwrap_or(false);

        let max_troops = self.cfg.join.max_troops;
        if self.phase != Phase::Ended && has_alive {
            self.add_troops(si.unwrap(), amount, user, amount);
        } else {
            let p = self.pending_entry(user);
            p.troops = (p.troops + amount).min(max_troops);
        }

        self.like_total += likes;
        if self.phase == Phase::Ended { return; }

        // Heart milestones: each entry has its own meter (for example every 100 hearts for bonus
        // troops and every 5,000 hearts for a nuke). A large like batch can cross several.
        let milestones = self.cfg.likes.heart_milestones.clone();
        if self.like_meters.len() != milestones.len() { self.like_meters.resize(milestones.len(), 0); }
        for (mi, m) in milestones.iter().enumerate() {
            let every = m.every.max(1);
            self.like_meters[mi] += likes;
            let mut guard = 0u32;
            while self.like_meters[mi] >= every && guard < 60 {
                guard += 1;
                self.like_meters[mi] -= every;
                let from = if has_alive && si.map(|s| self.states[s].land > 0).unwrap_or(false) {
                    si
                } else {
                    self.leading_state(-1)
                };
                let Some(from) = from else { continue; };
                let kind = m.kind.to_ascii_lowercase();
                let every32 = every.min(u32::MAX as u64) as u32;
                if kind == "nuke" || kind == "jet" {
                    if let Some(strike_id) = self.launch_from_state(from, &kind, now, false) {
                        let sname = self.states[from].name.clone();
                        self.emit(GameEvent::Milestone { kind: kind.clone(), from, every: every32, strike_id });
                        let text = format!("{} hearts! {} launches a {}.", fmt_thousands(every), sname, if kind == "nuke" { "nuke" } else { "jet strike" });
                        self.popup(Popup::Notice { text, state: Some(from), user: None });
                    }
                } else {
                    let bonus = m.amount.max(0.0);
                    if bonus > 0.0 {
                        let applied = self.add_troops(from, bonus, user, bonus);
                        if applied > 0.0 {
                            let sname = self.states[from].name.clone();
                            self.emit(GameEvent::Milestone { kind: "troops".to_string(), from, every: every32, strike_id: 0 });
                            let text = format!("{} hearts! {} +{} troops.", fmt_thousands(every), sname, fmt_thousands(bonus.round() as u64));
                            self.popup(Popup::Notice { text, state: Some(from), user: None });
                            let feed_text = format!("Heart milestone: {} +{} troops.", sname, fmt_thousands(bonus.round() as u64));
                            self.add_feed("likes", feed_text, Some(from));
                        }
                    }
                }
            }
        }
    }

    /// Gift tier: configured gift names win first (Rose, Paper Crane, Galaxy and friends), then
    /// the coin thresholds classify any other gift.
    pub fn gift_tier_for(&self, coins: f64, gift_name: &str) -> GiftTier {
        let g = &self.cfg.gifts;
        let n = gift_name.trim();
        if !n.is_empty() {
            if g.small.names.iter().any(|x| x.eq_ignore_ascii_case(n)) { return GiftTier::Small; }
            if g.medium.names.iter().any(|x| x.eq_ignore_ascii_case(n)) { return GiftTier::Medium; }
            if g.large.names.iter().any(|x| x.eq_ignore_ascii_case(n)) { return GiftTier::Large; }
        }
        let c = if coins.is_finite() { coins.max(0.0) } else { 0.0 };
        if c >= g.large.min_coins { GiftTier::Large }
        else if c <= g.small.max_coins { GiftTier::Small }
        else { GiftTier::Medium }
    }

    fn tier_troops(&self, tier: GiftTier) -> f64 {
        match tier {
            GiftTier::Small => self.cfg.gifts.small.troops,
            GiftTier::Medium => self.cfg.gifts.medium.troops,
            GiftTier::Large => self.cfg.gifts.large.troops,
        }
    }

    pub fn apply_gift(&mut self, user: &User, evt: &Value, now: i64) -> Value {
        self.now = now;
        let coins_raw = evt.get("coins").and_then(|v| v.as_f64().or_else(|| v.as_u64().map(|u| u as f64))).unwrap_or(0.0);
        let gift_name_raw = evt.get("giftName").or_else(|| evt.get("name")).and_then(Value::as_str).unwrap_or("Gift");
        let gift_name: String = gift_name_raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().chars().take(40).collect();
        let tier = self.gift_tier_for(coins_raw, &gift_name);
        let gift = Gift {
            name: if gift_name.is_empty() { "Gift".to_string() } else { gift_name },
            coins: if coins_raw.is_finite() { coins_raw.max(0.0) } else { 0.0 },
            tier,
        };

        if self.phase == Phase::Ended {
            self.bank_gift(user, gift);
            return json!({"ok": true, "tier": tier.as_str(), "banked": true, "reason": "between-rounds"});
        }
        let Some(si) = self.viewer_state.get(&user.id).copied() else {
            self.bank_gift(user, gift);
            return json!({"ok": true, "tier": tier.as_str(), "banked": true, "reason": "no-state"});
        };

        let was_alive = self.states[si].alive;
        if !was_alive {
            let revived = self.revive_state(si, now, self.cfg.gifts.small.revive_cells, self.cfg.gifts.small.revive_troops, true);
            if revived == 0 {
                self.bank_gift(user, gift);
                return json!({"ok": true, "tier": tier.as_str(), "banked": true, "reason": "revive-failed"});
            }
        }

        let tier_troops = self.tier_troops(tier);
        self.add_troops(si, tier_troops, user, tier_troops);
        let mut action: &str;
        match tier {
            GiftTier::Small => {
                action = if was_alive { "troops" } else { "revive" };
                let text = if was_alive {
                    format!("{} backs {} with {} (+{} troops).", user.name, self.states[si].name, gift.name, self.cfg.gifts.small.troops.round())
                } else {
                    format!("{} sends {} and revives {}!", user.name, gift.name, self.states[si].name)
                };
                self.add_feed("gift", text, Some(si));
                self.add_contributor(si, user, 150.0);
            }
            GiftTier::Medium => {
                action = "shieldJet";
                self.grant_shield(si, now);
                let jet = self.launch_from_state(si, "jet", now, true);
                if jet.is_none() { action = "shield"; }
                self.add_contributor(si, user, 400.0);
                let text = format!("{} sends {}: shield wall and jet strike for {}.", user.name, gift.name, self.states[si].name);
                self.add_feed("gift", text, Some(si));
            }
            GiftTier::Large => {
                let incoming = self.strikes.iter()
                    .filter(|s| s.kind == StrikeKind::Nuke && s.target_owner == si as i32)
                    .min_by_key(|s| s.impact_at)
                    .cloned();
                if let Some(inc) = incoming {
                    self.strikes.retain(|s| s.id != inc.id);
                    action = "nukeBlock";
                    let cell = self.map.counties[inc.target_cell].c;
                    let from = inc.from;
                    self.emit(GameEvent::Blocked { by: si, from, target_cell: inc.target_cell, x: cell[0], y: cell[1], strike_id: inc.id });
                    self.add_contributor(si, user, 800.0);
                    let text = format!("{} sends {}: {} blocks a nuke!", user.name, gift.name, self.states[si].name);
                    self.add_feed("gift", text, Some(si));
                } else {
                    let nuke = self.launch_from_state(si, "nuke", now, true);
                    action = if nuke.is_some() { "nuke" } else { "troops" };
                    self.add_contributor(si, user, if nuke.is_some() { 800.0 } else { 250.0 });
                    let text = if nuke.is_some() {
                        format!("{} sends {}: {} launches a nuke!", user.name, gift.name, self.states[si].name)
                    } else {
                        format!("{} backs {} with {}.", user.name, self.states[si].name, gift.name)
                    };
                    self.add_feed("gift", text, Some(si));
                }
            }
        }

        self.popup(Popup::Gift {
            user: user.clone(), tier, gift_name: gift.name.clone(), coins: gift.coins,
            state: Some(si), action: action.to_string(), banked: false,
        });
        json!({"ok": true, "tier": tier.as_str(), "banked": false, "tierAction": action})
    }

    fn bank_gift(&mut self, user: &User, gift: Gift) {
        let gift_name = gift.name.clone();
        let tier = gift.tier;
        let coins = gift.coins;
        let p = self.pending_entry(user);
        if p.gifts.len() >= MAX_PENDING_GIFTS { p.gifts.remove(0); }
        p.gifts.push(gift);
        self.popup(Popup::Gift {
            user: user.clone(), tier, gift_name: gift_name.clone(), coins,
            state: None, action: "saved".to_string(), banked: true,
        });
        let text = format!("{}'s {} is saved until they join a state.", user.name, gift_name);
        self.add_feed("gift", text, None);
    }

    pub fn grant_shield(&mut self, si: usize, now: i64) -> i64 {
        let until = now + (self.cfg.gifts.medium.shield_seconds.max(1.0) * 1000.0) as i64;
        if until > self.states[si].shield_until { self.states[si].shield_until = until; }
        let real_until = self.states[si].shield_until;
        self.emit(GameEvent::Shield { state: si, until: real_until });
        real_until
    }

    /// Bring an eliminated (or landless) state back on its home soil.
    pub fn revive_state(&mut self, si: usize, now: i64, count: usize, bonus_troops: f64, silent: bool) -> usize {
        let mut candidates: Vec<usize> = self.map.home_cells[si].iter().copied().filter(|&c| self.owner[c] != si as i32).collect();
        if candidates.is_empty() { return 0; }
        candidates.sort_by(|&a, &b| self.dist2_to_state(a, si).partial_cmp(&self.dist2_to_state(b, si)).unwrap_or(std::cmp::Ordering::Equal));
        let take: Vec<usize> = candidates.into_iter().take(count.max(1)).collect();
        let was_alive = self.states[si].alive;
        for c in &take {
            let old = self.owner[*c];
            if old == si as i32 { continue; }
            self.owner[*c] = si as i32;
            self.states[si].land += 1;
            if old >= 0 {
                let oi = old as usize;
                self.states[oi].land = (self.states[oi].land - 1).max(0);
                if self.states[oi].land <= 0 { self.eliminate(oi, now, si as i32); }
            }
        }
        self.states[si].joined = true;
        self.states[si].alive = true;
        self.states[si].shield_until = 0;
        let bonus = bonus_troops.max(0.0);
        self.states[si].troops = if was_alive { self.states[si].troops + bonus } else { bonus };
        self.flush_pending_for_state(si, now);
        let p = self.map.states[si].c;
        self.emit(GameEvent::Revive { state: si, cells: take.len(), x: p[0], y: p[1] });
        if !silent {
            let text = format!("{} is back in the fight!", self.states[si].name);
            self.add_feed("revive", text, Some(si));
        }
        take.len()
    }

    // ---- battle --------------------------------------------------------------------------
    fn step_battle(&mut self, now: i64, dt: f64) {
        self.process_strikes(now);
        let ids: Vec<u64> = self.fronts.iter().map(|f| f.id).collect();
        for id in ids {
            if self.fronts.iter().any(|f| f.id == id) {
                self.step_front(id, now, dt);
            }
        }
        if (now - self.last_front_spawn_at) as f64 >= self.cfg.battle.spawn_interval_ms {
            self.last_front_spawn_at = now;
            if self.fronts.len() < self.cfg.battle.max_fronts {
                self.spawn_front(now);
            }
        }
    }

    fn process_strikes(&mut self, now: i64) {
        let ids: Vec<u64> = self.strikes.iter().filter(|s| now >= s.impact_at).map(|s| s.id).collect();
        for id in ids {
            if let Some(pos) = self.strikes.iter().position(|s| s.id == id) {
                let s = self.strikes.remove(pos);
                self.impact_strike(s, now);
            }
        }
    }

    fn front_idx(&self, id: u64) -> Option<usize> {
        self.fronts.iter().position(|f| f.id == id)
    }

    fn step_front(&mut self, id: u64, now: i64, dt: f64) {
        let cfg_b = self.cfg.battle.clone();
        let gift_med = self.cfg.gifts.medium.clone();
        let Some(fi) = self.front_idx(id) else { return; };
        let attacker = self.fronts[fi].attacker;
        let mut cell = self.fronts[fi].target_cell;
        let expires_at = self.fronts[fi].expires_at;
        let kind = self.fronts[fi].kind;
        let a_alive = self.states[attacker].alive;
        let a_land = self.states[attacker].land;
        let a_troops = self.states[attacker].troops;
        if !a_alive || a_land <= 0 || a_troops < cfg_b.min_attacker_troops || now >= expires_at {
            self.retire_front(id);
            return;
        }

        let mut tc_owner = self.owner[cell];
        if tc_owner == attacker as i32 {
            if !self.advance_front(id, cell) { return; }
            let Some(fi2) = self.front_idx(id) else { return; };
            cell = self.fronts[fi2].target_cell;
            tc_owner = self.owner[cell];
        }
        let Some(fi) = self.front_idx(id) else { return; };
        if self.fronts[fi].defender_owner != tc_owner {
            self.fronts[fi].defender_owner = tc_owner;
            self.fronts[fi].target_state = self.map.counties[cell].s;
            self.fronts[fi].progress = 0.0;
        }
        let neutral = tc_owner < 0;
        if !neutral {
            let di = tc_owner as usize;
            if !self.states[di].alive || self.states[di].land <= 0 {
                let origin = self.fronts[fi].origin_cell;
                self.advance_front(id, origin);
                return;
            }
        }

        let mut def_power = if neutral { cfg_b.neutral_defense } else { self.states[tc_owner as usize].troops };
        let shield = !neutral && self.states[tc_owner as usize].shield_until > now;
        if shield { def_power *= gift_med.shield_defense_boost; }
        def_power = def_power.max(1.0);

        let troops_a = self.states[attacker].troops;
        let ratio = troops_a / def_power;
        let win_prob = (ratio * ratio) / (1.0 + ratio * ratio);
        let shield_slow = if shield { gift_med.shield_slow } else { 1.0 };
        let speed_mul = if kind == FrontKind::Jet { cfg_b.jet_front_speed_multiplier } else { 1.0 };
        let Some(fi) = self.front_idx(id) else { return; };
        self.fronts[fi].progress += cfg_b.capture_speed * win_prob * win_prob * shield_slow * speed_mul * dt;

        let loss = cfg_b.loss_factor;
        let new_a = (troops_a - loss * def_power * dt).max(0.0);
        self.states[attacker].troops = new_a;
        if !neutral {
            let di = tc_owner as usize;
            let new_d = (self.states[di].troops - loss * new_a * dt).max(0.0);
            self.states[di].troops = new_d;
        }

        let Some(fi) = self.front_idx(id) else { return; };
        if self.fronts[fi].progress < 1.0 { return; }
        self.fronts[fi].progress = 0.0;
        self.capture_cell(cell, attacker, now, "front", kind.as_str());
        if self.front_idx(id).is_none() { return; }
        if kind == FrontKind::Jet {
            if let Some(fi) = self.front_idx(id) {
                self.fronts[fi].captures_left -= 1;
                if self.fronts[fi].captures_left <= 0 { self.retire_front(id); return; }
            }
        }
        self.advance_front(id, cell);
    }

    pub fn capture_cell(&mut self, cell: usize, attacker: usize, now: i64, source: &str, kind: &str) -> bool {
        let old = self.owner[cell];
        if old == attacker as i32 { return false; }
        self.owner[cell] = attacker as i32;
        self.states[attacker].land += 1;
        if old >= 0 {
            let oi = old as usize;
            self.states[oi].land = (self.states[oi].land - 1).max(0);
            if self.states[oi].land <= 0 { self.eliminate(oi, now, attacker as i32); }
        }
        let c = self.map.counties[cell].c;
        self.emit(GameEvent::Capture { cell, x: c[0], y: c[1], by: attacker, from: old, source: source.to_string(), kind: kind.to_string() });
        true
    }

    /// Pick the next county a front pushes into after taking from_cell.
    fn advance_front(&mut self, id: u64, from_cell: usize) -> bool {
        let Some(fi) = self.front_idx(id) else { return false; };
        let attacker = self.fronts[fi].attacker;
        let def_owner = self.fronts[fi].defender_owner;
        let target_home = self.fronts[fi].target_state;
        let prev_target = self.fronts[fi].target_cell;
        let was_air = self.fronts[fi].air;

        #[derive(Clone, Copy)]
        struct Cand { cell: usize, from: usize, air: bool }
        let mut candidates: Vec<Cand> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        for &nb in &self.map.counties[from_cell].n {
            if self.owner[nb] != attacker as i32 {
                candidates.push(Cand { cell: nb, from: from_cell, air: false });
                seen.insert(nb);
            }
        }

        let partner = self.air_partner.get(attacker).copied().flatten();
        if let Some(partner) = partner {
            if candidates.is_empty() || was_air {
                if self.owner[from_cell] == attacker as i32 {
                    let p = self.map.counties[from_cell].c;
                    let mut from = from_cell;
                    let mut best_d = f32::INFINITY;
                    for c in 0..self.owner.len() {
                        if self.owner[c] != attacker as i32 { continue; }
                        let q = self.map.counties[c].c;
                        let d = (q[0] - p[0]) * (q[0] - p[0]) + (q[1] - p[1]) * (q[1] - p[1]);
                        if d < best_d { best_d = d; from = c; }
                    }
                    for c in 0..self.owner.len() {
                        if self.owner[c] == attacker as i32 || seen.contains(&c) { continue; }
                        if self.map.counties[c].s != partner && self.owner[c] != partner as i32 { continue; }
                        candidates.push(Cand { cell: c, from, air: true });
                        seen.insert(c);
                    }
                }
            }
        }
        if candidates.is_empty() { self.retire_front(id); return false; }

        let mut pool: Vec<Cand> = if def_owner >= 0 {
            candidates.iter().copied().filter(|x| self.owner[x.cell] == def_owner).collect()
        } else {
            candidates.iter().copied().filter(|x| self.owner[x.cell] == -1 && self.map.counties[x.cell].s == target_home).collect()
        };
        if pool.is_empty() { pool = candidates.iter().copied().filter(|x| self.owner[x.cell] == -1).collect(); }
        if pool.is_empty() { pool = candidates; }
        let prev = self.map.counties[prev_target].c;
        pool.sort_by(|a, b| {
            let pa = self.map.counties[a.cell].c;
            let pb = self.map.counties[b.cell].c;
            let da = (pa[0] - prev[0]) * (pa[0] - prev[0]) + (pa[1] - prev[1]) * (pa[1] - prev[1]);
            let db = (pb[0] - prev[0]) * (pb[0] - prev[0]) + (pb[1] - prev[1]) * (pb[1] - prev[1]);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        let pick = pool[0];
        if let Some(fi) = self.front_idx(id) {
            self.fronts[fi].target_cell = pick.cell;
            self.fronts[fi].origin_cell = pick.from;
            if pick.air { self.fronts[fi].air = true; }
            self.fronts[fi].defender_owner = self.owner[pick.cell];
            self.fronts[fi].target_state = self.map.counties[pick.cell].s;
            self.fronts[fi].progress = 0.0;
        }
        true
    }

    fn retire_front(&mut self, id: u64) {
        self.fronts.retain(|f| f.id != id);
        if self.featured_id == Some(id) { self.featured_id = None; self.featured_until = 0; }
    }

    fn spawn_front(&mut self, now: i64) -> Option<u64> {
        let cfg = self.cfg.battle.clone();
        if self.fronts.len() >= cfg.max_fronts { return None; }
        let mut exclude: HashSet<usize> = HashSet::new();
        let mut attacker_counts: HashMap<usize, usize> = HashMap::new();
        let mut defender_counts: HashMap<(i32, usize), usize> = HashMap::new();
        for f in &self.fronts {
            exclude.insert(f.target_cell);
            *attacker_counts.entry(f.attacker).or_insert(0) += 1;
            let key = if f.defender_owner >= 0 { (f.defender_owner, 0) } else { (-1, f.target_state) };
            *defender_counts.entry(key).or_insert(0) += 1;
        }

        let mut pool: Vec<usize> = self.states.iter()
            .filter(|s| s.joined && s.alive && s.land > 0 && s.troops >= cfg.min_attacker_troops
                && *attacker_counts.get(&s.i).unwrap_or(&0) < cfg.max_fronts_per_attacker)
            .map(|s| s.i).collect();
        if pool.is_empty() { return None; }

        let mut chosen: Option<usize> = None;
        let mut chosen_groups: Vec<Group> = Vec::new();
        for _ in 0..6 {
            if pool.is_empty() { break; }
            let total: f64 = pool.iter().map(|&i| self.states[i].troops.max(1.0).powf(cfg.attacker_weight_power)).sum();
            let mut roll = self.rng.next_f64() * total;
            let mut pick = pool[0];
            for &i in &pool {
                roll -= self.states[i].troops.max(1.0).powf(cfg.attacker_weight_power);
                if roll <= 0.0 { pick = i; break; }
            }
            let groups = self.front_options_for(pick, &exclude, &defender_counts);
            if !groups.is_empty() {
                chosen = Some(pick);
                chosen_groups = groups;
                break;
            }
            pool.retain(|&x| x != pick);
        }
        let chosen = chosen?;
        let total_w: f64 = chosen_groups.iter().map(|g| g.weight).sum();
        let mut roll = self.rng.next_f64() * total_w;
        let mut group = chosen_groups[0].clone();
        for g in &chosen_groups {
            roll -= g.weight;
            if roll <= 0.0 { group = g.clone(); break; }
        }
        let opt = group.options[self.rng.range_usize(group.options.len())].clone();
        let kind = if self.rng.next_f64() < cfg.jet_front_chance { FrontKind::Jet } else { FrontKind::Ground };
        let id = self.next_front_id;
        self.next_front_id += 1;
        let expires_at = now + (cfg.front_max_seconds.max(2.0) * 1000.0 * if kind == FrontKind::Jet { 0.8 } else { 1.0 }) as i64;
        self.fronts.push(Front {
            id, attacker: chosen, defender_owner: opt.owner, target_state: opt.home,
            target_cell: opt.cell, origin_cell: opt.from, progress: 0.0, kind, air: opt.air,
            captures_left: if kind == FrontKind::Jet { cfg.jet_front_cells.max(1) } else { i32::MAX / 4 },
            started_at: now, expires_at,
        });
        Some(id)
    }

    fn front_options_for(&self, attacker: usize, exclude: &HashSet<usize>, defender_counts: &HashMap<(i32, usize), usize>) -> Vec<Group> {
        let cfg = &self.cfg.battle;
        let mut by_cell: BTreeMap<usize, FrontOpt> = BTreeMap::new();

        for c in 0..self.owner.len() {
            if self.owner[c] != attacker as i32 { continue; }
            for &nb in &self.map.counties[c].n {
                let o = self.owner[nb];
                if o == attacker as i32 || exclude.contains(&nb) || by_cell.contains_key(&nb) { continue; }
                by_cell.insert(nb, FrontOpt { cell: nb, from: c, owner: o, home: self.map.counties[nb].s, air: false });
            }
        }

        if let Some(partner) = self.air_partner.get(attacker).copied().flatten() {
            let owned_cell = (0..self.owner.len()).find(|&c| self.owner[c] == attacker as i32);
            if let Some(owned_cell) = owned_cell {
                for c in 0..self.owner.len() {
                    let o = self.owner[c];
                    if o == attacker as i32 || exclude.contains(&c) || by_cell.contains_key(&c) { continue; }
                    if self.map.counties[c].s != partner && o != partner as i32 { continue; }
                    let q = self.map.counties[c].c;
                    let mut from = owned_cell;
                    let mut best_d = f32::INFINITY;
                    for a in 0..self.owner.len() {
                        if self.owner[a] != attacker as i32 { continue; }
                        let p = self.map.counties[a].c;
                        let d = (p[0] - q[0]) * (p[0] - q[0]) + (p[1] - q[1]) * (p[1] - q[1]);
                        if d < best_d { best_d = d; from = a; }
                    }
                    by_cell.insert(c, FrontOpt { cell: c, from, owner: o, home: self.map.counties[c].s, air: true });
                }
            }
        }

        let mut groups: BTreeMap<(i32, usize), Group> = BTreeMap::new();
        for opt in by_cell.values() {
            let key = if opt.owner >= 0 { (opt.owner, 0) } else { (-1, opt.home) };
            if *defender_counts.get(&key).unwrap_or(&0) >= cfg.max_fronts_per_defender { continue; }
            let g = groups.entry(key).or_insert_with(|| Group { key, options: Vec::new(), weight: 0.0 });
            g.options.push(opt.clone());
        }
        groups.into_values().map(|mut g| {
            let air_only = g.options.iter().all(|o| o.air);
            let base = if g.key.0 >= 0 { cfg.enemy_target_weight } else { cfg.neutral_target_weight };
            g.weight = (g.options.len() as f64).sqrt() * base * if air_only { 0.45 } else { 1.0 };
            g
        }).collect()
    }

    fn eliminate(&mut self, si: usize, now: i64, by: i32) {
        if !self.states[si].alive { return; }
        self.states[si].alive = false;
        self.states[si].troops = 0.0;
        self.states[si].land = 0;
        self.states[si].shield_until = 0;
        let ids: Vec<u64> = self.fronts.iter().filter(|f| f.attacker == si || f.defender_owner == si as i32).map(|f| f.id).collect();
        for id in ids { self.retire_front(id); }
        self.strikes.retain(|s| s.from != si);
        let text = format!("{} was eliminated.", self.states[si].name);
        self.add_feed("eliminate", text, Some(si));
        self.emit(GameEvent::Eliminated { state: si, by });
        let _ = now;
    }

    // ---- strikes -----------------------------------------------------------------------
    pub fn center_cell_for_faction(&self, si: usize) -> Option<usize> {
        let mut sx = 0.0f64; let mut sy = 0.0f64; let mut n = 0usize;
        for c in 0..self.owner.len() {
            if self.owner[c] == si as i32 {
                let p = self.map.counties[c].c;
                sx += p[0] as f64; sy += p[1] as f64; n += 1;
            }
        }
        if n == 0 { return None; }
        sx /= n as f64; sy /= n as f64;
        let mut best = None; let mut best_d = f64::INFINITY;
        for c in 0..self.owner.len() {
            if self.owner[c] != si as i32 { continue; }
            let p = self.map.counties[c].c;
            let d = (p[0] as f64 - sx).powi(2) + (p[1] as f64 - sy).powi(2);
            if d < best_d { best_d = d; best = Some(c); }
        }
        best
    }

    fn center_cell_for_neutral(&self, si: usize) -> Option<usize> {
        let p = self.map.states[si].c;
        let mut best = None; let mut best_d = f32::INFINITY;
        for &c in &self.map.home_cells[si] {
            if self.owner[c] != -1 { continue; }
            let q = self.map.counties[c].c;
            let d = (q[0] - p[0]) * (q[0] - p[0]) + (q[1] - p[1]) * (q[1] - p[1]);
            if d < best_d { best_d = d; best = Some(c); }
        }
        best
    }

    fn pick_strike_target(&mut self, from: usize, kind: StrikeKind) -> Option<Target> {
        let mut enemies: Vec<usize> = self.states.iter()
            .filter(|s| s.i != from && s.joined && s.alive && s.land > 0)
            .map(|s| s.i).collect();
        enemies.sort_by(|&a, &b| {
            let sa = &self.states[a];
            let sb = &self.states[b];
            sb.land.cmp(&sa.land).then_with(|| sb.troops.partial_cmp(&sa.troops).unwrap_or(std::cmp::Ordering::Equal))
        });
        if !enemies.is_empty() {
            let top_k: Vec<usize> = if kind == StrikeKind::Nuke { vec![enemies[0]] } else { enemies.into_iter().take(3).collect() };
            let weights: Vec<f64> = top_k.iter().map(|&i| self.states[i].land.max(1) as f64).collect();
            let total: f64 = weights.iter().sum();
            let mut roll = self.rng.next_f64() * total;
            let mut target = top_k[0];
            for (k, &si) in top_k.iter().enumerate() {
                roll -= weights[k];
                if roll <= 0.0 { target = si; break; }
            }
            if let Some(cell) = self.center_cell_for_faction(target) {
                return Some(Target { cell, owner: target as i32, state: target });
            }
        }
        let mut best_state = None; let mut best_count = 0usize;
        for s in 0..self.states.len() {
            if s == from { continue; }
            let count = self.map.home_cells[s].iter().filter(|&&c| self.owner[c] == -1).count();
            if count > best_count { best_count = count; best_state = Some(s); }
        }
        let best_state = best_state?;
        let cell = self.center_cell_for_neutral(best_state)?;
        Some(Target { cell, owner: -1, state: best_state })
    }

    fn launch_from_state(&mut self, from: usize, kind: &str, now: i64, silent_feed: bool) -> Option<u64> {
        let sk = match kind { "nuke" => StrikeKind::Nuke, "jet" => StrikeKind::Jet, _ => return None };
        if !self.states[from].alive { return None; }
        let target = self.pick_strike_target(from, sk)?;
        let flight = match sk { StrikeKind::Jet => self.cfg.strikes.jet.flight_seconds, StrikeKind::Nuke => self.cfg.strikes.nuke.flight_seconds };
        let id = self.next_strike_id;
        self.next_strike_id += 1;
        let impact_at = now + (flight.max(0.2) * 1000.0) as i64;
        let s = Strike { id, kind: sk, from, target_cell: target.cell, target_owner: target.owner, target_state: target.state, launch_at: now, impact_at, silent_feed };
        self.strikes.push(s);
        self.emit(GameEvent::Strike {
            id, kind: sk.as_str().to_string(), from, target_cell: target.cell, target_owner: target.owner,
            target_state: target.state, launch_at: now, impact_at, reason: if silent_feed { "gift" } else { "milestone" }.to_string(),
        });
        if !silent_feed {
            let tn = if target.owner >= 0 {
                self.states[target.owner as usize].name.clone()
            } else {
                format!("{} (neutral)", self.map.states[target.state].name)
            };
            let text = format!("{} launches a {} at {}.", self.states[from].name, if sk == StrikeKind::Nuke { "nuke" } else { "jet strike" }, tn);
            self.add_feed("strike", text, Some(from));
        }
        Some(id)
    }

    fn impact_strike(&mut self, s: Strike, now: i64) {
        let spec: StrikeCfg = match s.kind { StrikeKind::Jet => self.cfg.strikes.jet.clone(), StrikeKind::Nuke => self.cfg.strikes.nuke.clone() };
        let from_alive = self.states[s.from].alive && self.states[s.from].land > 0;
        let tp = self.map.counties[s.target_cell].c;
        let mut captures = 0usize;
        if from_alive {
            let mut candidates: Vec<usize> = Vec::new();
            if s.target_owner >= 0 {
                let di = s.target_owner as usize;
                if self.states[di].alive {
                    let dmg = spec.damage.max(0.0) + spec.damage_fraction.max(0.0) * self.states[di].troops;
                    self.states[di].troops = (self.states[di].troops - dmg).max(0.0);
                }
                for c in 0..self.owner.len() {
                    if self.owner[c] == s.target_owner { candidates.push(c); }
                }
            } else {
                for &c in &self.map.home_cells[s.target_state] {
                    if self.owner[c] == -1 { candidates.push(c); }
                }
            }
            let radius = spec.radius.max(1.0) as f32;
            let mut with_d: Vec<(usize, f32)> = candidates.into_iter().map(|c| {
                let p = self.map.counties[c].c;
                (c, ((p[0] - tp[0]).powi(2) + (p[1] - tp[1]).powi(2)).sqrt())
            }).filter(|(_, d)| *d <= radius).collect();
            with_d.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            with_d.truncate(spec.captures);
            for (c, _) in with_d {
                if self.capture_cell(c, s.from, now, "strike", s.kind.as_str()) { captures += 1; }
            }
        }
        self.emit(GameEvent::Impact {
            id: s.id, kind: s.kind.as_str().to_string(), from: s.from, target_owner: s.target_owner,
            target_state: s.target_state, target_cell: s.target_cell, x: tp[0], y: tp[1],
            captures, radius: spec.radius as f32,
        });
        if s.kind == StrikeKind::Nuke && !s.silent_feed {
            let tn = if s.target_owner >= 0 {
                self.states.get(s.target_owner as usize).map(|x| x.name.clone()).unwrap_or_else(|| "enemy land".to_string())
            } else {
                format!("{} (neutral)", self.map.states[s.target_state].name)
            };
            let text = format!("{}'s nuke lands on {}.", self.states[s.from].name, tn);
            self.add_feed("strike", text, Some(s.from));
        }
    }

    // ---- camera focus --------------------------------------------------------------------
    fn front_score(&self, f: &Front) -> f64 {
        let enemy = f.defender_owner >= 0;
        let a = self.states[f.attacker].troops;
        let d = if enemy { self.states[f.defender_owner as usize].troops } else { self.cfg.battle.neutral_defense };
        (if enemy { 1.65 } else { 1.0 }) * (a.min(d) * 1.1 + (a + d) * 0.25 + f.progress * 60.0)
    }

    fn update_featured(&mut self, now: i64) {
        let current_exists = self.featured_id.map(|id| self.fronts.iter().any(|f| f.id == id)).unwrap_or(false);
        if current_exists && now < self.featured_until { return; }
        let mut best: Option<u64> = None;
        let mut best_score = f64::NEG_INFINITY;
        for f in &self.fronts {
            let mut score = self.front_score(f);
            if Some(f.id) == self.featured_id { score *= 0.55; }
            if score > best_score { best_score = score; best = Some(f.id); }
        }
        match best {
            Some(id) => {
                self.featured_id = Some(id);
                self.featured_until = now + (self.cfg.battle.camera_hold_seconds.max(2.0) * 1000.0) as i64;
            }
            None => { self.featured_id = None; self.featured_until = 0; }
        }
    }

    // ---- snapshot -------------------------------------------------------------------------
    pub fn owner_runs(&self) -> Vec<i32> {
        let mut out = Vec::new();
        if self.owner.is_empty() { return out; }
        let mut cur = self.owner[0];
        let mut count = 0i32;
        for &v in &self.owner {
            if v == cur { count += 1; } else { out.push(cur); out.push(count); cur = v; count = 1; }
        }
        out.push(cur);
        out.push(count);
        out
    }

    fn featured_snap(&self, now: i64) -> Option<FeaturedSnap> {
        let f = self.featured_id.and_then(|id| self.fronts.iter().find(|f| f.id == id))?;
        let neutral = f.defender_owner < 0;
        let (troops_d, shield) = if neutral {
            (self.cfg.battle.neutral_defense.round() as i64, false)
        } else {
            let d = &self.states[f.defender_owner as usize];
            (d.troops.round() as i64, d.shield_until > now)
        };
        Some(FeaturedSnap {
            id: f.id, attacker: f.attacker, defender: f.defender_owner, target_state: f.target_state,
            target_cell: f.target_cell, origin_cell: f.origin_cell, kind: f.kind.as_str().to_string(),
            progress: (f.progress * 1000.0).round() as f32 / 1000.0, neutral,
            troops_a: self.states[f.attacker].troops.round() as i64, troops_d, shield,
        })
    }

    pub fn snapshot(&mut self, now: i64) -> Snapshot {
        let attacks: Vec<AttackSnap> = self.fronts.iter().map(|f| AttackSnap {
            id: f.id, a: f.attacker, d: f.defender_owner, ds: f.target_state, c: f.target_cell,
            o: f.origin_cell, k: f.kind.as_str().to_string(),
            p: (f.progress * 1000.0).round() as f32 / 1000.0, air: if f.air { 1 } else { 0 },
        }).collect();
        let featured = self.featured_snap(now);
        let strikes: Vec<StrikeSnap> = self.strikes.iter().map(|s| StrikeSnap {
            id: s.id, kind: s.kind.as_str().to_string(), from: s.from, target_cell: s.target_cell,
            target_owner: s.target_owner, target_state: s.target_state, launch_at: s.launch_at, impact_at: s.impact_at,
        }).collect();

        let mut wins_today: Vec<WinCount> = self.wins.iter().filter(|(_, &w)| w > 0).map(|(&state, &wins)| WinCount { state, wins }).collect();
        wins_today.sort_by(|a, b| b.wins.cmp(&a.wins).then(a.state.cmp(&b.state)));
        let wins_total: u32 = self.wins.values().sum();
        wins_today.truncate(5);

        let per_like = self.cfg.likes.troops_per_like.round().max(0.0) as u32;
        // The top-bar meter tracks the largest heart milestone (the nuke, by default).
        let (meter, every, next) = match self.cfg.likes.heart_milestones.iter().enumerate().max_by_key(|(_, m)| m.every) {
            Some((i, m)) => (self.like_meters.get(i).copied().unwrap_or(0), m.every.max(1), m.label.clone()),
            None => (0, 0, String::new()),
        };

        Snapshot {
            t: now,
            round_no: self.round_no,
            phase: self.phase,
            phase_ends_at: self.phase_ends_at,
            phase_remaining_ms: (self.phase_ends_at - now).max(0),
            total_cells: self.owner.len(),
            owners: self.owner.clone(),
            states: self.states.iter().map(|s| StateSnap {
                i: s.i, joined: s.joined, alive: s.alive, troops: s.troops.round() as i64,
                land: s.land, joins: s.joins, shield_ms: (s.shield_until - now).max(0), viewers: s.viewers.len(),
            }).collect(),
            attacks,
            featured,
            strikes,
            likes: LikesSnap { total: self.like_total, meter, every, per_like, next },
            feed: self.feed.clone(),
            wins_today,
            wins_total,
            round_result: self.round_result.clone(),
            events: std::mem::take(&mut self.events),
            popups: std::mem::take(&mut self.popups),
        }
    }

    /// A cheaper snapshot for the HTTP cache: no event/popups needed, but still drains them.
    pub fn snapshot_json(&mut self, now: i64) -> String {
        serde_json::to_string(&self.snapshot(now)).unwrap_or_else(|_| "{}".to_string())
    }
}
