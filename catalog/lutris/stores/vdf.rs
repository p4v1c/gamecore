//! Valve's own text format: a quoted name, then a quoted text or a block in braces.

use std::path::Path;

use platform::files;

#[derive(Debug, PartialEq)]
pub enum Node {
    Text(String),
    /// Names in lower case.
    Block(Vec<(String, Node)>),
}

impl Node {
    pub fn get(&self, name: &str) -> Option<&Self> {
        let Self::Block(entries) = self else { return None };
        // The last one wins, as in Steam.
        entries.iter().rev().find(|(known, _)| known == name).map(|(_, node)| node)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Self::Text(text) => Some(text),
            Self::Block(_) => None,
        }
    }

    pub fn children(&self) -> impl Iterator<Item = &Self> {
        let entries = if let Self::Block(entries) = self { entries.as_slice() } else { &[] };
        entries.iter().map(|(_, node)| node)
    }
}

/// `None`: it cannot be read, or it is cut short.
pub fn read(path: &Path) -> Option<Node> {
    let bytes = files::read_shared(path).ok()?;
    parse(&String::from_utf8_lossy(&bytes))
}

fn parse(text: &str) -> Option<Node> {
    /// More than Steam ever nests.
    const DEEPEST: usize = 32;
    let mut open = vec![(String::new(), Vec::new())];
    let mut name: Option<String> = None;
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => {
                let mut word = String::new();
                loop {
                    match letters.next()? {
                        '"' => break,
                        '\\' => word.push(letters.next()?),
                        letter => word.push(letter),
                    }
                }
                match name.take() {
                    None => name = Some(word.to_lowercase()),
                    Some(name) => open.last_mut()?.1.push((name, Node::Text(word))),
                }
            }
            '{' if open.len() < DEEPEST => open.push((name.take()?, Vec::new())),
            '{' => return None,
            '}' => {
                let (name, entries) = open.pop()?;
                open.last_mut()?.1.push((name, Node::Block(entries)));
            }
            _ => {}
        }
    }
    let (_, entries) = open.pop()?;
    (open.is_empty() && name.is_none()).then_some(Node::Block(entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_read_whole_or_not_at_all() {
        let node = parse("\"A\"\n{\n\t\"Path\"\t\t\"C:\\\\Games\"\n\t\"b\" { \"c\" \"1\" }\n}\n").unwrap();
        let block = node.get("a").unwrap();
        assert_eq!(block.text("path"), Some(r"C:\Games"));
        assert_eq!(block.get("b").unwrap().text("c"), Some("1"));
        assert_eq!(block.children().count(), 2);
        for broken in ["\"a\" {", "\"a\" { } }", "{ }", "\"a\"", "\"a"] {
            assert_eq!(parse(broken), None, "{broken}");
        }
    }
}
