//! The kit store. There is no Padisah server and no curated list: the app
//! asks GitHub for public repositories tagged with the `padisah-kit` topic
//! and downloads kits straight from their authors' repositories.

use crate::config::Group;
use crate::kit::{self, KitManifest};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const AGENT: &str = "padisah-app";

#[derive(Clone, Debug)]
pub struct StoreKit {
    /// `owner/repo`
    pub repo: String,
    pub owner: String,
    pub branch: String,
    pub url: String,
    pub stars: u64,
    /// Fetched from the repository's kit.toml; `None` while loading or invalid.
    pub manifest: Option<KitManifest>,
    pub banner: Option<Arc<kit::Banner>>,
}

#[derive(Default)]
pub struct StoreState {
    pub kits: Vec<StoreKit>,
    pub loading: bool,
    pub loaded_once: bool,
    pub error: Option<String>,
    /// repo currently being installed
    pub installing: Option<String>,
    /// finished install waiting for the UI: (kit name, group)
    pub installed: Option<(String, Group)>,
}

pub type Store = Arc<Mutex<StoreState>>;

fn http() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(40)))
            .build(),
    )
}

fn get_text(agent: &ureq::Agent, url: &str, limit: u64) -> anyhow::Result<String> {
    let mut r = agent
        .get(url)
        .header("User-Agent", AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()?;
    Ok(r.body_mut().with_config().limit(limit).read_to_string()?)
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 140
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
}

fn search(agent: &ureq::Agent) -> anyhow::Result<Vec<StoreKit>> {
    let url = format!(
        "https://api.github.com/search/repositories?q=topic:{}+fork:false&sort=stars&order=desc&per_page=100",
        kit::TOPIC
    );
    let v: serde_json::Value = serde_json::from_str(&get_text(agent, &url, 4 << 20)?)?;
    let items = v["items"].as_array().cloned().unwrap_or_default();
    let s = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    Ok(items
        .iter()
        .filter(|i| {
            !i["archived"].as_bool().unwrap_or(false) && !i["disabled"].as_bool().unwrap_or(false)
        })
        .map(|i| StoreKit {
            repo: s(&i["full_name"]),
            owner: s(&i["owner"]["login"]),
            branch: s(&i["default_branch"]),
            url: s(&i["html_url"]),
            stars: i["stargazers_count"].as_u64().unwrap_or(0),
            manifest: None,
            banner: None,
        })
        // names go into URLs: accept only plain GitHub-style names
        .filter(|k| safe_name(&k.repo) && safe_name(&k.branch) && k.repo.matches('/').count() == 1)
        .collect())
}

/// Refresh the kit list in the background.
pub fn refresh(store: &Store) {
    {
        let mut s = store.lock();
        if s.loading {
            return;
        }
        s.loading = true;
        s.error = None;
    }
    let store = store.clone();
    std::thread::spawn(move || {
        let agent = http();
        match search(&agent) {
            Ok(kits) => {
                store.lock().kits = kits.clone();
                // manifests come from raw.githubusercontent.com, one small file each
                for k in kits {
                    let url = format!(
                        "https://raw.githubusercontent.com/{}/{}/{}",
                        k.repo,
                        k.branch,
                        kit::MANIFEST
                    );
                    let manifest = get_text(&agent, &url, 64 * 1024)
                        .ok()
                        .and_then(|t| kit::parse_manifest(&t).ok());
                    let banner = manifest
                        .as_ref()
                        .and_then(|m| m.banner.as_ref())
                        .and_then(|b| {
                            let url = format!(
                                "https://raw.githubusercontent.com/{}/{}/{}",
                                k.repo,
                                k.branch,
                                b.replace(' ', "%20")
                            );
                            let mut r = agent.get(&url).header("User-Agent", AGENT).call().ok()?;
                            let bytes = r
                                .body_mut()
                                .with_config()
                                .limit(kit::MAX_BANNER)
                                .read_to_vec()
                                .ok()?;
                            kit::decode_banner(&bytes).ok().map(Arc::new)
                        });
                    let mut s = store.lock();
                    match manifest {
                        Some(m) => {
                            if let Some(e) = s.kits.iter_mut().find(|e| e.repo == k.repo) {
                                e.manifest = Some(m);
                                e.banner = banner;
                            }
                        }
                        // not a valid kit: don't list it
                        None => s.kits.retain(|e| e.repo != k.repo),
                    }
                }
            }
            Err(e) => store.lock().error = Some(format!("Could not reach GitHub: {e}")),
        }
        let mut s = store.lock();
        s.loading = false;
        s.loaded_once = true;
    });
}

/// Download and install a kit in the background.
pub fn install(store: &Store, k: &StoreKit, library: PathBuf) {
    {
        let mut s = store.lock();
        if s.installing.is_some() {
            return;
        }
        s.installing = Some(k.repo.clone());
        s.error = None;
    }
    let (store, k) = (store.clone(), k.clone());
    std::thread::spawn(move || {
        let result = (|| -> anyhow::Result<Group> {
            let url = format!(
                "https://codeload.github.com/{}/zip/refs/heads/{}",
                k.repo, k.branch
            );
            let mut r = http().get(&url).header("User-Agent", AGENT).call()?;
            let bytes = r
                .body_mut()
                .with_config()
                .limit(kit::MAX_KIT)
                .read_to_vec()?;
            kit::install_from_zip(&bytes, &library, &k.owner)
        })();
        let mut s = store.lock();
        s.installing = None;
        match result {
            Ok(g) => s.installed = Some((g.name.clone(), g)),
            Err(e) => s.error = Some(format!("{}: {e}", k.repo)),
        }
    });
}

#[cfg(test)]
mod tests {
    /// Talks to GitHub: run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_search() {
        let kits = super::search(&super::http()).expect("search");
        println!("{} kits found", kits.len());
        for k in kits {
            println!("  {} ★{} {}", k.repo, k.stars, k.branch);
        }
    }
}
