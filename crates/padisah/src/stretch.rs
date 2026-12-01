//! Pitch shifting that keeps the length of a sample ("Stretch" pitch mode).
//!
//! WSOLA time-stretches the sound by the pitch ratio, then a band-limited
//! resampler plays it back at the ratio. The result has the new pitch and
//! the original duration. Runs off the audio thread.

use crate::audio::Sample;

/// Shift `s` by `semitones`, keeping its length.
pub fn pitch_shift(s: &Sample, semitones: f32) -> Sample {
    let n = s.frames.len();
    if n == 0 || semitones.abs() < 0.005 {
        return Sample {
            frames: s.frames.clone(),
            rate: s.rate,
        };
    }
    let r = 2f64.powf(semitones as f64 / 12.0);
    let stretched = wsola(&s.frames, s.rate, r);
    Sample {
        frames: resample(&stretched, r, n),
        rate: s.rate,
    }
}

/// Make `x` `r` times longer without changing its pitch.
fn wsola(x: &[[f32; 2]], rate: u32, r: f64) -> Vec<[f32; 2]> {
    let len = x.len() as isize;
    let win = ((rate as f64 * 0.036) as usize).max(64) & !1;
    let hs = win / 2;
    let ha = hs as f64 / r;
    let tol = (rate as f64 * 0.010) as isize;
    let out_len = (x.len() as f64 * r).ceil() as usize;

    let mono: Vec<f32> = x.iter().map(|f| f[0] + f[1]).collect();
    let m = |i: isize| -> f32 {
        if i >= 0 && i < len {
            mono[i as usize]
        } else {
            0.0
        }
    };
    let corr = |a: isize, b: isize| -> f32 {
        let mut s = 0.0;
        let mut j = 0;
        while j < win as isize {
            s += m(a + j) * m(b + j);
            j += 4;
        }
        s
    };
    let window: Vec<f32> = (0..win)
        .map(|j| 0.5 - 0.5 * (std::f32::consts::TAU * j as f32 / win as f32).cos())
        .collect();

    let mut y = vec![[0.0f32; 2]; out_len + win];
    let mut wsum = vec![0.0f32; out_len + win];
    let mut prev = 0isize;
    let mut k = 0usize;
    loop {
        let out = k * hs;
        if out >= out_len {
            break;
        }
        let nominal = (k as f64 * ha).round() as isize;
        let pos = if k == 0 {
            0
        } else {
            // the candidate around the nominal position that best continues
            // the previous frame (coarse search, then refine)
            let nat = prev + hs as isize;
            let lo = (nominal - tol).max(0);
            let hi = (nominal + tol).min(len.max(1) - 1).max(lo);
            let mut best = (f32::MIN, nominal.clamp(lo, hi));
            let mut p = lo;
            while p <= hi {
                let c = corr(p, nat);
                if c > best.0 {
                    best = (c, p);
                }
                p += 3;
            }
            let centre = best.1;
            for p in (centre - 2).max(lo)..=(centre + 2).min(hi) {
                let c = corr(p, nat);
                if c > best.0 {
                    best = (c, p);
                }
            }
            best.1
        };
        for (j, w) in window.iter().enumerate() {
            // nothing overlaps the start of the first frame: copy it as is,
            // so the attack is not faded in
            let w = if k == 0 && j < hs { &1.0 } else { w };
            let i = pos + j as isize;
            if i >= 0 && i < len {
                let f = x[i as usize];
                y[out + j][0] += f[0] * w;
                y[out + j][1] += f[1] * w;
            }
            wsum[out + j] += w;
        }
        prev = pos;
        k += 1;
    }
    y.truncate(out_len);
    for (f, w) in y.iter_mut().zip(&wsum) {
        if *w > 1e-3 {
            f[0] /= w;
            f[1] /= w;
        }
    }
    y
}

/// Read `y` at steps of `r`, `n` output frames. Band-limited when `r > 1`
/// so shifting up does not alias.
fn resample(y: &[[f32; 2]], r: f64, n: usize) -> Vec<[f32; 2]> {
    let len = y.len() as isize;
    let at = |i: isize| -> [f32; 2] {
        if i >= 0 && i < len {
            y[i as usize]
        } else {
            [0.0; 2]
        }
    };
    let mut out = Vec::with_capacity(n);
    if r <= 1.0 {
        // cubic Hermite
        for i in 0..n {
            let t = i as f64 * r;
            let i0 = t.floor() as isize;
            let f = (t - i0 as f64) as f32;
            let (a, b, c, d) = (at(i0 - 1), at(i0), at(i0 + 1), at(i0 + 2));
            let mut o = [0.0; 2];
            for ch in 0..2 {
                let c1 = 0.5 * (c[ch] - a[ch]);
                let c2 = a[ch] - 2.5 * b[ch] + 2.0 * c[ch] - 0.5 * d[ch];
                let c3 = 0.5 * (d[ch] - a[ch]) + 1.5 * (b[ch] - c[ch]);
                o[ch] = ((c3 * f + c2) * f + c1) * f + b[ch];
            }
            out.push(o);
        }
        return out;
    }
    // windowed sinc with the cutoff lowered to the new Nyquist
    let scale = 1.0 / r;
    let half = (8.0 * r).ceil() as isize;
    for i in 0..n {
        let t = i as f64 * r;
        let i0 = t.floor() as isize;
        let mut acc = [0.0f64; 2];
        let mut wsum = 0.0f64;
        for k in (i0 - half + 1)..=(i0 + half) {
            let d = k as f64 - t;
            let x = d * scale;
            let sinc = if x.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            };
            let wn = 0.5 + 0.5 * (std::f64::consts::PI * d / half as f64).cos();
            let w = sinc * wn;
            let s = at(k);
            acc[0] += s[0] as f64 * w;
            acc[1] += s[1] as f64 * w;
            wsum += w;
        }
        let g = if wsum.abs() > 1e-9 { 1.0 / wsum } else { 0.0 };
        out.push([(acc[0] * g) as f32, (acc[1] * g) as f32]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, secs: f32) -> Sample {
        let rate = 44_100;
        let frames = (0..(rate as f32 * secs) as usize)
            .map(|i| {
                let v = (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        Sample { frames, rate }
    }

    /// Frequency from zero crossings in the middle of the sound.
    fn freq(s: &Sample) -> f32 {
        let n = s.frames.len();
        let part = &s.frames[n / 4..3 * n / 4];
        let crossings = part
            .windows(2)
            .filter(|w| (w[0][0] < 0.0) != (w[1][0] < 0.0))
            .count();
        crossings as f32 / 2.0 / (part.len() as f32 / s.rate as f32)
    }

    #[test]
    fn shifts_pitch_and_keeps_length() {
        let s = sine(440.0, 1.0);
        for (st, want) in [(12.0, 880.0), (-12.0, 220.0), (7.0, 659.3), (-5.0, 329.6)] {
            let out = pitch_shift(&s, st);
            assert_eq!(out.frames.len(), s.frames.len());
            let f = freq(&out);
            assert!((f - want).abs() / want < 0.02, "{st}: {f} Hz, want {want}");
            let peak = out.frames.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
            assert!(peak > 0.35 && peak < 0.65, "{st}: level {peak}");
        }
    }

    #[test]
    fn keeps_the_attack() {
        let mut s = sine(200.0, 0.5);
        s.frames[0] = [0.9, 0.9];
        let out = pitch_shift(&s, 5.0);
        assert!(out.frames[..8].iter().any(|f| f[0] > 0.5));
    }
}
