//! Retail ground read from the disc: a level's walkable natural ground cut
//! into 64 wu heightfield windows (`pathfind::terrain`) with every scenery
//! placement, shared by `h2 playspace terrain` and the in-game Director,
//! which reads its style family's levels once per data folder and keeps
//! the windows in a cache there (`<data>/director/retail-ground/`).
//! The windows carry retail geometry: the cache lives under the player's
//! data folder, never in the repo.
//! Design: docs/apps/studio-director/retail-ground.md.

use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use pathfind::metrics::{self, GROUNDS};
use pathfind::terrain::{self, N, Sampler, Window};
use scenario_edit::collision_view::{CollisionSurface, LevelCollision};
use scenario_edit::{BlockKind, Scenario};

use super::retail_ground::Style;

/// A single floor surface larger than this is a boundary plane under or
/// around the level (the gas mine's, the tutorial's), not ground anyone
/// stands on.
pub const MAX_FLOOR_AREA: f32 = 4096.;
/// Windows are cut on this lattice, wu: campaign levels, then multiplayer
/// maps, whose ground is small and broken, so their windows overlap.
const STRIDE: [f32; 2] = [64., 32.];
/// A window keeps when this share of its samples has floor (campaign,
/// multiplayer)...
const MIN_FILL: [f32; 2] = [0.4, 0.25];
/// ...at most this share of its floor is covered...
const MAX_INSIDE: f32 = 0.15;
/// ...and at most this share of its floor is built.
const MAX_BUILT: f32 = 0.3;
/// The ground label of built surfaces.
const BUILT: u8 = 5;

/// One scenery placement: tag path (or `instance:<name>`), position, yaw,
/// scale.
pub type Scenery = (String, [f32; 3], f32, f32);

/// The style family a level's outdoor ground belongs to.
pub fn family_of(map: &str) -> &str {
    match map {
        "05a_deltaapproach" | "05b_deltatowers" | "06a_sentinelwalls" | "08a_deltacliffs" | "08b_deltacontrol" => "delta",
        "coagulation" | "zanzibar" | "03a_oldmombasa" | "beavercreek" => "beach",
        "ascension" => "ascension",
        other => other,
    }
}

/// The levels the Director reads for a style's ground.
pub fn family_maps(style: Style) -> &'static [&'static str] {
    match style {
        Style::Delta => &["05a_deltaapproach", "05b_deltatowers"],
        Style::Beach => &["03a_oldmombasa", "coagulation", "zanzibar"],
        Style::Ascension => &["ascension"],
    }
}

/// A map's natural outdoor windows and every scenery placement. `log`
/// gets one line per step.
pub fn sample<R: Read + Seek>(map: &mut map::Map<R>, name: &str, log: &mut dyn FnMut(String)) -> Result<(Vec<Window>, Vec<Scenery>), String> {
    let level = LevelCollision::read(map, &[]).map_err(|e| format!("read {name}'s collision: {e}"))?;
    for (i, why) in &level.errors {
        log(format!("{name}: BSP {i} skipped: {why}"));
    }
    let mut refs: Vec<Option<Vec<tags::pathfinding::Ref>>> = Vec::new();
    for &id in &level.bsps {
        refs.push(tags::pathfinding::PathfindingData::read(map, id).ok().flatten().map(|pf| pf.refs));
    }
    let campaign = refs.iter().any(Option::is_some);
    let walkable = |s: &CollisionSurface| refs.get(s.bsp).and_then(|r| r.as_ref()).and_then(|r| r.get(s.surface)).is_some_and(|r| *r != tags::pathfinding::Ref::NONE);
    let visible = grounds(map, &level, None);
    let seen: Vec<_> = level.surfaces.iter().zip(&visible).filter(|(s, g)| g.is_some() && s.flags & 0x02 == 0 && s.area() <= MAX_FLOOR_AREA).collect();
    let floors: Vec<(Vec<[f32; 3]>, u8)> = seen
        .iter()
        .filter(|(s, _)| if campaign { s.instance.is_none() && walkable(s) } else { s.normal()[2] >= metrics::FLOOR_COS })
        .map(|(s, g)| (s.ring.clone(), g.unwrap_or(0)))
        .collect();
    let solids: Vec<Vec<[f32; 3]>> = seen.iter().map(|(s, _)| s.ring.clone()).collect();
    log(format!("{name}: {} floor surfaces, {} visible", floors.len(), solids.len()));
    let sampler = Sampler::new(&floors, &solids);
    let windows: Vec<Window> = sampler
        .windows(STRIDE[usize::from(!campaign)], MIN_FILL[usize::from(!campaign)], MAX_INSIDE)
        .into_iter()
        .filter(|w| {
            let floor = w.heights.iter().filter(|z| !z.is_nan()).count().max(1);
            let built = w.ground.iter().zip(&w.heights).filter(|(g, z)| **g == BUILT && !z.is_nan()).count();
            built as f32 / floor as f32 <= MAX_BUILT
        })
        .collect();
    let mut by_ground = [0usize; GROUNDS.len()];
    for w in &windows {
        w.ground.iter().zip(&w.heights).filter(|(_, z)| !z.is_nan()).for_each(|(g, _)| by_ground[usize::from(*g).min(GROUNDS.len() - 1)] += 1);
    }
    log(format!("{name}: window floor samples by ground {:?}", GROUNDS.iter().zip(by_ground).collect::<Vec<_>>()));

    let mut scenery = Vec::new();
    match Scenario::read(map) {
        Ok(scenario) => {
            // Every object block that places props: scenery, crates, machines.
            for kind in [BlockKind::Scenery, BlockKind::Crates, BlockKind::Machines] {
                let before = scenery.len();
                for i in 0..scenario.block(kind).len() {
                    let Some(tag) = scenario.object_tag(kind, i) else { continue };
                    let Some(path) = map.tag(tag.id).ok().and_then(|t| t.name.clone()) else { continue };
                    let get = |f: &str| scenario.get(kind, i, f).ok();
                    let Some(pos) = get("position").and_then(|v| v.as_vec3()) else { continue };
                    let yaw = get("rotation").and_then(|v| v.as_vec3()).map_or(0., |r| r[0]);
                    let scale = get("scale").and_then(|v| v.as_f32()).unwrap_or(0.);
                    scenery.push((path, pos, yaw, scale));
                }
                log(census(name, &format!("{kind:?}"), &scenery[before..]));
            }
        }
        Err(e) => log(format!("{name}: no scenario placements: {e}")),
    }
    let objects = scenery.len();
    for &id in &level.bsps {
        scenery.extend(instances(map, id).unwrap_or_default());
    }
    log(format!("{name}: {objects} scenery, crate and machine objects, {} instanced geometry placements", scenery.len() - objects));
    log(census(name, "instanced geometry", &scenery[objects..]));
    Ok((windows, scenery))
}

/// The ground type of every collision surface, from the shader its
/// structure collision material names (`sbsp` +0x0c, 0x14-byte rows, the
/// shader's tag reference at +0 and again at +0xc). `None` is a surface
/// whose material names no shader: an unseen boundary. Instanced geometry
/// has no row here and stays unknown.
pub fn grounds<R: Read + Seek>(map: &mut map::Map<R>, level: &LevelCollision, bsp: Option<usize>) -> Vec<Option<u8>> {
    let mut per_bsp: Vec<Vec<Option<u8>>> = Vec::new();
    for &id in &level.bsps {
        let mut read = || -> Option<Vec<Option<u8>>> {
            let address = map.tag(id).ok()?.location?.address;
            let bytes = map.read_tag_bytes(id).ok()?;
            let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
            let (count, at) = (u32_at(0x0c)? as usize, u32_at(0x10)?.checked_sub(address)? as usize);
            // Each row names its shader twice; on disc maps the first
            // reference is null and the second (+0xc) carries it.
            let shaders: Vec<u32> = (0..count)
                .map(|i| {
                    let row = at + i * 0x14;
                    u32_at(row + 0x10).filter(|&id| id != u32::MAX).or_else(|| u32_at(row + 4)).unwrap_or(u32::MAX)
                })
                .collect();
            Some(
                shaders
                    .into_iter()
                    .map(|s| (s != u32::MAX).then(|| map.tag(map::TagId(s)).ok().and_then(|t| t.name.clone()).map_or(0, |n| metrics::ground_of(&n))))
                    .collect(),
            )
        };
        per_bsp.push(read().unwrap_or_default());
    }
    level
        .surfaces
        .iter()
        .filter(|s| bsp.is_none_or(|b| s.bsp == b))
        .map(|s| match s.instance {
            Some(_) => Some(0),
            None => per_bsp.get(s.bsp).and_then(|m| m.get(usize::from(s.material))).copied().unwrap_or(Some(0)),
        })
        .collect()
}

/// Every instanced geometry placement of a structure BSP, named
/// `instance:<its string id>` so the classes read it like a scenery tag.
/// The name is the string id at `+0x50` of the 0x58-byte placement.
fn instances<R: Read + Seek>(map: &mut map::Map<R>, id: map::TagId) -> Option<Vec<Scenery>> {
    use tags::structure::{InstancedGeometryInstance, instance_definitions};
    let address = map.tag(id).ok()?.location?.address;
    let bytes = map.read_tag_bytes(id).ok()?;
    let view = tags::geometry::TagView::new(&bytes, address);
    let defs = instance_definitions(&view).ok()?;
    let placements = InstancedGeometryInstance::placements(&view, defs.len()).ok()?;
    let strings = map.strings();
    let name_at = |raw: &[u8], o: usize| -> Option<String> {
        let v = u32::from_le_bytes(raw.get(o..o + 4)?.try_into().ok()?);
        strings.get((v & 0xff_ffff) as usize).cloned().flatten().filter(|_| v != 0 && v != u32::MAX)
    };
    Some(
        placements
            .iter()
            .map(|p| {
                let name = name_at(&p.raw, 0x50).unwrap_or_else(|| format!("definition_{}", p.definition));
                let f = p.basis[0];
                (format!("instance:{name}"), p.position, f[1].atan2(f[0]), p.scale)
            })
            .collect(),
    )
}

/// How many placements of a block fall in each class, so a level's
/// dressing can be traced to where it lives (objects or instances).
fn census(name: &str, block: &str, placed: &[Scenery]) -> String {
    let mut classes = [0usize; terrain::CLASSES.len()];
    placed.iter().for_each(|(t, ..)| classes[terrain::class_of(t)] += 1);
    format!("{name}: {block}: {} placements by class {:?}", placed.len(), terrain::CLASSES.iter().zip(classes).collect::<Vec<_>>())
}

/// The cache file of a style's windows under `data`.
pub fn cache_path(data: &Path, style: Style) -> PathBuf {
    data.join("director").join("retail-ground").join(format!("{}.bin", style.name()))
}

/// A style's windows with the level each came from: read from the cache
/// under `data` when it is there, else sampled from `disc`'s levels and
/// written to the cache.
pub fn load(disc: &Path, data: &Path, style: Style, log: &mut dyn FnMut(String)) -> Result<Vec<(String, Window)>, String> {
    let path = cache_path(data, style);
    if let Ok(bytes) = std::fs::read(&path) {
        match decode(&bytes) {
            Some(windows) => return Ok(windows),
            None => log(format!("{}: unreadable, reading the disc again", path.display())),
        }
    }
    let mut windows = Vec::new();
    for &name in family_maps(style) {
        let mut map = cli_common::load_map(name, Some(disc.to_owned())).map_err(|e| format!("open {name}: {e:#}"))?;
        let (got, _) = sample(&mut map, name, log)?;
        windows.extend(got.into_iter().map(|w| (name.to_owned(), w)));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, encode(&windows)).map_err(|e| format!("write {}: {e}", path.display()))?;
    log(format!("{} windows of {} cached in {}", windows.len(), style.name(), path.display()));
    Ok(windows)
}

const MAGIC: &[u8; 8] = b"H2RGW001";

/// The windows as bytes: [`MAGIC`], a count, then per window the level's
/// name (length, bytes), origin, fill, inside, and the heights, tops and
/// ground at every sample, little-endian.
pub fn encode(windows: &[(String, Window)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend((windows.len() as u32).to_le_bytes());
    for (name, w) in windows {
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        for v in [w.origin[0], w.origin[1], w.fill, w.inside] {
            out.extend(v.to_le_bytes());
        }
        w.heights.iter().chain(&w.tops).for_each(|v| out.extend(v.to_le_bytes()));
        out.extend(&w.ground);
    }
    out
}

/// [`encode`]'s windows back; `None` when the bytes are not a whole cache.
pub fn decode(bytes: &[u8]) -> Option<Vec<(String, Window)>> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> {
        let s = bytes.get(at..at + n)?;
        at += n;
        Some(s)
    };
    if take(MAGIC.len())? != MAGIC {
        return None;
    }
    let u32_of = |s: &[u8]| u32::from_le_bytes(s.try_into().unwrap());
    let count = u32_of(take(4)?) as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len = u32_of(take(4)?) as usize;
        let name = String::from_utf8(take(len)?.to_vec()).ok()?;
        let f = |s: &[u8]| f32::from_le_bytes(s.try_into().unwrap());
        let head = take(16)?;
        let [ox, oy, fill, inside] = std::array::from_fn(|i| f(&head[i * 4..i * 4 + 4]));
        let floats = take(N * N * 8)?;
        let heights = floats[..N * N * 4].chunks_exact(4).map(f).collect();
        let tops = floats[N * N * 4..].chunks_exact(4).map(f).collect();
        let ground = take(N * N)?.to_vec();
        out.push((name, Window { origin: [ox, oy], heights, tops, ground, fill, inside }));
    }
    (at == bytes.len()).then_some(out)
}
