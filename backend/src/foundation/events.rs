//! Everything GameCore says on `/ws`, in one place. Spec 01 §2.10.

use std::{
    cell::Cell,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::{GameKey, RunId};
use crate::{
    controllers::PadBattery,
    launch::{SessionRow, SessionView},
};

/// Events a slow client may be behind before it is closed.
const PLACES: usize = 256;

/// The names and fields are read by the interface, the themes and the addons: they never change.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", content = "data")]
pub enum Event {
    #[serde(rename = "game:loading")]
    GameLoading {
        #[serde(flatten)]
        game: GameKey,
        timeout_s: f64,
    },
    #[serde(rename = "game:ready")]
    GameReady {
        #[serde(flatten)]
        game: GameKey,
        reason: String,
    },
    #[serde(rename = "game:started")]
    GameStarted {
        #[serde(flatten)]
        game: GameKey,
        session: RunId,
    },
    /// The game's window is in front, or never came.
    #[serde(rename = "game:presented")]
    GamePresented {
        #[serde(flatten)]
        game: GameKey,
        session: RunId,
        window: bool,
    },
    /// Sent to each client as it connects. Without a game: `{}`, which is an answer too.
    #[serde(rename = "game:running")]
    GameRunning(SessionView),
    #[serde(rename = "game:backgrounded")]
    GameBackgrounded {
        #[serde(flatten)]
        game: SessionRow,
        state_snapshot: SessionView,
    },
    #[serde(rename = "game:foregrounded")]
    GameForegrounded {
        #[serde(flatten)]
        game: SessionRow,
        state_snapshot: SessionView,
    },
    #[serde(rename = "game:finished")]
    GameFinished {
        #[serde(flatten)]
        game: GameKey,
        /// Seconds played.
        elapsed: u64,
        session: RunId,
    },
    #[serde(rename = "game:failed")]
    GameFailed {
        #[serde(flatten)]
        game: GameKey,
        detail: String,
    },
    #[serde(rename = "game:notice")]
    GameNotice {
        #[serde(flatten)]
        game: GameKey,
        detail: String,
    },

    #[serde(rename = "gp:connected")]
    PadConnected {
        player: Option<u8>,
        label: String,
        vendor: String,
        product: String,
        unmapped: bool,
        unconfigured: Vec<String>,
        #[serde(rename = "autoconfigOff")]
        autoconfig_off: Vec<String>,
    },
    #[serde(rename = "gp:disconnected")]
    PadDisconnected { player: Option<u8>, label: String },
    #[serde(rename = "gp:controllers")]
    Pads { controllers: Vec<PadBattery> },
    #[serde(rename = "gp:battery")]
    PadBatteryLow { name: String, player: Option<u8>, level: u8, threshold: u8 },
    /// `action`: `home`, `backgrounded` or `failed`; `gesture`: `guide` or `start+select`.
    #[serde(rename = "gp:guide")]
    PadGuide { action: &'static str, gesture: &'static str },

    #[serde(rename = "standby:screensaver")]
    StandbyScreensaver {},
    #[serde(rename = "standby:sleep")]
    StandbySleep {},
    #[serde(rename = "standby:exit")]
    StandbyExit {},
    #[serde(rename = "power:sleeping")]
    PowerSleeping {},
    #[serde(rename = "power:resumed")]
    PowerResumed { resumes: u64 },

    /// What the shell draws around the game, as `bezels` describes it.
    #[serde(rename = "bezel:show")]
    BezelShow(Value),
    /// Whether the game's own window has the keyboard.
    #[serde(rename = "bezel:focus")]
    BezelFocus { active: bool },
    #[serde(rename = "bezel:stop")]
    BezelStop {},

    /// A volume and its `stable_path`, as `library` describes it.
    #[serde(rename = "storage:mounted")]
    StorageMounted(Value),
    #[serde(rename = "storage:failed")]
    StorageFailed { device: String, label: String, detail: String },
    #[serde(rename = "storage:removed")]
    StorageRemoved { device: String, label: String, mountpoint: String },
    #[serde(rename = "storage:lost")]
    StorageLost {
        device: String,
        label: String,
        mountpoint: String,
        #[serde(flatten)]
        game: GameKey,
        detail: String,
    },

    #[serde(rename = "bios:filed")]
    BiosFiled { filed: Vec<FiledBios>, attention: usize },
    #[serde(rename = "catalog:log")]
    CatalogLog { line: String },
    #[serde(rename = "catalog:done")]
    CatalogDone { action: String, id: String, success: bool, message: String },
    /// What the signed channel brought, as `packs` describes it.
    #[serde(rename = "catalog:updated")]
    CatalogUpdated(Value),

    #[serde(rename = "update:log")]
    UpdateLog { line: String },
    #[serde(rename = "update:done")]
    UpdateDone { success: bool, code: i32 },
    #[serde(rename = "addon:log")]
    AddonLog { line: String },
    #[serde(rename = "addon:done")]
    AddonDone { action: &'static str, name: String, success: bool },

    #[serde(rename = "theme:changed")]
    ThemeChanged { active: Option<String> },
    /// The profile, as `profiles` describes it.
    #[serde(rename = "profiles:changed")]
    ProfilesChanged { active: Value },
    /// Playtime rows moved, or another profile plays: read them again.
    #[serde(rename = "playtime:rekeyed")]
    PlaytimeRekeyed { moved: usize },

    /// The switches of the Discord page and `open`, as `discord` describes them.
    #[serde(rename = "discord:state")]
    DiscordState(Value),
    #[serde(rename = "wifi:portal")]
    WifiPortal { ssid: String, url: String },
    #[serde(rename = "audio:changed")]
    AudioChanged { volume: u8, muted: bool },

    /// Sent by an addon, under its own name. `addons` refuses names with a `:`, which are GameCore's.
    #[serde(skip)]
    Addon { name: String, data: Value },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FiledBios {
    pub label: String,
    pub system: String,
}

impl Event {
    /// One text frame: `{"event": ..., "data": {...}}`.
    pub fn to_frame(&self) -> String {
        let frame = match self {
            Self::Addon { name, data } => Ok(json!({"event": name, "data": data}).to_string()),
            event => serde_json::to_string(event),
        };
        frame.unwrap_or_else(|error| {
            log::error!("an event could not be written: {error}");
            json!({"event": "error", "data": {}}).to_string()
        })
    }
}

/// Events a `Flow` sends before the screens are waited for.
const AHEAD: usize = PLACES / 4;
/// `/ws` closes a client that takes nothing for two seconds: this one is behind it.
const SLOWEST_SCREEN: Duration = Duration::from_secs(3);

/// The bus. Each event is turned into text once, and every client gets them in the order they were sent.
pub struct Events(broadcast::Sender<Arc<str>>);

impl Default for Events {
    fn default() -> Self {
        Self(broadcast::channel(PLACES).0)
    }
}

impl Events {
    pub fn send(&self, event: &Event) {
        // Nobody listening is no error.
        let _ = self.0.send(event.to_frame().into());
    }

    /// For news that may come by the thousand, all from one thread.
    pub fn flow(&self) -> Flow<'_> {
        Flow { events: self, sent: Cell::new(0) }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<str>> {
        self.0.subscribe()
    }

    /// Whether a screen is there to hear the news.
    pub fn has_clients(&self) -> bool {
        self.listeners() > 0
    }

    pub fn listeners(&self) -> usize {
        self.0.receiver_count()
    }
}

/// Lets the screens keep up: `/ws` closes a client that is `PLACES` events behind.
pub struct Flow<'a> {
    events: &'a Events,
    sent: Cell<usize>,
}

impl Flow<'_> {
    /// Blocks, now and then, until every screen has taken what was sent.
    pub fn send(&self, event: &Event) {
        self.sent.set(self.sent.get() + 1);
        if !self.sent.get().is_multiple_of(AHEAD) {
            return self.events.send(event);
        }
        let mut news = self.events.subscribe();
        self.events.send(event);
        // The first event since, this one or one just before it. The bus lets go of it when all have taken it.
        let Ok(frame) = news.try_recv() else { return };
        drop(news);
        let end = Instant::now() + SLOWEST_SCREEN;
        while Arc::strong_count(&frame) > 1 && Instant::now() < end {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::SystemId;

    fn game() -> GameKey {
        GameKey { game_key: "Zelda.nes".into(), system_id: SystemId::parse("nes").unwrap() }
    }

    #[test]
    fn frames_have_the_shape_the_interface_reads() {
        for (event, frame) in [
            (Event::StandbyExit {}, r#"{"event":"standby:exit","data":{}}"#),
            (
                Event::GameStarted { game: game(), session: RunId(3) },
                r#"{"event":"game:started","data":{"game_key":"Zelda.nes","system_id":"nes","session":3}}"#,
            ),
            (Event::GameRunning(SessionView::default()), r#"{"event":"game:running","data":{}}"#),
            (Event::ThemeChanged { active: None }, r#"{"event":"theme:changed","data":{"active":null}}"#),
            (
                Event::Addon { name: "rom_uploaded".into(), data: json!({"system_id": "nes"}) },
                r#"{"event":"rom_uploaded","data":{"system_id":"nes"}}"#,
            ),
        ] {
            assert_eq!(event.to_frame(), frame);
        }
    }

    #[test]
    fn the_bus_knows_whether_somebody_listens() {
        let events = Events::default();
        assert!(!events.has_clients());
        events.send(&Event::StandbyExit {});
        let mut client = events.subscribe();
        assert!(events.has_clients());
        events.send(&Event::PowerSleeping {});
        assert!(client.try_recv().unwrap().contains("power:sleeping"));
    }
}
