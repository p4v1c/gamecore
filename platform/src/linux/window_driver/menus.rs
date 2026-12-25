//! The menus of a Qt program, pressed over the accessibility bus (AT-SPI): the same actions as with a mouse,
//! and no menu shows.

use std::time::Duration;

use zbus::{Connection, OwnedObjectPath, Variant, connection::Builder};

use crate::{Error, Result, Wanted};

/// Opening a game answers once it is loaded.
const LIMIT: Duration = Duration::from_secs(5);
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
/// A menu bar, its menus and their items: `menu item` alone has a name to compare.
const PARTS: [&str; 4] = ["menu bar", "menu", "popup menu", "menu item"];
/// Deeper than any menu.
const DEEPEST: usize = 8;

#[derive(Clone)]
struct Node {
    bus: String,
    path: OwnedObjectPath,
}

struct Tree(Connection);

pub fn press(title: Wanted<'_>, path: &[Wanted<'_>]) -> Result<()> {
    zbus::block_on(async {
        let session = Builder::session().method_timeout(LIMIT).build().await.map_err(Error::other)?;
        let asked = session.call_method(
            Some("org.a11y.Bus"),
            "/org/a11y/bus",
            Some("org.a11y.Bus"),
            "GetAddress",
            &(),
        );
        let address: String =
            asked.await.map_err(Error::other)?.body().deserialize().map_err(Error::other)?;
        let bus = Builder::address(address.as_str()).method_timeout(LIMIT);
        let tree = Tree(bus.build().await.map_err(Error::other)?);
        let window = tree.window(title).await?.ok_or_else(|| Error::other("its menus are not told"))?;
        let item = tree.item(&window, path).await?.ok_or_else(|| Error::other("no such menu item"))?;
        let done = tree.call(&item, "org.a11y.atspi.Action", "DoAction", &0_i32).await?;
        match done.body().deserialize::<bool>() {
            Ok(true) => Ok(()),
            _ => Err(Error::other("the menu item cannot be pressed")),
        }
    })
}

impl Tree {
    async fn call<B: serde::Serialize + zbus::DynamicType>(
        &self,
        node: &Node,
        interface: &str,
        method: &str,
        body: &B,
    ) -> Result<zbus::Message> {
        let asked =
            self.0.call_method(Some(node.bus.as_str()), node.path.as_str(), Some(interface), method, body);
        asked.await.map_err(Error::other)
    }

    async fn children(&self, node: &Node) -> Result<Vec<Node>> {
        let answer = self.call(node, ACCESSIBLE, "GetChildren", &()).await?;
        let found: Vec<(String, OwnedObjectPath)> = answer.body().deserialize().map_err(Error::other)?;
        Ok(found.into_iter().map(|(bus, path)| Node { bus, path }).collect())
    }

    async fn role(&self, node: &Node) -> Result<String> {
        let answer = self.call(node, ACCESSIBLE, "GetRoleName", &()).await?;
        answer.body().deserialize().map_err(Error::other)
    }

    async fn name(&self, node: &Node) -> Result<String> {
        let body = (ACCESSIBLE, "Name");
        let answer = self.call(node, "org.freedesktop.DBus.Properties", "Get", &body).await?;
        let body = answer.body();
        match body.deserialize::<Variant<'_>>().map_err(Error::other)? {
            Variant::Str(name) => Ok(name.as_str().to_owned()),
            _ => Err(Error::other("a name that is no text")),
        }
    }

    /// The window with that title, of the last program that has one. One that left while we listed it has
    /// none.
    async fn window(&self, title: Wanted<'_>) -> Result<Option<Node>> {
        let root = Node {
            bus: "org.a11y.atspi.Registry".to_owned(),
            path: OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").map_err(Error::other)?,
        };
        let mut found = None;
        for program in self.children(&root).await? {
            for window in self.children(&program).await.unwrap_or_default() {
                if self.name(&window).await.is_ok_and(|name| title(&name)) {
                    found = Some(window);
                }
            }
        }
        Ok(found)
    }

    /// Depth first, without recursion. What is no menu, as the picture of the game, is not entered.
    async fn item(&self, window: &Node, path: &[Wanted<'_>]) -> Result<Option<Node>> {
        let mut left = vec![(window.clone(), path, 0)];
        while let Some((node, steps, depth)) = left.pop() {
            let Some((wanted, next)) = steps.split_first().filter(|_| depth < DEEPEST) else { continue };
            for child in self.children(&node).await? {
                let role = self.role(&child).await?;
                if role != "menu item" {
                    if PARTS.contains(&role.as_str()) {
                        left.push((child, steps, depth + 1));
                    }
                } else if wanted(&self.name(&child).await?.replace('&', "")) {
                    if next.is_empty() {
                        return Ok(Some(child));
                    }
                    left.push((child, next, depth + 1));
                }
            }
        }
        Ok(None)
    }
}
