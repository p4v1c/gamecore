//! Which file stands for which game. The name of a file is what play time, favourites and covers go by: it is
//! chosen once for a game and kept, also when the game is renamed.

use std::collections::{BTreeMap, BTreeSet};

pub struct Wanted {
    pub id: String,
    /// Those it may have, the best one first.
    pub names: Vec<String>,
    /// `false`: it keeps the file it has, and gets no new one.
    pub is_ready: bool,
}

/// `ours`: the files of this folder that we wrote, each with the id it holds. `gone`: those of them whose game
/// is surely not installed any more. `others`: the names, in lower case, of the player's own files.
///
/// Gives which game each file is for. A file of `gone` that is not in it is to be deleted: one whose name fits
/// goes to a game that was installed again, or bought elsewhere, and its hours with it.
pub fn plan(
    games: &[Wanted],
    ours: &BTreeMap<String, String>,
    gone: &BTreeSet<String>,
    others: &BTreeSet<String>,
) -> BTreeMap<String, usize> {
    let mut files = BTreeMap::new();
    let mut has_one = BTreeSet::new();
    for (name, id) in ours {
        if let Some(at) = games.iter().position(|game| game.id == *id)
            && has_one.insert(at)
        {
            files.insert(name.clone(), at);
        }
    }
    // Without case: on many disks two spellings are one file.
    let mut taken = others.clone();
    taken.extend(ours.keys().filter(|name| !gone.contains(*name)).map(|name| name.to_lowercase()));
    let mut free: BTreeMap<String, &String> = gone.iter().map(|name| (name.to_lowercase(), name)).collect();
    for (at, game) in games.iter().enumerate() {
        if !game.is_ready || has_one.contains(&at) {
            continue;
        }
        if let Some(name) = game.names.iter().find(|name| !taken.contains(&name.to_lowercase())) {
            let key = name.to_lowercase();
            files.insert(free.remove(&key).unwrap_or(name).clone(), at);
            taken.insert(key);
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(id: &str, name: &str) -> Wanted {
        Wanted { id: id.into(), names: vec![name.into(), format!("{name} - {id}")], is_ready: true }
    }

    fn files(plan: &BTreeMap<String, usize>) -> Vec<(&str, usize)> {
        plan.iter().map(|(name, at)| (name.as_str(), *at)).collect()
    }

    #[test]
    fn a_name_is_kept_and_a_free_one_is_given_again() {
        let games = [wanted("1", "Celeste 2"), wanted("2", "Hades"), wanted("3", "Portal")];
        let ours = [("Celeste", "1"), ("hades", "9"), ("Old", "8")];
        let ours: BTreeMap<_, _> = ours.map(|(name, id)| (name.to_owned(), id.to_owned())).into();
        let gone = ["hades".to_owned(), "Old".to_owned()].into();
        let others = ["portal".to_owned()].into();
        let found = plan(&games, &ours, &gone, &others);
        assert_eq!(files(&found), [("Celeste", 0), ("Portal - 3", 2), ("hades", 1)]);
    }

    #[test]
    fn two_games_never_share_a_file_and_one_under_way_waits() {
        let mut games = [wanted("1", "Doom"), wanted("2", "Doom"), wanted("3", "Quake")];
        games[2].is_ready = false;
        let none = BTreeMap::new();
        let found = plan(&games, &none, &BTreeSet::new(), &BTreeSet::new());
        assert_eq!(files(&found), [("Doom", 0), ("Doom - 2", 1)]);
        let ours = BTreeMap::from([("Quake".to_owned(), "3".to_owned())]);
        let found = plan(&games, &ours, &BTreeSet::new(), &BTreeSet::new());
        assert!(files(&found).contains(&("Quake", 2)), "it keeps the file it has");
    }
}
