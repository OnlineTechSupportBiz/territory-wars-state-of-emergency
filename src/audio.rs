// Copyright 2026 Online Tech Support LLC
// Procedural audio: every game event gets a layered 48 kHz stereo sound effect rendered in
// memory at startup, so the app ships with no audio files and never blocks the UI on the mixer.
use crate::narrator::Narrator;
use rodio::buffer::SamplesBuffer;
use rodio::mixer::Mixer;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Source};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

const SR: u32 = 48_000;
const SRF: f32 = SR as f32;
const TAU: f32 = PI * 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    RoundStart,
    BattleStart,
    RoundEnd,
    CaptureA,
    CaptureB,
    CaptureC,
    Eliminated,
    Revive,
    JetLaunch,
    NukeLaunch,
    JetImpact,
    NukeImpact,
    Blocked,
    Shield,
    Milestone,
    Join,
    JoinClaimed,
    GiftSmall,
    GiftMedium,
    GiftLarge,
    GiftBanked,
    Notice,
    Like,
    Tick,
}

impl Sound {
    const ALL: [Sound; 24] = [
        Sound::RoundStart, Sound::BattleStart, Sound::RoundEnd,
        Sound::CaptureA, Sound::CaptureB, Sound::CaptureC,
        Sound::Eliminated, Sound::Revive, Sound::JetLaunch, Sound::NukeLaunch,
        Sound::JetImpact, Sound::NukeImpact, Sound::Blocked, Sound::Shield, Sound::Milestone,
        Sound::Join, Sound::JoinClaimed, Sound::GiftSmall, Sound::GiftMedium, Sound::GiftLarge,
        Sound::GiftBanked, Sound::Notice, Sound::Like, Sound::Tick,
    ];
}

pub struct Audio {
    // The device sink must stay alive for sound to play; the mixer is kept separately for adding.
    _sink: Option<MixerDeviceSink>,
    mixer: Option<Mixer>,
    volume: f32,
    cache: HashMap<Sound, SamplesBuffer>,
    last_played: HashMap<Sound, i64>,
    capture_turn: u8,
    narrator: Option<Narrator>,
    narrator_speaking: Arc<AtomicBool>,
}

impl Audio {
    pub fn new(enabled: bool, volume: f32) -> Self {
        let muted = std::env::var("TW_MUTE").map(|v| v == "1" || v.eq_ignore_ascii_case("true")).unwrap_or(false);
        let volume = std::env::var("TW_VOLUME").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(volume).clamp(0.0, 1.5);
        if !enabled || muted || volume <= 0.0 {
            return Self { _sink: None, mixer: None, volume: 0.0, cache: HashMap::new(), last_played: HashMap::new(), capture_turn: 0, narrator: None, narrator_speaking: Arc::new(AtomicBool::new(false)) };
        }
        let debug = std::env::var("TW_AUDIO_DEBUG").is_ok();
        let started = Instant::now();
        let mut sink = match DeviceSinkBuilder::open_default_sink() {
            Ok(s) => s,
            // No sound card or no audio server: stay silent instead of failing the app.
            Err(e) => {
                if debug { eprintln!("audio disabled: {e}"); }
                return Self { _sink: None, mixer: None, volume: 0.0, cache: HashMap::new(), last_played: HashMap::new(), capture_turn: 0, narrator: None, narrator_speaking: Arc::new(AtomicBool::new(false)) };
            }
        };
        sink.log_on_drop(false);
        let mixer = sink.mixer().clone();
        let channels = NonZero::new(2).unwrap();
        let rate = NonZero::new(SR).unwrap();
        let mut cache = HashMap::new();
        for s in Sound::ALL {
            let data = render(s);
            if debug {
                let peak = data.iter().fold(0.0f32, |p, &v| p.max(v.abs()));
                let rms = (data.iter().map(|&v| v * v).sum::<f32>() / data.len().max(1) as f32).sqrt();
                let finite = data.iter().all(|v| v.is_finite());
                eprintln!("audio {:?}: {:.2}s peak {:.2} rms {:.3} finite {finite}", s, data.len() as f32 / (SR as f32 * 2.0), peak, rms);
            }
            cache.insert(s, SamplesBuffer::new(channels, rate, data));
        }
        if debug { eprintln!("audio ready: {} effects in {:.0} ms at volume {:.2}", Sound::ALL.len(), started.elapsed().as_secs_f64() * 1000.0, volume); }
        let narrator_speaking = Arc::new(AtomicBool::new(false));
        let narrator = Some(Narrator::new(true, mixer.clone(), volume, narrator_speaking.clone()));
        Self { _sink: Some(sink), mixer: Some(mixer), volume, cache, last_played: HashMap::new(), capture_turn: 0, narrator, narrator_speaking }
    }

    fn emit(&mut self, sound: Sound, gain: f32) {
        let Some(mixer) = &self.mixer else { return; };
        if let Some(buf) = self.cache.get(&sound) {
            // Dip the effects under the narrator so the commentary stays intelligible.
            let duck = if self.narrator_speaking.load(Ordering::Relaxed) { 0.38 } else { 1.0 };
            mixer.add(buf.clone().amplify((self.volume * gain * duck).clamp(0.0, 1.5)));
        }
    }

    pub fn play(&mut self, sound: Sound, gain: f32) {
        self.emit(sound, gain);
    }

    /// Queue a short human-voice line for the KIE-hosted narrator.
    pub fn narrate(&mut self, text: &str, now: i64) {
        if let Some(narrator) = &mut self.narrator { narrator.say(text, now); }
    }

    pub fn play_throttled(&mut self, sound: Sound, gain: f32, now: i64, min_gap_ms: i64) {
        if self.mixer.is_none() { return; }
        if let Some(&last) = self.last_played.get(&sound) {
            if now - last < min_gap_ms { return; }
        }
        self.last_played.insert(sound, now);
        self.emit(sound, gain);
    }

    /// Territory captures can arrive in bursts, so rotate three short variants and space them out.
    pub fn play_capture(&mut self, now: i64, gain: f32) {
        if self.mixer.is_none() { return; }
        if let Some(&last) = self.last_played.get(&Sound::CaptureA) {
            if now - last < 32 { return; }
        }
        self.last_played.insert(Sound::CaptureA, now);
        let sound = match self.capture_turn % 3 {
            0 => Sound::CaptureA,
            1 => Sound::CaptureB,
            _ => Sound::CaptureC,
        };
        self.capture_turn = self.capture_turn.wrapping_add(1);
        self.emit(sound, gain);
    }
}

#[derive(Clone, Copy)]
enum Wave { Sine, Bell, Warm }

#[derive(Clone, Copy)]
enum Filter { Low, Band, High }

fn wave_sample(wave: Wave, phase: f32) -> f32 {
    match wave {
        Wave::Sine => phase.sin(),
        Wave::Bell => {
            phase.sin()
                + 0.42 * (phase * 2.76).sin()
                + 0.20 * (phase * 5.40).sin()
                + 0.08 * (phase * 8.93).sin()
        }
        Wave::Warm => {
            let mut sum = 0.0;
            let mut norm = 0.0;
            for k in 1..=7 {
                let a = 1.0 / (k as f32).powf(1.35);
                sum += (phase * k as f32).sin() * a;
                norm += a;
            }
            (sum / norm) * 1.65
        }
    }
}

struct Mix {
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Mix {
    fn new(seconds: f32) -> Self {
        let n = (seconds.max(0.01) * SRF).ceil() as usize + 1;
        Self { l: vec![0.0; n], r: vec![0.0; n] }
    }

    fn pan_gains(pan: f32) -> (f32, f32) {
        let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI * 0.25;
        (a.cos(), a.sin())
    }

    #[allow(clippy::too_many_arguments)]
    fn tone(&mut self, t0: f32, dur: f32, f_start: f32, f_end: f32, amp: f32, pan: f32, wave: Wave, attack: f32, decay: f32, release: f32) {
        if dur <= 0.0 || f_start <= 0.0 { return; }
        let start = (t0.max(0.0) * SRF) as usize;
        if start >= self.l.len() { return; }
        let n = ((dur * SRF) as usize).max(1);
        let f_end = if f_end > 0.0 { f_end } else { f_start };
        let ratio = f_end / f_start;
        let attack_s = attack.max(0.0004);
        let release_s = release.max(0.001).min(dur * 0.6);
        let (gl, gr) = Self::pan_gains(pan);
        let mut phase = 0.0f32;
        for i in 0..n {
            let idx = start + i;
            if idx >= self.l.len() { break; }
            let t = i as f32 / SRF;
            let u = i as f32 / n as f32;
            let f = if (ratio - 1.0).abs() < 1e-6 { f_start } else { f_start * ratio.powf(u) };
            phase += TAU * f / SRF;
            if phase > TAU * 1024.0 { phase -= TAU * 1024.0; }
            let a = (t / attack_s).min(1.0);
            let env_a = a * a * (3.0 - 2.0 * a);
            let env_d = if decay > 0.0 { (-decay * t).exp() } else { 1.0 };
            let rr = ((dur - t) / release_s).clamp(0.0, 1.0);
            let env_r = rr * rr * (3.0 - 2.0 * rr);
            let s = wave_sample(wave, phase) * amp * env_a * env_d * env_r;
            self.l[idx] += s * gl;
            self.r[idx] += s * gr;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn noise(&mut self, t0: f32, dur: f32, amp: f32, pan: f32, f_start: f32, f_end: f32, filter: Filter, attack: f32, decay: f32, release: f32, seed: u32) {
        if dur <= 0.0 { return; }
        let start = (t0.max(0.0) * SRF) as usize;
        if start >= self.l.len() { return; }
        let n = ((dur * SRF) as usize).max(1);
        let ratio = (f_end.max(20.0) / f_start.max(20.0)).max(0.001);
        let attack_s = attack.max(0.0004);
        let release_s = release.max(0.001).min(dur * 0.6);
        let (gl, gr) = Self::pan_gains(pan);
        let mut rng_l = seed | 1;
        let mut rng_r = seed.wrapping_mul(2_654_435_761) | 1;
        let (mut low_l, mut band_l) = (0.0f32, 0.0f32);
        let (mut low_r, mut band_r) = (0.0f32, 0.0f32);
        for i in 0..n {
            let idx = start + i;
            if idx >= self.l.len() { break; }
            let t = i as f32 / SRF;
            let u = i as f32 / n as f32;
            let cutoff = (f_start.max(20.0) * ratio.powf(u)).clamp(20.0, SRF * 0.32);
            let coef = (2.0 * PI * cutoff / SRF).sin().clamp(0.0005, 1.75);
            let damp = 0.85;
            let a = (t / attack_s).min(1.0);
            let env_a = a * a * (3.0 - 2.0 * a);
            let env_d = if decay > 0.0 { (-decay * t).exp() } else { 1.0 };
            let rr = ((dur - t) / release_s).clamp(0.0, 1.0);
            let env_r = rr * rr * (3.0 - 2.0 * rr);
            let env = amp * env_a * env_d * env_r;

            rng_l ^= rng_l << 13; rng_l ^= rng_l >> 17; rng_l ^= rng_l << 5;
            rng_r ^= rng_r << 13; rng_r ^= rng_r >> 17; rng_r ^= rng_r << 5;
            let wl = (rng_l as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let wr = (rng_r as f32 / u32::MAX as f32) * 2.0 - 1.0;

            low_l += coef * band_l;
            let high_l = wl - low_l - damp * band_l;
            band_l += coef * high_l;
            low_r += coef * band_r;
            let high_r = wr - low_r - damp * band_r;
            band_r += coef * high_r;

            let (ol, or) = match filter {
                Filter::Low => (low_l, low_r),
                Filter::Band => (band_l, band_r),
                Filter::High => (high_l, high_r),
            };
            self.l[idx] += ol * env * gl;
            self.r[idx] += or * env * gr;
        }
    }

    fn reverb(&mut self, wet: f32, decay: f32) {
        if wet <= 0.0 { return; }
        let wet_l = schroeder(&self.l, [1557, 1617, 1491, 1422], decay, 0.26);
        let wet_r = schroeder(&self.r, [1583, 1637, 1511, 1447], decay * 0.99, 0.26);
        for i in 0..self.l.len() {
            self.l[i] += wet_l[i] * wet;
            self.r[i] += wet_r[i] * wet;
        }
    }

    fn finish(mut self, peak_target: f32) -> Vec<f32> {
        let mut peak = 0.0f32;
        for i in 0..self.l.len() {
            // Warm saturation keeps loud stacks punchy instead of clipping.
            self.l[i] = (self.l[i] * 1.2).tanh();
            self.r[i] = (self.r[i] * 1.2).tanh();
            peak = peak.max(self.l[i].abs()).max(self.r[i].abs());
        }
        let gain = if peak > 1e-5 { peak_target / peak } else { 0.0 };
        let fade = (0.008 * SRF) as usize;
        let n = self.l.len();
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let f = if i + fade >= n { (n - i) as f32 / fade as f32 } else { 1.0 };
            out.push(self.l[i] * gain * f);
            out.push(self.r[i] * gain * f);
        }
        out
    }
}

/// Four feedback combs into two allpass filters: a compact stereo hall for tails and space.
fn schroeder(input: &[f32], delays: [usize; 4], feedback: f32, damp: f32) -> Vec<f32> {
    let n = input.len();
    let mut out = vec![0.0f32; n];
    for &d in delays.iter() {
        let d = d.max(1);
        let mut buf = vec![0.0f32; d];
        let mut pos = 0usize;
        let mut lp = 0.0f32;
        for i in 0..n {
            let delayed = buf[pos];
            lp = delayed * (1.0 - damp) + lp * damp;
            buf[pos] = input[i] + lp * feedback;
            pos += 1;
            if pos == d { pos = 0; }
            out[i] += delayed * 0.25;
        }
    }
    for d in [331usize, 113] {
        let mut buf = vec![0.0f32; d];
        let mut pos = 0usize;
        for i in 0..n {
            let delayed = buf[pos];
            let x = out[i];
            buf[pos] = x + delayed * 0.5;
            out[i] = delayed - x * 0.5;
            pos += 1;
            if pos == d { pos = 0; }
        }
    }
    out
}

fn render(sound: Sound) -> Vec<f32> {
    match sound {
        Sound::RoundStart => round_start(),
        Sound::BattleStart => battle_start(),
        Sound::RoundEnd => round_end(),
        Sound::CaptureA => capture(0.94, 0x1011),
        Sound::CaptureB => capture(1.0, 0x2222),
        Sound::CaptureC => capture(1.07, 0x3333),
        Sound::Eliminated => eliminated(),
        Sound::Revive => revive(),
        Sound::JetLaunch => jet_launch(),
        Sound::NukeLaunch => nuke_launch(),
        Sound::JetImpact => jet_impact(),
        Sound::NukeImpact => nuke_impact(),
        Sound::Blocked => blocked(),
        Sound::Shield => shield(),
        Sound::Milestone => milestone(),
        Sound::Join => join(),
        Sound::JoinClaimed => join_claimed(),
        Sound::GiftSmall => gift_small(),
        Sound::GiftMedium => gift_medium(),
        Sound::GiftLarge => gift_large(),
        Sound::GiftBanked => gift_banked(),
        Sound::Notice => notice(),
        Sound::Like => like(),
        Sound::Tick => tick(),
    }
}

fn round_start() -> Vec<f32> {
    let mut m = Mix::new(3.1);
    m.noise(0.0, 0.78, 0.32, 0.0, 220.0, 4200.0, Filter::Band, 0.55, 0.8, 0.08, 0x1234);
    m.tone(0.0, 0.78, 42.0, 82.0, 0.36, 0.0, Wave::Sine, 0.5, 0.5, 0.08);
    m.tone(0.72, 0.65, 120.0, 44.0, 0.66, 0.0, Wave::Sine, 0.004, 5.5, 0.2);
    m.noise(0.72, 0.45, 0.26, 0.0, 3200.0, 180.0, Filter::Low, 0.004, 9.0, 0.25, 0x5678);
    let chord = [130.81f32, 196.0, 261.63, 311.13];
    let pans = [-0.5f32, 0.4, -0.2, 0.5];
    for (i, f) in chord.iter().enumerate() {
        m.tone(0.72, 1.55, *f * 0.992, *f, 0.16, pans[i], Wave::Warm, 0.02, 1.5, 0.35);
        m.tone(0.72, 1.55, *f * 1.008, *f, 0.13, -pans[i], Wave::Warm, 0.025, 1.5, 0.35);
    }
    m.tone(0.72, 1.5, 523.25, 523.25, 0.20, 0.0, Wave::Bell, 0.004, 3.0, 0.3);
    m.reverb(0.26, 0.80);
    m.finish(0.92)
}

fn battle_start() -> Vec<f32> {
    let mut m = Mix::new(2.6);
    for (f, pan, amp) in [(98.0f32, -0.25f32, 0.34f32), (146.83, 0.25, 0.20), (196.0, -0.15, 0.14)] {
        m.tone(0.0, 1.45, f * 0.94, f, amp, pan, Wave::Warm, 0.18, 0.7, 0.4);
        m.tone(0.0, 1.45, f * 0.944, f * 1.005, amp * 0.8, -pan, Wave::Warm, 0.20, 0.7, 0.4);
    }
    m.tone(0.0, 1.45, 49.0, 49.0, 0.32, 0.0, Wave::Sine, 0.15, 0.5, 0.4);
    m.tone(0.35, 1.0, 146.83, 196.0, 0.16, 0.1, Wave::Warm, 0.25, 0.8, 0.35);
    m.noise(0.0, 1.2, 0.06, 0.0, 300.0, 900.0, Filter::Band, 0.25, 0.3, 0.3, 0x2222);
    m.reverb(0.30, 0.82);
    m.finish(0.92)
}

fn round_end() -> Vec<f32> {
    let mut m = Mix::new(3.6);
    let notes = [523.25f32, 659.25, 783.99, 1046.5];
    for (i, f) in notes.iter().enumerate() {
        let t = 0.02 + i as f32 * 0.15;
        let pan = if i % 2 == 0 { -0.25 } else { 0.25 };
        m.tone(t, 1.3, *f, *f, 0.22, pan, Wave::Warm, 0.02, 1.8, 0.3);
        m.tone(t, 1.2, *f * 2.0, *f * 2.0, 0.10, -pan, Wave::Bell, 0.004, 3.0, 0.3);
    }
    m.tone(0.0, 1.5, 130.81, 130.81, 0.24, 0.0, Wave::Warm, 0.06, 0.8, 0.4);
    m.tone(0.0, 1.5, 196.0, 196.0, 0.16, 0.0, Wave::Warm, 0.06, 0.8, 0.4);
    m.tone(0.0, 0.45, 100.0, 45.0, 0.35, 0.0, Wave::Sine, 0.003, 6.0, 0.2);
    m.noise(0.1, 1.4, 0.06, 0.0, 700.0, 1600.0, Filter::Band, 0.35, 0.4, 0.5, 0x7777);
    m.reverb(0.30, 0.82);
    m.finish(0.92)
}

fn capture(pitch: f32, seed: u32) -> Vec<f32> {
    let mut m = Mix::new(0.24);
    m.tone(0.0, 0.085, 520.0 * pitch, 780.0 * pitch, 0.55, 0.0, Wave::Sine, 0.004, 24.0, 0.02);
    m.tone(0.0, 0.06, 1040.0 * pitch, 1560.0 * pitch, 0.16, 0.0, Wave::Sine, 0.002, 30.0, 0.02);
    m.noise(0.0, 0.03, 0.18, 0.0, 1800.0, 5200.0, Filter::Band, 0.002, 60.0, 0.01, seed);
    m.reverb(0.10, 0.68);
    m.finish(0.90)
}

fn eliminated() -> Vec<f32> {
    let mut m = Mix::new(1.9);
    m.tone(0.0, 1.05, 220.0, 62.0, 0.40, -0.2, Wave::Warm, 0.02, 1.6, 0.2);
    m.tone(0.04, 1.0, 329.63, 98.0, 0.25, 0.25, Wave::Warm, 0.02, 1.8, 0.2);
    m.tone(0.0, 1.1, 110.0, 31.0, 0.38, 0.0, Wave::Sine, 0.02, 1.0, 0.25);
    m.noise(0.0, 0.9, 0.22, 0.0, 1800.0, 120.0, Filter::Low, 0.03, 2.2, 0.3, 0x3333);
    m.tone(0.82, 0.5, 80.0, 34.0, 0.50, 0.0, Wave::Sine, 0.004, 5.0, 0.2);
    m.reverb(0.24, 0.78);
    m.finish(0.92)
}

fn revive() -> Vec<f32> {
    let mut m = Mix::new(2.0);
    let notes = [392.0f32, 493.88, 587.33, 783.99, 987.77];
    for (i, f) in notes.iter().enumerate() {
        let t = 0.02 + i as f32 * 0.095;
        let pan = if i % 2 == 0 { -0.3 } else { 0.3 };
        m.tone(t, 1.1, *f, *f, 0.22, pan, Wave::Bell, 0.004, 3.2, 0.3);
        m.tone(t, 1.0, *f * 2.0, *f * 2.0, 0.08, -pan, Wave::Sine, 0.004, 4.5, 0.25);
    }
    m.tone(0.0, 1.2, 196.0, 293.66, 0.15, -0.15, Wave::Warm, 0.25, 0.6, 0.35);
    m.tone(0.0, 1.2, 293.66, 440.0, 0.12, 0.15, Wave::Warm, 0.25, 0.6, 0.35);
    m.noise(0.05, 0.85, 0.08, 0.0, 1800.0, 6500.0, Filter::High, 0.3, 1.0, 0.3, 0x4444);
    m.reverb(0.30, 0.80);
    m.finish(0.92)
}

fn jet_launch() -> Vec<f32> {
    let mut m = Mix::new(1.35);
    m.noise(0.0, 0.55, 0.35, 0.0, 300.0, 2800.0, Filter::Band, 0.25, 0.4, 0.15, 0x5555);
    m.noise(0.28, 0.5, 0.30, 0.0, 2600.0, 350.0, Filter::Band, 0.08, 0.9, 0.25, 0x5556);
    m.tone(0.0, 0.65, 190.0, 95.0, 0.20, 0.0, Wave::Warm, 0.08, 0.8, 0.25);
    m.tone(0.02, 0.55, 380.0, 190.0, 0.10, 0.15, Wave::Warm, 0.08, 1.0, 0.2);
    m.noise(0.0, 0.5, 0.08, 0.0, 4000.0, 8000.0, Filter::High, 0.2, 1.0, 0.2, 0x5557);
    m.reverb(0.20, 0.76);
    m.finish(0.90)
}

fn nuke_launch() -> Vec<f32> {
    let mut m = Mix::new(2.05);
    for (f, amp, pan) in [(70.0f32, 0.28f32, -0.15f32), (75.0, 0.22, 0.15), (140.0, 0.12, 0.0)] {
        m.tone(0.0, 1.0, f * 0.85, f * 1.55, amp, pan, Wave::Warm, 0.08, 0.6, 0.3);
    }
    m.tone(0.0, 1.1, 38.0, 46.0, 0.32, 0.0, Wave::Sine, 0.1, 0.5, 0.3);
    m.noise(0.0, 1.0, 0.30, 0.0, 140.0, 70.0, Filter::Low, 0.15, 0.5, 0.3, 0x6666);
    m.noise(0.25, 0.8, 0.18, 0.0, 350.0, 3600.0, Filter::Band, 0.25, 0.6, 0.25, 0x6667);
    m.reverb(0.26, 0.80);
    m.finish(0.92)
}

fn jet_impact() -> Vec<f32> {
    let mut m = Mix::new(1.35);
    m.tone(0.0, 0.65, 115.0, 36.0, 0.75, 0.0, Wave::Sine, 0.003, 5.0, 0.2);
    m.tone(0.0, 0.30, 230.0, 72.0, 0.28, 0.0, Wave::Warm, 0.003, 9.0, 0.1);
    m.noise(0.0, 0.65, 0.55, 0.0, 3800.0, 220.0, Filter::Low, 0.003, 7.5, 0.25, 0x7771);
    m.noise(0.0, 0.35, 0.28, 0.0, 1800.0, 450.0, Filter::Band, 0.003, 10.0, 0.2, 0x7772);
    m.noise(0.0, 0.12, 0.22, 0.0, 4200.0, 8000.0, Filter::High, 0.002, 22.0, 0.05, 0x7773);
    m.reverb(0.20, 0.78);
    m.finish(0.92)
}

fn nuke_impact() -> Vec<f32> {
    let mut m = Mix::new(5.0);
    m.tone(0.0, 1.7, 88.0, 23.0, 0.90, 0.0, Wave::Sine, 0.004, 2.0, 0.4);
    m.tone(0.04, 1.8, 47.0, 18.0, 0.45, 0.0, Wave::Sine, 0.01, 1.6, 0.5);
    m.tone(0.0, 0.55, 180.0, 55.0, 0.35, 0.0, Wave::Warm, 0.004, 5.0, 0.2);
    m.noise(0.0, 2.3, 0.65, 0.0, 7000.0, 70.0, Filter::Low, 0.002, 1.4, 0.8, 0x8881);
    m.noise(0.0, 0.55, 0.35, 0.0, 1400.0, 180.0, Filter::Band, 0.002, 5.0, 0.3, 0x8882);
    m.noise(0.0, 0.18, 0.30, 0.0, 4500.0, 9500.0, Filter::High, 0.001, 18.0, 0.05, 0x8883);
    m.noise(0.25, 2.8, 0.32, 0.0, 120.0, 55.0, Filter::Low, 0.35, 0.9, 0.9, 0x8884);
    m.tone(0.1, 2.6, 132.0, 128.0, 0.06, -0.4, Wave::Bell, 0.02, 1.2, 0.8);
    m.tone(0.12, 2.4, 198.0, 195.0, 0.05, 0.4, Wave::Bell, 0.02, 1.3, 0.8);
    m.reverb(0.34, 0.86);
    m.finish(0.95)
}

fn blocked() -> Vec<f32> {
    let mut m = Mix::new(1.5);
    let partials = [392.0f32, 587.33, 830.61, 1174.66, 1567.98, 2093.0];
    for (i, f) in partials.iter().enumerate() {
        let pan = if i % 2 == 0 { -0.4 } else { 0.4 };
        let amp = 0.20 / (1.0 + i as f32 * 0.45);
        m.tone(0.0, 0.7, *f, *f, amp, pan, Wave::Bell, 0.002, 9.0 + i as f32 * 2.0, 0.2);
    }
    m.tone(0.0, 0.35, 150.0, 55.0, 0.45, 0.0, Wave::Sine, 0.003, 8.0, 0.15);
    m.noise(0.0, 0.25, 0.22, 0.0, 1600.0, 300.0, Filter::Band, 0.002, 12.0, 0.15, 0x9991);
    m.noise(0.0, 0.15, 0.12, 0.0, 3500.0, 8000.0, Filter::High, 0.002, 18.0, 0.08, 0x9992);
    m.reverb(0.25, 0.80);
    m.finish(0.92)
}

fn shield() -> Vec<f32> {
    let mut m = Mix::new(1.7);
    m.tone(0.0, 0.75, 130.0, 340.0, 0.26, -0.1, Wave::Warm, 0.12, 0.8, 0.25);
    m.tone(0.0, 0.75, 195.0, 510.0, 0.16, 0.12, Wave::Warm, 0.12, 0.9, 0.25);
    m.tone(0.0, 0.9, 660.0, 990.0, 0.10, 0.0, Wave::Bell, 0.004, 3.5, 0.3);
    m.tone(0.03, 0.9, 990.0, 1485.0, 0.06, -0.2, Wave::Bell, 0.01, 4.0, 0.3);
    m.tone(0.0, 0.75, 65.0, 65.0, 0.24, 0.0, Wave::Sine, 0.1, 0.4, 0.3);
    m.noise(0.0, 0.75, 0.10, 0.0, 900.0, 3600.0, Filter::Band, 0.2, 0.9, 0.3, 0xaaa1);
    m.reverb(0.24, 0.80);
    m.finish(0.90)
}

fn milestone() -> Vec<f32> {
    let mut m = Mix::new(1.7);
    let notes = [880.0f32, 1318.51, 1760.0, 2637.02];
    for (i, f) in notes.iter().enumerate() {
        let pan = if i % 2 == 0 { -0.3 } else { 0.3 };
        m.tone(0.01 + i as f32 * 0.075, 0.9, *f, *f, 0.24, pan, Wave::Bell, 0.003, 4.5, 0.3);
    }
    m.tone(0.0, 0.8, 220.0, 220.0, 0.16, 0.0, Wave::Warm, 0.06, 1.3, 0.3);
    m.tone(0.0, 0.8, 330.0, 330.0, 0.12, 0.1, Wave::Warm, 0.06, 1.3, 0.3);
    m.noise(0.05, 0.6, 0.06, 0.0, 3000.0, 9000.0, Filter::High, 0.2, 1.2, 0.3, 0xbbb1);
    m.reverb(0.30, 0.82);
    m.finish(0.92)
}

fn join() -> Vec<f32> {
    let mut m = Mix::new(0.65);
    m.tone(0.0, 0.16, 520.0, 760.0, 0.45, 0.0, Wave::Sine, 0.003, 16.0, 0.04);
    m.tone(0.06, 0.16, 780.0, 1040.0, 0.22, 0.15, Wave::Sine, 0.003, 18.0, 0.04);
    m.noise(0.0, 0.03, 0.12, 0.0, 2500.0, 7000.0, Filter::High, 0.002, 40.0, 0.01, 0xccc1);
    m.reverb(0.16, 0.72);
    m.finish(0.88)
}

fn join_claimed() -> Vec<f32> {
    let mut m = Mix::new(1.4);
    m.tone(0.0, 0.5, 110.0, 55.0, 0.38, 0.0, Wave::Sine, 0.004, 6.0, 0.2);
    let notes = [440.0f32, 554.37, 659.25, 880.0];
    for (i, f) in notes.iter().enumerate() {
        let t = i as f32 * 0.1;
        let pan = if i % 2 == 0 { -0.3 } else { 0.3 };
        m.tone(t, 0.95, *f, *f, 0.24, pan, Wave::Bell, 0.004, 3.5, 0.3);
        m.tone(t, 0.95, *f, *f, 0.12, -pan, Wave::Warm, 0.02, 2.5, 0.3);
    }
    m.noise(0.0, 0.5, 0.10, 0.0, 1600.0, 5000.0, Filter::Band, 0.08, 2.0, 0.2, 0xccc2);
    m.reverb(0.24, 0.80);
    m.finish(0.92)
}

fn gift_small() -> Vec<f32> {
    let mut m = Mix::new(0.85);
    for (t, f) in [(0.0f32, 2093.0f32), (0.07, 2637.0)] {
        m.tone(t, 0.35, f, f, 0.32, 0.2, Wave::Bell, 0.0015, 12.0, 0.1);
        m.tone(t, 0.35, f * 1.5, f * 1.5, 0.16, -0.1, Wave::Bell, 0.0015, 14.0, 0.1);
        m.tone(t, 0.3, f * 2.0, f * 2.0, 0.08, -0.2, Wave::Sine, 0.0015, 16.0, 0.1);
    }
    m.noise(0.0, 0.05, 0.12, 0.1, 4000.0, 9000.0, Filter::High, 0.001, 35.0, 0.02, 0xddd1);
    m.reverb(0.15, 0.72);
    m.finish(0.90)
}

fn gift_medium() -> Vec<f32> {
    let mut m = Mix::new(1.55);
    let notes = [587.33f32, 739.99, 880.0, 1108.73, 1174.66];
    for (i, f) in notes.iter().enumerate() {
        let pan = if i % 2 == 0 { -0.32 } else { 0.32 };
        m.tone(0.01 + i as f32 * 0.075, 0.9, *f, *f, 0.22, pan, Wave::Bell, 0.004, 4.0, 0.3);
    }
    m.tone(0.0, 0.9, 146.83, 146.83, 0.18, -0.15, Wave::Warm, 0.08, 1.2, 0.3);
    m.tone(0.0, 0.9, 220.0, 220.0, 0.14, 0.15, Wave::Warm, 0.08, 1.2, 0.3);
    m.noise(0.05, 0.75, 0.08, 0.0, 1800.0, 7000.0, Filter::High, 0.25, 1.0, 0.3, 0xddd2);
    m.reverb(0.28, 0.80);
    m.finish(0.92)
}

fn gift_large() -> Vec<f32> {
    let mut m = Mix::new(3.2);
    m.tone(0.0, 0.8, 95.0, 32.0, 0.65, 0.0, Wave::Sine, 0.004, 3.0, 0.25);
    m.noise(0.0, 0.7, 0.28, 0.0, 3000.0, 140.0, Filter::Low, 0.003, 6.0, 0.3, 0xeee1);
    let chord = [146.83f32, 220.0, 293.66, 369.99, 440.0];
    let pans = [-0.35f32, 0.3, -0.2, 0.35, -0.15];
    for (i, f) in chord.iter().enumerate() {
        m.tone(0.02, 1.75, *f * 0.997, *f, 0.20, pans[i], Wave::Warm, 0.04, 1.0, 0.45);
        m.tone(0.02, 1.75, *f * 1.004, *f, 0.14, -pans[i], Wave::Warm, 0.05, 1.0, 0.45);
    }
    let sparkle = [587.33f32, 739.99, 880.0, 1174.66, 1480.0];
    for (i, f) in sparkle.iter().enumerate() {
        let pan = if i % 2 == 0 { -0.35 } else { 0.35 };
        m.tone(0.18 + i as f32 * 0.085, 1.2, *f, *f, 0.20, pan, Wave::Bell, 0.003, 3.2, 0.35);
    }
    m.noise(0.1, 1.2, 0.07, 0.0, 2500.0, 9000.0, Filter::High, 0.35, 0.7, 0.5, 0xeee2);
    m.reverb(0.32, 0.84);
    m.finish(0.94)
}

fn gift_banked() -> Vec<f32> {
    let mut m = Mix::new(0.7);
    m.tone(0.0, 0.35, 523.25, 523.25, 0.28, -0.15, Wave::Sine, 0.004, 10.0, 0.12);
    m.tone(0.11, 0.4, 659.25, 659.25, 0.22, 0.15, Wave::Sine, 0.004, 9.0, 0.12);
    m.tone(0.0, 0.4, 1046.5, 1046.5, 0.08, 0.0, Wave::Bell, 0.004, 14.0, 0.15);
    m.reverb(0.18, 0.75);
    m.finish(0.88)
}

fn notice() -> Vec<f32> {
    let mut m = Mix::new(0.55);
    m.tone(0.0, 0.3, 880.0, 880.0, 0.24, -0.1, Wave::Sine, 0.003, 13.0, 0.1);
    m.tone(0.0, 0.3, 1320.0, 1320.0, 0.10, 0.1, Wave::Bell, 0.003, 16.0, 0.1);
    m.reverb(0.16, 0.74);
    m.finish(0.86)
}

fn like() -> Vec<f32> {
    let mut m = Mix::new(0.3);
    m.tone(0.0, 0.07, 1500.0, 1900.0, 0.35, 0.0, Wave::Sine, 0.003, 34.0, 0.02);
    m.tone(0.0, 0.05, 3000.0, 3800.0, 0.12, 0.1, Wave::Sine, 0.002, 40.0, 0.02);
    m.noise(0.0, 0.02, 0.10, 0.0, 5000.0, 9000.0, Filter::High, 0.001, 45.0, 0.01, 0xff01);
    m.finish(0.85)
}

fn tick() -> Vec<f32> {
    let mut m = Mix::new(0.25);
    m.tone(0.0, 0.09, 1050.0, 860.0, 0.50, 0.0, Wave::Sine, 0.002, 26.0, 0.02);
    m.tone(0.0, 0.07, 2500.0, 2100.0, 0.14, 0.0, Wave::Bell, 0.0015, 36.0, 0.02);
    m.noise(0.0, 0.025, 0.14, 0.0, 2200.0, 5000.0, Filter::Band, 0.001, 55.0, 0.01, 0xff02);
    m.finish(0.88)
}
