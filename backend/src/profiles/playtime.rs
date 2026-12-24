//! The hours of each game, by profile. Spec 04 §1.2. Everything blocks.
//!
//! The first profile's rows stay in `playtime`, where they were before profiles; `profile_playtime` holds
//! everybody else's.

use std::time::Duration;

use jiff::ZonedDateTime;
use rusqlite::params;
use serde::Serialize;

use super::people;
use crate::{
    App,
    foundation::{GameKey, SystemId, errors::Result, text},
};

/// Shorter is a crash at the start, not play.
const SHORTEST: u64 = 5;

/// Whose hours are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    ActiveProfile,
    Everybody,
}

/// A row of `/playtime`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayRow {
    #[serde(flatten)]
    pub game: GameKey,
    pub total_secs: u64,
    pub session_count: u64,
    /// Compared as text.
    pub last_played: Option<String>,
}

/// Latest first.
pub fn playtime(app: &App, scope: Scope) -> Result<Vec<PlayRow>> {
    const FIRST: &str = "SELECT game_key, system_id, total_secs, session_count, last_played
        FROM playtime WHERE ?1 = ?1 ORDER BY last_played DESC";
    const OTHER: &str = "SELECT game_key, system_id, total_secs, session_count, last_played
        FROM profile_playtime WHERE profile_id = ?1 ORDER BY last_played DESC";
    const EVERYBODY: &str =
        "SELECT game_key, system_id, sum(total_secs), sum(session_count), max(last_played)
        FROM (SELECT game_key, system_id, total_secs, session_count, last_played FROM playtime UNION ALL
              SELECT game_key, system_id, total_secs, session_count, last_played FROM profile_playtime)
        WHERE ?1 = ?1 GROUP BY system_id, game_key ORDER BY max(last_played) DESC";

    let active = people::active(app)?;
    let query = match scope {
        Scope::Everybody => EVERYBODY,
        Scope::ActiveProfile if active.primary => FIRST,
        Scope::ActiveProfile => OTHER,
    };
    app.db.run(|connection| {
        let mut query = connection.prepare(query)?;
        let rows = query.query_map([active.id.as_str()], |row| {
            // A name no tile can have: written by hand, and of no use to anybody.
            let Some(system_id) = SystemId::parse(&row.get::<_, String>(1)?) else { return Ok(None) };
            let count = |column| row.get(column).map(|count: i64| u64::try_from(count).unwrap_or_default());
            Ok(Some(PlayRow {
                game: GameKey { game_key: row.get(0)?, system_id },
                total_secs: count(2)?,
                session_count: count(3)?,
                last_played: row.get(4)?,
            }))
        })?;
        rows.filter_map(|row| row.transpose()).collect()
    })
}

/// Adds one session to the profile that started it, or to the active one when that one is gone. A crash at the start and the settings window of an emulator are
/// not play.
pub fn add_playtime(
    app: &App,
    player: Option<&str>,
    game: &GameKey,
    played: Duration,
    ended: ZonedDateTime,
) -> Result<()> {
    if played.as_secs() <= SHORTEST || game.game_key == settings_key(&game.system_id) {
        return Ok(());
    }
    let player = match player.and_then(|id| people::find(app, id).ok()) {
        Some(player) => player,
        None => people::active(app)?,
    };
    let ended = text::utc_text(ended.timestamp());
    let (key, system) = (&game.game_key, game.system_id.as_str());
    let secs = i64::try_from(played.as_secs())?;
    app.db.run(|connection| {
        if player.primary {
            connection.execute(
                "INSERT INTO playtime (game_key, system_id, total_secs, session_count, last_played)
                 VALUES (?1, ?2, ?3, 1, ?4)
                 ON CONFLICT (system_id, game_key) DO UPDATE SET total_secs = total_secs + excluded.total_secs,
                     session_count = session_count + 1, last_played = excluded.last_played",
                params![key, system, secs, ended],
            )
        } else {
            connection.execute(
                "INSERT INTO profile_playtime
                     (game_key, system_id, total_secs, session_count, last_played, profile_id)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5)
                 ON CONFLICT (profile_id, system_id, game_key) DO UPDATE SET
                     total_secs = total_secs + excluded.total_secs,
                     session_count = session_count + 1, last_played = excluded.last_played",
                params![key, system, secs, ended, player.id.as_str()],
            )
        }
    })?;
    Ok(())
}

/// The key of the window where the player changes the settings of an emulator.
pub fn settings_key(system: &SystemId) -> String {
    format!("{system}:settings")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{profiles::people, server::testing::TestServer};

    fn game(system: &str, key: &str) -> GameKey {
        GameKey { game_key: key.into(), system_id: SystemId::parse(system).unwrap() }
    }

    fn play(app: &App, game: &GameKey, secs: u64, ended: &str) {
        add_playtime(app, None, game, Duration::from_secs(secs), ended.parse().unwrap()).unwrap();
    }

    fn totals(app: &App, scope: Scope) -> Vec<(String, u64, u64)> {
        let rows = playtime(app, scope).unwrap();
        rows.into_iter().map(|row| (row.game.game_key, row.total_secs, row.session_count)).collect()
    }

    fn second_profile(app: &App) -> String {
        let first = people::active(app).unwrap();
        let name = people::Edit { name: Some("Maple".into()), ..Default::default() };
        people::update(app, first.id.as_str(), name).unwrap();
        people::create(app, "Robin", None, None).unwrap().id.to_string()
    }

    // spec 04 R14; spec 01 R34
    #[test]
    fn each_profile_has_its_own_hours_and_everybody_has_the_sum() {
        let server = TestServer::start();
        let (app, zelda, mario) = (&server.app, game("nes", "zelda.nes"), game("nes", "mario.nes"));
        play(app, &zelda, 60, "2026-01-01T10:00:00.5+01:00[Europe/Paris]");
        play(app, &zelda, 40, "2026-01-02T10:00:00Z[UTC]");
        let robin = second_profile(app);
        people::switch(app, &robin, Default::default()).unwrap();
        assert!(playtime(app, Scope::ActiveProfile).unwrap().is_empty());
        play(app, &mario, 30, "2026-01-04T10:00:00Z[UTC]");
        play(app, &zelda, 7, "2026-01-03T10:00:00Z[UTC]");
        play(app, &zelda, 8, "2026-01-03T11:00:00Z[UTC]");
        assert_eq!(
            totals(app, Scope::ActiveProfile),
            [("mario.nes".into(), 30, 1), ("zelda.nes".into(), 15, 2)]
        );
        assert_eq!(
            totals(app, Scope::Everybody),
            [("mario.nes".into(), 30, 1), ("zelda.nes".into(), 115, 4)]
        );
        let first = people::list(app).unwrap()["profiles"][0]["id"].as_str().unwrap().to_owned();
        people::switch(app, &first, Default::default()).unwrap();
        let rows = playtime(app, Scope::ActiveProfile).unwrap();
        assert_eq!((rows.len(), rows[0].total_secs), (1, 100));
        assert_eq!(rows[0].last_played.as_deref(), Some("2026-01-02T10:00:00+00:00"));
    }

    // spec 04 R17
    #[test]
    fn the_same_file_name_on_two_consoles_is_two_rows() {
        let server = TestServer::start();
        play(&server.app, &game("ps1", "Same.chd"), 60, "2026-01-01T10:00:00Z[UTC]");
        play(&server.app, &game("saturn", "Same.chd"), 70, "2026-01-02T10:00:00Z[UTC]");
        assert_eq!(playtime(&server.app, Scope::ActiveProfile).unwrap().len(), 2);
    }

    // spec 04 R16; the settings window was billed as a game (X6)
    #[test]
    fn a_crash_at_the_start_and_a_settings_window_are_not_play() {
        let server = TestServer::start();
        play(&server.app, &game("nes", "zelda.nes"), 5, "2026-01-01T10:00:00Z[UTC]");
        play(&server.app, &game("nes", "zelda.nes"), 0, "2026-01-01T10:00:00Z[UTC]");
        play(&server.app, &game("nes", "nes:settings"), 600, "2026-01-01T10:00:00Z[UTC]");
        assert!(playtime(&server.app, Scope::Everybody).unwrap().is_empty());
        play(&server.app, &game("video", "video"), 6, "2026-01-01T10:00:00Z[UTC]");
        assert_eq!(totals(&server.app, Scope::Everybody), [("video".into(), 6, 1)], "an application counts");
    }
}
