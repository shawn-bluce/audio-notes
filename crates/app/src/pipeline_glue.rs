//! Connects the pipeline to the app: API keys come from the Keychain cache.

use std::sync::Arc;

use an_pipeline::{Keys, Pipeline, Services};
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
    Pipeline::start(lib, Services::production(Arc::new(KeychainKeys(keys))))
}
