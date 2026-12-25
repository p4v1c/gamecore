//! Who made a release: an Ed25519 signature over its name and its checksum.
//!
//! A checksum published beside a file only says that the download is whole. Whoever could replace one could
//! replace both, and what is installed runs as an administrator.

use anyhow::{Result, bail};
use ed25519_dalek::{Signature, VerifyingKey};

/// Of the owner, made and kept apart from the repository. Several, so that one can be replaced: an installed
/// version must know the next key before it is used.
const RELEASE_KEYS: &[[u8; 32]] = &[[
    0xa6, 0x97, 0xf6, 0x8b, 0xcf, 0xb1, 0x13, 0xa3, 0xc4, 0x90, 0x11, 0x8f, 0x02, 0xaf, 0xbe, 0xcc, 0x83,
    0xf0, 0xc8, 0x06, 0x75, 0x0e, 0xeb, 0x43, 0xf5, 0xc3, 0x7e, 0x53, 0xec, 0xc1, 0x6f, 0x66,
]];

/// Its private half is in this source, for the trials: anybody can sign with it.
#[cfg(any(test, feature = "development-key"))]
pub const DEVELOPMENT_SEED: [u8; 32] = *b"gamecore-development-key-public!";

/// What is signed. The name is in it, so that the archive of one system is not taken for the other's.
pub fn statement(asset: &str, sha256: &str) -> String {
    format!("gamecore-release-v1\n{asset}\n{sha256}\n")
}

/// `signature`: 128 hexadecimal characters, as in `<asset>.sig`.
pub fn check(asset: &str, sha256: &str, signature: &str) -> Result<()> {
    check_with(&accepted_keys(), asset, sha256, signature)
}

fn accepted_keys() -> Vec<VerifyingKey> {
    let keys = RELEASE_KEYS.iter().filter_map(|key| VerifyingKey::from_bytes(key).ok());
    #[cfg(feature = "development-key")]
    let keys = keys.chain([ed25519_dalek::SigningKey::from_bytes(&DEVELOPMENT_SEED).verifying_key()]);
    keys.collect()
}

fn check_with(keys: &[VerifyingKey], asset: &str, sha256: &str, signature: &str) -> Result<()> {
    if keys.is_empty() {
        bail!("this version of GameCore holds no release key: it cannot tell a true release from another");
    }
    let Some(signature) = from_hex(signature.trim()) else {
        bail!("the signature of {asset} is not one");
    };
    let signature = Signature::from_bytes(&signature);
    let statement = statement(asset, &sha256.to_lowercase());
    // Strict: refuses the weak keys and the second spelling of a signature that the plain check lets through.
    if keys.iter().any(|key| key.verify_strict(statement.as_bytes(), &signature).is_ok()) {
        return Ok(());
    }
    bail!("the signature of {asset} is not GameCore's: nothing was installed")
}

fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, digits) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    Some(bytes)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(any(test, feature = "development-key"))]
pub fn sign_for_development(asset: &str, sha256: &str) -> String {
    use ed25519_dalek::Signer;
    let key = ed25519_dalek::SigningKey::from_bytes(&DEVELOPMENT_SEED);
    to_hex(&key.sign(statement(asset, sha256).as_bytes()).to_bytes())
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;

    use super::*;

    const SUM: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn development() -> Vec<VerifyingKey> {
        vec![SigningKey::from_bytes(&DEVELOPMENT_SEED).verifying_key()]
    }

    #[test]
    fn a_true_signature_is_accepted_for_its_file_only() {
        let signature = sign_for_development("gamecore-ota.zip", SUM);
        check_with(&development(), "gamecore-ota.zip", &SUM.to_uppercase(), &format!("{signature}\n"))
            .unwrap();
        for (asset, sum) in [("gamecore-ota.tar.gz", SUM), ("gamecore-ota.zip", &SUM.replace('e', "f"))] {
            assert!(check_with(&development(), asset, sum, &signature).is_err(), "{asset}");
        }
    }

    #[test]
    fn what_is_not_a_signature_is_refused() {
        let good = sign_for_development("a", SUM);
        let turned =
            if good.starts_with('0') { good.replacen('0', "1", 1) } else { format!("0{}", &good[1..]) };
        for wrong in ["", "zz", &good[2..], &turned, &"\u{e9}".repeat(64)] {
            assert!(check_with(&development(), "a", SUM, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn another_key_or_none_signs_nothing() {
        let signature = sign_for_development("a", SUM);
        let other = vec![SigningKey::from_bytes(&[7; 32]).verifying_key()];
        assert!(check_with(&other, "a", SUM, &signature).is_err());
        assert!(check_with(&[], "a", SUM, &signature).unwrap_err().to_string().contains("no release key"));
    }

    /// One that is not a key is left out without a word, and every PC would refuse the releases it signs.
    #[test]
    fn every_key_of_the_owner_is_one() {
        assert!(!RELEASE_KEYS.is_empty());
        assert!(RELEASE_KEYS.iter().all(|key| VerifyingKey::from_bytes(key).is_ok_and(|key| !key.is_weak())));
    }

    /// Run without features by `npm run check` of a release build, where the development key must be unknown.
    #[test]
    fn the_development_key_is_accepted_only_where_it_was_asked_for() {
        let signature = sign_for_development("a", SUM);
        assert_eq!(check("a", SUM, &signature).is_ok(), cfg!(feature = "development-key"));
    }
}
