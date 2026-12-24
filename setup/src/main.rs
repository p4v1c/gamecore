use std::{env, process::ExitCode};

fn main() -> ExitCode {
    setup::cli::run(env::args().skip(1).collect())
}
