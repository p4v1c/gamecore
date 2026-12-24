//! The words after `gamecore-port`.

pub const USAGE: &str = r"usage: gamecore-port [list | allow <console>\<file>... | remove <console>\<file>...]
       gamecore-port add [<console>] <game> [--name NAME]
       gamecore-port add <console> <folder or program> [--name NAME] [--args=ARGS] [--saves FOLDER]...";

pub const HELP: &str = r"gamecore-port: choose which PC games GameCore may start.

  gamecore-port                                     ask about each game that waits
  gamecore-port list                                what is allowed, what waits, what can be added
  gamecore-port allow <console>\<file>...           ask about these files only
  gamecore-port remove <console>\<file>...          GameCore no longer starts them
  gamecore-port add [<console>] <game>              download a game that `list` names
  gamecore-port add <console> <folder or program>   put a game of this PC in the library

With add:
  --name NAME      its name in the library (by default the game's, the folder's or the program's)
  --args=ARGS      what to add to the program's command line
  --saves FOLDER   a folder it saves in, so that each profile has its own saves. May be repeated";

#[derive(Debug, PartialEq, Eq)]
pub enum Order {
    /// No word at all, which is what a double-click does.
    Waiting,
    List,
    Allow(Vec<String>),
    Remove(Vec<String>),
    Add(NewGame),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct NewGame {
    pub console: Option<String>,
    /// A name of `list`, a folder or a program.
    pub game: String,
    pub name: Option<String>,
    pub args: String,
    pub saves: Vec<String>,
}

pub fn asks_for_help(words: &[String]) -> bool {
    words.iter().any(|word| word == "-h" || word == "--help")
}

/// A sentence for what cannot be understood.
pub fn read(words: &[String]) -> Result<Order, String> {
    let Some((command, rest)) = words.split_first() else { return Ok(Order::Waiting) };
    let files = || match rest {
        [] => Err(format!("{command}: which files?")),
        files => Ok(files.to_vec()),
    };
    match command.as_str() {
        "list" if rest.is_empty() => Ok(Order::List),
        "allow" => files().map(Order::Allow),
        "remove" => files().map(Order::Remove),
        "add" => new_game(rest).map(Order::Add),
        _ => Err(format!("cannot understand: {}", words.join(" "))),
    }
}

fn new_game(words: &[String]) -> Result<NewGame, String> {
    let mut game = NewGame::default();
    let mut names = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if !word.starts_with("--") {
            names.push(word.clone());
            continue;
        }
        let (option, value) = match word.split_once('=') {
            Some((option, value)) => (option, Some(value.to_owned())),
            None => (word.as_str(), words.next().cloned()),
        };
        let value = value.ok_or_else(|| format!("{option}: what?"))?;
        match option {
            "--name" => game.name = Some(value),
            "--args" => game.args = value,
            "--saves" => game.saves.push(value),
            _ => return Err(format!("add: no option named {option}")),
        }
    }
    game.game = names.pop().ok_or("add: which game?")?;
    game.console = names.pop();
    if !names.is_empty() {
        return Err("too many names: put a path with spaces between quotes".to_owned());
    }
    Ok(game)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(line: &[&str]) -> Result<Order, String> {
        read(&line.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn the_words_of_a_person_are_understood() {
        assert_eq!(order(&[]), Ok(Order::Waiting));
        assert_eq!(order(&["list"]), Ok(Order::List));
        assert_eq!(order(&["allow", "a", "b"]), Ok(Order::Allow(vec!["a".into(), "b".into()])));
        assert!(asks_for_help(&["add".into(), "--help".into()]) && !asks_for_help(&["help".into()]));
        let line =
            ["add", "switch2", "D:\\G", "--args=--full -x", "--saves", "a", "--saves=b", "--name", "G"];
        let game = NewGame {
            console: Some("switch2".into()),
            game: "D:\\G".into(),
            name: Some("G".into()),
            args: "--full -x".into(),
            saves: vec!["a".into(), "b".into()],
        };
        assert_eq!(order(&line), Ok(Order::Add(game)));
        for wrong in [
            &["alow", "x"][..],
            &["allow"],
            &["list", "x"],
            &["add"],
            &["add", "a", "b", "c"],
            &["add", "a", "--sav", "x"],
            &["add", "a", "--name"],
        ] {
            assert!(order(wrong).is_err(), "{wrong:?}");
        }
    }
}
