//! The shared library on iCloud Drive: protocol v1 file formats, atomic
//! writes, scanning into an in-memory index, conflict-copy resolution, file
//! watching, on-demand download and import validation. [`reader`] reads the
//! same library without ever changing it.

pub mod atomic;
pub mod conflict;
pub mod device;
pub mod download;
pub mod import;
pub mod library;
pub mod model;
pub mod paths;
pub mod reader;
pub mod stage;
mod trash;
mod watch;

pub use device::{DeviceInfo, InstanceLock};
pub use library::{
    CorruptFile, Library, LibraryEvent, Recording, StoreError, StoreResult, TranscriptData, Txn,
    time_title,
};
pub use model::*;
pub use paths::{LibraryPaths, OpenError};
pub use reader::{LibraryReader, ReadError};
pub use stage::{HEARTBEAT_STALE, StageView, stage_view};
