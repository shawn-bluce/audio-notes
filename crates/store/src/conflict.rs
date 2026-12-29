//! iCloud conflict copies: when two Macs change the same file offline, iCloud
//! keeps both as `meta.json` and `meta 2.json`. We keep the newest by mtime
//! under the canonical name and delete the rest.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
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

/// A file in a folder listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub modified: SystemTime,
    pub len: u64,
    pub inode: u64,
}

/// The files in `dir` in name order, skipping names that are not UTF-8.
pub(crate) fn list_files(dir: &Path) -> io::Result<Vec<FileEntry>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let meta = entry.metadata().ok();
        files.push(FileEntry {
            name,
            path: entry.path(),
            modified: meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH),
            len: meta.as_ref().map_or(0, |m| m.len()),
            inode: meta.as_ref().map_or(0, |m| m.ino()),
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// The copies of each canonical file, the one to keep first: newest by
/// mtime, on equal mtime the canonical file itself.
fn copies<'a, 'f>(
    files: &'f [FileEntry],
    canonical: &[&'a str],
) -> HashMap<&'a str, Vec<&'f FileEntry>> {
    let mut groups: HashMap<&str, Vec<&FileEntry>> = HashMap::new();
    for f in files {
        if let Some(c) = canonical_for(&f.name, canonical) {
            groups.entry(c).or_default().push(f);
        }
    }
    for (c, group) in &mut groups {
        group.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| (b.name == *c).cmp(&(a.name == *c)))
        });
    }
    // A numbered file on its own is not a conflict.
    groups.retain(|c, group| group.len() > 1 || group[0].name == *c);
    groups
}

/// The file holding the current content of each canonical name: what
/// [`resolve_conflicts`] would leave behind, without changing anything.
pub(crate) fn newest_copies<'a, 'f>(
    files: &'f [FileEntry],
    canonical: &[&'a str],
) -> HashMap<&'a str, &'f FileEntry> {
    copies(files, canonical)
        .into_iter()
        .map(|(c, group)| (c, group[0]))
        .collect()
}

/// Resolves conflict copies of the `canonical` file names inside `dir`.
/// Returns the canonical names that had conflicts.
pub fn resolve_conflicts(dir: &Path, canonical: &[&str]) -> Vec<String> {
    let Ok(files) = list_files(dir) else {
        return Vec::new();
    };
    let mut resolved = Vec::new();
    for (c, group) in copies(&files, canonical) {
        if group.len() < 2 {
            continue;
        }
        let target = dir.join(c);
        let winner = &group[0].path;
        if *winner != target && fs::rename(winner, &target).is_err() {
            log::warn!(
                "conflict: cannot rename {} -> {}",
                winner.display(),
                target.display()
            );
            continue;
        }
        for f in &group[1..] {
            if f.path != target {
                let _ = fs::remove_file(&f.path);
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
