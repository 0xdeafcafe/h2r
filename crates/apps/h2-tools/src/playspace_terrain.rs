//! `h2 playspace terrain MAP... --out FILE [--stats FILE]`: retail levels'
//! walkable natural ground as 64 wu heightfield windows at 0.5 wu, with the
//! scenery placed on each, and the placement statistics of each style
//! family (`pathfind::terrain`, docs/apps/studio-director/retail-ground.md).
//! The windows carry retail geometry: they are written where the caller
//! says (keep them out of the repo). The statistics are plain numbers.
use std::path::PathBuf;

use anyhow::{Context, Result};
use pathfind::metrics::{self, GROUNDS};
use pathfind::terrain::{self, Placement, Sampler, Window};
use scenario_edit::collision_view::LevelCollision;
use scenario_edit::{BlockKind, Scenario};

use super::playspace_cmd::{MAX_FLOOR_AREA, grounds};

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

/// The style family a level's outdoor ground belongs to.
pub(crate) fn family_of(map: &str) -> &str {
    match map {
        "05a_deltaapproach" | "05b_deltatowers" | "06a_sentinelwalls" | "08a_deltacliffs" | "08b_deltacontrol" => "delta",
        "coagulation" | "zanzibar" | "03a_oldmombasa" | "beavercreek" => "beach",
        "ascension" => "ascension",
        other => other,
    }
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let (mut maps, mut out, mut stats, mut disc) = (Vec::new(), None, None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => super::playspace_cmd::HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            "--stats" => stats = Some(PathBuf::from(args.next().context("--stats needs FILE")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(super::playspace_cmd::HELP.unknown(s)),
            _ => maps.push(a),
        }
    }
    if maps.is_empty() {
        return Err(super::playspace_cmd::HELP.error("terrain needs at least one map"));
    }
    let out = out.ok_or_else(|| super::playspace_cmd::HELP.error("terrain needs --out FILE"))?;
    let mut lines = String::new();
    let mut by_family: Vec<(String, Vec<(String, Window, Vec<Placement>)>)> = Vec::new();
    for name in &maps {
        let mut map = cli_common::load_map(name, disc.clone()).with_context(|| format!("open {name}"))?;
        let (windows, scenery) = sample(&mut map, name)?;
        let family = family_of(name).to_owned();
        eprintln!("{name}: {} windows, {} scenery placements, family {family}", windows.len(), scenery.len());
        let slot = match by_family.iter().position(|(f, _)| *f == family) {
            Some(i) => i,
            None => {
                by_family.push((family.clone(), Vec::new()));
                by_family.len() - 1
            }
        };
        let mut classes = [0usize; terrain::CLASSES.len()];
        for w in windows {
            let placed = terrain::placements(&w, &scenery);
            placed.iter().for_each(|p| classes[p.class] += 1);
            let mut v = terrain::window_json(&w);
            v["map"] = serde_json::json!(name);
            v["family"] = serde_json::json!(family);
            v["scenery"] = serde_json::Value::Array(placed.iter().map(terrain::placement_json).collect());
            lines.push_str(&serde_json::to_string(&v)?);
            lines.push('\n');
            by_family[slot].1.push((name.clone(), w, placed));
        }
        eprintln!("{name}: placements in windows by class {:?}", terrain::CLASSES.iter().zip(classes).collect::<Vec<_>>());
    }
    std::fs::write(&out, &lines).with_context(|| format!("write {}", out.display()))?;
    let families: Vec<serde_json::Value> = by_family
        .iter()
        .filter(|(_, w)| !w.is_empty())
        .map(|(f, w)| {
            let s = terrain::family_stats(f, w);
            eprintln!(
                "{f}: {} windows, {:.0} wu² floor, relief {:?}, classes {:?}",
                s.windows,
                s.floor_area,
                s.relief,
                s.classes.iter().map(|c| (terrain::CLASSES[c.class], c.count, (c.density * 100.).round() / 100.)).collect::<Vec<_>>()
            );
            terrain::family_json(&s)
        })
        .collect();
    if let Some(stats) = stats {
        let v = serde_json::json!({
            "source": "h2 playspace terrain",
            "window": terrain::WINDOW,
            "step": terrain::STEP,
            "classes": terrain::CLASSES,
            "families": families,
        });
        std::fs::write(&stats, serde_json::to_string_pretty(&v)?).with_context(|| format!("write {}", stats.display()))?;
    }
    Ok(())
}

/// A map's natural outdoor windows and every scenery placement as
/// `(tag, position, yaw, scale)`.
#[allow(clippy::type_complexity)]
fn sample<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, name: &str) -> Result<(Vec<Window>, Vec<(String, [f32; 3], f32, f32)>)> {
    let level = LevelCollision::read(map, &[]).with_context(|| format!("read {name}'s collision"))?;
    for (i, why) in &level.errors {
        eprintln!("{name}: BSP {i} skipped: {why}");
    }
    let mut refs: Vec<Option<Vec<tags::pathfinding::Ref>>> = Vec::new();
    for &id in &level.bsps {
        refs.push(tags::pathfinding::PathfindingData::read(map, id).ok().flatten().map(|pf| pf.refs));
    }
    let campaign = refs.iter().any(Option::is_some);
    let walkable = |s: &scenario_edit::collision_view::CollisionSurface| {
        refs.get(s.bsp).and_then(|r| r.as_ref()).and_then(|r| r.get(s.surface)).is_some_and(|r| *r != tags::pathfinding::Ref::NONE)
    };
    let visible = grounds(map, &level, None);
    let seen: Vec<_> = level
        .surfaces
        .iter()
        .zip(&visible)
        .filter(|(s, g)| g.is_some() && s.flags & 0x02 == 0 && s.area() <= MAX_FLOOR_AREA)
        .collect();
    let floors: Vec<(Vec<[f32; 3]>, u8)> = seen
        .iter()
        .filter(|(s, _)| if campaign { s.instance.is_none() && walkable(s) } else { s.normal()[2] >= metrics::FLOOR_COS })
        .map(|(s, g)| (s.ring.clone(), g.unwrap_or(0)))
        .collect();
    let solids: Vec<Vec<[f32; 3]>> = seen.iter().map(|(s, _)| s.ring.clone()).collect();
    eprintln!("{name}: {} floor surfaces, {} visible", floors.len(), solids.len());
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
    eprintln!("{name}: window floor samples by ground {:?}", GROUNDS.iter().zip(by_ground).collect::<Vec<_>>());

    let mut scenery = Vec::new();
    match Scenario::read(map) {
        Ok(scenario) => {
            // Every object block that places props: scenery, crates, machines.
            for kind in [BlockKind::Scenery, BlockKind::Crates, BlockKind::Machines] {
                for i in 0..scenario.block(kind).len() {
                    let Some(tag) = scenario.object_tag(kind, i) else { continue };
                    let Some(path) = map.tag(tag.id).ok().and_then(|t| t.name.clone()) else { continue };
                    let get = |f: &str| scenario.get(kind, i, f).ok();
                    let Some(pos) = get("position").and_then(|v| v.as_vec3()) else { continue };
                    let yaw = get("rotation").and_then(|v| v.as_vec3()).map_or(0., |r| r[0]);
                    let scale = get("scale").and_then(|v| v.as_f32()).unwrap_or(0.);
                    scenery.push((path, pos, yaw, scale));
                }
            }
        }
        Err(e) => eprintln!("{name}: no scenario placements: {e}"),
    }
    let objects = scenery.len();
    for &id in &level.bsps {
        scenery.extend(instances(map, id).unwrap_or_default());
    }
    eprintln!("{name}: {objects} scenery, crate and machine objects, {} instanced geometry placements", scenery.len() - objects);
    Ok((windows, scenery))
}

/// Every instanced geometry placement of a structure BSP as `(name,
/// position, yaw, scale)`, named `instance:<its string id>` so the classes
/// read it like a scenery tag. The name is the string id at `+0x50` of the
/// 0x58-byte placement.
fn instances<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, id: map::TagId) -> Option<Vec<(String, [f32; 3], f32, f32)>> {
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
