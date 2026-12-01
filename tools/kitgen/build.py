"""Render the factory kits into <repo>/kits.

    python fetch.py            # once: download the CC0 source recordings
    python build.py            # all kits
    python build.py vault dust # some kits
    python build.py --demos DIR  # also write a demo loop per kit to DIR
"""

import pathlib
import re
import shutil
import sys

import numpy as np
import soundfile as sf
from PIL import Image, ImageDraw, ImageFont

import kits as K
import kits2
import kits3
from dsp import SR, clip, mix, mono, norm, st, st_loud

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "kits"
FONT = ROOT / "assets" / "fonts" / "MartianMono.ttf"


def slug(name):
    return re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")


def write_audio(path, x):
    x = np.clip(x, -1, 1)
    if x.ndim == 2 and np.abs(x[:, 0] - x[:, 1]).max() < 1e-4:
        x = x[:, 0]
    # TPDF dither to 16 bit
    r = np.random.default_rng(len(x))
    d = (r.random(x.shape) - r.random(x.shape)) / 32768
    sf.write(str(path), x + d, SR, format="FLAC", subtype="PCM_16")


def hex_rgb(h):
    return tuple(int(h[i : i + 2], 16) for i in (1, 3, 5))


def banner(kit, path, wave):
    W, H = 1280, 460
    col = hex_rgb(kit.colors["kit"])
    bg = (12, 13, 16)
    img = Image.new("RGB", (W, H), bg)
    d = ImageDraw.Draw(img)
    # waveform of the first pad as bars
    m = np.abs(mono(wave))
    bars = 96
    seg = np.array_split(m[: max(bars, int(len(m) * 0.8))], bars)
    lv = np.array([s.max() if len(s) else 0 for s in seg])
    lv = (lv / max(lv.max(), 1e-9)) ** 0.6
    bw = W / bars
    for i, v in enumerate(lv):
        h = max(3, int(v * H * 0.42))
        fade_ = 0.16 + 0.5 * (1 - i / bars)
        c = tuple(int(bg[j] + (col[j] - bg[j]) * fade_) for j in range(3))
        x0 = int(i * bw) + 2
        d.rectangle([x0, H // 2 - h, int((i + 1) * bw) - 3, H // 2 + h], fill=c)
    # pad grid, coloured like the kit
    g, s, gap = 4, 44, 8
    ox, oy = W - 70 - g * (s + gap), H - 60 - g * (s + gap)
    by_pad = {p.pad: p for p in kit.pads}
    for r in range(4):
        for c_ in range(4):
            pad = (3 - r) * 4 + c_ + 1
            pc = hex_rgb(kit.colors.get(by_pad[pad].cat, kit.colors["kit"])) if pad in by_pad else (40, 40, 44)
            x0, y0 = ox + c_ * (s + gap), oy + r * (s + gap)
            d.rounded_rectangle([x0, y0, x0 + s, y0 + s], 7, fill=pc)
    big = ImageFont.truetype(str(FONT), 132)
    small = ImageFont.truetype(str(FONT), 28)
    try:
        big.set_variation_by_axes([800, 100])
        small.set_variation_by_axes([500, 100])
    except Exception:  # noqa: BLE001
        pass
    d.text((70, 150), kit.name.lower(), font=big, fill=(245, 245, 240))
    d.text((76, 320), kit.style.upper() + f"  ·  {int(kit.bpm)} BPM", font=small, fill=col)
    d.text((76, 60), "PADISAH FACTORY KIT", font=small, fill=(130, 132, 140))
    img.quantize(64, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(path, optimize=True)


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def write_kit(kit):
    d = OUT / slug(kit.name)
    if d.exists():
        shutil.rmtree(d)
    (d / "samples").mkdir(parents=True)
    lines = [
        f"name = {toml_str(kit.name)}",
        'author = "Padisah"',
        'license = "CC0-1.0"',
        f"description = {toml_str(kit.description)}",
        "tags = [" + ", ".join(toml_str(t) for t in kit.tags) + "]",
        f"color = {toml_str(kit.colors['kit'])}",
        'banner = "banner.png"',
        "",
    ]
    for p in sorted(kit.pads, key=lambda p: p.pad):
        rel = f"samples/{p.pad:02d} {p.name}.flac"
        write_audio(d / rel, p.audio)
        lines += ["[[pads]]", f"pad = {p.pad}", f"sample = {toml_str(rel)}", f"choke = {p.choke}",
                  f"color = {toml_str(kit.colors.get(p.cat, kit.colors['kit']))}", ""]
    (d / "kit.toml").write_text("\n".join(lines))
    banner(kit, d / "banner.png", next(p.audio for p in kit.pads if p.pad == 1))
    return d


def demo(kit, bars=4):
    """Play the kit's pattern so it can be auditioned without the hardware."""
    step = 60 / kit.bpm / 4
    by_pad = {p.pad: p for p in kit.pads}
    parts = []
    steps = 32
    for rep in range(bars // 2):
        pattern = kit.pattern2 if (rep % 2 and kit.pattern2) else kit.pattern
        for pad, pat in pattern.items():
            p = by_pad[pad]
            for i, c in enumerate(pat):
                if c not in "xo":
                    continue
                t = (rep * steps + i) * step + (step * kit.swing if i % 2 else 0)
                audio = p.audio
                if p.choke:  # cut at the next hit of the same choke group
                    nxt = [j for q, pt in pattern.items() if by_pad[q].choke == p.choke
                           for j, cc in enumerate(pt) if cc in "xo" and j > i]
                    if nxt:
                        n = int((min(nxt) - i) * step * SR)
                        if n < len(audio):
                            audio = audio[:n].copy()
                            f = min(200, n)
                            w = np.linspace(1, 0, f)
                            audio[-f:] = (audio[-f:].T * w).T
                parts.append((st(audio), 1.0 if c == "x" else 0.5, t))
    return norm(clip(mix(*parts) * 0.7, 1.0, 0.3), -1)


def report(kit, d):
    size = sum(f.stat().st_size for f in d.rglob("*") if f.is_file())
    print(f"\n{kit.name} ({kit.style})  {size / 1e6:.1f} MB")
    for p in sorted(kit.pads, key=lambda p: p.pad):
        m = mono(p.audio)
        sp = np.abs(np.fft.rfft(m))
        f = np.fft.rfftfreq(len(m), 1 / SR)
        rms = st_loud(p.audio)
        pk = 20 * np.log10(np.abs(p.audio).max() + 1e-9)
        cent = (sp * f).sum() / sp.sum()
        e = sp**2
        lo = e[f < 120].sum() / e.sum()
        bad = "" if np.isfinite(p.audio).all() else "  !! NaN"
        print(f"  {p.pad:2d} {p.name:16s} {len(m) / SR:5.2f}s  peak {pk:5.1f}  loud {rms:6.1f}  centroid {cent:6.0f} Hz"
              f"  peakf {f[np.argmax(sp)]:6.0f}  sub {lo * 100:3.0f}%  {'st' if p.audio.ndim == 2 else 'mono'}{bad}")


def main():
    args = sys.argv[1:]
    demos = None
    if "--demos" in args:
        i = args.index("--demos")
        demos = pathlib.Path(args[i + 1])
        demos.mkdir(parents=True, exist_ok=True)
        del args[i : i + 2]
    OUT.mkdir(exist_ok=True)
    for make in K.ALL + kits2.ALL2 + kits3.ALL3:
        if args and make.__name__ not in args:
            continue
        kit = K.balance(make())
        assert sorted(p.pad for p in kit.pads) == list(range(1, 17)), kit.name
        d = write_kit(kit)
        report(kit, d)
        if demos:
            sf.write(str(demos / f"{slug(kit.name)}.ogg"), demo(kit), SR, format="OGG", subtype="VORBIS")


if __name__ == "__main__":
    main()
