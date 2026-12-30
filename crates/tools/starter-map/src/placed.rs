//! Structures of the player's pack stood in a map
//! (docs/apps/studio/structure-pack.md, "In a level").
//!
//! A map keeps which structure and where (`sources/<map>/placed.toml`) and
//! never the geometry. [`place_structures`] reads it from the pack and builds
//! the map's structure again with it, and the built map gets the mark of what
//! was made from the player's disc.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use content::disc_mark;
use ground_edit::{Join, Op as GroundOp};
use map::Map;
use scenario_edit::edit::Op;
use scenario_edit::{
    BlockKind, Command, FieldType, Role, Scenario, Session, SetField, TagRef, Value,
};
use serde::Serialize;
use structure_import::join::{Corner, collision_of, join, mesh_of, object_of, solid_name};
use structure_import::{Options, Scene};
use structure_pack::along::{CHANNEL, FLAG_TYPE, GROUPS};
use structure_pack::pack::{FOLDER, INDEX, file_of, picture_of};
use structure_pack::placed::{Brought, FILE};
use structure_pack::slice::Left;
use structure_pack::{Field, Packed, Recipe, Thing, ThingKind};

use crate::{Error, Result};

pub use structure_pack::pack::{Row, Summary};
pub use structure_pack::handmade::{HandFace, Handmade, Wear};
pub use structure_pack::placed::{Add, Building, Change, Move, Placements};
pub use structure_pack::played::{Played, Share};
pub use structure_pack::{Cut, Index, Keep, Placed, Plane, Sketch, Stand};

/// What a multiplayer game puts about a level: collections of items and of
/// vehicles.
const PICKUPS: [[u8; 4]; 2] = [*b"itmc", *b"vehc"];

/// The file beside [`FILE`] with what is not built yet.
const WAITING: &str = "placing.toml";

/// What stands in a map and what of it did not come, for `report.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    pub structures: usize,
    pub triangles: usize,
    /// Doors, lights and the like put in the map.
    pub things: usize,
    /// What was left out, and why, a line each.
    pub left_out: Vec<String>,
}

/// The player's pack.
pub struct Pack {
    dir: PathBuf,
    pub index: Index,
}

fn unread(at: &Path, why: impl std::fmt::Display) -> Error {
    Error::Structure(format!("{}: {why}", at.display()))
}

impl Pack {
    /// Whether the player has built one.
    pub fn is_there(data_root: &Path) -> bool {
        Pack::written(data_root).is_some()
    }

    /// When its list was written, and how large that is: both change when it
    /// is built again. None when the player has built none.
    pub fn written(data_root: &Path) -> Option<(SystemTime, u64)> {
        let list = hostfs::metadata(data_root.join(FOLDER).join(INDEX)).ok()?;
        let at = list.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        list.is_file().then_some((at, list.len()))
    }

    pub fn open(data_root: &Path) -> Result<Pack> {
        let dir = data_root.join(FOLDER);
        let at = dir.join(INDEX);
        let file = match hostfs::read(&at) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::Structure(
                    "there is no pack of structures; `h2 structures pack` builds it from your disc"
                        .into(),
                ));
            }
            Err(e) => return Err(unread(&at, e)),
        };
        let words = disc_mark::open(&file).map_err(|e| unread(&at, e))?;
        let index = Index::decode(words).map_err(|e| {
            let why = format!("{e}; ick makes it again from your disc in the background, and `h2 structures pack` makes it at once");
            unread(&at, why)
        })?;
        Ok(Pack { dir, index })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// What someone standing before structure `key` sees.
    pub fn picture_at(&self, key: &str) -> PathBuf {
        self.dir.join(picture_of(key))
    }

    pub fn read(&self, key: &str) -> Result<Packed> {
        if self.index.get(key).is_none() {
            return Err(Error::Structure(format!(
                "the pack has no structure {key}; `h2 structures pack` builds it from your disc"
            )));
        }
        self.file(key)
    }

    fn file(&self, key: &str) -> Result<Packed> {
        let at = self.dir.join(file_of(key));
        let file = hostfs::read(&at).map_err(|e| unread(&at, e))?;
        let words = disc_mark::open(&file).map_err(|e| unread(&at, e))?;
        Packed::decode(words).map_err(|e| unread(&at, e))
    }

    fn picture(&self, file: &str) -> Result<structure_import::Picture> {
        let at = content::manifest::relative(file).map_err(|e| unread(Path::new(file), e))?;
        let at = self.dir.join(at);
        let bytes = hostfs::read(&at).map_err(|e| unread(&at, e))?;
        structure_import::picture::decode(&bytes, file).map_err(|e| unread(&at, e))
    }
}

/// Where the geometry of the player's own buildings is, in the data
/// directory: made of the disc's structures, so it is in no package.
pub const BUILDINGS: &str = "studio/buildings";

/// The folder of the player's own buildings, as a pack that lists nothing.
fn buildings(data_root: &Path) -> Pack {
    Pack {
        dir: data_root.join(BUILDINGS),
        index: Index::default(),
    }
}

/// Whether the geometry of building `key` is there, and is one this build
/// reads: what an older one kept is made again.
pub fn has_building(data_root: &Path, key: &str) -> bool {
    building(data_root, key).is_ok()
}

/// Building `key` as it was kept.
pub fn building(data_root: &Path, key: &str) -> Result<Packed> {
    buildings(data_root).file(key)
}

/// Keeps a building's geometry, sealed as made from the player's disc, so
/// that a map can be built with it.
pub fn keep_building(data_root: &Path, packed: &Packed) -> Result<()> {
    let key = &packed.summary.recipe.key;
    let at = data_root.join(BUILDINGS).join(file_of(key));
    content::store::write_atomic(&at, &disc_mark::seal(&packed.encode()))
        .map_err(|e| unread(&at, e))
}

/// How far round a building the ground eases to its foot, in world units.
const BLEND: f32 = 3.0;

/// What the ground's joins with building `id` of a map begin with.
pub fn joins_of(id: u32) -> String {
    format!("building-{id}-")
}

/// The ground made to meet building `id`: a join for each of `rims`, ways
/// round it with a floor of its own, and level ground under each of `pads`.
pub fn meet(
    id: u32,
    stand: &Stand,
    rims: &[Vec<[f32; 3]>],
    pads: &[Vec<[f32; 3]>],
) -> Vec<GroundOp> {
    let named = joins_of(id);
    let join = |name: String, ring: &[[f32; 3]]| Join {
        id: format!("{named}{name}"),
        outline: ring.iter().map(|p| stand.point(*p)).collect(),
        blend: BLEND,
    };
    let rims = rims.iter().enumerate();
    let mut out: Vec<GroundOp> = rims
        .map(|(n, ring)| GroundOp::Join(join(n.to_string(), ring)))
        .collect();
    for (n, ring) in pads.iter().enumerate() {
        // Letting go again closes the ground and leaves it level.
        let pad = join(format!("pad-{n}"), ring);
        let id = pad.id.clone();
        out.extend([GroundOp::Join(pad), GroundOp::Unjoin { id }]);
    }
    out
}

/// Where the map `name` of a package keeps its placed structures.
pub fn file_in(package_dir: &Path, name: &str) -> PathBuf {
    package_dir.join("sources").join(name).join(FILE)
}

/// The structures placed in map `name` of a package; none when it has no
/// such file.
pub fn load_placed(package_dir: &Path, name: &str) -> Result<Placements> {
    let at = file_in(package_dir, name);
    match hostfs::read_to_string(&at) {
        Ok(text) => Placements::parse(&text).map_err(|e| unread(&at, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Placements::default()),
        Err(e) => Err(unread(&at, e)),
    }
}

pub(crate) fn keep_placed(package_dir: &Path, name: &str, placed: &Placements) -> Result<()> {
    let at = file_in(package_dir, name);
    if placed.placed.is_empty() {
        return match hostfs::remove_file(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(unread(&at, e)),
            _ => Ok(()),
        };
    }
    content::store::write_atomic(&at, placed.to_toml().as_bytes()).map_err(|e| unread(&at, e))
}

/// Where the structures wait that are to stand in map `name` of a package
/// and are not built into it yet.
fn waiting_in(package_dir: &Path, name: &str) -> PathBuf {
    package_dir.join("sources").join(name).join(WAITING)
}

/// The structures map `name` is to have, when it is not built with them yet.
pub fn load_waiting(package_dir: &Path, name: &str) -> Result<Option<Placements>> {
    let at = waiting_in(package_dir, name);
    match hostfs::read_to_string(&at) {
        Ok(text) => Placements::parse(&text)
            .map(Some)
            .map_err(|e| unread(&at, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unread(&at, e)),
    }
}

/// Keeps `placed` for the next build of map `name`, or takes away what was
/// kept. Like the map's own list it is words and numbers only.
pub fn keep_waiting(package_dir: &Path, name: &str, placed: Option<&Placements>) -> Result<()> {
    let at = waiting_in(package_dir, name);
    match placed {
        Some(placed) => content::store::write_atomic(&at, placed.to_toml().as_bytes())
            .map_err(|e| unread(&at, e)),
        None => match hostfs::remove_file(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(unread(&at, e)),
            _ => Ok(()),
        },
    }
}

/// Whether the player's pack has every structure of `placed`, cut as the map
/// has it, so that a build can say so before it begins. Whole levels are not
/// looked for: they are cut for the build ([`uncut`]).
pub fn in_the_pack(data_root: &Path, placed: &Placements) -> Result<()> {
    let mut others = placed.clone();
    let is_whole = |p: &Placed| placed.recipe(&p.key).is_some_and(Recipe::is_whole);
    others.placed.retain(|p| !is_whole(p) && placed.made_by_hand(&p.key).is_none());
    read_all(data_root, &others).map(drop)
}

/// The whole levels of `placed` that the player's pack does not have yet.
pub fn uncut(data_root: &Path, placed: &Placements) -> Vec<Recipe> {
    let index = Pack::open(data_root).map(|p| p.index).unwrap_or_default();
    let has = |r: &Recipe| {
        let row = index.get(&r.key);
        row.is_some_and(|row| row.summary.recipe.cuts_as(r))
    };
    let wholes = placed.recipes.iter().filter(|r| r.is_whole() && !has(r));
    wholes.cloned().collect()
}

/// The structures of `placed` as the pack has them, one for each placed, with
/// what each placed one's cuts left of it. One that the pack cut another way
/// is refused: the map would not be the one its maker built.
pub(crate) fn read_all(data_root: &Path, placed: &Placements) -> Result<Vec<Packed>> {
    read_with(data_root, placed, &BTreeMap::new())
}

/// The same with `known` in place of what the pack has by those keys.
pub(crate) fn read_with(
    data_root: &Path,
    placed: &Placements,
    known: &BTreeMap<String, Arc<Packed>>,
) -> Result<Vec<Packed>> {
    if placed.placed.is_empty() {
        return Ok(Vec::new());
    }
    let mut pack = None;
    let mut read: BTreeMap<&str, Packed> = BTreeMap::new();
    for p in &placed.placed {
        if read.contains_key(p.key.as_str()) || known.contains_key(&p.key) {
            continue;
        }
        if let Some(b) = placed.building(&p.key) {
            let own = building(data_root, &b.key).map_err(|why| {
                Error::Structure(format!(
                    "{} is not in this machine's buildings: open {} with the Building tool and place it again as number {} ({why})",
                    b.name, b.file, p.id
                ))
            })?;
            read.insert(&p.key, own);
            continue;
        }
        if let Some(made) = placed.made_by_hand(&p.key) {
            read.insert(&p.key, made.packed());
            continue;
        }
        let pack = match &mut pack {
            Some(pack) => pack,
            none => none.insert(Pack::open(data_root)?),
        };
        let packed = pack.read(&p.key)?;
        let recipe = placed.recipes.iter().find(|r| r.key == p.key);
        if !recipe.is_some_and(|r| r.cuts_as(&packed.summary.recipe)) {
            return Err(Error::Structure(format!(
                "the pack has {} cut another way than this map has it: `h2 structures pack --only {}` brings the pack up to date, and structure.place with `renew` takes the pack's cut",
                p.key, p.key
            )));
        }
        read.insert(&p.key, packed);
    }
    let whole = |key: &str| known.get(key).map_or_else(|| &read[key], |own| &**own);
    Ok(placed.placed.iter().map(|p| p.of(whole(&p.key))).collect())
}

/// `base` with every structure in it.
pub(crate) fn stand_in(
    data_root: &Path,
    base: Scene,
    options: &Options,
    placed: &Placements,
    structures: &[Packed],
) -> Result<Scene> {
    let own = buildings(data_root);
    // Of the pack's structures, and of the player's own buildings.
    let mut pictures = [BTreeMap::new(), BTreeMap::new()];
    let is_own = |p: &structure_pack::Placed| placed.building(&p.key).is_some();
    let by_hand = |p: &structure_pack::Placed| placed.made_by_hand(&p.key);
    let of_pack = placed.placed.iter().any(|p| !is_own(p) && by_hand(p).is_none());
    let pack = of_pack.then(|| Pack::open(data_root)).transpose()?;
    for (p, s) in placed.placed.iter().zip(structures) {
        if by_hand(p).is_some() {
            continue;
        }
        let from = if is_own(p) { Some(&own) } else { pack.as_ref() };
        let Some(from) = from else { continue };
        let read = &mut pictures[usize::from(is_own(p))];
        for file in s.materials.iter().filter_map(|m| m.picture.as_ref()) {
            if !read.contains_key(file) {
                read.insert(file.clone(), from.picture(file)?);
            }
        }
    }
    let mut out = base;
    for (p, packed) in placed.placed.iter().zip(structures) {
        let scene = if let Some(made) = by_hand(p) {
            scene_of(packed, &p.stand(), &|file| worn(data_root, &own, made, file))
        } else {
            let read = &pictures[usize::from(is_own(p))];
            scene_of(packed, &p.stand(), &|file| read.get(file).cloned())
        };
        out =
            join(&out, options, &scene).map_err(|e| Error::Structure(format!("{}: {e}", p.key)))?;
    }
    Ok(out)
}

/// The picture `file` of a face made by hand, from where the thing it was
/// joined to had it. Without it, as when that structure is in the pack no
/// longer, the face wears its shader where the map has that, and is said to
/// miss its material where it has not.
fn worn(data_root: &Path, own: &Pack, made: &Handmade, file: &str) -> Option<structure_import::Picture> {
    let is_own = made.looks.iter().any(|w| w.own && w.picture.as_deref() == Some(file));
    if is_own {
        return own.picture(file).ok();
    }
    Pack::open(data_root).ok()?.picture(file).ok()
}

/// `base` with every one of `standing` in it, their pictures left out: enough
/// to count what a map would take.
pub(crate) fn stand_bare(
    base: Scene,
    options: &Options,
    standing: &[(Stand, &Packed)],
) -> Result<Scene> {
    let mut out = base;
    for (stand, packed) in standing {
        let key = &packed.summary.recipe.key;
        let scene = scene_of(packed, stand, &|_| None);
        out = join(&out, options, &scene).map_err(|e| Error::Structure(format!("{key}: {e}")))?;
    }
    Ok(out)
}

/// A structure where it stands, in the game's axes and units: what is drawn,
/// and what is solid as the level had it, each placed object apart from the
/// rest.
fn scene_of(
    packed: &Packed,
    stand: &Stand,
    picture: &dyn Fn(&str) -> Option<structure_import::Picture>,
) -> Scene {
    let named = |name: String, picture, cut_out| structure_import::Material {
        name,
        colour: [1.0; 4],
        picture,
        two_sided: false,
        cut_out,
    };
    let mut materials: Vec<structure_import::Material> = packed
        .materials
        .iter()
        .map(|m| {
            let picture = m.picture.as_deref().and_then(picture);
            named(m.shader.clone(), picture, m.cut_out)
        })
        .collect();
    let faces = packed.faces.iter().map(|f| {
        let corners: [Corner; 3] = f
            .corners
            .map(|c| (stand.point(c.position), stand.vector(c.normal), c.uv));
        (corners, u32::from(f.material))
    });
    let drawn = mesh_of(&format!("structure {}", packed.summary.recipe.key), faces);

    let mut solid: BTreeMap<String, u32> = BTreeMap::new();
    // What is of no placed object is the structure's own, and first.
    let mut objects: BTreeMap<Option<u32>, Vec<(Vec<[f32; 3]>, u32)>> = BTreeMap::new();
    for s in &packed.collision.solids {
        let shader = s
            .material
            .map(|m| packed.collision.materials[usize::from(m)].as_str());
        let material = *solid
            .entry(solid_name(shader, s.flags))
            .or_insert_with_key(|name| {
                materials.push(named(name.clone(), None, false));
                materials.len() as u32 - 1
            });
        let ring = s.ring.iter().map(|p| stand.point(*p)).collect();
        objects.entry(s.placement).or_default().push((ring, material));
    }
    let mut meshes = vec![drawn];
    for (object, rings) in &objects {
        let rings = rings.iter().map(|(ring, m)| (ring.as_slice(), *m));
        meshes.push(match object {
            Some(number) => object_of(*number, rings),
            None => collision_of(rings),
        });
    }
    Scene {
        up: structure_import::Up::Z,
        metres: Some(structure_import::level::METRES_PER_UNIT),
        materials,
        meshes,
        notes: Vec::new(),
    }
}

/// The map `bytes` with the mark in it. A map that has no room for it is
/// refused: it is never written without.
pub(crate) fn marked(bytes: &[u8]) -> Result<Vec<u8>> {
    let unmarked = |e: &dyn std::fmt::Display| {
        Error::Structure(format!(
            "the map can't be marked as built from your disc: {e}"
        ))
    };
    let mut map = Map::from_reader(std::io::Cursor::new(bytes)).map_err(|e| unmarked(&e))?;
    let mut out = std::io::Cursor::new(Vec::with_capacity(bytes.len() + 4096));
    let mut editor = map.edit();
    editor
        .append_raw(&disc_mark::MARK, 16)
        .map_err(|e| unmarked(&e))?;
    editor.write_to(&mut out).map_err(|e| unmarked(&e))?;
    let out = out.into_inner();
    if !disc_mark::holds(&out) {
        return Err(unmarked(&"the mark is not in it"));
    }
    Ok(out)
}

/// Where a kind of thing is in a scenario.
pub(crate) fn block_of(kind: ThingKind) -> BlockKind {
    match kind {
        ThingKind::Scenery => BlockKind::Scenery,
        ThingKind::Machine => BlockKind::Machines,
        ThingKind::Control => BlockKind::Controls,
        ThingKind::Crate => BlockKind::Crates,
        ThingKind::Sound => BlockKind::SoundScenery,
        ThingKind::Light => BlockKind::LightFixtures,
        ThingKind::Decal => BlockKind::Decals,
        ThingKind::Teleporter | ThingKind::Flag => BlockKind::NetgameFlags,
        ThingKind::Start => BlockKind::StartingLocations,
        ThingKind::Vehicle => BlockKind::Vehicles,
        ThingKind::Weapon => BlockKind::Weapons,
        ThingKind::Equipment => BlockKind::Equipment,
        ThingKind::Pickup => BlockKind::NetgameEquipment,
    }
}

/// Puts the things of each structure in the open map, moves those of one that
/// was moved, and takes away those of one that is gone. One that was sliced
/// loses those of the other part, which brings them itself. `had` is what stood
/// there before. Anything the map maker has moved or deleted since is theirs,
/// and is left as it is.
pub(crate) fn bring(
    session: &mut Session,
    had: &Placements,
    placed: &mut Placements,
    structures: &[Packed],
    report: &mut Report,
) -> Result<()> {
    // A number can be given again once the last structure is taken away.
    let same = |p: &Placed, q: &Placed| (p.id, &p.key) == (q.id, &q.key);
    for gone in had
        .placed
        .iter()
        .filter(|p| !placed.placed.iter().any(|q| same(p, q)))
    {
        for thing in &gone.things {
            let block = block_of(thing.kind);
            let row = scenario(session)?;
            if let Some(index) = there(row, block, thing.at) {
                take_away(session, block, index)?;
            }
        }
    }
    for (p, packed) in placed.placed.iter_mut().zip(structures) {
        let stand = p.stand();
        let Some(before) = had.placed.iter().find(|q| same(p, q)) else {
            p.things = add(session, packed, &packed.things, &stand, report)?;
            continue;
        };
        let is_as = p.is_as(before);
        p.things.clear();
        for thing in &before.things {
            let row = scenario(session)?;
            let index = there(row, block_of(thing.kind), thing.at);
            let own = packed
                .things
                .iter()
                .find(|t| (t.kind, t.index) == (thing.kind, thing.index));
            let Some(index) = index else { continue };
            let Some(own) = own else {
                // A pack that cuts it another way leaves the thing to the map.
                if !is_as {
                    take_away(session, block_of(thing.kind), index)?;
                }
                continue;
            };
            let own = own.stood(&stand);
            if before.stand() != stand {
                let ops = stood(row, &own, index);
                apply(session, "Move a structure's thing", ops)?;
            }
            p.things.push(Brought {
                at: own.at,
                ..*thing
            });
        }
        if !is_as {
            let came = newly(p, before, &packed.things);
            p.things.extend(add(session, packed, &came, &stand, report)?);
        }
    }
    report.things = placed.placed.iter().map(|p| p.things.len()).sum();
    Ok(())
}

fn take_away(session: &mut Session, block: BlockKind, index: usize) -> Result<()> {
    let ops = vec![Op::Remove { block, index }];
    apply(session, "Take a structure's thing away", ops)
}

/// Those of `things`, which `p` has, that it did not have as it was `before`:
/// it was one part of a slice and is whole again, or what a game is played
/// with is asked for.
fn newly(p: &Placed, before: &Placed, things: &[Thing]) -> Vec<Thing> {
    let had = Left::new(&before.cuts);
    let own = |at: [f32; 3]| std::array::from_fn(|k| at[k] + p.middle[k]);
    let was = |t: &Thing| had.owns(own(t.at)) && before.played.brings(t.kind);
    things.iter().filter(|t| !was(t)).cloned().collect()
}

fn scenario(session: &Session) -> Result<&Scenario> {
    session
        .scenario()
        .ok_or_else(|| Error::Place("the rebuilt map has no scenario".into()))
}

fn apply(session: &mut Session, label: &str, ops: Vec<Op>) -> Result<()> {
    let command = Command {
        label: label.into(),
        ops,
        merge: None,
    };
    session
        .apply(command)
        .map_err(|e| Error::Place(format!("{label}: {e}")))
}

/// The row of `block` that is just at `at`.
fn there(scenario: &Scenario, block: BlockKind, at: [f32; 3]) -> Option<usize> {
    let rows = scenario.block(block);
    let field = rows.def.role(Role::Position)?.name;
    (0..rows.len()).find(|i| {
        let place = scenario.get(block, *i, field).ok().and_then(Value::as_vec3);
        place.is_some_and(|p| (0..3).all(|k| (p[k] - at[k]).abs() < 1e-3))
    })
}

fn set(block: BlockKind, index: usize, field: &'static str, value: Value) -> Op {
    Op::Set(SetField {
        block,
        index,
        field,
        value,
    })
}

/// What gives row `index` the place and the turn of `thing`, and all else of
/// it that goes with where it stands.
fn stood(scenario: &Scenario, thing: &Thing, index: usize) -> Vec<Op> {
    let block = block_of(thing.kind);
    let def = scenario.block(block).def;
    let mut ops = Vec::new();
    if let Some(f) = def.role(Role::Position) {
        ops.push(set(block, index, f.name, Value::Vec3(thing.at)));
    }
    if let Some(f) = def.role(Role::Rotation) {
        ops.push(set(block, index, f.name, Value::Vec3(thing.turn)));
    } else if let Some(f) = def.role(Role::Facing) {
        ops.push(set(block, index, f.name, Value::Float(thing.turn[0])));
    }
    for (name, value) in &thing.fields {
        let turns =
            matches!(value, Field::Place(_)) || (thing.kind == ThingKind::Decal && name == "yaw");
        if let Some(f) = def.field(name).filter(|f| turns && f.editable) {
            ops.push(set(block, index, f.name, value_of(*value)));
        }
    }
    ops
}

fn value_of(field: Field) -> Value {
    match field {
        Field::Whole(n) => Value::Int(n),
        Field::Real(x) => Value::Float(x),
        Field::Place(p) => Value::Vec3(p),
    }
}

/// Adds `things` of a structure. One whose tag the map does not hold stays out
/// and is said.
fn add(
    session: &mut Session,
    packed: &Packed,
    things: &[Thing],
    stand: &Stand,
    report: &mut Report,
) -> Result<Vec<Brought>> {
    let name = &packed.summary.recipe.name;
    let mut out = Vec::new();
    let mut numbers = Numbers::default();
    let mut missing: BTreeMap<String, usize> = BTreeMap::new();
    for thing in things {
        let thing = thing.stood(stand);
        let mut numbers_now = numbers.clone();
        let ops = match row(scenario(session)?, &thing, &mut numbers_now) {
            Ok(ops) => ops,
            Err(why) => {
                *missing.entry(why).or_default() += 1;
                continue;
            }
        };
        match apply(session, "Bring a structure's thing", ops) {
            Ok(()) => {
                numbers = numbers_now;
                out.push(Brought {
                    kind: thing.kind,
                    index: thing.index,
                    at: thing.at,
                });
            }
            Err(e) => *missing.entry(e.to_string()).or_default() += 1,
        }
    }
    report
        .left_out
        .extend(missing.into_iter().map(|(why, n)| match n {
            1 => format!("{name}: {why}"),
            n => format!("{name}: {why} ({n} of them)"),
        }));
    Ok(out)
}

/// The numbers a structure's things share with each other, as this map has
/// them: device groups, and the two ends of a teleporter.
#[derive(Clone, Default)]
struct Numbers {
    groups: BTreeMap<i64, usize>,
    channels: BTreeMap<i64, i64>,
}

/// The field of a block that names a tag itself, as what lies about in a
/// multiplayer game does. The others name a row of a palette.
fn names_its_tag(scenario: &Scenario, block: BlockKind) -> Option<&'static str> {
    let def = scenario.block(block).def;
    if def.palette.is_some() {
        return None;
    }
    let named = def.fields.iter().find(|f| f.ty == FieldType::TagRef);
    named.map(|f| f.name)
}

/// The tag of `thing` as the map holds it.
fn held_by(scenario: &Scenario, thing: &Thing) -> std::result::Result<TagRef, String> {
    let is = |t: &scenario_edit::scenario::TagInfo| t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&thing.tag));
    let found = scenario.tags.iter().find(|(_, t)| PICKUPS.contains(&t.group.0) && is(t));
    let leaf = thing.tag.rsplit('\\').next().unwrap_or_default();
    let found = found.ok_or_else(|| format!("the map does not have the {} {leaf}", thing.kind.name()))?;
    Ok(TagRef {
        group: found.1.group,
        id: *found.0,
    })
}

/// The operations that put `thing` in the scenario, or why it can't be.
fn row(
    scenario: &Scenario,
    thing: &Thing,
    numbers: &mut Numbers,
) -> std::result::Result<Vec<Op>, String> {
    let block = block_of(thing.kind);
    let rows = scenario.block(block);
    let (def, index) = (rows.def, rows.len());
    let mut ops = Vec::new();
    let mut fields: Vec<(&'static str, Value)> = Vec::new();
    let own = names_its_tag(scenario, block).filter(|_| !thing.tag.is_empty());
    if let Some(f) = own {
        fields.push((f, Value::Tag(held_by(scenario, thing)?)));
    } else if !thing.tag.is_empty() {
        let takes = |group: [u8; 4]| {
            def.palette
                .as_ref()
                .is_some_and(|p| p.groups.contains(&group))
        };
        let held = scenario.tags.iter().find(|(_, t)| {
            takes(t.group.0)
                && t.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&thing.tag))
        });
        let slot = held.and_then(|(id, _)| scenario.palette_slot(*id));
        let leaf = thing.tag.rsplit('\\').next().unwrap_or_default();
        let slot = slot
            .filter(|s| s.kind == block)
            .ok_or_else(|| format!("the map does not have the {} {leaf}", thing.kind.name()))?;
        ops.extend(slot.op());
        if let Some(f) = def.role(Role::PaletteIndex) {
            fields.push((f.name, Value::Int(i64::from(slot.index))));
        }
    }
    let entry = scenario
        .new_entry(block, None, Some(thing.at))
        .map_err(|e| e.to_string())?;
    if let Some(f) = def.role(Role::Scale) {
        fields.push((f.name, Value::Float(thing.scale)));
    }
    for (name, value) in &thing.fields {
        let Some(f) = def.field(name).filter(|f| f.editable) else {
            continue;
        };
        let value = match *value {
            Field::Whole(n) if GROUPS.contains(&name.as_str()) && n >= 0 => {
                let fresh = scenario.block(BlockKind::DeviceGroups).len() + groups_added(&ops);
                let group = *numbers.groups.entry(n).or_insert(fresh);
                if group == fresh {
                    // What it is in has power, and stands shut.
                    let on = if name == GROUPS[0] { 1.0f32 } else { 0.0 };
                    let mut entry = (scenario.new_entry(BlockKind::DeviceGroups, None, None))
                        .map_err(|e| e.to_string())?;
                    let groups = scenario.block(BlockKind::DeviceGroups).def;
                    if let Some(f) = groups.field("initial value") {
                        let at = f.offset as usize;
                        entry[at..at + 4].copy_from_slice(&on.to_le_bytes());
                    }
                    ops.push(Op::Add {
                        block: BlockKind::DeviceGroups,
                        entry,
                    });
                }
                Value::Int(group as i64)
            }
            Field::Whole(n) if thing.kind == ThingKind::Teleporter && name == CHANNEL => {
                let free = free_channel(scenario, numbers);
                Value::Int(*numbers.channels.entry(n).or_insert(free))
            }
            other => value_of(other),
        };
        fields.push((f.name, value));
    }
    ops.push(Op::Add { block, entry });
    ops.extend(stood(scenario, thing, index));
    ops.extend(
        fields
            .into_iter()
            .map(|(field, value)| set(block, index, field, value)),
    );
    Ok(ops)
}

fn groups_added(ops: &[Op]) -> usize {
    let is_group = |op: &&Op| {
        matches!(
            op,
            Op::Add {
                block: BlockKind::DeviceGroups,
                ..
            }
        )
    };
    ops.iter().filter(is_group).count()
}

/// The lowest teleporter channel nothing in the map or the structure has.
fn free_channel(scenario: &Scenario, numbers: &Numbers) -> i64 {
    let block = BlockKind::NetgameFlags;
    let whole = |i: usize, field: &str| scenario.get(block, i, field).ok().and_then(Value::as_int);
    let used: Vec<i64> = (0..scenario.block(block).len())
        .filter(|i| {
            let is = whole(*i, FLAG_TYPE);
            is.is_some_and(|t| structure_pack::along::TELEPORTER.contains(&t))
        })
        .filter_map(|i| whole(i, CHANNEL))
        .chain(numbers.channels.values().copied())
        .collect();
    (0..).find(|n| !used.contains(n)).unwrap_or_default()
}

#[cfg(test)]
#[path = "placed_tests.rs"]
mod tests;
