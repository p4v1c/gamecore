//! Finds the Rust code of the packs, `catalog/<id>/<role>.rs`, and writes the list that `src/packs/code.rs`
//! includes. A new folder is all a new pack needs.

use std::{
    env,
    error::Error,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// The file of a role, the type it must hold, its trait, and the list it goes in.
const ROLES: [(&str, &str, &str, &str); 2] =
    [("pads", "Pads", "PadCode", "PADS"), ("hooks", "Hooks", "PackHooks", "HOOKS")];

fn main() -> Result<(), Box<dyn Error>> {
    let backend = env::var("CARGO_MANIFEST_DIR")?;
    let catalog = Path::new(&backend).parent().ok_or("the backend is at the root")?.join("catalog");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={}", catalog.display());

    let mut folders: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&catalog)? {
        folders.push(entry?.path());
    }
    folders.sort();

    let mut code = String::new();
    let mut lists = ROLES.map(|_| String::new());
    for folder in folders {
        let id = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut modules = String::new();
        for ((role, name, _, _), list) in ROLES.iter().zip(&mut lists) {
            let file = folder.join(format!("{role}.rs"));
            if file.is_file() && !id.starts_with(['.', '_']) {
                writeln!(modules, "    #[path = {file:?}]\n    pub mod {role};")?;
                writeln!(list, "    ({id:?}, &{}::{role}::{name}),", module(&id))?;
            }
        }
        if !modules.is_empty() {
            writeln!(code, "pub mod {} {{\n{modules}}}", module(&id))?;
        }
    }
    for ((_, _, kind, name), list) in ROLES.iter().zip(&lists) {
        writeln!(code, "pub static {name}: &[(&str, &dyn {kind})] = &[\n{list}];")?;
    }
    fs::write(Path::new(&env::var("OUT_DIR")?).join("packs.rs"), code)?;
    Ok(())
}

/// `sega32x`, `_3do`, `x_y` for `x-y`.
fn module(id: &str) -> String {
    let name = id.replace(['-', '.'], "_");
    if name.starts_with(|first: char| first.is_ascii_digit()) { format!("_{name}") } else { name }
}
