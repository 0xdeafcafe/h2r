//! The host's pairing state: its TLS key, the code on offer and the one
//! driver's key.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use h2_lab_client::lan::{Key, PairSecret, random};
use h2_lab_client::private;
use ring::rand::SystemRandom;
use ring::signature::Ed25519KeyPair;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

const PAIRING_SECONDS: u64 = 10 * 60;

#[derive(Default, Deserialize, Serialize)]
struct Credentials {
    offer: Option<Offer>,
    key: Option<Key>,
}

#[derive(Deserialize, Serialize)]
struct Offer {
    secret: PairSecret,
    issued_at: u64,
    expires_at: u64,
}

pub(super) struct Store {
    dir: PathBuf,
}

impl Store {
    pub(super) fn new(root: &Path) -> Result<Self> {
        let dir = root.join("auth");
        private::dir(&dir)?;
        Ok(Self { dir })
    }

    pub(super) fn identity(&self) -> Result<Vec<u8>> {
        let _lock = self.lock()?;
        let path = self.dir.join("identity.pk8");
        if let Some(bytes) = private::read(&path)? {
            return Ok(bytes);
        }

        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow::anyhow!("generating the lab TLS key"))?;
        private::write(&path, key.as_ref())?;
        Ok(key.as_ref().to_vec())
    }

    pub(super) fn offer(&self, now: u64) -> Result<PairSecret> {
        let _lock = self.lock()?;
        let mut credentials = self.credentials()?;
        let secret = random()?;
        credentials.offer = Some(Offer {
            secret,
            issued_at: now,
            expires_at: now + PAIRING_SECONDS,
        });
        self.save(&credentials)?;
        Ok(secret)
    }

    pub(super) fn pair(&self, secret: &PairSecret, key: Key, now: u64) -> Result<bool> {
        let _lock = self.lock()?;
        let mut credentials = self.credentials()?;
        let accepted = credentials.offer.as_ref().is_some_and(|offer| {
            bool::from(offer.secret.ct_eq(secret))
                && (offer.issued_at..offer.expires_at).contains(&now)
        });
        if accepted {
            credentials.offer = None;
            credentials.key = Some(key);
            self.save(&credentials)?;
        }
        Ok(accepted)
    }

    pub(super) fn key(&self) -> Result<Option<Key>> {
        Ok(self.credentials()?.key)
    }

    pub(super) fn revoke(&self) -> Result<()> {
        let _lock = self.lock()?;
        self.save(&Credentials::default())
    }

    fn credentials(&self) -> Result<Credentials> {
        private::read_json(&self.dir.join("pairing.json")).map(Option::unwrap_or_default)
    }

    fn save(&self, credentials: &Credentials) -> Result<()> {
        private::write_json(&self.dir.join("pairing.json"), credentials)
    }

    fn lock(&self) -> Result<File> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .write(true)
            .open(self.dir.join("lock"))?;
        lock.lock()?;
        Ok(lock)
    }
}

pub(super) fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
