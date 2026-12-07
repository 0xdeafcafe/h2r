//! The `h1mv` store entry and the mark that names it
//! (docs/games/h1/physics.md, "Data kept from Halo 1").
//!
//! The entry is a tag of its own group, keyed `halo1\<path>.h1mv` beside the
//! converted `vehi` or `bipd`. Its root is Halo 2's form (data fields of 8
//! bytes: length, address); each part is one data field holding Halo 1's
//! bytes ([`super`]):
//!
//! | Root | Field |
//! |---|---|
//! | `+0x00` `u16` | [`Kind`] |
//! | `+0x02` `u16` | [`VERSION`] |
//! | `+0x04` data | `phys` (empty for a biped, and for a vehicle that names none) |
//! | `+0x0c` data | `vehicle` or `biped` |
//! | `+0x14` data | `unit` |
//! | `+0x1c` data | `materials` |
//! | `+0x24` data | `nodes` |
//! | `+0x2c` data | `player` (empty when the `matg` holds no player information) |
//! | `+0x34` data | `tail` (empty for a biped) |
//!
//! The converted object names its entry in the spare word pair at
//! `obje +0xa4` ([`MARK_AT`]): the four characters `H1MV`, then the entry's
//! datum. Halo 2 keeps an always-empty block there (V: every disc object,
//! docs/formats/tags/objects.md, "The shared `obje` header"), the route
//! `H1PC` and `H1PP` take for effects
//! (`crates/games/h1-tags/src/attachment.rs`).

use map::build::Block;

use super::{Error, Result, biped, materials, nodes, phys, player, tail, unit, vehicle};

/// The entry's group.
pub const GROUP: [u8; 4] = *b"h1mv";
/// The mark at [`MARK_AT`] of a converted object whose movement is Halo 1's.
pub const MARK: u32 = u32::from_le_bytes(*b"H1MV");
/// `obje +0xa4`: the mark.
pub const MARK_AT: usize = 0xa4;
/// `obje +0xa8`: the entry's datum.
pub const ID_AT: usize = 0xa8;

/// The root's layout version.
pub const VERSION: u16 = 3;
/// Root bytes.
pub const ROOT_LEN: usize = 0x3c;
/// `u16`: [`Kind`].
pub const KIND: usize = 0x00;
/// `u16`: [`VERSION`].
pub const VERSION_AT: usize = 0x02;
/// The seven data fields, in part order.
pub const PARTS: [usize; 7] = [0x04, 0x0c, 0x14, 0x1c, 0x24, 0x2c, 0x34];
/// Bytes of a data field.
pub const DATA_LEN: usize = 8;

/// Which step the entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// 0: the vehicle step; the words are the [`vehicle`] part.
    Vehicle,
    /// 1: the biped step; the words are the [`biped`] part.
    Biped,
}

impl Kind {
    fn word(self) -> u16 {
        match self {
            Kind::Vehicle => 0,
            Kind::Biped => 1,
        }
    }
}

/// An `h1mv` entry: its kind and its seven parts' bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub phys: Vec<u8>,
    /// The `vehicle` part for a vehicle, the `biped` part for a biped.
    pub words: Vec<u8>,
    pub unit: Vec<u8>,
    pub materials: Vec<u8>,
    pub nodes: Vec<u8>,
    /// The `matg` player information's head ([`player`]); empty for none.
    pub player: Vec<u8>,
    /// The `tail` part for a vehicle; empty for a biped.
    pub tail: Vec<u8>,
}

/// An entry's parts, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub phys: Option<phys::Phys>,
    pub vehicle: Option<vehicle::Vehicle>,
    pub biped: Option<biped::Biped>,
    pub unit: unit::Unit,
    pub materials: Vec<materials::Terrain>,
    pub nodes: Vec<String>,
    pub player: Option<player::Player>,
    /// A vehicle's `tail` part; a biped's is empty and reads as the
    /// default (nothing named, no suspension).
    pub tail: tail::TailWords,
}

impl Entry {
    /// Every part through its reader. This is the converter's check: a
    /// type word past 6 ([`Error::UnknownType`]) is an error.
    pub fn read(&self) -> Result<Read> {
        let (vehicle, biped) = match self.kind {
            Kind::Vehicle => (Some(vehicle::Vehicle::read(&self.words)?), None),
            Kind::Biped => (None, Some(biped::Biped::read(&self.words)?)),
        };
        // A vehicle with no `phys` is one Halo 1 runs no physics for: the
        // vehicle update `0x39450` tests `vehi +0x8c` against none first.
        let phys = (!self.phys.is_empty()).then(|| phys::Phys::read(&self.phys)).transpose()?;
        let tail = match self.kind {
            Kind::Vehicle => tail::TailWords::read(&self.tail)?,
            Kind::Biped if self.tail.is_empty() => tail::TailWords::default(),
            Kind::Biped => return Err(Error::Entry("a biped entry with a tail part")),
        };
        Ok(Read {
            phys,
            vehicle,
            biped,
            unit: unit::Unit::read(&self.unit)?,
            materials: materials::read(&self.materials)?,
            nodes: nodes::read(&self.nodes)?,
            player: player::read(&self.player)?,
            tail,
        })
    }

    fn parts(&self) -> [&[u8]; 7] {
        [&self.phys, &self.words, &self.unit, &self.materials, &self.nodes, &self.player, &self.tail]
    }

    /// The root's bytes: kind, version, and each data field's length (its
    /// address is the build's, zero here).
    pub fn root(&self) -> Vec<u8> {
        let mut r = vec![0u8; ROOT_LEN];
        r[KIND..KIND + 2].copy_from_slice(&self.kind.word().to_le_bytes());
        r[VERSION_AT..VERSION_AT + 2].copy_from_slice(&VERSION.to_le_bytes());
        for (at, p) in PARTS.iter().zip(self.parts()) {
            r[*at..*at + 4].copy_from_slice(&(p.len() as u32).to_le_bytes());
        }
        r
    }

    /// The entry as a tag to build: the root and one data fixup per part.
    pub fn to_block(&self) -> Block {
        let mut b = Block::new(self.root());
        for (at, p) in PARTS.iter().zip(self.parts()) {
            b.data(*at as u32, Block::new(p.to_vec()));
        }
        b
    }

    /// The entry from its root's bytes, with `data(length, address)` giving
    /// a data field's bytes (an empty field asks for nothing).
    pub fn from_root(root: &[u8], data: &dyn Fn(u32, u32) -> Option<Vec<u8>>) -> Result<Entry> {
        if root.len() < ROOT_LEN {
            return Err(Error::TooShort { part: "h1mv root", len: root.len(), need: ROOT_LEN });
        }
        let word = |at: usize| u32::from_le_bytes(root[at..at + 4].try_into().expect("4 bytes"));
        let half = |at: usize| u16::from_le_bytes([root[at], root[at + 1]]);
        let kind = match half(KIND) {
            0 => Kind::Vehicle,
            1 => Kind::Biped,
            _ => return Err(Error::Entry("an unknown kind")),
        };
        if half(VERSION_AT) != VERSION {
            return Err(Error::Entry("an unknown root version"));
        }
        let mut parts = PARTS.iter().map(|&at| {
            let (len, address) = (word(at), word(at + 4));
            if len == 0 {
                return Ok(Vec::new());
            }
            match data(len, address) {
                Some(d) if d.len() == len as usize => Ok(d),
                _ => Err(Error::Entry("a part's data does not resolve")),
            }
        });
        let mut next = || parts.next().expect("seven parts");
        Ok(Entry {
            kind,
            phys: next()?,
            words: next()?,
            unit: next()?,
            materials: next()?,
            nodes: next()?,
            player: next()?,
            tail: next()?,
        })
    }
}

/// The Halo 1 tags an entry is made from, each its tag data.
#[derive(Clone, Copy, Debug)]
pub struct Sources<'a> {
    /// The `vehi` or `bipd`.
    pub object: &'a [u8],
    /// Its `phys` (`obje +0x80`), if it names one.
    pub phys: Option<&'a [u8]>,
    /// Its model (`obje +0x28`, a `mod2`), if it names one.
    pub model: Option<&'a [u8]>,
    /// The map's globals (`matg`).
    pub matg: &'a [u8],
    /// The animation graph a vehicle names (`obje +0x38`, an `antr`), if
    /// it names one.
    pub graph: Option<&'a [u8]>,
}

/// The entry for a Halo 1 object, every part checked ([`Entry::read`]).
/// `resolve` gives a block's elements in the map the sources are from.
pub fn from_halo1(kind: Kind, s: &Sources<'_>, resolve: &super::Resolve<'_>) -> Result<Entry> {
    let e = Entry {
        kind,
        phys: s.phys.map(|p| phys::part(p, resolve)).transpose()?.unwrap_or_default(),
        words: match kind {
            Kind::Vehicle => vehicle::part(s.object)?,
            Kind::Biped => biped::part(s.object, resolve)?,
        },
        unit: unit::part(s.object)?,
        materials: materials::part(s.matg, resolve)?,
        nodes: s.model.map(|m| nodes::part(m, resolve)).transpose()?.unwrap_or_default(),
        player: player::part(s.matg, resolve)?,
        tail: match kind {
            Kind::Vehicle => tail::part(s.object, s.graph, s.matg, resolve)?,
            Kind::Biped => Vec::new(),
        },
    };
    e.read()?;
    Ok(e)
}

/// The entry's datum a converted object's root names at [`MARK_AT`], when
/// it carries the mark.
pub fn marked(definition: &[u8]) -> Option<u32> {
    let w = |at: usize| definition.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
    (w(MARK_AT)? == MARK).then_some(w(ID_AT)?)
}

/// Writes the mark into a converted object's root; the datum at [`ID_AT`]
/// is the caller's fixup.
pub fn write_mark(definition: &mut [u8]) {
    definition[MARK_AT..MARK_AT + 4].copy_from_slice(&MARK.to_le_bytes());
}
