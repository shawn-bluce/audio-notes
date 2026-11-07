//! Record for N seconds, then stop and print the result.
//!
//!     cargo run -p an-recorder --example rec -- [SECONDS=10] [DIR=./rec-out]
//!
//! Set `RUST_LOG=debug` for diagnostics (default: info). The terminal app
//! running this needs the Microphone and "System Audio Recording Only"
//! permissions, otherwise the channels are pure digital silence.

use std::path::PathBuf;
use std::time::Duration;

use an_recorder::{RecEvent, Recorder};

fn main() -> anyhow::Result<()> {
    init_logger();
    let mut args = std::env::args().skip(1);
    let secs: u64 = args.next().map_or(Ok(10), |a| a.parse())?;
    let dir = PathBuf::from(args.next().unwrap_or_else(|| "rec-out".into()));

    let handle = Recorder::start(&dir)?;
    eprintln!("recording {secs} s into {}", dir.display());

    // Print events as they come; the channel closes when the recording has ended.
    let events = handle.events.clone();
    let printer = std::thread::spawn(move || {
        while let Ok(ev) = events.recv_blocking() {
            eprintln!("event: {ev:?}");
            if matches!(ev, RecEvent::PowerStop(_) | RecEvent::Error(_)) {
                eprintln!("(recording ended by itself)");
            }
        }
    });

    for _ in 0..secs * 2 {
        std::thread::sleep(Duration::from_millis(500));
        let l = &handle.levels;
        eprintln!(
            "elapsed {:>5.1}s  mic {:>6.1} dBFS ({:.2})  system {:>6.1} dBFS ({:.2})",
            handle.elapsed().as_secs_f64(),
            l.mic_db(),
            l.mic(),
            l.system_db(),
            l.system(),
        );
    }

    let saved = handle.stop();
    let _ = printer.join();
    match saved? {
        Some(s) => println!("{s:#?}"),
        None => println!("no audio was recorded"),
    }
    Ok(())
}

/// Minimal stderr logger (RUST_LOG=error|warn|info|debug|trace, default info).
fn init_logger() {
    struct Stderr;
    impl log::Log for Stderr {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::max_level()
        }
        fn log(&self, r: &log::Record) {
            if self.enabled(r.metadata()) {
                eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
            }
        }
        fn flush(&self) {}
    }
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(log::LevelFilter::Info);
    let _ = log::set_logger(&Stderr);
    log::set_max_level(level);
}
