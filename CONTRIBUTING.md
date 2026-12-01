# Contributing to Padisah

Thanks for helping! Bug reports, themes, translations and code are all welcome.

## Development

```bash
cargo run              # debug build of the app
cargo test --workspace # unit tests
cargo clippy --workspace
```

`RUST_LOG=debug cargo run` shows more logging. `padisah --headless` runs the
controller without a window, which is handy when you work on a driver.

### Where things live

| Path | What |
|---|---|
| `crates/padisah-hw/src/lib.rs` | `Controller` trait, `Button`, `InputEvent`, `Rgb`, device registry (`KNOWN_DEVICES`) |
| `crates/padisah-hw/src/devices/` | One module per controller |
| `crates/padisah-hw/src/canvas.rs` | Display framebuffer + 5×7 font |
| `crates/padisah/src/engine.rs` | Modes, button logic, light rendering, animations, display layout |
| `crates/padisah/src/audio.rs` | Decoding, real-time sampler voices, recording |
| `crates/padisah/src/midi.rs`, `keys.rs` | MIDI ports, keyboard emulation |
| `crates/padisah/src/theme.rs` | Built-in themes and theme files |
| `crates/padisah/src/gui.rs` | Desktop app |

## Adding a new controller

Everything above the driver is device-independent, so supporting a new
Maschine model means implementing one trait.

1. **Capture the protocol.** Plug the device in and run
   ```bash
   cargo run -p padisah-hw --example hid-dump -- <product id in hex>
   ```
   It prints the HID report descriptor and every input report. Press each
   pad, button and knob one at a time and note which bytes change. Even if you
   can't write the driver, opening an issue with this output helps a lot.
2. **Write the driver** in `crates/padisah-hw/src/devices/<model>.rs`.
   [`mikro_mk3.rs`](crates/padisah-hw/src/devices/mikro_mk3.rs) is a complete,
   small example:
   - `poll()` turns HID reports into `InputEvent`s (pads numbered 0–15 from the
     bottom-left, velocity and pressure 0..1, encoder deltas, strip 0..1).
   - `set_pad`, `set_button` and `set_strip` store LED state; `flush()` sends
     it only when something changed.
   - `canvas()` exposes the display, if there is one.
3. **Register it** in `KNOWN_DEVICES` in `crates/padisah-hw/src/lib.rs` with
   `Support::Supported` and your `open` function.
4. Document the protocol in `docs/devices/<model>.md`.

Output reports (LEDs, displays) usually can't be seen in a capture. Look at
the report descriptor for output/feature report ids and sizes, then try
writing patterns. Existing open-source projects for these devices are useful
references, but check their licence before copying code.

## Themes

Make a theme in the app's Theme tab and share the `.toml` file from your
config folder. To add it as a built-in theme, add it to `builtin_themes()` in
`crates/padisah/src/theme.rs`.

## Code style

- `cargo fmt` and `cargo clippy` clean.
- The audio callback must never block or allocate: talk to it via `AudioCmd`.
- Keep the engine thread responsive. Load files on the loader thread
  (`SampleCache`).
