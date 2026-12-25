//! The subcommands of `gamecore`.

use std::process::ExitCode;

use crate::{auth, boot, controllers, discord, emulators, library, media, packs, ports, power};

/// One line per command, for the help.
const HELP: &str = "usage: gamecore [command]

  serve                 the server (without a command, the same)
  emu <...>             list, install, update, remove, configure an emulator
  port <...>            the native ports allowed on this PC
  split-systems         give each console of an old shared tile its own
  import-data <folder>  bring the folder of another GameCore here
  check-packs [folder]  say what is wrong in the packs
  build-media-index     build the index of pictures
  auth-reset            a new password for the home network
  release-power         give the desktop its screen timers back
  session <...>         watch the program of a pack, for GameCore itself
  probe-sdl <...>       ask an SDL library, for GameCore itself
  probe-joysticks       ask Windows for the numbers of the pads, for GameCore itself
  share-sound <...>     the sound of the PC without one program, for GameCore itself";

pub fn run(args: Vec<String>) -> ExitCode {
    let (command, rest) = args.split_first().map_or(("serve", args.as_slice()), |(name, rest)| (name, rest));
    match command {
        "serve" => boot::serve(),
        "emu" => emulators::emu_command(rest),
        "port" => ports::port_command(rest),
        "split-systems" => library::split_systems_command(rest),
        "import-data" => library::import_data_command(rest),
        "check-packs" => packs::check_command(rest),
        "build-media-index" => media::build_index_command(rest),
        "session" => packs::session_command(rest),
        "auth-reset" => auth::reset_command(rest),
        "release-power" => power::release_command(rest),
        "probe-sdl" => controllers::probe_sdl_command(rest),
        "probe-joysticks" => controllers::probe_joysticks_command(),
        "share-sound" => discord::share_sound_command(rest),
        #[cfg(feature = "fake")]
        "fake-game" => crate::launch::fake_game_command(rest),
        "help" | "-h" | "--help" => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        unknown => {
            eprintln!("gamecore: no command named {unknown}\n\n{HELP}");
            ExitCode::from(2)
        }
    }
}
