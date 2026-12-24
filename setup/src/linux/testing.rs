//! A PC in a folder, for the tests of the steps.

use std::{path::Path, sync::Arc};

use platform::Os;
use tempfile::TempDir;

use super::pc::Pc;
use crate::{
    conf::Values,
    fake::FakeSystem,
    record::Record,
    settings::{Facts, Settings},
    system::{Said, Say, Step},
};

/// The files of the system are in `system/`, the record in the folder itself.
pub fn pc() -> (TempDir, Pc, Arc<FakeSystem>) {
    let folder = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeSystem::new(folder.path(), Os::Linux));
    let pc = Pc::at(fake.clone(), &folder.path().join("system"));
    std::fs::create_dir(folder.path().join("system")).unwrap();
    (folder, pc, fake)
}

pub fn settings(folder: &Path) -> Settings {
    settings_with(folder, &[])
}

pub fn settings_with(folder: &Path, given: &[(&str, &str)]) -> Settings {
    let facts = Facts {
        os: Os::Linux,
        player: Some("player".to_owned()),
        root: folder.join("program"),
        data: folder.join("data"),
    };
    let given: Values = given.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
    let empty = tempfile::tempdir().unwrap();
    Settings::resolve(&given, &Record::open(empty.path()).unwrap(), &facts).unwrap().0
}

pub fn quiet(_: Said) {}

/// What it would change, then the change, then that a second run finds nothing to do.
pub fn install(step: &dyn Step, settings: &Settings, record: &mut Record) -> Vec<String> {
    let say: Say = &quiet;
    let plan = step.plan(settings, record).unwrap();
    step.apply(settings, record, say).unwrap();
    assert_eq!(step.plan(settings, record).unwrap(), Vec::<String>::new(), "{}", step.name());
    plan
}
