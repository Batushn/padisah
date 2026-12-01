//! Built-in instruments for the Keyboard and Chords pad modes. Small
//! synthesised instruments, so they work everywhere and need no sample
//! files. Mono instruments (violin, cello, lead, bass) glide between notes,
//! and every instrument follows the touch strip slide.
//!
//! Voices are allocated up front: `process` never allocates.

use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Instrument {
    Piano,
    #[serde(alias = "epiano")]
    EPiano,
    #[serde(alias = "strings")]
    Violin,
    Cello,
    Lead,
    Bass,
    Organ,
    Pluck,
    Bells,
    Pad,
}

impl Instrument {
    pub const ALL: [Instrument; 10] = [
        Instrument::Piano,
        Instrument::EPiano,
        Instrument::Violin,
        Instrument::Cello,
        Instrument::Lead,
        Instrument::Bass,
        Instrument::Organ,
        Instrument::Pluck,
        Instrument::Bells,
        Instrument::Pad,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Instrument::Piano => "Piano",
            Instrument::EPiano => "E-Piano",
            Instrument::Violin => "Violin",
            Instrument::Cello => "Cello",
            Instrument::Lead => "Lead",
            Instrument::Bass => "Bass",
            Instrument::Organ => "Organ",
            Instrument::Pluck => "Pluck",
            Instrument::Bells => "Bells",
            Instrument::Pad => "Pad",
        }
    }

    pub fn next(self) -> Instrument {
        let i = Instrument::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Instrument::ALL[(i + 1) % Instrument::ALL.len()]
    }

    /// Mono instruments play one note at a time and glide between notes.
    pub fn mono(self) -> bool {
        matches!(
            self,
            Instrument::Violin | Instrument::Cello | Instrument::Lead | Instrument::Bass
        )
    }

    fn bowed(self) -> bool {
        matches!(self, Instrument::Violin | Instrument::Cello)
    }

    /// (attack s, release s)
    fn envelope(self) -> (f32, f32) {
        match self {
            Instrument::Piano => (0.001, 0.18),
            Instrument::EPiano => (0.001, 0.3),
            Instrument::Violin => (0.09, 0.3),
            Instrument::Cello => (0.12, 0.4),
            Instrument::Lead => (0.005, 0.12),
            Instrument::Bass => (0.003, 0.08),
            Instrument::Organ => (0.006, 0.06),
            Instrument::Pluck => (0.001, 0.15),
            Instrument::Bells => (0.001, 0.8),
            Instrument::Pad => (0.6, 1.2),
        }
    }

    fn glide_secs(self) -> f32 {
        match self {
            Instrument::Violin => 0.08,
            Instrument::Cello => 0.1,
            Instrument::Lead => 0.06,
            Instrument::Bass => 0.05,
            _ => 0.0,
        }
    }
}

const VOICES: usize = 16;
const KS_LEN: usize = 4096;
/// Piano partials per string.
const PARTIALS: usize = 12;

/// Zero-delay-feedback state-variable filter, used as a resonant band-pass
/// for the violin body.
#[derive(Default, Clone, Copy)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn band(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v1
    }
}

struct Voice {
    on: bool,
    key: u32,
    note: f32,
    target: f32,
    vel: f32,
    pressure: f32,
    env: f32,
    released: bool,
    t: f32,
    phase: [f32; 16],
    lp: [f32; 2],
    /// Piano: per-partial amplitude of the fast and slow decay stage and
    /// their per-sample multipliers (computed once at note-on).
    amp_fast: [f32; PARTIALS],
    amp_slow: [f32; PARTIALS],
    k_fast: [f32; PARTIALS],
    k_slow: [f32; PARTIALS],
    body: [Svf; 3],
    /// Finger vibrato from pad pressure: a volume wobble, -1..1 (target and smoothed).
    finger: f32,
    finger_s: f32,
    ks: Vec<f32>,
    ks_len: usize,
    ks_pos: usize,
}

impl Voice {
    fn blank(ks: Vec<f32>) -> Self {
        Self {
            on: false,
            key: 0,
            note: 60.0,
            target: 60.0,
            vel: 0.0,
            pressure: 0.0,
            env: 0.0,
            released: false,
            t: 0.0,
            phase: [0.0; 16],
            lp: [0.0; 2],
            amp_fast: [0.0; PARTIALS],
            amp_slow: [0.0; PARTIALS],
            k_fast: [1.0; PARTIALS],
            k_slow: [1.0; PARTIALS],
            body: [Svf::default(); 3],
            finger: 0.0,
            finger_s: 0.0,
            ks,
            ks_len: 1,
            ks_pos: 0,
        }
    }
}

pub struct Synth {
    rate: f32,
    inst: Instrument,
    voices: Vec<Voice>,
    /// Held keys of a mono instrument, last = sounding.
    stack: Vec<(u32, f32)>,
    slide: f32,
    slide_s: f32,
    /// Pitch bend from the mixer, semitones.
    bend: f32,
    seed: u32,
}

fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// Band-limited sawtooth, phase 0..1.
fn saw(phase: f32, dt: f32) -> f32 {
    2.0 * phase - 1.0 - poly_blep(phase, dt)
}

fn freq_of(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

impl Synth {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            inst: Instrument::Piano,
            voices: (0..VOICES)
                .map(|_| Voice::blank(vec![0.0; KS_LEN]))
                .collect(),
            stack: Vec::with_capacity(32),
            slide: 0.0,
            slide_s: 0.0,
            bend: 0.0,
            seed: 0x2545_F491,
        }
    }

    fn noise(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    pub fn set_instrument(&mut self, inst: Instrument) {
        if inst != self.inst {
            self.all_off();
            self.inst = inst;
        }
    }

    pub fn all_off(&mut self) {
        self.stack.clear();
        for v in &mut self.voices {
            v.released = true;
        }
    }

    /// Pitch offset in semitones for every sounding note.
    pub fn set_slide(&mut self, semitones: f32) {
        self.slide = semitones.clamp(-24.0, 24.0);
    }

    pub fn set_bend(&mut self, semitones: f32) {
        self.bend = semitones;
    }

    pub fn note_on(&mut self, key: u32, note: f32, vel: f32) {
        let vel = vel.clamp(0.05, 1.0);
        if self.inst.mono() {
            self.stack.retain(|(k, _)| *k != key);
            self.stack.push((key, note));
            if let Some(v) = self.voices.iter_mut().find(|v| v.on && !v.released) {
                // legato: glide to the new note without restarting
                v.key = key;
                v.target = note;
                v.vel = v.vel.max(vel);
                return;
            }
        }
        let idx = self
            .voices
            .iter()
            .position(|v| v.on && v.key == key)
            .or_else(|| self.voices.iter().position(|v| !v.on))
            .unwrap_or_else(|| {
                (0..VOICES)
                    .max_by(|a, b| self.voices[*a].t.total_cmp(&self.voices[*b].t))
                    .unwrap()
            });
        let rate = self.rate;
        let freq = freq_of(note);
        let mut noise = [0.0f32; KS_LEN];
        let ks_len = ((rate / freq) as usize).clamp(2, KS_LEN);
        if self.inst == Instrument::Pluck {
            for n in noise.iter_mut().take(ks_len) {
                *n = self.noise() * vel;
            }
        }
        let v = &mut self.voices[idx];
        *v = Voice::blank(std::mem::take(&mut v.ks));
        v.on = true;
        v.key = key;
        v.note = note;
        v.target = note;
        v.vel = vel;
        if self.inst == Instrument::Pluck {
            v.ks[..ks_len].copy_from_slice(&noise[..ks_len]);
            v.ks_len = ks_len;
        }
        if self.inst == Instrument::Piano {
            // Partials: brighter with velocity, with the gap a hammer at 1/8
            // of the string leaves, each with a prompt and a slow decay.
            // Low notes ring longer than high ones.
            let sustain = (262.0 / freq).powf(0.45);
            for h in 0..PARTIALS {
                let hf = (h + 1) as f32;
                let tilt = hf.powf(-(1.5 - 0.7 * vel));
                let hammer = (PI * hf * 0.125).sin().abs().max(0.15);
                let a = tilt * hammer;
                let d = (0.9 + 0.55 * hf.powf(1.25)) / sustain;
                v.amp_fast[h] = a * 0.6;
                v.amp_slow[h] = a * 0.4;
                v.k_fast[h] = (-d * 2.2 / rate).exp();
                v.k_slow[h] = (-d * 0.22 / rate).exp();
            }
        }
    }

    pub fn note_off(&mut self, key: u32) {
        if self.inst.mono() {
            self.stack.retain(|(k, _)| *k != key);
            if let Some(v) = self
                .voices
                .iter_mut()
                .find(|v| v.on && !v.released && v.key == key)
            {
                match self.stack.last() {
                    Some(&(k, n)) => {
                        v.key = k;
                        v.target = n;
                    }
                    None => v.released = true,
                }
            }
            return;
        }
        for v in self.voices.iter_mut().filter(|v| v.on && v.key == key) {
            v.released = true;
        }
    }

    /// Volume wobble from the player's finger on the pad (-1..1). It moves
    /// the loudness only, never the pitch.
    pub fn finger_vibrato(&mut self, key: u32, amount: f32) {
        for v in self.voices.iter_mut().filter(|v| v.on && v.key == key) {
            v.finger = amount.clamp(-1.0, 1.0);
        }
    }

    pub fn pressure(&mut self, key: u32, p: f32) {
        for v in self.voices.iter_mut().filter(|v| v.on && v.key == key) {
            v.pressure = p.clamp(0.0, 1.0);
        }
    }

    pub fn process(&mut self) -> f32 {
        let rate = self.rate;
        let inst = self.inst;
        self.slide_s += (self.slide - self.slide_s) * (1.0 / (0.01 * rate)).min(1.0);
        let (attack, release) = inst.envelope();
        let glide = inst.glide_secs();
        let glide_k = if glide > 0.0 {
            1.0 / (glide * rate)
        } else {
            1.0
        };
        let shift = self.slide_s + self.bend;
        let mut out = 0.0;
        // noise is drawn up front: one value per voice and sample
        let mut noise = [0.0f32; VOICES];
        if inst.bowed() || inst == Instrument::Piano {
            for n in noise.iter_mut() {
                *n = self.noise();
            }
        }
        for (vi, v) in self.voices.iter_mut().enumerate().filter(|(_, v)| v.on) {
            v.t += 1.0 / rate;
            let gap = v.target - v.note;
            // exponential glide, snapped once inaudibly close (f32 would stall)
            v.note = if gap.abs() < 0.02 {
                v.target
            } else {
                v.note + gap * glide_k.min(1.0)
            };
            if v.released {
                v.env -= 1.0 / (release * rate);
                if v.env <= 0.0 {
                    v.on = false;
                    continue;
                }
            } else {
                v.env = (v.env + 1.0 / (attack * rate)).min(1.0);
            }
            // pressure reports come ~50 times a second: smooth them (~12 ms)
            v.finger_s += (v.finger - v.finger_s) * (1.0 / (0.012 * rate)).min(1.0);
            // the pitch moves only with the strip, bend and legato glides
            let freq = freq_of(v.note + shift);
            let dt = (freq / rate).min(0.45);
            let s = match inst {
                Instrument::Piano => {
                    let mut s = 0.0;
                    for h in 0..PARTIALS {
                        let hf = (h + 1) as f32;
                        // stiff strings: partials sit slightly sharp
                        let stretch = hf * (1.0 + 0.00035 * hf * hf);
                        v.amp_fast[h] *= v.k_fast[h];
                        v.amp_slow[h] *= v.k_slow[h];
                        if freq * stretch < rate * 0.45 {
                            let ph = &mut v.phase[h];
                            *ph = (*ph + dt * stretch) % 1.0;
                            s += (*ph * TAU).sin() * (v.amp_fast[h] + v.amp_slow[h]);
                        }
                    }
                    // a second, slightly detuned string on the lowest partials
                    for h in 0..3 {
                        let hf = (h + 1) as f32;
                        let ph = &mut v.phase[PARTIALS + h];
                        *ph = (*ph + dt * hf * 1.0009) % 1.0;
                        s += (*ph * TAU).sin() * (v.amp_fast[h] + v.amp_slow[h]) * 0.6;
                    }
                    // hammer thump
                    let thump = noise[vi] * v.vel * (-v.t * 220.0).exp();
                    v.lp[0] += (thump - v.lp[0]) * 0.15;
                    s * 0.55 + v.lp[0] * 0.5
                }
                Instrument::EPiano => {
                    // FM tine: bark on hard hits, mellow sustain
                    v.phase[0] = (v.phase[0] + dt) % 1.0;
                    v.phase[1] = (v.phase[1] + dt) % 1.0;
                    v.phase[2] = (v.phase[2] + dt * 14.0).fract();
                    let index = 0.25 + 1.6 * v.vel * (-v.t * 2.5).exp();
                    let m = (v.phase[1] * TAU).sin() * index;
                    let body = (v.phase[0] * TAU + m).sin()
                        * (0.6 * (-v.t * 0.9).exp() + 0.4 * (-v.t * 0.25).exp());
                    let tine = if freq * 14.0 < rate * 0.45 {
                        (v.phase[2] * TAU).sin() * 0.25 * v.vel * (-v.t * 18.0).exp()
                    } else {
                        0.0
                    };
                    (body + tine) * 0.8
                }
                Instrument::Violin | Instrument::Cello => {
                    // bowed string: two slightly detuned saws + bow noise,
                    // shaped by three body resonances
                    v.phase[0] = (v.phase[0] + dt) % 1.0;
                    v.phase[1] = (v.phase[1] + dt * 1.0015) % 1.0;
                    let bow = 0.5 * v.vel + 0.5 * v.pressure;
                    let raw = (saw(v.phase[0], dt) + saw(v.phase[1], dt * 1.0015)) * 0.5
                        + noise[vi] * (0.04 + 0.08 * (-v.t * 12.0).exp()) * (0.5 + bow);
                    let bodies: [(f32, f32, f32); 3] = if inst == Instrument::Violin {
                        [(290.0, 0.35, 0.9), (720.0, 0.3, 0.7), (2900.0, 0.6, 1.0)]
                    } else {
                        [(110.0, 0.35, 1.0), (360.0, 0.3, 0.8), (1500.0, 0.6, 0.6)]
                    };
                    let mut s = raw * 0.15;
                    for (i, (hz, k, w)) in bodies.into_iter().enumerate() {
                        let g = (PI * hz / rate).tan();
                        s += v.body[i].band(raw, g, k) * w;
                    }
                    let cut = (2500.0 + 4500.0 * bow) / rate;
                    v.lp[0] += (s - v.lp[0]) * (cut * TAU).min(1.0);
                    v.lp[0] * (0.55 + 0.35 * v.pressure)
                }
                Instrument::Lead => {
                    v.phase[0] = (v.phase[0] + dt) % 1.0;
                    v.phase[1] = (v.phase[1] + dt * 1.006) % 1.0;
                    let raw = (saw(v.phase[0], dt) + saw(v.phase[1], dt * 1.006)) * 0.5;
                    v.lp[0] += (raw - v.lp[0]) * (3500.0 / rate * TAU).min(1.0);
                    v.lp[0] * 0.8
                }
                Instrument::Bass => {
                    v.phase[0] = (v.phase[0] + dt) % 1.0;
                    v.phase[1] = (v.phase[1] + dt * 0.5) % 1.0;
                    let raw = saw(v.phase[0], dt) * 0.6 + (v.phase[1] * TAU).sin();
                    let cut = (180.0 + 2200.0 * v.vel * (-v.t * 6.0).exp()) / rate;
                    v.lp[0] += (raw - v.lp[0]) * (cut * TAU).min(1.0);
                    v.lp[0]
                }
                Instrument::Organ => {
                    let mut s = 0.0;
                    let stops = [(0.5, 0.5), (1.0, 1.0), (2.0, 0.6), (3.0, 0.35), (4.0, 0.25)];
                    for (i, (ratio, w)) in stops.into_iter().enumerate() {
                        let ph = &mut v.phase[i];
                        *ph = (*ph + dt * ratio) % 1.0;
                        if freq * ratio < rate * 0.45 {
                            s += (*ph * TAU).sin() * w;
                        }
                    }
                    s * 0.3
                }
                Instrument::Pluck => {
                    // Karplus-Strong; the strip slide does not retune a plucked string
                    let n = v.ks_len;
                    let a = v.ks[v.ks_pos];
                    let b = v.ks[(v.ks_pos + 1) % n];
                    v.ks[v.ks_pos] = (a + b) * 0.5 * 0.996;
                    v.ks_pos = (v.ks_pos + 1) % n;
                    a * 1.2
                }
                Instrument::Bells => {
                    v.phase[0] = (v.phase[0] + dt) % 1.0;
                    v.phase[1] = (v.phase[1] + dt * 3.5) % 1.0;
                    let index = 0.5 + 3.5 * v.vel * (-v.t * 3.0).exp();
                    let m = (v.phase[1] * TAU).sin() * index;
                    (v.phase[0] * TAU + m).sin() * (-v.t * 1.6).exp()
                }
                Instrument::Pad => {
                    let mut raw = 0.0;
                    for (i, d) in [1.0, 1.004, 0.996].iter().enumerate() {
                        v.phase[i] = (v.phase[i] + dt * d) % 1.0;
                        raw += saw(v.phase[i], dt * d);
                    }
                    v.lp[0] += (raw / 3.0 - v.lp[0]) * (1600.0 / rate * TAU).min(1.0);
                    v.lp[0]
                }
            };
            // finger vibrato: up to about ±50 % volume
            let tremolo = (1.0 + 0.5 * v.finger_s).max(0.0);
            out += s * v.env * (0.35 + 0.65 * v.vel) * tremolo;
        }
        out * 0.26
    }
}

pub fn note_name(n: i32) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[n.rem_euclid(12) as usize], n.div_euclid(12) - 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    Chromatic,
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    HarmonicMinor,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
}

impl Scale {
    pub const ALL: [Scale; 11] = [
        Scale::Major,
        Scale::Minor,
        Scale::Dorian,
        Scale::Phrygian,
        Scale::Lydian,
        Scale::Mixolydian,
        Scale::HarmonicMinor,
        Scale::MajorPentatonic,
        Scale::MinorPentatonic,
        Scale::Blues,
        Scale::Chromatic,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Scale::Chromatic => "Chromatic",
            Scale::Major => "Major",
            Scale::Minor => "Minor",
            Scale::Dorian => "Dorian",
            Scale::Phrygian => "Phrygian",
            Scale::Lydian => "Lydian",
            Scale::Mixolydian => "Mixolydian",
            Scale::HarmonicMinor => "Harmonic minor",
            Scale::MajorPentatonic => "Major pentatonic",
            Scale::MinorPentatonic => "Minor pentatonic",
            Scale::Blues => "Blues",
        }
    }

    /// Short name for the 128x32 display.
    pub fn short(self) -> &'static str {
        match self {
            Scale::Chromatic => "CHROM",
            Scale::Major => "MAJ",
            Scale::Minor => "MIN",
            Scale::Dorian => "DOR",
            Scale::Phrygian => "PHRY",
            Scale::Lydian => "LYD",
            Scale::Mixolydian => "MIXO",
            Scale::HarmonicMinor => "HMIN",
            Scale::MajorPentatonic => "PENTA",
            Scale::MinorPentatonic => "MPENT",
            Scale::Blues => "BLUES",
        }
    }

    pub fn steps(self) -> &'static [i32] {
        match self {
            Scale::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Scale::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Scale::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Scale::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Scale::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Scale::MajorPentatonic => &[0, 2, 4, 7, 9],
            Scale::MinorPentatonic => &[0, 3, 5, 7, 10],
            Scale::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }

    pub fn next(self) -> Scale {
        let i = Scale::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Scale::ALL[(i + 1) % Scale::ALL.len()]
    }

    /// Note of a scale degree (0 = root), climbing octaves.
    pub fn note(self, base: i32, root: i32, degree: usize) -> i32 {
        let st = self.steps();
        base + root + st[degree % st.len()] + 12 * (degree / st.len()) as i32
    }
}

pub const KEYS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Chords mode: pad N plays the triad built on scale degree N (degrees N,
/// N+2 and N+4 of the scale), so a 7-note scale gives its diatonic chords
/// and pad 8 starts again an octave up. The chromatic scale uses major.
pub fn chord(base: i32, root: i32, scale: Scale, pad: usize) -> ([i32; 3], String) {
    let scale = if scale == Scale::Chromatic {
        Scale::Major
    } else {
        scale
    };
    let notes = [
        scale.note(base, root, pad),
        scale.note(base, root, pad + 2),
        scale.note(base, root, pad + 4),
    ];
    let kind = match (notes[1] - notes[0], notes[2] - notes[0]) {
        (4, 7) => "",
        (3, 7) => "m",
        (3, 6) => "dim",
        (4, 8) => "aug",
        (2, 7) => "sus2",
        (5, 7) => "sus4",
        (4, 9) => "6",
        (3, 8) => "m#5",
        (5, 10) => "sus4/7",
        (_, _) => "*",
    };
    (
        notes,
        format!("{}{kind}", KEYS[notes[0].rem_euclid(12) as usize]),
    )
}

impl Instrument {
    /// Touch strip colour of the instrument.
    pub fn color(self) -> &'static str {
        match self {
            Instrument::Piano => "#ffffff",
            Instrument::EPiano => "#00e5ff",
            Instrument::Violin => "#ff2d55",
            Instrument::Cello => "#9a4dff",
            Instrument::Lead => "#ff2bd6",
            Instrument::Bass => "#2f6bff",
            Instrument::Organ => "#00ffa3",
            Instrument::Pluck => "#dcff2a",
            Instrument::Bells => "#00ffff",
            Instrument::Pad => "#7a5cff",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_instrument_sounds_and_stays_finite() {
        for inst in Instrument::ALL {
            let mut s = Synth::new(48_000.0);
            s.set_instrument(inst);
            s.note_on(1, 60.0, 0.8);
            s.note_on(2, 64.0, 0.8);
            let mut peak = 0.0f32;
            for i in 0..48_000 {
                if i == 24_000 {
                    s.set_slide(2.0);
                    s.note_off(1);
                    s.note_off(2);
                }
                let y = s.process();
                assert!(y.is_finite(), "{inst:?}");
                peak = peak.max(y.abs());
            }
            assert!(peak > 0.01 && peak < 2.0, "{inst:?} peak {peak}");
        }
    }

    #[test]
    fn no_dc_offset() {
        for inst in Instrument::ALL {
            let mut s = Synth::new(48_000.0);
            s.set_instrument(inst);
            for k in 0..4 {
                s.note_on(k, 48.0 + k as f32 * 3.0, 0.8);
            }
            let mean: f64 = (0..48_000).map(|_| s.process() as f64).sum::<f64>() / 48_000.0;
            assert!(mean.abs() < 0.01, "{inst:?} mean {mean}");
        }
    }

    #[test]
    fn mono_instruments_glide_and_fall_back() {
        let mut s = Synth::new(48_000.0);
        s.set_instrument(Instrument::Violin);
        s.note_on(1, 60.0, 0.8);
        s.note_on(2, 67.0, 0.8);
        assert_eq!(s.voices.iter().filter(|v| v.on).count(), 1);
        for _ in 0..48_000 {
            s.process();
        }
        let v = s.voices.iter().find(|v| v.on).unwrap();
        assert!(
            (v.note - 67.0).abs() < 0.01,
            "note {} target {}",
            v.note,
            v.target
        );
        s.note_off(2);
        assert_eq!(s.voices.iter().find(|v| v.on).unwrap().target, 60.0);
    }

    #[test]
    fn chords_follow_the_scale() {
        assert_eq!(
            chord(48, 0, Scale::Major, 0),
            ([48, 52, 55], "C".to_string())
        );
        assert_eq!(
            chord(48, 0, Scale::Major, 1),
            ([50, 53, 57], "Dm".to_string())
        );
        assert_eq!(
            chord(48, 0, Scale::Major, 6),
            ([59, 62, 65], "Bdim".to_string())
        );
        assert_eq!(chord(48, 0, Scale::Major, 7).0[0], 60);
        // A minor: Am, Bdim, C ...
        assert_eq!(chord(48, 9, Scale::Minor, 0).1, "Am");
        assert_eq!(chord(48, 9, Scale::Minor, 1).1, "Bdim");
        assert_eq!(chord(48, 9, Scale::Minor, 2).1, "C");
        // the keyboard climbs the scale
        assert_eq!(Scale::MinorPentatonic.note(48, 0, 5), 60);
        assert_eq!(Scale::Chromatic.note(48, 0, 13), 61);
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// `cargo test --release -- --ignored --nocapture synth_cost`
    #[test]
    #[ignore]
    fn synth_cost() {
        for inst in Instrument::ALL {
            let mut s = Synth::new(48_000.0);
            s.set_instrument(inst);
            for k in 0..16 {
                s.note_on(k, 48.0 + k as f32, 0.8);
            }
            let t = std::time::Instant::now();
            let mut acc = 0.0;
            for _ in 0..48_000 {
                acc += s.process();
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!(
                "{:8} 16 voices: {:6.1} ms per second of audio ({:.1}% of one core) {acc:.0}",
                inst.label(),
                ms,
                ms / 10.0
            );
        }
    }
}
