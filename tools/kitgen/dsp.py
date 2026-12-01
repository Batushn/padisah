"""Sound design building blocks for the Padisah factory kits.

Everything works on float64 numpy arrays at SR. Mono signals are 1-D,
stereo signals are (n, 2).
"""

import glob
import pathlib
from fractions import Fraction

import numpy as np
import soundfile as sf
from scipy import signal

SR = 48_000
CACHE = pathlib.Path(__file__).parent / "cache"
TAU = 2 * np.pi


# ---------------------------------------------------------------- basics
def tt(dur):
    return np.arange(int(dur * SR)) / SR


def rng(seed):
    return np.random.default_rng(seed)


def white(n, seed=1):
    return rng(seed).uniform(-1, 1, n)


def st(x):
    """Make stereo."""
    return x if x.ndim == 2 else np.stack([x, x], axis=1)


def mono(x):
    return x.mean(axis=1) if x.ndim == 2 else x


def fit(x, n):
    if len(x) >= n:
        return x[:n]
    pad = [(0, n - len(x))] + [(0, 0)] * (x.ndim - 1)
    return np.pad(x, pad)


def mix(*parts):
    """Sum signals of different lengths; (signal, gain) or (signal, gain, offset_seconds)."""
    items = []
    for p in parts:
        if isinstance(p, tuple):
            x, g = p[0], p[1]
            off = int(p[2] * SR) if len(p) > 2 else 0
        else:
            x, g, off = p, 1.0, 0
        items.append((x, g, off))
    stereo = any(x.ndim == 2 for x, _, _ in items)
    n = max(len(x) + off for x, _, off in items)
    out = np.zeros((n, 2)) if stereo else np.zeros(n)
    for x, g, off in items:
        if stereo:
            x = st(x)
        out[off : off + len(x)] += x * g
    return out


def db(v):
    return 10 ** (v / 20)


def norm(x, peak_db=-1.0):
    p = np.abs(x).max()
    return x * (db(peak_db) / p) if p > 0 else x


def fade(x, out=0.01, inn=0.0):
    x = x.copy()
    n = min(int(out * SR), len(x))
    if n > 1:
        w = np.cos(np.linspace(0, np.pi / 2, n)) ** 2
        x[-n:] = (x[-n:].T * w).T
    m = min(int(inn * SR), len(x))
    if m > 1:
        w = np.sin(np.linspace(0, np.pi / 2, m)) ** 2
        x[:m] = (x[:m].T * w).T
    return x


def trim(x, floor_db=-66, tail=0.02, maxlen=None):
    """Cut the silent tail and fade it out."""
    m = np.abs(mono(x)) if x.ndim == 2 else np.abs(x)
    thr = m.max() * db(floor_db)
    idx = np.nonzero(m > thr)[0]
    end = len(x) if len(idx) == 0 else min(len(x), idx[-1] + int(tail * SR))
    if maxlen:
        end = min(end, int(maxlen * SR))
    return fade(x[:end], out=min(0.03, end / SR / 4))


def onset(x, back=0.0008, thr=0.03):
    """Cut the silence before the hit."""
    m = np.abs(mono(x))
    i = int(np.argmax(m > thr * m.max()))
    i = max(0, i - int(back * SR))
    return fade(x[i:], out=0.0, inn=0.0004)


def expenv(n, decay, attack=0.0003, hold=0.0):
    t = np.arange(n) / SR
    e = np.where(t < hold, 1.0, np.exp(-(t - hold) / decay))
    if attack > 0:
        e *= 1 - np.exp(-t / attack)
    return e


# ---------------------------------------------------------------- filters
def _sos(kind, f, order):
    f = np.clip(np.asarray(f, dtype=float), 10, SR / 2 - 200)
    return signal.butter(order, f, kind, fs=SR, output="sos")


def lp(x, f, order=2):
    return signal.sosfilt(_sos("low", f, order), x, axis=0)


def hp(x, f, order=2):
    return signal.sosfilt(_sos("high", f, order), x, axis=0)


def bp(x, lo, hi, order=2):
    return signal.sosfilt(_sos("band", [lo, hi], order), x, axis=0)


def peak(x, f, gain_db, q=1.0):
    """RBJ peaking EQ."""
    a = 10 ** (gain_db / 40)
    w = TAU * f / SR
    al = np.sin(w) / (2 * q)
    b = [1 + al * a, -2 * np.cos(w), 1 - al * a]
    aa = [1 + al / a, -2 * np.cos(w), 1 - al / a]
    return signal.lfilter(np.array(b) / aa[0], np.array(aa) / aa[0], x, axis=0)


def shelf(x, f, gain_db, high=True):
    a = 10 ** (gain_db / 40)
    w = TAU * f / SR
    cs, sn = np.cos(w), np.sin(w)
    al = sn / 2 * np.sqrt(2)
    r = 2 * np.sqrt(a) * al
    s = -1 if high else 1
    b = [a * ((a + 1) - s * (a - 1) * cs + r), s * 2 * a * ((a - 1) - s * (a + 1) * cs), a * ((a + 1) - s * (a - 1) * cs - r)]
    aa = [(a + 1) + s * (a - 1) * cs + r, -s * 2 * ((a - 1) + s * (a + 1) * cs), (a + 1) + s * (a - 1) * cs - r]
    return signal.lfilter(np.array(b) / aa[0], np.array(aa) / aa[0], x, axis=0)


def svf(x, cutoff, res=0.2, mode="lp"):
    """Time-varying state variable filter (TPT). cutoff: array or scalar in Hz."""
    n = len(x)
    cutoff = np.broadcast_to(np.asarray(cutoff, dtype=float), (n,))
    g = np.tan(np.pi * np.clip(cutoff, 20, SR * 0.45) / SR)
    k = 2 - 2 * min(max(res, 0.0), 0.98)
    out = np.empty(n)
    ic1 = ic2 = 0.0
    xs = x.tolist()
    gs = g.tolist()
    for i in range(n):
        gi = gs[i]
        a1 = 1.0 / (1.0 + gi * (gi + k))
        a2 = gi * a1
        a3 = gi * a2
        v3 = xs[i] - ic2
        v1 = a1 * ic1 + a2 * v3
        v2 = ic2 + a2 * ic1 + a3 * v3
        ic1 = 2 * v1 - ic1
        ic2 = 2 * v2 - ic2
        if mode == "lp":
            out[i] = v2
        elif mode == "bp":
            out[i] = v1
        else:
            out[i] = xs[i] - k * v1 - v2
    return out


def svf_st(x, cutoff, res=0.2, mode="lp"):
    if x.ndim == 1:
        return svf(x, cutoff, res, mode)
    return np.stack([svf(x[:, 0], cutoff, res, mode), svf(x[:, 1], cutoff, res, mode)], axis=1)


# ---------------------------------------------------------------- dynamics / colour
def sat(x, drive=1.5, asym=0.0):
    """tanh saturation, level-compensated; asym adds even harmonics."""
    y = np.tanh(x * drive + asym * (x * drive) ** 2)
    y = y / np.tanh(drive)
    if asym:
        y = y - y.mean(axis=0)
    return y


def clip(x, ceiling=0.9, knee=0.25):
    """Soft clipper used as a simple limiter."""
    a = np.abs(x)
    lin = ceiling * (1 - knee)
    over = np.maximum(a - lin, 0)
    span = ceiling - lin
    y = np.where(a <= lin, a, lin + span * np.tanh(over / span))
    return np.sign(x) * y


def loud(x, gain_db=6.0, peak_db=-0.6):
    """Push into the soft clipper, then normalise."""
    return norm(clip(norm(x, 0) * db(gain_db), 1.0, 0.35), peak_db)


def st_loud(x, win=0.03):
    """Loudest short window of the sound, in dB RMS."""
    m = mono(x) ** 2
    n = int(win * SR)
    if len(m) <= n:
        return 10 * np.log10(m.mean() + 1e-12)
    c = np.cumsum(np.concatenate([[0.0], m]))
    return 10 * np.log10(((c[n:] - c[:-n]) / n).max() + 1e-12)


def level(x, target_db, ceiling_db=-0.5):
    """Bring the loudest moment to target_db; peaks above the ceiling are soft clipped."""
    for _ in range(4):
        x = x * db(target_db - st_loud(x))
        if np.abs(x).max() <= db(ceiling_db) * 1.001:
            break
        x = clip(x, db(ceiling_db), 0.5)
    return x


def comp(x, thr_db=-18, ratio=4, attack=0.004, release=0.08, makeup=True):
    """Feed-forward compressor on the linked peak."""
    m = np.abs(mono(x))
    a_c = np.exp(-1 / (attack * SR))
    r_c = np.exp(-1 / (release * SR))
    env = np.empty(len(m))
    e = 0.0
    ml = m.tolist()
    for i in range(len(ml)):
        v = ml[i]
        c = a_c if v > e else r_c
        e = c * e + (1 - c) * v
        env[i] = e
    lvl = 20 * np.log10(np.maximum(env, 1e-9))
    gr = np.where(lvl > thr_db, (thr_db - lvl) * (1 - 1 / ratio), 0.0)
    g = db(gr)
    y = (x.T * g).T
    return norm(y, 20 * np.log10(max(np.abs(x).max(), 1e-9))) if makeup else y


def crush(x, bits=12, rate=26_000):
    """Old sampler: decimate without anti-aliasing (the gritty fold-over),
    quantise, then reconstruct through a clean output filter."""
    step = SR / rate
    idx = np.round(np.arange(0, len(x) - 1, step)).astype(int)
    y = x[idx]
    q = 2 ** (bits - 1)
    y = np.round(y * q) / q
    fr = Fraction(SR, rate)
    return fit(signal.resample_poly(y, fr.numerator, fr.denominator, axis=0), len(x))


def wow(x, depth=0.0012, rate=0.7, flutter=0.00015, seed=3):
    """Tape wow and flutter (modulated delay)."""
    n = len(x)
    t = np.arange(n) / SR
    ph = rng(seed).uniform(0, TAU)
    d = depth * (1 + np.sin(TAU * rate * t + ph)) / 2 + flutter * np.sin(TAU * 9.3 * t)
    pos = np.clip(np.arange(n) - d * SR, 0, n - 1)
    if x.ndim == 1:
        return np.interp(pos, np.arange(n), x)
    return np.stack([np.interp(pos, np.arange(n), x[:, c]) for c in (0, 1)], axis=1)


def tape(x, cutoff=7000, drive=1.6, seed=3, hiss=0.0015):
    y = wow(x, seed=seed)
    y = sat(lp(hp(y, 45), cutoff, 2), drive, 0.15)
    if hiss:
        h = lp(white(len(y), seed + 9), 6000) * hiss * np.abs(y).max()
        y = y + (st(h) if y.ndim == 2 else h)
    return y


def resample(x, ratio):
    """Play back `ratio` times faster (pitch up when ratio > 1)."""
    fr = Fraction(1 / ratio).limit_denominator(240)
    return signal.resample_poly(x, fr.numerator, fr.denominator, axis=0)


def semis(x, n):
    return resample(x, 2 ** (n / 12))


def widen(x, amount=0.35, delay=0.011):
    """Stereo width for a mono signal: decorrelate with a short all-pass style delay."""
    x = mono(x)
    d = int(delay * SR)
    side = hp(np.concatenate([np.zeros(d), x[:-d]]) if d < len(x) else x * 0, 300) * amount
    return np.stack([x + side, x - side], axis=1)


def pan(x, p):
    x = mono(x)
    a = (p + 1) * np.pi / 4
    return np.stack([x * np.cos(a), x * np.sin(a)], axis=1) * np.sqrt(2)


# ---------------------------------------------------------------- reverb
def make_ir(decay=1.2, pre=0.008, bright=9000, damp=0.45, seed=7, er=True):
    """Synthetic stereo impulse response: sparse early reflections plus a
    diffuse tail whose highs die faster than its lows."""
    n = int((decay * 1.3 + pre + 0.05) * SR)
    t = np.arange(n) / SR
    out = np.zeros((n, 2))
    for c in (0, 1):
        r = rng(seed * 13 + c)
        nz = r.standard_normal(n)
        lo = lp(nz, 1400) * 10 ** (-3 * t / decay)
        hi = hp(lp(nz, bright), 1400) * 10 ** (-3 * t / (decay * damp))
        tail = (lo * 1.2 + hi) * (1 - np.exp(-t / 0.012))
        if er:
            taps = np.zeros(n)
            for _ in range(14):
                i = int(r.uniform(0.003, 0.07) * SR)
                taps[i] += r.uniform(0.3, 1.0) * r.choice([-1, 1]) * np.exp(-i / SR / 0.04)
            tail = tail / np.sqrt((tail**2).sum()) + 0.5 * taps / np.sqrt((taps**2).sum())
        out[:, c] = tail
    out = hp(out, 180)
    p = int(pre * SR)
    out = np.concatenate([np.zeros((p, 2)), out])
    return out / np.sqrt((out**2).sum() / 2)


def reverb(x, decay=1.2, mix_=0.25, pre=0.008, bright=9000, damp=0.45, seed=7, lowcut=200, gate=None):
    """Convolution reverb; returns stereo dry+wet. gate=(hold, release) for an 80s gated tail."""
    xs = st(x)
    ir = make_ir(decay, pre, bright, damp, seed)
    src = hp(xs, lowcut)
    wet = np.stack([signal.fftconvolve(src[:, c], ir[:, c]) for c in (0, 1)], axis=1)
    wet *= np.sqrt((mono(xs) ** 2).sum() / max((mono(wet) ** 2).sum(), 1e-12))
    if gate:
        hold, rel = gate
        t = np.arange(len(wet)) / SR
        g = np.where(t < hold, 1.0, np.exp(-(t - hold) / rel))
        wet = (wet.T * g).T
    return mix((xs, 1.0), (wet, mix_))


def delay(x, time=0.25, fb=0.4, mix_=0.3, lowpass=4500, taps=5, ping=True):
    xs = st(x)
    parts = [(xs, 1.0)]
    cur = xs
    for i in range(1, taps + 1):
        cur = lp(cur, lowpass)
        tap = cur[:, ::-1] if (ping and i % 2) else cur
        parts.append((tap, mix_ * fb ** (i - 1), time * i))
    return mix(*parts)


# ---------------------------------------------------------------- oscillators
def osc(freq, wave="sin", phase=0.0):
    """freq: array of Hz per sample."""
    ph = phase + np.cumsum(freq) / SR
    if wave == "sin":
        return np.sin(TAU * ph)
    p = ph % 1.0
    dt = np.maximum(freq / SR, 1e-9)
    if wave == "saw":
        y = 2 * p - 1
        return y - _blep(p, dt)
    if wave == "sq":
        y = np.where(p < 0.5, 1.0, -1.0)
        return y + _blep(p, dt) - _blep((p + 0.5) % 1.0, dt)
    if wave == "tri":
        return 2 * np.abs(2 * p - 1) - 1
    raise ValueError(wave)


def _blep(p, dt):
    y = np.zeros_like(p)
    a = p < dt
    x = p[a] / dt[a]
    y[a] = x + x - x * x - 1
    b = p > 1 - dt
    x = (p[b] - 1) / dt[b]
    y[b] = x * x + x + x + 1
    return y


def hz(midi):
    return 440.0 * 2 ** ((np.asarray(midi, dtype=float) - 69) / 12)


def supersaw(freq, dur, voices=7, detune=0.14, seed=5, wave="saw"):
    """Detuned unison, stereo. detune in semitones (total spread)."""
    n = int(dur * SR)
    r = rng(seed)
    out = np.zeros((n, 2))
    for v in range(voices):
        off = (v / (voices - 1) - 0.5) * 2 * detune if voices > 1 else 0.0
        f = np.full(n, freq * 2 ** (off / 12)) if np.isscalar(freq) else freq * 2 ** (off / 12)
        y = osc(f, wave, r.uniform())
        p = (v / (voices - 1) - 0.5) * 1.6 if voices > 1 else 0.0
        a = (p + 1) * np.pi / 4
        out[:, 0] += y * np.cos(a)
        out[:, 1] += y * np.sin(a)
    return out / np.sqrt(voices)


def adsr(n, a=0.005, d=0.1, s=0.6, r=0.1, hold=None):
    """hold: seconds the note is held before release (default: until n - r)."""
    t = np.arange(n) / SR
    hold = (n / SR - r) if hold is None else hold
    e = np.where(t < a, t / max(a, 1e-6), s + (1 - s) * np.exp(-(t - a) / max(d, 1e-6)))
    lvl = np.interp(hold, t, e)
    return np.where(t < hold, e, lvl * np.exp(-(t - hold) / max(r / 4, 1e-6)))


# ---------------------------------------------------------------- drums
def kick(dur=0.6, f0=48, fp=150, tp=0.045, fc=900, tc=0.004, hold=0.03, decay=0.22,
         drive=1.6, asym=0.15, click=0.25, click_band=(1800, 9000), click_dec=0.004, seed=1):
    """Sine body with a two stage pitch drop, saturation and a noise click."""
    t = tt(dur)
    f = f0 + (fp - f0) * np.exp(-t / tp) + (fc - fp) * np.exp(-t / tc)
    # harmonics are rich in the punch and fade to a clean sub in the tail,
    # while the amplitude envelope itself stays untouched
    heat = 0.35 + 0.65 * np.exp(-t / (tp * 2.5))
    x = sat(osc(f) * heat, drive, asym) / (np.tanh(heat * drive) / np.tanh(drive)) * expenv(len(t), decay, 0.0004, hold)
    ck = bp(white(len(t), seed), *click_band) * np.exp(-t / click_dec)
    x = x + ck * click / max(np.abs(ck).max(), 1e-9)
    return fade(hp(x, 24), 0.02)


def sub808(freq=43.65, dur=1.6, decay=0.7, drive=2.2, blip=1.8, tb=0.012, click=0.15,
           glide=None, tone=3500, seed=2):
    """808 style bass. glide=(semitones, start, time) bends the pitch during the note."""
    t = tt(dur)
    f = freq * (1 + (blip - 1) * np.exp(-t / tb))
    if glide:
        st_, start, time = glide
        k = np.clip((t - start) / time, 0, 1)
        k = k * k * (3 - 2 * k)
        f = f * 2 ** (st_ * k / 12)
    heat = 0.55 + 0.45 * np.exp(-t / max(decay * 0.5, 0.05))
    x = sat(osc(f) * heat, drive, 0.08) / (np.tanh(heat * drive) / np.tanh(drive)) * expenv(len(t), decay, 0.0006, 0.05)
    x = lp(x, tone)
    ck = bp(white(len(t), seed), 1500, 7000) * np.exp(-t / 0.003)
    return fade(hp(x + ck * click / np.abs(ck).max(), 22), 0.03)


def snare(dur=0.4, f1=190, f2=335, bend=1.5, tb=0.012, tone_dec=0.075, tone=0.7,
          noise_dec=0.13, band=(900, 11000), noise=0.8, sizzle=0.35, snap=0.5,
          drive=1.6, seed=11):
    t = tt(dur)
    fe = 1 + (bend - 1) * np.exp(-t / tb)
    body = osc(f1 * fe) * np.exp(-t / tone_dec) + 0.55 * osc(f2 * fe, phase=0.2) * np.exp(-t / (tone_dec * 0.7))
    nz = white(len(t), seed)
    wires = bp(nz, *band) * np.exp(-t / noise_dec)
    wires *= 1 + 0.5 * osc(np.full(len(t), f1 * 0.5)) * np.exp(-t / 0.05)
    siz = hp(white(len(t), seed + 1), 6500) * np.exp(-t / (noise_dec * 0.6))
    sn = hp(white(len(t), seed + 2), 3000) * np.exp(-t / 0.0025)
    x = body * tone + norm(wires, 0) * noise + norm(siz, 0) * sizzle + norm(sn, 0) * snap
    x *= 1 - np.exp(-t / 0.0003)
    return fade(hp(sat(x * 0.7, drive, 0.1), 110), 0.03)


def clap(dur=0.6, bursts=(0.0, 0.011, 0.022, 0.034), centre=1250, width=2.2, tail=0.085,
         burst_dec=0.007, bright=0.4, seed=21):
    t = tt(dur)
    nz = white(len(t), seed)
    body = bp(nz, centre / width, centre * width, 2)
    body = peak(body, centre, 6, 1.5)
    top = hp(white(len(t), seed + 1), 5000) * bright
    env = np.zeros(len(t))
    for b in bursts[:-1]:
        m = t >= b
        env[m] = np.maximum(env[m], np.exp(-(t[m] - b) / burst_dec))
    b = bursts[-1]
    m = t >= b
    env[m] = np.maximum(env[m], np.exp(-(t[m] - b) / tail))
    return fade(hp((body + top) * env, 350), 0.03)


METAL = np.array([205.3, 304.4, 369.6, 522.7, 540.0, 800.0])


def metal(dur, scale=1.0, seed=31):
    """Six detuned squares: the classic analogue cymbal source."""
    n = int(dur * SR)
    r = rng(seed)
    out = np.zeros(n)
    for f in METAL * scale:
        out += osc(np.full(n, f), "sq", r.uniform())
    return out / 6


def hat(dur=0.08, decay=0.03, scale=1.45, lo=6500, hi=15000, noise=0.35, attack=0.0002, seed=31, sustain=0.0):
    """Analogue style hat: metallic squares + noise through a band-pass."""
    t = tt(dur)
    src = metal(dur, scale, seed) + white(len(t), seed + 5) * noise
    x = hp(bp(src, lo * 0.6, hi), lo, 4)
    env = np.exp(-t / decay) * (1 - sustain) + sustain * np.exp(-t / (decay * 4))
    return fade(x * env * (1 - np.exp(-t / attack)), 0.01)


def tom(freq=110, dur=0.5, decay=0.2, bend=1.7, tb=0.035, noise=0.12, drive=1.4, seed=41):
    t = tt(dur)
    f = freq * (1 + (bend - 1) * np.exp(-t / tb))
    x = osc(f) * expenv(len(t), decay, 0.0005, 0.01) + 0.25 * osc(f * 1.52) * np.exp(-t / (decay * 0.4))
    nz = bp(white(len(t), seed), 600, 6000) * np.exp(-t / 0.012)
    return fade(hp(sat(x + nz * noise / np.abs(nz).max(), drive, 0.1), 40), 0.03)


def rim(dur=0.12, f1=1700, f2=480, decay=0.012, drive=3.0, seed=51):
    t = tt(dur)
    x = osc(np.full(len(t), f1), "tri") * np.exp(-t / decay) + 0.7 * osc(np.full(len(t), f2)) * np.exp(-t / (decay * 1.8))
    ck = hp(white(len(t), seed), 2500) * np.exp(-t / 0.0015)
    return hp(sat(x + ck * 0.8, drive), 250)


def cowbell(freq=540, dur=0.5, decay=0.09, tail=0.35, drive=1.5):
    """Two squares a fifth-ish apart through a band-pass (TR-808 cowbell)."""
    t = tt(dur)
    x = osc(np.full(len(t), freq), "sq") + osc(np.full(len(t), freq * 1.4815), "sq", 0.3)
    x = bp(x, freq * 3.2, freq * 6.5, 1) + 0.25 * bp(x, freq * 0.9, freq * 1.6, 1)
    env = 0.75 * np.exp(-t / (decay * 0.25)) + 0.35 * np.exp(-t / tail)
    return fade(sat(x * env * (1 - np.exp(-t / 0.0003)), drive), 0.03)


def perc_sine(freq, dur=0.25, decay=0.06, bend=1.25, tb=0.01, drive=1.3, click=0.2, seed=61):
    """Short tuned drum: 808 conga / clave / block."""
    t = tt(dur)
    f = freq * (1 + (bend - 1) * np.exp(-t / tb))
    x = osc(f) * expenv(len(t), decay, 0.0003)
    ck = hp(white(len(t), seed), 2000) * np.exp(-t / 0.002)
    return sat(x + ck * click, drive)


def shaker(dur=0.14, attack=0.02, decay=0.035, lo=5000, hi=14000, seed=71):
    t = tt(dur)
    x = bp(white(len(t), seed), lo, hi)
    env = np.minimum(t / attack, 1) ** 2 * np.exp(-np.maximum(t - attack, 0) / decay)
    return x * env


# ---------------------------------------------------------------- fx
def riser(dur=2.0, f_lo=300, f_hi=9000, seed=81, tone=None):
    t = tt(dur)
    k = t / dur
    cut = f_lo * (f_hi / f_lo) ** (k**1.5)
    l = svf(white(len(t), seed), cut, 0.55, "bp")
    r = svf(white(len(t), seed + 1), cut * 1.07, 0.55, "bp")
    x = np.stack([l, r], axis=1)
    if tone:
        f = tone * 2 ** (k**2 * 2)
        x = x + 0.25 * supersaw(f, dur, 5, 0.3, seed)
    x = (x.T * (0.05 + k**2)).T
    return fade(x, out=0.004)


def impact(dur=2.2, f_hi=140, f_lo=32, seed=91, decay=1.8):
    t = tt(dur)
    f = f_lo + (f_hi - f_lo) * np.exp(-t / 0.12)
    subd = sat(osc(f) * expenv(len(t), 0.6, 0.001, 0.05), 2.0)
    hit = bp(white(len(t), seed), 200, 7000) * np.exp(-t / 0.05)
    return mix((st(subd), 1.0), (reverb(hit, decay, 1.6, bright=6000, seed=seed), 0.6))


def crackle(dur=2.0, density=28, seed=101, hiss=0.05):
    """Vinyl surface noise."""
    n = int(dur * SR)
    r = rng(seed)
    out = np.zeros((n, 2))
    for _ in range(int(density * dur)):
        i = r.integers(0, n - 200)
        a = r.uniform(0.15, 1.0) ** 3
        w = int(r.uniform(2, 24))
        p = r.uniform(-0.8, 0.8)
        click_ = np.hanning(w * 2)[w:] * a * r.choice([-1, 1])
        out[i : i + w, 0] += click_ * (1 - p) / 2 * 2
        out[i : i + w, 1] += click_ * (1 + p) / 2 * 2
    out = hp(out, 900) + lp(hp(out, 150), 1200) * 0.5
    h = np.stack([white(n, seed + 1), white(n, seed + 2)], axis=1)
    out = out + bp(h, 700, 7500, 1) * hiss
    rumble = lp(np.stack([white(n, seed + 3)] * 2, axis=1), 60) * 0.25
    return fade(out + rumble, out=0.05, inn=0.05)


# ---------------------------------------------------------------- recorded sources
def load(path):
    x, sr = sf.read(str(path), always_2d=True, dtype="float64")
    if sr != SR:
        x = signal.resample_poly(x, SR, sr, axis=0)
    return x - x.mean(axis=0)


def vcsl(fragment, lowcut=35):
    """Load one cached VCSL recording by a unique part of its file name."""
    hits = sorted(glob.glob(str(CACHE / "vcsl" / "**" / f"*{glob.escape(fragment)}*"), recursive=True))
    if len(hits) != 1:
        raise FileNotFoundError(f"{fragment}: {len(hits)} matches")
    return onset(hp(load(hits[0]), lowcut, 2))


def virt(drum, name, kickmic=0.0, snaremic=0.0, oh=0.5, room=0.3):
    """Mix the microphones of one Virtuosity Drums hit."""
    out = None
    for mic, g in (("kickmic", kickmic), ("snaremic", snaremic), ("oh", oh), ("room", room)):
        if g == 0:
            continue
        x = st(load(CACHE / "virt" / mic / drum / f"{mic}_{name}.flac")) * g
        out = x if out is None else out + fit(x, len(out))
    return onset(out, thr=0.02)


def pitch_of(x, lo=40, hi=2500):
    """Fundamental of a recorded note (strongest low partial)."""
    m = mono(x)[: SR * 2]
    sp = np.abs(np.fft.rfft(m * np.hanning(len(m))))
    f = np.fft.rfftfreq(len(m), 1 / SR)
    band = (f > lo) & (f < hi)
    thr = sp[band].max() * 0.25
    idx = np.nonzero(band & (sp > thr))[0]
    # lowest strong peak
    i = idx[0]
    while i + 1 < len(sp) and sp[i + 1] > sp[i]:
        i += 1
    return f[i]


class Sampled:
    """A multi-sampled instrument: plays any note by re-pitching the nearest recording.
    Takes file name fragments (pitch is detected) or (fragment, midi) pairs."""

    def __init__(self, fragments):
        self.notes = []
        for fr in fragments:
            if isinstance(fr, tuple):
                x = vcsl(fr[0])[: SR * 9]
                self.notes.append((float(fr[1]), x))
            else:
                x = vcsl(fr)[: SR * 9]
                self.notes.append((12 * np.log2(pitch_of(x) / 440) + 69, x))

    def note(self, midi, dur=None):
        src_m, x = min(self.notes, key=lambda n: abs(n[0] - midi))
        if dur:
            x = x[: int((dur * 2 ** ((midi - src_m) / 12) + 0.3) * SR)]
        y = semis(x, midi - src_m) if abs(midi - src_m) > 1e-6 else x
        if dur:
            y = fade(fit(y, int(dur * SR)), out=dur * 0.35)
        return y

    def chord(self, midis, dur=2.0, strum=0.012, vel=None):
        parts = []
        for i, m in enumerate(midis):
            g = 1.0 if vel is None else vel[i]
            parts.append((self.note(m, dur), g, i * strum))
        return mix(*parts)


def choir(midis, dur=1.6, vowel="ah", attack=0.04, seed=111):
    """Formant filtered unison saws: a soft synthetic voice pad."""
    forms = {"ah": [(730, 1.0), (1090, 0.5), (2440, 0.25)], "oh": [(500, 1.0), (850, 0.45), (2500, 0.15)],
             "oo": [(340, 1.0), (800, 0.3), (2300, 0.1)]}[vowel]
    n = int(dur * SR)
    t = np.arange(n) / SR
    src = np.zeros((n, 2))
    for i, m in enumerate(midis):
        vib = 1 + 0.004 * np.sin(TAU * (5.2 + 0.3 * i) * t) * np.minimum(t / 0.3, 1)
        src += supersaw(hz(m) * vib, dur, 5, 0.22, seed + i)
    breath = np.stack([white(n, seed + 20), white(n, seed + 21)], axis=1) * 0.04
    src = src / len(midis) + breath
    out = np.zeros((n, 2))
    for f, g in forms:
        out += bp(src, f * 0.88, f * 1.12, 1) * g
    out = out + lp(src, 300) * 0.15
    return (out.T * adsr(n, attack, 0.3, 0.8, 0.25)).T
