//! Test harness: a fake platform that feeds `PlatformEvent`s into `Wm`, applies the resulting
//! `SetFrame` effects to its own window list (like the real platform would), echoes focus
//! requests back as `FocusChanged`, and records everything for assertions.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use windoz_command::SubscribeEvent;
use windoz_core::{CommandContext, CommandOutput, Notice, Output, Wm, WmInit};
use windoz_types::{
    AppInfo, Effect, Hotkey, HotkeyId, MonitorInfo, Pid, PlatformEvent, PlatformQuery, Point, Rect,
    WindowId, WindowInfo, WindowKind,
};

pub const USER_CONFIG: &str = include_str!("../../../../fixtures/user-config/windoz.toml");
pub const AEROSPACE_CONFIG: &str = include_str!("../../../../fixtures/user-config/aerospace.toml");

/// Minimal config: 10pt gaps, accordion padding 0, no persistent workspaces, a few bindings.
pub const SIMPLE_CONFIG: &str = r#"
config-version = 2
accordion-padding = 0
default-root-container-layout = 'tiles'
default-root-container-orientation = 'auto'
gaps.inner.horizontal = 10
gaps.inner.vertical = 10
gaps.outer.left = 10
gaps.outer.bottom = 10
gaps.outer.top = 10
gaps.outer.right = 10

[mode.main.binding]
alt-h = 'focus left'
alt-l = 'focus right'
alt-1 = 'workspace 1'
alt-2 = 'workspace 2'
alt-shift-semicolon = 'mode service'

[mode.service.binding]
esc = ['reload-config', 'mode main']
"#;

/// argv and env of an `Effect::Exec`.
pub type ExecCall = (Vec<String>, Vec<(String, String)>);

pub struct FakePlatform {
    pub mouse: Point,
    pub volume: (u8, bool),
}

impl PlatformQuery for FakePlatform {
    fn mouse_position(&self) -> Point {
        self.mouse
    }
    fn volume(&self) -> (u8, bool) {
        self.volume
    }
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn temp_home() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "windoz-core-tests-{}-{n}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(dir.join(".config").join("windoz")).expect("create temp home");
    dir
}

pub fn write_config(home: &std::path::Path, src: &str) {
    std::fs::write(home.join(".config").join("windoz").join("windoz.toml"), src)
        .expect("write config");
}

/// Laptop panel, main display, 1512x982 with a 33pt menu bar.
pub fn laptop() -> MonitorInfo {
    MonitorInfo {
        display_id: 1,
        name: "Built-in Retina Display".into(),
        appkit_screen_index: 1,
        frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
        visible_frame: Rect::new(0.0, 33.0, 1512.0, 949.0),
        is_main: true,
    }
}

/// External 2560x1440 to the right of the laptop.
pub fn external() -> MonitorInfo {
    MonitorInfo {
        display_id: 2,
        name: "DELL U2720Q".into(),
        appkit_screen_index: 2,
        frame: Rect::new(1512.0, 0.0, 2560.0, 1440.0),
        visible_frame: Rect::new(1512.0, 25.0, 2560.0, 1415.0),
        is_main: false,
    }
}

pub fn app(pid: Pid, bundle: &str, name: &str) -> AppInfo {
    AppInfo {
        pid,
        bundle_id: Some(bundle.into()),
        name: name.into(),
        exec_path: Some(format!("/Applications/{name}.app/Contents/MacOS/{name}")),
        bundle_path: Some(format!("/Applications/{name}.app")),
        is_hidden: false,
    }
}

pub fn win(id: WindowId, pid: Pid, title: &str) -> WindowInfo {
    WindowInfo {
        id,
        pid,
        title: title.into(),
        kind: WindowKind::Tileable,
        frame: Rect::new(100.0, 100.0, 800.0, 600.0),
        is_minimized: false,
        is_native_fullscreen: false,
        is_on_screen: true,
    }
}

pub fn dialog(id: WindowId, pid: Pid, title: &str) -> WindowInfo {
    WindowInfo {
        kind: WindowKind::Dialog,
        frame: Rect::new(300.0, 200.0, 400.0, 300.0),
        ..win(id, pid, title)
    }
}

pub fn win_at(id: WindowId, pid: Pid, title: &str, frame: Rect) -> WindowInfo {
    WindowInfo {
        frame,
        ..win(id, pid, title)
    }
}

pub struct Harness {
    pub wm: Wm,
    pub q: FakePlatform,
    pub home: PathBuf,
    pub monitors: Vec<MonitorInfo>,
    pub apps: BTreeMap<Pid, AppInfo>,
    pub windows: BTreeMap<WindowId, WindowInfo>,
    /// Every effect / notice since creation (or the last `clear`).
    pub effects: Vec<Effect>,
    pub notices: Vec<Notice>,
    /// Output of the last call.
    pub last: Output,
    pub hotkeys: Vec<(HotkeyId, Hotkey)>,
    pub native_focus: Option<WindowId>,
    /// Feed `FocusWindow` effects back as `FocusChanged` events (like macOS does).
    pub echo_focus: bool,
    /// Act on `CloseWindow` / `QuitApp` like a cooperative app.
    pub simulate_close: bool,
    pub persisted: Option<String>,
}

impl Harness {
    pub fn with_config(config: &str) -> Harness {
        Self::with_config_and_state(config, None)
    }

    pub fn with_config_and_state(config: &str, persisted: Option<String>) -> Harness {
        let home = temp_home();
        write_config(&home, config);
        Self::in_home(home, persisted)
    }

    pub fn in_home(home: PathBuf, persisted: Option<String>) -> Harness {
        let init = WmInit {
            home: home.clone(),
            persisted_state: persisted,
            env: vec![
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("HOME".into(), home.display().to_string()),
            ],
            version: "0.1.0-test".into(),
        };
        let (wm, out) = Wm::new(init);
        let mut h = Harness {
            wm,
            q: FakePlatform {
                mouse: Point { x: 5.0, y: 5.0 },
                volume: (50, false),
            },
            home,
            monitors: Vec::new(),
            apps: BTreeMap::new(),
            windows: BTreeMap::new(),
            effects: Vec::new(),
            notices: Vec::new(),
            last: Output::default(),
            hotkeys: Vec::new(),
            native_focus: None,
            echo_focus: true,
            simulate_close: true,
            persisted: None,
        };
        h.absorb(out);
        h
    }

    /// Feed the first snapshot.
    pub fn start(
        &mut self,
        monitors: Vec<MonitorInfo>,
        apps: Vec<AppInfo>,
        windows: Vec<WindowInfo>,
        focused: Option<WindowId>,
    ) {
        self.monitors = monitors.clone();
        for a in &apps {
            self.apps.insert(a.pid, a.clone());
        }
        for w in &windows {
            self.windows.insert(w.id, w.clone());
        }
        self.native_focus = focused;
        let focused_app = focused.and_then(|f| self.windows.get(&f)).map(|w| w.pid);
        self.event(PlatformEvent::Snapshot {
            monitors,
            apps,
            windows,
            focused_window: focused,
            focused_app,
        });
    }

    fn absorb(&mut self, out: Output) {
        let mut focus_echo = Vec::new();
        let mut destroyed = Vec::new();
        let mut terminated = Vec::new();
        for e in &out.effects {
            match e {
                Effect::SetFrame { id, frame } => {
                    if let Some(w) = self.windows.get_mut(id) {
                        w.frame = *frame;
                    }
                }
                Effect::RegisterHotkeys(v) => self.hotkeys = v.clone(),
                Effect::FocusWindow { id } => {
                    self.native_focus = Some(*id);
                    focus_echo.push(*id);
                }
                Effect::WarpMouse { position } => self.q.mouse = *position,
                Effect::CloseWindow { id } if self.simulate_close => destroyed.push(*id),
                Effect::QuitApp { pid } if self.simulate_close => terminated.push(*pid),
                _ => {}
            }
        }
        for n in &out.notices {
            if let Notice::PersistState(s) = n {
                self.persisted = Some(s.clone());
            }
        }
        self.effects.extend(out.effects.iter().cloned());
        self.notices.extend(out.notices.iter().cloned());
        self.last = out;
        for id in destroyed {
            self.windows.remove(&id);
            self.event(PlatformEvent::WindowDestroyed { id });
        }
        for pid in terminated {
            self.windows.retain(|_, w| w.pid != pid);
            self.apps.remove(&pid);
            self.event(PlatformEvent::AppTerminated { pid });
        }
        if self.echo_focus {
            for id in focus_echo {
                let pid = self.windows.get(&id).map(|w| w.pid);
                let out = self.wm.handle_event(
                    PlatformEvent::FocusChanged {
                        window: Some(id),
                        pid,
                    },
                    &self.q,
                );
                // Echoes must be quiet: nothing else changes.
                self.effects.extend(out.effects.iter().cloned());
                self.notices.extend(out.notices.iter().cloned());
                for e in &out.effects {
                    if let Effect::SetFrame { id, frame } = e {
                        if let Some(w) = self.windows.get_mut(id) {
                            w.frame = *frame;
                        }
                    }
                }
            }
        }
    }

    pub fn event(&mut self, ev: PlatformEvent) -> Output {
        let out = self.wm.handle_event(ev, &self.q);
        self.absorb(out.clone());
        out
    }

    pub fn clear(&mut self) {
        self.effects.clear();
        self.notices.clear();
    }

    /// Run a CLI command line (shell-like word splitting).
    pub fn cli(&mut self, line: &str) -> CommandOutput {
        self.cli_ctx(line, CommandContext::default())
    }

    pub fn cli_ctx(&mut self, line: &str, ctx: CommandContext) -> CommandOutput {
        let args = windoz_command::split_words(line).expect("split words");
        self.cli_args(&args, ctx)
    }

    pub fn cli_args(&mut self, args: &[String], ctx: CommandContext) -> CommandOutput {
        let (res, out) = self.wm.run_cli(args, ctx, &self.q);
        self.absorb(out);
        res
    }

    /// stdout of a command that must succeed.
    pub fn ok(&mut self, line: &str) -> String {
        let r = self.cli(line);
        assert_eq!(
            r.exit_code, 0,
            "`{line}` failed: stdout={:?} stderr={:?}",
            r.stdout, r.stderr
        );
        r.stdout
    }

    pub fn open(&mut self, info: WindowInfo) -> Output {
        self.windows.insert(info.id, info.clone());
        self.event(PlatformEvent::WindowCreated(info))
    }

    pub fn close(&mut self, id: WindowId) -> Output {
        self.windows.remove(&id);
        self.event(PlatformEvent::WindowDestroyed { id })
    }

    pub fn focus_native(&mut self, id: WindowId) -> Output {
        let pid = self.windows.get(&id).map(|w| w.pid);
        self.native_focus = Some(id);
        self.event(PlatformEvent::FocusChanged {
            window: Some(id),
            pid,
        })
    }

    pub fn launch(&mut self, a: AppInfo) {
        self.apps.insert(a.pid, a.clone());
        self.event(PlatformEvent::AppLaunched(a));
    }

    pub fn press(&mut self, notation: &str) -> Output {
        let hk = windoz_config::keys::parse_hotkey(
            notation,
            windoz_config::KeyMappingPreset::Qwerty,
            &BTreeMap::new(),
        )
        .unwrap_or_else(|e| panic!("bad notation {notation}: {e}"));
        let id = self
            .hotkeys
            .iter()
            .find(|(_, h)| *h == hk)
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("{notation} is not registered in the current mode"));
        self.event(PlatformEvent::Hotkey { id })
    }

    pub fn is_registered(&self, notation: &str) -> bool {
        let Ok(hk) = windoz_config::keys::parse_hotkey(
            notation,
            windoz_config::KeyMappingPreset::Qwerty,
            &BTreeMap::new(),
        ) else {
            return false;
        };
        self.hotkeys.iter().any(|(_, h)| *h == hk)
    }

    pub fn frame(&self, id: WindowId) -> Rect {
        self.windows[&id].frame
    }

    /// `list-windows --workspace <ws> --format %{window-id}` as ids, in output order.
    pub fn ids_on(&mut self, ws: &str) -> Vec<WindowId> {
        let out = self.ok(&format!(
            "list-windows --workspace {ws} --format %{{window-id}}"
        ));
        out.lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.trim().parse().expect("id"))
            .collect()
    }

    /// Tiling DFS order of a workspace (parsed from the tree dump; floating section excluded).
    pub fn dfs(&mut self, ws: &str) -> Vec<WindowId> {
        let mut v = Vec::new();
        let Some(dump) = self.wm.workspace_tree_dump(ws) else {
            return v;
        };
        for line in dump.lines() {
            if line.trim_start().starts_with("floating") {
                break;
            }
            if let Some(pos) = line.find("window ") {
                let num: String = line[pos + 7..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = num.parse() {
                    v.push(n);
                }
            }
        }
        v
    }

    pub fn focused_ws(&mut self) -> String {
        self.ok("list-workspaces --focused").trim().to_string()
    }

    pub fn focused_win(&mut self) -> Option<WindowId> {
        let r = self.cli("list-windows --focused --format %{window-id}");
        if r.exit_code != 0 {
            return None;
        }
        r.stdout.trim().parse().ok()
    }

    pub fn workspace_of(&self, id: WindowId) -> Option<String> {
        self.wm.window_workspace(id)
    }

    pub fn set_frames(&self) -> Vec<(WindowId, Rect)> {
        self.last
            .effects
            .iter()
            .filter_map(|e| {
                if let Effect::SetFrame { id, frame } = e {
                    Some((*id, *frame))
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn broadcasts(&self, ev: SubscribeEvent) -> Vec<String> {
        self.notices
            .iter()
            .filter_map(|n| match n {
                Notice::Broadcast { event, json } if *event == ev => Some(json.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn execs(&self) -> Vec<ExecCall> {
        self.effects
            .iter()
            .filter_map(|e| {
                if let Effect::Exec { argv, env } = e {
                    Some((argv.clone(), env.clone()))
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn placement_logs(&self) -> Vec<String> {
        self.notices
            .iter()
            .filter_map(|n| {
                if let Notice::PlacementLog(s) = n {
                    Some(s.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Is the window parked in a hidden corner (mostly off-screen)?
    pub fn is_hidden(&self, id: WindowId) -> bool {
        let f = self.frame(id);
        !self.monitors.iter().any(|m| {
            let c = f.center();
            m.frame.contains(c)
        })
    }
}

/// Every window's frame lies inside some monitor's visible frame.
pub fn inside(r: &Rect, outer: &Rect) -> bool {
    r.x >= outer.x - 0.5
        && r.y >= outer.y - 0.5
        && r.max_x() <= outer.max_x() + 0.5
        && r.max_y() <= outer.max_y() + 0.5
}
