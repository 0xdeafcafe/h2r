//! Object tags built from their Halo 2 definitions and Halo 1 source data.
//! A vehicle's movement is Halo 1's own (its `h1mv` entry,
//! docs/games/h1/physics.md); its `vehi` holds the body, the seats and the
//! rest Halo 2's update reads. The mappings and their evidence are in
//! `docs/games/h1/objects/role-audit.md`.

use map::build::{Block, FixupKind};
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Kind, Record, StructDef, Val};

use crate::coll::sid_name;
use crate::h1;
use crate::{Error, Result};

/// `obje +0` for scenery: its index in the engine's object type table
/// (docs/formats/tags/objects.md).
pub const SCENERY_TYPE: u32 = 6;

fn def(group: &[u8; 4]) -> Result<&'static StructDef> {
    Defs::builtin()
        .group(FourCC(*group))
        .ok_or_else(|| Error::Invalid(format!("no definition for {}", FourCC(*group))))
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| Error::Invalid(e.to_string()))
}

fn built(d: &StructDef, r: &Record) -> Result<Block> {
    defs::to_built(d, r, &mut |_| None).map_err(|e| Error::Invalid(e.to_string()))
}

/// Shared fields retained by both object formats. H1 inserts its origin
/// offset between the bounding centre and acceleration scale.
pub(crate) fn object_tuning(r: &mut Record, path: &str, object: &h1::Object) -> Result<()> {
    set(r, &format!("{path}.flags"), Val::Flags(u32::from(object.flags & 7)))?;
    set(r, &format!("{path}.acceleration_scale"), Val::Bytes(object.acceleration_scale.to_le_bytes().to_vec()))
}

/// The `scen` root: the object header with Halo 1's bounding sphere, the
/// model and the predicted resources, everything else at its default.
pub fn scenery(
    obj: &h1::Object,
    hlmt: Option<TagId>,
    predicted: &[Predicted],
) -> Result<Block> {
    let d = def(b"scen")?;
    let mut r = defs::default_record(d);
    object_tuning(&mut r, "object", obj)?;
    set(&mut r, "object.object_type", Val::Enum(SCENERY_TYPE))?;
    set(
        &mut r,
        "object.bounding_radius",
        Val::Float(obj.bounding_radius),
    )?;
    set(
        &mut r,
        "object.bounding_offset",
        Val::floats(&obj.bounding_offset),
    )?;
    set(
        &mut r,
        "object.model",
        Val::tag(FourCC(*b"hlmt"), hlmt.unwrap_or(TagId::NULL)),
    )?;
    predicted_resources(b"scen", &mut r, "object", predicted)?;
    object_change_colors(b"scen", &mut r, "object", &obj.change_colours)?;
    built(d, &r)
}

/// One `hlmt` region: name, collision region (-1 none), physics region,
/// and its permutations.
pub struct Region {
    pub name: String,
    pub collision: i8,
    pub physics: i8,
    pub permutations: Vec<Permutation>,
}

/// One `hlmt` region permutation: its name, collision and physics
/// permutation, and whether the game may pick it at random.
pub struct Permutation {
    pub name: String,
    pub collision: i8,
    pub physics: i8,
    /// Kept out of the random pick (`flags` bit 0). With no variant,
    /// `object_new`'s region setup `0x0016d280` makes every permutation
    /// whose flags byte (`+4`) has bit 0 clear a candidate at weight 1.0
    /// (`0x0016d575`..`0x0016d593`) and draws one (`0x0016dce0`).
    pub not_random: bool,
}

/// `hlmt` permutation flags bit 0: not chosen at random.
pub const PERMUTATION_NOT_RANDOM: i64 = 1;

/// What an `hlmt` built from scratch holds.
pub struct Model {
    pub render: TagId,
    pub collision: Option<TagId>,
    pub animation: Option<TagId>,
    pub physics: Option<TagId>,
    /// Node count and the node array ([`h1_assets::models::mode::hlmt_nodes`]).
    pub nodes: (u32, Block),
    pub regions: Vec<Region>,
    /// The materials ([`model_materials`]).
    pub materials: Vec<ModelMaterial>,
}

/// `hlmt +0x58`: the materials, elements of [`HLMT_MATERIAL_SIZE`]. The
/// engine maps a ray's hit on an object to a global material through it:
/// `0x000d8ae0` (its one caller, `0x001695fb`, tests a ray against an
/// object's model) reads element `i`'s `+0x10` for the hit's material
/// index `i`, with no bound check, so an empty block faults reading
/// `[0 + i*0x14 + 0x10]` (the Halo 1 sandbox's `0x000d8b33` crash).
pub const HLMT_MATERIALS: u32 = 0x58;
pub const HLMT_MATERIAL_SIZE: usize = 0x14;

/// One `hlmt` material. V (`tests/hlmt_materials_disc.rs`, coagulation,
/// beavercreek and 05a): on every retail `hlmt` with a `coll`, element
/// `k` is named as the `coll`'s material `k` and there are at least as
/// many; `+0x10` is the index in the globals' materials of the `+0xc`
/// name (of the `+0` name when `+0xc` is empty) on all 197 elements;
/// `+8`'s low half is `k`.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelMaterial {
    /// `+0`: the `coll` material's (or the `phmo` material's) name.
    pub name: String,
    /// `+0xc`: the global material's name.
    pub global: String,
    /// `+0x10`: its index in the globals' materials.
    pub global_index: i16,
}

/// The global material `name` with its index in `globals` (the base's
/// [`crate::base::Base::materials`]).
pub fn model_material(name: &str, global: &str, globals: &[String]) -> Result<ModelMaterial> {
    let i = globals
        .iter()
        .position(|g| g == global)
        .ok_or_else(|| Error::Invalid(format!("no global material {global}")))?;
    Ok(ModelMaterial {
        name: sid_name(name),
        global: global.to_owned(),
        global_index: i as i16,
    })
}

/// The materials of an `hlmt` whose collision model is converted from
/// Halo 1's `coll`: one per collision material, in order, each mapped to
/// the Halo 2 global material of its Halo 1 type
/// ([`crate::arsenal::MATERIALS`]).
pub fn model_materials(coll: &h1::Collision, globals: &[String]) -> Result<Vec<ModelMaterial>> {
    coll.materials
        .iter()
        .enumerate()
        .map(|(k, name)| {
            let t = coll.material_types.get(k).copied().unwrap_or(0);
            let (h1_type, global) = crate::arsenal::MATERIALS
                .get(t as usize)
                .ok_or_else(|| Error::Invalid(format!("coll material {name}: type {t}")))?;
            model_material(name, global, globals)
                .map_err(|e| Error::Invalid(format!("coll material {name} ({h1_type}): {e}")))
        })
        .collect()
}

/// The `hlmt +0x58` elements for `materials`: element `k` holds the name,
/// `+4` `0xffff0000` and `+8` `k | 0xffff0000` (retail's most common
/// words: 67 and 185 of 197 elements), the global name and its index.
pub fn model_materials_block(materials: &[ModelMaterial]) -> Block {
    let mut b = Block::zeroed(HLMT_MATERIAL_SIZE * materials.len());
    for (k, m) in materials.iter().enumerate() {
        let at = HLMT_MATERIAL_SIZE * k;
        if !m.name.is_empty() {
            b.string_id(at as u32, &m.name);
        }
        b.put_u32(at + 4, 0xffff_0000);
        b.put_u32(at + 8, 0xffff_0000 | k as u32);
        b.string_id((at + 0xc) as u32, &m.global);
        b.put_u32(at + 0x10, m.global_index as u16 as u32);
    }
    b
}

/// Replaces `hlmt`'s materials with `materials`.
pub fn set_model_materials(hlmt: &mut Block, materials: &[ModelMaterial]) {
    let a = HLMT_MATERIALS as usize;
    hlmt.fixups.retain(|f| f.offset != HLMT_MATERIALS);
    hlmt.bytes[a..a + 8].fill(0);
    if !materials.is_empty() {
        hlmt.block(
            HLMT_MATERIALS,
            materials.len() as u32,
            model_materials_block(materials),
        );
    }
}

/// The fixup child of `root`'s block field at `offset`, with its count.
fn block_child(root: &Block, offset: u32) -> Option<(u32, &Block)> {
    root.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { count, child } if f.offset == offset => Some((*count, child)),
        _ => None,
    })
}

/// The string ID fixup of `b` at `offset`, if any.
fn sid_at(b: &Block, offset: u32) -> Option<&str> {
    b.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::StringId(s) if f.offset == offset => Some(s.as_str()),
        _ => None,
    })
}

/// `phmo +0x40`: the materials, elements of `0xc`, the name at `+0` and
/// the global material's name at `+4` ([`sphere_physics`],
/// [`physics_model`] write both).
pub const PHMO_MATERIALS: u32 = 0x40;
pub const PHMO_MATERIAL_SIZE: usize = 0xc;

/// The global material name of each of a built `phmo`'s materials (`+4`,
/// else `+0`).
pub fn phmo_material_globals(phmo: &Block) -> Vec<String> {
    let Some((n, child)) = block_child(phmo, PHMO_MATERIALS) else {
        return Vec::new();
    };
    (0..n)
        .map(|k| {
            let at = k * PHMO_MATERIAL_SIZE as u32;
            sid_at(child, at + 4)
                .or_else(|| sid_at(child, at))
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// A built `hlmt`'s materials, read back ([`set_model_materials`]).
pub fn model_materials_of(hlmt: &Block) -> Vec<ModelMaterial> {
    let Some((n, child)) = block_child(hlmt, HLMT_MATERIALS) else {
        return Vec::new();
    };
    (0..n as usize)
        .map(|k| {
            let at = HLMT_MATERIAL_SIZE * k;
            ModelMaterial {
                name: sid_at(child, at as u32).unwrap_or_default().to_owned(),
                global: sid_at(child, (at + 0xc) as u32).unwrap_or_default().to_owned(),
                global_index: i16::from_le_bytes([child.bytes[at + 0x10], child.bytes[at + 0x11]]),
            }
        })
        .collect()
}

/// The number of `hlmt`'s materials.
pub fn model_material_count(hlmt: &Block) -> u32 {
    block_child(hlmt, HLMT_MATERIALS).map_or(0, |b| b.0)
}

/// The `hlmt`.
pub fn model(m: &Model) -> Result<Block> {
    model_with_variants(m, &[])
}

/// A named variant fixes the visible permutation to the physical instance
/// selected at import. Only static, single-region scenery requests these.
pub(crate) fn model_with_variants(m: &Model, variants: &[usize]) -> Result<Block> {
    let d = def(b"hlmt")?;
    let mut r = defs::default_record(d);
    set(&mut r, "render_model", Val::tag(FourCC(*b"mode"), m.render))?;
    set(
        &mut r,
        "collision_model",
        Val::tag(FourCC(*b"coll"), m.collision.unwrap_or(TagId::NULL)),
    )?;
    let jmad = FourCC(*b"jmad");
    match m.animation {
        Some(id) => {
            set(
                &mut r,
                "animation_group",
                Val::Int(i64::from(jmad.as_u32())),
            )?;
            set(&mut r, "animation", Val::Datum(defs::Target::Id(id)))?;
        }
        None => set(&mut r, "animation_group", Val::Int(i64::from(u32::MAX)))?,
    }
    set(
        &mut r,
        "physics_model",
        Val::tag(FourCC(*b"phmo"), m.physics.unwrap_or(TagId::NULL)),
    )?;
    let node_def = d.child("nodes").expect("hlmt nodes");
    let nodes = defs::from_built_array(node_def, &m.nodes.1, m.nodes.0)
        .map_err(|e| Error::Invalid(format!("hlmt nodes: {e}")))?;
    set(&mut r, "nodes", Val::Block(nodes))?;
    let region_def = d.child("regions").expect("hlmt regions");
    let perm_def = d.child("regions.permutations").expect("hlmt permutations");
    let mut regions = Vec::new();
    for g in &m.regions {
        let mut e = defs::default_record(region_def);
        set(&mut e, "name", Val::text(&sid_name(&g.name)))?;
        set(&mut e, "collision_region", Val::Int(g.collision.into()))?;
        set(&mut e, "physics_region", Val::Int(g.physics.into()))?;
        let mut perms = Vec::new();
        for p in &g.permutations {
            let mut q = defs::default_record(perm_def);
            set(&mut q, "name", Val::text(&sid_name(&p.name)))?;
            if p.not_random {
                set(&mut q, "flags", Val::Int(PERMUTATION_NOT_RANDOM))?;
            }
            set(&mut q, "collision_permutation", Val::Int(p.collision.into()))?;
            set(&mut q, "physics_permutation", Val::Int(p.physics.into()))?;
            perms.push(q);
        }
        set(&mut e, "permutations", Val::Block(perms))?;
        regions.push(e);
    }
    set(&mut r, "regions", Val::Block(regions))?;
    if !variants.is_empty() {
        let vd = d.child("variants").expect("hlmt variants");
        let rd = d.child("variants.regions").expect("hlmt variant regions");
        let pd = d.child("variants.regions.permutations").expect("hlmt variant permutations");
        let region = &m.regions[0];
        let mut rows = Vec::new();
        for &index in variants {
            let mut permutation = defs::default_record(pd);
            set(&mut permutation, "permutation", Val::text(&sid_name(&region.permutations[index].name)))?;
            set(&mut permutation, "@0x4", Val::Bytes(vec![index as u8, 0, 0, 0]))?;
            set(&mut permutation, "probability", Val::Float(1.0))?;
            let mut variant_region = defs::default_record(rd);
            set(&mut variant_region, "region", Val::text(&sid_name(&region.name)))?;
            set(&mut variant_region, "model_region", Val::Int(0))?;
            set(&mut variant_region, "@0x6", Val::Bytes(vec![0xff, 0xff]))?;
            set(&mut variant_region, "permutations", Val::Block(vec![permutation]))?;
            let mut variant = defs::default_record(vd);
            set(&mut variant, "name", Val::text(&crate::coll::scenery_variant_name(index)))?;
            let mut map = vec![Val::Int(-1); 16];
            map[0] = Val::Int(0);
            set(&mut variant, "region_map", Val::List(map))?;
            set(&mut variant, "regions", Val::Block(vec![variant_region]))?;
            rows.push(variant);
        }
        set(&mut r, "variants", Val::Block(rows))?;
    }
    let mut root = built(d, &r)?;
    set_model_materials(&mut root, &m.materials);
    Ok(root)
}

/// `mode +0x60`, the material list.
pub const MODE_MATERIALS: u32 = 0x60;

/// Replaces a `mode` root's material list with one written from the
/// definition: one material per shader, `shader` set (null where the
/// converter has none), every other field at its default.
pub fn mode_materials(root: &mut Block, shaders: &[TagId]) -> Result<()> {
    let d = def(b"mode")?;
    let m = d.child("materials").expect("mode materials");
    let mut elems = Vec::new();
    for s in shaders {
        let mut e = defs::default_record(m);
        set(&mut e, "shader", Val::tag(FourCC(*b"shad"), *s))?;
        elems.push(e);
    }
    root.fixups.retain(|f| f.offset != MODE_MATERIALS);
    let a = MODE_MATERIALS as usize;
    root.bytes[a..a + 8].fill(0);
    if elems.is_empty() {
        return Ok(());
    }
    let mut child = Block::zeroed(m.size as usize * elems.len()).aligned(m.align.max(1));
    for (i, e) in elems.iter().enumerate() {
        let one = built(m, e)?;
        let at = i * m.size as usize;
        child.bytes[at..at + m.size as usize].copy_from_slice(&one.bytes);
        for mut f in one.fixups {
            f.offset += at as u32;
            child.fixups.push(f);
        }
    }
    root.fixup(
        MODE_MATERIALS,
        FixupKind::Block {
            count: elems.len() as u32,
            child,
        },
    );
    Ok(())
}

/// `obje +0` for a vehicle (docs/formats/tags/objects.md).
pub const VEHICLE_TYPE: u32 = 1;

/// `vehi +0x1f0`, the vehicle type a Halo 1 unit with no Halo 2
/// counterpart is built as: a turret, the stationary vehicle (Halo 2's
/// turrets hold no wheels, treads, hover points or engine raw, and their
/// one physics element is all but zero). a10's cryotube, chairs,
/// fighterbomber and Halo ring are props the scripts seat units in.
pub const ROLE_VEHICLE_TYPE: u32 = 6;

/// The retail turret seat's entry words, which a seat with no counterpart
/// (a turret) starts from. The checks at 0xc9040 reject zero entry reach
/// and angles. Its reach and angles are then Halo 1's
/// ([`H1_ENTRY_RADIUS`], [`ANY_FACING`]); its relative speed and hidden
/// region stay.
pub const TURRET_SEAT_ROLE: &[(&str, u32)] = &[
    ("entry_radius", 0x3f80_0000),
    ("entry_marker_cone_angle", 0x4049_0fdb),
    ("entry_marker_facing_angle", 0x3f9c_61aa),
    ("maximum_relative_velocity", 0x4000_0000),
    ("invisible_seat_region_index", 0xffff_ffff),
];

/// What every rebuilt seat holds, turret or not: no hidden region (the
/// rider's model has none of Halo 2's region indices).
pub const SEAT_NO_REGION: &[(&str, u32)] = &[("invisible_seat_region_index", 0xffff_ffff)];

/// The seat fields a rebuilt seat takes from its counterpart's paired
/// seat: the entry prompt, the HUD, the AI's role and the built-in
/// gunner.
pub const SEAT_PROMPT_FIELDS: &[&str] =
    &["enter_seat_string", "unit_hud_interface", "ai_seat_role", "built_in_gunner"];

/// The entry test a rebuilt seat takes from its counterpart's paired
/// seat: the relative speed. The reach is Halo 1's ([`H1_ENTRY_RADIUS`]),
/// and neither angle tests anything ([`SEAT_ENTRY_FACING`],
/// [`SEAT_ENTRY_LOOK`]).
pub const SEAT_ENTRY_FIELDS: &[&str] = &["maximum_relative_velocity"];

/// A seat's reach, `+0x98`: the distance from the rider's eye to the entry
/// marker under which `0x000c9040` admits it.
pub const SEAT_ENTRY_RADIUS: &str = "entry_radius";

/// Halo 1's seat reach, world units, which every rebuilt seat holds
/// ([`SEAT_ENTRY_RADIUS`]). E (Halo 1 XBE): the player's action test
/// (`0x000f5520`) runs the seat search `0x0003f490`, which for each seat
/// takes two points from `0x0003ea70` (the seat marker, and the rider's
/// root at the first frame of its `enter` animation placed on that marker,
/// [`entry_markers`]), measures the nearer from the rider's bounding
/// centre (object `+0x50`), and drops the seat at 1.0 or more (`fcomp
/// [0x1f0a78]` at `0x0003f5e2`, 1.0). It tests neither where the rider
/// looks nor how any marker faces, and names no `enter` marker (the only
/// marker name it builds is `<marker> enter-hint`, for a caller that is
/// not the player's).
pub const H1_ENTRY_RADIUS: f32 = 1.0;

/// A seat's look rate pair (`yaw_rate_bounds` `+0x44` or
/// `pitch_rate_bounds` `+0x4c`, degrees a second) for Halo 1's seat rate
/// `rate` (`h1::Seat::rates`, degrees a second): both ends the rate.
///
/// E (Halo 1 XBE): the player's look update reads the seat's yaw rate
/// (`fld [ecx+edx+7Ch]` at `0x000f99bc`) and pitch rate (`+0x80`,
/// `0x000f99e2`) and, when one is above zero (`fcomp [0x1f0a68]`, 0.0),
/// turns at it (times `0x1f0b40`, pi/180, and `0x1f0aac`, 1/30) in place
/// of the player's own rate; zero leaves the player's.
///
/// E (Halo 2 XBE): the bound controller's read (`0x00185d77`..`0x00185e75`)
/// takes `t = clamp((|v| - lo) / (hi - lo), 0, 1)` of the vehicle's speed
/// against the seat's `+0x54`, `+0x58` (0 when `hi - lo` is not above
/// zero, `0x00185d89`), raises it to `+0x5c` (unless 0), and for a pair
/// with either end above zero turns at `(a + (b - a) * t)` times
/// `0x45dc54` (pi/180) in place of the player's rate. The rebuilt seat's
/// speed range is 0 to 0, so `t` is 0 and the rate is the low end. Through
/// `to_store::CONVERTER` 9 the pair was `(0, rate)`: the warthog's and
/// scorpion's drivers and the ghost's turned their look at 0 and the
/// look-to-steer vehicles never turned. `(rate, rate)` turns at Halo 1's
/// rate at any speed; `(0, 0)` keeps the player's, as Halo 1 does.
pub fn seat_rate_bounds(rate: f32) -> [f32; 2] {
    [rate, rate]
}

/// A seat's look test, `+0xa0` (radians): `0x000c9040` admits a rider only
/// when the angle between its aim and the way to the entry marker is
/// within this. Halo 1 has no such test ([`H1_ENTRY_RADIUS`]), so every
/// rebuilt seat holds pi, which admits any aim.
pub const SEAT_ENTRY_LOOK: &str = "entry_marker_facing_angle";

/// The index of `enter` in a Halo 1 unit mode's animation slots (the
/// graph's units `+0x40`). E: `0x0003ea70` takes slot 7 (`[+0x44] + 0xe`,
/// after a count over 7 at `0x0003eb4e`); Halo 1's unit slot names run
/// `airborne-dead`, `landing-dead`, `acc-front-back`, `acc-left-right`,
/// `acc-up-down`, `push`, `twist`, `enter` (XBE strings from `0x002051a0`).
pub const UNIT_ENTER_SLOT: usize = 7;

/// Where Halo 1's rider of the mode `label` starts its `enter` animation,
/// relative to the seat marker: the root node's translation at its first
/// frame (E: `0x0003ea70` poses the rider's model at the animation's first
/// frame, `0x000a4ce0`, and places its root on the seat marker,
/// `0x000b5b40`). `None` when `graph` has no such mode or no `enter`.
/// V, the cyborg: `G-driver enter` starts 0.32 to the ghost's right,
/// `W-driver enter` 0.38 to the warthog's left.
pub fn enter_root(graph: &h1_assets::models::h1::Graph, label: &str) -> Option<[f32; 3]> {
    let unit = graph.units.iter().find(|u| u.label.eq_ignore_ascii_case(label))?;
    let index = *unit.slots.get(UNIT_ENTER_SLOT)?;
    let anim = graph.animations.get(usize::try_from(index).ok()?)?;
    Some(anim.frames.first()?.first()?.translation)
}

/// The entry markers Halo 1's seats imply that `model` lacks: for each seat
/// whose marker the model has, and no `<marker> enter` of its own, a marker
/// `<marker> enter` at Halo 1's entry point (the seat marker's instances,
/// each moved by the marker's rotation of [`enter_root`] of the player's
/// `graph`; one for every region when they differ in nothing else), which
/// [`seat_names`] then names. A Halo 2 seat checks one entry
/// point, so the rebuilt seat checks this one: the point a rider comes
/// from, where the seat marker is inside the hull. V: the ghost's driver
/// (no `driver enter`) gets one 0.32 to its right; the warthog's, the
/// scorpion's and the banshee's seats have theirs.
pub fn entry_markers(
    model: &h1_assets::models::h1::Model,
    seats: &[h1::Seat],
    graph: &h1_assets::models::h1::Graph,
) -> Vec<h1_assets::models::h1::Marker> {
    let mut out: Vec<h1_assets::models::h1::Marker> = Vec::new();
    for s in seats {
        let Some(marker) = model.markers.iter().find(|m| m.name.eq_ignore_ascii_case(&s.marker)) else {
            continue;
        };
        let name = format!("{} enter", marker.name);
        let have = |n: &str| n.eq_ignore_ascii_case(&name);
        if model.markers.iter().any(|m| have(&m.name)) || out.iter().any(|m| have(&m.name)) {
            continue;
        }
        let Some(root) = enter_root(graph, &s.label) else {
            continue;
        };
        let mut instances: Vec<_> = marker
            .instances
            .iter()
            .map(|i| {
                let r = h1_assets::models::mode::quat_matrix(i.rotation);
                let turned: [f32; 3] =
                    std::array::from_fn(|k| (0..3).map(|j| r[k][j] * root[j]).sum());
                h1_assets::models::h1::MarkerInstance {
                    translation: std::array::from_fn(|k| i.translation[k] + turned[k]),
                    ..*i
                }
            })
            .collect();
        // Instances that differ only by region and permutation (the
        // ghost's `driver`, once per permutation) become one for every
        // region and permutation (both -1): the entry point is the same
        // whichever the vehicle shows, and the bots' and
        // `sim.interaction`'s entry reader (`bots::vehicle::read`) takes
        // a marker of several instances only when each is of this kind.
        if let Some(first) = instances.first().copied()
            && instances.iter().all(|i| {
                (i.node, i.translation, i.rotation) == (first.node, first.translation, first.rotation)
            })
        {
            instances = vec![h1_assets::models::h1::MarkerInstance {
                region: -1,
                permutation: -1,
                ..first
            }];
        }
        out.push(h1_assets::models::h1::Marker { name, instances });
    }
    out
}

/// A seat's part in its vehicle, which pairs a Halo 1 seat with a
/// counterpart seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatKind {
    Driver,
    Gunner,
    Passenger,
}

/// Halo 1's seat flags bits ([`SEAT_DRIVER`], [`SEAT_GUNNER`]) are
/// Halo 2's, so one reading serves both vehicles' seats; driver wins.
pub fn seat_kind(flags: u32) -> SeatKind {
    if flags & SEAT_DRIVER != 0 {
        SeatKind::Driver
    } else if flags & SEAT_GUNNER != 0 {
        SeatKind::Gunner
    } else {
        SeatKind::Passenger
    }
}

/// The counterpart seat Halo 1's seat `i` of `kinds` pairs with
/// ([`PAIR_SEATS`]): the `n`th counterpart seat of its kind, where `n` is
/// how many Halo 1 seats of that kind precede it; past the last such
/// seat, the last; with none of the kind, the counterpart's first.
pub fn counterpart_seat<'a>(seats: &'a [Record], kinds: &[SeatKind], i: usize) -> Option<&'a Record> {
    let kind = kinds[i];
    let n = kinds[..i].iter().filter(|k| **k == kind).count();
    let same: Vec<_> = seats
        .iter()
        .filter(|s| {
            s.bytes(SEAT_FLAGS, 4)
                .map(|b| seat_kind(u32::from_le_bytes(b.try_into().expect("four bytes"))) == kind)
                .unwrap_or(false)
        })
        .collect();
    same.get(n).or(same.last()).copied().or(seats.first())
}

/// How a Halo 1 seat pairs with a counterpart seat: by kind ([`SeatKind`])
/// and order within the kind ([`counterpart_seat`]). A turret (a vehicle
/// with no counterpart) pairs with none and holds [`TURRET_SEAT_ROLE`].
pub const PAIR_SEATS: &str = "by kind, then order";

/// An empty phantom list in the vehicle physics element (`vehi +0x2f8`,
/// stride `0x2a0`). Xbox sets every unused child pointer to `0xffff0000`.
/// Active entries point at the inline multispheres starting at `+0x60`.
pub const TURRET_PHYSICS_ROLE: &[(&str, u32)] = &[
    ("child_shape_pointer_0", 0xffff_0000),
    ("child_shape_pointer_1", 0xffff_0000),
    ("child_shape_pointer_2", 0xffff_0000),
    ("child_shape_pointer_3", 0xffff_0000),
];

/// `vehi +0x1c8`, the seats block.
pub const VEHI_SEATS: &str = "seats";
/// A seat's entry tests: `0x000c9040` admits a rider only within the
/// distance at `+0x98` and the angles at `+0x9c` and `+0xa0`, and within
/// the distance at `+0xa4` of the seat's marker; zero admits no one.
pub const SEAT_ENTRY: &[&str] = &["entry_radius", "entry_marker_cone_angle", "entry_marker_facing_angle", "maximum_relative_velocity"];
/// A seat's entry-marker facing test, `+0x9c` (radians): `0x000c9040`
/// admits a rider only when the angle between the entry marker's forward
/// (its first axis) and the direction from the rider's eye to the marker
/// is at least pi less this, so the marker must face the rider within it.
/// V: retail markers face out of the door they serve (the warthog's
/// `driver_enter` forward is (0.15, 0.85, 0.5) on the driver's side, with
/// 70 degrees); Halo 1's `driver enter` markers face the vehicle's forward,
/// (1, 0, 0), so a rider square beside the door, 90 degrees off, was refused
/// (`tests/vehicle_ground_disc.rs`). A rebuilt seat holds [`ANY_FACING`].
pub const SEAT_ENTRY_FACING: &str = "entry_marker_cone_angle";
/// [`SEAT_ENTRY_FACING`] that admits a rider from any side: pi, as every
/// retail turret seat holds ([`TURRET_SEAT_ROLE`]).
pub const ANY_FACING: f32 = std::f32::consts::PI;
/// A seat's flags ([`SEAT_DRIVER`]), `+0`.
pub const SEAT_FLAGS: &str = "flags";
/// `vehi +0x2f8`, the physics block (one element on every retail vehicle).
pub const VEHI_PHYSICS: &str = "phantom_shapes";
fn role(r: &mut Record, scope: &str, table: &[(&str, u32)]) -> Result<()> {
    crate::provenance::note_words(scope, table);
    for (path, word) in table {
        set(r, path, Val::Bytes(word.to_le_bytes().to_vec()))?;
    }
    Ok(())
}

/// One element of an object's predicted resources (`obje +0xb4`, `8`
/// each: a `u16` kind and `u16` index at `+0`, the tag's datum at `+4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predicted {
    /// A render model: kind 2, index -1 (V: every retail vehicle's `mode`).
    RenderModel(TagId),
    /// A bitmap: kind 0, index 0 (V: every retail vehicle's bitmaps).
    Bitmap(TagId),
}

impl Predicted {
    fn word(self) -> (u32, TagId) {
        match self {
            Predicted::RenderModel(t) => (0xffff_0002, t),
            Predicted::Bitmap(t) => (0, t),
        }
    }
}

/// Writes `list` as the predicted resources of the object header at `path`
/// in a record of `group`.
pub(crate) fn predicted_resources(
    group: &[u8; 4],
    r: &mut Record,
    path: &str,
    list: &[Predicted],
) -> Result<()> {
    let e = def(group)?
        .child(&format!("{path}.predicted_resources"))
        .expect("obje predicted resources");
    let mut out = Vec::new();
    for p in list {
        let (w, id) = p.word();
        let mut x = defs::default_record(e);
        set(&mut x, "type", Val::Bytes(w.to_le_bytes().to_vec()))?;
        set(&mut x, "tag", Val::Datum(defs::Target::Id(id)))?;
        out.push(x);
    }
    set(r, &format!("{path}.predicted_resources"), Val::Block(out))
}

/// `vehi +0x1f0` read from Halo 1's `vehi +0x2f4` (`u16`). V: the same
/// value on all eight pairs of a Halo 1 vehicle and its Halo 2 counterpart
/// (warthog 1, scorpion 0, ghost and wraith 4, banshee 5, pelican and
/// dropship/phantom 3, Covenant gun turret 6), so the two games share the
/// enumeration.
pub const H1_VEHICLE_TYPE: usize = 0x2f4;
/// Halo 1's `vehi +0x2f0` flags (`u32`), the low half of Halo 2's
/// `vehicle_flags` (`vehi +0x1ec`). V: the low halves are equal on five of
/// the eight pairs (warthog, scorpion, wraith, banshee, gun turret); the
/// ghost differs in bit 8, the pelican and dropship in the bits Halo 2's
/// fliers add. Halo 2's high bits retain their definition defaults.
pub const H1_VEHICLE_FLAGS: usize = 0x2f0;

/// Seat flags (`vehi +0x1c8` element `+0`) the engine's boarding code reads.
/// The enter-seat search
/// (`0x000c8bb0`) skips a seat with [`SEAT_NOT_PLAYER`] for a unit with a
/// player (`+0x13c` set) and one with [`SEAT_NOT_NON_PLAYER`] for any other
/// unit, and a seat with [`SEAT_NEEDS_DRIVER`] while the vehicle has no
/// driver (`+0x248`); `0x000c92c0` treats a seat with [`SEAT_BOARDING`] as
/// a boarding seat, entered only to take the seat its `+0x3e` names from
/// its rider. V: on 05a every retail boarding seat (`warthog_b_d`,
/// `ghost_b_l`, ...) holds [`SEAT_BOARDING`] and no other seat does; every
/// driver seat (`warthog_d`, `ghost_d`, `c_turret_ap_d`) holds
/// [`SEAT_DRIVER`], and the touch layout reads the same bit for the
/// driver (`boot::touch_glue`).
pub const SEAT_DRIVER: u32 = 1 << 2;
/// The gunner seat (V: Halo 1's `W-gunner` and every retail turret seat).
pub const SEAT_GUNNER: u32 = 1 << 3;
/// See [`SEAT_DRIVER`].
pub const SEAT_NEEDS_DRIVER: u32 = 1 << 9;
/// See [`SEAT_DRIVER`].
pub const SEAT_BOARDING: u32 = 1 << 11;
/// See [`SEAT_DRIVER`].
pub const SEAT_NOT_PLAYER: u32 = 1 << 16;
/// See [`SEAT_DRIVER`].
pub const SEAT_NOT_NON_PLAYER: u32 = 1 << 17;
/// A seat whose entry and exit open and close the vehicle. E: when a unit
/// enters a seat the engine tests the seat's flags bit 15 (`0x000d12b0`,
/// `shr edx,0Fh` at `0x000d1302`; called from the seat change at
/// `0x000ea979`, `0x000eab64`, `0x000eb1ff`) and, set, sends the vehicle
/// unit action `0x17`; on leaving (`0x000d1360`, from `0x000ea7a5`,
/// `0x000ea8ba`) action `0x18`. Through the action table at `0x004677c8`
/// those are `0x000e9370` and `0x000e9500`, which start the animation
/// state string ID `0x0700005c` or `0x0700005d` (two seven-character
/// names, D: `opening` and `closing` by length; not read off the string
/// table) on the vehicle and the objects attached to it. No other reader
/// of bit 15 of a seat's flags was found (every `vehi +0x1cc` read
/// followed by a bit 15 test). The retail ghost's driver seat holds it
/// (`0x801c`). Halo 1 has no such seat flag (it sets none above bit 10)
/// and its graphs no such state, so a rebuilt seat never takes it from
/// the role. It has nothing to do with grenades.
pub const SEAT_OPENS: u32 = 1 << 15;
/// A seat whose rider is the vehicle's gunner when a player rides it. E:
/// the rider assignment (`0x000cc810`) makes a seat's rider the gunner
/// (`+0x24c`, who fires the vehicle's weapon) when the seat holds
/// [`SEAT_GUNNER`] (`0x000cc934`), or this bit and the rider has a player
/// (`0x000cc939..0x000cc951`: `+0x13c` set). V: the retail warthog's
/// driver seat holds it (`0x48014`), so its player driver sounds the
/// horn, the warthog's one weapon. Halo 1 has no such bit: its gunner is
/// its gunner seat's rider only.
pub const SEAT_PLAYER_GUNNER: u32 = 1 << 18;
/// The seat flag bits Halo 1 holds (its seat `+0`), which a rebuilt seat
/// takes from Halo 1: Halo 1 sets none above bit 10, and on the eight
/// pairs of `tests/vehicle_rebuild_disc.rs` its bits agree with the Halo 2
/// counterpart's seat of the same label on most seats and on the driver
/// bit on every one.
pub const H1_SEAT_FLAGS: u32 = 0x7ff;

/// A rebuilt seat's flags: Halo 1's bits ([`H1_SEAT_FLAGS`]) over the
/// rest of the role's word, less the bits that would keep a rider out
/// (Halo 1 seats are neither boarding seats nor closed to players or
/// non-players), [`SEAT_OPENS`] (no Halo 1 vehicle opens for its
/// rider) and the player gunner bit ([`SEAT_PLAYER_GUNNER`]): who fires
/// is Halo 1's gunner bit alone. Through converter version 83 the
/// warthog's driver seat took that bit from the retail warthog's, and a
/// player driving the converted warthog fired its chaingun.
pub fn seat_flags(h1_flags: u32, role: u32) -> u32 {
    let closed = H1_SEAT_FLAGS
        | SEAT_BOARDING
        | SEAT_NOT_PLAYER
        | SEAT_NOT_NON_PLAYER
        | SEAT_OPENS
        | SEAT_PLAYER_GUNNER;
    (role & !closed) | (h1_flags & H1_SEAT_FLAGS)
}

/// A seat as the rebuilt vehicle writes it: Halo 2's names for Halo 1's
/// seat ([`seat_names`]) and Halo 1's flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatNames {
    /// `label`: the rider's animation mode, the name the converted biped
    /// graphs give Halo 1's seat label (`h1_assets::models::names::mode_name`, the
    /// whole label): `W-driver` is `warthog_d`, an unlisted label its
    /// lower-case, `-` to `_` form (a10's lifepod: `driver lifepod`).
    pub label: String,
    /// `seat_marker_name`, the rider's marker, as the converted model names it
    /// (Halo 1's name); empty when the model has no such marker.
    pub marker: String,
    /// `entry_marker_name`, the entry marker: `<marker> enter` when the model has
    /// one (V: Halo 2's seats hold `driver_enter` beside `driver`; Halo
    /// 1's models carry `driver enter`, `gunner enter`, `passenger
    /// enter`), else empty.
    pub enter_marker: String,
    /// `camera_marker_name`, the camera marker, empty for none.
    pub camera_marker: String,
    /// `camera_tracks`, the seat's camera track: Halo 1's first ([`camera_track`],
    /// set by the converter), `None` for none. Without one the engine falls
    /// back to the globals' default unit track, whose points reach 3.9
    /// above the camera marker and 3.7 behind it: on a vehicle the camera
    /// sits far above the hull.
    pub camera_track: Option<TagId>,
    pub camera_angles: [u32; 5],
    /// Halo 1's seat yaw and pitch rates (`h1::Seat::rates`), raw float
    /// words; each is both ends of its rate pair ([`seat_rate_bounds`]).
    pub rates: [u32; 2],
    /// Halo 1's seat flags ([`seat_flags`]).
    pub flags: u32,
}

/// `vehi` seat `+0x74`, the camera tracks (`tagref trak` each). V: one on
/// the retail warthog's and scorpion's driver seats
/// (`tests/vehicle_camera_disc.rs`); the warthog driver's camera marker
/// (`+0x60`) is empty, so its track's points are from the origin.
pub const SEAT_CAMERA_TRACKS: &str = "camera_tracks";

/// A Halo 2 camera track (`trak`) with Halo 1's control points: the
/// same layout, each point's position as it is and its orientation in
/// Halo 2's convention, the conjugate ([`h1_assets::models::h1::h2_rotation`]).
///
/// The engine places the following camera by searching the track for the
/// look pitch (E: `0x0023c980` bisects the track parameter in `[0, 1]`,
/// samples the spline at `0x0023c300` and compares the elevation of the
/// sampled orientation's forward axis, `atan2(z, |xy|)`, with the pitch).
/// The search assumes the elevation rises along the track, as on every
/// retail track (V: -90 degrees at the first point, the camera above
/// looking down, to +90 at the last). Halo 1's stored orientations run the
/// other way (+90 to -90), so taken as they are the search walked off one
/// end of the track and left the camera at its first point, 3.5 above the
/// warthog's marker and 4.7 above the scorpion's, whatever the pitch.
/// (Halo 2's `globals\default_unit_camera_track` is Halo 1's default
/// track copied value for value and runs the same wrong way.)
pub fn camera_track(t: &h1::CameraTrack) -> Result<Block> {
    let d = def(b"trak")?;
    let mut r = defs::default_record(d);
    set(&mut r, "flags", Val::Int(t.flags.into()))?;
    let pd = d.child("control_points").expect("trak control points");
    let mut out = Vec::new();
    for (position, orientation) in &t.points {
        let mut x = defs::default_record(pd);
        set(&mut x, "position", Val::floats(position))?;
        set(
            &mut x,
            "orientation",
            Val::floats(&h1_assets::models::h1::h2_rotation(*orientation)),
        )?;
        out.push(x);
    }
    set(&mut r, "control_points", Val::Block(out))?;
    built(d, &r)
}

/// The key the engine searches a camera track by: the elevation, in
/// radians, of the forward axis `(1, 0, 0)` turned by a control point's
/// orientation `q` (i, j, k, w), `atan2(z, |xy|)` (E: `0x0023c300` turns
/// the axis, `0x0023c980` takes the angle and bisects on it). Rises along
/// every retail track ([`camera_track`]).
pub fn camera_elevation(q: [f32; 4]) -> f32 {
    let [x, y, z, w] = q;
    let fx = 2.0 * (x * x + w * w) - 1.0;
    let fy = 2.0 * (w * z + x * y);
    let fz = 2.0 * (x * z - w * y);
    fz.atan2(fx.hypot(fy))
}

/// Halo 2's names for a Halo 1 seat on a model with `markers` (Halo 1's
/// marker names, which the converted model keeps as they are).
pub fn seat_names(seat: &h1::Seat, markers: &[String]) -> SeatNames {
    // The converted model keeps Halo 1's marker names as they are
    // (`h1_assets::models::mode`), so a seat names them the same way.
    // A name the model lacks is written empty: the engine's marker
    // lookup (`0x000b8d30`) takes an empty name as the object's origin
    // but fails a name it cannot find, and the seat search (`0x000c7160`)
    // then never seats a rider (V: a10's fighterbomber and the dropships
    // name a `driver` their models do not have).
    let found = |n: &str| {
        markers
            .iter()
            .find(|m| m.eq_ignore_ascii_case(n))
            .cloned()
            .unwrap_or_default()
    };
    let enter = format!("{} enter", seat.marker);
    SeatNames {
        label: h1_assets::models::names::mode_name(&seat.label),
        marker: found(&seat.marker),
        enter_marker: if markers.iter().any(|m| m.eq_ignore_ascii_case(&enter)) {
            found(&enter)
        } else {
            String::new()
        },
        camera_marker: found(&seat.camera_marker),
        camera_track: None,
        camera_angles: seat.camera_angles,
        rates: seat.rates,
        flags: seat.flags,
    }
}

/// Halo 1 seat flag bit 4, "third person camera": Halo 2 installs its
/// following (chase) camera for a rider whose seat holds the same bit
/// (E: `classify_seat`, `0x00155810`, answers bit 4 unless bit 6 is set and
/// a table test passes), and a camera focus on the vehicle's centre for a
/// driver seat (bits 2 and 4, `0x00187295`).
pub const SEAT_THIRD_PERSON: u32 = 1 << 4;

/// What a Halo 1 vehicle's seats leave to Halo 2's defaults or to nothing,
/// one line each, for the report's "no home" list (a gap logs once, never
/// silently): a marker the seat names that the converted model lacks (the
/// seat then reads the object's origin, [`seat_names`]); a third-person
/// seat holding no camera track of its own (it takes the unit's, else
/// Halo 1's default unit track); and weapons no seat fires (Halo 1's
/// weapon fires only from a seat holding the gunner bit,
/// [`SEAT_GUNNER`]).
pub fn seat_gaps(vehicle: &str, seats: &[h1::Seat], names: &[SeatNames], weapons: usize) -> Vec<String> {
    let mut out = Vec::new();
    for (i, (s, n)) in seats.iter().zip(names).enumerate() {
        for (what, wanted, got) in [
            ("seat marker", &s.marker, &n.marker),
            ("camera marker", &s.camera_marker, &n.camera_marker),
        ] {
            if !wanted.is_empty() && got.is_empty() {
                out.push(format!(
                    "vehi {vehicle}: seat {i} ({}): the {what} {wanted:?} is not on the model; the seat reads the object's origin",
                    s.label
                ));
            }
        }
        if s.flags & SEAT_THIRD_PERSON != 0 && s.camera_tracks.is_empty() {
            out.push(format!(
                "vehi {vehicle}: seat {i} ({}): third-person camera with no track of its own; the unit's, else Halo 1's default unit track",
                s.label
            ));
        }
    }
    if weapons > 0 && !seats.iter().any(|s| s.flags & SEAT_GUNNER != 0) {
        out.push(format!(
            "vehi {vehicle}: {weapons} weapons and no seat with the gunner bit: nobody fires them, as in Halo 1"
        ));
    }
    out
}

/// `vehi +0x268`, the engine gears. A type 0 or 1 vehicle holds two
/// coasting records: Halo 2's update, which runs a Halo 1 vehicle whose
/// type control is a named gap (docs/games/h1/physics.md, "Which
/// objects"), selects gear 0 or 1 (`0xef40d`) and reads its ratio
/// (`0xf152c`).
pub const VEHI_GEARS: &str = "gears";

/// A vehicle's bounding sphere from its render model: the centre of the
/// box around every vertex of every geometry (Halo 1 keeps them in model
/// space at the rest pose), the radius the farthest vertex from it.
/// `None` for a model without vertices.
///
/// Halo 1's own sphere is not used for vehicles: every Halo 1 vehicle on
/// the disc centres it on the origin (`+0x08` zero), which is where the
/// wheels or the hull touch the ground, and Halo 2 asks two things of
/// that point (E):
/// - the object's lighting (`0x000d1850`) is the lightmap where a ray
///   from 0.01 above the centre (`obj +0x30`) down 10 units meets the
///   structure (`0x000d2a50`, direction `0x004406e4` (0, 0, -10), start
///   offset `0x0045dc70` 0.001 of it); from a centre under the ground the
///   ray finds no floor and the vehicle is drawn unlit;
/// - the object's location (`0x000b8600`) is the cluster holding the
///   centre (`obj +0x40`), else the one holding the origin (`obj +0x64`);
///   with neither, the object is outside the map (`obj +4` bit 18) and the
///   player's action search (`0x00151110`, objects in the clusters around
///   the player, `0x000bb050`) never offers it.
///
/// Retail vehicles hold their centre inside the body: the warthog's 0.29
/// above an origin its wheels touch 0.02 below, the ghost's on an origin
/// 0.15 above its belly (`tests/vehicle_ground_disc.rs`).
pub fn model_sphere(model: &h1_assets::models::h1::Model) -> Option<(f32, [f32; 3])> {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    let mut any = false;
    let vertices = || model.geometries.iter().flat_map(|g| &g.parts).flat_map(|p| &p.vertices);
    for v in vertices() {
        any = true;
        for a in 0..3 {
            lo[a] = lo[a].min(v.position[a]);
            hi[a] = hi[a].max(v.position[a]);
        }
    }
    if !any {
        return None;
    }
    let centre: [f32; 3] = std::array::from_fn(|a| (lo[a] + hi[a]) / 2.0);
    let radius = vertices()
        .map(|v| (0..3).map(|a| (v.position[a] - centre[a]).powi(2)).sum::<f32>().sqrt())
        .fold(0.0, f32::max);
    Some((radius, centre))
}

/// What a rebuilt vehicle carries from Halo 1 ([`vehicle`]).
pub struct VehicleSpec<'a> {
    pub object: &'a h1::Object,
    pub source: &'a [u8],
    pub references: &'a [(String, FourCC, TagId)],
    /// The bounding sphere (radius, centre) written in place of Halo 1's
    /// ([`model_sphere`]); `None` keeps Halo 1's.
    pub bounds: Option<(f32, [f32; 3])>,
    pub hlmt: Option<TagId>,
    pub seats: &'a [SeatNames],
    pub predicted: &'a [Predicted],
    pub camera_field_of_view: f32,
    /// Halo 1's vehicle type ([`H1_VEHICLE_TYPE`]).
    pub vehicle_type: u16,
    /// Halo 1's flags ([`H1_VEHICLE_FLAGS`]); the low half is written.
    pub flags: u32,
    /// The converted weapons of Halo 1's unit weapons, in order (`unit
    /// weapons`, `+0x1c0`).
    pub weapons: &'a [TagId],
    /// Halo 1's attachments that convert ([`object_effects`]).
    pub attachments: &'a [AttachmentSpec],
    /// The object's functions, Halo 1's ([`crate::functions`]), which
    /// the attachments' primary scales name.
    pub functions: &'a [crate::functions::FunctionSpec],
    /// Halo 1's creation effect, converted.
    pub creation_effect: Option<TagId>,
}

/// Builds the vehicle from Halo 1's model and seats, with no counterpart
/// for its seats.
pub fn vehicle(v: &VehicleSpec) -> Result<Block> {
    vehicle_with_counterpart(v, None, None)
}

/// [`vehicle`] with Halo 1's model, collision, seats and markers, the
/// seats' prompts and entry speed from `counterpart`, the matching Halo 2
/// vehicle's record ([`seat_counterpart`]), and a scripted flier's flight
/// tuning (`flight`). The vehicle moves by Halo 1's physics (its `h1mv`
/// entry, docs/games/h1/physics.md): its `vehi` holds no drive, no
/// friction or hover points, and the one physics element every vehicle
/// has, as a turret's ([`TURRET_PHYSICS_ROLE`]), and Halo 1's speeds and
/// wheel circumference only for the pose ([`VEHI_POSE_WORDS`]). Halo 1's
/// physics and ground-contact data are not read here.
pub(crate) fn vehicle_with_counterpart(
    v: &VehicleSpec,
    flight: Option<[f32; 11]>,
    counterpart: Option<&Record>,
) -> Result<Block> {
    let d = def(b"vehi")?;
    let mut r = defs::default_record(d);
    let mut phantom = defs::default_record(d.child(VEHI_PHYSICS).expect("vehicle phantom"));
    role(&mut phantom, &format!("{VEHI_PHYSICS}[0]."), TURRET_PHYSICS_ROLE)?;
    set(&mut r, VEHI_PHYSICS, Val::Block(vec![phantom]))?;
    for &(path, at) in UNIT_WORDS {
        if let Some(bytes) = v.source.get(at..at + 4) {
            set(&mut r, path, Val::Bytes(bytes.to_vec()))?;
        }
    }
    pose_words(&mut r, v.source)?;
    if let Some(flight) = flight {
        scripted_flight(&mut r, flight)?;
    }
    crate::arsenal::refs(&mut r, v.references)?;
    let (obj, hlmt, predicted) = (v.object, v.hlmt, v.predicted);
    set(
        &mut r,
        "unit.camera_field_of_view",
        Val::Float(v.camera_field_of_view),
    )?;
    object_tuning(&mut r, "unit.obje", obj)?;
    set(&mut r, "unit.obje.object_type", Val::Enum(VEHICLE_TYPE))?;
    let (radius, centre) = v.bounds.unwrap_or((obj.bounding_radius, obj.bounding_offset));
    set(&mut r, "unit.obje.bounding_radius", Val::Float(radius))?;
    set(&mut r, "unit.obje.bounding_offset", Val::floats(&centre))?;
    set(
        &mut r,
        "unit.obje.model",
        Val::tag(FourCC(*b"hlmt"), hlmt.unwrap_or(TagId::NULL)),
    )?;
    set(&mut r, "vehicle_type", Val::Enum(v.vehicle_type.into()))?;
    set(
        &mut r,
        "vehicle_flags",
        Val::Int(i64::from(v.flags & 0xffff)),
    )?;
    predicted_resources(b"vehi", &mut r, "unit.obje", predicted)?;
    object_change_colors(b"vehi", &mut r, "unit.obje", &obj.change_colours)?;
    object_effects(
        b"vehi",
        &mut r,
        "unit.obje",
        v.attachments,
        v.creation_effect,
    )?;
    object_functions(b"vehi", &mut r, "unit.obje", v.functions)?;
    let wdef = d.child("unit.weapons").expect("unit weapons");
    let weapons = v
        .weapons
        .iter()
        .map(|w| {
            let mut e = defs::default_record(wdef);
            // The builder writes a reference fixup's group word itself.
            set(
                &mut e,
                "weapon",
                Val::Ref {
                    group: 0,
                    target: defs::Target::Id(*w),
                },
            )?;
            Ok(e)
        })
        .collect::<Result<Vec<_>>>()?;
    set(&mut r, "unit.weapons", Val::Block(weapons))?;
    let seat_def = d.child(VEHI_SEATS).expect("vehi seats");
    let mut out = Vec::new();
    let kinds: Vec<_> = v.seats.iter().map(|s| seat_kind(s.flags)).collect();
    let counterpart_seats: &[Record] = match counterpart.map(|d| d.at(VEHI_SEATS)) {
        Some(Some(Val::Block(b))) if !b.is_empty() => b.as_slice(),
        Some(_) => {
            return Err(Error::Invalid("the counterpart holds no seats".into()));
        }
        None => &[],
    };
    for (i, s) in v.seats.iter().enumerate() {
        let scope = format!("{VEHI_SEATS}[{i}].");
        let mut e = defs::default_record(seat_def);
        // A turret has no counterpart and holds the retail turret seat's
        // entry tests; any other seat takes its paired seat's.
        match counterpart_seat(counterpart_seats, &kinds, i) {
            None => role(&mut e, &scope, TURRET_SEAT_ROLE)?,
            Some(from) => {
                role(&mut e, &scope, SEAT_NO_REGION)?;
                for name in SEAT_PROMPT_FIELDS.iter().chain(SEAT_ENTRY_FIELDS) {
                    if let Some(val) = from.at(name) {
                        set(&mut e, name, val.clone())?;
                    }
                }
            }
        }
        // Halo 1 turns the rider's look at the seat's own rates.
        for (path, bits) in [("yaw_rate_bounds", s.rates[0]), ("pitch_rate_bounds", s.rates[1])] {
            set(&mut e, path, Val::floats(&seat_rate_bounds(f32::from_bits(bits))))?;
        }
        set(&mut e, SEAT_FLAGS, Val::Bytes(seat_flags(s.flags, 0).to_le_bytes().to_vec()))?;
        // Halo 1 admits a rider within 1.0 of the entry point, whatever it
        // looks at and however the marker faces (H1_ENTRY_RADIUS). Its
        // entry markers face the vehicle's forward, not the way a rider
        // comes from.
        for (path, value) in [
            (SEAT_ENTRY_RADIUS, H1_ENTRY_RADIUS),
            (SEAT_ENTRY_FACING, ANY_FACING),
            (SEAT_ENTRY_LOOK, ANY_FACING),
        ] {
            set(&mut e, path, Val::Bytes(value.to_bits().to_le_bytes().to_vec()))?;
        }
        for (path, bits) in ["pitch_auto_level", "pitch_range", "pitch_range+0x4", "yaw", "yaw+0x4"]
            .into_iter().zip(s.camera_angles) {
            set(&mut e, path, Val::Bytes(bits.to_le_bytes().to_vec()))?;
        }
        set(&mut e, "label", Val::text(&s.label))?;
        // V: Halo 2's seats hold the rider's marker at +8 (`driver`,
        // `gunner`), the entry marker at +0xc (`driver_enter`) and the
        // camera marker at +0x60 (`banshee_d_camera`), each a marker of the
        // vehicle's model.
        set(&mut e, "seat_marker_name", Val::text(&s.marker))?;
        set(&mut e, "entry_marker_name", Val::text(&s.enter_marker))?;
        set(&mut e, "camera_marker_name", Val::text(&s.camera_marker))?;
        if let Some(t) = s.camera_track {
            let td = seat_def.child(SEAT_CAMERA_TRACKS).expect("seat camera tracks");
            let mut x = defs::default_record(td);
            set(&mut x, "track", Val::tag(FourCC(*b"trak"), t))?;
            set(&mut e, SEAT_CAMERA_TRACKS, Val::Block(vec![x]))?;
        }
        out.push(e);
    }
    set(&mut r, VEHI_SEATS, Val::Block(out))?;
    if matches!(v.vehicle_type, 0 | 1) {
        let gear = d.child(VEHI_GEARS).expect("vehicle gear");
        let coasting = (0..2).map(|_| defs::default_record(gear)).collect();
        set(&mut r, VEHI_GEARS, Val::Block(coasting))?;
    }
    built(d, &r)
}

/// The words Halo 2's vehicle pose `f0760` divides the step's pose words
/// by (`StepEvent::Pose`, docs/games/h1/physics.md, "Outputs to animation and effects"),
/// from Halo 1's `vehi` (`source`, the tag's bytes): its maximum forward
/// and reverse speeds (`+0x2f8`, `+0x2fc`, a tick's, so times 30) as
/// Halo 2's `+1f4`, `+1f8` (a second's), and its wheel circumference
/// (`+0x310`) as Halo 2's `+20c`. Halo 1's vehicle pose `0x36500` divides
/// the same three. They drive nothing: the vehicle moves by Halo 1's step.
/// A source too short for them leaves the definition's defaults.
pub const VEHI_POSE_WORDS: &[(&str, usize, f32)] = &[
    ("maximum_forward_speed", 0x2f8, 30.0),
    ("maximum_reverse_speed", 0x2fc, 30.0),
    ("wheel_circumference", 0x310, 1.0),
];

pub(crate) fn pose_words(r: &mut Record, source: &[u8]) -> Result<()> {
    for &(field, at, scale) in VEHI_POSE_WORDS {
        if let Some(b) = source.get(at..at + 4) {
            let value = f32::from_le_bytes([b[0], b[1], b[2], b[3]]) * scale;
            set(r, field, Val::Bytes(value.to_le_bytes().to_vec()))?;
        }
    }
    Ok(())
}

/// A scripted flier's flight tuning ([`crate::scripted_props`]): its
/// recorded controls play through Halo 2's flying update, which reads
/// these eleven fields.
fn scripted_flight(r: &mut Record, flight: [f32; 11]) -> Result<()> {
    for (field, value) in [
        "maximum_forward_speed",
        "maximum_reverse_speed",
        "speed_acceleration",
        "speed_deceleration",
        "maximum_left_turn",
        "maximum_right_turn",
        "turn_rate",
        "maximum_left_slide",
        "maximum_right_slide",
        "slide_acceleration",
        "slide_deceleration",
    ]
    .into_iter()
    .zip(flight)
    {
        set(r, field, Val::Bytes(value.to_le_bytes().to_vec()))?;
    }
    Ok(())
}

/// Halo 1's vehicles and the Halo 2 vehicles whose seats theirs pair
/// with, by words in the Halo 1 path (`_` read as a space, all words must
/// appear; first row wins) and the counterpart's tag names, the first the
/// base holds. The Halo 1 vehicle keeps its model, collision, seats,
/// markers and movement; the counterpart's paired seat supplies the entry
/// prompt, the HUD, the AI's role, the built-in gunner and the entry speed
/// ([`SEAT_PROMPT_FIELDS`], [`SEAT_ENTRY_FIELDS`], [`counterpart_seat`]).
/// A vehicle no row names has none ([`seat_counterpart`]).
pub const SEAT_COUNTERPARTS: &[(&[&str], &[&str])] = &[
    (&["rwarthog"], &["objects\\vehicles\\warthog\\warthog"]),
    (&["rocket warthog"], &["objects\\vehicles\\warthog\\warthog"]),
    (&["warthog"], &["objects\\vehicles\\warthog\\warthog"]),
    (
        &["ghost"],
        &["objects\\vehicles\\ghost\\ghost_mp", "objects\\vehicles\\ghost\\ghost"],
    ),
    (
        &["scorpion"],
        &[
            "objects\\vehicles\\scorpion\\scorpion_mp",
            "objects\\vehicles\\scorpion\\scorpion",
        ],
    ),
    (
        &["banshee"],
        &["objects\\vehicles\\banshee\\banshee"],
    ),
    // V (`vehicle_rebuild_disc`): Halo 1's wraith and Halo 2's are both
    // type 4 (hover) and share the low half of their vehicle flags.
    (&["wraith"], &["objects\\vehicles\\wraith\\wraith"]),
];

/// Words in a Halo 1 vehicle's path for a prop a recorded or cutscene
/// animation moves (`scorpion_cinematic`, `banshee_oldplayback`: the
/// campaign's `SWAPS` keep them Halo 1's too). It takes no counterpart:
/// its seats hold the turret seat's words ([`TURRET_SEAT_ROLE`]).
pub const COUNTERPART_EXEMPT: &[&str] = &["cinematic", "playback"];

/// Whether `path`'s Halo 1 vehicle is a prop an animation moves
/// ([`COUNTERPART_EXEMPT`]).
pub fn counterpart_exempt(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    COUNTERPART_EXEMPT.iter().any(|w| path.contains(w))
}

/// The Halo 2 tags whose seats `path`'s Halo 1 vehicle's seats pair with.
pub fn seat_counterpart(path: &str) -> Option<&'static [&'static str]> {
    let path = path.to_ascii_lowercase().replace('_', " ");
    if counterpart_exempt(&path) {
        return None;
    }
    SEAT_COUNTERPARTS
        .iter()
        .find(|(words, _)| words.iter().all(|w| path.contains(w)))
        .map(|r| r.1)
}

/// Halo 1's retail vehicles that take a seat counterpart, by what the
/// engine reads of them: vehicle type (`vehi +0x2f4`), vehicle flags
/// (`vehi +0x2f0`) and the retail path [`seat_counterpart`] matches. A
/// name holds one row on every map it is on
/// (docs/games/h1/notes/2026-12-06-h1-physics-census.md; V, the 6 Halo PC
/// multiplayer maps: scorpion_mp, mp_warthog, rwarthog, ghost_mp,
/// banshee_mp). For a vehicle whose path names no row, a protected map's
/// made-up path above all ([`seat_counterpart_by_data`]).
pub const RETAIL_VEHICLES: &[(u16, u32, &str)] = &[
    (0, 0x8d1, "vehicles\\scorpion\\scorpion"),
    (1, 0xcd1, "vehicles\\warthog\\warthog"),
    (4, 0x29c5, "vehicles\\ghost\\ghost"),
    (4, 0x28c5, "vehicles\\wraith\\wraith"),
    (5, 0x1984, "vehicles\\banshee\\banshee"),
];

/// How [`seat_counterpart_by_data`] matched a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterpartMatch {
    /// Its type and flags are this retail vehicle's.
    Retail(&'static str),
    /// Its flags are no retail vehicle's, but one retail vehicle has its
    /// type: Halo 1's only jeep, tank or fighter.
    OnlyOfType(&'static str),
}

impl CounterpartMatch {
    /// The retail Halo 1 vehicle it matched.
    pub fn retail(self) -> &'static str {
        match self {
            Self::Retail(p) | Self::OnlyOfType(p) => p,
        }
    }
}

/// The Halo 2 tags whose seats a Halo 1 vehicle's pair with, by what it is
/// rather than its path: its type and flags against Halo 1's retail
/// vehicles ([`RETAIL_VEHICLES`]). The same type and flags as a retail
/// vehicle take that vehicle's counterpart. Flags no retail vehicle has
/// take the counterpart of the one retail vehicle of that type; a type
/// with two (the ghost and the wraith, both type 4) or none is an error
/// that names them.
pub fn seat_counterpart_by_data(
    vehicle_type: u16,
    flags: u32,
) -> std::result::Result<(&'static [&'static str], CounterpartMatch), String> {
    let counterpart = |p: &'static str| {
        seat_counterpart(p).unwrap_or_else(|| panic!("RETAIL_VEHICLES row {p} has no counterpart"))
    };
    if let Some(&(_, _, p)) =
        RETAIL_VEHICLES.iter().find(|r| r.0 == vehicle_type && r.1 == flags)
    {
        return Ok((counterpart(p), CounterpartMatch::Retail(p)));
    }
    let of_type: Vec<_> = RETAIL_VEHICLES.iter().filter(|r| r.0 == vehicle_type).collect();
    match of_type.as_slice() {
        [r] => Ok((counterpart(r.2), CounterpartMatch::OnlyOfType(r.2))),
        [] => Err(format!(
            "no Halo 2 vehicle is its seat counterpart (rebuild::SEAT_COUNTERPARTS by path, \
             rebuild::RETAIL_VEHICLES by data): no retail Halo 1 vehicle has type {vehicle_type}"
        )),
        rows => Err(format!(
            "no Halo 2 vehicle is its seat counterpart (rebuild::SEAT_COUNTERPARTS by path, \
             rebuild::RETAIL_VEHICLES by data): type {vehicle_type} flags {flags:#x} are none of {}",
            rows.iter()
                .map(|r| format!("{} ({:#x})", r.2, r.1))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// `obje +0` for machines and controls: their indices in the engine's
/// object type table (docs/formats/tags/objects.md).
pub const MACHINE_TYPE: u32 = 7;
pub const CONTROL_TYPE: u32 = 8;
/// `mach +0x11c` for a Halo 1 light fixture: Halo 2 has no `lifi` tags,
/// so a fixture is a platform, the machine type with no behaviour of its
/// own (a door runs its open timer, a gear loops its position).
pub const FIXTURE_MACHINE_TYPE: u32 = 1;
/// A device acceleration rate standing for "at once" (V: no retail
/// device holds 0 in an acceleration slot; 900 is in the power
/// acceleration slot of 143 of the disc's 149 devices and in the
/// depowered one of all 149).
pub const INSTANT_RATE: f32 = 900.0;

/// Halo 1 holds device timings as seconds, Halo 2 as rates per second
/// (`devi` in `crates/formats/tag-defs-data/defs/devi.txt`). A zero transition time is
/// a zero rate, as retail holds for devices that never move; a zero
/// acceleration time is [`INSTANT_RATE`].
pub fn device_rates(times: &[f32; 6]) -> [f32; 6] {
    std::array::from_fn(|i| {
        let t = times[i];
        if t > 0.0 {
            1.0 / t
        } else if i % 2 == 1 {
            INSTANT_RATE
        } else {
            0.0
        }
    })
}

/// A Halo 1 `mach`, `ctrl` or `lifi` written from the `mach` or `ctrl`
/// definition: the object header (type, bounds, model, predicted
/// resources), the device layer's flags, rates, delay and activation
/// radius, and the machine's type, flags, door open time, collision
/// response and elevator node (a light fixture: a platform). Sounds and
/// effects stay null (Halo 1's are `effe` tags this crate does not
/// convert). No retail template is read.
pub fn device(dev: &h1::Device, hlmt: Option<TagId>, predicted: &[Predicted]) -> Result<Block> {
    let control = dev.control.is_some();
    let group = if control { b"ctrl" } else { b"mach" };
    let d = def(group)?;
    let mut r = defs::default_record(d);
    let obj = &dev.object;
    object_tuning(&mut r, "devi.obje", obj)?;
    let ty = if control { CONTROL_TYPE } else { MACHINE_TYPE };
    set(&mut r, "devi.obje.object_type", Val::Enum(ty))?;
    set(
        &mut r,
        "devi.obje.bounding_radius",
        Val::Float(obj.bounding_radius),
    )?;
    set(
        &mut r,
        "devi.obje.bounding_offset",
        Val::floats(&obj.bounding_offset),
    )?;
    set(
        &mut r,
        "devi.obje.model",
        Val::tag(FourCC(*b"hlmt"), hlmt.unwrap_or(TagId::NULL)),
    )?;
    predicted_resources(group, &mut r, "devi.obje", predicted)?;
    object_change_colors(group, &mut r, "devi.obje", &obj.change_colours)?;
    set(&mut r, "devi.device_flags", Val::Int(dev.flags.into()))?;
    let rates = device_rates(&dev.times);
    for (name, v) in [
        "power_rate",
        "power_acceleration_rate",
        "position_rate",
        "position_acceleration_rate",
        "depowered_position_rate",
        "depowered_position_acceleration_rate",
    ]
    .iter()
    .zip(rates)
    {
        set(&mut r, &format!("devi.{name}"), Val::Float(v))?;
    }
    set(&mut r, "devi.delay_time", Val::Float(dev.delay_time))?;
    set(
        &mut r,
        "devi.activation_radius",
        Val::Float(dev.activation_radius),
    )?;
    if let Some(c) = &dev.control {
        set(&mut r, "control_type", Val::Int(c.control_type.into()))?;
        set(&mut r, "control_trigger", Val::Int(c.trigger.into()))?;
        set(&mut r, "control_value", Val::Float(c.value))?;
    } else if let Some(m) = &dev.machine {
        set(&mut r, "machine_type", Val::Enum(m.machine_type.into()))?;
        set(&mut r, "machine_flags", Val::Flags(m.flags.into()))?;
        set(&mut r, "door_open_time", Val::Float(m.door_open_time))?;
        set(
            &mut r,
            "collision_response",
            Val::Int(m.collision_response.into()),
        )?;
        set(&mut r, "elevator_node", Val::Int(m.elevator_node.into()))?;
    } else {
        set(&mut r, "machine_type", Val::Enum(FIXTURE_MACHINE_TYPE))?;
    }
    built(d, &r)
}

/// The smallest physics model Halo 2 accepts, written from the `phmo`
/// definition: one rigid body (no node, as on the disc's one-sphere
/// physics model) holding one sphere of `radius` at `centre`, of `mass`,
/// with one material. `vehicle_new` (`0x000eeb80`) refuses a vehicle whose
/// model has no physics model (`cmp [hlmt+0x24],-1` at `0x000eebcb`), so
/// `object_new` deletes it and its name stays `none`; a vehicle with no
/// solid Halo 1 collision to build one from ([`physics_model`]) gets this
/// one. A sphere this small barely touches anything.
///
/// The engine writes every shape's Havok header at load (`0x001ea9c0`:
/// the sphere's at `+0x20`, the transform's at `+0x30` with the sphere as
/// its child), so those words stay zero. The rest follows the disc's
/// one-sphere model (V): root `+8`/`+0xc` 1.0; rigid body `+0x1a` 1,
/// `+0x1e` 4, `+0x20` 1.0, `+0x28` 0.05; sphere header `+6` 0x25, `+8`
/// and `+0xc` 1.0, `+0x10` 0.99, `+0x14` the volume, `+0x18` the mass,
/// `+0x1e` 0xff; the inertia of a solid sphere (2/5 m r^2, 400 for its
/// 1000 kg and radius 1); the material's `+8` 0xffff.
pub fn sphere_physics(radius: f32, centre: [f32; 3], mass: f32, material: &str) -> Result<Block> {
    let i = 0.4 * mass * radius * radius;
    compound_sphere_physics(
        &[SphereSpec {
            centre,
            radius,
            mass,
        }],
        mass,
        MassProperties {
            centre,
            inertia: [[i, 0.0, 0.0], [0.0, i, 0.0], [0.0, 0.0, i]],
        },
        material,
    )
}

/// One source sphere attached to an object-space rigid body.
pub(crate) struct SphereSpec {
    pub centre: [f32; 3],
    pub radius: f32,
    pub mass: f32,
}

#[derive(Clone, Copy)]
pub struct MassProperties {
    pub centre: [f32; 3],
    pub inertia: [[f32; 3]; 3],
}

pub(crate) fn compound_sphere_physics(
    spheres: &[SphereSpec],
    mass: f32,
    properties: MassProperties,
    material: &str,
) -> Result<Block> {
    if spheres.is_empty() {
        return Err(Error::Invalid(
            "a sphere body has no positive-radius source mass points".into(),
        ));
    }
    let d = def(b"phmo")?;
    let mut r = defs::default_record(d);
    set(&mut r, "mass", Val::Float(mass))?;
    set(&mut r, "low_frequency_deactivation_scale", Val::Float(1.0))?;
    set(&mut r, "high_frequency_deactivation_scale", Val::Float(1.0))?;

    let extent = |axis: usize, sign: f32| {
        spheres
            .iter()
            .map(|s| sign * s.centre[axis] + s.radius)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    let (centre, radius) = if let [sphere] = spheres {
        (sphere.centre, sphere.radius)
    } else {
        let centre = std::array::from_fn(|axis| 0.5 * (extent(axis, 1.0) - extent(axis, -1.0)));
        let radius = spheres
            .iter()
            .map(|s| {
                let distance_squared: f32 = s
                    .centre
                    .iter()
                    .zip(centre)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum();
                distance_squared.sqrt() + s.radius
            })
            .fold(0.0, f32::max);
        (centre, radius)
    };
    let rb_def = d.child("rigid_bodies").expect("phmo rigid bodies");
    let mut rb = defs::default_record(rb_def);
    set(&mut rb, "node", Val::Int(-1))?;
    set(&mut rb, "bounding_sphere_offset", Val::floats(&centre))?;
    set(&mut rb, "bounding_sphere_radius", Val::Float(radius))?;
    let (motion, class) = if spheres.len() == 1 { (1, 4) } else { (2, 6) };
    set(&mut rb, "motion_type", Val::Enum(motion))?;
    set(&mut rb, "size", Val::Enum(class))?;
    set(&mut rb, "inertia_tensor_scale", Val::Float(1.0))?;
    set(&mut rb, "angular_damping", Val::Float(0.05))?;
    let shape = if spheres.len() == 1 { 0 } else { 0xe };
    set(&mut rb, "shape_type", Val::Int(shape))?;
    set(&mut rb, "shape_index", Val::Int(0))?;
    set(&mut rb, "mass", Val::Float(mass))?;
    set(&mut rb, "center_of_mass", Val::floats(&properties.centre))?;
    for (field, row) in ["inertia_tensor_x", "inertia_tensor_y", "inertia_tensor_z"]
        .into_iter()
        .zip(properties.inertia)
    {
        set(&mut rb, field, Val::floats(&row))?;
    }
    set(&mut r, "rigid_bodies", Val::Block(vec![rb]))?;

    let mat_def = d.child("materials").expect("phmo materials");
    let mut m = defs::default_record(mat_def);
    set(&mut m, "name", Val::text(material))?;
    set(&mut m, "global_material_name", Val::text(material))?;
    set(&mut m, "phantom_type", Val::Int(-1))?;
    set(&mut r, "materials", Val::Block(vec![m]))?;

    let sphere_def = d.child("spheres").expect("phmo spheres");
    let mut records = Vec::with_capacity(spheres.len());
    for &SphereSpec {
        centre,
        radius,
        mass,
    } in spheres
    {
        let mut s = defs::default_record(sphere_def);
        let volume = 4.0 / 3.0 * std::f32::consts::PI * radius * radius * radius;
        set(&mut s, "header.name", Val::text("sphere"))?;
        set(&mut s, "header.material", Val::Int(0))?;
        set(&mut s, "header.flags", Val::Flags(0x25))?;
        set(&mut s, "header.relative_mass_scale", Val::Float(1.0))?;
        set(&mut s, "header.friction", Val::Float(1.0))?;
        set(&mut s, "header.restitution", Val::Float(0.99))?;
        set(&mut s, "header.volume", Val::Float(volume))?;
        set(&mut s, "header.mass", Val::Float(mass))?;
        set(&mut s, "header.phantom_type_index", Val::Int(-1))?;
        set(&mut s, "reference_count", Val::Int(0x80))?;
        set(&mut s, "radius", Val::Float(radius))?;
        set(&mut s, "rotation_x", Val::floats(&[1.0, 0.0, 0.0]))?;
        set(&mut s, "rotation_y", Val::floats(&[0.0, 1.0, 0.0]))?;
        set(&mut s, "rotation_z", Val::floats(&[0.0, 0.0, 1.0]))?;
        set(&mut s, "translation", Val::floats(&centre))?;
        records.push(s);
    }
    set(&mut r, "spheres", Val::Block(records))?;

    if spheres.len() > 1 {
        let list_def = d.child("lists").expect("phmo lists");
        let mut list = defs::default_record(list_def);
        set(&mut list, "count", Val::Int(0x80))?;
        set(&mut list, "child_count", Val::Int(spheres.len() as i64))?;
        for i in 0..4 {
            set(&mut list, &format!("inline_child_type_{i}"), Val::Int(0))?;
            let index = if spheres.len() <= 4 && i < spheres.len() {
                i
            } else {
                0xffff
            };
            set(
                &mut list,
                &format!("inline_child_index_{i}"),
                Val::Int(index as i64),
            )?;
        }
        set(
            &mut list,
            "child_capacity",
            Val::Int(0x8000_0000 | spheres.len().max(4) as i64),
        )?;
        if spheres.len() > 4 {
            let child_def = d.child("list_children").expect("phmo list children");
            let mut children = Vec::with_capacity(spheres.len());
            for i in 0..spheres.len() {
                let mut child = defs::default_record(child_def);
                set(&mut child, "shape_type", Val::Int(0))?;
                set(&mut child, "shape_index", Val::Int(i as i64))?;
                children.push(child);
            }
            set(&mut r, "list_children", Val::Block(children))?;
        }
        set(&mut r, "lists", Val::Block(vec![list]))?;
    }

    let region_def = d.child("regions").expect("phmo regions");
    let perm_def = d.child("regions.permutations").expect("phmo permutations");
    let body_def = d
        .child("regions.permutations.rigid_bodies")
        .expect("phmo permutation bodies");
    let mut body = defs::default_record(body_def);
    set(&mut body, "rigid_body", Val::Int(0))?;
    let mut perm = defs::default_record(perm_def);
    set(&mut perm, "name", Val::text("default"))?;
    set(&mut perm, "rigid_bodies", Val::Block(vec![body]))?;
    let mut region = defs::default_record(region_def);
    set(&mut region, "name", Val::text("default"))?;
    set(&mut region, "permutations", Val::Block(vec![perm]))?;
    set(&mut r, "regions", Val::Block(vec![region]))?;
    built(d, &r)
}

/// One rigid body of a built physics model: the node it rides (`-1` the
/// object itself), its convex pieces in that node's space, and its mass.
#[derive(Clone, Debug)]
pub struct Body {
    pub node: i16,
    pub pieces: Vec<crate::physics::Hull>,
    pub mass: f32,
}

/// A physics model node: name and its parent, next sibling and first
/// child (`-1` none), as the model's own nodes.
#[derive(Clone, Debug)]
pub struct PhysNode {
    pub name: String,
    pub parent: i16,
    pub next_sibling: i16,
    pub first_child: i16,
}

/// The words of a built rigid body the engine reads to add it to the
/// Havok world (docs/formats/tags/collision.md, "Rigid bodies").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyWords {
    /// `+0x18`. Bit 1 puts the body on collision layer 2, which collides
    /// with layers 0 to 2 only (E: `0x001d5bf0` passes it to
    /// `0x001d70d0`, which takes layer 2 over the default; the layer pairs
    /// are disabled at `0x001c302d`). Bit 0 is read at `0x001d5d81`; its
    /// effect is not established.
    pub flags: u16,
    /// `+0x1a`, the motion: 0 to 5 are Havok motions 2 to 7 (E: the table
    /// at `0x001d5bd4`); 2 is box inertia.
    pub motion: u16,
    /// `+0x1e`, the body's size class: V, every rigid
    /// body of every `phmo` on coagulation, beavercreek and
    /// 05a_deltaapproach, it rises with the body's bounding sphere radius
    /// (`+0x14`): 3 from 0.30 to 0.70, 4 from 0.73 to 1.23, 5 from 1.39 to
    /// 1.96, 6 from 2.13 (1 and 2 overlap below 0.48). E: `0x001d5ec0`
    /// takes the largest over an object's bodies (`0x001d63fd`) and
    /// `0x001d69d0` picks a creature's collision layer by it (`0x001d6a32`:
    /// up to 1 layer 4, 5 and over layer 5, else 3).
    pub word_1e: u16,
}

/// `+0x1a`: motion 5, Havok's fixed motion (7; E the table at
/// `0x001d5bd4`). A fixed body does not move.
pub const FIXED_MOTION: u16 = 5;

/// The size class (`+0x1e`) of a body whose bounding sphere has `radius`
/// world units, by the retail bands ([`BodyWords::word_1e`]), each band
/// reaching to the next.
pub fn size_class(radius: f32) -> u16 {
    if radius < 0.72 {
        3
    } else if radius < 1.3 {
        4
    } else if radius < 2.0 {
        5
    } else {
        6
    }
}

/// The words of a fixed body (no flag, [`FIXED_MOTION`]) whose bounding
/// sphere has `radius`: a block-out piece's and a static crate's.
pub fn fixed_body(radius: f32) -> BodyWords {
    BodyWords { flags: 0, motion: FIXED_MOTION, word_1e: size_class(radius) }
}

/// A built device's body words (V: the disc's polyhedron physics models,
/// `high_small_door`, `ghost`, `pelican`).
pub const DEVICE_BODY: BodyWords = BodyWords {
    flags: 0,
    motion: 2,
    word_1e: 5,
};
/// A built biped's body words. V: every rigid body of every retail biped
/// physics model on the base holds motion 2 and `+0x1e` 1, and every body
/// of the Chief's and the Covenant's (`masterchief`, `elite`, `brute`,
/// `hunter`, `jackal`, `bugger`) flags 3 (`tests/unit_rebuild_disc.rs`,
/// `tests/biped_physics_disc.rs`). Without bit 1 a living biped's bodies
/// sit on layer 1 when fixed or 9 or 11 when keyframed (E: `0x001d69d0`
/// and the table at `0x001d6ab0`), which collide with most other layers.
pub const BIPED_BODY: BodyWords = BodyWords {
    flags: 3,
    motion: 2,
    word_1e: 1,
};

/// The global material every built piece names, with the index retail
/// shapes of that material hold at header `+6` (V: the disc's
/// `high_small_door`; the index's table is not established).
pub const PIECE_MATERIAL: (&str, u16) = ("hard_metal_thick_cov", 76);

/// A physics model of convex pieces, written from the `phmo` definition:
/// one rigid body per [`Body`], its shape a polyhedron when it has one
/// piece and a list of polyhedra otherwise; `nodes` (the model's own, so
/// a body's node index means the same node in both) written when any body
/// names one. Each body's mass spreads over its pieces by volume; its
/// centre of mass and inertia are the pieces' (crate::physics).
///
/// The layout follows the disc's polyhedron physics models (V, the
/// `high_small_door`, `ghost` and `pelican` physics models):
/// - a polyhedron of up to 12 corners keeps them inline at `+0x60` as
///   up to three groups of four transposed points (capacity `0x80000003`);
///   a bigger one takes its groups from the root `four_vectors` block, in
///   polyhedron order, with the group count in the capacity. A group's
///   unused lanes repeat its last corner. Planes always come from the
///   root `plane_equations` block, in order; `+0xfc` holds the plane count
///   with bit 31 set.
/// - shape header: `+8` 1.0, `+0xc` 0.9, `+0x10` 0.6, `+0x14` the piece's
///   volume, `+0x18` its mass, `+0x1e` 0xff; `+0x26` 0x80.
/// - a list of up to four children keeps them inline (capacity
///   `0x80000004`, unused slots type 0 index 0xffff); a longer one takes
///   them from the root `list_children` block, capacity `0x80000000 | n`.
///   `+6` 0x80.
/// - rigid body `+0x18`, `+0x1a` and `+0x1e` as `words` ([`DEVICE_BODY`],
///   [`BIPED_BODY`]), `+0x20` 1.0, `+0x28` 0.05.
/// - node `+4` flags (0), `+6` parent, `+8` next sibling, `+0xa` first
///   child, each `-1` none.
///
/// Every runtime word (shape vtables and pointers) stays zero: the engine
/// writes them at load (`0x001ea9c0`).
pub fn physics_model(
    bodies: &[Body],
    nodes: &[PhysNode],
    words: BodyWords,
    joints: &[crate::ragdoll::Constraint],
) -> Result<Block> {
    physics_model_with_mass(bodies, nodes, words, joints, None)
}

pub(crate) fn physics_model_with_mass(
    bodies: &[Body],
    nodes: &[PhysNode],
    words: BodyWords,
    joints: &[crate::ragdoll::Constraint],
    source: Option<MassProperties>,
) -> Result<Block> {
    physics_model_phantoms(bodies, nodes, words, joints, source, &Phantoms::default())
}

/// [`physics_model`] with the push volumes of `phantoms` after the solid
/// bodies (docs/games/h3/objects.md, "Man cannons and lifts"). A model
/// may hold no solid body when it has a phantom.
pub fn physics_model_phantoms(
    bodies: &[Body],
    nodes: &[PhysNode],
    words: BodyWords,
    joints: &[crate::ragdoll::Constraint],
    source: Option<MassProperties>,
    phantoms: &Phantoms,
) -> Result<Block> {
    debug_assert!(source.is_none() || bodies.len() == 1);
    let d = def(b"phmo")?;
    let mut r = defs::default_record(d);
    let child = |p: &str| {
        d.child(p)
            .ok_or_else(|| Error::Invalid(format!("phmo {p}")))
    };
    let (mat_name, mat_index) = PIECE_MATERIAL;
    let total: f32 = bodies.iter().map(|b| b.mass).sum();
    set(&mut r, "mass", Val::Float(total))?;
    set(&mut r, "low_frequency_deactivation_scale", Val::Float(1.0))?;
    set(&mut r, "high_frequency_deactivation_scale", Val::Float(1.0))?;

    let mut m = defs::default_record(child("materials")?);
    set(&mut m, "name", Val::text(mat_name))?;
    set(&mut m, "global_material_name", Val::text(mat_name))?;
    // With phantom types in the model, an index of 0 would make the solid
    // pieces push: they name none.
    if !phantoms.types.is_empty() {
        set(&mut m, "phantom_type", Val::Int(-1))?;
    }
    let mut materials = vec![m];

    let poly_def = child("polyhedra")?;
    let fv_def = child("four_vectors")?;
    let plane_def = child("plane_equations")?;
    let list_def = child("lists")?;
    let lc_def = child("list_children")?;
    let rb_def = child("rigid_bodies")?;
    let (mut polys, mut fvs, mut planes, mut lists, mut lcs, mut rbs) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    for body in bodies {
        let volume: f32 = body.pieces.iter().map(|p| p.volume).sum();
        if body.pieces.is_empty() || volume <= 0.0 {
            return Err(Error::Invalid("a physics body with no volume".into()));
        }
        let density = body.mass / volume;
        let first = polys.len();
        for piece in &body.pieces {
            polys.push(polyhedron_record(
                (poly_def, fv_def, plane_def),
                piece,
                (0, mat_index),
                piece.volume * density,
                u8::MAX,
                (&mut fvs, &mut planes),
            )?);
        }
        let (shape_type, shape_index) = if body.pieces.len() == 1 {
            (4, first)
        } else {
            let l = polyhedron_list((list_def, lc_def), first, body.pieces.len(), &mut lcs)?;
            lists.push(l);
            (0xe, lists.len() - 1)
        };
        let (mass, com, inertia) = crate::physics::mass_properties(&body.pieces, density);
        let (com, inertia) = source.map_or((com, inertia), |s| (s.centre, s.inertia));
        let all: Vec<[f32; 3]> = body
            .pieces
            .iter()
            .flat_map(|p| p.vertices.iter().copied())
            .collect();
        let (centre, _) = crate::physics::aabb(&all);
        let radius = all
            .iter()
            .map(|v| {
                ((v[0] - centre[0]).powi(2)
                    + (v[1] - centre[1]).powi(2)
                    + (v[2] - centre[2]).powi(2))
                .sqrt()
            })
            .fold(0.0f32, f32::max);
        let mut rb = defs::default_record(rb_def);
        set(&mut rb, "node", Val::Int(body.node.into()))?;
        set(&mut rb, "bounding_sphere_offset", Val::floats(&centre))?;
        set(&mut rb, "bounding_sphere_radius", Val::Float(radius))?;
        set(&mut rb, "flags", Val::Flags(words.flags.into()))?;
        set(&mut rb, "motion_type", Val::Enum(words.motion.into()))?;
        set(&mut rb, "size", Val::Enum(words.word_1e.into()))?;
        set(&mut rb, "inertia_tensor_scale", Val::Float(1.0))?;
        set(&mut rb, "angular_damping", Val::Float(0.05))?;
        set(&mut rb, "shape_type", Val::Int(shape_type))?;
        set(&mut rb, "shape_index", Val::Int(shape_index as i64))?;
        set(&mut rb, "mass", Val::Float(mass))?;
        set(&mut rb, "center_of_mass", Val::floats(&com))?;
        set(&mut rb, "inertia_tensor_x", Val::floats(&inertia[0]))?;
        set(&mut rb, "inertia_tensor_y", Val::floats(&inertia[1]))?;
        set(&mut rb, "inertia_tensor_z", Val::floats(&inertia[2]))?;
        rbs.push(rb);
    }
    let mut type6 = Vec::new();
    let mut phantom_materials: Vec<usize> = Vec::new();
    for pb in &phantoms.bodies {
        if pb.pieces.is_empty() || pb.phantom_type >= phantoms.types.len() {
            return Err(Error::Invalid("a phantom with no piece or no type".into()));
        }
        let material = match phantom_materials.iter().position(|t| *t == pb.phantom_type) {
            Some(k) => k + 1,
            None => {
                let mut m = defs::default_record(child("materials")?);
                set(&mut m, "name", Val::text(&format!("phantom_{}", pb.phantom_type)))?;
                set(&mut m, "global_material_name", Val::text(mat_name))?;
                set(&mut m, "phantom_type", Val::Int(pb.phantom_type as i64))?;
                materials.push(m);
                phantom_materials.push(pb.phantom_type);
                phantom_materials.len()
            }
        };
        let wrapper = u8::try_from(type6.len())
            .ok()
            .filter(|&index| index != u8::MAX)
            .ok_or_else(|| Error::Invalid("a phantom wrapper index cannot fit the shape header".into()))?;
        let first = polys.len();
        for piece in &pb.pieces {
            polys.push(polyhedron_record(
                (poly_def, fv_def, plane_def),
                piece,
                (material as i64, mat_index),
                0.0,
                wrapper,
                (&mut fvs, &mut planes),
            )?);
        }
        let (child_type, child_index) = if pb.pieces.len() == 1 {
            (4, first)
        } else {
            lists.push(polyhedron_list((list_def, lc_def), first, pb.pieces.len(), &mut lcs)?);
            (0xe, lists.len() - 1)
        };
        let mut t = defs::default_record(child("type6_shapes")?);
        set(&mut t, "child_shape_type", Val::Int(child_type))?;
        set(&mut t, "child_shape_index", Val::Int(child_index as i64))?;
        // The enter callback takes its key from the wrapper (+0x1c).
        // The contact stores a byte that 0x1d259c sign-extends before
        // indexing materials. Slot zero belongs to the solid body.
        let key = i8::try_from(material)
            .map_err(|_| Error::Invalid(format!("phantom material {material} exceeds the signed callback key range")))?;
        set(&mut t, "material_key", Val::Int(key.into()))?;
        type6.push(t);
        let all: Vec<[f32; 3]> = pb.pieces.iter().flat_map(|p| p.vertices.iter().copied()).collect();
        let (centre, _) = crate::physics::aabb(&all);
        let radius = crate::physics::bounding_radius(&pb.pieces);
        let fixed = fixed_body(radius);
        let mut rb = defs::default_record(rb_def);
        set(&mut rb, "node", Val::Int(pb.node.into()))?;
        set(&mut rb, "bounding_sphere_offset", Val::floats(&centre))?;
        set(&mut rb, "bounding_sphere_radius", Val::Float(radius))?;
        set(&mut rb, "flags", Val::Flags(fixed.flags.into()))?;
        set(&mut rb, "motion_type", Val::Enum(fixed.motion.into()))?;
        set(&mut rb, "size", Val::Enum(fixed.word_1e.into()))?;
        set(&mut rb, "inertia_tensor_scale", Val::Float(1.0))?;
        set(&mut rb, "angular_damping", Val::Float(0.05))?;
        set(&mut rb, "shape_type", Val::Int(6))?;
        set(&mut rb, "shape_index", Val::Int(type6.len() as i64 - 1))?;
        // The Xbox component builder tests rigid_body +0x8e bit 0 for
        // phantom work (0x1d5fa8, 0x1d6364). The wrapper alone only
        // registers contacts. The solid bodies above keep this bit clear.
        set(&mut rb, "runtime_flags", Val::Flags(1))?;
        set(&mut rb, "center_of_mass", Val::floats(&centre))?;
        rbs.push(rb);
    }
    let body_count = rbs.len();
    if !phantoms.types.is_empty() {
        let def = child("phantom_types")?;
        let mut types = Vec::new();
        for t in &phantoms.types {
            let mut e = defs::default_record(def);
            set(&mut e, "flags", Val::Flags(t.flags))?;
            set(&mut e, "minimum_size", Val::Enum(t.sizes[0].into()))?;
            set(&mut e, "maximum_size", Val::Enum(t.sizes[1].into()))?;
            if !t.marker.is_empty() {
                set(&mut e, "marker_name", Val::text(&t.marker))?;
            }
            if !t.alignment_marker.is_empty() {
                set(&mut e, "alignment_marker_name", Val::text(&t.alignment_marker))?;
            }
            for (name, v) in [
                ("hookes_law_e", t.hookes_law_e),
                ("linear_dead_radius", t.linear_dead_radius),
                ("center_acceleration", t.center.0),
                ("center_max_velocity", t.center.1),
                ("axis_acceleration", t.axis.0),
                ("axis_max_velocity", t.axis.1),
                ("direction_acceleration", t.direction.0),
                ("direction_max_velocity", t.direction.1),
            ] {
                set(&mut e, name, Val::Float(v))?;
            }
            for (name, v) in ["alignment_hookes_law_e", "alignment_acceleration", "alignment_maximum_velocity"].into_iter().zip(t.alignment) {
                set(&mut e, name, Val::Float(v))?;
            }
            types.push(e);
        }
        set(&mut r, "phantom_types", Val::Block(types))?;
        set(&mut r, "type6_shapes", Val::Block(type6))?;
    }
    set(&mut r, "materials", Val::Block(materials))?;
    set(&mut r, "rigid_bodies", Val::Block(rbs))?;
    set(&mut r, "polyhedra", Val::Block(polys))?;
    set(&mut r, "four_vectors", Val::Block(fvs))?;
    set(&mut r, "plane_equations", Val::Block(planes))?;
    set(&mut r, "lists", Val::Block(lists))?;
    set(&mut r, "list_children", Val::Block(lcs))?;

    let body_def = child("regions.permutations.rigid_bodies")?;
    let members = (0..body_count)
        .map(|i| {
            let mut b = defs::default_record(body_def);
            set(&mut b, "rigid_body", Val::Int(i as i64))?;
            Ok(b)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut perm = defs::default_record(child("regions.permutations")?);
    set(&mut perm, "name", Val::text("default"))?;
    set(&mut perm, "rigid_bodies", Val::Block(members))?;
    let mut region = defs::default_record(child("regions")?);
    set(&mut region, "name", Val::text("default"))?;
    set(&mut region, "permutations", Val::Block(vec![perm]))?;
    set(&mut r, "regions", Val::Block(vec![region]))?;

    if bodies.iter().any(|b| b.node >= 0) || phantoms.bodies.iter().any(|b| b.node >= 0) {
        let node_def = child("nodes")?;
        let ns = nodes
            .iter()
            .map(|n| {
                let mut e = defs::default_record(node_def);
                set(&mut e, "name", Val::text(&n.name))?;
                set(&mut e, "flags", Val::Int(0))?;
                set(&mut e, "parent", Val::Int(n.parent.into()))?;
                set(&mut e, "next_sibling", Val::Int(n.next_sibling.into()))?;
                set(&mut e, "first_child", Val::Int(n.first_child.into()))?;
                Ok(e)
            })
            .collect::<Result<Vec<_>>>()?;
        set(&mut r, "nodes", Val::Block(ns))?;
    }
    ragdoll(d, &mut r, joints)?;
    built(d, &r)
}

/// A phantom type of a built physics model: what a push volume does to
/// what enters it. The terms are Halo 2's `phantom_types` element
/// (docs/formats/tags/collision.md, "Phantom types").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhantomType {
    /// `+0`, Halo 2's flag bits.
    pub flags: u32,
    /// `+4`, `+5`: the least and greatest object size it moves.
    pub sizes: [u8; 2],
    /// `+8`, `+0xc`: marker names ("" none).
    pub marker: String,
    pub alignment_marker: String,
    /// `+0x18`.
    pub hookes_law_e: f32,
    /// `+0x1c`.
    pub linear_dead_radius: f32,
    /// Acceleration and greatest velocity: towards the centre (`+0x20`,
    /// `+0x24`), the axis (`+0x28`, `+0x2c`), along the direction
    /// (`+0x30`, `+0x34`).
    pub center: (f32, f32),
    pub axis: (f32, f32),
    pub direction: (f32, f32),
    /// `+0x54`, `+0x58`, `+0x5c`: the alignment's Hooke term, acceleration
    /// and greatest velocity.
    pub alignment: [f32; 3],
}

/// One push volume: convex pieces in `node`'s space, of phantom type
/// `phantom_type` (an index into [`Phantoms::types`]).
#[derive(Clone, Debug)]
pub struct PhantomBody {
    pub node: i16,
    pub pieces: Vec<crate::physics::Hull>,
    pub phantom_type: usize,
}

/// The push volumes of a physics model ([`physics_model_phantoms`]).
#[derive(Clone, Debug, Default)]
pub struct Phantoms {
    pub types: Vec<PhantomType>,
    pub bodies: Vec<PhantomBody>,
}

/// A list of the `n` polyhedra from index `first` (up to four inline, else
/// in the root `list_children` block, appended to `lcs`).
fn polyhedron_list(
    (list_def, lc_def): (&StructDef, &StructDef),
    first: usize,
    n: usize,
    lcs: &mut Vec<Record>,
) -> Result<Record> {
    let mut l = defs::default_record(list_def);
    set(&mut l, "count", Val::Int(0x80))?;
    set(&mut l, "child_count", Val::Int(n as i64))?;
    for k in 0..4 {
        set(&mut l, &format!("inline_child_type_{k}"), Val::Int(0))?;
        set(&mut l, &format!("inline_child_index_{k}"), Val::Int(0xffff))?;
    }
    if n <= 4 {
        set(&mut l, "child_capacity", Val::Int(0x8000_0004))?;
        for k in 0..n {
            set(&mut l, &format!("inline_child_type_{k}"), Val::Int(4))?;
            set(&mut l, &format!("inline_child_index_{k}"), Val::Int((first + k) as i64))?;
        }
    } else {
        set(&mut l, "child_capacity", Val::Int(0x8000_0000 | n as i64))?;
        for k in 0..n {
            let mut c = defs::default_record(lc_def);
            set(&mut c, "shape_type", Val::Int(4))?;
            set(&mut c, "shape_index", Val::Int((first + k) as i64))?;
            lcs.push(c);
        }
    }
    Ok(l)
}

/// One polyhedron record of a physics model for `piece`: its corners as
/// four-vector groups (inline up to three, else appended to `fvs`), its
/// planes appended to `planes`, the shape header's material (`material`,
/// header `+4`; `header_6`, `+6`), mass and phantom wrapper index (`+0x1e`, 0xff for
/// none, as every retail solid shape holds 0xff there). The layout is
/// [`physics_model`]'s.
fn polyhedron_record(
    (poly_def, fv_def, plane_def): (&StructDef, &StructDef, &StructDef),
    piece: &crate::physics::Hull,
    (material, header_6): (i64, u16),
    mass: f32,
    phantom: u8,
    (fvs, planes): (&mut Vec<Record>, &mut Vec<Record>),
) -> Result<Record> {
    let mut p = defs::default_record(poly_def);
    set(&mut p, "header.name", Val::text("piece"))?;
    set(&mut p, "header.material", Val::Int(material))?;
    set(&mut p, "header.flags", Val::Flags(header_6.into()))?;
    set(&mut p, "header.relative_mass_scale", Val::Float(1.0))?;
    set(&mut p, "header.friction", Val::Float(0.9))?;
    set(&mut p, "header.restitution", Val::Float(0.6))?;
    set(&mut p, "header.volume", Val::Float(piece.volume))?;
    set(&mut p, "header.mass", Val::Float(mass))?;
    set(&mut p, "header.phantom_type_index", Val::Int((phantom as i8).into()))?;
    set(&mut p, "reference_count", Val::Int(0x80))?;
    let (centre, half) = piece.aabb();
    set(&mut p, "aabb_half_extents", Val::floats(&half))?;
    set(&mut p, "aabb_center", Val::floats(&centre))?;
    let groups: Vec<[[f32; 4]; 3]> = piece
        .vertices
        .chunks(4)
        .map(|g| std::array::from_fn(|a| std::array::from_fn(|k| g.get(k).unwrap_or(&g[g.len() - 1])[a])))
        .collect();
    set(&mut p, "four_vector_count", Val::Int(groups.len() as i64))?;
    if groups.len() <= 3 {
        set(&mut p, "four_vector_capacity", Val::Int(0x8000_0003))?;
        for (g, xyz) in groups.iter().enumerate() {
            for (a, axis) in ["x", "y", "z"].iter().enumerate() {
                set(&mut p, &format!("inline_{axis}_{g}"), Val::floats(&xyz[a]))?;
            }
        }
    } else {
        set(&mut p, "four_vector_capacity", Val::Int(0x8000_0000 | groups.len() as i64))?;
        for xyz in &groups {
            let mut e = defs::default_record(fv_def);
            set(&mut e, "x", Val::floats(&xyz[0]))?;
            set(&mut e, "y", Val::floats(&xyz[1]))?;
            set(&mut e, "z", Val::floats(&xyz[2]))?;
            fvs.push(e);
        }
    }
    set(&mut p, "vertex_count", Val::Int(piece.vertices.len() as i64))?;
    set(&mut p, "plane_count", Val::Int(piece.planes.len() as i64))?;
    set(&mut p, "plane_equations_capacity", Val::Int(0x8000_0000 | piece.planes.len() as i64))?;
    for pl in &piece.planes {
        let mut e = defs::default_record(plane_def);
        set(&mut e, "normal", Val::floats(&pl[..3]))?;
        set(&mut e, "w", Val::Float(pl[3]))?;
        planes.push(e);
    }
    Ok(p)
}

/// The friction every built ragdoll edge carries (`node_edges` constraint
/// `+8`, which the engine uses in place of the constraint's own when not
/// zero, E `0x001d796f`). V: 0.25 on every edge of the retail Chief's and
/// Elite's ragdolls.
pub const JOINT_FRICTION: f32 = 0.25;

/// Writes `joints` into `r`: each a ragdoll or limited-hinge constraint
/// (constraint types 2 and 1, E `0x001eb1b0`) with its own node edge
/// naming it, as retail's ragdolls are laid out (V: one edge per
/// constraint, the edge's nodes the constraint's, `+0x70` the edge).
fn ragdoll(d: &StructDef, r: &mut Record, joints: &[crate::ragdoll::Constraint]) -> Result<()> {
    use crate::ragdoll::{Frame, Joint};
    if joints.is_empty() {
        return Ok(());
    }
    let child = |p: &str| {
        d.child(p)
            .ok_or_else(|| Error::Invalid(format!("phmo {p}")))
    };
    let (rag_def, hinge_def) = (child("ragdoll_constraints")?, child("limited_hinge_constraints")?);
    let (edge_def, ref_def) = (child("node_edges")?, child("node_edges.constraints")?);
    let frame = |e: &mut Record, at: &str, f: &Frame| -> Result<()> {
        set(e, &format!("header.{at}.scale"), Val::Float(1.0))?;
        set(e, &format!("header.{at}.forward"), Val::floats(&f.forward))?;
        set(e, &format!("header.{at}.left"), Val::floats(&f.left))?;
        set(e, &format!("header.{at}.up"), Val::floats(&f.up))?;
        set(e, &format!("header.{at}.position"), Val::floats(&f.position))
    };
    let (mut rags, mut hinges, mut edges) = (vec![], vec![], vec![]);
    for c in joints {
        let (kind, def, list) = match c.joint {
            Joint::Ragdoll { .. } => (2, rag_def, &mut rags),
            Joint::Hinge { .. } => (1, hinge_def, &mut hinges),
        };
        let mut e = defs::default_record(def);
        set(&mut e, "header.name", Val::text(&format!("{:?}", c.class).to_lowercase()))?;
        set(&mut e, "header.node_a", Val::Int(c.node_a.into()))?;
        set(&mut e, "header.node_b", Val::Int(c.node_b.into()))?;
        frame(&mut e, "frame_a", &c.frame_a)?;
        frame(&mut e, "frame_b", &c.frame_b)?;
        set(&mut e, "header.edge", Val::Int(edges.len() as i64))?;
        match c.joint {
            Joint::Ragdoll { twist, cone, plane } => {
                set(&mut e, "min_twist", Val::Float(twist.0))?;
                set(&mut e, "max_twist", Val::Float(twist.1))?;
                set(&mut e, "min_cone", Val::Float(-cone))?;
                set(&mut e, "max_cone", Val::Float(cone))?;
                set(&mut e, "min_plane", Val::Float(plane.0))?;
                set(&mut e, "max_plane", Val::Float(plane.1))?;
            }
            Joint::Hinge { min, max } => {
                set(&mut e, "min_angle", Val::Float(min))?;
                set(&mut e, "max_angle", Val::Float(max))?;
            }
        }
        let mut cref = defs::default_record(ref_def);
        set(&mut cref, "constraint_type", Val::Int(kind))?;
        set(&mut cref, "constraint_index", Val::Int(list.len() as i64))?;
        set(&mut cref, "friction", Val::Float(JOINT_FRICTION))?;
        let mut edge = defs::default_record(edge_def);
        set(&mut edge, "node_a", Val::Int(c.node_a.into()))?;
        set(&mut edge, "node_b", Val::Int(c.node_b.into()))?;
        set(&mut edge, "constraints", Val::Block(vec![cref]))?;
        edges.push(edge);
        list.push(e);
    }
    set(r, "ragdoll_constraints", Val::Block(rags))?;
    set(r, "limited_hinge_constraints", Val::Block(hinges))?;
    set(r, "node_edges", Val::Block(edges))
}

/// `obje +0` for bipeds (docs/formats/tags/objects.md).
pub const BIPED_TYPE: u32 = 0;

/// Shared unit tuning. The two sequences at +0x220 and +0x264 are
/// contiguous on both discs (cyborg, crewman, marine, elite and grunt).
pub const UNIT_WORDS: &[(&str, usize)] = &[
    ("unit.flags", 0x17c), ("unit.default_team", 0x180), // default team and motion sensor blip
    ("unit.pitch_auto_level", 0x1e8), ("unit.pitch_range", 0x1ec), ("unit.pitch_range+0x4", 0x1f0),
    ("unit.hard_ping_threshold", 0x220), ("unit.hard_ping_interrupt_time", 0x224),
    ("unit.hard_death_threshold", 0x228), ("unit.feign_death_threshold", 0x22c),
    ("unit.feign_death_time", 0x230), ("unit.distance_of_evade_animation", 0x234),
    ("unit.distance_of_dive_animation", 0x238), ("unit.aiming_velocity_maximum", 0x264),
    ("unit.aiming_acceleration_maximum", 0x268), ("unit.casual_aiming_modifier", 0x26c),
    ("unit.grenade_velocity", 0x2c0), ("unit.grenade_type", 0x2c4),
];

/// Biped turning, landing, camera heights, ground slopes and their cached
/// trigonometric values. The crewman's distinct cutoff and falloff angles
/// distinguish the source fields (a30 and 05a_deltaapproach).
pub const BIPED_WORDS: &[(&str, usize)] = &[
    ("moving_turning_speed", 0x2f0), ("stationary_turning_threshold", 0x2f8),
    ("maximum_soft_landing_time", 0x3d4), ("maximum_hard_landing_time", 0x3d8),
    ("standing_camera_height", 0x400), ("crouching_camera_height", 0x404), ("crouch_transition_time", 0x408),
    ("cosine_stationary_turning_threshold", 0x4c8), ("maximum_slope_angle", 0x358), ("downhill_falloff_angle", 0x35c),
    ("downhill_cutoff_angle", 0x360), ("uphill_falloff_angle", 0x368), ("uphill_cutoff_angle", 0x36c),
    ("downhill_velocity_scale", 0x364), ("uphill_velocity_scale", 0x370), ("cosine_maximum_slope_angle", 0x4d0),
    ("negative_sine_downhill_falloff_angle", 0x4d4), ("negative_sine_downhill_cutoff_angle", 0x4d8), ("sine_uphill_falloff_angle", 0x4dc),
    ("sine_uphill_cutoff_angle", 0x4e0),
    ("bank_angle", 0x324), ("bank_apply_time", 0x328), ("bank_decay_time", 0x32c),
    ("pitch_ratio", 0x330), ("maximum_velocity", 0x334), ("maximum_sidestep_velocity", 0x338),
    ("angular_velocity_maximum", 0x344), ("crouch_velocity_modifier", 0x34c),
    // After the three collision sizes at +0x424 and 40 pad bytes. Zero width
    // gives a controller no magnetism or reticle friction on the unit.
    ("autoaim_width", 0x458),
    // The row after +0x3e4: a fall this fast kills the biped.
    ("death_hard_landing_velocity", 0x3e8),
];

/// The landing velocity thresholds, copied as Halo 1 holds them: under
/// the `halo1` movement model a Halo 1 biped falls at Halo 1's gravity,
/// in its own step or in Halo 2's update scaled at run time
/// (`h1_sim::gravity`; docs/games/h1/physics.md, "Gravity"), so Halo 1's
/// fall heights hold.
/// The words are in Halo 2's unit already: the crewman's agree with its
/// Halo 2 counterpart's without a tick factor
/// (`biped_words_match_halo_2s_counterparts`).
pub const BIPED_LANDING: &[(&str, usize)] = &[
    ("minimum_soft_landing_velocity", 0x3dc), ("minimum_hard_landing_velocity", 0x3e0),
    ("maximum_hard_landing_velocity", 0x3e4),
];

/// H1 caches these rates per tick; each is written per second (times 30).
/// The c20 monitor and its 04b counterpart agree on all three flying
/// accelerations after conversion to seconds.
pub const BIPED_RATES: &[(&str, usize)] = &[
    ("jump_velocity", 0x3b4), ("crouch_transition_velocity", 0x4cc), ("acceleration", 0x33c),
    ("deceleration", 0x340), ("angular_acceleration_maximum", 0x348),
];

/// Halo 1 biped flags (`bipd +0x2f4`) that Halo 2's `bipd flags` (`+0x1f0`)
/// has a bit for: Halo 1's bit and the Halo 2 flag's name in `unit.txt`.
/// Bit 0 turns without animating, 5 passes through other bipeds, 7 is
/// immune to falling damage.
pub const BIPED_FLAG_BITS: &[(u32, &str)] = &[
    (0, "turns_without_animating"),
    (5, "passes_through_other_bipeds"),
    (7, "immune_to_falling_damage"),
];

/// Halo 1 biped flags that Halo 2 keeps in the character physics word
/// (`bipd +0x264`, `physics_flags`): Halo 1's bit and the word's bits. Bit 3
/// (physics centred at the origin) sets the word's bit 0, bit 4 (spherical)
/// bit 1, bit 6 (climbs any surface) bit 3, the layout the flying
/// controller pair `0x13` and the player bit `0x4` already follow: centred
/// and spherical, then player physics, climbing, flying.
pub const BIPED_PHYSICS_BITS: &[(u32, u32)] = &[(3, 0x1), (4, 0x2), (6, 0x8)];

/// The Halo 2 `flags` word for Halo 1's biped flags `h1`
/// ([`BIPED_FLAG_BITS`]); a name the definition lacks is an error.
fn biped_flags(d: &StructDef, h1: u32) -> Result<u32> {
    let Some(Kind::Flags { bits, .. }) = d.field("flags").map(|f| &f.kind) else {
        return Err(Error::Invalid("bipd has no flags field".into()));
    };
    let mut word = 0;
    for (_, name) in BIPED_FLAG_BITS.iter().filter(|b| h1 >> b.0 & 1 != 0) {
        let at = bits
            .iter()
            .position(|b| b == name)
            .ok_or_else(|| Error::Invalid(format!("bipd flags name no bit `{name}`")))?;
        word |= 1 << at;
    }
    Ok(word)
}

/// A value written to a biped field Halo 1 has no word for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Declared {
    Float(f32),
    Floats([f32; 3]),
    Index(i64),
    /// A string id naming nothing.
    NoName,
    /// A block with no elements.
    NoElements,
}

impl Declared {
    pub fn value(&self) -> Val {
        match self {
            Declared::Float(v) => Val::Float(*v),
            Declared::Floats(v) => Val::floats(v),
            Declared::Index(v) => Val::Int(*v),
            Declared::NoName => Val::text(""),
            Declared::NoElements => Val::Block(Vec::new()),
        }
    }
}

/// The biped fields Halo 1 holds no word for, each with the value it is
/// given and why (path, value, reason). None is left at the definition's
/// zero, which is neither Halo 1's nor Halo 2's choice.
pub const BIPED_DECLARED: &[(&str, Declared, &str)] = &[
    ("living_global_material_name", Declared::NoName, "Halo 1 has no global material on a biped: its collision model names a material per region"),
    ("dead_global_material_name", Declared::NoName, "as the living name: no global material"),
    ("living_global_material_index", Declared::Index(-1), "-1 is no material, as the name above names none"),
    ("dead_global_material_index", Declared::Index(-1), "-1 is no material, as the name above names none"),
    ("headshot_acceleration_scale", Declared::Float(1.0), "a scale of 1 leaves the impulse as the damage gives it; Halo 1 has no headshot scale"),
    ("stun_duration", Declared::Float(0.0), "Halo 1 bipeds are never stunned, so a stun lasts no time"),
    ("contact_points", Declared::NoElements, "Halo 1 bipeds stand on their collision pills and name no contact markers"),
    ("unit.acceleration_range", Declared::Floats([0.0; 3]), "Halo 1 has no per-axis acceleration range; the object's acceleration scale carries its tuning"),
    ("unit.look_speed_limit", Declared::Float(0.0), "Halo 1 has no gaze speed limit; a player's look follows the controller"),
    ("unit.look_acceleration_limit", Declared::Float(0.0), "Halo 1 has no gaze acceleration limit; a player's look follows the controller"),
];

/// The biped node indices Halo 1 has no word for, taken from the converted
/// model's nodes (path, node name): -1, no node, when the model has none
/// of that name (the monitor, the sentinel and the flood forms have no
/// pelvis or head). The physics control node is the pelvis, the body's
/// root for movement.
pub const BIPED_NODES: &[(&str, &str)] = &[
    ("physics_control_node_index", "bip01 pelvis"),
    ("pelvis_node_index", "bip01 pelvis"),
    ("head_node_index", "bip01 head"),
];

/// `bipd +0x268`, `+0x26c`, `+0x270`: the standing and crouching
/// collision heights and the collision radius ([`h1::BIPED_SIZE`] holds
/// Halo 1's). V: on every retail biped of the base with character shapes,
/// the shapes below are these three's ([`biped_shapes`],
/// `tests/unit_rebuild_disc.rs`).
pub const BIPD_SIZE: [&str; 3] = ["height_standing", "height_crouching", "radius"];
/// `bipd +0x284`: spheres (`0x80` each), `bipd +0x28c`: pills (`0x50`
/// each). E: the `bipd` post-process (`0x001c2390`, called from the tag
/// load dispatch `0x0011c840` on `bipd +0x264`) walks `+0x284` at stride
/// `0x80` writing a sphere's Havok header at element `+0x20` and a
/// transform's at `+0x30` (its child, at `+0x3c`, the sphere), `+0x28c`
/// at `0x50` writing a pill's at `+0x20`, and `+0x294` as `+0x284`;
/// `0x001c2460` returns pill `i` (standing 0, crouching 1) as the
/// character's shape, or sphere `i` of `+0x294` with no pills. Every one
/// of those runtime words stays zero here.
pub const BIPD_SPHERES: &str = "dead_sphere_shapes";
pub const BIPD_PILLS: &str = "pill_shapes";
/// The spheres' radii as multiples of the collision radius, each resting
/// on the ground (centre one radius up). V: every retail biped of the base
/// with character shapes holds these three.
pub const SPHERE_SCALES: [f32; 3] = [1.0, 1.35, 1.7];

/// The character shapes of a biped of `size` ([`BIPD_SPHERES`],
/// [`BIPD_PILLS`]) as (path, value) pairs for the `bipd` record. A pill
/// runs from one radius up to its height less a radius (both ends carry
/// the radius as `w`), standing then crouching; each shape names no
/// material (`+4` -1) and holds `-1` at `+0x1e`, as retail's all do.
pub fn biped_shapes(size: &h1::BipedSize) -> Result<Vec<(String, Val)>> {
    let d = def(b"bipd")?;
    let r = size.radius;
    let w = |v: u32| Val::Bytes(v.to_le_bytes().to_vec());
    let f = |v: f32| w(v.to_bits());
    let header = |e: &mut Record| -> Result<()> {
        set(e, "material_index", w(0x0000_ffff))?;
        set(e, "mass_distribution_index", w(0xffff_0000))
    };
    let sphere_def = d.child(BIPD_SPHERES).expect("bipd spheres");
    let mut spheres = Vec::new();
    for k in SPHERE_SCALES {
        let mut e = defs::default_record(sphere_def);
        header(&mut e)?;
        set(&mut e, "radius", f(k * r))?;
        // The transform: identity rotation rows, then the centre.
        for at in ["rotation_i", "rotation_j+0x4", "rotation_k+0x8"] {
            set(&mut e, at, f(1.0))?;
        }
        set(&mut e, "translation+0x8", f(k * r))?;
        spheres.push(e);
    }
    let pill_def = d.child(BIPD_PILLS).expect("bipd pills");
    let mut pills = Vec::new();
    for h in [size.standing_height, size.crouching_height] {
        let mut e = defs::default_record(pill_def);
        header(&mut e)?;
        set(&mut e, "radius", f(r))?;
        set(&mut e, "bottom+0x8", f((h - r).max(r)))?;
        set(&mut e, "w_bottom", f(r))?;
        set(&mut e, "top+0x8", f(r))?;
        set(&mut e, "w_top", f(r))?;
        pills.push(e);
    }
    let mut out = vec![
        (BIPD_SIZE[0].to_owned(), f(size.standing_height)),
        (BIPD_SIZE[1].to_owned(), f(size.crouching_height)),
        (BIPD_SIZE[2].to_owned(), f(r)),
    ];
    out.push((BIPD_SPHERES.to_owned(), Val::Block(spheres)));
    out.push((BIPD_PILLS.to_owned(), Val::Block(pills)));
    Ok(out)
}

/// Whether a Halo 1 biped's size can size its shapes: all three positive
/// and finite. A biped with none (Halo 1 leaves some at zero) keeps its
/// role's size and shapes.
pub fn usable_size(s: &h1::BipedSize) -> bool {
    [s.standing_height, s.crouching_height, s.radius]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
}

/// `bipd +0x1a0`, the HUD interfaces (one `nhdt` reference each,
/// [`crate::health_hud::UNIT_HUD_INTERFACES`]).
pub const BIPD_HUD: &str = "unit.hud_interfaces";
/// Halo 1 resources converted for the unit.
#[derive(Clone, Debug, Default)]
pub struct BipedParts {
    pub sentinel: bool,
    pub tracks: Vec<TagId>,
    pub weapons: Vec<TagId>,
    pub integrated_light: Option<TagId>,
    pub blood: Option<TagId>,
    pub melee: Option<TagId>,
    pub attachments: Vec<AttachmentSpec>,
    pub functions: Vec<crate::functions::FunctionSpec>,
    pub creation: Option<TagId>,
    /// The mass of the rebuilt rigid bodies, when present.
    pub mass: Option<f32>,
    /// HUD interfaces in place of the counterpart's ([`BIPD_HUD`]): the
    /// player's, with the health meter.
    pub hud: Option<Vec<TagId>>,
    /// The converted model's marker names ([`UNIT_MARKERS`]).
    pub markers: Vec<String>,
    /// The converted model's node names, in order ([`BIPED_NODES`]).
    pub nodes: Vec<String>,
}

/// The unit's marker names, each the Halo 1 marker the Halo 1 engine uses
/// for it, written when the converted model has that marker:
///
/// - `unit +0xd4`, the camera marker: `head`. V: `head` on the retail
///   `masterchief` and `masterchief_mp`, whose models have a `head`
///   marker. Left empty, the camera sits at the biped's origin, its feet
///   (a converted cyborg through converter version 49: "the camera sits
///   low, the feet are visible").
/// - `unit +0x158` and `+0x15c`, the markers a held weapon attaches to,
///   right and left hand: `right hand`, `left hand`. E `0x000d0870`: a
///   weapon is attached with `0x0010cec0` (to `0x000b8ee0`) at the unit's
///   `+0x158` marker, or `+0x15c` for the left hand, the weapon's own
///   marker named by unit `+0x160` (else weapon `+0x284`). V: retail
///   `right_hand`/`left_hand` (Chief) and `right_hand_elite`/
///   `left_hand_elite`, each a marker of their models. Halo 1's units hold
///   no marker names (the cyborg's `bipd` has none: its engine uses fixed
///   ones), and its models name them with spaces.
///
/// `+0x160` stays empty: the weapon's own marker (`right_hand_mc` on the
/// Chief) is not on a Halo 1 weapon model.
pub const UNIT_MARKERS: [(&str, &str); 3] = [
    ("unit.camera_marker_name", "head"),
    ("unit.right_hand_node", "right hand"),
    ("unit.left_hand_node", "left hand"),
];

/// The hand markers of Halo 1's Elite model, which names them `right hand
/// elite` and `left hand elite`: written where the model has no
/// [`UNIT_MARKERS`] hand marker, so an Elite that a player drives holds its
/// weapon in its hand (V: the converted `characters\elite\elite` model's
/// markers are `head`, `body`, `left hand elite`, `right hand elite`).
pub const ELITE_HAND_MARKERS: [(&str, &str); 2] = [
    ("unit.right_hand_node", "right hand elite"),
    ("unit.left_hand_node", "left hand elite"),
];

/// The Halo 2 biped a Halo 1 biped takes its references from, by words in
/// the Halo 1 path (all must appear), first match the base holds. The
/// pairs `tests/unit_rebuild_disc.rs` compares, and each role's nearest.
/// A biped none names takes the template path's template
/// ([`crate::convert::template_candidates`]).
pub const COUNTERPARTS: &[(&[&str], &str)] = &[
    (
        &["cyborg"],
        "objects\\characters\\masterchief\\masterchief_mp",
    ),
    (&["cyborg"], "objects\\characters\\masterchief\\masterchief"),
    (&["elite"], "objects\\characters\\elite\\elite"),
    (&["grunt"], "objects\\characters\\grunt\\grunt"),
    (&["jackal"], "objects\\characters\\jackal\\jackal"),
    (&["engineer"], "objects\\characters\\bugger\\bugger"),
    (&["hunter"], "objects\\characters\\hunter\\hunter"),
    (&["marine"], "objects\\characters\\marine\\marine"),
    (
        &["crewman"],
        "objects\\characters\\marine\\crewman\\crewman",
    ),
    (&["captain"], "objects\\characters\\marine\\marine"),
    (&["pilot"], "objects\\characters\\marine\\marine"),
    (&["johnson"], "objects\\characters\\marine\\marine"),
    (&["bisenti"], "objects\\characters\\marine\\marine"),
    (&["mendoza"], "objects\\characters\\marine\\marine"),
    (&["jenkins"], "objects\\characters\\marine\\marine"),
    (&["keyes"], "objects\\characters\\marine\\marine"),
    (&["cortana"], "objects\\characters\\marine\\marine"),
];

/// [`COUNTERPARTS`] rows matching the Halo 1 biped at `path`, in order.
pub fn counterpart_candidates(path: &str) -> Vec<&'static str> {
    let path = path.to_ascii_lowercase();
    COUNTERPARTS
        .iter()
        .filter(|(words, _)| words.iter().all(|w| path.contains(w)))
        .map(|r| r.1)
        .collect()
}

/// Build the biped and its unit layer from its source object and resources.
pub fn biped(
    unit: &h1::Unit,
    hlmt: Option<TagId>,
    predicted: &[Predicted],
    parts: &BipedParts,
) -> Result<Block> {
    let d = def(b"bipd")?;
    let mut r = defs::default_record(d);
    object_effects(b"bipd", &mut r, "unit.obje", &parts.attachments, parts.creation)?;
    object_functions(b"bipd", &mut r, "unit.obje", &parts.functions)?;
    for (path, group, target) in [
        ("unit.integrated_light_toggle", b"effe", parts.integrated_light),
        ("area_damage_effect", b"effe", parts.blood),
        ("unit.melee_damage", b"jpt!", parts.melee),
    ] {
        if let Some(id) = target {
            set(&mut r, path, Val::tag(FourCC(*group), id))?;
        }
    }
    for (path, field, group, ids) in [
        ("unit.camera_tracks", "track", b"trak", &parts.tracks),
        ("unit.weapons", "weapon", b"weap", &parts.weapons),
    ] {
        let mut elements = Vec::new();
        for id in ids {
            let mut e = defs::default_record(d.child(path).expect("unit reference block"));
            set(&mut e, field, Val::tag(FourCC(*group), *id))?;
            elements.push(e);
        }
        set(&mut r, path, Val::Block(elements))?;
    }
    if let Some(mass) = parts.mass {
        set(&mut r, "mass", Val::Bytes(mass.to_le_bytes().to_vec()))?;
    }
    if let Some(hud) = &parts.hud {
        let e = d.child(BIPD_HUD).expect("bipd HUD interfaces");
        let mut out = Vec::new();
        for id in hud {
            let mut x = defs::default_record(e);
            set(&mut x, "hud_interface", Val::tag(FourCC(*b"nhdt"), *id))?;
            out.push(x);
        }
        set(&mut r, BIPD_HUD, Val::Block(out))?;
    }
    let obj = &unit.object;
    object_tuning(&mut r, "unit.obje", obj)?;
    set(&mut r, "unit.obje.object_type", Val::Enum(BIPED_TYPE))?;
    set(
        &mut r,
        "unit.obje.bounding_radius",
        Val::Float(obj.bounding_radius),
    )?;
    set(
        &mut r,
        "unit.obje.bounding_offset",
        Val::floats(&obj.bounding_offset),
    )?;
    set(
        &mut r,
        "unit.obje.model",
        Val::tag(FourCC(*b"hlmt"), hlmt.unwrap_or(TagId::NULL)),
    )?;
    predicted_resources(b"bipd", &mut r, "unit.obje", predicted)?;
    object_change_colors(b"bipd", &mut r, "unit.obje", &obj.change_colours)?;
    set(
        &mut r,
        "unit.camera_field_of_view",
        Val::Float(unit.camera_field_of_view),
    )?;
    let has = |marker: &str| parts.markers.iter().any(|m| m == marker);
    for (path, marker) in UNIT_MARKERS {
        if has(marker) {
            set(&mut r, path, Val::text(marker))?;
        }
    }
    for ((path, marker), (_, plain)) in ELITE_HAND_MARKERS.into_iter().zip(&UNIT_MARKERS[1..]) {
        if !has(plain) && has(marker) {
            set(&mut r, path, Val::text(marker))?;
        }
    }
    for (path, at) in BIPED_WORDS.iter().chain(UNIT_WORDS).chain(BIPED_LANDING) {
        if let Some((_, w)) = unit.biped_words.iter().find(|x| x.0 == *at) {
            set(&mut r, path, Val::Bytes(w.to_le_bytes().to_vec()))?;
        }
    }
    for (path, at) in BIPED_RATES {
        if let Some((_, ticks)) = unit.biped_words.iter().find(|w| w.0 == *at) {
            let rate = 30.0 * f32::from_bits(*ticks);
            set(&mut r, path, Val::Bytes(rate.to_le_bytes().to_vec()))?;
        }
    }
    if let Some((_, flags)) = unit.biped_words.iter().find(|w| w.0 == 0x2f4) {
        // H1 cyborgs and both H2 player characters use the player bit.
        // Both flying controller pairs (monitor, sentinel) select 0x13.
        let mut controller = ((flags & 2) << 1) | if flags & 4 != 0 { 0x13 } else { 0 };
        for (bit, word) in BIPED_PHYSICS_BITS {
            if flags >> bit & 1 != 0 {
                controller |= word;
            }
        }
        set(&mut r, "physics_flags", Val::Flags(controller))?;
        set(&mut r, "flags", Val::Flags(biped_flags(d, *flags)?))?;
    }
    if parts.sentinel {
        // Both retail aggressors use this biped and flying-controller flag pair.
        set(&mut r, "flags", Val::Bytes(0xe00u32.to_le_bytes().to_vec()))?;
        set(&mut r, "physics_flags", Val::Flags(0x13))?;
    }
    for (path, declared, _) in BIPED_DECLARED {
        set(&mut r, path, declared.value())?;
    }
    for (path, name) in BIPED_NODES {
        let at = parts.nodes.iter().position(|n| n.eq_ignore_ascii_case(name));
        set(&mut r, path, Val::Int(at.map_or(-1, |i| i as i64)))?;
    }
    if let Some(size) = unit.size.filter(usable_size) {
        for (path, v) in biped_shapes(&size)? {
            set(&mut r, &path, v)?;
        }
    }
    if let Some(size) = unit.size.filter(|s| !usable_size(s)) {
        // 0x1c2460 selects one of two spheres when the pill array is empty.
        let radius = if size.radius > 0.0 { size.radius } else { obj.bounding_radius };
        let mut sphere = defs::default_record(d.child("sphere_shapes").expect("character sphere"));
        for (path, word) in [("material_index", 0xffff_u32), ("mass_distribution_index", 0xffff_0000)] {
            set(&mut sphere, path, Val::Bytes(word.to_le_bytes().to_vec()))?;
        }
        for (path, value) in [
            ("radius", radius), ("rotation_i", 1.0), ("rotation_j+0x4", 1.0),
            ("rotation_k+0x8", 1.0), ("translation", obj.bounding_offset[0]),
            ("translation+0x4", obj.bounding_offset[1]), ("translation+0x8", obj.bounding_offset[2]),
        ] {
            set(&mut sphere, path, Val::Bytes(value.to_le_bytes().to_vec()))?;
        }
        set(&mut r, BIPD_SIZE[2], Val::Bytes(radius.to_le_bytes().to_vec()))?;
        let mut probes = Vec::new();
        for scale in SPHERE_SCALES {
            let mut probe = sphere.clone();
            set(&mut probe, "radius", Val::Bytes((scale * radius).to_le_bytes().to_vec()))?;
            probes.push(probe);
        }
        set(&mut r, BIPD_SPHERES, Val::Block(probes))?;
        set(&mut r, "sphere_shapes", Val::Block(vec![sphere.clone(), sphere]))?;
    }
    built(d, &r)
}

/// What a Halo 2 effect part creates: the group word the engine dispatches
/// on (`effe` part `+8`: the reference's group, `obje` for any object;
/// docs/formats/tags/effects.md), the reference's group, and the converted tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartTarget {
    pub type_group: [u8; 4],
    pub group: [u8; 4],
    pub tag: TagId,
}

/// The group word an effect part dispatches on for a tag of `group`:
/// objects create through `obje` (V: on the disc every part whose
/// reference is an object group holds `obje` at `+8`).
pub fn part_type_group(group: [u8; 4]) -> [u8; 4] {
    const OBJECTS: [&[u8; 4]; 13] = [
        b"bipd", b"vehi", b"weap", b"eqip", b"garb", b"proj", b"scen", b"mach", b"ctrl", b"lifi",
        b"ssce", b"bloc", b"crea",
    ];
    if OBJECTS.iter().any(|g| **g == group) {
        *b"obje"
    } else {
        group
    }
}

/// The location names Halo 1 gives an effect made at a point, each paired
/// with a vector of the impact (E Halo 1 `0x00094c70` and the projectile's
/// table at `0x00207bc8`): the surface normal, the way back along the shot
/// (`incident`), the shot's own way (`negative incident`), the reflection
/// and gravity. A name that matches none, and the empty name, take the
/// first (Halo 1 `0x001117c0`).
pub const H1_POINT_LOCATIONS: [&str; 5] = ["normal", "incident", "negative incident", "reflection", "gravity"];

/// Where a Halo 1 effect is made, read from its location names
/// ([`effect_place`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectPlace {
    /// It names a marker: an object's effect.
    Object,
    /// Only point names besides the empty one: an impact.
    Point,
    /// A point effect made by a projectile's detonation
    /// ([`detonation_place`]).
    Detonation,
    /// Only the empty name (or none): a weapon's ready or reload sound, or
    /// an impact with one location.
    Either,
}

/// Where a projectile's detonation makes the effect whose location names
/// are `locations`: a point effect takes the detonation's names
/// ([`EffectPlace::Detonation`]); any other place is unchanged.
pub fn detonation_place(locations: &[String]) -> EffectPlace {
    match effect_place(locations) {
        EffectPlace::Point => EffectPlace::Detonation,
        place => place,
    }
}

/// Where the effect whose location names are `locations` is made.
pub fn effect_place(locations: &[String]) -> EffectPlace {
    let named: Vec<&str> = locations.iter().map(String::as_str).filter(|m| !m.is_empty()).collect();
    if named.is_empty() {
        EffectPlace::Either
    } else if named.iter().all(|m| H1_POINT_LOCATIONS.contains(m)) {
        EffectPlace::Point
    } else {
        EffectPlace::Object
    }
}

/// The Halo 2 location name of Halo 1's `name` in an effect made at
/// `place`.
///
/// Halo 2 places a location by name (E `0x00178360`): the empty name has
/// no location, so its parts never play; a name in the creator's list
/// takes that entry; on an object, a marker of that name, or the object's
/// origin for `root` (`0x001784cd`; `0x000b8d30` writes the root node's
/// frame when no marker matches); anything else takes the list's `any`
/// entry when the creator gives one, else none. A projectile's impact
/// gives six (`0x000fb7fe` → `0x001763a0`, no `any`): `normal`,
/// `forward` (the shot's way), `backward`, `reflection`, `gravity`, `up`;
/// an object's effect two (`0x00176330`): `gravity`, `up`; a projectile's
/// detonation four (`0x000fcbc0`, the string ids `0x0700054c`,
/// `0x070000c0`, `0x020000ca`, `0x08000550` paired with the forward, the
/// gravity vector, the up vector and the backward; no `any`): `forward`,
/// `gravity`, `up`, `backward`. A detonation has no `normal` and no
/// `reflection`.
///
/// So Halo 1's `negative incident` is `forward` and `incident` is
/// `backward` (V: retail Halo 2's bullet holes are at `forward`, Halo 1's at
/// `negative incident`). The empty name is `normal` at a point (Halo 1's
/// first entry), `root` on an object (D: Halo 1's object origin), and `up`
/// where the effect names nothing else (D: the one name both lists hold,
/// at the effect's own position). At a detonation the empty name,
/// `normal` and `reflection` are `up` (D: the detonation's one vector off
/// the ground, as a resting grenade's normal); without it a converted
/// grenade's or rocket's explosion, all at `normal`, plays no part.
pub fn effect_location(name: &str, place: EffectPlace) -> &str {
    match (name, place) {
        ("incident", _) => "backward",
        ("negative incident", _) => "forward",
        ("" | "normal" | "reflection", EffectPlace::Detonation) => "up",
        ("", EffectPlace::Object) => "root",
        ("", EffectPlace::Point) => "normal",
        ("", EffectPlace::Either) => "up",
        (name, _) => name,
    }
}

/// A Halo 1 effect written from the `effe` definition, no retail template
/// read: the locations' Halo 2 names ([`effect_location`]), and per event Halo 1's skip
/// fraction, delay and duration and the parts `target` gives a converted
/// tag for (`None` leaves the part out), each with Halo 1's creation
/// medium, location, flags, velocity, cone, angular velocity, radius
/// modifier and scale words (the two parts hold them in the same order,
/// `h1::EffectPart`). The loop start is shared (E 0x001791ae reads it);
/// Halo 1's loop stop and flags have no established Halo 2 equivalent.
/// Particle systems are written by the caller.
pub fn effect(
    e: &h1::Effect,
    target: &mut dyn FnMut(&h1::EffectPart) -> Option<PartTarget>,
) -> Result<Block> {
    effect_at(e, effect_place(&e.locations), target)
}

/// [`effect`] made at `place`: a projectile's detonation effect is made at
/// [`detonation_place`], whose names differ from an impact's.
pub fn effect_at(
    e: &h1::Effect,
    place: EffectPlace,
    target: &mut dyn FnMut(&h1::EffectPart) -> Option<PartTarget>,
) -> Result<Block> {
    let d = def(b"effe")?;
    let mut r = defs::default_record(d);
    set(
        &mut r,
        "loop_start_event",
        Val::Int(e.loop_start_event.into()),
    )?;
    let loc_def = d.child("locations").expect("effe locations");
    let locations = e
        .locations
        .iter()
        .map(|m| {
            let mut x = defs::default_record(loc_def);
            set(&mut x, "marker", Val::text(effect_location(m, place)))?;
            Ok(x)
        })
        .collect::<Result<Vec<_>>>()?;
    set(&mut r, "locations", Val::Block(locations))?;
    let ev_def = d.child("events").expect("effe events");
    let part_def = d.child("events.parts").expect("effe parts");
    let mut events = Vec::new();
    for ev in &e.events {
        let mut x = defs::default_record(ev_def);
        set(&mut x, "skip_fraction", Val::Float(ev.skip_fraction))?;
        set(&mut x, "delay_bounds", Val::floats(&ev.delay_bounds))?;
        set(&mut x, "duration_bounds", Val::floats(&ev.duration_bounds))?;
        let mut parts = Vec::new();
        for p in &ev.parts {
            let Some(t) = target(p) else { continue };
            let mut y = defs::default_record(part_def);
            set(&mut y, "create_in", Val::Int(p.create_in.into()))?;
            set(&mut y, "location", Val::Int(p.location.into()))?;
            set(&mut y, "flags", Val::Int(p.flags.into()))?;
            set(
                &mut y,
                "type_group",
                Val::Int(u32::from_be_bytes(t.type_group).into()),
            )?;
            set(&mut y, "reference", Val::tag(FourCC(t.group), t.tag))?;
            set(&mut y, "velocity_bounds", Val::floats(&p.velocity_bounds))?;
            set(
                &mut y,
                "velocity_cone_angle",
                Val::Float(p.velocity_cone_angle),
            )?;
            set(
                &mut y,
                "angular_velocity_bounds",
                Val::floats(&p.angular_velocity_bounds),
            )?;
            set(
                &mut y,
                "radius_modifier_bounds",
                Val::floats(&p.radius_modifier_bounds),
            )?;
            set(&mut y, "a_scales", Val::Int(p.a_scales.into()))?;
            set(&mut y, "b_scales", Val::Int(p.b_scales.into()))?;
            parts.push(y);
        }
        set(&mut x, "parts", Val::Block(parts))?;
        events.push(x);
    }
    set(&mut r, "events", Val::Block(events))?;
    built(d, &r)
}

/// One attachment of a rebuilt object: the attached tag (`ligh`, `lsnd`,
/// `effe` or `cont`; E `0x000bed2a` builds these) and its marker,
/// change-colour slot and function names.
#[derive(Clone, Debug, PartialEq)]
pub struct AttachmentSpec {
    pub group: [u8; 4],
    pub tag: TagId,
    pub marker: String,
    /// `+0x10`: the name the attachment is scaled by
    /// ([`crate::functions`]); empty for none (1, always on). Only an
    /// object whose functions block holds the name may set it: a name
    /// nothing evaluates is 0, and a looping sound at 0 is off.
    pub primary_scale: String,
    pub secondary_scale: String,
    /// Halo 2's zero-based object change-colour slot (-1 on lights without one).
    pub change_colour: i16,
}

/// The attachment primary scale field (`obje +0x94` element `+0x10`).
pub const ATTACHMENT_PRIMARY_SCALE: &str = "primary_scale";

/// Sets `path.change_colors` (`obje +0xac`, `0x10` each) on a rebuilt
/// record from `colours`, already in Halo 2's slots
/// ([`h1::ChangeColour::halo2_slots`]); none when `colours` is empty.
/// Each element's first block is its initial permutations (`0x20` each:
/// `+0` weight, `+4` lower and `+0x10` upper bound RGB, `+0x1c` a variant
/// name, 0 for any). H2 reads the device's colour functions at 0xbe9a7
/// (interpolate by +0x24) and 0xbea15 (multiply by +0x20).
///
/// E: `object_new` reserves `0x18` bytes per element (two RGB colours,
/// the initial and the current); `0x000be240` sets each slot white
/// (`[0x468710]`), then, when the slot has permutations, picks one by
/// weight among those whose `+0x1c` is 0 or the object's variant
/// (`0x000be40e..0x000be44b`) and a colour between its bounds. The
/// player's colours are written over slots 0 to 3 by `0x0014bfc0`
/// through `0x000bacc0`, which leaves a slot past the object's count
/// alone, so a player's unit needs all four.
pub fn object_change_colors(
    group: &[u8; 4],
    r: &mut Record,
    path: &str,
    colours: &[h1::ChangeColour],
) -> Result<()> {
    if colours.is_empty() {
        return Ok(());
    }
    let field = format!("{path}.change_colors");
    let e = def(group)?
        .child(&field)
        .ok_or_else(|| Error::Invalid(format!("{} {field}", String::from_utf8_lossy(group))))?;
    let pe = e
        .child("initial_permutations")
        .ok_or_else(|| Error::Invalid(format!("{field}.initial_permutations")))?;
    let f = |v: f32| Val::Bytes(v.to_le_bytes().to_vec());
    let mut out = Vec::new();
    for c in colours {
        let mut x = defs::default_record(e);
        let mut perms = Vec::new();
        for p in &c.permutations {
            let mut y = defs::default_record(pe);
            set(&mut y, "weight", f(p.weight))?;
            for (i, (lo, hi)) in p.lower.iter().zip(&p.upper).enumerate() {
                set(&mut y, &format!("@{:#x}", 4 + 4 * i), f(*lo))?;
                set(&mut y, &format!("@{:#x}", 0x10 + 4 * i), f(*hi))?;
            }
            perms.push(y);
        }
        set(&mut x, "initial_permutations", Val::Block(perms))?;
        if let Some(source) = &c.function {
            let child = e.child("functions").ok_or_else(|| Error::Invalid(format!("{field}.functions")))?;
            let mut row = defs::default_record(child);
            set(&mut row, "scale_flags", Val::Bytes(source.flags.to_le_bytes().to_vec()))?;
            for (k, (lo, hi)) in source.lower.iter().zip(source.upper).enumerate() {
                set(&mut row, &format!("@{:#x}", 8 + 4*k), f(*lo))?;
                set(&mut row, &format!("@{:#x}", 0x14 + 4*k), f(hi))?;
            }
            if let Some(input) = source.scale {
                set(&mut row, "scale_by", Val::text(input))?;
            }
            if let Some(input) = source.darken {
                set(&mut row, "darken_by", Val::text(input))?;
            }
            set(&mut x, "functions", Val::Block(vec![row]))?;
        }
        out.push(x);
    }
    set(r, &field, Val::Block(out))
}

/// Sets `path.functions` (`obje +0x64`) on a rebuilt record.
pub fn object_functions(
    group: &[u8; 4],
    r: &mut Record,
    path: &str,
    functions: &[crate::functions::FunctionSpec],
) -> Result<()> {
    let e = def(group)?
        .child(&format!("{path}.functions"))
        .expect("obje functions");
    let mut out = Vec::new();
    for f in functions {
        let mut x = defs::default_record(e);
        set(&mut x, "flags", Val::Bytes(f.flags.to_le_bytes().to_vec()))?;
        set(&mut x, "import_name", Val::text(&f.import))?;
        set(&mut x, "output", Val::text(&f.export))?;
        set(&mut x, "turn_off_with", Val::text(&f.turn_off_with))?;
        set(&mut x, "default_function", Val::Data(f.data.clone()))?;
        set(&mut x, "scale_by", Val::text(&f.scale_by))?;
        out.push(x);
    }
    set(r, &format!("{path}.functions"), Val::Block(out))
}

/// Sets `path.attachments` (the object header's, `obje +0x94`) and
/// `path.creation_effect` on a rebuilt record.
pub fn object_effects(
    group: &[u8; 4],
    r: &mut Record,
    path: &str,
    attachments: &[AttachmentSpec],
    creation_effect: Option<TagId>,
) -> Result<()> {
    let e = def(group)?
        .child(&format!("{path}.attachments"))
        .expect("obje attachments");
    let mut out = Vec::new();
    for a in attachments {
        let mut x = defs::default_record(e);
        set(&mut x, "type", Val::tag(FourCC(a.group), a.tag))?;
        set(&mut x, "marker", Val::text(&a.marker))?;
        set(&mut x, "change_colour", Val::Int(a.change_colour.into()))?;
        set(&mut x, ATTACHMENT_PRIMARY_SCALE, Val::text(&a.primary_scale))?;
        set(&mut x, "secondary_scale", Val::text(&a.secondary_scale))?;
        out.push(x);
    }
    set(r, &format!("{path}.attachments"), Val::Block(out))?;
    set(
        r,
        &format!("{path}.creation_effect"),
        Val::tag(FourCC(*b"effe"), creation_effect.unwrap_or(TagId::NULL)),
    )
}

/// Halo 2 skips allocating such an attachment when it has no lens
/// (0x000c0272). With a lens this bit would also prevent linking it.
const LIGHT_NO_ILLUMINATION: u32 = 1;
/// `ligh +0` bit 3: the light casts no shadow (E,
/// docs/engine/native-render/lighting/vibey-lighting.md). Halo 1's dynamic lights cast none.
pub const LIGHT_NO_SHADOW: u32 = 1 << 3;
/// `ligh +4` kinds written: sphere and frustum (a projected cone).
pub const LIGHT_SPHERE: u32 = 0;
pub const LIGHT_FRUSTUM: u32 = 2;

/// A Halo 1 attachment written from the `ligh` definition, no retail template
/// read: a sphere of Halo 1's radius, or a frustum (Halo 1's cutoff angle
/// as the field of view, its radius as the range), Halo 1's two colours as
/// the diffuse and specular colours at the two intensity bounds, no
/// shadow, a dynamic light's radius at Halo 1's unscaled value
/// ([`h1::Light::shading_radius`]: the radius modifier's upper bound),
/// Halo 1's duration in seconds (ticks over 30), an intensity that
/// follows the light's weight from 0 to 1, and unity brightness. Everything else takes the
/// definition's default.
pub fn light(l: &h1::Light) -> Result<Block> {
    let d = def(b"ligh")?;
    let mut r = defs::default_record(d);
    // 0x000c0dc9 interpolates RGB and a separate brightness multiplier.
    // Halo 1 specifies RGB directly, so its multiplier is unity.
    set(&mut r, "brightness", Val::floats(&[1.0, 1.0]))?;
    // 0x000c0c80 blends the record's intensity from these by its weight
    // (an attachment's primary scale, a timed light's fade, the base for a
    // light with neither) and lights the record only above 0. Halo 1
    // scales an attached light by its primary scale, so a light whose
    // scale is 0 (a plasma pistol at rest: heat, illumination, charge) is
    // dark: 0 at weight 0, 1 at weight 1. Retail's 1.0, 1.0 holds the
    // light on at weight 0, with its flare, on an object nothing fires.
    set(&mut r, "intensity_bounds", Val::floats(&[0.0, 1.0]))?;
    let dynamic = l.flags & h1::Light::DYNAMIC != 0;
    let mut flags = LIGHT_NO_SHADOW;
    if !dynamic {
        // Halo 1 skips surface lighting but still draws the flare (0x00092e84).
        // Keep the sphere linked for 0x000c3340 via its visibility bound
        // (0x000c292d). Both shading radii must be zero for 0x000c1884
        // to reject it before ranking. This also covers a static cone.
        set(&mut r, "kind", Val::Enum(LIGHT_SPHERE))?;
        set(&mut r, "radius", Val::Float(0.0))?;
        set(&mut r, "specular_radius", Val::Float(0.0))?;
        if l.lens_flare.is_some() {
            set(&mut r, "bounding_radius", Val::Float(l.radius.max(l.lens_flare_radius)))?;
        } else {
            flags |= LIGHT_NO_ILLUMINATION;
        }
    } else if l.is_cone() {
        set(&mut r, "kind", Val::Enum(LIGHT_FRUSTUM))?;
        set(&mut r, "height_stretch", Val::Float(1.0))?;
        set(&mut r, "field_of_view", Val::Float(l.cutoff_angle))?;
        set(&mut r, "falloff_distance", Val::Float(l.shading_radius()))?;
        set(&mut r, "cutoff_distance", Val::Float(l.shading_radius()))?;
    } else {
        set(&mut r, "kind", Val::Enum(LIGHT_SPHERE))?;
        set(&mut r, "radius", Val::Float(l.shading_radius()))?;
        set(&mut r, "specular_radius", Val::Float(l.shading_radius()))?;
    }
    set(&mut r, "flags", Val::Int(flags.into()))?;
    let rgb = |c: &[f32; 4]| Val::floats(&[c[1], c[2], c[3]]);
    for (name, c) in [
        ("diffuse_colour_lower", &l.colour_lower),
        ("diffuse_colour_upper", &l.colour_upper),
        ("specular_colour_lower", &l.colour_lower),
        ("specular_colour_upper", &l.colour_upper),
    ] {
        set(&mut r, name, rgb(c))?;
    }
    if l.duration_ticks > 0.0 {
        set(
            &mut r,
            "duration",
            Val::Float(l.duration_ticks / crate::convert::TICKS_PER_SECOND),
        )?;
    }
    built(d, &r)
}

/// Write the authored placement's constant RGB and brightness to the
/// rebuilt light while keeping its shape and flare.
pub fn fixture_light(root: &Block, lighting: h1_convert::fixture::Lighting) -> Result<Block> {
    let d = def(b"ligh")?;
    let mut r = defs::from_built(d, root).map_err(|e| Error::Invalid(e.to_string()))?;
    for field in [
        "diffuse_colour_lower",
        "diffuse_colour_upper",
        "specular_colour_lower",
        "specular_colour_upper",
    ] {
        set(&mut r, field, Val::floats(&lighting.rgb))?;
    }
    set(&mut r, "brightness", Val::floats(&[lighting.intensity; 2]))?;
    built(d, &r)
}

/// The Halo 2 decal layer (`deca +4`) that draws a Halo 1 decal of
/// `layer` and framebuffer blend function `blend`. Halo 2's layer is its
/// decal pass mode, and each mode is one blend
/// (docs/engine/native-render/objects/native-decals.md, "Effective render state"):
/// 1 alpha blend, 2 double multiply, 3 multiply, 4 maximum, 5 add. E: the
/// decal build reads `deca +4` at `0x00180f44` and hands it to the record
/// allocator `0x0017cfa0`; V: retail's burns (2), blood (3) and glows (4,
/// 5) carry the matching blends.
///
/// Halo 1's primary layer draws with its blend function, so the blend
/// picks the mode. The secondary and light layers are the plasma burns'
/// inner and outer glows (both add): Halo 2's own port of the chain puts
/// them on 4 and 5. Alpha tested takes lit alpha blend (1). V for every
/// pairing the Halo 1 data has, against the retail Halo 2 decal of the
/// same name (Ascension): `plasma_burn` 2, its inner glow 4, outer glow
/// 5; `grenade_char` and `dirt_pistol` 2; `blood_splat` and
/// `blood_elite_splat` 3 (Halo 1 multiply); `blood_grunt_splat` 4
/// (Halo 1 component max). Subtract, component min and alpha-multiply
/// add have no Halo 2 mode, and water (4) no layer: a named error, never
/// a stand-in (none is in the Halo PC data).
pub fn decal_layer(layer: u16, blend: u16) -> Result<i64> {
    use crate::h1::decal_blend::*;
    let unsupported = || {
        Error::Invalid(format!(
            "Halo 1 decal layer {layer} with framebuffer blend {blend} has no Halo 2 decal layer"
        ))
    };
    Ok(match layer {
        0 => match blend {
            ALPHA_BLEND => 1,
            MULTIPLY => 3,
            DOUBLE_MULTIPLY => 2,
            ADD => 5,
            COMPONENT_MAX => 4,
            _ => return Err(unsupported()),
        },
        1 => 4,
        2 => 5,
        3 => 1,
        _ => return Err(unsupported()),
    })
}

/// Whether a Halo 1 decal's bitmap converts with every texel's alpha
/// opaque (`h1_assets::bitmaps::convert::convert_bitmap_opaque`): when its
/// blend function reads only the source colour (all but alpha blend and
/// alpha-multiply add) and [`decal_layer`] gives it a colour-only Halo 2
/// mode (2 to 5; lit alpha blend, which alpha-tested decals take, keeps
/// the alpha). Halo 2's decal combiners read the texture's alpha
/// as coverage in every mode (`decal_material::material`): double multiply
/// and multiply lerp the colour towards their neutral by `t0.a * tint.a`,
/// maximum scales it by `t0.a`, and add writes `(1 - t0.a) * tint.a` as
/// the alpha its `ONE / INVSRCALPHA` blend takes off the target. Halo 1's
/// colour-only decals carry other data there: the plasma burn's alpha is
/// 0 over the scorch and 0.47 around it (V, Gephyrophobia's `plasma burn
/// large`, DXT3), so read as coverage the scorch draws nothing in mode 2,
/// and a texel of alpha 0 on an add decal takes the target to black
/// (`dst * (1 - tint.a)`). Retail Halo 2's port of the same picture
/// (`plasma_burn_large`) has alpha 1 over its whole sprite (V). DXT1's
/// colour-key texels stay clear (`force_opaque` cannot set them without
/// re-encoding): harmless in modes 2 to 4, where a clear texel is
/// neutral; the mode 5 outer glows' picture (`plasma burn outer glow`,
/// DXT1) has none (V, Gephyrophobia).
pub fn decal_bitmap_opaque(layer: u16, blend: u16) -> bool {
    use crate::h1::decal_blend::*;
    !matches!(blend, ALPHA_BLEND | ALPHA_MULTIPLY_ADD)
        && decal_layer(layer, blend).is_ok_and(|l| (2..=5).contains(&l))
}

/// A Halo 1 decal written from the `deca` definition, no retail template
/// read: Halo 1's flags, kind, radius, colours, lifetime, decay time and
/// sprite extent (the two hold them in the same order), the converted
/// next decal and bitmap, and the Halo 2 layer [`decal_layer`] picks.
pub fn decal(
    x: &h1::Decal,
    next: Option<TagId>,
    bitmap: Option<TagId>,
) -> Result<Block> {
    let d = def(b"deca")?;
    let mut r = defs::default_record(d);
    set(&mut r, "flags", Val::Int(x.flags.into()))?;
    set(&mut r, "kind", Val::Int(x.kind.into()))?;
    set(&mut r, "layer", Val::Int(decal_layer(x.layer, x.blend)?))?;
    set(&mut r, "next_decal", Val::tag(FourCC(*b"deca"), next.unwrap_or(TagId::NULL)))?;
    set(&mut r, "radius", Val::floats(&x.radius))?;
    set(&mut r, "colour_lower", Val::floats(&x.colour_lower))?;
    set(&mut r, "colour_upper", Val::floats(&x.colour_upper))?;
    set(&mut r, "lifetime_bounds", Val::floats(&x.lifetime))?;
    set(&mut r, "decay_time_bounds", Val::floats(&x.decay_time))?;
    set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), bitmap.unwrap_or(TagId::NULL)))?;
    set(
        &mut r,
        "maximum_sprite_extent",
        Val::Float(x.maximum_sprite_extent),
    )?;
    built(d, &r)
}

/// Halo 1 dialogue slot (`udlg` offset, [`h1::UDLG_SIZE`]) to the Halo 2
/// vocalization that plays its sound, in priority order: where two slots
/// name one vocalization the first that holds a sound wins.
///
/// The slot names (in the comments) are V: the sound names Halo 1's
/// dialogue tags hold there. The Halo 2 names are retail vocalization
/// names (V: every one is the string of an element of the base maps'
/// `udlg` tags, `halo2_dialogue_survey`). Pairing them is D, by meaning,
/// but for pain and death, where the multiplayer elite's and the
/// Chief's dialogue tags give the bridge (V): their `death` sound plays
/// for `dth`, `dth_mjr`, `dth_slnt`, `dth_slw` and `dth_hdsht`, their
/// `deathfall` / `fall_death` for `dth_fall`, their `pain` for
/// `pain_mjr`. Source-only weapon kill lines use the winning kill
/// candidate in the runtime scheduler instead.
pub const DIALOGUE: &[(usize, &str)] = &[
    (0x010, "look_noncmbt"),     // idle_non_combat
    (0x020, "look_cmbt"),        // idle_combat
    (0x030, "panic"),            // panic_run_away
    (0x070, "pain"),             // painminor
    (0x080, "pain_mjr"),         // painmajor
    (0x090, "pain_shld"),        // painshield
    (0x0a0, "pain_fall"),        // painfalling
    (0x0c0, "scrn"),             // screampain
    (0x0f0, "dth_slnt"),         // deathquiet
    (0x100, "dth_mjr"),          // deathviolent
    (0x100, "dth"),              // deathviolent
    (0x110, "dth_fall"),         // deathfalling
    (0x120, "dth_slw"),          // deathagonizing
    (0x130, "dth_hdsht"),        // deathinstant
    (0x100, "dth_hdsht"),        // deathviolent
    (0x200, "scld_plr_hrtme"),   // hurtfriendplayer, event 3
    (0x360, "chr_kllfoe"),       // killedenemy
    (0x420, "chr_kllfoe_blt"),   // killedenemybullet
    (0x460, "chr_kllfoe_bm"),    // killedenemygrenade, event 0 hostile attacker, category 3
    (0x550, "prs_plr_sniping"),  // playerkillsnipercm, adlg event 0 pattern 27
    (0x610, "lmnt_deadally"),    // frienddied
    (0x620, "lmnt_deadplr"),     // friendplayerdied
    (0x6a0, "betray"),           // friendbetrayed
    (0x6d0, "seefoe"),           // newcombatalone
    (0x6f0, "foundfoe"),         // oldenemysighted
    (0x700, "seefoe_srprs"),     // unexpectedenemy
    (0x710, "chckallybdy"),      // deadfriendfound
    (0x730, "forgive"),          // alliancereformed, event 196
    (0x740, "strk_grnd"),        // grenadethrowing
    (0x750, "warn_incmn_grnd"),  // grenadesighted
    (0x840, "srchstart"),        // searchstart
    (0x870, "srch_allclr"),      // searchreport, event 46 search completion
    (0x870, "prst_allclr"),      // searchreport, event 48 pursuit completion
    (0x880, "prstfail_nospc"),   // searchabandon, cannot take the pursuit position
    (0x880, "prstfail_agg"),     // aggressive variant
    (0x880, "prstfail_notme"),   // searchabandon, another actor takes the pursuit
    (0x880, "prstfail_tim"),     // timid variant
    (0x880, "prstfail_nopts"),   // searchabandon, no valid point
    (0x880, "prstfail_nopts_tim"),
    (0x8c0, "newordr_advance"),  // advance
    (0x8e0, "newordr_retreat"),  // retreat
    (0x950, "grt_plr"),          // sightedfriendlyplayer, event 163
    (0x9b0, "tnt"),              // taunt
    (0x9d0, "flee"),             // flee
    (0x9f0, "fear_rtrt_ldrdead"), // flee_leader_died, adlg event 63 pattern 110
    (0xa40, "entervcl"),         // vehicleentry
    (0xa60, "prs_plr_vclchr"),   // vehiclewoohoo, event 85
    (0xa70, "scld_plr_vclcrazy"), // vehiclescared, event 87
    (0xb20, "srprs"),            // surprise
    (0xb30, "brsrk"),            // berserk
    (0xb40, "melee"),            // meleeattack
    (0xb50, "dive"),             // dive
    (0xbd0, "pstcmbt"),          // celebration
    (0xbe0, "chkfoebdy"),        // checkbodyenemy
    (0xc00, "shotfoebdy"),       // shootingdeadenemy
];

/// The first authored slot without a native, rebuilt, or dormant source rule.
pub fn unbound_dialogue_line(source: &h1::Dialogue) -> Option<(usize, h1_map::TagId)> {
    let routed = dialogue_lines(source);
    let generic_kill = routed.iter().any(|&(voc, _, _)| voc == "chr_kllfoe");
    source.lines.iter().copied().find(|(slot, _)| {
        let native = routed.iter().any(|(_, at, _)| at == slot);
        let kill_variant = generic_kill
            && (map::H1_WEAPON_KILL_LINES.iter().any(|&(_, at)| at == *slot)
                || map::h1_species_kill_line(*slot));
        !native
            && !kill_variant
            && !map::h1_injury_line(*slot)
            && !map::h1_friendly_kill_line(*slot)
            && !map::h1_kill_witness_line(*slot)
            && !map::h1_actor_notice_line(*slot)
            && !map::h1_firing_line(*slot)
            && !map::h1_tactical_dialogue_line(*slot)
            && !map::h1_grenade_dialogue_line(*slot)
            && !map::h1_postcombat_line(*slot)
            && !map::h1_unselected_dialogue_line(*slot)
            && !map::h1_region_dialogue_line(*slot)
            && !map::h1_allied_reply_line(*slot)
            && !matches!(
                *slot,
                map::H1_KILLING_SPREE_LINE
                    | map::H1_KILLING_SPREE_REPLY_LINE
                    | map::H1_DEATH_FLYING_LINE
                    | map::H1_REVIVAL_LINE
                    | map::H1_FREEFALL_LINE
                    | map::H1_SEARCH_QUERY_LINE
                    | map::H1_SEARCH_REPLY_LINE
            )
    })
}

/// The vocalizations a Halo 1 dialogue tag gives, each with the slot its
/// sound is in ([`DIALOGUE`]), first slot holding a sound winning.
pub fn dialogue_lines(d: &h1::Dialogue) -> Vec<(&'static str, usize, h1_map::TagId)> {
    let mut out: Vec<(&'static str, usize, h1_map::TagId)> = Vec::new();
    for &(at, voc) in DIALOGUE {
        if out.iter().any(|l| l.0 == voc) {
            continue;
        }
        if let Some(s) = d.line(at) {
            out.push((voc, at, s));
        }
    }
    out
}

/// `udlg +0`: the 'adlg' group word of a null reference every retail
/// dialogue tag holds (V: the 42 distinct ones, `+4` -1).
const UDLG_GROUP: [u8; 4] = *b"glda";
/// `udlg` element `+8`: the 'snd!' group word of the datum that follows
/// (V: every retail element).
const UDLG_SOUND_GROUP: [u8; 4] = *b"!dns";

/// The native prefix is indexed by Halo 2's global vocabulary. Rows
/// after that prefix keep each authored Halo 1 slot, including lines
/// whose source events do not have a native vocalization.
pub fn dialogue(
    vocabulary: &[String],
    native: &[(&str, usize, TagId)],
    source: &[(usize, TagId)],
) -> Result<Block> {
    let d = def(b"udlg")?;
    let mut r = defs::default_record(d);
    set(&mut r, "global_dialogue_group", Val::Bytes(UDLG_GROUP.to_vec()))?;
    set(&mut r, "global_dialogue_datum", Val::Bytes(vec![0xff; 4]))?;
    let el = d.child("vocalizations").expect("udlg vocalizations");
    let row = |name: &str, sound: TagId, marker: u32| -> Result<Record> {
        let mut x = defs::default_record(el);
        set(&mut x, "vocalization", Val::text(name))?;
        set(&mut x, "vocalization_flags", Val::Int(i64::from(marker)))?;
        set(&mut x, "sound_group", Val::Bytes(UDLG_SOUND_GROUP.to_vec()))?;
        set(&mut x, "sound", Val::Datum(defs::Target::Id(sound)))?;
        Ok(x)
    };
    let mut items = vocabulary
        .iter()
        .map(|name| {
            let Some(&(_, offset, sound)) = native.iter().find(|(voc, _, _)| *voc == name.as_str()) else {
                return row(name, TagId::NULL, 0);
            };
            let slot = (offset / 0x10 - 1) as u32;
            row(name, sound, map::H1_NATIVE_DIALOGUE_SLOT | slot)
        })
        .collect::<Result<Vec<_>>>()?;
    for &(offset, sound) in source {
        let slot = (offset / 0x10 - 1) as u32;
        let marker = map::H1_DIALOGUE_SLOT | slot;
        items.push(row(&format!("h1_slot_{slot:03x}"), sound, marker)?);
    }
    set(&mut r, "vocalizations", Val::Block(items))?;
    built(d, &r)
}

/// The body vitality a rebuilt vehicle's model carries: far above any
/// damage Halo 1 deals, so the health fraction (`+0xec`) stays at 1.0.
pub const UNDAMAGED_VITALITY: f32 = 1.0e9;

/// `hlmt +0x60` element flag 7: damage cannot kill the object.
pub const CANNOT_DIE_FROM_DAMAGE: u32 = 1 << 7;

/// A rebuilt vehicle's model damage info: a body that damage does not
/// touch, so Halo 2 reads the vehicle as whole.
///
/// `object_new` (`0xb81e1` to `0xb8227`) sets an object's health fraction
/// (`+0xec`) to 1.0 when the model's damage info (`hlmt +0x60`, `+0x28`)
/// has a maximum body vitality above zero, else 0.0, and a model with no
/// damage info gives 0.0. A vehicle's health fraction under 0.1 makes
/// Halo 2's AI behaviour `0x1bc2a0` (`0x1bc3c9`) take every rider with no
/// boarding seat out of it (unit action `0x1d`) whenever the vehicle has
/// no driver and no actor: a Pelican that a recording flies and a script
/// loads with marines (`b30`'s `cutscene_insertion`) dropped them at once.
/// Halo 1's vehicles are never abandoned by their riders so. The vehicle's
/// own Halo 1 vitality is not ported (docs/games/h1/objects/objects.md,
/// "What's left"), so damage does not kill it.
pub(crate) fn model_undamaged(r: &mut Record) -> Result<()> {
    let d = def(b"hlmt")?.child("new_damage_info").expect("model damage");
    let mut damage = defs::default_record(d);
    set(&mut damage, "flags", Val::Flags(CANNOT_DIE_FROM_DAMAGE))?;
    set(&mut damage, "maximum_vitality", Val::Float(UNDAMAGED_VITALITY))?;
    set(r, "new_damage_info", Val::Block(vec![damage]))
}

/// H2 speech setup (0x114ec0) honors variant dialogue at +0x34. Voice
/// variants are selected only by the speech hook, using the marked
/// Halo 1 selector. The default visual variant keeps its own index.
pub(crate) fn model_dialogue(r: &mut Record, voices: &[(i16, TagId)]) -> Result<()> {
    let udlg = FourCC(*b"udlg");
    match voices {
        [] => return Ok(()),
        [(0, id)] => return set(r, crate::convert::DIALOGUE_FIELD, Val::tag(udlg, *id)),
        _ => {}
    }

    let d = def(b"hlmt")?.child("variants").expect("hlmt variants");
    let mut variants = match r.at("variants") {
        Some(Val::Block(rows)) => rows.clone(),
        _ => return Err(Error::Invalid("hlmt variants".into())),
    };
    let visual = |name: &str| -> Result<Record> {
        let mut row = defs::default_record(d);
        set(&mut row, "name", Val::text(name))?;
        set(&mut row, "region_map", Val::List(vec![Val::Int(-1); 16]))?;
        Ok(row)
    };
    if variants.is_empty() {
        variants.push(visual("default")?);
    }
    for (i, &(selector, id)) in voices.iter().enumerate() {
        let mut row = visual(&format!("h1_voice_{i}"))?;
        let marker = map::H1_VOICE_VARIANT | u32::from(selector as u16);
        set(&mut row, "h1_voice_selector", Val::Int(marker.into()))?;
        set(&mut row, "dialogue", Val::tag(udlg, id))?;
        variants.push(row);
    }
    set(r, "variants", Val::Block(variants))
}

/// Halo 1's foot kinds by index, each with the Halo 2 kind it is written
/// at, `None` for a kind with no known Halo 2 home.
///
/// - 0 to 5 keep their index (V: on every Halo 2 character's `foot` kinds
///   0, 1, 3 and 4 play walk, run, shuffle and jump sounds and kind 2
///   none, as Halo 1's; `halo2_foot_survey`); kind 5 (Halo 1's landing)
///   is kept at 5 (D).
/// - 8, an object's impact, is Halo 2's 10 (V: Halo 1's weapon and shell
///   casing feet fill only kind 8, with impact sounds by material, and
///   every Halo 2 weapon and casing foot fills kind 10, the casings' only
///   that one; Blood Gulch on both discs).
/// - 9 and 10, a vehicle's tire slip and chassis impact, are Halo 2's 11
///   and 12 (V: Halo 1's `vehicles\vehicle` fills 9 with skids and 10 with
///   skids and `vehicle_impact`; Halo 2's vehicle feet fill 11 and 12,
///   `vehicle` 11 with skids and 12 with impacts).
/// - 6, 7, 11 and 12 hold nothing on Blood Gulch's feet; one that holds a
///   sound or effect is reported, not written.
pub const FOOT_KINDS: [Option<usize>; 13] = [
    Some(0),
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    Some(5),
    None,
    None,
    Some(10),
    Some(11),
    Some(12),
    None,
    None,
];

/// The Halo 2 kind Halo 1's foot kind `kind` is written at
/// ([`FOOT_KINDS`]).
pub fn foot_kind(kind: usize) -> Option<usize> {
    FOOT_KINDS.get(kind).copied().flatten()
}

/// One `foot` element: the tag, its global material name and index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootLine {
    pub material: &'static str,
    pub index: i16,
    pub tag: TagId,
}

/// One kind of a `foot`: its sounds and effects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootKind {
    pub sounds: Vec<FootLine>,
    pub effects: Vec<FootLine>,
}

/// `foot` elements' `+0x16`: 2 on a sound element, 1 on an effect element
/// (V: the retail majority on each; what reads it is not established).
const FOOT_SOUND_WORD: u16 = 2;
const FOOT_EFFECT_WORD: u16 = 1;

/// The `foot` root: one kind per element of `kinds`, each with its sounds
/// and effects by global material.
pub fn foot(kinds: &[FootKind]) -> Result<Block> {
    let d = def(b"foot")?;
    let mut r = defs::default_record(d);
    let kd = d.child("effects").expect("foot effects");
    let sd = d.child("effects.sounds").expect("foot sounds");
    let ed = d.child("effects.effects").expect("foot effects.effects");
    let mut out = Vec::new();
    for k in kinds {
        let mut x = defs::default_record(kd);
        let mut sounds = Vec::new();
        for l in &k.sounds {
            let mut y = defs::default_record(sd);
            set(&mut y, "sound", Val::tag(FourCC(*b"snd!"), l.tag))?;
            set(&mut y, "secondary_tag", Val::Bytes(vec![0xff; 8]))?;
            set(&mut y, "material", Val::text(l.material))?;
            set(&mut y, "material_index", Val::Int(l.index.into()))?;
            set(&mut y, "sweetener_mode", Val::Enum(FOOT_SOUND_WORD.into()))?;
            sounds.push(y);
        }
        let mut effects = Vec::new();
        for l in &k.effects {
            let mut y = defs::default_record(ed);
            set(&mut y, "effect", Val::tag(FourCC(*b"effe"), l.tag))?;
            set(&mut y, "material", Val::text(l.material))?;
            set(&mut y, "material_index", Val::Int(l.index.into()))?;
            set(&mut y, "sweetener_mode", Val::Enum(FOOT_EFFECT_WORD.into()))?;
            effects.push(y);
        }
        set(&mut x, "sounds", Val::Block(sounds))?;
        set(&mut x, "effects", Val::Block(effects))?;
        out.push(x);
    }
    set(&mut r, "effects", Val::Block(out))?;
    built(d, &r)
}
