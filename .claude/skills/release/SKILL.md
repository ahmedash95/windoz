---
name: release
description: Cut a new windoz release - pick the next version, bump it, build the DMG, install it in /Applications, commit, tag vX.Y.Z and push to github.com/ahmedash95/windoz. Use whenever the user asks for a release, a new version or version number, a new DMG, a version bump, or to tag or ship windoz, even if they only say "make a release" or "ship it".
---

# Releasing windoz

A release is a version bump, a DMG, the installed app replaced, and a `vX.Y.Z` tag pushed with
`main`. Every step below exists because skipping it once caused confusion: an untagged DMG can't
be traced back to its code, and a version that's only in `dist/` isn't what the user runs.

windoz is a personal repo. Parloa's github-recipe rules (Jira tickets, feature branches, no
pushes to `main`) don't apply here: commits and tags go straight to `main`.

## Where the version lives

One line: `version = "X.Y.Z"` under `[workspace.package]` in the root `Cargo.toml`. Every crate,
xtask included, inherits it. xtask stamps it into `Info.plist` and the DMG name, and
`windoz --version` prints it for both the CLI and the running app.

## Picking the next version

The last release is the newest tag: `git describe --tags --abbrev=0 --match 'v*'`. (`v0.2.0`
was the first tag; 0.1.0 shipped as an untagged DMG.) List what changed with
`git log --oneline <last-tag>..HEAD`, then:

- Any `feat:` since the last tag → bump the minor version (0.2.0 → 0.3.0). windoz is pre-1.0,
  so new behavior is a minor bump.
- Only `fix:`, `build:`, `docs:`, `style:`, `chore:` → bump the patch version (0.2.0 → 0.2.1).
- The user named a version → use it. Ask only when it's a judgment call, such as 1.0.0.

## Steps

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"   # cargo isn't on the default PATH
```

1. **Start clean.** On `main`, `git status --short` empty, not behind `origin/main`. Commit any
   pending work first, in its own commits, so the release commit holds only the version bump.
2. **Bump** the `[workspace.package]` version in `Cargo.toml`.
3. **Check.** `cargo test --workspace` and `cargo clippy --workspace --all-targets` must be
   clean. They also update `Cargo.lock` to the new version.
4. **Build the DMG.** `cargo xtask dmg` writes `dist/windoz-X.Y.Z.dmg`. Run
   `hdiutil verify dist/windoz-X.Y.Z.dmg`. `dist/` is gitignored, so the DMG stays local.
5. **Install it.** `cargo xtask deploy` quits the running windoz (SIGTERM, so hidden windows come
   back), replaces `/Applications/windoz.app` and relaunches it. Then
   `/Applications/windoz.app/Contents/MacOS/windoz --version` must print X.Y.Z for both client
   and server. If deploy prints `ACTION NEEDED`, macOS dropped the Accessibility grant: tell the
   user to re-grant it.
6. **Commit** `Cargo.toml` and `Cargo.lock` as `chore: release vX.Y.Z`, with the session's
   attribution trailer.
7. **Tag** with an annotated tag: `git tag -a vX.Y.Z -F <notes-file>`. Notes: a `windoz X.Y.Z`
   title line, a blank line, then one bullet per user-facing change since the last tag, taken
   from the `feat:` and `fix:` subjects. Leave out style, chore and docs commits unless a user
   would notice them.
8. **Push** `main` and the tag with the personal account:

   ```sh
   GH_TOKEN="$(gh auth token --user ahmedash95)" \
     git -c credential.helper= -c 'credential.helper=!gh auth git-credential' \
     push origin main vX.Y.Z
   ```

   The active `gh` account on this Mac is the Parloa work account, and the system `osxkeychain`
   helper holds its token, so a plain `git push` fails with "Repository not found". Don't run
   `gh auth switch`: it changes the account for every other session.

Publishing a GitHub Release with the DMG attached isn't part of the routine. Do it only when the
user asks: `GH_TOKEN=... gh release create vX.Y.Z dist/windoz-X.Y.Z.dmg -R ahmedash95/windoz -F <notes-file>`.

## Report

Tell the user the version, the DMG path, what `deploy` printed, and the pushed commit and tag.
