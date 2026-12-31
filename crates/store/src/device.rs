//! This Mac's identity: a random id persisted locally plus the computer name
//! shown to other Macs ("正在 <设备名> 上进行").

use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::atomic::write_json;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

impl DeviceInfo {
    /// Loads `device.json` from `local_dir`, creating it on first launch. The
    /// name is refreshed from the system every time (it may be renamed).
    pub fn load_or_create(local_dir: &Path) -> std::io::Result<DeviceInfo> {
        fs::create_dir_all(local_dir)?;
        let path = local_dir.join("device.json");
        let name = computer_name();
        if let Ok(bytes) = fs::read(&path)
            && let Ok(mut info) = serde_json::from_slice::<DeviceInfo>(&bytes)
            && !info.id.is_empty()
        {
            if info.name != name {
                info.name = name;
                write_json(&path, &info)?;
            }
            return Ok(info);
        }
        let info = DeviceInfo {
            id: new_device_id(),
            name,
        };
        write_json(&path, &info)?;
        Ok(info)
    }
}

/// Held by the running app: a second one with the same local data would be
/// the same device and run every stage again. Released when dropped, and by
/// the system when the app ends in any way.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// None when another app still holds it after `patience`: one that is
    /// just quitting needs a moment.
    pub fn acquire(local_dir: &Path, patience: Duration) -> std::io::Result<Option<InstanceLock>> {
        fs::create_dir_all(local_dir)?;
        let file = File::create(local_dir.join("instance.lock"))?;
        let deadline = Instant::now() + patience;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(InstanceLock { _file: file })),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return Ok(None),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)),
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
    }
}

fn new_device_id() -> String {
    use rand::Rng;
    let bytes: [u8; 16] = rand::thread_rng().r#gen();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The user-visible computer name ("张三的 MacBook Pro").
pub fn computer_name() -> String {
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        fn SCDynamicStoreCopyComputerName(
            store: *const std::ffi::c_void,
            encoding: *mut u32,
        ) -> CFStringRef;
    }
    // SAFETY: NULL store is allowed; the result follows the create rule.
    let raw = unsafe { SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut()) };
    if raw.is_null() {
        return "Mac".to_string();
    }
    let s = unsafe { CFString::wrap_under_create_rule(raw) };
    let name = s.to_string();
    if name.trim().is_empty() {
        "Mac".to_string()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_stable() {
        let dir = tempfile::tempdir().unwrap();
        let a = DeviceInfo::load_or_create(dir.path()).unwrap();
        let b = DeviceInfo::load_or_create(dir.path()).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.id.len(), 32);
        assert!(!a.name.is_empty());
    }
}
