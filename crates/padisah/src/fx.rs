//! Performance effects on the master bus, played from the touch strip
//! (Perform mode). One effect is selected at a time; touching the strip
//! engages it with the touch position as amount, releasing disengages it
//! (delay and reverb tails ring out).
//!
//! Everything is allocated up front: `process` never allocates.

use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fx {
    /// Left half low-pass, right half high-pass.
    Filter,
    /// Tempo-synced ping-pong echo.
    Delay,
    Reverb,
    Flanger,
    /// Bit and sample-rate reduction.
    Crush,
    /// Beat repeat: loops the last slice, the strip sets the length.
    Roll,
    /// Rhythmic 1/16 volume chop.
    Gate,
}

impl Fx {
    pub const ALL: [Fx; 7] = [
        Fx::Filter,
        Fx::Delay,
        Fx::Reverb,
        Fx::Flanger,
        Fx::Crush,
        Fx::Roll,
        Fx::Gate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Fx::Filter => "Filter",
            Fx::Delay => "Delay",
            Fx::Reverb => "Reverb",
            Fx::Flanger => "Flanger",
            Fx::Crush => "Crush",
            Fx::Roll => "Roll",
            Fx::Gate => "Gate",
        }
    }

    /// Touch strip colour of the effect.
    pub fn color(self) -> &'static str {
        match self {
            Fx::Filter => "#00e5ff",
            Fx::Delay => "#2f6bff",
            Fx::Reverb => "#9a4dff",
            Fx::Flanger => "#ff2bd6",
            Fx::Crush => "#ff2d55",
            Fx::Roll => "#dcff2a",
            Fx::Gate => "#00ffa3",
        }
    }

    pub fn next(self) -> Fx {
        let i = Fx::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Fx::ALL[(i + 1) % Fx::ALL.len()]
    }

    /// Strip divisions of the Roll effect, in beats.
    pub const ROLL_BEATS: [f32; 4] = [0.5, 0.25, 0.125, 0.0625];
}

/// Zero-delay-feedback state-variable filter (stable at any cutoff).
#[derive(Default, Clone, Copy)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Returns (low, high).
    fn run(&mut self, x: f32, g: f32, k: f32) -> (f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, x - k * v1 - v2)
    }
}

/// Small Schroeder/Freeverb style reverb: 4 combs + 2 allpasses per side.
struct Reverb {
    combs: [[Vec<f32>; 4]; 2],
    comb_pos: [[usize; 4]; 2],
    comb_lp: [[f32; 4]; 2],
    aps: [[Vec<f32>; 2]; 2],
    ap_pos: [[usize; 2]; 2],
}

impl Reverb {
    fn new(rate: f32) -> Self {
        let s = rate / 44_100.0;
        let len = |n: usize, side: usize| ((n + side * 23) as f32 * s) as usize + 1;
        let comb = |side| [1116, 1277, 1422, 1557].map(|n| vec![0.0; len(n, side)]);
        let ap = |side| [556, 341].map(|n| vec![0.0; len(n, side)]);
        Self {
            combs: [comb(0), comb(1)],
            comb_pos: [[0; 4]; 2],
            comb_lp: [[0.0; 4]; 2],
            aps: [ap(0), ap(1)],
            ap_pos: [[0; 2]; 2],
        }
    }

    fn process(&mut self, x: f32, side: usize) -> f32 {
        let (feedback, damp) = (0.84, 0.25);
        let mut out = 0.0;
        for i in 0..4 {
            let buf = &mut self.combs[side][i];
            let p = self.comb_pos[side][i];
            let y = buf[p];
            self.comb_lp[side][i] = y * (1.0 - damp) + self.comb_lp[side][i] * damp;
            buf[p] = x + self.comb_lp[side][i] * feedback;
            self.comb_pos[side][i] = (p + 1) % buf.len();
            out += y;
        }
        for i in 0..2 {
            let buf = &mut self.aps[side][i];
            let p = self.ap_pos[side][i];
            let b = buf[p];
            buf[p] = out + b * 0.5;
            out = b - out;
            self.ap_pos[side][i] = (p + 1) % buf.len();
        }
        out * 0.25
    }
}

pub struct FxRack {
    rate: f32,
    bpm: f32,
    fx: Fx,
    active: bool,
    amount: f32,
    amount_s: f32,
    /// Engage level, smoothed 0..1.
    mix: f32,
    svf: [Svf; 2],
    delay: Vec<[f32; 2]>,
    delay_pos: usize,
    delay_feedback: f32,
    reverb: Reverb,
    flange: Vec<[f32; 2]>,
    flange_pos: usize,
    lfo: f32,
    hold: [f32; 2],
    hold_n: f32,
    roll: Vec<[f32; 2]>,
    roll_rec: usize,
    roll_play: usize,
    roll_on: bool,
    gate_phase: f32,
    gate_gain: f32,
}

impl FxRack {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            bpm: 120.0,
            fx: Fx::Filter,
            active: false,
            amount: 0.5,
            amount_s: 0.5,
            mix: 0.0,
            svf: [Svf::default(); 2],
            delay: vec![[0.0; 2]; (rate * 3.0) as usize],
            delay_pos: 0,
            delay_feedback: 0.45,
            reverb: Reverb::new(rate),
            flange: vec![[0.0; 2]; 1024],
            flange_pos: 0,
            lfo: 0.0,
            hold: [0.0; 2],
            hold_n: 0.0,
            roll: vec![[0.0; 2]; (rate * 1.5) as usize],
            roll_rec: 0,
            roll_play: 0,
            roll_on: false,
            gate_phase: 0.0,
            gate_gain: 1.0,
        }
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 300.0);
    }

    pub fn set(&mut self, fx: Fx, active: bool, amount: f32) {
        if fx != self.fx {
            self.fx = fx;
            self.svf = [Svf::default(); 2];
            self.roll_on = false;
        }
        self.active = active;
        self.amount = amount.clamp(0.0, 1.0);
    }

    fn beat(&self) -> f32 {
        60.0 / self.bpm * self.rate
    }

    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let target = if self.active { 1.0 } else { 0.0 };
        self.mix += (target - self.mix) * (1.0 / (0.005 * self.rate)).min(1.0);
        self.amount_s += (self.amount - self.amount_s) * (1.0 / (0.01 * self.rate)).min(1.0);
        let (m, a) = (self.mix, self.amount_s);
        // Delay and reverb keep ringing after release, so they always run.
        match self.fx {
            Fx::Delay => {
                if self.active {
                    self.delay_feedback = 0.3 + 0.5 * a;
                }
                let len = self.delay.len();
                let beat = self.beat();
                let taps = [(beat * 0.5) as usize, (beat * 0.75) as usize];
                let mut out = x;
                for ch in 0..2 {
                    let d = taps[ch].clamp(1, len - 1);
                    let y = self.delay[(self.delay_pos + len - d) % len][ch];
                    out[ch] += y * 0.7;
                    // ping-pong: each side feeds the other
                    let other = self.delay
                        [(self.delay_pos + len - taps[1 - ch].clamp(1, len - 1)) % len][1 - ch];
                    self.delay[self.delay_pos][ch] = x[ch] * m * (0.4 + 0.6 * a)
                        + other * self.delay_feedback * 0.5
                        + y * self.delay_feedback * 0.5;
                }
                self.delay_pos = (self.delay_pos + 1) % len;
                out
            }
            Fx::Reverb => {
                let send = m * (0.3 + 0.7 * a);
                let mono = (x[0] + x[1]) * 0.5 * send;
                [
                    x[0] + self.reverb.process(mono, 0) * 1.6,
                    x[1] + self.reverb.process(mono, 1) * 1.6,
                ]
            }
            _ if m < 1e-4 => {
                self.roll_on = false;
                x
            }
            Fx::Filter => {
                // 0..0.5: low-pass sweeping down, 0.5..1: high-pass sweeping up
                let lp = a < 0.5;
                let k = if lp { (0.5 - a) * 2.0 } else { (a - 0.5) * 2.0 };
                let hz: f32 = if lp {
                    18_000.0 * (120.0f32 / 18_000.0).powf(k)
                } else {
                    20.0 * (5_000.0f32 / 20.0).powf(k)
                };
                let g = (PI * hz.min(self.rate * 0.45) / self.rate).tan();
                let res = 0.9; // 1/Q
                let mut out = x;
                for ch in 0..2 {
                    let (low, high) = self.svf[ch].run(x[ch], g, res);
                    let wet = if lp { low } else { high };
                    out[ch] = x[ch] + (wet - x[ch]) * m;
                }
                out
            }
            Fx::Flanger => {
                let len = self.flange.len();
                self.lfo = (self.lfo + 0.25 / self.rate) % 1.0;
                let delay = (0.0005 + 0.0045 * (0.5 + 0.5 * (self.lfo * TAU).sin())) * self.rate;
                let mut out = x;
                for ch in 0..2 {
                    let pos = self.flange_pos as f32 - delay;
                    let i = pos.floor();
                    let f = pos - i;
                    let i0 = (i as isize).rem_euclid(len as isize) as usize;
                    let y = self.flange[i0][ch] * (1.0 - f) + self.flange[(i0 + 1) % len][ch] * f;
                    self.flange[self.flange_pos][ch] = x[ch] + y * 0.7 * a;
                    out[ch] = x[ch] + y * m * (0.4 + 0.6 * a);
                }
                self.flange_pos = (self.flange_pos + 1) % len;
                out
            }
            Fx::Crush => {
                let bits = 12.0 - 9.0 * a;
                let steps = 2f32.powf(bits);
                let hold = 1.0 + a * 14.0;
                self.hold_n += 1.0;
                if self.hold_n >= hold {
                    self.hold_n = 0.0;
                    self.hold = [
                        (x[0] * steps).round() / steps,
                        (x[1] * steps).round() / steps,
                    ];
                }
                [
                    x[0] + (self.hold[0] - x[0]) * m,
                    x[1] + (self.hold[1] - x[1]) * m,
                ]
            }
            Fx::Roll => {
                let idx =
                    ((a * Fx::ROLL_BEATS.len() as f32) as usize).min(Fx::ROLL_BEATS.len() - 1);
                let len = ((self.beat() * Fx::ROLL_BEATS[idx]) as usize).clamp(64, self.roll.len());
                if self.active && !self.roll_on {
                    self.roll_on = true;
                    self.roll_rec = 0;
                    self.roll_play = 0;
                }
                if !self.roll_on {
                    return x;
                }
                if self.roll_rec < len {
                    // first pass: record the slice while it plays through
                    self.roll[self.roll_rec] = x;
                    self.roll_rec += 1;
                    x
                } else {
                    let y = self.roll[self.roll_play % len];
                    self.roll_play = (self.roll_play + 1) % len;
                    // short fade at the loop seam against clicks
                    let edge = (self.roll_play.min(len - self.roll_play) as f32 / 64.0).min(1.0);
                    let y = [y[0] * edge, y[1] * edge];
                    [x[0] + (y[0] - x[0]) * m, x[1] + (y[1] - x[1]) * m]
                }
            }
            Fx::Gate => {
                // 1/16 notes, the strip sets the depth
                self.gate_phase = (self.gate_phase + self.bpm / 60.0 * 4.0 / self.rate) % 1.0;
                let target = if self.gate_phase < 0.5 {
                    1.0
                } else {
                    1.0 - (0.3 + 0.7 * a) * m
                };
                self.gate_gain += (target - self.gate_gain) * 0.01;
                [x[0] * self.gate_gain, x[1] * self.gate_gain]
            }
        }
    }
}

/// The DJ build-up on the Mod strip: touching it loops the slice you are
/// playing, sliding right shortens the loop (1/4 down to 1/64 note) so it
/// speeds up, and a rising high-pass adds tension. Releasing returns to the
/// mix. With `snap` the loop lengths are musical divisions; without it the
/// length follows the strip smoothly, like a riser.
pub struct BuildRoll {
    rate: f32,
    bpm: f32,
    /// Ring buffer of the input. It keeps running while the roll is off, so
    /// there is always audio from just before the touch to crossfade with.
    hist: Vec<[f32; 2]>,
    write: usize,
    /// Ring position where the looped slice starts.
    start: usize,
    /// Samples recorded since the touch.
    rec: usize,
    play: usize,
    /// Length of the repeat that is playing (0 = first pass, still
    /// recording); changes only at a loop start.
    cur_len: usize,
    active: bool,
    amount: f32,
    snap: bool,
    mix: f32,
    hp_y: [f32; 2],
    hp_x: [f32; 2],
}

impl BuildRoll {
    /// Loop lengths in beats, from slow to fast.
    pub const DIVS: [(f32, &'static str); 5] = [
        (1.0, "1/4"),
        (0.5, "1/8"),
        (0.25, "1/16"),
        (0.125, "1/32"),
        (0.0625, "1/64"),
    ];

    pub fn division(amount: f32) -> usize {
        ((amount * Self::DIVS.len() as f32) as usize).min(Self::DIVS.len() - 1)
    }

    /// Loop length in beats for a strip position.
    pub fn beats(amount: f32, snap: bool) -> f32 {
        if snap {
            Self::DIVS[Self::division(amount)].0
        } else {
            2f32.powf(-4.0 * amount.clamp(0.0, 1.0))
        }
    }

    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            bpm: 120.0,
            hist: vec![[0.0; 2]; (rate * 4.0) as usize],
            write: 0,
            start: 0,
            rec: 0,
            play: 0,
            cur_len: 0,
            active: false,
            amount: 0.0,
            snap: true,
            mix: 0.0,
            hp_y: [0.0; 2],
            hp_x: [0.0; 2],
        }
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 300.0);
    }

    pub fn set(&mut self, active: bool, amount: f32, snap: bool) {
        if active && !self.active {
            // a new roll starts from the moment of the touch
            self.start = self.write;
            self.rec = 0;
            self.play = 0;
            self.cur_len = 0;
        }
        self.active = active;
        self.amount = amount.clamp(0.0, 1.0);
        self.snap = snap;
    }

    fn at(&self, i: isize) -> [f32; 2] {
        let n = self.hist.len() as isize;
        self.hist[(self.start as isize + i).rem_euclid(n) as usize]
    }

    fn blend(a: [f32; 2], b: [f32; 2], w: f32) -> [f32; 2] {
        [a[0] * (1.0 - w) + b[0] * w, a[1] * (1.0 - w) + b[1] * w]
    }

    pub fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let target = if self.active { 1.0 } else { 0.0 };
        // gentle engage / release (~15 ms) instead of a hard switch
        self.mix += (target - self.mix) * (1.0 / (0.015 * self.rate)).min(1.0);
        if (target - self.mix).abs() < 1e-3 {
            self.mix = target;
        }
        let looping = self.cur_len > 0;
        if !looping {
            let n = self.hist.len();
            self.hist[self.write] = x;
            self.write = (self.write + 1) % n;
        }
        if self.mix < 1e-4 {
            self.cur_len = 0;
            self.hp_x = x;
            self.hp_y = [0.0; 2];
            return x;
        }
        let beat = 60.0 / self.bpm * self.rate;
        let max = self.hist.len() / 2;
        let want = ((beat * Self::beats(self.amount, self.snap)) as usize).clamp(256, max);
        // seam crossfade: the end of each repeat fades into the audio from
        // just before the loop start, which flows straight into the start
        let xf_of = |len: usize, rate: f32| (len as f32 * 0.25).min(0.006 * rate).max(16.0);
        let raised = |w: f32| 0.5 - 0.5 * (std::f32::consts::PI * w.clamp(0.0, 1.0)).cos();
        let y = if !looping {
            // first pass: the live input, being recorded
            let p = self.rec as isize;
            self.rec += 1;
            let xf = xf_of(want, self.rate);
            let from_end = want as f32 - p as f32;
            let y = if from_end <= xf {
                Self::blend(x, self.at(p - want as isize), raised(1.0 - from_end / xf))
            } else {
                x
            };
            if self.rec >= want {
                self.cur_len = want;
                self.play = 0;
            }
            y
        } else {
            if self.play >= self.cur_len {
                // next repeat: only now pick up a new length
                self.play = 0;
                self.cur_len = want.min(self.rec);
            }
            let p = self.play as isize;
            self.play += 1;
            let len = self.cur_len as isize;
            let xf = xf_of(self.cur_len, self.rate);
            let from_end = (len - p) as f32;
            let head = self.at(p);
            if from_end <= xf {
                Self::blend(head, self.at(p - len), raised(1.0 - from_end / xf))
            } else {
                head
            }
        };
        // rising high-pass for the build-up
        let cutoff = 20.0 + 600.0 * self.amount * self.amount;
        let rc = 1.0 / (TAU * cutoff);
        let a = rc / (rc + 1.0 / self.rate);
        let mut out = [0.0; 2];
        for ch in 0..2 {
            self.hp_y[ch] = a * (self.hp_y[ch] + y[ch] - self.hp_x[ch]);
            self.hp_x[ch] = y[ch];
            out[ch] = x[ch] + (self.hp_y[ch] - x[ch]) * self.mix;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(fx: Fx, amount: f32) -> f32 {
        let mut r = FxRack::new(48_000.0);
        r.set(fx, true, amount);
        let mut peak = 0.0f32;
        for i in 0..48_000 {
            let x = (i as f32 * 0.05).sin() * 0.5;
            let y = r.process([x, x]);
            assert!(y[0].is_finite() && y[1].is_finite(), "{fx:?}");
            peak = peak.max(y[0].abs());
        }
        peak
    }

    #[test]
    fn every_effect_is_stable() {
        for fx in Fx::ALL {
            for a in [0.0, 0.5, 1.0] {
                let p = run(fx, a);
                assert!(p < 4.0, "{fx:?} {a} peak {p}");
            }
        }
    }

    #[test]
    fn build_roll_repeats_the_slice() {
        let mut b = BuildRoll::new(48_000.0);
        b.set(true, 1.0, true); // 1/64 note at 120 BPM = 1/16 beat = 1500 samples
        let input: Vec<f32> = (0..12000)
            .map(|i| ((i * 7919) % 1000) as f32 / 1000.0 - 0.5)
            .collect();
        let out: Vec<f32> = input.iter().map(|x| b.process([*x, *x])[0]).collect();
        // after the first pass the output repeats with the loop length
        for i in 7000..8400 {
            assert!((out[i] - out[i + 1500]).abs() < 1e-3, "{i}");
        }
        b.set(false, 1.0, true);
        for _ in 0..8000 {
            b.process([0.3, 0.3]);
        }
        assert!((b.process([0.3, 0.3])[0] - 0.3).abs() < 1e-3);
    }

    #[test]
    fn build_roll_has_no_clicks() {
        // a steady tone through the roll: no sample-to-sample jump bigger
        // than the tone itself can make
        for snap in [true, false] {
            let mut b = BuildRoll::new(48_000.0);
            let mut prev = 0.0f32;
            let mut worst = 0.0f32;
            for i in 0..96_000 {
                let amount = (i as f32 / 96_000.0).min(1.0);
                b.set(true, amount, snap);
                let x = (i as f32 * 440.0 / 48_000.0 * TAU).sin() * 0.5;
                let y = b.process([x, x])[0];
                if i > 0 {
                    worst = worst.max((y - prev).abs());
                }
                prev = y;
            }
            // a 440 Hz sine at 0.5 moves at most ~0.029 per sample
            assert!(worst < 0.06, "snap {snap}: jump {worst}");
        }
    }

    #[test]
    fn low_pass_end_removes_highs() {
        let mut r = FxRack::new(48_000.0);
        r.set(Fx::Filter, true, 0.0);
        let mut e = 0.0;
        for i in 0..48_000 {
            let x = if i % 2 == 0 { 0.5 } else { -0.5 }; // Nyquist tone
            let y = r.process([x, x]);
            if i > 24_000 {
                e += y[0].abs();
            }
        }
        assert!(e / 24_000.0 < 0.01);
    }
}
