//! `gamecore`: the server, and the commands of the owner. The list is in `cli.rs`.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(feature = "fake")]
    if let Some(code) = backend::fake_setup::run(&args) {
        return code;
    }
    backend::cli::run(args)
}
