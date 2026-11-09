//! What the pipeline needs from the outside world, as traits so tests can
//! substitute fakes: the two APIs, the API keys and the clock.

use std::path::Path;
use std::sync::Arc;

use an_core::SummaryTemplate;
use an_services::asr::{self, AsrError, QueryOutcome};
use an_services::llm::{self, LlmError, SummaryOutcome};
use chrono::{DateTime, Utc};

/// Speech recognition (Doubao recording-file ASR). Calls block; they are
/// only made from worker threads.
pub trait AsrService: Send + Sync {
    /// Starts task `task_id` for the audio at `audio`. `hotwords` may be
    /// empty.
    fn submit(
        &self,
        key: &str,
        task_id: &str,
        audio: &Path,
        hotwords: &[String],
    ) -> Result<(), AsrError>;
    /// Asks where task `task_id` stands.
    fn query(&self, key: &str, task_id: &str) -> Result<QueryOutcome, AsrError>;
}

/// AI summaries (DeepSeek). Blocks; only called from worker threads.
pub trait LlmService: Send + Sync {
    /// Summarizes `input` (built by `an_core::summary_input`) as `template`
    /// prescribes. `model`, `effort` and the template are resolved from the
    /// recording and the library settings at call time.
    fn summarize(
        &self,
        key: &str,
        model: &str,
        effort: &str,
        template: SummaryTemplate,
        input: &str,
    ) -> Result<SummaryOutcome, LlmError>;
}

/// The API keys. The app reads them from the macOS Keychain; they may change
/// at any time, so they are asked for on every use. Empty counts as missing.
pub trait Keys: Send + Sync {
    /// Volcengine (Doubao ASR) key.
    fn asr(&self) -> Option<String>;
    /// DeepSeek key.
    fn llm(&self) -> Option<String>;
}

/// Wall clock, injectable so tests control time.
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

/// The real clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// [`AsrService`] backed by [`an_services::asr::Client`].
#[derive(Debug, Clone)]
pub struct DoubaoAsr {
    pub base_url: String,
}

impl Default for DoubaoAsr {
    fn default() -> Self {
        DoubaoAsr {
            base_url: asr::DEFAULT_BASE_URL.to_string(),
        }
    }
}

impl AsrService for DoubaoAsr {
    fn submit(
        &self,
        key: &str,
        task_id: &str,
        audio: &Path,
        hotwords: &[String],
    ) -> Result<(), AsrError> {
        asr::Client::new(self.base_url.as_str(), key).submit(task_id, audio, hotwords)
    }
    fn query(&self, key: &str, task_id: &str) -> Result<QueryOutcome, AsrError> {
        asr::Client::new(self.base_url.as_str(), key).query(task_id)
    }
}

/// [`LlmService`] backed by [`an_services::llm::Client`].
#[derive(Debug, Clone)]
pub struct DeepSeekLlm {
    pub base_url: String,
}

impl Default for DeepSeekLlm {
    fn default() -> Self {
        DeepSeekLlm {
            base_url: llm::DEFAULT_BASE_URL.to_string(),
        }
    }
}

impl LlmService for DeepSeekLlm {
    fn summarize(
        &self,
        key: &str,
        model: &str,
        effort: &str,
        template: SummaryTemplate,
        input: &str,
    ) -> Result<SummaryOutcome, LlmError> {
        llm::Client::new(self.base_url.as_str(), key, model, effort).summarize(template, input)
    }
}

/// Everything [`crate::Pipeline::start`] needs besides the library.
#[derive(Clone)]
pub struct Services {
    pub asr: Arc<dyn AsrService>,
    pub llm: Arc<dyn LlmService>,
    pub keys: Arc<dyn Keys>,
    pub clock: Arc<dyn Clock>,
}

impl Services {
    /// The production APIs and the system clock.
    pub fn production(keys: Arc<dyn Keys>) -> Services {
        Services {
            asr: Arc::new(DoubaoAsr::default()),
            llm: Arc::new(DeepSeekLlm::default()),
            keys,
            clock: Arc::new(SystemClock),
        }
    }

    pub(crate) fn asr_key(&self) -> Option<String> {
        self.keys.asr().filter(|k| !k.trim().is_empty())
    }

    pub(crate) fn llm_key(&self) -> Option<String> {
        self.keys.llm().filter(|k| !k.trim().is_empty())
    }
}
