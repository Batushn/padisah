//! The factory kits: twenty-five kits that ship inside the app (see `kits/` and
//! `tools/kitgen`). They are written to the library on first run, show up
//! under Browse like any other kit, and fill the groups of a new session so
//! the pads make sound out of the box.

use crate::config::{Group, Session};
use crate::kit;
use include_dir::{Dir, include_dir};
use std::path::Path;

static KITS: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../kits");

/// Bump when the kits change, so existing installs get the new files.
const VERSION: u32 = 3;
const MARKER: &str = ".factory";
/// Folder prefix, in the `owner--kit` form community kits use.
const OWNER: &str = "padisah";
/// Kits in the order they are put on groups A–H of a new session.
const ORDER: [&str; 25] = [
    "vault",
    "club",
    "concrete",
    "breakline",
    "dust",
    "neon-drive",
    "memphis",
    "live-room",
    "tropic",
    "saray",
    "crate",
    "riviera",
    "sliders",
    "two-step",
    "perreo",
    "circuit",
    "wobble",
    "roots",
    "titan",
    "pixel",
    "attic",
    "drizzle",
    "smoke",
    "cassette",
    "velvet",
];

fn write_dir(dir: &Dir, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for f in dir.files() {
        if let Some(name) = f.path().file_name() {
            std::fs::write(dest.join(name), f.contents())?;
        }
    }
    for d in dir.dirs() {
        if let Some(name) = d.path().file_name() {
            write_dir(d, &dest.join(name))?;
        }
    }
    Ok(())
}

fn folder(slug: &str) -> String {
    format!("{OWNER}--{slug}")
}

/// A group the user has not made their own: empty, or still the old
/// synthesised starter kit.
fn replaceable(g: &Group, library: &Path) -> bool {
    let old = library.join("Padisah Starter Kit");
    g.pads
        .iter()
        .filter_map(|p| p.sample.as_ref())
        .all(|s| s.starts_with(&old))
}

/// Install or update the factory kits. On the very first install they are
/// also loaded into the groups the user has not touched.
pub fn install_if_needed(library: &Path, session: &mut Session) {
    let kits_dir = library.join("Kits");
    let marker = kits_dir.join(MARKER);
    let seen: Option<u32> = std::fs::read_to_string(&marker)
        .ok()
        .and_then(|s| s.trim().parse().ok());
    if seen == Some(VERSION) {
        return;
    }
    for slug in ORDER {
        let Some(dir) = KITS.get_dir(slug) else {
            continue;
        };
        let dest = kits_dir.join(folder(slug));
        let _ = std::fs::remove_dir_all(&dest);
        if let Err(e) = write_dir(dir, &dest) {
            log::error!("factory kit {slug}: {e}");
            return;
        }
    }
    if seen.is_none() {
        let installed = kit::installed(library);
        let mut kits = ORDER.iter().filter_map(|slug| {
            let dir = kits_dir.join(folder(slug));
            installed.iter().find(|k| k.dir == dir)
        });
        for g in session.groups.iter_mut() {
            if !replaceable(g, library) {
                continue;
            }
            let Some(k) = kits.next() else { break };
            *g = kit::load_installed(k);
        }
        log::info!("installed the factory kits in {}", kits_dir.display());
    }
    if let Err(e) = std::fs::write(&marker, VERSION.to_string()) {
        log::error!("factory kits: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio;

    #[test]
    fn every_kit_is_complete_and_decodes() {
        for slug in ORDER {
            let dir = KITS
                .get_dir(slug)
                .unwrap_or_else(|| panic!("{slug} missing"));
            let text = dir
                .get_file(format!("{slug}/kit.toml"))
                .and_then(|f| f.contents_utf8())
                .unwrap_or_else(|| panic!("{slug}: kit.toml"));
            let m = kit::parse_manifest(text).unwrap();
            assert_eq!(m.pads.len(), 16, "{slug}");
            assert_eq!(m.license, "CC0-1.0");
            let banner = dir.get_file(format!("{slug}/banner.png")).expect("banner");
            kit::decode_banner(banner.contents()).unwrap();
            for p in &m.pads {
                let f = dir
                    .get_file(format!("{slug}/{}", p.sample))
                    .unwrap_or_else(|| panic!("{slug}: {}", p.sample));
                let s = audio::decode_bytes(f.contents().to_vec(), Some("flac"), 30.0)
                    .unwrap_or_else(|e| panic!("{slug}: {}: {e}", p.sample));
                assert!(s.frames.len() > 1000, "{slug}: {} is empty", p.sample);
            }
        }
    }

    #[test]
    fn first_install_fills_untouched_groups_only() {
        let lib = std::env::temp_dir().join(format!("padisah_factory_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        let mut session = Session::default();
        let mine = lib.join("mine.wav");
        session.groups[1].pads[0].sample = Some(mine.clone());
        install_if_needed(&lib, &mut session);
        assert_eq!(session.groups[0].name, "Vault");
        assert_eq!(
            session.groups[1].pads[0].sample,
            Some(mine),
            "user group kept"
        );
        assert_eq!(session.groups[2].name, "Club");
        assert!(
            session.groups[0]
                .pads
                .iter()
                .all(|p| p.sample.as_ref().is_some_and(|s| s.exists()))
        );
        assert_eq!(kit::installed(&lib).len(), ORDER.len());
        // a second run leaves a cleared group alone
        session.groups[0] = Group::default();
        install_if_needed(&lib, &mut session);
        assert!(session.groups[0].pads.iter().all(|p| p.sample.is_none()));
        let _ = std::fs::remove_dir_all(&lib);
    }
}
