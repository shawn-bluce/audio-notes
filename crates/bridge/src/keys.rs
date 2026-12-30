//! API keys, in `keys.json` in this Mac's local data dir: readable by this
//! user only, never synced. They are never written to the library, logs or
//! exports.
//!
//! They used to be in the Keychain, which asked for permission after every
//! rebuild (the signing certificate has no team). [`Keychain`] is only here to
//! move them over once per Mac; it can go when every Mac has done so.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use an_store::atomic::write_private;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeyKind {
    Asr,
    DeepSeek,
}

impl KeyKind {
    pub fn label(self) -> &'static str {
        match self {
            KeyKind::Asr => "豆包语音识别",
            KeyKind::DeepSeek => "DeepSeek",
        }
    }
}

/// `keys.json`; "" for a key that is not set. No `Debug`: it must not end up
/// in a log.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Keys {
    asr: String,
    deepseek: String,
}

impl Keys {
    fn of(&self, kind: KeyKind) -> &str {
        match kind {
            KeyKind::Asr => &self.asr,
            KeyKind::DeepSeek => &self.deepseek,
        }
    }
    fn of_mut(&mut self, kind: KeyKind) -> &mut String {
        match kind {
            KeyKind::Asr => &mut self.asr,
            KeyKind::DeepSeek => &mut self.deepseek,
        }
    }
}

/// The keys, cached in memory.
#[derive(Default)]
pub struct KeyStore {
    keys: RwLock<Keys>,
    /// `None`: they live only in memory.
    file: Option<PathBuf>,
}

impl KeyStore {
    fn in_memory(asr: String, deepseek: String) -> KeyStore {
        KeyStore {
            keys: RwLock::new(Keys { asr, deepseek }),
            file: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(asr: &str, deepseek: &str) -> KeyStore {
        KeyStore::in_memory(asr.into(), deepseek.into())
    }

    /// Reads the keys saved in `local_dir`. The first time they are moved
    /// there from the Keychain, which may ask the user.
    pub fn load(local_dir: &Path) -> KeyStore {
        // Development: keys from the environment, not saved anywhere.
        if std::env::var_os("AUDIO_NOTES_DEV_KEYS").is_some() {
            let env = |n: &str| std::env::var(n).unwrap_or_default().trim().to_string();
            return KeyStore::in_memory(env("ASR_API_KEY"), env("DEEPSEEK_API_KEY"));
        }
        // A scratch dir must not take the real keys away.
        let scratch = std::env::var_os(an_store::paths::LOCAL_ENV).is_some();
        let old: Option<&dyn OldKeys> = if scratch { None } else { Some(&Keychain) };
        KeyStore::open(local_dir, old)
    }

    fn open(local_dir: &Path, old: Option<&dyn OldKeys>) -> KeyStore {
        let file = local_dir.join("keys.json");
        let keys = match read(&file) {
            Ok(Some(keys)) => keys,
            Ok(None) => old.map(|old| move_keys(old, &file)).unwrap_or_default(),
            Err(e) => {
                log::error!("cannot read {}: {e}", file.display());
                Keys::default()
            }
        };
        KeyStore {
            keys: RwLock::new(keys),
            file: Some(file),
        }
    }

    pub fn get(&self, kind: KeyKind) -> Option<String> {
        let keys = self.keys.read().unwrap();
        Some(keys.of(kind).trim())
            .filter(|k| !k.is_empty())
            .map(str::to_string)
    }

    /// Saves (or with an empty value, clears) a key.
    pub fn set(&self, kind: KeyKind, value: &str) -> Result<(), String> {
        let value = value.trim();
        if value.chars().any(char::is_control) || value.len() > 512 {
            return Err("Key 格式不正确".into());
        }
        let mut keys = self.keys.write().unwrap();
        let mut new = keys.clone();
        *new.of_mut(kind) = value.to_string();
        if let Some(file) = &self.file {
            write(file, &new).map_err(|e| format!("API Key 未保存：{e}"))?;
        }
        *keys = new;
        Ok(())
    }
}

/// `Ok(None)` when there is no file yet.
fn read(file: &Path) -> Result<Option<Keys>, String> {
    match std::fs::read(file) {
        // serde's message could quote the content.
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("not valid at line {}", e.line())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn write(file: &Path, keys: &Keys) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_private(file, &serde_json::to_vec_pretty(keys)?)
}

/// Where the keys were before.
trait OldKeys {
    /// `Ok(None)` when there is none.
    fn read(&self, kind: KeyKind) -> Result<Option<String>, String>;
    fn delete(&self, kind: KeyKind) -> Result<(), String>;
}

/// Moves the keys to `file` and returns them. What could not be read (the
/// user refused) stays where it is and is not asked for again: the file
/// exists from now on. Nothing is deleted before the file is known to be good.
fn move_keys(old: &dyn OldKeys, file: &Path) -> Keys {
    let mut keys = Keys::default();
    let mut found = Vec::new();
    for kind in [KeyKind::Asr, KeyKind::DeepSeek] {
        match old.read(kind) {
            Ok(Some(key)) => {
                *keys.of_mut(kind) = key;
                found.push(kind);
            }
            Ok(None) => {}
            Err(e) => log::warn!("{kind:?} key not taken from the Keychain: {e}"),
        }
    }
    let saved = write(file, &keys).map_err(|e| e.to_string());
    if let Err(e) = saved {
        log::error!("keys stay in the Keychain, cannot save them: {e}");
        return keys;
    }
    if read(file).ok().flatten().as_ref() != Some(&keys) {
        log::error!("keys stay in the Keychain, the saved file differs");
        return keys;
    }
    for kind in found {
        match old.delete(kind) {
            Ok(()) => log::info!("{kind:?} key moved out of the Keychain"),
            Err(e) => log::warn!("{kind:?} key moved, but still in the Keychain too: {e}"),
        }
    }
    keys
}

struct Keychain;

impl Keychain {
    const SERVICE: &str = "dev.audionotes.app";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    fn account(kind: KeyKind) -> &'static str {
        match kind {
            KeyKind::Asr => "asr",
            KeyKind::DeepSeek => "deepseek",
        }
    }
}

impl OldKeys for Keychain {
    fn read(&self, kind: KeyKind) -> Result<Option<String>, String> {
        use security_framework::passwords::get_generic_password;
        match get_generic_password(Self::SERVICE, Self::account(kind)) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| "not text".into()),
            Err(e) if e.code() == Self::NOT_FOUND => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn delete(&self, kind: KeyKind) -> Result<(), String> {
        security_framework::passwords::delete_generic_password(Self::SERVICE, Self::account(kind))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A Keychain with an ASR key; it refuses the DeepSeek key if `refuses`.
    #[derive(Default)]
    struct Fake {
        refuses: bool,
        reads: RefCell<usize>,
        deleted: RefCell<Vec<KeyKind>>,
    }

    impl OldKeys for Fake {
        fn read(&self, kind: KeyKind) -> Result<Option<String>, String> {
            *self.reads.borrow_mut() += 1;
            match kind {
                KeyKind::Asr => Ok(Some("old-asr".into())),
                KeyKind::DeepSeek if self.refuses => Err("user refused".into()),
                KeyKind::DeepSeek => Ok(None),
            }
        }
        fn delete(&self, kind: KeyKind) -> Result<(), String> {
            self.deleted.borrow_mut().push(kind);
            Ok(())
        }
    }

    #[test]
    fn saved_for_this_user_only() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("local");
        let keys = KeyStore::open(&local, None);
        assert_eq!(keys.get(KeyKind::Asr), None);
        assert!(!local.exists(), "nothing to save yet");
        keys.set(KeyKind::Asr, " a \n").unwrap();
        keys.set(KeyKind::DeepSeek, "d").unwrap();
        keys.set(KeyKind::DeepSeek, "").unwrap();
        assert!(keys.set(KeyKind::Asr, "a\nb").is_err());

        let again = KeyStore::open(&local, None);
        assert_eq!(again.get(KeyKind::Asr).as_deref(), Some("a"));
        assert_eq!(again.get(KeyKind::DeepSeek), None);
        let mode = std::fs::metadata(local.join("keys.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn moved_from_the_keychain_once() {
        let dir = tempfile::tempdir().unwrap();
        let old = Fake::default();
        let keys = KeyStore::open(dir.path(), Some(&old));
        assert_eq!(keys.get(KeyKind::Asr).as_deref(), Some("old-asr"));
        assert_eq!(*old.deleted.borrow(), [KeyKind::Asr]);

        // From now on the Keychain is left alone, also without any key.
        keys.set(KeyKind::Asr, "").unwrap();
        let keys = KeyStore::open(dir.path(), Some(&old));
        assert_eq!(keys.get(KeyKind::Asr), None);
        assert_eq!(*old.reads.borrow(), 2);
    }

    #[test]
    fn a_refused_key_stays_and_is_not_asked_for_again() {
        let dir = tempfile::tempdir().unwrap();
        let old = Fake {
            refuses: true,
            ..Default::default()
        };
        KeyStore::open(dir.path(), Some(&old));
        KeyStore::open(dir.path(), Some(&old));
        assert_eq!(*old.reads.borrow(), 2);
        assert_eq!(*old.deleted.borrow(), [KeyKind::Asr]);
    }

    #[test]
    fn nothing_is_deleted_when_the_file_cannot_be_saved() {
        let dir = tempfile::tempdir().unwrap();
        // A file where the folder should be.
        let local = dir.path().join("local");
        std::fs::write(&local, b"").unwrap();
        let old = Fake::default();
        let keys = KeyStore::open(&local, Some(&old));
        assert!(old.deleted.borrow().is_empty());
        assert_eq!(keys.get(KeyKind::Asr), None);

        let file = local.join("keys.json");
        let keys = move_keys(&old, &file);
        assert_eq!(keys.asr, "old-asr", "usable until the next start");
        assert!(old.deleted.borrow().is_empty());
    }

    #[test]
    fn a_broken_file_does_not_bring_the_keychain_back() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("keys.json"), b"{oops").unwrap();
        let old = Fake::default();
        let keys = KeyStore::open(dir.path(), Some(&old));
        assert_eq!(keys.get(KeyKind::Asr), None);
        assert_eq!(*old.reads.borrow(), 0);
        keys.set(KeyKind::Asr, "new").unwrap();
        let again = KeyStore::open(dir.path(), None);
        assert_eq!(again.get(KeyKind::Asr).as_deref(), Some("new"));
    }
}
