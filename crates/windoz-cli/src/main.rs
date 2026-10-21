//! `windoz`: thin CLI client. Forwards argv to the windoz.app server over the Unix socket,
//! prints the server's stdout/stderr and exits with its exit code. All parsing happens on the
//! server, so the grammar lives in one place (same model as AeroSpace's CLI).

use std::io::{self, IsTerminal, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use windoz_ipc::{
    read_frame, socket_path, write_frame, Reply, Request, ENV_WINDOW_ID, ENV_WINDOW_ID_COMPAT,
    ENV_WORKSPACE, ENV_WORKSPACE_COMPAT,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// argv the server answers itself (without the core) with its version in `Response`.
const VERSION_REQUEST: &str = "--version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if matches!(args.first().map(String::as_str), Some("-v" | "--version")) && args.len() == 1 {
        return print_version();
    }

    let stdin = match read_stdin(&args) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("windoz: failed to read stdin: {e}");
            return ExitCode::from(1);
        }
    };

    let request = Request {
        args: args.clone(),
        stdin,
        window_id: env_window_id(),
        workspace: env_workspace(),
        client_version: VERSION.to_string(),
    };

    let mut stream = match connect() {
        Ok(s) => s,
        Err(msg) => {
            if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
                print_offline_help();
            }
            eprintln!("{msg}");
            return ExitCode::from(1);
        }
    };

    if let Err(e) = write_frame(&mut stream, &request) {
        eprintln!("windoz: failed to send the request to the server: {e}");
        return ExitCode::from(1);
    }

    let is_subscribe = args.first().map(String::as_str) == Some("subscribe");
    let mut saw_event = false;
    let stdout = io::stdout();
    loop {
        match read_frame::<_, Reply>(&mut stream) {
            Ok(Reply::Event(line)) => {
                saw_event = true;
                let mut out = stdout.lock();
                if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
                    // Reader went away (`windoz subscribe | head -1`): not an error.
                    return ExitCode::SUCCESS;
                }
            }
            Ok(Reply::Done(resp)) => {
                print_block(&mut io::stdout(), &resp.stdout);
                print_block(&mut io::stderr(), &resp.stderr);
                return exit_code(resp.exit_code);
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                if is_subscribe && saw_event {
                    return ExitCode::SUCCESS;
                }
                eprintln!("windoz: the server closed the connection without a reply");
                return ExitCode::from(1);
            }
            Err(e) => {
                eprintln!("windoz: failed to read the server reply: {e}");
                return ExitCode::from(1);
            }
        }
    }
}

fn connect() -> Result<UnixStream, String> {
    let path = socket_path();
    UnixStream::connect(&path).map_err(|e| {
        format!(
            "Can't connect to the windoz server at {} ({e}).\nIs windoz.app running? Start it with `open -a windoz` or from ~/Applications.",
            path.display()
        )
    })
}

fn print_version() -> ExitCode {
    println!("windoz CLI client version: {VERSION}");
    let reply = connect().and_then(|mut s| {
        let req = Request {
            args: vec![VERSION_REQUEST.to_string()],
            stdin: None,
            window_id: None,
            workspace: None,
            client_version: VERSION.to_string(),
        };
        write_frame(&mut s, &req).map_err(|e| e.to_string())?;
        loop {
            match read_frame::<_, Reply>(&mut s).map_err(|e| e.to_string())? {
                Reply::Done(resp) => return Ok(resp.server_version),
                Reply::Event(_) => continue,
            }
        }
    });
    match reply {
        Ok(server) => {
            println!("windoz.app server version: {server}");
            if server != VERSION {
                eprintln!(
                    "Warning: the CLI and server versions differ. Reinstall windoz so both match."
                );
            }
            ExitCode::SUCCESS
        }
        Err(msg) => {
            println!("windoz.app server version: unknown (server is not running)");
            eprintln!("{msg}");
            ExitCode::from(1)
        }
    }
}

fn print_offline_help() {
    println!("USAGE: windoz [-h|--help] [-v|--version] <subcommand> [<args>...]");
    println!();
    println!(
        "The full command list comes from the windoz.app server, which isn't reachable right now."
    );
    println!("Commands match AeroSpace 0.21.3 (see `man aerospace`), plus `layout-preset`.");
}

fn print_block<W: Write>(w: &mut W, text: &str) {
    if text.is_empty() {
        return;
    }
    let _ = w.write_all(text.as_bytes());
    if !text.ends_with('\n') {
        let _ = w.write_all(b"\n");
    }
    let _ = w.flush();
}

fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code.clamp(0, 255)).unwrap_or(1))
}

fn env_window_id() -> Option<u32> {
    [ENV_WINDOW_ID, ENV_WINDOW_ID_COMPAT]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find_map(|v| v.trim().parse::<u32>().ok())
}

fn env_workspace() -> Option<String> {
    [ENV_WORKSPACE, ENV_WORKSPACE_COMPAT]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
}

/// Stdin is forwarded when the command asks for it (`--stdin`) or when stdin is piped / redirected
/// from a file (AeroSpace reads non-TTY stdin implicitly; `workspace next` uses it). `--no-stdin`
/// turns it off. Sockets and character devices (`/dev/null`, launchd) are not read implicitly, so
/// a client started with an inherited, never-closing stdin can't hang.
fn read_stdin(args: &[String]) -> io::Result<Option<String>> {
    if args.iter().any(|a| a == "--no-stdin") {
        return Ok(None);
    }
    let explicit = args.iter().any(|a| a == "--stdin");
    let stdin = io::stdin();
    if !explicit && (stdin.is_terminal() || !stdin_is_pipe_or_file()) {
        return Ok(None);
    }
    let mut buf = String::new();
    stdin.lock().read_to_string(&mut buf)?;
    Ok(if buf.is_empty() && !explicit {
        None
    } else {
        Some(buf)
    })
}

fn stdin_is_pipe_or_file() -> bool {
    // SAFETY: fstat on fd 0 with a zeroed, properly sized out-parameter.
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(libc::STDIN_FILENO, &mut st) != 0 {
            return false;
        }
        let fmt = st.st_mode & libc::S_IFMT;
        fmt == libc::S_IFIFO || fmt == libc::S_IFREG
    }
}
