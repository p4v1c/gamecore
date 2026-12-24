//! What the installation tells the server by its environment. Read once, here only. Spec 01 §3.2.

use std::{env, fmt, path::Path};

const WARM_MEDIA: &str = "box-front,box-3d,box-spine,box-back,screenshot-gameplay,screenshot-game-title";

/// The variables that hold the keys of the picture services: for the server, not for what it starts.
pub const SECRETS: [&str; 5] = [
    "THEGAMESDB_API_KEY",
    "SCREENSCRAPER_DEV_ID",
    "SCREENSCRAPER_DEV_PASSWORD",
    "SCREENSCRAPER_USER",
    "SCREENSCRAPER_PASSWORD",
];

/// A password or a key: never shown, not even in a debug print.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn reveal(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_empty() { "(none)" } else { "(hidden)" })
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// The guard compares with this value, so the listening port comes from here and nowhere else.
    pub port: u16,
    /// Caddy's port, for the home network.
    pub lan_port: u16,
    pub is_debug: bool,
    /// `false`: GameCore is one program on somebody's desktop, and leaves that PC's power settings alone.
    pub is_console: bool,
    /// Windows: the owner said at install that this is a home network.
    pub trusts_network: bool,
    pub version: String,
    pub scraper_languages: Vec<String>,
    pub the_games_db_key: Secret,
    pub screenscraper_dev_id: Secret,
    pub screenscraper_dev_password: Secret,
    pub screenscraper_user: Secret,
    pub screenscraper_password: Secret,
    /// The signed catalogue channel. Empty: off, as shipped.
    pub catalog_url: String,
    /// Room for standby clips. `None`: the default of `media`.
    pub standby_video_cap_gb: Option<f64>,
    /// Pictures fetched ahead for every game. Empty: none.
    pub warm_media: Vec<String>,
    /// Windows: `false` when the owner refused the LaunchBox index at install.
    pub builds_media_index: bool,
}

impl Config {
    /// `root`: the program folder, which holds `VERSION`.
    pub fn read(root: &Path) -> Self {
        let version = std::fs::read_to_string(root.join("VERSION")).unwrap_or_default();
        Self::from(|name| env::var(name).ok(), &version)
    }

    /// The same without the environment, for tests.
    pub fn from(variable: impl Fn(&str) -> Option<String>, version: &str) -> Self {
        let text = |name: &str| variable(name).unwrap_or_default().trim().to_owned();
        let secret = |name: &str| Secret(text(name));
        let port = |name: &str, default| text(name).parse().unwrap_or(default);
        let is_on = |name: &str| ["1", "true", "yes", "on"].contains(&text(name).to_lowercase().as_str());

        let number = |name: &str| -> Option<f64> {
            let written = text(name);
            let number = written.parse().ok();
            if number.is_none() && !written.is_empty() {
                log::warn!("{name} is not a number, and is ignored: {written}");
            }
            number
        };

        let [
            the_games_db_key,
            screenscraper_dev_id,
            screenscraper_dev_password,
            screenscraper_user,
            screenscraper_password,
        ] = SECRETS.map(secret);
        let version = version.trim();
        let mut scraper_languages =
            list(&variable("GAMECORE_SCRAPER_LANG").unwrap_or_else(|| "en,fr".to_owned()));
        if scraper_languages.is_empty() {
            scraper_languages.push("en".to_owned());
        }
        Self {
            port: port("GAMECORE_BACKEND_PORT", 8765),
            lan_port: port("GAMECORE_LAN_PORT", 8443),
            is_debug: is_on("GAMECORE_DEBUG"),
            is_console: text("GAMECORE_CONSOLE_MODE") != "0",
            trusts_network: text("GAMECORE_TRUST_NETWORK") == "1",
            // Older than every release, so that a checkout is offered them all.
            version: if version.is_empty() { "v0.0.0" } else { version }.to_owned(),
            scraper_languages,
            the_games_db_key,
            screenscraper_dev_id,
            screenscraper_dev_password,
            screenscraper_user,
            screenscraper_password,
            catalog_url: text("GAMECORE_CATALOG_URL"),
            standby_video_cap_gb: number("GAMECORE_STANDBY_VIDEO_CAP_GB"),
            warm_media: list(&variable("GAMECORE_WARM_MEDIA").unwrap_or_else(|| WARM_MEDIA.to_owned())),
            builds_media_index: text("GAMECORE_MEDIA_INDEX") != "0",
        }
    }
}

fn list(text: &str) -> Vec<String> {
    text.split(',').map(|item| item.trim().to_lowercase()).filter(|item| !item.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(variables: &[(&str, &str)]) -> Config {
        let value =
            |name: &str| variables.iter().find(|(known, _)| *known == name).map(|(_, v)| v.to_string());
        Config::from(value, "")
    }

    #[test]
    fn a_pc_without_variables_is_a_console_on_the_usual_ports() {
        let config = config(&[]);
        assert_eq!((config.port, config.lan_port, config.is_console), (8765, 8443, true));
        assert_eq!(config.version, "v0.0.0");
        assert_eq!(config.scraper_languages, ["en", "fr"]);
    }

    #[test]
    fn only_a_zero_makes_an_application() {
        assert!(!config(&[("GAMECORE_CONSOLE_MODE", "0")]).is_console);
        assert!(config(&[("GAMECORE_CONSOLE_MODE", "false")]).is_console);
        assert!(config(&[("GAMECORE_DEBUG", " Yes ")]).is_debug);
    }

    #[test]
    fn a_secret_is_not_printed() {
        let config = config(&[("SCREENSCRAPER_PASSWORD", "hunter2")]);
        assert_eq!(config.screenscraper_password.reveal(), "hunter2");
        assert!(!format!("{config:?}").contains("hunter2"));
    }
}
