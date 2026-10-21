//! Table-driven tests: every synopsis form from docs/reference/aerospace-0.21.3/man/*.txt, plus
//! windoz-only `layout-preset` / `layout master_stack`, plus error cases.

use windoz_command::*;
use windoz_types::{Direction::*, VolumeAction};

fn s(x: &str) -> String {
    x.to_string()
}

fn ok(src: &str) -> Command {
    match parse_command_string(src) {
        Ok(c) => c,
        Err(e) => panic!("'{src}' failed to parse: {e}"),
    }
}

fn err(src: &str) -> ParseError {
    match parse_command_string(src) {
        Ok(c) => panic!("'{src}' unexpectedly parsed: {c:?}"),
        Err(e) => e,
    }
}

fn focus(target: FocusTarget) -> Command {
    Command::Focus {
        target,
        ignore_floating: false,
        boundaries: Boundaries::Workspace,
        boundaries_action: FocusBoundariesAction::Stop,
        fail_if_fullscreen: false,
        fail_if_macos_native_fullscreen: false,
    }
}

fn mv(direction: windoz_types::Direction) -> Command {
    Command::Move {
        direction,
        window_id: None,
        boundaries: Boundaries::Workspace,
        boundaries_action: MoveBoundariesAction::CreateImplicitContainer,
        fail_if_fullscreen: false,
        fail_if_macos_native_fullscreen: false,
    }
}

fn layout(targets: Vec<LayoutArg>) -> Command {
    Command::Layout {
        targets,
        window_id: None,
        workspace: None,
        root: false,
        fail_if_noop: false,
    }
}

fn ws(target: WorkspaceTarget) -> Command {
    Command::Workspace {
        target,
        auto_back_and_forth: false,
        fail_if_noop: false,
        wrap_around: false,
        stdin: false,
    }
}

fn mnw(target: WorkspaceTarget) -> Command {
    Command::MoveNodeToWorkspace {
        target,
        window_id: None,
        focus_follows_window: false,
        wrap_around: false,
        fail_if_noop: false,
        stdin: false,
    }
}

fn mnm(target: MonitorTarget) -> Command {
    Command::MoveNodeToMonitor {
        target,
        window_id: None,
        focus_follows_window: false,
        wrap_around: false,
        fail_if_noop: false,
    }
}

fn out(format: Option<&str>, count: bool, json: bool) -> OutputOpts {
    OutputOpts {
        format: format.map(s),
        count,
        json,
    }
}

fn name(x: &str) -> WorkspaceTarget {
    WorkspaceTarget::Name(s(x))
}

#[test]
fn every_man_page_form_parses() {
    use LayoutArg as L;
    let cases: Vec<(&str, Command)> = vec![
        // balance-sizes
        ("balance-sizes", Command::BalanceSizes { workspace: None }),
        ("balance-sizes --workspace 3", Command::BalanceSizes { workspace: Some(s("3")) }),
        // close
        ("close", Command::Close { quit_if_last_window: false, window_id: None }),
        ("close --quit-if-last-window --window-id 42", Command::Close { quit_if_last_window: true, window_id: Some(42) }),
        // close-all-windows-but-current
        ("close-all-windows-but-current", Command::CloseAllWindowsButCurrent { quit_if_last_window: false }),
        (
            "close-all-windows-but-current --quit-if-last-window",
            Command::CloseAllWindowsButCurrent { quit_if_last_window: true },
        ),
        // config
        (
            "config --get mode.main.binding --json --keys",
            Command::Config(ConfigQuery::Get { name: s("mode.main.binding"), json: true, keys: true }),
        ),
        ("config --get mode", Command::Config(ConfigQuery::Get { name: s("mode"), json: false, keys: false })),
        ("config --major-keys", Command::Config(ConfigQuery::MajorKeys)),
        ("config --all-keys", Command::Config(ConfigQuery::AllKeys)),
        ("config --config-path", Command::Config(ConfigQuery::ConfigPath)),
        // debug-windows
        ("debug-windows", Command::DebugWindows { window_id: None }),
        ("debug-windows --window-id 7", Command::DebugWindows { window_id: Some(7) }),
        // echo
        ("echo -- hello", Command::Echo { stderr: false, window_id: None, strings: vec![s("hello")] }),
        (
            "echo --stderr --window-id 3 -- %{window-title} b",
            Command::Echo { stderr: true, window_id: Some(3), strings: vec![s("%{window-title}"), s("b")] },
        ),
        ("echo -- --stderr", Command::Echo { stderr: false, window_id: None, strings: vec![s("--stderr")] }),
        // enable
        ("enable toggle", Command::Enable { mode: OnOffToggle::Toggle, fail_if_noop: false }),
        ("enable on", Command::Enable { mode: OnOffToggle::On, fail_if_noop: false }),
        ("enable on --fail-if-noop", Command::Enable { mode: OnOffToggle::On, fail_if_noop: true }),
        ("enable off --fail-if-noop", Command::Enable { mode: OnOffToggle::Off, fail_if_noop: true }),
        // false / true
        ("false", Command::False),
        ("true", Command::True),
        // flatten-workspace-tree
        ("flatten-workspace-tree", Command::FlattenWorkspaceTree { workspace: None }),
        ("flatten-workspace-tree --workspace A", Command::FlattenWorkspaceTree { workspace: Some(s("A")) }),
        // focus
        ("focus left", focus(FocusTarget::Direction(Left))),
        ("focus down", focus(FocusTarget::Direction(Down))),
        ("focus up", focus(FocusTarget::Direction(Up))),
        ("focus right", focus(FocusTarget::Direction(Right))),
        ("focus dfs-next", focus(FocusTarget::Dfs(DfsDirection::DfsNext))),
        ("focus dfs-prev", focus(FocusTarget::Dfs(DfsDirection::DfsPrev))),
        ("focus --window-id 42", focus(FocusTarget::WindowId(42))),
        ("focus --dfs-index 0", focus(FocusTarget::DfsIndex(0))),
        (
            "focus --ignore-floating --wrap-around --fail-if-fullscreen --fail-if-macos-native-fullscreen left",
            Command::Focus {
                target: FocusTarget::Direction(Left),
                ignore_floating: true,
                boundaries: Boundaries::Workspace,
                boundaries_action: FocusBoundariesAction::WrapAroundTheWorkspace,
                fail_if_fullscreen: true,
                fail_if_macos_native_fullscreen: true,
            },
        ),
        (
            "focus --boundaries all-monitors-outer-frame --boundaries-action wrap-around-all-monitors right",
            Command::Focus {
                target: FocusTarget::Direction(Right),
                ignore_floating: false,
                boundaries: Boundaries::AllMonitorsOuterFrame,
                boundaries_action: FocusBoundariesAction::WrapAroundAllMonitors,
                fail_if_fullscreen: false,
                fail_if_macos_native_fullscreen: false,
            },
        ),
        (
            "focus --boundaries-action fail dfs-next",
            Command::Focus {
                target: FocusTarget::Dfs(DfsDirection::DfsNext),
                ignore_floating: false,
                boundaries: Boundaries::Workspace,
                boundaries_action: FocusBoundariesAction::Fail,
                fail_if_fullscreen: false,
                fail_if_macos_native_fullscreen: false,
            },
        ),
        ("focus --boundaries workspace left", focus(FocusTarget::Direction(Left))),
        // focus-back-and-forth
        ("focus-back-and-forth", Command::FocusBackAndForth),
        // focus-monitor
        ("focus-monitor left", Command::FocusMonitor { target: MonitorTarget::Direction(Left), wrap_around: false }),
        (
            "focus-monitor --wrap-around right",
            Command::FocusMonitor { target: MonitorTarget::Direction(Right), wrap_around: true },
        ),
        (
            "focus-monitor --wrap-around next",
            Command::FocusMonitor { target: MonitorTarget::NextPrev(NextPrev::Next), wrap_around: true },
        ),
        ("focus-monitor prev", Command::FocusMonitor { target: MonitorTarget::NextPrev(NextPrev::Prev), wrap_around: false }),
        (
            "focus-monitor main secondary 2 'dell.*'",
            Command::FocusMonitor {
                target: MonitorTarget::Patterns(vec![
                    MonitorPattern::Main,
                    MonitorPattern::Secondary,
                    MonitorPattern::Number(2),
                    MonitorPattern::Regex(s("dell.*")),
                ]),
                wrap_around: false,
            },
        ),
        (
            "focus-monitor -- next",
            Command::FocusMonitor { target: MonitorTarget::Patterns(vec![MonitorPattern::Regex(s("next"))]), wrap_around: false },
        ),
        // fullscreen
        ("fullscreen", Command::Fullscreen { mode: OnOffToggle::Toggle, window_id: None, no_outer_gaps: false, fail_if_noop: false }),
        (
            "fullscreen --window-id 5 --no-outer-gaps",
            Command::Fullscreen { mode: OnOffToggle::Toggle, window_id: Some(5), no_outer_gaps: true, fail_if_noop: false },
        ),
        (
            "fullscreen on --window-id 5 --no-outer-gaps --fail-if-noop",
            Command::Fullscreen { mode: OnOffToggle::On, window_id: Some(5), no_outer_gaps: true, fail_if_noop: true },
        ),
        (
            "fullscreen off --fail-if-noop",
            Command::Fullscreen { mode: OnOffToggle::Off, window_id: None, no_outer_gaps: false, fail_if_noop: true },
        ),
        // join-with
        ("join-with left", Command::JoinWith { direction: Left, window_id: None }),
        ("join-with --window-id 9 up", Command::JoinWith { direction: Up, window_id: Some(9) }),
        // layout
        ("layout tiles horizontal vertical", layout(vec![L::Tiles, L::Horizontal, L::Vertical])),
        ("layout accordion horizontal vertical", layout(vec![L::Accordion, L::Horizontal, L::Vertical])),
        ("layout floating tiling", layout(vec![L::Floating, L::Tiling])),
        ("layout h_tiles v_tiles h_accordion v_accordion", layout(vec![L::HTiles, L::VTiles, L::HAccordion, L::VAccordion])),
        ("layout tiles accordion", layout(vec![L::Tiles, L::Accordion])),
        ("layout list h_list v_list", layout(vec![L::Tiles, L::HTiles, L::VTiles])),
        ("layout master_stack", layout(vec![L::MasterStack])),
        ("layout h_master_stack tiles", layout(vec![L::MasterStack, L::Tiles])),
        (
            "layout --window-id 1 horizontal vertical",
            Command::Layout { targets: vec![L::Horizontal, L::Vertical], window_id: Some(1), workspace: None, root: false, fail_if_noop: false },
        ),
        (
            "layout --workspace 2 --root v_tiles",
            Command::Layout { targets: vec![L::VTiles], window_id: None, workspace: Some(s("2")), root: true, fail_if_noop: false },
        ),
        (
            "layout --root --fail-if-noop h_accordion",
            Command::Layout { targets: vec![L::HAccordion], window_id: None, workspace: None, root: true, fail_if_noop: true },
        ),
        (
            "layout --root master_stack",
            Command::Layout { targets: vec![L::MasterStack], window_id: None, workspace: None, root: true, fail_if_noop: false },
        ),
        // list-apps
        ("list-apps", Command::ListApps { macos_native_hidden: None, output: out(None, false, false) }),
        (
            "list-apps --macos-native-hidden --format %{app-name} --json",
            Command::ListApps { macos_native_hidden: Some(true), output: out(Some("%{app-name}"), false, true) },
        ),
        ("list-apps --macos-native-hidden no --count", Command::ListApps { macos_native_hidden: Some(false), output: out(None, true, false) }),
        // list-exec-env-vars
        ("list-exec-env-vars", Command::ListExecEnvVars),
        // list-modes
        ("list-modes", Command::ListModes { current: false, count: false, json: false }),
        ("list-modes --current --json", Command::ListModes { current: true, count: false, json: true }),
        ("list-modes --count", Command::ListModes { current: false, count: true, json: false }),
        // list-monitors
        ("list-monitors", Command::ListMonitors { focused: None, mouse: None, output: out(None, false, false) }),
        (
            "list-monitors --focused --mouse no --format '%{monitor-id} %{monitor-name}' --json",
            Command::ListMonitors { focused: Some(true), mouse: Some(false), output: out(Some("%{monitor-id} %{monitor-name}"), false, true) },
        ),
        ("list-monitors --focused no --count", Command::ListMonitors { focused: Some(false), mouse: None, output: out(None, true, false) }),
        // list-windows
        (
            "list-windows --workspace focused",
            Command::ListWindows {
                focused: false,
                monitors: vec![],
                workspaces: vec![WorkspaceFilter::Focused],
                pid: None,
                app_bundle_id: None,
                output: out(None, false, false),
            },
        ),
        (
            "list-windows --monitor 1 mouse focused all --workspace visible A --pid 123 --app-bundle-id com.x --format %{window-id} --json",
            Command::ListWindows {
                focused: false,
                monitors: vec![MonitorFilter::Id(1), MonitorFilter::Mouse, MonitorFilter::Focused, MonitorFilter::All],
                workspaces: vec![WorkspaceFilter::Visible, WorkspaceFilter::Name(s("A"))],
                pid: Some(123),
                app_bundle_id: Some(s("com.x")),
                output: out(Some("%{window-id}"), false, true),
            },
        ),
        (
            "list-windows --monitor focused --app-id com.deprecated --count",
            Command::ListWindows {
                focused: false,
                monitors: vec![MonitorFilter::Focused],
                workspaces: vec![],
                pid: None,
                app_bundle_id: Some(s("com.deprecated")),
                output: out(None, true, false),
            },
        ),
        (
            "list-windows --all --format '%{window-id}%{right-padding} | %{app-name}'",
            Command::ListWindows {
                focused: false,
                monitors: vec![MonitorFilter::All],
                workspaces: vec![],
                pid: None,
                app_bundle_id: None,
                output: out(Some("%{window-id}%{right-padding} | %{app-name}"), false, false),
            },
        ),
        (
            "list-windows --focused --json",
            Command::ListWindows { focused: true, monitors: vec![], workspaces: vec![], pid: None, app_bundle_id: None, output: out(None, false, true) },
        ),
        // list-workspaces
        (
            "list-workspaces --monitor focused --visible no --empty --format %{workspace} --json",
            Command::ListWorkspaces {
                monitors: vec![MonitorFilter::Focused],
                visible: Some(false),
                empty: Some(true),
                focused: false,
                output: out(Some("%{workspace}"), false, true),
            },
        ),
        (
            "list-workspaces --monitor 1 2 --empty no",
            Command::ListWorkspaces {
                monitors: vec![MonitorFilter::Id(1), MonitorFilter::Id(2)],
                visible: None,
                empty: Some(false),
                focused: false,
                output: out(None, false, false),
            },
        ),
        (
            "list-workspaces --all --count",
            Command::ListWorkspaces { monitors: vec![MonitorFilter::All], visible: None, empty: None, focused: false, output: out(None, true, false) },
        ),
        (
            "list-workspaces --focused",
            Command::ListWorkspaces { monitors: vec![MonitorFilter::Focused], visible: Some(true), empty: None, focused: true, output: out(None, false, false) },
        ),
        // macos-native-fullscreen
        ("macos-native-fullscreen", Command::MacosNativeFullscreen { mode: OnOffToggle::Toggle, window_id: None, fail_if_noop: false }),
        (
            "macos-native-fullscreen --window-id 3 --fail-if-noop on",
            Command::MacosNativeFullscreen { mode: OnOffToggle::On, window_id: Some(3), fail_if_noop: true },
        ),
        ("macos-native-fullscreen --fail-if-noop off", Command::MacosNativeFullscreen { mode: OnOffToggle::Off, window_id: None, fail_if_noop: true }),
        // macos-native-minimize
        ("macos-native-minimize", Command::MacosNativeMinimize { window_id: None }),
        ("macos-native-minimize --window-id 8", Command::MacosNativeMinimize { window_id: Some(8) }),
        // mode
        ("mode service", Command::Mode { name: s("service") }),
        ("mode -- --weird", Command::Mode { name: s("--weird") }),
        // move (+ deprecated move-through)
        ("move left", mv(Left)),
        ("move-through right", mv(Right)),
        (
            "move --window-id 1 --boundaries all-monitors-outer-frame --boundaries-action fail --fail-if-fullscreen --fail-if-macos-native-fullscreen up",
            Command::Move {
                direction: Up,
                window_id: Some(1),
                boundaries: Boundaries::AllMonitorsOuterFrame,
                boundaries_action: MoveBoundariesAction::Fail,
                fail_if_fullscreen: true,
                fail_if_macos_native_fullscreen: true,
            },
        ),
        (
            "move --boundaries-action stop down",
            Command::Move {
                direction: Down,
                window_id: None,
                boundaries: Boundaries::Workspace,
                boundaries_action: MoveBoundariesAction::Stop,
                fail_if_fullscreen: false,
                fail_if_macos_native_fullscreen: false,
            },
        ),
        // move-mouse
        ("move-mouse monitor-lazy-center", Command::MoveMouse { position: MousePosition::MonitorLazyCenter, fail_if_noop: false }),
        ("move-mouse monitor-force-center", Command::MoveMouse { position: MousePosition::MonitorForceCenter, fail_if_noop: false }),
        ("move-mouse --fail-if-noop window-lazy-center", Command::MoveMouse { position: MousePosition::WindowLazyCenter, fail_if_noop: true }),
        ("move-mouse window-force-center", Command::MoveMouse { position: MousePosition::WindowForceCenter, fail_if_noop: false }),
        // move-node-to-monitor
        ("move-node-to-monitor left", mnm(MonitorTarget::Direction(Left))),
        (
            "move-node-to-monitor --window-id 2 --focus-follows-window --wrap-around next",
            Command::MoveNodeToMonitor {
                target: MonitorTarget::NextPrev(NextPrev::Next),
                window_id: Some(2),
                focus_follows_window: true,
                wrap_around: true,
                fail_if_noop: false,
            },
        ),
        (
            "move-node-to-monitor --fail-if-noop -- main 2",
            Command::MoveNodeToMonitor {
                target: MonitorTarget::Patterns(vec![MonitorPattern::Main, MonitorPattern::Number(2)]),
                window_id: None,
                focus_follows_window: false,
                wrap_around: false,
                fail_if_noop: true,
            },
        ),
        // move-node-to-workspace
        ("move-node-to-workspace A", mnw(name("A"))),
        ("move-node-to-workspace next", mnw(WorkspaceTarget::NextPrev(NextPrev::Next))),
        (
            "move-node-to-workspace --focus-follows-window --wrap-around --stdin prev",
            Command::MoveNodeToWorkspace {
                target: WorkspaceTarget::NextPrev(NextPrev::Prev),
                window_id: None,
                focus_follows_window: true,
                wrap_around: true,
                fail_if_noop: false,
                stdin: true,
            },
        ),
        ("move-node-to-workspace --no-stdin next", mnw(WorkspaceTarget::NextPrev(NextPrev::Next))),
        (
            "move-node-to-workspace --focus-follows-window --fail-if-noop --window-id 4 -- 1",
            Command::MoveNodeToWorkspace {
                target: name("1"),
                window_id: Some(4),
                focus_follows_window: true,
                wrap_around: false,
                fail_if_noop: true,
                stdin: false,
            },
        ),
        // move-workspace-to-monitor (+ deprecated move-workspace-to-display)
        (
            "move-workspace-to-monitor --wrap-around next",
            Command::MoveWorkspaceToMonitor { workspace: None, target: MonitorTarget::NextPrev(NextPrev::Next), wrap_around: true },
        ),
        (
            "move-workspace-to-monitor --workspace A --wrap-around left",
            Command::MoveWorkspaceToMonitor { workspace: Some(s("A")), target: MonitorTarget::Direction(Left), wrap_around: true },
        ),
        (
            "move-workspace-to-monitor --workspace A -- secondary main",
            Command::MoveWorkspaceToMonitor {
                workspace: Some(s("A")),
                target: MonitorTarget::Patterns(vec![MonitorPattern::Secondary, MonitorPattern::Main]),
                wrap_around: false,
            },
        ),
        (
            "move-workspace-to-display prev",
            Command::MoveWorkspaceToMonitor { workspace: None, target: MonitorTarget::NextPrev(NextPrev::Prev), wrap_around: false },
        ),
        // reload-config
        ("reload-config", Command::ReloadConfig { no_gui: false, dry_run: false, warnings_as_errors: false }),
        (
            "reload-config --no-gui --dry-run --warnings-as-errors",
            Command::ReloadConfig { no_gui: true, dry_run: true, warnings_as_errors: true },
        ),
        // resize
        ("resize smart -50", Command::Resize { dimension: ResizeDimension::Smart, amount: ResizeAmount::Subtract(50.0), window_id: None }),
        ("resize smart +50", Command::Resize { dimension: ResizeDimension::Smart, amount: ResizeAmount::Add(50.0), window_id: None }),
        (
            "resize --window-id 3 smart-opposite 10",
            Command::Resize { dimension: ResizeDimension::SmartOpposite, amount: ResizeAmount::Set(10.0), window_id: Some(3) },
        ),
        ("resize width 100", Command::Resize { dimension: ResizeDimension::Width, amount: ResizeAmount::Set(100.0), window_id: None }),
        ("resize height -10", Command::Resize { dimension: ResizeDimension::Height, amount: ResizeAmount::Subtract(10.0), window_id: None }),
        // run-callback
        (
            "run-callback on-window-detected",
            Command::RunCallback(CallbackName::OnWindowDetected { for_every_window: false, window_id: None }),
        ),
        (
            "run-callback --for-every-window on-window-detected",
            Command::RunCallback(CallbackName::OnWindowDetected { for_every_window: true, window_id: None }),
        ),
        (
            "run-callback --window-id 9 on-window-detected",
            Command::RunCallback(CallbackName::OnWindowDetected { for_every_window: false, window_id: Some(9) }),
        ),
        ("run-callback on-focus-changed", Command::RunCallback(CallbackName::OnFocusChanged)),
        ("run-callback on-focused-monitor-changed", Command::RunCallback(CallbackName::OnFocusedMonitorChanged)),
        // split
        ("split horizontal", Command::Split { arg: SplitArg::Horizontal, window_id: None }),
        ("split vertical", Command::Split { arg: SplitArg::Vertical, window_id: None }),
        ("split --window-id 2 opposite", Command::Split { arg: SplitArg::Opposite, window_id: Some(2) }),
        // subscribe
        (
            "subscribe --all",
            Command::Subscribe { all: true, no_send_initial: false, events: SubscribeEvent::ALL.to_vec() },
        ),
        (
            "subscribe --no-send-initial focus-changed mode-changed binding-triggered",
            Command::Subscribe {
                all: false,
                no_send_initial: true,
                events: vec![SubscribeEvent::FocusChanged, SubscribeEvent::ModeChanged, SubscribeEvent::BindingTriggered],
            },
        ),
        (
            "subscribe focused-monitor-changed focused-workspace-changed window-detected",
            Command::Subscribe {
                all: false,
                no_send_initial: false,
                events: vec![
                    SubscribeEvent::FocusedMonitorChanged,
                    SubscribeEvent::FocusedWorkspaceChanged,
                    SubscribeEvent::WindowDetected,
                ],
            },
        ),
        // summon-workspace
        ("summon-workspace A", Command::SummonWorkspace { name: s("A"), fail_if_noop: false }),
        ("summon-workspace --fail-if-noop -- 3", Command::SummonWorkspace { name: s("3"), fail_if_noop: true }),
        // swap
        (
            "swap dfs-next --wrap-around",
            Command::Swap { target: SwapTarget::Dfs(DfsDirection::DfsNext), window_id: None, swap_focus: false, wrap_around: true },
        ),
        (
            "swap --window-id 1 --swap-focus left",
            Command::Swap { target: SwapTarget::Direction(Left), window_id: Some(1), swap_focus: true, wrap_around: false },
        ),
        ("swap dfs-prev", Command::Swap { target: SwapTarget::Dfs(DfsDirection::DfsPrev), window_id: None, swap_focus: false, wrap_around: false }),
        // test / test-not
        (
            "test %{app-bundle-id} = com.google.Chrome",
            Command::Test { negate: false, lhs: s("%{app-bundle-id}"), regex: false, rhs: s("com.google.Chrome") },
        ),
        ("test %{app-name} ~= chrome", Command::Test { negate: false, lhs: s("%{app-name}"), regex: true, rhs: s("chrome") }),
        ("test-not %{window-layout} = floating", Command::Test { negate: true, lhs: s("%{window-layout}"), regex: false, rhs: s("floating") }),
        ("test-not %{workspace} ~= '^[0-9]$'", Command::Test { negate: true, lhs: s("%{workspace}"), regex: true, rhs: s("^[0-9]$") }),
        // trigger-binding
        ("trigger-binding --mode main alt-tab", Command::TriggerBinding { mode: s("main"), binding: s("alt-tab") }),
        ("trigger-binding --mode service -- esc", Command::TriggerBinding { mode: s("service"), binding: s("esc") }),
        // volume
        ("volume up", Command::Volume { action: VolumeAction::Up, no_gui: false }),
        ("volume down --no-gui", Command::Volume { action: VolumeAction::Down, no_gui: true }),
        ("volume mute-toggle", Command::Volume { action: VolumeAction::MuteToggle, no_gui: false }),
        ("volume mute-on", Command::Volume { action: VolumeAction::MuteOn, no_gui: false }),
        ("volume mute-off --no-gui", Command::Volume { action: VolumeAction::MuteOff, no_gui: true }),
        ("volume set 50", Command::Volume { action: VolumeAction::Set(50), no_gui: false }),
        ("volume set 0 --no-gui", Command::Volume { action: VolumeAction::Set(0), no_gui: true }),
        // workspace
        ("workspace 1", ws(name("1"))),
        (
            "workspace --auto-back-and-forth A",
            Command::Workspace { target: name("A"), auto_back_and_forth: true, fail_if_noop: false, wrap_around: false, stdin: false },
        ),
        (
            "workspace --fail-if-noop -- B",
            Command::Workspace { target: name("B"), auto_back_and_forth: false, fail_if_noop: true, wrap_around: false, stdin: false },
        ),
        (
            "workspace --wrap-around next",
            Command::Workspace { target: WorkspaceTarget::NextPrev(NextPrev::Next), auto_back_and_forth: false, fail_if_noop: false, wrap_around: true, stdin: false },
        ),
        (
            "workspace --wrap-around --stdin prev",
            Command::Workspace { target: WorkspaceTarget::NextPrev(NextPrev::Prev), auto_back_and_forth: false, fail_if_noop: false, wrap_around: true, stdin: true },
        ),
        ("workspace --no-stdin next", ws(WorkspaceTarget::NextPrev(NextPrev::Next))),
        // workspace-back-and-forth
        ("workspace-back-and-forth", Command::WorkspaceBackAndForth),
        // layout-preset (windoz-only)
        ("layout-preset --cycle", Command::LayoutPreset { arg: LayoutPresetArg::Cycle, workspace: None }),
        ("layout-preset --forget", Command::LayoutPreset { arg: LayoutPresetArg::Forget, workspace: None }),
        ("layout-preset custom", Command::LayoutPreset { arg: LayoutPresetArg::Name(s("custom")), workspace: None }),
        (
            "layout-preset --workspace 3 fullscreen",
            Command::LayoutPreset { arg: LayoutPresetArg::Name(s("fullscreen")), workspace: Some(s("3")) },
        ),
        ("layout-preset --forget --workspace A", Command::LayoutPreset { arg: LayoutPresetArg::Forget, workspace: Some(s("A")) }),
        // exec-and-forget: the raw rest of the string
        (
            "exec-and-forget open -n /System/Applications/Utilities/Terminal.app",
            Command::ExecAndForget { script: s("open -n /System/Applications/Utilities/Terminal.app") },
        ),
        (
            "exec-and-forget echo 'a  b' && say \"hi\"; ls | wc",
            Command::ExecAndForget { script: s("echo 'a  b' && say \"hi\"; ls | wc") },
        ),
        // eval
        (
            // The eval man page example omits echo's mandatory `--`, which 0.21.3 rejects.
            "eval 'echo -- a b c | workspace --wrap-around --stdin next'",
            Command::Eval { stdin: false, expr: Some(s("echo -- a b c | workspace --wrap-around --stdin next")) },
        ),
    ];
    for (src, expected) in cases {
        // eval is CLI-only syntax; compound strings in config come back as Eval too, but an
        // explicit `eval` is rejected by parse_command_string (nested eval), so use argv there.
        let got = if src.starts_with("eval ") {
            parse_args(&split_words(src).unwrap()).unwrap_or_else(|e| panic!("'{src}': {e}"))
        } else {
            ok(src)
        };
        assert_eq!(got, expected, "input: {src}");
        // argv form parses identically (except exec-and-forget, whose argv form joins words)
        if !src.starts_with("exec-and-forget") {
            let argv = split_words(src).unwrap();
            assert_eq!(parse_args(&argv).unwrap(), expected, "argv form of: {src}");
        }
    }
}

#[test]
fn exec_and_forget_argv_joins_words() {
    let argv: Vec<String> = ["exec-and-forget", "open", "-a", "Safari"]
        .iter()
        .map(|x| s(x))
        .collect();
    assert_eq!(
        parse_args(&argv).unwrap(),
        Command::ExecAndForget {
            script: s("open -a Safari")
        }
    );
    assert_eq!(
        ok("  exec-and-forget   x  "),
        Command::ExecAndForget { script: s("  x  ") }
    );
}

#[test]
fn compound_strings_become_eval() {
    assert_eq!(
        ok("move-node-to-workspace 1; workspace 1"),
        Command::Eval {
            stdin: false,
            expr: Some(s("move-node-to-workspace 1; workspace 1"))
        }
    );
    assert_eq!(
        ok("list-workspaces --monitor focused --empty no | workspace --stdin next"),
        Command::Eval {
            stdin: false,
            expr: Some(s(
                "list-workspaces --monitor focused --empty no | workspace --stdin next"
            ))
        }
    );
}

#[test]
fn error_cases() {
    // (input, exact message)
    let cases: Vec<(&str, &str)> = vec![
        ("", "Can't parse empty string command"),
        ("foo", "Unrecognized subcommand 'foo'"),
        ("false foo", "ERROR: Unknown argument 'foo'"),
        ("true foo", "ERROR: Unknown argument 'foo'"),
        ("close --foo", "ERROR: Unknown flag '--foo'"),
        ("close --window-id", "ERROR: '--window-id' must be followed by '<window-id>'"),
        ("close --window-id abc", "ERROR: Failed to parse 'abc' CLI argument: Can't convert 'abc' to UInt32"),
        ("echo", "ERROR: Argument '--' is mandatory\nERROR: Argument '<string>' is mandatory"),
        ("echo --", "ERROR: Argument '<string>' is mandatory"),
        ("echo foo", "ERROR: Expected: --. Got: 'foo'"),
        ("echo --stderr foo", "ERROR: Expected: --. Got: 'foo'"),
        (
            "echo -- %{foo}",
            "ERROR: Can't parse 'foo'.\n       Possible values: (window-id|window-is-fullscreen|window-title|window-layout|window-parent-container-layout|workspace|workspace-is-focused|workspace-is-visible|workspace-root-container-layout|app-bundle-id|app-name|app-pid|app-exec-path|app-bundle-path|monitor-id|monitor-appkit-nsscreen-screens-id|monitor-name|monitor-is-main|right-padding|newline|tab)",
        ),
        ("enable", "ERROR: Argument '(on|off|toggle)' is mandatory"),
        ("enable maybe", "ERROR: Can't parse 'maybe'.\n       Possible values: (on|off|toggle)"),
        ("enable toggle --fail-if-noop", "--fail-if-noop is incompatible with 'toggle' argument"),
        ("config", "Mandatory flag is not specified (--get|--major-keys|--all-keys|--config-path)"),
        ("config --keys", "Mandatory flag is not specified (--get|--major-keys|--all-keys|--config-path)"),
        ("config --major-keys --keys", "--keys flag requires --get flag"),
        ("config --major-keys --json", "--json flag requires --get flag"),
        ("config --major-keys --all-keys", "Conflicting flags are specified: --major-keys, --all-keys"),
        ("focus", "Mandatory argument is missing. (left|down|up|right|dfs-next|dfs-prev), --window-id or --dfs-index is required"),
        ("focus --boundaries workspace --boundaries workspace left", "ERROR: Duplicated option '--boundaries'"),
        ("focus --window-id 42 --ignore-floating", "--window-id is incompatible with other options"),
        ("focus --window-id 42 --wrap-around", "--window-id is incompatible with other options"),
        ("focus --dfs-index 1 left", "--dfs-index is incompatible with other options"),
        ("focus --boundaries all-monitors-outer-frame dfs-next", "(dfs-next|dfs-prev) only supports --boundaries workspace"),
        (
            "focus left --boundaries-action wrap-around-the-workspace --wrap-around",
            "ERROR: Conflicting options: --boundaries-action, --wrap-around",
        ),
        (
            "focus dfs-next --fail-if-fullscreen",
            "--fail-if-fullscreen/--fail-if-macos-native-fullscreen require using (left|down|up|right) argument",
        ),
        ("focus --fail-if-macos-native-fullscreen --window-id 42", "--window-id is incompatible with other options"),
        ("focus --boundaries-action wrap-around-all-monitors left", "workspace and wrap-around-all-monitors is an invalid combination of values"),
        (
            "focus diagonal",
            "ERROR: Can't parse 'diagonal'.\n       Possible values: (left|down|up|right|dfs-next|dfs-prev)",
        ),
        ("focus-monitor --wrap-around main", "--wrap-around is incompatible with <monitor-pattern> argument"),
        ("focus-monitor --", "ERROR: Argument '(left|down|up|right|next|prev|<monitor-pattern>)' is mandatory"),
        ("focus-monitor 0", "ERROR: Monitor sequence numbers uses 1-based indexing. Values less than 1 are illegal"),
        ("fullscreen off --no-outer-gaps", "--no-outer-gaps is incompatible with 'off' argument"),
        ("fullscreen --fail-if-noop", "--fail-if-noop requires 'on' or 'off' argument"),
        ("fullscreen sideways", "ERROR: Can't parse 'sideways'. Possible values: on|off"),
        ("join-with", "ERROR: Argument '(left|down|up|right)' is mandatory"),
        ("layout --root accordion tiling", "layout command: --root and tiling|floating are incompatible"),
        ("layout --workspace 2 tiles", "--workspace flag requires using an explicit --root flag"),
        ("layout --workspace 2 --window-id 2 tiles", "ERROR: Conflicting options: --window-id, --workspace"),
        ("layout --fail-if-noop accordion tiling", "--fail-if-noop allows only one <target-layout> argument"),
        ("layout tiles --root horizontal", "ERROR: Unknown argument 'horizontal'"),
        ("layout-preset", "Mandatory argument is missing. <preset-name>, --cycle or --forget is required"),
        ("layout-preset --cycle custom", "<preset-name>, --cycle and --forget are mutually exclusive"),
        ("layout-preset --cycle --forget", "<preset-name>, --cycle and --forget are mutually exclusive"),
        ("layout-preset a b", "ERROR: Unknown argument 'b'"),
        ("list-apps --format %{app-bundle-id} --count", "ERROR: Conflicting options: --count, --format"),
        ("list-modes --json --count", "ERROR: Conflicting options: --count, --json"),
        ("list-modes --current --count", "ERROR: Conflicting options: --count, --current"),
        ("list-monitors --format %{monitor-id} --count", "ERROR: Conflicting options: --count, --format"),
        ("list-windows --pid 1", "Mandatory option is not specified (--focused|--all|--monitor|--workspace)"),
        ("list-windows --pid 1 --focused", "--focused conflicts with other \"filtering\" flags"),
        ("list-windows --pid 1 --all", "--all conflicts with \"filtering\" flags. Please use '--monitor all' instead of '--all' alias"),
        ("list-windows --all --workspace M", "ERROR: Conflicting options: --all, --workspace"),
        ("list-windows --all --focused", "ERROR: Conflicting options: --all, --focused"),
        ("list-windows --all --count --format %{window-title}", "ERROR: Conflicting options: --count, --format"),
        ("list-windows --all --count --json", "ERROR: Conflicting options: --count, --json"),
        ("list-windows --all --format '%{right-padding}' --json", "%{right-padding} interpolation variable is not allowed when --json is used"),
        (
            "list-windows --all --format '%{window-title} |' --json",
            "Only interpolation variables and spaces are allowed in '--format' when '--json' is used",
        ),
        ("list-windows --monitor", "ERROR: <monitor>... is mandatory"),
        ("list-windows --monitor left", "ERROR: Can't parse monitor ID 'left'. <monitor> possible values: (<monitor-id>|focused|mouse|all)"),
        ("list-workspaces --all --format %{workspace} --count", "ERROR: Conflicting options: --count, --format"),
        ("list-workspaces --empty", "Mandatory option is not specified (--all|--focused|--monitor)"),
        ("list-workspaces --all --focused --monitor mouse", "ERROR: Conflicting options: --all, --focused, --monitor"),
        ("list-workspaces --all --visible", "--all conflicts with any other \"filtering\" options"),
        ("list-workspaces --focused --empty", "--focused conflicts with all other \"filtering\" options"),
        ("macos-native-fullscreen --fail-if-noop", "--fail-if-noop requires 'on' or 'off' argument"),
        ("mode", "ERROR: Argument '<binding-mode>' is mandatory"),
        ("mode --", "ERROR: Argument '<binding-mode>' is mandatory"),
        ("move", "ERROR: Argument '(left|down|up|right)' is mandatory"),
        (
            "move --boundaries-action wrap-around-the-workspace left",
            "ERROR: Failed to parse 'wrap-around-the-workspace' CLI argument: Can't parse 'wrap-around-the-workspace'.\n       Possible values: (stop|fail|create-implicit-container)",
        ),
        ("move-mouse --fail-if-noop window-force-center", "--fail-if-noop is only compatible with window-lazy-center or monitor-lazy-center"),
        ("move-node-to-monitor --fail-if-noop next", "--fail-if-noop is incompatible with (left|down|up|right|next|prev)"),
        ("move-node-to-monitor --fail-if-noop left", "--fail-if-noop is incompatible with (left|down|up|right|next|prev)"),
        ("move-node-to-monitor --wrap-around main", "--wrap-around is incompatible with <monitor-pattern> argument"),
        ("move-node-to-monitor --", "ERROR: Argument '(left|down|up|right|next|prev|<monitor-pattern>)' is mandatory"),
        ("move-node-to-workspace --fail-if-noop next", "--fail-if-noop is incompatible with (next|prev)"),
        ("move-node-to-workspace --stdin foo", "--stdin and --no-stdin require using (next|prev) argument"),
        ("move-node-to-workspace --wrap-around foo", "--wrap-around requires using (next|prev) argument"),
        ("move-node-to-workspace --window-id 1 next", "--window-id is incompatible with (next|prev)"),
        ("move-node-to-workspace --stdin --no-stdin next", "ERROR: Conflicting options: --no-stdin, --stdin"),
        ("move-node-to-workspace -- prev", "ERROR: 'prev' is a reserved workspace name"),
        ("move-node-to-workspace --", "ERROR: Argument '(<workspace-name>|next|prev)' is mandatory"),
        ("move-workspace-to-monitor --wrap-around main", "--wrap-around is incompatible with <monitor-pattern> argument"),
        ("move-workspace-to-monitor --", "ERROR: Argument '(left|down|up|right|next|prev|<monitor-pattern>)' is mandatory"),
        ("resize s 10", "ERROR: Can't parse 's'.\n       Possible values: (width|height|smart|smart-opposite)"),
        ("resize smart foo", "ERROR: <number> argument must be a number"),
        ("resize smart", "ERROR: Argument '[+|-]<number>' is mandatory"),
        ("run-callback", "ERROR: Argument '<callback>' is mandatory"),
        (
            "run-callback bogus",
            "ERROR: Can't parse 'bogus'.\n       Possible values: (on-window-detected|on-focus-changed|on-focused-monitor-changed)",
        ),
        ("run-callback --for-every-window --window-id 1 on-window-detected", "ERROR: Conflicting options: --for-every-window, --window-id"),
        ("run-callback --for-every-window on-focus-changed", "--for-every-window is only allowed with 'on-window-detected'"),
        ("run-callback --window-id 1 on-focused-monitor-changed", "--window-id is only allowed with 'on-window-detected'"),
        ("split diagonal", "ERROR: Can't parse 'diagonal'.\n       Possible values: (horizontal|vertical|opposite)"),
        (
            "subscribe unknown-event",
            "ERROR: Can't parse 'unknown-event'.\n       Possible values: (focus-changed|focused-monitor-changed|focused-workspace-changed|mode-changed|window-detected|binding-triggered)",
        ),
        ("subscribe focus-changed focus-changed", "ERROR: Duplicate event 'focus-changed'"),
        ("subscribe", "Either --all or at least one <event> must be specified"),
        ("subscribe --all focus-changed", "--all conflicts with specifying individual events"),
        ("summon-workspace", "ERROR: Argument '<workspace>' is mandatory"),
        ("summon-workspace --", "ERROR: Argument '<workspace>' is mandatory"),
        ("summon-workspace -- --fail-if-noop", "ERROR: Workspace names starting with dash are disallowed"),
        ("swap", "ERROR: Argument '(left|down|up|right|dfs-next|dfs-prev)' is mandatory"),
        (
            "test %{foo} = foo",
            "ERROR: Can't parse 'foo'.\n       Possible values: (window-id|window-is-fullscreen|window-title|window-layout|window-parent-container-layout|workspace|workspace-is-focused|workspace-is-visible|workspace-root-container-layout|app-bundle-id|app-name|app-pid|app-exec-path|app-bundle-path|monitor-id|monitor-appkit-nsscreen-screens-id|monitor-name|monitor-is-main)",
        ),
        ("test foo = foo", "ERROR: Left hand side must be a single interpolation variable"),
        ("test foo%{app-bundle-id} = foo", "ERROR: Left hand side must be a single interpolation variable"),
        (
            "test",
            "ERROR: Argument '<lhs>' is mandatory\nERROR: Argument '<operator>' is mandatory\nERROR: Argument '<rhs>' is mandatory",
        ),
        (
            "test foo = %{app-bundle-id}",
            "ERROR: Left hand side must be a single interpolation variable\nERROR: Right hand side doesn't allow interpolation variables",
        ),
        ("test %{app-bundle-id} = %{app-bundle-id}", "ERROR: Right hand side doesn't allow interpolation variables"),
        ("test %{app-name} == x", "ERROR: Can't parse '=='.\n       Possible values: (=|~=)"),
        ("trigger-binding foo", "--mode flag is mandatory"),
        ("trigger-binding", "ERROR: Argument '<binding>' is mandatory"),
        ("trigger-binding --mode main --", "ERROR: Argument '<binding>' is mandatory"),
        ("volume", "ERROR: Argument '(up|down|mute-toggle|mute-on|mute-off|set)' is mandatory"),
        ("volume set", "ERROR: set argument must be followed by <number>"),
        ("volume set 101", "ERROR: 101 must be in range from 0 to 100"),
        ("volume set loud", "ERROR: Can't parse number 'loud'"),
        ("volume louder", "ERROR: Unknown argument 'louder'. Possible values: (up|down|mute-toggle|mute-on|mute-off|set)"),
        ("workspace", "ERROR: Argument '(<workspace-name>|next|prev)' is mandatory"),
        ("workspace --wrap-around A", "--wrap-around requires using (next|prev) argument"),
        ("workspace --auto-back-and-forth next", "--auto-back-and-forth is incompatible with (next|prev)"),
        ("workspace --fail-if-noop next", "--fail-if-noop is incompatible with (next|prev)"),
        ("workspace --fail-if-noop --auto-back-and-forth A", "--fail-if-noop is incompatible with --auto-back-and-forth"),
        ("workspace --stdin A", "--stdin and --no-stdin require using (next|prev) argument"),
        ("workspace focused", "ERROR: 'focused' is a reserved workspace name"),
        ("workspace _x", "ERROR: Workspace names starting with underscore are reserved for future use"),
        ("workspace a,b", "ERROR: Workspace names are not allowed to contain comma"),
        ("workspace 'a b'", "ERROR: Whitespace characters are forbidden in workspace names"),
        ("eval 'workspace 1'", "Illegal eval (Tip: nested evals are forbidden)"),
        ("workspace 'unclosed", "Unclosed single quote"),
        ("workspace 1 &&", "Expected at least one word. Got: 'End of input'"),
        ("(workspace 1", "Expected ')'. Got: 'End of input'"),
        ("workspace 1)", "Unexpected token ')'"),
    ];
    for (src, expected) in cases {
        let e = err(src);
        assert_eq!(e.message, expected, "input: {src}");
    }
}

#[test]
fn errors_carry_usage() {
    let e = err("workspace");
    assert_eq!(e.usage.as_deref(), usage(Some("workspace")).as_deref());
    assert!(e.to_string().contains("USAGE: workspace [-h|--help]"));
    let e = err("move-through");
    assert!(e.usage.unwrap().starts_with("USAGE: move [-h|--help]"));
    assert_eq!(err("nope").usage, None);
}

#[test]
fn eval_cli_form() {
    let argv = |v: &[&str]| v.iter().map(|x| s(x)).collect::<Vec<_>>();
    assert_eq!(
        parse_args(&argv(&["eval", "--stdin", "--", "workspace --stdin next"])).unwrap(),
        Command::Eval {
            stdin: true,
            expr: Some(s("workspace --stdin next"))
        }
    );
    assert_eq!(
        parse_args(&argv(&["eval"])).unwrap_err().message,
        "ERROR: Argument '<aerospace-shell-expr>' is mandatory"
    );
    assert_eq!(
        parse_args(&argv(&["eval", "--"])).unwrap_err().message,
        "ERROR: Argument '<aerospace-shell-expr>' is mandatory"
    );
    assert_eq!(
        parse_args(&argv(&["eval", "eval true"]))
            .unwrap_err()
            .message,
        "Illegal eval (Tip: nested evals are forbidden)"
    );
    assert_eq!(
        parse_args(&argv(&["exec-and-forget"])).unwrap_err().message,
        "ERROR: Argument '<bash-script>' is mandatory"
    );
}

#[test]
fn split_words_quoting() {
    let w = |x: &str| split_words(x).unwrap();
    assert_eq!(w("a b  c"), vec!["a", "b", "c"]);
    assert_eq!(w("a 'b c' \"d e\""), vec!["a", "b c", "d e"]);
    assert_eq!(w(r#"a\ b c\"d"#), vec!["a b", "c\"d"]);
    assert_eq!(w(r#""x\"y\\z\n""#), vec!["x\"y\\z\\n"]);
    assert_eq!(w("'it''s'"), vec!["its"]);
    assert_eq!(w("--format='%{a} %{b}'"), vec!["--format=%{a} %{b}"]);
    assert_eq!(w("''"), vec![""]);
    assert_eq!(w("a;b|c"), vec!["a;b|c"]);
    assert_eq!(w("line1 \\\nline2"), vec!["line1", "line2"]);
    assert!(split_words("'oops").is_err());
    assert!(split_words("\"oops").is_err());
    assert!(split_words("oops\\").is_err());
}

#[test]
fn help_detection_and_usage() {
    let argv = |v: &[&str]| v.iter().map(|x| s(x)).collect::<Vec<_>>();
    assert!(is_help_request(&[]));
    assert!(is_help_request(&argv(&["--help"])));
    assert!(is_help_request(&argv(&["-h"])));
    assert!(is_help_request(&argv(&["workspace", "--help"])));
    assert!(is_help_request(&argv(&["list-windows", "--all", "-h"])));
    assert!(!is_help_request(&argv(&["echo", "--", "-h"])));
    assert!(!is_help_request(&argv(&["workspace", "1"])));
    assert!(!is_help_request(&argv(&["exec-and-forget", "ls", "-h"])));

    let top = usage(None).unwrap();
    assert!(top.starts_with("USAGE: windoz [-h|--help] [-v|--version] <subcommand> [<args>...]"));
    assert!(!top.to_lowercase().contains("aerospace"));
    assert!(top.contains("  layout-preset"));
    assert!(top.contains("  workspace-back-and-forth        Switch between"));
    for name in COMMAND_NAMES {
        assert!(
            usage(Some(name)).is_some_and(|u| u.starts_with("USAGE: ")),
            "usage for {name}"
        );
    }
    assert_eq!(usage(Some("nope")), None);
    // Every top-level subcommand is parseable (names match the manifest).
    for line in top
        .lines()
        .skip_while(|l| !l.starts_with("SUBCOMMANDS"))
        .skip(1)
    {
        let name = line.split_whitespace().next().unwrap();
        assert!(COMMAND_NAMES.contains(&name), "{name}");
    }
    let e = parse_args(&argv(&["workspace", "--help"])).unwrap_err();
    assert!(e.usage.is_some());
}

#[test]
fn shared_value_parsers() {
    assert_eq!(parse_monitor_pattern("main"), Ok(MonitorPattern::Main));
    assert_eq!(
        parse_monitor_pattern("secondary"),
        Ok(MonitorPattern::Secondary)
    );
    assert_eq!(parse_monitor_pattern("3"), Ok(MonitorPattern::Number(3)));
    assert_eq!(
        parse_monitor_pattern("^built-in"),
        Ok(MonitorPattern::Regex(s("^built-in")))
    );
    assert!(parse_monitor_pattern("0").is_err());
    assert!(parse_monitor_pattern("").is_err());
    assert!(parse_monitor_pattern("(").is_err());
    assert_eq!(parse_workspace_name("A"), Ok(s("A")));
    assert!(parse_workspace_name("next").is_err());
    assert!(parse_workspace_name("").is_err());
}
