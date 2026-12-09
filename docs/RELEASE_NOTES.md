**The mixer grows up.** Six [Padisah FX](https://github.com/Batushn/padisah-fx) effects in every slot, each on its poster with its mascot, now with presets. Still beta: back up your sessions (`~/.config/padisah` on Linux).

### Download

| | |
| --- | --- |
| **Linux** (x86_64) | [padisah-linux-x86_64.zip](https://github.com/Batushn/padisah/releases/latest/download/padisah-linux-x86_64.zip) |
| **Windows** (x64) | [padisah-windows-x86_64.zip](https://github.com/Batushn/padisah/releases/latest/download/padisah-windows-x86_64.zip) |
| **macOS** (Apple Silicon) | [padisah-macos-arm64.zip](https://github.com/Batushn/padisah/releases/latest/download/padisah-macos-arm64.zip) |

Want the same effects in your DAW? Get them as CLAP and VST3 from [Padisah FX](https://github.com/Batushn/padisah-fx/releases/latest).

### New in this release
- **Four new mixer effects** from Padisah FX: **Delay** (Loop the snail), **Compressor** (Squeeze the accordion), **EQ** (Trill the songbird) and **Limiter** (Brick the brick), next to Saturator and Reverb.
- **Presets** on every effect poster: factory presets grouped by use, and your own. Type a name in the list to save a slot's sound; the Padisah FX plugins see it too, and the other way round.
- The posters are built around the mascots and react to what each effect does.

### Install
- **Linux:** unzip, then run `bash install.sh` in the folder. It installs Padisah to `~/.local/bin`, adds an app menu entry and installs the udev rules so the controller can be reached (asks for sudo once). Replug the controller afterwards.
- **Windows:** run `padisah.exe`. Quit Native Instruments' background services (*NIHardwareAgent*) if they hold the device. For MIDI mode, install [loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html).
- **macOS (Apple Silicon):** the build is unsigned. Right-click `padisah` → *Open* the first time, or allow it under *System Settings → Privacy & Security*. Keys mode needs *Accessibility*, reading the controller may need *Input Monitoring*.

### Hardware
Maschine Mikro MK3 is supported. Other Maschine models are detected but not supported yet; [one capture from your device](https://github.com/Batushn/padisah/blob/main/CONTRIBUTING.md#adding-a-new-controller) helps add it.

Found a bug or have an idea? [Open an issue](https://github.com/Batushn/padisah/issues).
