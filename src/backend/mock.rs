use std::sync::{Arc, Mutex};

use crate::backend::{MidiBackend, SnapshotCallback};
use crate::model::{ClientInfo, Connection, PortAddr, PortCaps, PortInfo, TopologySnapshot};

/// In-memory simulated ALSA MIDI patchbay backend enabled with `--demo`.
pub struct MockBackend {
    state: Arc<Mutex<TopologySnapshot>>,
    callback: Arc<Mutex<Option<SnapshotCallback>>>,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn port(client: i32, port_id: i32, name: &str, src: bool, dst: bool) -> PortInfo {
    PortInfo {
        addr: PortAddr::new(client, port_id),
        name: name.to_string(),
        caps: PortCaps {
            read: src,
            subs_read: src,
            write: dst,
            subs_write: dst,
            duplex: src && dst,
            no_export: false,
        },
    }
}

impl MockBackend {
    #[must_use]
    pub fn new() -> Self {
        let clients = vec![
            ClientInfo {
                id: 0,
                name: "System".to_string(),
                is_system: true,
                is_midi_through: false,
                ports: vec![
                    port(0, 0, "Timer", true, true),
                    port(0, 1, "Announce", true, false),
                ],
            },
            ClientInfo {
                id: 14,
                name: "Midi Through".to_string(),
                is_system: false,
                is_midi_through: true,
                ports: vec![port(14, 0, "Midi Through Port-0", true, true)],
            },
            ClientInfo {
                id: 20,
                name: "Arturia KeyStep 37".to_string(),
                is_system: false,
                is_midi_through: false,
                ports: vec![port(20, 0, "Arturia KeyStep 37 MIDI 1", true, true)],
            },
            ClientInfo {
                id: 24,
                name: "MOTU micro lite".to_string(),
                is_system: false,
                is_midi_through: false,
                ports: vec![
                    port(24, 0, "MOTU micro lite MIDI 1", true, true),
                    port(24, 1, "MOTU micro lite MIDI 2", true, true),
                    port(24, 2, "MOTU micro lite MIDI 3", true, true),
                    port(24, 3, "MOTU micro lite MIDI 4", true, true),
                ],
            },
            ClientInfo {
                id: 28,
                name: "Yamaha reface DX".to_string(),
                is_system: false,
                is_midi_through: false,
                ports: vec![port(28, 0, "reface DX MIDI 1", true, true)],
            },
            ClientInfo {
                id: 32,
                name: "Sequential Prophet-6".to_string(),
                is_system: false,
                is_midi_through: false,
                ports: vec![port(32, 0, "Prophet-6 MIDI 1", true, true)],
            },
            ClientInfo {
                id: 128,
                name: "Bitwig Studio".to_string(),
                is_system: false,
                is_midi_through: false,
                ports: vec![
                    port(128, 0, "Bitwig Clock Out", true, false),
                    port(128, 1, "Bitwig Synth Track", true, false),
                    port(128, 2, "Bitwig MIDI In", false, true),
                ],
            },
            ClientInfo {
                id: 130,
                name: "FluidSynth".to_string(),
                is_system: false,
                is_midi_through: false,
                ports: vec![port(130, 0, "Synth input port (130:0)", false, true)],
            },
        ];

        let mut connections = vec![
            Connection::new(PortAddr::new(20, 0), PortAddr::new(128, 2)),
            Connection::new(PortAddr::new(20, 0), PortAddr::new(28, 0)),
            Connection::new(PortAddr::new(128, 0), PortAddr::new(24, 0)),
            Connection::new(PortAddr::new(128, 1), PortAddr::new(32, 0)),
            Connection::new(PortAddr::new(24, 1), PortAddr::new(130, 0)),
        ];
        connections.sort();

        Self {
            state: Arc::new(Mutex::new(TopologySnapshot {
                clients,
                connections,
            })),
            callback: Arc::new(Mutex::new(None)),
        }
    }

    fn notify(&self, snapshot: TopologySnapshot) {
        if let Ok(guard) = self.callback.lock()
            && let Some(cb) = guard.as_ref()
        {
            cb(snapshot);
        }
    }
}

impl MidiBackend for MockBackend {
    fn name(&self) -> &'static str {
        "Mock Demo"
    }

    fn snapshot(&self) -> Result<TopologySnapshot, String> {
        let guard = self
            .state
            .lock()
            .map_err(|_| "Mock state lock poisoned".to_string())?;
        Ok(guard.clone())
    }

    fn connect(&mut self, source: PortAddr, dest: PortAddr) -> Result<(), String> {
        let updated = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "Mock state lock poisoned".to_string())?;
            let (_, src_port) = guard
                .port(source)
                .ok_or_else(|| format!("Source port {source} not found"))?;
            if !src_port.is_source() {
                return Err(format!("Port {source} is not a MIDI source"));
            }
            let (_, dst_port) = guard
                .port(dest)
                .ok_or_else(|| format!("Destination port {dest} not found"))?;
            if !dst_port.is_destination() {
                return Err(format!("Port {dest} is not a MIDI destination"));
            }

            let conn = Connection::new(source, dest);
            if !guard.connections.contains(&conn) {
                guard.connections.push(conn);
                guard.connections.sort();
            }
            guard.clone()
        };
        self.notify(updated);
        Ok(())
    }

    fn disconnect(&mut self, source: PortAddr, dest: PortAddr) -> Result<(), String> {
        let updated = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "Mock state lock poisoned".to_string())?;
            let conn = Connection::new(source, dest);
            guard.connections.retain(|c| *c != conn);
            guard.clone()
        };
        self.notify(updated);
        Ok(())
    }

    fn start_watcher(&mut self, on_snapshot: SnapshotCallback) -> Result<(), String> {
        let mut guard = self
            .callback
            .lock()
            .map_err(|_| "Mock callback lock poisoned".to_string())?;
        *guard = Some(on_snapshot);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn mock_backend_connect_disconnect_and_watcher() {
        let mut backend = MockBackend::new();
        let initial = backend.snapshot().expect("initial snapshot");
        assert_eq!(initial.visible_counts(false), (10, 10, 5));

        let events = Arc::new(AtomicUsize::new(0));
        let events_clone = Arc::clone(&events);
        backend
            .start_watcher(Box::new(move |_| {
                events_clone.fetch_add(1, Ordering::SeqCst);
            }))
            .expect("watcher");

        // Connect KeyStep -> FluidSynth
        let src = PortAddr::new(20, 0);
        let dst = PortAddr::new(130, 0);
        backend.connect(src, dst).expect("connect");
        assert!(backend.snapshot().expect("snap").is_connected(src, dst));
        assert_eq!(events.load(Ordering::SeqCst), 1);

        // Disconnect KeyStep -> FluidSynth
        backend.disconnect(src, dst).expect("disconnect");
        assert!(!backend.snapshot().expect("snap").is_connected(src, dst));
        assert_eq!(events.load(Ordering::SeqCst), 2);

        // Invalid port capability rejected cleanly.
        let invalid = backend.connect(PortAddr::new(130, 0), PortAddr::new(128, 0));
        assert!(invalid.is_err());
    }
}
