"""Second set of factory kits. Two of them (Crate, Riviera) are chop kits:
a short piece of music is composed and recorded here, then cut into slices
that sit on the pads next to a handful of drums."""

from functools import lru_cache

from dsp import *  # noqa: F403
from kits import Kit, Pad, crash_src, dusty, fin, fm, fmpiano, real_claps, reverse, ride_src, stab, vibes

PC = {"C": 0, "C#": 1, "D": 2, "D#": 3, "E": 4, "F": 5, "F#": 6, "G": 7, "G#": 8, "A": 9, "A#": 10, "B": 11}


def named(pattern, names, octave_shift=0):
    """(file fragment, midi) pairs from note names such as "F#3"."""
    out = []
    for n in names:
        note, octv = n.rstrip("0123456789-"), int(n[len(n.rstrip("0123456789-")):])
        out.append((pattern.format(n), 12 * (octv + 1) + PC[note] + octave_shift))
    return out


@lru_cache(None)
def piano():
    return Sampled(named("GPiano_sus_{}_v3", ("C1", "C2", "E2", "G#2", "C3", "E3", "G#3", "C4", "E4", "G#4", "C5"), 12))


@lru_cache(None)
def harp():
    return Sampled(named("KSHarp_{}_mf1", ("D2", "A2", "E3", "G3", "B3", "D4", "F4", "A4", "C5", "E5", "G5")))


@lru_cache(None)
def sax():
    return Sampled(named("BrettTenor_NV_Main_{}_vl2", ("C3", "D3", "E3", "F#3", "G#3", "A#3", "C4", "D4", "E4"), 12))


@lru_cache(None)
def sax_stac():
    return Sampled([(f"BrettTenor_Staccato_Main_{f}", m) for f, m in (
        ("C3_vl2_rr4", 60), ("D3_vl2_rr5", 62), ("E3_vl2_rr3", 64), ("F#3_vl2_rr6", 66),
        ("G#3_vl2_rr1", 68), ("A#3_vl2_rr4", 70), ("C4_vl2_rr3", 72), ("D4_vl2_rr2", 74))])


@lru_cache(None)
def clav():
    return Sampled(named("Clavisynth_{}_vl2", ("C1", "E1", "G#1", "C2", "E2", "G#2", "C3", "E3", "G#3", "C4"), 24))


@lru_cache(None)
def marimba():
    return Sampled(named("Marimba_hit_Outrigger_{}_med", ("C2", "G2", "F3", "C4", "G4", "B4"), 12))


@lru_cache(None)
def glock():
    return Sampled(named("glock_medium_{}_01", ("C5", "G5", "C6", "G6"), 12))


def seq(bpm, bars, events):
    """Place (beat, audio, gain) events on a timeline of `bars` 4/4 bars."""
    spb = 60 / bpm
    out = mix(*[(st(a), g, b * spb) for b, a, g in events])
    return fit(out, int(bars * 4 * spb * SR))


def chop(x, bpm, start, beats):
    spb = 60 / bpm
    a, b = int(start * spb * SR), int((start + beats) * spb * SR)
    return fade(x[a:b], out=0.012, inn=0.002)


def v(n, lowcut=35):
    return norm(vcsl(n, lowcut), 0)


def room(x, seed, decay=0.6, amount=0.12):
    return reverb(x, decay, amount, seed=seed)


# ================================================================ 11. CRATE (soul chops)
def crate():
    bpm = 86
    k = Kit("Crate", "Soul Chops", "Chop kit: a dusty soul record (piano, sax, vibes, bass) cut into eight slices, plus six drums.",
            ["chops", "soul", "boom bap", "sample"], bpm,
            {"kit": "#ffd60a", "k": "#ff2d55", "s": "#ffffff", "h": "#8e8e93", "p": "#30d158", "m": "#ffd60a", "f": "#00e5ff"},
            sources="VCSL grand piano/tenor sax/vibraphone, Virtuosity Drums")
    pn, sx, vb = piano(), sax(), vibes()
    # | Dm9 | G13 | Cmaj9 | A7b13 |
    bars = [(38, [53, 57, 60, 64]), (43, [53, 59, 64, 69]), (36, [52, 55, 59, 62]), (45, [55, 61, 65, 69])]
    ev = []
    for i, (root, voicing) in enumerate(bars):
        b = i * 4
        ev += [(b, pn.chord(voicing, 2.2, 0.018), 0.9), (b + 1.5, pn.chord(voicing, 0.5, 0.008), 0.55),
               (b + 2.5, pn.chord(voicing, 1.6, 0.02), 0.75)]
        bass = lambda m, d: lp(pn.note(m, d), 700, 4)  # noqa: E731
        ev += [(b, bass(root, 1.6), 1.5), (b + 2.5, bass(root, 0.5), 1.1), (b + 3.5, bass(root + 7, 0.45), 1.0)]
    melody = [(0.5, 69, 1.0), (1.5, 72, 0.5), (2, 74, 1.6), (4.5, 71, 1.0), (5.5, 69, 0.5), (6, 67, 1.6),
              (8.5, 64, 0.5), (9, 67, 0.5), (9.5, 71, 0.5), (10, 74, 1.9), (12.5, 73, 1.0), (13.5, 65, 0.5), (14, 64, 1.8)]
    spb = 60 / bpm
    for beat, m, d in melody:
        ev.append((beat, fade(sx.note(m, d * spb + 0.08), out=0.09, inn=0.012), 0.6))
    for j, m in enumerate((79, 76, 74, 71)):
        ev.append((7 + j * 0.25, vb.note(m, 1.2), 0.5))
    for j, m in enumerate((69, 73, 77, 81)):
        ev.append((15 + j * 0.25, vb.note(m, 1.0), 0.5))
    rec = seq(bpm, 4, ev)
    rec = reverb(norm(rec, -3), 0.9, 0.16, bright=5000, seed=201)[: len(rec)]
    rec = dusty(comp(rec, -20, 3, 0.02, 0.2), cutoff=5200, drive=1.7, seed=21)
    rec = norm(rec, -1) + fit(crackle(len(rec) / SR + 0.1, 22, 202), len(rec)) * 0.035
    slices = [chop(rec, bpm, i * 2, 2) for i in range(8)]
    sax_stab = dusty(norm(reverb(mix((sax_stac().note(69), 1.0), (sax_stac().note(62), 0.7)), 0.8, 0.25, seed=203), 0), cutoff=5500, seed=22)
    pno_stab = dusty(norm(reverb(pn.chord([50, 57, 60, 64, 65], 1.4, 0.01), 0.9, 0.2, seed=204), 0), cutoff=5000, seed=23)
    kk = dusty(semis(norm(mix((virt("kick", "kick_snon_vl3_rr2", kickmic=1.0, oh=0.5, room=0.9), 1.0),
                              (st(kick(0.35, f0=55, fp=115, tp=0.04, fc=300, decay=0.11, drive=1.3, click=0.0)), 0.25)), 0), -3),
               cutoff=4000, drive=2.2, seed=24)
    sn = dusty(semis(comp(norm(virt("snare", "snare_center_vl28", snaremic=1.0, oh=0.9, room=1.1), 0), -18, 5, 0.008, 0.09), -2.5),
               cutoff=6500, drive=2.4, seed=25)
    ch = dusty(hp(norm(virt("hh", "hh_closed_vl4_rr1", snaremic=0.4, oh=1.0, room=0.5), 0), 2500), cutoff=7500, drive=1.3, seed=26)
    oh_ = dusty(hp(norm(virt("hh", "hh_open_vl3_rr1", snaremic=0.4, oh=1.0, room=0.5), 0), 2000), cutoff=7500, drive=1.3, seed=27)
    xs = dusty(norm(virt("snare", "snare_crossstick_vl16", snaremic=1.0, oh=0.5, room=1.0), 0), cutoff=5500, seed=28)
    shk = dusty(v("Mid_ShakerDouble_Down_rr1", 900), cutoff=7000, drive=1.2, seed=29)
    k.pads = [
        Pad(1, "Kick", fin(loud(kk, 2, -0.6), -0.6, 0.8), "k"),
        Pad(2, "Snare", fin(loud(sn, 4, -1), -1, 0.8), "s"),
        Pad(3, "Closed Hat", fin(ch, -7, 0.3), "h", 1),
        Pad(4, "Open Hat", fin(oh_, -7, 0.8, 0.25), "h", 1),
        Pad(5, "Side Stick", fin(xs, -4, 0.5), "p"),
        Pad(6, "Shaker", fin(shk, -8, 0.4), "p"),
        Pad(7, "Sax Stab", fin(sax_stab, -4, 1.4, 0.3), "f"),
        Pad(8, "Piano Stab", fin(pno_stab, -4, 2.0, 0.5), "f"),
    ] + [Pad(9 + i, f"Chop {i + 1}", s, "m", 3) for i, s in enumerate(slices)]
    k.swing = 0.14
    k.pattern = {1: "x......x..x.....x......x.x......", 2: "....x.......x.......x.......x...",
                 3: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.",
                 9: "x...............................", 10: "........x.......................",
                 11: "................x...............", 12: "........................x.......",
                 13: "", 14: "", 15: "", 16: ""}
    k.pattern2 = {1: k.pattern[1], 2: k.pattern[2], 3: k.pattern[3], 13: k.pattern[9], 14: k.pattern[10],
                  15: k.pattern[11], 16: k.pattern[12]}
    return k


# ================================================================ 12. RIVIERA (disco / french house chops)
def riviera():
    bpm = 122
    k = Kit("Riviera", "Disco Chops", "Chop kit: a disco groove (piano, clav, strings, bass, harp) in twelve slices, four of them filtered, plus four drums.",
            ["chops", "disco", "french house", "sample"], bpm,
            {"kit": "#ff2bd6", "k": "#2f6bff", "s": "#ffffff", "h": "#00e5ff", "p": "#30d158", "m": "#ff2bd6", "f": "#b026ff"},
            sources="VCSL grand piano/TX81Z clav/harp/glockenspiel, synth strings and bass")
    pn, cl, hpx = piano(), clav(), harp()
    # | Dmaj7 | E | C#m7 | F#m7 |
    bars = [(38, [57, 61, 64, 66]), (40, [56, 59, 64, 68]), (37, [56, 59, 64, 68]), (42, [57, 61, 64, 69])]
    ev = []
    for i, (root, voicing) in enumerate(bars):
        b = i * 4
        for e in range(8):  # octave bass on eighths
            m = root + (12 if e % 2 else 0)
            note = sat(fm(float(hz(m)), 0.22, 1.0, 2.2, 0.06, idx_floor=0.4, decay=0.12, hold=0.04), 1.6)
            ev.append((b + e * 0.5, note, 0.8))
        for off in (0.5, 1.5, 2.5, 3.5):  # piano on the off-beats
            ev.append((b + off, pn.chord(voicing, 0.42, 0.004), 0.55))
        for s16, idx in ((0, 0), (0.75, 2), (1.25, 1), (2, 3), (2.75, 2), (3.25, 1), (3.5, 3)):  # clav riff
            ev.append((b + s16, cl.note(voicing[idx] + 12, 0.16), 0.5))
        n = int(4 * 60 / bpm * SR)
        strings = stab([m + 12 for m in voicing], 4 * 60 / bpm, voices=7, detune=0.28, cut=(1800, 4200, 1.5), res=0.05,
                       amp=(0.12, 1.0, 0.85, 0.3), drive=1.0, seed=300 + i)
        ev.append((b, hp(strings[:n], 400), 0.3))
    for j, m in enumerate((61, 64, 66, 69, 73, 76, 78, 81)):  # harp run into the turnaround
        ev.append((15 + j * 0.125, hpx.note(m, 1.0), 0.6))
    for j, m in enumerate((88, 85, 81)):
        ev.append((7.5 + j * 0.25, glock().note(m, 0.8), 0.25))
    rec = seq(bpm, 4, ev)
    rec = reverb(norm(rec, -3), 1.0, 0.14, seed=301)[: len(rec)]
    t = np.arange(len(rec)) / SR
    pump = 1 - 0.3 * np.exp(-((t % (60 / bpm)) / 0.09))  # the kick ducking the record
    rec = (rec.T * pump).T
    rec = norm(tape(comp(rec, -18, 3, 0.01, 0.15), 11000, 1.5, seed=31, hiss=0.0008), -1)
    slices = [chop(rec, bpm, i * 2, 2) for i in range(8)]
    filt = [chop(peak(lp(rec, 900, 4), 800, 6, 2.0), bpm, i * 4, 4) for i in range(4)]
    kk = kick(0.5, f0=52, fp=140, tp=0.04, fc=800, tc=0.004, hold=0.035, decay=0.16, drive=1.6, click=0.25)
    cp = reverb(mix((st(clap(0.5, tail=0.09, centre=1200)), 0.8), (hp(real_claps(0.006, 13), 400), 0.7)), 0.8, 0.2, seed=302)
    ch = hat(0.08, 0.028, scale=1.4, lo=7000, hi=15000, noise=0.5, seed=41)
    oh_ = hat(0.4, 0.14, scale=1.4, lo=6500, hi=15000, noise=0.5, sustain=0.3, seed=41)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Clap", fin(loud(cp, 3), -2), "s"),
        Pad(3, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(4, "Open Hat", fin(oh_, -8), "h", 1),
    ] + [Pad(5 + i, f"Filter {i + 1}", s, "f", 3) for i, s in enumerate(filt)] \
      + [Pad(9 + i, f"Chop {i + 1}", s, "m", 3) for i, s in enumerate(slices)]
    k.pattern = {1: "x...x...x...x...x...x...x...x...", 2: "....x.......x.......x.......x...",
                 3: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 4: "..x...x...x...x...x...x...x...x.",
                 9: "x...............................", 10: "........x.......................",
                 11: "................x...............", 12: "........................x......."}
    k.pattern2 = {1: k.pattern[1], 2: k.pattern[2], 3: k.pattern[3], 4: k.pattern[4], 13: k.pattern[9],
                  14: k.pattern[10], 15: k.pattern[11], 16: k.pattern[12]}
    return k


# ================================================================ 13. SLIDERS (drill)
def sliders():
    k = Kit("Sliders", "Drill", "UK drill in C# minor: sliding 808s, sharp snare and counter snare, hat rolls, dark piano.",
            ["drill", "808", "uk"], 142,
            {"kit": "#2f6bff", "k": "#ff2d55", "s": "#ffffff", "h": "#2f6bff", "p": "#00e5ff", "m": "#b026ff", "f": "#8e8e93"},
            sources="synth, VCSL grand piano/claps, Virtuosity Drums")
    Cs = float(hz(37))
    kk = kick(0.35, f0=54, fp=150, tp=0.025, fc=1000, tc=0.003, hold=0.025, decay=0.1, drive=1.8, click=0.3)
    sn = snare(0.3, f1=230, f2=420, bend=1.4, tone_dec=0.045, tone=0.5, noise_dec=0.09, band=(1800, 12000), noise=1.0,
               sizzle=0.5, snap=0.8, drive=1.8, seed=71)
    sn = reverb(shelf(sn, 8000, 3), 0.4, 0.12, seed=401)
    cs_ = mix((virt("snare", "snare_rimshot_vl12", snaremic=1.0, oh=0.5, room=0.3), 1.0), (st(rim(0.1, 2100, 640)), 0.3))
    cs_ = hp(semis(cs_, 4), 350)
    cp = reverb(mix((st(clap(0.4, tail=0.06, centre=1500, bright=0.5)), 0.9), (hp(real_claps(0.005, 15), 600), 0.6)), 0.5, 0.15, seed=402)
    ch = hat(0.06, 0.018, scale=1.6, lo=8500, hi=16000, noise=0.25, seed=72)
    oh_ = hat(0.45, 0.15, scale=1.6, lo=8000, hi=16000, noise=0.3, sustain=0.25, seed=72)
    step = 60 / 142 / 6
    roll = mix(*[(ch, 0.5 + 0.5 * i / 5, i * step) for i in range(6)])
    b = lambda **kw: sub808(Cs, drive=2.6, blip=2.0, click=0.15, **kw)  # noqa: E731
    b_long = b(dur=2.2, decay=0.95)
    b_up = b(dur=1.8, decay=0.8, glide=(12, 0.22, 0.2))
    b_dn = sub808(Cs * 2, 1.8, decay=0.8, drive=2.6, blip=1.6, glide=(-12, 0.22, 0.25))
    b_5 = sub808(Cs * 2 ** (7 / 12), 1.6, decay=0.7, drive=2.6, blip=2.0, glide=(-7, 0.3, 0.2))
    pc = reverb(fm(1320, 0.15, ratio=2.4, index=2.5, idx_dec=0.02, decay=0.035), 0.5, 0.25, seed=403)
    pn = piano()
    dark = reverb(lp(pn.chord([37, 49, 56, 59, 64], 2.6, 0.012), 3500), 2.4, 0.4, bright=4500, seed=404)
    hit = reverb(lp(pn.chord([61, 64, 68], 0.8, 0.0), 5000), 1.6, 0.35, seed=405)
    rev = reverse(dark, 1.8)
    ch_ = reverb(lp(choir([49, 52, 56], 1.2, "oo"), 3000), 2.4, 0.45, seed=406)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 4, -1), -1), "s"),
        Pad(3, "Counter Snare", fin(loud(cs_, 3), -2, 0.5), "s"),
        Pad(4, "Clap", fin(loud(cp, 3), -2), "s"),
        Pad(5, "Closed Hat", fin(ch, -7), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7), "h", 1),
        Pad(7, "Hat Roll", fin(roll, -7), "h", 1),
        Pad(8, "Perc", fin(pc, -6, 0.6), "p"),
        Pad(9, "808 Long C#", fin(loud(b_long, 2, -0.8), -0.8, 2.2, 0.1), "k", 2),
        Pad(10, "808 Slide Up", fin(loud(b_up, 2, -0.8), -0.8, 1.8, 0.1), "k", 2),
        Pad(11, "808 Slide Down", fin(loud(b_dn, 2, -0.8), -0.8, 1.8, 0.1), "k", 2),
        Pad(12, "808 Fifth Slide", fin(loud(b_5, 2, -0.8), -0.8, 1.6, 0.1), "k", 2),
        Pad(13, "Dark Piano C#m", fin(dark, -4, 3.2, 0.7), "m"),
        Pad(14, "Piano Hit", fin(hit, -5, 1.8, 0.4), "m"),
        Pad(15, "Choir", fin(ch_, -5, 2.6, 0.5), "m"),
        Pad(16, "Reverse Piano", fin(rev, -5), "f"),
    ]
    k.pattern = {1: "x.....x...x.....x..x..x...x.....", 2: "........x.....x.........x.....x.",
                 3: "...........x...............x....", 5: "x..x..x.x..x..x.x..x..x.x..x....",
                 7: "............................x...", 9: "x.....x.........x...............",
                 10: "..........x.....................", 11: "......................x.........",
                 13: "x...............................", 14: "............x...............x..."}
    return k


# ================================================================ 14. TWO STEP (uk garage)
def two_step():
    k = Kit("Two Step", "UK Garage", "Swung garage in C minor: tight kick, crisp snare, organ bass, pitched chord and voice stabs.",
            ["garage", "ukg", "2-step"], 132,
            {"kit": "#00e5ff", "k": "#b026ff", "s": "#ffffff", "h": "#00e5ff", "p": "#30d158", "m": "#ffd60a", "f": "#ff2bd6"},
            sources="synth, VCSL TX81Z/percussion/claps")
    kk = kick(0.3, f0=58, fp=150, tp=0.03, fc=900, tc=0.003, hold=0.025, decay=0.09, drive=1.6, click=0.3)
    sn = snare(0.25, f1=240, f2=410, bend=1.3, tone_dec=0.04, tone=0.6, noise_dec=0.075, band=(1500, 11000), noise=0.9,
               sizzle=0.4, snap=0.7, drive=1.6, seed=81)
    sn = reverb(sn, 0.35, 0.1, seed=501)
    cp = reverb(mix((st(clap(0.35, tail=0.055, centre=1400)), 0.9), (hp(real_claps(0.004, 17), 600), 0.5)), 0.45, 0.14, seed=502)
    ch = hat(0.05, 0.016, scale=1.5, lo=8000, hi=16000, noise=0.5, seed=82)
    oh_ = hat(0.3, 0.1, scale=1.5, lo=7500, hi=16000, noise=0.5, sustain=0.25, seed=82)
    wb = semis(v("wood_click_ff"), 5)
    organ = lambda m, d=0.45: sat(fm(float(hz(m)), d, 1.0, 1.6, 0.2, idx_floor=0.8, decay=0.25, hold=d * 0.5)  # noqa: E731
                                  + 0.4 * fm(float(hz(m + 12)), d, 2.0, 0.8, 0.1, decay=0.12), 1.6)
    ep = fmpiano()
    cm9 = ep.chord([63, 67, 70, 74], 0.7, 0.003)
    chord = reverb(delay(semis(cm9, 0), 60 / 132 * 0.75, 0.35, 0.2), 0.9, 0.2, seed=503)
    chord_hi = reverb(semis(ep.chord([60, 63, 67, 70], 0.5, 0.003), 5), 0.9, 0.22, seed=504)
    vox = lambda m, vw, s: reverb((choir([m], 0.35, vw, attack=0.01, seed=s)), 0.8, 0.25, seed=s)  # noqa: E731
    pluck = reverb(delay(widen(fm(float(hz(84)), 0.5, 3.0, 2.0, 0.06, decay=0.12), 0.3), 60 / 132 * 0.75, 0.4, 0.3), 1.2, 0.2, seed=505)
    sweep = riser(60 / 132 * 4, 400, 10000, seed=506)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 4, -1), -1), "s"),
        Pad(3, "Clap", fin(loud(cp, 3), -2), "s"),
        Pad(4, "Rim", fin(rim(0.08, 1900, 600, drive=2.0), -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Shaker", fin(v("Mid_ShakerHighFaster_Down_rr1", 900), -8), "p"),
        Pad(8, "Woodblock", fin(wb, -6, 0.3), "p"),
        Pad(9, "Organ Bass C", fin(loud(organ(36), 3), -2), "k", 2),
        Pad(10, "Organ Bass Eb", fin(loud(organ(39), 3), -2), "k", 2),
        Pad(11, "Organ Bass G", fin(loud(organ(43), 3), -2), "k", 2),
        Pad(12, "Bongo", fin(v("BongoH_HitMuted1_v3_rr1"), -5, 0.5), "p"),
        Pad(13, "Chord Cm9", fin(chord, -4, 2.0, 0.4), "m"),
        Pad(14, "Chord High", fin(chord_hi, -5, 1.4, 0.3), "m"),
        Pad(15, "Voice Ah", fin(vox(72, "ah", 91), -5, 1.2, 0.3), "m"),
        Pad(16, "Voice Oh", fin(vox(75, "oh", 92), -5, 1.2, 0.3), "m"),
    ]
    k.swing = 0.22
    k.pattern = {1: "x.........x.....x.........x..x..", 2: "....x.......x.......x.......x...",
                 5: "x.x.x.xxx.x.x.x.x.x.x.xxx.x.x.x.", 6: "..x...........x...x...........x.",
                 8: ".......x.......o.......x........", 9: "x..x......x.....................",
                 10: "................x..x............", 11: "..........................x..x..",
                 13: "x.......................x.......", 15: "......x.......x.......x.........", 16: "..............................x."}
    return k


# ================================================================ 15. PERREO (reggaeton / dembow)
def perreo():
    k = Kit("Perreo", "Reggaeton", "Dembow in A minor: round kick, cracking rim snare, timbal, hand percussion, airhorn.",
            ["reggaeton", "dembow", "latin"], 95,
            {"kit": "#ff2d55", "k": "#ff2d55", "s": "#ffd60a", "h": "#ffffff", "p": "#30d158", "m": "#00e5ff", "f": "#b026ff"},
            sources="synth, VCSL percussion/claps, Virtuosity Drums")
    A1 = float(hz(33))
    kk = kick(0.45, f0=50, fp=130, tp=0.04, fc=700, tc=0.004, hold=0.04, decay=0.15, drive=1.6, click=0.2)
    xs = norm(virt("snare", "snare_rimshot_vl12", snaremic=1.0, oh=0.6, room=0.4), 0)
    sn = mix((hp(semis(xs, 3), 300), 1.0), (st(snare(0.2, f1=260, f2=460, tone_dec=0.03, noise_dec=0.06, band=(2000, 11000), seed=91)), 0.5))
    sn = reverb(sat(sn, 1.8), 0.7, 0.2, seed=601)
    timbal = perc_sine(540, 0.35, 0.09, bend=1.12, tb=0.02, drive=1.6, click=0.5) + 0.35 * fm(815, 0.35, 1.5, 2.0, 0.05, decay=0.07)
    timbal = reverb(timbal, 0.6, 0.18, seed=602)
    cp = reverb(hp(real_claps(0.006, 19), 400), 0.6, 0.18, seed=603)
    ch = hat(0.06, 0.02, scale=1.45, lo=7500, hi=15000, noise=0.5, seed=92)
    oh_ = hat(0.35, 0.12, scale=1.45, lo=7000, hi=15000, noise=0.5, sustain=0.25, seed=92)
    horn_n = int(0.9 * SR)
    t = np.arange(horn_n) / SR
    bendc = 1 - 0.12 * np.exp(-t / 0.04) - 0.2 * np.clip((t - 0.65) / 0.25, 0, 1) ** 2
    horn = sum(supersaw(float(hz(m)) * bendc, 0.9, 3, 0.25, 600 + m) for m in (66, 70, 73))
    horn = sat(bp(horn, 500, 5000, 1) * adsr(horn_n, 0.01, 0.2, 0.9, 0.12)[:, None], 3.0)
    horn = reverb(horn, 1.0, 0.2, seed=604)
    pl = stab([57, 60, 64], 0.4, voices=5, cut=(700, 6000, 0.06), res=0.3, drive=1.4, seed=605)
    pl = reverb(delay(pl, 60 / 95 * 0.75, 0.4, 0.25), 1.0, 0.2, seed=606)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 4, -1), -1, 0.7), "s"),
        Pad(3, "Timbal", fin(loud(timbal, 3), -3, 0.8), "p"),
        Pad(4, "Clap", fin(loud(cp, 3), -2, 0.8), "s"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Shaker", fin(v("LShaker_Hit_rr1", 600), -8, 0.4), "p"),
        Pad(8, "Guiro", fin(v("Guiro_Fast_rr1", 300), -7, 0.8), "p"),
        Pad(9, "Conga Low", fin(v("Tumba_HitN_v2_rr1"), -3, 0.9), "p"),
        Pad(10, "Conga Slap", fin(v("Quinto_HitFM1_v2_rr1"), -3, 0.7), "p"),
        Pad(11, "Cowbell", fin(v("Cowbell1_Muted_v3"), -6, 0.6), "p"),
        Pad(12, "Clave", fin(v("Claves2_Hit_v3"), -5, 0.4), "p"),
        Pad(13, "808 A", fin(loud(sub808(A1, 1.2, decay=0.45, drive=2.4, blip=2.0), 2, -0.8), -0.8, 1.2, 0.1), "k", 2),
        Pad(14, "808 E", fin(loud(sub808(A1 * 1.4983, 1.2, decay=0.45, drive=2.4, blip=2.0), 2, -0.8), -0.8, 1.2, 0.1), "k", 2),
        Pad(15, "Pluck Am", fin(pl, -5, 1.8, 0.4), "m"),
        Pad(16, "Airhorn", fin(horn, -4, 1.6, 0.3), "f"),
    ]
    k.pattern = {1: "x...x...x...x...x...x...x...x...", 2: "...x..x....x..x....x..x....x..x.",
                 3: "..............x...............xx", 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.",
                 7: ".o.o.o.o.o.o.o.o.o.o.o.o.o.o.o.o", 13: "x.....x.....x...................",
                 14: "................x.....x.....x...", 15: "x.......................x.......", 16: ""}
    return k


# ================================================================ 16. CIRCUIT (808 electro)
def circuit():
    k = Kit("Circuit", "Electro", "The classic analogue drum machine set, all synthesised: boomy kick, snare, clap, cowbell, clave, congas, toms.",
            ["electro", "808", "old school"], 118,
            {"kit": "#ff2d55", "k": "#ff2d55", "s": "#ffd60a", "h": "#ffffff", "p": "#30d158", "m": "#2f6bff", "f": "#2f6bff"},
            sources="synth")
    kk_long = kick(1.1, f0=47, fp=95, tp=0.035, fc=300, tc=0.004, hold=0.02, decay=0.38, drive=1.2, asym=0.05, click=0.18,
                   click_band=(800, 4000), click_dec=0.003)
    kk_short = kick(0.4, f0=52, fp=110, tp=0.03, fc=350, tc=0.004, hold=0.02, decay=0.11, drive=1.3, asym=0.05, click=0.22,
                    click_band=(800, 4000), click_dec=0.003)
    sn = snare(0.3, f1=178, f2=331, bend=1.08, tb=0.01, tone_dec=0.06, tone=0.9, noise_dec=0.085, band=(1800, 10000), noise=0.7,
               sizzle=0.2, snap=0.2, drive=1.3, seed=101)
    cp = reverb(clap(0.55, tail=0.1, centre=1100, width=1.8, bright=0.2), 0.5, 0.1, seed=701)
    ch = hat(0.07, 0.022, scale=1.0, lo=6500, hi=13000, noise=0.05, seed=102)
    oh_ = hat(0.7, 0.24, scale=1.0, lo=6500, hi=13000, noise=0.05, sustain=0.3, seed=102)
    t = tt(1.8)
    cym = hp(bp(metal(1.8, 1.0, 103), 3000, 12000), 4000, 2) * (0.6 * np.exp(-t / 0.08) + 0.4 * np.exp(-t / 0.5))
    clv = perc_sine(2500, 0.08, 0.018, bend=1.0, drive=1.2, click=0.1)
    mar = hp(white(int(0.06 * SR), 104), 6000) * np.exp(-tt(0.06) / 0.012) * (1 - np.exp(-tt(0.06) / 0.003))
    cg = lambda f: perc_sine(f, 0.35, 0.085, bend=1.15, tb=0.012, drive=1.2, click=0.12)  # noqa: E731
    tm = lambda f: tom(f, 0.6, 0.2, bend=1.35, tb=0.05, noise=0.04, drive=1.2)  # noqa: E731
    k.pads = [
        Pad(1, "Kick Long", loud(kk_long, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 3, -1), -1), "s"),
        Pad(3, "Clap", fin(loud(cp, 3), -2), "s"),
        Pad(4, "Rim", fin(rim(0.08, 1700, 480, decay=0.008, drive=2.0), -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Cymbal", fin(cym, -8), "h"),
        Pad(8, "Cowbell", fin(cowbell(540, 0.5, 0.08, 0.22), -6), "p"),
        Pad(9, "Kick Short", loud(kk_short, 2, -0.5), "k"),
        Pad(10, "Clave", fin(clv, -6), "p"),
        Pad(11, "Maracas", fin(mar, -9), "p"),
        Pad(12, "Low Tom", fin(loud(tm(90), 2), -3), "p"),
        Pad(13, "Conga Low", fin(cg(190), -4), "m"),
        Pad(14, "Conga Mid", fin(cg(265), -4), "m"),
        Pad(15, "Conga High", fin(cg(370), -4), "m"),
        Pad(16, "High Tom", fin(loud(tm(150), 2), -3), "p"),
    ]
    k.pattern = {1: "x.....x...x.....x.....x...x..x..", 2: "....x.......x.......x.......x...",
                 3: "....x.......x.......x.......x.x.", 5: "x.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xx",
                 6: "..............x...............x.", 8: "x..x..x...x.x...x..x..x...x.x...",
                 10: "..x.....x..x......x.....x..x....", 14: "......x.......x.......x.........", 15: ".......x.......x.......x...x...."}
    return k


# ================================================================ 17. WOBBLE (dubstep)
def wobble():
    bpm = 140
    k = Kit("Wobble", "Dubstep", "Half-time weight in F: heavy kick, huge snare, three wobble basses, growl, sub drop, siren.",
            ["dubstep", "bass", "140"], bpm,
            {"kit": "#30d158", "k": "#30d158", "s": "#ffffff", "h": "#8e8e93", "p": "#00e5ff", "m": "#b026ff", "f": "#ff2d55"},
            sources="synth, Virtuosity Drums, VCSL claps")
    F1 = float(hz(29))
    kk = kick(0.4, f0=55, fp=190, tp=0.03, fc=1500, tc=0.003, hold=0.03, decay=0.11, drive=2.0, click=0.4)
    kk = peak(kk, 100, 3, 1.0)
    body = snare(0.45, f1=200, f2=345, bend=1.3, tone_dec=0.085, tone=1.1, noise_dec=0.16, band=(900, 10000), noise=0.8, seed=111)
    real_ = hp(norm(virt("snare", "snare_center_vl36", snaremic=1.0, oh=0.9, room=1.0), 0), 250)
    sn = comp(sat(mix((st(body), 1.0), (real_, 0.7), (hp(real_claps(0.006, 21), 500), 0.4)), 1.8), -16, 4, 0.008, 0.1)
    sn = reverb(sn, 1.2, 0.28, seed=801)
    ch = hat(0.06, 0.02, scale=1.5, lo=8000, hi=16000, noise=0.5, seed=112)
    oh_ = hat(0.4, 0.13, scale=1.5, lo=7500, hi=16000, noise=0.5, sustain=0.25, seed=112)
    dur = 60 / bpm * 4
    n = int(dur * SR)
    t = np.arange(n) / SR
    src = (osc(np.full(n, F1 * 2), "saw") + osc(np.full(n, F1 * 2 * 1.006), "saw", 0.4) + 0.7 * osc(np.full(n, F1 * 4 * 0.997), "sq", 0.2)) / 2.4
    subs = osc(np.full(n, F1 * 2)) * 0.6

    def wob(rate_per_beat, res=0.55, top=2600):
        lfo = 0.5 - 0.5 * np.cos(TAU * rate_per_beat * t / (60 / bpm))
        y = sat(svf(src, 120 + top * lfo**1.6, res), 3.0) * (0.35 + 0.65 * lfo)
        y = y * adsr(n, 0.004, 0.2, 1.0, 0.06)
        return mix((st(subs * adsr(n, 0.004, 0.2, 1.0, 0.06) + lp(y, 150, 4) * 0.4), 1.0), (widen(hp(y, 150, 4), 0.4, 0.006), 1.0))

    f_sweep = 500 + 1600 * (0.5 - 0.5 * np.cos(TAU * 3 * t / dur))
    gr = sat(svf(src, f_sweep, 0.85, "bp") * 2.0 + svf(src, f_sweep * 2.6, 0.8, "bp"), 5.0)
    gr = gr * (0.6 + 0.4 * np.sign(np.sin(TAU * 28 * t))) * adsr(n, 0.004, 0.2, 1.0, 0.06)
    growl = mix((st(subs * adsr(n, 0.004, 0.2, 1.0, 0.06)), 0.8), (widen(hp(gr, 180), 0.45, 0.005), 0.8))
    dn = int(2.0 * SR)
    drop = sat(osc(30 + 130 * np.exp(-np.arange(dn) / SR / 0.35)) * expenv(dn, 0.9, 0.002, 0.3), 1.6)
    sn_ = int(1.2 * SR)
    ts = np.arange(sn_) / SR
    siren = osc(900 + 500 * np.sin(TAU * (7 - 3 * ts) * ts), "sq") * adsr(sn_, 0.01, 0.3, 0.8, 0.2)
    siren = reverb(delay(lp(siren, 3500) * 0.6, 60 / bpm * 0.75, 0.5, 0.4), 1.4, 0.25, seed=802)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 5, -0.8), -0.8, 1.3, 0.3), "s"),
        Pad(3, "Clap", fin(loud(reverb(hp(real_claps(0.007, 23), 400), 1.0, 0.25, seed=803), 3), -2, 1.0), "s"),
        Pad(4, "Rim", fin(rim(0.1, 1800, 520), -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Ride", fin(hp(ride_src(), 900), -7, 1.4, 0.5), "h"),
        Pad(8, "Crash", fin(hp(crash_src(), 400), -5, 2.6, 0.9), "h"),
        Pad(9, "Wobble Slow", fin(loud(wob(1), 3), -2), "k", 2),
        Pad(10, "Wobble 8th", fin(loud(wob(2), 3), -2), "k", 2),
        Pad(11, "Wobble Triplet", fin(loud(wob(3, 0.7, 3200), 3), -2), "k", 2),
        Pad(12, "Wobble 16th", fin(loud(wob(4, 0.65, 3600), 3), -2), "k", 2),
        Pad(13, "Growl", fin(loud(growl, 3), -2), "k", 2),
        Pad(14, "Sub Drop", fin(drop, -2), "k", 2),
        Pad(15, "Siren", fin(siren, -5, 2.6, 0.5), "f"),
        Pad(16, "Impact", fin(impact(2.6, 150, 32, seed=804, decay=2.2), -2, 2.6, 0.6), "f"),
    ]
    k.pattern = {1: "x.........x.....x.....x...x.....", 2: "........x...............x.......",
                 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 9: "x...............................",
                 10: "................x...............", 12: "........................x.......", 11: "", 13: ""}
    return k


# ================================================================ 18. ROOTS (dub / reggae)
def roots():
    bpm = 150
    k = Kit("Roots", "Dub / Reggae", "One drop in A minor: deep kick, rim and snare into spring reverb, organ and piano skank, sub bass, dub siren.",
            ["dub", "reggae", "one drop"], bpm / 2,
            {"kit": "#30d158", "k": "#ff2d55", "s": "#ffd60a", "h": "#ffffff", "p": "#30d158", "m": "#ffd60a", "f": "#00e5ff"},
            sources="Virtuosity Drums, VCSL grand piano/percussion, synth bass and organ")
    spring = lambda x, s, amount=0.35: reverb(x, 1.7, amount, pre=0.03, bright=4200, damp=0.9, seed=s, lowcut=300)  # noqa: E731
    echo = lambda x: delay(x, 60 / bpm * 1.5, 0.55, 0.45, lowpass=2500, taps=6)  # noqa: E731
    kk = norm(virt("kick", "kick_snoff_vl4_rr2", kickmic=1.0, oh=0.2, room=0.3), 0)
    kk = lp(mix((kk, 1.0), (st(kick(0.5, f0=48, fp=95, tp=0.05, fc=250, decay=0.17, drive=1.2, click=0.0)), 0.7)), 3500)
    xs = spring(norm(virt("snare", "snare_crossstick_vl16", snaremic=1.0, oh=0.5, room=0.4), 0), 901)
    sn = spring(semis(norm(virt("snare", "snare_rimshot_vl12", snaremic=1.0, oh=0.7, room=0.5), 0), 2), 902, 0.3)
    sn_echo = echo(sn)
    ht = spring(semis(norm(virt("htom", "htom_center_vl16", snaremic=0.6, oh=1.0, room=0.4), 0), 5), 903, 0.2)
    ch = hp(norm(virt("hh", "hh_closed_vl4_rr1", snaremic=0.3, oh=1.0, room=0.2), 0), 3000)
    oh_ = hp(norm(virt("hh", "hh_half_vl4_rr1", snaremic=0.3, oh=1.0, room=0.2), 0), 2500)
    bass = lambda m, d=0.7: lp(sat(osc(np.full(int(d * SR), float(hz(m)))) * adsr(int(d * SR), 0.008, 0.3, 0.75, 0.12)  # noqa: E731
                                   + 0.25 * osc(np.full(int(d * SR), float(hz(m + 12))), "tri") * expenv(int(d * SR), 0.15), 1.5), 900)
    organ = lambda ms, s: spring(sum(fm(float(hz(m)), 0.16, 2.0, 0.9, 0.3, idx_floor=0.6, decay=0.08, hold=0.07) for m in ms) / 3, s, 0.2)  # noqa: E731
    pno = spring(piano().chord([57, 60, 64, 69], 0.3, 0.0), 904, 0.2)
    sn_ = int(1.6 * SR)
    ts = np.arange(sn_) / SR
    siren = osc(700 + 350 * np.sign(np.sin(TAU * (9 - 4 * ts) * ts)) * 0.5 + 250 * np.sin(TAU * 2.5 * ts), "sq")
    siren = echo(lp(siren * adsr(sn_, 0.01, 0.3, 0.8, 0.3), 3000) * 0.6)
    k.pads = [
        Pad(1, "Kick", fin(loud(kk, 2, -0.6), -0.6, 0.9, 0.2), "k"),
        Pad(2, "Rim", fin(xs, -2, 1.4, 0.4), "s"),
        Pad(3, "Snare", fin(loud(sn, 3, -1), -1, 1.6, 0.4), "s"),
        Pad(4, "Echo Snare", fin(sn_echo, -2, 3.2, 0.6), "f"),
        Pad(5, "Closed Hat", fin(ch, -7, 0.3), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7, 0.8, 0.2), "h", 1),
        Pad(7, "Shaker", fin(v("LShaker_Shake1D_rr2", 600), -8, 0.5), "p"),
        Pad(8, "Tambourine", fin(v("Tamb2_Hit_v2_rr2", 600), -8, 0.7), "p"),
        Pad(9, "Timbale", fin(loud(ht, 2), -2, 1.4, 0.4), "p"),
        Pad(10, "Bongo", fin(v("BongoL_Hit1_v3_rr1"), -4, 0.8), "p"),
        Pad(11, "Bass A", fin(loud(bass(33), 2), -2), "k", 2),
        Pad(12, "Bass D", fin(loud(bass(38), 2), -2), "k", 2),
        Pad(13, "Organ Am", fin(organ([57, 60, 64], 905), -5, 1.4, 0.4), "m"),
        Pad(14, "Organ G", fin(organ([55, 59, 62], 906), -5, 1.4, 0.4), "m"),
        Pad(15, "Piano Skank", fin(pno, -5, 1.4, 0.4), "m"),
        Pad(16, "Dub Siren", fin(siren, -5, 3.4, 0.6), "f"),
    ]
    k.pattern = {1: "........x...............x.......", 2: "........x...............x.......",
                 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 6: "...............x...............x",
                 13: "..x...x...x...x.................", 14: "..................x...x...x...x.",
                 11: "x..x.x......x...................", 12: "................x..x.x......x...", 4: ""}
    return k


# ================================================================ 19. TITAN (cinematic)
def titan():
    k = Kit("Titan", "Cinematic", "Trailer percussion: timpani, concert bass drum, gong, anvil, cymbal swells, braam, riser and impact.",
            ["cinematic", "orchestral", "trailer"], 100,
            {"kit": "#ffffff", "k": "#ff2d55", "s": "#ffd60a", "h": "#ffffff", "p": "#2f6bff", "m": "#b026ff", "f": "#00e5ff"},
            sources="VCSL timpani/bass drum/gong/anvil/brake drum/cymbal/tubular bells, Virtuosity Drums, synth")
    hall = lambda x, s, amount=0.3: reverb(x, 2.6, amount, pre=0.02, bright=6000, seed=s, lowcut=120)  # noqa: E731
    bd = v("bassdrum_hit_ff", 25)
    boom = mix((hall(bd, 1001, 0.25), 1.0), (st(kick(1.2, f0=38, fp=80, tp=0.06, fc=200, decay=0.45, drive=1.4, click=0.0)), 0.6))
    taiko = mix((semis(v("BDrumNew_hit_v7_rr1"), 5), 1.0),
                (norm(virt("ltom", "ltom_center_vl16", kickmic=0.6, snaremic=0.3, oh=1.0, room=1.2), 0), 0.8),
                (semis(norm(virt("ltom", "ltom_center_vl16", kickmic=0.6, snaremic=0.3, oh=1.0, room=1.2), 0), -5), 0.7, 0.012))
    taiko = hall(comp(sat(taiko, 1.6), -16, 4, 0.01, 0.12), 1002, 0.3)
    sn_src = norm(virt("snare", "snare_center_vl36", snaremic=1.0, oh=0.9, room=1.0), 0)
    ens = hall(mix((sn_src, 1.0), (semis(sn_src, -2)[:, ::-1], 0.8, 0.011), (semis(sn_src, 1.5), 0.7, 0.019)), 1003, 0.35)
    n = int(3.2 * SR)
    t = np.arange(n) / SR
    br = sum(supersaw(float(hz(m)), 3.2, 7, 0.35, 1000 + m) * g for m, g in ((26, 1.0), (38, 0.9), (45, 0.5), (50, 0.35)))
    br = svf_st(br * 0.4, 250 + 2600 * np.minimum(t / 0.5, 1) * np.exp(-t / 2.2), 0.25)
    braam = hall(sat((br.T * adsr(n, 0.06, 1.0, 0.7, 0.9)).T, 3.5), 1004, 0.4)
    swell = v("susCymb1_cresc_2s", 200)
    gong = v("gong_fff", 30)
    k.pads = [
        Pad(1, "Boom", fin(loud(boom, 2, -0.6), -0.6, 3.0, 1.0), "k"),
        Pad(2, "Snare Ensemble", fin(loud(ens, 3, -1), -1, 2.4, 0.8), "s"),
        Pad(3, "Taiko", fin(loud(taiko, 3, -0.8), -0.8, 2.6, 0.9), "k"),
        Pad(4, "Anvil", fin(hall(v("Anvil_Hit1_v3"), 1005, 0.2), -4, 2.0, 0.6), "p"),
        Pad(5, "Timpani Low", fin(hall(v("Timpani1_Hit_v4_rr1", 30), 1006, 0.15), -2, 3.2, 1.2), "p"),
        Pad(6, "Timpani Mid", fin(hall(v("Timpani3_Hit_v4_rr1", 30), 1007, 0.15), -2, 3.0, 1.1), "p"),
        Pad(7, "Timpani High", fin(hall(v("Timpani5_Hit_v4_rr1", 30), 1008, 0.15), -2, 2.8, 1.0), "p"),
        Pad(8, "Timpani Roll", fin(hall(v("Timpani1_Roll_v5_rr1", 30), 1009, 0.15), -3, 3.4, 0.8), "p"),
        Pad(9, "Gong", fin(gong, -4, 3.4, 1.4), "h"),
        Pad(10, "Cymbal Swell", fin(swell, -5, 3.2, 0.5), "h"),
        Pad(11, "Cymbal Crash", fin(v("susCymb1_hit_fff1", 200), -5, 3.2, 1.3), "h"),
        Pad(12, "Brake Drum", fin(hall(v("BrakeDrum1_Hammer_v3"), 1010, 0.2), -5, 2.0, 0.6), "p"),
        Pad(13, "Braam D", fin(loud(braam, 3), -2, 3.4, 0.9), "m"),
        Pad(14, "Bell C", fin(hall(v("chimes_C3_f_rr1", 100), 1011, 0.2), -5, 3.4, 1.3), "m"),
        Pad(15, "Riser", fin(riser(60 / 100 * 8, 150, 9000, seed=1012, tone=float(hz(38))), -5), "f"),
        Pad(16, "Impact", fin(impact(3.0, 120, 28, seed=1013, decay=2.8), -2, 3.0, 0.9), "f"),
    ]
    k.pattern = {1: "x...............x...............", 3: "....x.x...x.x.......x.x...x.xxxx",
                 2: "........x...............x.......", 5: "x.......................x.......",
                 6: "..............x.................", 7: "..............................x.",
                 13: "x...............................", 4: "............x...............x..."}
    return k


# ================================================================ 20. PIXEL (hyperpop / glitch)
def pixel():
    k = Kit("Pixel", "Hyperpop / Glitch", "Bright, crushed and fast: clipped kick, metallic snare, zaps, chiptune coin, supersaw chord, glitches.",
            ["hyperpop", "glitch", "chiptune"], 160,
            {"kit": "#ff2bd6", "k": "#ff2bd6", "s": "#00e5ff", "h": "#ffffff", "p": "#ffd60a", "m": "#30d158", "f": "#b026ff"},
            sources="synth")
    bit = lambda x, b=8, r=16_000: crush(x, b, r)  # noqa: E731
    kk = clip(norm(kick(0.35, f0=62, fp=320, tp=0.022, fc=3000, tc=0.002, hold=0.03, decay=0.1, drive=3.0, click=0.5), 0) * 1.8, 1.0, 0.1)
    sn = snare(0.25, f1=260, f2=470, tone_dec=0.04, tone=0.5, noise_dec=0.08, band=(2000, 12000), noise=0.9, snap=0.8, seed=121)
    sn = bit(sat(sn + 0.4 * fm(1180, 0.25, 1.47, 3.0, 0.05, decay=0.05), 2.2), 9, 24_000)
    cp = bit(clap(0.35, tail=0.05, centre=1600, bright=0.6), 8, 16_000)
    ch = hat(0.04, 0.012, scale=1.9, lo=9000, hi=18000, noise=0.3, seed=122)
    oh_ = bit(hat(0.3, 0.1, scale=1.9, lo=8000, hi=18000, noise=0.3, sustain=0.2, seed=122), 10, 24_000)
    sq = lambda f, d: osc(np.full(int(d * SR), f), "sq") * 0.5  # noqa: E731
    coin = np.concatenate([sq(988, 0.07), sq(1319, 0.35) * np.exp(-tt(0.35) / 0.12)])
    zn = int(0.25 * SR)
    zap = osc(200 + 5000 * np.exp(-np.arange(zn) / SR / 0.035), "saw") * expenv(zn, 0.08)
    up = osc(300 * 2 ** (np.arange(int(0.18 * SR)) / SR / 0.18 * 3), "sq") * 0.5 * expenv(int(0.18 * SR), 0.12)
    dnb = osc(2400 * 2 ** (-np.arange(int(0.22 * SR)) / SR / 0.22 * 4), "sq") * 0.5 * expenv(int(0.22 * SR), 0.15)
    r = rng(123)
    gl = []
    for _ in range(14):  # stutter: tiny grains of tones and noise
        d = r.choice([0.015, 0.03, 0.03, 0.06])
        g = sq(r.choice([220, 440, 880, 1760, 3520]), d) if r.random() < 0.6 else white(int(d * SR), int(r.integers(1e6))) * 0.5
        gl.append(g * (r.random() < 0.8))
    glitch = bit(np.concatenate(gl), 6, 12_000)
    bell = reverb(widen(fm(float(hz(88)), 1.0, 3.5, 3.0, 0.15, decay=0.3), 0.3), 1.2, 0.25, seed=1101)
    hyper = stab([60, 64, 67, 71, 74], 0.9, voices=9, detune=0.5, cut=(3000, 12000, 0.4), res=0.1, amp=(0.002, 0.5, 0.5, 0.2), drive=1.6)
    hyper = reverb(hp(hyper, 200), 1.4, 0.25, seed=1102)
    vx = reverb(semis(choir([67], 0.4, "ah", attack=0.005, seed=124), 12), 0.8, 0.25, seed=1103)
    b8 = clip(norm(sub808(float(hz(36)), 0.9, decay=0.35, drive=6.0, blip=3.0, click=0.3, tone=8000), 0) * 2.0, 1.0, 0.1)
    arp = np.concatenate([sq(float(hz(m)), 60 / 160 / 4) for m in (72, 76, 79, 84, 79, 76, 72, 76, 79, 84, 88, 91)])
    arp = reverb(delay(arp * 0.6, 60 / 160 * 0.75, 0.4, 0.3), 1.0, 0.2, seed=1104)
    k.pads = [
        Pad(1, "Kick", fin(kk, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 3, -1), -1), "s"),
        Pad(3, "Clap", fin(loud(cp, 3), -2), "s"),
        Pad(4, "Glitch", fin(glitch, -6), "f"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Zap", fin(zap, -6), "p"),
        Pad(8, "Coin", fin(coin, -8), "p"),
        Pad(9, "808 Crush C", fin(b8, -1), "k", 2),
        Pad(10, "Blip Up", fin(up, -8), "p"),
        Pad(11, "Blip Down", fin(dnb, -8), "p"),
        Pad(12, "Laser", fin(reverb(bit(zap[::-1].copy(), 8, 16_000), 0.6, 0.2, seed=1105), -6, 0.8), "p"),
        Pad(13, "Hyper Chord", fin(hyper, -4, 2.0, 0.4), "m"),
        Pad(14, "Bell", fin(bell, -5, 1.8, 0.4), "m"),
        Pad(15, "Voice", fin(vx, -5, 1.2, 0.3), "m"),
        Pad(16, "Chip Arp", fin(arp, -6, 2.4, 0.4), "m"),
    ]
    k.pattern = {1: "x...x...x...x...x...x...x.x.x.xx", 2: "....x.......x.......x.......x...",
                 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 9: "x.....x...x.....x.....x.........",
                 13: "x...............x...............", 8: "..............x.................",
                 4: "..............................x.", 15: "......x.......x.......x.......x.", 7: "............x..................."}
    return k


ALL2 = [crate, riviera, sliders, two_step, perreo, circuit, wobble, roots, titan, pixel]
