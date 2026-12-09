//! The mixer: a master track and 16 insert tracks, FL Studio style.
//!
//! Every sound is routed to a track: pads through their group (or their own
//! override), instruments through the Keys route. Each track has a volume,
//! pan, mute/solo and up to [`SLOTS`] effect slots that host Padisah FX effects.
//! Inserts feed the master. Effect latency is compensated: every insert
//! reaches the master as late as the slowest one, so nothing drifts.
//!
//! [`MixerState`] is what is saved and edited; the audio thread runs a
//! [`Bus`] that the engine keeps in sync through [`MixCmd`]s.

use padisah_fx_dsp::effect::{Effect, EffectInfo};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Master + 16 inserts.
pub const TRACKS: usize = 17;
pub const INSERTS: usize = TRACKS - 1;
pub const SLOTS: usize = 8;
pub const MASTER: u8 = 0;
/// Longest effect chain latency the delay compensation covers.
const MAX_PDC: usize = 8192;

/// Effects that can go into a slot.
pub fn effects() -> &'static [&'static EffectInfo] {
    static ALL: [&EffectInfo; 6] = [
        &padisah_saturator::dsp::effect::INFO,
        &padisah_reverb::dsp::effect::INFO,
        &padisah_delay::dsp::effect::INFO,
        &padisah_compressor::dsp::effect::INFO,
        &padisah_eq::dsp::effect::INFO,
        &padisah_limiter::dsp::effect::INFO,
    ];
    &ALL
}

pub fn effect_info(id: &str) -> Option<&'static EffectInfo> {
    effects().iter().copied().find(|e| e.id == id)
}

/// An effect's mascot, for its poster in the mixer.
pub fn mascot(id: &str) -> Option<&'static padisah_fx_art::Mascot> {
    match id {
        "saturator" => Some(&padisah_saturator::pep::MASCOT),
        "reverb" => Some(&padisah_reverb::puff::MASCOT),
        "delay" => Some(&padisah_delay::snail::MASCOT),
        "compressor" => Some(&padisah_compressor::squeeze::MASCOT),
        "eq" => Some(&padisah_eq::trill::MASCOT),
        "limiter" => Some(&padisah_limiter::brick::MASCOT),
        _ => None,
    }
}

/// The mascot's switch and character setting from a slot's settings
/// and variant (the Reverb's Freeze and Era; the Delay's Hold, Feedback and
/// Twist; the Compressor's Smash, Colour and character; the EQ's high shelf,
/// low shelf and character; the Limiter's true peak and character).
pub fn mascot_traits(slot: &Slot) -> (bool, f32, u8) {
    match slot.effect.as_str() {
        "reverb" => (slot.value("freeze", 0.0) >= 0.5, slot.value("era", 0.0) / 3.0, 0),
        "delay" => (
            slot.value("hold", 0.0) >= 0.5,
            (slot.value("feedback", 0.45) / 1.1).clamp(0.0, 1.0),
            slot.value("twist", 0.0).round().clamp(0.0, 4.0) as u8,
        ),
        "compressor" => (
            slot.value("smash", 0.0) >= 0.5,
            slot.value("colour", 0.0).clamp(0.0, 1.0),
            slot.value("mode", 0.0).round().clamp(0.0, 3.0) as u8,
        ),
        "eq" => (
            slot.value("highgain", 0.0) > 1.0,
            (slot.value("lowgain", 0.0) / 12.0).clamp(-1.0, 1.0) * 0.5 + 0.5,
            slot.value("mode", 0.0).round().clamp(0.0, 2.0) as u8,
        ),
        "limiter" => (
            slot.value("truepeak", 1.0) >= 0.5,
            0.0,
            slot.value("mode", 0.0).round().clamp(0.0, 2.0) as u8,
        ),
        _ => (false, 0.0, 0),
    }
}

/// A new instance of an effect, with the slot's settings applied.
pub fn create(slot: &Slot, rate: f32) -> Option<Box<dyn Effect>> {
    let mut e: Box<dyn Effect> = match slot.effect.as_str() {
        "saturator" => Box::new(padisah_saturator::dsp::effect::SaturatorEffect::new(rate)),
        "reverb" => Box::new(padisah_reverb::dsp::effect::ReverbEffect::new(rate)),
        "delay" => Box::new(padisah_delay::dsp::effect::DelayEffect::new(rate)),
        "compressor" => Box::new(padisah_compressor::dsp::effect::CompressorEffect::new(rate)),
        "eq" => Box::new(padisah_eq::dsp::effect::EqEffect::new(rate)),
        "limiter" => Box::new(padisah_limiter::dsp::effect::LimiterEffect::new(rate)),
        _ => return None,
    };
    let info = e.info();
    for (i, p) in info.params.iter().enumerate() {
        e.set_param(i, slot.value(p.id, p.default));
    }
    e.set_bypass(!slot.on);
    e.reset();
    Some(e)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Slot {
    /// Effect id ("saturator").
    pub effect: String,
    pub on: bool,
    /// Parameter values by id; missing ones are at their default.
    pub params: BTreeMap<String, f32>,
    /// The preset last loaded or saved ("" for none; "user/<name>" for the
    /// user's own).
    pub preset: String,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            effect: String::new(),
            on: true,
            params: BTreeMap::new(),
            preset: String::new(),
        }
    }
}

impl Slot {
    pub fn new(effect: &str) -> Self {
        Self {
            effect: effect.into(),
            ..Self::default()
        }
    }

    pub fn info(&self) -> Option<&'static EffectInfo> {
        effect_info(&self.effect)
    }

    pub fn value(&self, id: &str, default: f32) -> f32 {
        self.params.get(id).copied().unwrap_or(default)
    }

    /// Loads a preset: the values it names for this effect, the rest at
    /// their defaults.
    pub fn load_preset(&mut self, key: &str, value: impl Fn(&str) -> Option<f32>) {
        let Some(info) = self.info() else { return };
        self.params.clear();
        for p in info.params {
            if let Some(v) = value(p.id) {
                self.params.insert(p.id.into(), p.clamp(v));
            }
        }
        self.preset = key.into();
    }

    /// Whether the values still match a preset.
    pub fn matches_preset(&self, value: impl Fn(&str) -> Option<f32>) -> bool {
        let Some(info) = self.info() else { return true };
        info.params.iter().all(|p| {
            let want = value(p.id).map(|v| p.clamp(v)).unwrap_or(p.default);
            (self.value(p.id, p.default) - want).abs() <= 1e-4 * want.abs().max(1.0)
        })
    }

    /// The current values as a preset to save.
    pub fn to_preset(&self, name: &str) -> padisah_fx_dsp::preset::UserPreset {
        let values = self.info().map(|info| info.params.iter().map(|p| (p.id.to_string(), self.value(p.id, p.default))).collect()).unwrap_or_default();
        padisah_fx_dsp::preset::UserPreset { name: name.trim().into(), values }
    }
}

/// The user's presets Padisah can load for an effect: the ones that set
/// every parameter it has (the plugin's presets for the EQ, which has more
/// bands than the mixer's, are left out).
pub fn user_presets(info: &EffectInfo) -> Vec<padisah_fx_dsp::preset::UserPreset> {
    padisah_fx_dsp::preset::list_user(info.id).into_iter().filter(|u| info.params.iter().all(|p| u.value(p.id).is_some())).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Track {
    /// Empty: "Master" / "Insert n".
    pub name: String,
    /// Linear gain, 0..2.
    pub volume: f32,
    /// -1 (left) .. 1 (right).
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    pub slots: Vec<Slot>,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            name: String::new(),
            volume: 1.0,
            pan: 0.0,
            muted: false,
            solo: false,
            slots: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MixerState {
    pub tracks: Vec<Track>,
    /// Track of each pad group (A..H).
    pub group_routes: Vec<u8>,
    /// Track of the instruments (Keys mode and instrument notes).
    pub keys_route: u8,
}

impl Default for MixerState {
    fn default() -> Self {
        Self {
            tracks: vec![Track::default(); TRACKS],
            group_routes: (1..=crate::config::GROUPS as u8).collect(),
            keys_route: crate::config::GROUPS as u8 + 1,
        }
    }
}

impl MixerState {
    pub fn normalize(&mut self) {
        self.tracks.resize_with(TRACKS, Track::default);
        self.group_routes.resize(crate::config::GROUPS, 0);
        for r in &mut self.group_routes {
            *r = (*r).min(INSERTS as u8);
        }
        self.keys_route = self.keys_route.min(INSERTS as u8);
        for t in &mut self.tracks {
            for s in &mut t.slots {
                // the saturator's first name
                if s.effect == "tandir" {
                    s.effect = "saturator".into();
                }
            }
            t.slots.truncate(SLOTS);
            t.slots.retain(|s| s.info().is_some());
            t.volume = t.volume.clamp(0.0, 2.0);
            t.pan = t.pan.clamp(-1.0, 1.0);
        }
    }

    pub fn track_name(&self, i: usize) -> String {
        match self.tracks.get(i) {
            Some(t) if !t.name.is_empty() => t.name.clone(),
            _ if i == 0 => "Master".into(),
            _ => format!("Insert {i}"),
        }
    }

    /// Where a pad plays: its own route, else its group's.
    pub fn route(&self, group: usize, pad: &crate::config::PadSlot) -> u8 {
        pad.track
            .unwrap_or_else(|| self.group_routes.get(group).copied().unwrap_or(0))
            .min(INSERTS as u8)
    }

    /// Volume, pan and whether the track is heard (solo aware).
    pub fn effective(&self, i: usize) -> (f32, f32, bool) {
        let t = &self.tracks[i];
        let any_solo = self.tracks.iter().skip(1).any(|t| t.solo);
        let heard = if i == 0 {
            !t.muted
        } else {
            !t.muted && (!any_solo || t.solo)
        };
        (t.volume, t.pan, heard)
    }

    /// What feeds a track, for its label ("A B Keys").
    pub fn inputs(&self, i: usize, groups: &[crate::config::Group]) -> String {
        let mut v: Vec<String> = Vec::new();
        for (g, r) in self.group_routes.iter().enumerate() {
            if *r as usize == i {
                v.push(crate::config::group_letter(g).to_string());
            }
        }
        for (g, grp) in groups.iter().enumerate() {
            for (p, pad) in grp.pads.iter().enumerate() {
                if pad.track == Some(i as u8) {
                    v.push(format!("{}{}", crate::config::group_letter(g), p + 1));
                }
            }
        }
        if self.keys_route as usize == i {
            v.push("Keys".into());
        }
        v.join(" ")
    }
}

fn track_cmd(state: &MixerState, i: usize) -> MixCmd {
    let (volume, pan, heard) = state.effective(i);
    MixCmd::Track {
        track: i as u8,
        volume,
        pan,
        heard,
    }
}

fn chain_cmd(state: &MixerState, i: usize, rate: f32) -> MixCmd {
    MixCmd::Chain {
        track: i as u8,
        chain: state.tracks[i]
            .slots
            .iter()
            .filter_map(|s| create(s, rate))
            .collect(),
    }
}

/// Everything a fresh bus needs to match `state`.
pub fn full_sync(state: &MixerState, rate: f32) -> Vec<MixCmd> {
    let mut v = vec![MixCmd::KeysRoute(state.keys_route)];
    for i in 0..TRACKS.min(state.tracks.len()) {
        v.push(track_cmd(state, i));
        if !state.tracks[i].slots.is_empty() {
            v.push(chain_cmd(state, i, rate));
        }
    }
    v
}

/// The commands that take a bus from `old` to `new`: parameter tweaks
/// stay cheap, only a changed slot list rebuilds a chain.
pub fn diff_sync(old: &MixerState, new: &MixerState, rate: f32) -> Vec<MixCmd> {
    let mut v = Vec::new();
    if old.keys_route != new.keys_route {
        v.push(MixCmd::KeysRoute(new.keys_route));
    }
    for i in 0..TRACKS.min(new.tracks.len()).min(old.tracks.len()) {
        if old.effective(i) != new.effective(i) {
            v.push(track_cmd(new, i));
        }
        let (a, b) = (&old.tracks[i].slots, &new.tracks[i].slots);
        let same_shape = a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.effect == y.effect);
        if !same_shape {
            v.push(chain_cmd(new, i, rate));
            continue;
        }
        for (s, (x, y)) in a.iter().zip(b).enumerate() {
            if x.on != y.on {
                v.push(MixCmd::Bypass {
                    track: i as u8,
                    slot: s as u8,
                    bypass: !y.on,
                });
            }
            if x.params != y.params
                && let Some(info) = y.info()
            {
                for (k, p) in info.params.iter().enumerate() {
                    let (va, vb) = (x.value(p.id, p.default), y.value(p.id, p.default));
                    if va != vb {
                        v.push(MixCmd::Param {
                            track: i as u8,
                            slot: s as u8,
                            index: k as u16,
                            value: vb,
                        });
                    }
                }
            }
        }
    }
    v
}

/// The engine → audio thread command.
pub enum MixCmd {
    Track {
        track: u8,
        volume: f32,
        pan: f32,
        heard: bool,
    },
    /// Replace a track's effect chain (built off the audio thread).
    Chain {
        track: u8,
        chain: Vec<Box<dyn Effect>>,
    },
    Param {
        track: u8,
        slot: u8,
        index: u16,
        value: f32,
    },
    Bypass {
        track: u8,
        slot: u8,
        bypass: bool,
    },
    KeysRoute(u8),
}

/// One track on the audio thread.
struct TrackDsp {
    chain: Vec<Box<dyn Effect>>,
    gain: [f32; 2],
    target: [f32; 2],
    latency: usize,
    /// Delay compensation: holds this track back to the slowest chain.
    pdc: Vec<[f32; 2]>,
    pdc_len: usize,
    pdc_pos: usize,
    peak: f32,
    activity: [f32; SLOTS],
}

impl TrackDsp {
    fn new() -> Self {
        Self {
            chain: Vec::with_capacity(SLOTS),
            gain: [1.0; 2],
            target: [1.0; 2],
            latency: 0,
            pdc: vec![[0.0; 2]; MAX_PDC + 1],
            pdc_len: 0,
            pdc_pos: 0,
            peak: 0.0,
            activity: [0.0; SLOTS],
        }
    }
}

/// Levels for the app.
#[derive(Clone, Copy, Debug, Default)]
pub struct Levels {
    pub peaks: [f32; TRACKS],
    pub activity: [[f32; SLOTS]; TRACKS],
}

/// The mixer on the audio thread.
pub struct Bus {
    tracks: Vec<TrackDsp>,
    /// This sample's input per track.
    input: [[f32; 2]; TRACKS],
    keys_route: u8,
    /// Chains the bus is done with, to be dropped off the audio thread.
    trash: crossbeam_channel::Sender<Vec<Box<dyn Effect>>>,
    smooth: f32,
    /// The song tempo, for effects that sync to it.
    tempo: f32,
}

impl Bus {
    pub fn new(rate: f32, trash: crossbeam_channel::Sender<Vec<Box<dyn Effect>>>) -> Self {
        Self {
            tracks: (0..TRACKS).map(|_| TrackDsp::new()).collect(),
            input: [[0.0; 2]; TRACKS],
            keys_route: crate::config::GROUPS as u8 + 1,
            trash,
            smooth: (1.0 / (0.01 * rate)).min(1.0),
            tempo: 120.0,
        }
    }

    /// Tell every effect the song tempo (the Delay syncs to it).
    pub fn set_tempo(&mut self, bpm: f32) {
        self.tempo = bpm;
        for t in &mut self.tracks {
            for e in &mut t.chain {
                e.set_tempo(bpm);
            }
        }
    }

    pub fn keys_route(&self) -> usize {
        self.keys_route as usize
    }

    /// How late the output is: the slowest insert plus the master chain.
    pub fn latency(&self) -> usize {
        let inserts = self.tracks[1..].iter().map(|t| t.latency).max().unwrap_or(0);
        inserts + self.tracks[0].latency
    }

    #[inline]
    pub fn add(&mut self, track: usize, l: f32, r: f32) {
        let t = &mut self.input[track.min(TRACKS - 1)];
        t[0] += l;
        t[1] += r;
    }

    pub fn handle(&mut self, cmd: MixCmd) {
        match cmd {
            MixCmd::Track {
                track,
                volume,
                pan,
                heard,
            } => {
                if let Some(t) = self.tracks.get_mut(track as usize) {
                    let v = if heard { volume } else { 0.0 };
                    t.target = [v * (1.0 - pan).min(1.0), v * (1.0 + pan).min(1.0)];
                }
            }
            MixCmd::Chain { track, mut chain } => {
                if let Some(t) = self.tracks.get_mut(track as usize) {
                    std::mem::swap(&mut t.chain, &mut chain);
                    for e in &mut t.chain {
                        e.set_tempo(self.tempo);
                    }
                    t.latency = t.chain.iter().map(|e| e.latency()).sum();
                    t.activity = [0.0; SLOTS];
                    let _ = self.trash.try_send(chain);
                    self.compensate();
                }
            }
            MixCmd::Param {
                track,
                slot,
                index,
                value,
            } => {
                if let Some(e) = self
                    .tracks
                    .get_mut(track as usize)
                    .and_then(|t| t.chain.get_mut(slot as usize))
                {
                    e.set_param(index as usize, value);
                }
            }
            MixCmd::Bypass {
                track,
                slot,
                bypass,
            } => {
                if let Some(e) = self
                    .tracks
                    .get_mut(track as usize)
                    .and_then(|t| t.chain.get_mut(slot as usize))
                {
                    e.set_bypass(bypass);
                }
            }
            MixCmd::KeysRoute(t) => self.keys_route = t.min(INSERTS as u8),
        }
    }

    /// Line the inserts up with the slowest one. Sounds routed straight to
    /// the master wait as long as the slowest insert too.
    fn compensate(&mut self) {
        let max = self.tracks[1..].iter().map(|t| t.latency).max().unwrap_or(0);
        for (i, t) in self.tracks.iter_mut().enumerate() {
            let own = if i == 0 { 0 } else { t.latency };
            let len = (max - own).min(MAX_PDC);
            if len != t.pdc_len {
                t.pdc_len = len;
                t.pdc.fill([0.0; 2]);
                t.pdc_pos = 0;
            }
        }
    }

    /// Run the inserts into the master track's input and return it (before
    /// the master chain).
    #[inline]
    pub fn mix_inserts(&mut self) -> [f32; 2] {
        let k = self.smooth;
        let mut sum = Self::delay(&mut self.tracks[0], self.input[0]);
        self.input[0] = [0.0; 2];
        for (i, t) in self.tracks.iter_mut().enumerate().skip(1) {
            let mut x = self.input[i];
            self.input[i] = [0.0; 2];
            for e in &mut t.chain {
                x = e.process(x);
            }
            x = Self::delay(t, x);
            t.gain[0] += (t.target[0] - t.gain[0]) * k;
            t.gain[1] += (t.target[1] - t.gain[1]) * k;
            let y = [x[0] * t.gain[0], x[1] * t.gain[1]];
            t.peak = t.peak.max(y[0].abs()).max(y[1].abs());
            sum[0] += y[0];
            sum[1] += y[1];
        }
        sum
    }

    #[inline]
    fn delay(t: &mut TrackDsp, x: [f32; 2]) -> [f32; 2] {
        if t.pdc_len == 0 {
            return x;
        }
        let n = t.pdc.len();
        t.pdc[t.pdc_pos] = x;
        let y = t.pdc[(t.pdc_pos + n - t.pdc_len) % n];
        t.pdc_pos = (t.pdc_pos + 1) % n;
        y
    }

    /// The master chain, volume and pan.
    #[inline]
    pub fn master(&mut self, mut x: [f32; 2]) -> [f32; 2] {
        let k = self.smooth;
        let t = &mut self.tracks[0];
        for e in &mut t.chain {
            x = e.process(x);
        }
        t.gain[0] += (t.target[0] - t.gain[0]) * k;
        t.gain[1] += (t.target[1] - t.gain[1]) * k;
        let y = [x[0] * t.gain[0], x[1] * t.gain[1]];
        t.peak = t.peak.max(y[0].abs()).max(y[1].abs());
        y
    }

    /// Take the levels gathered since the last call (once per block).
    pub fn take_levels(&mut self, into: &mut Levels) {
        for (i, t) in self.tracks.iter_mut().enumerate() {
            into.peaks[i] = into.peaks[i].max(t.peak);
            t.peak = 0.0;
            for (s, e) in t.chain.iter_mut().enumerate() {
                into.activity[i][s] = into.activity[i][s].max(e.activity());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bus() -> (Bus, crossbeam_channel::Receiver<Vec<Box<dyn Effect>>>) {
        let (tx, rx) = crossbeam_channel::bounded(8);
        (Bus::new(48_000.0, tx), rx)
    }

    fn run(b: &mut Bus, n: usize, track: usize, x: impl Fn(usize) -> f32) -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                b.add(track, x(i), x(i));
                let m = b.mix_inserts();
                b.master(m)
            })
            .collect()
    }

    #[test]
    fn inserts_reach_the_master() {
        let (mut b, _rx) = bus();
        let y = run(&mut b, 10, 3, |_| 0.5);
        assert!((y[9][0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn muted_track_fades_out() {
        let (mut b, _rx) = bus();
        b.handle(MixCmd::Track {
            track: 2,
            volume: 1.0,
            pan: 0.0,
            heard: false,
        });
        let y = run(&mut b, 4800, 2, |_| 0.5);
        assert!(y[4799][0].abs() < 1e-4);
    }

    /// A track with an effect and one without stay in time with each other.
    #[test]
    fn latency_is_compensated() {
        let (mut b, _rx) = bus();
        let mut slot = Slot::new("saturator");
        slot.on = false; // bypassed: the dry signal, delayed by the latency
        let chain = vec![create(&slot, 48_000.0).unwrap()];
        let lat = chain[0].latency();
        assert!(lat > 0);
        b.handle(MixCmd::Chain { track: 1, chain });
        // an impulse on track 2 (no effect) must come out `lat` late
        let y = run(&mut b, lat + 10, 2, |i| if i == 0 { 1.0 } else { 0.0 });
        let at = y.iter().position(|f| f[0].abs() > 0.5).unwrap();
        assert_eq!(at, lat);
        // and the same on track 1, through the bypassed effect
        let (mut b, _rx) = bus();
        let chain = vec![create(&slot, 48_000.0).unwrap()];
        b.handle(MixCmd::Chain { track: 1, chain });
        let y = run(&mut b, lat + 10, 1, |i| if i == 0 { 1.0 } else { 0.0 });
        let at = y.iter().position(|f| f[0].abs() > 0.5).unwrap();
        assert_eq!(at, lat);
    }
}
