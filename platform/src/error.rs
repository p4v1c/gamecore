//! What the system could not do. The backend turns it into a sentence; nothing here speaks to a player.

use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// This system, or this PC, has no such thing. Also what is not written yet answers.
    Unavailable,
    Denied,
    TimedOut,
    /// Nobody has opened a session on the TV yet.
    NoDisplay,
    /// The system's own words, for the log or to be quoted.
    Other(String),
}

impl Error {
    pub fn other(words: impl fmt::Display) -> Self {
        Self::Other(words.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("not available on this system"),
            Self::Denied => f.write_str("the system refused"),
            Self::TimedOut => f.write_str("the system did not answer in time"),
            Self::NoDisplay => f.write_str("no session shows anything yet"),
            Self::Other(words) => f.write_str(words),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::TimedOut => Self::TimedOut,
            _ => Self::other(error),
        }
    }
}
