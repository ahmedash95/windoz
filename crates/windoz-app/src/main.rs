//! windoz.app entry point. See PLAN.md §1 for the thread layout.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::Application;
use windoz_app::core_thread::AppCommand;
use windoz_app::server::{self, ServerConfig};
use windoz_app::shell::{self, ShellInit};
use windoz_app::{logging, paths, VERSION};

fn main() {
    if std::env::args()
        .nth(1)
        .is_some_and(|a| a == "--version" || a == "-v")
    {
        println!("windoz.app {VERSION}");
        return;
    }

    let home = paths::home();
    logging::init(&paths::main_log(&home));
    tracing::info!(
        version = VERSION,
        pid = std::process::id(),
        "windoz starting"
    );

    let socket = windoz_ipc::socket_path();
    if server::is_live(&socket) {
        tracing::info!(
            "another windoz instance is already running ({}); exiting",
            socket.display()
        );
        eprintln!("windoz is already running.");
        return;
    }

    let (requests_tx, requests_rx) = crossbeam_channel::unbounded();
    let (commands_tx, commands_rx) = crossbeam_channel::unbounded();
    let core_ready = Arc::new(AtomicBool::new(false));

    let listener = match server::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("can't listen on {}: {e}", socket.display());
            std::process::exit(1);
        }
    };
    let server_cfg = ServerConfig {
        requests: requests_tx,
        core_ready: core_ready.clone(),
        version: VERSION.into(),
    };
    if let Err(e) = server::spawn(listener, socket.clone(), server_cfg) {
        tracing::error!("can't start the socket server: {e}");
        std::process::exit(1);
    }

    spawn_signal_handler(commands_tx.clone(), core_ready.clone());

    let (ui_tx, ui_rx) = futures::channel::mpsc::unbounded();
    let init = ShellInit {
        home,
        version: VERSION.into(),
        requests: requests_rx,
        commands: commands_rx,
        commands_tx,
        core_ready,
        ui_tx,
        ui_rx,
    };
    Application::new().run(move |cx| shell::run(cx, init));
}

/// SIGINT/SIGTERM: quit through the core so hidden windows come back. A second signal, or a
/// signal before the core runs, exits immediately.
fn spawn_signal_handler(
    commands: crossbeam_channel::Sender<AppCommand>,
    core_ready: Arc<AtomicBool>,
) {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let mut signals = match signal_hook::iterator::Signals::new([SIGINT, SIGTERM]) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("can't install signal handlers: {e}");
            return;
        }
    };
    let spawned = std::thread::Builder::new()
        .name("windoz-signals".into())
        .spawn(move || {
            let mut received = 0;
            for sig in signals.forever() {
                received += 1;
                tracing::info!(signal = sig, "signal received");
                if received > 1
                    || !core_ready.load(Ordering::SeqCst)
                    || commands.send(AppCommand::Quit).is_err()
                {
                    let _ = std::fs::remove_file(windoz_ipc::socket_path());
                    std::process::exit(if received > 1 { 1 } else { 0 });
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("can't spawn the signal thread: {e}");
    }
}
