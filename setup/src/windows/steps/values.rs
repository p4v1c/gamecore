//! Numbers in the registry that a step wants. The record keeps the one before under `<path>\<name>`.

use anyhow::Result;
use serde_json::{Map, Value};

use crate::{
    record::Record,
    windows::win32::registry::{self, Data},
};

pub struct Wanted {
    pub path: &'static str,
    pub name: &'static str,
    pub value: u32,
}

pub const fn wanted(path: &'static str, name: &'static str, value: u32) -> Wanted {
    Wanted { path, name, value }
}

impl Wanted {
    fn key(&self) -> String {
        format!(r"{}\{}", self.path, self.name)
    }

    /// As the record keeps it.
    pub fn before(&self) -> Result<Value> {
        Ok(to_note(registry::read(self.path, self.name)?))
    }

    fn is_set(&self) -> Result<bool> {
        Ok(registry::read(self.path, self.name)?.and_then(|data| data.number()) == Some(self.value))
    }

    pub fn write(&self) -> Result<()> {
        registry::write(self.path, self.name, &self.value.into())
    }

    pub fn put_back(&self, before: &Value) -> Result<()> {
        registry::put_back(self.path, self.name, before)
    }
}

pub fn plan(list: &[Wanted]) -> Result<Vec<String>> {
    let mut changes = Vec::new();
    for one in list {
        if !one.is_set()? {
            changes.push(format!("set {} = {}", one.name, one.value));
        }
    }
    Ok(changes)
}

pub fn set(step: &str, list: &[Wanted], record: &mut Record) -> Result<()> {
    for one in list {
        if !one.is_set()? {
            record.note(step, &one.key(), one.before()?)?;
            one.write()?;
        }
    }
    Ok(())
}

pub fn put_back(list: &[Wanted], noted: &Map<String, Value>) -> Result<()> {
    for one in list {
        if let Some(before) = noted.get(&one.key()) {
            one.put_back(before)?;
        }
    }
    Ok(())
}

pub fn to_note(present: Option<Data>) -> Value {
    present.map_or(Value::Null, |data| data.to_json())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::record_of;

    const KEY: &str = r"HKCU:\Software\GameCoreTest\values";
    const LIST: [Wanted; 3] = [wanted(KEY, "New", 1), wanted(KEY, "Other", 2), wanted(KEY, "Right", 3)];

    #[test]
    fn what_was_there_is_noted_once_and_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        registry::delete_key(KEY).unwrap();
        let odd = [
            ("Binary", Data::Raw(3, vec![1, 2])),
            ("Large", Data::Raw(11, vec![7; 8])),
            ("Expand", Data::Expand(r"%SystemRoot%\x".to_owned())),
            ("List", Data::List(vec!["a".to_owned(), "b".to_owned()])),
        ];
        for (name, data) in &odd {
            let noted = to_note(Some(data.clone()));
            registry::put_back(KEY, name, &noted).unwrap();
            assert_eq!(registry::read(KEY, name).unwrap().as_ref(), Some(data), "{noted}");
        }
        assert_eq!(Data::from_json(&serde_json::json!([1, 2])), Some(Data::Raw(3, vec![1, 2])));
        registry::write(KEY, "Other", &"theirs".into()).unwrap();
        registry::write(KEY, "Right", &3.into()).unwrap();
        let mut record = record_of(folder.path(), "{}");
        assert_eq!(plan(&LIST).unwrap(), ["set New = 1", "set Other = 2"]);
        set("step", &LIST, &mut record).unwrap();
        // Somebody changed one, and GameCore is installed again.
        registry::write(KEY, "New", &7.into()).unwrap();
        set("step", &LIST, &mut record).unwrap();
        assert!(plan(&LIST).unwrap().is_empty());
        let noted = record.step("step").unwrap().clone();
        assert_eq!(noted.len(), 2, "what was right already is not ours");
        put_back(&LIST, &noted).unwrap();
        assert_eq!(registry::read(KEY, "New").unwrap(), None);
        assert_eq!(registry::read(KEY, "Other").unwrap(), Some("theirs".into()));
        assert_eq!(registry::read(KEY, "Right").unwrap(), Some(3.into()));
        registry::delete_key(KEY).unwrap();
    }
}
