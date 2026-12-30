# aseqpatch

A minimal, standalone Rust desktop ALSA MIDI patchbay replacing `aconnectgui` on Ubuntu Linux (Wayland and X11).

Focused strictly on MIDI sequencer routing (`READ | SUBS_READ` sources to `WRITE | SUBS_WRITE` destinations) with an Adwaita-inspired two-column bipartite UI, anti-aliased Bezier patch cables, event-driven ALSA topology updates, undo/redo, and name-based presets.

![aseqpatch MIDI patchbay screenshot](docs/screenshot.png)

## Features

- **Native ALSA Sequencer backend (`/dev/snd/seq`):** Event-driven background thread subscribed to `System:Announce` (`0:1`) using `poll`—zero busy polling, and your `aconnect -l` port list stays clean (no user MIDI port pollution).
- **Two-column bipartite patchbay:**
  - **Left:** Outputs / Sources (`READ | SUBS_READ`, excluding `NO_EXPORT`).
  - **Center:** Anti-aliased cubic Bezier wiring gutter with deterministic per-client colors and clean viewport edge clamping when lists scroll.
  - **Right:** Inputs / Destinations (`WRITE | SUBS_WRITE`, excluding `NO_EXPORT`).
  - Duplex ports appear on both sides.
- **Trackpad & mouse friendly:** Supports both **drag-to-connect** (bidirectional) and **click-to-connect** multi-toggling, plus wire hover highlighting/tooltips, single-click wire disconnect, and port context menus (`Disconnect all`, `Copy port address`).
- **Live filtering:** Instant case-insensitive client/port filtering while keeping connected counterparts visible (dimmed) so active routes stay legible.
- **Name-based presets:** Saved to `$XDG_CONFIG_HOME/aseqpatch/presets.toml` by client & port names (surviving USB ALSA client ID changes across replugs), with additive or replace apply modes and offline device reporting.
- **Undo / Redo:** Full undo/redo history including single-action `Disconnect All` and preset applications.
- **Demo mode (`--demo`):** In-memory simulated hardware/software MIDI rig for testing without physical devices.
- **Adwaita Light & Dark themes:** Follows your desktop theme preference by default with a manual toolbar toggle.

## Installation

### Ubuntu / Debian (`.deb` release)

Download the `.deb` package from the GitHub Releases page and install it with `apt`:

```bash
sudo apt install ./aseqpatch_*_amd64.deb
```

### Build from Source

Install the ALSA development headers and `pkg-config` along with a Rust toolchain (`rustup`):

```bash
sudo apt update
sudo apt install -y libasound2-dev pkg-config
```

If you don't already have Rust installed:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

## Build & Usage

```bash
# Run against the live ALSA sequencer
cargo run --release

# Run with simulated MIDI devices (no hardware or /dev/snd/seq required)
cargo run -- --demo

# Build release binary
cargo build --release

# Build a .deb package locally (outputs to target/debian/)
cargo build --release --locked
./packaging/build-deb.sh
```

CLI options:

- `--demo` — Use simulated in-memory MIDI devices instead of `/dev/snd/seq`.
- `-h`, `--help` — Show usage information.
- `-V`, `--version` — Show version information.

## Presets

Presets are stored in `$XDG_CONFIG_HOME/aseqpatch/presets.toml` (typically `~/.config/aseqpatch/presets.toml`).

Each rule records `(source_client, source_port) -> (dest_client, dest_port)` rather than numeric ALSA client IDs. When applied, `aseqpatch` resolves exact names first and falls back to normalized ALSA name matching (stripping `[hw:...]` or `(N)` instance suffixes). By default, applying a preset adds missing routes without disturbing unrelated links; enable **Replace** in the toolbar to remove active routes not in the preset.

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+F` | Focus the live port filter |
| `Esc` | Cancel save dialog / active drag / port selection / clear filter |
| `Ctrl+Z` | Undo last connection change |
| `Ctrl+Shift+Z` / `Ctrl+Y` | Redo |

## GNOME Launcher Integration

Install the binary and desktop entry template from [packaging/aseqpatch.desktop](packaging/aseqpatch.desktop):

```bash
cargo build --release
install -Dm755 target/release/aseqpatch ~/.local/bin/aseqpatch
install -Dm644 packaging/aseqpatch.desktop ~/.local/share/applications/aseqpatch.desktop
```

If `~/.local/bin` is not in your graphical session `PATH`, edit `Exec=aseqpatch` in `~/.local/share/applications/aseqpatch.desktop` to the full binary path.
