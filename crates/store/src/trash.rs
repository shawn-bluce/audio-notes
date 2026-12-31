//! Deleting means moving to the Trash, where it can be put back from.

use std::io;
use std::path::Path;

/// Moves `path` to the Trash. Never deletes it for good when that fails,
/// for example on a volume without a Trash. Only a library in the temporary
/// folder (tests) is really deleted: nobody would look for it.
pub(crate) fn discard(path: &Path) -> io::Result<()> {
    let is_temporary = |p: &Path| Some(p.starts_with(std::env::temp_dir().canonicalize().ok()?));
    if path.canonicalize().ok().and_then(|p| is_temporary(&p)) == Some(true) {
        return std::fs::remove_dir_all(path);
    }
    move_to_trash(path)
}

fn move_to_trash(path: &Path) -> io::Result<()> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| io::Error::other(format!("无法移到废纸篓：{}", e.localizedDescription())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leaves an empty folder in the Trash, so only run by hand.
    #[test]
    #[ignore]
    fn a_folder_moves_to_the_trash() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/an-trash-test");
        std::fs::create_dir_all(&dir).unwrap();
        discard(&dir).unwrap();
        assert!(!dir.exists());
        assert!(discard(&dir).is_err());
    }
}
