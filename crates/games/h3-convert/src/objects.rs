//! Halo 3 scenery, devices and the sky as Halo 2 objects for the store
//! (docs/games/h3/objects.md).
//!
//! An object placed by the scenario (`scen`, `mach`, `ctrl`) becomes a chain
//! of Halo 2 tags, each under `<prefix><Halo 3 path>`:
//!
//! | Halo 3 | Halo 2 | Written |
//! |---|---|---|
//! | `scen` | `scen` | object type 6, bounding sphere, `hlmt`, the render model as its one predicted resource |
//! | `mach`, `ctrl` | `mach`, `ctrl` | object type 7 or 8, device fields, machine or control fields and the Halo 3 extension |
//! | `bloc` | `bloc` | object type 11, the same header; the `hlmt` names a `phmo` built from the collision ([`crate_physics`]) |
//! | `hlmt` (`+0x00` render model, `+0x10` collision model, `+0x20` animation, `+0x30` physics model) | `hlmt` | render and collision model, nodes from the render model, regions mapped to the collision regions by name, one material per collision material |
//! | `mode` | `mode` | [`crate::model`] |
//! | `coll` | `coll` | regions, permutations, BSPs ([`crate::collision::decode`]), nodes, pathfinding spheres; a scenery's BSPs get BSP physics slots, as retail Halo 2 scenery with no `phmo` |
//! | `phmo`, when the `hlmt` names no `coll` | `coll` at the `phmo`'s path | the physics model's solid shapes, one convex BSP each ([`crate::physics_shapes`]) |
//! | `jmad` | `jmad` | [`crate::animation`], as a vehicle's graph |
//! | a crate's `coll` | `phmo` at the `coll`'s path | each region's first permutation's BSPs cut into solid convex cells (`h1_objects::physics::solid_cells`), one fixed rigid body on the object (`h1_objects::rebuild::physics_model`) |
//!
//! The level's sky (the scenario's `skies` block names a `scen`) becomes a
//! Halo 2 `sky ` at `<prefix><scen path>` whose model is the sky object's
//! render model laid out as strips for the sky draw, under
//! `<prefix><mode path>_strips` ([`convert_sky`]).
//!
//! The object header is read from the tag's bytes (big-endian): `+0x00`
//! object type, `+0x04` bounding radius, `+0x08` bounding offset, `+0x34`
//! the `hlmt` reference, the layout `scen` and every object group share
//! (`h3_map` `defs/scen.txt`). Each reference read is checked to name its
//! group, so a layout that is wrong on retail data is an error, never a
//! misread.
//!
//! Nothing is dropped quietly: a graph that does not convert, a physics
//! model's motors and, for a machine, its dynamic rigid bodies (a crate carries its bodies' motion and mass, [`crate_physics_moving`], and a scenery stands whatever its bodies say; phantoms, a lift's or man cannon's push, convert, [`crate::phantoms`]), a collision model whose
//! materials have no Halo 2 global material, and the render model's losses
//! are each in [`Object::losses`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_store::key::Game;
use h1_objects::rebuild::Phantoms;
use h1_store::{Built, Refs};
use h3_map::resource::MapSet;
use h3_map::tag::{Struct, Value};
use h3_map::{H3Map, TagId as H3Id};
use map::build::{Block, FixupKind};
use map::{FourCC, TagId};
use tags::collision::{BSP_BLOCKS_SIZE, BSP_PHYSICS_SIZE, BSP_SIZE, BSP_STRIDES, Bsp, COLL_ROOT_SIZE};
use tags::defs::{self, Defs, Record, Target, Val};
use tags::repo::TagKey;

use crate::devices;
pub(crate) mod pylons;
use crate::model::{self, RenderModel};
use crate::structure::{block, int, key};
use crate::{Error, Result, collision, invalid};

/// The own-datum stand-in of a converted tree (`h1_assets::models::SELF_ID`).
pub const SELF_ID: TagId = h1_assets::models::SELF_ID;

/// Object header offsets every Halo 3 object group shares (`defs/scen.txt`).
pub mod header {
    pub const OBJECT_TYPE: usize = 0x00;
    pub const FLAGS: usize = 0x02;
    pub const LIGHTMAP_SHADOW_MODE: usize = 0x18;
    pub const BOUNDING_RADIUS: usize = 0x04;
    pub const BOUNDING_OFFSET: usize = 0x08;
    /// The `hlmt` reference: group at `+0x34`, datum at `+0x40`.
    pub const MODEL: usize = 0x34;
    /// Bytes the header needs.
    pub const LEN: usize = 0x44;
}

/// Halo 3 `hlmt` references (group at the offset, datum 12 bytes on).
pub mod hlmt {
    pub const RENDER: usize = 0x00;
    pub const COLLISION: usize = 0x10;
    pub const ANIMATION: usize = 0x20;
    pub const PHYSICS: usize = 0x30;
    pub const LEN: usize = 0x40;
    pub const REDUCE_TO_L1: usize = 0x4c;
    pub const NEW_DAMAGE_INFO: usize = 0x88;
}

/// Halo 2 object types (`obje +0`; docs/formats/tags/objects.md).
pub const SCENERY_TYPE: u32 = 6;
pub const MACHINE_TYPE: u32 = 7;
pub const CONTROL_TYPE: u32 = 8;
pub const CRATE_TYPE: u32 = 11;
pub const CREATURE_TYPE: u32 = 12;
/// The native terminal, Halo 2's list having none: the number after its
/// last type (`crea`, 12), written by the terminal slice
/// (docs/engine/sim-objects/devices.md); nothing writes it yet.
pub const TERMINAL_TYPE: u32 = 13;

/// The Halo 2 object type of Halo 3's object type `h3`
/// (`h3_map` `defs/scen.txt`): Halo 3's list has a terminal at 4 where
/// Halo 2's has a garbage object, and its sound scenery, crate and
/// creature sit one lower. `None` for a type Halo 2 has no place for
/// (giant, effect scenery).
pub fn halo2_object_type(h3: u16) -> Option<u32> {
    Some(match h3 {
        0..=3 | 5..=8 => u32::from(h3),
        4 => TERMINAL_TYPE,
        9 => crate::sound_scenery::SOUND_SCENERY_TYPE,
        10 => CRATE_TYPE,
        11 => CREATURE_TYPE,
        _ => return None,
    })
}
/// `mach +0x11c`: platform, the machine type with no behaviour of its own
/// (a door runs its open timer, a gear loops its position;
/// `h1_objects::rebuild::FIXTURE_MACHINE_TYPE`).
pub const PLATFORM: u32 = 1;

/// The loss of a crate whose collision model did not convert, placed as
/// scenery that is seen but not touched. (A crate whose physics model holds
/// only phantoms, a man cannon or a lift, has no solid shape to convert and
/// is not this loss.)
pub const CRATE_COLLISION_LEFT_OUT: &str =
    "no collision: its collision model did not convert (named on the collision model), so it is placed as scenery";

/// The loss of a crate whose model names neither a collision model nor a
/// physics model, placed as scenery that is seen and not touched
/// ([`halo2_group`]).
pub const CRATE_NO_COLLISION: &str = "no collision: its model names neither a collision model nor a physics model";

/// The Halo 2 group a Halo 3 object of group `source` becomes: `scen` as
/// itself, `mach` and `ctrl` as themselves, `bloc` as a crate when its
/// model has a shape to collide with (`collision`: a collision model, or a
/// physics model whose solid shapes become one,
/// [`crate::physics_shapes`]) and as scenery when not (visible, not solid,
/// named [`CRATE_NO_COLLISION`]). `None` for any other group.
pub fn halo2_group(source: &[u8; 4], collision: bool) -> Option<&'static [u8; 4]> {
    match source {
        b"scen" => Some(b"scen"),
        b"mach" => Some(b"mach"),
        b"ctrl" => Some(b"ctrl"),
        b"bloc" if collision => Some(b"bloc"),
        b"bloc" => Some(b"scen"),
        b"crea" => Some(b"crea"),
        // The object a deployable spawns is itself an `eqip` (the bubble's dome, the mine, the
        // lift's column): Halo 2's `eqip` is a pickup, so it stands as scenery with the model
        // and collision the Halo 3 tag names. Only a deployable's spawner reaches this;
        // a level's equipment is placed through items.
        b"eqip" => Some(b"scen"),
        _ => None,
    }
}

/// Why a creature's physics model is not converted, and why that loses
/// nothing: a Halo 2 creature's body is its `crea` spheres, which the
/// conversion writes from the Halo 3 creature's own fields.
pub const CREATURE_BODY: &str = "a Halo 2 creature's body is its crea spheres (by design: the same body)";

/// Why a machine's dynamic rigid bodies are not converted, and why that
/// loses nothing: a machine's parts move by its device position and its
/// animation graph, in Halo 3 as in Halo 2, not by their bodies.
pub const MACHINE_BODY: &str = "a machine's parts move by its device and its animation, as in Halo 2 (by design: the same motion)";

/// Why a bush has no collision here, and why that loses nothing a player
/// feels: in Halo 3 it bends out of the way.
pub const BUSH_BODY: &str = "a bush gives way to whoever walks through it, as in Halo 3 (by design: Halo 2 has no body that bends)";

/// A static crate's body mass (kilograms): a fixed body does not move, so
/// the mass only has to be positive (the block-out pieces' figure,
/// `content/blockout/kit.yaml` `physics.mass`).
pub const CRATE_MASS: f32 = 1000.0;

/// One converted tag: its key, tree, raw resources and the keys its stand-in
/// datums name.
#[derive(Debug, Clone)]
pub struct Out {
    pub key: TagKey,
    pub root: Block,
    pub raw: Vec<(Vec<u8>, u32)>,
    pub refs: Refs,
}

impl Out {
    /// The tag laid out for the store ([`SELF_ID`] its own datum).
    pub fn to_store(&self) -> Result<Built> {
        Ok(Built::new_in(Game::Halo3, self.key.clone(), &self.root, &self.raw, Some(SELF_ID), &self.refs, None)?)
    }
}

/// A converted object (or sky) and the tags under it.
#[derive(Debug, Clone)]
pub struct Object {
    /// The key a scenario palette (or skies block) names.
    pub key: TagKey,
    /// Every tag of the chain, the object first.
    pub tags: Vec<Out>,
    /// The placeholder shader keys the render model names.
    pub materials: BTreeSet<TagKey>,
    /// What the chain does not carry, each named, by the Halo 3 tag's key.
    pub losses: Vec<(TagKey, String)>,
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}
fn bef32(b: &[u8], o: usize) -> f32 {
    f32::from_bits(be32(b, o))
}

/// The key of a Halo 3 tag under `prefix`, in its own group.
pub fn h3_key<R: Read + Seek>(m: &H3Map<R>, id: H3Id, prefix: &str) -> Result<TagKey> {
    let g = m.tag_group(id)?.to_string();
    let mut code = [b' '; 4];
    for (d, s) in code.iter_mut().zip(g.bytes()) {
        *d = s;
    }
    let path = m.tag_name(id).ok_or_else(|| invalid(format!("tag {id:?} has no name")))?;
    Ok(key(prefix, FourCC(code), path))
}

/// The datum of the tag reference at `at` of `bytes` when it names `group`;
/// `None` when it is null; an error naming `what` when it names another group.
pub fn reference(bytes: &[u8], at: usize, group: &str, what: &str) -> Result<Option<H3Id>> {
    if bytes.len() < at + 16 {
        return Err(invalid(format!("{what}: the tag ends before its reference at {at:#x}")));
    }
    let g = be32(bytes, at);
    let datum = H3Id(be32(bytes, at + 12));
    if datum.is_none() {
        return Ok(None);
    }
    let want = u32::from_be_bytes(group.as_bytes().try_into().map_err(|_| invalid("a group is four characters"))?);
    if g != want {
        return Err(invalid(format!(
            "{what}: the reference at {at:#x} names group {:?}, not {group}",
            String::from_utf8_lossy(&g.to_be_bytes())
        )));
    }
    Ok(Some(datum))
}

/// The object header of a Halo 3 object tag's bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Header {
    pub object_type: u16,
    /// Explicit shadow caster with the source's does_not_cast_shadow flag clear.
    pub always_cast_shadow: bool,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    pub model: Option<H3Id>,
}

impl Header {
    /// Reads the header out of `bytes`.
    pub fn read(bytes: &[u8], what: &str) -> Result<Self> {
        if bytes.len() < header::LEN {
            return Err(invalid(format!("{what}: {} bytes, short of the object header", bytes.len())));
        }
        Ok(Self {
            object_type: be16(bytes, header::OBJECT_TYPE),
            always_cast_shadow: be16(bytes, header::LIGHTMAP_SHADOW_MODE) == 2
                && be16(bytes, header::FLAGS) & 1 == 0,
            bounding_radius: bef32(bytes, header::BOUNDING_RADIUS),
            bounding_offset: [0, 4, 8].map(|k| bef32(bytes, header::BOUNDING_OFFSET + k)),
            model: reference(bytes, header::MODEL, "hlmt", what)?,
        })
    }
}

/// The four references of a Halo 3 `hlmt`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelRefs {
    pub render: Option<H3Id>,
    pub collision: Option<H3Id>,
    pub animation: Option<H3Id>,
    pub physics: Option<H3Id>,
}

impl ModelRefs {
    /// Reads them out of an `hlmt`'s bytes.
    pub fn read(bytes: &[u8], what: &str) -> Result<Self> {
        Ok(Self {
            render: reference(bytes, hlmt::RENDER, "mode", what)?,
            collision: reference(bytes, hlmt::COLLISION, "coll", what)?,
            animation: reference(bytes, hlmt::ANIMATION, "jmad", what)?,
            physics: reference(bytes, hlmt::PHYSICS, "phmo", what)?,
        })
    }
}

// ---- collision ------------------------------------------------------------

/// A Halo 3 collision model in Halo 2's terms.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Collision {
    /// Material names (a surface with none takes an extra
    /// [`crate::materials::DEFAULT`] at the end).
    pub materials: Vec<String>,
    pub regions: Vec<CollRegion>,
    /// Name, region, parent, next sibling, first child.
    pub nodes: Vec<(String, i16, i16, i16, i16)>,
    /// Node, centre, radius.
    pub spheres: Vec<(i16, [f32; 3], f32)>,
    /// Flag bits Halo 2's surface has no field for.
    pub dropped: collision::Dropped,
}

/// A collision region.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CollRegion {
    pub name: String,
    /// Each permutation: its name and BSPs (node, BSP).
    pub permutations: Vec<(String, Vec<(i16, Bsp)>)>,
}

fn sid<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<String> {
    let id = int(s, name)? as u32;
    if id == 0 {
        return Ok(String::new());
    }
    m.string_id(id)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("{} {name}: string id {id:#x} not in the map's table", s.def.name)))
}

/// The element bytes of the block field `name` of `s`.
fn raw_block<R: Read + Seek>(m: &mut H3Map<R>, s: &Struct, name: &str, stride: usize) -> Result<Vec<u8>> {
    match s.get(name) {
        Some(Value::Block(b)) if b.elements.is_empty() => Ok(Vec::new()),
        Some(Value::Block(b)) => Ok(m.read_tag_addr(b.addr, b.elements.len() * stride)?),
        _ => Err(invalid(format!("{} has no block {name}", s.def.name))),
    }
}

/// The eight block fields of a collision BSP, in [`collision::STRIDES`] order.
pub const BSP_BLOCKS: [&str; 8] =
    ["bsp3d_nodes", "planes", "leaves", "bsp2d_references", "bsp2d_nodes", "surfaces", "edges", "vertices"];

/// Reads the collision model `id` of `m`. A collision BSP in a `coll` is
/// the structure's own layout ([`collision::decode`]), in tag memory.
pub fn read_collision<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id) -> Result<Collision> {
    let tag = m.read_typed(id)?;
    let r = &tag.root;
    let mut out = Collision::default();
    for e in block(r, "materials")? {
        out.materials.push(sid(m, e, "name")?);
    }
    let default = out.materials.len() as u16;
    let mut any_none = false;
    for g in block(r, "regions")? {
        let mut region = CollRegion { name: sid(m, g, "name")?, permutations: Vec::new() };
        for p in block(g, "permutations")? {
            let mut bsps = Vec::new();
            for b in block(p, "bsps")? {
                let mut blocks: [Vec<u8>; 8] = Default::default();
                for (k, name) in BSP_BLOCKS.iter().enumerate() {
                    blocks[k] = raw_block(m, b, name, collision::STRIDES[k])?;
                }
                let count = out.materials.len();
                let bsp = collision::decode_counted(
                    &blocks,
                    |mat| {
                        if mat < 0 {
                            any_none = true;
                            return Ok(default);
                        }
                        if mat as usize >= count {
                            return Err(invalid(format!("a surface names collision material {mat} of {count}")));
                        }
                        Ok(mat as u16)
                    },
                    &mut out.dropped,
                )?;
                bsps.push((int(b, "node_index")? as i16, bsp));
            }
            region.permutations.push((sid(m, p, "name")?, bsps));
        }
        out.regions.push(region);
    }
    if any_none {
        out.materials.push(crate::materials::DEFAULT.to_owned());
    }
    for n in block(r, "nodes")? {
        out.nodes.push((
            sid(m, n, "name")?,
            int(n, "unknown_4")? as i16,
            int(n, "parent_node_index")? as i16,
            int(n, "next_sibling_node_index")? as i16,
            int(n, "first_child_node_index")? as i16,
        ));
    }
    for s in block(r, "pathfinding_spheres")? {
        let c = s.floats("center").ok_or_else(|| invalid("a pathfinding sphere has no center"))?;
        out.spheres.push((
            int(s, "node_index")? as i16,
            [c[0], c[1], c[2]],
            s.float("radius").ok_or_else(|| invalid("a pathfinding sphere has no radius"))?,
        ));
    }
    Ok(out)
}

fn array(elements: Vec<Block>, stride: usize) -> Block {
    let mut out = Block::zeroed(elements.len() * stride);
    for (i, e) in elements.into_iter().enumerate() {
        out.bytes[i * stride..(i + 1) * stride].copy_from_slice(&e.bytes);
        for mut f in e.fixups {
            f.offset += (i * stride) as u32;
            out.fixups.push(f);
        }
    }
    out
}

fn put_block(parent: &mut Block, at: u32, elements: Vec<Block>, stride: usize) {
    if !elements.is_empty() {
        let n = elements.len() as u32;
        parent.block(at, n, array(elements, stride));
    }
}

fn put_sid(b: &mut Block, at: usize, name: &str) {
    if !name.is_empty() {
        b.string_id(at as u32, name);
    }
}

/// One Halo 2 BSP element (`0x44`): the node word, then the eight blocks
/// (`h1_objects::coll`, the layout the Halo 1 import writes).
fn bsp_element(bsp: &Bsp, node: i16) -> Block {
    let enc = bsp.encode_blocks(0);
    let mut e = Block::zeroed(BSP_SIZE);
    e.put_u32(0, node as u16 as u32);
    let mut at = BSP_BLOCKS_SIZE;
    for (i, stride) in BSP_STRIDES.iter().enumerate() {
        let count = u32::from_le_bytes(enc[i * 8..i * 8 + 4].try_into().expect("4 bytes")) as usize;
        let len = count * stride;
        if count > 0 {
            e.block(4 + 8 * i as u32, count as u32, Block::new(enc[at..at + len].to_vec()));
        }
        at += len;
    }
    e
}

/// The Halo 2 `coll` tree (`h1_objects::coll::convert_collision`'s layout):
/// materials `+0x14`, regions `+0x1c` (permutations `+4`: BSPs `+4`, BSP
/// physics slots `+0xc`), pathfinding spheres `+0x24`, nodes `+0x2c`.
/// `bsp_physics`: write a slot per BSP (a scenery's, as retail scenery with
/// no `phmo`).
pub fn coll_root(c: &Collision, bsp_physics: bool) -> Block {
    let mut root = Block::zeroed(COLL_ROOT_SIZE);
    let materials = c
        .materials
        .iter()
        .map(|m| {
            let mut b = Block::zeroed(4);
            put_sid(&mut b, 0, m);
            b
        })
        .collect();
    put_block(&mut root, 0x14, materials, 4);
    let mut regions = Vec::new();
    for g in &c.regions {
        let mut perms = Vec::new();
        for (name, bsps) in &g.permutations {
            let mut e = Block::zeroed(0x14);
            put_sid(&mut e, 0, name);
            put_block(&mut e, 4, bsps.iter().map(|(n, b)| bsp_element(b, *n)).collect(), BSP_SIZE);
            if bsp_physics && !bsps.is_empty() {
                let slots: Vec<Block> = bsps.iter().map(|(_, b)| h1_convert::bsp_physics::slot(b, SELF_ID).0).collect();
                let n = slots.len() as u32;
                e.block(0xc, n, array(slots, BSP_PHYSICS_SIZE).aligned(16));
            }
            perms.push(e);
        }
        let mut e = Block::zeroed(12);
        put_sid(&mut e, 0, &g.name);
        put_block(&mut e, 4, perms, 0x14);
        regions.push(e);
    }
    put_block(&mut root, 0x1c, regions, 12);
    let spheres = c
        .spheres
        .iter()
        .map(|(node, centre, radius)| {
            let mut b = Block::zeroed(0x14);
            b.put_u16(0, *node as u16);
            for (k, v) in centre.iter().enumerate() {
                b.put_f32(4 + 4 * k, *v);
            }
            b.put_f32(0x10, *radius);
            b
        })
        .collect();
    put_block(&mut root, 0x24, spheres, 0x14);
    let nodes = c
        .nodes
        .iter()
        .map(|(name, region, parent, sibling, child)| {
            let mut b = Block::zeroed(12);
            put_sid(&mut b, 0, name);
            b.put_u16(4, *region as u16)
                .put_u16(6, *parent as u16)
                .put_u16(8, *sibling as u16)
                .put_u16(10, *child as u16);
            b
        })
        .collect();
    put_block(&mut root, 0x2c, nodes, 12);
    root
}

// ---- hlmt -----------------------------------------------------------------

fn def(group: &[u8; 4]) -> &'static tags::defs::StructDef {
    Defs::builtin().group(FourCC(*group)).expect("a Halo 2 definition")
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| invalid(e.to_string()))
}

/// Halo 3 gives each model one lighting detail distance. Use it
/// for Halo 2's last detail range, where the object shadow starts to
/// fade (scene_extract::layout::nearby_casters::detail_byte). The single
/// converted mesh has no lower LODs, so 4 - lod_count selects slot 4.
pub(crate) fn shadow_lod(model: &mut Record, source: &[u8], key: &TagKey) -> Result<()> {
    if source.len() < hlmt::REDUCE_TO_L1 + 4 {
        return Err(invalid(format!("{key}: truncated hlmt reduce_to_l1")));
    }
    let distance = bef32(source, hlmt::REDUCE_TO_L1);
    if !distance.is_finite() || distance < 0.0 {
        return Err(invalid(format!("{key}: invalid hlmt reduce_to_l1 {distance}")));
    }
    set(model, "lod_distances", Val::floats(&[0.0, 0.0, 0.0, 0.0, distance]))
}

/// The tag's root in Halo 3's format, the store's: a group with an engine
/// extension has its whole root, the extension at its defaults when the
/// record sets none (`defs::to_built_as`).
fn built(d: &tags::defs::StructDef, r: &Record) -> Result<Block> {
    defs::to_built_as(d, r, tags::repo::TagFormat::Halo3, &mut |_| None).map_err(|e| invalid(e.to_string()))
}

/// `hlmt +0x58`: the materials (`0x14` each; `h1_objects::rebuild::HLMT_MATERIALS`).
/// Element `k` is collision material `k`: its name, `+4` `0xffff0000`, `+8`
/// `k | 0xffff0000`, the global material's name at `+0xc` and its index at
/// `+0x10`. The engine reads element `i` for a ray's hit on material `i`
/// with no bound check (E `0x000d8ae0`).
pub const HLMT_MATERIALS: u32 = 0x58;
pub const HLMT_MATERIAL: usize = 0x14;

/// The global material of each collision material, in order: its element
/// of `globals` ([`crate::materials::index`]: Halo 3's own, ported, else
/// its Halo 2 alias) and that element's name; or the names that have none.
pub fn global_materials(names: &[String], globals: &[String]) -> std::result::Result<Vec<(String, i16)>, String> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for n in names {
        match crate::materials::index(n, globals) {
            Some(i) => out.push((globals[i as usize].clone(), i)),
            None => missing.push(format!("{n:?}")),
        }
    }
    if missing.is_empty() { Ok(out) } else { Err(missing.join(", ")) }
}

/// Each collision material's global material name: its row of the model's
/// material table (`table`: collision material, global material), else its
/// own name.
pub fn by_table(names: &[String], table: &[(String, String)]) -> Vec<String> {
    names
        .iter()
        .map(|n| table.iter().find(|(m, _)| m == n).map_or_else(|| n.clone(), |(_, g)| g.clone()))
        .collect()
}

/// For each render region, the collision region of the same name and per
/// permutation the collision permutation of the same name (-1 none).
pub fn region_map(render: &[(String, Vec<String>)], coll: &[(String, Vec<String>)]) -> Vec<(i8, Vec<i8>)> {
    render
        .iter()
        .map(|(name, perms)| {
            let Some(r) = coll.iter().position(|c| &c.0 == name) else {
                return (-1, vec![-1; perms.len()]);
            };
            let cp = &coll[r].1;
            (r as i8, perms.iter().map(|p| cp.iter().position(|q| q == p).map_or(-1, |i| i as i8)).collect())
        })
        .collect()
}

/// The Halo 2 `hlmt` tree: the render model, the collision model, the
/// physics model (a crate's), the nodes, the regions (each region and
/// permutation on the physics model's one, 0) and the materials.
pub fn hlmt_root(
    h1: &h1_assets::models::h1::Model,
    render: TagId,
    coll: Option<(TagId, &Collision, &[(String, i16)])>,
    physics: Option<TagId>,
) -> Result<Block> {
    hlmt_root_animated(h1, render, coll, physics, None)
}

/// [`hlmt_root`] naming the animation graph `animation` too (`hlmt +0x10`
/// the group word, `+0x14` the datum, as `h1_objects::rebuild` writes them).
pub fn hlmt_root_animated(
    h1: &h1_assets::models::h1::Model,
    render: TagId,
    coll: Option<(TagId, &Collision, &[(String, i16)])>,
    physics: Option<TagId>,
    animation: Option<TagId>,
) -> Result<Block> {
    hlmt_root_variants(h1, render, coll, physics, animation, &[])
}

/// A model variant of a Halo 2 `hlmt` (`hlmt +0x50`, `0x38` each;
/// docs/formats/tags/objects.md "Variant"): its name, per hlmt region
/// (index into the render model's regions) the permutations it draws
/// (render permutation index, probability), and the objects it attaches
/// (parent marker, child marker, the child object).
#[derive(Debug, Clone, PartialEq)]
pub struct HlmtVariant {
    pub name: String,
    pub regions: Vec<(usize, Vec<(usize, f32)>)>,
    pub objects: Vec<(String, String, FourCC, TagId)>,
    /// The permutation states (`variants.regions.permutations.states`,
    /// the model's damage looks), each on one of `regions`' permutations.
    pub states: Vec<HlmtState>,
}

/// A permutation state of a Halo 2 variant: the render permutation a
/// damaged permutation draws, with the looping effect that plays at a
/// marker while it does (`hlmt` variant permutation `+0xc`, `0x18` each:
/// permutation name `+0`, render permutation index `+4`, property flags
/// `+5`, state `+6`, effect `+8`, marker `+0x10`, initial probability
/// `+0x14`; Halo 3's `states` block names the same fields,
/// docs/games/h3/objects.md, "Damage states").
#[derive(Debug, Clone, PartialEq)]
pub struct HlmtState {
    /// The model region index of the variant region it is on.
    pub region: usize,
    /// Its place in that variant region's permutations.
    pub slot: usize,
    /// The render permutation it draws (index in the model region).
    pub permutation: usize,
    /// `property_flags`: bit 0 blurred, bit 1 hella blurred.
    pub flags: u8,
    /// 0 default, 1 minor damage, 2 medium, 3 major, 4 destroyed.
    pub state: u16,
    /// The looping effect and the marker it plays at.
    pub effect: Option<(FourCC, TagId)>,
    pub marker: String,
    pub probability: f32,
}

/// The most regions a variant's region map (`+4`, 16 signed bytes) sends.
pub const VARIANT_REGIONS: usize = 16;

/// The `variants` block of a Halo 2 `hlmt` from `variants`, the region
/// names of `h1`'s render model. Each variant region names its hlmt
/// region (`+0`, `+4` the index) and the region map (`+4 + region`) sends
/// that region back to it, -1 for a region the variant does not list (the
/// checks of docs/formats/tags/objects.md). A permutation's `+4` holds its
/// render permutation index (V: `0` on every `base` of the retail
/// warthog's variants; Halo 3's `runtime_model_permutation_index` at the
/// same offset). The variant region's `+6` is -1 as on every retail
/// region (Halo 3's `parent_variant_index`). An error when a variant
/// lists a region past [`VARIANT_REGIONS`].
pub fn hlmt_variants(h1: &h1_assets::models::h1::Model, variants: &[HlmtVariant]) -> Result<Vec<Record>> {
    let d = def(b"hlmt");
    let vd = d.child("variants").expect("hlmt variants");
    let rd = d.child("variants.regions").expect("hlmt variant regions");
    let pd = d.child("variants.regions.permutations").expect("hlmt variant permutations");
    let od = d.child("variants.objects").expect("hlmt variant objects");
    let sd = d.child("variants.regions.permutations.states").expect("hlmt permutation states");
    let mut out = Vec::new();
    for v in variants {
        let mut e = defs::default_record(vd);
        set(&mut e, "name", Val::text(&v.name))?;
        let mut map = [-1i64; VARIANT_REGIONS];
        let mut regions = Vec::new();
        for (k, (region, perms)) in v.regions.iter().enumerate() {
            let g = h1
                .regions
                .get(*region)
                .ok_or_else(|| invalid(format!("variant {}: region {region} is not in the model", v.name)))?;
            if *region >= VARIANT_REGIONS {
                return Err(invalid(format!(
                    "variant {}: region {region} ({}) is past the region map's {VARIANT_REGIONS}",
                    v.name, g.name
                )));
            }
            map[*region] = k as i64;
            let mut q = defs::default_record(rd);
            set(&mut q, "region", Val::text(&g.name))?;
            set(&mut q, "model_region", Val::Int(*region as i64))?;
            set(&mut q, "@0x6", Val::Bytes(vec![0xff, 0xff]))?;
            let mut ps = Vec::new();
            for (slot, (p, probability)) in perms.iter().enumerate() {
                let name = &g
                    .permutations
                    .get(*p)
                    .ok_or_else(|| invalid(format!("variant {}: region {} has no permutation {p}", v.name, g.name)))?
                    .name;
                let mut x = defs::default_record(pd);
                set(&mut x, "permutation", Val::text(name))?;
                set(&mut x, "@0x4", Val::Bytes(vec![*p as u8, 0, 0, 0]))?;
                set(&mut x, "probability", Val::Float(*probability))?;
                let mut states = Vec::new();
                for st in v.states.iter().filter(|st| st.region == *region && st.slot == slot) {
                    let drawn = g.permutations.get(st.permutation).ok_or_else(|| {
                        invalid(format!("variant {}: region {} has no permutation {} for a state", v.name, g.name, st.permutation))
                    })?;
                    let mut t = defs::default_record(sd);
                    set(&mut t, "permutation_name", Val::text(&drawn.name))?;
                    let [lo, hi] = st.state.to_le_bytes();
                    set(&mut t, "@0x4", Val::Bytes(vec![st.permutation as u8, st.flags, lo, hi]))?;
                    if let Some((group, id)) = st.effect {
                        set(&mut t, "looping_effect", Val::tag(group, id))?;
                    }
                    set(&mut t, "looping_effect_marker_name", Val::text(&st.marker))?;
                    set(&mut t, "@0x14", Val::Bytes(st.probability.to_le_bytes().to_vec()))?;
                    states.push(t);
                }
                set(&mut x, "states", Val::Block(states))?;
                ps.push(x);
            }
            set(&mut q, "permutations", Val::Block(ps))?;
            regions.push(q);
        }
        set(&mut e, "region_map", Val::List(map.iter().map(|&i| Val::Int(i)).collect()))?;
        set(&mut e, "regions", Val::Block(regions))?;
        let mut objects = Vec::new();
        for (parent, child, group, object) in &v.objects {
            let mut o = defs::default_record(od);
            set(&mut o, "parent_marker", Val::text(parent))?;
            set(&mut o, "child_marker", Val::text(child))?;
            set(&mut o, "object", Val::tag(*group, *object))?;
            objects.push(o);
        }
        set(&mut e, "objects", Val::Block(objects))?;
        out.push(e);
    }
    Ok(out)
}

/// [`hlmt_root_animated`] with the model variants `variants`
/// ([`hlmt_variants`]).
pub fn hlmt_root_variants(
    h1: &h1_assets::models::h1::Model,
    render: TagId,
    coll: Option<(TagId, &Collision, &[(String, i16)])>,
    physics: Option<TagId>,
    animation: Option<TagId>,
    variants: &[HlmtVariant],
) -> Result<Block> {
    hlmt_root_edited(h1, render, coll, physics, animation, variants, &mut |_| Ok(()))
}

/// [`hlmt_root_variants`] with `edit` applied to the `hlmt` record before
/// it is laid out: a model's damage information
/// (`characters::damage_information`) is set this way.
pub fn hlmt_root_edited(
    h1: &h1_assets::models::h1::Model,
    render: TagId,
    coll: Option<(TagId, &Collision, &[(String, i16)])>,
    physics: Option<TagId>,
    animation: Option<TagId>,
    variants: &[HlmtVariant],
    edit: &mut dyn FnMut(&mut Record) -> Result<()>,
) -> Result<Block> {
    let d = def(b"hlmt");
    let mut r = defs::default_record(d);
    set(&mut r, "render_model", Val::tag(FourCC(*b"mode"), render))?;
    set(&mut r, "collision_model", Val::tag(FourCC(*b"coll"), coll.map_or(TagId::NULL, |c| c.0)))?;
    match animation {
        Some(id) => {
            set(&mut r, "animation_group", Val::Int(i64::from(FourCC(*b"jmad").as_u32())))?;
            set(&mut r, "animation", Val::Datum(Target::Id(id)))?;
        }
        None => set(&mut r, "animation_group", Val::Int(i64::from(u32::MAX)))?,
    }
    set(&mut r, "physics_model", Val::tag(FourCC(*b"phmo"), physics.unwrap_or(TagId::NULL)))?;
    let (count, nodes) = h1_assets::models::mode::hlmt_nodes(h1);
    let node_def = d.child("nodes").expect("hlmt nodes");
    let nodes = defs::from_built_array(node_def, &nodes, count).map_err(|e| invalid(format!("hlmt nodes: {e}")))?;
    set(&mut r, "nodes", Val::Block(nodes))?;
    let render_names: Vec<(String, Vec<String>)> = h1
        .regions
        .iter()
        .map(|g| (g.name.clone(), g.permutations.iter().map(|p| p.name.clone()).collect()))
        .collect();
    let coll_names: Vec<(String, Vec<String>)> = coll.map_or_else(Vec::new, |c| {
        c.1.regions
            .iter()
            .map(|g| (g.name.clone(), g.permutations.iter().map(|p| p.0.clone()).collect()))
            .collect()
    });
    let map = region_map(&render_names, &coll_names);
    let region_def = d.child("regions").expect("hlmt regions");
    let perm_def = d.child("regions.permutations").expect("hlmt permutations");
    let mut regions = Vec::new();
    for ((name, perms), (c, cp)) in render_names.iter().zip(&map) {
        let mut e = defs::default_record(region_def);
        set(&mut e, "name", Val::text(name))?;
        set(&mut e, "collision_region", Val::Int((*c).into()))?;
        set(&mut e, "physics_region", Val::Int(0))?;
        let mut out = Vec::new();
        for (p, c) in perms.iter().zip(cp) {
            let mut q = defs::default_record(perm_def);
            set(&mut q, "name", Val::text(p))?;
            set(&mut q, "collision_permutation", Val::Int((*c).into()))?;
            set(&mut q, "physics_permutation", Val::Int(0))?;
            out.push(q);
        }
        set(&mut e, "permutations", Val::Block(out))?;
        regions.push(e);
    }
    set(&mut r, "regions", Val::Block(regions))?;
    if !variants.is_empty() {
        set(&mut r, "variants", Val::Block(hlmt_variants(h1, variants)?))?;
    }
    edit(&mut r)?;
    let mut root = built(d, &r)?;
    if let Some((_, c, globals)) = coll {
        let mut b = Block::zeroed(HLMT_MATERIAL * c.materials.len());
        for (k, (name, (global, index))) in c.materials.iter().zip(globals).enumerate() {
            let at = HLMT_MATERIAL * k;
            put_sid(&mut b, at, name);
            b.put_u32(at + 4, 0xffff_0000);
            b.put_u32(at + 8, 0xffff_0000 | k as u32);
            b.string_id((at + 0xc) as u32, global);
            b.put_u32(at + 0x10, *index as u16 as u32);
        }
        root.fixups.retain(|f| f.offset != HLMT_MATERIALS);
        let a = HLMT_MATERIALS as usize;
        root.bytes[a..a + 8].fill(0);
        if !c.materials.is_empty() {
            root.fixup(HLMT_MATERIALS, FixupKind::Block { count: c.materials.len() as u32, child: b });
        }
    }
    Ok(root)
}

// ---- the object -----------------------------------------------------------

/// The Halo 2 object root of `group` (`scen`, `mach` or `bloc`): the header's type,
/// bounding sphere and model, the render model as its one predicted
/// resource (kind 2, index -1, as every retail vehicle lists its `mode`).
pub fn object_root(group: &[u8; 4], h: &Header, hlmt: TagId, mode: TagId) -> Result<Block> {
    let r = object_record(group, h, hlmt, mode)?;
    built(def(group), &r)
}

/// [`object_root`] for a machine or control with its Halo 3 device data
/// ([`devices`]): the retail device fields set and the extension filled.
/// An error when `src` is not `group`'s kind.
pub fn device_root(group: &[u8; 4], h: &Header, hlmt: TagId, mode: TagId, src: &devices::Source) -> Result<Block> {
    device_root_with(group, h, hlmt, mode, src, &[])
}

/// [`device_root`] with the device's converted sounds and effects
/// ([`devices::apply_with`]).
pub fn device_root_with(
    group: &[u8; 4],
    h: &Header,
    hlmt: TagId,
    mode: TagId,
    src: &devices::Source,
    slots: &[(devices::Reference, FourCC, TagId)],
) -> Result<Block> {
    device_root_water(group, h, hlmt, mode, src, slots, None)
}

/// [`device_root_with`] with what the machine floats on
/// ([`crate::object_water`]), written into the `mach` extension's water area
/// (a `ctrl` has none: `water` is ignored for it).
pub fn device_root_water(
    group: &[u8; 4],
    h: &Header,
    hlmt: TagId,
    mode: TagId,
    src: &devices::Source,
    slots: &[(devices::Reference, FourCC, TagId)],
    water: Option<&crate::vehicles::Water>,
) -> Result<Block> {
    if src.group() != group {
        return Err(invalid(format!("a {} device cannot be written as {}", FourCC(*src.group()), FourCC(*group))));
    }
    let mut r = object_record(group, h, hlmt, mode)?;
    devices::apply_with(&mut r, src, slots)?;
    if let (Some(w), b"mach") = (water, group) {
        crate::object_water::write_area(&mut r, w)?;
    }
    built(def(group), &r)
}

/// The object header's record for `group`: the type, bounding sphere,
/// model and predicted resource.
fn object_record(group: &[u8; 4], h: &Header, hlmt: TagId, mode: TagId) -> Result<Record> {
    let d = def(group);
    let mut r = defs::default_record(d);
    let (obje, ty) = match group {
        b"scen" => ("object", SCENERY_TYPE),
        b"mach" => ("devi.obje", MACHINE_TYPE),
        b"ctrl" => ("devi.obje", CONTROL_TYPE),
        b"bloc" => ("object", CRATE_TYPE),
        b"crea" => ("object", CREATURE_TYPE),
        g => return Err(invalid(format!("no Halo 2 object root for {}", FourCC(*g)))),
    };
    set(&mut r, &format!("{obje}.object_type"), Val::Enum(ty))?;
    // nearby_casters admits only units under the default policy. A prop
    // with lightmap_shadow_mode = always needs Halo 2 policy 2 at +0x18.
    if h.always_cast_shadow && mode != TagId::NULL {
        set(&mut r, &format!("{obje}.baked_shadow_mode"), Val::Enum(2))?;
    }
    set(&mut r, &format!("{obje}.bounding_radius"), Val::Float(h.bounding_radius))?;
    set(&mut r, &format!("{obje}.bounding_offset"), Val::floats(&h.bounding_offset))?;
    set(&mut r, &format!("{obje}.model"), Val::tag(FourCC(*b"hlmt"), hlmt))?;
    if mode == TagId::NULL {
        return Ok(r);
    }
    let pd = d.child(&format!("{obje}.predicted_resources")).expect("obje predicted resources");
    let mut p = defs::default_record(pd);
    set(&mut p, "type", Val::Enum(2))?;
    set(&mut p, "resource_index", Val::Int(-1))?;
    set(&mut p, "tag", Val::Datum(Target::Id(mode)))?;
    set(&mut r, &format!("{obje}.predicted_resources"), Val::Block(vec![p]))?;
    if group == b"mach" {
        set(&mut r, "machine_type", Val::Enum(PLATFORM))?;
    }
    Ok(r)
}

/// The end of the path of the physics model of an object with push volumes
/// and no solid body (a scenery or machine), which a crate on the same
/// Halo 3 physics model does not share: that one has the solid cells too.
pub const PUSH_ONLY_SUFFIX: &str = "_push";

/// The key of a crate's physics model: its collision's path, unless the
/// Halo 3 physics model (`own`, given when it pushes or moves) is at another
/// path. Two models that share a collision (a man cannon and its short
/// variant) but push differently are two physics models, and one tag has one
/// content.
pub fn crate_phmo_key(coll: &TagKey, own: Option<&TagKey>) -> TagKey {
    let path = own.map_or(&coll.path, |o| &o.path);
    TagKey::new(FourCC(*b"phmo"), path.clone())
}

/// The most solid cells a static crate's physics model keeps whole, in
/// bodies of [`h1_objects::physics::MAX_PIECES`] each; above it the cells
/// are enclosed. The largest of Halo 3's multiplayer crates has 936.
pub const STATIC_CELL_LIMIT: usize = 4096;

/// `cells` as groups of at most `size`, each of cells near one another:
/// the set is cut at the median of its cells' centres along the longest
/// side of their box, again and again, until every group fits.
pub fn split_cells(cells: Vec<h1_objects::physics::Hull>, size: usize) -> Vec<Vec<h1_objects::physics::Hull>> {
    if cells.len() <= size.max(1) {
        return vec![cells];
    }
    let centres: Vec<[f32; 3]> = cells.iter().map(|h| h.aabb().0).collect();
    let (centre, half) = h1_objects::physics::aabb(&centres);
    let _ = centre;
    let axis = (0..3).max_by(|a, b| half[*a].total_cmp(&half[*b])).unwrap_or(0);
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by(|a, b| centres[*a][axis].total_cmp(&centres[*b][axis]));
    let mid = order.len() / 2;
    let mut slots: Vec<Option<h1_objects::physics::Hull>> = cells.into_iter().map(Some).collect();
    let mut take = |ids: &[usize]| -> Vec<h1_objects::physics::Hull> { ids.iter().filter_map(|i| slots[*i].take()).collect() };
    let (lo, hi) = (take(&order[..mid]), take(&order[mid..]));
    let mut out = split_cells(lo, size);
    out.extend(split_cells(hi, size));
    out
}

/// A static crate's Halo 2 physics model from its converted collision `c`,
/// the way the Halo 1 import builds a crate's: each region's first
/// permutation's BSPs cut into solid convex cells
/// (`h1_objects::physics::solid_cells`), each placed by the default pose of
/// the render model node of its collision node's name (`h1`), all in one
/// fixed rigid body on the object (node -1, [`CRATE_MASS`],
/// `h1_objects::rebuild::fixed_body`). Over `h1_objects::physics::MAX_PIECES`
/// cells, a static crate keeps every cell in several fixed bodies of at most
/// that many nearby cells ([`split_cells`]), up to [`STATIC_CELL_LIMIT`]; a
/// moving crate (one rigid body) or a larger one keeps one enclosing piece
/// a BSP (and then the body one), named in the second value. An error when
/// no BSP has a solid cell.
pub fn crate_physics(c: &Collision, h1: &h1_assets::models::h1::Model) -> Result<(Block, Option<String>)> {
    crate_physics_with(c, h1, &Phantoms::default())
}

/// [`crate_physics`] with the push volumes of `phantoms` in the model
/// ([`crate::phantoms`]).
pub fn crate_physics_with(
    c: &Collision,
    h1: &h1_assets::models::h1::Model,
    phantoms: &Phantoms,
) -> Result<(Block, Option<String>)> {
    crate_physics_moving(c, h1, phantoms, None)
}

/// [`crate_physics_with`] for a crate whose Halo 3 rigid bodies move:
/// `moving` is the first dynamic body's `motion_type` (the same enum as
/// Halo 2's rigid body motion, 0 to 3) and the dynamic bodies' mass, which
/// the one body takes instead of the fixed motion and [`CRATE_MASS`]. `None`
/// (keyframed or fixed bodies, or none) is the static crate.
pub fn crate_physics_moving(
    c: &Collision,
    h1: &h1_assets::models::h1::Model,
    phantoms: &Phantoms,
    moving: Option<(u16, f32)>,
) -> Result<(Block, Option<String>)> {
    crate_physics_with_shapes(c, h1, phantoms, moving, None)
}

fn crate_physics_with_shapes(
    c: &Collision,
    h1: &h1_assets::models::h1::Model,
    phantoms: &Phantoms,
    moving: Option<(u16, f32)>,
    shapes: Option<&crate::physics_shapes::Shapes>,
) -> Result<(Block, Option<String>)> {
    use h1_objects::physics::{self as cells, MAX_PIECES, Transform};
    let world = h1_assets::models::mode::world_transforms(
        &h1.nodes.iter().map(|n| (n.parent, n.rotation, n.translation)).collect::<Vec<_>>(),
    );
    let mut parts: Vec<(usize, Vec<cells::Hull>)> = Vec::new();
    for g in &c.regions {
        let Some((_, bsps)) = g.permutations.first() else { continue };
        for (node, bsp) in bsps {
            let found = cells::solid_cells(bsp);
            if found.is_empty() {
                continue;
            }
            let by_name = c.nodes.get(*node as usize).and_then(|n| h1.nodes.iter().position(|m| m.name == n.0));
            let by_index = (*node >= 0 && (*node as usize) < h1.nodes.len()).then_some(*node as usize);
            parts.push((by_name.or(by_index).unwrap_or(0), found));
        }
    }
    if parts.is_empty() {
        return Err(invalid("a crate whose collision has no solid cell: no physics model to stand on"));
    }
    let total: usize = parts.iter().map(|p| p.1.len()).sum();
    // A moving crate must stay one body. Prefer the original compound
    // over enclosing a concave cabin, which would fill the walkable space.
    if moving.is_some() && total > MAX_PIECES
        && let Some(pieces) = shapes.and_then(|sh| sh.solid_compound(h1, &world))
    {
        return Ok((crate_body(pieces, false, moving, phantoms)?, None));
    }
    let mut note = None;
    let mut pieces = Vec::new();
    // A static crate keeps every cell, however many: they are split into
    // bodies of at most MAX_PIECES, each of nearby cells. A moving crate is
    // one rigid body, which stays within MAX_PIECES or is enclosed.
    let keep_all = moving.is_none() && total <= STATIC_CELL_LIMIT;
    for (node, found) in parts {
        let (r, t) = world.get(node).copied().unwrap_or((Transform::IDENTITY.r, Transform::IDENTITY.t));
        let found = if total > MAX_PIECES && !keep_all { cells::enclosing(&found).map_or(found, |h| vec![h]) } else { found };
        pieces.extend(found.iter().map(|h| h.transformed(&Transform { r, t })));
    }
    if total > MAX_PIECES && !keep_all {
        if pieces.len() > MAX_PIECES {
            pieces = cells::enclosing(&pieces).map_or(pieces, |h| vec![h]);
        }
        let why = if moving.is_some() {
            "a moving crate is one rigid body, and a body of many pieces passes the contact constraint's point limit (by design: Halo 2 solves one body's contacts together, see docs/games/h1/objects/rebuild.md)".to_owned()
        } else {
            format!("more than {STATIC_CELL_LIMIT} cells is more than a static model's bodies are built for (by design: the size of a physics model)")
        };
        note = Some(format!(
            "its collision's {total} solid cells are over the physics model's {MAX_PIECES}: {} enclosing pieces stand for them: {why}",
            pieces.len()
        ));
    }
    Ok((crate_body(pieces, keep_all, moving, phantoms)?, note))
}

fn crate_body(
    pieces: Vec<h1_objects::physics::Hull>,
    keep_all: bool,
    moving: Option<(u16, f32)>,
    phantoms: &Phantoms,
) -> Result<Block> {
    use h1_objects::physics::{self as cells, MAX_PIECES};
    let radius = cells::bounding_radius(&pieces);
    let groups = if keep_all { split_cells(pieces, MAX_PIECES) } else { vec![pieces] };
    let (words, mass) = match moving {
        Some((motion, mass)) => (
            h1_objects::rebuild::BodyWords { flags: 0, motion, word_1e: h1_objects::rebuild::size_class(radius) },
            if mass > 0.0 { mass } else { CRATE_MASS },
        ),
        None => (h1_objects::rebuild::fixed_body(radius), CRATE_MASS),
    };
    let bodies: Vec<_> = groups.into_iter().map(|pieces| h1_objects::rebuild::Body { node: -1, pieces, mass }).collect();
    h1_objects::rebuild::physics_model_phantoms(&bodies, &[], words, &[], None, phantoms)
        .map_err(|e| invalid(format!("phmo: {e}")))
}

/// The render model of `id`, read and wound; its losses go to `losses`.
pub fn render_model<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    losses: &mut Vec<(TagKey, String)>,
) -> Result<(TagKey, RenderModel)> {
    render_model_with_attachments(set, id, prefix, losses, None)
}

pub(crate) fn render_model_with_attachments<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    losses: &mut Vec<(TagKey, String)>,
    actor: Option<H3Id>,
) -> Result<(TagKey, RenderModel)> {
    let k = h3_key(&set.main, id, prefix)?;
    let mut m = model::read_with_attachments(set, id, prefix, actor)?;
    model::wind(&mut m.meshes);
    for l in std::mem::take(&mut m.losses) {
        losses.push((k.clone(), l));
    }
    Ok((k, m))
}

/// The Halo 2 `mode` of `m` at `key`, from its Halo 1 layout `h1` and the
/// skinned vertices' third and fourth influences `extra`
/// ([`model::to_halo1_skinned`]).
pub fn mode_out(m: &RenderModel, key: TagKey, h1: &h1_assets::models::h1::Model, extra: &model::Extra, strips: bool) -> Result<Out> {
    let mut refs = Refs::new();
    let shaders: Vec<TagId> = m.materials.iter().map(|x| refs.id(&x.key)).collect();
    let name = key.path.rsplit('\\').next().unwrap_or(&key.path).to_owned();
    let c = model::convert(h1, extra, &name, &shaders, strips)?;
    Ok(Out { key, root: c.root, raw: c.raw, refs })
}

/// The collision model `id` of an object named `what`, read, with the
/// global material of each of its materials (`halo2`, the conversion's
/// list: [`global_materials`]). A collision material names its global
/// material through the model's material table (`hlmt`,
/// [`crate::characters::hlmt_materials`]), else by its own name. One that
/// does not read, or names a material the list lacks, is left out, its
/// loss named under its key in `losses`; `None` then, and for no model.
pub(crate) fn collision_of<R: Read + Seek>(
    set: &mut MapSet<R>,
    hlmt: Option<H3Id>,
    id: Option<H3Id>,
    prefix: &str,
    halo2: &[String],
    what: &str,
    losses: &mut Vec<(TagKey, String)>,
) -> Result<Option<(TagKey, Collision, Vec<(String, i16)>)>> {
    Ok(match id {
        None => None,
        Some(c) => {
            let coll_key = h3_key(&set.main, c, prefix)?;
            let table = match hlmt {
                Some(h) => match crate::characters::hlmt_materials(set, h) {
                    Ok(t) => t,
                    Err(e) => {
                        losses.push((
                            coll_key.clone(),
                            format!("{what}: the model's material table does not read ({e}): each collision material by its own name"),
                        ));
                        Vec::new()
                    }
                },
                None => Vec::new(),
            };
            match read_collision(&mut set.main, c) {
                Err(e) => {
                    losses.push((coll_key, format!("{what}: collision left out: {e}")));
                    None
                }
                Ok(col) => match global_materials(&by_table(&col.materials, &table), halo2) {
                    Err(names) => {
                        losses.push((
                            coll_key,
                            format!("{what}: collision left out: collision materials with no global material: {names}"),
                        ));
                        None
                    }
                    Ok(globals) => {
                        if col.dropped.slip + col.dropped.plane_negated > 0 {
                            losses.push((
                                coll_key.clone(),
                                format!(
                                    "surface flags Halo 2 has no field for: slip on {}, plane negated on {}",
                                    col.dropped.slip, col.dropped.plane_negated
                                ),
                            ));
                        }
                        Some((coll_key, col, globals))
                    }
                },
            }
        }
    })
}

/// Converts the object `id` of `set` (a `scen`, `mach`, `ctrl` or `bloc`)
/// and the tags under it, every key under `prefix`; `halo2` are Halo 2's
/// global material names. An error names why the object cannot be placed:
/// a crate needs a collision model with solid cells ([`crate_physics`]).
pub fn convert_object<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
) -> Result<Object> {
    convert_object_with(set, id, prefix, halo2, None, None)
}

/// [`convert_object`], storing the sounds a device plays through `sounds`
/// ([`crate::arsenal::Sounds`]); with none, each is a named loss.
pub fn convert_object_with<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<Object> {
    convert_level_object(set, id, prefix, halo2, sounds, particles, &mut ModelLayouts::default())
}

/// One level's object export, in placement-first order. The first layout
/// keeps the source path. A different layout gets a key of its own before
/// the parent allocates its reference. Identical layouts still go through
/// the store's ordinary byte check, including repeated uses of a variant.
#[derive(Default)]
pub struct ModelLayouts {
    first: BTreeMap<TagKey, &'static str>,
}

impl ModelLayouts {
    /// Commit an independently prepared object's choices in placement order.
    /// A conflict needs the level's original keys during conversion, so leave
    /// this table untouched and let the caller rebind that object in order.
    #[must_use]
    pub fn accept(&mut self, prepared: Self) -> bool {
        if prepared.first.iter().any(|(key, layout)| {
            self.first.get(key).is_some_and(|first| first != layout)
        }) {
            return false;
        }
        self.first.extend(prepared.first);
        true
    }

    fn assign(&mut self, key: &mut TagKey, layout: &'static str) {
        if *self.first.entry(key.clone()).or_insert(layout) != layout {
            key.path.push_str(layout);
        }
    }

    fn bind(&mut self, model: &mut TagKey, collision: Option<&mut TagKey>, scenery: bool, physics: bool) {
        // Several object classes can share one source model. BSP physics
        // belongs to scenery's collision. A crate names a separate phmo.
        let slots = scenery && collision.is_some();
        if let Some(key) = collision {
            self.assign(key, if slots { "@bsp" } else { "@solid" });
        }
        let layout = match (slots, physics) {
            (true, false) => "@bsp",
            (false, true) => "@body",
            (false, false) => "@static",
            (true, true) => "@bsp_body",
        };
        self.assign(model, layout);
    }
}

/// [`convert_object_with`] sharing model layouts across the whole object library.
pub fn convert_level_object<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    layouts: &mut ModelLayouts,
) -> Result<Object> {
    convert_object_for(set, id, prefix, halo2, sounds, particles, layouts, false)
}

/// A solid moving fragment launched by an effect. Do not substitute a
/// static body, scenery or a push volume when the source cannot be carried.
pub(crate) fn convert_debris<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, prefix: &str, halo2: &[String]) -> Result<Object> {
    convert_object_for(set, id, prefix, halo2, None, None, &mut ModelLayouts::default(), true)
}

fn debris_body(count: usize, body: &crate::physics_shapes::BodyMotion) -> bool {
    count == 1 && body.motion.is_some() && body.mass.is_finite() && body.mass > 0.0 && body.motors == 0 && body.phantoms == 0
}

fn convert_object_for<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    mut sounds: Option<&mut crate::arsenal::Sounds<'_, R>>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    layouts: &mut ModelLayouts,
    debris: bool,
) -> Result<Object> {
    let source = h3_key(&set.main, id, prefix)?;
    let what = source.to_string();
    // Check the actual datum before following its links. A device can
    // lead back to the effect via its own references.
    if debris && &source.group.0 != b"bloc" {
        return Err(invalid(format!("{what}: the effect expected a bloc")));
    }
    if halo2_group(&source.group.0, true).is_none() {
        return Err(Error::Unsupported(format!("{what}: a {} object", source.group)));
    }
    let mut losses = Vec::new();
    let bytes = set.main.read_tag(id)?;
    let h = Header::read(&bytes, &what)?;
    let creature = if &source.group.0 == b"crea" {
        if halo2_object_type(h.object_type) != Some(CREATURE_TYPE) {
            return Err(invalid(format!("{what}: object type {} is not a creature", h.object_type)));
        }
        let tag = set.main.read_typed(id)?;
        let name = |s: &Struct, n: &str| sid(&set.main, s, n).unwrap_or_default();
        Some(crate::flocks::Creature::read(&tag.root, &name).map_err(|e| invalid(format!("{what}: {e}")))?)
    } else {
        None
    };
    let device = match &source.group.0 {
        b"mach" | b"ctrl" => {
            let d = devices::read(&mut set.main, id, &what)?;
            let want = if &source.group.0 == b"mach" { MACHINE_TYPE } else { CONTROL_TYPE };
            if halo2_object_type(h.object_type) != Some(want) {
                return Err(invalid(format!("{what}: object type {} is not a {} device", h.object_type, source.group)));
            }
            losses.extend(d.losses().into_iter().map(|why| (source.clone(), format!("{what}: {why}"))));
            Some(d)
        }
        _ => None,
    };
    // The device's sounds and effects, converted as an item's are; each
    // slot's converted key, in the order of the references.
    let mut device_tags = Vec::new();
    let mut device_materials = BTreeSet::new();
    let mut device_slots: Vec<(devices::Reference, FourCC, TagKey)> = Vec::new();
    if let Some(d) = &device {
        let refs: Vec<devices::Reference> = d.layer().references.iter().copied().filter(|r| r.convertible()).collect();
        if !refs.is_empty() {
            let wanted: Vec<_> = refs.iter().map(|r| (r.group, r.id)).collect();
            let c = crate::arsenal::convert_refs(set, prefix, halo2, sounds.as_deref_mut(), &source, &wanted, particles);
            losses.extend(c.losses);
            device_tags = c.tags;
            device_materials = c.materials;
            for (r, k) in refs.iter().zip(c.keys) {
                if let Some(k) = k {
                    device_slots.push((*r, k.group, k));
                }
            }
        }
    }
    // A cinematic anchor is a named coordinate frame. Its source has
    // neither a model nor predicted resources, so preserve that exact shape.
    if h.model.is_none() && source.group.0 == *b"scen" && halo2_object_type(h.object_type) == Some(SCENERY_TYPE)
        && set.main.tag_name(id) == Some(r"objects\cinematics\cinematic_anchor\cinematic_anchor")
    {
        let r = object_record(b"scen", &h, TagId::NULL, TagId::NULL)?;
        let root = built(def(b"scen"), &r)?;
        let tag = Out { key: source.clone(), root, raw: Vec::new(), refs: Refs::new() };
        return Ok(Object { key: source, tags: vec![tag], materials: BTreeSet::new(), losses });
    }
    let hlmt_id = h.model.ok_or_else(|| invalid(format!("{what}: no model (hlmt)")))?;
    let mut hlmt_key = h3_key(&set.main, hlmt_id, prefix)?;
    let header = set.main.read_tag(hlmt_id)?;
    let refs3 = ModelRefs::read(&header, &hlmt_key.to_string())?;
    let has_damage = header.len() >= hlmt::NEW_DAMAGE_INFO + 4 && be32(&header, hlmt::NEW_DAMAGE_INFO) != 0;
    let shaped = refs3.collision.is_some() || refs3.physics.is_some();
    // How its physics model's bodies move: a crate carries the motion and
    // mass of its Halo 3 dynamic bodies ([`crate_physics_moving`]); keyframed
    // and fixed bodies are a static object, which loses nothing. A scenery
    // stands where it is placed whatever its bodies say: Halo 3 gives the same
    // body to a sandbag wall, a monitor on a wall, a frigate, a sky blocker
    // and the floor of Halo's last run. Only an effect's debris moves. One
    // with phantoms (a man cannon, a lift) uses a fixed crate if the volumes
    // convert. A machine is moved by its device and
    // its animation, as in Halo 2.
    // Read the rigid bodies, solid shapes and push volumes from one tag.
    let (bodies, shapes) = match refs3.physics {
        Some(p) => {
            let tag = set.main.read_typed(p)?;
            let motion = crate::physics_shapes::bodies_of(&tag.root)?;
            if debris && !debris_body(tag.root.block("rigid_bodies").unwrap_or_default().len(), &motion) {
                return Err(invalid(format!("{what}: effect debris needs one free dynamic body with positive mass")));
            }
            let name = |id| if id == 0 { String::new() } else { set.main.string_id(id).unwrap_or("").to_owned() };
            let shapes = match crate::physics_shapes::read_shapes(&tag.root, &name) {
                Ok(sh) => Some(sh),
                Err(e) => {
                    let k = h3_key(&set.main, p, prefix)?;
                    losses.push((k, format!("{what}: no phantoms: its physics model's shapes do not convert: {e}")));
                    None
                }
            };
            (Some((p, motion)), shapes)
        }
        None if debris => return Err(invalid(format!("{what}: effect debris has no physics model"))),
        None => (None, None),
    };
    let dynamic = bodies.as_ref().is_some_and(|(_, b)| b.motion.is_some());
    let stands = &source.group.0 == b"scen" && !debris;
    let group = if &source.group.0 == b"scen" && debris && shaped && dynamic {
        b"bloc"
    } else {
        halo2_group(&source.group.0, shaped).expect("checked above")
    };
    if &source.group.0 == b"bloc" && group == b"scen" {
        losses.push((source.clone(), CRATE_NO_COLLISION.into()));
    }
    if let Some((p, b)) = &bodies {
        let k = h3_key(&set.main, *p, prefix)?;
        if b.motors > 0 {
            losses.push((
                k.clone(),
                format!(
                    "{what}: its physics model's {} spring or position motors and powered chains are not converted: Halo 2's physics model has none (by design: Halo 2's physics model has no motor or powered chain, so a plant's spring sway is not simulated and the body stands still)",
                    b.motors
                ),
            ));
        }
        if group == b"crea" {
            losses.push((k, format!("{what}: its physics model is not converted: {CREATURE_BODY}")));
        } else if group == b"mach" && dynamic {
            losses.push((k, format!("{what}: its physics model's dynamic rigid bodies are not converted: {MACHINE_BODY}")));
        }
    }
    let render = refs3.render.ok_or_else(|| invalid(format!("{hlmt_key}: no render model")))?;
    let (mode_key, m) = render_model(set, render, prefix, &mut losses)?;
    let (h1, extra) = model::to_halo1_skinned(&m, false)?;
    let mode = mode_out(&m, mode_key.clone(), &h1, &extra, false)?;
    // The push volumes of its physics model, converted whatever the object
    // is: a crate's join its physics model, any other object's make one.
    let phantoms = match (refs3.physics, &shapes) {
        (Some(p), Some(sh)) if !sh.phantoms.is_empty() => {
            let key = h3_key(&set.main, p, prefix)?;
            let (volumes, notes) = crate::phantoms::phantoms_from_physics(sh, &h1);
            losses.extend(notes.into_iter().map(|n| (key.clone(), format!("{what}: {n}"))));
            volumes
        }
        _ => None,
    };

    let mut tags = Vec::new();
    let mut hlmt_refs = Refs::new();
    let mode_id = hlmt_refs.id(&mode_key);
    // The graph, as a vehicle's ([`crate::characters::graph_out`]); one
    // that does not convert leaves the object unanimated, named.
    let mut graph = None;
    let graph_id = match refs3.animation {
        Some(a) => match crate::characters::graph_out(set, a, prefix, sounds) {
            Ok((out, lost)) => {
                let k = out.key.clone();
                losses.extend(lost.into_iter().map(|l| (k.clone(), l)));
                graph = Some(out);
                Some(hlmt_refs.id(&k))
            }
            Err(e) => {
                let k = h3_key(&set.main, a, prefix)?;
                losses.push((k, format!("{what}: its animation graph is not converted, the object does not animate: {e}")));
                None
            }
        },
        None => None,
    };
    // The collision model; with none, the physics model's solid shapes
    // ([`crate::physics_shapes`]).
    let is_bush = bodies.as_ref().is_some_and(|(_, b)| b.is_bush) && !debris;
    let mut coll = match (refs3.collision, refs3.physics) {
        (_, Some(p)) if is_bush => {
            losses.push((h3_key(&set.main, p, prefix)?, format!("{what}: no collision: {BUSH_BODY}")));
            None
        }
        (None, Some(p)) => {
            crate::physics_shapes::collision_from_physics(set, p, prefix, halo2, &m.nodes, &what, &mut losses)?
        }
        (c, _) => collision_of(set, Some(hlmt_id), c, prefix, halo2, &what, &mut losses)?,
    };
    // A push-only model has no solid collision to lose.
    if group == b"bloc" && coll.is_none() && phantoms.is_none() && !is_bush {
        losses.push((source.clone(), CRATE_COLLISION_LEFT_OUT.into()));
    }
    // A crate stands on a physics model built from its collision, at the
    // collision's path. A collision with no solid cell (a tree) has none to
    // build: the crate is placed as scenery that keeps its collision.
    let no_phantoms = Phantoms::default();
    let moving = bodies.as_ref().filter(|_| !stands).and_then(|(_, b)| b.motion.map(|m| (m, b.mass)));
    let physics = match (group == b"bloc", coll.as_ref()) {
        (true, Some((coll_key, col, _))) => {
            match crate_physics_with_shapes(col, &h1, phantoms.as_ref().unwrap_or(&no_phantoms), moving, shapes.as_ref()) {
                Ok((root, note)) => {
                    if let Some(note) = note {
                        losses.push((coll_key.clone(), format!("{what}: {note}")));
                    }
                    let own = match refs3.physics {
                        Some(p) if phantoms.is_some() || moving.is_some() => Some(h3_key(&set.main, p, prefix)?),
                        _ => None,
                    };
                    Some((crate_phmo_key(coll_key, own.as_ref()), root))
                }
                Err(e) if e.to_string().contains("no solid cell") => None,
                Err(e) => return Err(invalid(format!("{what}: {e}"))),
            }
        }
        _ => None,
    };
    if debris && physics.is_none() {
        return Err(invalid(format!("{what}: effect debris has no solid collision to launch")));
    }
    // A lift can have working push volumes without a single solid cell.
    let physics = match (physics, phantoms.as_ref(), refs3.physics) {
        (None, Some(ph), Some(p)) if group != b"crea" => {
            let phmo_key = h3_key(&set.main, p, prefix)?;
            let radius = ph.bodies.iter().map(|b| h1_objects::physics::bounding_radius(&b.pieces)).fold(0.0f32, f32::max);
            let root = h1_objects::rebuild::physics_model_phantoms(
                &[],
                &[],
                h1_objects::rebuild::fixed_body(radius),
                &[],
                None,
                ph,
            )
            .map_err(|e| invalid(format!("{what}: phmo: {e}")))?;
            // Its own key: a crate built on the same Halo 3 model has the
            // solid cells too, and one tag has one content.
            Some((TagKey::new(FourCC(*b"phmo"), format!("{}{PUSH_ONLY_SUFFIX}", phmo_key.path)), root))
        }
        (physics, _, _) => physics,
    };
    // The Xbox crate update dispatches phantom work. Scenery does not.
    // Leave devices and spawned equipment in their own update paths.
    let group = match (group, physics.is_some()) {
        (b"bloc", false) => b"scen",
        (b"scen", true) if &source.group.0 == b"scen" => b"bloc",
        _ => group,
    };
    layouts.bind(&mut hlmt_key, coll.as_mut().map(|c| &mut c.0), group == b"scen", physics.is_some());
    let coll_id = coll.as_ref().map(|c| hlmt_refs.id(&c.0));
    let physics_id = physics.as_ref().map(|p| hlmt_refs.id(&p.0));
    // A campaign shield can belong to scenery or a crate as well as a
    // device. Keep the source material and vitality on the damage target.
    let shield = if has_damage && matches!(group, b"mach" | b"scen" | b"bloc") {
        h3_map::biped::read_damage_information(&mut set.main, hlmt_id)?
            .filter(|i| i.maximum_shield_vitality > 0.0)
    } else {
        None
    };
    let hlmt_root = hlmt_root_edited(
        &h1,
        mode_id,
        coll.as_ref().zip(coll_id).map(|(c, id)| (id, &c.1, c.2.as_slice())),
        physics_id,
        graph_id,
        &[],
        &mut |model| {
            // The distance belongs to the model, which different object
            // tags can share even when their shadow policies differ.
            shadow_lod(model, &header, &hlmt_key)?;
            if let Some(info) = &shield {
                let string = |id| set.main.string_id(id).unwrap_or("").to_owned();
                let names: Vec<_> = info.sections.iter().map(|s| string(s.name)).collect();
                let materials = crate::characters::DamageMaterials::of(info, &string, halo2)?;
                let lost = crate::characters::damage_information(model, info, &names, &materials, &string)?;
                losses.extend(lost.into_iter().map(|why| (hlmt_key.clone(), why)));
            }
            Ok(())
        },
    )?;

    // What the object floats on, from its header's class: written into the
    // extension of a crate, scenery or machine. A group with no extension
    // area (a creature) cannot carry it; a floating class is a named loss.
    let class = crate::object_water::class_of(&bytes);
    let water = if matches!(group, b"bloc" | b"scen" | b"mach") {
        let (w, why) = crate::object_water::water(set, class, false, refs3.physics, h.bounding_radius, h.bounding_offset);
        losses.extend(why.into_iter().map(|w| (source.clone(), format!("{what}: no buoyancy or a fallback: {w}"))));
        if let Some(w) = &w {
            losses.push((source.clone(), format!("{what}: {}", crate::object_water::written(w))));
        }
        w
    } else {
        if (1..crate::object_water::CLASS_NONE).contains(&class) {
            losses.push((
                source.clone(),
                format!("{what}: water density class {class} is not carried: a Halo 2 {} has no water area, so it does not float", FourCC(*group)),
            ));
        }
        None
    };
    let key = TagKey::new(FourCC(*group), source.path.clone());
    let mut obj_refs = Refs::new();
    let hlmt_ref = obj_refs.id(&hlmt_key);
    let mode_ref = obj_refs.id(&mode_key);
    let root = match &device {
        Some(d) => {
            let slots: Vec<_> = device_slots.iter().map(|(r, g, k)| (*r, *g, obj_refs.id(k))).collect();
            device_root_water(group, &h, hlmt_ref, mode_ref, d, &slots, water.as_ref())?
        }
        None => match &water {
            Some(w) => {
                let mut r = object_record(group, &h, hlmt_ref, mode_ref)?;
                crate::object_water::write_area(&mut r, w)?;
                built(def(group), &r)?
            }
            None => object_root(group, &h, hlmt_ref, mode_ref)?,
        },
    };
    let root = match &creature {
        Some(c) => {
            let mut root = root;
            let material = |n: &str| -> Option<(String, i16)> {
                if n.is_empty() {
                    return None;
                }
                global_materials(&[n.to_owned()], halo2).ok().and_then(|v| v.into_iter().next())
            };
            let (living, dead) = (material(&c.living_material), material(&c.dead_material));
            let lost = crate::flocks::apply_creature(
                &mut root,
                c,
                living.as_ref().map(|(n, i)| (n.as_str(), *i)),
                dead.as_ref().map(|(n, i)| (n.as_str(), *i)),
            );
            losses.extend(lost.into_iter().map(|why| (source.clone(), format!("{what}: {why}"))));
            root
        }
        None => root,
    };
    tags.push(Out { key: key.clone(), root, raw: Vec::new(), refs: obj_refs });
    tags.extend(device_tags);
    tags.push(Out { key: hlmt_key, root: hlmt_root, raw: Vec::new(), refs: hlmt_refs });
    if let Some((coll_key, col, _)) = &coll {
        tags.push(Out { key: coll_key.clone(), root: coll_root(col, group == b"scen"), raw: Vec::new(), refs: Refs::new() });
    }
    if let Some((key, root)) = physics {
        tags.push(Out { key, root, raw: Vec::new(), refs: Refs::new() });
    }
    tags.extend(graph);
    let mut materials: BTreeSet<TagKey> = m.materials.iter().map(|x| x.key.clone()).collect();
    materials.extend(device_materials);
    tags.push(mode);
    if set.main.header().name == "110_hc" {
        pylons::extend(&mut tags, prefix, &source)?;
    }
    Ok(Object { key, tags, materials, losses })
}

/// The Halo 2 `sky ` tree: its model, scale 1, camera translation scale 0
/// (the sky's translation is that scale times the camera position, E
/// `0x0003ebd0`: Halo 3's sky object stands where it was built, so it stays
/// put), the fallback object-lighting colour, no fog (the level's fog is
/// the scenario's authored atmosphere), no lights ([`sky_root_with_sun`]
/// adds the sun).
pub fn sky_root(model: TagId, fallback: [f32; 3]) -> Result<Block> {
    sky_root_with_sun(model, fallback, None)
}

/// The flags of a sky light's parameters: the value on 49 of 91 retail
/// Halo 2 skies (`h1_assets::sky::convert::LIGHT_FLAGS` writes the same).
const SKY_LIGHT_FLAGS: i64 = 15;

/// The yaw and pitch (radians) of the unit vector towards a sun, as a
/// `sky ` light stores its direction (`sky_light::sun::to_sun` is the
/// inverse), and its colour scaled so its brightest channel is 1: Halo 3's
/// is `intensity * solid_angle`, a radiance; a Halo 2 sky light's colour is
/// a hue, the renderers take the brightness from their own dials. `None`
/// for a direction with no length or a colour with no light.
pub fn sky_light_of(direction: [f32; 3], colour: [f32; 3]) -> Option<(f32, f32, [f32; 3])> {
    let [x, y, z] = direction;
    let len = (x * x + y * y + z * z).sqrt();
    let peak = colour.iter().copied().fold(0.0f32, f32::max);
    if !(len.is_finite() && len > 1e-4 && peak.is_finite() && peak > 0.0) || colour.iter().any(|c| *c < 0.0) {
        return None;
    }
    Some((y.atan2(x), (z / len).clamp(-1.0, 1.0).asin(), colour.map(|c| c / peak)))
}

/// [`sky_root`] with the sun the sky's render model names
/// ([`crate::lighting::model_sun`]: the unit direction towards it and its
/// colour) as the sky's one light. Halo 2's no-bake lighting
/// (`level_world::sky_sun`), the live sun, the Sun Glare and the clouds
/// read the sun from the `sky ` tag's first light with parameters, so a
/// converted sky that names none there leaves the level with no sun until
/// a lightmap bundle supplies one.
pub fn sky_root_with_sun(model: TagId, fallback: [f32; 3], sun: Option<([f32; 3], [f32; 3])>) -> Result<Block> {
    let d = def(b"sky ");
    let mut r = defs::default_record(d);
    set(&mut r, "model", Val::tag(FourCC(*b"mode"), model))?;
    set(&mut r, "model_scale", Val::Float(1.0))?;
    set(&mut r, "camera_translation_scale", Val::Float(0.0))?;
    set(&mut r, "fallback_color", Val::floats(&fallback))?;
    if let Some((yaw, pitch, colour)) = sun.and_then(|(d, c)| sky_light_of(d, c)) {
        let ldef = d.child("lights").ok_or_else(|| invalid("the sky definition has no lights"))?;
        let pdef = ldef.child("parameters").ok_or_else(|| invalid("the sky light has no parameters"))?;
        let mut light = defs::default_record(ldef);
        set(&mut light, "yaw", Val::Float(yaw))?;
        set(&mut light, "pitch", Val::Float(pitch))?;
        let mut p = defs::default_record(pdef);
        set(&mut p, "flags", Val::Int(SKY_LIGHT_FLAGS))?;
        set(&mut p, "color", Val::floats(&colour))?;
        set(&mut p, "power", Val::Float(1.0))?;
        set(&mut light, "parameters", Val::Block(vec![p]))?;
        set(&mut r, "lights", Val::Block(vec![light]))?;
    }
    built(d, &r)
}

/// Converts the sky object `id` (a `scen` the skies block names) as a Halo
/// 2 `sky ` at `<prefix><scen path>` whose model is the object's render
/// model laid out as strips, at `<prefix><mode path>_strips`.
pub fn convert_sky<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, prefix: &str, fallback: [f32; 3]) -> Result<Object> {
    convert_sky_with_children(set, id, prefix, fallback, &[]).map(|(sky, _)| sky)
}

/// Assemble rigid scenery attached to sky markers into the same camera-relative
/// strip model. Only the returned source placements are represented in that
/// model. A failed binding retains a named rejection and its original row.
pub fn convert_sky_with_children<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    fallback: [f32; 3],
    children: &[crate::scenario::SkyAttachment],
) -> Result<(Object, BTreeSet<usize>)> {
    let source = h3_key(&set.main, id, prefix)?;
    let what = source.to_string();
    let bytes = set.main.read_tag(id)?;
    let h = Header::read(&bytes, &what)?;
    let hlmt_id = h.model.ok_or_else(|| invalid(format!("{what}: the sky object has no model (hlmt)")))?;
    let hlmt_key = h3_key(&set.main, hlmt_id, prefix)?;
    let refs3 = ModelRefs::read(&set.main.read_tag(hlmt_id)?, &hlmt_key.to_string())?;
    let mut losses = Vec::new();
    for (r, why) in [
        (refs3.collision, "its collision model: the sky is not collided with"),
        (refs3.animation, "its animation graph: the sky does not animate"),
        (refs3.physics, "its physics model"),
    ] {
        if let Some(r) = r {
            losses.push((h3_key(&set.main, r, prefix)?, format!("{what}: the sky leaves out {why}")));
        }
    }
    let render = refs3.render.ok_or_else(|| invalid(format!("{hlmt_key}: no render model")))?;
    let (mode_key, mut m) = render_model(set, render, prefix, &mut losses)?;
    let mut bound = BTreeSet::new();
    for attachment in children {
        let key = attachment.child.key(prefix);
        let mut child_losses = Vec::new();
        let mut attach = || -> Result<()> {
            if let Some(reason) = &attachment.unsupported {
                return Err(invalid(reason.clone()));
            }
            let child = &attachment.child;
            let child_id = h3_map::FourCc::new(&child.group)
                .and_then(|g| set.main.find_tag(&child.path, g))
                .ok_or_else(|| invalid(format!("{key}: missing sky child")))?;
            let object = Header::read(&set.main.read_tag(child_id)?, &key.to_string())?;
            let model_id = object.model.ok_or_else(|| invalid(format!("{key}: missing child model")))?;
            let refs = ModelRefs::read(&set.main.read_tag(model_id)?, &key.to_string())?;
            let render_id = refs.render.ok_or_else(|| invalid(format!("{key}: missing child render model")))?;
            let (_, child) = render_model(set, render_id, prefix, &mut child_losses)?;
            model::attach_sky_child(
                &mut m, child, &attachment.parent_marker, &attachment.connection_marker,
                &attachment.variant, attachment.scale,
            )
        };
        match attach() {
            Ok(()) => {
                bound.insert(attachment.scenery_index);
                losses.extend(child_losses);
            }
            Err(why) => losses.push((key, format!("{what}: sky attachment for scenery {}: {why}", attachment.scenery_index))),
        }
    }
    // Two skies can share an unmodified model while carrying different scenery.
    let strips_path = if bound.is_empty() {
        format!("{}_strips", mode_key.path)
    } else {
        format!("{}_attached_strips", source.path)
    };
    let strips_key = TagKey::new(FourCC(*b"mode"), strips_path);
    let (h1, extra) = model::to_halo1_skinned(&m, true)?;
    let mode = mode_out(&m, strips_key.clone(), &h1, &extra, true)?;
    let key = TagKey::new(FourCC(*b"sky "), source.path.clone());
    let mut refs = Refs::new();
    let model_id = refs.id(&strips_key);
    // The sky's sun, the lightmap bundle's: a sky that names none keeps no
    // light and says why.
    let sun = match crate::lighting::model_sun(set, render)? {
        Ok(sun) => Some(sun),
        Err(why) => {
            losses.push((key.clone(), format!("{what}: no sun on the converted sky ({why}); the level's sun comes from a lightmap bundle alone")));
            None
        }
    };
    let root = sky_root_with_sun(model_id, fallback, sun)?;
    let materials = m.materials.iter().map(|x| x.key.clone()).collect();
    Ok((Object { key: key.clone(), tags: vec![Out { key, root, raw: Vec::new(), refs }, mode], materials, losses }, bound))
}

#[cfg(test)]
#[path = "objects_tests.rs"]
mod tests;
