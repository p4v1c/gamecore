//! Runs melonDS for one game, and lives as long as it does.
//!
//! One player: L3 switches between both screens and the top one alone. Several: melonDS links the consoles
//! of one process, so each player gets an instance of it, opened through its own menus, in a column of the
//! TV: the top screen above the touch screen. What fails here costs the switch or a player, never the game.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Child, Command, ExitCode},
    thread,
    time::{Duration, Instant},
};

use platform::{DrivenWindow, Error, Machine, Os, Place, Result, Wanted};

use super::{Job, instances::F11, is_typed, pointers::Table, system_files::text_of};
use crate::packs::ini;

pub const CONFIG: &str = "melonDS.toml";
const MOST_PLAYERS: usize = 4;
/// melonDS opens a window in one or two seconds; its first one may take a minute, and has no limit.
const WINDOW: Duration = Duration::from_secs(15);
/// Longer than any PC needs: F11 pressed again while melonDS is at work would take it back.
const FULLSCREEN: Duration = Duration::from_secs(15);
/// melonDS lets go of every key when another program comes to the front.
const FULLSCREEN_TRIES: usize = 2;
/// melonDS moves its windows once more while it settles.
const SETTLES: Duration = Duration::from_secs(3);
const PLACE_EVERY: Duration = Duration::from_millis(500);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// Of a DS or an iQue DS. That of a DSi or a 3DS, 128 KB, has no menu.
const FIRMWARES: [u64; 2] = [0x4_0000, 0x8_0000];

pub fn run(machine: &Machine, command: &[String], job: &Job) -> ExitCode {
    let Some((program, args)) = command.split_first() else { return ExitCode::FAILURE };
    let config = fs::read_to_string(&job.config).unwrap_or_default();
    let players = ready_players(&config, job);
    let is_windows = machine.capabilities.system == Os::Windows;
    let mut args = args.to_vec();
    if let Some(rom) = &job.rom
        && !is_typed(is_windows, players, Path::new(rom))
        && is_recent(&config, rom)
    {
        args.pop_if(|last| last == rom);
        // Each window goes full screen by itself, or it would keep its menu bar.
        args.retain(|word| word != "-f");
    }
    let is_opened_here = job.rom.as_ref().is_some_and(|rom| args.last() != Some(rom));
    let child = match Command::new(program).args(&args).spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("melonds: {program} does not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut game = Game { machine, child, config, job, players };
    let rom = job.rom.as_deref().filter(|_| is_opened_here);
    if let Err(error) = game.play(rom) {
        eprintln!("melonds: {error}");
    }
    let code = game.child.wait().ok().and_then(|status| status.code());
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

/// How many can play: an instance whose section is not in the settings makes melonDS crash and lose them all.
fn ready_players(config: &str, job: &Job) -> usize {
    let is_shared = job.players.len() > 1 && job.rom.as_ref().is_some_and(|rom| is_recent(config, rom));
    if !is_shared {
        return 1;
    }
    let is_there = |instance: &usize| ini::section(config, &format!("Instance{instance}")).is_some();
    (0..job.players.len().min(MOST_PLAYERS)).take_while(is_there).count().max(1)
}

/// Whether the game is the first of melonDS's recent ones, which `prepare` may have had no time to write.
fn is_recent(config: &str, rom: &str) -> bool {
    let line = config.lines().find_map(|line| line.strip_prefix("RecentROM = ["));
    line.and_then(|list| list.strip_suffix(']')).and_then(text_of).is_some_and(|first| first == rom)
}

struct Game<'a> {
    machine: &'a Machine,
    child: Child,
    config: String,
    job: &'a Job,
    players: usize,
}

impl Game<'_> {
    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Each window, by its player and its rank.
    fn windows(&self) -> BTreeMap<(usize, usize), u64> {
        let found = self.machine.window_driver.windows(self.child.id()).unwrap_or_default();
        whose(found)
    }

    fn window(&mut self, whose: (usize, usize), limit: Option<Duration>) -> Result<u64> {
        let start = Instant::now();
        while self.is_alive() && limit.is_none_or(|limit| start.elapsed() < limit) {
            if let Some(window) = self.windows().get(&whose) {
                return Ok(*window);
            }
            thread::sleep(LOOK_EVERY);
        }
        Err(Error::Other(format!("no window {} of player {}", whose.1, whose.0)))
    }

    /// `rom`: the game to open in melonDS, which has started without it.
    fn play(&mut self, rom: Option<&str>) -> Result<()> {
        let first = self.window((1, 1), None)?;
        let (machine, job, process) = (self.machine, self.job, self.child.id());
        let is_ours = move |window: u64| {
            let windows = machine.window_driver.windows(process).unwrap_or_default();
            windows.iter().any(|one| one.id == window && one.title.contains("melonDS"))
        };
        if let (true, Some(rom)) = (self.players > 1, rom) {
            self.open_players(first, rom);
            let mut table = Table::new(machine, job, self.players)?;
            table.run(&mut || self.is_alive(), &is_ours, &mut || true);
            return Ok(());
        }
        if let Some(rom) = rom {
            self.press(first, 1, &[&is("File"), &is("Open recent"), &is_first_recent(rom)])?;
        }
        if job.rom.is_none() {
            return Ok(());
        }
        let mut switch: Box<dyn FnMut() -> bool> = match machine.capabilities.system {
            Os::Windows => self.second_window(first)?,
            Os::Linux => Box::new(top_by_menus(machine, first, is_top_alone(&self.config))),
        };
        let has_touch = machine.capabilities.system == Os::Windows || !is_top_alone(&self.config);
        let mut table = Table::new(machine, job, 1)?;
        table.has_touch = has_touch;
        table.run(&mut || self.is_alive(), &is_ours, &mut switch);
        Ok(())
    }

    /// Windows: the settings ask for two windows on the game, and the second one, which shows the top screen
    /// alone, is shown or hidden. It stays above the first, which owns it, and never takes the front.
    fn second_window(&mut self, first: u64) -> Result<Box<dyn FnMut() -> bool>> {
        let second = self.window((1, 2), Some(WINDOW));
        self.go_fullscreen(first, 1);
        let (second, driver) = (second?, self.machine.window_driver.clone());
        driver.show(second, false)?;
        let mut is_shown = false;
        Ok(Box::new(move || {
            is_shown = !is_shown;
            if let Err(error) = driver.show(second, is_shown) {
                eprintln!("melonds: the screens are not switched: {error}");
            }
            !is_shown
        }))
    }

    fn press(&self, window: u64, player: usize, path: &[Wanted<'_>]) -> Result<()> {
        self.machine.window_driver.press_menu(window, &is_window_of(player), path)
    }

    /// F11 is held until it shows: melonDS looks at its keys once per frame, and not while a console starts.
    fn go_fullscreen(&mut self, window: u64, player: usize) {
        let keys = format!("Instance{}.Keyboard", player - 1);
        // The owner writes the settings of his pads himself, and melonDS knows no such key.
        if ini::value(&self.config, &keys, "HK_FullscreenToggle") != Some(F11) {
            return;
        }
        let driver = self.machine.window_driver.clone();
        for _ in 0..FULLSCREEN_TRIES {
            let _ = driver.hold_f11(window, true);
            let start = Instant::now();
            let mut is_done = false;
            while !is_done && self.is_alive() && start.elapsed() < FULLSCREEN {
                thread::sleep(LOOK_EVERY);
                is_done = driver.is_fullscreen(window).unwrap_or(false);
            }
            let _ = driver.hold_f11(window, false);
            if is_done || !self.is_alive() {
                return;
            }
        }
        eprintln!("melonds: player {player} is not full screen");
    }

    /// Every window is in its place before any game: melonDS draws them all in one thread, which reads its
    /// keys no more once it has a few games. Player 1's game comes last: its title takes the cover away.
    fn open_players(&mut self, first: u64, rom: &str) {
        let mut firsts = vec![first];
        if let Err(error) = self.open_windows(&mut firsts) {
            // Whoever is there plays.
            eprintln!("melonds: {} players: {error}", firsts.len());
        }
        self.players = firsts.len();
        let settled = Instant::now() + SETTLES;
        while self.is_alive() && Instant::now() < settled {
            self.place();
            thread::sleep(PLACE_EVERY);
        }
        let has_menu = firmware_starts(&self.config, Path::new(&self.job.config));
        for (at, window) in firsts.iter().enumerate().rev() {
            let player = at + 1;
            let recent = is_first_recent(rom);
            let mut done = self.press(*window, player, &[&is("File"), &is("Open recent"), &recent]);
            if has_menu && done.is_ok() {
                done = self.press(*window, player, &[&is("File"), &is("Boot firmware")]);
            }
            if let Err(error) = done {
                eprintln!("melonds: the game of player {player}: {error}");
            }
        }
        if let Err(error) = self.machine.window_driver.bring_to_front(first) {
            eprintln!("melonds: {error}");
        }
    }

    fn open_windows(&mut self, firsts: &mut Vec<u64>) -> Result<()> {
        let wanted = self.players;
        let first = firsts.first().copied().unwrap_or_default();
        self.go_fullscreen(first, 1);
        self.place();
        for player in 2..=wanted {
            self.press(first, 1, &[&is("System"), &is("Multiplayer"), &is("Launch new instance")])?;
            let window = self.window((player, 1), Some(WINDOW))?;
            firsts.push(window);
            self.go_fullscreen(window, player);
            self.place();
        }
        Ok(())
    }

    fn place(&self) {
        let driver = &self.machine.window_driver;
        let Ok(screen) = driver.screen() else { return };
        for ((player, rank), window) in self.windows() {
            if player <= self.players
                && let Err(error) = driver.place(window, place_of(player, self.players, rank, screen))
            {
                eprintln!("melonds: window {rank} of player {player}: {error}");
            }
        }
    }
}

/// Linux: the only window has both screens, or the top one alone in 16:9, by melonDS's own menus. It keeps
/// what it had at the last game.
fn top_by_menus(machine: &Machine, window: u64, mut is_alone: bool) -> impl FnMut() -> bool + use<> {
    let driver = machine.window_driver.clone();
    move || {
        let (sizing, shape) = if is_alone { ("Even", "Top 4:3 (native)") } else { ("Top only", "Top 16:9") };
        let press = |path: &[Wanted<'_>]| driver.press_menu(window, &is_window_of(1), path);
        let done = press(&[&is("View"), &is("Screen sizing"), &is(sizing)])
            .and_then(|()| press(&[&is("View"), &is("Aspect ratio"), &is(shape)]));
        match done {
            Ok(()) => is_alone = !is_alone,
            Err(error) => eprintln!("melonds: the screens are not switched: {error}"),
        }
        !is_alone
    }
}

fn is_top_alone(config: &str) -> bool {
    ini::value(config, "Instance0.Window0", "ScreenSizing") == Some("4")
}

fn is(label: &str) -> impl Fn(&str) -> bool + '_ {
    move |text| text == label
}

/// The first line of the recent games. melonDS shortens a long path there, but never the name of the file; an
/// archive is followed by the file inside. `&` marks a shortcut in a menu.
fn is_first_recent(rom: &str) -> impl Fn(&str) -> bool + use<> {
    let name = rom.rsplit(['/', '\\']).next().unwrap_or(rom).replace('&', "");
    move |label| label.starts_with("1.") && (label.ends_with(&name) || label.contains(&format!("{name}|")))
}

/// `[p2:w1] ...`, `[p2] ...`, `[w2] ...`: melonDS names only what there are several of. The player and the
/// rank of the window.
fn named(title: &str) -> Option<(usize, usize)> {
    let (inside, rest) = title.strip_prefix('[')?.split_once("] ")?;
    if !rest.contains("melonDS") {
        return None;
    }
    let (mut player, mut rank) = (None, None);
    for word in inside.split(':') {
        if let Some(number) = word.strip_prefix('p') {
            player = Some(number.parse().ok()?);
        } else {
            rank = Some(word.strip_prefix('w')?.parse().ok()?);
        }
    }
    Some((player.unwrap_or(1), rank.unwrap_or(1)))
}

fn is_window_of(player: usize) -> impl Fn(&str) -> bool {
    move |title| match named(title) {
        Some(whose) => whose == (player, 1),
        None => player == 1 && title.contains("melonDS"),
    }
}

/// A window has no name while it is alone, nor in its first moments: with others, nobody knows whose it is.
fn whose(windows: Vec<DrivenWindow>) -> BTreeMap<(usize, usize), u64> {
    let ours: Vec<_> = windows.into_iter().filter(|window| window.title.contains("melonDS")).collect();
    let known: BTreeMap<_, _> =
        ours.iter().filter_map(|window| Some((named(&window.title)?, window.id))).collect();
    match &ours[..] {
        [alone] if known.is_empty() => BTreeMap::from([((1, 1), alone.id)]),
        _ => known,
    }
}

/// Full-height columns that leave nothing of the TV to what is behind. The first window of a player, the top
/// screen, has the upper half.
pub fn place_of(player: usize, players: usize, rank: usize, screen: Place) -> Place {
    let edge = |at: usize| {
        let width = usize::try_from(screen.right - screen.left).unwrap_or_default();
        screen.left + i32::try_from(width * at / players.max(1)).unwrap_or_default()
    };
    let middle = screen.top + (screen.bottom - screen.top) / 2;
    let (top, bottom) = if rank == 1 { (screen.top, middle) } else { (middle, screen.bottom) };
    Place { left: edge(player.saturating_sub(1)), top, right: edge(player), bottom }
}

/// Whether the DS menu can start: melonDS's own BIOS goes straight to the game, and asked for the menu it
/// opens a box that no pad can close.
fn firmware_starts(config: &str, file: &Path) -> bool {
    let is_external = ini::value(config, "Emu", "ExternalBIOSEnable") == Some("true");
    let named = ini::value(config, "DS", "FirmwarePath").and_then(text_of);
    let Some(named) = named.filter(|path| is_external && !path.is_empty()) else { return false };
    let firmware = file.parent().unwrap_or(file).join(named);
    fs::metadata(firmware).is_ok_and(|found| found.is_file() && FIRMWARES.contains(&found.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, title: &str) -> DrivenWindow {
        DrivenWindow { id, title: title.to_owned() }
    }

    #[test]
    fn a_window_says_whose_it_is() {
        assert_eq!(named("[p2:w1] (60/60) melonDS 1.1"), Some((2, 1)));
        assert_eq!(named("[p3] melonDS"), Some((3, 1)));
        assert_eq!(named("[w2] melonDS"), Some((1, 2)));
        assert_eq!((named("[60/60] melonDS 1.1"), named("[p1:w1] other")), (None, None));
        let alone = whose(vec![window(5, "melonDS 1.1"), window(6, "GameCore")]);
        assert_eq!(alone, BTreeMap::from([((1, 1), 5)]));
        let several = whose(vec![window(5, "melonDS"), window(6, "[w2] melonDS"), window(7, "[w1] melonDS")]);
        assert_eq!(several, BTreeMap::from([((1, 1), 7), ((1, 2), 6)]));
        assert!(is_window_of(1)("(60/60) melonDS 1.1") && !is_window_of(2)("melonDS"));
    }

    #[test]
    fn the_first_recent_game_is_known_by_its_file() {
        let label = is_first_recent("/roms/Mario & Luigi (Europe).zip");
        assert!(label("1.  /…/Mario  Luigi (Europe).zip|Mario & Luigi.nds"));
        assert!(!label("2.  /roms/Mario  Luigi (Europe).zip") && !label("1.  /roms/Other.zip"));
        assert!(is_first_recent(r"D:\DS\Kart.nds")(r"1.  D:\DS\Kart.nds"));
    }

    #[test]
    fn columns_fill_the_tv() {
        let screen = Place { left: 0, top: 0, right: 1366, bottom: 769 };
        let places: Vec<_> =
            (1..=3).flat_map(|player| [1, 2].map(|rank| place_of(player, 3, rank, screen))).collect();
        assert_eq!(platform::area_shown(&places, screen), screen.area());
        assert_eq!(places.iter().map(Place::area).sum::<i64>(), screen.area(), "none covers another");
        assert_eq!(places[0], Place { left: 0, top: 0, right: 455, bottom: 384 });
    }

    #[test]
    fn only_a_ds_firmware_that_is_there_has_a_menu() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(CONFIG);
        let config = "[Emu]\nExternalBIOSEnable = true\n[DS]\nFirmwarePath = \"firmware.bin\"\n";
        assert!(!firmware_starts(config, &file));
        let write = |size: usize| fs::write(folder.path().join("firmware.bin"), vec![0; size]).unwrap();
        write(0x2_0000);
        assert!(!firmware_starts(config, &file), "of a 3DS");
        write(0x4_0000);
        assert!(firmware_starts(config, &file));
        assert!(!firmware_starts(&config.replace("true", "false"), &file));
    }

    #[test]
    fn nobody_plays_in_an_instance_without_settings() {
        let job = |players: usize| Job {
            rom: Some("/a.nds".into()),
            players: vec!["pad".into(); players],
            ..Job::default()
        };
        let config = "RecentROM = [\"/a.nds\"]\n[Instance0]\n[Instance1]\n[Instance2.Keyboard]\n";
        assert_eq!([1, 2, 3].map(|players| ready_players(config, &job(players))), [1, 2, 2]);
        assert_eq!(ready_players(&config.replace("a.nds", "b.nds"), &job(2)), 1, "not prepared in time");
    }

    // A program of the PC that ends at once stands for melonDS.
    #[cfg(unix)]
    #[test]
    fn the_session_ends_as_the_program_does() {
        let folder = tempfile::tempdir().unwrap();
        let machine = platform::fake(folder.path(), Os::Linux);
        machine
            .fake
            .as_ref()
            .unwrap()
            .happen("driven-windows", &serde_json::json!({"titles": ["melonDS 1.1"]}))
            .unwrap();
        let run =
            |script: &str, job: &Job| run(&machine, &["/bin/sh".into(), "-c".into(), script.into()], job);
        assert_eq!(run("exit 0", &Job::default()), ExitCode::SUCCESS);
        assert_eq!(run("exit 3", &Job::default()), ExitCode::from(3));
        assert_eq!(super::run(&machine, &["/no/such/program".into()], &Job::default()), ExitCode::FAILURE);
    }

    #[cfg(unix)]
    #[test]
    fn two_players_get_two_windows_each_in_their_columns() {
        let folder = tempfile::tempdir().unwrap();
        let machine = platform::fake(folder.path(), Os::Linux);
        let pc = machine.fake.clone().unwrap();
        let titles = ["[p1:w1] melonDS", "[p1:w2] melonDS", "[p2:w1] melonDS", "[p2:w2] melonDS"];
        pc.happen("driven-windows", &serde_json::json!({ "titles": titles })).unwrap();
        let config = folder.path().join(CONFIG);
        let text = "RecentROM = [\"/a.nds\"]\n[Instance0]\n[Instance1]\n[Instance1.Keyboard]\nHK_FullscreenToggle = 16777274\n";
        fs::write(&config, text).unwrap();
        let job = Job {
            config: config.to_string_lossy().into_owned(),
            rom: Some("/a.nds".into()),
            players: vec!["a".into(), "b".into()],
            mappings: None,
        };
        // The game is not on its command line: `sh` would fail to read it.
        let command = ["/bin/sh", "-c", "[ -z \"$1\" ] && sleep 5", "sh", "-f", "/a.nds"].map(str::to_owned);
        assert_eq!(run(&machine, &command, &job), ExitCode::SUCCESS);
        let calls = pc.calls();
        let driven: Vec<_> = calls.iter().filter_map(|call| call.strip_prefix("window_driver: ")).collect();
        let first = |what: &str| {
            driven.iter().position(|call| *call == what).unwrap_or_else(|| panic!("{what}: {driven:?}"))
        };
        assert!(first("place 1 0,0 960,540") < first("menu of 3 steps in 1"));
        assert!(
            first("menu of 3 steps in 1") < first("f11 down 3") && first("f11 down 3") < first("f11 up 3")
        );
        assert!(!driven.contains(&"f11 down 1"), "its settings have no such key");
        assert!(driven.contains(&"place 4 960,540 1920,1080"));
        assert_eq!(driven[driven.len() - 3..], ["menu of 3 steps in 3", "menu of 3 steps in 1", "front 1"]);
    }
}
