//! Writes a pad in the settings of every emulator, and takes it out again. How a file is written is the
//! business of `packs::pads`; here is which emulators, and what is reported. Spec 06 §1.12.

use std::{
    collections::HashSet,
    sync::{Arc, PoisonError},
};

use super::{
    ConnectedPad,
    autoconfig::{self, Switch},
    snapshots::{self, Snapshot},
};
use crate::{
    App,
    foundation::{Error, PackId, errors::Result, worker::Deadline},
    packs::{self, ListedPack, Pack, PadBehaviour, pads::PadOutcome},
};

/// Players an emulator is set up for. A pack cannot ask for more.
pub const PLAYERS: u8 = 4;
/// A pack that names no place comes after those that do.
const LAST: u32 = 10_000;

/// An emulator GameCore sets pads up for.
#[derive(Debug, Clone)]
pub struct PadPack {
    pub pack: Arc<Pack>,
    /// The packs this one replaced: the owner may have made an exception for one of them.
    pub former_ids: Vec<PackId>,
    /// Replaced, and its tile is gone: its emulator may be too, and every pad would fail on it.
    pub is_retired: bool,
}

impl PadPack {
    pub fn is_on(&self, switch: &Switch) -> bool {
        switch.is_pack_on(&self.pack.id, &self.former_ids)
    }

    /// `false`: nothing takes its pads out. Settings for a pad that is not there drive nothing.
    pub fn can_release(&self) -> bool {
        packs::pads::can_release(&self.pack)
    }

    fn behaviour(&self) -> PadBehaviour {
        self.pack.controllers.as_ref().map_or(PadBehaviour::None, |pads| pads.strategy)
    }

    fn takes(&self, player: u8) -> bool {
        (1..=PLAYERS).contains(&player)
            && self.pack.controllers.as_ref().is_some_and(|pads| player <= pads.max_players)
    }
}

/// Every emulator that wants its pads set up, in the order the player reads them. Blocks.
pub fn pad_packs(app: &App) -> Result<Vec<PadPack>> {
    // A grid that cannot be read retires nobody.
    let grid = packs::tiles(app).ok();
    let grid = grid.map(|tiles| tiles.iter().map(|tile| tile.id.as_str().to_owned()).collect());
    Ok(choose(packs::every_pack(app)?, grid.as_ref()))
}

fn choose(listed: Vec<ListedPack>, grid: Option<&HashSet<String>>) -> Vec<PadPack> {
    let every: Vec<Arc<Pack>> = listed.into_iter().map(|listed| listed.pack).collect();
    let former_ids_of = |id: &PackId| {
        let replaced = every.iter().filter(|pack| !pack.superseded_by.is_empty() && pack.id != *id);
        let owned = replaced.filter(|pack| pack.shares_emulator.as_ref() == Some(id));
        let mut ids: Vec<PackId> = owned.map(|pack| pack.id.clone()).collect();
        ids.sort();
        ids
    };
    let mut chosen: Vec<PadPack> = every
        .iter()
        .map(|pack| PadPack {
            former_ids: former_ids_of(&pack.id),
            is_retired: !pack.superseded_by.is_empty()
                && grid.is_some_and(|tiles| !tiles.contains(pack.id.as_str())),
            pack: pack.clone(),
        })
        .filter(|chosen| chosen.behaviour() != PadBehaviour::None && chosen.takes(1))
        .collect();
    let place = |pack: &Pack| pack.controllers.as_ref().and_then(|pads| pads.order).unwrap_or(LAST);
    chosen.sort_by(|a, b| (place(&a.pack), &a.pack.id).cmp(&(place(&b.pack), &b.pack.id)));
    chosen
}

/// What one pass over the emulators did for one pad.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SetUp {
    pub written: Vec<String>,
    /// The consoles that could not be set up, as the player calls them. Tried again.
    pub given_up: Vec<String>,
    /// Those the owner sets up. Not a failure: not tried again.
    pub left_to_owner: Vec<String>,
}

/// Sets this pad up in every emulator, each on its own: one that fails does not stop the others. Blocks.
pub fn set_up(app: &App, pad: &ConnectedPad, deadline: &Deadline) -> Result<SetUp> {
    let packs = pad_packs(app)?;
    let switch = app.controllers.autoconfig.read();
    Ok(set_up_in(&packs, &switch, pad, |chosen, player| {
        let write = || set_up_one(app, chosen, player, pad, deadline);
        if_still_ours(app, chosen, write).unwrap_or(Ok(PadOutcome::Nothing))
    }))
}

/// Writes in the pad settings of this emulator, unless its owner sets the pads up. `None`: nothing was
/// written. Blocks.
pub fn if_ours<T>(app: &App, id: &PackId, write: impl FnOnce() -> T) -> Result<Option<T>> {
    let packs = pad_packs(app)?;
    Ok(packs.iter().find(|chosen| chosen.pack.id == *id).and_then(|chosen| if_still_ours(app, chosen, write)))
}

/// Runs the write, unless the switch was turned off since the pass began. `None`: nothing was written.
fn if_still_ours<T>(app: &App, chosen: &PadPack, write: impl FnOnce() -> T) -> Option<T> {
    let _alone = app.controllers.writing.lock().unwrap_or_else(PoisonError::into_inner);
    let switch = app.controllers.autoconfig.read();
    (switch.is_on() && chosen.is_on(&switch)).then(write)
}

fn set_up_in(
    packs: &[PadPack],
    switch: &Switch,
    pad: &ConnectedPad,
    set_up_one: impl Fn(&PadPack, u8) -> Result<PadOutcome>,
) -> SetUp {
    let mut done = SetUp::default();
    let Some(player) = pad.player.filter(|player| *player <= PLAYERS) else {
        log::warn!("{} has no place in the emulators: they are set up for {PLAYERS} players", pad.label);
        return done;
    };
    let (on, off): (Vec<_>, Vec<_>) = packs
        .iter()
        .filter(|chosen| !chosen.is_retired)
        .partition(|chosen| switch.is_on() && chosen.is_on(switch));
    done.left_to_owner = off.iter().map(|chosen| chosen.pack.label.clone()).collect();
    if !off.is_empty() {
        // The only trace of a pad that is connected and does nothing in a game.
        log::info!("player {player}: automatic setup is off for {}", done.left_to_owner.join(", "));
    }
    for chosen in on.into_iter().filter(|chosen| chosen.takes(player)) {
        let pack = &chosen.pack;
        match set_up_one(chosen, player) {
            Ok(PadOutcome::Written(what)) => done.written.push(what),
            Ok(PadOutcome::Nothing) => {}
            Ok(PadOutcome::Skipped(why)) => {
                log::warn!("{}: player {player} is not set up: {why}", pack.id);
                done.given_up.push(pack.label.clone());
            }
            Err(error) => {
                log::warn!("{}: player {player} is not set up: {}", pack.id, error.words());
                done.given_up.push(pack.label.clone());
            }
        }
    }
    done
}

/// What the owner once made by hand wins over anything GameCore would write.
fn set_up_one(
    app: &App,
    chosen: &PadPack,
    player: u8,
    pad: &ConnectedPad,
    deadline: &Deadline,
) -> Result<PadOutcome> {
    let pack = &*chosen.pack;
    let set_up = || packs::pads::generate(app, pack, player, pad, deadline);
    // An old version kept them under the name the pack had then: mgba for gba.
    let ids = [&pack.id].into_iter().chain(&chosen.former_ids);
    match snapshots::find(app, ids, pad.device.vendor, pad.device.product)? {
        None => set_up(),
        Some(Snapshot::Kept(block)) => {
            packs::pads::restore(app, pack, player, pad, &block, deadline)?.map_or_else(set_up, Ok)
        }
        // Not a failure to try again: only a person can put that file right.
        Some(Snapshot::OfAnotherPad(other)) => {
            log::warn!("{}: the saved mapping of {} is of {other}, not used", pack.id, pad.key);
            Ok(PadOutcome::Nothing)
        }
    }
}

/// Takes a player without a pad out of every emulator, or of `only`. `occupied`: all the players with one,
/// because a multitap stays for player 3. Gives what was changed. Blocks.
pub fn release(
    app: &App,
    player: u8,
    occupied: &[u8],
    only: Option<&PackId>,
    deadline: &Deadline,
) -> Result<Vec<String>> {
    let switch = app.controllers.autoconfig.read();
    let release_one = |chosen: &PadPack| {
        let write = || packs::pads::release(app, &chosen.pack, player, occupied, deadline);
        if_still_ours(app, chosen, write).unwrap_or(Ok(Vec::new()))
    };
    Ok(release_in(&pad_packs(app)?, &switch, player, only, release_one))
}

fn release_in(
    packs: &[PadPack],
    switch: &Switch,
    player: u8,
    only: Option<&PackId>,
    release_one: impl Fn(&PadPack) -> Result<Vec<String>>,
) -> Vec<String> {
    let mut done = Vec::new();
    for chosen in packs {
        let is_wanted = only.is_none_or(|only| *only == chosen.pack.id);
        let is_ours = switch.is_on() && chosen.is_on(switch) && !chosen.is_retired && chosen.can_release();
        if !(is_wanted && is_ours && chosen.takes(player)) {
            continue;
        }
        match release_one(chosen) {
            Ok(changed) => done.extend(changed),
            Err(error) => log::warn!("{}: player {player} is not freed: {}", chosen.pack.id, error.words()),
        }
    }
    done
}

/// Turns the automatic setup on or off, for the console or for one emulator. Gives what was taken out of
/// the emulators: the owner starts from no pad at all, not from ours. Blocks.
///
/// Going off, the pads are taken out first, while the switch still lets GameCore write.
pub fn switch(app: &App, only: Option<&PackId>, is_on: bool, deadline: &Deadline) -> Result<Vec<String>> {
    // Turned on for the console, no pack has a say.
    let packs = if only.is_none() && is_on { Vec::new() } else { pad_packs(app)? };
    turn(app, &packs, only, is_on, deadline, |pack, player| {
        packs::pads::release(app, pack, player, &[], deadline)
    })
}

fn turn(
    app: &App,
    packs: &[PadPack],
    only: Option<&PackId>,
    is_on: bool,
    deadline: &Deadline,
    release_one: impl Fn(&Pack, u8) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let pack = match only {
        None => None,
        Some(id) => {
            let known = packs.iter().find(|chosen| chosen.pack.id == *id);
            let known = known.ok_or_else(|| Error::bad_request(format!("no such emulator: {id}")))?;
            Some((id, known.former_ids.as_slice()))
        }
    };
    // A setup in progress waits before its next emulator, and finds the switch off.
    let _alone = app.controllers.writing.lock().unwrap_or_else(PoisonError::into_inner);
    let mut released = Vec::new();
    if !is_on {
        let switch = app.controllers.autoconfig.read();
        for player in (1..=PLAYERS).rev() {
            let release_one = |chosen: &PadPack| release_one(&chosen.pack, player);
            released.extend(release_in(packs, &switch, player, only, release_one));
        }
    }
    // Later the page has been told that it failed, and the pads are being set up again.
    let saved = deadline.commit(|| autoconfig::set(&app.controllers.autoconfig, pack, is_on));
    saved.ok_or_else(|| Error::unavailable("The emulators took too long. Try again."))??;
    Ok(released)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use platform::Os;
    use serde_json::{Value, json};

    use super::*;
    use crate::{packs::PackOrigin, server::testing::TestServer};

    fn listed(more: &Value) -> ListedPack {
        let mut pack = json!({"kind": "emulator", "platform": "X", "color": "#000000", "linux": {},
            "controllers": {"maxPlayers": 4, "strategy": "retroarch"}});
        for (key, value) in more.as_object().unwrap() {
            pack[key] = value.clone();
        }
        pack["label"] = format!("The {}", pack["id"].as_str().unwrap()).into();
        let pack = Arc::new(Pack::read(pack, Os::Linux).unwrap().unwrap());
        ListedPack {
            pack,
            origin: PackOrigin::Shipped,
            logo: None,
            is_removed: false,
            restricted: Vec::new(),
        }
    }

    fn emulators() -> Vec<ListedPack> {
        let pads = |max: u8, order: Value, strategy: &str| json!({"maxPlayers": max, "strategy": strategy, "order": order});
        vec![
            listed(&json!({"id": "zeta"})),
            listed(&json!({"id": "nes", "controllers": pads(2, 20.into(), "retroarch")})),
            listed(&json!({"id": "psp", "controllers": pads(1, 1.into(), "none")})),
            listed(&json!({"id": "gba", "controllers": pads(1, 10.into(), "own")})),
            listed(&json!({"id": "gamecube", "controllers": pads(4, 5.into(), "own")})),
            listed(
                &json!({"id": "dolphin", "supersededBy": ["gamecube", "wii"], "sharesEmulator": "gamecube"}),
            ),
        ]
    }

    fn ids(packs: &[PadPack]) -> Vec<&str> {
        packs.iter().map(|chosen| chosen.pack.id.as_str()).collect()
    }

    fn switch_of(json: Value) -> Switch {
        serde_json::from_value(json).unwrap()
    }

    fn pad(player: u8) -> ConnectedPad {
        let device = TestServer::start().app.machine.pad_reader.pads().remove(0);
        ConnectedPad { player: Some(player), ..ConnectedPad::new(device) }
    }

    #[test]
    fn a_pack_without_an_order_is_last_and_never_missing() {
        let packs = choose(emulators(), None);
        assert_eq!(ids(&packs), ["gamecube", "gba", "nes", "dolphin", "zeta"]);
        assert_eq!(packs[0].former_ids, [PackId::parse("dolphin").unwrap()]);
        assert!(!packs[1].can_release() && packs[2].can_release());
    }

    // spec 06 R64, spec 07 R50
    #[test]
    fn a_replaced_pack_without_its_tile_is_left_out() {
        let retired = |grid: Option<&HashSet<String>>| {
            let packs = choose(emulators(), grid);
            ids(&packs.into_iter().filter(|chosen| chosen.is_retired).collect::<Vec<_>>()).join(" ")
        };
        assert_eq!(retired(Some(&HashSet::from(["nes".to_owned()]))), "dolphin");
        assert_eq!(retired(Some(&HashSet::from(["dolphin".to_owned()]))), "");
        assert_eq!(retired(None), "", "a grid that cannot be read changes nothing");
    }

    // spec 06 R54, R62, R63
    #[test]
    fn each_emulator_is_set_up_on_its_own() {
        let packs = choose(emulators(), None);
        let asked = RefCell::new(Vec::new());
        let run = |player: u8, switch: Value| {
            asked.borrow_mut().clear();
            set_up_in(&packs, &switch_of(switch), &pad(player), |chosen, player| {
                asked.borrow_mut().push(format!("{}{player}", chosen.pack.id));
                match chosen.pack.id.as_str() {
                    "nes" => Ok(PadOutcome::Skipped("no trustworthy name".into())),
                    "gamecube" => Err(Error::bad_request("broken")),
                    id => Ok(PadOutcome::Written(id.to_owned())),
                }
            })
        };
        let done = run(1, json!({}));
        assert_eq!(done.written, ["gba", "dolphin", "zeta"]);
        assert_eq!(done.given_up, ["The gamecube", "The nes"], "in the player's words");

        run(2, json!({}));
        assert_eq!(*asked.borrow(), ["gamecube2", "nes2", "dolphin2", "zeta2"], "gba has one player");

        let done = run(1, json!({"packs": {"dolphin": false, "gba": false}}));
        assert_eq!(done.left_to_owner, ["The gamecube", "The gba", "The dolphin"], "its former id counts");
        assert_eq!(done.written, ["zeta"]);

        let done = run(1, json!({"enabled": false, "packs": {"nes": true}}));
        assert_eq!((done.written.len(), done.given_up.len(), done.left_to_owner.len()), (0, 0, 5));
        assert_eq!(run(5, json!({})), SetUp::default());
    }

    /// A setup in progress used to write pads into the emulators just given back to the owner.
    #[test]
    fn an_emulator_given_back_during_a_setup_is_not_written() {
        let server = TestServer::start();
        let app = &server.app;
        let packs = choose(emulators(), None);
        let is_alone = || app.controllers.writing.try_lock().is_err();
        let deadline = Deadline::after(std::time::Duration::from_secs(5));
        let turn = |only: Option<&PackId>, is_on, deadline: &Deadline| {
            turn(app, &packs, only, is_on, deadline, |pack, player| {
                assert!(is_alone(), "a setup could write now");
                Ok(vec![format!("{}{player}", pack.id)])
            })
        };
        let nes = PackId::parse("nes").unwrap();
        assert_eq!(if_still_ours(app, &packs[2], is_alone), Some(true));
        assert_eq!(turn(Some(&nes), false, &deadline).unwrap(), ["nes2", "nes1"]);
        assert_eq!(if_still_ours(app, &packs[2], || ()), None);
        assert_eq!(if_still_ours(app, &packs[0], || ()), Some(()), "only that one");

        let too_late = Deadline::after(std::time::Duration::ZERO);
        assert!(turn(None, false, &too_late).is_err());
        assert!(app.controllers.autoconfig.read().is_on(), "the page was told that it failed");
        turn(None, false, &deadline).unwrap();
        assert_eq!(if_still_ours(app, &packs[0], || ()), None);
    }

    // spec 06 R19
    #[test]
    fn a_place_is_freed_only_where_gamecore_wrote_it() {
        let packs = choose(emulators(), None);
        let free = |player: u8, switch: Value, only: Option<&str>| {
            let only = only.map(|id| PackId::parse(id).unwrap());
            release_in(&packs, &switch_of(switch), player, only.as_ref(), |chosen| {
                match chosen.pack.id.as_str() {
                    "gamecube" => Err(Error::bad_request("broken")),
                    id => Ok(vec![id.to_owned()]),
                }
            })
        };
        assert_eq!(free(1, json!({}), None), ["nes", "dolphin", "zeta"], "mGBA has nothing to take out");
        assert_eq!(free(3, json!({}), None), ["dolphin", "zeta"]);
        assert_eq!(free(2, json!({}), Some("nes")), ["nes"]);
        assert_eq!(free(1, json!({"packs": {"nes": false}}), Some("nes")), [""; 0]);
        assert_eq!(free(1, json!({"enabled": false}), None), [""; 0]);
    }
}
