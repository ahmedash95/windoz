//! Command grammar shared by config bindings, the CLI and `eval`.
//!
//! Public API below is a CONTRACT (lead-owned signatures). Bodies are implemented by the
//! command agent.

pub mod ast;
pub mod expr;
pub mod format;
pub mod parse;

pub use ast::*;
pub use parse::{
    exec_and_forget_script, is_help_request, parse_monitor_pattern, parse_workspace_name, usage,
    COMMAND_NAMES,
};
pub use parse::{parse_args, parse_command_string, split_words, ParseError};
