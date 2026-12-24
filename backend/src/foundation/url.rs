//! An address that may carry a key: every way of printing it hides them.

use std::fmt;

/// Names of the query fields ScreenScraper and TheGamesDB take their keys in.
const HIDDEN: [&str; 6] = ["devid", "devpassword", "ssid", "sspassword", "apikey", "api_key"];

#[derive(Clone, PartialEq, Eq)]
pub struct Url(String);

impl Url {
    pub fn new(address: impl Into<String>) -> Self {
        Self(address.into())
    }

    /// The whole address, only to open it.
    pub fn reveal(&self) -> &str {
        &self.0
    }

    /// Lower case, without port or sign-in part. Empty for something that is not an address.
    pub fn host(&self) -> String {
        let authority = self.after_scheme().split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        let end = if host.starts_with('[') { host.find(']').map(|at| at + 1) } else { host.find(':') };
        host.get(..end.unwrap_or(host.len())).unwrap_or_default().to_lowercase()
    }

    pub fn is_https(&self) -> bool {
        self.0.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    }

    fn after_scheme(&self) -> &str {
        self.0.split_once("://").map_or("", |(_, rest)| rest)
    }

    /// Where a `Location` header leads from here.
    pub fn join(&self, location: &str) -> Self {
        // An address inside the query does not make the location absolute.
        let scheme_ends = location.find(['/', '?', '#']).unwrap_or(location.len());
        let (before, after) = location.split_at(scheme_ends);
        if before.ends_with(':') && after.starts_with("//") {
            return Self::new(location);
        }
        let (scheme, rest) = self.0.split_once("://").unwrap_or(("https", ""));
        if location.starts_with("//") {
            return Self(format!("{scheme}:{location}"));
        }
        let path_starts = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(path_starts);
        if location.starts_with('/') {
            return Self(format!("{scheme}://{authority}{location}"));
        }
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let folder = path.rfind('/').and_then(|at| path.get(..at)).unwrap_or_default();
        Self(format!("{scheme}://{authority}{folder}/{location}"))
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some((start, query)) = self.0.split_once('?') else {
            return f.write_str(&self.0);
        };
        let shown: Vec<String> = query
            .split('&')
            .map(|field| match field.split_once('=') {
                Some((name, _)) if HIDDEN.contains(&name.to_lowercase().as_str()) => format!("{name}=..."),
                _ => field.to_owned(),
            })
            .collect();
        write!(f, "{start}?{}", shown.join("&"))
    }
}

impl fmt::Debug for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::Url;

    #[test]
    fn keys_are_hidden_however_it_is_printed() {
        let url =
            Url::new("https://api.example/jeuInfos.php?devid=me&DevPassword=x&romnom=Zelda&sspassword=y");
        let wanted = "https://api.example/jeuInfos.php?devid=...&DevPassword=...&romnom=Zelda&sspassword=...";
        assert_eq!(url.to_string(), wanted);
        assert_eq!(format!("{url:?}"), wanted);
    }

    #[test]
    fn the_host_is_read_without_what_surrounds_it() {
        for (address, host) in [
            ("https://GitHub.com/a", "github.com"),
            ("https://user:pass@example.org:8443/x", "example.org"),
            ("http://[::1]:80/", "[::1]"),
            ("https://good.example?x=@evil.example", "good.example"),
            ("nothing", ""),
        ] {
            assert_eq!(Url::new(address).host(), host, "{address}");
        }
    }

    #[test]
    fn a_location_is_followed_from_the_present_address() {
        let from = Url::new("https://a.example/one/two?q=1");
        for (location, wanted) in [
            ("https://b.example/x", "https://b.example/x"),
            ("//b.example/x", "https://b.example/x"),
            ("/three", "https://a.example/three"),
            ("three", "https://a.example/one/three"),
            ("/go?to=https://b.example/x", "https://a.example/go?to=https://b.example/x"),
            ("go?to=https://b.example/x", "https://a.example/one/go?to=https://b.example/x"),
        ] {
            assert_eq!(from.join(location).reveal(), wanted);
        }
    }
}
