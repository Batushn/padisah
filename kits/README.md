# Factory kits

The twenty-five kits that ship inside Padisah. They are embedded in the app at build
time, written to `Library/Kits/padisah--<name>` on first run, and loaded into
groups A–H of a new session (the other seventeen are under **Browse**).

| Kit | Style | BPM | What is in it |
|---|---|---|---|
| Vault | Trap | 140 | tight kick, three 808s in F (long, punch, glide), bell, choir, riser |
| Club | House | 124 | round kick, 909 style snare and hats, FM piano chords, organ bass |
| Concrete | Techno | 134 | kick with rumble, dark clap, metal, rave stab, acid note |
| Breakline | Drum & Bass | 174 | short kick, layered snare, live hats, reese and sub in F |
| Dust | Boom Bap / Lo-fi | 86 | real drums through a 12-bit sampler and tape, vinyl, jazz chords |
| Neon Drive | Synthwave | 104 | gated snare and toms, cowbell, bass, brass, arp in E minor |
| Memphis | Phonk | 130 | clipped 808 in C#, gritty drums, four tuned cowbells |
| Live Room | Acoustic | 112 | a recorded drum kit: close microphones, overheads and room |
| Tropic | Afro / Latin | 112 | congas, bongo, clave, cowbell, shaker, log drum bass |
| Saray | Oriental | 100 | darbuka, bendir, davul, def, zil |
| Crate | Soul Chops | 86 | **chop kit**: a dusty soul record (piano, sax, vibes, bass) in 8 slices, 2 stabs, 6 drums |
| Riviera | Disco Chops | 122 | **chop kit**: a disco groove in 8 slices plus 4 filtered bars, 4 drums |
| Sliders | Drill | 142 | sliding 808s in C#, counter snare, hat roll, dark piano |
| Two Step | UK Garage | 132 | tight swung drums, organ bass, chord and voice stabs |
| Perreo | Reggaeton | 95 | dembow kick and rim snare, timbal, hand percussion, airhorn |
| Circuit | Electro | 118 | the classic analogue drum machine set, fully synthesised |
| Wobble | Dubstep | 140 | heavy kick and snare, four wobble basses, growl, sub drop, siren |
| Roots | Dub / Reggae | 75 | one drop drums into spring reverb, organ and piano skank, dub siren |
| Titan | Cinematic | 100 | timpani, concert bass drum, gong, anvil, cymbal swells, braam |
| Pixel | Hyperpop / Glitch | 160 | crushed kick, zaps, chiptune coin and arp, supersaw chord |
| Attic | Jazz Lo-fi | 80 | Dust style: soft drums, grand piano chords and lick in F, vinyl |
| Drizzle | Chillhop | 74 | Dust style: cajon and muted drums, harp chords, kalimba lick, rain |
| Smoke | Boom Bap | 92 | Dust style, harder: knocking kick, rimshot snare, horn stabs, dark piano |
| Cassette | Tape Lo-fi | 84 | Dust style, more worn: wobbling FM keys, marimba, glockenspiel, tape hiss |
| Velvet | Neo-Soul | 90 | Dust style, cleaner: fat snare, FM keys, clav and vibraphone |

The drum kits use the same layout: pads 1–4 kick, snare, clap, rim; 5–8 hats,
percussion, cymbal; 9–12 toms, percussion or bass; 13–16 melodic one-shots
and effects. Hats share choke group 1, basses share choke group 2.

The two chop kits (Crate, Riviera) are built like a sampled record: a short
piece of music is composed and recorded by `tools/kitgen`, processed, and cut
into slices. The slices share choke group 3, so each one cuts the previous,
and play in order from pad 9 to pad 16.

## Licence and sources

All kits are **CC0-1.0** (public domain): use them in anything, no credit needed.

- Electronic drums, basses, synths and effects are synthesised by
  [`tools/kitgen`](../tools/kitgen).
- Acoustic drums come from [Virtuosity Drums](https://github.com/sfzinstruments/virtuosity_drums)
  by Versilian Studios (CC0).
- Percussion, piano, harp, saxophone, vibraphone, kalimba, timpani and FM keys come from the
  [Versilian Community Sample Library](https://github.com/sgossner/VCSL) (CC0).

Thank you to Versilian Studios for putting these recordings in the public domain.

## Rebuilding

```bash
cd tools/kitgen
uv venv && uv pip install numpy scipy soundfile pillow
.venv/bin/python fetch.py              # downloads the CC0 recordings (about 230 MB) into ./cache
.venv/bin/python build.py              # writes ../../kits
.venv/bin/python build.py vault --demos /tmp/demos   # one kit, plus a demo loop to listen to
```

After changing the kits, bump `VERSION` in `crates/padisah/src/factory.rs` so
existing installs pick up the new files.
