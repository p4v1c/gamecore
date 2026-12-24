//! Prints the pads of this PC and everything they send, until Ctrl-C: `cargo run -p platform --example
//! watch_pads [seconds] [mapping file]`. For what only a real pad can show. Asks another process nothing.

use std::{
    path::Path,
    time::{Duration, Instant},
};

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next().unwrap_or_default();
    if first == "probe-sdl" {
        return probe(&args.collect::<Vec<_>>());
    }
    let machine = platform::real();
    let events = match machine.pad_reader.start(machine.pad_facts.clone()) {
        Ok(events) => events,
        Err(error) => return println!("no pad can be read: {error}"),
    };
    if let Some(file) = args.next() {
        println!("mappings: {:?}", machine.pad_reader.load_mappings(Path::new(&file)));
    }
    println!("refused devices: {:?}", machine.pad_facts.refused_devices());
    let start = Instant::now();
    let limit = first.parse().map_or(Duration::from_secs(3600), Duration::from_secs);
    while let Ok((device, event)) = events.recv_timeout(limit.saturating_sub(start.elapsed())) {
        println!("{:8.3} {} {event:?}", start.elapsed().as_secs_f64(), device.0);
        if matches!(event, platform::PadEvent::Added | platform::PadEvent::Gone) {
            for pad in machine.pad_reader.pads() {
                println!("         {pad:?}");
            }
        }
    }
}

/// What the reader's questions run: `watch_pads probe-sdl sdl2 libSDL2-2.0.so.0`.
fn probe(args: &[String]) {
    let [version, library] = args else { return println!("probe-sdl <sdl2|sdl3> <library>") };
    let version = platform::SdlVersion::named(version).unwrap_or(platform::SdlVersion::Sdl2);
    match platform::sdl::probe(version, Path::new(library)) {
        Ok(pads) => println!("{}", serde_json::json!(pads)),
        Err(error) => println!("could not be asked: {error}"),
    }
}
