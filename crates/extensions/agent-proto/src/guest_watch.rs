//! `guest.watch*`: which guest functions ran, in what order, with what
//! registers (docs/extensions/agent/agent-api-checks.md, "Guest call watch").
//!
//! `guest.watch` arms a watch on guest entry addresses; the runtime
//! appends a [`Hit`] to a bounded ring each time the runner dispatches an
//! entry to one. `guest.watch.read` returns the hits in order, and
//! `guest.watch.stop` disarms and returns the final counts.

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::Value;

/// Method names. Listed by `session.methods` wherever the agent runs.
pub mod method {
    /// Arm a watch ([`super::WatchParams`]).
    pub const WATCH: &str = "guest.watch";
    /// Read the hits ([`super::ReadParams`]).
    pub const READ: &str = "guest.watch.read";
    /// Disarm ([`super::WatchStatus`]).
    pub const STOP: &str = "guest.watch.stop";

    pub const ALL: &[&str] = &[WATCH, READ, STOP];
}

/// A guest address: a number, or a string (`"0x234ebc"`, or decimal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Addr(pub u32);

impl<'de> Deserialize<'de> for Addr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::Number(n) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .map(Addr)
                .ok_or_else(|| de::Error::custom("an address is a 32-bit unsigned number")),
            Value::String(s) => {
                let h = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"));
                match h {
                    Some(h) => u32::from_str_radix(h, 16),
                    None => s.parse(),
                }
                .map(Addr)
                .map_err(|_| de::Error::custom(format!("{s:?} is not an address (0x... or decimal)")))
            }
            _ => Err(de::Error::custom("an address is a number or a 0x string")),
        }
    }
}

/// `guest.watch`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchParams {
    /// Guest entry addresses to watch, 1 to 64.
    pub addresses: Vec<Addr>,
    /// Ring size in hits; 4096 when absent, at most 1048576. Past it the
    /// oldest hit goes and `dropped` counts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// Up to 16 guest words (read 32-bit little-endian) sampled on each
    /// hit, in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Addr>,
}

/// `guest.watch.read`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadParams {
    /// Empty the ring after reading (the counts keep running); false when
    /// absent.
    #[serde(default)]
    pub clear: bool,
}

/// One entry to a watched address.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// Hits since arming; a gap in a read shows a hit the ring dropped.
    pub seq: u64,
    /// The game tick and present count last seen by the agent.
    pub tick: u64,
    pub present: u64,
    /// The entry address, `0x...`.
    pub pc: String,
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
    pub ebx: u32,
    pub esp: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
    /// The word at `esp`: the return address at a call's entry. Absent
    /// when `esp` is unmapped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ret: Option<u32>,
    /// The sampled `words`, in order; null where unmapped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Option<u32>>,
}

/// Hits per address.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Count {
    /// `0x...`.
    pub address: String,
    pub hits: u64,
}

/// `guest.watch`, `guest.watch.read` and `guest.watch.stop` (the executor
/// adds the usual `at` stamp).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchStatus {
    /// Still armed (false in `guest.watch.stop`'s answer).
    pub active: bool,
    pub limit: usize,
    /// Hits since arming, and per address.
    pub total: u64,
    pub counts: Vec<Count>,
    /// Hits lost to a full ring.
    pub dropped: u64,
    /// Hits the ring held when answered, before any clear.
    pub held: usize,
    /// The hits in order: `guest.watch.read`'s, and what the ring still
    /// held at `guest.watch.stop`; empty from `guest.watch`.
    #[serde(default)]
    pub hits: Vec<Hit>,
}
