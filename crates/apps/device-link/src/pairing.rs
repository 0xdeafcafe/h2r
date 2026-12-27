//! A pairing of this computer and a device, and the folder on the device both
//! can reach through its system's own trusted connection.
//!
//! The person makes it (Studio's set-up of a device, `cargo xtask device
//! setup`). The computer makes both keys, keeps its half ([`Kept`]) and puts
//! the device's ([`Pair`]) in the app's folder with Apple's or Android's own
//! tool, which only a computer the person let onto the device can do. There
//! is no code to type and nothing on the network to be seen by others.
//!
//! What goes in that folder:
//!
//! | File | From | What |
//! |---|---|---|
//! | `pair.json` | computer | the device's half; the app moves it to its private folder |
//! | `unpair` | computer | the pairing is taken back |
//! | `hold` | computer | the next start waits for `Start` |
//! | `state.json` | device | where it listens |

use std::net::SocketAddr;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use paired_link::{Key, from_hex, new_identity, random, to_hex};

pub const PAIR: &str = "pair.json";
pub const UNPAIR: &str = "unpair";
pub const HOLD: &str = "hold";
pub const STATE: &str = "state.json";

/// Who can reach what the device listens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Listens {
    /// Only what runs on the device: `adb forward` comes in there.
    #[default]
    Inside,
    /// The network the device is on, and its own cable's.
    Network,
}

/// The device's half.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub v: u32,
    /// The computer's name, for the device's screen.
    pub computer: String,
    /// The private key the device proves itself with, PKCS #8.
    #[serde(with = "hex")]
    pub identity: Vec<u8>,
    /// What the computer proves itself with.
    #[serde(with = "hex")]
    pub key: Vec<u8>,
    #[serde(default)]
    pub listens: Listens,
}

pub const VERSION: u32 = 1;

impl Pair {
    pub fn key(&self) -> Result<Key> {
        self.key
            .as_slice()
            .try_into()
            .context("the pairing has no key")
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        let pair: Self = serde_json::from_slice(bytes).context("the pairing is not understood")?;
        ensure!(
            pair.v == VERSION,
            "the pairing is of another version of ick"
        );
        pair.key()?;
        Ok(pair)
    }
}

/// The computer's half.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(with = "hex")]
    pub pin: Vec<u8>,
    #[serde(with = "hex")]
    pub key: Vec<u8>,
    /// Both halves, to give the device its own again after its system
    /// cleared the app's folder. It is the person's pairing still.
    pub pair: Pair,
}

impl Kept {
    pub fn pin(&self) -> Result<Key> {
        self.pin
            .as_slice()
            .try_into()
            .context("the pairing has no pin")
    }

    pub fn key(&self) -> Result<Key> {
        self.key
            .as_slice()
            .try_into()
            .context("the pairing has no key")
    }
}

/// A new pairing, in this computer's name.
pub fn new(computer: &str, listens: Listens) -> Result<Kept> {
    let (identity, pin) = new_identity()?;
    let key: Key = random()?;
    let pair = Pair {
        v: VERSION,
        computer: computer.to_owned(),
        identity,
        key: key.to_vec(),
        listens,
    };
    Ok(Kept {
        pin: pin.to_vec(),
        key: key.to_vec(),
        pair,
    })
}

/// Where the device listens, as it says itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Where {
    pub port: u16,
    /// Its addresses on the networks it is on.
    #[serde(default)]
    pub at: Vec<String>,
    pub pid: u32,
}

impl Where {
    pub fn read(path: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Those that are addresses, in the order they are tried.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.at
            .iter()
            .filter_map(|ip| Some(SocketAddr::new(ip.parse().ok()?, self.port)))
            .collect()
    }
}

mod hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&super::to_hex(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        super::from_hex(&String::deserialize(from)?).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_is_two_halves_that_fit() {
        let kept = new("Desk", Listens::Network).unwrap();
        let given = serde_json::to_vec(&kept.pair).unwrap();
        let pair = Pair::read(&given).unwrap();
        assert_eq!(pair, kept.pair);
        assert_eq!(pair.key().unwrap(), kept.key().unwrap());
        assert_eq!(
            paired_link::tls::pin_of(pair.identity).unwrap(),
            kept.pin().unwrap()
        );
        assert_ne!(
            new("Desk", Listens::Network).unwrap().key,
            kept.key,
            "each is its own"
        );
    }

    #[test]
    fn a_pairing_of_another_version_or_without_a_key_is_not_taken() {
        let mut pair = new("Desk", Listens::Inside).unwrap().pair;
        pair.v = 2;
        assert!(Pair::read(&serde_json::to_vec(&pair).unwrap()).is_err());
        pair.v = VERSION;
        pair.key.pop();
        assert!(Pair::read(&serde_json::to_vec(&pair).unwrap()).is_err());
        assert!(Pair::read(b"{}").is_err());
    }

    #[test]
    fn only_addresses_are_tried() {
        let at = Where {
            port: 4722,
            at: vec![
                "192.0.2.4".into(),
                "fe80::1%en0".into(),
                "2001:db8::7".into(),
            ],
            pid: 1,
        };
        let tried: Vec<_> = at.addresses().iter().map(ToString::to_string).collect();
        assert_eq!(tried, ["192.0.2.4:4722", "[2001:db8::7]:4722"]);
    }
}
