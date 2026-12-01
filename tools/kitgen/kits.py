"""The ten Padisah factory kits.

Electronic drums are synthesised here; acoustic drums and percussion come
from CC0 recordings (see fetch.py). Pads are numbered like on the device:
1 = bottom-left, 16 = top-right.

Layout shared by the kits:
    13 14 15 16   melodic one-shots and effects
     9 10 11 12   toms, percussion or bass
     5  6  7  8   hats, percussion, cymbal
     1  2  3  4   kick, snare, clap, rim
"""

from dataclasses import dataclass, field
import re
from functools import lru_cache

from dsp import *  # noqa: F403


@dataclass
class Pad:
    pad: int
    name: str
    audio: np.ndarray
    cat: str  # k kick/bass, s snare/clap, h hats/cymbals, p percussion, m melodic, f effects
    choke: int = 0


@dataclass
class Kit:
    name: str
    style: str
    description: str
    tags: list
    bpm: float
    colors: dict  # category -> #rrggbb ("kit" = default)
    pads: list = field(default_factory=list)
    pattern: dict = field(default_factory=dict)  # pad -> 32 steps of 16ths
    swing: float = 0.0
    pattern2: dict = field(default_factory=dict)  # second half of the demo, if different
    sources: str = ""


TARGETS = [  # loudest 30 ms of each sound, dB RMS; first match wins
    (r"Rain|Tape Hiss", -29), (r"Chop|Filter", -9.5), (r"Timpani|Taiko|Boom", -7), (r"Gong|Swell|Cymbal", -13), (r"Wobble|Growl|Braam", -7),
    (r"Hat Roll", -16.5), (r"Siren|Airhorn", -11), (r"Echo Snare", -10),
    (r"Vinyl", -34), (r"Ghost|Soft Tek|Finger|Bendir Tap", -16), (r"Impact", -7), (r"Riser|Sweep|Tape Stop", -13),
    (r"Soft Kick", -6), (r"Kick", -4.5), (r"808|Sub |Reese|Bass|Log Drum|Acid", -5.5), (r"Dum|Davul$|^Bendir$", -6.5),
    (r"Snare|Rimshot|Flam|^Tek|Slap|^Ka$", -9), (r"Clap", -11.5), (r"Closed Hat|Pedal Hat", -16.5),
    (r"Open Hat", -15.5), (r"Shaker|Tambourine|Def", -17.5), (r"Crash", -13), (r"Ride|Zil", -16.5), (r"Tom", -7.5),
    (r"Roll|Bendir", -10),
]
CAT_TARGETS = {"k": -6, "s": -8, "h": -16.5, "p": -11.5, "m": -11, "f": -12}


def balance(kit):
    """Level every pad so the kits sit at one consistent loudness."""
    for p in kit.pads:
        t = next((v for pat, v in TARGETS if re.search(pat, p.name)), CAT_TARGETS[p.cat])
        p.audio = level(p.audio, t)
    return kit


def fin(x, pk=-1.0, maxlen=None, fadeout=None, floor=-64):
    x = trim(x, floor, maxlen=maxlen)
    if fadeout:
        x = fade(x, out=fadeout)
    return norm(x, pk)


# ------------------------------------------------------------ shared instruments
@lru_cache(None)
def vibes():
    return Sampled([f"Vibes_soft_{n}_v2" for n in ("F2", "A2", "C3", "E3", "G3", "B3", "D4", "F4", "A4", "C5", "E5")])


@lru_cache(None)
def fmpiano():
    return Sampled([f"FMPiano_{n}_vl2" for n in ("C2", "E2", "G#2", "C3", "E3", "G#3", "C4", "E4", "G#4", "C5")])


@lru_cache(None)
def kalimba():
    return Sampled(["Mbira6_Normal_MainSpirit_" + n for n in ("B2_k8", "C#3_k7", "D#3_k6", "F#3_k5", "G#3_k4", "B3_k3")])


def fm(freq, dur, ratio=1.0, index=2.0, idx_dec=0.1, idx_floor=0.0, decay=0.3, hold=0.0,
       bend=1.0, tb=0.02, attack=0.0005, fb=0.0):
    """Two operator phase modulation voice."""
    t = tt(dur)
    f = freq * (1 + (bend - 1) * np.exp(-t / tb))
    ph = np.cumsum(f) / SR
    idx = index * np.exp(-t / idx_dec) + idx_floor
    m = np.sin(TAU * ph * ratio)
    if fb:
        m = np.sin(TAU * ph * ratio + fb * m)
    return np.sin(TAU * ph + idx * m) * expenv(len(t), decay, attack, hold)


def stab(midis, dur=0.5, wave="saw", voices=5, detune=0.25, cut=(300, 5200, 0.09), res=0.3,
         amp=(0.002, 0.18, 0.0, 0.1), seed=5, drive=1.4):
    """Chord stab: unison oscillators through a filter envelope."""
    n = int(dur * SR)
    t = np.arange(n) / SR
    src = np.zeros((n, 2))
    for i, m in enumerate(midis):
        src += supersaw(float(hz(m)), dur, voices, detune, seed + i, wave)
    src /= np.sqrt(len(midis))
    lo, hi, dec = cut
    c = lo + (hi - lo) * np.exp(-t / dec)
    y = svf_st(src, c, res)
    return sat((y.T * adsr(n, *amp)).T, drive)


def real_claps(tight=0.008, seed=3):
    """A stack of recorded hand claps."""
    r = rng(seed)
    parts = []
    for i, n in enumerate(("Clap_rr1", "Clap_rr2", "Clap_rr3", "Clap_rr4", "SoloClap_vl3", "SoloClap_vl4")):
        x = norm(vcsl(n), 0)
        parts.append((pan(x, r.uniform(-0.5, 0.5)), r.uniform(0.6, 1.0), i * tight * r.uniform(0.4, 1.0)))
    return mix(*parts)


def crash_src(dark=False):
    x = virt("crash", "crash_crash_vl3_rr1", oh=1.0, room=0.5)
    return lp(x, 7000) if dark else x


def ride_src(bell=False):
    return virt("ride", "ride_bell_vl3_rr1" if bell else "ride_ride_vl3_rr1", oh=1.0, room=0.35)


def reverse(x, dur=1.6):
    y = fade(x[: int(dur * SR)], out=dur * 0.6)[::-1]
    return fade(y, out=0.004)


# ================================================================ 1. VAULT (trap)
def vault():
    k = Kit("Vault", "Trap", "Hard trap drums in F minor: tight kick, long 808s, crisp hats.",
            ["trap", "808", "hip hop"], 140,
            {"kit": "#b026ff", "k": "#ff2d55", "s": "#ffffff", "h": "#b026ff", "p": "#7a5cff", "m": "#00e5ff", "f": "#2f6bff"},
            sources="synth, VCSL claps, Virtuosity crash")
    F1 = float(hz(29))
    kk = kick(0.45, f0=52, fp=165, tp=0.03, fc=1400, tc=0.003, hold=0.035, decay=0.13, drive=2.0, click=0.4,
              click_band=(2500, 11000), click_dec=0.0025)
    kk = peak(peak(kk, 62, 3, 1.2), 320, -4, 1.2)
    sn = snare(0.38, f1=205, f2=370, bend=1.6, tone_dec=0.06, tone=0.55, noise_dec=0.12, band=(1400, 12000),
               noise=0.9, sizzle=0.5, snap=0.7, drive=2.0)
    sn = reverb(shelf(sn, 7000, 3), 0.5, 0.14, seed=3)
    cl = mix((st(clap(0.5, tail=0.075, centre=1350, bright=0.5)), 0.8), (hp(real_claps(), 500), 0.7))
    cl = reverb(sat(cl, 1.6), 0.7, 0.2, seed=4)
    ch = hat(0.07, 0.022, scale=1.55, lo=8000, hi=16000, noise=0.25)
    oh_ = hat(0.6, 0.2, scale=1.55, lo=7500, hi=16000, noise=0.3, sustain=0.25)
    snap = reverb(bp(white(int(0.08 * SR), 5), 1800, 4200) * np.exp(-tt(0.08) / 0.008), 0.35, 0.3, seed=5)
    cr = shelf(hp(crash_src(), 500), 9000, 3)
    b_long = sub808(F1, 2.6, decay=1.1, drive=2.4, blip=2.2, click=0.12)
    b_short = sub808(F1, 0.7, decay=0.22, drive=4.5, blip=2.6, click=0.2, tone=5000)
    b_glide = sub808(F1 * 2, 2.0, decay=0.9, drive=2.6, blip=1.6, glide=(-12, 0.18, 0.35))
    tm = tom(98, 0.5, 0.18, bend=1.9, drive=1.8)
    bell = widen(fm(float(hz(77)), 1.6, ratio=3.5, index=3.2, idx_dec=0.25, decay=0.45), 0.3)
    bell = reverb(delay(bell, 60 / 140 * 0.75, 0.45, 0.28), 1.6, 0.25, seed=6)
    ch_ = reverb(choir([53, 56, 60, 65], 1.4, "ah"), 2.2, 0.4, seed=7)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 4, -1), -1), "s"),
        Pad(3, "Clap", fin(loud(cl, 3, -1.5), -1.5), "s"),
        Pad(4, "Snap", fin(snap, -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -7), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7), "h", 1),
        Pad(7, "Low Tom", fin(loud(tm, 3), -3), "p"),
        Pad(8, "Crash", fin(cr, -5, 2.6, 0.9), "h"),
        Pad(9, "808 Long F", fin(loud(b_long, 2, -0.8), -0.8, 2.6, 0.1), "k", 2),
        Pad(10, "808 Punch F", fin(loud(b_short, 2, -0.8), -0.8), "k", 2),
        Pad(11, "808 Glide F", fin(loud(b_glide, 2, -0.8), -0.8, 2.0, 0.1), "k", 2),
        Pad(12, "Rim", fin(rim(0.1, 1850, 520), -5), "p"),
        Pad(13, "Bell F", fin(bell, -5, 2.4, 0.3), "m"),
        Pad(14, "Choir Fm", fin(ch_, -5, 2.6, 0.4), "m"),
        Pad(15, "Riser", fin(riser(60 / 140 * 4, tone=float(hz(41)), seed=8), -5), "f"),
        Pad(16, "Impact", fin(impact(2.4, seed=9), -2, 2.4, 0.5), "f"),
    ]
    k.pattern = {1: "x.....x...x.....x.....x...x..x..", 2: "........x...............x.......",
                 3: "........x...............x.....o.", 5: "x.x.x.x.x.xxx.x.x.x.x.x.xxxxx.x.",
                 6: "..............x.................", 9: "x.........x.....................",
                 10: "................x.....x...x.....", 13: "x.....o.....o...................", 14: "................x..............."}
    return k


# ================================================================ 2. CLUB (house)
def club():
    k = Kit("Club", "House", "Classic house in A minor: round kick, 909 style snare and hats, piano chords.",
            ["house", "909", "dance"], 124,
            {"kit": "#00e5ff", "k": "#2f6bff", "s": "#ffffff", "h": "#00e5ff", "p": "#30d158", "m": "#ff2bd6", "f": "#b026ff"},
            sources="synth, VCSL claps/percussion/TX81Z, Virtuosity ride")
    kk = kick(0.55, f0=49, fp=135, tp=0.05, fc=700, tc=0.004, hold=0.04, decay=0.19, drive=1.5, click=0.22,
              click_band=(1500, 7000), click_dec=0.004)
    kk = peak(kk, 55, 2.5, 1.0)
    sn = snare(0.36, f1=185, f2=330, bend=1.35, tone_dec=0.08, tone=0.8, noise_dec=0.14, band=(1100, 10000),
               noise=0.75, sizzle=0.3, snap=0.4, drive=1.5)
    sn = reverb(sn, 0.6, 0.12, seed=13)
    cl = mix((st(clap(0.55, tail=0.095, centre=1150)), 0.9), (hp(real_claps(0.006, 5), 400), 0.6))
    cl = reverb(cl, 0.9, 0.22, seed=14)
    ch = hat(0.09, 0.03, scale=1.4, lo=7000, hi=15000, noise=0.5, seed=33)
    oh_ = hat(0.5, 0.17, scale=1.4, lo=6500, hi=15000, noise=0.5, sustain=0.3, seed=33)
    shk = vcsl("Mid_ShakerDouble_Down_rr1", 900)
    rd = hp(ride_src(), 700)
    t_lo = tom(105, 0.5, 0.2, bend=1.5, noise=0.08)
    t_hi = tom(165, 0.4, 0.16, bend=1.5, noise=0.08)
    cg = vcsl("Quinto_HitN_v3_rr1")
    tb = vcsl("Tamb1_Hit_v2_rr1", 600)
    pno = fmpiano()
    am7 = reverb(sat(pno.chord([45, 57, 60, 64, 67], 1.8, 0.004), 1.3), 1.2, 0.2, seed=15)
    fmaj = reverb(sat(pno.chord([41, 57, 60, 64, 69], 1.8, 0.004), 1.3), 1.2, 0.2, seed=16)
    ob = fm(float(hz(33)), 0.6, ratio=1.0, index=2.6, idx_dec=0.09, idx_floor=0.5, decay=0.2, hold=0.05)
    ob = sat(ob + 0.5 * fm(float(hz(45)), 0.6, 2.0, 1.5, 0.05, decay=0.12), 1.8)
    stb = stab([57, 60, 64, 67], 0.45, voices=5, cut=(500, 6500, 0.07), res=0.35)
    stb = reverb(delay(stb, 60 / 124 * 0.75, 0.4, 0.22), 1.1, 0.22, seed=17)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 3), -1.5), "s"),
        Pad(3, "Clap", fin(loud(cl, 3), -1.5), "s"),
        Pad(4, "Rim", fin(rim(0.1, 1650, 470, drive=2.2), -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7), "h", 1),
        Pad(7, "Shaker", fin(shk, -7), "p"),
        Pad(8, "Ride", fin(rd, -7, 2.2, 0.8), "h"),
        Pad(9, "Low Tom", fin(loud(t_lo, 2), -3), "p"),
        Pad(10, "High Tom", fin(loud(t_hi, 2), -3), "p"),
        Pad(11, "Conga", fin(cg, -4, 1.0), "p"),
        Pad(12, "Tambourine", fin(tb, -7, 0.8), "p"),
        Pad(13, "Piano Am7", fin(am7, -4, 2.4, 0.4), "m"),
        Pad(14, "Piano Fmaj7", fin(fmaj, -4, 2.4, 0.4), "m"),
        Pad(15, "Organ Bass A", fin(loud(ob, 3), -2), "k"),
        Pad(16, "Stab Am", fin(stb, -5, 2.0, 0.3), "m"),
    ]
    k.pattern = {1: "x...x...x...x...x...x...x...x...", 3: "....x.......x.......x.......x...",
                 5: "x.o.x.o.x.o.x.o.x.o.x.o.x.o.x.o.", 6: "..x...x...x...x...x...x...x...x.",
                 7: ".o.o.o.o.o.o.o.o.o.o.o.o.o.o.o.o", 13: "x.....x.........................",
                 14: "................x.....x.........", 15: "..x...x..x....x...x...x..x....x."}
    return k


# ================================================================ 3. CONCRETE (techno)
def concrete():
    k = Kit("Concrete", "Techno", "Warehouse techno: driving kick with rumble, dark claps, metal and acid.",
            ["techno", "industrial", "dark"], 134,
            {"kit": "#ffffff", "k": "#ff2d55", "s": "#ffffff", "h": "#8e8e93", "p": "#2f6bff", "m": "#b026ff", "f": "#00e5ff"},
            sources="synth, VCSL bass drum/claps, Virtuosity crash")
    kk = kick(0.5, f0=47, fp=120, tp=0.06, fc=1100, tc=0.003, hold=0.05, decay=0.17, drive=2.6, click=0.3,
              click_band=(2000, 9000), click_dec=0.003)
    kk = peak(peak(kk, 50, 3, 1.0), 250, -3, 1.0)
    # rumble: the kick through a long dark reverb, low-passed and ducked by the kick
    tail = reverb(kk, 1.2, 1.0, pre=0.03, bright=2000, seed=21, lowcut=30)[: int(0.447 * SR)]
    tail = lp(mono(tail) - fit(kk, len(tail)) * 0.0, 110, 4)
    duck = 1 - np.exp(-np.maximum(np.arange(len(tail)) / SR - 0.06, 0) / 0.05)
    rumble = sat(norm(tail * duck, 0) * 0.55, 2.5)
    rk = mix((kk, 1.0), (fade(rumble, 0.03), 0.6))
    cl = mix((st(clap(0.6, tail=0.11, centre=950, bright=0.2)), 1.0), (lp(real_claps(0.01, 7), 5000), 0.5))
    cl = reverb(sat(cl, 2.0), 1.6, 0.35, bright=5000, seed=22)
    sn = snare(0.3, f1=170, f2=290, tone_dec=0.05, tone=0.5, noise_dec=0.09, band=(700, 7000), noise=1.0,
               sizzle=0.2, snap=0.6, drive=3.0)
    ch = hat(0.06, 0.018, scale=1.7, lo=8500, hi=17000, noise=0.6, seed=35)
    oh_ = hat(0.45, 0.14, scale=1.25, lo=5500, hi=14000, noise=0.4, sustain=0.2, seed=36)
    t = tt(1.4)
    rd = hp(metal(1.4, 2.1, 37) * np.exp(-t / 0.4), 5000, 4)
    cr = crash_src(dark=True)
    tm = sat(tom(72, 0.6, 0.22, bend=2.2, tb=0.03, noise=0.2), 1.8)
    blip = reverb(fm(880, 0.2, ratio=1.41, index=4, idx_dec=0.03, decay=0.04), 0.8, 0.3, seed=23)
    clang = fm(310, 1.0, ratio=2.76, index=5, idx_dec=0.3, idx_floor=1.0, decay=0.22) + fm(463, 1.0, 3.31, 4, 0.2, decay=0.15) * 0.7
    clang = reverb(sat(clang, 2.0), 1.4, 0.35, bright=6000, seed=24)
    shk = shaker(0.1, 0.012, 0.02, 6000, 15000)
    rave = stab([57, 60, 64, 69], 0.5, voices=7, detune=0.4, cut=(1500, 7000, 0.2), res=0.2,
                amp=(0.002, 0.25, 0.0, 0.1), drive=2.4)
    rave = reverb(hp(rave, 220), 1.8, 0.3, bright=6000, seed=25)
    n = int(0.5 * SR)
    acid_src = osc(np.full(n, float(hz(33))), "saw")
    acid = sat(svf(acid_src, 180 + 2600 * np.exp(-np.arange(n) / SR / 0.12), 0.88) * adsr(n, 0.002, 0.2, 0.3, 0.08), 2.4)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Rumble Kick", fin(loud(rk, 2, -0.5), -0.5), "k"),
        Pad(3, "Clap", fin(loud(cl, 3), -2, 2.0, 0.4), "s"),
        Pad(4, "Snare", fin(loud(sn, 4), -2), "s"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Ride", fin(rd, -9), "h"),
        Pad(8, "Crash", fin(cr, -6, 2.6, 0.9), "h"),
        Pad(9, "Low Tom", fin(loud(tm, 3), -3), "p"),
        Pad(10, "Blip", fin(blip, -6, 1.0), "p"),
        Pad(11, "Clang", fin(clang, -5, 2.0, 0.4), "p"),
        Pad(12, "Shaker", fin(shk, -9), "p"),
        Pad(13, "Rave Stab Am", fin(rave, -4, 2.2, 0.4), "m"),
        Pad(14, "Acid A", fin(loud(acid, 3), -3), "m"),
        Pad(15, "Riser", fin(riser(60 / 134 * 8, 200, 11000, seed=26), -5), "f"),
        Pad(16, "Impact", fin(impact(2.6, 110, 30, seed=27, decay=2.4), -2, 2.6, 0.6), "f"),
    ]
    k.pattern = {2: "x...x...x...x...x...x...x...x...", 3: "....x.......x.......x.......x...",
                 5: "xxoxxxoxxxoxxxoxxxoxxxoxxxoxxxox", 6: "..x...x...x...x...x...x...x...x.",
                 7: "x...x...x...x...x...x...x...x...", 10: "...x......x..x.....x......x..x..",
                 14: "..x..x.x..x..x.x..x..x.x..x.xx.x", 13: "................x..............."}
    return k


# ================================================================ 4. BREAKLINE (drum & bass)
def breakline():
    k = Kit("Breakline", "Drum & Bass", "Fast and punchy: short kick, cracking layered snare, live hats, reese bass.",
            ["dnb", "jungle", "breaks"], 174,
            {"kit": "#30d158", "k": "#30d158", "s": "#ffffff", "h": "#00e5ff", "p": "#2f6bff", "m": "#b026ff", "f": "#ff2bd6"},
            sources="synth, Virtuosity Drums, VCSL percussion")
    kk = kick(0.3, f0=58, fp=210, tp=0.022, fc=1800, tc=0.0025, hold=0.02, decay=0.085, drive=2.2, click=0.45,
              click_band=(2500, 10000), click_dec=0.002)
    kk = peak(peak(kk, 95, 3, 1.0), 400, -3, 1.2)
    real_sn = virt("snare", "snare_rimshot_vl12", snaremic=1.0, oh=0.8, room=0.6)
    body = snare(0.4, f1=215, f2=380, bend=1.4, tone_dec=0.055, tone=1.0, noise_dec=0.07, noise=0.5, sizzle=0.2, snap=0.4)
    sn = mix((st(body), 0.8), (hp(norm(real_sn, 0), 280), 0.9))
    sn = comp(sat(peak(sn, 210, 3, 1.2), 2.0), -16, 4, 0.006, 0.07)
    sn = reverb(shelf(sn, 6000, 3), 0.45, 0.12, seed=31)
    gh = virt("snare", "snare_center_vl28", snaremic=1.0, oh=0.6, room=0.3)
    sn2 = sat(virt("snareoff", "snareoff_center_vl12", snaremic=1.0, oh=0.7, room=0.5), 2.5)
    ch = hp(virt("hh", "hh_closed_vl4_rr1", snaremic=0.3, oh=1.0, room=0.2), 3500)
    oh_ = hp(virt("hh", "hh_open_vl3_rr1", snaremic=0.3, oh=1.0, room=0.2), 2500)
    shk = vcsl("Mid_ShakerHighFaster_Down_rr1", 900)
    cr = hp(crash_src(), 400)
    rd = hp(ride_src(), 900)
    tm = sat(virt("ltom", "ltom_center_vl16", kickmic=0.5, snaremic=0.5, oh=1.0, room=0.6), 1.6)
    bg = vcsl("BongoH_Hit1_v3_rr1")
    rm = virt("snare", "snare_crossstick_vl16", snaremic=1.0, oh=0.6, room=0.3)
    F1 = float(hz(29))
    n = int(1.8 * SR)
    t = np.arange(n) / SR
    raw = osc(np.full(n, F1 * 2 ** (0.17 / 12)), "saw") + osc(np.full(n, F1 * 2 ** (-0.17 / 12)), "saw", 0.37)
    raw += 0.5 * (osc(np.full(n, F1 * 2 * 2 ** (0.1 / 12)), "saw", 0.6) + osc(np.full(n, F1 * 2 * 2 ** (-0.12 / 12)), "saw", 0.1))
    rs = sat(svf(raw * 0.4, 260 + 700 * (0.5 + 0.5 * np.sin(TAU * 0.9 * t - 1.2)), 0.45), 3.0)
    rs = rs * adsr(n, 0.004, 0.3, 0.9, 0.15)
    reese = mix((st(lp(rs, 140, 4)), 1.0), (widen(hp(rs, 140, 4), 0.5, 0.007), 0.9))
    subn = sat(osc(np.full(int(1.2 * SR), F1)) * adsr(int(1.2 * SR), 0.004, 0.4, 0.8, 0.12), 1.5)
    padc = stab([53, 60, 63, 67, 70], 2.4, voices=7, detune=0.3, cut=(900, 2600, 1.0), res=0.1,
                amp=(0.25, 0.8, 0.7, 0.9), drive=1.1)
    padc = reverb(padc, 2.6, 0.45, seed=32)
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 5, -0.8), -0.8, 0.75, 0.2), "s"),
        Pad(3, "Ghost Snare", fin(gh, -6, 0.6), "s"),
        Pad(4, "Dirty Snare", fin(loud(sn2, 4), -2, 0.7), "s"),
        Pad(5, "Closed Hat", fin(ch, -7, 0.35), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7, 1.2, 0.3), "h", 1),
        Pad(7, "Shaker", fin(shk, -8), "p"),
        Pad(8, "Crash", fin(cr, -5, 2.4, 0.8), "h"),
        Pad(9, "Ride", fin(rd, -7, 1.6, 0.6), "h"),
        Pad(10, "Tom", fin(loud(tm, 3), -3, 1.2, 0.3), "p"),
        Pad(11, "Bongo", fin(bg, -5, 0.8), "p"),
        Pad(12, "Rim", fin(rm, -5, 0.4), "p"),
        Pad(13, "Reese F", fin(loud(reese, 3), -2, 1.8, 0.12), "k", 2),
        Pad(14, "Sub F", fin(subn, -2), "k", 2),
        Pad(15, "Pad Fm9", fin(padc, -5, 3.2, 0.6), "m"),
        Pad(16, "Impact", fin(impact(2.0, 160, 38, seed=33, decay=1.6), -2, 2.0, 0.5), "f"),
    ]
    k.pattern = {1: "x.........x.....x.........x.....", 2: "....x.......x.......x.......x...",
                 3: ".......o.o.....o.......o.o....oo", 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.",
                 7: ".o.o.o.o.o.o.o.o.o.o.o.o.o.o.o.o", 9: "", 13: "x...............x.........x.....", 15: "x..............................."}
    return k


# ================================================================ 5. DUST (boom bap / lo-fi)
def dusty(x, bits=12, rate=26_000, cutoff=6500, drive=1.6, seed=3):
    return tape(crush(lp(x, 9000), bits, rate), cutoff, drive, seed)


def dust():
    k = Kit("Dust", "Boom Bap / Lo-fi", "Real drums through an old sampler and tape: thick kick, crunchy snare, vinyl, jazz chords in D minor.",
            ["boom bap", "lofi", "hip hop"], 86,
            {"kit": "#ffd60a", "k": "#ff2d55", "s": "#ffd60a", "h": "#ffffff", "p": "#30d158", "m": "#00e5ff", "f": "#8e8e93"},
            sources="Virtuosity Drums, VCSL vibraphone/TX81Z/kalimba/percussion, synth sub")
    rk = norm(virt("kick", "kick_snon_vl4_rr1", kickmic=1.0, oh=0.6, room=0.8), 0)
    sub_ = st(kick(0.4, f0=52, fp=110, tp=0.04, fc=300, tc=0.004, hold=0.03, decay=0.12, drive=1.3, click=0.0))
    kk = dusty(semis(mix((rk, 1.0), (sub_, 0.6)), -2), cutoff=4500, drive=2.2)
    kk = peak(kk, 70, 3, 1.0)
    rk2 = norm(virt("kick", "kick_snoff_vl4_rr2", kickmic=1.0, oh=0.3, room=1.2), 0)
    kk2 = dusty(semis(rk2, -4), cutoff=3200, drive=1.8, seed=4)
    rs = virt("snare", "snare_center_vl36", snaremic=1.0, oh=0.8, room=1.0)
    sn = dusty(semis(comp(norm(rs, 0), -18, 5, 0.008, 0.09), -1.5), cutoff=7000, drive=2.4, seed=5)
    rs2 = virt("snare", "snare_buzz_vl10", snaremic=1.0, oh=0.6, room=0.8)
    sn2 = dusty(semis(norm(rs2, 0), -3), bits=10, cutoff=5500, drive=2.0, seed=6)
    xs = dusty(norm(virt("snare", "snare_crossstick_vl16", snaremic=1.0, oh=0.5, room=0.9), 0), cutoff=6000, seed=7)
    cp = dusty(norm(mix((pan(vcsl("SoloClap_vl4"), -0.2), 1.0), (pan(vcsl("SoloClap_vl3"), 0.25), 0.8, 0.009)), 0), cutoff=6000, seed=8)
    ch = dusty(hp(norm(virt("hh", "hh_closed_vl3_rr2", snaremic=0.4, oh=1.0, room=0.4), 0), 2500), cutoff=8000, drive=1.3, seed=9)
    oh_ = dusty(hp(norm(virt("hh", "hh_half_vl4_rr1", snaremic=0.4, oh=1.0, room=0.4), 0), 2000), cutoff=8000, drive=1.3, seed=10)
    shk = dusty(norm(vcsl("LShaker_Shake1D_rr2"), 0), cutoff=7500, drive=1.2, seed=11)
    rd = dusty(hp(norm(ride_src(), 0), 600), cutoff=7500, drive=1.2, seed=12)
    tb = dusty(norm(vcsl("Tamb2_Hit_v2_rr2"), 0), cutoff=7000, drive=1.2, seed=13)
    vb = vibes().chord([50, 57, 60, 64, 65], 2.6, 0.03)  # Dm9
    vb = reverb(dusty(norm(vb, 0), cutoff=5200, drive=1.5, seed=14), 1.4, 0.2, bright=4000, seed=41)
    ep = fmpiano().chord([46, 53, 57, 62, 65], 2.6, 0.015)  # Bbmaj7
    ep = reverb(dusty(norm(ep, 0), cutoff=4200, drive=1.7, seed=15), 1.4, 0.2, bright=4000, seed=42)
    kal = kalimba()
    beat = 60 / 86 / 2
    lick = mix(*[(kal.note(m, 1.2), g, i * beat) for i, (m, g) in enumerate([(69, 1.0), (72, 0.8), (74, 0.9), (77, 0.7)])])
    lick = reverb(dusty(norm(lick, 0), cutoff=5500, drive=1.4, seed=16), 1.6, 0.3, bright=4500, seed=43)
    bs = lp(fmpiano().note(38, 1.4), 900, 4) + 0.0
    bs = dusty(norm(mix((bs, 1.0), (st(osc(np.full(int(1.2 * SR), float(hz(38))) ) * adsr(int(1.2 * SR), 0.004, 0.5, 0.5, 0.2)), 0.5)), 0),
               cutoff=2500, drive=2.0, seed=17)
    k.pads = [
        Pad(1, "Kick", fin(loud(kk, 2, -0.6), -0.6, 0.9), "k"),
        Pad(2, "Snare", fin(loud(sn, 5, -1), -1, 0.9), "s"),
        Pad(3, "Side Stick", fin(xs, -4, 0.5), "p"),
        Pad(4, "Clap", fin(loud(cp, 3), -3, 0.7), "s"),
        Pad(5, "Closed Hat", fin(ch, -7, 0.3), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7, 0.9, 0.25), "h", 1),
        Pad(7, "Shaker", fin(shk, -8, 0.5), "p"),
        Pad(8, "Ride", fin(rd, -8, 1.8, 0.6), "h"),
        Pad(9, "Soft Kick", fin(loud(kk2, 4), -1, 0.9), "k"),
        Pad(10, "Dusty Snare", fin(loud(sn2, 4), -2, 0.9), "s"),
        Pad(11, "Tambourine", fin(tb, -8, 0.7), "p"),
        Pad(12, "Vinyl", fin(hp(crackle(60 / 86 * 8, 26, 44), 60), -14, floor=-90), "f"),
        Pad(13, "Vibes Dm9", fin(vb, -4, 3.2, 0.6), "m"),
        Pad(14, "Keys Bbmaj7", fin(ep, -4, 3.2, 0.6), "m"),
        Pad(15, "Kalimba Lick", fin(lick, -5, 3.2, 0.6), "m"),
        Pad(16, "Bass D", fin(loud(bs, 3), -2, 1.3, 0.15), "k"),
    ]
    k.swing = 0.16
    k.pattern = {1: "x......x..x.....x......x.x......", 2: "....x.......x.......x.......x...",
                 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 6: "..............x...............x.",
                 12: "x...............................", 13: "x...............................",
                 14: "................x...............", 16: "x......x..x.....o......o.o......"}
    return k


# ================================================================ 6. NEON DRIVE (synthwave)
def neon_drive():
    k = Kit("Neon Drive", "Synthwave", "1980s drum machine in E minor: gated snare and toms, cowbell, brass and bass.",
            ["synthwave", "80s", "retro"], 104,
            {"kit": "#ff2bd6", "k": "#2f6bff", "s": "#ff2bd6", "h": "#00e5ff", "p": "#b026ff", "m": "#00e5ff", "f": "#ffffff"},
            sources="synth, Virtuosity crash")
    gate = (0.2, 0.035)
    kk = kick(0.4, f0=56, fp=160, tp=0.03, fc=1000, tc=0.004, hold=0.03, decay=0.11, drive=1.8, click=0.35,
              click_band=(1500, 6000), click_dec=0.005)
    kk = reverb(peak(kk, 70, 3, 1.0), 1.0, 0.1, gate=(0.12, 0.03), seed=51, lowcut=300)
    sn = snare(0.3, f1=180, f2=320, bend=1.3, tone_dec=0.09, tone=0.9, noise_dec=0.11, band=(800, 9000), noise=0.9,
               sizzle=0.25, snap=0.5, drive=1.8)
    sn = reverb(sn, 1.8, 0.75, pre=0.012, bright=8000, damp=0.7, gate=gate, seed=52)
    cl = reverb(clap(0.5, tail=0.08, centre=1100), 1.6, 0.6, gate=gate, seed=53)
    ch = hat(0.07, 0.025, scale=1.3, lo=7000, hi=14000, noise=0.6, seed=38)
    oh_ = hat(0.5, 0.16, scale=1.3, lo=6500, hi=14000, noise=0.6, sustain=0.3, seed=38)
    cb = cowbell(540, 0.45, 0.08, 0.25)
    cr = reverb(hp(crash_src(), 600), 1.6, 0.3, seed=54)
    toms = [reverb(tom(f, 0.45, 0.17, bend=1.6, tb=0.05, noise=0.1), 1.6, 0.6, gate=(0.22, 0.04), seed=55 + i)
            for i, f in enumerate((82, 123, 165))]
    tb = shaker(0.12, 0.004, 0.03, 6500, 13000) + 0.4 * hp(metal(0.12, 3.0, 39), 8000) * np.exp(-tt(0.12) / 0.03)
    E1 = float(hz(40))
    n = int(0.5 * SR)
    bsrc = osc(np.full(n, E1), "saw") + 0.6 * osc(np.full(n, E1 * 1.005), "sq", 0.3)
    bass = sat(svf(bsrc * 0.5, 150 + 1800 * np.exp(-np.arange(n) / SR / 0.1), 0.35) * adsr(n, 0.002, 0.25, 0.5, 0.08), 1.8)
    brass = stab([52, 59, 64, 67], 1.1, voices=7, detune=0.22, cut=(600, 5200, 0.35), res=0.15,
                 amp=(0.03, 0.5, 0.6, 0.25), drive=1.3)
    brass = reverb(brass, 1.8, 0.28, seed=58)
    beat = 60 / 104 / 4
    arp = mix(*[(widen(fm(float(hz(m)), 0.6, 2.0, 2.2, 0.08, decay=0.16), 0.3), 1.0, i * beat)
                for i, m in enumerate((64, 67, 71, 76, 71, 67))])
    arp = reverb(delay(arp, beat * 3, 0.45, 0.3), 1.8, 0.25, seed=59)
    sweep = riser(1.6, 9000, 250, seed=60)
    sweep = (sweep.T * np.linspace(1, 0, len(sweep)) ** 0.2).T
    k.pads = [
        Pad(1, "Kick", fin(loud(kk, 2, -0.5), -0.5), "k"),
        Pad(2, "Gated Snare", fin(loud(sn, 4, -1), -1), "s"),
        Pad(3, "Gated Clap", fin(loud(cl, 3), -2), "s"),
        Pad(4, "Rim", fin(rim(0.1, 1500, 420, drive=2.0), -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Cowbell", fin(cb, -6), "p"),
        Pad(8, "Crash", fin(cr, -6, 2.6, 0.9), "h"),
        Pad(9, "Low Tom", fin(loud(toms[0], 3), -2), "p"),
        Pad(10, "Mid Tom", fin(loud(toms[1], 3), -2), "p"),
        Pad(11, "High Tom", fin(loud(toms[2], 3), -2), "p"),
        Pad(12, "Tambourine", fin(tb, -9), "p"),
        Pad(13, "Bass E", fin(loud(bass, 3), -2), "k"),
        Pad(14, "Brass Em", fin(brass, -4, 2.6, 0.4), "m"),
        Pad(15, "Arp Em", fin(arp, -5, 3.0, 0.5), "m"),
        Pad(16, "Sweep", fin(sweep, -6), "f"),
    ]
    k.pattern = {1: "x.......x.x.....x.......x.x.....", 2: "....x.......x.......x.......x...",
                 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 6: "..............x...............x.",
                 13: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.", 14: "x...............................",
                 9: "............................x...", 10: "..........................x.....", 11: "........................x......."}
    return k


# ================================================================ 7. MEMPHIS (phonk)
def memphis():
    k = Kit("Memphis", "Phonk", "Distorted and lo-fi in C# minor: clipped 808, gritty snare, four tuned cowbells.",
            ["phonk", "memphis", "drift"], 130,
            {"kit": "#ff2d55", "k": "#ff2d55", "s": "#ffffff", "h": "#8e8e93", "p": "#b026ff", "m": "#00e5ff", "f": "#2f6bff"},
            sources="synth, VCSL claps, Virtuosity crash")
    grit = lambda x, d=2.5: sat(crush(x, 10, 24_000), d)  # noqa: E731
    Cs1 = float(hz(25))
    kk = kick(0.4, f0=55, fp=180, tp=0.028, fc=1200, tc=0.003, hold=0.03, decay=0.12, drive=2.4, click=0.4)
    kk = grit(peak(kk, 65, 4, 1.0), 1.3)
    sn = snare(0.32, f1=220, f2=400, bend=1.3, tone_dec=0.05, tone=0.6, noise_dec=0.1, band=(1200, 8000), noise=1.0,
               sizzle=0.3, snap=0.6, drive=1.8)
    sn = grit(sn, 1.4)
    cl = grit(mono(mix((st(clap(0.4, tail=0.06, centre=1400)), 1.0), (hp(real_claps(0.005, 9), 600), 0.5))), 2.0)
    ch = grit(hat(0.06, 0.02, scale=1.5, lo=7000, hi=14000, noise=0.4, seed=40), 1.5)
    oh_ = grit(hat(0.4, 0.13, scale=1.5, lo=6500, hi=14000, noise=0.4, sustain=0.25, seed=40), 1.5)
    shk = grit(shaker(0.1, 0.015, 0.02), 1.3)
    cr = crush(mono(hp(crash_src(), 600)), 10, 16_000)
    b_long = clip(norm(sub808(Cs1 * 2, 2.2, decay=0.95, drive=6.0, blip=2.0, click=0.2, tone=6000), 0) * 1.5, 1.0, 0.15)
    b_short = clip(norm(sub808(Cs1 * 2, 0.6, decay=0.18, drive=7.0, blip=2.4, click=0.3, tone=7000), 0) * 1.8, 1.0, 0.15)
    tm = grit(tom(90, 0.4, 0.15, bend=2.0), 2.5)
    n = int(1.1 * SR)
    stop = osc(float(hz(61)) * np.linspace(1, 0.08, n) ** 1.5, "saw") * np.linspace(1, 0, n) ** 0.5
    stop = reverb(lp(sat(stop, 2.0), 3500), 1.0, 0.25, seed=61)
    bells = []
    for m in (73, 76, 78, 80):  # C#5 E5 F#5 G#5
        f = float(hz(m)) / 1.4815 / 2 * 1.0  # upper square lands on the note
        c = cowbell(f * 2, 0.9, 0.1, 0.2, drive=2.0)
        bells.append(reverb(grit(c, 1.0), 0.7, 0.18, seed=62 + m))
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Snare", fin(loud(sn, 3, -1), -1), "s"),
        Pad(3, "Clap", fin(loud(cl, 3), -2), "s"),
        Pad(4, "Rim", fin(grit(rim(0.1, 1900, 560), 1.5), -5), "p"),
        Pad(5, "Closed Hat", fin(ch, -8), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -8), "h", 1),
        Pad(7, "Shaker", fin(shk, -9), "p"),
        Pad(8, "Crash", fin(cr, -7, 2.0, 0.7), "h"),
        Pad(9, "808 Long C#", fin(b_long, -1, 2.2, 0.1), "k", 2),
        Pad(10, "808 Punch C#", fin(b_short, -1), "k", 2),
        Pad(11, "Tom", fin(loud(tm, 3), -3), "p"),
        Pad(12, "Tape Stop", fin(stop, -6, 1.8, 0.3), "f"),
        Pad(13, "Cowbell C#", fin(bells[0], -4, 1.0), "m"),
        Pad(14, "Cowbell E", fin(bells[1], -4, 1.0), "m"),
        Pad(15, "Cowbell F#", fin(bells[2], -4, 1.0), "m"),
        Pad(16, "Cowbell G#", fin(bells[3], -4, 1.0), "m"),
    ]
    k.pattern = {1: "x.....x.x.......x.....x.x.......", 2: "....x.......x.......x.......x...",
                 5: "x.xxx.x.x.xxx.x.x.xxx.x.x.xxxxxx", 9: "x.....x.........x.....x.........",
                 13: "x..x..x.....x...x..x..x.........", 14: "..........x...x...........x.....",
                 15: "............................x...", 16: "........x...............x.....x."}
    return k


# ================================================================ 8. LIVE ROOM (acoustic)
def live_room():
    k = Kit("Live Room", "Acoustic", "A real drum kit recorded in a room: close microphones blended with overheads and room.",
            ["acoustic", "rock", "live"], 112,
            {"kit": "#ffffff", "k": "#ff2d55", "s": "#ffffff", "h": "#ffd60a", "p": "#2f6bff", "m": "#30d158", "f": "#30d158"},
            sources="Virtuosity Drums, VCSL percussion")
    d = lambda drum, name, **m: norm(virt(drum, name, **m), 0)  # noqa: E731
    kk = d("kick", "kick_snon_vl4_rr1", kickmic=1.0, oh=0.5, room=0.5)
    kk = comp(peak(peak(peak(kk, 65, 4, 1.0), 380, -5, 1.2), 3800, 5, 1.0), -14, 4, 0.012, 0.1)
    sn = d("snare", "snare_center_vl36", snaremic=1.0, oh=0.9, room=0.7)
    sn = comp(shelf(peak(sn, 200, 3, 1.2), 6000, 3), -15, 4, 0.01, 0.09)
    rs = comp(d("snare", "snare_rimshot_vl12", snaremic=1.0, oh=0.9, room=0.7), -15, 4, 0.01, 0.09)
    xs = d("snare", "snare_crossstick_vl16", snaremic=1.0, oh=0.7, room=0.5)
    fl = comp(d("snare", "snare_flam_vl12", snaremic=1.0, oh=0.9, room=0.7), -15, 4, 0.01, 0.09)
    hh = lambda n: hp(d("hh", n, snaremic=0.35, oh=1.0, room=0.3), 300)  # noqa: E731
    tl = comp(d("ltom", "ltom_center_vl16", kickmic=0.6, snaremic=0.4, oh=1.0, room=0.7), -16, 3, 0.015, 0.12)
    th = comp(d("htom", "htom_center_vl16", kickmic=0.3, snaremic=0.6, oh=1.0, room=0.7), -16, 3, 0.015, 0.12)
    k.pads = [
        Pad(1, "Kick", fin(loud(kk, 2, -0.6), -0.6, 1.0, 0.2), "k"),
        Pad(2, "Snare", fin(loud(sn, 3, -1), -1, 1.2, 0.3), "s"),
        Pad(3, "Rimshot", fin(loud(rs, 3, -1), -1, 1.2, 0.3), "s"),
        Pad(4, "Side Stick", fin(xs, -4, 0.6), "p"),
        Pad(5, "Closed Hat", fin(hh("hh_closed_vl4_rr1"), -6, 0.4), "h", 1),
        Pad(6, "Open Hat", fin(hh("hh_open_vl3_rr1"), -6, 2.0, 0.6), "h", 1),
        Pad(7, "Pedal Hat", fin(hh("hh_pedal_vl3_rr1"), -8, 0.4), "h", 1),
        Pad(8, "Crash", fin(crash_src(), -4, 3.0, 1.0), "h"),
        Pad(9, "Floor Tom", fin(loud(tl, 2), -2, 1.6, 0.4), "p"),
        Pad(10, "Rack Tom", fin(loud(th, 2), -2, 1.4, 0.4), "p"),
        Pad(11, "Ride", fin(ride_src(), -6, 2.4, 0.8), "h"),
        Pad(12, "Ride Bell", fin(ride_src(True), -6, 2.2, 0.8), "h"),
        Pad(13, "Half Open Hat", fin(hh("hh_half_vl4_rr1"), -6, 0.9, 0.2), "h", 1),
        Pad(14, "Flam", fin(loud(fl, 3, -1), -1, 1.2, 0.3), "s"),
        Pad(15, "Tambourine", fin(vcsl("Tamb1_Hit_v2_rr1", 600), -7, 0.9), "p"),
        Pad(16, "Cowbell", fin(vcsl("Cowbell1_Hit_v4"), -6, 0.9), "p"),
    ]
    k.pattern = {1: "x.......x.x.....x.....x.x.x.....", 2: "....x.......x.......x.......x...",
                 5: "x.x.x.x.x.x.x.x.x.x.x.x.x.x.....", 8: "x...............................",
                 13: "..............x.................", 10: "............................x.x.", 9: "..............................ox"}
    return k


# ================================================================ 9. TROPIC (afro / amapiano / latin)
def tropic():
    k = Kit("Tropic", "Afro / Latin", "Hand percussion with a soft club kick and log drum bass in A minor.",
            ["afrobeats", "amapiano", "latin", "percussion"], 112,
            {"kit": "#30d158", "k": "#2f6bff", "s": "#ffffff", "h": "#ffd60a", "p": "#30d158", "m": "#ff2bd6", "f": "#00e5ff"},
            sources="VCSL percussion/kalimba, Virtuosity Drums, synth kick and log drum")
    v = lambda n: norm(vcsl(n), 0)  # noqa: E731
    kk = kick(0.45, f0=50, fp=115, tp=0.05, fc=500, tc=0.005, hold=0.04, decay=0.15, drive=1.3, click=0.12,
              click_band=(1000, 5000), click_dec=0.005)
    kk = peak(kk, 58, 3, 1.0)
    xs = norm(virt("snare", "snare_crossstick_vl16", snaremic=1.0, oh=0.7, room=0.6), 0)
    rsn = reverb(mix((xs, 1.0), (st(rim(0.1, 1750, 500)), 0.25)), 0.6, 0.15, seed=71)
    cl = reverb(hp(real_claps(0.007, 11), 300), 0.7, 0.18, seed=72)
    ch = hp(norm(vcsl("HiHat_HitC_v4_rr1"), 0), 2500)
    oh_ = hp(norm(vcsl("HiHat_HitO_rr1"), 0), 2000)

    def logdrum(m, dur=0.9):
        f = float(hz(m))
        x = fm(f, dur, ratio=1.0, index=3.4, idx_dec=0.07, idx_floor=0.35, decay=0.3, hold=0.03, bend=1.9, tb=0.014)
        x = x + 0.25 * fm(f * 2, dur, 1.0, 2.0, 0.03, decay=0.08)
        return lp(sat(x, 2.2, 0.1), 3200)

    kch = kalimba().chord([57, 64, 69, 72, 76], 2.0, 0.035)
    kch = reverb(norm(kch, 0), 1.3, 0.22, seed=73)
    ag = mix((pan(v("Agogo_High_v3_rr1"), 0.2), 1.0), (pan(v("Agogo_Low_v2_rr1"), -0.2), 0.9, 60 / 112 / 2))
    k.pads = [
        Pad(1, "Kick", loud(kk, 2, -0.5), "k"),
        Pad(2, "Rim Snare", fin(loud(rsn, 3), -2, 0.7), "s"),
        Pad(3, "Clap", fin(loud(cl, 3), -2, 0.9), "s"),
        Pad(4, "Shaker", fin(norm(vcsl("Mid_ShakerDouble_Down_rr1", 900), 0), -7), "p"),
        Pad(5, "Closed Hat", fin(ch, -7, 0.35), "h", 1),
        Pad(6, "Open Hat", fin(oh_, -7, 1.4, 0.4), "h", 1),
        Pad(7, "Clave", fin(v("Claves1_Hit_v3"), -5, 0.5), "p"),
        Pad(8, "Cowbell", fin(v("Cowbell2_Normal_v3"), -6, 0.9), "p"),
        Pad(9, "Conga Low", fin(v("Tumba_HitN_v2_rr1"), -3, 1.0), "p"),
        Pad(10, "Conga Mid", fin(v("Conga_HitN_v3_rr1"), -3, 1.0), "p"),
        Pad(11, "Conga High", fin(v("Quinto_HitN_v3_rr1"), -3, 1.0), "p"),
        Pad(12, "Bongo", fin(v("BongoH_Hit1_v3_rr1"), -4, 0.8), "p"),
        Pad(13, "Log Drum A", fin(loud(logdrum(33), 4), -1.5), "k", 2),
        Pad(14, "Log Drum E", fin(loud(logdrum(40), 4), -1.5), "k", 2),
        Pad(15, "Kalimba Am", fin(kch, -4, 2.6, 0.5), "m"),
        Pad(16, "Agogo", fin(ag, -6, 1.2), "p"),
    ]
    k.pattern = {1: "x.....x...x.....x.....x...x.....", 2: "....x.......x.......x.......x..x",
                 4: "x.oxx.oxx.oxx.oxx.oxx.oxx.oxx.ox", 7: "x..x..x...x.x...x..x..x...x.x...",
                 9: "......x.......x.......x.......x.", 10: "..x.......xx......x.......xx....",
                 11: ".....x...x.......o...x...x.....o", 13: "x..x......x..x..x..x............",
                 14: "......................x..x..x.x.", 15: "x..............................."}
    return k


# ================================================================ 10. SARAY (oriental percussion)
def saray():
    k = Kit("Saray", "Oriental", "Darbuka, bendir, davul, def and zil: recorded Middle Eastern percussion.",
            ["oriental", "darbuka", "percussion", "turkish"], 100,
            {"kit": "#dcff2a", "k": "#ff2d55", "s": "#dcff2a", "h": "#ffffff", "p": "#00e5ff", "m": "#b026ff", "f": "#b026ff"},
            sources="VCSL darbuka/frame drum/bass drum/tambourine/finger cymbals")
    v = lambda n: norm(vcsl(n), 0)  # noqa: E731
    room = lambda x, s: reverb(x, 0.6, 0.1, seed=s)  # noqa: E731
    dum = room(peak(v("Darbuka_1_hit_vl2_rr1"), 140, 3, 1.0), 81)
    tek = room(shelf(v("Darbuka_2_hit_vl2_rr1"), 5000, 3), 82)
    ka = room(shelf(v("Darbuka_3_hit_vl2_rr1"), 5000, 3), 83)
    slap = room(v("Darbuka_4_hit_vl2_rr1"), 84)
    fing = room(v("Darbuka_5_hit_vl2_rr1"), 85)
    tek2 = room(v("Darbuka_2_hit_vl1_rr2"), 86)
    davul = peak(lp(v("BDrumNew_hit_v7_rr1"), 5000), 60, 3, 1.0)
    stick = v("wood_click_ff")
    roll = mix(*[(v("Darbuka_3_hit_vl1_rr1") if i % 2 else v("Darbuka_2_hit_vl1_rr1"), 0.45 + 0.55 * (i / 7) ** 1.5, i * 60 / 100 / 8)
                 for i in range(8)])
    k.pads = [
        Pad(1, "Dum", fin(loud(dum, 3, -0.8), -0.8, 1.2, 0.3), "k"),
        Pad(2, "Tek", fin(loud(tek, 2, -1.5), -1.5, 0.7), "s"),
        Pad(3, "Ka", fin(loud(ka, 2), -2.5, 0.6), "s"),
        Pad(4, "Slap", fin(loud(slap, 2), -2.5, 0.8), "s"),
        Pad(5, "Finger", fin(fing, -6, 0.6), "p"),
        Pad(6, "Soft Tek", fin(tek2, -6, 0.6), "p"),
        Pad(7, "Darbuka Roll", fin(roll, -3, 1.2), "p"),
        Pad(8, "Zil", fin(norm(vcsl("Fing_Cymb", 1200), 0), -7, 2.6, 0.9), "h"),
        Pad(9, "Bendir", fin(v("HDrumL_Hit_v3_rr1"), -2, 2.0, 0.6), "k"),
        Pad(10, "Bendir Muted", fin(v("HDrumL_HitMuted_v3_rr1"), -3, 1.0), "p"),
        Pad(11, "Small Bendir", fin(v("HDrumS_Hit_v3_rr1"), -3, 1.6, 0.5), "p"),
        Pad(12, "Bendir Tap", fin(norm(vcsl("HDrumS_Hand_v1_rr1", 180), 0), -5, 0.6), "p"),
        Pad(13, "Davul", fin(loud(davul, 3, -0.8), -0.8, 2.2, 0.7), "k"),
        Pad(14, "Davul Stick", fin(stick, -5, 0.5), "p"),
        Pad(15, "Def", fin(norm(vcsl("Tamb1_Hit_v2_rr1", 600), 0), -6, 0.9), "h"),
        Pad(16, "Def Shake", fin(norm(vcsl("Tamb1_Shake_rr1", 600), 0), -8, 1.0), "h"),
    ]
    # maksum / duyek feel
    k.pattern = {1: "x.......x.......x.......x.......", 2: "..x...x.....x.....x...x.....x...",
                 3: "....o.....o...o.....o.....o...oo", 13: "x...............x...............",
                 15: "....x.......x.......x.......x...", 8: "x...............................",
                 7: "........................x......."}
    return k


ALL = [vault, club, concrete, breakline, dust, neon_drive, memphis, live_room, tropic, saray]
