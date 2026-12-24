//! Windows: wifi. Not written yet: every answer is "unavailable".

use crate::{AccessPoint, Adapter, Error, JoinError, RadioError, Result, Wifi};

#[derive(Default)]
pub struct WindowsWifi;

impl Wifi for WindowsWifi {
    fn access_points(&self, _rescan: bool) -> Result<Vec<AccessPoint>> {
        Err(Error::Unavailable)
    }

    fn join(&self, _ssid: &str, _password: Option<&str>) -> std::result::Result<(), JoinError> {
        Err(JoinError::Refused(Error::Unavailable.to_string()))
    }

    fn forget(&self, _ssid: &str) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn leave(&self) -> Result<()> {
        Err(Error::Unavailable)
    }

    fn radio(&self) -> Result<Option<bool>> {
        Err(Error::Unavailable)
    }

    fn set_radio(&self, _on: bool) -> std::result::Result<Option<bool>, RadioError> {
        Err(RadioError::Refused(Error::Unavailable.to_string()))
    }

    fn adapters(&self) -> Result<Vec<Adapter>> {
        Err(Error::Unavailable)
    }

    fn trust_network(&self, _ssid: &str) -> Result<Option<String>> {
        Err(Error::Unavailable)
    }
}
