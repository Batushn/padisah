//! `padisah-hw` — open-source, cross-platform drivers for Native Instruments
//! Maschine controllers.
//!
//! Every device implements the [`Controller`] trait, so the application never
//! needs to know which exact hardware is connected. Adding support for a new
//! device means writing one module in [`devices`] and registering it in
//! [`KNOWN_DEVICES`].
//!
//! Not affiliated with Native Instruments. "Maschine" is a trademark of
//! Native Instruments GmbH.

pub mod canvas;
pub mod devices;
pub mod usbreset;

pub use canvas::Canvas;

use anyhow::Result;

/// Native Instruments USB vendor id.
pub const NI_VENDOR_ID: u16 = 0x17CC;

/// An RGB colour. Drivers quantize it to whatever the hardware can show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);
    pub const WHITE: Rgb = Rgb(255, 255, 255);

    /// Multiply brightness by `k` (0..1).
    pub fn scale(self, k: f32) -> Rgb {
        let k = k.clamp(0.0, 1.0);
        Rgb(
            (self.0 as f32 * k).round() as u8,
            (self.1 as f32 * k).round() as u8,
            (self.2 as f32 * k).round() as u8,
        )
    }

    /// Linear blend towards `other` by `t` (0 = self, 1 = other).
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb(l(self.0, other.0), l(self.1, other.1), l(self.2, other.2))
    }

    pub fn max_component(self) -> u8 {
        self.0.max(self.1).max(self.2)
    }

    /// Colour from hue (0..360), full saturation and value.
    pub fn from_hue(h: f32) -> Rgb {
        let h = h.rem_euclid(360.0) / 60.0;
        let x = 1.0 - (h % 2.0 - 1.0).abs();
        let (r, g, b) = match h as u32 {
            0 => (1.0, x, 0.0),
            1 => (x, 1.0, 0.0),
            2 => (0.0, 1.0, x),
            3 => (0.0, x, 1.0),
            4 => (x, 0.0, 1.0),
            _ => (1.0, 0.0, x),
        };
        Rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
    }

    /// Parse `#rrggbb` / `rrggbb`.
    pub fn from_hex(s: &str) -> Option<Rgb> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// Every physical button found on any supported Maschine controller.
/// Devices report the subset they actually have in [`DeviceInfo::buttons`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Button {
    Logo,
    Favorites,
    Browse,
    Volume,
    Swing,
    Tempo,
    Plugin,
    Sampling,
    Left,
    Right,
    Pitch,
    Mod,
    Perform,
    Notes,
    Group,
    Auto,
    Lock,
    NoteRepeat,
    Restart,
    Erase,
    Tap,
    Follow,
    Play,
    Rec,
    Stop,
    Shift,
    FixedVel,
    PadMode,
    Keyboard,
    Chords,
    Step,
    Scene,
    Pattern,
    Events,
    Variation,
    Duplicate,
    Select,
    Solo,
    Mute,
    EncoderPress,
    EncoderTouch,
}

impl Button {
    pub const ALL: [Button; 41] = [
        Button::Logo,
        Button::Favorites,
        Button::Browse,
        Button::Volume,
        Button::Swing,
        Button::Tempo,
        Button::Plugin,
        Button::Sampling,
        Button::Left,
        Button::Right,
        Button::Pitch,
        Button::Mod,
        Button::Perform,
        Button::Notes,
        Button::Group,
        Button::Auto,
        Button::Lock,
        Button::NoteRepeat,
        Button::Restart,
        Button::Erase,
        Button::Tap,
        Button::Follow,
        Button::Play,
        Button::Rec,
        Button::Stop,
        Button::Shift,
        Button::FixedVel,
        Button::PadMode,
        Button::Keyboard,
        Button::Chords,
        Button::Step,
        Button::Scene,
        Button::Pattern,
        Button::Events,
        Button::Variation,
        Button::Duplicate,
        Button::Select,
        Button::Solo,
        Button::Mute,
        Button::EncoderPress,
        Button::EncoderTouch,
    ];

    /// Stable index, used for MIDI CC numbering and config files.
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Button::Logo => "Logo",
            Button::Favorites => "Favorites",
            Button::Browse => "Browse",
            Button::Volume => "Volume",
            Button::Swing => "Swing",
            Button::Tempo => "Tempo",
            Button::Plugin => "Plugin",
            Button::Sampling => "Sampling",
            Button::Left => "Left",
            Button::Right => "Right",
            Button::Pitch => "Pitch",
            Button::Mod => "Mod",
            Button::Perform => "Perform",
            Button::Notes => "Notes",
            Button::Group => "Group",
            Button::Auto => "Auto",
            Button::Lock => "Lock",
            Button::NoteRepeat => "NoteRepeat",
            Button::Restart => "Restart",
            Button::Erase => "Erase",
            Button::Tap => "Tap",
            Button::Follow => "Follow",
            Button::Play => "Play",
            Button::Rec => "Rec",
            Button::Stop => "Stop",
            Button::Shift => "Shift",
            Button::FixedVel => "FixedVel",
            Button::PadMode => "PadMode",
            Button::Keyboard => "Keyboard",
            Button::Chords => "Chords",
            Button::Step => "Step",
            Button::Scene => "Scene",
            Button::Pattern => "Pattern",
            Button::Events => "Events",
            Button::Variation => "Variation",
            Button::Duplicate => "Duplicate",
            Button::Select => "Select",
            Button::Solo => "Solo",
            Button::Mute => "Mute",
            Button::EncoderPress => "EncoderPress",
            Button::EncoderTouch => "EncoderTouch",
        }
    }

    pub fn from_name(s: &str) -> Option<Button> {
        Button::ALL
            .iter()
            .copied()
            .find(|b| b.name().eq_ignore_ascii_case(s))
    }

    /// Whether the button has an LED.
    pub fn has_light(self) -> bool {
        !matches!(self, Button::EncoderPress | Button::EncoderTouch)
    }
}

/// Hardware input, already normalised. Pads are numbered 0..16 the Maschine
/// way: pad 0 is bottom-left, pad 3 bottom-right, pad 15 top-right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    PadDown {
        pad: u8,
        velocity: f32,
    },
    /// A press too slow to count as a hit (no velocity is measured).
    PadPress {
        pad: u8,
    },
    PadUp {
        pad: u8,
    },
    PadPressure {
        pad: u8,
        pressure: f32,
    },
    Button {
        button: Button,
        pressed: bool,
    },
    /// Relative encoder movement in detents (+ = clockwise).
    Encoder {
        delta: i32,
    },
    /// Touch strip position 0..1, `None` when released.
    Strip {
        value: Option<f32>,
    },
}

/// Static description of a connected controller.
#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: &'static str,
    pub pads: usize,
    pub screen: Option<(usize, usize)>,
    pub strip_leds: usize,
    pub buttons: &'static [Button],
    pub has_encoder: bool,
}

/// A connected Maschine controller.
pub trait Controller: Send {
    fn info(&self) -> &DeviceInfo;

    /// Read pending input. Blocks up to `timeout_ms`. Returns an error when
    /// the device has been unplugged.
    fn poll(&mut self, events: &mut Vec<InputEvent>, timeout_ms: i32) -> Result<()>;

    fn set_pad(&mut self, pad: usize, color: Rgb);
    /// `level` 0..1
    fn set_button(&mut self, button: Button, level: f32);
    /// Touch strip LED colour (brightness is the colour's value).
    fn set_strip(&mut self, led: usize, color: Rgb);

    /// Framebuffer of the built-in display, if there is one.
    fn canvas(&mut self) -> Option<&mut Canvas>;

    /// Send changed LEDs and (if `screen` is true and it changed) the display.
    fn flush(&mut self, screen: bool) -> Result<()>;

    /// True when the last LED frame has gone to the device, so a new one
    /// will not replace it unseen. Dithered fades advance only then.
    fn led_ready(&self) -> bool {
        true
    }

    /// Turn all lights and the screen off.
    fn blackout(&mut self) -> Result<()> {
        for p in 0..self.info().pads {
            self.set_pad(p, Rgb::BLACK);
        }
        for b in self.info().buttons {
            self.set_button(*b, 0.0);
        }
        for i in 0..self.info().strip_leds {
            self.set_strip(i, Rgb::BLACK);
        }
        if let Some(c) = self.canvas() {
            c.clear();
        }
        self.flush(true)
    }
}

/// Support state of a known device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported,
    /// Recognised, but nobody has written (or verified) the protocol yet.
    Planned,
}

/// Constructor of a device driver: the opened device and its HID path.
pub type OpenFn = fn(hidapi::HidDevice, String) -> Result<Box<dyn Controller>>;

pub struct KnownDevice {
    pub product_id: u16,
    pub name: &'static str,
    pub support: Support,
    pub open: Option<OpenFn>,
}

/// Every Maschine model we know about. Product ids marked `Planned` come from
/// public sources and still need to be verified on real hardware.
pub static KNOWN_DEVICES: &[KnownDevice] = &[
    KnownDevice {
        product_id: 0x1700,
        name: "Maschine Mikro MK3",
        support: Support::Supported,
        open: Some(devices::mikro_mk3::open),
    },
    KnownDevice {
        product_id: 0x1600,
        name: "Maschine MK3",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x1820,
        name: "Maschine+",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x1500,
        name: "Maschine Jam",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x1300,
        name: "Maschine Studio",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x1200,
        name: "Maschine Mikro MK2",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x1140,
        name: "Maschine MK2",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x0815,
        name: "Maschine Mikro (MK1)",
        support: Support::Planned,
        open: None,
    },
    KnownDevice {
        product_id: 0x0808,
        name: "Maschine (MK1)",
        support: Support::Planned,
        open: None,
    },
];

/// Result of a USB scan.
#[derive(Clone, Debug)]
pub struct Detected {
    pub name: String,
    pub product_id: u16,
    pub supported: bool,
}

/// Owns the HID backend and finds controllers.
pub struct Hub {
    api: hidapi::HidApi,
}

impl Hub {
    pub fn new() -> Result<Self> {
        Ok(Self {
            api: hidapi::HidApi::new()?,
        })
    }

    /// List all NI devices currently plugged in.
    pub fn scan(&mut self) -> Vec<Detected> {
        let _ = self.api.refresh_devices();
        let mut out: Vec<Detected> = Vec::new();
        for d in self.api.device_list() {
            if d.vendor_id() != NI_VENDOR_ID || out.iter().any(|o| o.product_id == d.product_id()) {
                continue;
            }
            let known = KNOWN_DEVICES
                .iter()
                .find(|k| k.product_id == d.product_id());
            out.push(Detected {
                name: known
                    .map(|k| k.name.to_string())
                    .or_else(|| d.product_string().map(str::to_string))
                    .unwrap_or_else(|| format!("NI device {:04x}", d.product_id())),
                product_id: d.product_id(),
                supported: known.is_some_and(|k| k.support == Support::Supported),
            });
        }
        out
    }

    /// Open the first supported controller, if any.
    pub fn open_first(&mut self) -> Result<Option<Box<dyn Controller>>> {
        for det in self.scan() {
            if !det.supported {
                continue;
            }
            let known = KNOWN_DEVICES
                .iter()
                .find(|k| k.product_id == det.product_id)
                .unwrap();
            let info = self
                .api
                .device_list()
                .find(|d| d.vendor_id() == NI_VENDOR_ID && d.product_id() == det.product_id)
                .ok_or_else(|| anyhow::anyhow!("device vanished"))?;
            let path = info.path().to_string_lossy().into_owned();
            let dev = info.open_device(&self.api)?;
            return (known.open.unwrap())(dev, path).map(Some);
        }
        Ok(None)
    }
}
