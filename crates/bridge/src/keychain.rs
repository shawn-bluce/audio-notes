//! API keys in the macOS Keychain (generic passwords, service
//! `dev.audionotes.app`, accounts `asr` / `deepseek`). Never written to the
//! library, logs or exports.

use std::sync::RwLock;

use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

pub const SERVICE: &str = "dev.audionotes.app";

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeyKind {
    Asr,
    DeepSeek,
}

impl KeyKind {
    pub fn account(self) -> &'static str {
        match self {
            KeyKind::Asr => "asr",
            KeyKind::DeepSeek => "deepseek",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            KeyKind::Asr => "豆包语音识别",
            KeyKind::DeepSeek => "DeepSeek",
        }
    }
}

/// Keys cached in memory after the first Keychain read.
#[derive(Default)]
pub struct KeyStore {
    asr: RwLock<Option<String>>,
    deepseek: RwLock<Option<String>>,
    memory_only: bool,
}

impl KeyStore {
    /// Keys that live only in memory (tests).
    #[cfg(test)]
    pub(crate) fn in_memory(asr: &str, deepseek: &str) -> KeyStore {
        KeyStore {
            asr: RwLock::new(Some(asr.into())),
            deepseek: RwLock::new(Some(deepseek.into())),
            memory_only: true,
        }
    }

    pub fn load() -> KeyStore {
        // Development only: take keys from the environment and never touch
        // the Keychain (scripts/dev-run.sh with AUDIO_NOTES_DEV_KEYS=1).
        if std::env::var_os("AUDIO_NOTES_DEV_KEYS").is_some() {
            let env = |n: &str| std::env::var(n).ok().filter(|s| !s.trim().is_empty());
            return KeyStore {
                asr: RwLock::new(env("ASR_API_KEY")),
                deepseek: RwLock::new(env("DEEPSEEK_API_KEY")),
                memory_only: true,
            };
        }
        let read = |k: KeyKind| {
            get_generic_password(SERVICE, k.account())
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .filter(|s| !s.trim().is_empty())
        };
        KeyStore {
            asr: RwLock::new(read(KeyKind::Asr)),
            deepseek: RwLock::new(read(KeyKind::DeepSeek)),
            memory_only: false,
        }
    }

    fn slot(&self, k: KeyKind) -> &RwLock<Option<String>> {
        match k {
            KeyKind::Asr => &self.asr,
            KeyKind::DeepSeek => &self.deepseek,
        }
    }

    pub fn get(&self, k: KeyKind) -> Option<String> {
        self.slot(k).read().unwrap().clone()
    }

    /// Saves (or with an empty value, clears) a key.
    pub fn set(&self, k: KeyKind, value: &str) -> Result<(), String> {
        let value = value.trim();
        if self.memory_only {
            *self.slot(k).write().unwrap() = (!value.is_empty()).then(|| value.to_string());
            return Ok(());
        }
        if value.is_empty() {
            match delete_generic_password(SERVICE, k.account()) {
                Ok(()) => {}
                Err(e) if e.code() == -25300 => {} // errSecItemNotFound
                Err(e) => return Err(format!("无法从钥匙串删除：{e}")),
            }
            *self.slot(k).write().unwrap() = None;
            return Ok(());
        }
        if value.chars().any(char::is_control) || value.len() > 512 {
            return Err("Key 格式不正确".into());
        }
        set_generic_password(SERVICE, k.account(), value.as_bytes())
            .map_err(|e| format!("无法写入钥匙串：{e}"))?;
        *self.slot(k).write().unwrap() = Some(value.to_string());
        Ok(())
    }
}
