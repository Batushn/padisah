#!/usr/bin/env python3
"""
Native Instruments Maschine Mikro MK3 -> Linux MIDI sürücüsü (userspace).

Cihazı /dev/hidraw üzerinden okur ve bir ALSA MIDI portu açar
("Maschine Mikro MK3"). Bu porta herhangi bir DAW / synth bağlanabilir
(Bitwig, Reaper, Ardour, LMMS, Hydrogen, FluidSynth, ...). PipeWire
kullanıyorsan port JACK/PipeWire tarafında da otomatik görünür.

  * 16 pad         -> Note On/Off (12-bit basınçtan velocity) + aftertouch
  * 39 tuş         -> CC (bas=127, bırak=0)
  * Encoder        -> CC (relative ya da absolute)
  * Touch strip    -> CC (varsayılan mod wheel) ya da pitch bend
  * LED'ler        -> basınca yanar, ayrıca DAW'dan gelen MIDI ile kontrol edilebilir
  * Ekran (128x32) -> son olay / oktav / durum

Hiçbir ek Python paketi gerektirmez; sadece libasound (alsa-lib).
"""

import argparse
import ctypes
import ctypes.util
import errno
import os
import select
import signal
import sys
import time

try:
    import tomllib
except ImportError:  # Python < 3.11
    tomllib = None

VID, PID = 0x17CC, 0x1700

# ---------------------------------------------------------------------------
# Donanım tanımları
# ---------------------------------------------------------------------------

BUTTONS = [
    "Maschine", "Star", "Browse", "Volume",
    "Swing", "Tempo", "Plugin", "Sampling",
    "Left", "Right", "Pitch", "Mod",
    "Perform", "Notes", "Group", "Auto",
    "Lock", "NoteRepeat", "Restart", "Erase",
    "Tap", "Follow", "Play", "Rec",
    "Stop", "Shift", "FixedVel", "PadMode",
    "Keyboard", "Chords", "Step", "Scene",
    "Pattern", "Events", "Variation", "Duplicate",
    "Select", "Solo", "Mute",
    "EncoderPress", "EncoderTouch",
]
BTN = {name: i for i, name in enumerate(BUTTONS)}
NUM_LIT_BUTTONS = 39  # EncoderPress / EncoderTouch'un ışığı yok

PAD_NOTE_ON, PAD_PRESS_OFF, PAD_NOTE_OFF, PAD_AFTERTOUCH, PAD_PRESS_ON = 0x10, 0x20, 0x30, 0x40, 0x00

COLORS = [
    "off", "red", "orange", "lightorange", "warmyellow", "yellow", "lime",
    "green", "mint", "cyan", "turquoise", "blue", "plum", "violet", "purple",
    "magenta", "fuchsia", "white",
]
B_OFF, B_DIM, B_NORMAL, B_BRIGHT = 0x00, 0x7C, 0x7E, 0x7F

NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]


def note_name(n):
    return f"{NOTE_NAMES[n % 12]}{n // 12 - 1}"


def hw_pad_to_number(idx):
    """Donanım pad indeksi (0 = sol üst) -> pad numarası (0 = sol alt, Maschine'deki 'Pad 1')."""
    row, col = divmod(idx, 4)
    return (3 - row) * 4 + col


# ---------------------------------------------------------------------------
# Ayarlar
# ---------------------------------------------------------------------------

DEFAULTS = {
    "midi": {
        "client_name": "Maschine Mikro MK3",
        "port_name": "Maschine Mikro MK3",
        "pad_channel": 1,          # 1-16
        "control_channel": 16,     # tuş / encoder / strip CC'leri bu kanaldan
    },
    "pads": {
        "base_note": 36,           # Pad 1 (sol alt) = C1 (GM davul: kick)
        "notes": [],               # 16 notalık özel liste (Pad 1..16), boşsa base_note'tan artan
        "velocity_curve": 1.0,     # <1 = daha kolay sert vuruş, >1 = daha zor
        "velocity_min": 1,
        "fixed_velocity": 127,     # "Fixed Vel" tuşu açıkken gönderilen değer
        "aftertouch": "poly",      # off | poly | channel
        "idle_color": "blue",
        "hit_color": "white",
        "idle_brightness": "dim",  # off | dim | normal
    },
    "controls": {
        "button_cc_base": 20,      # tuş i -> CC (button_cc_base + i)  => 20..60
        "builtin_octave": True,    # Left/Right tuşları oktav değiştirir (CC göndermez)
        "builtin_fixed_velocity": True,  # Fixed Vel tuşu sabit velocity aç/kapat
        "encoder_cc": 70,
        "encoder_mode": "relative",  # relative (64 +/- adım) | absolute (0-127)
        "strip_mode": "cc",        # cc | pitchbend
        "strip_cc": 1,             # mod wheel
    },
    "display": {
        "enabled": True,
    },
}


def load_config(path):
    cfg = {k: dict(v) for k, v in DEFAULTS.items()}
    if path:
        if tomllib is None:
            sys.exit("Ayar dosyası için Python 3.11+ gerekli (tomllib).")
        with open(path, "rb") as f:
            user = tomllib.load(f)
        for section, values in user.items():
            if section not in cfg:
                print(f"uyarı: bilinmeyen ayar bölümü [{section}]", file=sys.stderr)
                continue
            for k, v in values.items():
                if k not in cfg[section]:
                    print(f"uyarı: bilinmeyen ayar {section}.{k}", file=sys.stderr)
                cfg[section][k] = v
    notes = cfg["pads"]["notes"]
    if notes and (len(notes) != 16 or any(not 0 <= n <= 127 for n in notes)):
        sys.exit("pads.notes 0-127 arası tam 16 nota olmalı")
    for key in ("pad_channel", "control_channel"):
        if not 1 <= cfg["midi"][key] <= 16:
            sys.exit(f"midi.{key} 1-16 arası olmalı")
    for key in ("idle_color", "hit_color"):
        if cfg["pads"][key] not in COLORS:
            sys.exit(f"pads.{key} şunlardan biri olmalı: {', '.join(COLORS)}")
    return cfg


# ---------------------------------------------------------------------------
# ALSA sequencer (ctypes, ek paket gerektirmez)
# ---------------------------------------------------------------------------

class PollFd(ctypes.Structure):
    _fields_ = [("fd", ctypes.c_int), ("events", ctypes.c_short), ("revents", ctypes.c_short)]


class AlsaMidi:
    SND_SEQ_OPEN_DUPLEX = 3
    SND_SEQ_NONBLOCK = 1
    CAP_READ, CAP_WRITE, CAP_SUBS_READ, CAP_SUBS_WRITE = 1, 2, 0x20, 0x40
    TYPE_MIDI_GENERIC, TYPE_APPLICATION = 1 << 1, 1 << 20
    QUEUE_DIRECT, ADDR_SUBSCRIBERS, ADDR_UNKNOWN = 253, 254, 253
    EV_SIZE = 28

    def __init__(self, client_name, port_name):
        lib = ctypes.util.find_library("asound") or "libasound.so.2"
        self.lib = a = ctypes.CDLL(lib)
        a.snd_seq_open.argtypes = [ctypes.POINTER(ctypes.c_void_p), ctypes.c_char_p, ctypes.c_int, ctypes.c_int]
        a.snd_seq_set_client_name.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
        a.snd_seq_create_simple_port.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint, ctypes.c_uint]
        a.snd_seq_client_id.argtypes = [ctypes.c_void_p]
        a.snd_seq_event_output_direct.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        a.snd_seq_event_input.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
        a.snd_seq_poll_descriptors_count.argtypes = [ctypes.c_void_p, ctypes.c_short]
        a.snd_seq_poll_descriptors.argtypes = [ctypes.c_void_p, ctypes.POINTER(PollFd), ctypes.c_uint, ctypes.c_short]
        a.snd_seq_close.argtypes = [ctypes.c_void_p]
        a.snd_midi_event_new.argtypes = [ctypes.c_size_t, ctypes.POINTER(ctypes.c_void_p)]
        a.snd_midi_event_encode.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_void_p]
        a.snd_midi_event_encode.restype = ctypes.c_long
        a.snd_midi_event_decode.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_void_p]
        a.snd_midi_event_decode.restype = ctypes.c_long
        a.snd_midi_event_reset_encode.argtypes = [ctypes.c_void_p]
        a.snd_midi_event_no_status.argtypes = [ctypes.c_void_p, ctypes.c_int]

        self.seq = ctypes.c_void_p()
        if a.snd_seq_open(ctypes.byref(self.seq), b"default", self.SND_SEQ_OPEN_DUPLEX, self.SND_SEQ_NONBLOCK) < 0:
            raise RuntimeError("ALSA sequencer açılamadı (snd-seq modülü yüklü mü?)")
        a.snd_seq_set_client_name(self.seq, client_name.encode())
        self.port = a.snd_seq_create_simple_port(
            self.seq, port_name.encode(),
            self.CAP_READ | self.CAP_WRITE | self.CAP_SUBS_READ | self.CAP_SUBS_WRITE,
            self.TYPE_MIDI_GENERIC | self.TYPE_APPLICATION)
        if self.port < 0:
            raise RuntimeError("ALSA MIDI portu oluşturulamadı")
        self.client = a.snd_seq_client_id(self.seq)

        self.enc = ctypes.c_void_p()
        self.dec = ctypes.c_void_p()
        a.snd_midi_event_new(256, ctypes.byref(self.enc))
        a.snd_midi_event_new(256, ctypes.byref(self.dec))
        a.snd_midi_event_no_status(self.dec, 1)
        self.ev = (ctypes.c_ubyte * 64)()
        self.decbuf = ctypes.create_string_buffer(256)

        n = a.snd_seq_poll_descriptors_count(self.seq, select.POLLIN)
        pfds = (PollFd * n)()
        a.snd_seq_poll_descriptors(self.seq, pfds, n, select.POLLIN)
        self.fds = [p.fd for p in pfds]

    def send(self, data):
        a = self.lib
        ctypes.memset(self.ev, 0, 64)
        a.snd_midi_event_reset_encode(self.enc)
        if a.snd_midi_event_encode(self.enc, bytes(data), len(data), self.ev) <= 0:
            return
        if self.ev[0] == 0:  # SND_SEQ_EVENT_SYSTEM / tamamlanmamış
            return
        self.ev[3] = self.QUEUE_DIRECT
        self.ev[13] = self.port
        self.ev[14] = self.ADDR_SUBSCRIBERS
        self.ev[15] = self.ADDR_UNKNOWN
        a.snd_seq_event_output_direct(self.seq, self.ev)

    def receive(self):
        """Bekleyen tüm gelen MIDI mesajlarını ham bayt olarak döndürür."""
        a = self.lib
        out = []
        evp = ctypes.c_void_p()
        while True:
            r = a.snd_seq_event_input(self.seq, ctypes.byref(evp))
            if r < 0 or not evp:
                break
            n = a.snd_midi_event_decode(self.dec, self.decbuf, len(self.decbuf), evp)
            if n > 0:
                out.append(self.decbuf.raw[:n])
        return out

    def close(self):
        self.lib.snd_seq_close(self.seq)


# ---------------------------------------------------------------------------
# Ekran (128x32, 1-bit)
# ---------------------------------------------------------------------------

# Klasik 5x7 font, sütun başına bir bayt (bit0 = üst satır). ' ' .. 'Z'
FONT = bytes.fromhex(
    "0000000000" "00005f0000" "0007000700" "147f147f14" "242a7f2a12" "2313086462"
    "3649562050" "0008070300" "001c224100" "0041221c00" "2a1c7f1c2a" "08083e0808"
    "0080703000" "0808080808" "0000606000" "2010080402" "3e5149453e" "00427f4000"
    "7249494946" "2141494d33" "1814127f10" "2745454539" "3c4a494931" "4121110907"
    "3649494936" "464949291e" "0000140000" "0040340000" "0008142241" "1414141414"
    "0041221408" "0201590906" "3e415d594e" "7c1211127c" "7f49494936" "3e41414122"
    "7f4141413e" "7f49494941" "7f09090901" "3e41415173" "7f0808087f" "00417f4100"
    "2040413f01" "7f08142241" "7f40404040" "7f021c027f" "7f0408107f" "3e4141413e"
    "7f09090906" "3e4151215e" "7f09192946" "2649494932" "03017f0103" "3f4040403f"
    "1f2040201f" "3f4038403f" "6314081463" "0304780403" "61594d4943"
)


class Screen:
    W, H = 128, 32
    HDR_HI = bytes([0xE0, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x02, 0x00])
    HDR_LO = bytes([0xE0, 0x00, 0x00, 0x02, 0x00, 0x80, 0x00, 0x02, 0x00])

    def __init__(self):
        self.buf = bytearray(b"\xff" * 512)

    def clear(self):
        self.buf[:] = b"\xff" * 512

    def pixel(self, x, y, on=True):
        if 0 <= x < self.W and 0 <= y < self.H:
            i = (y // 8) * 128 + x
            m = 1 << (y % 8)
            if on:
                self.buf[i] &= ~m & 0xFF
            else:
                self.buf[i] |= m

    def text(self, x, y, s, scale=1):
        for ch in s.upper():
            c = ord(ch)
            if not 0x20 <= c <= 0x5A:
                c = ord("?")
            glyph = FONT[(c - 0x20) * 5:(c - 0x20) * 5 + 5]
            for col, bits in enumerate(glyph):
                for row in range(8):
                    if bits >> row & 1:
                        for dx in range(scale):
                            for dy in range(scale):
                                self.pixel(x + col * scale + dx, y + row * scale + dy)
            x += 6 * scale

    def bar(self, x, y, w, h, frac):
        fill = int(round(w * max(0.0, min(1.0, frac))))
        for xx in range(w):
            for yy in range(h):
                edge = yy in (0, h - 1) or xx in (0, w - 1)
                self.pixel(x + xx, y + yy, edge or xx < fill)

    def packets(self):
        return [self.HDR_HI + bytes(self.buf[:256]), self.HDR_LO + bytes(self.buf[256:])]


# ---------------------------------------------------------------------------
# Cihaz
# ---------------------------------------------------------------------------

def find_hidraw():
    base = "/sys/class/hidraw"
    try:
        entries = sorted(os.listdir(base))
    except FileNotFoundError:
        return None
    want = f"0003:{VID:08X}:{PID:08X}"
    for name in entries:
        try:
            with open(f"{base}/{name}/device/uevent") as f:
                if any(line.strip() == f"HID_ID={want}" for line in f):
                    return f"/dev/{name}"
        except OSError:
            continue
    return None


class Driver:
    def __init__(self, cfg, midi, verbose=False):
        self.cfg = cfg
        self.midi = midi
        self.verbose = verbose
        self.fd = None
        p, c = cfg["pads"], cfg["controls"]
        self.pad_ch = cfg["midi"]["pad_channel"] - 1
        self.ctl_ch = cfg["midi"]["control_channel"] - 1
        self.notes = list(p["notes"]) or [p["base_note"] + i for i in range(16)]
        self.idle_color = COLORS.index(p["idle_color"])
        self.hit_color = COLORS.index(p["hit_color"])
        self.idle_b = {"off": B_OFF, "dim": B_DIM, "normal": B_NORMAL}.get(p["idle_brightness"], B_DIM)
        self.builtin_oct = c["builtin_octave"]
        self.builtin_fix = c["builtin_fixed_velocity"]
        self.screen = Screen() if cfg["display"]["enabled"] else None
        self.reset_state()

    # -- durum ---------------------------------------------------------------
    def reset_state(self):
        self.octave = 0
        self.fixed_vel = False
        self.buttons = [False] * len(BUTTONS)
        self.active = {}            # pad numarası -> çalan nota
        self.last_at = {}           # pad numarası -> son aftertouch değeri
        self.enc_pos = None
        self.enc_abs = 64
        self.strip_val = 0
        self.strip_last_sent = None
        self.btn_fb = [0] * NUM_LIT_BUTTONS     # DAW'dan gelen tuş ışıkları (0-127)
        self.pad_fb = [None] * 16               # DAW'dan gelen pad rengi
        self.leds = bytearray(80)
        self.leds_dirty = True
        self.screen_dirty = True
        self.status = ("LINUX", "MASCHINE MIKRO MK3")
        self.last_screen_write = 0.0

    # -- MIDI çıkışı ---------------------------------------------------------
    def note_on(self, note, vel):
        self.midi.send([0x90 | self.pad_ch, note, vel])

    def note_off(self, note):
        self.midi.send([0x80 | self.pad_ch, note, 0])

    def cc(self, num, val, ch=None):
        self.midi.send([0xB0 | (self.ctl_ch if ch is None else ch), num & 0x7F, val & 0x7F])

    def log(self, *a):
        if self.verbose:
            print(*a, flush=True)

    # -- cihaz bağlantısı ----------------------------------------------------
    def connect(self, path):
        self.fd = os.open(path, os.O_RDWR | os.O_NONBLOCK)
        self.reset_state()
        self.startup_animation()
        print(f"Maschine Mikro MK3 bağlandı: {path}", flush=True)

    def disconnect(self):
        if self.fd is not None:
            for note in self.active.values():
                self.note_off(note)
            try:
                os.close(self.fd)
            except OSError:
                pass
        self.fd = None
        self.active.clear()

    def write(self, data):
        os.write(self.fd, data)

    def startup_animation(self):
        order = [12, 13, 14, 15, 8, 9, 10, 11, 4, 5, 6, 7, 0, 1, 2, 3]  # donanım indeksi, alttan üste
        for i, hw in enumerate(order):
            leds = bytearray(80)
            leds[39 + hw] = (COLORS.index("cyan") << 2) | 3
            leds[55:55 + int((i + 1) * 25 / 16)] = bytes([B_DIM]) * int((i + 1) * 25 / 16)
            self.write(bytes([0x80]) + bytes(leds))
            time.sleep(0.02)
        self.leds_dirty = True

    def shutdown_device(self):
        if self.fd is None:
            return
        try:
            self.write(bytes([0x80]) + bytes(80))
            if self.screen:
                self.screen.clear()
                for pkt in self.screen.packets():
                    self.write(pkt)
        except OSError:
            pass

    # -- giriş işleme --------------------------------------------------------
    def handle_report(self, d):
        if not d:
            return
        if d[0] == 0x02:
            self.handle_pads(d)
        elif d[0] == 0x01 and len(d) >= 12:
            self.handle_controls(d)

    def velocity(self, raw):
        if self.fixed_vel:
            return self.cfg["pads"]["fixed_velocity"]
        x = min(raw, 4095) / 4095.0
        v = int(round((x ** self.cfg["pads"]["velocity_curve"]) * 127))
        return max(self.cfg["pads"]["velocity_min"], min(127, v))

    def handle_pads(self, d):
        at_mode = self.cfg["pads"]["aftertouch"]
        for i in range(1, len(d) - 2, 3):
            hw, evt, val = d[i], d[i + 1] & 0xF0, ((d[i + 1] & 0x0F) << 8) | d[i + 2]
            if i > 1 and hw == 0 and evt == 0 and val == 0:
                break
            if hw > 15:
                continue
            pad = hw_pad_to_number(hw)
            if evt == PAD_NOTE_ON:
                if pad in self.active:
                    self.note_off(self.active.pop(pad))
                note = self.notes[pad] + 12 * self.octave
                if not 0 <= note <= 127:
                    continue
                vel = self.velocity(val)
                self.active[pad] = note
                self.last_at[pad] = None
                self.note_on(note, vel)
                self.set_status(f"{note_name(note)} {vel}", f"PAD {pad + 1}  NOTE {note}")
                self.log(f"pad {pad + 1:2d} on   {note_name(note):4s} vel {vel}")
                self.leds_dirty = True
            elif evt in (PAD_NOTE_OFF, PAD_PRESS_OFF):
                note = self.active.pop(pad, None)
                if note is not None:
                    self.note_off(note)
                    self.log(f"pad {pad + 1:2d} off  {note_name(note)}")
                    self.leds_dirty = True
            elif evt == PAD_AFTERTOUCH and at_mode != "off" and pad in self.active:
                p = min(127, val * 127 // 4095)
                if p != self.last_at.get(pad):
                    self.last_at[pad] = p
                    if at_mode == "poly":
                        self.midi.send([0xA0 | self.pad_ch, self.active[pad], p])
                    else:
                        self.midi.send([0xD0 | self.pad_ch, p])

    def handle_controls(self, d):
        c = self.cfg["controls"]
        # Tuşlar: bayt 1-6 bit alanı
        for idx in range(len(BUTTONS)):
            pressed = bool(d[1 + idx // 8] >> (idx % 8) & 1)
            if pressed == self.buttons[idx]:
                continue
            self.buttons[idx] = pressed
            self.on_button(BUTTONS[idx], idx, pressed)

        # Encoder: bayt 7, 4-bit mutlak konum (0-15, dönerek sarar)
        pos = d[7] & 0x0F
        if self.enc_pos is None:
            self.enc_pos = pos
        elif pos != self.enc_pos:
            delta = ((pos - self.enc_pos + 8) % 16) - 8
            self.enc_pos = pos
            if c["encoder_mode"] == "absolute":
                step = delta * (8 if self.buttons[BTN["Shift"]] else 1)
                self.enc_abs = max(0, min(127, self.enc_abs + step))
                self.cc(c["encoder_cc"], self.enc_abs)
                self.set_status(f"ENC {self.enc_abs}", f"CC {c['encoder_cc']}")
            else:
                self.cc(c["encoder_cc"], max(1, min(127, 64 + delta)))
                self.set_status(f"ENC {'+' if delta > 0 else ''}{delta}", f"CC {c['encoder_cc']} RELATIVE")
            self.log(f"encoder {delta:+d}")

        # Touch strip: bayt 10-11, 1..200 (0 = dokunulmuyor)
        raw = d[10] | (d[11] << 8)
        if raw != self.strip_val:
            self.strip_val = raw
            self.on_strip(raw)

    def on_button(self, name, idx, pressed):
        c = self.cfg["controls"]
        self.leds_dirty = True
        if self.builtin_oct and name in ("Left", "Right"):
            if pressed:
                self.octave = max(-3, min(4, self.octave + (1 if name == "Right" else -1)))
                self.set_status(f"OCT {self.octave:+d}", f"PAD 1 = {note_name(self.notes[0] + 12 * self.octave)}")
                self.log(f"octave {self.octave:+d}")
            return
        if self.builtin_fix and name == "FixedVel":
            if pressed:
                self.fixed_vel = not self.fixed_vel
                self.set_status("FIX VEL" if self.fixed_vel else "DYN VEL",
                                f"FIXED VELOCITY {'ON' if self.fixed_vel else 'OFF'}")
            return
        self.cc(c["button_cc_base"] + idx, 127 if pressed else 0)
        if pressed:
            self.set_status(name.upper()[:10], f"CC {c['button_cc_base'] + idx}")
        self.log(f"button {name} {'down' if pressed else 'up'} -> CC {c['button_cc_base'] + idx}")

    def on_strip(self, raw):
        c = self.cfg["controls"]
        self.leds_dirty = True
        if c["strip_mode"] == "pitchbend":
            bend = 0 if raw == 0 else int(round((raw - 1) / 199 * 16383)) - 8192
            v = bend + 8192
            if v != self.strip_last_sent:
                self.strip_last_sent = v
                self.midi.send([0xE0 | self.pad_ch, v & 0x7F, v >> 7])
                self.set_status(f"BEND {bend:+d}"[:10], "PITCH BEND")
        elif raw:
            v = int(round((raw - 1) / 199 * 127))
            if v != self.strip_last_sent:
                self.strip_last_sent = v
                self.cc(c["strip_cc"], v, ch=self.pad_ch)
                self.set_status(f"STRIP {v}", f"CC {c['strip_cc']}", bar=v / 127)

    # -- DAW'dan gelen MIDI (LED geri bildirimi) ------------------------------
    def handle_midi_in(self, msg):
        if len(msg) < 3:
            return
        st, ch = msg[0] & 0xF0, msg[0] & 0x0F
        if st in (0x90, 0x80) and ch == self.pad_ch:
            vel = msg[2] if st == 0x90 else 0
            for pad, n in enumerate(self.notes):
                if n + 12 * self.octave == msg[1]:
                    # velocity 1-17 -> renk, 0 -> kapalı (varsayılan renge dön)
                    self.pad_fb[pad] = None if vel == 0 else (vel - 1) % 17 + 1
                    self.leds_dirty = True
        elif st == 0xB0 and ch == self.ctl_ch:
            idx = msg[1] - self.cfg["controls"]["button_cc_base"]
            if 0 <= idx < NUM_LIT_BUTTONS:
                self.btn_fb[idx] = msg[2]
                self.leds_dirty = True

    # -- çıkış: LED ve ekran -------------------------------------------------
    def set_status(self, big, small, bar=None):
        self.status = (big, small) if bar is None else (big, small, bar)
        self.screen_dirty = True

    def render_leds(self):
        leds = bytearray(80)
        for i in range(NUM_LIT_BUTTONS):
            fb = self.btn_fb[i]
            b = B_OFF
            if fb:
                b = B_BRIGHT if fb >= 64 else B_DIM
            if self.buttons[i]:
                b = B_BRIGHT
            leds[i] = b
        if self.builtin_oct:
            leds[BTN["Left"]] = B_BRIGHT if self.buttons[BTN["Left"]] else (B_NORMAL if self.octave < 0 else B_DIM)
            leds[BTN["Right"]] = B_BRIGHT if self.buttons[BTN["Right"]] else (B_NORMAL if self.octave > 0 else B_DIM)
        if self.builtin_fix:
            leds[BTN["FixedVel"]] = B_BRIGHT if self.fixed_vel else B_DIM
        for hw in range(16):
            pad = hw_pad_to_number(hw)
            if pad in self.active:
                color, b = (self.pad_fb[pad] or self.hit_color), 3
            elif self.pad_fb[pad]:
                color, b = self.pad_fb[pad], 2
            else:
                color, b = self.idle_color, {B_OFF: -1, B_DIM: 0, B_NORMAL: 2}[self.idle_b]
            leds[39 + hw] = 0 if b < 0 else (color << 2) | b
        # Strip: dokunulan konumu göster
        if self.strip_val:
            pos = (self.strip_val - 1) * 25 // 200
            for i in range(25):
                leds[55 + i] = B_BRIGHT if i == pos else (B_DIM if i < pos else B_OFF)
        elif self.cfg["controls"]["strip_mode"] == "cc" and self.strip_last_sent is not None:
            pos = self.strip_last_sent * 24 // 127
            for i in range(25):
                leds[55 + i] = B_DIM if i <= pos else B_OFF
        if leds != self.leds:
            self.leds = leds
            self.write(bytes([0x80]) + bytes(leds))
        self.leds_dirty = False

    def render_screen(self):
        s = self.screen
        s.clear()
        big, small = self.status[0], self.status[1]
        s.text(0, 0, big[:10], scale=2)
        if len(self.status) > 2:
            s.bar(0, 16, 128, 6, self.status[2])
        else:
            s.text(0, 16, small[:21])
        info = f"OCT{self.octave:+d}"
        if self.fixed_vel:
            info += " FIXVEL"
        info += f" CH{self.pad_ch + 1}"
        s.text(0, 25, info[:21])
        for pkt in s.packets():
            self.write(pkt)
        self.screen_dirty = False
        self.last_screen_write = time.monotonic()

    def flush(self):
        if self.leds_dirty:
            self.render_leds()
        if self.screen and self.screen_dirty and time.monotonic() - self.last_screen_write > 0.03:
            self.render_screen()


# ---------------------------------------------------------------------------
# Ana döngü
# ---------------------------------------------------------------------------

def main():
    ap = argparse.ArgumentParser(description="Maschine Mikro MK3 Linux MIDI sürücüsü")
    ap.add_argument("-c", "--config", help="TOML ayar dosyası (bkz. config.example.toml)")
    ap.add_argument("-v", "--verbose", action="store_true", help="olayları terminale yaz")
    ap.add_argument("--device", help="hidraw yolu (varsayılan: otomatik bul)")
    args = ap.parse_args()

    cfg_path = args.config
    if not cfg_path:
        default = os.path.expanduser("~/.config/maschine-mk3/config.toml")
        cfg_path = default if os.path.exists(default) else None
    cfg = load_config(cfg_path)

    midi = AlsaMidi(cfg["midi"]["client_name"], cfg["midi"]["port_name"])
    print(f"ALSA MIDI portu hazır: {midi.client}:{midi.port} \"{cfg['midi']['port_name']}\"", flush=True)
    drv = Driver(cfg, midi, verbose=args.verbose)

    running = True

    def stop(*_):
        nonlocal running
        running = False

    signal.signal(signal.SIGINT, stop)
    signal.signal(signal.SIGTERM, stop)

    waiting_msg = False
    while running:
        if drv.fd is None:
            path = args.device or find_hidraw()
            if not path:
                if not waiting_msg:
                    print("Maschine Mikro MK3 bekleniyor...", flush=True)
                    waiting_msg = True
                for m in midi.receive():
                    pass
                time.sleep(0.5)
                continue
            try:
                drv.connect(path)
                waiting_msg = False
            except PermissionError:
                sys.exit(f"{path} için izin yok. udev kuralını kur: sudo ./install.sh "
                         f"(ya da ../udev/70-padisah.rules dosyasını /etc/udev/rules.d/ içine kopyala)")
            except OSError as e:
                print(f"bağlanılamadı: {e}", file=sys.stderr)
                time.sleep(1)
                continue

        try:
            r, _, _ = select.select([drv.fd] + midi.fds, [], [], 0.05)
            if drv.fd in r:
                while True:
                    try:
                        data = os.read(drv.fd, 64)
                    except BlockingIOError:
                        break
                    if not data:
                        break
                    drv.handle_report(data)
            if any(fd in r for fd in midi.fds):
                for msg in midi.receive():
                    drv.handle_midi_in(msg)
            drv.flush()
        except OSError as e:
            if e.errno in (errno.ENODEV, errno.EIO, errno.EBADF, errno.ENXIO):
                print("Cihaz çıkarıldı.", flush=True)
                drv.disconnect()
                continue
            raise

    drv.shutdown_device()
    drv.disconnect()
    midi.close()
    print("Kapatıldı.")


if __name__ == "__main__":
    main()
