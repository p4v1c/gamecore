//! What is checked and written before the program starts. Spec 05 §1.2.
//!
//! Emulators read their settings once, as they start, and write them as they leave. So every write here ends
//! before the start, or never happens: a late one goes through a `Deadline`.

use std::time::Duration;

use axum::http::StatusCode;
use platform::DesktopBlocker;

use super::{ending, sessions::Claim};
use crate::{
    App, bios, controllers,
    foundation::{Error, Event, errors::Result, worker::Deadline},
    packs::{self, LaunchPlan, PlanKind, UsbDevice},
    profiles::{self, Placement},
};

const LIMIT: Duration = Duration::from_secs(10);
/// A pad just connected takes 6 s to be written, and one the emulator does not know is dead in the game.
const PADS: Duration = Duration::from_secs(8);
/// A stalled disk costs settings a little old, never a game that will not start.
const SHORT: Duration = Duration::from_millis(200);
const HOOK: Duration = Duration::from_secs(3);
/// Longer: past it the game is refused, not started as things are.
const SAVES: Duration = Duration::from_secs(15);

/// Whether this can work at all. Touches nothing.
pub async fn check(app: &App, plan: &LaunchPlan) -> Result<()> {
    let desktop = app.machine.desktop_access.clone();
    let blocker = app.workers.run("desktop", LIMIT, move || Ok::<_, Error>(desktop.launch_blocker()));
    if let Some(blocker) = blocker.await? {
        return Err(Error::unavailable(match blocker {
            DesktopBlocker::NobodySignedIn => {
                "Nobody is logged on to the TV. Sign in on the PC, then try again."
            }
            DesktopBlocker::AnotherSession => {
                "GameCore is not running on the TV's desktop, so the game would open where nobody can see it. \
                 Restart GameCore from the TV."
            }
        }));
    }
    let (of_worker, of_plan) = (app.clone(), plan.clone());
    let refusal = app.workers.run("packs", LIMIT, move || Ok::<_, Error>(refusal(&of_worker, &of_plan)));
    match refusal.await? {
        Some(detail) => Err(Error::refused(StatusCode::FAILED_DEPENDENCY, detail)),
        None => Ok(()),
    }
}

/// The sentence of a game that would show a black screen, or an error box over the TV. Blocks.
fn refusal(app: &App, plan: &LaunchPlan) -> Option<String> {
    // A port runs without the emulator.
    if let (Some(pack), false) = (&plan.pack, plan.kind == PlanKind::Port) {
        let refused = packs::hooks(app, pack).and_then(|hooks| hooks.refusal(app, plan));
        let unmet = refused.or_else(|| bios::launch_blocker(app, &pack.id));
        if unmet.is_some() {
            return unmet;
        }
    }
    let rom = plan.rom.as_ref()?;
    let is_gone = !rom.try_exists().unwrap_or(false);
    is_gone.then(|| {
        let name = rom.file_stem().unwrap_or_default().to_string_lossy();
        format!("{name} is not there any more. If it is on a USB disk, plug the disk in again.")
    })
}

/// Everything the program must find when it starts. Only the saves can refuse the launch.
pub async fn prepare(app: &App, claim: &Claim, mut plan: LaunchPlan) -> Result<(LaunchPlan, Placement)> {
    let is_port = plan.kind == PlanKind::Port;
    if !is_port {
        say_missing_accessory(app, &plan).await;
    }
    // An application reads no settings of ours, and the wait cost Steam 7 s of a press that did nothing.
    if plan.kind != PlanKind::App {
        await_pads(app, &plan).await;
        if let (Some(pack), false) = (&plan.pack, is_port) {
            let _ =
                tokio::time::timeout(SHORT * 2, controllers::release_stale_slots(app, &pack.id, SHORT)).await;
        }
    }
    let placement = place_saves(app, claim, &plan).await?;
    if let (Some(pack), false) = (plan.pack.clone(), is_port) {
        if plan.rom.is_some() {
            in_time(app, "the settings of this game", SHORT, &plan, profiles::apply_game_settings).await;
            let prepare = {
                let pack = pack.clone();
                move |app: &App, plan: &LaunchPlan, deadline: &Deadline| match packs::hooks(app, &pack) {
                    Some(hooks) => hooks.prepare(app, plan, deadline),
                    None => Ok(None),
                }
            };
            let remark = in_time(app, "the pack's own preparation", HOOK, &plan, prepare).await;
            if let Some(detail) = remark.flatten() {
                notice(app, &plan, detail);
            }
        }
        let pads = controllers::pads(app);
        let (of_command, of_pack) = (pads.clone(), pack.clone());
        let changed = in_time(app, "the command of the pack", HOOK, &plan, move |app, plan, _| {
            let mut plan = plan.clone();
            if let Some(hooks) = packs::hooks(app, &of_pack) {
                hooks.command(app, &mut plan, &of_command)?;
            }
            Ok(plan)
        });
        plan = changed.await.unwrap_or(plan);
        in_time(app, "the numbers of the pads", HOOK, &plan, move |app, plan, deadline| {
            let Some(owner) = packs::owner(app, &pack.id) else { return Ok(()) };
            let renumber = || packs::pads::renumber(app, plan, &pads, deadline);
            controllers::if_ours(app, &owner.id, renumber)?.unwrap_or(Ok(()))
        })
        .await;
        packs::through_session(app, &mut plan);
    }
    Ok((plan, placement))
}

/// One step that must never stop a launch: slow or broken, it is left out. Nothing of it is written once this
/// returns.
async fn in_time<T: Send + 'static>(
    app: &App,
    what: &str,
    limit: Duration,
    plan: &LaunchPlan,
    work: impl FnOnce(&App, &LaunchPlan, &Deadline) -> Result<T> + Send + 'static,
) -> Option<T> {
    let deadline = Deadline::after(limit);
    let (of_worker, of_plan, until) = (app.clone(), plan.clone(), deadline.clone());
    let done = app.workers.run("launch files", limit, move || work(&of_worker, &of_plan, &until)).await;
    match done {
        Ok(done) => Some(done),
        Err(error) => {
            log::warn!("{}: {what} left as is: {}", plan.game.game_key, error.words());
            let closed = app.workers.run("launch files", HOOK, move || {
                deadline.close();
                Ok::<_, Error>(())
            });
            if closed.await.is_err() {
                log::warn!("{}: {what} may still be written", plan.game.game_key);
            }
            None
        }
    }
}

fn notice(app: &App, plan: &LaunchPlan, detail: String) {
    log::info!("{}: {detail}", plan.game.game_key);
    app.events.send(&Event::GameNotice { game: plan.game.clone(), detail });
}

async fn await_pads(app: &App, plan: &LaunchPlan) {
    let waited = tokio::time::timeout(PADS + SHORT, controllers::await_profiled(app, PADS)).await;
    let mut late = waited.unwrap_or_default();
    if late.is_empty() {
        return;
    }
    late.sort();
    late.dedup();
    let detail = format!(
        "{} was not configured in time — if it does not work in game, quit and start again",
        late.join(", ")
    );
    notice(app, plan, detail);
}

/// Said, never a refusal, and only to somebody who holds no pad: the others would read it before each game.
async fn say_missing_accessory(app: &App, plan: &LaunchPlan) {
    let Some(pack) = plan.pack.as_ref().filter(|pack| !pack.usb.is_empty()) else { return };
    if !controllers::pads(app).is_empty() {
        return;
    }
    let usb = app.machine.usb.clone();
    // What cannot be listed is not missing.
    let Ok(present) = app.workers.run("usb", HOOK, move || usb.inventory()).await else { return };
    let sentence = |device: &UsbDevice| {
        let label = device.label.as_deref().filter(|label| !label.is_empty()).unwrap_or(&device.vid_pid);
        format!("{label} ({}) is not plugged in. {}", device.vid_pid, device.note)
    };
    let is_missing = |device: &&UsbDevice| !present.contains_key(&device.vid_pid.to_lowercase());
    let missing: Vec<_> = pack.usb.iter().filter(is_missing).map(sentence).collect();
    if !missing.is_empty() {
        notice(app, plan, format!("{}: {}", plan.label, missing.join(" ")));
    }
}

/// A failure refuses the launch: the game would write into the saves of somebody else.
async fn place_saves(app: &App, claim: &Claim, plan: &LaunchPlan) -> Result<Placement> {
    let run = claim.run;
    let (of_task, of_plan) = (app.clone(), plan.clone());
    let mut placing = tokio::spawn(async move { profiles::place_saves(&of_task, run, &of_plan).await });
    let placed = match tokio::time::timeout(SAVES, &mut placing).await {
        Ok(placed) => placed.unwrap_or_else(|fault| Err(fault.into())),
        Err(_) => {
            // It still runs. What it places is given back as it ends, under a number no other game gets.
            claim.burn_run();
            let app = app.clone();
            tokio::spawn(async move {
                let _ = placing.await;
                ending::release_saves(&app, run).await;
            });
            Err(Error::unavailable(format!("not placed after {SAVES:?}")))
        }
    };
    match placed {
        Ok(placement) => Ok(placement),
        Err(error) => {
            log::error!("{}: its saves were not placed: {}", plan.game.game_key, error.words());
            Err(Error::refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not set up this profile's saves, so the game did not start.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use platform::Os;
    use serde_json::json;

    use super::*;
    use crate::{foundation::PackId, launch::tests::plan, server::testing::TestServer};

    // spec 05 R7
    #[tokio::test]
    async fn a_step_that_fails_or_hangs_changes_nothing_and_stops_nothing() {
        let server = TestServer::start();
        let (app, plan) = (&server.app, plan("nes", "a.nes", PlanKind::Game, None));
        let failed = in_time(app, "x", HOOK, &plan, |_, _, _| Err::<(), _>(Error::bad_request("broken")));
        assert_eq!(failed.await, None);
        let (says, said) = std::sync::mpsc::channel();
        let slow = in_time(app, "x", Duration::from_millis(20), &plan, move |_, _, deadline| {
            std::thread::sleep(Duration::from_millis(200));
            says.send(deadline.commit(|| ())).unwrap();
            Ok(())
        });
        assert_eq!(slow.await, None);
        assert_eq!(said.recv_timeout(Duration::from_secs(20)).unwrap(), None, "it wrote behind the game");
    }

    // spec 05 R8
    #[test]
    fn pads_the_owner_sets_up_are_not_numbered() {
        let server = TestServer::on(Os::Windows);
        let folder = server.app.paths.roots().root.join("catalog/nes");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../catalog/nes/pack.json"),
            folder.join("pack.json"),
        )
        .unwrap();
        let nes = PackId::parse("nes").unwrap();
        let is_written = || controllers::if_ours(&server.app, &nes, || ()).unwrap().is_some();
        assert!(is_written());
        let switch = json!({"enabled": true, "packs": {"nes": false}}).to_string();
        std::fs::create_dir_all(server.app.paths.config()).unwrap();
        std::fs::write(server.app.paths.config_file("controller-autoconfig.json"), switch).unwrap();
        assert!(!is_written());
    }
}
