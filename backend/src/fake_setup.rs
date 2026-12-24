//! `gamecore-setup`, played by this program under that name, on both systems. It downloads and installs
//! nothing, and says what the stand-ins of the recordings said (`contract/python/stand-ins/`).

use std::{env, fs, path::Path, process::ExitCode, thread, time::Duration};

/// Beside the program. Whoever started it says so when it may end: a time would depend on how busy the PC is.
pub const MAY_END: &str = "may-end";
/// No test leaves one behind for good.
const LONGEST: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_millis(20);

/// `None`: this program has its own name, and is `gamecore`.
pub fn run(args: &[String]) -> Option<ExitCode> {
    // The name it was started by, and not the file: on Linux that one follows links.
    let program = env::args_os().next()?;
    let program = Path::new(&program);
    if program.file_stem()? != "gamecore-setup" {
        return None;
    }
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    Some(match words[..] {
        ["update"] => {
            println!("Downloading an invented version");
            wait_for_leave(program);
            println!("Done");
            ExitCode::SUCCESS
        }
        ["addon", "list", "--json"] => {
            println!("{ADDONS}");
            ExitCode::SUCCESS
        }
        ["addon", action, name] => {
            println!("[gamecore-addon] {action} {name}");
            wait_for_leave(program);
            ExitCode::from(u8::from(name == "failing-addon"))
        }
        _ => ExitCode::from(2),
    })
}

const ADDONS: &str = r#"[
  {"name": "demo-addon", "label": "Demo Addon", "description": "An invented addon", "version": "1.0.0", "installed": true},
  {"name": "other-addon", "label": "Other Addon", "description": "Another", "version": "0.2.0", "installed": false}
]"#;

fn wait_for_leave(program: &Path) {
    let leave = program.with_file_name(MAY_END);
    let looks = LONGEST.as_millis() / LOOK_EVERY.as_millis();
    for _ in 0..looks {
        // Taken: the next one waits for its own.
        if fs::remove_file(&leave).is_ok() {
            return;
        }
        thread::sleep(LOOK_EVERY);
    }
}
