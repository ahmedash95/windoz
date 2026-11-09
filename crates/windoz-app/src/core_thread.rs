//! The core thread: owns `Wm`, multiplexes platform events, CLI requests, app commands and
//! timers, applies effects and routes `Notice`s.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{after, never, select, Receiver, Sender};
use futures::channel::mpsc::UnboundedSender;
use windoz_command::SubscribeEvent;
use windoz_config::ConfigError;
use windoz_core::{CommandContext, Notice, Output, Wm, WmInit};
use windoz_ipc::Response;
use windoz_macos::status_item::WorkspaceEntry;
use windoz_macos::Platform;
use windoz_types::{Effect, PlatformEvent, PlatformQuery};

use crate::logging::PlacementLog;
use crate::paths;
use crate::server::ServerRequest;

/// Requests from the main thread (menu, windows, config watcher, signals).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCommand {
    ToggleEnabled,
    ReloadConfig,
    /// Build the debug-windows text and send it back as `UiMsg::DebugText`.
    DebugDump,
    /// The watched config file changed on disk (debounced before reloading).
    ConfigFileChanged,
    /// Run a command as if from the CLI (menu-bar workspace list).
    RunCommand(Vec<String>),
    /// Menu "Launch at login": write `start-at-login` into the config file and reload it.
    SetLaunchAtLogin(bool),
    /// Restore windows, flush state, then ask the main thread to quit.
    Quit,
}

/// Messages to the main (GPUI) thread.
#[derive(Debug, Clone)]
pub enum UiMsg {
    Status {
        workspaces: Vec<WorkspaceEntry>,
        mode: String,
        enabled: bool,
    },
    ConfigErrors(Vec<ConfigError>),
    /// A reload succeeded: close the error window.
    ConfigOk,
    VolumeHud {
        level: u8,
        muted: bool,
    },
    ModeHud(String),
    DebugText(String),
    /// macOS Accessibility is broken: explain it and ask for a restart. Affected app names.
    AccessibilityBroken(Vec<String>),
    /// Accessibility works again: close that window.
    AccessibilityRecovered,
    /// From the status item's menu (sent by the main thread itself).
    Menu(windoz_macos::status_item::MenuAction),
    /// The core finished shutting down (windows restored): stop the platform and exit.
    Quit,
    /// The core thread can't continue (e.g. `Wm::new` panicked).
    CoreDied(String),
}

/// What the core thread needs from the platform layer. Implemented by `windoz_macos::Platform`;
/// tests use a fake.
pub trait PlatformOps: Send + 'static {
    fn apply(&self, effects: Vec<Effect>);
    fn query(&self) -> &dyn PlatformQuery;
    fn debug_window(&self, id: u32) -> String;
}

impl PlatformOps for Platform {
    fn apply(&self, effects: Vec<Effect>) {
        Platform::apply(self, effects)
    }
    fn query(&self) -> &dyn PlatformQuery {
        Platform::query(self)
    }
    fn debug_window(&self, id: u32) -> String {
        Platform::debug_window(self, id)
    }
}

pub struct CoreSetup<P: PlatformOps> {
    pub home: PathBuf,
    pub version: String,
    pub platform: P,
    pub events: Receiver<PlatformEvent>,
    pub requests: Receiver<ServerRequest>,
    pub commands: Receiver<AppCommand>,
    /// For the config watcher, which feeds `ConfigFileChanged` back in.
    pub commands_tx: Sender<AppCommand>,
    pub ui: UnboundedSender<UiMsg>,
    pub ready: Arc<AtomicBool>,
}

const PERSIST_DEBOUNCE: Duration = Duration::from_millis(500);
const CONFIG_RELOAD_DEBOUNCE: Duration = Duration::from_millis(250);

struct Subscriber {
    events: Vec<SubscribeEvent>,
    sink: Sender<String>,
}

/// Debounced writer for `state.json`.
pub struct PersistState {
    path: PathBuf,
    pending: Option<String>,
    deadline: Option<Instant>,
}

impl PersistState {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            pending: None,
            deadline: None,
        }
    }

    /// Queue `json`; the first change after a write starts the 500ms window.
    pub fn set(&mut self, json: String, now: Instant) {
        self.pending = Some(json);
        self.deadline.get_or_insert(now + PERSIST_DEBOUNCE);
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn flush_if_due(&mut self, now: Instant) {
        if self.deadline.is_some_and(|d| d <= now) {
            self.flush();
        }
    }

    pub fn flush(&mut self) {
        self.deadline = None;
        if let Some(json) = self.pending.take() {
            if let Err(e) = paths::write_atomic(&self.path, json.as_bytes()) {
                tracing::error!("can't write {}: {e}", self.path.display());
            }
        }
    }
}

/// Watches the config file's directory (editors replace files atomically) and reports
/// changes to that file.
struct ConfigWatcher {
    path: PathBuf,
    _watcher: notify::RecommendedWatcher,
}

impl ConfigWatcher {
    fn new(path: PathBuf, tx: Sender<AppCommand>) -> notify::Result<Self> {
        use notify::Watcher;
        let file_name = path.file_name().map(|n| n.to_os_string());
        let mut watcher =
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                let Ok(ev) = res else { return };
                if matches!(ev.kind, notify::EventKind::Access(_)) {
                    return;
                }
                if ev
                    .paths
                    .iter()
                    .any(|p| p.file_name().map(|n| n.to_os_string()) == file_name)
                {
                    let _ = tx.send(AppCommand::ConfigFileChanged);
                }
            })?;
        let dir = path.parent().unwrap_or_else(|| Path::new("/"));
        watcher.watch(dir, notify::RecursiveMode::NonRecursive)?;
        Ok(Self {
            path,
            _watcher: watcher,
        })
    }
}

fn panic_message(e: &(dyn std::any::Any + Send)) -> String {
    e.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| e.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

/// Run `f`, turning a panic into an error log. A bug in one command must not take the whole
/// window manager (and the user's windows) down with it.
fn guarded<R>(what: &str, f: impl FnOnce() -> R) -> Option<R> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::error!("{what} panicked: {}", panic_message(e.as_ref()));
            None
        }
    }
}

struct Core<P: PlatformOps> {
    wm: Wm,
    home: PathBuf,
    platform: P,
    version: String,
    ui: UnboundedSender<UiMsg>,
    commands_tx: Sender<AppCommand>,
    subscribers: Vec<Subscriber>,
    persist: PersistState,
    placement: PlacementLog,
    watcher: Option<ConfigWatcher>,
    reload_deadline: Option<Instant>,
    enabled: bool,
}

/// Spawn the core thread. `Wm` is created on it.
pub fn spawn<P: PlatformOps>(setup: CoreSetup<P>) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("windoz-core".into())
        .spawn(move || run(setup))
}

fn run<P: PlatformOps>(setup: CoreSetup<P>) {
    let CoreSetup {
        home,
        version,
        platform,
        events,
        requests,
        commands,
        commands_tx,
        ui,
        ready,
    } = setup;
    let state_path = paths::state_file(&home);
    let persisted_state = std::fs::read_to_string(&state_path).ok();
    tracing::info!(state = persisted_state.is_some(), "starting core");

    let init = WmInit {
        home: home.clone(),
        persisted_state,
        env: std::env::vars().collect(),
        version: version.clone(),
    };
    let (wm, output) = match catch_unwind(AssertUnwindSafe(|| Wm::new(init))) {
        Ok(v) => v,
        Err(e) => {
            let msg = panic_message(e.as_ref());
            tracing::error!("Wm::new panicked: {msg}");
            let _ = ui.unbounded_send(UiMsg::CoreDied(msg));
            return;
        }
    };

    let mut core = Core {
        wm,
        home: home.clone(),
        platform,
        version,
        ui,
        commands_tx,
        subscribers: Vec::new(),
        persist: PersistState::new(state_path),
        placement: PlacementLog::new(paths::placement_log(&home)),
        watcher: None,
        reload_deadline: None,
        enabled: true,
    };
    core.process(output);
    ready.store(true, Ordering::SeqCst);

    loop {
        let next = [core.persist.deadline(), core.reload_deadline]
            .into_iter()
            .flatten()
            .min();
        let timer = next
            .map(|d| after(d.saturating_duration_since(Instant::now())))
            .unwrap_or_else(never);
        select! {
            recv(events) -> ev => match ev {
                Ok(ev) => core.on_platform_event(ev),
                Err(_) => {
                    tracing::warn!("platform event channel closed");
                    core.shutdown();
                    break;
                }
            },
            recv(requests) -> req => if let Ok(req) = req { core.on_request(req) },
            recv(commands) -> cmd => match cmd {
                Ok(AppCommand::Quit) | Err(_) => {
                    core.shutdown();
                    break;
                }
                Ok(cmd) => core.on_command(cmd),
            },
            recv(timer) -> _ => core.on_timer(Instant::now()),
        }
    }
    ready.store(false, Ordering::SeqCst);
}

impl<P: PlatformOps> Core<P> {
    fn apply(&self, effects: Vec<Effect>) {
        if effects.is_empty() {
            return;
        }
        if dry_run() {
            // Observe-only smoke testing next to another window manager: log, never act.
            for e in &effects {
                tracing::info!(target: "windoz::dry_run", "{e:?}");
            }
            return;
        }
        guarded("Platform::apply", || self.platform.apply(effects));
    }

    fn process(&mut self, output: Output) {
        let Output { effects, notices } = output;
        self.apply(effects);
        for notice in notices {
            if dry_run() && matches!(notice, Notice::PersistState(_)) {
                // Don't seed workspace memory with state that was never applied.
                continue;
            }
            self.on_notice(notice);
        }
    }

    fn send_ui(&self, msg: UiMsg) {
        let _ = self.ui.unbounded_send(msg);
    }

    fn on_notice(&mut self, notice: Notice) {
        match notice {
            Notice::Broadcast { event, json } => {
                self.subscribers
                    .retain(|s| !s.events.contains(&event) || s.sink.send(json.clone()).is_ok());
            }
            Notice::Status {
                mode,
                enabled,
                workspaces,
                ..
            } => {
                self.enabled = enabled;
                let workspaces = workspaces
                    .into_iter()
                    .map(|w| WorkspaceEntry {
                        name: w.name,
                        focused: w.focused,
                        visible: w.visible,
                        window_count: w.window_count,
                    })
                    .collect();
                self.send_ui(UiMsg::Status {
                    workspaces,
                    mode,
                    enabled,
                });
            }
            Notice::ConfigErrors { errors, no_gui } => {
                for e in &errors {
                    tracing::warn!("config: {e}");
                }
                if errors.is_empty() {
                    self.send_ui(UiMsg::ConfigOk);
                } else if !no_gui {
                    self.send_ui(UiMsg::ConfigErrors(errors));
                }
            }
            Notice::PersistState(json) => self.persist.set(json, Instant::now()),
            Notice::VolumeHud { level, muted } => self.send_ui(UiMsg::VolumeHud { level, muted }),
            Notice::ModeHud(mode) => self.send_ui(UiMsg::ModeHud(mode)),
            Notice::WatchConfig(path) => self.watch_config(path),
            Notice::AccessibilityBroken { apps } => {
                self.send_ui(UiMsg::AccessibilityBroken(apps));
            }
            Notice::AccessibilityRecovered => self.send_ui(UiMsg::AccessibilityRecovered),
            Notice::PlacementLog(line) => {
                tracing::info!(target: "windoz::placement", "{line}");
                self.placement.append(&line);
            }
        }
    }

    fn watch_config(&mut self, path: Option<PathBuf>) {
        if self.watcher.as_ref().map(|w| &w.path) == path.as_ref() {
            return;
        }
        self.watcher = None;
        if let Some(path) = path {
            match ConfigWatcher::new(path.clone(), self.commands_tx.clone()) {
                Ok(w) => {
                    tracing::info!("watching {}", path.display());
                    self.watcher = Some(w);
                }
                Err(e) => tracing::warn!("can't watch {}: {e}", path.display()),
            }
        }
    }

    fn on_platform_event(&mut self, ev: PlatformEvent) {
        let q = self.platform.query();
        if let Some(out) = guarded("Wm::handle_event", || self.wm.handle_event(ev, q)) {
            self.process(out);
        }
    }

    fn on_request(&mut self, req: ServerRequest) {
        match req {
            ServerRequest::Cli { request, reply } => {
                let ctx = CommandContext {
                    window_id: request.window_id,
                    workspace: request.workspace,
                    stdin: request.stdin,
                };
                let q = self.platform.query();
                let args = request.args;
                let result = guarded("Wm::run_cli", || self.wm.run_cli(&args, ctx, q));
                let response = match result {
                    Some((out, output)) => {
                        self.process(output);
                        Response {
                            exit_code: out.exit_code,
                            stdout: out.stdout,
                            stderr: out.stderr,
                            server_version: self.version.clone(),
                        }
                    }
                    None => Response {
                        exit_code: 1,
                        stdout: String::new(),
                        stderr: "windoz: internal error while running the command (see ~/Library/Logs/windoz/windoz.log)"
                            .into(),
                        server_version: self.version.clone(),
                    },
                };
                let _ = reply.send(response);
            }
            ServerRequest::Subscribe {
                events,
                send_initial,
                sink,
            } => {
                if send_initial {
                    let lines = guarded("Wm::subscribe_initial", || {
                        self.wm.subscribe_initial(&events)
                    })
                    .unwrap_or_default();
                    for line in lines {
                        if sink.send(line).is_err() {
                            return;
                        }
                    }
                }
                self.subscribers.push(Subscriber { events, sink });
            }
        }
    }

    fn on_command(&mut self, cmd: AppCommand) {
        match cmd {
            AppCommand::ToggleEnabled => {
                let enabled = !self.enabled;
                let q = self.platform.query();
                if let Some(out) = guarded("Wm::set_enabled", || self.wm.set_enabled(enabled, q)) {
                    self.enabled = enabled;
                    self.process(out);
                }
            }
            AppCommand::ReloadConfig => self.reload_config(),
            AppCommand::ConfigFileChanged => {
                self.reload_deadline
                    .get_or_insert(Instant::now() + CONFIG_RELOAD_DEBOUNCE);
            }
            AppCommand::DebugDump => {
                let text = self.debug_text();
                self.send_ui(UiMsg::DebugText(text));
            }
            AppCommand::RunCommand(args) => {
                let q = self.platform.query();
                let result = guarded("Wm::run_cli", || {
                    self.wm.run_cli(&args, CommandContext::default(), q)
                });
                if let Some((out, output)) = result {
                    if out.exit_code != 0 {
                        tracing::warn!(?args, stderr = %out.stderr, "menu command failed");
                    }
                    self.process(output);
                }
            }
            AppCommand::SetLaunchAtLogin(enabled) => self.set_launch_at_login(enabled),
            AppCommand::Quit => self.shutdown(),
        }
    }

    fn on_timer(&mut self, now: Instant) {
        self.persist.flush_if_due(now);
        if self.reload_deadline.is_some_and(|d| d <= now) {
            self.reload_deadline = None;
            tracing::info!("config file changed, reloading");
            self.reload_config();
        }
    }

    /// The config stays the source of truth: write `start-at-login`, apply it right away, then
    /// reload so the core's view matches (a reload with errors keeps the old config).
    fn set_launch_at_login(&mut self, enabled: bool) {
        let written = paths::ensure_config_file(&self.home)
            .map_err(|e| e.to_string())
            .and_then(|path| {
                let src = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let out = windoz_config::set_top_level_bool(&src, "start-at-login", enabled)?;
                std::fs::write(&path, out).map_err(|e| e.to_string())
            });
        if let Err(e) = written {
            tracing::warn!("can't write start-at-login to the config: {e}");
        }
        self.apply(vec![Effect::SetStartAtLogin(enabled)]);
        self.reload_config();
    }

    fn reload_config(&mut self) {
        let q = self.platform.query();
        if let Some((out, output)) =
            guarded("Wm::reload_config", || self.wm.reload_config(false, q))
        {
            self.process(output);
            if out.exit_code == 0 {
                self.send_ui(UiMsg::ConfigOk);
            } else {
                tracing::warn!("reload-config failed: {}", out.stderr.trim());
            }
        }
    }

    fn debug_text(&mut self) -> String {
        let mut text = guarded("Wm::debug_dump", || self.wm.debug_dump())
            .unwrap_or_else(|| "(Wm::debug_dump failed, see the log)".into());
        let q = self.platform.query();
        let args: Vec<String> = ["list-windows", "--all", "--format", "%{window-id}"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let ids = guarded("Wm::run_cli(list-windows)", || {
            self.wm.run_cli(&args, CommandContext::default(), q)
        });
        if let Some((out, output)) = ids {
            self.process(output);
            text.push_str("\n\n== Accessibility ==\n");
            for id in out
                .stdout
                .lines()
                .filter_map(|l| l.trim().parse::<u32>().ok())
            {
                let dump = guarded("Platform::debug_window", || self.platform.debug_window(id))
                    .unwrap_or_else(|| format!("window {id}: (debug_window failed)"));
                text.push('\n');
                text.push_str(dump.trim_end());
                text.push('\n');
            }
        }
        text
    }

    /// Bring hidden windows back, flush state, tell the main thread we're done.
    fn shutdown(&mut self) {
        tracing::info!("shutting down: restoring windows");
        if let Some(out) = guarded("Wm::shutdown", || self.wm.shutdown()) {
            self.process(out);
        }
        self.persist.flush();
        self.subscribers.clear();
        self.watcher = None;
        self.send_ui(UiMsg::Quit);
    }
}

/// `WINDOZ_DRY_RUN=1`: observe and compute everything, but apply no effects (no frames, focus,
/// hotkeys, exec) and persist no state.
pub fn dry_run() -> bool {
    static DRY_RUN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DRY_RUN.get_or_init(|| std::env::var_os("WINDOZ_DRY_RUN").is_some_and(|v| v == "1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persist_is_debounced_and_atomic() {
        let dir = std::env::temp_dir().join(format!("windoz-persist-{}", std::process::id()));
        let path = dir.join("state.json");
        let mut p = PersistState::new(path.clone());
        let t0 = Instant::now();
        p.set("{\"a\":1}".into(), t0);
        p.set("{\"a\":2}".into(), t0 + Duration::from_millis(100));
        assert_eq!(p.deadline(), Some(t0 + PERSIST_DEBOUNCE));
        p.flush_if_due(t0 + Duration::from_millis(400));
        assert!(!path.exists());
        p.flush_if_due(t0 + Duration::from_millis(600));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":2}");
        assert_eq!(p.deadline(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_watcher_reports_changes_to_the_file() {
        let dir = std::env::temp_dir().join(format!("windoz-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("windoz.toml");
        std::fs::write(&path, "a = 1").unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let _w = ConfigWatcher::new(path.clone(), tx).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        std::fs::write(dir.join("other.txt"), "x").unwrap();
        std::fs::write(&path, "a = 2").unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)),
            Ok(AppCommand::ConfigFileChanged)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
