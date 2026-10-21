# Building, signing and packaging windoz

All tasks run through the `cargo xtask` alias (`.cargo/config.toml`). Output goes to `dist/`.

| Task | What it does |
|---|---|
| `cargo xtask bundle [--release]` | Builds `windoz-app` and the `windoz` CLI, assembles `dist/windoz.app` (Info.plist with `dev.windoz.app`, `LSUIElement`, generated icon, CLI at `Contents/MacOS/windoz`), signs it and runs `codesign --verify --deep --strict`. |
| `cargo xtask dmg` | Release bundle, then `dist/windoz-<version>.dmg` (compressed, read-only) with the app, an `Applications` link and a `README.txt`. |
| `cargo xtask install` | Release bundle, copied to `~/Applications/windoz.app`; symlinks `~/.local/bin/windoz` to the bundled CLI. |
| `cargo xtask create-dev-cert` | Creates the self-signed `windoz-dev` code-signing identity in the login keychain. |
| `cargo xtask icon` | Renders only `dist/windoz.icns`. |

## Keeping the Accessibility grant across rebuilds

macOS ties the Accessibility grant to the app's code signature. Ad-hoc signatures change on
every build, so without a stable identity you re-grant access after each rebuild.

Run this once:

```sh
cargo xtask create-dev-cert
```

It generates a 10-year self-signed certificate with the code-signing extended key usage
(`openssl`), imports it with its private key into `~/Library/Keychains/login.keychain-db` (only
`/usr/bin/codesign` may use the key), and trusts it for code signing in your user trust
settings. macOS asks for your password for that last step. From then on `bundle`, `dmg` and
`install` sign with `windoz-dev` automatically; without it they sign ad hoc and print a note.
Grant Accessibility once more after the first `windoz-dev`-signed build.

To remove it later: Keychain Access → login → My Certificates → delete `windoz-dev`.

## Notes

- The DMG isn't notarized, so Gatekeeper (`spctl`) rejects a downloaded copy. Right-click →
  Open the first time, or remove the quarantine attribute.
- `cargo run -p windoz-app --example ui_preview [errors|access|debug|hud|mode|all]` opens the
  GPUI windows with fake data, without the window manager. `WINDOZ_PREVIEW_SNAPSHOT_DIR=<dir>`
  saves a PNG of each window (own windows need no Screen Recording permission).
- Logs: `~/Library/Logs/windoz/windoz.log` (rotated to `.1` at startup past 10 MB; filter with
  `WINDOZ_LOG` or `RUST_LOG`) and `placement.log`. State: `~/.local/state/windoz/state.json`.

---

*Generated with Claude AI — please review before distribution.*
