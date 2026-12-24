//! Finds, checks and starts updates of the app.
//!
//! A release has the installer and [`INDEX`]: the signature of the manifest in base64, a line
//! break, and the manifest. Being one file, both always belong together. The installer itself is
//! covered by its size and SHA-256 in the manifest, so nothing runs that the key did not sign.

mod http;
mod install;
mod version;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use hub_core::branding::APP_NAME;
use serde::Deserialize;

pub use http::Refused;
pub use install::{Ready, clear};
pub use version::Version;

/// The signed manifest in each release. The release workflow writes the same name.
pub const INDEX: &str = "update.signed";
const MAX_INDEX: u64 = 32 << 10;
/// Many times the size of the installer. Stops a wrong release from filling the disk.
const MAX_INSTALLER: u64 = 200 << 20;

/// Each of these can sign. To replace a key, see `docs/releases.md`.
const KEYS: &[&str] = &[include_str!("../keys/release.pem")];
/// For trying updates against a local server. Set only while compiling, so that nothing on the
/// computer of a user can point an installed copy elsewhere.
const TEST_KEY: Option<&str> = option_env!("HUB_UPDATE_KEY");
const TEST_URL: Option<&str> = option_env!("HUB_UPDATE_URL");
const RELEASES: &str = "https://github.com/BirdRa1n/DeskHub/releases";

/// An update that the key signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub size: u64,
    pub notes: String,
    file: String,
    sha256: [u8; 32],
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    file: String,
    size: u64,
    /// Lowercase hexadecimal, as `sha256sum` writes it.
    sha256: String,
    #[serde(default)]
    notes: String,
}

impl Release {
    /// Reads an index and refuses it unless one of the keys signed exactly this manifest.
    fn read(index: &[u8], keys: &[VerifyingKey]) -> Result<Self> {
        let end = index.iter().position(|&b| b == b'\n').context("the update has no signature")?;
        let (signature, manifest) = (index[..end].trim_ascii(), &index[end + 1..]);
        let signature = STANDARD.decode(signature).ok().and_then(|s| s.try_into().ok());
        let signature = Signature::from_bytes(&signature.context("the signature is damaged")?);
        if !keys.iter().any(|key| key.verify_strict(manifest, &signature).is_ok()) {
            bail!("the signature of the update is not valid");
        }
        let manifest: Manifest = serde_json::from_slice(manifest)?;
        let version: Version = manifest.version.parse()?;
        ensure!(manifest.file == file_name(version), "the update has another file name");
        ensure!((1..=MAX_INSTALLER).contains(&manifest.size), "the update has a wrong size");
        let sha256 = from_hex(&manifest.sha256).context("the update has a damaged checksum")?;
        let Manifest { file, size, notes, .. } = manifest;
        Ok(Self { version, size, notes, file, sha256 })
    }

    fn url(&self) -> String {
        format!("{}/download/v{}/{}", releases(), self.version, self.file)
    }
}

/// The name that `installer/hub.iss` gives it. It never comes from outside, as it becomes a path.
fn file_name(version: Version) -> String {
    format!("{APP_NAME}-{version}-setup.exe")
}

fn releases() -> &'static str {
    TEST_URL.unwrap_or(RELEASES)
}

/// The newest release if it is newer than `current`. Sends nothing about the user or this copy.
pub fn look(current: Version) -> Result<Option<Release>> {
    let mut index = Vec::new();
    http::get(&format!("{}/latest/download/{INDEX}", releases()), MAX_INDEX, |part| {
        index.extend_from_slice(part);
        Ok(())
    })?;
    let release = Release::read(&index, &keys()?)?;
    Ok(Some(release).filter(|release| release.version > current))
}

fn keys() -> Result<Vec<VerifyingKey>> {
    match TEST_KEY {
        Some(key) => Ok(vec![parse_key(key)?]),
        None => KEYS.iter().map(|key| parse_key(key)).collect(),
    }
}

/// Takes the PEM file that `openssl pkey -pubout` writes, with or without its first and last line.
fn parse_key(pem: &str) -> Result<VerifyingKey> {
    /// What comes before every Ed25519 key in this format.
    const PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0];
    let body: String = pem.lines().filter(|line| !line.starts_with("--")).map(str::trim).collect();
    let der = STANDARD.decode(body)?;
    let key = der.strip_prefix(&PREFIX).and_then(|key| key.try_into().ok());
    Ok(VerifyingKey::from_bytes(key.context("this is not an Ed25519 public key")?)?)
}

fn from_hex(text: &str) -> Option<[u8; 32]> {
    let mut bytes = [0; 32];
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    const MANIFEST: &str = r#"{"version":"0.2.0","file":"DeskHub-0.2.0-setup.exe","size":3,
        "sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","notes":"New"}"#;

    fn signer() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    fn index(manifest: &str, signer: &SigningKey) -> Vec<u8> {
        let signature = STANDARD.encode(signer.sign(manifest.as_bytes()).to_bytes());
        format!("{signature}\n{manifest}").into_bytes()
    }

    fn read(index: &[u8]) -> Result<Release> {
        Release::read(index, &[signer().verifying_key()])
    }

    fn refused(index: &[u8]) -> String {
        read(index).unwrap_err().to_string()
    }

    #[test]
    fn takes_what_the_key_signed() {
        let release = read(&index(MANIFEST, &signer())).unwrap();
        assert_eq!((release.version, release.size), ("0.2.0".parse().unwrap(), 3));
        assert_eq!(release.notes, "New");
        assert!(release.url().ends_with("/releases/download/v0.2.0/DeskHub-0.2.0-setup.exe"));
    }

    #[test]
    fn refuses_other_signatures_and_changed_manifests() {
        let other = SigningKey::from_bytes(&[8; 32]);
        assert!(refused(&index(MANIFEST, &other)).contains("not valid"));
        assert!(refused(MANIFEST.as_bytes()).contains("damaged"));
        assert!(refused(MANIFEST.replace('\n', "").as_bytes()).contains("no signature"));
        assert!(refused(b"").contains("no signature"));
        let signed = index(MANIFEST, &signer());
        for place in 0..signed.len() {
            let mut changed = signed.clone();
            changed[place] ^= 1;
            assert!(read(&changed).is_err(), "byte {place}");
        }
        for end in (0..signed.len()).step_by(9) {
            assert!(read(&signed[..end]).is_err(), "cut at {end}");
        }
        let mut longer = signed;
        longer.push(b' ');
        assert!(read(&longer).is_err());
    }

    #[test]
    fn refuses_signed_nonsense() {
        let sign = |from, to| index(&MANIFEST.replace(from, to), &signer());
        assert!(refused(&sign("DeskHub-0.2.0-setup.exe", "../evil.exe")).contains("file name"));
        assert!(refused(&sign("-0.2.0-", "-0.1.0-")).contains("file name"));
        assert!(refused(&sign("\"size\":3", "\"size\":0")).contains("size"));
        assert!(refused(&sign("\"size\":3", "\"size\":999999999999")).contains("size"));
        assert!(refused(&sign("ba78", "ba7")).contains("checksum"));
        assert!(refused(&sign("ba78", "+a78")).contains("checksum"));
        assert!(read(&sign("0.2.0", "0.2")).is_err());
    }

    #[test]
    fn a_new_key_works_beside_the_old_one() {
        let new = SigningKey::from_bytes(&[8; 32]);
        let keys = [signer().verifying_key(), new.verifying_key()];
        assert!(Release::read(&index(MANIFEST, &new), &keys).is_ok());
        assert!(Release::read(&index(MANIFEST, &signer()), &keys).is_ok());
    }

    #[test]
    fn the_keys_of_the_app_are_readable() {
        assert!(!KEYS.is_empty());
        for key in KEYS {
            let parsed = parse_key(key).unwrap();
            assert!(!parsed.is_weak());
            assert_eq!(parse_key(&key.replace('\n', "\r\n")).unwrap(), parsed);
        }
        assert!(parse_key("AAAA").is_err());
    }
}
