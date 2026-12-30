use std::process::ExitCode;

use aseqpatch::backend::{AlsaSeqBackend, MidiBackend, MockBackend};
use aseqpatch::ui::PatchbayApp;

const APP_ID: &str = "aseqpatch";

fn print_help() {
    println!(
        "{name} {version} - Minimal ALSA MIDI sequencer patchbay\n\n\
         USAGE:\n    {name} [OPTIONS]\n\n\
         OPTIONS:\n    \
             --demo       Run with simulated MIDI devices (no ALSA hardware required)\n    \
             -h, --help   Print help information\n    \
             -V, --version Print version information",
        name = env!("CARGO_PKG_NAME"),
        version = env!("CARGO_PKG_VERSION"),
    );
}

enum CliCommand {
    Run { demo: bool },
    ExitOk,
}

fn parse_args() -> Result<CliCommand, String> {
    let mut demo = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--demo" => demo = true,
            "-h" | "--help" => {
                print_help();
                return Ok(CliCommand::ExitOk);
            }
            "-V" | "--version" => {
                println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
                return Ok(CliCommand::ExitOk);
            }
            other => {
                return Err(format!(
                    "Unknown argument: {other}\nRun `{} --help` for usage.",
                    env!("CARGO_PKG_NAME")
                ));
            }
        }
    }
    Ok(CliCommand::Run { demo })
}

fn main() -> ExitCode {
    let demo_mode = match parse_args() {
        Ok(CliCommand::ExitOk) => return ExitCode::SUCCESS,
        Ok(CliCommand::Run { demo }) => demo,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::FAILURE;
        }
    };

    let backend: Box<dyn MidiBackend> = if demo_mode {
        Box::new(MockBackend::new())
    } else {
        match AlsaSeqBackend::new() {
            Ok(alsa) => Box::new(alsa),
            Err(err) => {
                eprintln!("Failed to open ALSA sequencer: {err}");
                eprintln!("Hint: pass `--demo` to run without ALSA sequencer access.");
                return ExitCode::FAILURE;
            }
        }
    };

    let title = if demo_mode {
        "aseqpatch (Demo)"
    } else {
        "aseqpatch"
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id(APP_ID)
            .with_inner_size([820.0, 540.0])
            .with_min_inner_size([780.0, 400.0])
            .with_resizable(true),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    let mut backend_opt = Some(backend);
    if let Err(err) = eframe::run_native(
        APP_ID,
        native_options,
        Box::new(move |cc| {
            let backend = backend_opt
                .take()
                .expect("eframe app creator must only be called once");
            Ok(Box::new(PatchbayApp::new(cc, backend, demo_mode)))
        }),
    ) {
        eprintln!("Failed to start GUI: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
