use std::{env, process::ExitCode};

fn main() -> ExitCode {
    // GameCore-Setup.exe is this program with a release behind it, started by a double click.
    #[cfg(windows)]
    if env::args_os().len() == 1
        && let Some(code) = setup::windows::run_from_the_installer()
    {
        return code;
    }
    setup::cli::run(env::args().skip(1).collect())
}
