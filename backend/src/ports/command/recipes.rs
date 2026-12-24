//! The games `add` can download, from `recipes.json`: by system, because each is a program of one. Every file
//! is pinned by its hash on its project's own release page. None holds or fetches a ROM.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{App, foundation::errors::Result};

const RECIPES: &str = include_str!("recipes.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub project: String,
    /// The console it is listed under.
    pub system: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub entry: String,
    #[serde(default)]
    pub args: String,
    pub saves: Vec<String>,
    /// Written once, then the player's: a text as it is, anything else as JSON.
    #[serde(default)]
    pub files: Map<String, Value>,
    #[serde(default)]
    pub runtimes: Vec<String>,
    /// What the player must own.
    pub bring: String,
}

/// Those of this PC, in the order of the file.
pub fn known(app: &App) -> Result<Vec<(String, Recipe)>> {
    let mut systems: HashMap<String, Map<String, Value>> = serde_json::from_str(RECIPES)?;
    let system = serde_json::to_value(app.machine.capabilities.system)?;
    let recipes = systems.remove(system.as_str().unwrap_or_default()).unwrap_or_default();
    recipes.into_iter().map(|(id, recipe)| Ok((id, serde_json::from_value(recipe)?))).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use platform::Os;

    use super::*;
    use crate::{foundation::url::Url, server::testing::TestServer};

    #[test]
    fn every_recipe_is_complete_and_names_no_other_place() {
        let server = TestServer::on(Os::Windows);
        let recipes = known(&server.app).unwrap();
        assert_eq!(recipes.len(), 11);
        for (id, recipe) in &recipes {
            assert!(id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()), "{id}");
            let url = Url::new(recipe.url.clone());
            assert!(
                url.is_https() && url.host() == "github.com" && recipe.url.contains(&recipe.version),
                "{id}"
            );
            assert!(recipe.url.contains("/releases/download/") && recipe.url.ends_with(".zip"), "{id}");
            assert!(recipe.sha256.len() == 64 && recipe.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(recipe.entry.ends_with(".exe") && !recipe.entry.contains(['/', '\\']), "{id}");
            assert!(!recipe.name.contains(['/', '\\', ':', '?', '"', '*', '<', '>', '|', '%']), "{id}");
            let inside = |path: &str| !path.contains("..") && !Path::new(path).is_absolute();
            assert!(!recipe.saves.is_empty() && recipe.saves.iter().all(|path| inside(path)), "{id}");
            assert!(recipe.files.keys().all(|path| inside(path)), "{id}");
            assert!(recipe.runtimes.iter().all(|name| name == "vcredist-x64"), "{id}");
            assert!(recipe.bring.starts_with("your own ") && recipe.bring.ends_with('.'), "{id}");
        }
        let mut names: Vec<_> = recipes.iter().map(|(_, recipe)| (&recipe.system, &recipe.name)).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), recipes.len());
        assert!(known(&TestServer::on(Os::Linux).app).unwrap().is_empty());
    }
}
