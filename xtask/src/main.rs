//! Build tasks for windoz. Run through the cargo alias: `cargo xtask <task>`.
//!
//! ```text
//! cargo xtask bundle [--release]   build + assemble + sign dist/windoz.app
//! cargo xtask dmg                  release bundle → dist/windoz-<version>.dmg
//! cargo xtask install              release bundle → ~/Applications/windoz.app + ~/.local/bin/windoz
//! cargo xtask deploy               release bundle → /Applications/windoz.app, restart the running app
//! cargo xtask create-dev-cert      create the self-signed `windoz-dev` code-signing identity
//! ```
//!
//! Signing: when a code-signing identity named `windoz-dev` is in the keychain, bundles are
//! signed with it, so macOS keeps the Accessibility grant across rebuilds. Otherwise they're
//! signed ad hoc and every rebuild needs the grant again. `create-dev-cert` sets the identity up
//! once (it changes your login keychain and asks for your password to trust the certificate).

mod icon;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const BUNDLE_ID: &str = "dev.windoz.app";
const CLI_ID: &str = "dev.windoz.cli";
const DEV_IDENTITY: &str = "windoz-dev";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MIN_MACOS: &str = "13.0";

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let task = args.first().map(String::as_str).unwrap_or("help");
    let rest = &args[args.len().min(1)..];
    let release = rest.iter().any(|a| a == "--release");
    let result = match task {
        "bundle" => bundle(release).map(|_| ()),
        "dmg" => dmg(),
        "install" => install(),
        "deploy" => deploy(),
        "create-dev-cert" => create_dev_cert(),
        "icon" => {
            let out = root().join("dist/windoz.icns");
            mkdirs(out.parent().unwrap_or(Path::new(".")))
                .and_then(|_| icon::write_icns(&out))
                .map(|_| {
                    println!("wrote {}", out.display());
                })
        }
        "help" | "-h" | "--help" => {
            print_help();
            Ok(())
        }
        other => Err(format!("unknown task '{other}'. Run `cargo xtask help`.")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        "cargo xtask <task>\n\n\
         bundle [--release]  Build windoz-app + windoz CLI, assemble and sign dist/windoz.app\n\
         dmg                 Release bundle, then dist/windoz-{VERSION}.dmg\n\
         install             Release bundle, copy to ~/Applications, symlink ~/.local/bin/windoz\n\
         deploy              Release bundle, replace /Applications/windoz.app, restart the running app\n\
         create-dev-cert     Create the self-signed '{DEV_IDENTITY}' code-signing identity (login keychain)\n\
         icon                Only render dist/windoz.icns"
    );
}

// ---------------------------------------------------------------------------------------------
// helpers

fn root() -> PathBuf {
    // xtask lives in <root>/xtask
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn target_dir() -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(d) if !d.is_empty() => {
            let d = PathBuf::from(d);
            if d.is_absolute() {
                d
            } else {
                root().join(d)
            }
        }
        _ => root().join("target"),
    }
}

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".into())
}

fn mkdirs(p: &Path) -> Result {
    std::fs::create_dir_all(p).map_err(|e| format!("mkdir {}: {e}", p.display()))
}

fn run(cmd: &mut Command) -> Result {
    let shown = format!("{cmd:?}");
    let status = cmd.status().map_err(|e| format!("{shown}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{shown} failed ({status})"))
    }
}

fn output(cmd: &mut Command) -> Result<String> {
    let shown = format!("{cmd:?}");
    let out = cmd.output().map_err(|e| format!("{shown}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{shown} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn copy(from: &Path, to: &Path) -> Result {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("copy {} -> {}: {e}", from.display(), to.display()))
}

// ---------------------------------------------------------------------------------------------
// bundle

fn info_plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>windoz</string>
	<key>CFBundleExecutable</key>
	<string>windoz-app</string>
	<key>CFBundleIconFile</key>
	<string>windoz</string>
	<key>CFBundleIdentifier</key>
	<string>{BUNDLE_ID}</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>windoz</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>{VERSION}</string>
	<key>CFBundleVersion</key>
	<string>{VERSION}</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.productivity</string>
	<key>LSMinimumSystemVersion</key>
	<string>{MIN_MACOS}</string>
	<key>LSUIElement</key>
	<true/>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>MIT License. Based on AeroSpace by Nikita Bobko (MIT).</string>
</dict>
</plist>
"#
    )
}

/// Build and assemble dist/windoz.app. Returns its path.
fn bundle(release: bool) -> Result<PathBuf> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut build = Command::new(cargo);
    build
        .current_dir(root())
        .args(["build", "-p", "windoz-app", "-p", "windoz-cli"]);
    if release {
        build.arg("--release");
    }
    println!(
        "==> building ({})",
        if release { "release" } else { "debug" }
    );
    run(&mut build)?;

    let bin_dir = target_dir().join(if release { "release" } else { "debug" });
    let app = root().join("dist/windoz.app");
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(|e| format!("remove {}: {e}", app.display()))?;
    }
    let macos = app.join("Contents/MacOS");
    let resources = app.join("Contents/Resources");
    mkdirs(&macos)?;
    mkdirs(&resources)?;

    println!("==> assembling {}", app.display());
    copy(&bin_dir.join("windoz-app"), &macos.join("windoz-app"))?;
    copy(&bin_dir.join("windoz"), &macos.join("windoz"))?;
    let plist = app.join("Contents/Info.plist");
    std::fs::write(&plist, info_plist()).map_err(|e| format!("write {}: {e}", plist.display()))?;
    std::fs::write(app.join("Contents/PkgInfo"), "APPL????").map_err(|e| e.to_string())?;
    run(Command::new("plutil").arg("-lint").arg(&plist))?;

    println!("==> rendering the app icon");
    if let Err(e) = icon::write_icns(&resources.join("windoz.icns")) {
        eprintln!("warning: no app icon ({e})");
    }

    sign(&app)?;
    println!("==> done: {}", app.display());
    Ok(app)
}

fn has_dev_identity() -> bool {
    output(Command::new("security").args(["find-identity", "-v", "-p", "codesigning"]))
        .map(|out| out.contains(&format!("\"{DEV_IDENTITY}\"")))
        .unwrap_or(false)
}

fn sign(app: &Path) -> Result {
    let identity = if has_dev_identity() {
        println!("==> signing with '{DEV_IDENTITY}'");
        DEV_IDENTITY
    } else {
        println!("==> signing ad hoc");
        println!(
            "note: no '{DEV_IDENTITY}' code-signing identity found. Ad-hoc signatures change on every build,\n      \
             so macOS forgets the Accessibility grant after each rebuild. Run `cargo xtask create-dev-cert` once to fix that."
        );
        "-"
    };
    // Nested helper first, then the bundle (which seals the main executable and resources).
    run(Command::new("codesign")
        .args([
            "--force",
            "--timestamp=none",
            "-s",
            identity,
            "--identifier",
            CLI_ID,
        ])
        .arg(app.join("Contents/MacOS/windoz")))?;
    run(Command::new("codesign")
        .args([
            "--force",
            "--timestamp=none",
            "-s",
            identity,
            "--identifier",
            BUNDLE_ID,
        ])
        .arg(app))?;
    run(Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app))
}

// ---------------------------------------------------------------------------------------------
// dmg

const README: &str = "windoz {VERSION}
=============

A tiling window manager for macOS, compatible with AeroSpace's config format and CLI.

Install
-------
1. Drag windoz.app onto the Applications folder in this window.
2. Open windoz from Applications. It lives in the menu bar (no Dock icon).
3. Grant Accessibility access when asked: System Settings > Privacy & Security >
   Accessibility, then turn on windoz. windoz starts managing windows as soon as
   access is granted.

Command-line tool
-----------------
The `windoz` CLI ships inside the app. Put it on your PATH with:

    mkdir -p ~/.local/bin
    ln -s /Applications/windoz.app/Contents/MacOS/windoz ~/.local/bin/windoz

Then try `windoz list-workspaces --all`.

Config
------
windoz reads ~/.config/windoz/windoz.toml (or ~/.windoz.toml). Without one it uses the
built-in default. Menu bar > Open config creates the file from the default.
The format is AeroSpace 0.21.3's: https://nikitabobko.github.io/AeroSpace/guide

Logs: ~/Library/Logs/windoz/
State: ~/.local/state/windoz/state.json
";

fn dmg() -> Result {
    let app = bundle(true)?;
    let dist = root().join("dist");
    let staging = dist.join("dmg-staging");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    }
    mkdirs(&staging)?;
    println!("==> staging the disk image");
    run(Command::new("ditto")
        .arg(&app)
        .arg(staging.join("windoz.app")))?;
    std::os::unix::fs::symlink("/Applications", staging.join("Applications"))
        .map_err(|e| e.to_string())?;
    std::fs::write(
        staging.join("README.txt"),
        README.replace("{VERSION}", VERSION),
    )
    .map_err(|e| e.to_string())?;

    let out = dist.join(format!("windoz-{VERSION}.dmg"));
    let _ = std::fs::remove_file(&out);
    println!("==> creating {}", out.display());
    run(Command::new("hdiutil")
        .args([
            "create",
            "-quiet",
            "-volname",
            &format!("windoz {VERSION}"),
            "-fs",
            "HFS+",
            "-format",
            "UDZO",
            "-ov",
        ])
        .arg("-srcfolder")
        .arg(&staging)
        .arg(&out))?;
    std::fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    run(Command::new("hdiutil").args(["verify", "-quiet"]).arg(&out))?;
    println!("==> done: {}", out.display());
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// install

fn install() -> Result {
    let app = bundle(true)?;
    let home = home()?;
    let apps = home.join("Applications");
    mkdirs(&apps)?;
    let dest = apps.join("windoz.app");
    if dest.exists() {
        println!("==> replacing {}", dest.display());
        std::fs::remove_dir_all(&dest).map_err(|e| format!("remove {}: {e}", dest.display()))?;
    }
    run(Command::new("ditto").arg(&app).arg(&dest))?;

    let bin = home.join(".local/bin");
    mkdirs(&bin)?;
    let link = bin.join("windoz");
    if link.symlink_metadata().is_ok() {
        std::fs::remove_file(&link).map_err(|e| format!("remove {}: {e}", link.display()))?;
    }
    std::os::unix::fs::symlink(dest.join("Contents/MacOS/windoz"), &link)
        .map_err(|e| e.to_string())?;

    println!("==> installed {}", dest.display());
    println!(
        "==> CLI: {} -> {}",
        link.display(),
        dest.join("Contents/MacOS/windoz").display()
    );
    println!(
        "Open it with `open {}` and grant Accessibility access when asked.",
        dest.display()
    );
    if !std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|p| Path::new(p) == bin)
    {
        println!("note: {} isn't on your PATH.", bin.display());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// deploy

const DEPLOY_DEST: &str = "/Applications/windoz.app";
const QUIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Build, quit the running windoz (SIGTERM: it brings hidden windows back on screen first),
/// replace /Applications/windoz.app and launch it again.
fn deploy() -> Result {
    let app = bundle(true)?;
    let dest = PathBuf::from(DEPLOY_DEST);
    let parent = dest.parent().unwrap_or(Path::new("/"));

    if can_write(parent) {
        // Copy next to the destination first so a failed copy never leaves no app at all.
        let staged = dest.with_extension("app.new");
        if staged.exists() {
            std::fs::remove_dir_all(&staged)
                .map_err(|e| format!("remove {}: {e}", staged.display()))?;
        }
        run(Command::new("ditto").arg(&app).arg(&staged))?;
        quit_running()?;
        if dest.exists() {
            std::fs::remove_dir_all(&dest)
                .map_err(|e| format!("remove {}: {e}", dest.display()))?;
        }
        std::fs::rename(&staged, &dest)
            .map_err(|e| format!("rename {} -> {}: {e}", staged.display(), dest.display()))?;
    } else if dest.is_dir() && can_write(&dest) {
        // Without admin rights (e.g. Privileges.app's grant expired) nothing new can be created
        // in /Applications, but the bundle itself is ours: update it in place.
        println!(
            "==> {} isn't writable; updating {} in place",
            parent.display(),
            dest.display()
        );
        quit_running()?;
        let mut src = app.clone().into_os_string();
        src.push("/");
        let synced = run(Command::new("rsync")
            .args(["-a", "--delete"])
            .arg(&src)
            .arg(&dest));
        if let Err(e) = synced {
            let _ = run(Command::new("open").arg(&dest));
            return Err(format!("{e}; relaunched the previous windoz"));
        }
    } else {
        return Err(format!(
            "can't write {} or {} (admin rights needed); windoz was left running",
            parent.display(),
            dest.display()
        ));
    }
    println!("==> installed {}", dest.display());
    run(Command::new("open").arg(&dest))?;
    println!("==> launched {}", dest.display());
    wait_until_ready(&dest.join("Contents/MacOS/windoz"));
    if !has_dev_identity() {
        println!(
            "note: ad-hoc signed, so macOS may ask for Accessibility again. \
             `cargo xtask create-dev-cert` makes the grant stick across deploys."
        );
    }
    Ok(())
}

/// True when a file can be created in `dir`.
fn can_write(dir: &Path) -> bool {
    let probe = dir.join(format!(".xtask-write-test-{}", std::process::id()));
    let ok = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn running_pids() -> Vec<String> {
    Command::new("pgrep")
        .args(["-x", "windoz-app"])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Ask every running windoz-app to quit and wait for it. Returns whether one was running.
fn quit_running() -> Result<bool> {
    let pids = running_pids();
    if pids.is_empty() {
        return Ok(false);
    }
    println!("==> quitting running windoz (pid {})", pids.join(", "));
    run(Command::new("kill").arg("-TERM").args(&pids))?;
    let start = std::time::Instant::now();
    while start.elapsed() < QUIT_TIMEOUT {
        if running_pids().is_empty() {
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let left = running_pids();
    eprintln!(
        "warning: windoz didn't quit within {}s; killing pid {}",
        QUIT_TIMEOUT.as_secs(),
        left.join(", ")
    );
    run(Command::new("kill").arg("-KILL").args(&left))?;
    Ok(true)
}

/// Poll the new server through its own CLI until it manages windows. The server answers
/// `--version` while it still waits for Accessibility, so ask for real state instead.
fn wait_until_ready(cli: &Path) {
    let start = std::time::Instant::now();
    let mut last_err = String::new();
    while start.elapsed() < READY_TIMEOUT {
        if let Ok(out) = Command::new(cli)
            .args(["list-workspaces", "--focused"])
            .output()
        {
            if out.status.success() {
                println!(
                    "==> windoz is managing windows (focused workspace {})",
                    String::from_utf8_lossy(&out.stdout).trim()
                );
                return;
            }
            last_err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    if last_err.contains("Accessibility") {
        println!(
            "==> ACTION NEEDED: grant windoz Accessibility access (System Settings → Privacy & Security → Accessibility). windoz continues by itself once granted."
        );
    } else {
        println!(
            "note: windoz didn't answer within {}s: {last_err}",
            READY_TIMEOUT.as_secs()
        );
    }
}

// ---------------------------------------------------------------------------------------------
// create-dev-cert

fn create_dev_cert() -> Result {
    if has_dev_identity() {
        println!("'{DEV_IDENTITY}' already exists; nothing to do.");
        return Ok(());
    }
    let home = home()?;
    let keychain = home.join("Library/Keychains/login.keychain-db");
    let tmp = std::env::temp_dir().join(format!("windoz-dev-cert-{}", std::process::id()));
    mkdirs(&tmp)?;
    let result = (|| -> Result {
        let cfg = tmp.join("openssl.cnf");
        std::fs::write(
            &cfg,
            format!(
                "[req]\ndistinguished_name = dn\nprompt = no\n[dn]\nCN = {DEV_IDENTITY}\n\
                 [ext]\nbasicConstraints = critical, CA:false\nkeyUsage = critical, digitalSignature\n\
                 extendedKeyUsage = critical, codeSigning\nsubjectKeyIdentifier = hash\n"
            ),
        )
        .map_err(|e| e.to_string())?;
        let (key, cert, p12) = (
            tmp.join("key.pem"),
            tmp.join("cert.pem"),
            tmp.join("identity.p12"),
        );

        println!("==> generating a self-signed code-signing certificate (10 years)");
        run(Command::new("openssl")
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-sha256", "-days", "3650", "-nodes",
            ])
            .arg("-config")
            .arg(&cfg)
            .args(["-extensions", "ext"])
            .arg("-keyout")
            .arg(&key)
            .arg("-out")
            .arg(&cert))?;

        // `security import` can't read OpenSSL 3's default PKCS#12 encryption; LibreSSL's is fine.
        let version = output(Command::new("openssl").arg("version")).unwrap_or_default();
        let mut pkcs12 = Command::new("openssl");
        pkcs12.args([
            "pkcs12",
            "-export",
            "-name",
            DEV_IDENTITY,
            "-passout",
            "pass:windoz",
        ]);
        if version.starts_with("OpenSSL 3") {
            pkcs12.arg("-legacy");
        }
        run(pkcs12
            .arg("-inkey")
            .arg(&key)
            .arg("-in")
            .arg(&cert)
            .arg("-out")
            .arg(&p12))?;

        println!("==> importing into {}", keychain.display());
        run(Command::new("security")
            .arg("import")
            .arg(&p12)
            .arg("-k")
            .arg(&keychain)
            .args(["-P", "windoz", "-T", "/usr/bin/codesign"]))?;

        println!("==> trusting it for code signing (macOS asks for your password)");
        run(Command::new("security")
            .args([
                "add-trusted-cert",
                "-r",
                "trustRoot",
                "-p",
                "codeSign",
                "-k",
            ])
            .arg(&keychain)
            .arg(&cert))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result?;

    if has_dev_identity() {
        println!("==> '{DEV_IDENTITY}' is ready. `cargo xtask bundle` now signs with it.");
        println!("    Grant Accessibility once more for the newly signed app; it then survives rebuilds.");
        Ok(())
    } else {
        Err(format!(
            "'{DEV_IDENTITY}' was imported but isn't listed as a valid code-signing identity"
        ))
    }
}
