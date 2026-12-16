//! Halo 1's nine shader tag groups: where each lays its fields, blocks and
//! references (docs/engine/native-render/h1-shaders.md, "The nine groups").
//!
//! One reader per group, in the module of the family that draws it:
//!
//! | Group | Module | Root |
//! |---|---|---|
//! | `senv` | [`environment`] | `0x344` |
//! | `soso` | [`model`] | `0x1b8` |
//! | `sotr` | [`generic`] | `0x6c` |
//! | `schi`, `scex` | [`chicago`] | `0x6c`, `0x78` |
//! | `swat` | [`water`] | `0x140` |
//! | `sgla` | [`glass`] | `0x1e0` |
//! | `smet` | [`meter`] | `0x104` |
//! | `spla` | [`plasma`] | `0x14c` |
//!
//! A tag is its root, then each block's elements in field order. The
//! converter ([`h1_convert::h1_shaders`], `crates/games/h1-convert`), the
//! renderer and Studio read it here and nowhere else: the offsets the old
//! conversion kept in `shad`, `sky_shaders`, `textures` and Studio's
//! `h1_view::art` are this module's.
//!
//! Every reader works on bytes: the root (its length is the group's
//! [`Group::root_len`]), and for a block's elements a `resolve` closure the
//! caller gives, since an element's address is the map's. A [`Shape`] names
//! every reference and block of a group, which is all a store entry needs
//! to keep a tag as it is. Layouts are the same on the Xbox disc and in
//! Custom Edition (V: `tests/disc.rs`); only the type word at `+0x24`
//! differs ([`Group::type_word`]).
//!
//! No game data is here: offsets and sizes only.

use std::fmt;

pub mod chicago;
pub mod environment;
pub mod generic;
pub mod glass;
pub mod meter;
pub mod model;
pub mod plasma;
pub mod water;

#[cfg(test)]
mod tests;

/// Every shader tag starts with this header: radiosity properties, the
/// shader flags, the material type at [`MATERIAL_TYPE`] and the shader type
/// word at [`TYPE_WORD`]. A group's own fields follow it.
pub const HEADER_LEN: usize = 0x28;
/// The radiosity properties at the head of [`HEADER_LEN`]: flags `u16` at
/// `+0x00`, detail level `u16` at `+0x02`, power `f32` at
/// [`RADIOSITY_POWER`], the emitted light's colour (RGB `f32`) at
/// [`RADIOSITY_COLOUR`] and the colour of light through the surface (RGB
/// `f32`) at [`RADIOSITY_TINT`].
pub const RADIOSITY_POWER: usize = 0x04;
/// The emitted light's colour, three `f32`.
pub const RADIOSITY_COLOUR: usize = 0x08;
/// The tint of light passing through, three `f32`.
pub const RADIOSITY_TINT: usize = 0x14;
/// The material type (`u16`, an index into Halo 1's 33 material types).
pub const MATERIAL_TYPE: usize = 0x22;

/// A shader's radiosity properties: what Halo 1's lightmap bake read. A
/// surface with a positive power is an area emitter in that bake (Halo 1's
/// lamps).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Radiosity {
    pub flags: u16,
    pub detail_level: u16,
    pub power: f32,
    pub colour: [f32; 3],
    pub tint: [f32; 3],
}

impl Radiosity {
    /// The properties at the head of a shader's root, `None` when the root
    /// is shorter than [`HEADER_LEN`].
    pub fn read(root: &[u8]) -> Option<Self> {
        if root.len() < HEADER_LEN {
            return None;
        }
        let u = |at: usize| u16::from_le_bytes([root[at], root[at + 1]]);
        let f = |at: usize| f32::from_le_bytes(root[at..at + 4].try_into().expect("four bytes"));
        let rgb = |at: usize| [f(at), f(at + 4), f(at + 8)];
        Some(Self {
            flags: u(0),
            detail_level: u(2),
            power: f(RADIOSITY_POWER),
            colour: rgb(RADIOSITY_COLOUR),
            tint: rgb(RADIOSITY_TINT),
        })
    }

    /// Whether the bake took the surface as an emitter: a finite power
    /// above zero.
    pub fn emits(&self) -> bool {
        self.power.is_finite() && self.power > 0.0
    }
}
/// The shader type word (`u16`): differs between Xbox and Custom Edition and
/// is read by nothing, so a stored tag zeroes it.
pub const TYPE_WORD: usize = 0x24;
/// A tag reference field: group, name address, name length, tag id.
pub const REF_LEN: usize = 16;
/// A block field: count, address, one more word.
pub const BLOCK_LEN: usize = 12;
/// The id word of a null reference.
pub const NULL_ID: u32 = u32::MAX;

/// Where a map came from: the type word and the soso channel order differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The Xbox disc.
    Xbox,
    /// A Custom Edition (PC) map.
    Ce,
}

/// One of the nine shader tag groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// `senv`, environment.
    Environment,
    /// `soso`, model.
    Model,
    /// `sotr`, transparent generic.
    Generic,
    /// `schi`, transparent chicago.
    Chicago,
    /// `scex`, transparent chicago extended (Custom Edition only).
    ChicagoExtended,
    /// `swat`, transparent water.
    Water,
    /// `sgla`, transparent glass.
    Glass,
    /// `smet`, transparent meter.
    Meter,
    /// `spla`, transparent plasma.
    Plasma,
}

impl Group {
    /// The nine, in the order of the page's table.
    pub const ALL: [Group; 9] = [
        Group::Environment,
        Group::Model,
        Group::Generic,
        Group::Chicago,
        Group::ChicagoExtended,
        Group::Water,
        Group::Glass,
        Group::Meter,
        Group::Plasma,
    ];

    /// The group of the four-character code, `None` for any other group.
    pub fn from_code(code: &[u8; 4]) -> Option<Group> {
        Group::ALL.into_iter().find(|g| &g.code() == code)
    }

    /// The four-character code.
    pub const fn code(self) -> [u8; 4] {
        *match self {
            Group::Environment => b"senv",
            Group::Model => b"soso",
            Group::Generic => b"sotr",
            Group::Chicago => b"schi",
            Group::ChicagoExtended => b"scex",
            Group::Water => b"swat",
            Group::Glass => b"sgla",
            Group::Meter => b"smet",
            Group::Plasma => b"spla",
        }
    }

    /// The group's code as text.
    pub fn name(self) -> &'static str {
        match self {
            Group::Environment => "senv",
            Group::Model => "soso",
            Group::Generic => "sotr",
            Group::Chicago => "schi",
            Group::ChicagoExtended => "scex",
            Group::Water => "swat",
            Group::Glass => "sgla",
            Group::Meter => "smet",
            Group::Plasma => "spla",
        }
    }

    /// Whether `code` is one of the nine groups (or the shader base group
    /// `shdr`, which a reference to any shader may name).
    pub fn is_shader_code(code: &[u8; 4]) -> bool {
        code == b"shdr" || Group::from_code(code).is_some()
    }

    /// The type word a tag of this group carries on the Xbox disc, `None`
    /// for `scex`, which has no tag and no draw code there. V: the word at
    /// `+0x24` of every shader tag of the disc (`tests/disc.rs`); E
    /// `0x66974`, the transparent draw's switch.
    pub const fn xbox_type(self) -> Option<u16> {
        Some(match self {
            Group::Environment => 3,
            Group::Model => 4,
            Group::Generic => 5,
            Group::Chicago => 6,
            Group::ChicagoExtended => return None,
            Group::Water => 7,
            Group::Glass => 8,
            Group::Meter => 9,
            Group::Plasma => 10,
        })
    }

    /// The type word of a Custom Edition tag: `scex` is 7, and the groups
    /// after it are one higher than on the Xbox.
    pub const fn ce_type(self) -> u16 {
        match self {
            Group::Environment => 3,
            Group::Model => 4,
            Group::Generic => 5,
            Group::Chicago => 6,
            Group::ChicagoExtended => 7,
            Group::Water => 8,
            Group::Glass => 9,
            Group::Meter => 10,
            Group::Plasma => 11,
        }
    }

    /// The type word a tag of this group has in a map of `origin`.
    pub fn type_word(self, origin: Origin) -> Option<u16> {
        match origin {
            Origin::Xbox => self.xbox_type(),
            Origin::Ce => Some(self.ce_type()),
        }
    }

    /// The group a type word names in a map of `origin`.
    pub fn from_type_word(origin: Origin, word: u16) -> Option<Group> {
        Group::ALL
            .into_iter()
            .find(|g| g.type_word(origin) == Some(word))
    }

    /// The length of the root: the header and the group's fields, before the
    /// first block's elements. V: the first element of each block of every
    /// tag of a group is this far from the tag's start, and a group with no
    /// block is this long (`tests/disc.rs`; `scex` from Custom Edition).
    pub const fn root_len(self) -> usize {
        match self {
            Group::Environment => environment::ROOT_LEN,
            Group::Model => model::ROOT_LEN,
            Group::Generic => generic::ROOT_LEN,
            Group::Chicago => chicago::ROOT_LEN,
            Group::ChicagoExtended => chicago::EXTENDED_ROOT_LEN,
            Group::Water => water::ROOT_LEN,
            Group::Glass => glass::ROOT_LEN,
            Group::Meter => meter::ROOT_LEN,
            Group::Plasma => plasma::ROOT_LEN,
        }
    }

    /// Every reference and block of the group.
    pub const fn shape(self) -> &'static Shape {
        match self {
            Group::Environment => &environment::SHAPE,
            Group::Model => &model::SHAPE,
            Group::Generic => &generic::SHAPE,
            Group::Chicago => &chicago::SHAPE,
            Group::ChicagoExtended => &chicago::EXTENDED_SHAPE,
            Group::Water => &water::SHAPE,
            Group::Glass => &glass::SHAPE,
            Group::Meter => &meter::SHAPE,
            Group::Plasma => &plasma::SHAPE,
        }
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A reference field the layout names: where it is, what it may name and
/// what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Offset of the field in its root or element.
    pub at: usize,
    /// The group a non-null reference names: `bitm`, `lens`, or `shdr` for
    /// any of the nine shader groups.
    pub target: &'static [u8; 4],
    /// What the target is for, in the family's words.
    pub role: &'static str,
}

/// A block field the layout names, with what its elements hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockShape {
    /// Offset of the block field in its root or element.
    pub at: usize,
    /// Bytes per element.
    pub stride: usize,
    /// What the elements are.
    pub role: &'static str,
    /// The references in each element.
    pub refs: &'static [Slot],
    /// The blocks in each element.
    pub blocks: &'static [BlockShape],
}

/// What a group's tag holds that is not plain numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The root's references.
    pub refs: &'static [Slot],
    /// The root's blocks, in field order.
    pub blocks: &'static [BlockShape],
}

/// A bitmap slot.
pub(crate) const fn bitmap(at: usize, role: &'static str) -> Slot {
    Slot {
        at,
        target: b"bitm",
        role,
    }
}

/// A lens flare slot.
pub(crate) const fn lens(at: usize) -> Slot {
    Slot {
        at,
        target: b"lens",
        role: "lens flare",
    }
}

/// Why a tag's bytes are not a shader of their group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Fewer bytes than the layout reads.
    TooShort {
        /// The group.
        group: Group,
        /// What the tag has.
        len: usize,
        /// What the layout needs.
        need: usize,
    },
    /// A reference names the wrong group.
    Ref {
        /// The group.
        group: Group,
        /// Where the reference is.
        at: usize,
        /// The group it names.
        names: [u8; 4],
        /// The group it may name.
        expected: [u8; 4],
    },
    /// A block does not fit where it says its elements are.
    Block {
        /// The group.
        group: Group,
        /// Where the block field is.
        at: usize,
        /// What is wrong.
        why: &'static str,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = |c: &[u8; 4]| String::from_utf8_lossy(c).into_owned();
        match self {
            Error::TooShort { group, len, need } => {
                write!(f, "a {group} shader of {len:#x} bytes; its layout needs {need:#x}")
            }
            Error::Ref {
                group,
                at,
                names,
                expected,
            } => write!(
                f,
                "{group} shader: the reference at +{at:#x} names a `{}`, not a `{}`",
                t(names),
                t(expected)
            ),
            Error::Block { group, at, why } => {
                write!(f, "{group} shader: the block at +{at:#x}: {why}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// A tag reference field read from bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ref {
    /// The group the field names, as four characters.
    pub group: [u8; 4],
    /// The tag id word ([`NULL_ID`] for none).
    pub id: u32,
}

impl Ref {
    /// The reference at `at` of `d`.
    pub fn read(d: &[u8], at: usize) -> Option<Ref> {
        let f = d.get(at..at.checked_add(REF_LEN)?)?;
        Some(Ref {
            group: u32::from_le_bytes(f[0..4].try_into().ok()?).to_be_bytes(),
            id: u32::from_le_bytes(f[12..16].try_into().ok()?),
        })
    }

    /// Whether it names no tag.
    pub fn is_null(&self) -> bool {
        self.id == NULL_ID
    }
}

/// A block field read from bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockField {
    /// Element count.
    pub count: u32,
    /// Address of the first element.
    pub address: u32,
}

impl BlockField {
    /// The block field at `at` of `d`.
    pub fn read(d: &[u8], at: usize) -> Option<BlockField> {
        let f = d.get(at..at.checked_add(BLOCK_LEN)?)?;
        Some(BlockField {
            count: u32::from_le_bytes(f[0..4].try_into().ok()?),
            address: u32::from_le_bytes(f[4..8].try_into().ok()?),
        })
    }
}

/// Gives a block's elements: `count * stride` bytes at its address.
pub type Resolve<'a> = dyn Fn(BlockField, usize) -> Option<&'a [u8]> + 'a;

/// A map's 2D animation run (`u16` source, `u16` function, then period,
/// phase and scale as `f32`): u, v and rotation each have one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animation {
    /// The input: 0 is game time.
    pub source: u16,
    /// The periodic function: 6 is the slide, a sawtooth.
    pub function: u16,
    /// Seconds; negative runs the other way.
    pub period: f32,
    /// Phase.
    pub phase: f32,
    /// Scale.
    pub scale: f32,
}

impl Animation {
    /// Bytes in one run.
    pub const LEN: usize = 0x10;

    /// The run at `at` of `f`. The caller has checked the length.
    pub fn read(f: &Fields<'_>, at: usize) -> Self {
        Self {
            source: f.u16(at),
            function: f.u16(at + 2),
            period: f.f32(at + 4),
            phase: f.f32(at + 8),
            scale: f.f32(at + 12),
        }
    }
}

/// Typed reads over a tag's root or an element.
#[derive(Clone, Copy, Debug)]
pub struct Fields<'a> {
    group: Group,
    d: &'a [u8],
}

impl<'a> Fields<'a> {
    /// `d` as a tag of `group`, which must be at least `need` bytes.
    pub fn new(group: Group, d: &'a [u8], need: usize) -> Result<Self> {
        if d.len() < need {
            return Err(Error::TooShort {
                group,
                len: d.len(),
                need,
            });
        }
        Ok(Fields { group, d })
    }

    /// The bytes.
    pub fn bytes(&self) -> &'a [u8] {
        self.d
    }

    /// A `u8`. The caller has checked the length.
    pub fn u8(&self, at: usize) -> u8 {
        self.d[at]
    }

    /// A `u16`.
    pub fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.d[at], self.d[at + 1]])
    }

    /// An `i16`.
    pub fn i16(&self, at: usize) -> i16 {
        self.u16(at) as i16
    }

    /// A `u32`.
    pub fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.d[at..at + 4].try_into().expect("4"))
    }

    /// An `f32`.
    pub fn f32(&self, at: usize) -> f32 {
        f32::from_bits(self.u32(at))
    }

    /// Three `f32`s.
    pub fn rgb(&self, at: usize) -> [f32; 3] {
        [self.f32(at), self.f32(at + 4), self.f32(at + 8)]
    }

    /// The reference of `slot`: null, or naming the group it may.
    pub fn reference(&self, slot: Slot) -> Result<Ref> {
        let r = Ref::read(self.d, slot.at).ok_or(Error::TooShort {
            group: self.group,
            len: self.d.len(),
            need: slot.at + REF_LEN,
        })?;
        let ok = r.is_null()
            || r.group == *slot.target
            || (slot.target == b"shdr" && Group::is_shader_code(&r.group));
        if ok {
            Ok(r)
        } else {
            Err(Error::Ref {
                group: self.group,
                at: slot.at,
                names: r.group,
                expected: *slot.target,
            })
        }
    }

    /// The element bytes of the block at `block.at`, `None` for an empty
    /// block. A block `resolve` cannot give is an error.
    pub fn elements<'r>(
        &self,
        block: &BlockShape,
        resolve: &Resolve<'r>,
    ) -> Result<Option<&'r [u8]>> {
        let field = BlockField::read(self.d, block.at).ok_or(Error::TooShort {
            group: self.group,
            len: self.d.len(),
            need: block.at + BLOCK_LEN,
        })?;
        if field.count == 0 {
            return Ok(None);
        }
        let bytes = resolve(field, block.stride).ok_or(Error::Block {
            group: self.group,
            at: block.at,
            why: "its elements are not in the map",
        })?;
        if bytes.len() != field.count as usize * block.stride {
            return Err(Error::Block {
                group: self.group,
                at: block.at,
                why: "its elements are not count times stride bytes",
            });
        }
        Ok(Some(bytes))
    }
}

/// The bitmaps a shader draws, by the role the converter and Studio read
/// them in ([`maps`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Maps {
    /// The base map.
    pub base: Option<Ref>,
    /// The detail map.
    pub detail: Option<Ref>,
    /// The bump map.
    pub bump: Option<Ref>,
}

/// The bitmaps of the shader `d` of `group` by role: `senv` base, primary
/// detail (else micro detail) and bump; `soso` base and detail; `swat` and
/// `smet` their map; `schi`, `scex` and `sotr` their first map (the first
/// element of the maps block, the second block when the first is empty);
/// `sgla` its diffuse map; `spla` its first noise map. A reference that
/// does not read is an error, a null one is `None`.
pub fn maps<'r>(group: Group, d: &[u8], resolve: &Resolve<'r>) -> Result<Maps> {
    match group {
        Group::Environment => environment::Environment::read(d).map(|e| e.maps()),
        Group::Model => model::Model::read(d).map(|m| m.maps()),
        Group::Generic => generic::Generic::read(d).and_then(|g| g.maps(resolve)),
        Group::Chicago | Group::ChicagoExtended => {
            chicago::Chicago::read(group, d).and_then(|c| c.maps(resolve))
        }
        Group::Water => water::Water::read(d).map(|w| w.maps()),
        Group::Glass => glass::Glass::read(d).map(|g| g.maps()),
        Group::Meter => meter::Meter::read(d).map(|m| m.maps()),
        Group::Plasma => plasma::Plasma::read(d).map(|p| p.maps()),
    }
}

/// `Some(r)` for a non-null reference.
pub(crate) fn named(r: Ref) -> Option<Ref> {
    (!r.is_null()).then_some(r)
}

/// Checks `d`'s root and every reference and block the group's shape names:
/// what a store entry needs before it keeps a tag as it is. Returns the
/// references of the root and, through `resolve`, of each block's elements.
pub fn check<'r>(group: Group, d: &[u8], resolve: &Resolve<'r>) -> Result<()> {
    let shape = group.shape();
    let root = Fields::new(group, d, group.root_len())?;
    for s in shape.refs {
        root.reference(*s)?;
    }
    fn blocks<'r>(
        group: Group,
        parent: &Fields<'_>,
        shapes: &[BlockShape],
        resolve: &Resolve<'r>,
    ) -> Result<()> {
        for b in shapes {
            let Some(bytes) = parent.elements(b, resolve)? else {
                continue;
            };
            for e in bytes.chunks_exact(b.stride) {
                let f = Fields::new(group, e, b.stride)?;
                for s in b.refs {
                    f.reference(*s)?;
                }
                blocks(group, &f, b.blocks, resolve)?;
            }
        }
        Ok(())
    }
    blocks(group, &root, shape.blocks, resolve)
}
