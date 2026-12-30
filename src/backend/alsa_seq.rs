use std::collections::BTreeSet;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use alsa::Direction;
use alsa::poll::{self, Descriptors};
use alsa::seq::{
    Addr, ClientIter, EventType, PortCap, PortIter, PortSubscribe, PortSubscribeIter, PortType,
    QuerySubsType, Seq,
};

use crate::backend::{MidiBackend, SnapshotCallback};
use crate::model::{ClientInfo, Connection, PortAddr, PortCaps, PortInfo, TopologySnapshot};

/// Safe wrapper around a Linux `eventfd` used to wake the `poll` loop immediately on commands or shutdown.
struct WakeFd(OwnedFd);

impl WakeFd {
    fn new() -> Result<Self, String> {
        // SAFETY: `eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC)` creates a new file descriptor with no
        // borrowed pointers or memory aliasing; negative return indicates errno failure.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(format!(
                "Failed to create eventfd: {}",
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: `fd` is a valid, newly opened file descriptor owned exclusively by `WakeFd`.
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        Ok(Self(owned))
    }

    fn as_raw_fd(&self) -> libc::c_int {
        self.0.as_raw_fd()
    }

    fn signal(&self) {
        let value: u64 = 1;
        // SAFETY: `value` points to 8 valid initialized bytes and `self.0` is a valid eventfd.
        let _ = unsafe {
            libc::write(
                self.0.as_raw_fd(),
                (&raw const value).cast::<libc::c_void>(),
                std::mem::size_of::<u64>(),
            )
        };
    }

    fn drain(&self) {
        let mut buf: u64 = 0;
        loop {
            // SAFETY: `buf` points to 8 writable bytes and `self.0` is a valid non-blocking eventfd.
            let n = unsafe {
                libc::read(
                    self.0.as_raw_fd(),
                    (&raw mut buf).cast::<libc::c_void>(),
                    std::mem::size_of::<u64>(),
                )
            };
            if n <= 0 {
                break;
            }
        }
    }
}

enum WorkerCommand {
    Snapshot(mpsc::SyncSender<Result<TopologySnapshot, String>>),
    Connect {
        source: PortAddr,
        dest: PortAddr,
        reply: mpsc::SyncSender<Result<(), String>>,
    },
    Disconnect {
        source: PortAddr,
        dest: PortAddr,
        reply: mpsc::SyncSender<Result<(), String>>,
    },
    SetCallback {
        callback: SnapshotCallback,
        reply: mpsc::SyncSender<Result<(), String>>,
    },
    Shutdown,
}

/// Native ALSA Sequencer backend backed by a single event-driven monitor client.
pub struct AlsaSeqBackend {
    cmd_tx: mpsc::Sender<WorkerCommand>,
    wake_fd: std::sync::Arc<WakeFd>,
    worker: Option<JoinHandle<()>>,
}

impl AlsaSeqBackend {
    pub fn new() -> Result<Self, String> {
        let wake_fd = std::sync::Arc::new(WakeFd::new()?);
        let worker_wake = std::sync::Arc::clone(&wake_fd);
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let worker = thread::Builder::new()
            .name("alsa-seq-watcher".to_string())
            .spawn(move || run_alsa_worker(cmd_rx, worker_wake, init_tx))
            .map_err(|err| format!("Failed to spawn ALSA sequencer thread: {err}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                cmd_tx,
                wake_fd,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(err) => {
                let _ = worker.join();
                Err(format!("ALSA sequencer worker terminated early: {err}"))
            }
        }
    }

    fn send_command<T>(
        &self,
        make_cmd: impl FnOnce(mpsc::SyncSender<T>) -> WorkerCommand,
    ) -> Result<T, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.cmd_tx
            .send(make_cmd(tx))
            .map_err(|_| "ALSA sequencer worker is no longer running".to_string())?;
        self.wake_fd.signal();
        rx.recv()
            .map_err(|_| "ALSA sequencer worker closed reply channel".to_string())
    }
}

impl Drop for AlsaSeqBackend {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WorkerCommand::Shutdown);
        self.wake_fd.signal();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl MidiBackend for AlsaSeqBackend {
    fn name(&self) -> &'static str {
        "ALSA Sequencer"
    }

    fn snapshot(&self) -> Result<TopologySnapshot, String> {
        self.send_command(WorkerCommand::Snapshot)?
    }

    fn connect(&mut self, source: PortAddr, dest: PortAddr) -> Result<(), String> {
        self.send_command(|reply| WorkerCommand::Connect {
            source,
            dest,
            reply,
        })?
    }

    fn disconnect(&mut self, source: PortAddr, dest: PortAddr) -> Result<(), String> {
        self.send_command(|reply| WorkerCommand::Disconnect {
            source,
            dest,
            reply,
        })?
    }

    fn start_watcher(&mut self, on_snapshot: SnapshotCallback) -> Result<(), String> {
        self.send_command(|reply| WorkerCommand::SetCallback {
            callback: on_snapshot,
            reply,
        })?
    }
}

fn init_seq_client() -> Result<(Seq, i32), String> {
    let seq =
        Seq::open(None, None, true).map_err(|err| format!("Could not open /dev/snd/seq: {err}"))?;
    seq.set_client_name(c"aseqpatch")
        .map_err(|err| format!("Failed to set ALSA client name: {err}"))?;

    let own_client_id = seq
        .client_id()
        .map_err(|err| format!("Failed to query ALSA client id: {err}"))?;

    // Internal monitor port marked WRITE | NO_EXPORT so it never appears as a routable port
    // and never receives user MIDI data—only System:Announce topology events.
    let own_port_id = seq
        .create_simple_port(
            c"monitor",
            PortCap::WRITE | PortCap::NO_EXPORT,
            PortType::APPLICATION,
        )
        .map_err(|err| format!("Failed to create monitor port: {err}"))?;

    let announce_sub =
        PortSubscribe::empty().map_err(|err| format!("Failed to allocate PortSubscribe: {err}"))?;
    announce_sub.set_sender(Addr::system_announce());
    announce_sub.set_dest(Addr {
        client: own_client_id,
        port: own_port_id,
    });
    seq.subscribe_port(&announce_sub)
        .map_err(|err| format!("Failed to subscribe to System:Announce (0:1): {err}"))?;

    Ok((seq, own_client_id))
}

fn run_alsa_worker(
    cmd_rx: mpsc::Receiver<WorkerCommand>,
    wake_fd: std::sync::Arc<WakeFd>,
    init_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let (seq, own_client_id) = match init_seq_client() {
        Ok(res) => {
            let _ = init_tx.send(Ok(()));
            res
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let mut callback: Option<SnapshotCallback> = None;

    while let Ok(mut pollfds) = (&seq, Some(Direction::Capture)).get() {
        let alsa_fd_count = pollfds.len();
        pollfds.push(poll::pollfd {
            fd: wake_fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });

        match poll::poll(&mut pollfds, -1) {
            Ok(_) => {}
            Err(err) if err.errno().abs() == libc::EINTR => continue,
            Err(_) => break,
        }

        let wake_revents = pollfds[alsa_fd_count].revents;
        if (wake_revents & libc::POLLIN) != 0 {
            wake_fd.drain();
            let mut should_exit = false;
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    WorkerCommand::Snapshot(reply) => {
                        let _ = reply.send(Ok(read_snapshot(&seq, own_client_id)));
                    }
                    WorkerCommand::Connect {
                        source,
                        dest,
                        reply,
                    } => {
                        let res = subscribe_ports(&seq, source, dest);
                        let _ = reply.send(res);
                    }
                    WorkerCommand::Disconnect {
                        source,
                        dest,
                        reply,
                    } => {
                        let res = unsubscribe_ports(&seq, source, dest);
                        let _ = reply.send(res);
                    }
                    WorkerCommand::SetCallback {
                        callback: cb,
                        reply,
                    } => {
                        callback = Some(cb);
                        let _ = reply.send(Ok(()));
                    }
                    WorkerCommand::Shutdown => {
                        should_exit = true;
                        break;
                    }
                }
            }
            if should_exit {
                break;
            }
        }

        let alsa_flags = (&seq, Some(Direction::Capture))
            .revents(&pollfds[..alsa_fd_count])
            .unwrap_or_else(|_| poll::Flags::empty());

        if alsa_flags.contains(poll::Flags::IN)
            && drain_topology_events(&seq)
            && let Some(cb) = callback.as_ref()
        {
            cb(read_snapshot(&seq, own_client_id));
        }
    }
}

fn is_topology_event(event_type: EventType) -> bool {
    matches!(
        event_type,
        EventType::ClientStart
            | EventType::ClientExit
            | EventType::ClientChange
            | EventType::PortStart
            | EventType::PortExit
            | EventType::PortChange
            | EventType::PortSubscribed
            | EventType::PortUnsubscribed
    )
}

fn drain_topology_events(seq: &Seq) -> bool {
    let mut changed = false;
    let mut input = seq.input();
    loop {
        match input.event_input() {
            Ok(ev) => {
                if is_topology_event(ev.get_type()) {
                    changed = true;
                }
            }
            Err(err) if err.errno().abs() == libc::EAGAIN => break,
            Err(_) => break,
        }
        match input.event_input_pending(true) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    changed
}

const fn to_alsa_addr(addr: PortAddr) -> Addr {
    Addr {
        client: addr.client,
        port: addr.port,
    }
}

fn subscribe_ports(seq: &Seq, source: PortAddr, dest: PortAddr) -> Result<(), String> {
    let sub = PortSubscribe::empty().map_err(|err| format!("PortSubscribe error: {err}"))?;
    sub.set_sender(to_alsa_addr(source));
    sub.set_dest(to_alsa_addr(dest));
    seq.subscribe_port(&sub)
        .map_err(|err| format!("Failed to connect {source} -> {dest}: {err}"))
}

fn unsubscribe_ports(seq: &Seq, source: PortAddr, dest: PortAddr) -> Result<(), String> {
    seq.unsubscribe_port(to_alsa_addr(source), to_alsa_addr(dest))
        .map_err(|err| format!("Failed to disconnect {source} -> {dest}: {err}"))
}

fn map_port_caps(caps: PortCap) -> PortCaps {
    PortCaps {
        read: caps.contains(PortCap::READ),
        write: caps.contains(PortCap::WRITE),
        subs_read: caps.contains(PortCap::SUBS_READ),
        subs_write: caps.contains(PortCap::SUBS_WRITE),
        no_export: caps.contains(PortCap::NO_EXPORT),
        duplex: caps.contains(PortCap::DUPLEX),
    }
}

fn read_snapshot(seq: &Seq, own_client_id: i32) -> TopologySnapshot {
    let mut clients = Vec::new();
    let mut source_addrs = Vec::new();
    let mut dest_addrs = BTreeSet::new();

    for client in ClientIter::new(seq) {
        let client_id = client.get_client();
        if client_id == own_client_id {
            continue;
        }
        let client_name = client
            .get_name()
            .unwrap_or("Unknown Client")
            .trim()
            .to_string();

        let mut ports = Vec::new();
        for port in PortIter::new(seq, client_id) {
            let caps = map_port_caps(port.get_capability());
            if !caps.is_source() && !caps.is_destination() {
                continue;
            }
            let addr = PortAddr::new(client_id, port.get_port());
            let port_name = port.get_name().unwrap_or("Unnamed Port").trim().to_string();

            if caps.is_source() {
                source_addrs.push(addr);
            }
            if caps.is_destination() {
                dest_addrs.insert(addr);
            }

            ports.push(PortInfo {
                addr,
                name: port_name,
                caps,
            });
        }

        if ports.is_empty() {
            continue;
        }

        ports.sort_by_key(|p| p.addr);
        clients.push(ClientInfo {
            id: client_id,
            is_system: client_id == 0,
            is_midi_through: client_name == "Midi Through",
            name: client_name,
            ports,
        });
    }

    clients.sort_by_key(|c| c.id);

    let mut connections = Vec::new();
    for src in source_addrs {
        for sub in PortSubscribeIter::new(seq, to_alsa_addr(src), QuerySubsType::READ) {
            let d = sub.get_dest();
            let dest = PortAddr::new(d.client, d.port);
            if dest_addrs.contains(&dest) {
                connections.push(Connection::new(src, dest));
            }
        }
    }

    connections.sort();
    connections.dedup();

    TopologySnapshot {
        clients,
        connections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_port_caps_preserves_alsa_flags() {
        let duplex = map_port_caps(
            PortCap::READ
                | PortCap::SUBS_READ
                | PortCap::WRITE
                | PortCap::SUBS_WRITE
                | PortCap::DUPLEX,
        );
        assert!(duplex.is_source());
        assert!(duplex.is_destination());
        assert!(duplex.duplex);

        let no_export = map_port_caps(
            PortCap::READ
                | PortCap::SUBS_READ
                | PortCap::WRITE
                | PortCap::SUBS_WRITE
                | PortCap::NO_EXPORT,
        );
        assert!(!no_export.is_source());
        assert!(!no_export.is_destination());

        let unsubscribable = map_port_caps(PortCap::READ | PortCap::WRITE);
        assert!(!unsubscribable.is_source());
        assert!(!unsubscribable.is_destination());
    }

    #[test]
    fn topology_event_filter_matches_only_graph_events() {
        for ev in [
            EventType::ClientStart,
            EventType::ClientExit,
            EventType::ClientChange,
            EventType::PortStart,
            EventType::PortExit,
            EventType::PortChange,
            EventType::PortSubscribed,
            EventType::PortUnsubscribed,
        ] {
            assert!(
                is_topology_event(ev),
                "{ev:?} should trigger topology refresh"
            );
        }

        for ev in [
            EventType::Noteon,
            EventType::Noteoff,
            EventType::Controller,
            EventType::Clock,
            EventType::Sysex,
        ] {
            assert!(
                !is_topology_event(ev),
                "{ev:?} should not trigger topology refresh"
            );
        }
    }
}
