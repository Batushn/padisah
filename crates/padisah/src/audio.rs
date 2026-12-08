//! Audio: sample decoding, the real-time sampler voice engine, and recording
//! from an input device for quick sampling.

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use crossbeam_channel::{Receiver, Sender, bounded};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Decoded audio, stereo frames.
pub struct Sample {
    pub frames: Vec<[f32; 2]>,
    pub rate: u32,
}

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "flac", "mp3", "ogg", "aif", "aiff", "m4a", "opus", "wv",
];

pub fn is_audio_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Decode any supported audio file into stereo f32 frames.
/// Longest audio we will decode from any file (protects memory against
/// "decompression bomb" files that claim hours of audio).
const MAX_DECODE_SECS: f32 = 600.0;

pub fn load_sample(path: &Path) -> Result<Sample> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_string);
    decode(Box::new(file), ext, MAX_DECODE_SECS)
}

/// Decode audio held in memory, keeping at most `max_secs` seconds.
pub fn decode_bytes(bytes: Vec<u8>, ext: Option<&str>, max_secs: f32) -> Result<Sample> {
    decode(
        Box::new(std::io::Cursor::new(bytes)),
        ext.map(str::to_string),
        max_secs,
    )
}

/// Decoders parse untrusted files, so a decoder panic is turned into an
/// ordinary error instead of taking a thread down.
fn decode(
    source: Box<dyn symphonia::core::io::MediaSource>,
    ext: Option<String>,
    max_secs: f32,
) -> Result<Sample> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_inner(source, ext, max_secs)
    }))
    .unwrap_or_else(|_| Err(anyhow!("corrupt audio file")))
}

fn decode_inner(
    source: Box<dyn symphonia::core::io::MediaSource>,
    ext: Option<String>,
    max_secs: f32,
) -> Result<Sample> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = &ext {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| anyhow!("no audio track"))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow!("not an audio track"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())?;

    let mut frames = Vec::new();
    let mut rate = 0;
    let mut tmp: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::IoError(_)) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                rate = buf.spec().rate();
                if !(4_000..=384_000).contains(&rate) {
                    return Err(anyhow!("unsupported sample rate {rate}"));
                }
                if frames.len() as f32 > max_secs * rate as f32 {
                    break;
                }
                let ch = buf.spec().channels().count().max(1);
                tmp.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut tmp);
                for f in tmp.chunks_exact(ch) {
                    let clean = |x: f32| {
                        if x.is_finite() {
                            x.clamp(-4.0, 4.0)
                        } else {
                            0.0
                        }
                    };
                    frames.push(if ch == 1 {
                        [clean(f[0]); 2]
                    } else {
                        [clean(f[0]), clean(f[1])]
                    });
                }
            }
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    if frames.is_empty() || rate == 0 {
        return Err(anyhow!("empty audio file"));
    }
    Ok(Sample { frames, rate })
}

/// Write stereo frames as a 24-bit WAV file.
pub fn save_wav(path: &Path, frames: &[[f32; 2]], rate: u32) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    for f in frames {
        for s in f {
            w.write_sample((s.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
        }
    }
    w.finalize()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Real-time engine
// ---------------------------------------------------------------------------

/// Voice key used for previews from the library browser.
pub const PREVIEW_KEY: u32 = 1000;

/// Channels of the performance looper (one per pad).
pub const LOOP_LAYERS: usize = 16;
/// Added to a voice key for notes played back by a looper layer, so a live
/// release never cuts a looped note (and the other way round).
const LAYER_KEY: u32 = 1 << 20;
/// Added to a voice key for auto-repeated pads.
pub const AUTO_KEY: u32 = 1 << 19;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopCmd {
    /// Start from the top, or stop and silence the layers.
    Run(bool),
    /// Jump back to the first beat.
    Restart,
    /// Record what is played into this layer (None: stop recording).
    /// The first hit starts the loop if it is not running.
    Record(Option<u8>),
    Mute {
        layer: u8,
        muted: bool,
    },
    Clear(u8),
    /// Loop length in beats.
    Length(f32),
}

#[derive(Clone)]
pub struct LoopEv {
    /// Position in the loop, in beats.
    pub pos: f64,
    pub cmd: AudioCmd,
}

/// The voice key a looper channel uses for a note.
pub fn layer_key(layer: usize, key: u32) -> u32 {
    key | (LAYER_KEY * (layer as u32 + 1))
}

/// Something the looper recorded, reported back so the engine can keep the
/// song (the editable copy) in step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecEv {
    pub layer: u8,
    /// Position in the loop, in beats.
    pub pos: f32,
    /// The live voice key (without the channel tag).
    pub key: u32,
    /// Note start (with its gain or velocity) or note end.
    pub on: Option<f32>,
    /// Instrument pitch; None for a pad.
    pub pitch: Option<f32>,
    /// It is an instrument note (also set on the note end).
    pub instrument: bool,
}

/// Frames per block of captured output.
pub const CAPTURE_BLOCK: usize = 256;
pub type CaptureBlock = ([[f32; 2]; CAPTURE_BLOCK], usize);

#[derive(Default)]
struct Layer {
    events: Vec<LoopEv>,
    /// Next event to play.
    cursor: usize,
    muted: bool,
}

/// A pad that retriggers itself on the beat grid.
struct Auto {
    key: u32,
    every: f64,
    cmd: AudioCmd,
}

#[derive(Clone)]
pub enum AudioCmd {
    Play {
        key: u32,
        sample: Arc<Sample>,
        gain: f32,
        pitch: f32,
        pan: f32,
        choke: u8,
        /// Mixer track.
        track: u8,
    },
    /// Fade out voices started with `key` (gate release).
    Release {
        key: u32,
    },
    StopAll,
    Master(f32),
    /// Performance effect: which one, engaged, amount 0..1.
    Fx {
        fx: crate::fx::Fx,
        active: bool,
        amount: f32,
    },
    /// Pitch bend for everything, in semitones.
    Bend(f32),
    Instrument(crate::synth::Instrument),
    NoteOn {
        key: u32,
        note: f32,
        vel: f32,
    },
    NoteOff {
        key: u32,
    },
    NotePressure {
        key: u32,
        pressure: f32,
    },
    /// Volume vibrato read from the finger on the pad, -1..1.
    FingerVibrato {
        key: u32,
        amount: f32,
    },
    /// Slide every instrument note by this many semitones.
    Slide(f32),
    /// The next Play / NoteOn snaps to this grid (in beats). Step mode.
    Quantize(f32),
    /// Build-up roll (Mod strip): engaged, amount 0..1 = loop speed.
    Build {
        active: bool,
        amount: f32,
        snap: bool,
    },
    Metronome {
        on: bool,
        bpm: f32,
    },
    Loop(LoopCmd),
    /// Replace the events of a looper channel (sorted by position).
    LoopSet {
        layer: u8,
        events: Vec<LoopEv>,
    },
    /// Send the output to the capture channel (recording a performance).
    Capture(bool),
    /// Repeat `cmd` every `every` beats on the shared grid; `cmd: None` stops
    /// the repeat with this key.
    Auto {
        key: u32,
        every: f32,
        cmd: Option<Box<AudioCmd>>,
    },
    AutoClear,
}

struct Voice {
    key: u32,
    sample: Arc<Sample>,
    pos: f64,
    step: f64,
    gain: [f32; 2],
    choke: u8,
    track: u8,
    fade: f32,
    fading: bool,
}

/// A start command waiting for its grid position (Step mode).
struct Pending {
    at: u64,
    cmd: AudioCmd,
    key: u32,
    /// The pad was released before the note started: stop it this long after.
    off_after: Option<u64>,
    instrument: bool,
}

struct Mixer {
    rate: f32,
    rx: Receiver<AudioCmd>,
    voices: Vec<Voice>,
    master: f32,
    fx: crate::fx::FxRack,
    bus: crate::mixer::Bus,
    mix_rx: Receiver<crate::mixer::MixCmd>,
    mix_tx: Sender<crate::mixer::MixCmd>,
    fx_trash_rx: Receiver<Vec<Box<dyn padisah_fx_dsp::effect::Effect>>>,
    levels: crate::mixer::Levels,
    levels_tx: Sender<crate::mixer::Levels>,
    levels_rx: Receiver<crate::mixer::Levels>,
    synth: crate::synth::Synth,
    bend: f32,
    bend_s: f32,
    /// Sample clock; the metronome and the Step grid follow it.
    clock: u64,
    quantize_next: f32,
    pending: Vec<Pending>,
    build: crate::fx::BuildRoll,
    metro_on: bool,
    metro_bpm: f32,
    /// Peak level for the meter, written by the audio thread.
    peak: Arc<std::sync::atomic::AtomicU32>,
    layers: [Layer; LOOP_LAYERS],
    /// Loop length in beats.
    loop_len: f64,
    loop_run: bool,
    loop_rec: Option<usize>,
    autos: Vec<Auto>,
    /// Keys of the pads the looper and the auto repeat just played (for the lights).
    fired_tx: Sender<u32>,
    fired_rx: Receiver<u32>,
    /// Bit 31: loop running; low 16 bits: position in the loop (0..65535).
    loop_state: Arc<std::sync::atomic::AtomicU32>,
    rec_tx: Sender<RecEv>,
    rec_rx: Receiver<RecEv>,
    /// Replaced event lists go back to the engine to be freed there.
    trash_tx: Sender<Vec<LoopEv>>,
    trash_rx: Receiver<Vec<LoopEv>>,
    capture: bool,
    cap_block: CaptureBlock,
    cap_tx: Sender<CaptureBlock>,
    cap_rx: Receiver<CaptureBlock>,
}

const MAX_VOICES: usize = 64;
const FADE_STEP: f32 = 1.0 / 480.0; // ~10 ms at 48 kHz

impl Mixer {
    fn new(
        rate: f32,
        rx: Receiver<AudioCmd>,
        master: f32,
        peak: Arc<std::sync::atomic::AtomicU32>,
    ) -> Self {
        let (fired_tx, fired_rx) = bounded(256);
        let (rec_tx, rec_rx) = bounded(1024);
        let (trash_tx, trash_rx) = bounded(64);
        let (cap_tx, cap_rx) = bounded(2048);
        let (mix_tx, mix_rx) = bounded(1024);
        let (fx_trash_tx, fx_trash_rx) = bounded(64);
        let (levels_tx, levels_rx) = bounded(4);
        Mixer {
            rate,
            rx,
            voices: Vec::with_capacity(MAX_VOICES),
            master,
            fx: crate::fx::FxRack::new(rate),
            bus: crate::mixer::Bus::new(rate, fx_trash_tx),
            mix_rx,
            mix_tx,
            fx_trash_rx,
            levels: crate::mixer::Levels::default(),
            levels_tx,
            levels_rx,
            synth: crate::synth::Synth::new(rate),
            bend: 0.0,
            bend_s: 0.0,
            clock: 0,
            quantize_next: 0.0,
            pending: Vec::with_capacity(256),
            build: crate::fx::BuildRoll::new(rate),
            metro_on: false,
            metro_bpm: 120.0,
            peak,
            layers: std::array::from_fn(|_| Layer {
                events: Vec::with_capacity(2048),
                ..Layer::default()
            }),
            loop_len: 16.0,
            loop_run: false,
            loop_rec: None,
            autos: Vec::with_capacity(64),
            fired_tx,
            fired_rx,
            loop_state: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            rec_tx,
            rec_rx,
            trash_tx,
            trash_rx,
            capture: false,
            cap_block: ([[0.0; 2]; CAPTURE_BLOCK], 0),
            cap_tx,
            cap_rx,
        }
    }

    fn loop_pos(&self) -> f64 {
        (self.clock as f64 / self.beat_len()) % self.loop_len
    }

    /// Put the transport on beat one: the loop, the metronome and the Step
    /// grid all restart together.
    fn rewind(&mut self) {
        self.clock = 0;
        for p in &mut self.pending {
            p.at = 0;
        }
        for l in &mut self.layers {
            l.cursor = 0;
        }
    }

    /// Point every layer at the first event that is still ahead.
    fn sync_cursors(&mut self) {
        let pos = self.loop_pos();
        for l in &mut self.layers {
            l.cursor = l.events.partition_point(|e| e.pos < pos);
        }
    }

    /// Stop the notes a layer has started (`drums`: sample voices too).
    fn silence_layer(&mut self, layer: usize, drums: bool) {
        for i in 0..self.layers[layer].events.len() {
            let off = match &self.layers[layer].events[i].cmd {
                AudioCmd::Play { key, .. } if drums => AudioCmd::Release { key: *key },
                AudioCmd::NoteOn { key, .. } => AudioCmd::NoteOff { key: *key },
                _ => continue,
            };
            self.handle(off, false);
        }
    }

    fn loop_cmd(&mut self, cmd: LoopCmd) {
        match cmd {
            LoopCmd::Run(true) => {
                self.loop_run = true;
                self.rewind();
            }
            LoopCmd::Run(false) => {
                self.loop_run = false;
                for l in 0..LOOP_LAYERS {
                    self.silence_layer(l, true);
                }
            }
            LoopCmd::Restart => self.rewind(),
            LoopCmd::Record(l) => {
                self.loop_rec = l.map(|l| (l as usize).min(LOOP_LAYERS - 1));
            }
            LoopCmd::Mute { layer, muted } => {
                let l = (layer as usize).min(LOOP_LAYERS - 1);
                self.layers[l].muted = muted;
                if muted {
                    self.silence_layer(l, true);
                }
            }
            LoopCmd::Clear(layer) => {
                let l = (layer as usize).min(LOOP_LAYERS - 1);
                self.silence_layer(l, true);
                self.layers[l].events.clear();
                self.layers[l].cursor = 0;
            }
            LoopCmd::Length(beats) => {
                self.loop_len = (beats as f64).clamp(1.0, 256.0);
                self.sync_cursors();
            }
        }
    }

    /// Record a live command into the layer that is armed.
    fn loop_record(&mut self, cmd: &AudioCmd) {
        let Some(layer) = self.loop_rec else { return };
        let tag = LAYER_KEY * (layer as u32 + 1);
        let report = match cmd {
            AudioCmd::Play { key, gain, .. } => Some((*key, Some(*gain), None, false)),
            AudioCmd::NoteOn { key, note, vel } => Some((*key, Some(*vel), Some(*note), true)),
            AudioCmd::NoteOff { key } => Some((*key, None, None, true)),
            AudioCmd::Release { key } => Some((*key, None, None, false)),
            _ => None,
        };
        let (rec, starts) = match cmd {
            AudioCmd::Play { key, .. } if *key == PREVIEW_KEY || *key & AUTO_KEY != 0 => return,
            AudioCmd::Play {
                key,
                sample,
                gain,
                pitch,
                pan,
                choke,
                track,
            } => (
                AudioCmd::Play {
                    key: *key | tag,
                    sample: sample.clone(),
                    gain: *gain,
                    pitch: *pitch,
                    pan: *pan,
                    choke: *choke,
                    track: *track,
                },
                true,
            ),
            AudioCmd::NoteOn { key, note, vel } => (
                AudioCmd::NoteOn {
                    key: *key | tag,
                    note: *note,
                    vel: *vel,
                },
                true,
            ),
            AudioCmd::NoteOff { key } => (AudioCmd::NoteOff { key: *key | tag }, false),
            AudioCmd::Release { key } => (AudioCmd::Release { key: *key | tag }, false),
            _ => return,
        };
        if !self.loop_run {
            if !starts {
                return;
            }
            // the first hit is beat one
            self.loop_run = true;
            self.rewind();
        }
        let pos = self.loop_pos();
        if let Some((key, on, pitch, instrument)) = report {
            let _ = self.rec_tx.try_send(RecEv {
                layer: layer as u8,
                pos: pos as f32,
                key,
                on,
                pitch,
                instrument,
            });
        }
        let l = &mut self.layers[layer];
        if l.events.len() < l.events.capacity() {
            // it is sounding right now, so it goes behind the cursor
            let at = l.cursor.min(l.events.len());
            l.events.insert(at, LoopEv { pos, cmd: rec });
            l.cursor = at + 1;
        }
    }

    /// Play the layer events and auto repeats that fall on this sample.
    fn run_grid(&mut self) {
        let bl = self.beat_len();
        let b0 = self.clock as f64 / bl;
        let b1 = (self.clock + 1) as f64 / bl;
        for i in 0..self.autos.len() {
            let every = self.autos[i].every;
            if (b1 / every).floor() != (b0 / every).floor() {
                let cmd = self.autos[i].cmd.clone();
                let _ = self.fired_tx.try_send(self.autos[i].key);
                self.handle(cmd, false);
            }
        }
        if !self.loop_run {
            return;
        }
        let len = self.loop_len;
        let p0 = b0 % len;
        let p1 = p0 + 1.0 / bl;
        for pass in 0..2 {
            // second pass: the loop wrapped inside this sample
            let end = if pass == 0 { p1 } else { p1 - len };
            if pass == 1 {
                if p1 < len {
                    break;
                }
                for l in &mut self.layers {
                    l.cursor = 0;
                }
            }
            for l in 0..LOOP_LAYERS {
                loop {
                    let layer = &mut self.layers[l];
                    let Some(ev) = layer.events.get(layer.cursor) else {
                        break;
                    };
                    if ev.pos >= end {
                        break;
                    }
                    layer.cursor += 1;
                    if layer.muted {
                        continue;
                    }
                    let cmd = ev.cmd.clone();
                    if let AudioCmd::Play { key, .. } = &cmd {
                        let _ = self.fired_tx.try_send(*key);
                    }
                    self.handle(cmd, false);
                }
            }
        }
    }

    fn beat_len(&self) -> f64 {
        60.0 / self.metro_bpm.max(20.0) as f64 * self.rate as f64
    }

    /// `live`: played by the user (snaps to the Step grid, can be recorded
    /// by the looper), as opposed to played back by the looper itself.
    fn handle(&mut self, cmd: AudioCmd, live: bool) {
        // Step mode: hold start commands until the next grid line
        let grid = if live {
            std::mem::replace(&mut self.quantize_next, 0.0)
        } else {
            0.0
        };
        if grid > 0.0 {
            let start = match &cmd {
                AudioCmd::Play { key, .. } => Some((*key, false)),
                AudioCmd::NoteOn { key, .. } => Some((*key, true)),
                _ => None,
            };
            if let Some((key, instrument)) = start {
                let div = (self.beat_len() * grid as f64).max(1.0);
                let phase = self.clock as f64 % div;
                // a hit just after a grid line plays now, otherwise on the next one
                let at = if phase < div * 0.2 {
                    self.clock
                } else {
                    self.clock + (div - phase) as u64
                };
                if at > self.clock && self.pending.len() < self.pending.capacity() {
                    self.pending.push(Pending {
                        at,
                        cmd,
                        key,
                        off_after: None,
                        instrument,
                    });
                    return;
                }
            }
        }
        // a release for a note that has not started yet: shorten it instead
        let release = match &cmd {
            AudioCmd::NoteOff { key } => Some((*key, true)),
            AudioCmd::Release { key } => Some((*key, false)),
            _ => None,
        };
        if let Some((key, instrument)) = release {
            let len = (self.beat_len() / 8.0) as u64;
            if let Some(p) = self
                .pending
                .iter_mut()
                .find(|p| p.key == key && p.instrument == instrument && p.off_after.is_none())
            {
                p.off_after = Some(len);
                return;
            }
        }
        if live {
            self.loop_record(&cmd);
        }
        match cmd {
            AudioCmd::Play {
                key,
                sample,
                gain,
                pitch,
                pan,
                choke,
                track,
            } => {
                for v in &mut self.voices {
                    if v.key == key || (choke != 0 && v.choke == choke) {
                        v.fading = true;
                    }
                }
                if self.voices.len() >= MAX_VOICES {
                    // steal the oldest voice
                    self.voices.remove(0);
                }
                let pan = pan.clamp(-1.0, 1.0);
                self.voices.push(Voice {
                    key,
                    step: sample.rate as f64 / self.rate as f64 * pitch as f64,
                    sample,
                    pos: 0.0,
                    gain: [gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0)],
                    choke,
                    track,
                    fade: 1.0,
                    fading: false,
                });
            }
            AudioCmd::Release { key } => {
                for v in self.voices.iter_mut().filter(|v| v.key == key) {
                    v.fading = true;
                }
            }
            AudioCmd::StopAll => {
                self.pending.clear();
                self.synth.all_off();
                for v in &mut self.voices {
                    v.fading = true;
                }
            }
            AudioCmd::Master(m) => self.master = m.clamp(0.0, 1.5),
            AudioCmd::Fx { fx, active, amount } => self.fx.set(fx, active, amount),
            AudioCmd::Bend(b) => self.bend = b.clamp(-24.0, 24.0),
            AudioCmd::Instrument(i) => self.synth.set_instrument(i),
            AudioCmd::NoteOn { key, note, vel } => self.synth.note_on(key, note, vel),
            AudioCmd::NoteOff { key } => self.synth.note_off(key),
            AudioCmd::NotePressure { key, pressure } => self.synth.pressure(key, pressure),
            AudioCmd::FingerVibrato { key, amount } => self.synth.finger_vibrato(key, amount),
            AudioCmd::Slide(s) => self.synth.set_slide(s),
            AudioCmd::Quantize(q) => self.quantize_next = q.max(0.0),
            AudioCmd::Build {
                active,
                amount,
                snap,
            } => self.build.set(active, amount, snap),
            AudioCmd::Metronome { on, bpm } => {
                self.metro_on = on;
                self.metro_bpm = bpm.clamp(20.0, 300.0);
                self.fx.set_bpm(bpm);
                self.build.set_bpm(bpm);
                self.bus.set_tempo(bpm);
                self.sync_cursors();
            }
            AudioCmd::Loop(c) => self.loop_cmd(c),
            AudioCmd::LoopSet { layer, mut events } => {
                let l = (layer as usize).min(LOOP_LAYERS - 1);
                // held instrument notes would hang; drum tails may ring on
                self.silence_layer(l, false);
                std::mem::swap(&mut self.layers[l].events, &mut events);
                let _ = self.trash_tx.try_send(events);
                let pos = self.loop_pos();
                let layer = &mut self.layers[l];
                layer.cursor = layer.events.partition_point(|e| e.pos < pos);
            }
            AudioCmd::Capture(on) => {
                self.capture = on;
                self.cap_block.1 = 0;
            }
            AudioCmd::Auto { key, every, cmd } => {
                self.autos.retain(|a| a.key != key);
                if let Some(cmd) = cmd
                    && every > 0.0
                    && self.autos.len() < self.autos.capacity()
                {
                    self.autos.push(Auto {
                        key,
                        every: every as f64,
                        cmd: *cmd,
                    });
                }
            }
            AudioCmd::AutoClear => self.autos.clear(),
        }
    }

    fn render(&mut self, out: &mut [[f32; 2]]) {
        while let Ok(cmd) = self.rx.try_recv() {
            self.handle(cmd, true);
        }
        while let Ok(cmd) = self.mix_rx.try_recv() {
            self.bus.handle(cmd);
        }
        let mut peak = 0.0f32;
        for frame in out.iter_mut() {
            // pitch bend for the sampler voices
            let k = (1.0 / (0.008 * self.rate)).min(1.0);
            self.bend_s += (self.bend - self.bend_s) * k;
            let semis = self.bend_s;
            let ratio = if semis.abs() > 1e-4 {
                2f64.powf(semis as f64 / 12.0)
            } else {
                1.0
            };
            // start notes whose grid line has come
            let mut i = 0;
            while i < self.pending.len() {
                if self.pending[i].at <= self.clock {
                    let p = self.pending.swap_remove(i);
                    if let Some(len) = p.off_after {
                        let off = if p.instrument {
                            AudioCmd::NoteOff { key: p.key }
                        } else {
                            AudioCmd::Release { key: p.key }
                        };
                        self.pending.push(Pending {
                            at: self.clock + len,
                            cmd: off,
                            key: u32::MAX,
                            off_after: None,
                            instrument: p.instrument,
                        });
                    }
                    self.handle(p.cmd, true);
                } else {
                    i += 1;
                }
            }
            self.run_grid();
            self.clock += 1;
            for v in &mut self.voices {
                let i = v.pos as usize;
                let frames = &v.sample.frames;
                if i + 1 >= frames.len() {
                    v.fade = 0.0;
                    continue;
                }
                let t = (v.pos - i as f64) as f32;
                let a = frames[i];
                let b = frames[i + 1];
                let g = v.fade;
                self.bus.add(
                    v.track as usize,
                    (a[0] + (b[0] - a[0]) * t) * v.gain[0] * g,
                    (a[1] + (b[1] - a[1]) * t) * v.gain[1] * g,
                );
                v.pos += v.step * ratio;
                if v.fading {
                    v.fade -= FADE_STEP;
                }
            }

            // instruments follow the pitch bend too
            let n = self.synth.process();
            self.bus.add(self.bus.keys_route(), n, n);
            self.synth.set_bend(semis);

            let [mut l, mut r] = self.bus.mix_inserts();
            [l, r] = self.build.process([l, r]);
            [l, r] = self.fx.process([l, r]);
            [l, r] = self.bus.master([l, r]);

            // the level meter shows the music, not the metronome
            peak = peak.max(l.abs().max(r.abs()) * self.master);

            // metronome click, on the shared clock so Step snaps to it
            if self.metro_on {
                let beat = self.beat_len();
                let pos = (self.clock as f64 % beat) as f32 / self.rate;
                let first = ((self.clock as f64 / beat) as u64).is_multiple_of(4);
                if pos < 0.03 {
                    let f = if first { 1760.0 } else { 1320.0 };
                    let c = (pos * f * std::f32::consts::TAU).sin() * (1.0 - pos / 0.03) * 0.25;
                    l += c;
                    r += c;
                }
            }

            l *= self.master;
            r *= self.master;
            *frame = [soft_clip(l), soft_clip(r)];
            if self.capture {
                let (buf, n) = &mut self.cap_block;
                buf[*n] = *frame;
                *n += 1;
                if *n == CAPTURE_BLOCK {
                    let _ = self.cap_tx.try_send(self.cap_block);
                    self.cap_block.1 = 0;
                }
            }
        }
        self.voices.retain(|v| v.fade > 0.0);
        self.bus.take_levels(&mut self.levels);
        if self.levels_tx.try_send(self.levels).is_ok() {
            self.levels = crate::mixer::Levels::default();
        }
        self.peak
            .fetch_max(peak.to_bits(), std::sync::atomic::Ordering::Relaxed);
        let pos = (self.loop_pos() / self.loop_len * 65535.0) as u32 & 0xffff;
        self.loop_state.store(
            pos | (self.loop_run as u32) << 31,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// Render a loop offline: `layers` are the channel event lists, played
/// `repeats` times, plus a tail for the last notes to ring out.
#[allow(clippy::too_many_arguments)]
pub fn bounce(
    rate: u32,
    bpm: f32,
    beats: f32,
    layers: Vec<Vec<LoopEv>>,
    instrument: crate::synth::Instrument,
    mixer: &crate::mixer::MixerState,
    repeats: u32,
    tail_secs: f32,
) -> Vec<[f32; 2]> {
    let (tx, rx) = bounded(layers.len() + 8);
    let mut m = Mixer::new(
        rate as f32,
        rx,
        1.0,
        Arc::new(std::sync::atomic::AtomicU32::new(0)),
    );
    for cmd in crate::mixer::full_sync(mixer, rate as f32) {
        m.bus.handle(cmd);
    }
    // the mixer's effects delay the output: render that much more and skip it
    let latency = m.bus.latency();
    let _ = tx.send(AudioCmd::Metronome { on: false, bpm });
    let _ = tx.send(AudioCmd::Instrument(instrument));
    let _ = tx.send(AudioCmd::Loop(LoopCmd::Length(beats)));
    for (i, events) in layers.into_iter().enumerate().take(LOOP_LAYERS) {
        let _ = tx.send(AudioCmd::LoopSet {
            layer: i as u8,
            events,
        });
    }
    let _ = tx.send(AudioCmd::Loop(LoopCmd::Run(true)));
    let beat = 60.0 / bpm.clamp(20.0, 300.0) as f64 * rate as f64;
    let body = (beat * beats as f64 * repeats.max(1) as f64) as usize;
    let mut out = vec![[0.0f32; 2]; body];
    m.render(&mut out);
    // let the notes ring, but start nothing new
    m.loop_run = false;
    m.synth.all_off();
    let mut tail = vec![[0.0f32; 2]; (tail_secs * rate as f32) as usize + latency];
    m.render(&mut tail);
    out.extend(tail);
    out.drain(..latency.min(out.len()));
    out
}

fn soft_clip(x: f32) -> f32 {
    if x.abs() <= 0.9 {
        x
    } else {
        x.signum() * (0.9 + 0.1 * ((x.abs() - 0.9) / 0.1).tanh())
    }
}

pub struct AudioOut {
    pub tx: Sender<AudioCmd>,
    pub rate: u32,
    pub device_name: String,
    pub peak: Arc<std::sync::atomic::AtomicU32>,
    /// Keys of pads played by the looper and the auto repeat.
    pub fired: Receiver<u32>,
    /// What the looper recorded.
    pub recorded: Receiver<RecEv>,
    /// Event lists the mixer is done with.
    pub trash: Receiver<Vec<LoopEv>>,
    /// The output, while capturing.
    pub captured: Receiver<CaptureBlock>,
    loop_state: Arc<std::sync::atomic::AtomicU32>,
    /// Mixer tracks and effect chains.
    pub mix: Sender<crate::mixer::MixCmd>,
    /// Track levels, about once per audio block.
    pub levels: Receiver<crate::mixer::Levels>,
    /// Effect chains the mixer is done with (drop them here).
    pub fx_trash: Receiver<Vec<Box<dyn padisah_fx_dsp::effect::Effect>>>,
    _stream: cpal::Stream,
}

impl AudioOut {
    /// Take and reset the output peak level.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, std::sync::atomic::Ordering::Relaxed))
    }

    /// Whether the loop is running, and where it is (0..1).
    pub fn loop_state(&self) -> (bool, f32) {
        let v = self.loop_state.load(std::sync::atomic::Ordering::Relaxed);
        (v >> 31 == 1, (v & 0xffff) as f32 / 65535.0)
    }
}

/// Preferred audio backend: native PipeWire on Linux (real device names and
/// low latency), otherwise the platform default.
fn host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    if let Ok(h) = cpal::host_from_id(cpal::HostId::PipeWire) {
        return h;
    }
    cpal::default_host()
}

/// Frames per audio callback we ask for (~2.7 ms at 48 kHz).
const LOW_LATENCY_FRAMES: u32 = 128;

fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "?".into())
}

pub fn output_device_names() -> Vec<String> {
    host()
        .output_devices()
        .map(|it| it.map(|d| device_name(&d)).collect())
        .unwrap_or_default()
}

pub fn input_device_names() -> Vec<String> {
    host()
        .input_devices()
        .map(|it| it.map(|d| device_name(&d)).collect())
        .unwrap_or_default()
}

pub fn start_output(name: Option<&str>, master: f32) -> Result<AudioOut> {
    let host = host();
    let device = name
        .and_then(|n| host.output_devices().ok()?.find(|d| device_name(d) == n))
        .or_else(|| host.default_output_device())
        .ok_or_else(|| anyhow!("no audio output device"))?;
    let supported = device.default_output_config()?;
    let format = supported.sample_format();
    let buffer = match supported.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => {
            cpal::BufferSize::Fixed(LOW_LATENCY_FRAMES.clamp(*min, *max))
        }
        cpal::SupportedBufferSize::Unknown => cpal::BufferSize::Default,
    };
    let mut config: cpal::StreamConfig = supported.into();
    config.buffer_size = buffer;
    let rate = config.sample_rate;
    let (tx, rx) = bounded(1024);
    let peak = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let mixer = Mixer::new(rate as f32, rx, master, peak.clone());
    let fired = mixer.fired_rx.clone();
    let recorded = mixer.rec_rx.clone();
    let trash = mixer.trash_rx.clone();
    let captured = mixer.cap_rx.clone();
    let loop_state = mixer.loop_state.clone();
    let mix = mixer.mix_tx.clone();
    let levels = mixer.levels_rx.clone();
    let fx_trash = mixer.fx_trash_rx.clone();
    let stream = match format {
        SampleFormat::F32 => build_output::<f32>(&device, &config, mixer)?,
        SampleFormat::I16 => build_output::<i16>(&device, &config, mixer)?,
        SampleFormat::I32 => build_output::<i32>(&device, &config, mixer)?,
        SampleFormat::U16 => build_output::<u16>(&device, &config, mixer)?,
        f => return Err(anyhow!("unsupported output sample format {f}")),
    };
    stream.play()?;
    Ok(AudioOut {
        tx,
        rate,
        device_name: device_name(&device),
        peak,
        fired,
        recorded,
        trash,
        captured,
        loop_state,
        mix,
        levels,
        fx_trash,
        _stream: stream,
    })
}

fn build_output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut mixer: Mixer,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    let mut buf: Vec<[f32; 2]> = Vec::new();
    Ok(device.build_output_stream(
        *config,
        move |data: &mut [T], _| {
            let frames = data.len() / channels;
            buf.resize(frames, [0.0; 2]);
            mixer.render(&mut buf);
            for (out, f) in data.chunks_mut(channels).zip(&buf) {
                for (c, s) in out.iter_mut().enumerate() {
                    *s = T::from_sample(if c % 2 == 0 { f[0] } else { f[1] });
                }
            }
        },
        |e| log::warn!("audio output: {e}"),
        None,
    )?)
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

pub struct Recorder {
    pub rx: Receiver<Vec<[f32; 2]>>,
    pub rate: u32,
    pub device_name: String,
    _stream: cpal::Stream,
}

pub fn start_input(name: Option<&str>) -> Result<Recorder> {
    let host = host();
    let device = name
        .and_then(|n| host.input_devices().ok()?.find(|d| device_name(d) == n))
        .or_else(|| host.default_input_device())
        .ok_or_else(|| anyhow!("no audio input device"))?;
    let supported = device.default_input_config()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (tx, rx) = bounded(4096);
    let stream = match format {
        SampleFormat::F32 => build_input::<f32>(&device, &config, tx)?,
        SampleFormat::I16 => build_input::<i16>(&device, &config, tx)?,
        SampleFormat::I32 => build_input::<i32>(&device, &config, tx)?,
        SampleFormat::U16 => build_input::<u16>(&device, &config, tx)?,
        f => return Err(anyhow!("unsupported input sample format {f}")),
    };
    stream.play()?;
    Ok(Recorder {
        rx,
        rate: config.sample_rate,
        device_name: device_name(&device),
        _stream: stream,
    })
}

fn build_input<T: SizedSample>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: Sender<Vec<[f32; 2]>>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    Ok(device.build_input_stream(
        *config,
        move |data: &[T], _| {
            let chunk: Vec<[f32; 2]> = data
                .chunks(channels)
                .map(|f| {
                    let l = f[0].to_sample::<f32>();
                    let r = if channels > 1 {
                        f[1].to_sample::<f32>()
                    } else {
                        l
                    };
                    [l, r]
                })
                .collect();
            let _ = tx.try_send(chunk);
        },
        |e| log::warn!("audio input: {e}"),
        None,
    )?)
}

/// Trim leading/trailing silence and optionally normalise.
pub fn process_recording(frames: &mut Vec<[f32; 2]>, rate: u32, trim: bool, normalize: bool) {
    if trim {
        let threshold = 0.01; // about -40 dBFS
        let loud = |f: &[f32; 2]| f[0].abs().max(f[1].abs()) > threshold;
        if let (Some(start), Some(end)) =
            (frames.iter().position(loud), frames.iter().rposition(loud))
        {
            let pre = (rate as usize / 200).min(start); // keep 5 ms before the onset
            let post = (rate as usize / 20).min(frames.len() - 1 - end); // and 50 ms tail
            frames.truncate(end + post + 1);
            frames.drain(..start - pre);
        } else {
            frames.clear();
        }
    }
    if normalize {
        let peak = frames
            .iter()
            .fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
        if peak > 1e-4 {
            let g = 0.891 / peak; // -1 dBFS
            for f in frames.iter_mut() {
                f[0] *= g;
                f[1] *= g;
            }
        }
    }
}

/// File name for a new recording.
pub fn recording_path(library: &Path) -> PathBuf {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dir = library.join("Recordings");
    let mut n = 1;
    loop {
        let p = dir.join(format!("rec_{ts}_{n}.wav"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

#[cfg(test)]
mod mixer_tests {
    use super::*;

    fn mixer() -> (Mixer, Sender<AudioCmd>) {
        let (tx, rx) = bounded(64);
        let m = Mixer::new(
            48_000.0,
            rx,
            1.0,
            Arc::new(std::sync::atomic::AtomicU32::new(0)),
        );
        (m, tx)
    }

    fn click() -> Arc<Sample> {
        Arc::new(Sample {
            frames: vec![[0.5, 0.5]; 2400],
            rate: 48_000,
        })
    }

    fn first_sound(m: &mut Mixer, frames: usize) -> Option<usize> {
        let mut buf = vec![[0.0f32; 2]; frames];
        m.render(&mut buf);
        buf.iter().position(|f| f[0].abs() > 1e-3)
    }

    #[test]
    fn step_snaps_hits_to_the_grid() {
        let (mut m, tx) = mixer();
        // 120 BPM: a beat is 24000 samples, 1/16 = 6000
        tx.send(AudioCmd::Metronome {
            on: false,
            bpm: 120.0,
        })
        .unwrap();
        assert_eq!(first_sound(&mut m, 3000), None);
        tx.send(AudioCmd::Quantize(0.25)).unwrap();
        tx.send(AudioCmd::Play {
            key: 1,
            sample: click(),
            gain: 1.0,
            pitch: 1.0,
            pan: 0.0,
            choke: 0,
            track: 0,
        })
        .unwrap();
        // hit at 3000 (half way): plays on the next line, 6000
        let at = first_sound(&mut m, 6000).expect("sound");
        assert_eq!(3000 + at, 6000);
    }

    #[test]
    fn released_before_start_still_plays_a_short_note() {
        let (mut m, tx) = mixer();
        tx.send(AudioCmd::Metronome {
            on: false,
            bpm: 120.0,
        })
        .unwrap();
        first_sound(&mut m, 3000);
        tx.send(AudioCmd::Quantize(0.25)).unwrap();
        tx.send(AudioCmd::NoteOn {
            key: 7,
            note: 60.0,
            vel: 0.8,
        })
        .unwrap();
        tx.send(AudioCmd::NoteOff { key: 7 }).unwrap();
        assert!(first_sound(&mut m, 6000).is_some());
    }

    /// Within a sample of the expected position.
    fn near(got: Option<usize>, want: usize) {
        let got = got.expect("sound");
        assert!(got.abs_diff(want) <= 1, "{got} != {want}");
    }

    fn hit(tx: &Sender<AudioCmd>, key: u32) {
        tx.send(AudioCmd::Play {
            key,
            sample: click(),
            gain: 1.0,
            pitch: 1.0,
            pan: 0.0,
            choke: 0,
            track: 0,
        })
        .unwrap();
    }

    /// 120 BPM, one bar loop: a beat is 24000 samples, the loop 96000.
    fn looper() -> (Mixer, Sender<AudioCmd>) {
        let (mut m, tx) = mixer();
        tx.send(AudioCmd::Metronome {
            on: false,
            bpm: 120.0,
        })
        .unwrap();
        tx.send(AudioCmd::Loop(LoopCmd::Length(4.0))).unwrap();
        first_sound(&mut m, 5000); // the loop is not running yet: free time
        (m, tx)
    }

    #[test]
    fn looper_starts_on_the_first_hit_and_repeats_the_layer() {
        let (mut m, tx) = looper();
        tx.send(AudioCmd::Loop(LoopCmd::Record(Some(0)))).unwrap();
        hit(&tx, 1); // beat one
        assert_eq!(first_sound(&mut m, 24_000), Some(0));
        hit(&tx, 2); // beat two
        assert_eq!(first_sound(&mut m, 24_000), Some(0));
        tx.send(AudioCmd::Loop(LoopCmd::Record(None))).unwrap();
        assert_eq!(first_sound(&mut m, 47_000), None);
        // second time round: both hits come back on their beats
        near(first_sound(&mut m, 10_000), 1000);
        near(first_sound(&mut m, 20_000), 15_000);
        assert_eq!(m.fired_rx.try_iter().count(), 2);
        // and nothing was recorded twice
        assert_eq!(m.layers[0].events.len(), 2);
    }

    #[test]
    fn looper_layers_mute_clear_and_stop() {
        let (mut m, tx) = looper();
        tx.send(AudioCmd::Loop(LoopCmd::Record(Some(0)))).unwrap();
        hit(&tx, 1);
        first_sound(&mut m, 24_000);
        tx.send(AudioCmd::Loop(LoopCmd::Record(Some(1)))).unwrap();
        hit(&tx, 2);
        first_sound(&mut m, 24_000);
        tx.send(AudioCmd::Loop(LoopCmd::Record(None))).unwrap();
        tx.send(AudioCmd::Loop(LoopCmd::Mute {
            layer: 0,
            muted: true,
        }))
        .unwrap();
        assert_eq!(first_sound(&mut m, 48_000), None);
        // layer 1 is muted, layer 2 still plays on beat two
        near(first_sound(&mut m, 48_000), 24_000);
        tx.send(AudioCmd::Loop(LoopCmd::Clear(1))).unwrap();
        tx.send(AudioCmd::Loop(LoopCmd::Mute {
            layer: 0,
            muted: false,
        }))
        .unwrap();
        first_sound(&mut m, 47_000);
        near(first_sound(&mut m, 48_000), 1000);
        tx.send(AudioCmd::Loop(LoopCmd::Run(false))).unwrap();
        first_sound(&mut m, 48_000);
        assert_eq!(first_sound(&mut m, 96_000), None);
    }

    #[test]
    fn a_channel_can_be_set_from_data_and_bounced() {
        let ev = |pos: f64| LoopEv {
            pos,
            cmd: AudioCmd::Play {
                key: layer_key(0, 1),
                sample: click(),
                gain: 1.0,
                pitch: 1.0,
                pan: 0.0,
                choke: 0,
                track: 0,
            },
        };
        // one bar at 120 BPM with hits on beats one and three, played twice
        let out = bounce(
            48_000,
            120.0,
            4.0,
            vec![vec![ev(0.0), ev(2.0)]],
            crate::synth::Instrument::Piano,
            &crate::mixer::MixerState::default(),
            2,
            0.5,
        );
        assert_eq!(out.len(), 96_000 * 2 + 24_000);
        let loud = |at: usize| out[at][0].abs() > 0.1;
        for hit in [100, 48_100, 96_100, 144_100] {
            assert!(loud(hit), "no hit at {hit}");
        }
        assert!(!loud(30_000) && !loud(200_000));
    }

    /// Effects on the mixer delay the sound; a bounce removes that delay so
    /// the hits land where they would without effects.
    #[test]
    fn bounce_compensates_effect_latency() {
        let ev = |track: u8| LoopEv {
            pos: 0.0,
            cmd: AudioCmd::Play {
                key: layer_key(0, 1),
                sample: click(),
                gain: 1.0,
                pitch: 1.0,
                pan: 0.0,
                choke: 0,
                track,
            },
        };
        let mut mixer = crate::mixer::MixerState::default();
        mixer.tracks[3].slots.push(crate::mixer::Slot::new("saturator"));
        mixer.tracks[0].slots.push(crate::mixer::Slot::new("saturator"));
        let render = |track: u8, m: &crate::mixer::MixerState| {
            bounce(48_000, 120.0, 4.0, vec![vec![ev(track)]], crate::synth::Instrument::Piano, m, 1, 0.1)
        };
        let dry = render(0, &crate::mixer::MixerState::default());
        let wet = render(3, &mixer);
        assert_eq!(dry.len(), wet.len());
        let first = |o: &[[f32; 2]]| o.iter().position(|f| f[0].abs() > 0.05);
        let (a, b) = (first(&dry).unwrap(), first(&wet).unwrap());
        assert!(a.abs_diff(b) <= 2, "dry {a}, wet {b}");
    }

    #[test]
    fn recording_is_reported_back() {
        let (mut m, tx) = looper();
        tx.send(AudioCmd::Loop(LoopCmd::Record(Some(2)))).unwrap();
        hit(&tx, 5);
        first_sound(&mut m, 24_000);
        tx.send(AudioCmd::Release { key: 5 }).unwrap();
        first_sound(&mut m, 100);
        let got: Vec<RecEv> = m.rec_rx.try_iter().collect();
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].layer, got[0].key, got[0].on), (2, 5, Some(1.0)));
        assert!(got[0].pos.abs() < 1e-3 && (got[1].pos - 1.0).abs() < 1e-2);
        assert_eq!(got[1].on, None);
    }

    #[test]
    fn auto_repeats_a_pad_on_the_grid() {
        let (mut m, tx) = looper();
        tx.send(AudioCmd::Auto {
            key: AUTO_KEY | 3,
            every: 2.0,
            cmd: Some(Box::new(AudioCmd::Play {
                key: AUTO_KEY | 3,
                sample: click(),
                gain: 1.0,
                pitch: 1.0,
                pan: 0.0,
                choke: 0,
                track: 0,
            })),
        })
        .unwrap();
        // clock is at 5000: the next two-beat line is 48000
        near(first_sound(&mut m, 60_000), 43_000);
        near(first_sound(&mut m, 48_000), 31_000);
        tx.send(AudioCmd::AutoClear).unwrap();
        first_sound(&mut m, 10_000);
        assert_eq!(first_sound(&mut m, 96_000), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_and_normalize() {
        let mut f = vec![[0.0, 0.0]; 1000];
        f.extend(vec![[0.5, -0.25]; 100]);
        f.extend(vec![[0.0, 0.0]; 1000]);
        process_recording(&mut f, 1000, true, true);
        assert!(f.len() < 200 && f.len() > 100, "{}", f.len());
        let peak = f.iter().fold(0.0f32, |m, x| m.max(x[0].abs()));
        assert!((peak - 0.891).abs() < 1e-3);
    }

    #[test]
    fn wav_roundtrip() {
        let dir = std::env::temp_dir().join("padisah_test");
        let p = dir.join("t.wav");
        let frames: Vec<[f32; 2]> = (0..4800)
            .map(|i| [(i as f32 * 0.01).sin() * 0.5, 0.0])
            .collect();
        save_wav(&p, &frames, 48000).unwrap();
        let s = load_sample(&p).unwrap();
        assert_eq!(s.rate, 48000);
        assert_eq!(s.frames.len(), 4800);
        assert!((s.frames[100][0] - frames[100][0]).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(dir);
    }
}
