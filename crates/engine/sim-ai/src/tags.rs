//! `AiTags`: the scenario's AI data as typed views, built at map load and
//! declared as `sim-objects/src/defs.rs` declares object tags: characters,
//! styles, dialogue tags, the scenario's squads, zones, firing positions,
//! orders, point sets and flocks (docs/engine/sim-ai/ai-port-plan.md, "The store").
//! Static: nothing in it changes during a tick. A lane adds the views it reads.
//!
//! Every view reads its tag; none is a `gap!` body now.
//!
//! The filled views are read once by [`AiTags::load`] from a [`TagBytes`]
//! source (the guest's tag index, or a `.map` reader), with the offsets of
//! `crates/formats/tag-defs-data/defs/*.txt`. A read the views do not hold (an index past a
//! block, a tag of another group, views read with no scenario, bsp or globals tag) is a gap that
//! reads what retail reads there, from guest memory ([`retail`]).

use std::collections::BTreeMap;

use sim_tags::generated::Vehi;
use sim_tags::read::{block, bytes, f32_at, i16_at, i32_at, u32_at, u8_at};
use sim_tags::{Decode, Fault, TagBytes};

pub(crate) mod retail;
mod write;

/// Where the floats of [`AiTags::globals_float`] lie in the globals tag's first block element: the jump table
/// of `1c9e50` (`0x1c9ebc`) maps the indices 1 to 8 to them.
pub const GLOBALS_FLOAT_OFFSETS: [usize; 8] = [0x0, 0x8, 0x10, 0x18, 0x20, 0x24, 0x28, 0x2c];

/// The AI's static tag data.
#[derive(Clone, Debug, Default)]
pub struct AiTags {
    /// The scenario's flock block (`scnr+0x350`); `None` before a scenario is loaded.
    flocks: Option<Vec<ScenarioFlock>>,
    /// The structure bsp's views (`[0x4e0348]`); `None` before one is loaded.
    bsp: Option<BspTags>,
    /// The vehicle definitions by tag slot (retail indexes the tag index by the datum's low word).
    vehicles: BTreeMap<u16, VehicleTag>,
    /// The character tags by slot.
    characters: BTreeMap<u16, CharacterTag>,
    /// The scenario's AI block in the globals tag: outer `None` before one is loaded.
    ai_block: Option<Option<ScenarioAi>>,
    /// The first element of the globals tag's block at `+0xc8` (count) and `+0xcc`: its floats at `+0x158` and
    /// `+0x15c`; outer `None` before a globals tag is loaded, inner `None` when the count is not above zero.
    hold: Option<Option<(f32, f32)>>,
    /// The eight floats `1c9e50` indexes in that first element, at [`GLOBALS_FLOAT_OFFSETS`]; the nesting is `hold`'s.
    globals_floats: Option<Option<[f32; 8]>>,
    /// The dword at `+0xbc` of each biped, vehicle, weapon, equipment and projectile definition.
    flags_bc: BTreeMap<u16, u32>,
    /// The float at `+0x238` of each biped and vehicle definition.
    f238: BTreeMap<u16, f32>,
    /// The float at `+0xd0` of each biped, vehicle, weapon, equipment and projectile definition.
    f_d0: BTreeMap<u16, f32>,
    /// The words `265290` reads of each biped and vehicle definition.
    unit_words: BTreeMap<u16, UnitWords>,
    /// The first byte of the first element of the block at `+0x5c` (count) and `+0x60` of each biped and vehicle
    /// definition (`26d500` tests its bit 2); `None` when the count is not above zero.
    dynamic_flags: BTreeMap<u16, Option<u8>>,
    /// The word at `+0xe6` of each projectile definition.
    limit_e6: BTreeMap<u16, i16>,
    /// The style tags by slot (`styl`, read at `+0x24` and `+0x32` through `272a00`).
    styles: BTreeMap<u16, StyleTag>,
    /// The scenario's style palette (`scnr+0x150`, stride 8): each element's tag datum (`+4`);
    /// `None` before a scenario is loaded.
    style_palette: Option<Vec<u32>>,
    /// The word at `+0x20` of each element of the scenario's squad block (`scnr+0x240`, stride
    /// `0x7c`): an index into the style palette.
    squad_styles: Vec<i16>,
    /// The word at `+0x28` of each element of the same block: the level `2662f0` holds an actor of the squad to.
    squad_levels: Vec<i16>,
    /// The full datum (with its salt) of each tag a view came from, by slot: read from the index by
    /// [`AiTags::load`], set by a fixture's `with_*`. [`AiTags::write_guest`] puts them in the index.
    datums: BTreeMap<u16, u32>,
    /// Lane 2's raw views (`tags_l2.rs`): the characters' blocks and the first zone's areas.
    pub l2: crate::tags_l2::Lane2Tags,
}

/// A style tag as `1e4b50` reads it through `272a00`: the stance index and the fallback word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleTag {
    /// The five enable words at +0x38, covering all 131 behaviour ids.
    pub behaviours: [u32; 5],
    /// `+0x31`: a signed byte; above zero it less one is the stance index `272ad0` returns.
    pub byte_31: u8,
    /// `+0x32`: a signed byte; when set the stance index is it less one.
    pub byte_32: u8,
    /// `+0x24`: the stance index when `byte_32` is zero.
    pub word_24: u16,
    /// `+0x20`: an index (0 to 3) into the table at `0x470fe0` that `2662f0` reads (a level the style holds the actor at).
    pub word_20: i16,
    /// `+0x29` to `+0x30`: eight signed bytes, each the one-based pick (zero for none) into one of the character's
    /// blocks (`1e4c70` to `1e50c0`, in the order of the blocks at `+0x84`, `+0x8c`, `+0x9c`, `+0xa4`, `+0x94`,
    /// `+0x7c`, `+0x6c`, `+0xac`).
    pub picks: [u8; 8],
}

/// The words of a biped or vehicle definition `265290` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitWords {
    /// `+0x4`: a float the reference's `+0x28` is held against (plus 10).
    pub f4: f32,
    /// `+0x1ec`: flag bits; bit 7 lets the unit be a target kind 3.
    pub d1ec: u32,
    /// `+0x244`: a rank; a held target of a lower rank than the reference's object keeps the reference out.
    pub w244: i16,
    /// `+0xc2`: the word `25cb60` hands `263ed0` as the kind.
    pub wc2: i16,
}

/// One element of the scenario's style palette: the tag reference's datum at `+4`.
struct PaletteDatum(u32);

impl Decode for PaletteDatum {
    const SIZE: u32 = 0x8;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        Ok(Self(u32_at(&bytes(r, at + 4, 4)?, 0)))
    }
}

/// One element of the scenario's squad block: the style palette index at `+0x20` and the level at `+0x28`.
struct SquadStyle(i16, i16);

impl Decode for SquadStyle {
    const SIZE: u32 = 0x7c;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        Ok(Self(i16_at(&bytes(r, at + 0x20, 2)?, 0), i16_at(&bytes(r, at + 0x28, 2)?, 0)))
    }
}

/// A character tag as the AI reads it (`char.txt`): its parent (`+0x8` of the tag, `-1` none) and
/// the four blocks it looks up through the parent chain.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterTag {
    /// Style datum at +0x20. The dispatcher uses this character directly.
    pub style: u32,
    /// The parent character's datum, `0xffff_ffff` for none.
    pub parent: u32,
    /// The `flags` of the first element of the block at `+0x34`; `None` for an empty block.
    pub general_flags: Option<u32>,
    /// The float at `+8` of the same element (`1e4990`).
    pub general_f8: Option<f32>,
    /// The block at `+0x68` (count `+0x64`).
    pub swarm: Vec<CharBlock68>,
    /// The weapon block (count `+0xcc`), with each element's key (`+8`, a weapon definition's datum).
    pub weapons: Vec<(u32, CharWeapon)>,
    /// The block at `+0xdc` (count `+0xdc`), with each element's key (`+4`).
    pub grenades: Vec<(i16, CharBlock3c)>,
}

impl Default for CharacterTag {
    fn default() -> Self {
        Self { style: u32::MAX, parent: u32::MAX, general_flags: None, general_f8: None, swarm: Vec::new(), weapons: Vec::new(), grenades: Vec::new() }
    }
}

struct FirstFlags(u32, f32);

impl Decode for FirstFlags {
    const SIZE: u32 = 0xc;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, 0xc)?;
        Ok(Self(u32_at(&b, 0), f32_at(&b, 8)))
    }
}

impl Decode for CharBlock68 {
    const SIZE: u32 = 0x28;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            f00: f32_at(&b, 0x0),
            f04: f32_at(&b, 0x4),
            f0c: f32_at(&b, 0xc),
            f10: f32_at(&b, 0x10),
            f14: f32_at(&b, 0x14),
            f18: f32_at(&b, 0x18),
            f1c: f32_at(&b, 0x1c),
            f20: f32_at(&b, 0x20),
            f24: f32_at(&b, 0x24),
        })
    }
}

struct KeyedWeapon(u32, CharWeapon);

impl Decode for KeyedWeapon {
    const SIZE: u32 = 0xcc;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self(
            u32_at(&b, 0x8),
            CharWeapon {
                flags: u8_at(&b, 0x0),
                f0c: f32_at(&b, 0xc),
                f14: f32_at(&b, 0x14),
                f18: f32_at(&b, 0x18),
                f1c: f32_at(&b, 0x1c),
                f24: f32_at(&b, 0x24),
                f28: f32_at(&b, 0x28),
                f2c: f32_at(&b, 0x2c),
                f30: f32_at(&b, 0x30),
                f58: f32_at(&b, 0x58),
                f5c: f32_at(&b, 0x5c),
                f8c: f32_at(&b, 0x8c),
                f90: f32_at(&b, 0x90),
                s94: i16_at(&b, 0x94),
                s96: i16_at(&b, 0x96),
                v60: [f32_at(&b, 0x60), f32_at(&b, 0x64), f32_at(&b, 0x68)],
            },
        ))
    }
}

struct KeyedGrenade(i16, CharBlock3c);

impl Decode for KeyedGrenade {
    const SIZE: u32 = 0x3c;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self(i16_at(&b, 0x4), CharBlock3c { s34: i16_at(&b, 0x34), s36: i16_at(&b, 0x36), f38: f32_at(&b, 0x38) }))
    }
}

/// What `1e3b60` reads of the structure bsp: the cluster block at `+0x9c` (count) and `+0xa0`
/// (address), stride `0xb0`, byte `+0x70`; and the block at `+0x64` and `+0x68`, stride `0x18`.
#[derive(Clone, Debug, Default, PartialEq)]
struct BspTags {
    region_planes: Vec<u8>,
    planes: Vec<BspPlane>,
}

/// One element of the bsp's block at `+0x68`: the word at `+2` (-1 is none) and the plane at `+4`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BspPlane {
    word: i16,
    plane: [f32; 4],
}

/// A vehicle definition as `1e3b60` reads it.
#[derive(Clone, Debug, Default, PartialEq)]
struct VehicleTag {
    definition: VehicleDefinition,
    /// The first dword of each seat (`+0x1c8`, stride `0xb0`).
    seat_flags: Vec<u32>,
}

impl Decode for ScenarioFlock {
    const SIZE: u32 = 0x84;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self { bsp: i16_at(&b, 0x0), f1c: f32_at(&b, 0x1c), max_objects: i16_at(&b, 0x32) })
    }
}

/// A cluster of the structure bsp, as far as the AI reads it.
struct BspCluster(u8);

impl Decode for BspCluster {
    const SIZE: u32 = 0xb0;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        Ok(Self(u8_at(&bytes(r, at + 0x70, 1)?, 0)))
    }
}

impl Decode for BspPlane {
    const SIZE: u32 = 0x18;

    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {
        let b = bytes(r, at, Self::SIZE)?;
        Ok(Self {
            word: i16_at(&b, 0x2),
            plane: [f32_at(&b, 0x4), f32_at(&b, 0x8), f32_at(&b, 0xc), f32_at(&b, 0x10)],
        })
    }
}

/// One element of a character's weapon block (stride `0xcc`, key `+8`, the
/// weapon definition): the fields the actor update and targeting read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharWeapon {
    /// `+0x0`: flag bits; bit 2 widens the range `1ca2d0` sees with.
    pub flags: u8,
    /// `+0xc`: the range the weapon adds to it.
    pub f0c: f32,
    /// `+0x14` and `+0x18`: the pair `25eea0` starts from (`+0x18` is also `265d30`'s for stance 0).
    pub f14: f32,
    pub f18: f32,
    /// `+0x1c`: a positive value extends the state-3 track timer in `262ba0`.
    pub f1c: f32,
    /// `+0x24` and `+0x28`: the pair it takes for stance 1; `+0x2c` and `+0x30`: the pair for stance 2.
    pub f24: f32,
    pub f28: f32,
    pub f2c: f32,
    pub f30: f32,
    /// `+0x58`: the firing chance, clamped to `0.1..=0.6`.
    pub f58: f32,
    /// `+0x5c`: the reload speed scale, clamped to `0.8..=1.3`; zero draws one.
    pub f5c: f32,
    /// `+0x8c`: the low end of a range the weapon is told to scale by.
    pub f8c: f32,
    /// `+0x90`: its high end.
    pub f90: f32,
    /// `+0x94`: the low end of a rounds range.
    pub s94: i16,
    /// `+0x96`: its high end.
    pub s96: i16,
    /// `+0x60`: three floats `261510` reads: a vector it hands the query when its squared length is above `1e-4`.
    pub v60: [f32; 3],
}

/// One element of a character's block at tag `+0xdc` (stride `0x3c`, key `+4`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharBlock3c {
    /// `+0x34`: the low end of a count of grenades.
    pub s34: i16,
    /// `+0x36`: its high end.
    pub s36: i16,
    /// `+0x38`: a chance.
    pub f38: f32,
}

/// One element of a character's block at tag `+0x68` (stride `0x28`; the block's count is at `+0x64`):
/// the fields `28f3b0` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharBlock68 {
    /// `+0x0`: a distance `28e770` tests a swarm object's pace against.
    pub f00: f32,
    /// `+0x4`: a distance.
    pub f04: f32,
    /// `+0xc`: a distance.
    pub f0c: f32,
    /// `+0x10`: a distance.
    pub f10: f32,
    /// `+0x14`: a speed.
    pub f14: f32,
    /// `+0x18`: the low end of the wander period, seconds.
    pub f18: f32,
    /// `+0x1c`: its high end.
    pub f1c: f32,
    /// `+0x20`: a speed limit for an actor whose second level is 1 or less.
    pub f20: f32,
    /// `+0x24`: a speed limit for any other.
    pub f24: f32,
}

/// The scenario's AI block `[[0x4e034c]+0xcc]+0x124`: three durations in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenarioAi {
    /// `+0x0`: seconds.
    pub f0: f32,
    /// `+0x4`: seconds.
    pub f4: f32,
    /// `+0x8`: seconds.
    pub f8: f32,
}

/// One element of the scenario's flock block (stride `0x84`; the block's count is at `[0x4e0350] + 0x350`):
/// the fields `293b30` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenarioFlock {
    /// `+0x0`: the structure bsp the flock belongs to.
    pub bsp: i16,
    /// `+0x1c`: how many objects a second the flock spawns.
    pub f1c: f32,
    /// `+0x32`: the most objects the flock holds.
    pub max_objects: i16,
}

/// What `1e3b60` reads of a vehicle definition.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VehicleDefinition {
    /// `+0x1ec`.
    pub flags: u32,
    /// `+0x1f0`.
    pub kind: i16,
}

impl AiTags {
    /// Read the views the AI needs from the loaded tags: the scenario's data at `scenario` (the
    /// address `[0x4e0350]` holds), the structure bsp's at `bsp` (`[0x4e0348]`), the globals tag's at
    /// `globals` (`[0x4e034c]`), and every character, vehicle and projectile definition (and the
    /// words of the other unit and item definitions) in the tag index. The addresses are in `src`'s
    /// space.
    pub fn load(src: &dyn TagBytes, scenario: u32, bsp: u32, globals: u32) -> Result<AiTags, Fault> {
        let root = bytes(src, scenario, 0x358)?;
        let flocks = block::<ScenarioFlock>(src, &root, 0x350)?;
        let style_palette = block::<PaletteDatum>(src, &root, 0x150)?.into_iter().map(|d| d.0).collect();
        let squads = block::<SquadStyle>(src, &root, 0x240)?;
        let squad_styles = squads.iter().map(|d| d.0).collect();
        let squad_levels = squads.iter().map(|d| d.1).collect();

        // Character lookups can run before the first BSP is attached.
        // guest::tags includes the BSP pointer in its cache key and reads
        // these views again when the structure becomes available.
        let mut l2 = crate::tags_l2::Lane2Tags::default();
        l2.read_scenario(src, scenario)?;
        let bsp = if bsp == 0 {
            None
        } else {
            let head = bytes(src, bsp, 0xa4)?;
            let region_planes = block::<BspCluster>(src, &head, 0x9c)?.into_iter().map(|c| c.0).collect();
            let planes = block::<BspPlane>(src, &head, 0x64)?;
            l2.read_bsp(src, bsp)?;
            Some(BspTags { region_planes, planes })
        };

        // `2959c0`: the globals tag's block at `+0xc8` (count) and `+0xcc`, its first element's block
        // at `+0x120` and `+0x124`, whose first element is three floats.
        let g = bytes(src, globals, 0xd0)?;
        let mut hold = None;
        let mut globals_floats = None;
        let ai_block = if i32_at(&g, 0xc8) > 0 {
            let first = bytes(src, u32_at(&g, 0xcc), 0x160)?;
            hold = Some((f32_at(&first, 0x158), f32_at(&first, 0x15c)));
            globals_floats = Some(GLOBALS_FLOAT_OFFSETS.map(|at| f32_at(&first, at)));
            if i32_at(&first, 0x120) > 0 {
                let at = u32_at(&first, 0x124);
                let w = bytes(src, at, 0xc)?;
                Some(ScenarioAi { f0: f32_at(&w, 0), f4: f32_at(&w, 4), f8: f32_at(&w, 8) })
            } else {
                None
            }
        } else {
            None
        };

        let mut vehicles = BTreeMap::new();
        let mut characters = BTreeMap::new();
        let mut flags_bc = BTreeMap::new();
        let mut f238 = BTreeMap::new();
        let mut f_d0 = BTreeMap::new();
        let mut unit_words = BTreeMap::new();
        let mut dynamic_flags = BTreeMap::new();
        let mut limit_e6 = BTreeMap::new();
        let mut styles = BTreeMap::new();
        let mut datums = BTreeMap::new();
        for index in 0..src.tag_count().min(0x1_0000) {
            let index = index as u16;
            let Some(loc) = src.locate(index)? else { continue };
            datums.insert(index, loc.datum);
            match &loc.group {
                b"vehi" => {
                    let v = Vehi::decode(src, loc.address)?;
                    vehicles.insert(
                        index,
                        VehicleTag {
                            definition: VehicleDefinition { flags: v.vehicle_flags, kind: v.vehicle_type as i16 },
                            seat_flags: v.seats.iter().map(|s| s.flags).collect(),
                        },
                    );
                }
                b"char" => {
                    l2.read_char(src, index, loc.address)?;
                    let b = bytes(src, loc.address, 0xe8)?;
                    let general = block::<FirstFlags>(src, &b, 0x34)?;
                    characters.insert(
                        index,
                        CharacterTag {
                            parent: u32_at(&b, 0x8),
                            style: u32_at(&b, 0x20),
                            general_flags: general.first().map(|f| f.0),
                            general_f8: general.first().map(|f| f.1),
                            swarm: block::<CharBlock68>(src, &b, 0x64)?,
                            weapons: block::<KeyedWeapon>(src, &b, 0xcc)?.into_iter().map(|w| (w.0, w.1)).collect(),
                            grenades: block::<KeyedGrenade>(src, &b, 0xdc)?.into_iter().map(|g| (g.0, g.1)).collect(),
                        },
                    );
                }
                b"styl" => {
                    let b = bytes(src, loc.address, 0x4c)?;
                    styles.insert(index, StyleTag { behaviours: std::array::from_fn(|i| u32_at(&b, 0x38 + 4 * i)), byte_31: u8_at(&b, 0x31), byte_32: u8_at(&b, 0x32), word_24: i16_at(&b, 0x24) as u16, word_20: i16_at(&b, 0x20), picks: std::array::from_fn(|i| u8_at(&b, 0x29 + i)) });
                }
                _ => {}
            }
            // The word `1ca2d0` and `1e2570` read at `+0xbc` of an object definition, and the one
            // `1e2570` reads at `+0xe6` of a projectile's.
            if matches!(&loc.group, b"bipd" | b"vehi" | b"weap" | b"eqip" | b"proj") {
                let b = bytes(src, loc.address + 0xbc, 4)?;
                flags_bc.insert(index, u32_at(&b, 0));
                let d = bytes(src, loc.address + 0xd0, 4)?;
                f_d0.insert(index, f32_at(&d, 0));
            }
            // `1e18f0` ranks any two objects an actor weighs (a weapon on the
            // ground against the one it holds) by the float at `+0x238`.
            if matches!(&loc.group, b"bipd" | b"vehi" | b"weap") {
                let b = bytes(src, loc.address + 0x238, 4)?;
                f238.insert(index, f32_at(&b, 0));
            }
            if matches!(&loc.group, b"bipd" | b"vehi") {
                let w = bytes(src, loc.address, 0x248)?;
                unit_words.insert(index, UnitWords { f4: f32_at(&w, 0x4), d1ec: u32_at(&w, 0x1ec), w244: i16_at(&w, 0x244), wc2: i16_at(&w, 0xc2) });
                let first = if (u32_at(&w, 0x5c) as i32) > 0 { Some(u8_at(&bytes(src, u32_at(&w, 0x60), 1)?, 0)) } else { None };
                dynamic_flags.insert(index, first);
            }
            if &loc.group == b"proj" {
                let b = bytes(src, loc.address + 0xe6, 2)?;
                limit_e6.insert(index, i16_at(&b, 0));
            }
        }
        Ok(AiTags {
            flocks: Some(flocks),
            bsp,
            vehicles,
            characters,
            ai_block: Some(ai_block),
            hold: Some(hold),
            globals_floats: Some(globals_floats),
            flags_bc,
            f238,
            f_d0,
            unit_words,
            dynamic_flags,
            limit_e6,
            styles,
            style_palette: Some(style_palette),
            squad_styles,
            squad_levels,
            datums,
            l2,
        })
    }

    /// [`AiTags::load`] over the guest's loaded tags: the scenario at `[0x4e0350]`, the structure bsp
    /// at `[0x4e0348]`, the globals tag at `[0x4e034c]` and the tag index at `[0x4e3b44]`. Run at
    /// map load, before the first AI tick.
    pub fn load_guest<M: guest_layout::Mem + ?Sized>(m: &M) -> Result<AiTags, Fault> {
        let word = |at: u32| {
            guest_layout::Off::<u32>::new(0)
                .read(m, at)
                .map_err(|f| Fault::Read { at: f.addr, len: f.len })
        };
        let tags = sim_objects::defs::GuestTags(m);
        AiTags::load(&tags, word(0x004e_0350)?, word(0x004e_0348)?, word(0x004e_034c)?)
    }

    /// A character tag, for a fixture: the tag in slot `character & 0xffff`.
    pub fn with_character(mut self, character: u32, tag: CharacterTag) -> Self {
        self.characters.insert(character as u16, tag);
        self.datums.insert(character as u16, character);
        self
    }

    /// The globals tag's two floats (`None`: its block is empty), for a fixture.
    pub fn with_hold(mut self, hold: Option<(f32, f32)>) -> Self {
        self.hold = Some(hold);
        self
    }

    /// The globals tag's eight floats of `1c9e50` (`None`: its block is empty), for a fixture.
    pub fn with_globals_floats(mut self, floats: Option<[f32; 8]>) -> Self {
        self.globals_floats = Some(floats);
        self
    }

    /// Whether `[0x4e034c]` is loaded and its block at `+0xc8` has an element: `267c50` reads the floats of
    /// [`AiTags::globals_float`] (and the character's thresholds that choose among them) only then.
    pub fn has_globals_floats(&self) -> bool {
        matches!(self.globals_floats, Some(Some(_)))
    }

    /// `1c9e50`: the float `index` (1 to 8) names in `[0x4e034c]`'s first block element (at
    /// [`GLOBALS_FLOAT_OFFSETS`]); 0.0 for any other index, for an empty block and, as retail does, when no
    /// globals tag is loaded (`[0x4e034c]` is null).
    pub fn globals_float(&self, index: i16) -> f32 {
        let Some(Some(floats)) = self.globals_floats else { return 0.0 };
        match u32::try_from(index) {
            Ok(i @ 1..=8) => floats[i as usize - 1],
            _ => 0.0,
        }
    }

    /// `[0x4e034c]`'s first block element's floats at `+0x158` and `+0x15c` (`267550`, `2675f0`); `None` when
    /// the block is empty.
    pub fn hold(&self) -> Option<(f32, f32)> {
        match self.hold {
            Some(h) => h,
            // No globals tag in the views (an entry that reads no tag): retail reads `[0x4e034c]` as it is.
            None => {
                logging::gap!((), "sim-ai: AiTags::hold (0x267550): the views hold no globals tag; read as retail reads [0x4e034c]");
                let g = retail::u32(retail::GLOBALS);
                if retail::i32(g.wrapping_add(0xc8)) <= 0 {
                    return None;
                }
                let first = retail::u32(g.wrapping_add(0xcc));
                Some((retail::f32(first.wrapping_add(0x158)), retail::f32(first.wrapping_add(0x15c))))
            }
        }
    }

    /// The float at `+8` of the first element of `character`'s block at tag `+0x38`, from the nearest tag in the
    /// parent chain with one (`1e4990`).
    pub fn character_block_34_f8(&self, character: u32) -> Option<f32> {
        self.character_chain(character, "character_block_34_f8", 0x1e4990).into_iter().find_map(|c| c.general_f8)
    }

    /// The scenario's AI block (`None`: the globals tag has none), for a fixture.
    pub fn with_scenario_ai(mut self, block: Option<ScenarioAi>) -> Self {
        self.ai_block = Some(block);
        self
    }

    /// The words `1ca2d0` and `1e2570` read of an object definition, for a fixture: the dword at
    /// `+0xbc` and, for a projectile, the word at `+0xe6`.
    pub fn with_definition_words(mut self, definition: u32, flags_bc: u32, limit_e6: Option<i16>) -> Self {
        self.flags_bc.insert(definition as u16, flags_bc);
        self.datums.insert(definition as u16, definition);
        if let Some(l) = limit_e6 {
            self.limit_e6.insert(definition as u16, l);
        }
        self
    }

    /// The character tags `character` names and its parents, nearest first: retail's walk of
    /// `[tag + 8]` until a `-1`.
    fn character_chain(&self, character: u32, what: &str, addr: u32) -> Vec<&CharacterTag> {
        let mut out = Vec::new();
        let mut at = character;
        while at != u32::MAX {
            let Some(tag) = self.characters.get(&(at as u16)) else {
                // The chain stops here: the walk answers what it found (none: the defaults).
                logging::gap!((), "sim-ai: AiTags::{what} ({addr:#x}): tag {at:#010x} is not a loaded character");
                break;
            };
            out.push(tag);
            if out.len() > 0x1_0000 {
                // Retail walks a looping chain for ever; the walk ends here with what it found.
                logging::gap!((), "sim-ai: AiTags::character_chain: a character's parent chain loops; the walk ends");
                break;
            }
            at = tag.parent;
        }
        out
    }

    /// The scenario's flock block, for a fixture.
    pub fn with_flocks(mut self, flocks: Vec<ScenarioFlock>) -> Self {
        self.flocks = Some(flocks);
        self
    }

    /// The structure bsp's views, for a fixture: byte `+0x70` of each cluster, and the plane block
    /// as `(word at +2, plane)`.
    pub fn with_bsp(mut self, region_planes: Vec<u8>, planes: Vec<(i16, [f32; 4])>) -> Self {
        let planes = planes.into_iter().map(|(word, plane)| BspPlane { word, plane }).collect();
        self.bsp = Some(BspTags { region_planes, planes });
        self
    }

    /// A vehicle definition, for a fixture: the tag in slot `definition & 0xffff`.
    pub fn with_vehicle(mut self, definition: u32, flags: u32, kind: i16, seat_flags: Vec<u32>) -> Self {
        self.datums.insert(definition as u16, definition);
        self.vehicles.insert(definition as u16, VehicleTag { definition: VehicleDefinition { flags, kind }, seat_flags });
        self
    }

    /// The structure bsp's views; `None` when the views were read with none, where retail reads
    /// `[0x4e0348]` as it is ([`retail`]).
    fn bsp(&self) -> Option<&BspTags> {
        if self.bsp.is_none() {
            logging::gap!((), "sim-ai: AiTags (0x1e3b60): the views hold no structure bsp; read as retail reads [0x4e0348]");
        }
        self.bsp.as_ref()
    }

    /// The vehicle view of `definition`; `None` for a tag that is no vehicle, whose words retail reads
    /// at the same offsets from whatever tag it is handed (a biped holding a unit reads its own,
    /// unrelated fields; tag-store.md, "Not verified").
    fn vehicle(&self, definition: u32) -> Option<&VehicleTag> {
        let v = self.vehicles.get(&(definition as u16));
        if v.is_none() {
            logging::gap!((), "sim-ai: AiTags (0x1e3b60): a tag that is no vehicle definition; its words read as retail reads them");
        }
        v
    }

    /// The first dword of the first element of `character`'s block at tag `+0x38` (count `+0x34`),
    /// taken from the nearest tag in its parent chain whose count is above zero. `None` when
    /// no tag has one, or the block is empty (`295bd0`).
    pub fn character_block_34_flags(&self, character: u32) -> Option<u32> {
        self.character_chain(character, "character_block_34_flags", 0x295bd0)
            .into_iter()
            .find_map(|c| c.general_flags)
    }

    /// `1e4b50`: the element of the block at tag `+0x68` that `index` names, the first element for
    /// an index past the end, from the nearest tag in the parent chain whose count (`+0x64`) is
    /// above zero. `None` when no tag has one.
    pub fn character_block_68(&self, character: u32, index: i16) -> Option<CharBlock68> {
        let chain = self.character_chain(character, "character_block_68", 0x1e4b50);
        let (depth, tag) = chain.into_iter().enumerate().find(|(_, c)| !c.swarm.is_empty())?;
        // Retail takes the first element for an index at or past the count, and reads before the
        // block for a negative one.
        match usize::try_from(index) {
            Ok(i) => Some(*tag.swarm.get(i).unwrap_or(&tag.swarm[0])),
            Err(_) => {
                logging::gap!((), "sim-ai: AiTags::character_block_68 (0x1e4b50): an index before the block; read as retail reads it");
                let mut at = character;
                for _ in 0..depth {
                    at = self.characters.get(&(at as u16)).map_or(u32::MAX, |c| c.parent);
                }
                Some(retail::element::<CharBlock68>(retail::definition(at).wrapping_add(0x68), i32::from(index)))
            }
        }
    }

    /// The style datum at `+0x20` of the character tag `character`; a tag that is no loaded
    /// character reads `[tag + 0x20]` as retail does.
    pub(crate) fn character_style(&self, character: u32) -> u32 {
        match self.characters.get(&(character as u16)) {
            Some(c) => c.style,
            None => {
                logging::gap!((), "sim-ai: AiTags::character_style: a tag that is no character; read as retail reads it");
                retail::u32(retail::definition(character).wrapping_add(0x20))
            }
        }
    }

    /// The style tag in slot `tag & 0xffff` (`272a00`'s first path reads whatever tag a command
    /// script names; a tag that is not a loaded style reads that tag's words as retail does).
    pub fn style(&self, tag: u32) -> StyleTag {
        match self.styles.get(&(tag as u16)) {
            Some(s) => *s,
            None => {
                logging::gap!((), "sim-ai: AiTags::style (0x272a00): a tag that is no style; read as retail reads it");
                Self::retail_style(tag)
            }
        }
    }

    /// The words `272a00` reads of the tag in slot `tag & 0xffff`, from guest memory ([`retail`]).
    fn retail_style(tag: u32) -> StyleTag {
        let d = retail::definition(tag);
        StyleTag {
            behaviours: std::array::from_fn(|i| retail::u32(d.wrapping_add(0x38 + 4 * i as u32))),
            byte_31: retail::u8(d.wrapping_add(0x31)),
            byte_32: retail::u8(d.wrapping_add(0x32)),
            word_24: retail::i16(d.wrapping_add(0x24)) as u16,
            word_20: retail::i16(d.wrapping_add(0x20)),
            picks: std::array::from_fn(|i| retail::u8(d.wrapping_add(0x29 + i as u32))),
        }
    }

    /// The guest address of the scenario's squad `squad`: `[[0x4e0350] + 0x244] + squad * 0x7c`,
    /// unbounded as retail's.
    fn retail_squad(squad: i16) -> u32 {
        let s = retail::u32(retail::SCENARIO);
        retail::u32(s.wrapping_add(0x244)).wrapping_add((i32::from(squad) as u32).wrapping_mul(0x7c))
    }

    /// `2729b0` (`cx` the scenario squad's index): the style the squad's palette index (`+0x20`)
    /// names, `None` when that is negative, past the palette, or a none reference. A squad outside
    /// the views' squad block, or views with no scenario, read the squad and palette as retail does.
    pub fn squad_style(&self, squad: i16) -> Option<StyleTag> {
        let view = self.style_palette.as_ref().zip(usize::try_from(squad).ok().and_then(|i| self.squad_styles.get(i)));
        let datum = match view {
            Some((palette, def)) => *palette.get(usize::try_from(*def).ok()?)?,
            None => {
                logging::gap!((), "sim-ai: AiTags::squad_style (0x2729b0): a squad outside the views' squad block; read as retail reads it");
                let def = i32::from(retail::i16(Self::retail_squad(squad).wrapping_add(0x20)));
                let s = retail::u32(retail::SCENARIO);
                if def < 0 || def >= retail::i32(s.wrapping_add(0x150)) {
                    return None;
                }
                retail::u32(retail::u32(s.wrapping_add(0x154)).wrapping_add(def as u32 * 8 + 4))
            }
        };
        if datum == u32::MAX {
            return None;
        }
        Some(self.style(datum))
    }

    /// `2662f0`: the word at `+0x28` of the scenario's squad `squad` (its level). A squad outside the
    /// views' block reads what retail reads past it.
    pub fn squad_level(&self, squad: i16) -> i16 {
        match usize::try_from(squad).ok().and_then(|i| self.squad_levels.get(i)) {
            Some(&l) => l,
            None => {
                logging::gap!((), "sim-ai: AiTags::squad_level (0x2662f0): a squad outside the views' squad block; read as retail reads it");
                retail::i16(Self::retail_squad(squad).wrapping_add(0x28))
            }
        }
    }

    /// The levels of the scenario's squads, for a fixture.
    pub fn with_squad_levels(mut self, levels: Vec<i16>) -> Self {
        self.squad_levels = levels;
        self
    }

    /// The scenario's style views, for a fixture: the palette's tag datums, each squad's palette
    /// index, and the style tags by datum.
    pub fn with_styles(mut self, palette: Vec<u32>, squad_styles: Vec<i16>, styles: Vec<(u32, StyleTag)>) -> Self {
        self.style_palette = Some(palette);
        self.squad_styles = squad_styles;
        for (tag, s) in styles {
            self.datums.insert(tag as u16, tag);
            self.styles.insert(tag as u16, s);
        }
        self
    }

    /// The scenario's AI block, `None` when the scenario has none (`2959c0`: the counts at
    /// `+0xc8` and `+0x120` are not above zero).
    pub fn scenario_ai(&self) -> Option<ScenarioAi> {
        match self.ai_block {
            Some(b) => b,
            None => {
                logging::gap!((), "sim-ai: AiTags::scenario_ai (0x2959c0): the views hold no globals tag; read as retail reads it");
                let g = retail::u32(retail::GLOBALS);
                if retail::i32(g.wrapping_add(0xc8)) <= 0 {
                    return None;
                }
                let first = retail::u32(g.wrapping_add(0xcc));
                if retail::i32(first.wrapping_add(0x120)) <= 0 {
                    return None;
                }
                let w = retail::u32(first.wrapping_add(0x124));
                Some(ScenarioAi { f0: retail::f32(w), f4: retail::f32(w.wrapping_add(4)), f8: retail::f32(w.wrapping_add(8)) })
            }
        }
    }

    /// The element of `character`'s weapon block whose `+8` is `weapon_definition`,
    /// walking `character`'s parents (`+8` of the tag) as `1e5280` does. `None`
    /// when no tag in the chain has it.
    pub fn character_weapon(&self, character: u32, weapon_definition: u32) -> Option<CharWeapon> {
        self.character_chain(character, "character_weapon", 0x1e5280)
            .into_iter()
            .find_map(|c| c.weapons.iter().find(|(key, _)| *key == weapon_definition).map(|(_, w)| *w))
    }

    /// `[definition tag + 0xbc]`: the unit definition's flags word, which `1ca2d0` tests bit 19 of
    /// for the unit an actor drives.
    pub fn unit_definition_flags(&self, definition: u32) -> u32 {
        match self.flags_bc.get(&(definition as u16)) {
            Some(f) => *f,
            None => {
                logging::gap!((), "sim-ai: AiTags::unit_definition_flags (0x1ca2d0): a tag that is no unit, item or projectile definition; read as retail reads it");
                retail::u32(retail::definition(definition).wrapping_add(0xbc))
            }
        }
    }

    /// `[definition tag + 0x238]`: the float `2675f0` compares a seated unit with and
    /// `1e18f0` ranks two objects by (a biped, vehicle or weapon definition).
    pub fn unit_definition_f238(&self, definition: u32) -> f32 {
        match self.f238.get(&(definition as u16)) {
            Some(f) => *f,
            None => {
                logging::gap!((), "sim-ai: AiTags::unit_definition_f238 (0x2675f0): a tag that is no biped, vehicle or weapon definition; read as retail reads it");
                retail::f32(retail::definition(definition).wrapping_add(0x238))
            }
        }
    }

    /// `[definition tag + 0xd0]`: the float `265050` adds the margin to before it compares a reference's
    /// `+0x28` with it.
    pub fn object_definition_fd0(&self, definition: u32) -> f32 {
        match self.f_d0.get(&(definition as u16)) {
            Some(f) => *f,
            None => {
                logging::gap!((), "sim-ai: AiTags::object_definition_fd0 (0x265050): a tag that is no unit, item or projectile definition; read as retail reads it");
                retail::f32(retail::definition(definition).wrapping_add(0xd0))
            }
        }
    }

    /// A biped or vehicle definition's words `265290` reads (`+4`, `+0x1ec`, `+0x244`).
    pub fn unit_definition_words(&self, definition: u32) -> UnitWords {
        match self.unit_words.get(&(definition as u16)) {
            Some(w) => *w,
            None => {
                logging::gap!((), "sim-ai: AiTags::unit_definition_words (0x265290): a tag that is no biped or vehicle definition; read as retail reads it");
                let d = retail::definition(definition);
                UnitWords { f4: retail::f32(d.wrapping_add(0x4)), d1ec: retail::u32(d.wrapping_add(0x1ec)), w244: retail::i16(d.wrapping_add(0x244)), wc2: retail::i16(d.wrapping_add(0xc2)) }
            }
        }
    }

    /// The first byte of the first element of a biped or vehicle definition's block at `+0x5c`/`+0x60` (`26d500`):
    /// `None` when the block is empty.
    pub fn unit_definition_dynamic(&self, definition: u32) -> Option<u8> {
        match self.dynamic_flags.get(&(definition as u16)) {
            Some(w) => *w,
            None => {
                logging::gap!((), "sim-ai: AiTags::unit_definition_dynamic (0x26d500): a tag that is no biped or vehicle definition; read as retail reads it");
                let d = retail::definition(definition);
                (retail::i32(d.wrapping_add(0x5c)) > 0).then(|| retail::u8(retail::u32(d.wrapping_add(0x60))))
            }
        }
    }

    /// A biped or vehicle definition's block at `+0x5c`, for a fixture: its first element's first byte, or none.
    pub fn with_unit_dynamic(mut self, definition: u32, first: Option<u8>) -> Self {
        self.dynamic_flags.insert(definition as u16, first);
        self.datums.insert(definition as u16, definition);
        self
    }

    /// A biped or vehicle definition's words, for a fixture.
    pub fn with_unit_words(mut self, definition: u32, words: UnitWords) -> Self {
        self.unit_words.insert(definition as u16, words);
        self.datums.insert(definition as u16, definition);
        self
    }

    /// An object definition's `+0xd0`, for a fixture.
    pub fn with_definition_fd0(mut self, definition: u32, f: f32) -> Self {
        self.f_d0.insert(definition as u16, f);
        self.datums.insert(definition as u16, definition);
        self
    }

    /// A biped or vehicle definition's `+0x238`, for a fixture.
    pub fn with_definition_f238(mut self, definition: u32, f: f32) -> Self {
        self.f238.insert(definition as u16, f);
        self.datums.insert(definition as u16, definition);
        self
    }

    /// `[definition tag + 0xe6]`: the count of an item definition `1e2570` waits for in a unit's
    /// children before it calls `1a8220`.
    pub fn item_definition_limit(&self, definition: u32) -> i16 {
        match self.limit_e6.get(&(definition as u16)) {
            Some(l) => *l,
            None => {
                logging::gap!((), "sim-ai: AiTags::item_definition_limit (0x1e2570): a tag that is no projectile definition; read as retail reads it");
                retail::i16(retail::definition(definition).wrapping_add(0xe6))
            }
        }
    }

    /// The element of `character`'s block at tag `+0xdc` whose `+4` is `key`,
    /// walking the parents as `1e53e0` does.
    pub fn character_block_3c(&self, character: u32, key: i16) -> Option<CharBlock3c> {
        self.character_chain(character, "character_block_3c", 0x1e53e0)
            .into_iter()
            .find_map(|c| c.grenades.iter().find(|(k, _)| *k == key).map(|(_, b)| *b))
    }

    /// The scenario's flock `index` names, `None` for an index outside its block (`293b30`).
    pub fn scenario_flock(&self, index: i16) -> Option<ScenarioFlock> {
        match &self.flocks {
            Some(f) => usize::try_from(index).ok().and_then(|i| f.get(i)).copied(),
            None => {
                logging::gap!((), "sim-ai: AiTags::scenario_flock (0x293b30): the views hold no scenario; read as retail reads it");
                let s = retail::u32(retail::SCENARIO);
                let i = i32::from(index);
                (i >= 0 && i < retail::i32(s.wrapping_add(0x350))).then(|| retail::element::<ScenarioFlock>(s.wrapping_add(0x354), i))
            }
        }
    }

    /// A vehicle definition's flags (`+0x1ec`) and kind (`+0x1f0`), `1e3b60`. Bit 8 "the rider aims from
    /// the vehicle", 11 "the rider drives it", 12 and 13 "how".
    pub fn vehicle_definition(&self, definition: u32) -> VehicleDefinition {
        match self.vehicle(definition) {
            Some(v) => v.definition,
            None => {
                let def = retail::definition(definition);
                VehicleDefinition { flags: retail::u32(def.wrapping_add(0x1ec)), kind: retail::i16(def.wrapping_add(0x1f0)) }
            }
        }
    }

    /// The flags dword of the seat `seat` of the vehicle definition (`+0x1cc`, stride `0xb0`), `1e3b60`.
    /// Retail does not bound the seat by the block: a seat past it, or a tag that is no vehicle, reads
    /// `[[definition + 0x1cc] + seat * 0xb0]` as it is.
    pub fn vehicle_seat_flags(&self, definition: u32, seat: i16) -> u32 {
        if let Some(f) = self.vehicle(definition).and_then(|v| usize::try_from(seat).ok().and_then(|i| v.seat_flags.get(i))) {
            return *f;
        }
        if self.vehicles.contains_key(&(definition as u16)) {
            logging::gap!((), "sim-ai: AiTags::vehicle_seat_flags (0x1e3b60): a seat past the vehicle's seat block; read as retail reads it");
        }
        let seats = retail::definition(definition).wrapping_add(0x1cc);
        retail::u32(retail::u32(seats).wrapping_add((i32::from(seat) as u32).wrapping_mul(0xb0)))
    }

    /// The byte at `+0x70` of element `index` of the scenario's block at `[0x4e0348] + 0xa0` (stride
    /// `0xb0`), `1e3b60`; `0xff` for none. An index past the block, or no bsp in the views, reads
    /// what retail reads there.
    pub fn scenario_region_plane(&self, index: i16) -> u8 {
        if let Some(b) = self.bsp() {
            if let Some(byte) = usize::try_from(index).ok().and_then(|i| b.region_planes.get(i)) {
                return *byte;
            }
            logging::gap!((), "sim-ai: AiTags::scenario_region_plane (0x1e3b60): a region past the bsp's clusters; read as retail reads it");
        }
        let at = retail::u32(retail::BSP).wrapping_add(0xa0);
        retail::element::<BspCluster>(at, i32::from(index)).0
    }

    /// The plane `(nx, ny, nz, d)` of element `index & 0x7f` of the scenario's block at `[0x4e0348] + 0x68`
    /// (stride 24: a word at `+2`, the plane at `+4`), `None` when its word at `+2` is -1 (`1e3b60`). A
    /// plane past the block, or no bsp in the views, reads what retail reads there.
    pub fn scenario_plane(&self, index: u8) -> Option<[f32; 4]> {
        let p = match self.bsp() {
            Some(b) => match b.planes.get(usize::from(index & 0x7f)) {
                Some(p) => *p,
                None => {
                    logging::gap!((), "sim-ai: AiTags::scenario_plane (0x1e3b60): a plane past the bsp's plane block; read as retail reads it");
                    retail::element::<BspPlane>(retail::u32(retail::BSP).wrapping_add(0x68), i32::from(index & 0x7f))
                }
            },
            None => retail::element::<BspPlane>(retail::u32(retail::BSP).wrapping_add(0x68), i32::from(index & 0x7f)),
        };
        if p.word == -1 { None } else { Some(p.plane) }
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;

    struct EmptyBlocks;

    impl TagBytes for EmptyBlocks {
        fn tag_count(&self) -> u32 {
            0
        }

        fn locate(&self, _: u16) -> Result<Option<sim_tags::TagLoc>, Fault> {
            Ok(None)
        }

        fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
            assert!(at >= 0x1000, "a read through a null tag pointer at {at:#x}");
            buf.fill(0);
            Ok(())
        }
    }

    #[test]
    fn ai_load_before_structure_activation_preserves_scenario_without_reading_a_null_bsp() {
        let before = AiTags::load(&EmptyBlocks, 0x1000, 0, 0x2000).unwrap();
        assert!(before.flocks.is_some());
        assert!(before.bsp.is_none());
        assert!(before.l2.bsp_sound.is_none());
        let after = AiTags::load(&EmptyBlocks, 0x1000, 0x3000, 0x2000).unwrap();
        assert!(after.bsp.is_some());
        assert!(after.l2.bsp_sound.is_some());
    }
}
