//! Stage scheduling for recordings: speech recognition, then AI summary.
//!
//! - [`rules`]: pure functions -- how a stage looks from this Mac
//!   ([`stage_view`], the 5-minute heartbeat rule) and whether a stage may be
//!   started ([`check_transcription`], [`check_summary`]).
//! - [`Pipeline`]: the scheduler. One thread decides what is due; each
//!   network call (ASR submit, ASR query, LLM summary) runs on its own
//!   short-lived worker thread, so the scheduler never blocks on the network.
//!
//! All state is in each recording's `job.json` (library protocol v1), so a
//! restart resumes where it left off, and other Macs see who is running what.
//! Every change goes through [`an_store::Library::transaction`], which
//! reloads the recording and publishes a `LibraryEvent::Changed` to the
//! library's subscribers. On top of that, [`Pipeline::subscribe`] reports
//! stage runs that ended on this Mac ([`StageEvent`]), for notifications.

mod engine;
pub mod rules;
mod services;

pub use engine::{
    ASR_MAX_PROCESSING, ASR_RETRY_DELAYS, LLM_RETRY_DELAYS, Pipeline, QueueProgress, StageEnd,
    StageEvent, StageKind, poll_interval,
};
pub use rules::{
    HEARTBEAT_EVERY, HEARTBEAT_STALE, StageView, check_summary, check_transcription, has_text,
    never_transcribed, stage_view,
};
pub use services::{
    AsrService, Clock, DeepSeekLlm, DoubaoAsr, Keys, LlmService, Services, SystemClock,
};

#[cfg(test)]
mod tests;
