#![forbid(unsafe_code)]
#![deny(clippy::dbg_macro, clippy::expect_used, clippy::indexing_slicing, clippy::panic, clippy::string_slice)]
#![deny(clippy::unwrap_used)]

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let text = |pair: (OsString, OsString)| Some((pair.0.into_string().ok()?, pair.1.into_string().ok()?));
    let args: Vec<String> = std::env::args_os().skip(1).map(|arg| arg.to_string_lossy().into_owned()).collect();
    let env: Vec<(String, String)> = std::env::vars_os().filter_map(text).collect();
    ExitCode::from(watchtower_k8s::app::main(&args, &env))
}
