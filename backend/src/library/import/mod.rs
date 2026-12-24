//! `gamecore import-data`: a data folder of GameCore on Linux becomes the one of this PC, nothing lost.
//! Its rules, I1 to I10, are in `docs/architecture/library.md`.

mod apply;
mod plan;
mod report;

use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use axum::http::StatusCode;
use jiff::ZonedDateTime;
use platform::{files, roots::Roots};

use crate::foundation::{Error, errors::Result, text};

const USAGE: &str = "usage: gamecore import-data <folder> [--to <folder>] [--apply] [--linux-root /userdata]";
/// Where the files go that must not be used as they are.
const ASIDE: &str = "linux-import";
const DATABASE: &str = "config/playtime.db";

struct Order {
    source: PathBuf,
    dest: PathBuf,
    is_apply: bool,
    /// Where the folder was on Linux, for the paths written in its settings.
    linux_root: String,
}

pub fn command(args: &[String]) -> ExitCode {
    let Some(order) = read_order(args, Roots::find().data) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&order, &platform::real()) {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("import-data: {}", error.words());
            ExitCode::FAILURE
        }
    }
}

fn read_order(args: &[String], own_data: PathBuf) -> Option<Order> {
    let mut order =
        Order { source: PathBuf::new(), dest: own_data, is_apply: false, linux_root: "/userdata".to_owned() };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--apply" => order.is_apply = true,
            "--to" => order.dest = PathBuf::from(args.next()?),
            "--linux-root" => order.linux_root = args.next()?.clone(),
            other if other.starts_with('-') || !order.source.as_os_str().is_empty() => return None,
            folder => order.source = PathBuf::from(folder),
        }
    }
    order.dest = std::path::absolute(&order.dest).ok()?;
    (!order.source.as_os_str().is_empty()).then_some(order)
}

fn run(order: &Order, machine: &platform::Machine) -> Result<String> {
    let Order { source, dest, .. } = order;
    check(source, dest)?;
    let plan = plan::make(order, &|name| machine.programs.safe_file_name(name));
    if !order.is_apply {
        return Ok(report::text(order, &plan, &[]));
    }
    fs::create_dir_all(dest)?;
    let free = files::disk_space(dest)?.free;
    if free < plan.bytes {
        let (needed, free) = (text::size_text(plan.bytes), text::size_text(free));
        return Err(Error::refused(
            StatusCode::INSUFFICIENT_STORAGE,
            format!("{needed} to copy, {free} free"),
        ));
    }
    let notes = apply::copy_all(order, &plan, machine.disks.as_ref())?;
    let report = report::text(order, &plan, &notes);
    let folder = dest.join("logs/import");
    fs::create_dir_all(&folder)?;
    let file = folder.join(format!("linux-import-{}.txt", ZonedDateTime::now().strftime("%Y%m%d-%H%M%S")));
    files::write_atomically(&file, report.as_bytes())?;
    Ok(format!("{report}Report saved to {}\n", file.display()))
}

/// Refuses what is no data folder, and two folders one in the other: the copy would copy itself.
fn check(source: &Path, dest: &Path) -> Result<()> {
    if !source.is_dir() {
        return Err(Error::bad_request(format!("{} is not a folder", source.display())));
    }
    if !["config", "emu"].iter().any(|name| source.join(name).is_dir()) {
        let detail = format!("{} has no config or emu folder: not the data of a GameCore", source.display());
        return Err(Error::bad_request(detail));
    }
    let (source, dest) = (source.canonicalize()?, real_place(dest));
    if source.starts_with(&dest) || dest.starts_with(&source) {
        return Err(Error::bad_request("the source and the destination must not contain each other"));
    }
    Ok(())
}

/// The path without its links, also when its last folders do not exist yet.
fn real_place(folder: &Path) -> PathBuf {
    for there in folder.ancestors() {
        if let (Ok(real), Ok(rest)) = (there.canonicalize(), folder.strip_prefix(there)) {
            return if rest.as_os_str().is_empty() { real } else { real.join(rest) };
        }
    }
    folder.to_owned()
}

#[cfg(test)]
mod tests;
