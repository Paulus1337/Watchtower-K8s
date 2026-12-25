#![forbid(unsafe_code)]
#![deny(clippy::dbg_macro, clippy::expect_used, clippy::indexing_slicing, clippy::panic, clippy::string_slice)]
#![deny(clippy::unwrap_used)]

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let text = |text: OsString| text.to_string_lossy().into_owned();
    let args: Vec<String> = std::env::args_os().skip(1).map(text).collect();
    let env: Vec<(String, String)> = std::env::vars_os().map(|(name, value)| (text(name), text(value))).collect();
    ExitCode::from(watchtower_k8s::app::main(&args, &env))
}
