//! The answers have the shapes of the real API and pages, read on 2026-12-24.

use serde_json::json;

use super::*;
use crate::server::testing::TestServer;

const API: &str = "https://api.github.com/repos/org/emu/releases/latest";
const PAGE: &str = "https://github.com/org/emu/releases/latest";

fn latest() -> Source {
    let own = str::to_owned;
    Source::Github {
        repo: own("org/emu"),
        asset: own("emu-*-windows-x64.zip"),
        tag: own("latest"),
        sha256: None,
    }
}

fn digest() -> String {
    format!("sha256:{}", "a".repeat(64))
}

fn release(names: &[&str], digest: Option<&str>, date: &str) -> Vec<u8> {
    let row = |name: &&str| {
        json!({"name": name, "size": 7, "digest": digest, "created_at": date,
            "browser_download_url": format!("https://github.com/org/emu/releases/download/v1.2.0/{name}")})
    };
    json!({"tag_name": "v1.2.0", "assets": names.iter().map(row).collect::<Vec<_>>()}).to_string().into()
}

fn item(name: &str) -> String {
    format!(
        "<li class=\"Box-row\"> <a href=\"/org/emu/releases/download/v1.2.0/{name}\" rel=\"nofollow\">\
         <span>{name}</span></a><span>{}</span><relative-time datetime=\"2026-01-01T00:00:00Z\"></li>",
        digest()
    )
}

fn refusal(server: &TestServer, source: &Source) -> String {
    source.resolve(&server.app).unwrap_err().words()
}

#[test]
fn the_one_file_that_matches_is_taken() {
    let server = TestServer::start();
    let names = ["emu-1.2.0-linux.zip", "emu-1.2.0-windows-x64.zip"];
    server.app.emulators.web.tell(API, vec![Ok(release(&names, Some(&digest()), "1"))]);
    let build = latest().resolve(&server.app).unwrap();
    assert!(build.url.ends_with("/v1.2.0/emu-1.2.0-windows-x64.zip"));
    assert_eq!((build.version.as_str(), &build.source_id, build.size), ("1.2.0", &digest(), 7));
    assert_eq!(build.sha256, Some("a".repeat(64)));
}

// spec 07 R31
#[test]
fn the_pages_say_the_same_when_the_api_refuses() {
    let server = TestServer::start();
    let web = &server.app.emulators.web;
    web.tell(API, vec![Ok(release(&["emu-1.2.0-windows-x64.zip"], Some(&digest()), "1")), Err(403)]);
    let from_api = latest().resolve(&server.app).unwrap();
    // The repository was renamed: the page, not the pack, says where it is.
    let list = "https://github.com/new/name/releases/expanded_assets/v1.2.0";
    web.tell(PAGE, vec![Ok(format!("<include-fragment src=\"{list}\">").into())]);
    web.tell(
        list,
        vec![Ok(
            format!("<ul>{}{}</ul>", item("emu-1.2.0-linux.zip"), item("emu-1.2.0-windows-x64.zip")).into()
        )],
    );
    let from_pages = latest().resolve(&server.app).unwrap();
    assert_eq!(from_pages, Build { size: 0, ..from_api });

    web.tell(PAGE, vec![Ok("<h1>Releases</h1>".into())]);
    assert_eq!(refusal(&server, &latest()), "org/emu has published no release");
    web.tell(PAGE, vec![Err(0)]);
    assert!(refusal(&server, &latest()).starts_with("could not reach github.com."));
}

// spec 07 R31
#[test]
fn anything_but_one_match_is_refused() {
    let server = TestServer::start();
    for (names, said) in [
        (&[][..], "release v1.2.0 has no file matching emu-*-windows-x64.zip"),
        (
            &["emu-1-windows-x64.zip", "emu-2-windows-x64.zip"][..],
            "release v1.2.0 has 2 files matching emu-*-windows-x64.zip",
        ),
    ] {
        server.app.emulators.web.tell(API, vec![Ok(release(names, None, "1"))]);
        assert_eq!(refusal(&server, &latest()), said);
    }
}

/// DuckStation's release is always `latest`: only the file moves.
#[test]
fn a_new_file_under_the_same_name_is_another_build() {
    let server = TestServer::start();
    let mut seen = std::collections::HashSet::new();
    let other = format!("sha256:{}", "b".repeat(64));
    for (digest, date) in [(Some(digest()), "1"), (Some(other), "1"), (None, "1"), (None, "2")] {
        let answer = release(&["emu-1.2.0-windows-x64.zip"], digest.as_deref(), date);
        server.app.emulators.web.tell(API, vec![Ok(answer)]);
        seen.insert(latest().resolve(&server.app).unwrap().source_id);
    }
    assert_eq!(seen.len(), 4);
}

#[test]
fn the_version_comes_from_the_file_then_from_the_tag() {
    for (name, tag, expected) in [
        ("rpcs3-v0.0.44-18600-7f4c1b2a_win64_msvc.7z", "build-7f4c1b2a", "0.0.44"),
        ("duckstation-windows-x64-release.zip", "latest", ""),
        ("emu-win.zip", "v2.1.3", "2.1.3"),
    ] {
        assert_eq!(version(name, tag), expected);
    }
    assert_eq!(shown("", "sha256:0123456789ab"), "01234567");
    assert_eq!(shown("", ""), "?");
}

#[test]
fn a_pinned_file_needs_no_answer() {
    let server = TestServer::start();
    let own = str::to_owned;
    let pinned = Source::Github {
        repo: own("org/emu"),
        asset: own("emu+1.0.zip"),
        tag: own("v1.0"),
        sha256: Some("A".repeat(64)),
    };
    let build = pinned.resolve(&server.app).unwrap();
    assert_eq!(build.url, "https://github.com/org/emu/releases/download/v1.0/emu%2B1.0.zip");
    assert_eq!((build.name.as_str(), build.version.as_str()), ("emu+1.0.zip", "1.0"));
    assert_eq!(build.source_id, digest());
    assert!(server.app.emulators.web.asked().is_empty());
}

#[test]
fn a_core_is_known_by_the_crc_of_the_index() {
    let server = TestServer::start();
    let index = "2026-12-22 8a45a851 hbmame_libretro.dll.zip\n2026-12-22 9a5cc5ac mame_libretro.dll.zip\n";
    server.app.emulators.web.tell(&format!("{CORES}.index-extended"), vec![Ok(index.into())]);
    let build = Source::Core("mame".into()).resolve(&server.app).unwrap();
    assert_eq!(build.url, format!("{CORES}mame_libretro.dll.zip"));
    assert_eq!((build.version.as_str(), build.source_id.as_str()), ("2026-12-22", "crc32:9a5cc5ac"));
    let gone = refusal(&server, &Source::Core("gone".into()));
    assert_eq!(gone, "buildbot.libretro.com has no gone_libretro.dll.zip");
}
