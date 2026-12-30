use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::model::{Connection, PortAddr, TopologySnapshot};

/// A name-based MIDI routing rule independent of ephemeral ALSA client IDs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PresetRule {
    pub source_client: String,
    pub source_port: String,
    pub dest_client: String,
    pub dest_port: String,
}

/// Named collection of MIDI routing rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub rules: Vec<PresetRule>,
}

impl Preset {
    /// Captures all currently visible connections into a name-based [`Preset`].
    #[must_use]
    pub fn from_snapshot(
        name: impl Into<String>,
        snapshot: &TopologySnapshot,
        show_system: bool,
    ) -> Self {
        let mut rules = Vec::new();
        for conn in snapshot.visible_connections(show_system) {
            let Some((src_client, src_port)) = snapshot.port(conn.source) else {
                continue;
            };
            let Some((dst_client, dst_port)) = snapshot.port(conn.dest) else {
                continue;
            };
            rules.push(PresetRule {
                source_client: src_client.name.trim().to_string(),
                source_port: src_port.name.trim().to_string(),
                dest_client: dst_client.name.trim().to_string(),
                dest_port: dst_port.name.trim().to_string(),
            });
        }
        rules.sort();
        rules.dedup();
        Self {
            name: name.into().trim().to_string(),
            rules,
        }
    }
}

/// Persistent collection of user presets serialized to `$XDG_CONFIG_HOME/aseqpatch/presets.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetStore {
    #[serde(default)]
    pub presets: Vec<Preset>,
}

impl PresetStore {
    /// Returns the XDG config path `$XDG_CONFIG_HOME/aseqpatch/presets.toml`.
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        ProjectDirs::from("", "", "aseqpatch").map(|dirs| dirs.config_dir().join("presets.toml"))
    }

    /// Loads presets from `path`, returning an empty store if the file does not exist yet.
    pub fn load(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(raw) => {
                let mut store: Self = toml::from_str(&raw)
                    .map_err(|err| format!("Failed to parse {}: {err}", path.display()))?;
                store.presets.sort_by(|a, b| a.name.cmp(&b.name));
                Ok(store)
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(format!("Failed to read {}: {err}", path.display())),
        }
    }

    /// Serializes and atomically writes presets to `path`, creating parent directories as needed.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create {}: {err}", parent.display()))?;
        }
        let body = toml::to_string_pretty(self)
            .map_err(|err| format!("Failed to serialize presets: {err}"))?;
        let tmp_path = path.with_extension("toml.tmp");
        fs::write(&tmp_path, body)
            .map_err(|err| format!("Failed to write {}: {err}", tmp_path.display()))?;
        fs::rename(&tmp_path, path)
            .map_err(|err| format!("Failed to commit {}: {err}", path.display()))?;
        Ok(())
    }

    pub fn upsert(&mut self, preset: Preset) {
        if let Some(existing) = self.presets.iter_mut().find(|p| p.name == preset.name) {
            *existing = preset;
        } else {
            self.presets.push(preset);
            self.presets.sort_by(|a, b| a.name.cmp(&b.name));
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.presets.len();
        self.presets.retain(|p| p.name != name);
        self.presets.len() != before
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
    }
}

/// Normalizes ALSA client or port names for resilient matching across USB replugs and card index shifts.
///
/// Strips bracketed ALSA card indices like `[hw:2,0,0]`, trailing instance suffixes like `(1)` or
/// `#2` or `:2`, lowercases, and collapses internal whitespace.
#[must_use]
pub fn normalize_alsa_name(name: &str) -> String {
    let mut s = name.trim().to_string();

    // Strip bracketed ALSA tags such as `[hw:1,0,0]` or `[24:0]`.
    while let Some(start) = s.find('[') {
        if let Some(rel_end) = s[start..].find(']') {
            s.replace_range(start..=start + rel_end, " ");
        } else {
            break;
        }
    }

    loop {
        let trimmed = s.trim_end();
        let mut new_len: Option<usize> = None;

        // Strip trailing ` (N)` numeric disambiguators.
        if trimmed.ends_with(')')
            && let Some(open) = trimmed.rfind('(')
        {
            let inner = trimmed[open + 1..trimmed.len() - 1].trim();
            if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
                new_len = Some(trimmed[..open].trim_end().len());
            }
        }

        if new_len.is_none() {
            // Strip trailing `#N` or `:N` index suffixes.
            for sep in ['#', ':'] {
                if let Some(idx) = trimmed.rfind(sep) {
                    let suffix = trimmed[idx + 1..].trim();
                    if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
                        new_len = Some(trimmed[..idx].trim_end().len());
                        break;
                    }
                }
            }
        }

        if let Some(len) = new_len {
            s.truncate(len);
        } else {
            let final_len = trimmed.len();
            s.truncate(final_len);
            break;
        }
    }

    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Resolution plan produced by matching a [`Preset`] against a [`TopologySnapshot`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresetResolution {
    pub to_connect: Vec<Connection>,
    pub already_connected: usize,
    pub matched_rules: usize,
    pub to_disconnect: Vec<Connection>,
    pub offline_rules: Vec<PresetRule>,
    pub total_rules: usize,
}

impl PresetResolution {
    /// Formats a concise bottom-bar status summary such as
    /// `Applied "Synth Rig": 4/5 connected, 1 offline`.
    #[must_use]
    pub fn summary(&self, preset_name: &str) -> String {
        let connected = self.matched_rules;
        let offline = self.offline_rules.len();
        if offline > 0 {
            format!(
                "Applied \"{preset_name}\": {connected}/{} connected, {offline} offline",
                self.total_rules
            )
        } else if !self.to_disconnect.is_empty() {
            format!(
                "Applied \"{preset_name}\": {connected}/{} connected, {} removed",
                self.total_rules,
                self.to_disconnect.len()
            )
        } else {
            format!(
                "Applied \"{preset_name}\": {connected}/{} connected",
                self.total_rules
            )
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum EndpointSide {
    Source,
    Dest,
}

struct PortCandidate<'a> {
    addr: PortAddr,
    client_exact: &'a str,
    port_exact: &'a str,
    client_norm: String,
    port_norm: String,
}

fn collect_candidates(
    snapshot: &TopologySnapshot,
    show_system: bool,
    side: EndpointSide,
) -> Vec<PortCandidate<'_>> {
    let mut candidates = Vec::new();
    for client in &snapshot.clients {
        if client.is_system && !show_system {
            continue;
        }
        let client_exact = client.name.trim();
        let client_norm = normalize_alsa_name(client_exact);
        for port in &client.ports {
            let eligible = match side {
                EndpointSide::Source => port.is_source(),
                EndpointSide::Dest => port.is_destination(),
            };
            if !eligible {
                continue;
            }
            let port_exact = port.name.trim();
            candidates.push(PortCandidate {
                addr: port.addr,
                client_exact,
                port_exact,
                client_norm: client_norm.clone(),
                port_norm: normalize_alsa_name(port_exact),
            });
        }
    }
    candidates.sort_by_key(|c| c.addr);
    candidates
}

fn name_similarity_score(target_norm: &str, cand_norm: &str) -> Option<usize> {
    if target_norm.is_empty() || cand_norm.is_empty() {
        return None;
    }
    if target_norm == cand_norm {
        return Some(10_000 + cand_norm.len());
    }
    if cand_norm.starts_with(target_norm) || target_norm.starts_with(cand_norm) {
        return Some(5_000 + target_norm.len().min(cand_norm.len()));
    }
    if cand_norm.contains(target_norm) || target_norm.contains(cand_norm) {
        return Some(1_000 + target_norm.len().min(cand_norm.len()));
    }
    None
}

fn resolve_endpoint(
    candidates: &[PortCandidate<'_>],
    target_client: &str,
    target_port: &str,
) -> Option<PortAddr> {
    let t_client_exact = target_client.trim();
    let t_port_exact = target_port.trim();

    // Tier 1: exact (client, port) name match.
    if let Some(cand) = candidates
        .iter()
        .find(|c| c.client_exact == t_client_exact && c.port_exact == t_port_exact)
    {
        return Some(cand.addr);
    }

    // Tier 2: normalized (client, port) match (handles appended ALSA card/instance indices).
    let t_client_norm = normalize_alsa_name(t_client_exact);
    let t_port_norm = normalize_alsa_name(t_port_exact);
    if let Some(cand) = candidates
        .iter()
        .find(|c| c.client_norm == t_client_norm && c.port_norm == t_port_norm)
    {
        return Some(cand.addr);
    }

    // Tier 3: prefix/substring fallback on normalized names (preferring strongest match).
    let mut best: Option<(usize, PortAddr)> = None;
    for cand in candidates {
        let Some(c_score) = name_similarity_score(&t_client_norm, &cand.client_norm) else {
            continue;
        };
        let Some(p_score) = name_similarity_score(&t_port_norm, &cand.port_norm) else {
            continue;
        };
        let total = c_score + p_score;
        match best {
            Some((best_score, best_addr))
                if best_score > total || (best_score == total && best_addr <= cand.addr) => {}
            _ => best = Some((total, cand.addr)),
        }
    }
    best.map(|(_, addr)| addr)
}

/// Resolves a [`Preset`] against live ports in `snapshot`.
///
/// When `replace` is `false`, existing unrelated connections are left intact.
/// When `replace` is `true`, visible existing connections outside the preset are marked for removal.
#[must_use]
pub fn resolve_preset(
    preset: &Preset,
    snapshot: &TopologySnapshot,
    show_system: bool,
    replace: bool,
) -> PresetResolution {
    let source_candidates = collect_candidates(snapshot, show_system, EndpointSide::Source);
    let dest_candidates = collect_candidates(snapshot, show_system, EndpointSide::Dest);

    let mut desired = BTreeSet::new();
    let mut to_connect = Vec::new();
    let mut already_connected = 0usize;
    let mut matched_rules = 0usize;
    let mut offline_rules = Vec::new();

    for rule in &preset.rules {
        let src = resolve_endpoint(&source_candidates, &rule.source_client, &rule.source_port);
        let dst = resolve_endpoint(&dest_candidates, &rule.dest_client, &rule.dest_port);

        match (src, dst) {
            (Some(source), Some(dest)) => {
                matched_rules += 1;
                let conn = Connection::new(source, dest);
                if desired.insert(conn) {
                    if snapshot.is_connected(source, dest) {
                        already_connected += 1;
                    } else {
                        to_connect.push(conn);
                    }
                }
            }
            _ => offline_rules.push(rule.clone()),
        }
    }

    let to_disconnect = if replace {
        snapshot
            .visible_connections(show_system)
            .into_iter()
            .filter(|conn| !desired.contains(conn))
            .collect()
    } else {
        Vec::new()
    };

    PresetResolution {
        to_connect,
        already_connected,
        matched_rules,
        to_disconnect,
        offline_rules,
        total_rules: preset.rules.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClientInfo, PortCaps, PortInfo};

    fn make_client(id: i32, name: &str, ports: Vec<(i32, &str, bool, bool)>) -> ClientInfo {
        ClientInfo {
            id,
            name: name.to_string(),
            is_system: id == 0,
            is_midi_through: name == "Midi Through",
            ports: ports
                .into_iter()
                .map(|(port, pname, src, dst)| PortInfo {
                    addr: PortAddr::new(id, port),
                    name: pname.to_string(),
                    caps: PortCaps {
                        read: src,
                        subs_read: src,
                        write: dst,
                        subs_write: dst,
                        duplex: src && dst,
                        no_export: false,
                    },
                })
                .collect(),
        }
    }

    #[test]
    fn toml_round_trip_and_file_persistence() {
        let store = PresetStore {
            presets: vec![Preset {
                name: "Synth Rig".to_string(),
                rules: vec![
                    PresetRule {
                        source_client: "Arturia KeyStep 37".to_string(),
                        source_port: "Arturia KeyStep 37 MIDI 1".to_string(),
                        dest_client: "Yamaha reface DX".to_string(),
                        dest_port: "Yamaha reface DX MIDI 1".to_string(),
                    },
                    PresetRule {
                        source_client: "Bitwig Studio".to_string(),
                        source_port: "Bitwig Clock Out".to_string(),
                        dest_client: "Sequential Prophet-6".to_string(),
                        dest_port: "Sequential Prophet-6 MIDI 1".to_string(),
                    },
                ],
            }],
        };

        let toml_text = toml::to_string_pretty(&store).expect("serialize");
        let parsed: PresetStore = toml::from_str(&toml_text).expect("deserialize");
        assert_eq!(parsed, store);

        let dir = std::env::temp_dir().join(format!(
            "aseqpatch_preset_test_{}_{}",
            std::process::id(),
            store.presets[0].rules.len()
        ));
        let file = dir.join("presets.toml");
        let _ = fs::remove_dir_all(&dir);

        // Missing file loads cleanly as empty store.
        let empty = PresetStore::load(&file).expect("load missing");
        assert!(empty.presets.is_empty());

        store.save(&file).expect("save presets");
        let reloaded = PresetStore::load(&file).expect("reload presets");
        assert_eq!(reloaded, store);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_alsa_names_strips_card_and_instance_suffixes() {
        assert_eq!(normalize_alsa_name("USB MIDI [hw:2,0,0] (1)"), "usb midi");
        assert_eq!(normalize_alsa_name("MOTU micro lite #2"), "motu micro lite");
        assert_eq!(
            normalize_alsa_name("reface DX MIDI 1  "),
            "reface dx midi 1"
        );
    }

    #[test]
    fn resolve_preset_across_changed_client_ids_and_card_indices() {
        let preset = Preset {
            name: "Synth Rig".to_string(),
            rules: vec![
                PresetRule {
                    source_client: "KeyStep 37".to_string(),
                    source_port: "KeyStep 37 MIDI 1".to_string(),
                    dest_client: "reface DX".to_string(),
                    dest_port: "reface DX MIDI 1".to_string(),
                },
                PresetRule {
                    source_client: "MOTU micro lite".to_string(),
                    source_port: "MOTU micro lite Port 1".to_string(),
                    dest_client: "Prophet-6".to_string(),
                    dest_port: "Prophet-6 MIDI 1".to_string(),
                },
                PresetRule {
                    source_client: "Offline Synth".to_string(),
                    source_port: "MIDI 1".to_string(),
                    dest_client: "reface DX".to_string(),
                    dest_port: "reface DX MIDI 1".to_string(),
                },
            ],
        };

        // Replugged devices now have different client IDs and ALSA card suffixes.
        let snapshot = TopologySnapshot {
            clients: vec![
                make_client(
                    44,
                    "KeyStep 37",
                    vec![(0, "KeyStep 37 MIDI 1", true, false)],
                ),
                make_client(48, "reface DX", vec![(0, "reface DX MIDI 1", false, true)]),
                make_client(
                    52,
                    "MOTU micro lite [hw:3,0,0]",
                    vec![(0, "MOTU micro lite Port 1 (2)", true, false)],
                ),
                make_client(56, "Prophet-6", vec![(0, "Prophet-6 MIDI 1", false, true)]),
                make_client(
                    60,
                    "Midi Through",
                    vec![(0, "Midi Through Port-0", true, true)],
                ),
            ],
            connections: vec![
                // Existing connection outside the preset:
                Connection::new(PortAddr::new(60, 0), PortAddr::new(48, 0)),
            ],
        };

        let additive = resolve_preset(&preset, &snapshot, false, false);
        assert_eq!(
            additive.to_connect,
            vec![
                Connection::new(PortAddr::new(44, 0), PortAddr::new(48, 0)),
                Connection::new(PortAddr::new(52, 0), PortAddr::new(56, 0)),
            ]
        );
        assert!(additive.to_disconnect.is_empty());
        assert_eq!(additive.offline_rules.len(), 1);
        assert_eq!(
            additive.summary("Synth Rig"),
            "Applied \"Synth Rig\": 2/3 connected, 1 offline"
        );

        let replaced = resolve_preset(&preset, &snapshot, false, true);
        assert_eq!(
            replaced.to_disconnect,
            vec![Connection::new(PortAddr::new(60, 0), PortAddr::new(48, 0))]
        );
    }

    #[test]
    fn duplicate_resolving_rules_keep_accurate_summary_counts() {
        let preset = Preset {
            name: "Duplicate Routes".to_string(),
            rules: vec![
                PresetRule {
                    source_client: "KeyStep 37".to_string(),
                    source_port: "KeyStep 37 MIDI 1".to_string(),
                    dest_client: "reface DX".to_string(),
                    dest_port: "reface DX MIDI 1".to_string(),
                },
                PresetRule {
                    source_client: "KeyStep 37 (1)".to_string(),
                    source_port: "KeyStep 37 MIDI 1".to_string(),
                    dest_client: "reface DX".to_string(),
                    dest_port: "reface DX MIDI 1".to_string(),
                },
            ],
        };
        let snapshot = TopologySnapshot {
            clients: vec![
                make_client(
                    20,
                    "KeyStep 37",
                    vec![(0, "KeyStep 37 MIDI 1", true, false)],
                ),
                make_client(28, "reface DX", vec![(0, "reface DX MIDI 1", false, true)]),
            ],
            connections: Vec::new(),
        };

        let res = resolve_preset(&preset, &snapshot, false, false);
        assert_eq!(res.to_connect.len(), 1);
        assert_eq!(res.matched_rules, 2);
        assert_eq!(res.total_rules, 2);
        assert_eq!(
            res.summary("Duplicate Routes"),
            "Applied \"Duplicate Routes\": 2/2 connected"
        );
    }
}
