//! `gamecore port`, called `gamecore-port` by people: which PC games GameCore may start.
//!
//! The only writer of the permissions, and a person answers every question it asks. Nothing in the server
//! starts it, so no request from the network can.

mod add;
mod arguments;
mod fetch;
mod questions;
mod recipes;
mod shelf;

use std::{
    io::{self, BufRead, Write},
    process::ExitCode,
};

use platform::{PortDesk, roots::Roots};

use self::arguments::Order;
use crate::{
    App,
    foundation::{Error, config::Config, errors::Result},
};

/// Our own mark on the second start, the one Windows gave the rights to.
const ELEVATED: &str = "--elevated";

/// `gamecore port <...>`.
pub fn port_command(args: &[String]) -> ExitCode {
    let is_elevated = args.first().is_some_and(|arg| arg == ELEVATED);
    let words = args.get(usize::from(is_elevated)..).unwrap_or_default();
    if arguments::asks_for_help(words) {
        println!("{}", arguments::HELP);
        return ExitCode::SUCCESS;
    }
    let order = match arguments::read(words) {
        Ok(order) => order,
        Err(sentence) => {
            eprintln!("{}\ngamecore-port: {sentence}", arguments::USAGE);
            return ExitCode::from(2);
        }
    };
    let machine = platform::real();
    let (code, is_own_window) = match machine.ports.command_desk(Roots::find(), args) {
        Ok(PortDesk::Elsewhere(code)) => return ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Ok(PortDesk::Here { roots, is_own_window }) => {
            let config = Config::read(&roots.root);
            let app = App::new(roots, config, machine);
            let (input, out) = (io::stdin(), io::stdout());
            let answer = carry_out(&app, &order, &mut input.lock(), &mut out.lock());
            let code = answer.unwrap_or_else(|error| {
                eprintln!("gamecore-port: {}", error.words());
                1
            });
            (code, is_own_window)
        }
        Err(platform::Error::Denied) => {
            eprintln!("Windows did not give the administrator rights. Nothing changed.");
            (1, words.is_empty())
        }
        Err(error) => {
            eprintln!("gamecore-port: {error}");
            (1, is_elevated || words.is_empty())
        }
    };
    if is_own_window {
        println!("\nPress Enter to close this window. ");
        let _ = io::stdin().lock().read_line(&mut String::new());
    }
    ExitCode::from(code)
}

fn carry_out(app: &App, order: &Order, input: &mut dyn BufRead, out: &mut dyn Write) -> Result<u8> {
    let tiles = crate::packs::tiles(app)?;
    let mut desk =
        Desk { app, consoles: shelf::consoles(app, &tiles)?, recipes: recipes::known(app)?, input, out };
    desk.obey(order)
}

/// One run of the command: the person in front of it, and what is on the shelf.
struct Desk<'a> {
    app: &'a App,
    consoles: Vec<shelf::Console>,
    recipes: Vec<(String, recipes::Recipe)>,
    input: &'a mut dyn BufRead,
    out: &'a mut dyn Write,
}

impl Desk<'_> {
    /// Gives the exit code.
    fn obey(&mut self, order: &Order) -> Result<u8> {
        match order {
            Order::Waiting => return self.ask_about_waiting(),
            Order::List => self.list()?,
            Order::Allow(names) => self.allow(names)?,
            Order::Remove(names) => self.remove(names)?,
            Order::Add(game) => self.add(game)?,
        }
        Ok(0)
    }

    fn say(&mut self, line: impl AsRef<str>) -> Result<()> {
        Ok(writeln!(self.out, "{}", line.as_ref())?)
    }

    /// No, unless the person types y: an empty answer or a closed window changes nothing.
    fn ask(&mut self, question: &str) -> Result<bool> {
        write!(self.out, "{question} [y/N] ")?;
        self.out.flush()?;
        let mut answer = String::new();
        if self.input.read_line(&mut answer)? == 0 {
            self.say("")?;
        }
        Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    }
}

/// A refusal, in the owner's words. It may name a file somebody sent.
fn refused(sentence: impl AsRef<str>) -> Error {
    Error::conflict(questions::plain(sentence.as_ref()))
}

#[cfg(test)]
mod tests;
