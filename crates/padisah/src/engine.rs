//! The control engine. Runs on its own thread: talks to the controller,
//! implements the three modes (Sampler, MIDI, Keys), drives the lights,
//! animations and display, and shares its state with the desktop app.

use crate::audio::{
    self, AUTO_KEY, AudioCmd, AudioOut, LOOP_LAYERS, LoopCmd, LoopEv, PREVIEW_KEY, RecEv, Recorder,
    Sample,
};
use crate::brand;
use crate::config::{
    Aftertouch, EncoderMode, GROUPS, Mode, PADS, PadMode, Session, Settings, StripMode, TouchMode,
    group_letter,
};
use crate::fx::Fx;
use crate::keys::{self, KeySender};
use crate::library::{self, LibraryEntry, SampleCache};
use crate::midi::MidiIo;
use crate::synth;
use crate::theme::{self, BootAnimation, HitEffect, HitStyle, IdleAnimation, Theme};
use crossbeam_channel::{Receiver, Sender, unbounded};
use padisah_hw::{Button, Canvas, Controller, Detected, Hub, InputEvent, Rgb};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Shared state and commands
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Status {
    pub device: Option<String>,
    pub unsupported: Vec<Detected>,
    pub audio: String,
    pub midi: String,
    pub keys: String,
    /// Colours currently shown on the pads (for the on-screen mirror).
    pub pad_colors: [Rgb; PADS],
    /// Copy of the controller display.
    pub screen: Option<(usize, usize, Vec<u8>)>,
    pub armed: bool,
    pub recording: Option<(usize, f32)>,
    pub input_level: f32,
    pub output_level: f32,
    pub browsing: bool,
    pub browse_index: usize,
    /// The app's left panel shows kits (set by the app): the wheel browses kits.
    pub browse_kits: bool,
    pub kit_index: usize,
    pub selected_pad: usize,
    pub message: String,
    pub octave: i32,
    /// Perform effect latched on.
    pub fx_on: bool,
    /// Last build-up roll position (Mod strip).
    pub mod_depth: f32,
    /// Looper transport, for the app.
    pub loop_run: bool,
    pub loop_pos: f32,
    pub loop_rec: bool,
    pub loop_target: usize,
    /// Mixer track levels.
    pub mixer: crate::mixer::Levels,
    /// Seconds of output recorded so far, while a take is running.
    pub take: Option<f32>,
}

pub struct Shared {
    pub settings: Settings,
    pub session: Session,
    pub theme: Theme,
    pub library: Arc<Vec<LibraryEntry>>,
    pub status: Status,
}

pub type SharedRef = Arc<Mutex<Shared>>;

#[derive(Debug)]
pub enum Command {
    SetTouch(TouchMode),
    SetPadMode(PadMode),
    SetFx(Fx),
    ToggleFx,
    SetInstrument(crate::synth::Instrument),
    TriggerPad {
        pad: usize,
        velocity: f32,
    },
    /// Show a pad's hit effect without playing anything.
    PreviewLight {
        pad: usize,
    },
    ReleasePad {
        pad: usize,
    },
    Preview(PathBuf),
    /// Assign a file to a pad of the current group (and load it).
    Assign {
        pad: usize,
        path: PathBuf,
    },
    SetMode(Mode),
    ToggleArm,
    /// Settings were edited; re-apply audio / MIDI / metronome.
    SettingsChanged {
        audio: bool,
        midi: bool,
    },
    ThemeChanged,
    RescanLibrary,
    StopAll,
    /// Looper transport from the app.
    LoopPlay(bool),
    LoopRec(bool),
    LoopRestart,
    LoopSelect(usize),
    LoopUndo,
    /// Record the output to a file on / off.
    ToggleTake,
    /// Render the loop to a WAV file, this many times through.
    Bounce {
        path: PathBuf,
        repeats: u32,
    },
    Quit,
}

// ---------------------------------------------------------------------------
// Finger vibrato
// ---------------------------------------------------------------------------

/// Reads a finger vibrato from the pressure of a held pad (used as a volume
/// wobble, not pitch). The pads only sense
/// pressure, so a rocking or sliding finger shows up as a pressure wobble.
/// Measured on hardware (pressure 0..4095, a report every ~21 ms):
///
/// * a normal hold is steady (±30),
/// * a slow press ramps up over ~0.5 s and down again on release,
/// * a finger vibrato wobbles ±150..500 at 2-6 Hz.
///
/// Two cascaded high-passes remove the ramps entirely (a ramp through two
/// first-order high-passes settles to zero), and the vibrato only opens once
/// the signal has changed direction a few times with real amplitude.
#[derive(Clone, Copy)]
pub struct FingerVibrato {
    started: Instant,
    last: Instant,
    first: bool,
    h1: f32,
    h2: f32,
    x1: f32,
    x2: f32,
    lp: f32,
    sign: i8,
    /// Times of the last direction changes.
    cross: [Option<Instant>; 4],
    peak: f32,
    gate: f32,
    avg: f32,
}

impl FingerVibrato {
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            last: now,
            first: true,
            h1: 0.0,
            h2: 0.0,
            x1: 0.0,
            x2: 0.0,
            lp: 0.0,
            sign: 0,
            cross: [None; 4],
            peak: 0.0,
            gate: 0.0,
            avg: 0.0,
        }
    }

    /// Feed one pressure report (0..1); returns the wobble, about -0.6..0.6.
    pub fn step(&mut self, now: Instant, p: f32) -> f32 {
        let dt = now.duration_since(self.last).as_secs_f32().clamp(1e-3, 0.2);
        self.last = now;
        if self.first {
            self.first = false;
            self.x1 = p;
            self.avg = p;
        }
        let hp = |fc: f32| {
            let rc = 1.0 / (std::f32::consts::TAU * fc);
            rc / (rc + dt)
        };
        let a = hp(2.0);
        self.h1 = a * (self.h1 + p - self.x1);
        self.x1 = p;
        self.h2 = a * (self.h2 + self.h1 - self.x2);
        self.x2 = self.h1;
        let rc = 1.0 / (std::f32::consts::TAU * 10.0);
        self.lp += (self.h2 - self.lp) * (dt / (rc + dt));
        let y = self.lp;
        self.avg += (p - self.avg) * (dt / 0.4).min(1.0);

        // direction changes, with a little hysteresis
        let band = 0.008;
        if (y > band && self.sign <= 0) || (y < -band && self.sign >= 0) {
            self.sign = if y > 0.0 { 1 } else { -1 };
            self.cross.rotate_right(1);
            self.cross[0] = Some(now);
        }
        let recent = self
            .cross
            .iter()
            .flatten()
            .filter(|c| now.duration_since(**c).as_secs_f32() < 0.5)
            .count();
        self.peak = y.abs().max(self.peak * (-dt / 0.3).exp());
        let letting_go = p < self.avg * 0.5;
        let open = recent >= 3
            && self.peak > 0.015
            && !letting_go
            && now.duration_since(self.started).as_secs_f32() > 0.1;
        let target = if open { 1.0 } else { 0.0 };
        self.gate += (target - self.gate) * (dt / 0.12).min(1.0);
        if letting_go {
            self.gate = 0.0;
        }
        (y * 5.0 * self.gate).clamp(-0.6, 0.6)
    }
}

// ---------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------

use crate::song::{BAR_CHOICES as LOOP_BARS, Note, Song};

/// Auto repeat intervals in beats.
const AUTO_RATES: [(f32, &str); 6] = [
    (8.0, "2 BARS"),
    (4.0, "1 BAR"),
    (2.0, "2 BEATS"),
    (1.0, "1 BEAT"),
    (0.5, "1/8"),
    (0.25, "1/16"),
];

const REPEAT_RATES: [(f32, &str); 6] = [
    (1.0, "1/4"),
    (0.5, "1/8"),
    (1.0 / 3.0, "1/8T"),
    (0.25, "1/16"),
    (1.0 / 6.0, "1/16T"),
    (0.125, "1/32"),
];
const MAX_RECORD_S: f32 = 60.0;
/// Voice key of the note played by the touch strip itself.
const RIBBON_KEY: u32 = 900;
/// Velocity of a pad pressed too slowly for the hardware to report a hit.
const SLOW_PRESS_VELOCITY: f32 = 0.35;
/// Voice keys of chord notes: CHORD_KEY + pad * 4 + note.
const CHORD_KEY: u32 = 200;
const BOOT_SECS: f32 = 3.6;

/// The output being written to a file.
struct Take {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    path: PathBuf,
    frames: u64,
    rate: u32,
}

struct Recording {
    pad: Option<usize>,
    rec: Recorder,
    frames: Vec<[f32; 2]>,
    started: Instant,
}

/// A flash scheduled for later (ripples, sparkles).
struct Ripple {
    pad: usize,
    at: Instant,
    strength: f32,
    color: Rgb,
    slow: bool,
}

pub struct Engine {
    shared: SharedRef,
    rx: Receiver<Command>,
    hub: Option<Hub>,
    dev: Option<Box<dyn Controller>>,
    last_scan: Instant,
    audio: Option<AudioOut>,
    midi: Option<MidiIo>,
    keys: Option<KeySender>,
    cache: SampleCache,

    held: [bool; 41],
    pad_down: [bool; PADS],
    pad_pressure: [f32; PADS],
    /// Finger vibrato detector per pad.
    vib: [FingerVibrato; PADS],
    flash: [f32; PADS],
    flash_color: [Rgb; PADS],
    /// Glow effect: this pad fades out slowly.
    flash_slow: [bool; PADS],
    dither: Dither,
    ripples: Vec<Ripple>,
    last_input: Instant,
    boot: Option<Instant>,
    last_led: Instant,
    last_render: Instant,
    last_screen: Instant,
    start: Instant,
    rng: u32,

    // sampler
    /// Touch strip position while touched.
    strip_pos: Option<f32>,
    /// Where the current touch started (Notes slide is relative to it).
    strip_anchor: Option<f32>,
    /// Strip is playing a note by itself (Notes mode, no pad held).
    ribbon: bool,
    mod_depth: f32,
    /// Level meter on the strip, 0..1 (dB scaled).
    vu: f32,
    /// Perform effect latched on.
    fx_on: bool,
    fx_amount: f32,
    browsing: bool,
    browse_idx: usize,
    kit_idx: usize,
    kits: Vec<crate::kit::InstalledKit>,
    browse_last: Instant,
    recording: Option<Recording>,
    repeat_next: [Option<Instant>; PADS],
    /// Looper: recording into `loop_target`, which layers hold something,
    /// which are muted, and the loop length in bars.
    loop_rec: bool,
    loop_target: usize,
    loop_has: [bool; LOOP_LAYERS],
    loop_muted: [bool; LOOP_LAYERS],
    loop_bars: u32,
    /// Looper view (Group): the pads show and select the loop channels.
    loop_view: bool,
    /// A pad was used while Group was held: releasing Group closes the view.
    group_used: bool,
    loop_fired: [Option<Instant>; LOOP_LAYERS],
    /// The groups and song the mixer currently plays; when the session
    /// differs (an edit in the app, a new kit) the channels are sent again.
    song_synced: Option<(Vec<crate::config::Group>, Song)>,
    mixer_synced: Option<crate::mixer::MixerState>,
    song_checked: Instant,
    /// Notes being held while recording: (channel, key, instrument) -> note index.
    rec_open: std::collections::HashMap<(u8, u32, bool), usize>,
    /// The channel as it was before the last recording, for undo.
    loop_undo: Option<(usize, Vec<Note>)>,
    /// Recording the output to a file.
    take: Option<Take>,
    /// Auto repeat: index into AUTO_RATES for the next pad, and the pads
    /// that repeat (voice key, rate index).
    auto_rate: usize,
    autos: Vec<(u32, usize)>,
    repeat_vel: [f32; PADS],
    repeat_rate: usize,
    selected: usize,
    taps: Vec<Instant>,

    // midi
    octave: i32,
    fixed_vel: bool,
    midi_notes: [Option<u8>; PADS],
    last_at: [u8; PADS],
    enc_abs: i32,
    btn_fb: [u8; 41],
    pad_fb: [Option<u8>; PADS],

    // keys
    key_down: [Vec<keys::Key>; PADS],
    btn_keys_down: Vec<(Button, Vec<keys::Key>)>,

    message: (String, String),
    last_saved: Option<(Settings, Session)>,
    last_save_check: Instant,
}

pub fn spawn(shared: SharedRef) -> (Sender<Command>, std::thread::JoinHandle<()>) {
    let (tx, rx) = unbounded();
    let handle = std::thread::Builder::new()
        .name("padisah-engine".into())
        .spawn(move || Engine::new(shared, rx).run())
        .expect("spawn engine");
    (tx, handle)
}

fn now_secs(start: Instant) -> f32 {
    start.elapsed().as_secs_f32()
}

impl Engine {
    fn new(shared: SharedRef, rx: Receiver<Command>) -> Self {
        let now = Instant::now();
        Self {
            shared,
            rx,
            hub: None,
            dev: None,
            last_scan: now - Duration::from_secs(10),
            audio: None,
            midi: None,
            keys: None,
            cache: SampleCache::new(),
            held: [false; 41],
            pad_down: [false; PADS],
            pad_pressure: [0.0; PADS],
            vib: [FingerVibrato::new(now); PADS],
            flash: [0.0; PADS],
            flash_color: [Rgb::BLACK; PADS],
            flash_slow: [false; PADS],
            dither: Dither::new(),
            ripples: Vec::new(),
            last_input: now,
            boot: None,
            last_led: now,
            last_render: now,
            last_screen: now,
            start: now,
            rng: 0x1234_5678,
            strip_pos: None,
            strip_anchor: None,
            ribbon: false,
            mod_depth: 0.0,
            vu: 0.0,
            fx_on: false,
            fx_amount: 0.5,
            browsing: false,
            browse_idx: 0,
            kit_idx: 0,
            kits: Vec::new(),
            browse_last: now,
            recording: None,
            repeat_next: [None; PADS],
            loop_rec: false,
            loop_target: 0,
            loop_has: [false; LOOP_LAYERS],
            loop_muted: [false; LOOP_LAYERS],
            loop_bars: 4,
            loop_view: false,
            group_used: false,
            loop_fired: [None; LOOP_LAYERS],
            song_synced: None,
            mixer_synced: None,
            song_checked: Instant::now(),
            rec_open: Default::default(),
            loop_undo: None,
            take: None,
            auto_rate: 2,
            autos: Vec::new(),
            repeat_vel: [0.0; PADS],
            repeat_rate: 3,
            selected: 0,
            taps: Vec::new(),
            octave: 0,
            fixed_vel: false,
            midi_notes: [None; PADS],
            last_at: [0; PADS],
            enc_abs: 64,
            btn_fb: [0; 41],
            pad_fb: [None; PADS],
            key_down: Default::default(),
            btn_keys_down: Vec::new(),
            message: ("PADISAH".into(), String::new()),
            last_saved: None,
            last_save_check: now,
        }
    }

    fn run(mut self) {
        match Hub::new() {
            Ok(h) => self.hub = Some(h),
            Err(e) => log::error!("HID init failed: {e}"),
        }
        self.start_audio();
        {
            let mut sh = self.shared.lock();
            let mode = sh.settings.mode;
            sh.library = Arc::new(library::scan(&sh.settings.library_dirs));
            let session = sh.session.clone();
            drop(sh);
            self.request_session_samples(&session);
            self.enter_mode(mode);
        }
        self.apply_metronome();
        let inst = self.shared.lock().settings.sampler.instrument;
        self.audio(AudioCmd::Instrument(inst));
        // last_saved stays None, so the first autosave writes everything

        let mut events = Vec::new();
        loop {
            // 1. controller
            if self.dev.is_none() {
                self.try_connect();
                std::thread::sleep(Duration::from_millis(4));
            } else {
                events.clear();
                let r = self.dev.as_mut().unwrap().poll(&mut events, 2);
                if let Err(e) = r {
                    log::warn!("controller disconnected: {e}");
                    self.disconnect();
                }
            }

            // 2. commands from the desktop app
            let mut quit = false;
            while let Ok(cmd) = self.rx.try_recv() {
                if matches!(cmd, Command::Quit) {
                    quit = true;
                } else {
                    self.command(cmd);
                }
            }
            if quit {
                break;
            }

            // 3. hardware events
            for ev in events.drain(..) {
                self.input(ev);
            }

            // 4. MIDI feedback, sample loading, recording, note repeat
            if let Some(m) = &self.midi {
                let msgs: Vec<Vec<u8>> = m.rx.try_iter().collect();
                for msg in msgs {
                    self.midi_feedback(&msg);
                }
            }
            self.cache.poll();
            self.update_recording();
            self.update_repeat();
            self.loop_feedback();

            if self.browsing && self.browse_last.elapsed() > Duration::from_secs(10) {
                self.close_browser();
            }

            // 5. output
            if self.last_led.elapsed() >= Duration::from_millis(8) {
                self.last_led = Instant::now();
                let screen = self.last_screen.elapsed() >= Duration::from_millis(33);
                if screen {
                    self.last_screen = Instant::now();
                }
                self.render(screen);
            }
            if self.last_save_check.elapsed() >= Duration::from_secs(3) {
                self.last_save_check = Instant::now();
                self.autosave();
            }
        }

        // shutdown
        self.release_all_keys();
        self.all_midi_notes_off();
        self.autosave();
        if let Some(d) = &mut self.dev {
            let _ = d.blackout();
        }
    }

    // -- connection ---------------------------------------------------------

    fn try_connect(&mut self) {
        if self.last_scan.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.last_scan = Instant::now();
        // screenshots and demos: run without touching any controller
        if std::env::var_os("PADISAH_NO_DEVICE").is_some() {
            return;
        }
        let Some(hub) = &mut self.hub else { return };
        let unsupported: Vec<Detected> = hub.scan().into_iter().filter(|d| !d.supported).collect();
        match hub.open_first() {
            Ok(Some(dev)) => {
                let name = dev.info().name.to_string();
                log::info!("connected: {name}");
                self.dev = Some(dev);
                self.boot = Some(Instant::now());
                self.held = [false; 41];
                self.pad_down = [false; PADS];
                let mut sh = self.shared.lock();
                sh.status.device = Some(name);
                sh.status.unsupported = unsupported;
            }
            Ok(None) => self.shared.lock().status.unsupported = unsupported,
            Err(e) => {
                let mut sh = self.shared.lock();
                if sh.status.message.is_empty() {
                    log::warn!("could not open controller: {e}");
                }
                sh.status.message = format!("Cannot open controller: {e}");
            }
        }
    }

    fn disconnect(&mut self) {
        self.dev = None;
        self.release_all_keys();
        self.all_midi_notes_off();
        self.held = [false; 41];
        self.pad_down = [false; PADS];
        self.repeat_next = [None; PADS];
        self.shared.lock().status.device = None;
    }

    // -- services -------------------------------------------------------------

    fn start_audio(&mut self) {
        self.audio = None;
        let (out, master) = {
            let sh = self.shared.lock();
            (
                sh.settings.audio.output_device.clone(),
                sh.settings.audio.master,
            )
        };
        let status = match audio::start_output(out.as_deref(), master) {
            Ok(a) => {
                let s = format!("{} · {} Hz", a.device_name, a.rate);
                self.audio = Some(a);
                self.mixer_synced = None;
                // a new mixer knows nothing yet
                self.song_synced = None;
                self.take = None;
                self.autos.clear();
                s
            }
            Err(e) => format!("Audio error: {e}"),
        };
        log::info!("audio: {status}");
        self.shared.lock().status.audio = status;
    }

    fn audio(&self, cmd: AudioCmd) {
        if let Some(a) = &self.audio {
            let _ = a.tx.try_send(cmd);
        }
    }

    fn apply_metronome(&self) {
        let (on, bpm) = {
            let sh = self.shared.lock();
            (
                sh.settings.sampler.metronome && sh.settings.mode == Mode::Sampler,
                sh.settings.sampler.bpm,
            )
        };
        self.audio(AudioCmd::Metronome { on, bpm });
    }

    fn enter_mode(&mut self, mode: Mode) {
        self.instrument_all_off();
        self.fx_on = false;
        self.audio(AudioCmd::Build {
            active: false,
            amount: 0.0,
            snap: true,
        });
        self.audio(AudioCmd::Bend(0.0));
        let fx = self.shared.lock().settings.sampler.fx;
        self.audio(AudioCmd::Fx {
            fx,
            active: false,
            amount: 0.5,
        });
        self.release_all_keys();
        self.all_midi_notes_off();
        self.repeat_next = [None; PADS];
        self.browsing = false;
        if self.recording.is_some() {
            self.recording = None;
        }
        let settings = {
            let mut sh = self.shared.lock();
            sh.settings.mode = mode;
            sh.status.armed = false;
            sh.status.recording = None;
            sh.settings.clone()
        };
        // MIDI ports only exist while in MIDI mode
        if mode == Mode::Midi {
            if self.midi.is_none() {
                let m = MidiIo::open(&settings.midi);
                self.shared.lock().status.midi = m.status.clone();
                self.midi = Some(m);
            }
        } else {
            self.midi = None;
            self.shared.lock().status.midi = "inactive (Sampler/Keys mode)".into();
        }
        if mode == Mode::Keys && self.keys.is_none() {
            let status = match KeySender::new() {
                Ok(k) => {
                    self.keys = Some(k);
                    "virtual keyboard ready".to_string()
                }
                Err(e) => format!("Keyboard error: {e}"),
            };
            self.shared.lock().status.keys = status;
        }
        self.apply_metronome();
        self.say(mode.label(), "MODE");
    }

    fn say(&mut self, big: impl Into<String>, small: impl Into<String>) {
        self.message = (big.into(), small.into());
        let m = format!("{} {}", self.message.0, self.message.1);
        self.shared.lock().status.message = m.trim().to_string();
    }

    fn request_session_samples(&mut self, session: &Session) {
        for g in &session.groups {
            for p in &g.pads {
                if let Some(s) = &p.sample {
                    match p.stretch_cents() {
                        Some(c) => {
                            self.cache.get_stretched(s, c);
                        }
                        None => self.cache.request(s),
                    }
                }
            }
        }
    }

    /// What a pad plays and at what rate. Resample changes the playback
    /// rate; Stretch plays a pitch-shifted copy at its own rate. Ok(None):
    /// still loading (already requested).
    fn slot_sound(&mut self, slot: &crate::config::PadSlot) -> Option<(Arc<Sample>, f32)> {
        let path = slot.sample.as_ref()?;
        if let Some(c) = slot.stretch_cents() {
            return self.cache.get_stretched(path, c).map(|s| (s, 1.0));
        }
        match self.cache.get(path) {
            Some(s) => Some((s, 2f32.powf(slot.tune / 12.0))),
            None => {
                self.cache.request(path);
                None
            }
        }
    }

    fn autosave(&mut self) {
        let (settings, session) = {
            let sh = self.shared.lock();
            (sh.settings.clone(), sh.session.clone())
        };
        let changed_settings = self.last_saved.as_ref().is_none_or(|(s, _)| *s != settings);
        let changed_session = self.last_saved.as_ref().is_none_or(|(_, s)| *s != session);
        if changed_settings {
            settings.save();
        }
        if changed_session {
            session.save();
            self.request_session_samples(&session);
            let keep: HashSet<PathBuf> = session
                .groups
                .iter()
                .flat_map(|g| g.pads.iter().filter_map(|p| p.sample.clone()))
                .collect();
            let keep_stretched: HashSet<(PathBuf, i32)> = session
                .groups
                .iter()
                .flat_map(|g| g.pads.iter())
                .filter_map(|p| Some((p.sample.clone()?, p.stretch_cents()?)))
                .collect();
            self.cache.retain(&keep, &keep_stretched);
        }
        self.last_saved = Some((settings, session));
    }

    // -- desktop app commands -------------------------------------------------

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::TriggerPad { pad, velocity } => self.pad_down(pad, velocity),
            Command::ReleasePad { pad } => self.pad_up(pad),
            Command::PreviewLight { pad } => {
                let mode = self.mode();
                self.hit(pad, 0.9, mode);
            }
            Command::Preview(path) => self.preview(&path),
            Command::Assign { pad, path } => {
                self.cache.request(&path);
                let mut sh = self.shared.lock();
                sh.session.pad_mut(pad).sample = Some(path);
            }
            Command::SetMode(m) => self.enter_mode(m),
            Command::SetTouch(t) => self.set_touch(t),
            Command::SetPadMode(m) => self.set_pad_mode(m),
            Command::SetFx(fx) => {
                // a latched effect moves over to the new one
                self.shared.lock().settings.sampler.fx = fx;
                self.audio(AudioCmd::Fx {
                    fx,
                    active: self.fx_on,
                    amount: self.fx_amount,
                });
                self.say(fx.label().to_uppercase(), "FX");
            }
            Command::ToggleFx => {
                let fx = self.shared.lock().settings.sampler.fx;
                self.fx_on = !self.fx_on;
                self.audio(AudioCmd::Fx {
                    fx,
                    active: self.fx_on,
                    amount: self.fx_amount,
                });
                self.say(
                    fx.label().to_uppercase(),
                    if self.fx_on { "ON" } else { "OFF" },
                );
            }
            Command::SetInstrument(i) => {
                self.instrument_all_off();
                self.shared.lock().settings.sampler.instrument = i;
                self.audio(AudioCmd::Instrument(i));
                self.say(i.label().to_uppercase(), "INSTRUMENT");
            }
            Command::ToggleArm => self.toggle_arm(),
            Command::SettingsChanged { audio, midi } => {
                if audio {
                    self.start_audio();
                } else {
                    let master = self.shared.lock().settings.audio.master;
                    self.audio(AudioCmd::Master(master));
                }
                if midi {
                    self.midi = None;
                    let mode = self.shared.lock().settings.mode;
                    if mode == Mode::Midi {
                        self.enter_mode(Mode::Midi);
                    }
                }
                self.apply_metronome();
            }
            Command::ThemeChanged => self.boot = Some(Instant::now()),
            Command::RescanLibrary => {
                let mut sh = self.shared.lock();
                sh.library = Arc::new(library::scan(&sh.settings.library_dirs));
            }
            Command::StopAll => {
                self.audio(AudioCmd::Loop(LoopCmd::Run(false)));
                self.audio(AudioCmd::StopAll);
            }
            Command::LoopPlay(run) => {
                if run {
                    self.send_loop_length();
                }
                self.audio(AudioCmd::Loop(LoopCmd::Run(run)));
            }
            Command::LoopRec(on) => self.loop_arm(on),
            Command::LoopRestart => self.audio(AudioCmd::Loop(LoopCmd::Restart)),
            Command::LoopSelect(ch) => {
                self.loop_target = ch.min(LOOP_LAYERS - 1);
                if self.loop_rec {
                    self.loop_arm(true);
                }
            }
            Command::LoopUndo => self.loop_undo(),
            Command::ToggleTake => self.toggle_take(),
            Command::Bounce { path, repeats } => self.bounce(&path, repeats),
            Command::Quit => {}
        }
    }

    fn preview(&mut self, path: &std::path::Path) {
        match audio::load_sample(path) {
            Ok(s) => {
                let s = Arc::new(s);
                self.audio(AudioCmd::Play {
                    key: PREVIEW_KEY,
                    sample: s,
                    gain: 0.9,
                    pitch: 1.0,
                    pan: 0.0,
                    choke: 0,
                    track: crate::mixer::MASTER,
                });
            }
            Err(e) => self.say("ERROR", e.to_string()),
        }
    }

    // -- input ------------------------------------------------------------------

    fn input(&mut self, ev: InputEvent) {
        self.last_input = Instant::now();
        if self
            .boot
            .is_some_and(|b| b.elapsed() < Duration::from_millis(400))
        {
            self.boot = None; // any input skips the boot animation
        }
        match ev {
            InputEvent::Button { button, pressed } => {
                self.held[button.index()] = pressed;
                self.button(button, pressed);
            }
            InputEvent::PadDown { pad, velocity } => self.pad_down(pad as usize, velocity),
            // a slow press has no measured velocity: play it softly
            InputEvent::PadPress { pad } => self.pad_down(pad as usize, SLOW_PRESS_VELOCITY),
            InputEvent::PadUp { pad } => self.pad_up(pad as usize),
            InputEvent::PadPressure { pad, pressure } => self.pad_pressure(pad as usize, pressure),
            InputEvent::Encoder { delta } => self.encoder(delta),
            InputEvent::Strip { value } => self.strip(value),
        }
    }

    fn is_held(&self, b: Button) -> bool {
        self.held[b.index()]
    }

    fn mode(&self) -> Mode {
        self.shared.lock().settings.mode
    }

    fn button(&mut self, b: Button, pressed: bool) {
        // Logo = mode menu in every mode
        if b == Button::Logo {
            if pressed {
                self.say("MODE MENU", "PAD 1/2/3");
            }
            return;
        }
        match self.mode() {
            Mode::Sampler => self.sampler_button(b, pressed),
            Mode::Midi => self.midi_button(b, pressed),
            Mode::Keys => self.keys_button(b, pressed),
        }
    }

    fn pad_down(&mut self, pad: usize, velocity: f32) {
        if pad >= PADS {
            return;
        }
        self.pad_down[pad] = true;
        self.pad_pressure[pad] = velocity;
        self.vib[pad] = FingerVibrato::new(Instant::now());
        // mode menu
        if self.is_held(Button::Logo) {
            if let Some(m) = Mode::ALL.get(pad) {
                self.enter_mode(*m);
            }
            return;
        }
        let mode = self.mode();
        self.hit(pad, velocity, mode);
        match mode {
            Mode::Sampler => self.sampler_pad(pad, velocity),
            Mode::Midi => self.midi_pad_down(pad, velocity),
            Mode::Keys => self.keys_pad(pad, true),
        }
    }

    fn pad_up(&mut self, pad: usize) {
        if pad >= PADS || !self.pad_down[pad] {
            return;
        }
        self.pad_down[pad] = false;
        self.repeat_next[pad] = None;
        // the pad's own light stops when it is released (except Glow, which
        // is meant to linger); ripples already on their way keep going
        let mode = self.mode();
        if self.pad_look(pad, mode).2 != HitEffect::Glow {
            self.flash[pad] = 0.0;
        }
        match self.mode() {
            Mode::Sampler if self.pad_mode() != PadMode::Pads => {
                self.audio(AudioCmd::NoteOff { key: pad as u32 });
                for k in 0..3 {
                    self.audio(AudioCmd::NoteOff {
                        key: CHORD_KEY + pad as u32 * 4 + k,
                    });
                }
            }
            Mode::Sampler => {
                let (gate, key) = {
                    let sh = self.shared.lock();
                    (
                        sh.session.pad(pad).gate,
                        (sh.session.current_group * PADS + pad) as u32,
                    )
                };
                if gate {
                    self.audio(AudioCmd::Release { key });
                }
            }
            Mode::Midi => {
                if let Some(n) = self.midi_notes[pad].take() {
                    let ch = self.shared.lock().settings.midi.pad_channel.clamp(1, 16) - 1;
                    self.midi_send(&[0x80 | ch, n, 0]);
                }
            }
            Mode::Keys => self.keys_pad(pad, false),
        }
    }

    fn pad_pressure(&mut self, pad: usize, p: f32) {
        if pad >= PADS || !self.pad_down[pad] {
            return;
        }
        self.pad_pressure[pad] = p;
        if self.mode() == Mode::Sampler && self.pad_mode() != PadMode::Pads {
            if let Some(amount) = self.finger_vibrato(pad, p) {
                self.audio(AudioCmd::FingerVibrato {
                    key: pad as u32,
                    amount,
                });
                for k in 0..3 {
                    self.audio(AudioCmd::FingerVibrato {
                        key: CHORD_KEY + pad as u32 * 4 + k,
                        amount,
                    });
                }
            }
            self.audio(AudioCmd::NotePressure {
                key: pad as u32,
                pressure: p,
            });
            for k in 0..3 {
                self.audio(AudioCmd::NotePressure {
                    key: CHORD_KEY + pad as u32 * 4 + k,
                    pressure: p,
                });
            }
        }
        if self.mode() == Mode::Midi {
            let (at, ch) = {
                let sh = self.shared.lock();
                (
                    sh.settings.midi.aftertouch,
                    sh.settings.midi.pad_channel.clamp(1, 16) - 1,
                )
            };
            let v = (p * 127.0).round() as u8;
            if at != Aftertouch::Off && v != self.last_at[pad] {
                self.last_at[pad] = v;
                if let Some(n) = self.midi_notes[pad] {
                    match at {
                        Aftertouch::Poly => self.midi_send(&[0xA0 | ch, n, v]),
                        Aftertouch::Channel => self.midi_send(&[0xD0 | ch, v]),
                        Aftertouch::Off => {}
                    }
                }
            }
        }
    }

    fn encoder(&mut self, delta: i32) {
        match self.mode() {
            Mode::Sampler => self.sampler_encoder(delta),
            Mode::Midi => {
                let (cc, mode, ch) = {
                    let sh = self.shared.lock();
                    let m = &sh.settings.midi;
                    (
                        m.encoder_cc,
                        m.encoder_mode,
                        m.control_channel.clamp(1, 16) - 1,
                    )
                };
                match mode {
                    EncoderMode::Relative => {
                        self.midi_send(&[0xB0 | ch, cc & 0x7F, (64 + delta).clamp(1, 127) as u8]);
                        self.say(format!("ENC {delta:+}"), format!("CC {cc}"));
                    }
                    EncoderMode::Absolute => {
                        let step = if self.is_held(Button::Shift) { 8 } else { 1 };
                        self.enc_abs = (self.enc_abs + delta * step).clamp(0, 127);
                        self.midi_send(&[0xB0 | ch, cc & 0x7F, self.enc_abs as u8]);
                        self.say(format!("ENC {}", self.enc_abs), format!("CC {cc}"));
                    }
                }
            }
            Mode::Keys => {
                let combo = {
                    let sh = self.shared.lock();
                    if delta > 0 {
                        sh.settings.keys.encoder_right.clone()
                    } else {
                        sh.settings.keys.encoder_left.clone()
                    }
                };
                if let Ok(k) = keys::parse_combo(&combo) {
                    if let Some(ks) = &mut self.keys {
                        for _ in 0..delta.unsigned_abs() {
                            ks.tap(&k);
                        }
                    }
                    self.say(keys::combo_label(&k), "ENCODER");
                }
            }
        }
    }

    fn strip(&mut self, value: Option<f32>) {
        match self.mode() {
            Mode::Sampler => {
                if self.is_held(Button::NoteRepeat) {
                    if let Some(v) = value {
                        self.repeat_rate =
                            ((v * REPEAT_RATES.len() as f32) as usize).min(REPEAT_RATES.len() - 1);
                        self.say(
                            format!("RPT {}", REPEAT_RATES[self.repeat_rate].1),
                            "NOTE REPEAT RATE",
                        );
                    }
                } else {
                    self.touch_strip(value);
                }
            }
            Mode::Midi => {
                let (mode, cc, ch) = {
                    let sh = self.shared.lock();
                    let m = &sh.settings.midi;
                    (m.strip, m.strip_cc, m.pad_channel.clamp(1, 16) - 1)
                };
                match mode {
                    StripMode::Cc => {
                        if let Some(v) = value {
                            let v = (v * 127.0).round() as u8;
                            self.midi_send(&[0xB0 | ch, cc & 0x7F, v]);
                            self.say(format!("STRIP {v}"), format!("CC {cc}"));
                        }
                    }
                    StripMode::Pitchbend => {
                        let bend = value.map(|v| (v * 16383.0).round() as u16).unwrap_or(8192);
                        self.midi_send(&[0xE0 | ch, (bend & 0x7F) as u8, (bend >> 7) as u8]);
                        self.say(format!("BEND {:+}", bend as i32 - 8192), "PITCH BEND");
                    }
                }
            }
            Mode::Keys => {}
        }
    }

    // -- touch strip modes (Sampler) -----------------------------------------------

    fn finger_vibrato(&mut self, pad: usize, p: f32) -> Option<f32> {
        let depth = self.shared.lock().settings.sampler.finger_vibrato;
        if depth <= 0.0 {
            return None;
        }
        Some(self.vib[pad].step(Instant::now(), p) * depth)
    }

    fn pad_mode(&self) -> PadMode {
        self.shared.lock().settings.sampler.pad_mode
    }

    /// In Step mode the next start command snaps to the tempo grid.
    fn quantize(&self) {
        let s = self.shared.lock().settings.sampler.clone();
        if s.step {
            self.audio(AudioCmd::Quantize(s.step_div));
        }
    }

    fn touch(&self) -> TouchMode {
        self.shared.lock().settings.sampler.touch
    }

    fn touch_strip(&mut self, value: Option<f32>) {
        let first_touch = self.strip_pos.is_none() && value.is_some();
        self.strip_pos = value;
        if first_touch {
            self.strip_anchor = value;
        }
        let s = self.shared.lock().settings.sampler.clone();
        match s.touch {
            TouchMode::Pitch => {
                // springs back to the centre on release; Shift = one octave
                let range = if self.is_held(Button::Shift) {
                    12.0
                } else {
                    s.bend_range
                };
                let bend = value.map(|v| (v - 0.5) * 2.0 * range).unwrap_or(0.0);
                self.audio(AudioCmd::Bend(bend));
                if value.is_some() {
                    self.say(format!("BEND {bend:+.1}"), "PITCH");
                }
            }
            TouchMode::Mod => {
                // DJ build-up: loop the current slice, faster to the right
                self.audio(AudioCmd::Build {
                    active: value.is_some(),
                    amount: value.unwrap_or(0.0),
                    snap: s.roll_snap,
                });
                if let Some(v) = value {
                    self.mod_depth = v;
                    let label = if s.roll_snap {
                        crate::fx::BuildRoll::DIVS[crate::fx::BuildRoll::division(v)]
                            .1
                            .to_string()
                    } else {
                        format!("1/{:.0}", 4.0 / crate::fx::BuildRoll::beats(v, false))
                    };
                    self.say(
                        format!("ROLL {label}"),
                        if s.roll_snap {
                            "SNAP · SHIFT+MOD"
                        } else {
                            "FREE · SHIFT+MOD"
                        },
                    );
                }
            }
            TouchMode::Perform => {
                // latched: the effect stays where you leave it until Perform is pressed again
                if let Some(v) = value {
                    self.fx_on = true;
                    self.fx_amount = v;
                    self.audio(AudioCmd::Fx {
                        fx: s.fx,
                        active: true,
                        amount: v,
                    });
                    let detail = match s.fx {
                        Fx::Filter => if v < 0.5 { "LOW-PASS" } else { "HIGH-PASS" }.to_string(),
                        Fx::Roll => {
                            let i = ((v * 4.0) as usize).min(3);
                            ["1/8", "1/16", "1/32", "1/64"][i].to_string()
                        }
                        _ => format!("{:.0}%", v * 100.0),
                    };
                    self.say(s.fx.label().to_uppercase(), detail);
                }
            }
            TouchMode::Notes => {
                let any_pad = s.pad_mode != PadMode::Pads && self.pad_down.iter().any(|d| *d);
                match value {
                    Some(v) if any_pad && !self.ribbon => {
                        // slide the held notes, relative to where the touch started
                        let slide = (v - self.strip_anchor.unwrap_or(v)) * 24.0;
                        self.audio(AudioCmd::Slide(slide));
                        self.say(
                            format!("SLIDE {slide:+.1}"),
                            s.instrument.label().to_uppercase(),
                        );
                    }
                    Some(v) => {
                        // nothing held: the strip is a two-octave ribbon starting on the
                        // key's root, snapped to the scale (hold Shift for fretless)
                        let fretless = self.is_held(Button::Shift);
                        let ribbon = |v: f32| -> f32 {
                            let root = (s.notes_base + s.root) as f32;
                            if fretless {
                                return root + v * 24.0;
                            }
                            let n = s.scale.steps().len() * 2;
                            s.scale
                                .note(s.notes_base, s.root, (v * n as f32).round() as usize)
                                as f32
                        };
                        let note = ribbon(v);
                        if !self.ribbon {
                            self.ribbon = true;
                            self.audio(AudioCmd::Slide(0.0));
                            self.audio(AudioCmd::NoteOn {
                                key: RIBBON_KEY,
                                note,
                                vel: 0.8,
                            });
                        } else {
                            let start = ribbon(self.strip_anchor.unwrap_or(v));
                            self.audio(AudioCmd::Slide(note - start));
                        }
                        self.say(synth::note_name(note.round() as i32), "RIBBON");
                    }
                    None => {
                        if self.ribbon {
                            self.ribbon = false;
                            self.audio(AudioCmd::NoteOff { key: RIBBON_KEY });
                        }
                        self.audio(AudioCmd::Slide(0.0));
                    }
                }
            }
        }
        if value.is_none() {
            self.strip_anchor = None;
        }
    }

    fn set_touch(&mut self, t: TouchMode) {
        let old = self.touch();
        if old == TouchMode::Notes && t != TouchMode::Notes && self.ribbon {
            self.ribbon = false;
            self.audio(AudioCmd::NoteOff { key: RIBBON_KEY });
            self.audio(AudioCmd::Slide(0.0));
        }
        // pitch bend springs back; a latched effect stays on
        self.audio(AudioCmd::Bend(0.0));
        self.audio(AudioCmd::Build {
            active: false,
            amount: 0.0,
            snap: true,
        });
        let s = {
            let mut sh = self.shared.lock();
            sh.settings.sampler.touch = t;
            sh.settings.sampler.clone()
        };
        let detail = match t {
            TouchMode::Pitch => "STRIP BENDS PITCH".to_string(),
            TouchMode::Mod => "BUILD-UP ROLL".to_string(),
            TouchMode::Perform => format!(
                "FX: {}{}",
                s.fx.label().to_uppercase(),
                if self.fx_on { " ON" } else { "" }
            ),
            TouchMode::Notes => format!("{} · STRIP SLIDES", s.instrument.label().to_uppercase()),
        };
        self.say(t.label(), detail);
    }

    fn set_pad_mode(&mut self, m: PadMode) {
        self.instrument_all_off();
        self.shared.lock().settings.sampler.pad_mode = m;
        let inst = self.shared.lock().settings.sampler.instrument;
        let detail = match m {
            PadMode::Pads => "PADS PLAY SAMPLES".to_string(),
            PadMode::Keyboard => format!("{} · ◀ ▶ OCTAVE", inst.label().to_uppercase()),
            PadMode::Chords => format!("{} CHORDS", inst.label().to_uppercase()),
        };
        self.say(m.label(), detail);
    }

    fn instrument_all_off(&mut self) {
        for pad in 0..PADS {
            self.audio(AudioCmd::NoteOff { key: pad as u32 });
            for k in 0..3 {
                self.audio(AudioCmd::NoteOff {
                    key: CHORD_KEY + pad as u32 * 4 + k,
                });
            }
        }
        if self.ribbon {
            self.ribbon = false;
            self.audio(AudioCmd::NoteOff { key: RIBBON_KEY });
        }
        self.audio(AudioCmd::Slide(0.0));
    }

    // -- sampler ------------------------------------------------------------------

    fn voice_key(&self, group: usize, pad: usize) -> u32 {
        (group * PADS + pad) as u32
    }

    fn play_pad(&mut self, pad: usize, velocity: f32) {
        let (slot, group, curve) = {
            let sh = self.shared.lock();
            (
                sh.session.pad(pad).clone(),
                sh.session.current_group,
                sh.settings.sampler.velocity_curve,
            )
        };
        if slot.muted {
            return;
        }
        let Some(path) = slot.sample.clone() else { return };
        match self.slot_sound(&slot) {
            Some((sample, pitch)) => {
                let gain = velocity.clamp(0.0, 1.0).powf(curve.max(0.1)) * slot.gain;
                let key = self.voice_key(group, pad);
                let track = self.shared.lock().session.track_of(group, pad);
                self.audio(AudioCmd::Play {
                    key,
                    sample,
                    gain,
                    pitch,
                    pan: slot.pan,
                    choke: slot.choke,
                    track,
                });
            }
            None => {
                if let Some(e) = self.cache.error(&path) {
                    let e = e.to_string();
                    self.say("LOAD ERROR", e);
                }
            }
        }
    }

    fn sampler_pad(&mut self, pad: usize, velocity: f32) {
        // Scene + pad: switch group
        if self.is_held(Button::Scene) {
            if pad < GROUPS {
                self.shared.lock().session.current_group = pad;
                self.say(format!("GROUP {}", group_letter(pad)), "");
            }
            return;
        }
        if self.loop_view {
            if self.is_held(Button::Group) {
                self.group_used = true;
            }
            self.loop_channel(pad);
            return;
        }
        if self.is_held(Button::Erase) {
            self.shared.lock().session.pad_mut(pad).sample = None;
            self.say("ERASED", format!("PAD {}", pad + 1));
            return;
        }
        if self.is_held(Button::Mute) {
            let muted = {
                let mut sh = self.shared.lock();
                let p = sh.session.pad_mut(pad);
                p.muted = !p.muted;
                p.muted
            };
            self.say(
                if muted { "MUTED" } else { "UNMUTED" },
                format!("PAD {}", pad + 1),
            );
            return;
        }
        if self.is_held(Button::Solo) {
            // this pad alone; again brings the others back
            let alone = {
                let mut sh = self.shared.lock();
                let g = sh.session.current_group;
                let pads = &mut sh.session.groups[g].pads;
                let alone = pads
                    .iter()
                    .enumerate()
                    .all(|(i, p)| i == pad || p.muted || p.sample.is_none())
                    && !pads[pad].muted;
                for (i, p) in pads.iter_mut().enumerate() {
                    p.muted = !alone && i != pad;
                }
                alone
            };
            self.say(
                format!("PAD {}", pad + 1),
                if alone { "ALL BACK" } else { "SOLO" },
            );
            return;
        }
        if self.is_held(Button::Duplicate) {
            let from = self.selected;
            if from != pad {
                let mut sh = self.shared.lock();
                let slot = sh.session.pad(from).clone();
                *sh.session.pad_mut(pad) = slot;
                drop(sh);
                self.say(
                    format!("PAD {}", pad + 1),
                    format!("COPY OF PAD {}", from + 1),
                );
            }
            return;
        }
        if self.is_held(Button::Auto) {
            self.toggle_auto(pad, velocity);
            return;
        }
        let velocity = if self.fixed_vel { 1.0 } else { velocity };
        if self.auto_faster(pad) {
            return;
        }
        let pad_mode = self.pad_mode();
        if pad_mode != PadMode::Pads && self.recording.is_none() {
            let (curve, inst, base, root, scale) = {
                let sh = self.shared.lock();
                let s = &sh.settings.sampler;
                (
                    s.velocity_curve,
                    s.instrument,
                    s.notes_base,
                    s.root,
                    s.scale,
                )
            };
            let vel = velocity.clamp(0.0, 1.0).powf(curve.max(0.1));
            if pad_mode == PadMode::Keyboard {
                let note = scale.note(base, root, pad);
                self.quantize();
                self.audio(AudioCmd::NoteOn {
                    key: pad as u32,
                    note: note as f32,
                    vel,
                });
                self.say(
                    synth::note_name(note),
                    format!(
                        "{}  VEL {}",
                        inst.label().to_uppercase(),
                        (vel * 127.0) as u32
                    ),
                );
            } else {
                let (notes, name) = synth::chord(base, root, scale, pad);
                // a mono instrument can only play the root
                let count = if inst.mono() { 1 } else { 3 };
                for (k, n) in notes.iter().take(count).enumerate() {
                    self.quantize();
                    self.audio(AudioCmd::NoteOn {
                        key: CHORD_KEY + pad as u32 * 4 + k as u32,
                        note: *n as f32,
                        vel: vel * 0.8,
                    });
                }
                self.say(name, format!("{} CHORD", inst.label().to_uppercase()));
            }
            return;
        }
        self.selected = pad;
        self.shared.lock().status.selected_pad = pad;
        if self.is_held(Button::Select) {
            self.say(format!("PAD {}", pad + 1), "SELECTED");
            return;
        }
        // quick sampling
        if let Some(rec) = &mut self.recording {
            match rec.pad {
                None => {
                    rec.pad = Some(pad);
                    rec.frames.clear();
                    rec.started = Instant::now();
                    self.say("REC", format!("PAD {}", pad + 1));
                }
                Some(p) if p == pad => self.finish_recording(),
                Some(_) => {}
            }
            return;
        }
        // browser: a pad hit assigns the selected sample
        if self.browsing && !self.browse_kits() {
            self.browse_last = Instant::now();
            let entry = self.shared.lock().library.get(self.browse_idx).cloned();
            if let Some(e) = entry {
                self.cache.request(&e.path);
                self.shared.lock().session.pad_mut(pad).sample = Some(e.path.clone());
                self.say("ASSIGNED", format!("{} > PAD {}", e.name, pad + 1));
                // play once loaded (it usually already is, from the preview)
                if self.cache.get(&e.path).is_none()
                    && let Ok(s) = audio::load_sample(&e.path)
                {
                    self.cache.insert(e.path.clone(), Arc::new(s));
                }
            }
        }
        self.quantize();
        self.play_pad(pad, velocity);
        if self.is_held(Button::NoteRepeat) {
            self.repeat_vel[pad] = velocity;
            self.repeat_next[pad] = Some(Instant::now() + self.repeat_interval());
        }
        let name = self.shared.lock().session.pad(pad).display_name();
        if !self.browsing || self.browse_kits() {
            if name.is_empty() {
                self.say(format!("PAD {}", pad + 1), "EMPTY");
            } else {
                self.say(
                    name,
                    format!("PAD {}  VEL {}", pad + 1, (velocity * 127.0) as u32),
                );
            }
        }
    }

    /// The command that plays a pad of the current group, if its sample is loaded.
    fn pad_cmd(&mut self, pad: usize, velocity: f32, key: u32) -> Option<AudioCmd> {
        let (slot, curve, track) = {
            let sh = self.shared.lock();
            (
                sh.session.pad(pad).clone(),
                sh.settings.sampler.velocity_curve,
                sh.session.track_of(sh.session.current_group, pad),
            )
        };
        let (sample, pitch) = self.slot_sound(&slot)?;
        Some(AudioCmd::Play {
            key,
            sample,
            gain: velocity.clamp(0.0, 1.0).powf(curve.max(0.1)) * slot.gain,
            pitch,
            pan: slot.pan,
            choke: slot.choke,
            track,
        })
    }

    /// Auto + pad: the pad repeats by itself on the beat grid until it is
    /// pressed with Auto again.
    fn toggle_auto(&mut self, pad: usize, velocity: f32) {
        let group = self.shared.lock().session.current_group;
        let key = self.voice_key(group, pad) | AUTO_KEY;
        if let Some(i) = self.autos.iter().position(|a| a.0 == key) {
            self.autos.remove(i);
            self.audio(AudioCmd::Auto {
                key,
                every: 0.0,
                cmd: None,
            });
            self.say("AUTO OFF", format!("PAD {}", pad + 1));
            return;
        }
        let Some(cmd) = self.pad_cmd(pad, velocity.max(0.5), key) else {
            self.say("AUTO", "EMPTY PAD");
            return;
        };
        let (every, label) = AUTO_RATES[self.auto_rate];
        self.autos.push((key, self.auto_rate));
        self.audio(AudioCmd::Auto {
            key,
            every,
            cmd: Some(Box::new(cmd)),
        });
        self.say(format!("AUTO {label}"), format!("PAD {}", pad + 1));
    }

    /// A pad that already repeats was hit without Auto: it repeats one step
    /// faster (and wraps round to the slowest after the fastest).
    fn auto_faster(&mut self, pad: usize) -> bool {
        let group = self.shared.lock().session.current_group;
        let key = self.voice_key(group, pad) | AUTO_KEY;
        let Some(i) = self.autos.iter().position(|a| a.0 == key) else {
            return false;
        };
        let rate = (self.autos[i].1 + 1) % AUTO_RATES.len();
        let Some(cmd) = self.pad_cmd(pad, 0.8, key) else {
            return false;
        };
        self.autos[i].1 = rate;
        let (every, label) = AUTO_RATES[rate];
        self.audio(AudioCmd::Auto {
            key,
            every,
            cmd: Some(Box::new(cmd)),
        });
        self.say(format!("AUTO {label}"), format!("PAD {}", pad + 1));
        true
    }

    fn clear_autos(&mut self) {
        self.autos.clear();
        self.audio(AudioCmd::AutoClear);
    }

    fn loop_running(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.loop_state().0)
    }

    fn send_loop_length(&self) {
        self.audio(AudioCmd::Loop(LoopCmd::Length(self.loop_bars as f32 * 4.0)));
    }

    /// Change the song in a way the mixer is told about directly (mute,
    /// clear, length): the copy the mixer is known to play changes with it.
    fn song_edit(&mut self, f: impl Fn(&mut Song)) {
        f(&mut self.shared.lock().session.song);
        if let Some((_, song)) = &mut self.song_synced {
            f(song);
        }
        self.song_cache();
    }

    /// Change the notes themselves: the channels are compiled and sent again.
    fn song_change(&mut self, f: impl FnOnce(&mut Song)) {
        f(&mut self.shared.lock().session.song);
        self.sync_song(true);
    }

    fn song_cache(&mut self) {
        let sh = self.shared.lock();
        let song = &sh.session.song;
        self.loop_bars = song.bars;
        for (i, c) in song.channels.iter().enumerate().take(LOOP_LAYERS) {
            self.loop_has[i] = !c.notes.is_empty();
            self.loop_muted[i] = c.muted;
        }
    }

    fn set_loop_bars(&mut self, bars: u32) {
        self.song_edit(|s| s.bars = bars);
        self.send_loop_length();
    }

    /// Turn one channel's notes into mixer events. None: a sample is still loading.
    fn compile_channel(
        &mut self,
        ch: usize,
        song: &Song,
        groups: &[crate::config::Group],
        mixer: &crate::mixer::MixerState,
        curve: f32,
    ) -> Option<Vec<LoopEv>> {
        let beats = song.beats() as f64;
        let notes = &song.channels[ch].notes;
        let mut out: Vec<LoopEv> = Vec::with_capacity(notes.len() * 2 + 2048);
        let mut loading = false;
        for (i, n) in notes.iter().enumerate() {
            let pos = n.pos as f64;
            let end = ((n.pos + n.len.max(0.05)) as f64) % beats.max(1.0);
            if let Some(pitch) = n.pitch {
                let key = audio::layer_key(ch, 0x8000 + i as u32);
                out.push(LoopEv {
                    pos,
                    cmd: AudioCmd::NoteOn {
                        key,
                        note: pitch,
                        vel: n.vel,
                    },
                });
                out.push(LoopEv {
                    pos: end,
                    cmd: AudioCmd::NoteOff { key },
                });
                continue;
            }
            let Some(slot) = groups
                .get(n.group as usize)
                .and_then(|g| g.pads.get(n.pad as usize))
            else {
                continue;
            };
            let Some(path) = &slot.sample else { continue };
            if slot.muted {
                continue;
            }
            let Some((sample, pitch)) = self.slot_sound(slot) else {
                if self.cache.error(path).is_none() {
                    loading = true;
                }
                continue;
            };
            let key = audio::layer_key(ch, (n.group as usize * PADS + n.pad as usize) as u32);
            out.push(LoopEv {
                pos,
                cmd: AudioCmd::Play {
                    key,
                    sample,
                    gain: n.vel.clamp(0.0, 1.0).powf(curve.max(0.1)) * slot.gain,
                    pitch,
                    pan: slot.pan,
                    choke: slot.choke,
                    track: mixer.route(n.group as usize, slot),
                },
            });
            if slot.gate && n.len > 0.0 {
                out.push(LoopEv {
                    pos: end,
                    cmd: AudioCmd::Release { key },
                });
            }
        }
        if loading {
            return None;
        }
        out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        Some(out)
    }

    /// Keep the audio thread's mixer in step with the session's, and pick up
    /// its levels for the app.
    fn sync_mixer(&mut self) {
        let Some(a) = &self.audio else { return };
        a.fx_trash.try_iter().for_each(drop);
        let mut levels: Option<crate::mixer::Levels> = None;
        for l in a.levels.try_iter() {
            let acc = levels.get_or_insert_with(Default::default);
            for i in 0..crate::mixer::TRACKS {
                acc.peaks[i] = acc.peaks[i].max(l.peaks[i]);
                for s in 0..crate::mixer::SLOTS {
                    acc.activity[i][s] = acc.activity[i][s].max(l.activity[i][s]);
                }
            }
        }
        let rate = a.rate as f32;
        let state = {
            let mut sh = self.shared.lock();
            if let Some(l) = levels {
                sh.status.mixer = l;
            }
            if self.mixer_synced.as_ref() == Some(&sh.session.mixer) {
                return;
            }
            sh.session.mixer.clone()
        };
        let cmds = match &self.mixer_synced {
            Some(old) => {
                if old.group_routes != state.group_routes {
                    // the looper's notes carry their track
                    self.song_synced = None;
                }
                crate::mixer::diff_sync(old, &state, rate)
            }
            None => crate::mixer::full_sync(&state, rate),
        };
        if let Some(a) = &self.audio {
            for c in cmds {
                let _ = a.mix.try_send(c);
            }
        }
        self.mixer_synced = Some(state);
    }

    /// Send the song to the mixer when it differs from what the mixer plays.
    fn sync_song(&mut self, now: bool) {
        if !now && self.song_checked.elapsed() < Duration::from_millis(120) {
            return;
        }
        self.song_checked = Instant::now();
        let (groups, song, curve, mixer) = {
            let sh = self.shared.lock();
            if let Some((g, s)) = &self.song_synced
                && *g == sh.session.groups
                && *s == sh.session.song
            {
                return;
            }
            (
                sh.session.groups.clone(),
                sh.session.song.clone(),
                sh.settings.sampler.velocity_curve,
                sh.session.mixer.clone(),
            )
        };
        let all = self
            .song_synced
            .as_ref()
            .is_none_or(|(g, s)| *g != groups || s.bars != song.bars);
        let mut done = true;
        for ch in 0..LOOP_LAYERS.min(song.channels.len()) {
            let old = self.song_synced.as_ref().map(|(_, s)| &s.channels[ch]);
            let c = &song.channels[ch];
            let notes_changed = all || old.is_none_or(|o| o.notes != c.notes);
            let mute_changed = all || old.is_none_or(|o| o.muted != c.muted);
            if notes_changed {
                match self.compile_channel(ch, &song, &groups, &mixer, curve) {
                    Some(events) => self.audio(AudioCmd::LoopSet {
                        layer: ch as u8,
                        events,
                    }),
                    None => done = false,
                }
            }
            if mute_changed {
                self.audio(AudioCmd::Loop(LoopCmd::Mute {
                    layer: ch as u8,
                    muted: c.muted,
                }));
            }
        }
        self.audio(AudioCmd::Loop(LoopCmd::Length(song.beats())));
        if done {
            self.song_synced = Some((groups, song));
        }
        self.song_cache();
    }

    /// What the mixer just recorded goes into the song.
    fn mirror_recording(&mut self, events: Vec<RecEv>) {
        let (curve, beats) = {
            let sh = self.shared.lock();
            (
                sh.settings.sampler.velocity_curve.max(0.1),
                sh.session.song.beats(),
            )
        };
        for ev in events {
            let ch = (ev.layer as usize).min(LOOP_LAYERS - 1);
            let open = (ev.layer, ev.key, ev.instrument);
            match ev.on {
                Some(level) => {
                    let base = (ev.key & 0xffff) as usize;
                    let (group, pad) = if ev.instrument {
                        (0, 0)
                    } else {
                        (base / PADS, base % PADS)
                    };
                    if !ev.instrument && group >= GROUPS {
                        continue;
                    }
                    let vel = if ev.instrument {
                        level
                    } else {
                        // undo the velocity curve and the pad gain
                        let gain = self.shared.lock().session.groups[group].pads[pad].gain;
                        if gain > 1e-3 {
                            (level / gain).clamp(0.0, 1.0).powf(1.0 / curve)
                        } else {
                            1.0
                        }
                    };
                    let note = Note {
                        pos: ev.pos,
                        len: 0.0,
                        group: group as u8,
                        pad: pad as u8,
                        pitch: ev.pitch,
                        vel,
                    };
                    let idx = self.shared.lock().session.song.channels[ch].notes.len();
                    self.rec_open.insert(open, idx);
                    self.song_edit(|s| s.channels[ch].notes.push(note.clone()));
                }
                None => {
                    if let Some(idx) = self.rec_open.remove(&open) {
                        self.song_edit(|s| {
                            if let Some(n) = s.channels[ch].notes.get_mut(idx) {
                                n.len = (ev.pos - n.pos).rem_euclid(beats.max(1.0));
                            }
                        });
                    }
                }
            }
        }
    }

    fn loop_undo(&mut self) {
        match self.loop_undo.take() {
            Some((ch, notes)) => {
                self.rec_open.clear();
                self.song_change(|s| s.channels[ch].notes = notes);
                self.say("UNDO", format!("LOOP {}", ch + 1));
            }
            None => self.say("UNDO", "NOTHING TO UNDO"),
        }
    }

    fn loop_double(&mut self) {
        let mut ok = false;
        self.song_change(|s| ok = s.double());
        if ok {
            self.say(format!("{} BARS", self.loop_bars), "LOOP DOUBLED");
        } else {
            self.say("16 BARS", "LONGEST LOOP");
        }
    }

    fn loop_quantize(&mut self) {
        let ch = self.loop_target;
        let grid = self.shared.lock().settings.sampler.step_div;
        self.loop_undo = Some((
            ch,
            self.shared.lock().session.song.channels[ch].notes.clone(),
        ));
        self.song_change(|s| {
            let beats = s.beats();
            s.channels[ch].quantize(grid, beats);
        });
        self.say(
            format!("QUANT {}", crate::config::step_label(grid)),
            format!("LOOP {}", ch + 1),
        );
    }

    /// Solo: this channel plays alone; again brings the others back.
    fn loop_solo(&mut self, ch: usize) {
        let alone = (0..LOOP_LAYERS).all(|i| i == ch || self.loop_muted[i] || !self.loop_has[i])
            && !self.loop_muted[ch];
        for i in 0..LOOP_LAYERS {
            let muted = if alone { false } else { i != ch };
            if self.loop_has[i] && self.loop_muted[i] != muted {
                self.song_edit(|s| s.channels[i].muted = muted);
                self.audio(AudioCmd::Loop(LoopCmd::Mute {
                    layer: i as u8,
                    muted,
                }));
            }
        }
        self.say(
            format!("LOOP {}", ch + 1),
            if alone { "ALL BACK" } else { "SOLO" },
        );
    }

    fn loop_copy(&mut self, to: usize) {
        let from = self.loop_target;
        if from == to {
            return;
        }
        self.song_change(|s| {
            s.channels[to].notes = s.channels[from].notes.clone();
            s.channels[to].muted = false;
        });
        self.say(format!("LOOP {}", to + 1), format!("COPY OF {}", from + 1));
    }

    /// Record everything that comes out of the speakers into a WAV file.
    fn toggle_take(&mut self) {
        if let Some(take) = self.take.take() {
            self.audio(AudioCmd::Capture(false));
            let secs = take.frames as f32 / take.rate as f32;
            let name = take
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            match take.writer.finalize() {
                Ok(()) => self.say("SAVED", format!("{name} · {secs:.0}S")),
                Err(e) => self.say("SAVE ERROR", e.to_string()),
            }
            self.shared.lock().status.take = None;
            self.rescan_library();
            return;
        }
        let Some(rate) = self.audio.as_ref().map(|a| a.rate) else {
            self.say("NO AUDIO", "");
            return;
        };
        let dir = self.shared.lock().settings.primary_library().join("Takes");
        let _ = std::fs::create_dir_all(&dir);
        let path = (1..10_000)
            .map(|i| dir.join(format!("Take {i:03}.wav")))
            .find(|p| !p.exists())
            .unwrap_or_else(|| dir.join("Take.wav"));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        match hound::WavWriter::create(&path, spec) {
            Ok(writer) => {
                // drop what an earlier take left in the pipe
                if let Some(a) = &self.audio {
                    a.captured.try_iter().for_each(drop);
                }
                self.take = Some(Take {
                    writer,
                    path,
                    frames: 0,
                    rate,
                });
                self.audio(AudioCmd::Capture(true));
                self.say("TAKE REC", "RECORDING THE OUTPUT");
            }
            Err(e) => self.say("TAKE ERROR", e.to_string()),
        }
    }

    fn update_take(&mut self) {
        let Some(take) = &mut self.take else { return };
        let Some(a) = &self.audio else { return };
        for (block, n) in a.captured.try_iter() {
            for f in &block[..n] {
                for s in f {
                    let _ = take
                        .writer
                        .write_sample((s.clamp(-1.0, 1.0) * 8_388_607.0) as i32);
                }
            }
            take.frames += n as u64;
        }
        let secs = take.frames as f32 / take.rate as f32;
        self.shared.lock().status.take = Some(secs);
    }

    fn rescan_library(&mut self) {
        let mut sh = self.shared.lock();
        sh.library = Arc::new(library::scan(&sh.settings.library_dirs));
    }

    /// Render the loop to a WAV file (all channels that are not muted).
    fn bounce(&mut self, path: &std::path::Path, repeats: u32) {
        let (groups, song, curve, bpm, inst, mixer) = {
            let sh = self.shared.lock();
            (
                sh.session.groups.clone(),
                sh.session.song.clone(),
                sh.settings.sampler.velocity_curve,
                sh.settings.sampler.bpm,
                sh.settings.sampler.instrument,
                sh.session.mixer.clone(),
            )
        };
        let mut layers = Vec::new();
        for ch in 0..LOOP_LAYERS.min(song.channels.len()) {
            if song.channels[ch].muted {
                layers.push(Vec::new());
                continue;
            }
            match self.compile_channel(ch, &song, &groups, &mixer, curve) {
                Some(ev) => layers.push(ev),
                None => {
                    self.say("EXPORT", "SAMPLES STILL LOADING");
                    return;
                }
            }
        }
        let rate = self.audio.as_ref().map(|a| a.rate).unwrap_or(48_000);
        let frames = audio::bounce(rate, bpm, song.beats(), layers, inst, &mixer, repeats, 2.0);
        match audio::save_wav(path, &frames, rate) {
            Ok(()) => {
                self.say("EXPORTED", format!("{} BARS", song.bars * repeats.max(1)));
                self.rescan_library();
            }
            Err(e) => self.say("EXPORT ERROR", e.to_string()),
        }
    }

    /// A pad in the looper view: one loop channel.
    fn loop_channel(&mut self, ch: usize) {
        let n = ch + 1;
        if self.is_held(Button::Erase) {
            self.loop_undo = Some((
                ch,
                self.shared.lock().session.song.channels[ch].notes.clone(),
            ));
            self.song_edit(|s| {
                s.channels[ch].notes.clear();
                s.channels[ch].muted = false;
            });
            self.audio(AudioCmd::Loop(LoopCmd::Clear(ch as u8)));
            self.audio(AudioCmd::Loop(LoopCmd::Mute {
                layer: ch as u8,
                muted: false,
            }));
            self.say(format!("LOOP {n}"), "CLEARED");
        } else if self.is_held(Button::Mute) {
            if !self.loop_has[ch] {
                self.say(format!("LOOP {n}"), "EMPTY");
                return;
            }
            let muted = !self.loop_muted[ch];
            self.song_edit(|s| s.channels[ch].muted = muted);
            self.audio(AudioCmd::Loop(LoopCmd::Mute {
                layer: ch as u8,
                muted,
            }));
            self.say(
                format!("LOOP {n}"),
                if muted { "STOPPED" } else { "PLAYING" },
            );
        } else if self.is_held(Button::Solo) {
            self.loop_solo(ch);
        } else if self.is_held(Button::Duplicate) {
            self.loop_copy(ch);
        } else if self.loop_target == ch {
            // the selected channel again: record on or off
            self.loop_arm(!self.loop_rec);
        } else {
            self.loop_target = ch;
            if self.loop_rec {
                self.loop_arm(true);
            } else {
                self.say(
                    format!("LOOP {n}"),
                    if self.loop_has[ch] {
                        "SELECTED · TAP = REC MORE"
                    } else {
                        "SELECTED · TAP = REC"
                    },
                );
            }
        }
    }

    fn loop_arm(&mut self, on: bool) {
        self.loop_rec = on;
        if on {
            self.send_loop_length();
            let l = self.loop_target;
            self.loop_undo = Some((l, self.shared.lock().session.song.channels[l].notes.clone()));
            self.rec_open.clear();
            self.song_edit(|s| s.channels[l].muted = false);
            self.audio(AudioCmd::Loop(LoopCmd::Mute {
                layer: l as u8,
                muted: false,
            }));
            self.audio(AudioCmd::Loop(LoopCmd::Record(Some(l as u8))));
            self.say(
                format!("REC LOOP {}", l + 1),
                format!("{} BARS · PLAY THE PADS", self.loop_bars),
            );
        } else {
            self.audio(AudioCmd::Loop(LoopCmd::Record(None)));
            self.say("REC OFF", "LOOPS KEEP PLAYING");
        }
    }

    /// Light the pads the looper and the auto repeat play.
    fn loop_feedback(&mut self) {
        let (keys, recorded): (Vec<u32>, Vec<RecEv>) = match &self.audio {
            Some(a) => {
                a.trash.try_iter().for_each(drop);
                (
                    a.fired.try_iter().collect(),
                    a.recorded.try_iter().collect(),
                )
            }
            None => return,
        };
        if !recorded.is_empty() {
            self.mirror_recording(recorded);
        }
        self.sync_song(false);
        self.sync_mixer();
        self.update_take();
        {
            let (run, pos) = self
                .audio
                .as_ref()
                .map(|a| a.loop_state())
                .unwrap_or((false, 0.0));
            let mut sh = self.shared.lock();
            sh.status.loop_run = run;
            sh.status.loop_pos = pos;
            sh.status.loop_rec = self.loop_rec;
            sh.status.loop_target = self.loop_target;
        }
        if keys.is_empty() || self.mode() != Mode::Sampler {
            return;
        }
        let group = self.shared.lock().session.current_group;
        let now = Instant::now();
        for key in keys {
            // looper keys carry their channel above bit 20
            let ch = ((key >> 20) & 0x1f) as usize;
            if ch > 0 && ch <= LOOP_LAYERS {
                self.loop_fired[ch - 1] = Some(now);
            }
            let base = (key & 0xffff) as usize;
            if !self.loop_view && base / PADS == group {
                self.hit(base % PADS, 0.8, Mode::Sampler);
            }
        }
    }

    fn repeat_interval(&self) -> Duration {
        let bpm = self.shared.lock().settings.sampler.bpm.clamp(20.0, 300.0);
        Duration::from_secs_f32(60.0 / bpm * REPEAT_RATES[self.repeat_rate].0)
    }

    fn update_repeat(&mut self) {
        if self.mode() != Mode::Sampler || !self.is_held(Button::NoteRepeat) {
            return;
        }
        let now = Instant::now();
        for pad in 0..PADS {
            if let Some(t) = self.repeat_next[pad]
                && now >= t
            {
                // pressure controls the repeat velocity, like on the hardware
                let v = self.pad_pressure[pad].max(0.15);
                self.play_pad(pad, v);
                self.hit(pad, v, Mode::Sampler);
                self.repeat_next[pad] = Some(t + self.repeat_interval());
            }
        }
    }

    fn sampler_button(&mut self, b: Button, pressed: bool) {
        if !pressed {
            if b == Button::NoteRepeat {
                self.repeat_next = [None; PADS];
            }
            // Group held like a shift key: the looper view closes on release
            if b == Button::Group && self.loop_view && self.group_used {
                self.loop_view = false;
            }
            return;
        }
        let notes = self.pad_mode() != PadMode::Pads;
        match b {
            Button::Pitch => self.set_touch(TouchMode::Pitch),
            Button::Mod if self.is_held(Button::Shift) => {
                let snap = {
                    let mut sh = self.shared.lock();
                    let sm = &mut sh.settings.sampler;
                    sm.roll_snap = !sm.roll_snap;
                    sm.roll_snap
                };
                self.say(
                    if snap { "SNAP ON" } else { "SNAP OFF" },
                    if snap {
                        "ROLL ON THE GRID"
                    } else {
                        "ROLL FOLLOWS THE STRIP"
                    },
                );
            }
            Button::Mod => self.set_touch(TouchMode::Mod),
            Button::Perform => {
                let fx = self.shared.lock().settings.sampler.fx;
                if self.is_held(Button::Shift) {
                    // Shift + Perform: next effect; a latched effect moves over to it
                    let next = fx.next();
                    self.audio(AudioCmd::Fx {
                        fx: next,
                        active: self.fx_on,
                        amount: self.fx_amount,
                    });
                    self.shared.lock().settings.sampler.fx = next;
                    if self.touch() != TouchMode::Perform {
                        self.set_touch(TouchMode::Perform);
                    }
                    self.say(next.label().to_uppercase(), "SHIFT+PERFORM = NEXT FX");
                } else if self.touch() == TouchMode::Perform {
                    // Perform again: effect on / off
                    self.fx_on = !self.fx_on;
                    self.audio(AudioCmd::Fx {
                        fx,
                        active: self.fx_on,
                        amount: self.fx_amount,
                    });
                    self.say(
                        fx.label().to_uppercase(),
                        if self.fx_on { "ON" } else { "OFF" },
                    );
                } else {
                    self.set_touch(TouchMode::Perform);
                }
            }
            Button::Notes => {
                if self.is_held(Button::Shift) {
                    // Shift + Notes: next instrument
                    self.instrument_all_off();
                    let inst = {
                        let mut sh = self.shared.lock();
                        let s = &mut sh.settings.sampler;
                        s.instrument = s.instrument.next();
                        s.instrument
                    };
                    self.audio(AudioCmd::Instrument(inst));
                    self.say(inst.label().to_uppercase(), "SHIFT+NOTES = NEXT");
                } else {
                    self.set_touch(TouchMode::Notes);
                }
            }
            Button::PadMode => self.set_pad_mode(PadMode::Pads),
            Button::Keyboard if self.is_held(Button::Shift) => {
                // Shift + Keyboard: next scale
                self.instrument_all_off();
                let (scale, root) = {
                    let mut sh = self.shared.lock();
                    let sm = &mut sh.settings.sampler;
                    sm.scale = sm.scale.next();
                    (sm.scale, sm.root)
                };
                self.say(
                    scale.short(),
                    format!(
                        "{} {}",
                        synth::KEYS[root as usize],
                        scale.label().to_uppercase()
                    ),
                );
            }
            Button::Chords if self.is_held(Button::Shift) => {
                // Shift + Chords: next key
                self.instrument_all_off();
                let (scale, root) = {
                    let mut sh = self.shared.lock();
                    let sm = &mut sh.settings.sampler;
                    sm.root = (sm.root + 1).rem_euclid(12);
                    (sm.scale, sm.root)
                };
                self.say(
                    format!("KEY {}", synth::KEYS[root as usize]),
                    scale.label().to_uppercase(),
                );
            }
            Button::Keyboard => self.set_pad_mode(PadMode::Keyboard),
            Button::Chords => self.set_pad_mode(PadMode::Chords),
            Button::Step => {
                let (on, div) = {
                    let mut sh = self.shared.lock();
                    let s = &mut sh.settings.sampler;
                    if self.held[Button::Shift.index()] {
                        // Shift + Step: next grid
                        let i = crate::config::STEP_DIVS
                            .iter()
                            .position(|(d, _)| (*d - s.step_div).abs() < 1e-3)
                            .unwrap_or(0);
                        s.step_div =
                            crate::config::STEP_DIVS[(i + 1) % crate::config::STEP_DIVS.len()].0;
                        s.step = true;
                    } else {
                        s.step = !s.step;
                    }
                    (s.step, s.step_div)
                };
                let bpm = self.shared.lock().settings.sampler.bpm;
                self.say(
                    if on {
                        format!("STEP {}", crate::config::step_label(div))
                    } else {
                        "STEP OFF".into()
                    },
                    if on {
                        format!("SNAP TO {bpm:.0} BPM")
                    } else {
                        "FREE TIMING".into()
                    },
                );
            }
            Button::Left | Button::Right if notes => {
                let base = {
                    let mut sh = self.shared.lock();
                    let s = &mut sh.settings.sampler;
                    s.notes_base =
                        (s.notes_base + if b == Button::Right { 12 } else { -12 }).clamp(12, 96);
                    s.notes_base
                };
                self.say(format!("OCT {}", synth::note_name(base)), "PAD 1");
            }
            Button::Browse => {
                if self.browsing {
                    self.close_browser();
                    self.say("BROWSE", "CLOSED");
                } else {
                    self.open_browser();
                    self.say("BROWSE", "TURN · PRESS · HIT A PAD");
                }
            }
            Button::Sampling => self.toggle_arm(),
            Button::Play if self.is_held(Button::Shift) => {
                let on = {
                    let mut sh = self.shared.lock();
                    sh.settings.sampler.metronome = !sh.settings.sampler.metronome;
                    sh.settings.sampler.metronome
                };
                self.apply_metronome();
                self.say(if on { "METRO ON" } else { "METRO OFF" }, "");
            }
            Button::Play => {
                // start the loop from the top, or stop it
                let run = !self.loop_running();
                if run {
                    self.send_loop_length();
                }
                self.audio(AudioCmd::Loop(LoopCmd::Run(run)));
                self.say(
                    if run { "LOOP PLAY" } else { "LOOP STOP" },
                    format!("{} BARS", self.loop_bars),
                );
            }
            Button::Restart => {
                self.audio(AudioCmd::Loop(LoopCmd::Restart));
                self.say("RESTART", "BEAT 1");
            }
            Button::Rec if self.is_held(Button::Shift) => {
                let i = LOOP_BARS
                    .iter()
                    .position(|b| *b == self.loop_bars)
                    .unwrap_or(2);
                self.set_loop_bars(LOOP_BARS[(i + 1) % LOOP_BARS.len()]);
                self.say(format!("{} BARS", self.loop_bars), "LOOP LENGTH");
            }
            Button::Rec => self.loop_arm(!self.loop_rec),
            Button::Pattern => self.loop_double(),
            Button::Events => self.loop_undo(),
            Button::Variation => self.loop_quantize(),
            Button::Lock => self.toggle_take(),
            Button::Follow => {
                let on = {
                    let mut sh = self.shared.lock();
                    sh.settings.sampler.metronome = !sh.settings.sampler.metronome;
                    sh.settings.sampler.metronome
                };
                self.apply_metronome();
                self.say(if on { "METRO ON" } else { "METRO OFF" }, "");
            }
            Button::FixedVel => {
                self.fixed_vel = !self.fixed_vel;
                self.say(
                    if self.fixed_vel {
                        "FIXED VEL"
                    } else {
                        "DYN VEL"
                    },
                    "PAD VELOCITY",
                );
            }
            Button::Solo => self.say("SOLO", "PRESS A PAD"),
            Button::Duplicate => self.say("DUPLICATE", "PRESS THE TARGET PAD"),
            Button::Group => {
                self.loop_view = !self.loop_view;
                self.group_used = false;
                if self.loop_view {
                    self.say(
                        format!("LOOPER {}", self.loop_target + 1),
                        "PAD = SELECT · MUTE / ERASE + PAD",
                    );
                } else {
                    self.say("PADS", "");
                }
            }
            Button::Scene => self.say("GROUP", "PRESS PAD 1-8"),
            Button::Auto if self.is_held(Button::Shift) => {
                self.clear_autos();
                self.say("AUTO", "ALL OFF");
            }
            Button::Auto => self.say(
                format!("AUTO {}", AUTO_RATES[self.auto_rate].1),
                "HOLD + PAD · WHEEL = RATE",
            ),
            Button::Stop => {
                self.audio(AudioCmd::Loop(LoopCmd::Run(false)));
                self.audio(AudioCmd::Loop(LoopCmd::Record(None)));
                self.loop_rec = false;
                self.clear_autos();
                self.audio(AudioCmd::StopAll);
                self.say("STOP", "LOOP · AUTO · VOICES");
            }
            Button::Tap => {
                let now = Instant::now();
                self.taps
                    .retain(|t| now.duration_since(*t) < Duration::from_secs(2));
                self.taps.push(now);
                if self.taps.len() >= 2 {
                    let span = now.duration_since(self.taps[0]).as_secs_f32();
                    let bpm = (60.0 * (self.taps.len() - 1) as f32 / span)
                        .clamp(20.0, 300.0)
                        .round();
                    self.shared.lock().settings.sampler.bpm = bpm;
                    self.apply_metronome();
                    self.say(format!("{bpm} BPM"), "TAP TEMPO");
                }
                if self.taps.len() > 4 {
                    self.taps.remove(0);
                }
            }
            Button::Left | Button::Right => {
                let g = {
                    let mut sh = self.shared.lock();
                    let g = &mut sh.session.current_group;
                    *g = if b == Button::Right {
                        (*g + 1) % GROUPS
                    } else {
                        (*g + GROUPS - 1) % GROUPS
                    };
                    *g
                };
                self.say(format!("GROUP {}", group_letter(g)), "");
            }
            Button::EncoderPress if self.is_held(Button::Pitch) => {
                let pad = self.selected;
                let st = {
                    let mut sh = self.shared.lock();
                    let p = sh.session.pad_mut(pad);
                    p.stretch = !p.stretch;
                    p.stretch
                };
                self.say(
                    if st { "STRETCH" } else { "RESAMPLE" },
                    format!("PAD {} PITCH", pad + 1),
                );
            }
            Button::EncoderPress => self.browse_press(),
            Button::Erase => self.say("ERASE", "PRESS A PAD"),
            Button::Mute => self.say("MUTE", "PRESS A PAD"),
            Button::NoteRepeat => self.say(
                format!("RPT {}", REPEAT_RATES[self.repeat_rate].1),
                "HOLD + PADS",
            ),
            _ => {}
        }
    }

    fn browse_kits(&self) -> bool {
        self.shared.lock().status.browse_kits
    }

    fn open_browser(&mut self) {
        if !self.browsing {
            self.browsing = true;
            if self.browse_kits() {
                let lib = self.shared.lock().settings.primary_library();
                self.kits = crate::kit::installed(&lib);
            }
        }
        self.browse_last = Instant::now();
        self.shared.lock().status.browsing = true;
    }

    fn close_browser(&mut self) {
        self.browsing = false;
        self.shared.lock().status.browsing = false;
    }

    /// The wheel moves through the list the app shows on the left: samples
    /// or installed kits. Shift + wheel jumps a folder (samples) or 5 kits.
    fn browse_move(&mut self, delta: i32) {
        self.open_browser();
        let jump = self.is_held(Button::Shift);
        if self.browse_kits() {
            let n = self.kits.len();
            if n == 0 {
                self.say("NO KITS", "INSTALL KITS IN BROWSE");
                return;
            }
            let step = if jump { delta * 5 } else { delta };
            self.kit_idx = (self.kit_idx as i64 + step as i64).clamp(0, n as i64 - 1) as usize;
            self.shared.lock().status.kit_index = self.kit_idx;
            return;
        }
        let lib = self.shared.lock().library.clone();
        let n = lib.len();
        if n == 0 {
            self.say("NO SAMPLES", "ADD FOLDER IN APP");
            return;
        }
        let mut idx = self.browse_idx.min(n - 1);
        if jump {
            // first entry of the next / previous folder
            let folder = lib[idx].folder.clone();
            if delta > 0 {
                idx = (idx..n).find(|i| lib[*i].folder != folder).unwrap_or(n - 1);
            } else {
                let start = (0..=idx).rev().find(|i| lib[*i].folder != folder);
                idx = match start {
                    Some(i) => {
                        let f = lib[i].folder.clone();
                        (0..=i)
                            .rev()
                            .take_while(|j| lib[*j].folder == f)
                            .last()
                            .unwrap_or(i)
                    }
                    None => 0,
                };
            }
        } else {
            idx = (idx as i64 + delta as i64).clamp(0, n as i64 - 1) as usize;
        }
        self.browse_idx = idx;
        self.shared.lock().status.browse_index = idx;
    }

    /// Wheel press: preview the sample, or load the kit into the group.
    fn browse_press(&mut self) {
        if !self.browsing {
            self.open_browser();
            self.say("BROWSE", "TURN · PRESS · HIT A PAD");
            return;
        }
        self.browse_last = Instant::now();
        if self.browse_kits() {
            if let Some(k) = self.kits.get(self.kit_idx).cloned() {
                let g = crate::kit::load_installed(&k);
                self.request_session_samples(&Session {
                    groups: vec![g.clone()],
                    current_group: 0,
                    song: Default::default(),
                    mixer: Default::default(),
                });
                let group = {
                    let mut sh = self.shared.lock();
                    let cg = sh.session.current_group;
                    sh.session.groups[cg] = g;
                    cg
                };
                self.say(
                    "KIT LOADED",
                    format!("{} > GROUP {}", k.manifest.name, group_letter(group)),
                );
            }
            return;
        }
        let entry = self.shared.lock().library.get(self.browse_idx).cloned();
        if let Some(e) = entry {
            self.preview(&e.path);
        }
    }

    fn sampler_encoder(&mut self, delta: i32) {
        if self.loop_view && !self.is_held(Button::Auto) && !self.is_held(Button::Tempo) {
            // looper view: the wheel sets the loop length
            let i = LOOP_BARS
                .iter()
                .position(|b| *b == self.loop_bars)
                .unwrap_or(2) as i32;
            let i = (i + delta.signum()).clamp(0, LOOP_BARS.len() as i32 - 1);
            self.set_loop_bars(LOOP_BARS[i as usize]);
            self.say(format!("{} BARS", self.loop_bars), "LOOP LENGTH");
            return;
        }
        if self.is_held(Button::Auto) {
            let n = AUTO_RATES.len() as i32;
            self.auto_rate = (self.auto_rate as i32 + delta.signum()).clamp(0, n - 1) as usize;
            self.say(
                format!("AUTO {}", AUTO_RATES[self.auto_rate].1),
                "FOR THE NEXT PAD",
            );
            return;
        }
        let fine = self.is_held(Button::Shift);
        let modifier = [
            Button::Tempo,
            Button::Pitch,
            Button::Volume,
            Button::Swing,
            Button::Mod,
        ]
        .iter()
        .any(|b| self.is_held(*b));
        if !modifier {
            self.browse_move(delta);
            return;
        }
        let pad = self.selected;
        if self.is_held(Button::Tempo) {
            let bpm = {
                let mut sh = self.shared.lock();
                let s = &mut sh.settings.sampler;
                s.bpm = (s.bpm + delta as f32 * if fine { 0.1 } else { 1.0 }).clamp(20.0, 300.0);
                s.bpm
            };
            self.apply_metronome();
            self.say(format!("{bpm:.1} BPM"), "TEMPO");
        } else if self.is_held(Button::Pitch) {
            let t = {
                let mut sh = self.shared.lock();
                let p = sh.session.pad_mut(pad);
                p.tune = (p.tune + delta as f32 * if fine { 0.1 } else { 1.0 }).clamp(-36.0, 36.0);
                p.tune
            };
            let mode = if self.shared.lock().session.pad(pad).stretch {
                "STRETCH"
            } else {
                "RESAMPLE"
            };
            self.say(format!("TUNE {t:+.1}"), format!("PAD {} {mode}", pad + 1));
        } else if self.is_held(Button::Volume) && !fine {
            let m = {
                let mut sh = self.shared.lock();
                let a = &mut sh.settings.audio;
                a.master = (a.master + delta as f32 * 0.02).clamp(0.0, 1.5);
                a.master
            };
            self.audio(AudioCmd::Master(m));
            self.say(format!("MASTER {:.0}", m * 100.0), "VOLUME + WHEEL");
        } else if self.is_held(Button::Volume) {
            let g = {
                let mut sh = self.shared.lock();
                let p = sh.session.pad_mut(pad);
                p.gain = (p.gain + delta as f32 * 0.02).clamp(0.0, 2.0);
                p.gain
            };
            self.say(format!("VOL {:.0}%", g * 100.0), format!("PAD {}", pad + 1));
        } else if self.is_held(Button::Swing) || self.is_held(Button::Mod) {
            let pan = {
                let mut sh = self.shared.lock();
                let p = sh.session.pad_mut(pad);
                p.pan = (p.pan + delta as f32 * 0.05).clamp(-1.0, 1.0);
                p.pan
            };
            self.say(
                format!("PAN {:+.0}", pan * 100.0),
                format!("PAD {}", pad + 1),
            );
        }
    }

    fn toggle_arm(&mut self) {
        if self.recording.as_ref().is_some_and(|r| r.pad.is_some()) {
            self.finish_recording();
            return;
        }
        if self.recording.is_some() {
            self.recording = None;
            self.shared.lock().status.armed = false;
            self.say("SAMPLING", "CANCELLED");
            return;
        }
        let input = self.shared.lock().settings.audio.input_device.clone();
        match audio::start_input(input.as_deref()) {
            Ok(rec) => {
                log::info!("recording input: {}", rec.device_name);
                self.recording = Some(Recording {
                    pad: None,
                    rec,
                    frames: Vec::new(),
                    started: Instant::now(),
                });
                self.browsing = false;
                let mut sh = self.shared.lock();
                sh.status.armed = true;
                sh.status.browsing = false;
                drop(sh);
                self.say("HIT A PAD", "TO START SAMPLING");
            }
            Err(e) => self.say("NO INPUT", e.to_string()),
        }
    }

    fn update_recording(&mut self) {
        let Some(rec) = &mut self.recording else {
            return;
        };
        let mut peak = 0.0f32;
        for chunk in rec.rec.rx.try_iter() {
            for f in &chunk {
                peak = peak.max(f[0].abs()).max(f[1].abs());
            }
            if rec.pad.is_some() {
                rec.frames.extend_from_slice(&chunk);
            }
        }
        let secs = rec.frames.len() as f32 / rec.rec.rate as f32;
        let pad = rec.pad;
        {
            let mut sh = self.shared.lock();
            sh.status.input_level = sh.status.input_level * 0.85 + peak * 0.15;
            sh.status.input_level = sh.status.input_level.max(peak);
            sh.status.recording = pad.map(|p| (p, secs));
        }
        if pad.is_some() && secs >= MAX_RECORD_S {
            self.finish_recording();
        }
    }

    fn finish_recording(&mut self) {
        let Some(mut rec) = self.recording.take() else {
            return;
        };
        for chunk in rec.rec.rx.try_iter() {
            rec.frames.extend_from_slice(&chunk);
        }
        let rate = rec.rec.rate;
        drop(rec.rec); // close the input device
        let Some(pad) = rec.pad else { return };
        let (trim, norm, lib) = {
            let mut sh = self.shared.lock();
            sh.status.armed = false;
            sh.status.recording = None;
            let s = &sh.settings;
            (
                s.sampler.trim_recordings,
                s.sampler.normalize_recordings,
                s.primary_library(),
            )
        };
        let mut frames = rec.frames;
        audio::process_recording(&mut frames, rate, trim, norm);
        if frames.len() < (rate as usize / 50) {
            self.say("TOO QUIET", "NOTHING RECORDED");
            return;
        }
        let path = audio::recording_path(&lib);
        match audio::save_wav(&path, &frames, rate) {
            Ok(()) => {
                let secs = frames.len() as f32 / rate as f32;
                self.cache
                    .insert(path.clone(), Arc::new(audio::Sample { frames, rate }));
                let mut sh = self.shared.lock();
                sh.session.pad_mut(pad).sample = Some(path);
                sh.library = Arc::new(library::scan(&sh.settings.library_dirs));
                drop(sh);
                self.say(format!("SAVED {secs:.1}S"), format!("PAD {}", pad + 1));
            }
            Err(e) => self.say("SAVE ERROR", e.to_string()),
        }
    }

    // -- midi ---------------------------------------------------------------------

    fn midi_send(&mut self, msg: &[u8]) {
        if let Some(m) = &mut self.midi {
            m.send(msg);
        }
    }

    fn all_midi_notes_off(&mut self) {
        let ch = self.shared.lock().settings.midi.pad_channel.clamp(1, 16) - 1;
        for pad in 0..PADS {
            if let Some(n) = self.midi_notes[pad].take() {
                self.midi_send(&[0x80 | ch, n, 0]);
            }
        }
    }

    fn midi_pad_down(&mut self, pad: usize, velocity: f32) {
        let m = self.shared.lock().settings.midi.clone();
        let ch = m.pad_channel.clamp(1, 16) - 1;
        if let Some(n) = self.midi_notes[pad].take() {
            self.midi_send(&[0x80 | ch, n, 0]);
        }
        let note = m.base_note as i32 + pad as i32 + 12 * self.octave;
        if !(0..=127).contains(&note) {
            return;
        }
        let vel = if self.fixed_vel {
            127
        } else {
            ((velocity.powf(m.velocity_curve.max(0.1)) * 127.0).round() as u8).clamp(1, 127)
        };
        self.midi_notes[pad] = Some(note as u8);
        self.last_at[pad] = 0;
        self.midi_send(&[0x90 | ch, note as u8, vel]);
        self.say(
            format!("{} {vel}", note_name(note as u8)),
            format!("PAD {}  NOTE {note}", pad + 1),
        );
    }

    fn midi_button(&mut self, b: Button, pressed: bool) {
        match b {
            Button::Left | Button::Right => {
                if pressed {
                    self.octave =
                        (self.octave + if b == Button::Right { 1 } else { -1 }).clamp(-3, 4);
                    self.shared.lock().status.octave = self.octave;
                    self.say(format!("OCT {:+}", self.octave), "");
                }
            }
            Button::FixedVel => {
                if pressed {
                    self.fixed_vel = !self.fixed_vel;
                    self.say(
                        if self.fixed_vel {
                            "FIXED VEL"
                        } else {
                            "DYN VEL"
                        },
                        "",
                    );
                }
            }
            _ => {
                let (base, ch) = {
                    let sh = self.shared.lock();
                    (
                        sh.settings.midi.button_cc_base,
                        sh.settings.midi.control_channel.clamp(1, 16) - 1,
                    )
                };
                let cc = (base as usize + b.index()).min(127) as u8;
                self.midi_send(&[0xB0 | ch, cc, if pressed { 127 } else { 0 }]);
                if pressed {
                    self.say(b.name().to_uppercase(), format!("CC {cc}"));
                }
            }
        }
    }

    /// Lights controlled by the DAW: CC on the control channel = button LED,
    /// note on the pad channel = pad colour (velocity picks the colour).
    fn midi_feedback(&mut self, msg: &[u8]) {
        if msg.len() < 3 {
            return;
        }
        let m = self.shared.lock().settings.midi.clone();
        let (st, ch) = (msg[0] & 0xF0, msg[0] & 0x0F);
        if (st == 0x90 || st == 0x80) && ch + 1 == m.pad_channel {
            let vel = if st == 0x90 { msg[2] } else { 0 };
            for pad in 0..PADS {
                if m.base_note as i32 + pad as i32 + 12 * self.octave == msg[1] as i32 {
                    self.pad_fb[pad] = (vel > 0).then_some(vel);
                }
            }
        } else if st == 0xB0 && ch + 1 == m.control_channel {
            let idx = msg[1] as i32 - m.button_cc_base as i32;
            if (0..41).contains(&idx) {
                self.btn_fb[idx as usize] = msg[2];
            }
        }
    }

    // -- keys ---------------------------------------------------------------------

    fn keys_pad(&mut self, pad: usize, down: bool) {
        if down {
            let combo = self
                .shared
                .lock()
                .settings
                .keys
                .pads
                .get(pad)
                .cloned()
                .unwrap_or_default();
            match keys::parse_combo(&combo) {
                Ok(k) if !k.is_empty() => {
                    if let Some(ks) = &mut self.keys {
                        ks.press(&k);
                    }
                    self.say(keys::combo_label(&k), format!("PAD {}", pad + 1));
                    self.key_down[pad] = k;
                }
                Ok(_) => self.say(format!("PAD {}", pad + 1), "NO KEY"),
                Err(e) => self.say("BAD KEY", e.to_string()),
            }
        } else {
            let k = std::mem::take(&mut self.key_down[pad]);
            if let Some(ks) = &mut self.keys {
                ks.release(&k);
            }
        }
    }

    fn keys_button(&mut self, b: Button, pressed: bool) {
        if pressed {
            let combo = self
                .shared
                .lock()
                .settings
                .keys
                .buttons
                .get(b.name())
                .cloned();
            if let Some(Ok(k)) = combo.map(|c| keys::parse_combo(&c))
                && !k.is_empty()
            {
                if let Some(ks) = &mut self.keys {
                    ks.press(&k);
                }
                self.say(keys::combo_label(&k), b.name().to_uppercase());
                self.btn_keys_down.push((b, k));
            }
        } else if let Some(i) = self.btn_keys_down.iter().position(|(bb, _)| *bb == b) {
            let (_, k) = self.btn_keys_down.remove(i);
            if let Some(ks) = &mut self.keys {
                ks.release(&k);
            }
        }
    }

    fn release_all_keys(&mut self) {
        let mut all: Vec<Vec<keys::Key>> = self.key_down.iter_mut().map(std::mem::take).collect();
        all.extend(self.btn_keys_down.drain(..).map(|(_, k)| k));
        if let Some(ks) = &mut self.keys {
            for k in all.iter().filter(|k| !k.is_empty()) {
                ks.release(k);
            }
        }
    }

    // -- lights -------------------------------------------------------------------

    /// Light settings of a pad in a mode: (colour at rest, hit colour, effect).
    fn pad_look(&self, pad: usize, mode: Mode) -> (Rgb, Rgb, HitEffect) {
        let sh = self.shared.lock();
        let t = &sh.theme;
        let hex = |s: &Option<String>| s.as_deref().and_then(Rgb::from_hex);
        let (base, full, hit, effect) = match mode {
            Mode::Sampler if sh.settings.sampler.pad_mode == PadMode::Chords => {
                // tonic chords in the accent colour, the others white
                let c = if matches!(pad, 0 | 7 | 8 | 15) {
                    t.accent()
                } else {
                    Rgb::WHITE
                };
                (
                    c.scale(t.idle_level),
                    t.accent(),
                    None,
                    Some(HitEffect::Flash),
                )
            }
            Mode::Sampler if sh.settings.sampler.pad_mode == PadMode::Keyboard => {
                // the key's root notes in the accent colour; on the chromatic
                // scale, notes outside the major scale of the key are dim
                let sm = &sh.settings.sampler;
                let note = sm.scale.note(sm.notes_base, sm.root, pad);
                let rel = (note - sm.root).rem_euclid(12);
                let (c, level) = if rel == 0 {
                    (t.accent(), t.idle_level)
                } else if sm.scale == synth::Scale::Chromatic
                    && !synth::Scale::Major.steps().contains(&rel)
                {
                    (Rgb::WHITE, 0.15)
                } else {
                    (Rgb::WHITE, t.idle_level)
                };
                (c.scale(level), t.accent(), None, Some(HitEffect::Flash))
            }
            Mode::Sampler => {
                let slot = sh.session.pad(pad);
                let c = hex(&slot.color).unwrap_or_else(|| t.group_color(sh.session.current_group));
                let level = if slot.sample.is_some() {
                    t.idle_level
                } else {
                    t.empty_level
                };
                (c.scale(level), c, hex(&slot.hit_color), slot.effect)
            }
            Mode::Midi => {
                let look = sh.settings.midi.looks.get(pad).cloned().unwrap_or_default();
                let c = hex(&look.color).unwrap_or_else(|| theme::color(&t.midi_color));
                (c.scale(t.idle_level), c, hex(&look.hit_color), look.effect)
            }
            Mode::Keys => {
                let look = sh.settings.keys.looks.get(pad).cloned().unwrap_or_default();
                let c = hex(&look.color).unwrap_or_else(|| theme::color(&t.keys_color));
                let mapped = sh
                    .settings
                    .keys
                    .pads
                    .get(pad)
                    .is_some_and(|k| !k.trim().is_empty());
                (
                    if mapped {
                        c.scale(t.idle_level)
                    } else {
                        Rgb::BLACK
                    },
                    c,
                    hex(&look.hit_color),
                    look.effect,
                )
            }
        };
        let hit = hit.unwrap_or(match t.hit_style {
            HitStyle::Bright => full,
            HitStyle::White => Rgb::WHITE,
            HitStyle::Accent => t.accent(),
        });
        (base, hit, effect.unwrap_or(t.hit_effect))
    }

    fn pad_base_color(&self, pad: usize, mode: Mode) -> Rgb {
        self.pad_look(pad, mode).0
    }

    fn rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    fn schedule(&mut self, pad: usize, delay_ms: u64, strength: f32, color: Rgb, slow: bool) {
        self.ripples.push(Ripple {
            pad,
            at: Instant::now() + Duration::from_millis(delay_ms),
            strength,
            color,
            slow,
        });
    }

    fn hit(&mut self, pad: usize, velocity: f32, mode: Mode) {
        let (_, color, effect) = self.pad_look(pad, mode);
        let v = velocity.clamp(0.0, 1.0);
        if effect == HitEffect::None {
            return;
        }
        self.flash[pad] = 0.6 + 0.4 * v;
        self.flash_color[pad] = color;
        self.flash_slow[pad] = effect == HitEffect::Glow;
        let (r, c) = ((pad / 4) as i32, (pad % 4) as i32);
        match effect {
            HitEffect::Ripple => {
                for p in 0..PADS {
                    let d = ((p / 4) as i32 - r).abs().max(((p % 4) as i32 - c).abs());
                    if (1..=3).contains(&d) {
                        let strength = (0.75 - 0.2 * d as f32) * (0.6 + 0.4 * v);
                        self.schedule(p, 110 * d as u64, strength, color, false);
                    }
                }
            }
            HitEffect::Cross => {
                for p in 0..PADS {
                    let (pr, pc) = ((p / 4) as i32, (p % 4) as i32);
                    let d = if pr == r {
                        (pc - c).abs()
                    } else if pc == c {
                        (pr - r).abs()
                    } else {
                        0
                    };
                    if d > 0 {
                        self.schedule(
                            p,
                            70 * d as u64,
                            (0.8 - 0.15 * d as f32) * (0.6 + 0.4 * v),
                            color,
                            false,
                        );
                    }
                }
            }
            HitEffect::Sparkle => {
                for i in 0..4 {
                    let p = (self.rand() as usize) % PADS;
                    if p != pad {
                        let delay = 40 + i * 70 + (self.rand() % 60) as u64;
                        self.schedule(p, delay, 0.55 + 0.3 * v, color, false);
                    }
                }
            }
            _ => {}
        }
    }

    fn render(&mut self, screen: bool) {
        let t = now_secs(self.start);
        let dt = self.last_render.elapsed().as_secs_f32().min(0.1);
        self.last_render = Instant::now();
        let (theme, mode, session, settings) = {
            let sh = self.shared.lock();
            (
                sh.theme.clone(),
                sh.settings.mode,
                sh.session.clone(),
                sh.settings.clone(),
            )
        };
        self.dither.smooth = theme.smooth_leds;
        self.dither.advance = self.dev.as_ref().is_some_and(|d| d.led_ready());

        // decay flashes, apply ripples
        let decay = dt * 1000.0 / theme.hit_decay_ms.max(30.0);
        for (f, slow) in self.flash.iter_mut().zip(self.flash_slow) {
            *f = (*f - if slow { decay * 0.35 } else { decay }).max(0.0);
        }
        let now = Instant::now();
        let mut i = 0;
        while i < self.ripples.len() {
            if self.ripples[i].at <= now {
                let r = self.ripples.swap_remove(i);
                if r.strength > self.flash[r.pad] {
                    self.flash[r.pad] = r.strength;
                    self.flash_color[r.pad] = r.color;
                    self.flash_slow[r.pad] = r.slow;
                }
            } else {
                i += 1;
            }
        }

        let mut pads = [Rgb::BLACK; PADS];
        let menu = self.is_held(Button::Logo);
        let boot_t = self.boot.map(|b| b.elapsed().as_secs_f32());
        let idle = !menu
            && theme.idle_animation != IdleAnimation::None
            && self.last_input.elapsed().as_secs_f32() > theme.idle_after_s
            && self.recording.is_none();

        let booting =
            boot_t.filter(|bt| *bt < BOOT_SECS && theme.boot_animation != BootAnimation::None);
        if booting.is_none() {
            self.boot = None;
        }
        // idle sparkle: occasional slow twinkles
        if idle
            && theme.idle_animation == IdleAnimation::Sparkle
            && (self.rand() % 1000) as f32 / 1000.0 < dt * 1.2
        {
            let p = (self.rand() as usize) % PADS;
            self.flash[p] = 0.8;
            self.flash_color[p] = theme.accent();
            self.flash_slow[p] = true;
        }
        {
            for (pad, out) in pads.iter_mut().enumerate() {
                let mut c = self.pad_base_color(pad, mode);
                if menu {
                    c = match Mode::ALL.get(pad) {
                        Some(m) => {
                            let col = match m {
                                Mode::Sampler => theme.accent(),
                                Mode::Midi => theme::color(&theme.midi_color),
                                Mode::Keys => theme::color(&theme.keys_color),
                            };
                            col.scale(if *m == mode { 1.0 } else { 0.3 })
                        }
                        None => Rgb::BLACK,
                    };
                } else if mode == Mode::Sampler {
                    let slot = session.pad(pad);
                    if self.is_held(Button::Scene) {
                        c = if pad < GROUPS {
                            theme
                                .group_color(pad)
                                .scale(if pad == session.current_group {
                                    1.0
                                } else {
                                    0.25
                                })
                        } else {
                            Rgb::BLACK
                        };
                    } else if self.loop_view {
                        // one loop channel per pad
                        let fired = self.loop_fired[pad]
                            .is_some_and(|at| at.elapsed() < Duration::from_millis(110));
                        let selected = self.loop_target == pad;
                        c = if selected && self.loop_rec {
                            self.dither.pad(pad, Rgb(255, 0, 0), span(breath(t, 1.4), 1.0, 4.0))
                        } else if !self.loop_has[pad] {
                            Rgb::WHITE.scale(if selected { 0.7 } else { 0.05 })
                        } else if self.loop_muted[pad] {
                            Rgb(0, 90, 255).scale(if selected { 0.45 } else { 0.2 })
                        } else if fired {
                            Rgb::WHITE
                        } else {
                            Rgb(0, 255, 70).scale(if selected { 1.0 } else { 0.55 })
                        };
                    } else if self.is_held(Button::Mute) && slot.sample.is_some() {
                        c = if slot.muted {
                            Rgb(255, 0, 0).scale(0.15)
                        } else {
                            c.scale(2.5)
                        };
                    } else if self.is_held(Button::Erase) && slot.sample.is_some() {
                        c = Rgb(255, 0, 0).scale(0.5);
                    } else if let Some(rec) = &self.recording {
                        c = match rec.pad {
                            Some(p) if p == pad => {
                                self.dither.pad(pad, Rgb(255, 0, 0), span(breath(t, 1.2), 1.0, 4.0))
                            }
                            Some(_) => c.scale(0.3),
                            None => self.dither.pad(pad, Rgb(255, 0, 0), span(breath(t, 2.2), 1.0, 2.0)),
                        };
                    } else if self.browsing {
                        c = if slot.sample.is_some() {
                            c
                        } else {
                            theme.accent().scale(0.12)
                        };
                    } else if slot.muted {
                        c = c.scale(0.25);
                    }
                } else if mode == Mode::Midi
                    && let Some(v) = self.pad_fb[pad]
                {
                    c = Rgb::from_hue(((v as f32 - 1.0) % 17.0) * 360.0 / 17.0);
                }

                if idle {
                    c = idle_pad(&theme, pad, t, c, &mut self.dither);
                }
                if self.pad_down[pad] && !menu && self.flash[pad] > 0.0 {
                    self.flash[pad] = self.flash[pad].max(0.85);
                }
                // No blending: the pads only have 17 hues, and blends of two
                // colours land on unrelated ones. A lit pad shows its hit
                // colour, never dimmer than its resting colour, then switches
                // back cleanly.
                let f = self.flash[pad];
                *out = if f > 0.08 && !menu {
                    let rest = c.max_component() as f32 / 255.0;
                    let k = (0.25 + 0.75 * f).max(rest);
                    let col = self.flash_color[pad];
                    let full = col.max_component().max(1) as f32;
                    self.dither.pad(pad, col, pad_step_of(full * k))
                } else {
                    c
                };
            }
        }
        if let Some(bt) = booting {
            for (out, b) in pads.iter_mut().zip(boot_pads(&theme, bt)) {
                if let Some(b) = b {
                    *out = b;
                }
            }
        }

        let dev_name = self.dev.as_ref().map(|d| d.info().name);
        let level = self.audio.as_ref().map(|a| a.take_peak()).unwrap_or(0.0);
        let db = if level > 1e-5 {
            20.0 * level.log10()
        } else {
            -96.0
        };
        let target = ((db + 42.0) / 42.0).clamp(0.0, 1.0);
        self.vu = if target > self.vu {
            target
        } else {
            (self.vu - dt * 0.9).max(target)
        };

        if let Some(mut dev) = self.dev.take() {
            for (pad, c) in pads.iter().enumerate() {
                dev.set_pad(pad, *c);
            }
            // buttons
            let pulse = span(breath(t, 1.6), 1.0, 3.0);
            let (loop_run, loop_pos) = self
                .audio
                .as_ref()
                .map(|a| a.loop_state())
                .unwrap_or((false, 0.0));
            let loop_beat = (loop_pos * self.loop_bars as f32 * 4.0).fract() < 0.2;
            let beat =
                settings.sampler.metronome && ((t * settings.sampler.bpm / 60.0).fract() < 0.15);
            let buttons: &'static [Button] = dev.info().buttons;
            for &b in buttons {
                if !b.has_light() {
                    continue;
                }
                let held = self.held[b.index()];
                let lvl = if let Some(l) = booting.and_then(|bt| boot_button(b.index(), bt)) {
                    l
                } else if held {
                    1.0
                } else if b == Button::Logo {
                    0.5
                } else {
                    match mode {
                        Mode::Sampler => match b {
                            Button::Pitch | Button::Mod | Button::Perform | Button::Notes => {
                                let active = matches!(
                                    (b, settings.sampler.touch),
                                    (Button::Pitch, TouchMode::Pitch)
                                        | (Button::Mod, TouchMode::Mod)
                                        | (Button::Perform, TouchMode::Perform)
                                        | (Button::Notes, TouchMode::Notes)
                                );
                                // a latched effect / pump shows even when the strip does something else
                                let latched = b == Button::Perform && self.fx_on;
                                if active {
                                    1.0
                                } else if latched {
                                    0.7
                                } else {
                                    0.3
                                }
                            }
                            Button::PadMode | Button::Keyboard | Button::Chords => {
                                let active = matches!(
                                    (b, settings.sampler.pad_mode),
                                    (Button::PadMode, PadMode::Pads)
                                        | (Button::Keyboard, PadMode::Keyboard)
                                        | (Button::Chords, PadMode::Chords)
                                );
                                if active { 1.0 } else { 0.3 }
                            }
                            Button::Step => {
                                if settings.sampler.step {
                                    // pulses on the grid
                                    let g = (t * settings.sampler.bpm
                                        / 60.0
                                        / settings.sampler.step_div)
                                        .fract();
                                    if g < 0.25 { 1.0 } else { 0.7 }
                                } else {
                                    0.3
                                }
                            }
                            Button::Browse => {
                                if self.browsing {
                                    1.0
                                } else {
                                    0.3
                                }
                            }
                            Button::Sampling => match &self.recording {
                                Some(r) if r.pad.is_some() => 1.0,
                                Some(_) => self.dither.button(b, pulse),
                                None => 0.3,
                            },
                            Button::Play => {
                                if loop_run {
                                    // dips on every beat of the loop
                                    if loop_beat { 0.5 } else { 1.0 }
                                } else {
                                    0.3
                                }
                            }
                            Button::Rec => {
                                if self.loop_rec {
                                    self.dither.button(b, pulse)
                                } else {
                                    0.3
                                }
                            }
                            Button::Group => {
                                if self.loop_view {
                                    1.0
                                } else if self.loop_has.iter().any(|h| *h) {
                                    0.6
                                } else {
                                    0.3
                                }
                            }
                            Button::Auto => {
                                if self.autos.is_empty() {
                                    0.3
                                } else {
                                    1.0
                                }
                            }
                            Button::Restart
                            | Button::Pattern
                            | Button::Variation
                            | Button::Solo
                            | Button::Duplicate => 0.3,
                            Button::Events => {
                                if self.loop_undo.is_some() {
                                    0.6
                                } else {
                                    0.15
                                }
                            }
                            Button::Lock => {
                                if self.take.is_none() {
                                    0.3
                                } else {
                                    self.dither.button(b, pulse)
                                }
                            }
                            Button::Follow => {
                                if settings.sampler.metronome {
                                    1.0
                                } else {
                                    0.3
                                }
                            }
                            Button::FixedVel => {
                                if self.fixed_vel {
                                    1.0
                                } else {
                                    0.3
                                }
                            }
                            Button::Tap => {
                                if beat {
                                    1.0
                                } else {
                                    0.3
                                }
                            }
                            Button::Scene
                            | Button::Erase
                            | Button::Mute
                            | Button::Select
                            | Button::NoteRepeat
                            | Button::Stop
                            | Button::Tempo
                            | Button::Volume
                            | Button::Left
                            | Button::Right
                            | Button::Swing => 0.3,
                            _ => 0.0,
                        },
                        Mode::Midi => {
                            let fb = self.btn_fb[b.index()];
                            match b {
                                Button::FixedVel => {
                                    if self.fixed_vel {
                                        1.0
                                    } else {
                                        0.3
                                    }
                                }
                                Button::Left => {
                                    if self.octave < 0 {
                                        0.7
                                    } else {
                                        0.3
                                    }
                                }
                                Button::Right => {
                                    if self.octave > 0 {
                                        0.7
                                    } else {
                                        0.3
                                    }
                                }
                                _ if fb > 0 => {
                                    if fb >= 64 {
                                        1.0
                                    } else {
                                        0.3
                                    }
                                }
                                _ => 0.0,
                            }
                        }
                        Mode::Keys => {
                            if settings
                                .keys
                                .buttons
                                .get(b.name())
                                .is_some_and(|k| !k.is_empty())
                            {
                                0.3
                            } else {
                                0.0
                            }
                        }
                    }
                };
                dev.set_button(b, lvl);
            }
            // touch strip: output level meter (sampler) / dim line otherwise
            let n = dev.info().strip_leds;
            for i in 0..n {
                let pos = (i as f32 + 0.5) / n as f32;
                let boot_strip = booting.map(|bt| {
                    // a light runs across the strip while the pads wake up
                    let head = bt / 1.1 * n as f32;
                    if bt < 1.1 && (i as f32) <= head {
                        if head - (i as f32) < 3.0 { 0.8 } else { 0.3 }
                    } else {
                        0.0
                    }
                });
                // looper: the strip is the loop, one block per bar, with a
                // white playhead; red while recording
                if booting.is_none()
                    && mode == Mode::Sampler
                    && self.recording.is_none()
                    && self.strip_pos.is_none()
                    && (loop_run || self.loop_view)
                {
                    let bars = self.loop_bars as f32;
                    let bar = (pos * bars).floor();
                    let cur = (loop_pos * bars).floor();
                    let first = (pos - bar / bars) * (n as f32) < 1.0;
                    let base = if self.loop_rec {
                        Rgb(255, 0, 0)
                    } else {
                        Rgb(0, 255, 70)
                    };
                    let c = if !loop_run {
                        if first {
                            Rgb::WHITE.scale(0.3)
                        } else {
                            base.scale(0.06)
                        }
                    } else if (pos - loop_pos).abs() * (n as f32) < 0.6 {
                        Rgb::WHITE
                    } else if bar == cur && pos < loop_pos {
                        base.scale(0.7)
                    } else if bar < cur {
                        base.scale(0.18)
                    } else if first {
                        Rgb::WHITE.scale(0.3)
                    } else {
                        Rgb::BLACK
                    };
                    dev.set_strip(i, c);
                    continue;
                }
                // colour of the strip: the effect, the instrument, or the mode
                let strip_color = if booting.is_some() {
                    Rgb::WHITE
                } else if self.recording.is_some() {
                    Rgb(255, 0, 0)
                } else if mode == Mode::Sampler {
                    let sm = &settings.sampler;
                    match sm.touch {
                        TouchMode::Pitch => Rgb::WHITE,
                        TouchMode::Mod => Rgb::from_hex("#ff2bd6").unwrap(),
                        TouchMode::Perform => Rgb::from_hex(sm.fx.color()).unwrap(),
                        TouchMode::Notes => Rgb::from_hex(sm.instrument.color()).unwrap(),
                    }
                } else {
                    theme.accent()
                };
                let lvl = if let Some(l) = boot_strip {
                    l
                } else {
                    match mode {
                        Mode::Sampler => {
                            let meter = if self.recording.is_some() {
                                self.shared.lock().status.input_level.sqrt()
                            } else {
                                self.vu
                            };
                            // idle strip = level meter, the top LED brighter
                            let vu_led = if pos < meter {
                                if meter - pos < 1.0 / n as f32 {
                                    1.0
                                } else {
                                    0.3
                                }
                            } else {
                                0.0
                            };
                            let near = |p: f32| ((pos - p).abs() * n as f32) < 0.6;
                            match (
                                self.recording.is_some(),
                                settings.sampler.touch,
                                self.strip_pos,
                            ) {
                                (true, _, _) => vu_led,
                                // pitch: the span from the centre to the finger
                                (_, TouchMode::Pitch, Some(p)) => {
                                    if near(p) {
                                        1.0
                                    } else if (pos - 0.5) * (p - 0.5) > 0.0
                                        && (pos - 0.5).abs() < (p - 0.5).abs()
                                    {
                                        0.3
                                    } else {
                                        0.0
                                    }
                                }
                                (_, TouchMode::Pitch | TouchMode::Mod | TouchMode::Notes, None) => {
                                    vu_led
                                }
                                (_, TouchMode::Mod, Some(p)) => {
                                    // the lit part pulses at the roll speed
                                    let div =
                                        crate::fx::BuildRoll::beats(p, settings.sampler.roll_snap);
                                    let on = (t * settings.sampler.bpm / 60.0 / div).fract() < 0.5;
                                    if pos <= p {
                                        if on { 1.0 } else { 0.3 }
                                    } else {
                                        0.0
                                    }
                                }
                                (_, TouchMode::Perform | TouchMode::Notes, Some(p)) => {
                                    if near(p) {
                                        1.0
                                    } else {
                                        0.0
                                    }
                                }
                                (_, TouchMode::Perform, None) => {
                                    // a latched effect keeps a light where you left it
                                    if self.fx_on && near(self.fx_amount) {
                                        1.0
                                    } else {
                                        vu_led
                                    }
                                }
                            }
                        }
                        _ => 0.0,
                    }
                };
                dev.set_strip(i, strip_color.scale(lvl));
            }

            if screen && let Some(canvas) = dev.canvas() {
                canvas.clear();
                draw_screen(canvas, self, &theme, mode, &session, &settings, boot_t);
            }
            if let Err(e) = dev.flush(screen) {
                log::warn!("controller write failed: {e}");
                self.disconnect();
                return;
            }
            let shot = if screen {
                dev_screen(Some(&mut dev))
            } else {
                None
            };
            self.dev = Some(dev);
            let mut sh = self.shared.lock();
            sh.status.pad_colors = pads;
            sh.status.fx_on = self.fx_on;
            sh.status.mod_depth = self.mod_depth;
            sh.status.output_level = level.max(sh.status.output_level * 0.9);
            if let Some(s) = shot {
                sh.status.screen = Some(s);
            }
        } else {
            let mut sh = self.shared.lock();
            sh.status.pad_colors = pads;
            sh.status.fx_on = self.fx_on;
            sh.status.mod_depth = self.mod_depth;
            sh.status.output_level = level.max(sh.status.output_level * 0.9);
            let _ = dev_name;
        }
    }
}

fn dev_screen(dev: Option<&mut Box<dyn Controller>>) -> Option<(usize, usize, Vec<u8>)> {
    let c = dev?.canvas()?;
    Some((c.width, c.height, c.pixels.clone()))
}

/// Order in which pads appear: the centre, then the outer ring clockwise.
const SPIRAL: [usize; 16] = [5, 6, 10, 9, 0, 1, 2, 3, 7, 11, 15, 14, 13, 12, 8, 4];

/// The cube mark on the 4x4 grid: 1 = top face (accent), 2 = left face
/// (white), 3 = right face (dim white), 0 = off. Row 0 is the bottom row.
const CUBE: [u8; 16] = [
    0, 2, 3, 0, //
    2, 2, 3, 3, //
    1, 1, 1, 1, //
    0, 1, 1, 0, //
];

/// Boot animation frame. `None` = show the normal pad colour (used for the
/// final dissolve into the regular display).
fn boot_pads(theme: &Theme, t: f32) -> [Option<Rgb>; PADS] {
    let mut out = [None; PADS];
    let accent = theme.accent();
    for (pad, o) in out.iter_mut().enumerate() {
        let (row, col) = ((pad / 4) as f32, (pad % 4) as f32);
        // dissolve: from the top row down, pads hand over to the normal view
        let handover = 2.75 + (3.0 - row) * 0.17 + col * 0.03;
        if t >= handover {
            continue;
        }
        let order = SPIRAL.iter().position(|p| *p == pad).unwrap_or(0) as f32;
        *o = Some(match theme.boot_animation {
            BootAnimation::Cube => {
                if t < 1.1 {
                    // pads wake up one by one, spiralling out from the centre
                    let k = ((t - order * 0.055) / 0.25).clamp(0.0, 1.0);
                    Rgb::WHITE
                        .scale(0.15 + 0.6 * k * k)
                        .scale((k > 0.0) as u8 as f32)
                } else {
                    // the cube assembles face by face: top, left, right
                    let face = CUBE[pad];
                    let start = 1.1 + 0.28 * (face.max(1) - 1) as f32;
                    let on = face > 0 && t >= start;
                    // a highlight sweeps across the finished cube
                    let sweep = ((t - 2.05) * 5.0 - (row + col) * 0.6).clamp(0.0, 1.0);
                    let shine = sweep > 0.0 && sweep < 1.0;
                    match (on, face) {
                        (false, 0) => Rgb::BLACK,
                        (false, _) => Rgb::WHITE.scale(0.15),
                        (true, 1) => {
                            if shine {
                                Rgb::WHITE
                            } else {
                                accent
                            }
                        }
                        (true, 2) => Rgb::WHITE.scale(if shine { 1.0 } else { 0.8 }),
                        _ => Rgb::WHITE.scale(if shine { 0.8 } else { 0.3 }),
                    }
                }
            }
            BootAnimation::Sweep => {
                let d = (row + col) / 6.0;
                let x = 1.0 - ((t / 1.6) - d).abs() * 2.5;
                accent.mix(theme.accent2(), d).scale(x.clamp(0.15, 1.0))
            }
            BootAnimation::Rainbow => {
                Rgb::from_hue((row + col) * 40.0 + t * 120.0).scale((t * 1.5).min(1.0))
            }
            BootAnimation::None => return out,
        });
    }
    out
}

/// Button LED level during boot: all off, then they come on one by one.
fn boot_button(index: usize, t: f32) -> Option<f32> {
    let on_at = 1.9 + index as f32 * 0.02;
    if t < on_at {
        Some(0.0)
    } else if t < BOOT_SECS {
        Some(0.3)
    } else {
        None
    }
}

/// A slow breath, 0..1: eased so it rests a moment when full and when empty.
fn breath(t: f32, period: f32) -> f32 {
    let x = 0.5 - 0.5 * (std::f32::consts::TAU * t / period).cos();
    x * x * (3.0 - 2.0 * x)
}

/// `b` (0..1) as a brightness step from `lo` to `hi`. It overshoots both
/// ends and is clamped there, so the fade turns around while every light
/// sits steadily on a whole step, never right at a light's threshold
/// (which would light it for a frame or two).
fn span(b: f32, lo: f32, hi: f32) -> f32 {
    (lo + (hi - lo) * (b * 1.16 - 0.08)).clamp(lo, hi)
}

/// Pad LED brightness of each hardware step: off, then dim to bright.
const PAD_LEVELS: [f32; 5] = [0.0, 40.0, 105.0, 175.0, 255.0];
/// Button LED level of each hardware step: off, dim, normal, bright.
const BUTTON_LEVELS: [f32; 4] = [0.0, 0.2, 0.6, 1.0];
/// Bayer order: spreads fractions over the 4x4 grid evenly.
const ORDER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
/// How far (in steps) a steady fade must pass a light's threshold before
/// that light changes.
const HYSTERESIS: f32 = 0.03;
/// Rank of each pad from the centre of the grid outwards: a steady fade
/// lights the middle first and spreads to the corners, like a glow.
const RADIAL: [u8; 16] = [12, 4, 8, 14, 11, 0, 2, 6, 7, 3, 1, 10, 15, 9, 5, 13];
/// Buttons come after the pads in [`Dither`].
const DITHER_BUTTONS: usize = PADS;

/// Colour `c` at a hardware brightness step: 0 off, 1..=4 dim to bright.
fn pad_step(c: Rgb, step: usize) -> Rgb {
    let m = c.max_component();
    if m == 0 {
        return c;
    }
    let k = PAD_LEVELS[step.min(4)] / m as f32;
    let ch = |v: u8| (v as f32 * k).round().min(255.0) as u8;
    Rgb(ch(c.0), ch(c.1), ch(c.2))
}

/// The fractional pad step (0..4) that looks as bright as `v` (0..255).
fn pad_step_of(v: f32) -> f32 {
    let v = v.clamp(0.0, 255.0);
    let i = PAD_LEVELS.iter().rposition(|l| *l <= v).unwrap_or(0).min(3);
    i as f32 + (v - PAD_LEVELS[i]) / (PAD_LEVELS[i + 1] - PAD_LEVELS[i])
}

/// In-between brightness on LEDs that only have a few steps.
///
/// Steady (the default): the fraction is spread over the grid, from the
/// centre outwards, so a fade grows and shrinks like a glow, 16 pads per
/// step, and no LED ever switches back and forth.
///
/// Smooth (opt-in): each LED switches between its two nearest steps on
/// every frame the device takes (about 60 a second), on for the fraction of
/// frames that matches the brightness (first-order sigma-delta). Finer, but
/// 60 Hz is slow enough that the switching can show as flicker.
struct Dither {
    smooth: bool,
    /// The device took the last frame: move the pattern on.
    advance: bool,
    err: [f32; PADS + 64],
    on: [bool; PADS + 64],
    /// Last whole step shown (steady mode), for hysteresis.
    shown: [u8; PADS + 64],
}

impl Dither {
    fn new() -> Self {
        let mut err = [0.0; PADS + 64];
        for (i, e) in err.iter_mut().enumerate() {
            *e = Self::phase(i);
        }
        Self {
            smooth: false,
            advance: true,
            err,
            on: [false; PADS + 64],
            shown: [0; PADS + 64],
        }
    }

    fn phase(i: usize) -> f32 {
        (ORDER[i % 16] as f32 + 0.5) / 16.0 - 0.5
    }

    /// Whole step to show now for the fractional step `s` of LED `i`.
    fn step(&mut self, i: usize, s: f32) -> usize {
        let s = s.max(0.0);
        let lo = s.floor();
        let f = s - lo;
        let lo = lo as usize;
        if !self.smooth {
            let rank = if i < PADS { RADIAL[i] } else { ORDER[i % 16] };
            let threshold = (rank as f32 + 0.5) / 16.0;
            let want = lo + usize::from(f > threshold);
            let prev = self.shown[i] as usize;
            // a light only changes once the fade is clearly past its
            // threshold: no one-frame blinks where a fade turns around
            let edge = want.min(prev) as f32 + threshold;
            let out = if want.abs_diff(prev) == 1 && (s - edge).abs() < HYSTERESIS {
                prev
            } else {
                want
            };
            self.shown[i] = out as u8;
            return out;
        }
        // right next to a step: show it steadily (rare blips would flicker)
        if !(0.08..=0.92).contains(&f) {
            self.err[i] = Self::phase(i);
            self.on[i] = f > 0.5;
            return lo + usize::from(self.on[i]);
        }
        if self.advance {
            let v = f + self.err[i];
            self.on[i] = v >= 0.5;
            self.err[i] = v - if self.on[i] { 1.0 } else { 0.0 };
        }
        lo + usize::from(self.on[i])
    }

    /// Pad colour `c` at fractional step `s` (0 off .. 4 brightest).
    fn pad(&mut self, pad: usize, c: Rgb, s: f32) -> Rgb {
        pad_step(c, self.step(pad, s.min(4.0)))
    }

    /// Button level for a fractional step `s` (0 off .. 3 bright).
    fn button(&mut self, b: Button, s: f32) -> f32 {
        BUTTON_LEVELS[self.step(DITHER_BUTTONS + b.index(), s.min(3.0)).min(3)]
    }
}

fn idle_pad(theme: &Theme, pad: usize, t: f32, base: Rgb, dither: &mut Dither) -> Rgb {
    let (row, col) = ((pad / 4) as f32, (pad % 4) as f32);
    let base = if base.max_component() < 10 {
        theme.accent().scale(0.3)
    } else {
        base
    };
    match theme.idle_animation {
        IdleAnimation::None => base,
        // whole steps at both ends: no light sits on a threshold where the
        // breath turns, and the pads never go fully dark
        IdleAnimation::Breathe => dither.pad(pad, base, span(breath(t, 5.0), 1.0, 4.0)),
        IdleAnimation::Wave => {
            let x = 0.5 + 0.5 * (t * 1.1 - col * 0.9 - row * 0.4).sin();
            let c = theme.accent().mix(theme.accent2(), x);
            dither.pad(pad, c, span(x, 1.0, 3.0))
        }
        IdleAnimation::Rainbow => Rgb::from_hue(t * 20.0 + (row + col) * 30.0).scale(0.5),
        // twinkles are added as slow flashes in render()
        IdleAnimation::Sparkle => base.scale(0.35),
    }
}

fn note_name(n: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[n as usize % 12], n as i32 / 12 - 1)
}

fn draw_screen(
    c: &mut Canvas,
    e: &Engine,
    theme: &Theme,
    mode: Mode,
    session: &Session,
    settings: &Settings,
    boot_t: Option<f32>,
) {
    let w = c.width as i32;
    if let Some(bt) =
        boot_t.filter(|bt| *bt < BOOT_SECS && theme.boot_animation != BootAnimation::None)
    {
        // The display takes 80 ms per full frame, so the boot screen is
        // nearly static: wordmark at once, then a line growing in 4 steps
        // (lower half only). The motion happens on the pads.
        if theme.boot_text.eq_ignore_ascii_case("padisah") {
            let (cells, cols) = brand::wordmark();
            let x0 = (w - cols as i32 * 3) / 2;
            for (col, row) in cells {
                c.fill_rect(x0 + col as i32 * 3, 1 + row as i32 * 3, 3, 3, true);
            }
        } else {
            c.text_centered(1, &theme.boot_text.to_uppercase(), 2);
        }
        let step = (((bt - 0.5) / 1.4).clamp(0.0, 1.0) * 4.0).floor() / 4.0;
        c.fill_rect(17, 22, (94.0 * step) as i32, 2, true);
        return;
    }

    // header: inverted mode tag + context
    let tag = mode.label();
    let tw = Canvas::text_width(tag, 1) + 4;
    // inverted tag: filled box with the glyph pixels cleared
    c.fill_rect(0, 0, tw, 9, true);
    let mut tmp = Canvas::new(c.width, 9);
    tmp.text(2, 1, tag, 1);
    for y in 0..9 {
        for x in 0..tw as usize {
            if tmp.get(x, y) {
                c.set(x as i32, y as i32, false);
            }
        }
    }
    let ctx = match mode {
        Mode::Sampler => {
            let mut s = if settings.sampler.pad_mode != PadMode::Pads {
                let sm = &settings.sampler;
                format!(
                    "{} {} {}",
                    sm.instrument.label().to_uppercase(),
                    synth::KEYS[sm.root.rem_euclid(12) as usize],
                    sm.scale.short()
                )
            } else {
                format!(
                    "{} {:.0}BPM",
                    group_letter(session.current_group),
                    settings.sampler.bpm
                )
            };
            if settings.sampler.metronome {
                s.push_str(" *");
            }
            if let Some((true, pos)) = e.audio.as_ref().map(|a| a.loop_state()) {
                let bar = (pos * e.loop_bars as f32) as u32 + 1;
                s.push_str(&format!(" {}/{}", bar.min(e.loop_bars), e.loop_bars));
            }
            s
        }
        Mode::Midi => format!(
            "CH{} OCT{:+}{}",
            settings.midi.pad_channel,
            e.octave,
            if e.fixed_vel { " FV" } else { "" }
        ),
        Mode::Keys => "MACRO PAD".to_string(),
    };
    let cw = Canvas::text_width(&ctx, 1);
    c.text(w - cw, 1, &ctx, 1);

    if e.is_held(Button::Logo) {
        c.text(0, 12, "1 SAMPLER 2 MIDI", 1);
        c.text(0, 22, "3 KEYS", 1);
        return;
    }

    if mode == Mode::Sampler {
        if let Some(rec) = &e.recording {
            match rec.pad {
                Some(p) => {
                    let secs = rec.frames.len() as f32 / rec.rec.rate as f32;
                    c.text(0, 11, &format!("REC {secs:4.1}S"), 2);
                    c.text(
                        w - Canvas::text_width(&format!("P{}", p + 1), 1),
                        11,
                        &format!("P{}", p + 1),
                        1,
                    );
                }
                None => {
                    c.text(0, 11, "HIT A PAD", 2);
                }
            }
            let lvl = e.shared.lock().status.input_level;
            c.bar(0, 27, w, 5, lvl.sqrt());
            return;
        }
        if e.loop_view {
            let (run, pos) = e
                .audio
                .as_ref()
                .map(|a| a.loop_state())
                .unwrap_or((false, 0.0));
            let ch = e.loop_target;
            let state = if e.loop_rec {
                "REC"
            } else if !e.loop_has[ch] {
                "EMPTY"
            } else if e.loop_muted[ch] {
                "STOPPED"
            } else {
                "PLAYING"
            };
            c.text(0, 10, &format!("LOOP {} {state}", ch + 1), 1);
            let bars = e.loop_bars as i32;
            let head = pos * bars as f32;
            let label = if run {
                format!("BAR {}/{bars}", (head as i32 + 1).min(bars))
            } else {
                format!("{bars} BARS")
            };
            c.text(w - Canvas::text_width(&label, 1), 10, &label, 1);
            // one box per bar: played bars are full, the current one fills up
            let gap = if bars > 8 { 1 } else { 2 };
            let bw = (w + gap) / bars - gap;
            for b in 0..bars {
                let x = b * (bw + gap);
                c.rect(x, 20, bw, 12);
                if run {
                    let fill = (head - b as f32).clamp(0.0, 1.0);
                    c.fill_rect(x, 20, (bw as f32 * fill) as i32, 12, true);
                }
            }
            return;
        }
        if e.browsing && e.shared.lock().status.browse_kits {
            match e.kits.get(e.kit_idx) {
                Some(k) => {
                    let idx = format!("{}/{}", e.kit_idx + 1, e.kits.len());
                    c.text(
                        0,
                        11,
                        &k.manifest
                            .name
                            .to_uppercase()
                            .chars()
                            .take(21)
                            .collect::<String>(),
                        1,
                    );
                    let by = if k.manifest.author.is_empty() {
                        "KIT".to_string()
                    } else {
                        k.manifest.author.to_uppercase()
                    };
                    c.text(0, 20, &by.chars().take(13).collect::<String>(), 1);
                    c.text(w - Canvas::text_width(&idx, 1), 20, &idx, 1);
                }
                None => {
                    c.text(0, 12, "NO KITS INSTALLED", 1);
                }
            }
            return;
        }
        if e.browsing {
            let sh = e.shared.lock();
            let n = sh.library.len();
            if let Some(entry) = sh.library.get(e.browse_idx) {
                let idx = format!("{}/{}", e.browse_idx + 1, n);
                c.text(0, 11, &entry.name.chars().take(21).collect::<String>(), 1);
                let folder = if entry.folder.is_empty() {
                    "LIBRARY".to_string()
                } else {
                    entry.folder.clone()
                };
                c.text(0, 20, &folder.chars().take(13).collect::<String>(), 1);
                c.text(w - Canvas::text_width(&idx, 1), 20, &idx, 1);
            } else {
                c.text(0, 12, "LIBRARY EMPTY", 1);
            }
            return;
        }
    }

    let big: String = e.message.0.chars().take(10).collect();
    c.text(0, 10, &big, 2);
    let small: String = e.message.1.chars().take(21).collect();
    c.text(0, 25, &small, 1);
}

#[cfg(test)]
mod tests {
    #[test]
    fn dither_averages_to_the_fraction() {
        let mut d = super::Dither::new();
        d.smooth = true;
        for pad in [0, 5, 15] {
            for s in [1.25f32, 2.5, 3.7] {
                let n = 400;
                let sum: usize = (0..n).map(|_| d.step(pad, s)).sum();
                let avg = sum as f32 / n as f32;
                assert!((avg - s).abs() < 0.02, "pad {pad} step {s}: {avg}");
                // only ever the two nearest steps
                let v = d.step(pad, s);
                assert!(v == s.floor() as usize || v == s.ceil() as usize);
            }
        }
        // the frame did not reach the device: the pattern holds still
        d.advance = false;
        let a = d.step(3, 2.5);
        assert!((0..10).all(|_| d.step(3, 2.5) == a));
    }

    #[test]
    fn steady_fade_grows_from_the_centre_without_flicker() {
        let mut d = super::Dither::new();
        let mut last = [0usize; 16];
        for k in 0..=400 {
            let s = 4.0 * k as f32 / 400.0;
            for (pad, l) in last.iter_mut().enumerate() {
                let v = d.step(pad, s);
                assert!(v >= *l, "pad {pad} went darker on the way up");
                *l = v;
            }
            // a quarter of the way into step 1, only the four centre pads are on
            if k == 27 {
                let on: Vec<usize> = (0..16).filter(|p| last[*p] == 1).collect();
                assert_eq!(on, vec![5, 6, 9, 10]);
            }
        }
    }

    #[test]
    fn steady_fade_does_not_blink_where_it_turns() {
        // pad 13 switches at 0.59: a breath that turns at 0.6 must not
        // light it for a moment
        let mut d = super::Dither::new();
        let ramp = (0..=20).map(|k| 0.5 + k as f32 * 0.005);
        let seen: Vec<usize> = ramp.clone().chain(ramp.rev()).map(|s| d.step(13, s)).collect();
        assert!(seen.iter().all(|v| *v == 0), "{seen:?}");
    }

    #[test]
    fn breathing_never_blinks() {
        // three breaths at the render rate (125 frames a second): a light
        // never goes back to the step it just left within a sixth of a second
        for (period, lo, hi) in [(5.0, 1.0, 4.0), (1.4, 1.0, 4.0), (2.2, 1.0, 2.0), (1.6, 1.0, 3.0)] {
            let mut d = super::Dither::new();
            let frames = (period * 3.0 * 125.0) as usize;
            for pad in 0..16 {
                let seq: Vec<usize> = (0..frames)
                    .map(|f| d.step(pad, super::span(super::breath(f as f32 / 125.0, period), lo, hi)))
                    .collect();
                let changes: Vec<usize> = (1..frames).filter(|f| seq[*f] != seq[*f - 1]).collect();
                for w in changes.windows(2) {
                    let back = seq[w[1]] == seq[w[0] - 1];
                    assert!(!back || w[1] - w[0] >= 20, "period {period} pad {pad}: blink at frames {w:?}");
                }
            }
        }
    }

    #[test]
    fn pad_step_of_matches_the_levels() {
        assert_eq!(super::pad_step_of(0.0), 0.0);
        assert_eq!(super::pad_step_of(105.0), 2.0);
        assert_eq!(super::pad_step_of(255.0), 4.0);
        assert!((super::pad_step_of(140.0) - 2.5).abs() < 1e-4);
    }

    use super::*;

    // Pressure recorded on a Mikro MK3: (ms since the press, 0..4095).
    const SLOW_PRESS: &[(u32, u16)] = &[
        (0, 228),
        (19, 304),
        (40, 368),
        (60, 458),
        (81, 553),
        (101, 629),
        (121, 806),
        (141, 1010),
        (161, 1221),
        (182, 1398),
        (202, 1548),
        (222, 1629),
        (242, 1728),
        (262, 1892),
        (283, 1988),
        (303, 2032),
        (323, 2092),
        (343, 2168),
        (363, 2248),
        (384, 2264),
        (404, 2260),
        (424, 2284),
        (444, 2320),
        (464, 2352),
        (485, 2380),
        (505, 2418),
        (526, 2448),
        (546, 2473),
        (566, 2493),
        (586, 2513),
        (606, 2543),
        (627, 2573),
        (647, 2578),
        (669, 2583),
        (690, 2588),
        (712, 2593),
        (732, 2583),
        (752, 2573),
        (773, 2563),
        (793, 2558),
        (813, 2553),
        (833, 2543),
        (853, 2538),
        (878, 2543),
        (898, 2553),
        (919, 2558),
        (940, 2553),
        (962, 2548),
        (982, 2558),
        (1002, 2543),
        (1022, 2518),
        (1042, 2508),
        (1063, 2493),
        (1083, 2483),
        (1103, 2473),
        (1125, 2468),
        (1145, 2453),
        (1167, 2448),
        (1187, 2428),
        (1207, 2418),
        (1227, 2393),
        (1247, 2380),
        (1267, 2364),
        (1287, 2336),
        (1307, 2304),
        (1327, 2288),
        (1347, 2256),
        (1367, 2208),
        (1387, 2132),
        (1407, 2068),
        (1427, 1952),
        (1447, 1844),
        (1467, 1746),
        (1487, 1596),
        (1507, 1416),
        (1527, 1242),
        (1547, 1096),
        (1568, 894),
        (1588, 675),
        (1608, 592),
        (1628, 430),
        (1648, 323),
        (1668, 192),
        (1688, 7),
    ];
    const NORMAL_HOLD: &[(u32, u16)] = &[
        (0, 293),
        (20, 471),
        (40, 556),
        (61, 577),
        (81, 586),
        (102, 588),
        (122, 583),
        (142, 850),
        (162, 1500),
        (183, 1776),
        (203, 2060),
        (223, 2332),
        (243, 2453),
        (263, 2518),
        (283, 2543),
        (304, 2628),
        (324, 2723),
        (344, 2813),
        (364, 2853),
        (384, 2868),
        (404, 2863),
        (424, 2868),
        (444, 2952),
        (465, 2960),
        (485, 2976),
        (505, 3000),
        (525, 3024),
        (545, 3056),
        (565, 3032),
        (585, 3048),
        (605, 3096),
        (625, 3168),
        (645, 3200),
        (665, 3184),
        (685, 3176),
        (705, 3152),
        (725, 3144),
        (746, 3152),
        (767, 3144),
        (787, 3168),
        (807, 3192),
        (829, 3184),
        (849, 3176),
        (879, 3184),
        (899, 3200),
        (920, 3208),
        (940, 3200),
        (960, 3192),
        (980, 3208),
        (1002, 3216),
        (1023, 3208),
        (1046, 3200),
        (1066, 3208),
        (1086, 3232),
        (1106, 3240),
        (1127, 3232),
        (1147, 3216),
        (1167, 3224),
        (1187, 3232),
        (1209, 3224),
        (1248, 3232),
        (1282, 3240),
        (1309, 3248),
        (1330, 3240),
        (1350, 3192),
        (1370, 3248),
        (1390, 3224),
        (1439, 3232),
        (1472, 3240),
        (1500, 3248),
        (1521, 3256),
        (1569, 3248),
        (1589, 3264),
        (1610, 3280),
        (1645, 3272),
        (1665, 3264),
        (1685, 3272),
        (1706, 3280),
        (1726, 3272),
        (1746, 3256),
        (1766, 3240),
        (1786, 3248),
        (1809, 3256),
        (1830, 3232),
        (1852, 3224),
        (1873, 3232),
        (1928, 3224),
        (1948, 3232),
        (1970, 3224),
        (1990, 3240),
        (2010, 3248),
        (2032, 3240),
        (2057, 3248),
        (2078, 3360),
        (2099, 3256),
        (2119, 3248),
        (2139, 3256),
        (2161, 3248),
        (2183, 3256),
        (2204, 3248),
        (2225, 3256),
        (2246, 3248),
        (2266, 3240),
        (2286, 3216),
        (2306, 3224),
        (2326, 3232),
        (2347, 3240),
        (2384, 3248),
        (2404, 3240),
        (2427, 3224),
        (2447, 3240),
        (2468, 3248),
        (2510, 3240),
        (2534, 3208),
        (2554, 3216),
        (2585, 3224),
        (2605, 3232),
        (2625, 3216),
        (2645, 3208),
        (2666, 3216),
        (2687, 3208),
        (2712, 3224),
        (2732, 3208),
        (2752, 3216),
        (2772, 3224),
        (2792, 3240),
        (2813, 3232),
        (2834, 3224),
        (2854, 3216),
        (2874, 3224),
        (2895, 3232),
        (2915, 3248),
        (2935, 3240),
        (2972, 3232),
        (2996, 3224),
        (3016, 3240),
        (3038, 3216),
        (3057, 3208),
        (3078, 3224),
        (3105, 3216),
        (3126, 3224),
        (3147, 3232),
        (3167, 3240),
        (3189, 3232),
        (3210, 3240),
        (3230, 3232),
        (3250, 3224),
        (3270, 3216),
        (3290, 3224),
        (3311, 3216),
        (3331, 3224),
        (3353, 3216),
        (3373, 3224),
        (3394, 3216),
        (3416, 3088),
        (3436, 3216),
        (3457, 3224),
        (3477, 3216),
        (3497, 3208),
        (3517, 3200),
        (3537, 3208),
        (3566, 3200),
        (3589, 3208),
        (3614, 3216),
        (3634, 3208),
        (3678, 3216),
        (3698, 3208),
        (3723, 3200),
        (3744, 3208),
        (3781, 3200),
        (3804, 3208),
        (3824, 3200),
        (3845, 3208),
        (3866, 3184),
        (3886, 3192),
        (3906, 3184),
        (3928, 3192),
        (3948, 3184),
        (3968, 3192),
        (3992, 3184),
        (4012, 3192),
        (4037, 3200),
        (4081, 3192),
        (4105, 3200),
        (4126, 3192),
        (4146, 3208),
        (4166, 3192),
        (4187, 3200),
        (4207, 3192),
        (4227, 3200),
        (4247, 3208),
        (4270, 3216),
        (4291, 3208),
        (4311, 3200),
        (4331, 3208),
        (4362, 3216),
        (4382, 3208),
        (4404, 3360),
        (4424, 3216),
        (4445, 3208),
        (4465, 3216),
        (4496, 3224),
        (4516, 3216),
        (4536, 3208),
        (4557, 3200),
        (4578, 3152),
        (4598, 3184),
        (4631, 3176),
        (4657, 3168),
        (4679, 3176),
        (4699, 3168),
        (4720, 3160),
        (4741, 3144),
        (4760, 3120),
        (4781, 3080),
        (4802, 3024),
        (4822, 2952),
        (4842, 2723),
        (4862, 2288),
        (4883, 1120),
        (4903, 97),
    ];
    const SIDEWAYS: &[(u32, u16)] = &[
        (0, 1536),
        (20, 1767),
        (40, 1816),
        (61, 1952),
        (81, 1948),
        (101, 2092),
        (122, 2196),
        (142, 2256),
        (162, 2260),
        (182, 2212),
        (202, 2224),
        (223, 2488),
        (243, 2663),
        (263, 2463),
        (283, 2024),
        (304, 2080),
        (324, 2528),
        (344, 2196),
        (364, 2192),
        (384, 2284),
        (405, 2372),
        (425, 2388),
        (445, 2443),
        (465, 2538),
        (485, 2623),
        (505, 2533),
        (525, 2320),
        (546, 2618),
        (566, 2398),
        (586, 2204),
        (606, 2493),
        (626, 2513),
        (647, 2483),
        (667, 2356),
        (687, 2376),
        (707, 2324),
        (727, 2164),
        (747, 2008),
        (767, 2356),
        (788, 2603),
        (808, 2284),
        (828, 2458),
        (849, 2578),
        (869, 2593),
        (889, 2513),
        (909, 2308),
        (929, 2152),
        (950, 2340),
        (970, 2000),
        (990, 2224),
        (1010, 2608),
        (1031, 2184),
        (1051, 2408),
        (1071, 2498),
        (1091, 2513),
        (1112, 2418),
        (1132, 2312),
        (1152, 2256),
        (1172, 2208),
        (1192, 2032),
        (1213, 2236),
        (1233, 2568),
        (1253, 2272),
        (1274, 2543),
        (1294, 2503),
        (1314, 2488),
        (1336, 2478),
        (1356, 2388),
        (1376, 2453),
        (1396, 2296),
        (1417, 2096),
        (1437, 2663),
        (1457, 2633),
        (1477, 2316),
        (1498, 2498),
        (1518, 2448),
        (1538, 2463),
        (1559, 2408),
        (1579, 2364),
        (1599, 2268),
        (1619, 2292),
        (1640, 2316),
        (1660, 2633),
        (1680, 2583),
        (1700, 2232),
        (1720, 2403),
        (1741, 2418),
        (1761, 2360),
        (1781, 2288),
        (1801, 2228),
        (1821, 2116),
        (1842, 2204),
        (1862, 2168),
        (1882, 2603),
        (1902, 2533),
        (1923, 2356),
        (1943, 2548),
        (1963, 2533),
        (1983, 2503),
        (2003, 2372),
        (2024, 2268),
        (2044, 2324),
        (2064, 2228),
        (2084, 2104),
        (2104, 2380),
        (2124, 2613),
        (2144, 2300),
        (2164, 2488),
        (2184, 2523),
        (2204, 2468),
        (2224, 2376),
        (2244, 2304),
        (2264, 2340),
        (2284, 2458),
        (2304, 2693),
        (2324, 2793),
        (2344, 2763),
        (2364, 2758),
        (2384, 2438),
        (2404, 2568),
        (2424, 2328),
        (2444, 1461),
        (2464, 0),
    ];
    const ROCKING: &[(u32, u16)] = &[
        (0, 2428),
        (20, 2992),
        (40, 3348),
        (60, 3602),
        (80, 3814),
        (101, 3976),
        (121, 4095),
        (184, 4088),
        (204, 3686),
        (224, 3456),
        (245, 3248),
        (265, 3240),
        (285, 3396),
        (305, 3564),
        (326, 3588),
        (346, 3714),
        (366, 4095),
        (386, 3958),
        (407, 3248),
        (427, 3040),
        (447, 2803),
        (468, 2603),
        (488, 2858),
        (508, 2904),
        (528, 3384),
        (548, 3588),
        (568, 3686),
        (589, 3136),
        (609, 3144),
        (629, 3240),
        (649, 3088),
        (669, 3144),
        (689, 2976),
        (710, 3256),
        (730, 3588),
        (750, 3742),
        (770, 3324),
        (790, 3208),
        (813, 3200),
        (833, 3144),
        (853, 3128),
        (873, 2968),
        (894, 3420),
        (914, 3444),
        (934, 3564),
        (954, 3384),
        (975, 3160),
        (995, 3120),
        (1015, 3072),
        (1035, 3048),
        (1056, 2952),
        (1076, 2992),
        (1097, 3256),
        (1117, 3348),
        (1137, 3480),
        (1158, 3272),
        (1178, 3152),
        (1200, 3144),
        (1220, 3112),
        (1240, 2952),
        (1261, 2896),
        (1281, 3264),
        (1302, 3272),
        (1323, 3456),
        (1343, 3360),
        (1363, 3264),
        (1383, 3272),
        (1404, 3248),
        (1424, 3240),
        (1444, 3104),
        (1464, 2992),
        (1484, 3168),
        (1505, 3192),
        (1525, 3564),
        (1545, 3552),
        (1565, 3456),
        (1585, 3420),
        (1605, 3348),
        (1625, 3360),
        (1646, 3128),
        (1666, 2960),
        (1686, 2976),
        (1706, 3064),
        (1726, 3516),
        (1747, 3504),
        (1768, 3516),
        (1788, 3324),
        (1808, 3312),
        (1828, 3216),
        (1849, 3072),
        (1868, 2936),
        (1889, 2833),
        (1908, 2868),
        (1928, 3240),
        (1949, 3540),
        (1969, 3408),
        (1989, 3588),
        (2009, 3280),
        (2029, 3384),
        (2049, 3208),
        (2069, 3048),
        (2089, 2952),
        (2109, 2912),
        (2129, 3040),
        (2149, 3420),
        (2169, 3528),
        (2190, 3672),
        (2210, 3616),
        (2230, 3540),
        (2251, 3492),
        (2271, 3324),
        (2291, 3160),
        (2311, 3096),
        (2332, 3120),
        (2352, 3456),
        (2372, 3784),
        (2392, 3602),
        (2413, 3658),
        (2433, 3576),
        (2453, 3516),
        (2474, 3384),
        (2494, 3240),
        (2514, 3168),
        (2534, 3288),
        (2554, 3576),
        (2575, 3846),
        (2595, 3672),
        (2615, 3910),
        (2635, 3672),
        (2656, 3136),
        (2676, 2518),
        (2696, 1515),
        (2716, 320),
    ];

    fn rms(data: &[(u32, u16)]) -> f32 {
        let t0 = Instant::now();
        let mut v = FingerVibrato::new(t0);
        let out: Vec<f32> = data
            .iter()
            .map(|(ms, p)| {
                v.step(
                    t0 + Duration::from_millis(*ms as u64 + 1),
                    *p as f32 / 4095.0,
                )
            })
            .collect();
        (out.iter().map(|x| x * x).sum::<f32>() / out.len() as f32).sqrt()
    }

    #[test]
    fn finger_vibrato_on_real_pressure() {
        assert!(rms(SLOW_PRESS) < 0.02, "slow press {}", rms(SLOW_PRESS));
        assert!(rms(NORMAL_HOLD) < 0.02, "normal hold {}", rms(NORMAL_HOLD));
        assert!(rms(SIDEWAYS) > 0.07, "sideways {}", rms(SIDEWAYS));
        assert!(rms(ROCKING) > 0.1, "rocking {}", rms(ROCKING));
    }

    #[test]
    fn boot_animation_hands_over_to_normal_view() {
        let theme = Theme::default();
        assert!(boot_pads(&theme, 0.0).iter().all(|p| p.is_some()));
        // the finished cube: top face accent, corners off
        let cube = boot_pads(&theme, 1.95);
        assert_eq!(cube[13], Some(theme.accent()));
        assert_eq!(cube[0], Some(Rgb::BLACK));
        // fully handed over before the boot ends
        assert!(
            boot_pads(&theme, BOOT_SECS - 0.01)
                .iter()
                .all(|p| p.is_none())
        );
        assert!(boot_button(0, 1.0) == Some(0.0) && boot_button(0, BOOT_SECS).is_none());
    }
}
