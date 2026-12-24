//! `gamecore`: the server, and the commands of the owner. The list is in `cli.rs`.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    backend::cli::run(std::env::args().skip(1).collect())
}
