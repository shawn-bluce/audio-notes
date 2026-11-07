//! Clients for the external APIs: Doubao recording-file ASR ([`asr`]) and
//! DeepSeek summaries ([`llm`]).
//!
//! Both are blocking (`ureq`) and meant to be called from worker threads
//! (design D2). They are pure HTTP: no storage, no scheduling, no retries --
//! the pipeline owns the lifecycle and uses `is_retryable()` on the errors to
//! decide whether to try again. Request formats, headers and status handling
//! are ported from the Go app (design D9), which was verified against the
//! live APIs.

pub mod asr;
pub mod llm;

mod http;

#[cfg(test)]
mod fake_server;
