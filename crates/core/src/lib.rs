//! Pure logic shared by every other crate: data types, validation, speaker
//! labels, text formatting, keyword search, Markdown export and the AI
//! summary input. No IO, no UI, no network.
//!
//! - [`model`]: on-disk data types and small display helpers.
//! - [`validate`] / [`tags`]: checks and normalization of user input, with
//!   Chinese error messages.
//! - [`transcript`]: [`TranscriptView`], the effective transcript (user
//!   corrections applied, speakers numbered and labelled).
//! - [`fix`]: finding and replacing hotwords the ASR wrote with the wrong
//!   characters.
//! - [`api`]: what the speech recognizer and the summarizer accept.
//! - [`day`]: dates relative to today, for lists.
//! - [`people`]: who takes part in recordings, and finding them by name.
//! - [`textfmt`]: dates with weekdays, `m:ss` clocks, one-line fields.
//! - [`search`]: keyword search with highlighted snippets.
//! - [`export`]: Markdown export and its default file name.
//! - [`summary_input`]: the text sent to the LLM for summarization.
//! - [`template`]: AI summary scenario templates (ids, names, section labels).

pub mod api;
pub mod day;
pub mod export;
pub mod fix;
pub mod model;
pub mod people;
pub mod search;
pub mod summary_input;
pub mod tags;
pub mod template;
pub mod textfmt;
pub mod transcript;
pub mod validate;

pub use api::AudioFormat;
pub use fix::{Fixes, Suggester};
pub use model::*;
pub use template::{SectionLabels, SummaryTemplate};
pub use transcript::{Sentence, TranscriptView};
pub use validate::ValidationError;
