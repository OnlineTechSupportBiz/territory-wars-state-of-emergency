// Copyright 2026 Online Tech Support LLC
use territory_wars::config::Config;
use territory_wars::demo::DemoFeed;
use territory_wars::engine::{Game, Phase};
use territory_wars::map::Map;
use serde_json::{json, Value};
use std::sync::Arc;

fn idx(m: &Map, abbr: &str) -> usize { m.abbr_idx(abbr).unwrap_or_else(|| panic!("missing {abbr}")) }
fn user(id: &str, name: &str) -> Value { json!({"id": id, "name": name}) }
fn chat(id: &str, name: &str, text: &str) -> Value { json!({"type": "chat", "user": user(id, name), "text": text}) }

fn invariants(g: &Game, label: &str) {
    let mut counts = vec![0i32; g.states.len()];
    for &o in &g.owner {
        if o >= 0 { counts[o as usize] += 1; }
    }
    for st in &g.states {
        assert_eq!(st.land, counts[st.i], "{label}: state {} land mismatch", st.i);
        if st.alive { assert!(st.land > 0, "{label}: alive state {} has no land", st.i); }
        else { assert_eq!(st.land, 0, "{label}: dead state {} still owns land", st.i); }
    }
    for f in &g.fronts {
        assert!(g.states[f.attacker].alive, "{label}: front {f:?} by dead state");
        assert_ne!(g.owner[f.target_cell], f.attacker as i32, "{label}: front target already owned");
    }
}

#[test]
fn state_parsing() {
    let m = Map::load().unwrap();
    assert_eq!(m.parse_state("texas"), Some(idx(&m, "TX")));
    assert_eq!(m.parse_state("I'm from New York!"), Some(idx(&m, "NY")));
    assert_eq!(m.parse_state("go TX"), Some(idx(&m, "TX")));
    assert_eq!(m.parse_state("tx"), Some(idx(&m, "TX")));
    assert_eq!(m.parse_state("ok"), Some(idx(&m, "OK")));
    assert_eq!(m.parse_state("in"), Some(idx(&m, "IN")));
    assert_eq!(m.parse_state("I am in love"), None);
    assert_eq!(m.parse_state("West Virginia"), Some(idx(&m, "WV")));
    assert_eq!(m.parse_state("washington dc"), Some(idx(&m, "DC")));
    assert_eq!(m.parse_state("D.C."), Some(idx(&m, "DC")));
    assert_eq!(m.parse_state("Washington"), Some(idx(&m, "WA")));
    assert_eq!(m.parse_state("hello world"), None);
}

#[test]
fn joins_one_state_and_late_foothold() {
    let m = Arc::new(Map::load().unwrap());
    let cfg = Config::load().unwrap();
    let now = 1_800_000_000_000i64;
    let mut g = Game::new(m.clone(), cfg.clone(), now, Default::default(), Some(42));
    assert_eq!(g.phase, Phase::Mustering);
    let snap = g.snapshot(now);
    assert!(snap.states.iter().all(|s| s.land == 0 && !s.joined));

    let r = g.action(&chat("u1", "Maya", "TX"), now + 500);
    assert_eq!(r["ok"], true);
    assert_eq!(r["claimed"], true);
    assert_eq!(g.states[idx(&m, "TX")].land as usize, m.states[idx(&m, "TX")].counties);

    let r = g.action(&chat("u2", "Big Tex", "texas"), now + 600);
    assert_eq!(r["claimed"], false);
    assert!((g.states[idx(&m, "TX")].troops - (cfg.join.base_troops + cfg.join.troops_per_join)).abs() < 1e-6);

    let r = g.action(&json!({"type": "join", "user": user("u1", "Maya"), "state": "CA"}), now + 700);
    assert_eq!(r["reason"], "already-joined");

    let r = g.action(&chat("u3", "Cal", "California"), now + 800);
    assert_eq!(r["ok"], true);
    assert!(g.states[idx(&m, "CA")].alive);

    // Kansas is eaten while neutral; a late joiner still gets a foothold.
    let ks = idx(&m, "KS");
    for c in m.home_cells[ks].clone() { g.capture_cell(c, idx(&m, "TX"), now + 900, "test", "ground"); }
    assert_eq!(g.states[ks].land, 0);
    let r = g.action(&chat("u4", "Kansan", "Kansas"), now + 1000);
    assert_eq!(r["ok"], true);
    assert_eq!(g.states[ks].land, cfg.join.min_home_cells as i32);
    invariants(&g, "join test");
}

#[test]
fn battle_grows_empires_and_holds_invariants() {
    let m = Arc::new(Map::load().unwrap());
    let cfg = Config::load().unwrap();
    let now = 1_800_000_000_000i64;
    let mut g = Game::new(m.clone(), cfg.clone(), now, Default::default(), Some(42));
    for (id, name, abbr) in [("u1", "Maya", "TX"), ("u2", "Big Tex", "TX"), ("u3", "Cal", "CA"), ("u5", "Buckeye", "OH"),
        ("u6", "Nonna", "NY"), ("u7", "Peach", "GA"), ("u8", "Gator", "FL"), ("u9", "Ocean", "RI")] {
        g.action(&chat(id, name, abbr), now + 900);
    }
    let mut t = now + (cfg.mustering_seconds * 1000.0) as i64 + 50;
    g.tick(t);
    assert_eq!(g.phase, Phase::Battle);

    let tx = idx(&m, "TX");
    let tx_home = m.states[tx].counties;
    let mut saw_front = false;
    let mut saw_capture = false;
    let mut saw_enemy_front = false;
    for i in 0..1200 {
        t += 50;
        g.tick(t);
        if !g.fronts.is_empty() { saw_front = true; }
        if g.phase != Phase::Battle { break; }
        let s = g.snapshot(t);
        if s.events.iter().any(|e| matches!(e, territory_wars::engine::GameEvent::Capture { .. })) { saw_capture = true; }
        if g.fronts.iter().any(|f| f.defender_owner >= 0) { saw_enemy_front = true; }
        if i % 10 == 0 { invariants(&g, "battle"); }
    }
    assert!(saw_front && saw_capture && saw_enemy_front);
    assert!(g.states[tx].land > tx_home as i32, "Texas should grow beyond its own state line");
    invariants(&g, "after battle");

    let mut max_fronts = 0usize;
    for _ in 0..600 {
        t += 50;
        g.tick(t);
        max_fronts = max_fronts.max(g.fronts.len());
        if g.phase != Phase::Battle { break; }
    }
    assert!(max_fronts >= 4, "several fronts run at once, peak {max_fronts}");
}

#[test]
fn likes_milestones_and_gift_banking() {
    let m = Arc::new(Map::load().unwrap());
    let cfg = Config::load().unwrap();
    let now = 1_800_000_000_000i64;
    let mut g = Game::new(m.clone(), cfg.clone(), now, Default::default(), Some(7));
    for (id, name, abbr) in [("u1", "Maya", "TX"), ("u2", "Big Tex", "TX"), ("u3", "Cal", "CA"), ("u5", "Buckeye", "OH"),
        ("u6", "Nonna", "NY"), ("u7", "Peach", "GA"), ("u8", "Gator", "FL"), ("u9", "Ocean", "RI")] {
        g.action(&chat(id, name, abbr), now + 900);
    }
    let mut t = now + (cfg.mustering_seconds * 1000.0) as i64 + 50;
    g.tick(t);
    assert_eq!(g.phase, Phase::Battle);
    for _ in 0..300 { t += 50; g.tick(t); }

    // Heart legend: 1 troop per heart, every 100 hearts +100 troops, every 5,000 hearts a nuke.
    let oh = idx(&m, "OH");
    let before = g.states[oh].troops;
    g.action(&json!({"type": "like", "user": user("u5", "Buckeye"), "count": 1}), t + 1);
    assert!((g.states[oh].troops - before - cfg.likes.troops_per_like).abs() < 1e-6, "each heart adds one troop");
    assert_eq!(cfg.likes.troops_per_like, 1.0);

    let m100 = cfg.likes.heart_milestones.iter().find(|x| x.every == 100).expect("100-heart milestone");
    assert_eq!(m100.kind, "troops");
    assert_eq!(m100.amount, 100.0);
    let before2 = g.states[oh].troops;
    g.action(&json!({"type": "like", "user": user("u5", "Buckeye"), "count": 99}), t + 2);
    let gained = g.states[oh].troops - before2;
    assert!(gained >= 100.0, "the 100-heart milestone should add 100 bonus troops, gained {gained}");
    let s = g.snapshot(t + 2);
    assert!(s.popups.iter().any(|p| matches!(p, territory_wars::engine::Popup::Notice { text, .. } if text.contains("100 hearts"))), "100-heart popup");
    drop(s);

    // Likes from a viewer with no state are banked; they still count toward the global milestone.
    g.action(&json!({"type": "like", "user": user("nobody", "Lurker"), "count": 5}), t + 3);
    assert_eq!(g.pending_get("nobody").map(|(troops, _)| troops), Some(5.0 * cfg.likes.troops_per_like));
    let m_nuke = cfg.likes.heart_milestones.iter().find(|x| x.kind == "nuke").expect("nuke heart milestone");
    assert_eq!(m_nuke.every, 5000);
    g.action(&json!({"type": "like", "user": user("u5", "Buckeye"), "count": 5000 - 105}), t + 4);
    let s = g.snapshot(t + 4);
    assert_eq!(s.likes.total, 5000);
    let has_nuke = g.strikes.iter().any(|x| x.kind == territory_wars::engine::StrikeKind::Nuke);
    assert!(has_nuke, "the 5,000-heart milestone launches a nuke");
    assert!(s.popups.iter().any(|p| matches!(p, territory_wars::engine::Popup::Notice { text, .. } if text.contains("5,000 hearts"))), "5,000-heart popup");
    drop(s);

    // Medium gift by name -> shield + jet, even when the coin count is small.
    let r = g.action(&json!({"type": "gift", "user": user("u6", "Nonna"), "coins": 5, "giftName": "Paper Crane"}), t + 10);
    assert_eq!(r["tierAction"], "shieldJet");
    assert!(g.states[idx(&m, "NY")].shield_until > t + 10);
    assert!(!g.strikes.is_empty());

    // A Rose is a small gift by name even with a large coin value, and revives RI below.
    let rose = g.action(&json!({"type": "gift", "user": user("u9", "Ocean"), "coins": 999, "giftName": "Rose"}), t + 15);
    assert_eq!(rose["tier"], "small");

    // Banked large gift from an unjoined viewer, applied on join.
    g.action(&json!({"type": "gift", "user": user("late", "Late Larry"), "coins": 1, "giftName": "Galaxy"}), t + 20);
    let r = g.action(&chat("late", "Late Larry", "TX"), t + 30);
    assert_eq!(r["ok"], true);
    assert!(g.pending_get("late").map(|(_, gl)| gl == 0).unwrap_or(true));

    // A large gift from the current land leader blocks an inbound nuke.
    let leader = g.leading_state(-1).unwrap();
    let leader_uid = g.viewer_state.iter().find(|(_, &si)| si == leader).map(|(uid, _)| uid.clone()).unwrap();
    // Make sure a nuke is inbound to the leader: launch one from another large gift if needed.
    let has_inbound = |g: &Game| g.strikes.iter().any(|s| s.kind == territory_wars::engine::StrikeKind::Nuke && s.target_owner == leader as i32);
    if !has_inbound(&g) {
        let other = g.viewer_state.iter().find(|(_, &si)| si != leader).map(|(_, &si)| si).unwrap();
        let other_uid = g.viewer_state.iter().find(|(_, &si)| si == other).map(|(uid, _)| uid.clone()).unwrap();
        let _ = g.action(&json!({"type": "gift", "user": user(&other_uid, "Other"), "coins": 1, "giftName": "Galaxy"}), t + 40);
    }
    if has_inbound(&g) {
        let r = g.action(&json!({"type": "gift", "user": user(&leader_uid, "Leader"), "coins": 1, "giftName": "Galaxy"}), t + 50);
        assert_eq!(r["tierAction"], "nukeBlock", "leader large gift should block the inbound nuke");
    }

    // Between-rounds gift is banked, survives reset, applies in round two.
    let _ = g.skip_phase(t + 60); // battle -> ended (or mustering -> battle, depending on timing)
    if g.phase != Phase::Ended { let _ = g.skip_phase(t + 70); }
    assert_eq!(g.phase, Phase::Ended);
    let r = g.action(&json!({"type": "gift", "user": user("between", "Between Rounds"), "coins": 50, "giftName": "Donut"}), t + 100);
    assert_eq!(r["banked"], true);
    g.action(&chat("u1", "Maya", "TX"), t + 200); // ignored during ceasefire

    let end_at = g.phase_ends_at;
    t = end_at + 100;
    g.tick(t);
    assert_eq!(g.phase, Phase::Mustering);
    assert_eq!(g.round_no, 2);
    assert!(g.owner.iter().all(|&o| o == -1));
    assert!(g.states.iter().all(|s| s.land == 0 && !s.joined));
    assert!(g.viewer_state.is_empty());
    assert!(g.pending_get("between").map(|(_, gl)| gl == 1).unwrap_or(false), "banked gift survives reset");

    let _ = g.action(&chat("u1", "Maya", "TX"), t + 100);
    let r = g.action(&json!({"type": "join", "user": user("between", "Between Rounds"), "state": "CA"}), t + 200);
    assert_eq!(r["ok"], true);
    assert!(g.pending_get("between").is_none(), "gift saved between rounds applies on round-two join");
}

#[test]
fn elimination_and_revive() {
    let m = Arc::new(Map::load().unwrap());
    let cfg = Config::load().unwrap();
    let now = 1_800_000_000_000i64;
    let mut g = Game::new(m.clone(), cfg.clone(), now, Default::default(), Some(42));
    let r = g.action(&chat("u9", "Ocean", "RI"), now + 100);
    assert_eq!(r["ok"], true);
    let ri = idx(&m, "RI");
    let tx = idx(&m, "TX");
    for c in m.home_cells[ri].clone() { g.capture_cell(c, tx, now, "test", "ground"); }
    assert!(!g.states[ri].alive && g.states[ri].land == 0);
    let r = g.action(&json!({"type": "gift", "user": user("u9", "Ocean"), "coins": 5, "giftName": "Rose"}), now + 10);
    assert_eq!(r["tierAction"], "revive");
    assert!(g.states[ri].alive);
    assert_eq!(g.states[ri].land, cfg.gifts.small.revive_cells.min(m.home_cells[ri].len()) as i32);
    invariants(&g, "remove/revive");
}

#[test]
fn round_end_by_land_and_demo_round() {
    let m = Arc::new(Map::load().unwrap());
    let mut cfg = Config::load().unwrap();
    cfg.mustering_seconds = 1.0;
    cfg.round_seconds = 40.0;
    cfg.end_countdown_seconds = 2.0;
    cfg.demo.enabled = true;
    cfg.demo.initial_viewers = 24;
    cfg.demo.join_every_seconds = 2.0;
    cfg.demo.likes_per_second = 24.0;
    cfg.demo.small_gift_every_seconds = 5.0;
    cfg.demo.medium_gift_every_seconds = 9.0;
    cfg.demo.large_gift_every_seconds = 15.0;
    cfg.demo.pending_gift_at_battle_seconds = 4.0;
    cfg.demo.pending_join_at_battle_seconds = 7.0;
    cfg.demo.seed = 7;

    let now = 2_000_000_000_000i64;
    let mut g = Game::new(m.clone(), cfg.clone(), now, Default::default(), Some(7));
    let mut demo = DemoFeed::new(&cfg);
    let mut t = now;
    let mut seen_strikes = 0usize;
    let mut seen_gifts = 0usize;
    let mut ended_result = None;
    for _ in 0..4000 {
        t += 50;
        g.tick(t);
        demo.tick(t, &mut g);
        let s = g.snapshot(t);
        seen_strikes += s.events.iter().filter(|e| matches!(e, territory_wars::engine::GameEvent::Strike { .. })).count();
        seen_gifts += s.popups.iter().filter(|p| matches!(p, territory_wars::engine::Popup::Gift { .. })).count();
        if g.phase == Phase::Ended && ended_result.is_none() {
            invariants(&g, "demo ended");
            ended_result = g.round_result.clone();
            break;
        }
        if t % 1000 == 0 { invariants(&g, "demo"); }
    }
    let res = ended_result.expect("demo round should reach the podium");
    assert!(res.winner >= 0 && res.land > 0, "demo round has a land winner");
    assert_eq!(g.wins.get(&(res.winner as usize)).copied(), Some(1));
    assert!(!res.top.is_empty());
    assert!(seen_strikes > 0, "demo produces strikes");
    assert!(seen_gifts > 0, "demo produces gifts");

    // Finish the ceasefire and check the reset.
    let end_at = g.phase_ends_at;
    t = end_at + 100;
    g.tick(t);
    assert_eq!(g.phase, Phase::Mustering);
    assert_eq!(g.round_no, 2);
    assert!(g.owner.iter().all(|&o| o == -1));
}
