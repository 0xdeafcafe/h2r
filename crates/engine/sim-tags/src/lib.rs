//! The simulation's typed tag store (docs/engine/sim-tags/tag-store.md).
//!
//! Tag definitions are Rust structs generated from the definition files
//! (`generated`, written by `cargo xtask tags-gen`). A [`TagStore`] holds
//! them by tag index, decoded through a [`TagBytes`] source, and drops them
//! when the epoch moves or a tag is written. No guest memory is visible
//! here: the source is a trait the bridge implements over the guest and a
//! later reader can implement over a `.map` file.
#![deny(clippy::disallowed_methods)]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

use std::marker::PhantomData;

pub mod character_shapes;
pub mod device;
pub mod formats;
pub mod generated;
pub mod grenade;
pub mod netpoint;
pub mod read;
mod store;

pub use store::TagStore;
/// The task-specific squad area rules the native AI walk shares with the
/// guest hooks (docs/games/h1-runtime/ai-control.md, "Task-specific squad areas").
pub use tags::order_areas;

/// The first word of an engine extension area: the bytes `h2ex` as a
/// little-endian word (`tags::defs::EXTENSION_SIGNATURE`, checked by a
/// test). Written by the converters; not tested by any reader: the tag's
/// format marker says whether the area is there ([`read::extended`]).
pub const EXTENSION_SIGNATURE: u32 = u32::from_le_bytes(*b"h2ex");

/// A failed read or an element count that cannot be a tag's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// `len` bytes at `at` are not in the source.
    Read { at: u32, len: u32 },
    /// A block at `at` claims `count` elements.
    Count { at: u32, count: i32 },
}

/// Where a tag is: its datum, group and data address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagLoc {
    /// The tag's full salted datum.
    pub datum: u32,
    /// The group's four characters, in the order the files write them
    /// (`b"weap"`).
    pub group: [u8; 4],
    /// The tag's data in the source's address space.
    pub address: u32,
}

/// A source of tag bytes. The guest implements it over the tag index at
/// `[0x4e3b44]`; a `.map` reader can implement it over the file.
pub trait TagBytes {
    /// The tags in the index: slots at or past it do not resolve.
    fn tag_count(&self) -> u32;
    /// The tag in slot `index`, or `None` for an empty slot or one with no
    /// data.
    fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault>;
    /// Fill `buf` from `at`: all or nothing.
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault>;

    /// The source format of the tag whose data starts at `at`
    /// ([`formats`]): the loaded map's table, by the datum of the tag the
    /// index places there. Halo 2's for an address no tag starts at.
    fn format_at(&self, at: u32) -> formats::TagFormat {
        let n = self.tag_count().min(u32::from(u16::MAX) + 1);
        (0..n)
            .filter_map(|i| self.locate(i as u16).ok().flatten())
            .find(|loc| loc.address == at)
            .map_or(formats::TagFormat::Halo2, |loc| formats::of(loc.datum))
    }
}

/// A tag group, as a type: what makes a [`TagRef`] say which group it names.
pub trait Group {
    /// The four characters, as the files write them.
    const FOURCC: [u8; 4];
}

/// The group of a reference that names more than one (or any).
#[derive(Clone, Copy, Debug)]
pub struct AnyGroup;

impl Group for AnyGroup {
    const FOURCC: [u8; 4] = [0; 4];
}

/// A reference to a tag of group `G`: its datum, which is [`TagRef::NONE`]
/// for null.
pub struct TagRef<G> {
    pub datum: u32,
    group: PhantomData<fn() -> G>,
}

impl<G> TagRef<G> {
    pub const NONE: u32 = 0xffff_ffff;

    pub const fn new(datum: u32) -> Self {
        Self {
            datum,
            group: PhantomData,
        }
    }

    pub const fn is_none(&self) -> bool {
        self.datum == Self::NONE
    }

    /// The referenced tag's slot (the datum's low half).
    pub const fn index(&self) -> u16 {
        self.datum as u16
    }
}

impl<G> Clone for TagRef<G> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<G> Copy for TagRef<G> {}

impl<G> PartialEq for TagRef<G> {
    fn eq(&self, other: &Self) -> bool {
        self.datum == other.datum
    }
}

impl<G> Eq for TagRef<G> {}

impl<G> std::fmt::Debug for TagRef<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TagRef({:#010x})", self.datum)
    }
}

/// A string ID: the engine's interned-name handle. Not a tag datum, so it
/// is its own type and cannot be passed where a reference is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StringId(pub u32);

/// A struct generated from a definition: how it is read.
pub trait Decode: Sized {
    /// The element's size in bytes.
    const SIZE: u32;

    /// Decode the element at `at`.
    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault>;
}

/// A group's root struct.
pub trait Record: Decode + Send + Sync + 'static {
    type G: Group;
}

#[cfg(test)]
mod tests;
