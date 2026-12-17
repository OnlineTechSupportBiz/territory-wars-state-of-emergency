// Copyright 2026 Online Tech Support LLC
// Map data: parses the same map.json / colors.json as the web build, exposes state lookup,
// builds GPU triangle geometry, and pre-renders the neutral map base and line overlay once.
use serde::Deserialize;
use std::collections::HashMap;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub const TEX_SCALE: f32 = 2.0;
pub const TEX_W: u32 = 2000;
pub const TEX_H: u32 = 1240;

#[derive(Deserialize)]
struct RawMap {
    width: f32,
    height: f32,
    states: Vec<RawState>,
    counties: Vec<RawCounty>,
}

#[derive(Deserialize)]
struct RawState {
    i: usize,
    fips: String,
    name: String,
    abbr: String,
    c: [f32; 2],
    a: f32,
    poly: Vec<Vec<f32>>,
    counties: usize,
    adj: Vec<usize>,
}

#[derive(Deserialize)]
struct RawCounty {
    id: String,
    s: usize,
    c: [f32; 2],
    a: f32,
    r: Vec<Vec<f32>>,
    n: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct StateInfo {
    pub i: usize,
    pub fips: String,
    pub name: String,
    pub abbr: String,
    pub c: [f32; 2],
    pub a: f32,
    pub poly: Vec<Vec<f32>>,
    pub counties: usize,
    pub adj: Vec<usize>,
    pub color: [u8; 3],
    pub hex: String,
}

#[derive(Clone, Debug)]
pub struct CountyInfo {
    pub id: String,
    pub s: usize,
    pub c: [f32; 2],
    pub a: f32,
    pub r: Vec<Vec<f32>>,
    pub n: Vec<usize>,
}

pub struct Map {
    pub width: f32,
    pub height: f32,
    pub states: Vec<StateInfo>,
    pub counties: Vec<CountyInfo>,
    pub by_abbr: HashMap<String, usize>,
    pub by_name: HashMap<String, usize>,
    name_order: Vec<(String, usize)>,
    aliases: HashMap<String, usize>,
    pub home_cells: Vec<Vec<usize>>,
}

#[derive(Clone, Debug)]
pub struct LabelInfo {
    pub state: usize,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub cell: usize,
}

impl Map {
    pub fn load() -> Result<Self, String> {
        let raw: RawMap = serde_json::from_str(include_str!("../assets/map.json"))
            .map_err(|e| format!("map.json parse error: {e}"))?;
        let colors: HashMap<String, String> = serde_json::from_str(include_str!("../assets/colors.json"))
            .map_err(|e| format!("colors.json parse error: {e}"))?;

        let mut by_abbr = HashMap::new();
        let mut by_name = HashMap::new();
        let mut name_order = Vec::new();
        let states: Vec<StateInfo> = raw.states.into_iter().map(|s| {
            let hex = colors.get(&s.abbr).cloned().unwrap_or_else(|| "#ff8a3d".to_string());
            let color = parse_hex(&hex).unwrap_or([255, 138, 61]);
            by_abbr.insert(s.abbr.to_uppercase(), s.i);
            by_name.insert(s.name.to_lowercase(), s.i);
            name_order.push((s.name.to_lowercase(), s.i));
            StateInfo {
                i: s.i, fips: s.fips, name: s.name, abbr: s.abbr, c: s.c, a: s.a,
                poly: s.poly, counties: s.counties, adj: s.adj, color, hex,
            }
        }).collect();
        name_order.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));

        let counties: Vec<CountyInfo> = raw.counties.into_iter().map(|c| CountyInfo {
            id: c.id, s: c.s, c: c.c, a: c.a, r: c.r, n: c.n,
        }).collect();

        let mut home_cells = vec![Vec::new(); states.len()];
        for (ci, c) in counties.iter().enumerate() {
            if c.s < home_cells.len() { home_cells[c.s].push(ci); }
        }

        let mut aliases = HashMap::new();
        if let Some(&dc) = by_abbr.get("DC") {
            for a in ["washington dc", "washington d c", "district of columbia", "dc", "d c"] {
                aliases.insert(a.to_string(), dc);
            }
        }

        Ok(Self {
            width: raw.width, height: raw.height, states, counties,
            by_abbr, by_name, name_order, aliases, home_cells,
        })
    }

    pub fn state(&self, i: i32) -> Option<&StateInfo> {
        if i < 0 { None } else { self.states.get(i as usize) }
    }

    pub fn abbr_idx(&self, abbr: &str) -> Option<usize> {
        self.by_abbr.get(&abbr.to_uppercase()).copied()
    }

    /// Mirrors the JS buildStateLookup().parse: full names and DC aliases in any case, a
    /// two-letter message alone in any case, or an uppercase two-letter token in a sentence.
    pub fn parse_state(&self, text: &str) -> Option<usize> {
        let limited: String = text.chars().take(200).collect();
        let mut clean = String::with_capacity(limited.len());
        let mut last_space = true;
        for ch in limited.chars() {
            if ch.is_ascii_alphabetic() {
                clean.push(ch);
                last_space = false;
            } else if !last_space {
                clean.push(' ');
                last_space = true;
            }
        }
        let clean = clean.trim().to_string();
        if clean.is_empty() { return None; }
        let lower = clean.to_ascii_lowercase();
        if let Some(&idx) = self.aliases.get(&lower) { return Some(idx); }
        if clean.len() == 2 {
            if let Some(&idx) = self.by_abbr.get(&clean.to_ascii_uppercase()) { return Some(idx); }
        }
        for (name, idx) in &self.name_order {
            if lower == *name
                || lower.starts_with(&format!("{name} "))
                || lower.ends_with(&format!(" {name}"))
                || lower.contains(&format!(" {name} "))
            {
                return Some(*idx);
            }
        }
        for token in clean.split(' ') {
            if token.len() == 2 && token.chars().all(|c| c.is_ascii_uppercase()) {
                if let Some(&idx) = self.by_abbr.get(token) { return Some(idx); }
            }
        }
        None
    }

    /// County polygon triangulation for the GPU fill pipeline. Every ring is triangulated
    /// independently (islands and lakes both just become triangles at this scale).
    pub fn triangulate(&self) -> (Vec<[f32; 2]>, Vec<u32>, Vec<u32>) {
        let mut positions: Vec<[f32; 2]> = Vec::new();
        let mut cells: Vec<u32> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();

        for (ci, county) in self.counties.iter().enumerate() {
            for ring in &county.r {
                if ring.len() < 6 { continue; }
                let mut n = ring.len() / 2;
                // Drop a duplicated closing point if present; earcut expects an open ring.
                if n > 3
                    && (ring[0] - ring[(n - 1) * 2]).abs() < 1e-4
                    && (ring[1] - ring[(n - 1) * 2 + 1]).abs() < 1e-4
                {
                    n -= 1;
                }
                if n < 3 { continue; }
                let coords: Vec<f64> = (0..n * 2).map(|k| ring[k] as f64).collect();
                let tris = match earcutr::earcut(&coords, &[], 2) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                if tris.len() < 3 { continue; }
                let base = positions.len() as u32;
                for k in 0..n {
                    positions.push([ring[k * 2], ring[k * 2 + 1]]);
                    cells.push(ci as u32);
                }
                for t in tris {
                    indices.push(base + t as u32);
                }
            }
        }
        (positions, cells, indices)
    }

    pub fn labels(&self) -> Vec<LabelInfo> {
        // Compact codes for the crowded Northeast, plus a few size tweaks.
        let overrides: HashMap<&str, (&str, f32, f32, f32)> = HashMap::from([
            ("VT", ("VT", 898.0, 143.0, 10.2)), ("NH", ("NH", 927.0, 153.0, 10.2)),
            ("MA", ("MA", 934.0, 178.0, 10.2)), ("RI", ("RI", 951.0, 193.0, 8.6)),
            ("CT", ("CT", 913.0, 204.0, 9.6)), ("NJ", ("NJ", 889.0, 230.0, 9.8)),
            ("DE", ("DE", 898.0, 260.0, 8.4)), ("MD", ("MD", 844.0, 263.0, 9.6)),
            ("DC", ("DC", 853.0, 279.0, 8.0)), ("HI", ("HAWAII", 359.0, 588.0, 11.5)),
        ]);
        let extra: HashMap<&str, f32> = HashMap::from([
            ("AK", 13.0), ("TX", 15.0), ("CA", 12.0), ("MT", 12.5), ("FL", 12.5),
            ("NY", 11.5), ("PA", 11.5), ("MI", 11.5), ("LA", 12.0),
        ]);
        let mut out = Vec::with_capacity(self.states.len());
        for s in &self.states {
            let (text, x, y, size) = match overrides.get(s.abbr.as_str()) {
                Some((t, x, y, sz)) => (t.to_string(), *x, *y, *sz),
                None => {
                    let size = *extra.get(s.abbr.as_str()).unwrap_or(
                        &(if s.a > 3200.0 { 12.5 } else if s.a > 1500.0 { 11.2 } else if s.a > 700.0 { 10.2 } else { 9.2 })
                    );
                    (s.name.to_uppercase(), s.c[0], s.c[1], size)
                }
            };
            let mut best = 0usize;
            let mut best_d = f32::INFINITY;
            for c in &self.home_cells[s.i] {
                let q = self.counties[*c].c;
                let d = (q[0] - x) * (q[0] - x) + (q[1] - y) * (q[1] - y);
                if d < best_d { best_d = d; best = *c; }
            }
            out.push(LabelInfo { state: s.i, text, x, y, size, cell: best });
        }
        out
    }

    /// Pre-render the neutral county base and the county/state line overlay at 2x map resolution.
    pub fn render_textures(&self) -> (Vec<u8>, Vec<u8>) {
        let base = self.render_base();
        let lines = self.render_lines();
        (base, lines)
    }

    fn render_base(&self) -> Vec<u8> {
        let mut pixmap = Pixmap::new(TEX_W, TEX_H).expect("pixmap");
        let transform = Transform::from_scale(TEX_SCALE, TEX_SCALE);
        for (i, county) in self.counties.iter().enumerate() {
            let Some(path) = rings_to_path(&county.r) else { continue };
            let t = (((i as u32).wrapping_mul(2_654_435_761)) as f64) / 4294967296.0;
            let hue = 218.0 + (t * 8.0 - 4.0);
            let sat = 5.5 + (1.0 - t) * 2.5;
            let light = 74.5 + t * 5.0;
            let [r, g, b] = hsl_to_rgb(hue, sat, light);
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(r, g, b, 255);
            pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
        pixmap.data().to_vec()
    }

    fn render_lines(&self) -> Vec<u8> {
        let mut pixmap = Pixmap::new(TEX_W, TEX_H).expect("pixmap");
        let transform = Transform::from_scale(TEX_SCALE, TEX_SCALE);

        // County lines.
        let mut b = PathBuilder::new();
        for county in &self.counties {
            for ring in &county.r {
                if ring.len() < 6 { continue; }
                b.move_to(ring[0], ring[1]);
                for k in (2..ring.len()).step_by(2) { b.line_to(ring[k], ring[k + 1]); }
                b.close();
            }
        }
        if let Some(path) = b.finish() {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(16, 26, 46, 72); // ~0.28 alpha
            let stroke = Stroke { width: 0.44, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
        }

        // State borders.
        let mut b = PathBuilder::new();
        for s in &self.states {
            for ring in &s.poly {
                if ring.len() < 6 { continue; }
                b.move_to(ring[0], ring[1]);
                for k in (2..ring.len()).step_by(2) { b.line_to(ring[k], ring[k + 1]); }
                b.close();
            }
        }
        if let Some(path) = b.finish() {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(8, 14, 27, 235);
            let stroke = Stroke { width: 1.55, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
        }

        pixmap.data().to_vec()
    }
}

fn rings_to_path(rings: &[Vec<f32>]) -> Option<tiny_skia::Path> {
    let mut b = PathBuilder::new();
    let mut any = false;
    for ring in rings {
        if ring.len() < 6 { continue; }
        b.move_to(ring[0], ring[1]);
        for k in (2..ring.len()).step_by(2) { b.line_to(ring[k], ring[k + 1]); }
        b.close();
        any = true;
    }
    if any { b.finish() } else { None }
}

pub fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 {
        Some([u8::from_str_radix(&h[0..2], 16).ok()?, u8::from_str_radix(&h[2..4], 16).ok()?, u8::from_str_radix(&h[4..6], 16).ok()?])
    } else {
        None
    }
}

pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    let c = (1.0 - (2.0 * l / 100.0 - 1.0).abs()) * (s / 100.0);
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l / 100.0 - c / 2.0;
    let (r, g, b) = match h.rem_euclid(360.0) {
        hh if hh < 60.0 => (c, x, 0.0),
        hh if hh < 120.0 => (x, c, 0.0),
        hh if hh < 180.0 => (0.0, c, x),
        hh if hh < 240.0 => (0.0, x, c),
        hh if hh < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [((r + m) * 255.0).round() as u8, ((g + m) * 255.0).round() as u8, ((b + m) * 255.0).round() as u8]
}
