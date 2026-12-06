//! The bodies of the entity types that are not read from an object's
//! record: the six game-type engine globals (types 0 to 5), the game-engine
//! player (6), the statborg (7) and the breakable surface group (8). Retail
//! captures each from its own engine state; here the caller that owns that
//! state gives the record (`NetWorld::set_record`) and the bridge marks the
//! fields that moved and writes them with the codec of the type
//! (docs/live/netcode-options.md, "The layer").
//!
//! ```text
//!  type  record        encode                              fields
//!  0     Slayer        globals::encode          0xa4ab0    5
//!  1     Ctf           modes::encode_ctf        0x999f0    11
//!  2     Oddball       globals::encode          0xa4ab0    5
//!  3     King          modes::encode_king       0x9a3a0    7
//!  4     Territories   modes::encode_territories 0x9a6e0   22
//!  5     Juggernaut    modes::encode_juggernaut 0x9aad0    6
//!  6     Player        player::encode           0x9b240    11
//!  7     Statborg      statborg::encode         0x9bbf0    players + teams
//!  8     Breakable     device::encode_breakable 0x9cef0    1
//! ```
//!
//! A value a field cannot hold is a named panic (retail logs it and writes
//! the low bits; the layer refuses to).

use sim_net::device::{self, Breakable};
use sim_net::globals::{self, Common};
use sim_net::modes::{self, Ctf, Juggernaut, King, Territories};
use sim_net::player::{self, PlayerFields};
use sim_net::statborg::{self, Statborg};
use sim_net::stream::Stream;

/// A body that has no object behind it.
#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    Slayer(Common),
    Ctf(Ctf),
    Oddball(Common),
    King(King),
    Territories(Territories),
    Juggernaut(Juggernaut),
    Player(PlayerFields),
    Statborg(Statborg),
    Breakable(Breakable),
}

fn all(fields: u32) -> u32 {
    assert!(fields <= 32, "sim-net bridge: a record of {fields} fields needs more than the layer's 32-bit dirty mask");
    if fields == 32 { u32::MAX } else { (1u32 << fields) - 1 }
}

fn named<T, E: std::fmt::Debug>(what: &str, r: Result<Option<T>, E>) -> Option<T> {
    r.unwrap_or_else(|e| panic!("sim-net bridge: the {what} record holds a value its field cannot: {e:?}"))
}

impl Record {
    /// The entity type (`docs/live/actor-net/notes/ai-networking.md`, "Entity types").
    pub fn entity_type(&self) -> u16 {
        match self {
            Record::Slayer(_) => 0,
            Record::Ctf(_) => 1,
            Record::Oddball(_) => 2,
            Record::King(_) => 3,
            Record::Territories(_) => 4,
            Record::Juggernaut(_) => 5,
            Record::Player(_) => 6,
            Record::Statborg(_) => 7,
            Record::Breakable(_) => 8,
        }
    }

    /// The mask of every field the type has.
    pub fn fields(&self) -> u32 {
        all(match self {
            Record::Slayer(_) | Record::Oddball(_) => globals::FIELDS,
            Record::Ctf(_) => globals::FIELDS + Ctf::FIELDS,
            Record::King(_) => globals::FIELDS + King::FIELDS,
            Record::Territories(_) => globals::FIELDS + Territories::FIELDS,
            Record::Juggernaut(_) => globals::FIELDS + Juggernaut::FIELDS,
            Record::Player(_) => player::FIELDS,
            Record::Statborg(s) => s.shape().fields() as u32,
            Record::Breakable(_) => 1,
        })
    }

    /// The fields that differ from `old`, or every field when `old` is
    /// another type. A statborg compares row by row.
    pub fn changed(&self, old: &Record) -> u32 {
        if let (Record::Statborg(a), Record::Statborg(b)) = (self, old) {
            if a.shape() != b.shape() {
                return self.fields();
            }
            let rows = a.players.iter().chain(&a.teams).zip(b.players.iter().chain(&b.teams));
            return rows.enumerate().filter(|(_, (x, y))| x != y).fold(0, |m, (k, _)| m | (1 << k));
        }
        if self == old { 0 } else { self.fields() }
    }

    /// Writes the fields of `dirty` that fit. `None` when the packet cannot
    /// hold the presence bits plus `reserve`; else the fields written.
    pub fn encode(&self, dirty: u32, reserve: i32, w: &mut Stream) -> Option<u32> {
        let dirty = dirty & self.fields();
        let g = |e: Option<globals::Encoded>| e.map(|e| e.written);
        match self {
            Record::Slayer(c) | Record::Oddball(c) => g(named("globals", globals::encode(c, dirty, reserve, w))),
            Record::Ctf(s) => g(named("ctf", modes::encode_ctf(s, dirty, reserve, w))),
            Record::King(s) => g(named("king", modes::encode_king(s, dirty, reserve, w))),
            Record::Territories(s) => g(named("territories", modes::encode_territories(s, dirty, reserve, w))),
            Record::Juggernaut(s) => g(named("juggernaut", modes::encode_juggernaut(s, dirty, reserve, w))),
            Record::Player(p) => named("player", player::encode(p, dirty, reserve, w)).map(|e| e.written),
            Record::Statborg(s) => statborg::encode(s, u64::from(dirty), reserve, w).map(|e| e.written as u32),
            Record::Breakable(b) => device::encode_breakable(b, dirty, reserve, w).map(|e| e.written),
        }
    }
}
