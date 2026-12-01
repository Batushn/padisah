//! Sample library: scanning folders and loading samples in the background.

use crate::audio::{Sample, is_audio_file, load_sample};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct LibraryEntry {
    pub path: PathBuf,
    pub name: String,
    /// Folder relative to the library root, for display.
    pub folder: String,
}

pub fn scan(dirs: &[PathBuf]) -> Vec<LibraryEntry> {
    let mut out = Vec::new();
    for root in dirs {
        walk(root, root, &mut out, 0);
    }
    out.sort_by(|a, b| {
        (a.folder.to_lowercase(), a.name.to_lowercase())
            .cmp(&(b.folder.to_lowercase(), b.name.to_lowercase()))
    });
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<LibraryEntry>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        {
            continue;
        }
        if p.is_dir() {
            walk(root, &p, out, depth + 1);
        } else if is_audio_file(&p) {
            let folder = p
                .parent()
                .and_then(|d| d.strip_prefix(root).ok())
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push(LibraryEntry {
                name: p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                folder,
                path: p,
            });
        }
    }
}

/// Loads samples on a worker thread and caches them.
pub struct SampleCache {
    cache: HashMap<PathBuf, Arc<Sample>>,
    failed: HashMap<PathBuf, String>,
    pending: std::collections::HashSet<PathBuf>,
    req_tx: Sender<PathBuf>,
    res_rx: Receiver<(PathBuf, Result<Arc<Sample>, String>)>,
    /// Pitch-shifted copies for pads in Stretch mode, by (file, cents).
    stretched: HashMap<(PathBuf, i32), Arc<Sample>>,
    stretch_pending: std::collections::HashSet<(PathBuf, i32)>,
    stretch_tx: Sender<(PathBuf, i32, Arc<Sample>)>,
    stretch_rx: Receiver<(PathBuf, i32, Arc<Sample>)>,
}

impl SampleCache {
    pub fn new() -> Self {
        let (req_tx, req_rx) = unbounded::<PathBuf>();
        let (res_tx, res_rx) = unbounded();
        std::thread::Builder::new()
            .name("sample-loader".into())
            .spawn(move || {
                for path in req_rx {
                    let r = load_sample(&path).map(Arc::new).map_err(|e| e.to_string());
                    if res_tx.send((path, r)).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn loader");
        let (job_tx, job_rx) = unbounded::<(PathBuf, i32, Arc<Sample>)>();
        let (done_tx, stretch_rx) = unbounded();
        std::thread::Builder::new()
            .name("sample-stretch".into())
            .spawn(move || {
                for (path, cents, base) in job_rx {
                    let s = crate::stretch::pitch_shift(&base, cents as f32 / 100.0);
                    if done_tx.send((path, cents, Arc::new(s))).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn stretcher");
        Self {
            cache: HashMap::new(),
            failed: HashMap::new(),
            pending: Default::default(),
            req_tx,
            res_rx,
            stretched: HashMap::new(),
            stretch_pending: Default::default(),
            stretch_tx: job_tx,
            stretch_rx,
        }
    }

    /// The sample shifted by `cents` at its own length, once it is ready.
    /// Asks for it (and for the file) when it is not.
    pub fn get_stretched(&mut self, p: &Path, cents: i32) -> Option<Arc<Sample>> {
        if cents == 0 {
            return self.get(p);
        }
        let key = (p.to_path_buf(), cents);
        if let Some(s) = self.stretched.get(&key) {
            return Some(s.clone());
        }
        match self.cache.get(p) {
            Some(base) => {
                if self.stretch_pending.insert(key.clone()) {
                    let _ = self.stretch_tx.send((key.0, cents, base.clone()));
                }
            }
            None => self.request(p),
        }
        None
    }

    pub fn get(&self, p: &Path) -> Option<Arc<Sample>> {
        self.cache.get(p).cloned()
    }

    pub fn error(&self, p: &Path) -> Option<&str> {
        self.failed.get(p).map(String::as_str)
    }

    /// Request a sample to be loaded in the background.
    pub fn request(&mut self, p: &Path) {
        if !self.cache.contains_key(p)
            && !self.failed.contains_key(p)
            && self.pending.insert(p.to_path_buf())
        {
            let _ = self.req_tx.send(p.to_path_buf());
        }
    }

    /// Insert an already decoded sample (fresh recordings).
    pub fn insert(&mut self, p: PathBuf, s: Arc<Sample>) {
        self.failed.remove(&p);
        self.stretched.retain(|k, _| k.0 != p);
        self.cache.insert(p, s);
    }

    /// Collect finished loads. Returns the paths that just became available.
    pub fn poll(&mut self) -> Vec<PathBuf> {
        let mut done = Vec::new();
        while let Ok((p, cents, s)) = self.stretch_rx.try_recv() {
            let key = (p, cents);
            self.stretch_pending.remove(&key);
            done.push(key.0.clone());
            self.stretched.insert(key, s);
        }
        while let Ok((p, r)) = self.res_rx.try_recv() {
            self.pending.remove(&p);
            match r {
                Ok(s) => {
                    self.cache.insert(p.clone(), s);
                    done.push(p);
                }
                Err(e) => {
                    log::warn!("{}: {e}", p.display());
                    self.failed.insert(p, e);
                }
            }
        }
        done
    }

    /// Drop samples that are no longer referenced (except `keep`), and
    /// stretched copies other than `keep_stretched`.
    pub fn retain(
        &mut self,
        keep: &std::collections::HashSet<PathBuf>,
        keep_stretched: &std::collections::HashSet<(PathBuf, i32)>,
    ) {
        self.cache.retain(|p, _| keep.contains(p));
        self.stretched.retain(|k, _| keep_stretched.contains(k));
    }

}
