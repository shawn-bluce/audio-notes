//! Convert journals left behind by a killed recorder into M4A files.
//!
//!     cargo run -p an-recorder --example recover -- [DIR=./rec-out]

use std::path::PathBuf;

use an_recorder::Recorder;

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "rec-out".into()));
    let results = Recorder::recover_orphans(&dir);
    if results.is_empty() {
        println!("nothing to recover in {}", dir.display());
    }
    for r in results {
        match r {
            Ok(saved) => println!("recovered: {saved:#?}"),
            Err(e) => println!("FAILED (journal kept): {e}"),
        }
    }
}
