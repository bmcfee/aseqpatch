pub mod alsa_seq;
pub mod mock;

pub use alsa_seq::AlsaSeqBackend;
pub use mock::MockBackend;

use crate::model::{PortAddr, TopologySnapshot};

/// Callback invoked from a backend watcher whenever MIDI topology or connections change.
pub type SnapshotCallback = Box<dyn Fn(TopologySnapshot) + Send + Sync>;

/// Abstraction over a MIDI sequencer routing backend (live ALSA or in-memory mock).
pub trait MidiBackend: Send {
    fn name(&self) -> &'static str;
    fn snapshot(&self) -> Result<TopologySnapshot, String>;
    fn connect(&mut self, source: PortAddr, dest: PortAddr) -> Result<(), String>;
    fn disconnect(&mut self, source: PortAddr, dest: PortAddr) -> Result<(), String>;
    fn start_watcher(&mut self, on_snapshot: SnapshotCallback) -> Result<(), String>;
}
