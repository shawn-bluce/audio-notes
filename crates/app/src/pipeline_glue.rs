//! Connects the pipeline to the app: API keys come from the Keychain cache.

use std::sync::Arc;

use an_pipeline::{DeepSeekLlm, DoubaoAsr, Keys, Pipeline, Services};
use an_store::Library;

use crate::keychain::{KeyKind, KeyStore};

struct KeychainKeys(Arc<KeyStore>);

impl Keys for KeychainKeys {
    fn asr(&self) -> Option<String> {
        self.0.get(KeyKind::Asr)
    }
    fn llm(&self) -> Option<String> {
        self.0.get(KeyKind::DeepSeek)
    }
}

pub fn start(lib: Arc<Library>, keys: Arc<KeyStore>) -> Pipeline {
    let mut services = Services::production(Arc::new(KeychainKeys(keys)));
    // Development: point both APIs elsewhere (e.g. an unreachable address to
    // exercise the UI without real, billed calls).
    if let Ok(base) = std::env::var("AUDIO_NOTES_API_BASE") {
        log::warn!("AUDIO_NOTES_API_BASE set: ASR and LLM calls go to {base}");
        services.asr = Arc::new(DoubaoAsr {
            base_url: base.clone(),
        });
        services.llm = Arc::new(DeepSeekLlm { base_url: base });
    }
    Pipeline::start(lib, services)
}
