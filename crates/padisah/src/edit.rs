//! Sample editing for the Studio tab: trim, reverse, normalise and chop.
//! Nothing here changes a file in place; every edit is written as a new
//! file, so the original recording is always still there.

use crate::audio::{Sample, save_wav};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Min / max of the signal in `bins` columns, for drawing a waveform.
pub fn peaks(s: &Sample, bins: usize) -> Vec<(f32, f32)> {
    let n = s.frames.len();
    if n == 0 || bins == 0 {
        return Vec::new();
    }
    (0..bins)
        .map(|b| {
            let a = b * n / bins;
            let e = ((b + 1) * n / bins).max(a + 1).min(n);
            s.frames[a..e].iter().fold((0.0f32, 0.0f32), |(lo, hi), f| {
                let v = (f[0] + f[1]) * 0.5;
                (lo.min(v), hi.max(v))
            })
        })
        .collect()
}

pub fn reverse(s: &Sample) -> Sample {
    let mut frames = s.frames.clone();
    frames.reverse();
    Sample {
        frames,
        rate: s.rate,
    }
}

/// Bring the peak to -1 dBFS.
pub fn normalize(s: &Sample) -> Sample {
    let peak = s
        .frames
        .iter()
        .fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
    let g = if peak > 1e-5 { 0.891 / peak } else { 1.0 };
    Sample {
        frames: s.frames.iter().map(|f| [f[0] * g, f[1] * g]).collect(),
        rate: s.rate,
    }
}

/// Short fades so a cut never clicks.
fn declick(frames: &mut [[f32; 2]], rate: u32) {
    let n = ((rate as usize) / 500).min(frames.len() / 2);
    let len = frames.len();
    for i in 0..n {
        let g = i as f32 / n as f32;
        frames[i] = [frames[i][0] * g, frames[i][1] * g];
        let j = len - 1 - i;
        frames[j] = [frames[j][0] * g, frames[j][1] * g];
    }
}

/// The part between two positions (0..1 of the length).
pub fn cut(s: &Sample, start: f32, end: f32) -> Sample {
    let n = s.frames.len();
    let a = ((start.clamp(0.0, 1.0) * n as f32) as usize).min(n);
    let b = ((end.clamp(0.0, 1.0) * n as f32) as usize).clamp(a, n);
    let mut frames = s.frames[a..b].to_vec();
    declick(&mut frames, s.rate);
    Sample {
        frames,
        rate: s.rate,
    }
}

/// `n` equal slices, as positions 0..1.
pub fn equal_slices(n: usize) -> Vec<(f32, f32)> {
    let n = n.max(1);
    (0..n)
        .map(|i| (i as f32 / n as f32, (i + 1) as f32 / n as f32))
        .collect()
}

/// Slices that start at the hits in the recording (at most `max`).
pub fn hit_slices(s: &Sample, max: usize) -> Vec<(f32, f32)> {
    let n = s.frames.len();
    let hop = (s.rate as usize / 200).max(1); // 5 ms
    if n < hop * 8 {
        return vec![(0.0, 1.0)];
    }
    let env: Vec<f32> = s
        .frames
        .chunks(hop)
        .map(|c| (c.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let loudest = env.iter().fold(0.0f32, |m, v| m.max(*v));
    let floor = loudest * 0.08;
    let min_gap = 16; // 80 ms between hits
    let mut starts = vec![0usize];
    let mut last = 0usize;
    for i in 4..env.len() {
        let before = env[i - 4..i].iter().sum::<f32>() / 4.0;
        if env[i] > floor && env[i] > before * 2.2 + floor * 0.3 && i - last >= min_gap {
            // a hit that begins right at the start is the first slice itself
            if i > min_gap {
                starts.push(i.saturating_sub(1) * hop);
            }
            last = i;
        }
    }
    starts.truncate(max.max(1));
    let mut out = Vec::new();
    for (i, a) in starts.iter().enumerate() {
        let b = starts.get(i + 1).copied().unwrap_or(n);
        out.push((*a as f32 / n as f32, b as f32 / n as f32));
    }
    out
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sample".into())
}

/// A file name in `dir` that is not taken yet.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(format!("{name}.wav"));
    if !first.exists() {
        return first;
    }
    (2..10_000)
        .map(|i| dir.join(format!("{name} {i}.wav")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Save an edited copy next to the other edits in the library.
pub fn save_edit(library: &Path, source: &Path, what: &str, s: &Sample) -> Result<PathBuf> {
    let dir = library.join("Edits");
    let path = free_name(&dir, &format!("{} {what}", stem(source)));
    save_wav(&path, &s.frames, s.rate)?;
    Ok(path)
}

/// Write the slices as files (`Chops/<name>/<name> 01.wav` ...).
pub fn save_slices(
    library: &Path,
    source: &Path,
    s: &Sample,
    slices: &[(f32, f32)],
) -> Result<Vec<PathBuf>> {
    let name = stem(source);
    let mut dir = library.join("Chops").join(&name);
    let mut i = 2;
    while dir.exists() {
        dir = library.join("Chops").join(format!("{name} {i}"));
        i += 1;
    }
    let mut out = Vec::new();
    for (i, (a, b)) in slices.iter().enumerate() {
        let part = cut(s, *a, *b);
        if part.frames.len() < 64 {
            continue;
        }
        let path = dir.join(format!("{name} {:02}.wav", i + 1));
        save_wav(&path, &part.frames, part.rate)?;
        out.push(path);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(at: &[usize], len: usize) -> Sample {
        let mut frames = vec![[0.0f32; 2]; len];
        for a in at {
            for i in 0..2400 {
                let v = 0.8 * (1.0 - i as f32 / 2400.0);
                frames[a + i] = [v, v];
            }
        }
        Sample {
            frames,
            rate: 48_000,
        }
    }

    #[test]
    fn hits_are_found_where_they_are() {
        let s = clicks(&[0, 24_000, 60_000], 96_000);
        let slices = hit_slices(&s, 16);
        assert_eq!(slices.len(), 3, "{slices:?}");
        let starts: Vec<f32> = slices.iter().map(|s| s.0 * 96_000.0).collect();
        assert!(starts[0] == 0.0);
        assert!((starts[1] - 24_000.0).abs() < 600.0, "{}", starts[1]);
        assert!((starts[2] - 60_000.0).abs() < 600.0, "{}", starts[2]);
        assert_eq!(slices[2].1, 1.0);
        assert_eq!(hit_slices(&s, 2).len(), 2);
    }

    #[test]
    fn cut_reverse_normalize() {
        let s = clicks(&[0], 48_000);
        let c = cut(&s, 0.25, 0.75);
        assert_eq!(c.frames.len(), 24_000);
        let r = reverse(&s);
        assert_eq!(r.frames[47_999], s.frames[0]);
        let quiet = Sample {
            frames: vec![[0.1, -0.2]; 100],
            rate: 48_000,
        };
        let n = normalize(&quiet);
        assert!((n.frames[0][1] + 0.891).abs() < 1e-4);
        assert_eq!(equal_slices(4)[3], (0.75, 1.0));
        assert_eq!(peaks(&s, 10).len(), 10);
    }

    #[test]
    fn slices_are_written_as_new_files() {
        let lib = std::env::temp_dir().join(format!("padisah_edit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        let s = clicks(&[0, 24_000], 48_000);
        let files = save_slices(&lib, Path::new("/x/Break.wav"), &s, &equal_slices(2)).unwrap();
        assert_eq!(files.len(), 2);
        assert!(files[1].ends_with("Chops/Break/Break 02.wav") && files[1].exists());
        // a second chop of the same sample does not overwrite the first
        let again = save_slices(&lib, Path::new("/x/Break.wav"), &s, &equal_slices(2)).unwrap();
        assert!(again[0].starts_with(lib.join("Chops/Break 2")));
        let e = save_edit(&lib, Path::new("/x/Break.wav"), "rev", &reverse(&s)).unwrap();
        assert!(e.ends_with("Edits/Break rev.wav"));
        let _ = std::fs::remove_dir_all(&lib);
    }
}
