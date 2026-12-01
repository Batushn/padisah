//! Maschine Mikro MK3 (USB 17cc:1700).
//!
//! HID protocol, verified on hardware:
//!
//! * Input report `0x01` (14 bytes): bytes 1..=6 button bitfield (41 buttons),
//!   byte 7 low nibble = encoder position (0..15, wraps), bytes 8-9 a counter,
//!   bytes 10-11 = touch strip position 1..=200 (0 = not touched).
//! * Input report `0x02` (64 bytes): up to 21 pad events of 3 bytes:
//!   `[pad, (event << 4) | value_hi, value_lo]`, event 0x1 = hit (value =
//!   12-bit velocity) and 0x3 its release, 0x0 = slow press (no hit) and
//!   0x2 its release, 0x4 = pressure. Pad 0 is top-left.
//! * Output report `0x80` (81 bytes): 39 button LEDs, 16 pad LEDs
//!   (`hue << 2 | brightness`, 17 hues), 25 touch strip LEDs (same colour
//!   codes as the pads).
//! * Output report `0xE0`: 128x32 1-bit display, sent as two 256-byte halves.

use crate::{Button, Canvas, Controller, DeviceInfo, InputEvent, Rgb};
use anyhow::{Result, bail};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const LED_BUTTONS: usize = 39;
const LED_PADS: usize = 39;
const LED_STRIP: usize = 55;
const LED_LEN: usize = 80;

static BUTTONS: [Button; 41] = Button::ALL;

static INFO: DeviceInfo = DeviceInfo {
    name: "Maschine Mikro MK3",
    pads: 16,
    screen: Some((128, 32)),
    strip_leds: 25,
    buttons: &BUTTONS,
    has_encoder: true,
};

/// Hue palette of the pad LEDs (index 1..=17), approximated as RGB.
/// Indices 5-7 were calibrated by eye on real hardware.
const NEON_INDEX: usize = 6;
/// Colour 6 turns orange at full brightness; level 2 keeps it yellow-green.
const NEON_MAX_BRIGHTNESS: u8 = 2;
const PALETTE: [Rgb; 17] = [
    Rgb(255, 0, 0),     // 1 red
    Rgb(255, 40, 0),    // 2
    Rgb(255, 80, 0),    // 3
    Rgb(255, 120, 0),   // 4
    Rgb(255, 160, 0),   // 5 looks orange on the hardware
    Rgb(230, 255, 0),   // 6 yellow; at brightness 2 the closest to neon yellow-green
    Rgb(90, 255, 0),    // 7 lime, reads as green on the hardware
    Rgb(0, 255, 60),    // 8 green
    Rgb(0, 255, 255),   // 9 cyan
    Rgb(0, 160, 255),   // 10 turquoise
    Rgb(0, 50, 255),    // 11 blue
    Rgb(100, 40, 255),  // 12 plum
    Rgb(150, 0, 255),   // 13 violet
    Rgb(210, 0, 255),   // 14 purple
    Rgb(255, 0, 220),   // 15 magenta
    Rgb(255, 0, 110),   // 16 fuchsia
    Rgb(255, 255, 255), // 17 white
];

/// The HID handle shared between the reader (engine thread) and the writer
/// thread. hidapi allows one concurrent reader and one concurrent writer.
struct SharedDev(hidapi::HidDevice);
unsafe impl Sync for SharedDev {}

/// Latest frames waiting to be sent. Newer frames replace older ones, so a
/// slow device never builds up a backlog.
#[derive(Default)]
struct Pending {
    leds: Option<[u8; LED_LEN]>,
    screen: Option<[u8; 512]>,
    failed: bool,
    quit: bool,
    /// When the write in progress started (watchdog for a hung device).
    busy_since: Option<Instant>,
}

type Outbox = Arc<(Mutex<Pending>, Condvar)>;

pub struct MikroMk3 {
    dev: Arc<SharedDev>,
    path: String,
    outbox: Outbox,
    writer: Option<std::thread::JoinHandle<()>>,
    leds: [u8; LED_LEN],
    queued_leds: Option<[u8; LED_LEN]>,
    buttons: u64,
    encoder: Option<u8>,
    strip: u16,
    canvas: Canvas,
}

pub fn open(dev: hidapi::HidDevice, path: String) -> Result<Box<dyn Controller>> {
    let dev = Arc::new(SharedDev(dev));
    let outbox: Outbox = Arc::default();
    let writer = {
        let (dev, outbox) = (dev.clone(), outbox.clone());
        std::thread::Builder::new()
            .name("mikro-mk3-out".into())
            .spawn(move || writer_loop(&dev.0, &outbox))?
    };
    Ok(Box::new(MikroMk3 {
        dev,
        path,
        outbox,
        writer: Some(writer),
        leds: [0; LED_LEN],
        queued_leds: None,
        buttons: 0,
        encoder: None,
        strip: 0,
        canvas: Canvas::new(128, 32),
    }))
}

/// The device accepts one LED frame per 16 ms and one display half per
/// 40 ms (measured; the control endpoint is no faster). While a display
/// half is being sent the LEDs freeze, so animations come first: the
/// display is only sent once the LEDs have been still for a moment, or
/// when it has waited too long.
const SCREEN_AFTER_QUIET: Duration = Duration::from_millis(30);
const SCREEN_MAX_WAIT: Duration = Duration::from_millis(60);
/// A single write normally takes 16-40 ms; this long means the device hung.
const WRITE_WATCHDOG: Duration = Duration::from_millis(1200);

fn writer_loop(dev: &hidapi::HidDevice, outbox: &Outbox) {
    let (lock, cv) = &**outbox;
    let mut sent: [Option<[u8; 256]>; 2] = [None, None];
    let mut want: Option<[u8; 512]> = None;
    let mut last_led = Instant::now() - SCREEN_MAX_WAIT;
    let mut screen_since: Option<Instant> = None;
    let (mut fps_t, mut fps_n, mut fps_s) = (Instant::now(), 0u32, 0u32);
    let mut worst_screen = Duration::ZERO;
    let stale = |want: &Option<[u8; 512]>, sent: &[Option<[u8; 256]>; 2]| {
        want.as_ref().and_then(|w| {
            (0..2).find(|h| sent[*h].as_ref().map(|s| &s[..]) != Some(&w[h * 256..h * 256 + 256]))
        })
    };
    loop {
        let (leds, screen_half, quit) = {
            let mut p = lock.lock().unwrap();
            loop {
                if let Some(s) = p.screen.take() {
                    want = Some(s);
                }
                let half = stale(&want, &sent);
                if half.is_none() {
                    screen_since = None;
                } else if screen_since.is_none() {
                    screen_since = Some(Instant::now());
                }
                if p.leds.is_some() || p.quit {
                    break (p.leds.take(), None, p.quit);
                }
                if let Some(h) = half {
                    let quiet = last_led.elapsed();
                    let waited = screen_since.map(|t| t.elapsed()).unwrap_or_default();
                    if quiet >= SCREEN_AFTER_QUIET || waited >= SCREEN_MAX_WAIT {
                        break (None, Some(h), false);
                    }
                    let wait = (SCREEN_AFTER_QUIET - quiet).min(SCREEN_MAX_WAIT - waited);
                    p = cv.wait_timeout(p, wait).unwrap().0;
                } else {
                    p = cv.wait(p).unwrap();
                }
            }
        };
        let mut ok = true;
        if let Some(l) = leds {
            let mut pkt = [0u8; LED_LEN + 1];
            pkt[0] = 0x80;
            pkt[1..].copy_from_slice(&l);
            lock.lock().unwrap().busy_since = Some(Instant::now());
            ok &= dev.write(&pkt).is_ok();
            lock.lock().unwrap().busy_since = None;
            last_led = Instant::now();
            fps_n += 1;
        }
        if let (Some(half), Some(w)) = (screen_half, want.as_ref()) {
            let chunk: [u8; 256] = w[half * 256..half * 256 + 256].try_into().unwrap();
            let mut pkt = Vec::with_capacity(265);
            pkt.extend([0xE0, 0, 0, (half * 2) as u8, 0, 0x80, 0, 2, 0]);
            pkt.extend_from_slice(&chunk);
            lock.lock().unwrap().busy_since = Some(Instant::now());
            ok &= dev.write(&pkt).is_ok();
            lock.lock().unwrap().busy_since = None;
            sent[half] = Some(chunk);
            fps_s += 1;
            if let Some(t) = screen_since {
                worst_screen = worst_screen.max(t.elapsed());
            }
        }
        if fps_t.elapsed() >= Duration::from_secs(1) {
            log::debug!(
                "LED frames/s: {fps_n}, display halves/s: {fps_s}, slowest display update: {} ms",
                worst_screen.as_millis()
            );
            worst_screen = Duration::ZERO;
            (fps_t, fps_n, fps_s) = (Instant::now(), 0, 0);
        }
        if !ok {
            lock.lock().unwrap().failed = true;
            return;
        }
        if quit {
            // final frames (blackout) go out without waiting
            if let Some(half) = stale(&want, &sent) {
                let w = want.unwrap();
                let mut pkt = vec![0xE0, 0, 0, (half * 2) as u8, 0, 0x80, 0, 2, 0];
                pkt.extend_from_slice(&w[half * 256..half * 256 + 256]);
                let _ = dev.write(&pkt);
                sent[half] = Some(w[half * 256..half * 256 + 256].try_into().unwrap());
                continue;
            }
            if lock.lock().unwrap().leds.is_none() {
                return;
            }
        }
    }
}

impl Drop for MikroMk3 {
    fn drop(&mut self) {
        let stuck = {
            let mut p = self.outbox.0.lock().unwrap();
            p.quit = true;
            p.failed
                || p.busy_since
                    .is_some_and(|t| t.elapsed() > Duration::from_millis(500))
        };
        self.outbox.1.notify_all();
        if let Some(w) = self.writer.take() {
            // let the last frames (blackout) go out, but never hang on a
            // device that stopped answering
            if !stuck {
                let _ = w.join();
            }
        }
    }
}

/// Hardware pad index (0 = top-left) <-> Maschine pad number (0 = bottom-left).
fn hw_to_pad(hw: u8) -> u8 {
    (3 - hw / 4) * 4 + hw % 4
}

fn level_to_byte(level: f32) -> u8 {
    match level {
        l if l <= 0.02 => 0,
        l if l < 0.4 => 0x7C,
        l if l < 0.75 => 0x7E,
        _ => 0x7F,
    }
}

/// Hue in degrees and saturation 0..1.
fn hue_sat(c: Rgb) -> (f32, f32) {
    let (r, g, b) = (c.0 as f32, c.1 as f32, c.2 as f32);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if max <= 0.0 || d <= 0.0 {
        return (0.0, 0.0);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, d / max)
}

/// Map an RGB colour to the pad LED palette. The hue is matched by angle
/// (not RGB distance), so a blend of two colours never lands on an
/// unrelated third one, e.g. white fading to lime does not pass through
/// yellow or orange.
fn quantize(c: Rgb) -> u8 {
    let v = c.max_component();
    if v < 10 {
        return 0;
    }
    let (h, s) = hue_sat(c);
    let index = if s < 0.3 {
        16 // white
    } else {
        let mut best = (f32::MAX, 0usize);
        for (i, p) in PALETTE[..16].iter().enumerate() {
            let d = (h - hue_sat(*p).0).abs();
            let d = d.min(360.0 - d);
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    };
    let brightness = match v {
        0..=69 => 0,
        70..=139 => 1,
        140..=209 => 2,
        _ => 3,
    };
    let brightness = if index + 1 == NEON_INDEX {
        brightness.min(NEON_MAX_BRIGHTNESS)
    } else {
        brightness
    };
    (((index + 1) as u8) << 2) | brightness
}

impl MikroMk3 {
    fn parse(&mut self, d: &[u8], out: &mut Vec<InputEvent>) {
        match d.first() {
            Some(0x01) if d.len() >= 12 => {
                let mut bits = 0u64;
                for i in 0..6 {
                    bits |= (d[1 + i] as u64) << (i * 8);
                }
                let changed = bits ^ self.buttons;
                if changed != 0 {
                    for (i, b) in BUTTONS.iter().enumerate() {
                        if changed >> i & 1 == 1 {
                            out.push(InputEvent::Button {
                                button: *b,
                                pressed: bits >> i & 1 == 1,
                            });
                        }
                    }
                    self.buttons = bits;
                }

                let pos = d[7] & 0x0F;
                if let Some(old) = self.encoder
                    && old != pos
                {
                    let delta = ((pos as i32 - old as i32 + 8).rem_euclid(16)) - 8;
                    out.push(InputEvent::Encoder { delta });
                }
                self.encoder = Some(pos);

                let strip = u16::from_le_bytes([d[10], d[11]]);
                if strip != self.strip {
                    self.strip = strip;
                    let value =
                        (strip != 0).then(|| (strip.saturating_sub(1) as f32 / 199.0).min(1.0));
                    out.push(InputEvent::Strip { value });
                }
            }
            Some(0x02) => {
                for (n, ev) in d[1..].as_chunks::<3>().0.iter().enumerate() {
                    let (hw, kind, val) = (
                        ev[0],
                        ev[1] >> 4,
                        ((ev[1] as u16 & 0x0F) << 8) | ev[2] as u16,
                    );
                    if n > 0 && hw == 0 && kind == 0 && val == 0 {
                        break;
                    }
                    if hw > 15 {
                        continue;
                    }
                    let pad = hw_to_pad(hw);
                    let v = val as f32 / 4095.0;
                    match kind {
                        0x0 => out.push(InputEvent::PadPress { pad }),
                        0x1 => out.push(InputEvent::PadDown { pad, velocity: v }),
                        0x2 | 0x3 => out.push(InputEvent::PadUp { pad }),
                        0x4 => out.push(InputEvent::PadPressure { pad, pressure: v }),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// 4 bands of 8 rows x 128 columns, bit = row within band, 0 = pixel on.
    fn encode_screen(&self) -> [u8; 512] {
        let mut buf = [0xFFu8; 512];
        for y in 0..32 {
            for x in 0..128 {
                if self.canvas.get(x, y) {
                    buf[(y / 8) * 128 + x] &= !(1 << (y % 8));
                }
            }
        }
        buf
    }
}

impl Controller for MikroMk3 {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn poll(&mut self, events: &mut Vec<InputEvent>, timeout_ms: i32) -> Result<()> {
        let mut buf = [0u8; 64];
        let mut timeout = timeout_ms;
        loop {
            let n = self.dev.0.read_timeout(&mut buf, timeout)?;
            if n == 0 {
                return Ok(());
            }
            self.parse(&buf[..n], events);
            timeout = 0; // drain whatever else is queued without blocking
        }
    }

    fn set_pad(&mut self, pad: usize, color: Rgb) {
        if pad < 16 {
            let hw = (3 - pad / 4) * 4 + pad % 4;
            self.leds[LED_PADS + hw] = quantize(color);
        }
    }

    fn set_button(&mut self, button: Button, level: f32) {
        let i = button.index();
        if i < LED_BUTTONS {
            self.leds[i] = level_to_byte(level);
        }
    }

    fn set_strip(&mut self, led: usize, color: Rgb) {
        // the strip LEDs take the same colour codes as the pads
        if led < 25 {
            self.leds[LED_STRIP + led] = quantize(color);
        }
    }

    fn canvas(&mut self) -> Option<&mut Canvas> {
        Some(&mut self.canvas)
    }

    fn led_ready(&self) -> bool {
        self.outbox.0.lock().unwrap().leds.is_none()
    }

    fn flush(&mut self, screen: bool) -> Result<()> {
        let leds = (self.queued_leds != Some(self.leds)).then_some(self.leds);
        let frame = (screen && self.canvas.dirty).then(|| self.encode_screen());
        let mut p = self.outbox.0.lock().unwrap();
        let hung = p.busy_since.is_some_and(|t| t.elapsed() > WRITE_WATCHDOG);
        if p.failed || hung {
            p.failed = true;
            drop(p);
            // the device stopped taking output: reset its USB connection so
            // the reconnect finds it working again
            crate::usbreset::reset(&self.path);
            bail!(if hung {
                "device stopped answering"
            } else {
                "device write failed"
            });
        }
        if leds.is_none() && frame.is_none() {
            return Ok(());
        }
        if let Some(l) = leds {
            // RUST_LOG=led_frames=trace: every LED frame, for chasing flicker
            log::trace!(
                target: "led_frames",
                "{} {}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                l.iter().map(|b| format!("{b:02x}")).collect::<String>()
            );
            p.leds = Some(l);
            self.queued_leds = Some(l);
        }
        if let Some(f) = frame {
            p.screen = Some(f);
            self.canvas.dirty = false;
        }
        drop(p);
        self.outbox.1.notify_all();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_numbering() {
        assert_eq!(hw_to_pad(12), 0); // bottom-left
        assert_eq!(hw_to_pad(15), 3);
        assert_eq!(hw_to_pad(0), 12); // top-left
        assert_eq!(hw_to_pad(3), 15);
    }

    #[test]
    fn colour_quantization() {
        assert_eq!(quantize(Rgb::BLACK), 0);
        assert_eq!(quantize(Rgb(255, 0, 0)) >> 2, 1);
        assert_eq!(quantize(Rgb(255, 255, 255)) >> 2, 17);
        assert_eq!(quantize(Rgb(0, 0, 255)) >> 2, 11);
        assert_eq!(quantize(Rgb(255, 0, 0)) & 3, 3);
        assert_eq!(quantize(Rgb(60, 0, 0)) & 3, 0);
        // volt green and its blends with white stay lime or white, never yellow/orange
        assert_eq!(quantize(Rgb(220, 255, 42)) >> 2, 6);
        assert_eq!(quantize(Rgb(220, 255, 42)) & 3, 2);
        assert_eq!(quantize(Rgb(0, 255, 0)) >> 2, 8);
        for t in 0..=20 {
            let hue = quantize(Rgb(191, 191, 191).mix(Rgb(220, 255, 42), t as f32 / 20.0)) >> 2;
            assert!(hue == 6 || hue == 17, "t={t} hue={hue}");
        }
    }
}
