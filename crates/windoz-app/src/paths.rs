//! Filesystem locations used by windoz.app.

use std::path::{Path, PathBuf};

/// Built-in default config, written to `~/.config/windoz/windoz.toml` by "Open config" when the
/// user has no config yet. Same format as AeroSpace 0.21.3.
pub const DEFAULT_CONFIG: &str = concat!(
    "# windoz config. The format is AeroSpace 0.21.3's (https://nikitabobko.github.io/AeroSpace/guide),\n",
    "# plus the windoz-only keys described in windoz's docs.\n",
    "# Generated from the built-in default config.\n\n",
    include_str!("../../../docs/reference/aerospace-0.21.3/default-config.toml"),
);

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn log_dir(home: &Path) -> PathBuf {
    home.join("Library/Logs/windoz")
}

pub fn main_log(home: &Path) -> PathBuf {
    log_dir(home).join("windoz.log")
}

pub fn placement_log(home: &Path) -> PathBuf {
    log_dir(home).join("placement.log")
}

pub fn state_file(home: &Path) -> PathBuf {
    home.join(".local/state/windoz/state.json")
}

/// Config lookup order (same as `windoz_config::find_config_path`).
pub fn config_candidates(home: &Path) -> [PathBuf; 2] {
    [
        home.join(".config/windoz/windoz.toml"),
        home.join(".windoz.toml"),
    ]
}

/// The existing config file, or `~/.config/windoz/windoz.toml` created from the default.
pub fn ensure_config_file(home: &Path) -> std::io::Result<PathBuf> {
    let candidates = config_candidates(home);
    if let Some(existing) = candidates.iter().find(|p| p.exists()) {
        return Ok(existing.clone());
    }
    let path = candidates[0].clone();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, DEFAULT_CONFIG)?;
    tracing::info!(
        "created {} from the built-in default config",
        path.display()
    );
    Ok(path)
}

/// `open <path>`; falls back to the default text editor when no app claims the file type.
pub fn open_path(path: &Path, text: bool) {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let ok = std::process::Command::new("/usr/bin/open")
            .arg(&path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok && text {
            let ok = std::process::Command::new("/usr/bin/open")
                .arg("-t")
                .arg(&path)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                tracing::warn!("couldn't open {}", path.display());
            }
        } else if !ok {
            tracing::warn!("couldn't open {}", path.display());
        }
    });
}

/// Write `contents` to `path` atomically (temp file in the same directory, fsync, rename).
pub fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("state"),
        std::process::id()
    ));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_file() {
        let dir = std::env::temp_dir().join(format!("windoz-app-test-{}", std::process::id()));
        let path = dir.join("nested/state.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(leftovers.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_config_is_embedded() {
        assert!(DEFAULT_CONFIG.contains("[mode.main.binding]"));
    }

    #[test]
    fn ensure_config_creates_default_once() {
        let home = std::env::temp_dir().join(format!("windoz-app-home-{}", std::process::id()));
        let p = ensure_config_file(&home).unwrap();
        assert_eq!(p, home.join(".config/windoz/windoz.toml"));
        std::fs::write(&p, "custom").unwrap();
        assert_eq!(
            std::fs::read_to_string(ensure_config_file(&home).unwrap()).unwrap(),
            "custom"
        );
        std::fs::remove_dir_all(&home).unwrap();
    }
}
