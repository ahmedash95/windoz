# Contract change requests

Append: `## <date> <agent> -> <crate>` then what, why, and your workaround.


## 2026-10-21 command-config -> windoz-command, windoz-config (FYI: additive changes, no request)

Additions only, no renames/removals. Listed because new enum variants and struct fields can break
exhaustive `match`es and struct literals in other crates:

- `SubscribeEvent::BindingTriggered` (AeroSpace 0.21.3 `subscribe` event), plus `SubscribeEvent::ALL` and `name()`.
- `expr::Expr::Pipe(Vec<Expr>)`: AeroSpace's shell has `|` (e.g. `echo -- a b | workspace --stdin next`).
  Precedence follows AeroSpace, not POSIX: `|` > `&&` > `||` > `;`, so `a || b && c` = `a || (b && c)`.
- `Command::Eval { stdin, expr }`: like AeroSpace, `--stdin` forwards the CLI's stdin to the
  expression; `expr` is always `Some` (it's mandatory). Config command strings with `&&`/`||`/`|`/parens
  come back as `Eval { stdin: false, expr: Some(<string>) }`; `a; b` strings are flattened into
  separate commands.
- `windoz_config::WindowDetectedCallback.if_command: Option<Expr>`: AeroSpace 0.21.3's
  `if = 'test %{app-bundle-id} = com.foo'` matcher form.
- `windoz_config::Config.{key_mapping_preset, key_notation_to_key_code, layout_preset_definitions}`.
  `layout_presets` stays the `--cycle` list; `layout_preset_definitions` holds every preset that
  `layout-preset <name>` can address (built-ins + `[layout-preset.<name>]`). `Config::layout_preset(name)`.
- Helpers: `Config::fallback()`, `Gaps::zero()`, `ExecConfig: Default`, `LayoutPreset::builtins()`,
  `DEFAULT_CONFIG_TOML`, `keys::{kvk, QWERTY, describe_hotkey, ...}`, `windoz_command::{parse_workspace_name,
  parse_monitor_pattern, exec_and_forget_script, COMMAND_NAMES}`, `expr::{describe, join_args}`,
  `format::{Var::from_name, Template::default_list_*, Template::json_compatibility_error, pretty_json}`.

## 2026-10-21 core -> windoz-core (FYI: additive, no request)

- `Wm` gained read-only helpers: `focused_window`, `focused_workspace`, `window_workspace`,
  `visible_workspaces`, `workspace_tree_dump`, `mode`, `is_enabled`, `applied_frame`.
- `CommandOutput.stdout`/`stderr` are lines joined with `\n` and no trailing newline (AeroSpace's
  server does the same; its client adds the newline when printing).
- `Notice::PlacementLog` lines carry no timestamp (the core has no clock); the app should prefix
  `date '+%F %T'` like `restore.log`.
- `Notice::PersistState` is emitted whenever the JSON changes (can be every focus/frame change);
  the app is expected to debounce writes as the contract says.
- Config command arrays run as AeroSpace 0.21.3's `Shell.seq` (every command runs, last exit code
  wins), not stop-on-first-failure: `['join-with down', 'mode main']` must still return to main.
