//! The shared library on iCloud Drive: protocol v1 file formats, atomic
//! writes, scanning into an in-memory index, conflict-copy resolution, file
//! watching, on-demand download and import validation.

pub mod atomic;
pub mod conflict;
pub mod device;
pub mod download;
pub mod import;
pub mod library;
pub mod model;
pub mod paths;
mod watch;

pub use device::DeviceInfo;
pub use library::{
    CorruptFile, Library, LibraryEvent, Recording, StoreError, StoreResult, TranscriptData, Txn,
};
pub use model::*;
pub use paths::{LibraryPaths, OpenError};
