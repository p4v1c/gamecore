//! P2 of docs/architecture: secrets written by the Python editions are accepted by the crates chosen here.
#![allow(clippy::unwrap_used)]

use argon2::{Argon2, PasswordVerifier, password_hash::phc::PasswordHash};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// Made by argon2-cffi with its defaults, as the Python editions call it (its public documentation example).
const HASH: &str =
    "$argon2id$v=19$m=65536,t=3,p=4$MIIRqgvgQbgj220jfp0MPA$YfwJSVjtjSU0zzV/P3S9nnQ/USre2wvJMjfCIjrTQbg";

#[test]
fn a_password_hash_of_the_python_editions_is_verified() {
    let stored = PasswordHash::new(HASH).unwrap();
    assert!(Argon2::default().verify_password(b"correct horse battery staple", &stored).is_ok());
    assert!(Argon2::default().verify_password(b"correct horse battery stable", &stored).is_err());
}

#[test]
fn a_session_cookie_of_the_python_editions_is_verified() {
    // hmac.new(bytes(range(32)), b"1800000000.3", hashlib.sha256).hexdigest()
    let cookie = include_str!("present_cookie.txt").trim();
    let (signed, mac) = cookie.rsplit_once('.').unwrap();
    let secret: Vec<u8> = (0..32).collect();
    let mut check = Hmac::<Sha256>::new_from_slice(&secret).unwrap();
    check.update(signed.as_bytes());
    let hex: String = check.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, mac);
}
