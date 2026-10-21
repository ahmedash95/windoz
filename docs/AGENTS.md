# Working rules for agents building windoz

Read `PLAN.md` first. It's the design: architecture, phases, built-in replacements for the scripts, acceptance checklist.

## Crate ownership

Only the owner edits a crate. Everyone may read everything.

| Crate | Owner | Depends on |
|---|---|---|
| `windoz-types` | lead (contract) | — |
| `windoz-ipc` | lead (contract, already implemented) | — |
| `windoz-command` | agent **command-config** | types |
| `windoz-config` | agent **command-config** | types, command |
| `windoz-tree` | agent **tree** | types |
| `windoz-core` | agent **core** | types, tree, command, config |
| `windoz-macos` | agent **macos** | types |
| `windoz-app`, `windoz-cli`, `xtask` | agent **app** | everything |

**Contracts.** Each crate's public types and function signatures, as they exist when you start, are a contract other agents code against. You may **add** public items freely. You may not rename, remove or change the signature of existing public items. If you believe a contract change is needed, append a request to `docs/coordination/requests.md` (who, what, why), work around it meanwhile, and mention it in your final report. Never edit a crate you don't own. If another crate is blocking you, write a request.

Dependencies are implemented in parallel, so calls into another agent's crate may hit `todo!()` for a while. Write your code and tests against the documented contract anyway. Before you finish, re-run your tests; if any are still blocked on another crate's `todo!()`, list them in your report.

## Build hygiene

- Rust toolchain: run `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"` first. `cargo` is not on the default PATH.
- **Always use your own target dir** to avoid lock contention: `export CARGO_TARGET_DIR=$PWD/target/<your-agent-name>`.
- Keep your crate compiling at all times (`cargo check -p <crate>`). Others build against it continuously. Make edits in steps that compile.
- Only build what you need (`-p <crate>`). Only the app agent builds `windoz-app` (GPUI is a heavy build).
- Formatting: run `cargo fmt -p <crate>` on your crates. Clippy clean (`cargo clippy -p <crate>`) where practical.
- No `unwrap()` on anything that can fail at runtime in non-test code (AX calls fail all the time). Use `tracing` for logs.
- **Do not `git commit`**, and don't touch git state at all. The lead handles version control.

## Live machine safety

This is the user's real workstation. **AeroSpace is running** and manages their windows.

- Never run the full windoz window manager live. Never quit, disable or reconfigure AeroSpace.
- Never move, resize, close, minimize or focus the user's existing windows. Platform smoke tests may only act on windows they create themselves (for example a TextEdit document opened by the test), and must close them afterwards. AeroSpace may re-tile your test window; account for that and read values back immediately.
- Global hotkeys in tests: only unused combos (for example `cmd-alt-ctrl-shift-f19`), unregistered right after.
- Don't install anything system-wide (no `/Applications`, no `~/Library/LaunchAgents`, no login items). Build artifacts stay under `target/` and `dist/`.

## References

- `docs/reference/aerospace-0.21.3/man/*.txt` is the command spec, and `default-config.toml` is the upstream default config.
- `fixtures/user-config/aerospace.toml` is the user's config: it must parse with zero errors. `fixtures/user-config/scripts/*.sh` describe the phase 6 built-in behaviour (layout presets, ghost windows, workspace memory, monitor setups, app placement).
- AeroSpace source (MIT): https://github.com/nikitabobko/AeroSpace. You may fetch files to port algorithms and app quirks (for example `Sources/AppBundle/tree/*`, `layout/*`, `model/*`, window heuristics in `MacWindow.swift`, `AxUiElementMock` …). Add `// Ported from AeroSpace (MIT), <file>` above closely ported logic.

## windoz-only config keys (phase 6), owned by command-config, consumed by core

```toml
# preset list and order for `layout-preset --cycle`
layout-presets = ['fullscreen', 'column', 'rows', 'custom']
# built-in presets: fullscreen (root h_accordion), column (h_tiles balanced), rows (v_tiles balanced),
# custom (= master-stack, main-ratio 0.6, keep-main-size-when-alone true). Override/define more:
[layout-preset.custom]
kind = 'master-stack'            # fullscreen | column | rows | master-stack
main-ratio = 0.6
keep-main-size-when-alone = true

remember-layout-presets = true          # per workspace, per monitor setup
ignore-offscreen-windows = true         # ghost windows (inactive tabs, other Spaces) don't tile
restore-workspaces-on-startup = true    # full tree + window→workspace memory
remember-monitor-setups = true          # workspace↔monitor map + visible workspaces per setup
show-mode-hud = false

[app-workspace-memory]
enabled = true
roaming-apps = []                       # bundle ids that stay where they open
```

New command: `layout-preset <name>|--cycle|--forget [--workspace <ws>]`.
