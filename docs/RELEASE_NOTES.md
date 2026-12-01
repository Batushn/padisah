**First public beta.** Padisah turns a Maschine controller into a standalone instrument, without the original Maschine software. It's used every day on a Maschine Mikro MK3, but it's young: expect rough edges, and back up your sessions (`~/.config/padisah` on Linux).

### What's in it
- **Sampler** with 25 free factory kits, loaded into groups A–H on first run
- **Looper**, step grid, piano roll and a sample editor (trim, reverse, chop to pads)
- **Instruments** on the pads, in any key and scale, with chords
- **Touch strip** performance effects: filter, delay, reverb, flanger, crush, beat repeat, gate
- **Mixer (F9)**: 16 inserts, with [Padisah FX](https://github.com/Batushn/padisah-fx) Saturator and Reverb, each on its poster with its mascot
- **MIDI controller** and **macro pad** modes, themes, safe community kits from GitHub

### Install
Download the zip for your system below and unzip it.

- **Linux:** run `./install.sh` from the folder. It installs Padisah to `~/.local/bin`, adds an app menu entry and installs the udev rules so the controller can be reached (asks for sudo once). Replug the controller afterwards.
- **Windows:** run `padisah.exe`. Quit Native Instruments' background services (*NIHardwareAgent*) if they hold the device. For MIDI mode, install [loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html).
- **macOS (Apple Silicon):** the build is unsigned. Right-click `padisah` → *Open* the first time, or allow it under *System Settings → Privacy & Security*. Keys mode needs *Accessibility*, reading the controller may need *Input Monitoring*.

### Hardware
Maschine Mikro MK3 is supported. Other Maschine models are detected but not supported yet; [one capture from your device](https://github.com/Batushn/padisah/blob/main/CONTRIBUTING.md#adding-a-new-controller) helps add it.

Found a bug or have an idea? [Open an issue](https://github.com/Batushn/padisah/issues).
