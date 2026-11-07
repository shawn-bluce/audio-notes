//! Sending `RecEvent`s without ever blocking.

use crate::RecEvent;

/// Unbounded sender: `send` never blocks and never fails loudly, so it is safe
/// to call from the writer thread (the real-time IOProc never sends events).
#[derive(Clone)]
pub struct Events(async_channel::Sender<RecEvent>);

impl Events {
    pub fn new(tx: async_channel::Sender<RecEvent>) -> Self {
        Self(tx)
    }

    pub fn send(&self, event: RecEvent) {
        log::debug!("event: {event:?}");
        // Unbounded: only fails once the receiver is gone, which is fine.
        let _ = self.0.try_send(event);
    }
}
