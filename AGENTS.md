# windoz

AeroSpace-compatible tiling window manager for macOS in Rust + GPUI. Design: `PLAN.md`. Building and packaging: `docs/building.md`.

## Rules

- **Every new build is deployed and restarted.** After a change that affects the app, run `cargo xtask deploy`. It builds the release bundle, quits the running windoz (SIGTERM, so hidden windows come back first), replaces `/Applications/windoz.app` and relaunches it. The user tests the real installed app, not `dist/` or `target/`. Report what the deploy printed. If it says `ACTION NEEDED`, macOS dropped the Accessibility grant: tell the user to re-grant it.
- `cargo` isn't on the default PATH: `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`.
- Before deploying: `cargo test --workspace` and `cargo clippy --workspace --all-targets` must be clean.
- `WINDOZ_DRY_RUN=1` runs the full stack but only logs effects (no window moves, no hotkeys, no state written), for smoke tests that must not touch the user's windows.
- Git: commits are authored as `ahmedash95` (repo-local config). Push to `github.com/ahmedash95/windoz` only when asked.
- Releases (new version, DMG, tag): follow `.claude/skills/release/SKILL.md`.
