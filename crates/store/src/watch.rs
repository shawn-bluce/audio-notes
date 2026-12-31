//! Watches the library folder (FSEvents through `notify`) and reloads only the
//! recording folders that changed, after a short debounce.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use notify::{RecursiveMode, Watcher as _};

use crate::library::WeakLibrary;

const DEBOUNCE: Duration = Duration::from_millis(300);
/// Flush at least this often even while events keep coming.
const MAX_DELAY: Duration = Duration::from_secs(2);

/// What a changed path means for the library.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Recording(String),
    AllRecordings,
    Settings,
    Hotwords,
    People,
}

pub(crate) fn classify(root: &Path, path: &Path) -> Option<Target> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<&str> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [] => Some(Target::AllRecordings),
        [name] if name.starts_with("settings") && name.ends_with(".json") => Some(Target::Settings),
        [name] if name.starts_with("hotwords") && name.ends_with(".txt") => Some(Target::Hotwords),
        [name] if name.starts_with("people") && name.ends_with(".txt") => Some(Target::People),
        ["recordings"] => Some(Target::AllRecordings),
        ["recordings", id, ..] if !id.starts_with('.') => Some(Target::Recording(id.to_string())),
        _ => None,
    }
}

pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

impl Watcher {
    pub(crate) fn start(lib: WeakLibrary, root: PathBuf) -> notify::Result<Watcher> {
        let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
        let mut inner = notify::recommended_watcher(tx)?;
        inner.watch(&root, RecursiveMode::Recursive)?;
        let canon = root.canonicalize().unwrap_or(root.clone());
        thread::Builder::new()
            .name("library-watch".into())
            .spawn(move || run(lib, root, canon, rx))
            .map_err(|e| notify::Error::generic(&e.to_string()))?;
        Ok(Watcher { _inner: inner })
    }
}

fn run(
    lib: WeakLibrary,
    root: PathBuf,
    canon: PathBuf,
    rx: mpsc::Receiver<notify::Result<notify::Event>>,
) {
    let mut pending: HashSet<Target> = HashSet::new();
    let mut first_at: Option<Instant> = None;
    loop {
        let timeout = if pending.is_empty() {
            Duration::from_secs(3600)
        } else {
            DEBOUNCE
        };
        match rx.recv_timeout(timeout) {
            Ok(Ok(ev)) => {
                for p in &ev.paths {
                    let t = classify(&root, p).or_else(|| classify(&canon, p));
                    if let Some(t) = t {
                        pending.insert(t);
                        first_at.get_or_insert_with(Instant::now);
                    }
                }
                if first_at.is_some_and(|t| t.elapsed() < MAX_DELAY) {
                    continue;
                }
            }
            Ok(Err(e)) => {
                log::warn!("watch error: {e}");
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if pending.is_empty() {
            continue;
        }
        let Some(lib) = lib.upgrade() else { return };
        if pending.contains(&Target::AllRecordings) {
            lib.scan();
        }
        for t in pending.drain() {
            match t {
                Target::Recording(id) => lib.reload(&id),
                Target::Settings => lib.reload_settings(),
                Target::Hotwords => lib.reload_hotwords(),
                Target::People => lib.reload_people(),
                Target::AllRecordings => {}
            }
        }
        first_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_paths() {
        let root = Path::new("/lib");
        assert_eq!(
            classify(root, Path::new("/lib/recordings/20261106-1/meta.json")),
            Some(Target::Recording("20261106-1".into()))
        );
        assert_eq!(
            classify(root, Path::new("/lib/recordings/20261106-1")),
            Some(Target::Recording("20261106-1".into()))
        );
        assert_eq!(
            classify(root, Path::new("/lib/settings.json")),
            Some(Target::Settings)
        );
        assert_eq!(
            classify(root, Path::new("/lib/settings 2.json")),
            Some(Target::Settings)
        );
        assert_eq!(
            classify(root, Path::new("/lib/hotwords.txt")),
            Some(Target::Hotwords)
        );
        assert_eq!(
            classify(root, Path::new("/lib/people 2.txt")),
            Some(Target::People)
        );
        assert_eq!(classify(root, Path::new("/lib/library.json")), None);
        assert_eq!(classify(root, Path::new("/other/x")), None);
    }
}
