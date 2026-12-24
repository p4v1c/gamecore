//! The running GameCore, asked on this PC only.

use std::{
    io,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

use anyhow::{Result, bail};
use serde_json::Value;
use ureq::Agent;

/// Ending the games takes as long as the slowest one needs to write its save.
const CLOSING: Duration = Duration::from_secs(60);
const QUESTION: Duration = Duration::from_secs(5);

pub struct Server {
    port: u16,
    agent: Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Nobody holds the port.
    Absent,
    /// Somebody does, who has not finished starting.
    Starting,
    Ready,
}

impl Server {
    pub fn new(port: u16) -> Self {
        let agent =
            Agent::config_builder().http_status_as_error(false).proxy(None).max_redirects(0).build().into();
        Self { port, agent }
    }

    fn address(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn is_listening(&self) -> bool {
        TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), QUESTION).is_ok()
    }

    pub fn health(&self) -> Health {
        if !self.is_listening() {
            return Health::Absent;
        }
        let asked =
            self.agent.get(self.address("/api/ready")).config().timeout_global(Some(QUESTION)).build().call();
        match asked {
            Ok(answer) if answer.status() == 200 => Health::Ready,
            _ => Health::Starting,
        }
    }

    /// The file of the game in front, or of one that waits behind the interface.
    pub fn running_game(&self) -> Option<String> {
        let asked = self
            .agent
            .get(self.address("/api/games/session"))
            .config()
            .timeout_global(Some(QUESTION))
            .build();
        let session: Value = asked.call().ok()?.body_mut().read_json().ok()?;
        let behind = || session.get("background")?.as_array()?.first()?.get("game_key");
        session.get("game_key").or_else(behind)?.as_str().map(str::to_owned)
    }

    /// Ends every game and puts its saves away. Without a server there is nothing to close.
    ///
    /// # Errors
    /// A game that stayed: going on would cut it from its saves.
    pub fn close_games(&self) -> Result<()> {
        let asked =
            self.agent.post(self.address("/api/power/close-games")).config().timeout_global(Some(CLOSING));
        let mut answer = match asked.build().send_json(serde_json::json!({})) {
            Err(ureq::Error::ConnectionFailed) => return Ok(()),
            Err(ureq::Error::Io(error)) if error.kind() == io::ErrorKind::ConnectionRefused => return Ok(()),
            Err(error) => bail!("the running games could not be closed: {error}"),
            Ok(answer) => answer,
        };
        if !answer.status().is_success() {
            bail!("the running games could not be closed: the server answered {}", answer.status());
        }
        let body: Value = answer.body_mut().read_json().unwrap_or_default();
        let survivors: Vec<_> =
            body.get("survivors").and_then(Value::as_array).into_iter().flatten().collect();
        if survivors.is_empty() {
            return Ok(());
        }
        let names: Vec<_> =
            survivors.iter().map(|one| one.as_str().map_or_else(|| one.to_string(), str::to_owned)).collect();
        bail!("{} did not close", names.join(", "))
    }
}
