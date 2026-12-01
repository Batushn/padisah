"""Third set: five more kits in the style of Dust. Real drums played through
an old sampler and tape, surface noise, and warm chords and licks to chop.

Layout (same as Dust):
    13 14 15 16   chords, lick, bass
     9 10 11 12   second kick, second snare, percussion, texture
     5  6  7  8   hats, shaker, ride
     1  2  3  4   kick, snare, side stick, clap
"""

from dsp import *  # noqa: F403
from kits import Kit, Pad, fin, fmpiano, kalimba, vibes
from kits2 import clav, glock, harp, marimba, piano, sax_stac, v


def ager(bits=12, rate=26_000, cutoff=6500, drive=1.6, depth=0.0012, hiss=0.0015):
    """The sound of the machine: sampler crunch, tape wobble, saturation, hiss."""

    def age(x, seed, cutoff_=None, drive_=None):
        y = crush(lp(x, 9000), bits, rate)
        y = wow(y, depth=depth, seed=seed)
        y = sat(lp(hp(y, 45), cutoff_ or cutoff, 2), drive_ or drive, 0.15)
        h = lp(white(len(y), seed + 9), 6000) * hiss * np.abs(y).max()
        return y + (st(h) if y.ndim == 2 else h)

    return age


def drum(kind, name, pitch=0.0, **mics):
    x = norm(virt(kind, name, **mics), 0)
    return semis(x, pitch) if pitch else x


def kick_layer(real, f0=52, amount=0.5):
    """A recorded kick with a little clean sub underneath."""
    sub_ = st(kick(0.4, f0=f0, fp=f0 * 2.1, tp=0.04, fc=300, tc=0.004, hold=0.03, decay=0.12, drive=1.3, click=0.0))
    return norm(mix((real, 1.0), (sub_, amount)), 0)


def cajon():
    """The three cajon strokes sorted from bass to slap."""
    hits = [v("Cajon_hit1_fff_rr1"), v("Cajon_hit2_f_rr1"), v("Cajon_hit3_f_rr1")]

    def cent(x):
        m = mono(x)
        sp = np.abs(np.fft.rfft(m))
        return (sp * np.fft.rfftfreq(len(m), 1 / SR)).sum() / sp.sum()

    return sorted(hits, key=cent)


def bass_note(midi, dur=1.3, bright=900):
    """Upright-ish bass: a low piano string, low-passed, with a sine underneath."""
    n = int(dur * SR)
    x = lp(piano().note(midi, dur), bright, 4)
    s = st(osc(np.full(n, float(hz(midi)))) * adsr(n, 0.004, 0.5, 0.5, 0.2))
    return norm(mix((x, 1.0), (s * np.abs(x).max(), 0.6)), 0)


def lick(inst, notes, bpm, step=0.5, dur=1.2):
    """notes: (midi, gain) played every `step` beats; None is a rest."""
    spb = 60 / bpm
    parts = [(inst.note(n[0], dur), n[1], i * step * spb) for i, n in enumerate(notes) if n]
    return norm(mix(*parts), 0)


def rain(dur, seed):
    n = int(dur * SR)
    bed = np.stack([white(n, seed), white(n, seed + 1)], axis=1)
    bed = bp(bed, 900, 9000, 1) * 0.08 + lp(bed, 300) * 0.05
    drops = hp(crackle(dur, 70, seed + 2, hiss=0.0), 2500) * 0.5
    r = rng(seed + 3)
    t = np.arange(n) / SR
    swell = 1 + 0.25 * np.sin(TAU * 0.11 * t + r.uniform(0, TAU))
    return fade((bed.T * swell).T + fit(drops, n), out=0.08, inn=0.08)


def finish(k, age, d, mel, texture, extra_perc):
    """Common pad list for the lo-fi kits. d: raw drum sounds, mel: four (name, audio)."""
    a = age
    k.pads = [
        Pad(1, "Kick", fin(loud(a(d["kick"], 1, d.get("kick_cut"), d.get("kick_drive")), 2, -0.6), -0.6, 0.9), "k"),
        Pad(2, "Snare", fin(loud(a(d["snare"], 2), 4, -1), -1, 0.9), "s"),
        Pad(3, "Side Stick", fin(a(d["stick"], 3), -4, 0.5), "p"),
        Pad(4, "Clap", fin(loud(a(d["clap"], 4), 3), -3, 0.7), "s"),
        Pad(5, "Closed Hat", fin(a(hp(d["ch"], 2500), 5), -7, 0.3), "h", 1),
        Pad(6, "Open Hat", fin(a(hp(d["oh"], 2000), 6), -7, 0.9, 0.25), "h", 1),
        Pad(7, "Shaker", fin(a(d["shaker"], 7), -8, 0.5), "p"),
        Pad(8, "Ride", fin(a(hp(d["ride"], 600), 8), -8, 1.8, 0.6), "h"),
        Pad(9, "Soft Kick", fin(loud(a(d["kick2"], 9, d.get("kick_cut")), 3), -1, 0.9), "k"),
        Pad(10, d.get("snare2_name", "Dusty Snare"), fin(loud(a(d["snare2"], 10), 4), -2, 0.9), "s"),
        Pad(11, extra_perc[0], fin(a(extra_perc[1], 11), -8, 0.8), "p"),
        Pad(12, texture[0], fin(hp(texture[1], 60), -14, floor=-90), "f"),
    ]
    for i, (name, audio) in enumerate(mel):
        pad = 13 + i
        if pad == 16:
            k.pads.append(Pad(16, name, fin(loud(a(audio, 16, 2500, 2.0), 3), -2, 1.3, 0.15), "k"))
        else:
            k.pads.append(Pad(pad, name, fin(audio, -4, 3.2, 0.6), "m"))
    return k


def claps(a, b, gap=0.009):
    return norm(mix((pan(v(a), -0.2), 1.0), (pan(v(b), 0.25), 0.8, gap)), 0)


COLORS = lambda kit, mel: {"kit": kit, "k": "#ff2d55", "s": kit, "h": "#ffffff", "p": "#30d158", "m": mel, "f": "#8e8e93"}  # noqa: E731


# ================================================================ 21. ATTIC (jazz lo-fi)
def attic():
    bpm = 80
    k = Kit("Attic", "Jazz Lo-fi", "A piano trio found on an old tape: soft kick, brushed-feeling snare, grand piano chords in F major.",
            ["lofi", "jazz", "boom bap"], bpm, COLORS("#ffd60a", "#ffd60a"),
            sources="Virtuosity Drums, VCSL grand piano/percussion, synth sub")
    age = ager(12, 26_000, 5800, 1.5)
    d = {
        "kick": semis(kick_layer(drum("kick", "kick_snoff_vl4_rr1", kickmic=1.0, oh=0.4, room=1.0), 50, 0.45), -3),
        "kick2": drum("kick", "kick_snon_vl2_rr1", -5, kickmic=1.0, oh=0.3, room=1.3), "kick_cut": 3800,
        "snare": comp(drum("snare", "snare_offcenter_vl24", -2, snaremic=1.0, oh=0.9, room=1.2), -18, 4, 0.01, 0.1),
        "snare2": drum("snare", "snare_buzz_vl10", -4, snaremic=1.0, oh=0.7, room=1.0), "snare2_name": "Buzz Snare",
        "stick": drum("snare", "snare_crossstick_vl12", snaremic=1.0, oh=0.6, room=1.0),
        "clap": claps("SoloClap_vl3", "SoloClap_vl4", 0.012),
        "ch": drum("hh", "hh_closed_vl2_rr1", snaremic=0.4, oh=1.0, room=0.5),
        "oh": drum("hh", "hh_half_vl3_rr2", snaremic=0.4, oh=1.0, room=0.5),
        "shaker": v("LShaker_Shake1D_rr2", 600),
        "ride": drum("flatride", "flatride_ride_vl3_rr1", oh=1.0, room=0.5),
    }
    pn = piano()
    ch1 = reverb(age(norm(pn.chord([41, 52, 57, 60, 64, 67], 2.8, 0.022), 0), 21, 5000), 1.4, 0.2, bright=4000, seed=1201)
    ch2 = reverb(age(norm(pn.chord([38, 53, 57, 60, 65, 67], 2.8, 0.022), 0), 22, 5000), 1.4, 0.2, bright=4000, seed=1202)
    lk = lick(pn, [(72, 1.0), (76, 0.8), (79, 0.9), None, (77, 0.8), (76, 0.7), (72, 0.9), (69, 0.8)], bpm, 0.5, 1.4)
    lk = reverb(age(lk, 23, 5200), 1.6, 0.28, bright=4500, seed=1203)
    return _pat(finish(k, age, d, [("Piano Fmaj9", ch1), ("Piano Dm11", ch2), ("Piano Lick", lk), ("Bass F", bass_note(41))],
                       ("Vinyl", crackle(60 / bpm * 8, 24, 1204)), ("Tambourine", v("Tamb2_Shake_rr3", 600))), 0.18)


# ================================================================ 22. DRIZZLE (chillhop)
def drizzle():
    bpm = 74
    k = Kit("Drizzle", "Chillhop", "Slow and soft in E minor: cajon and muted drums, harp chords, a kalimba lick, rain on the window.",
            ["lofi", "chillhop", "study"], bpm, COLORS("#00e5ff", "#00e5ff"),
            sources="Virtuosity Drums, VCSL cajon/harp/kalimba/percussion, synth sub")
    age = ager(12, 26_000, 5000, 1.4, depth=0.0018)
    cj = cajon()
    d = {
        "kick": kick_layer(st(lp(cj[0], 4500)), 48, 0.4), "kick_cut": 4000,
        "kick2": drum("kick", "kick_snoff_vl3_rr3", -4, kickmic=1.0, oh=0.3, room=1.0),
        "snare": drum("snare", "snare_muted_vl16", -2, snaremic=1.0, oh=0.8, room=1.0),
        "snare2": cj[2], "snare2_name": "Cajon Slap",
        "stick": drum("snare", "snare_crossstick_vl16", -2, snaremic=1.0, oh=0.5, room=0.8),
        "clap": claps("SoloClap_vl3", "Clap_rr3", 0.014),
        "ch": drum("hh", "hh_pedal_vl2_rr2", snaremic=0.3, oh=1.0, room=0.4),
        "oh": drum("hh", "hh_open_vl2_rr2", snaremic=0.3, oh=1.0, room=0.4),
        "shaker": v("Cabasa1_Rub_v2_rr1", 600),
        "ride": drum("ride", "ride_ride_vl2_rr2", oh=1.0, room=0.4),
    }
    hpx, kal = harp(), kalimba()
    ch1 = reverb(age(norm(hpx.chord([40, 52, 59, 62, 66, 71], 3.0, 0.07), 0), 31, 5200), 2.0, 0.3, bright=4500, seed=1301)
    ch2 = reverb(age(norm(hpx.chord([36, 52, 55, 59, 64, 67], 3.0, 0.07), 0), 32, 5200), 2.0, 0.3, bright=4500, seed=1302)
    lk = lick(kal, [(71, 1.0), (74, 0.8), None, (76, 0.9), (79, 0.8), None, (78, 0.7), (74, 0.9)], bpm, 0.5, 1.3)
    lk = reverb(age(lk, 33, 5500), 2.0, 0.35, bright=4500, seed=1303)
    return _pat(finish(k, age, d, [("Harp Em9", ch1), ("Harp Cmaj7", ch2), ("Kalimba Lick", lk), ("Bass E", bass_note(40))],
                       ("Rain", rain(60 / bpm * 8, 1304)), ("Triangle", v("Triangle1_HitM_v1_rr2", 600))), 0.12)


# ================================================================ 23. SMOKE (hard boom bap)
def smoke():
    bpm = 92
    k = Kit("Smoke", "Boom Bap", "Nineties and heavy in C minor: knocking kick, cracking rimshot snare, horn stabs, dark piano, dirty bass.",
            ["boom bap", "hip hop", "90s"], bpm, COLORS("#ff2d55", "#b026ff"),
            sources="Virtuosity Drums, VCSL grand piano/tenor sax/claps, synth sub")
    age = ager(12, 22_000, 7000, 2.4, depth=0.0006, hiss=0.001)
    d = {
        "kick": semis(kick_layer(drum("kick", "kick_snon_vl4_rr3", kickmic=1.0, oh=0.6, room=0.7), 56, 0.6), -1),
        "kick_cut": 5000, "kick_drive": 2.8,
        "kick2": drum("kick", "kick_snon_vl4_rr1", -4, kickmic=1.0, oh=0.4, room=1.2),
        "snare": comp(drum("snare", "snare_rimshot_vl12", -1, snaremic=1.0, oh=0.9, room=0.9), -16, 5, 0.006, 0.08),
        "snare2": drum("snare", "snare_stickshot1_vl8", -2, snaremic=1.0, oh=0.8, room=0.9), "snare2_name": "Stick Shot",
        "stick": drum("snare", "snare_crossstick_vl16", 1, snaremic=1.0, oh=0.5, room=0.7),
        "clap": norm(mix((claps("Clap_rr1", "Clap_rr3", 0.007), 1.0), (claps("SoloClap_vl4", "Clap_rr4", 0.011), 0.8, 0.004)), 0),
        "ch": drum("hh", "hh_closed_vl4_rr3", snaremic=0.5, oh=1.0, room=0.5),
        "oh": drum("hh", "hh_open_vl3_rr1", snaremic=0.5, oh=1.0, room=0.5),
        "shaker": v("Mid_Shaker_Slap_rr1", 800),
        "ride": drum("ride", "ride_bell_vl3_rr1", oh=1.0, room=0.5),
    }
    pn, sx = piano(), sax_stac()
    horns = lambda ms, s: reverb(age(norm(mix(*[(pan(sx.note(m), p), 1.0, j * 0.004) for j, (m, p) in enumerate(ms)]), 0), s, 6000), 0.7, 0.2, seed=s)  # noqa: E731
    h1 = horns([(60, -0.4), (63, 0.3), (67, 0.0), (72, 0.5)], 41)
    h2 = horns([(58, -0.4), (62, 0.3), (65, 0.0), (70, 0.5)], 42)
    dark = reverb(age(norm(pn.chord([36, 48, 55, 58, 63], 2.4, 0.006), 0), 43, 4200, 2.6), 1.6, 0.25, bright=3500, seed=1401)
    return _pat(finish(k, age, d, [("Horns Cm", h1), ("Horns Bb", h2), ("Dark Piano Cm", dark), ("Bass C", bass_note(36, 1.2, 1100))],
                       ("Vinyl", crackle(60 / bpm * 8, 40, 1402, hiss=0.07)), ("Cowbell", v("Cowbell2_Muted_v3", 200))), 0.1)


# ================================================================ 24. CASSETTE (tape lo-fi)
def cassette():
    bpm = 84
    k = Kit("Cassette", "Tape Lo-fi", "A worn cassette in A minor: wobbling FM keys, marimba, glockenspiel, small tight drums, tape hiss.",
            ["lofi", "tape", "bedroom"], bpm, COLORS("#ff2bd6", "#ff2bd6"),
            sources="Virtuosity Drums, VCSL TX81Z/marimba/glockenspiel/percussion, synth sub")
    age = ager(10, 20_000, 4500, 1.8, depth=0.0032, hiss=0.004)
    d = {
        "kick": semis(kick_layer(drum("kick", "kick_snoff_vl4_rr2", kickmic=1.0, oh=0.2, room=0.5), 58, 0.7), 1), "kick_cut": 3000,
        "kick2": drum("kick", "kick_snon_vl3_rr2", -2, kickmic=1.0, oh=0.2, room=0.6),
        "snare": drum("snareoff", "snareoff_offcenter_vl12", 2, snaremic=1.0, oh=0.6, room=0.6),
        "snare2": drum("snare", "snare_halfopen_vl16", 0, snaremic=1.0, oh=0.7, room=0.7), "snare2_name": "Loose Snare",
        "stick": drum("snare", "snare_crossstick_vl12", 3, snaremic=1.0, oh=0.4, room=0.5),
        "clap": claps("Clap_rr1", "SoloClap_vl3", 0.008),
        "ch": drum("hh", "hh_closed_vl3_rr2", 2, snaremic=0.4, oh=1.0, room=0.3),
        "oh": drum("hh", "hh_half_vl4_rr1", 2, snaremic=0.4, oh=1.0, room=0.3),
        "shaker": v("Mid_ShakerDouble_Up_rr1", 900),
        "ride": drum("ride", "ride_ride_vl3_rr1", 2, oh=1.0, room=0.3),
    }
    ep, mr = fmpiano(), marimba()
    ch1 = reverb(age(norm(ep.chord([45, 55, 59, 60, 64], 2.8, 0.015), 0), 51, 3800), 1.5, 0.25, bright=3500, seed=1501)
    ch2 = reverb(age(norm(ep.chord([41, 52, 57, 60, 64], 2.8, 0.015), 0), 52, 3800), 1.5, 0.25, bright=3500, seed=1502)
    lk = mix((lick(mr, [(69, 1.0), None, (72, 0.8), (76, 0.9), None, (74, 0.8), (72, 0.7), (67, 0.9)], bpm, 0.5, 1.0), 1.0),
             (lick(glock(), [None, None, (84, 0.5), None, None, None, (88, 0.4), None], bpm, 0.5, 1.2), 0.5))
    lk = reverb(age(norm(lk, 0), 53, 4500), 1.6, 0.3, bright=4000, seed=1503)
    n = int(60 / bpm * 8 * SR)
    hiss = np.stack([white(n, 1504), white(n, 1505)], axis=1)
    hiss = fade(bp(hiss, 1500, 9000, 1) * 0.3 + lp(hiss, 120) * 0.4 + fit(crackle(n / SR, 4, 1506, hiss=0.0), n) * 0.3, 0.08, 0.08)
    return _pat(finish(k, age, d, [("Keys Am9", ch1), ("Keys Fmaj7", ch2), ("Marimba Lick", lk), ("Bass A", bass_note(45, 1.2, 800))],
                       ("Tape Hiss", hiss), ("Woodblock", v("wood_click3_vl2", 200))), 0.14)


# ================================================================ 25. VELVET (neo-soul)
def velvet():
    bpm = 90
    k = Kit("Velvet", "Neo-Soul", "Warm and behind the beat in B minor: fat snare, clav and FM keys, a vibraphone run, round bass.",
            ["neo-soul", "lofi", "r&b"], bpm, COLORS("#b026ff", "#00e5ff"),
            sources="Virtuosity Drums, VCSL TX81Z/vibraphone/percussion, synth sub")
    age = ager(12, 26_000, 7500, 1.5, depth=0.0009, hiss=0.001)
    d = {
        "kick": kick_layer(drum("kick", "kick_snon_vl4_rr1", -1, kickmic=1.0, oh=0.4, room=0.6), 54, 0.55), "kick_cut": 5000,
        "kick2": drum("kick", "kick_snoff_vl4_rr1", -3, kickmic=1.0, oh=0.3, room=0.9),
        "snare": comp(drum("snare", "snare_center_vl32", -3, snaremic=1.0, oh=0.9, room=1.0), -18, 4, 0.012, 0.11),
        "snare2": drum("snare", "snare_flam_vl12", -2, snaremic=1.0, oh=0.8, room=0.9), "snare2_name": "Flam",
        "stick": drum("snare", "snare_crossstick_vl16", -1, snaremic=1.0, oh=0.6, room=0.9),
        "clap": claps("Clap_rr2", "Clap_rr4", 0.01),
        "ch": drum("hh", "hh_closed_vl4_rr1", -1, snaremic=0.4, oh=1.0, room=0.4),
        "oh": drum("hh", "hh_open_vl3_rr1", -1, snaremic=0.4, oh=1.0, room=0.4),
        "shaker": v("Cabasa1_Hit_rr1", 600),
        "ride": drum("ride", "ride_ride_vl3_rr1", -1, oh=1.0, room=0.4),
    }
    ep, cl, vb = fmpiano(), clav(), vibes()
    ch1 = reverb(age(norm(ep.chord([47, 57, 61, 62, 66], 2.8, 0.02), 0), 61, 5500), 1.4, 0.22, bright=4500, seed=1601)
    ch2 = reverb(age(norm(ep.chord([43, 54, 59, 62, 66, 69], 2.8, 0.02), 0), 62, 5500), 1.4, 0.22, bright=4500, seed=1602)
    cs = mix((cl.chord([59, 62, 66], 0.35, 0.0), 1.0), (cl.note(47, 0.35), 0.8))
    riff = mix((cs, 1.0), (cs, 0.6, 60 / bpm * 0.75), (semis(cs, 2), 0.8, 60 / bpm * 1.5))
    run = lick(vb, [(66, 0.8), (69, 0.8), (71, 0.9), (74, 0.9), (78, 1.0), (81, 0.9), (83, 0.8), (86, 1.0)], bpm, 0.25, 1.6)
    lk = reverb(age(norm(mix((riff, 1.0), (run, 0.7, 60 / bpm * 2)), 0), 63, 6000), 1.6, 0.25, bright=5000, seed=1603)
    return _pat(finish(k, age, d, [("Keys Bm9", ch1), ("Keys Gmaj9", ch2), ("Clav and Vibes", lk), ("Bass B", bass_note(35, 1.3, 850))],
                       ("Vinyl", crackle(60 / bpm * 8, 16, 1604, hiss=0.035)), ("Tambourine", v("Tamb1_Hit_v2_rr1", 600))), 0.2)


def _pat(k, swing):
    k.swing = swing
    variants = {
        "Attic": ("x......x..x.....x.........x.....", "....x.......x.......x.......x..o"),
        "Drizzle": ("x.........x.....x.....x...x.....", "....x.......x.......x.......x..."),
        "Smoke": ("x..x...x..x.....x..x......x..x..", "....x.......x.......x.......x..."),
        "Cassette": ("x.....x...x.....x.....x..x......", "....x.......x.......x.....x.x..."),
        "Velvet": ("x......x.x......x......x.x....x.", "....x.......x.......x.......x..."),
    }
    kick_p, snare_p = variants[k.name]
    k.pattern = {1: kick_p, 2: snare_p, 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 6: "..............x...............x.",
                 12: "x...............................", 13: "x...............................",
                 14: "................x...............", 16: kick_p.replace("x", "x", 1)}
    k.pattern2 = dict(k.pattern)
    k.pattern2[15] = "x..............................."
    del k.pattern2[13]
    return k


ALL3 = [attic, drizzle, smoke, cassette, velvet]
