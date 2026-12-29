//! Halo 3's plants as the disc has them, and the Halo 2 tags they are to
//! become (docs/games/h3/plants.md). Read only.
//!
//! ```text
//! cargo run --release -p h3-import --example h3_plants -- disc/halo3.iso disc/h3x <h2 tags folder> [map ...]
//! ```
//!
//! - `map`: each structure's sets, with how many plants, their kinds, size,
//!   turn, light and how they lie in their group's box;
//! - `set`: each set once, with its model's meshes and buffers;
//! - `h2`: Halo 2's own sets that draw models, their shaders and one in full.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use h3_convert::plants::{self, Packed};
use h3_import::DiscRef;
use h3_import::h3_store_import::{SourceReader, playable};
use h3_import::h3_store_maps::{Maps, loose_maps};
use h3_map::FourCc;
use h3_map::resource::MapSet;
use map::FourCC;
use tags::repo::{TagKey, TagSource, Value};

type Fail = Box<dyn std::error::Error>;

fn main() -> Result<(), Fail> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [iso, packs, halo2, only @ ..] = args.as_slice() else {
        return Err("give the Halo 3 disc, the map packs' folder and the Halo 2 tags' folder".into());
    };
    if let Err(why) = halo2_sets(Path::new(halo2)) {
        println!("h2: NOT READ: {why}");
    }
    let disc = DiscRef::Path(PathBuf::from(iso));
    let loose = loose_maps(Path::new(packs));
    let maps = Maps { disc: &disc, loose: &loose };
    let index = std::sync::Arc::new(maps.resource_index(|line| eprintln!("{line}"))?);
    let stems = if only.is_empty() { playable(maps)? } else { only.to_vec() };
    let mut seen = BTreeSet::new();
    let mut total = 0;
    for stem in stems {
        let maps = Maps { disc: &disc, loose: &loose };
        let went = maps.open_set(&stem).map_err(Fail::from).and_then(|mut set| {
            set.resources = Some(index.clone());
            map(&mut set, &stem, &mut seen)
        });
        match went {
            Ok(plants) => total += plants,
            Err(why) => println!("map {stem}: NOT READ: {why}"),
        }
    }
    println!("total {total} plants, {} sets", seen.len());
    Ok(())
}

/// Least, mean and greatest.
#[derive(Clone, Copy)]
struct Span(f32, f64, f32, usize);

impl Span {
    const NONE: Self = Self(f32::MAX, 0.0, f32::MIN, 0);

    fn take(&mut self, v: f32) {
        *self = Self(self.0.min(v), self.1 + f64::from(v), self.2.max(v), self.3 + 1);
    }
}

impl std::fmt::Display for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.3}/{:.3}/{:.3}", self.0, self.1 / self.3.max(1) as f64, self.2)
    }
}

/// `+z` turned by `q` (`i, j, k, w`), over its size: where the plant's top is.
fn up(q: [f32; 4]) -> f32 {
    let [x, y, z, w] = q;
    (w * w + z * z - x * x - y * y) / (x * x + y * y + z * z + w * w).max(1e-6)
}

/// What is said of one set's plants in one structure.
struct Laid {
    groups: usize,
    kinds: BTreeMap<u8, usize>,
    size: Span,
    up: Span,
    /// [`up`] were the quaternion's bytes the other way round.
    other_up: Span,
    motion: Span,
    light: Span,
    /// Furthest plant from its group's centre over the group's radius, the
    /// box's size taken whole and as a 65,535th.
    reach: [Span; 2],
    first: Option<Packed>,
}

fn map(set: &mut MapSet<SourceReader>, stem: &str, seen: &mut BTreeSet<String>) -> Result<usize, Fail> {
    let mut total = 0;
    let fourcc = |g: &str| FourCc::new(g).expect("fourcc");
    for id in set.main.tags_of_group(fourcc("sbsp")) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let tag = set.main.read_typed(id)?;
        let sets = plants::sets(&tag.root)?;
        let groups = plants::groups(&tag.root)?;
        let clusters = tag.root.block("clusters").map_or(0, <[_]>::len);
        let count: usize = groups.iter().map(|g| g.count).sum();
        println!("map {stem} {name}: {count} plants, {} groups, {} sets, {clusters} clusters", groups.len(), sets.len());
        total += count;
        if groups.is_empty() {
            continue;
        }
        let buffers = match plants::buffers(set, id, &tag.root) {
            Ok(b) => b,
            Err(why) => {
                println!("  NOT READ: {why}");
                continue;
            }
        };
        let shapes: BTreeSet<_> = buffers.vertex.iter().map(|b| (b.declaration, b.stride)).collect();
        println!("  buffers: {} vertex {shapes:?}, {} index", buffers.vertex.len(), buffers.index.len());
        let g = &groups[0];
        println!("  first group: {g:?}");
        let mut laid: BTreeMap<usize, Laid> = BTreeMap::new();
        let mut cells: BTreeMap<[i32; 3], usize> = BTreeMap::new();
        for g in &groups {
            let bytes = match plants::instances(&buffers, g) {
                Ok(b) => b,
                Err(why) => {
                    println!("  NOT READ: {why}");
                    continue;
                }
            };
            let of = laid.entry(g.set).or_insert_with(|| Laid {
                groups: 0,
                kinds: BTreeMap::new(),
                size: Span::NONE,
                up: Span::NONE,
                other_up: Span::NONE,
                motion: Span::NONE,
                light: Span::NONE,
                reach: [Span::NONE; 2],
                first: None,
            });
            of.groups += 1;
            let mut far = [0.0f32; 2];
            for p in plants::packed(bytes) {
                of.first.get_or_insert(p);
                *of.kinds.entry(p.kind).or_default() += 1;
                of.size.take(p.scale());
                let q = p.quaternion();
                of.up.take(up(q));
                of.other_up.take(up([q[3], q[2], q[1], q[0]]));
                of.motion.take(f32::from(p.motion) / 256.0);
                let [r, green, b] = p.light();
                of.light.take((r + green + b) / 3.0);
                let at = |by: f32| -> [f32; 3] { std::array::from_fn(|k| g.least[k] + f32::from(p.place[k]) * by * g.step[k]) };
                for (far, by) in far.iter_mut().zip([1.0 / 65535.0, 1.0]) {
                    let d: f32 = at(by).iter().zip(g.centre).map(|(a, c)| (a - c) * (a - c)).sum();
                    *far = far.max(d.sqrt());
                }
                let by = if g.step.iter().any(|s| *s > 0.1) { 1.0 / 65535.0 } else { 1.0 };
                *cells.entry(at(by).map(|v| (v / 8.0).floor() as i32)).or_default() += 1;
            }
            for (reach, far) in of.reach.iter_mut().zip(far) {
                reach.take(far / g.radius.max(1e-6));
            }
        }
        println!("  most in one 8-unit cell: {}, {} cells", cells.values().max().unwrap_or(&0), cells.len());
        for (at, l) in laid {
            let id = sets.get(at).copied().flatten();
            let path = id.and_then(|id| set.main.tag_name(id)).unwrap_or("no such set").to_owned();
            println!(
                "  {at} {path}: {} groups, kinds {:?}, size {}, up {} (or {}), motion {}, light {}, reach {} (or {}), first {:?}",
                l.groups, l.kinds, l.size, l.up, l.other_up, l.motion, l.light, l.reach[0], l.reach[1], l.first.unwrap_or_default(),
            );
        }
    }
    for id in plants::all(&set.main) {
        let path = set.main.tag_name(id).unwrap_or("?").to_owned();
        if seen.contains(&path) {
            continue;
        }
        match describe(set, id) {
            Ok(()) => {
                seen.insert(path);
            }
            Err(why) => println!("set {path} on {stem}: NOT READ: {why}"),
        }
    }
    Ok(total)
}

fn describe(maps: &mut MapSet<SourceReader>, id: h3_map::TagId) -> Result<(), Fail> {
    let set = plants::set(&mut maps.main, id)?;
    let source = plants::source(maps, set.model)?;
    let texture = set.texture.and_then(|t| maps.main.tag_name(t)).unwrap_or("none").to_owned();
    println!("set {}: {:?}, two sided {}, fade {:?}, shade {:?}, texture {texture}", set.path, set.look, set.is_two_sided, set.fade, set.shade);
    println!("  kinds {:?}", set.kinds);
    println!("  model {}: bounds {:?}{}", source.path, source.compression, source.losses.concat());
    let tag = maps.main.read_typed(set.model)?;
    let names = tag.root.block("instance_placements").map_or(0, <[_]>::len);
    for (i, (m, raw)) in source.meshes.iter().zip(tag.root.block("meshes").unwrap_or_default()).enumerate() {
        let slots: Vec<String> = m.vertex_buffers.iter().enumerate().filter(|(_, b)| **b >= 0).map(|(slot, b)| {
            source.buffers.vertex.get(*b as usize).map_or(format!("{slot}: missing {b}"), |b| format!("{slot}: decl {} x{} n {}", b.declaration, b.stride, b.count))
        }).collect();
        let index = usize::try_from(m.index_buffer).ok().and_then(|i| source.buffers.index.get(i)).map(|b| (b.primitive, b.indices.len()));
        let parts: Vec<_> = m.parts.iter().map(|p| (p.material, p.index_start, p.index_count)).collect();
        let subparts: Vec<_> = raw.block("subparts").unwrap_or_default().iter().map(|s| (s.int("index_start").unwrap_or(-1), s.int("index_count").unwrap_or(-1))).collect();
        println!(
            "  mesh {i}: type {:?}, flags {:?}, primitive {}, index {index:?}, {slots:?}, parts {parts:?}, subparts {subparts:?}, {names} instance placements",
            raw.enum_name("vertex_type"), raw.flag_names("mesh_flags").unwrap_or_default(), m.primitive,
        );
        let bounds = source.compression.get(i).or(source.compression.first());
        if i > 0 {
            continue;
        }
        let buffer = usize::try_from(m.vertex_buffers[0]).ok().and_then(|b| source.buffers.vertex.get(b));
        if let (Some(buffer), Some(bounds)) = (buffer, bounds) {
            match plants::vertices(buffer, bounds) {
                Ok(v) => {
                    for v in v.iter().take(8) {
                        println!("    {:.3?} uv {:.3?} n {:.3?}", v.position, v.texcoord, v.normal);
                    }
                }
                Err(why) => println!("    {why}"),
            }
        }
    }
    Ok(())
}

/// Each Halo 2 set with a class of models, with its shaders, and one set and
/// each of its kinds of shader in full.
fn halo2_sets(root: &Path) -> Result<(), Fail> {
    let mut repo = tags::repo::TagRepo::gameplay(root, map::CacheType::Multiplayer)?;
    let mut keys: Vec<TagKey> = repo.keys().into_iter().filter(|k| k.group == FourCC(*b"DECR")).collect();
    keys.sort();
    println!("h2: {} sets", keys.len());
    let mut stems: BTreeMap<String, Vec<TagKey>> = BTreeMap::new();
    let mut shown = false;
    for key in keys {
        let Some(set) = repo.read(&key)? else { continue };
        let Some(tree) = set.tree() else { continue };
        let root = &tree.nodes[0];
        let child = |at: u32| {
            root.fields.iter().find_map(|(o, v)| match v {
                Value::Block(c) if *o == at => tree.nodes.get(*c as usize),
                _ => None,
            })
        };
        let kinds: Vec<u8> = child(0x10).map(|c| c.bytes.chunks_exact(0x14).map(|c| c[4]).collect()).unwrap_or_default();
        if !kinds.contains(&0) {
            continue;
        }
        let shaders: Vec<TagKey> = child(0).map(|c| c.fields.iter().filter_map(|(_, v)| match v {
            Value::Ref(k) => Some(k.clone()),
            _ => None,
        }).collect()).unwrap_or_default();
        let light = root.bytes.get(8..16).map(|b| [0, 4].map(|o| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])));
        println!("h2 {key}: classes {kinds:?}, light {light:?}, {} meshes, {} vertices", child(0x18).map_or(0, |c| c.count), child(0x20).map_or(0, |c| c.count));
        for shader in &shaders {
            let stem = repo.read(shader)?.and_then(|s| s.references().into_iter().find(|k| k.group == FourCC(*b"stem")));
            let stem = stem.map_or("none".to_owned(), |k| k.path);
            println!("    {shader} <- {stem}");
            stems.entry(stem).or_default().push(shader.clone());
        }
        if !shown {
            shown = true;
            for line in tags::repo::canonical(&set).iter().take(24) {
                println!("    | {}", line.chars().take(420).collect::<String>());
            }
        }
    }
    for (stem, shaders) in stems {
        println!("h2 stem {stem}: {} shaders", shaders.len());
        if let Some(tag) = repo.read(&shaders[0])? {
            println!("  {}", shaders[0]);
            for line in tags::repo::canonical(&tag) {
                println!("  | {}", line.chars().take(700).collect::<String>());
            }
        }
    }
    Ok(())
}
