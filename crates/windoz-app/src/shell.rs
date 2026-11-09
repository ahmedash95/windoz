//! Main-thread wiring: GPUI app, status item, Accessibility gate, UI message pump, quit.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures::StreamExt;
use gpui::{App, Global};
use windoz_macos::status_item::{MenuAction, StatusItem};
use windoz_macos::Platform;

use crate::core_thread::{self, AppCommand, CoreSetup, UiMsg};
use crate::paths;
use crate::server::ServerRequest;
use crate::ui::{self, AccessibilityHooks, ConfigErrorItem, HudContent};

/// If the core doesn't confirm shutdown within this time, quit anyway.
const QUIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Everything the main thread needs to start the core once Accessibility is granted.
pub struct ShellInit {
    pub home: PathBuf,
    pub version: String,
    pub requests: Receiver<ServerRequest>,
    pub commands: Receiver<AppCommand>,
    pub commands_tx: Sender<AppCommand>,
    pub core_ready: Arc<AtomicBool>,
    pub ui_tx: UnboundedSender<UiMsg>,
    pub ui_rx: UnboundedReceiver<UiMsg>,
}

struct Shell {
    home: PathBuf,
    version: String,
    commands_tx: Sender<AppCommand>,
    core_ready: Arc<AtomicBool>,
    ui_tx: UnboundedSender<UiMsg>,
    /// Taken when the core starts.
    pending: Option<(Receiver<ServerRequest>, Receiver<AppCommand>)>,
    platform: Option<Platform>,
    status_item: Option<StatusItem>,
    quitting: bool,
}

impl Global for Shell {}

/// Body of `Application::run`.
pub fn run(cx: &mut App, init: ShellInit) {
    let ShellInit {
        home,
        version,
        requests,
        commands,
        commands_tx,
        core_ready,
        ui_tx,
        mut ui_rx,
    } = init;
    windoz_macos::set_accessory_activation_policy();

    cx.set_global(Shell {
        home,
        version,
        commands_tx,
        core_ready,
        ui_tx,
        pending: Some((requests, commands)),
        platform: None,
        status_item: None,
        quitting: false,
    });

    cx.spawn(async move |cx| {
        while let Some(msg) = ui_rx.next().await {
            if cx.update(|cx| handle_ui(cx, msg)).is_err() {
                break;
            }
        }
    })
    .detach();

    if windoz_macos::is_trusted(true) {
        start_wm(cx);
    } else {
        tracing::info!("Accessibility not granted yet; showing the setup window");
        ui::show_accessibility_setup(
            cx,
            AccessibilityHooks {
                is_trusted: Rc::new(|| windoz_macos::is_trusted(false)),
                open_settings: Rc::new(windoz_macos::open_accessibility_settings),
                on_granted: Rc::new(|cx| {
                    tracing::info!("Accessibility granted");
                    start_wm(cx);
                }),
                on_quit: Rc::new(final_quit),
            },
        );
    }
}

fn start_wm(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let Some((requests, commands)) = shell.pending.take() else {
        return; // already started
    };
    let (events_tx, events_rx) = crossbeam_channel::unbounded();
    let platform = Platform::start(events_tx);
    shell.platform = Some(platform.clone());

    let menu_tx = shell.ui_tx.clone();
    shell.status_item = Some(StatusItem::new(Box::new(move |action| {
        let _ = menu_tx.unbounded_send(UiMsg::Menu(action));
    })));

    let setup = CoreSetup {
        home: shell.home.clone(),
        version: shell.version.clone(),
        platform,
        events: events_rx,
        requests,
        commands,
        commands_tx: shell.commands_tx.clone(),
        ui: shell.ui_tx.clone(),
        ready: shell.core_ready.clone(),
    };
    if let Err(e) = core_thread::spawn(setup) {
        tracing::error!("can't spawn the core thread: {e}");
        final_quit(cx);
    }
}

fn send_core(cx: &App, cmd: AppCommand) {
    if cx.global::<Shell>().commands_tx.send(cmd).is_err() {
        tracing::warn!("core thread is gone");
    }
}

fn config_path_label(cx: &App) -> Option<String> {
    let home = &cx.global::<Shell>().home;
    paths::config_candidates(home)
        .into_iter()
        .find(|p| p.exists())
        .map(|p| {
            let s = p.display().to_string();
            match home.to_str() {
                Some(h) if !h.is_empty() && h != "/" => s.replacen(h, "~", 1),
                _ => s,
            }
        })
}

fn handle_ui(cx: &mut App, msg: UiMsg) {
    match msg {
        UiMsg::Status {
            workspaces,
            mode,
            enabled,
        } => {
            if let Some(item) = &cx.global::<Shell>().status_item {
                item.set_workspaces(&workspaces, Some(&mode), enabled);
            }
        }
        UiMsg::ConfigErrors(errors) => {
            let items = errors
                .into_iter()
                .map(|e| ConfigErrorItem {
                    key_path: e.key_path,
                    message: e.message,
                })
                .collect();
            let path = config_path_label(cx);
            ui::show_config_errors(
                cx,
                items,
                path,
                Rc::new(|cx| send_core(cx, AppCommand::ReloadConfig)),
            );
        }
        UiMsg::ConfigOk => ui::close_config_errors(cx),
        UiMsg::VolumeHud { level, muted } => ui::show_hud(cx, HudContent::Volume { level, muted }),
        UiMsg::ModeHud(mode) => ui::show_hud(cx, HudContent::Mode(mode)),
        UiMsg::DebugText(text) => ui::set_debug_text(cx, text),
        UiMsg::AccessibilityBroken(apps) => {
            ui::show_accessibility_broken(cx, apps, Rc::new(request_quit));
        }
        UiMsg::AccessibilityRecovered => ui::close_accessibility_broken(cx),
        UiMsg::Menu(action) => on_menu(cx, action),
        UiMsg::Quit => final_quit(cx),
        UiMsg::CoreDied(msg) => {
            tracing::error!("core thread died: {msg}; quitting");
            final_quit(cx);
        }
    }
}

fn on_menu(cx: &mut App, action: MenuAction) {
    tracing::debug!(?action, "menu");
    match action {
        MenuAction::ToggleEnabled => send_core(cx, AppCommand::ToggleEnabled),
        MenuAction::ReloadConfig => send_core(cx, AppCommand::ReloadConfig),
        MenuAction::OpenConfig => match paths::ensure_config_file(&cx.global::<Shell>().home) {
            Ok(path) => paths::open_path(&path, true),
            Err(e) => tracing::error!("can't create the config file: {e}"),
        },
        MenuAction::OpenLogs => {
            let dir = paths::log_dir(&cx.global::<Shell>().home);
            let _ = std::fs::create_dir_all(&dir);
            paths::open_path(&dir, false);
        }
        MenuAction::ShowDebugWindows => {
            ui::show_debug_windows(cx, Rc::new(|cx| send_core(cx, AppCommand::DebugDump)));
        }
        MenuAction::Quit => request_quit(cx),
        MenuAction::ToggleLaunchAtLogin => send_core(
            cx,
            AppCommand::SetLaunchAtLogin(!windoz_macos::start_at_login_enabled()),
        ),
        MenuAction::FocusWorkspace(name) => send_core(
            cx,
            AppCommand::RunCommand(vec!["workspace".into(), "--".into(), name]),
        ),
    }
}

/// Quit through the core (restores hidden windows), with a timeout fallback.
pub fn request_quit(cx: &mut App) {
    let shell = cx.global::<Shell>();
    if !shell.core_ready.load(Ordering::SeqCst) || shell.commands_tx.send(AppCommand::Quit).is_err()
    {
        final_quit(cx);
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(QUIT_TIMEOUT).await;
        let _ = cx.update(|cx| {
            tracing::warn!("core didn't finish shutting down in time; quitting anyway");
            final_quit(cx);
        });
    })
    .detach();
}

/// Stop the platform, remove the socket, exit.
pub fn final_quit(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    if shell.quitting {
        return;
    }
    shell.quitting = true;
    if let Some(platform) = shell.platform.take() {
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| platform.stop()));
        if stopped.is_err() {
            tracing::error!("Platform::stop panicked");
        }
    }
    shell.status_item = None;
    let _ = std::fs::remove_file(windoz_ipc::socket_path());
    tracing::info!("bye");
    cx.quit();
}
