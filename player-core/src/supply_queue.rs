//! One requested reservation at a time. Request credit prevents speculative
//! reservation of the following occurrence before the engine actually asks.
//! Closing either end wakes the other. Never join a producer under a service lock.
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

pub struct SupplyQueue<T> {
    credit: SyncSender<()>,
    items: Receiver<Option<T>>,
}
impl<T: Send + 'static> SupplyQueue<T> {
    pub fn start(mut admit: impl FnMut() -> Option<T> + Send + 'static) -> std::io::Result<Self> {
        let (credit, requests) = sync_channel(1);
        let (supply, items) = sync_channel(1);
        std::thread::Builder::new()
            .name("player-supply".into())
            // Admission can decode a full track. Match the funkot-core loader stack.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                while requests.recv().is_ok() {
                    if supply.send(admit()).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { credit, items })
    }

    pub fn pop(&mut self) -> Option<T> {
        self.credit.send(()).ok()?;
        self.items.recv().ok().flatten()
    }
}
