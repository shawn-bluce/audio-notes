//! Everything the SwiftUI app (`macos/`) needs from Rust, behind one UniFFI
//! interface.
//!
//! - [`AppCore`]: opens the library, runs the pipeline, owns the recording
//!   session (start/stop, permission checks, saving, crash recovery) and all
//!   library writes. No UI code.
//! - [`AppListener`]: implemented in Swift; told what changed. It is called
//!   on Rust threads, so Swift hops to the main actor itself.
//! - `views`: plain records with everything ready to display.
//! - [`Transcript`]: the effective transcript and its playback navigation.
//!
//! Functions documented as "blocking" do IO; call them off the main thread.

uniffi::setup_scaffolding!("AudioNotesCore");

mod agents;
mod app;
mod edits;
mod keys;
mod logging;
mod notify;
mod people;
mod probe;
mod session;
mod transcript;
mod views;

#[cfg(test)]
mod tests;

pub use agents::{AgentGuide, GuideStep, Snippet, agent_guides};
pub use app::{AppCore, AppEvent, AppListener, LibraryState, NoticeKind};
pub use edits::{HotwordLookup, HotwordsCheck};
pub use keys::KeyKind;
pub use notify::{NotifyTarget, StageNotice};
pub use people::{
    PeopleLookup, PeopleMerge, PeopleSuggestions, PersonInfo, PersonSuggestion, SpeakerMerge,
};
pub use session::{LiveStatus, RecorderState, SilentWarning};
pub use transcript::{SentenceInfo, SpeakerInfo, SpeakerProgress, Transcript};
pub use views::*;

/// A refused or failed operation, with a readable Chinese reason.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum AppError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl AppError {
    fn new(reason: impl Into<String>) -> AppError {
        AppError::Failed {
            reason: reason.into(),
        }
    }
}

type AppResult<T> = Result<T, AppError>;
