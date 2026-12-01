# Maschine Mikro MK3 — HID protocol

USB `17cc:1700`, a single vendor-defined HID interface (usage page `0xff01`).
Verified on hardware with `hid-dump`.

## Input report `0x01` — buttons, encoder, touch strip (14 bytes)

| Byte | Content |
|---|---|
| 0 | `0x01` |
| 1–6 | Button bitfield, bit *n* = button *n* (see table) |
| 7 | Low nibble: encoder position 0–15, wraps around (one step per detent) |
| 8–9 | Little-endian counter (changes while the strip is touched) |
| 10–11 | Touch strip position, little-endian, 1–200; 0 = not touched |
| 12–13 | Unused |

Button numbers: 0 Maschine (logo), 1 Star, 2 Browse, 3 Volume, 4 Swing, 5 Tempo,
6 Plugin, 7 Sampling, 8 Left, 9 Right, 10 Pitch, 11 Mod, 12 Perform, 13 Notes,
14 Group, 15 Auto, 16 Lock, 17 Note Repeat, 18 Restart, 19 Erase, 20 Tap,
21 Follow, 22 Play, 23 Rec, 24 Stop, 25 Shift, 26 Fixed Vel, 27 Pad Mode,
28 Keyboard, 29 Chords, 30 Step, 31 Scene, 32 Pattern, 33 Events,
34 Variation, 35 Duplicate, 36 Select, 37 Solo, 38 Mute, 39 Encoder press,
40 Encoder touch.

## Input report `0x02` — pads (64 bytes)

Up to 21 events of 3 bytes after the report id, terminated by an all-zero
entry:

```
[pad] [type << 4 | value >> 8] [value & 0xff]
```

- `pad`: 0–15, **0 = top-left**, row-major (so Maschine's "pad 1", bottom-left, is 12).
- `type`: `0x1` hit (value = 12-bit velocity) and `0x3` its release;
  `0x0` slow press (sent instead of a hit when the pad is pressed slowly; the
  value is about the trigger threshold, ~220-330) and `0x2` its release;
  `0x4` pressure (every ~20 ms while it changes, also once before a hit).
- `value`: 0–4095.

## Output report `0x80` — LEDs (81 bytes)

| Bytes after id | Content |
|---|---|
| 0–38 | Button LEDs, same numbering as the bitfield. `0x00` off, `0x7c` dim, `0x7e` normal, `0x7f` bright |
| 39–54 | Pad LEDs, hardware pad order: `hue << 2 \| brightness` |
| 55–79 | Touch strip LEDs (25), same colour codes as the pads (verified on hardware) |

Pad hues 1–17: red, orange, light orange, warm yellow, yellow, lime, green,
mint, cyan, turquoise, blue, plum, violet, purple, magenta, fuchsia, white.
Brightness 0–3 (dim … bright). `0` = off.

## Output report `0xE0` — display

128 × 32 pixels, 1 bit per pixel, sent as two packets:

```
E0 00 00 00 00 80 00 02 00 + 256 bytes   (rows 0–15)
E0 00 00 02 00 80 00 02 00 + 256 bytes   (rows 16–31)
```

The 512-byte buffer is 4 bands of 8 rows × 128 columns. Byte `band * 128 + x`
holds rows `band*8 … band*8+7` of column `x` (bit 0 = top). **A 0 bit lights
the pixel.**

## Credits

Initial protocol notes from [r00tman/maschine-mikro-mk3-driver](https://github.com/r00tman/maschine-mikro-mk3-driver) (MIT).
