//! windoz.app internals. The binary (`main.rs`) wires these together; `ui` is also used by
//! `examples/ui_preview.rs`.

pub mod core_thread;
pub mod logging;
pub mod paths;
pub mod server;
pub mod shell;
pub mod ui;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
