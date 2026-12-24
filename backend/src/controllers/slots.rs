//! Who is player 1. Spec 06 §1.2.
//!
//! In memory only: after a restart the places are given again, in the order of the devices.

use std::collections::BTreeMap;

/// Player numbers, from 1, by the key of the pad that holds each.
#[derive(Debug, Default)]
pub struct Slots(BTreeMap<u8, String>);

impl Slots {
    pub fn player_of(&self, key: &str) -> Option<u8> {
        self.0.iter().find(|(_, holder)| *holder == key).map(|(player, _)| *player)
    }

    /// The place of this pad: the one it has, or the lowest free one.
    pub fn take(&mut self, key: &str) -> u8 {
        if let Some(player) = self.player_of(key) {
            return player;
        }
        let player = (1..=u8::MAX).find(|player| !self.0.contains_key(player)).unwrap_or(u8::MAX);
        self.0.insert(player, key.to_owned());
        player
    }

    pub fn leave(&mut self, key: &str) -> Option<u8> {
        let player = self.player_of(key)?;
        self.0.remove(&player);
        Some(player)
    }

    /// Closes the gaps: the last pad left becomes player 1. Never while a game lives, even a suspended one,
    /// which would come back to listen to the former place.
    pub fn close_up(&mut self) {
        self.0 = (1..).zip(std::mem::take(&mut self.0).into_values()).collect();
    }

    pub fn occupied(&self) -> Vec<u8> {
        self.0.keys().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 06 R10
    #[test]
    fn the_lowest_free_place_is_given_first() {
        let mut slots = Slots::default();
        assert_eq!((slots.take("a"), slots.take("b"), slots.take("c")), (1, 2, 3));
        assert_eq!(slots.leave("a"), Some(1));
        assert_eq!((slots.take("d"), slots.take("b")), (1, 2));
        assert_eq!(slots.leave("x"), None);
    }

    // spec 06 R11
    #[test]
    fn the_last_pad_left_becomes_player_one() {
        let mut slots = Slots::default();
        for key in ["a", "b", "c"] {
            slots.take(key);
        }
        slots.leave("a");
        slots.close_up();
        assert_eq!((slots.player_of("b"), slots.player_of("c")), (Some(1), Some(2)));
        assert_eq!(slots.occupied(), [1, 2]);
    }
}
