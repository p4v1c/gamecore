//! The password of the home network. Stored by the server's own code, which hashes it.

use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};

use super::gamecore;
use crate::{
    record::Record,
    settings::Settings,
    system::{Said, Say, Step, SystemSetup},
};

/// Read by `gamecore auth-reset`: a command line is seen by every account.
pub const VARIABLE: &str = "GAMECORE_WEB_PASSWORD";

pub struct WebPassword {
    pub system: Arc<dyn SystemSetup>,
}

impl Step for WebPassword {
    fn name(&self) -> &'static str {
        "web-password"
    }

    fn label(&self) -> &'static str {
        "Password of the web page"
    }

    fn is_core(&self) -> bool {
        false
    }

    fn plan(&self, settings: &Settings, _record: &Record) -> Result<Vec<String>> {
        let has_one = settings.data.join("config/auth.json").exists();
        match &settings.web_password {
            Some(typed) if typed.is_empty() => bail!("an empty password is refused"),
            Some(_) if has_one && !settings.web_password_is_new => Ok(vec![]),
            Some(_) => Ok(vec!["set the password of the web page".to_owned()]),
            None if has_one => Ok(vec![]),
            None => Ok(vec!["leave the web page locked: no password was given".to_owned()]),
        }
    }

    fn apply(&self, settings: &Settings, _record: &mut Record, say: Say) -> Result<()> {
        let Some(password) = &settings.web_password else {
            say(Said::Warning("no password for the web page: it stays locked until one is set".to_owned()));
            return Ok(());
        };
        let mut command = gamecore(&*self.system, settings, &["auth-reset"])?;
        command.env(VARIABLE, password.reveal());
        let answer = self.system.run(&mut command, Duration::from_secs(60), &mut |_| {})?;
        if !answer.is_success() {
            bail!("{}", answer.complaint());
        }
        Ok(())
    }

    fn undo(&self, _record: &Record, _say: Say) -> Result<()> {
        // It is in the player's folder, and stays with it.
        Ok(())
    }
}
