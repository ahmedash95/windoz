//! Unix socket server: one thread per connection, requests forwarded to the core thread.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{bounded, unbounded, Sender};
use windoz_command::{Command, SubscribeEvent};
use windoz_ipc::{read_frame, write_frame, Reply, Request, Response};

/// argv the server answers itself: the CLI's `windoz --version` asks for the server version.
pub const VERSION_REQUEST: &str = "--version";

pub const ALL_EVENTS: [SubscribeEvent; 5] = [
    SubscribeEvent::FocusChanged,
    SubscribeEvent::FocusedMonitorChanged,
    SubscribeEvent::FocusedWorkspaceChanged,
    SubscribeEvent::ModeChanged,
    SubscribeEvent::WindowDetected,
];

/// What a connection asks of the core thread.
pub enum ServerRequest {
    /// Run one CLI command; the core replies on `reply`.
    Cli {
        request: Request,
        reply: Sender<Response>,
    },
    /// Register a `subscribe` client. The core pushes the initial lines (unless
    /// `send_initial` is false) and then every matching broadcast into `sink`. Dropping the
    /// receiver unsubscribes.
    Subscribe {
        events: Vec<SubscribeEvent>,
        send_initial: bool,
        sink: Sender<String>,
    },
}

/// True when something accepts connections on `path` (another windoz instance).
pub fn is_live(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

/// Bind the socket: removes a stale socket file, creates the new one with mode 0600.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if path.exists() {
        if is_live(path) {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another windoz server is running",
            ));
        }
        tracing::info!("removing stale socket {}", path.display());
        std::fs::remove_file(path)?;
    }
    // The socket starts as 0777 & !umask (0755 by default: others can't connect, connecting
    // needs write permission) and is tightened to 0600 right away. No umask games: it's
    // process-wide and other threads may be creating files.
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub struct ServerConfig {
    pub requests: Sender<ServerRequest>,
    /// False until the core thread runs (e.g. while waiting for Accessibility permission).
    pub core_ready: Arc<AtomicBool>,
    pub version: String,
}

/// How often the socket file is checked. macOS's daily cleanup deletes `/tmp` files older than
/// three days, our socket included, which cut the CLI off from a long-running windoz.
const SOCKET_CHECK: Duration = Duration::from_secs(60);

/// Serve `listener`, and bind `path` again whenever its socket file disappears.
pub fn spawn(
    listener: UnixListener,
    path: std::path::PathBuf,
    cfg: ServerConfig,
) -> io::Result<std::thread::JoinHandle<()>> {
    let cfg = Arc::new(cfg);
    let accept = spawn_accept(listener, cfg.clone())?;
    std::thread::Builder::new()
        .name("windoz-socket-watch".into())
        .spawn(move || loop {
            std::thread::sleep(SOCKET_CHECK);
            if path.exists() {
                continue;
            }
            match bind(&path).and_then(|l| spawn_accept(l, cfg.clone())) {
                Ok(_) => tracing::info!("socket {} was deleted; listening again", path.display()),
                Err(e) => tracing::warn!("can't re-create socket {}: {e}", path.display()),
            }
        })?;
    Ok(accept)
}

fn spawn_accept(
    listener: UnixListener,
    cfg: Arc<ServerConfig>,
) -> io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("windoz-server".into())
        .spawn(move || {
            for conn in listener.incoming() {
                match conn {
                    Ok(stream) => {
                        let cfg = cfg.clone();
                        let spawned = std::thread::Builder::new()
                            .name("windoz-conn".into())
                            .spawn(move || {
                                if let Err(e) = handle_connection(stream, &cfg) {
                                    tracing::debug!("connection ended: {e}");
                                }
                            });
                        if let Err(e) = spawned {
                            tracing::error!("can't spawn a connection thread: {e}");
                        }
                    }
                    Err(e) => {
                        tracing::warn!("accept failed: {e}");
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        })
}

fn done(
    stream: &mut UnixStream,
    version: &str,
    exit_code: i32,
    stdout: String,
    stderr: String,
) -> io::Result<()> {
    write_frame(
        stream,
        &Reply::Done(Response {
            exit_code,
            stdout,
            stderr,
            server_version: version.to_string(),
        }),
    )
}

fn is_help(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a == "-h" || a == "--help")
}

/// `subscribe` argv → (events, send_initial). `None` when it doesn't parse (the core then
/// produces the canonical error message).
fn parse_subscribe(args: &[String]) -> Option<(Vec<SubscribeEvent>, bool)> {
    let parsed = std::panic::catch_unwind(|| windoz_command::parse_args(args))
        .ok()?
        .ok()?;
    match parsed {
        Command::Subscribe {
            all,
            no_send_initial,
            events,
        } => {
            let events = if all { ALL_EVENTS.to_vec() } else { events };
            Some((events, !no_send_initial))
        }
        _ => None,
    }
}

fn handle_connection(mut stream: UnixStream, cfg: &ServerConfig) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let request: Request = read_frame(&mut stream)?;
    stream.set_read_timeout(None)?;
    tracing::debug!(args = ?request.args, "request");

    if request.args.len() == 1 && request.args[0] == VERSION_REQUEST {
        return done(&mut stream, &cfg.version, 0, String::new(), String::new());
    }
    if !cfg.core_ready.load(Ordering::SeqCst) {
        return done(
            &mut stream,
            &cfg.version,
            1,
            String::new(),
            "windoz isn't managing windows yet: it's waiting for Accessibility permission \
             (System Settings → Privacy & Security → Accessibility)."
                .into(),
        );
    }

    if request.args.first().map(String::as_str) == Some("subscribe") && !is_help(&request.args) {
        if let Some((events, send_initial)) = parse_subscribe(&request.args) {
            return stream_events(stream, cfg, events, send_initial);
        }
    }

    let (reply_tx, reply_rx) = bounded(1);
    if cfg
        .requests
        .send(ServerRequest::Cli {
            request,
            reply: reply_tx,
        })
        .is_err()
    {
        return done(
            &mut stream,
            &cfg.version,
            1,
            String::new(),
            "windoz: the core thread isn't running".into(),
        );
    }
    match reply_rx.recv() {
        Ok(resp) => write_frame(&mut stream, &Reply::Done(resp)),
        Err(_) => done(
            &mut stream,
            &cfg.version,
            1,
            String::new(),
            "windoz: internal error (no reply)".into(),
        ),
    }
}

fn stream_events(
    mut stream: UnixStream,
    cfg: &ServerConfig,
    events: Vec<SubscribeEvent>,
    send_initial: bool,
) -> io::Result<()> {
    let (sink, lines) = unbounded();
    if cfg
        .requests
        .send(ServerRequest::Subscribe {
            events,
            send_initial,
            sink,
        })
        .is_err()
    {
        return done(
            &mut stream,
            &cfg.version,
            1,
            String::new(),
            "windoz: the core thread isn't running".into(),
        );
    }
    // Ends when the client disconnects (write fails) or the core drops the sink (shutdown).
    for line in lines.iter() {
        write_frame(&mut stream, &Reply::Event(line))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sock(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("wz-{name}-{}.sock", std::process::id()))
    }

    fn request(args: &[&str]) -> Request {
        Request {
            args: args.iter().map(|s| s.to_string()).collect(),
            stdin: None,
            window_id: None,
            workspace: None,
            client_version: "test".into(),
        }
    }

    fn roundtrip(path: &Path, args: &[&str]) -> Response {
        let mut s = UnixStream::connect(path).unwrap();
        write_frame(&mut s, &request(args)).unwrap();
        match read_frame::<_, Reply>(&mut s).unwrap() {
            Reply::Done(r) => r,
            Reply::Event(e) => panic!("unexpected event {e}"),
        }
    }

    #[test]
    fn bind_replaces_stale_socket_and_sets_mode() {
        let path = sock("stale");
        std::fs::write(&path, b"").unwrap();
        let l = bind(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(is_live(&path));
        assert!(bind(&path).is_err());
        drop(l);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn version_not_ready_and_forwarding() {
        let path = sock("fwd");
        let (tx, rx) = unbounded();
        let ready = Arc::new(AtomicBool::new(false));
        spawn(
            bind(&path).unwrap(),
            path.clone(),
            ServerConfig {
                requests: tx,
                core_ready: ready.clone(),
                version: "9.9".into(),
            },
        )
        .unwrap();

        let v = roundtrip(&path, &["--version"]);
        assert_eq!((v.exit_code, v.server_version.as_str()), (0, "9.9"));

        let r = roundtrip(&path, &["list-windows"]);
        assert_eq!(r.exit_code, 1);
        assert!(r.stderr.contains("Accessibility"));

        ready.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            if let Ok(ServerRequest::Cli { request, reply }) = rx.recv() {
                let _ = reply.send(Response {
                    exit_code: 3,
                    stdout: request.args.join(" "),
                    stderr: String::new(),
                    server_version: "9.9".into(),
                });
            }
        });
        let r = roundtrip(&path, &["list-windows", "--all"]);
        assert_eq!((r.exit_code, r.stdout.as_str()), (3, "list-windows --all"));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn help_flag_detection() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(is_help(&args(&["subscribe", "--help"])));
        assert!(!is_help(&args(&["subscribe", "--all"])));
    }
}
