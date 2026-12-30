pub mod history;
pub mod preset;

pub use history::{PatchAction, UndoDelta, UndoStack};
pub use preset::{
    Preset, PresetResolution, PresetRule, PresetStore, normalize_alsa_name, resolve_preset,
};

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

/// ALSA Sequencer port address (`client:port`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PortAddr {
    pub client: i32,
    pub port: i32,
}

impl PortAddr {
    #[must_use]
    pub const fn new(client: i32, port: i32) -> Self {
        Self { client, port }
    }
}

impl fmt::Display for PortAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.client, self.port)
    }
}

/// Capability flags relevant to ALSA sequencer MIDI routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PortCaps {
    pub read: bool,
    pub write: bool,
    pub subs_read: bool,
    pub subs_write: bool,
    pub no_export: bool,
    pub duplex: bool,
}

impl PortCaps {
    /// Returns `true` if this port can act as a MIDI source (output) in the patchbay.
    #[must_use]
    pub const fn is_source(&self) -> bool {
        self.read && self.subs_read && !self.no_export
    }

    /// Returns `true` if this port can act as a MIDI destination (input) in the patchbay.
    #[must_use]
    pub const fn is_destination(&self) -> bool {
        self.write && self.subs_write && !self.no_export
    }
}

/// A single MIDI port belonging to an ALSA client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub addr: PortAddr,
    pub name: String,
    pub caps: PortCaps,
}

impl PortInfo {
    #[must_use]
    pub const fn is_source(&self) -> bool {
        self.caps.is_source()
    }

    #[must_use]
    pub const fn is_destination(&self) -> bool {
        self.caps.is_destination()
    }
}

/// An ALSA sequencer client and its exposed ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    pub id: i32,
    pub name: String,
    pub is_system: bool,
    pub is_midi_through: bool,
    pub ports: Vec<PortInfo>,
}

/// A directed MIDI subscription from a source port to a destination port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Connection {
    pub source: PortAddr,
    pub dest: PortAddr,
}

impl Connection {
    #[must_use]
    pub const fn new(source: PortAddr, dest: PortAddr) -> Self {
        Self { source, dest }
    }
}

/// Immutable point-in-time snapshot of ALSA MIDI clients, ports, and connections.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopologySnapshot {
    pub clients: Vec<ClientInfo>,
    pub connections: Vec<Connection>,
}

impl TopologySnapshot {
    #[must_use]
    pub fn client(&self, id: i32) -> Option<&ClientInfo> {
        self.clients.iter().find(|c| c.id == id)
    }

    #[must_use]
    pub fn port(&self, addr: PortAddr) -> Option<(&ClientInfo, &PortInfo)> {
        let client = self.client(addr.client)?;
        let port = client.ports.iter().find(|p| p.addr == addr)?;
        Some((client, port))
    }

    #[must_use]
    pub fn is_connected(&self, source: PortAddr, dest: PortAddr) -> bool {
        let target = Connection::new(source, dest);
        self.connections.contains(&target)
    }

    #[must_use]
    pub fn connections_for_source(&self, source: PortAddr) -> Vec<Connection> {
        self.connections
            .iter()
            .copied()
            .filter(|c| c.source == source)
            .collect()
    }

    #[must_use]
    pub fn connections_for_dest(&self, dest: PortAddr) -> Vec<Connection> {
        self.connections
            .iter()
            .copied()
            .filter(|c| c.dest == dest)
            .collect()
    }

    #[must_use]
    pub fn port_label(&self, addr: PortAddr) -> String {
        self.port(addr).map_or_else(
            || addr.to_string(),
            |(client, port)| format!("{}:{}", client.name, port.name),
        )
    }

    #[must_use]
    pub fn connection_label(&self, conn: Connection) -> String {
        format!(
            "{} -> {}",
            self.port_label(conn.source),
            self.port_label(conn.dest)
        )
    }

    #[must_use]
    pub fn is_connection_visible(&self, conn: Connection, show_system: bool) -> bool {
        self.port(conn.source)
            .is_some_and(|(sc, sp)| (!sc.is_system || show_system) && sp.is_source())
            && self
                .port(conn.dest)
                .is_some_and(|(dc, dp)| (!dc.is_system || show_system) && dp.is_destination())
    }

    #[must_use]
    pub fn visible_connections(&self, show_system: bool) -> Vec<Connection> {
        self.connections
            .iter()
            .copied()
            .filter(|&c| self.is_connection_visible(c, show_system))
            .collect()
    }

    #[must_use]
    pub fn visible_connections_for_source(
        &self,
        source: PortAddr,
        show_system: bool,
    ) -> Vec<Connection> {
        self.connections
            .iter()
            .copied()
            .filter(|&c| c.source == source && self.is_connection_visible(c, show_system))
            .collect()
    }

    #[must_use]
    pub fn visible_connections_for_dest(
        &self,
        dest: PortAddr,
        show_system: bool,
    ) -> Vec<Connection> {
        self.connections
            .iter()
            .copied()
            .filter(|&c| c.dest == dest && self.is_connection_visible(c, show_system))
            .collect()
    }

    /// Returns `(visible_sources, visible_destinations, visible_connections)`.
    #[must_use]
    pub fn visible_counts(&self, show_system: bool) -> (usize, usize, usize) {
        let mut sources = 0usize;
        let mut destinations = 0usize;

        for client in &self.clients {
            if client.is_system && !show_system {
                continue;
            }
            for port in &client.ports {
                if port.is_source() {
                    sources += 1;
                }
                if port.is_destination() {
                    destinations += 1;
                }
            }
        }

        let connections = self
            .connections
            .iter()
            .filter(|&&c| self.is_connection_visible(c, show_system))
            .count();

        (sources, destinations, connections)
    }
}

/// Whether a port in a filtered view matched the search query directly or was retained as a connected counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMatch {
    Direct,
    Counterpart,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredPort<'a> {
    pub port: &'a PortInfo,
    pub match_kind: FilterMatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredClientGroup<'a> {
    pub client: &'a ClientInfo,
    pub ports: Vec<FilteredPort<'a>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilteredTopology<'a> {
    pub sources: Vec<FilteredClientGroup<'a>>,
    pub destinations: Vec<FilteredClientGroup<'a>>,
    pub connections: Vec<Connection>,
}

fn port_matches_query(client: &ClientInfo, port: &PortInfo, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let addr_str = port.addr.to_string();
    client.name.to_lowercase().contains(needle)
        || port.name.to_lowercase().contains(needle)
        || addr_str.contains(needle)
}

/// Filters a topology snapshot by system-port visibility and case-insensitive substring query.
///
/// When a non-empty filter query is active, connected counterparts on the opposite side are kept
/// visible (marked [`FilterMatch::Counterpart`]) so active routes remain legible.
#[must_use]
pub fn filter_topology<'a>(
    snapshot: &'a TopologySnapshot,
    show_system: bool,
    query: &str,
) -> FilteredTopology<'a> {
    let needle = query.trim().to_lowercase();

    let mut visible_sources = BTreeSet::new();
    let mut visible_dests = BTreeSet::new();
    let mut direct_sources = BTreeSet::new();
    let mut direct_dests = BTreeSet::new();

    for client in &snapshot.clients {
        if client.is_system && !show_system {
            continue;
        }
        for port in &client.ports {
            let matches = port_matches_query(client, port, &needle);
            if port.is_source() {
                visible_sources.insert(port.addr);
                if matches {
                    direct_sources.insert(port.addr);
                }
            }
            if port.is_destination() {
                visible_dests.insert(port.addr);
                if matches {
                    direct_dests.insert(port.addr);
                }
            }
        }
    }

    let mut counterpart_sources = BTreeSet::new();
    let mut counterpart_dests = BTreeSet::new();

    if !needle.is_empty() {
        for conn in &snapshot.connections {
            if !visible_sources.contains(&conn.source) || !visible_dests.contains(&conn.dest) {
                continue;
            }
            if direct_sources.contains(&conn.source) && !direct_dests.contains(&conn.dest) {
                counterpart_dests.insert(conn.dest);
            }
            if direct_dests.contains(&conn.dest) && !direct_sources.contains(&conn.source) {
                counterpart_sources.insert(conn.source);
            }
        }
    }

    let mut sources = Vec::new();
    let mut destinations = Vec::new();
    let mut kept_sources = BTreeSet::new();
    let mut kept_dests = BTreeSet::new();

    for client in &snapshot.clients {
        if client.is_system && !show_system {
            continue;
        }

        let mut src_ports = Vec::new();
        let mut dst_ports = Vec::new();

        for port in &client.ports {
            if port.is_source() {
                let kind = if direct_sources.contains(&port.addr) {
                    Some(FilterMatch::Direct)
                } else if counterpart_sources.contains(&port.addr) {
                    Some(FilterMatch::Counterpart)
                } else {
                    None
                };
                if let Some(match_kind) = kind {
                    kept_sources.insert(port.addr);
                    src_ports.push(FilteredPort { port, match_kind });
                }
            }

            if port.is_destination() {
                let kind = if direct_dests.contains(&port.addr) {
                    Some(FilterMatch::Direct)
                } else if counterpart_dests.contains(&port.addr) {
                    Some(FilterMatch::Counterpart)
                } else {
                    None
                };
                if let Some(match_kind) = kind {
                    kept_dests.insert(port.addr);
                    dst_ports.push(FilteredPort { port, match_kind });
                }
            }
        }

        if !src_ports.is_empty() {
            sources.push(FilteredClientGroup {
                client,
                ports: src_ports,
            });
        }
        if !dst_ports.is_empty() {
            destinations.push(FilteredClientGroup {
                client,
                ports: dst_ports,
            });
        }
    }

    let connections = snapshot
        .connections
        .iter()
        .copied()
        .filter(|c| kept_sources.contains(&c.source) && kept_dests.contains(&c.dest))
        .collect();

    FilteredTopology {
        sources,
        destinations,
        connections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot() -> TopologySnapshot {
        TopologySnapshot {
            clients: vec![
                ClientInfo {
                    id: 0,
                    name: "System".to_string(),
                    is_system: true,
                    is_midi_through: false,
                    ports: vec![
                        PortInfo {
                            addr: PortAddr::new(0, 0),
                            name: "Timer".to_string(),
                            caps: PortCaps {
                                read: true,
                                subs_read: true,
                                write: true,
                                subs_write: true,
                                ..Default::default()
                            },
                        },
                        PortInfo {
                            addr: PortAddr::new(0, 1),
                            name: "Announce".to_string(),
                            caps: PortCaps {
                                read: true,
                                subs_read: true,
                                ..Default::default()
                            },
                        },
                    ],
                },
                ClientInfo {
                    id: 14,
                    name: "Midi Through".to_string(),
                    is_system: false,
                    is_midi_through: true,
                    ports: vec![PortInfo {
                        addr: PortAddr::new(14, 0),
                        name: "Midi Through Port-0".to_string(),
                        caps: PortCaps {
                            read: true,
                            subs_read: true,
                            write: true,
                            subs_write: true,
                            duplex: true,
                            ..Default::default()
                        },
                    }],
                },
                ClientInfo {
                    id: 20,
                    name: "KeyStep 37".to_string(),
                    is_system: false,
                    is_midi_through: false,
                    ports: vec![PortInfo {
                        addr: PortAddr::new(20, 0),
                        name: "KeyStep 37 MIDI 1".to_string(),
                        caps: PortCaps {
                            read: true,
                            subs_read: true,
                            ..Default::default()
                        },
                    }],
                },
                ClientInfo {
                    id: 28,
                    name: "reface DX".to_string(),
                    is_system: false,
                    is_midi_through: false,
                    ports: vec![
                        PortInfo {
                            addr: PortAddr::new(28, 0),
                            name: "reface DX MIDI 1".to_string(),
                            caps: PortCaps {
                                write: true,
                                subs_write: true,
                                ..Default::default()
                            },
                        },
                        PortInfo {
                            addr: PortAddr::new(28, 1),
                            name: "Private Monitor".to_string(),
                            caps: PortCaps {
                                write: true,
                                subs_write: true,
                                no_export: true,
                                ..Default::default()
                            },
                        },
                    ],
                },
            ],
            connections: vec![
                Connection::new(PortAddr::new(0, 1), PortAddr::new(28, 0)),
                Connection::new(PortAddr::new(20, 0), PortAddr::new(28, 0)),
            ],
        }
    }

    #[test]
    fn port_capability_classification() {
        let src = PortCaps {
            read: true,
            subs_read: true,
            ..Default::default()
        };
        assert!(src.is_source());
        assert!(!src.is_destination());

        let dst = PortCaps {
            write: true,
            subs_write: true,
            ..Default::default()
        };
        assert!(!dst.is_source());
        assert!(dst.is_destination());

        let duplex = PortCaps {
            read: true,
            subs_read: true,
            write: true,
            subs_write: true,
            duplex: true,
            ..Default::default()
        };
        assert!(duplex.is_source());
        assert!(duplex.is_destination());

        // Missing SUBS_READ / SUBS_WRITE must not be routable.
        let unsubscribable = PortCaps {
            read: true,
            write: true,
            ..Default::default()
        };
        assert!(!unsubscribable.is_source());
        assert!(!unsubscribable.is_destination());

        // NO_EXPORT ports must be excluded from both columns.
        let internal = PortCaps {
            read: true,
            subs_read: true,
            write: true,
            subs_write: true,
            no_export: true,
            ..Default::default()
        };
        assert!(!internal.is_source());
        assert!(!internal.is_destination());
    }

    #[test]
    fn system_filtering_hides_system_but_keeps_midi_through() {
        let snap = sample_snapshot();

        let hidden = filter_topology(&snap, false, "");
        assert!(!hidden.sources.iter().any(|g| g.client.id == 0));
        assert!(hidden.sources.iter().any(|g| g.client.id == 14));
        assert!(hidden.destinations.iter().any(|g| g.client.id == 14));
        assert_eq!(hidden.connections.len(), 1);
        assert_eq!(
            hidden.connections[0],
            Connection::new(PortAddr::new(20, 0), PortAddr::new(28, 0))
        );

        let shown = filter_topology(&snap, true, "");
        assert!(shown.sources.iter().any(|g| g.client.id == 0));
        assert_eq!(shown.connections.len(), 2);
    }

    #[test]
    fn live_filter_keeps_connected_counterparts() {
        let snap = sample_snapshot();
        let filtered = filter_topology(&snap, false, "keystep");

        assert_eq!(filtered.sources.len(), 1);
        assert_eq!(filtered.sources[0].client.id, 20);
        assert_eq!(filtered.sources[0].ports[0].match_kind, FilterMatch::Direct);

        // reface DX does not match "keystep", so it is retained as a dimmed counterpart.
        assert_eq!(filtered.destinations.len(), 1);
        assert_eq!(filtered.destinations[0].client.id, 28);
        assert_eq!(filtered.destinations[0].ports.len(), 1);
        assert_eq!(
            filtered.destinations[0].ports[0].match_kind,
            FilterMatch::Counterpart
        );
        assert_eq!(filtered.connections.len(), 1);
    }

    #[test]
    fn visible_counts_ignore_hidden_system_connections() {
        let snap = sample_snapshot();
        assert_eq!(snap.visible_counts(false), (2, 2, 1));
        assert_eq!(snap.visible_counts(true), (4, 3, 2));
    }

    #[test]
    fn labels_and_visible_connection_queries() {
        let snap = sample_snapshot();
        let sys_conn = Connection::new(PortAddr::new(0, 1), PortAddr::new(28, 0));
        let user_conn = Connection::new(PortAddr::new(20, 0), PortAddr::new(28, 0));

        assert_eq!(
            snap.port_label(PortAddr::new(20, 0)),
            "KeyStep 37:KeyStep 37 MIDI 1"
        );
        assert_eq!(snap.port_label(PortAddr::new(99, 0)), "99:0");
        assert_eq!(
            snap.connection_label(user_conn),
            "KeyStep 37:KeyStep 37 MIDI 1 -> reface DX:reface DX MIDI 1"
        );

        assert!(!snap.is_connection_visible(sys_conn, false));
        assert!(snap.is_connection_visible(sys_conn, true));
        assert_eq!(snap.visible_connections(false), vec![user_conn]);
        assert_eq!(snap.visible_connections(true), vec![sys_conn, user_conn]);

        assert_eq!(
            snap.visible_connections_for_source(PortAddr::new(0, 1), false),
            Vec::<Connection>::new()
        );
        assert_eq!(
            snap.visible_connections_for_dest(PortAddr::new(28, 0), false),
            vec![user_conn]
        );
        assert_eq!(
            snap.visible_connections_for_dest(PortAddr::new(28, 0), true),
            vec![sys_conn, user_conn]
        );
    }
}
