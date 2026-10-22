//! CLI ↔ server protocol over a Unix domain socket.
//!
//! Framing: 4-byte big-endian length, then a UTF-8 JSON payload.
//! Client sends one `Request`. Server replies with one `Response`, except for `subscribe`, where
//! it replies with zero or more `Reply::Event` frames until either side disconnects.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const ENV_WINDOW_ID: &str = "WINDOZ_WINDOW_ID";
pub const ENV_WORKSPACE: &str = "WINDOZ_WORKSPACE";
/// AeroSpace names, also honored so hooks written for AeroSpace keep working.
pub const ENV_WINDOW_ID_COMPAT: &str = "AEROSPACE_WINDOW_ID";
pub const ENV_WORKSPACE_COMPAT: &str = "AEROSPACE_WORKSPACE";

pub fn socket_path() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_else(|_| "unknown".into());
    PathBuf::from(format!("/tmp/windoz-{user}.sock"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// argv without the program name: `["list-windows", "--all"]`
    pub args: Vec<String>,
    /// stdin contents when the command takes `--stdin` (or stdin isn't a TTY), else None
    pub stdin: Option<String>,
    /// From `WINDOZ_WINDOW_ID` / `AEROSPACE_WINDOW_ID` in the client's environment
    pub window_id: Option<u32>,
    /// From `WINDOZ_WORKSPACE` / `AEROSPACE_WORKSPACE`
    pub workspace: Option<String>,
    pub client_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub server_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Done(Response),
    /// One JSON line of a `subscribe` stream
    Event(String),
}

const MAX_FRAME: u32 = 64 * 1024 * 1024;

pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()> {
    let body =
        serde_json::to_vec(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    w.write_all(&(body.len() as u32).to_be_bytes())?;
    w.write_all(&body)?;
    w.flush()
}

pub fn read_frame<R: Read, T: for<'de> Deserialize<'de>>(r: &mut R) -> io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len);
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip() {
        let req = Request {
            args: vec!["list-windows".into(), "--all".into()],
            stdin: None,
            window_id: Some(42),
            workspace: None,
            client_version: "0.1.0".into(),
        };
        let mut buf = Vec::new();
        write_frame(&mut buf, &req).unwrap();
        let back: Request = read_frame(&mut buf.as_slice()).unwrap();
        assert_eq!(back, req);
    }
}
