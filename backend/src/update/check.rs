//! Asks GitHub for the newest release.

use std::time::Duration;

use platform::Os;
use serde::{Deserialize, Serialize};

use crate::{
    App,
    foundation::{
        Error,
        download::{DownloadError, Fetch},
        errors::Result,
        url::Url,
        worker::Slow,
    },
};

pub const LATEST: &str = "https://api.github.com/repos/p4v1c/gamecore/releases/latest";
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Answer {
    update_available: bool,
    current: String,
    latest: String,
    /// Absent when there is nothing newer; empty when the release has no archive for this system.
    #[serde(skip_serializing_if = "Option::is_none")]
    download_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

pub async fn newest(app: &App, url: Url) -> Result<Answer> {
    let inside = app.clone();
    let asked = app.workers.run_slow(Slow::Downloads, LIMIT + Duration::from_secs(2), move || {
        let headers = [("Accept", "application/vnd.github+json")];
        let fetch = Fetch { url: &url, headers: &headers, limit: LIMIT, max_bytes: 4_000_000, hosts: None };
        let bytes = match inside.http.bytes(&fetch) {
            Err(DownloadError::Status(404)) => {
                return Err(Error::unavailable("GitHub has no release of GameCore yet."));
            }
            answer => answer.map_err(|error| anyhow::anyhow!("{error}"))?,
        };
        Ok::<Release, Error>(serde_json::from_slice(&bytes)?)
    });
    let release = asked.await.map_err(|error| match error {
        Error::Failed(cause) => Error::unavailable(format!("GitHub unreachable: {cause:#}")),
        refusal => refusal,
    })?;
    let current = app.config.version.clone();
    if platform::version_key(&release.tag_name) <= platform::version_key(&current) {
        return Ok(Answer { update_available: false, current, latest: release.tag_name, download_url: None });
    }
    // The names `gamecore-setup` asks for too: installed versions know no other.
    let wanted = match app.machine.capabilities.system {
        Os::Linux => "gamecore-ota.tar.gz",
        Os::Windows => "gamecore-ota.zip",
    };
    let found = release.assets.into_iter().find(|asset| asset.name == wanted);
    let download_url = Some(found.map(|asset| asset.browser_download_url).unwrap_or_default());
    Ok(Answer { update_available: true, current, latest: release.tag_name, download_url })
}
