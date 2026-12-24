//! The sessions as everybody outside sees them: `/games/session`, `game:running`. Spec 01 §2.10.

use serde::Serialize;

use crate::foundation::{GameKey, RunId};

/// The fields of the game in front, absent when there is none, and `background` when some are suspended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SessionView {
    #[serde(flatten)]
    pub front: Option<SessionRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub background: Vec<SessionRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionRow {
    #[serde(flatten)]
    pub game: GameKey,
    /// Empty for an application.
    pub rom_path: String,
    pub session: RunId,
    pub state: SessionState,
    pub kind: SessionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    Game,
    App,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::foundation::SystemId;

    #[test]
    fn the_shape_is_the_present_one() {
        let game = GameKey { game_key: "a.nes".into(), system_id: SystemId::parse("nes").unwrap() };
        let row = SessionRow {
            game,
            rom_path: "/r/a.nes".into(),
            session: RunId(2),
            state: SessionState::Foreground,
            kind: SessionKind::Game,
        };
        let front = json!({"game_key": "a.nes", "system_id": "nes", "rom_path": "/r/a.nes", "session": 2,
            "state": "foreground", "kind": "game"});
        let view = SessionView { front: Some(row.clone()), background: vec![] };
        assert_eq!(serde_json::to_value(view).unwrap(), front);
        let held = SessionView { front: None, background: vec![row] };
        assert_eq!(serde_json::to_value(held).unwrap(), json!({"background": [front]}));
    }
}
