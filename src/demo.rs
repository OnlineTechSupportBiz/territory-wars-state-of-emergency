// Copyright 2026 Online Tech Support LLC
// Fake crowd for demo mode. Talks to the engine only through normalized actions, exactly
// like the TikTok bridge does: chat joins, likes and gifts.
use crate::config::Config;
use crate::engine::{Game, User};
use crate::rng::Mulberry32;
use serde_json::json;
use std::collections::HashMap;

const PAT_INDEX: usize = 22;

const ROSTER: &[(&str, &str, &str)] = &[
    ("Maya R.", "TX", "TX"), ("Big Tex", "TX", "I'm from Texas!"),
    ("Cali Cam", "CA", "California"), ("Surf Sam", "CA", "CA"),
    ("Nonna Jo", "NY", "New York"), ("Brooklyn Bex", "NY", "NY"),
    ("Buckeye Bri", "OH", "OH"), ("Lake Effect Lou", "OH", "ohio"),
    ("Peach Pete", "GA", "GA"), ("Savannah Sue", "GA", "Georgia"),
    ("Gator Gabe", "FL", "FL"), ("Miami Mia", "FL", "florida"),
    ("Windy Wendy", "IL", "Illinois"), ("Chi-Town Chuck", "IL", "IL"),
    ("Steel City Sal", "PA", "PA"), ("Philly Fran", "PA", "Pennsylvania"),
    ("Tarheel Tia", "NC", "NC"), ("Bluegrass Bo", "KY", "Kentucky"),
    ("Mitt Maverick", "MI", "Michigan"), ("Desert Dana", "AZ", "AZ"),
    ("Rainy Ray", "WA", "Washington"), ("Gift Gilda", "OR", "OR"),
    ("Pat Pending", "NV", "NV"), ("Mile High Mo", "CO", "CO"),
    ("Rocky Rhett", "TN", "Tennessee"), ("Music City Mags", "TN", "TN"),
    ("Show-Me Shay", "MO", "Missouri"), ("Badger Bev", "WI", "WI"),
    ("Hoosier Hank", "IN", "Indiana"), ("Bama Belle", "AL", "AL"),
    ("Sooner Sully", "OK", "Oklahoma"), ("Bayou Beau", "LA", "LA"),
    ("New England Ned", "MA", "Massachusetts"), ("Cornhusker Cass", "NE", "NE"),
    ("Jayhawk Jo", "KS", "Kansas"), ("Hawkeye Hal", "IA", "IA"),
    ("Natural State Nat", "AR", "Arkansas"), ("Magnolia Max", "MS", "MS"),
    ("Palmetto Pia", "SC", "SC"), ("Volunteer Vee", "TN", "TN"),
    ("Aloha Ana", "HI", "Hawaii"), ("Last Frontier Leo", "AK", "AK"),
    ("Garden Gabby", "NJ", "NJ"), ("Old Line Ollie", "MD", "MD"),
    ("Green Mountain Gus", "VT", "Vermont"), ("Granite Gina", "NH", "NH"),
    ("Ocean State Ona", "RI", "RI"), ("Constitution Connie", "CT", "CT"),
    ("Diamond Donna", "DE", "DE"), ("Empire Eddie", "NY", "NY"),
    ("Capital Kay", "DC", "DC"),
];

#[derive(Clone)]
struct Person {
    id: String,
    text: &'static str,
    user: User,
}

pub struct DemoFeed {
    cfg: crate::config::DemoCfg,
    rng: Mulberry32,
    people: Vec<Person>,
    by_id: HashMap<String, usize>,
    round_no: Option<u32>,
    initial: Vec<(i64, usize)>,
    late_pool: Vec<usize>,
    late: Vec<(i64, usize)>,
    late_idx: usize,
    battle_start_at: Option<i64>,
    next_small: i64,
    next_medium: i64,
    next_large: i64,
    pending_gift_at: i64,
    pending_join_at: i64,
    pending_gift_sent: bool,
    pending_join_done: bool,
    likes_acc: f64,
    last_tick_at: Option<i64>,
    next_chat: i64,
    end_gift_round: Option<u32>,
}

impl DemoFeed {
    pub fn new(cfg: &Config) -> Self {
        let people: Vec<Person> = ROSTER.iter().enumerate().map(|(i, (name, _state, text))| {
            let id = format!("demo-{:02}", i + 1);
            Person { id: id.clone(), text, user: User { id, name: name.to_string(), avatar: None } }
        }).collect();
        let by_id = people.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
        Self {
            cfg: cfg.demo.clone(), rng: Mulberry32::new(cfg.demo.seed),
            people, by_id, round_no: None,
            initial: Vec::new(), late_pool: Vec::new(), late: Vec::new(), late_idx: 0,
            battle_start_at: None, next_small: i64::MAX, next_medium: i64::MAX, next_large: i64::MAX,
            pending_gift_at: i64::MAX, pending_join_at: i64::MAX, pending_gift_sent: false, pending_join_done: false,
            likes_acc: 0.0, last_tick_at: None, next_chat: i64::MAX, end_gift_round: None,
        }
    }

    fn pick<'a>(&mut self, n: usize) -> usize { self.rng.range_usize(n) }

    fn user_json(p: &Person) -> serde_json::Value {
        json!({"id": p.user.id, "name": p.user.name, "avatar": serde_json::Value::Null})
    }

    fn chat_json(p: &Person) -> serde_json::Value {
        json!({"type": "chat", "user": Self::user_json(p), "text": p.text})
    }

    fn setup_round(&mut self, game: &Game, now: i64) {
        let initial = self.cfg.initial_viewers.min(self.people.len());
        // Bots wait for the battle timer, then arrive over the first few seconds like a
        // small crowd filtering in. Nothing appears during mustering before the game starts.
        let base = if game.phase == crate::engine::Phase::Mustering {
            game.phase_ends_at
        } else {
            game.battle_started_at.unwrap_or(now)
        }.max(now);
        let window = 4.0;
        let mut queue: Vec<(i64, usize)> = Vec::with_capacity(initial);
        for i in 0..initial {
            let offset = 0.25 + (i as f64 / initial.max(1) as f64) * window + self.rng.next_f64() * 0.25;
            queue.push((base + (offset * 1000.0) as i64, i));
        }
        queue.sort_by_key(|x| x.0);
        self.initial = queue;
        self.late_pool = (initial..self.people.len()).filter(|&i| i != PAT_INDEX).collect();
        self.late.clear();
        self.late_idx = 0;
        self.battle_start_at = None;
        self.next_small = i64::MAX;
        self.next_medium = i64::MAX;
        self.next_large = i64::MAX;
        self.pending_gift_at = i64::MAX;
        self.pending_join_at = i64::MAX;
        self.pending_gift_sent = false;
        self.pending_join_done = false;
        self.likes_acc = 0.0;
        self.last_tick_at = None;
        self.next_chat = i64::MAX;
        self.end_gift_round = None;
    }

    fn setup_battle(&mut self, game: &Game, now: i64) {
        let start = game.battle_started_at.unwrap_or(now);
        self.battle_start_at = Some(start);
        let every = self.cfg.join_every_seconds.max(1.0);
        let mut queue: Vec<(i64, usize)> = self.late_pool.iter().enumerate().map(|(i, &person)| {
            let at = start + (((i + 1) as f64 * every + self.rng.next_f64() * every * 0.3) * 1000.0) as i64;
            (at, person)
        }).collect();
        queue.sort_by_key(|x| x.0);
        self.late = queue;
        self.late_idx = 0;
        let add = |start: i64, v: f64| -> i64 { if v > 0.0 { start.saturating_add((v * 1000.0) as i64) } else { i64::MAX } };
        self.next_small = add(start, self.cfg.small_gift_every_seconds);
        self.next_medium = add(start, self.cfg.medium_gift_every_seconds);
        self.next_large = add(start, self.cfg.large_gift_every_seconds);
        self.pending_gift_at = add(start, self.cfg.pending_gift_at_battle_seconds.max(0.0));
        self.pending_join_at = add(start, self.cfg.pending_join_at_battle_seconds.max(0.0));
        self.next_chat = add(start, self.cfg.chat_every_seconds.max(0.0));
    }

    pub fn tick(&mut self, now: i64, game: &mut Game) {
        if self.round_no != Some(game.round_no) {
            self.round_no = Some(game.round_no);
            self.setup_round(game, now);
        }

        let mut i = 0;
        while i < self.initial.len() && now >= self.initial[i].0 {
            let p = self.people[self.initial[i].1].clone();
            game.action(&Self::chat_json(&p), now);
            i += 1;
        }
        if i > 0 { self.initial.drain(..i); }

        if game.phase == crate::engine::Phase::Battle {
            if self.battle_start_at.is_none() { self.setup_battle(game, now); }
            if self.battle_start_at.is_none() { return; }

            while self.late_idx < self.late.len() && now >= self.late[self.late_idx].0 {
                let p = self.people[self.late[self.late_idx].1].clone();
                game.action(&Self::chat_json(&p), now);
                self.late_idx += 1;
            }

            let pat = self.people[PAT_INDEX].clone();
            if !self.pending_gift_sent && now >= self.pending_gift_at {
                self.pending_gift_sent = true;
                let coins = game.cfg.gifts.large.min_coins;
                game.action(&json!({"type": "gift", "user": Self::user_json(&pat), "coins": coins, "giftName": "Galaxy"}), now);
            }
            if !self.pending_join_done && now >= self.pending_join_at {
                self.pending_join_done = true;
                game.action(&Self::chat_json(&pat), now);
            }

            // Likes arrive in small batches, mostly from viewers who already picked a state.
            let dt = ((now - self.last_tick_at.unwrap_or(now)) as f64 / 1000.0).clamp(0.0, 0.5);
            self.last_tick_at = Some(now);
            self.likes_acc += self.cfg.likes_per_second.max(0.0) * dt;
            if self.likes_acc >= 1.0 {
                let n = self.likes_acc.floor() as usize;
                self.likes_acc -= n as f64;
                let joined: Vec<usize> = game.viewer_state.keys().filter_map(|id| self.by_id.get(id).copied()).collect();
                for _ in 0..n {
                    let idx = if !joined.is_empty() && self.rng.next_f64() < 0.8 {
                        joined[self.pick(joined.len())]
                    } else {
                        self.pick(self.people.len())
                    };
                    let p = self.people[idx].clone();
                    game.action(&json!({"type": "like", "user": Self::user_json(&p), "count": 1}), now);
                }
            }

            if self.cfg.chat_every_seconds > 0.0 && now >= self.next_chat {
                self.next_chat = self.next_chat.saturating_add((self.cfg.chat_every_seconds.max(1.0) * 1000.0) as i64);
                let alive: Vec<usize> = game.viewer_state.iter()
                    .filter_map(|(uid, &si)| self.by_id.get(uid).copied().filter(|_| game.states[si].alive))
                    .collect();
                if !alive.is_empty() {
                    let k = self.pick(alive.len());
                    let p = self.people[alive[k]].clone();
                    game.action(&Self::chat_json(&p), now);
                }
            }

            if now >= self.next_small {
                self.next_small = self.next_small.saturating_add((self.cfg.small_gift_every_seconds.max(1.0) * 1000.0) as i64);
                self.send_gift(game, now, crate::engine::GiftTier::Small);
            }
            if now >= self.next_medium {
                self.next_medium = self.next_medium.saturating_add((self.cfg.medium_gift_every_seconds.max(1.0) * 1000.0) as i64);
                self.send_gift(game, now, crate::engine::GiftTier::Medium);
            }
            if now >= self.next_large {
                self.next_large = self.next_large.saturating_add((self.cfg.large_gift_every_seconds.max(1.0) * 1000.0) as i64);
                self.send_gift(game, now, crate::engine::GiftTier::Large);
            }
            return;
        }

        if game.phase == crate::engine::Phase::Ended && self.end_gift_round != Some(game.round_no) {
            self.end_gift_round = Some(game.round_no);
            let unjoined: Vec<usize> = (0..self.people.len()).filter(|&i| !game.viewer_state.contains_key(&self.people[i].id)).collect();
            if !unjoined.is_empty() {
                let idx = unjoined[self.pick(unjoined.len())];
                let p = self.people[idx].clone();
                let g = &game.cfg.gifts;
                let coins = (((g.medium.min_coins + g.medium.max_coins) / 2.0).floor()).clamp(g.medium.min_coins, g.medium.max_coins);
                game.action(&json!({"type": "gift", "user": Self::user_json(&p), "coins": coins, "giftName": "Paper Crane"}), now);
            }
        }
    }

    fn send_gift(&mut self, game: &mut Game, now: i64, tier: crate::engine::GiftTier) {
        use crate::engine::GiftTier;
        let g = game.cfg.gifts.clone();
        let joined_alive: Vec<usize> = game.viewer_state.iter()
            .filter_map(|(uid, &si)| self.by_id.get(uid).copied().filter(|_| game.states[si].alive))
            .collect();
        let small_coins = 5.0f64.min(g.small.max_coins).max(1.0);
        let medium_coins = (((g.medium.min_coins + g.medium.max_coins) / 2.0).floor()).clamp(g.medium.min_coins, g.medium.max_coins);

        if tier == GiftTier::Small {
            let fallen: Vec<usize> = game.viewer_state.iter()
                .filter_map(|(uid, &si)| self.by_id.get(uid).copied().filter(|_| !game.states[si].alive))
                .collect();
            let pool = if fallen.is_empty() { joined_alive } else { fallen };
            if pool.is_empty() { return; }
            let k = self.pick(pool.len());
            let p = self.people[pool[k]].clone();
            game.action(&json!({"type": "gift", "user": Self::user_json(&p), "coins": small_coins, "giftName": "Rose"}), now);
            return;
        }

        let mut candidates = joined_alive;
        if tier == GiftTier::Large {
            let inbound: std::collections::HashSet<i32> = game.strikes.iter()
                .filter(|s| s.kind == crate::engine::StrikeKind::Nuke && s.target_owner >= 0)
                .map(|s| s.target_owner).collect();
            let targets: Vec<usize> = candidates.iter().copied()
                .filter(|idx| game.viewer_state.get(&self.people[*idx].id).map(|si| inbound.contains(&(*si as i32))).unwrap_or(false))
                .collect();
            if !targets.is_empty() && self.rng.next_f64() < 0.8 { candidates = targets; }
        }
        if candidates.is_empty() { return; }
        let k = self.pick(candidates.len());
        let p = self.people[candidates[k]].clone();
        if tier == GiftTier::Medium {
            game.action(&json!({"type": "gift", "user": Self::user_json(&p), "coins": medium_coins, "giftName": "Paper Crane"}), now);
        } else {
            game.action(&json!({"type": "gift", "user": Self::user_json(&p), "coins": g.large.min_coins, "giftName": "Galaxy"}), now);
        }
    }
}
