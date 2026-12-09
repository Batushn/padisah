<p align="center">
  <img src="assets/icon.svg" width="88" height="88" alt="Padisah cube logo">
</p>

<h1 align="center">Padisah</h1>

<p align="center">
  <b>Your Maschine controller as a standalone instrument.</b><br>
  Sampler, looper, step sequencer, mixer with real effects, MIDI controller and macro pad,<br>
  without the original Maschine software. Linux · Windows · macOS · MIT.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/status-beta-f5a623" alt="beta">
  <img src="https://img.shields.io/badge/Maschine%20Mikro%20MK3-supported-c6f432" alt="Mikro MK3 supported">
  <img src="https://img.shields.io/badge/built%20with-Rust-dea584" alt="Rust">
  <img src="https://img.shields.io/badge/license-MIT-6c6" alt="MIT">
</p>

<p align="center">
  <b>Download:</b>
  <a href="https://github.com/Batushn/padisah/releases/latest/download/padisah-linux-x86_64.zip">Linux</a> ·
  <a href="https://github.com/Batushn/padisah/releases/latest/download/padisah-windows-x86_64.zip">Windows</a> ·
  <a href="https://github.com/Batushn/padisah/releases/latest/download/padisah-macos-arm64.zip">macOS</a>
  (<a href="#install">how to install</a>)
</p>

<p align="center">
  <img src="docs/media/pads.webp" alt="Padisah playing a beat" width="760">
</p>

> **Beta.** Padisah is used every day on a Maschine Mikro MK3, but it is young.
> Expect rough edges, and back up your sessions. Bug reports, ideas and
> captures from other Maschine models are very welcome.

> Padisah is not affiliated with Native Instruments. *Maschine* is a trademark of
> Native Instruments GmbH. Padisah is an independent implementation and contains
> no Native Instruments code or content.

## What it does

- **Plug in and play.** Twenty-five free factory kits (trap, house, techno,
  drum & bass, lo-fi, boom bap, synthwave, phonk, garage, dub…) are loaded
  on first run, so the pads make sound right away.
- **Sample** straight from your audio interface onto a pad: trimmed,
  normalised and saved for you.
- **Loop and sequence.** Record what you play into 16 loops, then edit it in a
  step grid and piano roll. Note repeat, auto-repeating pads, quantize.
- **Play instruments.** Piano, e-piano, violin, cello, lead, bass, organ, pluck, bells and
  pads on the pads, in any key and scale, with chords.
- **Perform** with the touch strip: filter sweeps, delay and reverb throws,
  flanger, crush, beat repeat, gate, pitch bend.
- **Mix** in an FL Studio style mixer with 16 inserts and six real effects
  from [Padisah FX](https://github.com/Batushn/padisah-fx): saturator, EQ,
  compressor, limiter, delay and reverb, each with factory presets.
- **MIDI controller** for any DAW, with lights the DAW can control.
- **Macro pad**: every pad and button types a key or shortcut.
- **Make it yours.** Themes for the pad colours, hit effects, idle and boot
  animations, shared as plain TOML. Kits are shared through GitHub and can't
  carry malware.

## A look around

**Studio.** Your loops are notes you can edit: a step grid for drums, a
piano roll for instruments and a waveform editor that trims, reverses and
chops samples onto pads.

<p align="center"><img src="docs/media/studio.webp" alt="The Studio's step grid with the playhead running" width="760"></p>

**Mixer (F9).** A master and 16 inserts with faders, pan, meters and 8
effect slots each. Effects open as their own poster, mascot included: here,
Puff the cloud from Padisah Reverb, calling out with the beat.

<p align="center"><img src="docs/media/mixer.webp" alt="The mixer with Padisah Reverb on the master" width="760"></p>

<table>
  <tr>
    <td><img src="docs/media/mixsat.png" alt="Padisah Saturator in the mixer"></td>
    <td><img src="docs/media/kits.png" alt="Browsing kits"></td>
  </tr>
  <tr>
    <td align="center"><sub>Pep the habanero heats up with the Saturator's drive</sub></td>
    <td align="center"><sub>Kits as banner tiles; community kits come from GitHub</sub></td>
  </tr>
  <tr>
    <td><img src="docs/media/theme.png" alt="The theme editor"></td>
    <td><img src="docs/media/app.png" alt="The Pads tab"></td>
  </tr>
  <tr>
    <td align="center"><sub>Themes: pad colours, hit effects, idle and boot animations</sub></td>
    <td align="center"><sub>The Pads tab: touch strip, instruments, pad settings</sub></td>
  </tr>
</table>

## Supported hardware

| Controller | Status |
|---|---|
| Maschine Mikro MK3 | ✅ Supported (pads, buttons, encoder, touch strip, all LEDs, display) |
| Maschine MK3, Maschine+, Jam, Studio, Mikro MK2, MK2, MK1 | 🔍 Detected but not supported yet. **[Help add it](CONTRIBUTING.md#adding-a-new-controller)**, it takes one capture from your device |

Each device is one module in [`crates/padisah-hw/src/devices`](crates/padisah-hw/src/devices).
The app only talks to the `Controller` trait, so a new device works in every mode right away.

## Install

### Download

| | |
| --- | --- |
| **Linux** (x86_64) | [padisah-linux-x86_64.zip](https://github.com/Batushn/padisah/releases/latest/download/padisah-linux-x86_64.zip) |
| **Windows** (x64) | [padisah-windows-x86_64.zip](https://github.com/Batushn/padisah/releases/latest/download/padisah-windows-x86_64.zip) |
| **macOS** (Apple Silicon) | [padisah-macos-arm64.zip](https://github.com/Batushn/padisah/releases/latest/download/padisah-macos-arm64.zip) |

- **Linux:** unzip it and run `bash install.sh` in the folder; it installs
  Padisah, an app menu entry and the udev rules (asks for sudo once).
  Replug the controller afterwards.
- **Windows:** unzip and run `padisah.exe`.
- **macOS:** the build is unsigned: right-click → *Open* the first time.

All versions are on the [releases page](https://github.com/Batushn/padisah/releases).
The same effects are also available as CLAP and VST3 plugins for your DAW:
[Padisah FX](https://github.com/Batushn/padisah-fx#install).

### Build from source
```bash
# Rust: https://rustup.rs
git clone https://github.com/Batushn/padisah && cd padisah
cargo run --release
```
On Linux you need the ALSA, udev and PipeWire development headers and clang to build (`libasound2-dev libudev-dev libpipewire-0.3-dev libclang-dev` on Debian/Ubuntu; `alsa-lib`, `systemd-libs`, `pipewire` and `clang` on Arch).

### Platform notes

**Linux:** install the udev rules once so Padisah can reach the controller and create the virtual keyboard:
```bash
./scripts/install-linux.sh        # builds, installs to ~/.local, adds udev rules + app menu entry
```
or by hand: `sudo cp udev/70-padisah.rules /etc/udev/rules.d/ && sudo udevadm control --reload-rules && sudo udevadm trigger`, then replug the controller.
MIDI mode creates the ALSA ports **Padisah** (output) and **Padisah Feedback** (input). With PipeWire they show up in JACK apps too.

**Windows:** quit Native Instruments' background services (*NIHardwareAgent*) if they hold the device. Windows has no virtual MIDI ports, so for MIDI mode install [loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html), create a port and pick it under **MIDI → Output port**.

**macOS:** MIDI ports are created automatically. Keys mode needs permission under *System Settings → Privacy & Security → Accessibility*, and reading the controller may need *Input Monitoring*.

## Using it

Hold the **Logo button** (the one labelled *Maschine*) and press **pad 1 / 2 / 3** to switch between Sampler, MIDI and Keys, or use the buttons at the top of the app.

### Sampler controls
| Control | Action |
|---|---|
| Pads | Play, velocity sensitive |
| **Browse** | Open or close the browser (turning the wheel also opens it) |
| **Sampling** | Arm recording, hit a pad to record into it, hit it again (or *Sampling*) to stop. The recording is trimmed, normalised, saved to `Library/Recordings` and assigned to that pad |
| **Scene** + pad 1–8, or ◀ ▶ | Switch group A–H |
| **Erase** + pad | Clear the pad |
| **Mute** + pad | Mute or unmute the pad |
| **Select** + pad | Select the pad without playing it |
| **Note Repeat** + pads | Repeat at the tempo. Touch strip sets the rate (1/4 … 1/32T), pad pressure sets the velocity |
| **Pitch** | Touch strip bends the pitch and springs back (±2 semitones, hold *Shift* for ±12) |
| **Mod** | Touch strip sets vibrato depth, like a mod wheel |
| **Perform** | Touch strip plays the selected effect: Filter (left low-pass, right high-pass), Delay, Reverb, Flanger, Crush, Roll (beat repeat), Gate. **Shift + Perform** picks the next effect |
| **Notes** | Pads play an instrument (Piano, Strings, Lead, Bass, Organ, Pluck, Bells, Pad); ◀ ▶ change the octave; the strip slides held notes, or plays by itself like a ribbon when no pad is held. **Shift + Notes** picks the next instrument. Strings, Lead and Bass glide between notes |
| Wheel (encoder) | Browse the list shown on the left of the app (samples or kits); the app follows along. *Shift* + wheel jumps a folder. **Press** previews the sample or loads the kit; **hit a pad** to assign the selected sample. Closes after 10 s without use |
| **Volume** + wheel | Master volume (*Shift* + Volume: selected pad volume) |
| **Pitch** / **Swing** + wheel | Tune / pan of the selected pad (hold *Shift* for fine steps) |
| **Pitch** + press the wheel | Pitch mode of the selected pad: *Resample* (higher also plays faster and shorter, like a record) or *Stretch* (only the pitch changes, the length stays) |
| **Tempo** + encoder, **Tap** | Set the BPM |
| **Auto** + pad | The pad repeats by itself on the beat grid until you press it with *Auto* again. Hitting a repeating pad without *Auto* makes it one step faster. **Auto + wheel** picks the interval for the next pad (2 bars, 1 bar, 2 beats, 1 beat, 1/8, 1/16). *Shift + Auto* turns them all off |
| **Group** | Looper view on or off: the 16 pads become 16 loops. Tap a pad to select its loop, tap it again to start or stop recording into it. Hold *Group* and tap a pad to use it like a shift key. Colours: green = playing, blue = stopped, white = selected and empty, red breathing = recording |
| **Mute / Solo / Erase / Duplicate** + loop | In the looper view: stop or start a loop, play it alone, clear it, copy the selected loop onto it |
| **Rec** | Record what you play into the selected loop. The first hit starts the loop; keep playing to overdub. Press *Rec* again to stop recording, the loops keep playing |
| **Play** / **Restart** / **Stop** | Start the loops from the top or stop them; jump back to beat one; stop the loops, the auto repeats and all sounds |
| **Events** | Undo the last recording (or clear) |
| **Variation** | Quantize the selected loop to the Step grid |
| **Pattern** | Double the loop length (the second half repeats the first). *Shift + Rec*, or the wheel in the looper view, picks 1, 2, 4, 8 or 16 bars |
| **Lock** | Record everything you hear (pads, loops, effects) into `Library/Takes` as a WAV file; press again to stop |
| **Follow** | Metronome on or off |
| **Fixed Vel** | Every pad hit at full velocity |
| **Solo** / **Duplicate** + pad | Play a pad alone; copy the selected pad onto another |

While the loops run, the touch strip shows the loop: one block per bar and a white playhead (red while recording). The display shows the current bar.

### Studio
The loops you record are ordinary notes, saved with your session, and the **Studio** tab of the app edits them:

- **Loops**: select, stop, clear, undo, quantize, double, set the length.
- **Pattern**: a step grid for the pads of a group (click or drag to draw notes, click a note to erase it, right-click to change its velocity) and a piano roll for instrument notes. The playhead follows the controller, and what you draw plays at once.
- **Sample**: the waveform of the selected pad. Drag to select a part, then *Trim*, *Reverse* or *Normalize*; or **chop** it into 4, 8 or 16 equal slices, or at its hits, straight onto the pads of a group. Edits are written as new files (`Library/Edits`, `Library/Chops`); the original is never changed.
- **Export**: render the loops to a WAV file, or record a take of your live performance.
- **Mixer** (*F9*): a master track and 16 inserts, FL Studio style, each with a fader, pan, mute/solo, level meter and 8 effect slots. Each pad group plays on its own insert (A on 1, B on 2, …, instruments on 9); change that under *Routing*, or right-click a pad → *Mixer track* to send a single pad elsewhere. Slots take [Padisah FX](https://github.com/Batushn/padisah-fx) effects (Saturator, EQ, Compressor, Limiter, Delay and Reverb): add one, turn it on or off, reorder it, and edit it right there, on the same poster with the same mascot as the plugin. The `‹ name ›` at the top of the poster loads the factory presets or your own; type a name in its list to save the slot's sound (the plugins see it too). Effect latency is compensated, so tracks never drift, and exports sound the same as playback.

The transport (play, record, tempo, metronome, loop position) is always in the top bar.

In the app, drag samples from the library (or straight from your file manager)
onto pads, and use *Save kit / Load kit* to keep groups as reusable kits. Drag a
pad onto another to swap them (their loop notes follow), hold *Ctrl* to copy
instead, or drop it on a group letter to copy it into that group. Right-click a
pad for copy, cut, paste, duplicate, copy to group, tune and pitch mode; the
selected pad also takes *Ctrl+C / X / V / D*, *Delete* and *Ctrl+Z*. Twenty-five **[factory kits](kits/README.md)** ship with the app
(trap, house, techno, drum & bass, six lo-fi and boom bap kits, synthwave, phonk, drill, garage,
dubstep, reggaeton, dub, electro, cinematic, acoustic, hand percussion and two
chop kits). The first eight are loaded into groups A–H on first run, so the
pads make sound straight away; the rest are under Browse. They are CC0: use them in anything.

### MIDI controls
Pads send notes (pad 1 = note 36, rising left to right, then upwards) on channel 1, with poly aftertouch.
Buttons send CC `20 + button number` (127 when pressed, 0 when released) on channel 16; the full table is in the app.
**◀ ▶** change the octave, **Fixed Vel** toggles fixed velocity. Encoder → CC 70 (relative: 65 = +1, 63 = −1), touch strip → CC 1 or pitch bend.

LED feedback: send a CC on the control channel to light a button (1–63 dim, 64–127 bright), or a note on the pad channel to colour a pad (velocity picks the colour).

### Keys controls
Set a key or shortcut for each pad, button and encoder direction in the **Keys** tab. Keys stay down while you hold the pad, so games and DAW shortcuts work.
Default layout: pads = `z x c v / a s d f / q w e r / 1 2 3 4`, Play = space, encoder = volume.

## Kits and Browse
A kit is a folder with a `kit.toml`, its samples and an optional banner image. It carries the pad settings **and the pad colours**, so the lights travel with the sounds.

**Browse** (left panel) shows your installed kits and the community kits as banner tiles; click one to load it into the current group. There is no server behind it: the app asks GitHub for public repositories tagged with the topic [`padisah-kit`](https://github.com/topics/padisah-kit) and installs kits straight from their authors' repositories. Padisah does not host, review or endorse kits; each author declares the licence and is responsible for what they publish. To report a kit, use GitHub's report function on its repository.

To publish a kit: **Browse → Share kit → Export kit folder**, upload the contents of that folder to a public GitHub repository, and add the topic `padisah-kit`.

### Kits cannot carry malware
Installing a kit never copies the author's files to your disk:

- Only `kit.toml`, the samples it names and the banner are read. Scripts, executables, links and anything else in the repository are ignored.
- Every sample is **decoded and re-written as a new WAV file**; the banner is decoded and re-written as a new PNG. A file that is not real audio or a real image is rejected, and anything hidden inside a file is dropped.
- The manifest is reduced to known fields and re-written. A kit can set sounds, pad parameters, colours and descriptive text. It cannot contain key mappings, commands, links to fetch or code.
- File names on disk are generated by the app; paths that leave the kit folder are rejected; sizes and durations are capped (25 MB / 120 s per sample, 120 MB per kit, 3 MB banner).
- Decoders are memory-safe Rust and run behind a panic guard.

These rules are covered by tests in [`kit.rs`](crates/padisah/src/kit.rs) (disguised executables, appended payloads, path escapes, symlinks).

```toml
name = "Dusty Drums"
author = "you"
license = "CC0-1.0"
description = "Lo-fi drum kit"
tags = ["drums", "lofi"]
color = "#00e5ff"            # default pad colour
banner = "banner.png"        # optional, PNG or JPEG, about 1280x460

[[pads]]
pad = 1                      # 1 = bottom-left
sample = "samples/kick.wav"
choke = 0
color = "#ff2bd6"            # optional per-pad colour
```

## Themes
Pick or edit a theme in the **Theme** tab; changes show on the controller right away. *Save theme* writes a TOML file to your config folder (`~/.config/padisah/themes/` on Linux, `%APPDATA%\padisah\themes\` on Windows, `~/Library/Application Support/padisah/themes/` on macOS):

```toml
name = "Sunset"
accent = "#ff5e3a"
accent2 = "#ffcc00"
group_colors = ["#ff5e3a", "#ff9500", "#ffcc00", "#ff2d55", "#af52de", "#5856d6", "#34c759", "#5ac8fa"]
midi_color = "#af52de"
keys_color = "#5ac8fa"
hit_style = "bright"        # bright | white | accent
idle_level = 0.35
empty_level = 0.0
hit_decay_ms = 260
ripple = true
idle_animation = "wave"     # none | breathe | wave | rainbow | sparkle
idle_after_s = 45
boot_animation = "cube"     # none | cube | sweep | rainbow
boot_text = "SUNSET"
```
Built-in themes: **Padisah** (white pads, volt-green hits), **Neon**, **Ocean**, **Ultraviolet**, **Mono**.

## Project layout
```
crates/padisah-hw   hardware drivers: Controller trait, device modules, display canvas, hid-dump tool
crates/padisah      the app: engine, audio, looper, mixer, MIDI, keys, themes, kits, GUI
kits/               the twenty-five factory kits (CC0), embedded in the app at build time
tools/kitgen/       the Python sound design code that renders the factory kits
udev/               Linux permission rules
packaging/          desktop entry and icon
legacy/             the original minimal Python MIDI driver for the Mikro MK3
```

The effects come from [Padisah FX](https://github.com/Batushn/padisah-fx) as
git dependencies. To work on both at once, clone them side by side and add a
`[patch."https://github.com/Batushn/padisah-fx"]` section pointing at your
local copy.

## Roadmap
- [x] Sampler, looper, step grid and piano roll, sample editor
- [x] Mixer with Padisah FX effects (Saturator, Reverb)
- [x] More effects: EQ, compressor, limiter, delay, and presets
- [ ] Arrangement (song) mode and multi-level undo
- [ ] More controllers: Maschine MK3 (colour displays), Mikro MK2, MK2, Jam, Studio, Maschine+
- [ ] Translations of the app (Türkçe first)

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md); adding a
controller starts with one capture from your device.

---

## Türkçe

**Padisah**, Native Instruments Maschine cihazlarını orijinal yazılıma gerek kalmadan tek başına bir enstrümana çeviren açık kaynaklı bir uygulama. Linux, Windows ve macOS'ta çalışır, MIT lisanslıdır ve şu an beta aşamasındadır.

- **Sampler:** Ses kartından doğrudan pada sample alma, 25 hazır kit, 8 grup × 16 pad, note repeat, touch strip ile efektler.
- **Looper ve Studio:** Çaldıklarını 16 loop'a kaydet, step grid ve piano roll'da düzenle, sample'ları kes ve padlere böl.
- **Mixer:** FL Studio tarzı 16 kanal; her kanalda [Padisah FX](https://github.com/Batushn/padisah-fx) efektleri (Saturator, EQ, Compressor, Limiter, Delay, Reverb), maskotları ve hazır presetleriyle birlikte.
- **MIDI:** Cihazı DAW'ın için tam bir MIDI kontrolcüye çevirir, ışıklar DAW'dan da yönetilebilir.
- **Keys:** Padleri ve tuşları klavye kısayollarına atar.

Renkler, animasyonlar ve açılış ekranı tema dosyalarıyla özelleştirilebilir. Modlar arasında geçmek için **Logo** (Maschine) tuşunu basılı tutup 1, 2 ya da 3. pada bas.

Kurulum (Linux): `./scripts/install-linux.sh`

## License
MIT. See [LICENSE](LICENSE). The factory kits are CC0.

Fonts in `assets/fonts` (Instrument Sans, Martian Mono) are licensed under the SIL Open Font License; see the OFL files next to them.
