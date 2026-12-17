// Copyright 2026 Online Tech Support LLC
// Small deterministic PRNG and numeric helpers shared by the engine and renderer.

#[derive(Clone)]
pub struct Mulberry32 {
    a: u32,
}

impl Mulberry32 {
    pub fn new(seed: u32) -> Self {
        Self { a: seed }
    }

    /// Mirrors the JavaScript mulberry32 function exactly.
    pub fn next_f64(&mut self) -> f64 {
        self.a = self.a.wrapping_add(0x6d2b_79f5);
        let mut t = self.a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }

    pub fn range_usize(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { ((self.next_f64() * n as f64) as usize).min(n - 1) }
    }
}

pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.min(hi).max(lo)
}

pub fn clamp_f32(v: f32, lo: f32, hi: f32) -> f32 {
    v.min(hi).max(lo)
}
