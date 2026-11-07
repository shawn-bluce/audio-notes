//! iCloud conflict copies: when two Macs change the same file offline, iCloud
//! keeps both as `meta.json` and `meta 2.json`. We keep the newest by mtime
//! under the canonical name and delete the rest.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Splits `"<stem>[ N].<ext>"` into the canonical name `"<stem>.<ext>"`, or
/// returns None when `name` is not a conflict-style variant of one of
/// `canonical` names.
fn canonical_for<'a>(name: &str, canonical: &[&'a str]) -> Option<&'a str> {
    for &c in canonical {
        if name == c {
            return Some(c);
        }
        let (stem, ext) = match c.rsplit_once('.') {
            Some((s, e)) => (s, e),
            None => continue,
        };
        let Some(rest) = name.strip_prefix(stem) else {
            continue;
        };
        let Some(rest) = rest.strip_suffix(ext) else {
            continue;
        };
        let Some(rest) = rest.strip_suffix('.') else {
            continue;
        };
        // rest must be " <digits>"
        if let Some(num) = rest.strip_prefix(' ')
            && !num.is_empty()
            && num.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(c);
        }
    }
    None
}

/// Resolves conflict copies of the `canonical` file names inside `dir`.
/// Returns the canonical names that had conflicts.
pub fn resolve_conflicts(dir: &Path, canonical: &[&str]) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut groups: HashMap<&str, Vec<(PathBuf, SystemTime)>> = HashMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(c) = canonical_for(name, canonical) {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            groups.entry(c).or_default().push((entry.path(), mtime));
        }
    }
    let mut resolved = Vec::new();
    for (c, mut files) in groups {
        if files.len() < 2 {
            continue;
        }
        // Newest first; on equal mtime prefer the canonical file itself.
        let target = dir.join(c);
        files.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| (b.0 == target).cmp(&(a.0 == target)))
        });
        let winner = files[0].0.clone();
        if winner != target && fs::rename(&winner, &target).is_err() {
            log::warn!(
                "conflict: cannot rename {} -> {}",
                winner.display(),
                target.display()
            );
            continue;
        }
        for (p, _) in files.iter().skip(1) {
            if *p != target {
                let _ = fs::remove_file(p);
            }
        }
        log::info!("conflict resolved for {} in {}", c, dir.display());
        resolved.push(c.to_string());
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn set_mtime(p: &Path, secs_ago: u64) {
        let t = SystemTime::now() - Duration::from_secs(secs_ago);
        let f = fs::File::options().write(true).open(p).unwrap();
        f.set_modified(t).unwrap();
    }

    #[test]
    fn matches_conflict_names() {
        let c = ["meta.json", "hotwords.txt"];
        assert_eq!(canonical_for("meta.json", &c), Some("meta.json"));
        assert_eq!(canonical_for("meta 2.json", &c), Some("meta.json"));
        assert_eq!(canonical_for("meta 12.json", &c), Some("meta.json"));
        assert_eq!(canonical_for("hotwords 3.txt", &c), Some("hotwords.txt"));
        assert_eq!(canonical_for("meta2.json", &c), None);
        assert_eq!(canonical_for("meta x.json", &c), None);
        assert_eq!(canonical_for("meta .json", &c), None);
        assert_eq!(canonical_for("edits 2.json", &c), None);
    }

    #[test]
    fn newest_copy_wins() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("meta.json");
        let b = dir.path().join("meta 2.json");
        fs::write(&a, b"old").unwrap();
        fs::write(&b, b"new").unwrap();
        set_mtime(&a, 100);
        set_mtime(&b, 10);
        let r = resolve_conflicts(dir.path(), &["meta.json"]);
        assert_eq!(r, vec!["meta.json"]);
        assert_eq!(fs::read(&a).unwrap(), b"new");
        assert!(!b.exists());
    }

    #[test]
    fn canonical_kept_when_newest() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("meta.json");
        let b = dir.path().join("meta 2.json");
        let c = dir.path().join("meta 3.json");
        fs::write(&a, b"canon").unwrap();
        fs::write(&b, b"x").unwrap();
        fs::write(&c, b"y").unwrap();
        set_mtime(&b, 100);
        set_mtime(&c, 50);
        resolve_conflicts(dir.path(), &["meta.json"]);
        assert_eq!(fs::read(&a).unwrap(), b"canon");
        assert!(!b.exists() && !c.exists());
    }

    #[test]
    fn no_conflict_no_change() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("meta.json"), b"x").unwrap();
        assert!(resolve_conflicts(dir.path(), &["meta.json"]).is_empty());
    }
}
