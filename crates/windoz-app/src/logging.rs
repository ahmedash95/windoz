//! `tracing` to `~/Library/Logs/windoz/windoz.log` (rotated at startup past a size limit) and
//! stderr, plus the append-only placement log.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

/// Logs bigger than this are moved to `<name>.1` (replacing the previous one) at startup.
pub const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;

/// Rotate `path` to `path.1` when it's larger than `max_bytes`.
pub fn rotate_if_large(path: &Path, max_bytes: u64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() <= max_bytes {
        return;
    }
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".1");
    let _ = std::fs::rename(path, PathBuf::from(rotated));
}

/// Set up the global subscriber. Filter: `WINDOZ_LOG`, else `RUST_LOG`, else `info`.
/// Never fails: if the log file can't be opened, logs go to stderr only.
pub fn init(log_file: &Path) {
    let filter = std::env::var("WINDOZ_LOG")
        .ok()
        .or_else(|| std::env::var("RUST_LOG").ok())
        .and_then(|f| EnvFilter::try_new(f).ok())
        .unwrap_or_else(|| EnvFilter::new("info"));

    let file = log_file
        .parent()
        .map(std::fs::create_dir_all)
        .transpose()
        .ok()
        .and_then(|_| {
            rotate_if_large(log_file, MAX_LOG_BYTES);
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_file)
                .ok()
        });

    let stderr_layer = fmt::layer().with_writer(std::io::stderr).with_target(true);
    let file_layer = file.map(|f| {
        fmt::layer()
            .with_writer(Mutex::new(f))
            .with_ansi(false)
            .with_target(true)
    });

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init();

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        tracing::error!(target: "windoz::panic", "panic on thread '{name}': {info}");
        default_hook(info);
    }));
}

/// Append-only `placement.log` (restores, monitor-setup changes, new-window moves).
pub struct PlacementLog {
    path: PathBuf,
    file: Option<File>,
}

impl PlacementLog {
    pub fn new(path: PathBuf) -> Self {
        Self { path, file: None }
    }

    pub fn append(&mut self, line: &str) {
        if self.file.is_none() {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            rotate_if_large(&self.path, MAX_LOG_BYTES);
            self.file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .ok();
        }
        let Some(f) = self.file.as_mut() else {
            tracing::warn!("can't open {}", self.path.display());
            return;
        };
        if let Err(e) = writeln!(f, "{} {line}", local_timestamp()) {
            tracing::warn!("can't write {}: {e}", self.path.display());
            self.file = None;
        }
    }
}

/// `YYYY-MM-DD HH:MM:SS` in local time.
pub fn local_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    // SAFETY: localtime_r writes into the provided, zeroed tm struct.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return now.to_string();
        }
        tm
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_only_past_limit() {
        let dir = std::env::temp_dir().join(format!("windoz-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("windoz.log");
        std::fs::write(&log, vec![b'x'; 100]).unwrap();
        rotate_if_large(&log, 1000);
        assert!(log.exists());
        rotate_if_large(&log, 10);
        assert!(!log.exists());
        assert!(dir.join("windoz.log.1").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn placement_log_appends_with_timestamp() {
        let dir =
            std::env::temp_dir().join(format!("windoz-placement-test-{}", std::process::id()));
        let mut log = PlacementLog::new(dir.join("placement.log"));
        log.append("restore: window 1 -> 2");
        log.append("setup: laptop");
        let text = std::fs::read_to_string(dir.join("placement.log")).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text
            .lines()
            .next()
            .unwrap()
            .ends_with(" restore: window 1 -> 2"));
        assert_eq!(local_timestamp().len(), 19);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
