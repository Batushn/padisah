//! Persistent settings (`settings.toml`) and the sampler session
//! (`session.toml`), both stored in the platform config directory.

use crate::theme::HitEffect;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const PADS: usize = 16;
pub const GROUPS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Sampler,
    Midi,
    Keys,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Sampler, Mode::Midi, Mode::Keys];
    pub fn label(self) -> &'static str {
        match self {
            Mode::Sampler => "SAMPLER",
            Mode::Midi => "MIDI",
            Mode::Keys => "KEYS",
        }
    }
}

/// What the touch strip does in Sampler mode, picked with the Pitch, Mod,
/// Perform and Notes buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TouchMode {
    /// Pitch bend, springs back to the centre.
    Pitch,
    /// Sidechain pump depth, stays where you leave it.
    Mod,
    /// Performance effect; stays on until Perform is pressed again.
    #[default]
    Perform,
    /// The strip slides held instrument notes, or plays on its own.
    Notes,
}

impl TouchMode {
    pub const ALL: [TouchMode; 4] = [
        TouchMode::Pitch,
        TouchMode::Mod,
        TouchMode::Perform,
        TouchMode::Notes,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TouchMode::Pitch => "PITCH",
            TouchMode::Mod => "MOD",
            TouchMode::Perform => "PERFORM",
            TouchMode::Notes => "NOTES",
        }
    }
}

/// What the pads play in Sampler mode, picked with the Pad Mode, Keyboard
/// and Chords buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PadMode {
    /// Samples (the drum pads).
    #[default]
    Pads,
    /// The selected instrument, chromatic.
    Keyboard,
    /// Diatonic chords of the selected instrument.
    Chords,
}

impl PadMode {
    pub fn label(self) -> &'static str {
        match self {
            PadMode::Pads => "PAD MODE",
            PadMode::Keyboard => "KEYBOARD",
            PadMode::Chords => "CHORDS",
        }
    }
}

/// Step mode grids, in beats.
pub const STEP_DIVS: [(f32, &str); 4] =
    [(1.0, "1/4"), (0.5, "1/8"), (0.25, "1/16"), (0.125, "1/32")];

pub fn step_label(div: f32) -> &'static str {
    STEP_DIVS
        .iter()
        .find(|(d, _)| (*d - div).abs() < 1e-3)
        .map(|(_, l)| *l)
        .unwrap_or("?")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EncoderMode {
    Relative,
    Absolute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StripMode {
    Cc,
    Pitchbend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Aftertouch {
    Off,
    Poly,
    Channel,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioSettings {
    /// Output device name (`None` = system default).
    pub output_device: Option<String>,
    /// Input device used for sampling (`None` = system default).
    pub input_device: Option<String>,
    pub master: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            output_device: None,
            input_device: None,
            master: 0.8,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SamplerSettings {
    pub bpm: f32,
    pub velocity_curve: f32,
    pub metronome: bool,
    /// Normalise freshly recorded samples to -1 dBFS.
    pub normalize_recordings: bool,
    /// Trim silence from the start/end of recordings.
    pub trim_recordings: bool,
    pub touch: TouchMode,
    pub fx: crate::fx::Fx,
    pub instrument: crate::synth::Instrument,
    /// MIDI note of pad 1 in Notes mode.
    pub notes_base: i32,
    /// Pitch bend range in semitones.
    pub bend_range: f32,
    pub pad_mode: PadMode,
    /// Step mode: pad hits snap to the tempo grid.
    pub step: bool,
    /// Step grid in beats (1 = 1/4, 0.5 = 1/8, 0.25 = 1/16, 0.125 = 1/32).
    pub step_div: f32,
    /// Scale of the Keyboard and Chords pad modes.
    pub scale: crate::synth::Scale,
    /// Key (root note) 0 = C .. 11 = B.
    pub root: i32,
    /// Build-up roll lengths snap to musical divisions (Shift + Mod).
    pub roll_snap: bool,
    /// Vibrato read from the finger on a held pad (0 = off, 1 = normal).
    pub finger_vibrato: f32,
}

impl Default for SamplerSettings {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            velocity_curve: 0.8,
            metronome: false,
            normalize_recordings: true,
            trim_recordings: true,
            touch: TouchMode::Perform,
            fx: crate::fx::Fx::Filter,
            instrument: crate::synth::Instrument::Piano,
            notes_base: 48,
            bend_range: 2.0,
            pad_mode: PadMode::Pads,
            step: false,
            step_div: 0.5,
            scale: crate::synth::Scale::Major,
            root: 0,
            roll_snap: true,
            finger_vibrato: 1.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MidiSettings {
    /// Name of the virtual port created on Linux/macOS.
    pub port_name: String,
    /// Connect to this existing output port instead of creating a virtual
    /// one (required on Windows, e.g. a loopMIDI port).
    pub output_port: Option<String>,
    /// Existing input port to receive LED feedback from (Windows).
    pub input_port: Option<String>,
    pub pad_channel: u8,
    pub control_channel: u8,
    pub base_note: u8,
    pub button_cc_base: u8,
    pub encoder_cc: u8,
    pub encoder_mode: EncoderMode,
    pub strip: StripMode,
    pub strip_cc: u8,
    pub aftertouch: Aftertouch,
    pub velocity_curve: f32,
    /// Per-pad lights in MIDI mode.
    pub looks: Vec<PadLook>,
}

impl Default for MidiSettings {
    fn default() -> Self {
        Self {
            port_name: "Padisah".into(),
            output_port: None,
            input_port: None,
            pad_channel: 1,
            control_channel: 16,
            base_note: 36,
            button_cc_base: 20,
            encoder_cc: 70,
            encoder_mode: EncoderMode::Relative,
            strip: StripMode::Cc,
            strip_cc: 1,
            aftertouch: Aftertouch::Poly,
            velocity_curve: 1.0,
            looks: vec![PadLook::default(); PADS],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KeysSettings {
    /// Key combo per pad (pad 1 = bottom-left), e.g. "a", "ctrl+c", "space".
    pub pads: Vec<String>,
    /// Button name -> key combo.
    pub buttons: BTreeMap<String, String>,
    pub encoder_left: String,
    pub encoder_right: String,
    /// Per-pad lights in Keys mode.
    pub looks: Vec<PadLook>,
}

impl Default for KeysSettings {
    fn default() -> Self {
        let pads = [
            "z", "x", "c", "v", "a", "s", "d", "f", "q", "w", "e", "r", "1", "2", "3", "4",
        ];
        let mut buttons = BTreeMap::new();
        for (b, k) in [
            ("Play", "space"),
            ("Stop", "esc"),
            ("Rec", "r"),
            ("Left", "left"),
            ("Right", "right"),
            ("Erase", "backspace"),
            ("Duplicate", "ctrl+d"),
            ("Select", "enter"),
            ("Mute", "mute"),
        ] {
            buttons.insert(b.to_string(), k.to_string());
        }
        Self {
            pads: pads.iter().map(|s| s.to_string()).collect(),
            buttons,
            encoder_left: "volumedown".into(),
            encoder_right: "volumeup".into(),
            looks: vec![PadLook::default(); PADS],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub theme: String,
    /// Sample library folders. Recordings are saved to the first one.
    pub library_dirs: Vec<PathBuf>,
    pub audio: AudioSettings,
    pub sampler: SamplerSettings,
    pub midi: MidiSettings,
    pub keys: KeysSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Sampler,
            theme: "Padisah".into(),
            library_dirs: vec![default_library_dir()],
            audio: AudioSettings::default(),
            sampler: SamplerSettings::default(),
            midi: MidiSettings::default(),
            keys: KeysSettings::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PadSlot {
    pub sample: Option<PathBuf>,
    /// Linear gain multiplier.
    pub gain: f32,
    /// Semitones.
    pub tune: f32,
    /// How `tune` changes the pitch: false plays the sample faster or
    /// slower (Resample), true shifts the pitch and keeps the length
    /// (Stretch).
    pub stretch: bool,
    /// -1 (left) .. 1 (right)
    pub pan: f32,
    /// Pads in the same choke group (1..=8) cut each other off, 0 = none.
    pub choke: u8,
    /// Mixer track override; `None` follows the group's route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<u8>,
    /// Stop playing when the pad is released.
    pub gate: bool,
    pub muted: bool,
    /// Colour at rest, `#rrggbb` (default: the group colour).
    pub color: Option<String>,
    /// Colour when hit, `#rrggbb` (default: from the theme).
    pub hit_color: Option<String>,
    /// Hit effect (default: from the theme).
    pub effect: Option<HitEffect>,
}

/// Per-pad light settings for MIDI and Keys mode.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PadLook {
    pub color: Option<String>,
    pub hit_color: Option<String>,
    pub effect: Option<HitEffect>,
}

impl PadSlot {
    /// Cents of the stretched copy this pad plays, if it plays one.
    pub fn stretch_cents(&self) -> Option<i32> {
        let c = (self.tune * 100.0).round() as i32;
        (self.stretch && self.sample.is_some() && c != 0).then_some(c)
    }
}

impl Default for PadSlot {
    fn default() -> Self {
        Self {
            sample: None,
            gain: 1.0,
            tune: 0.0,
            stretch: false,
            pan: 0.0,
            choke: 0,
            track: None,
            gate: false,
            muted: false,
            color: None,
            hit_color: None,
            effect: None,
        }
    }
}

impl PadSlot {
    pub fn display_name(&self) -> String {
        self.sample
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub pads: Vec<PadSlot>,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            name: String::new(),
            pads: vec![PadSlot::default(); PADS],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Session {
    pub groups: Vec<Group>,
    pub current_group: usize,
    /// The looper's channels.
    pub song: crate::song::Song,
    pub mixer: crate::mixer::MixerState,
}

impl Default for Session {
    fn default() -> Self {
        let groups = (0..GROUPS)
            .map(|i| Group {
                name: group_letter(i).to_string(),
                ..Group::default()
            })
            .collect();
        Self {
            groups,
            current_group: 0,
            song: Default::default(),
            mixer: Default::default(),
        }
    }
}

impl Session {
    /// Make sure the shape is valid after loading a hand-edited file.
    pub fn normalize(&mut self) {
        self.groups.resize_with(GROUPS, Group::default);
        for (i, g) in self.groups.iter_mut().enumerate() {
            g.pads.resize_with(PADS, PadSlot::default);
            if g.name.is_empty() {
                g.name = group_letter(i).to_string();
            }
        }
        self.current_group = self.current_group.min(GROUPS - 1);
        self.song.normalize();
        self.mixer.normalize();
    }

    /// Mixer track of a pad.
    pub fn track_of(&self, group: usize, pad: usize) -> u8 {
        self.mixer.route(group, &self.groups[group].pads[pad])
    }

    pub fn pad(&self, pad: usize) -> &PadSlot {
        &self.groups[self.current_group].pads[pad]
    }

    pub fn pad_mut(&mut self, pad: usize) -> &mut PadSlot {
        &mut self.groups[self.current_group].pads[pad]
    }
}

pub fn group_letter(i: usize) -> char {
    (b'A' + i as u8) as char
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("padisah")
}

pub fn default_library_dir() -> PathBuf {
    dirs::audio_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Music")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Padisah")
}

fn load_toml<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    match std::fs::read_to_string(path) {
        Ok(s) => toml::from_str(&s).unwrap_or_else(|e| {
            log::error!("{}: {e}; using defaults", path.display());
            T::default()
        }),
        Err(_) => T::default(),
    }
}

fn save_toml<T: Serialize>(path: &Path, value: &T) {
    let result = (|| -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(value)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    })();
    if let Err(e) = result {
        log::error!("could not save {}: {e}", path.display());
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = load_toml(&config_dir().join("settings.toml"));
        s.keys.pads.resize(PADS, String::new());
        s.keys.looks.resize(PADS, PadLook::default());
        s.midi.looks.resize(PADS, PadLook::default());
        if s.library_dirs.is_empty() {
            s.library_dirs.push(default_library_dir());
        }
        s
    }

    pub fn save(&self) {
        save_toml(&config_dir().join("settings.toml"), self);
    }

    pub fn primary_library(&self) -> PathBuf {
        self.library_dirs
            .first()
            .cloned()
            .unwrap_or_else(default_library_dir)
    }
}

impl Session {
    pub fn load() -> Self {
        let mut s: Session = load_toml(&config_dir().join("session.toml"));
        s.normalize();
        s
    }

    pub fn save(&self) {
        save_toml(&config_dir().join("session.toml"), self);
    }
}

/// Save one group as a reusable kit file.
pub fn save_kit(group: &Group, path: &Path) {
    save_toml(path, group);
}

pub fn load_kit(path: &Path) -> anyhow::Result<Group> {
    let mut g: Group = toml::from_str(&std::fs::read_to_string(path)?)?;
    g.pads.resize_with(PADS, PadSlot::default);
    Ok(g)
}
