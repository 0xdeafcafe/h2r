//! `h2 lighting lightmaps` on a level converted from another game
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Other games").
//!
//! The BSP is read from the served map as any BSP is: its geometry and
//! cutouts (`solver::gi_geometry`), its clusters (`ClusterLookup`), its
//! drawn triangles with their lightmap coordinates (`solver::drawn_tris`),
//! its placed lights (`disc::placed_lights`). The source that claims its
//! materials (`light_bake::level::claiming`, a game crate's, registered by
//! the app) gives the receivers on its own charts, its suns, each
//! material's bounce colour and glow, the targets the fit matches (its own
//! lighting) and the bundle the game draws. Every cluster takes one sky,
//! whose radiance the fit finds. The transport, the fit, the paths and the
//! cache are the Halo 2 bake's.
use super::lightmaps::{Bake, Done, LiveInputs, fitted_suns, keeps, live_bounce_line, load_cache, same_receivers, write_cache};
use super::{Material, PointLight, Sources, SunLight, Tri, World, bake, cache, disc, fit};
use crate::lighting::solver::{self, ClusterLookup};
use anyhow::{Context, Result, anyhow};
use light_bake::level::{self as lvl, LevelKey, LevelSource, MaterialTag};
use light_bake::mask::{Coverage, Masks};
use light_bake::page_fill::PageFill;
use light_bake::solve::Solved;
use light_bake::{BspInput, LightBake, SunBake};
use level_packs::lightmap_recipe::{self as recipe, BakeOutput};
use map::TagId;
use std::path::Path;
use tags::structure::StructureRender;

/// Each of `shaders` as the level seam reads a material: its group, name
/// and payload (the root first). A shader that does not read is an empty
/// tag of no group, which no source claims.
pub(super) fn material_tags(map: &mut crate::lighting::Cache, shaders: &[TagId]) -> Vec<MaterialTag> {
    shaders
        .iter()
        .map(|&id| {
            let empty = MaterialTag { group: [0; 4], name: String::new(), bytes: Vec::new() };
            if id == TagId::NULL {
                return empty;
            }
            let Ok(tag) = map.tag(id).cloned() else { return empty };
            let bytes = map.read_tag_bytes(id).unwrap_or_default();
            MaterialTag { group: tag.group.0, name: tag.name.unwrap_or_default(), bytes }
        })
        .collect()
}

/// Bakes the BSP `b` names through `source` into the bundle the game draws
/// under Evolved and Dynamic, named by the state of its recipe and lights
/// and of the lighting it is fitted to (`lightmap_recipe::fitted_state`).
#[allow(clippy::too_many_arguments)]
pub(super) fn bake(
    map: &mut crate::lighting::Cache,
    files: &mut assets::ResourceFiles,
    b: &Bake,
    bsp: &StructureRender,
    source: &dyn LevelSource,
    tags: &[MaterialTag],
    device: &light_bake::wgpu::Device,
    queue: &light_bake::wgpu::Queue,
) -> Result<Done> {
    let (name, bsp_index) = (b.name, b.bsp_index);
    let started = std::time::Instant::now();
    let map_name = map.header().name.clone();
    let map_checksum = tags::bake_lights::native_map_checksum(b.root, &map_name, map.header().checksum);
    let structure_checksum = bsp.checksum;
    let resolved = recipe::resolve(&recipe::stack(b.checkout, b.root), &map_name);
    for problem in &resolved.problems {
        eprintln!("{name} BSP {bsp_index}: recipe: {problem}; skipped");
    }
    let rcp = resolved.recipe;
    let tier = b.tier.unwrap_or_else(|| rcp.tier.into());
    let lights = tags::bake_lights::read(map).context("the scenario's skies and light fixtures")?;
    let base = recipe::state_hash(&recipe::StateInputs {
        recipe: &rcp,
        map_checksum,
        structure_checksum,
        lights: &lights,
        version: light_bake::BAKE_VERSION,
    });
    let bsp_u16 = u16::try_from(bsp_index).context("BSP index past u16")?;
    let key = LevelKey { map: &map_name, bsp: bsp_u16, structure_checksum, map_checksum, data_root: b.root };
    let open = source.open(&key, tags).map_err(|e| anyhow!("{name} BSP {bsp_index}: {e}"))?;
    let state_hash = recipe::fitted_state(base, open.state());
    let path = level_packs::lightmap_bundle::path_for(b.root, &map_name, bsp_u16, &state_hash);
    let held = level_packs::lightmap_bundle::Bundle::read_manifest(&path)
        .ok()
        .map(|m| m.tier)
        .filter(|t| keeps(t, tier.into(), b.resume))
        // Without its live bounce file a kept bundle is baked again: the
        // file comes from this bake and Dynamic needs it.
        .filter(|_| level_packs::live_bounce::LiveBounce::path_beside(&path).is_file());
    if let Some(held) = held {
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        return Ok(Done {
            line: format!(
                "{name} BSP {bsp_index}: the {held} bundle of this state is kept; {} not baked\n  {}",
                tier.name(),
                path.display()
            ),
            output: BakeOutput {
                path,
                state_hash,
                tier: tier.into(),
                seconds: started.elapsed().as_secs_f64(),
                bytes,
                kept_higher: true,
            },
        });
    }

    // The level as the bake traces it.
    let lookup = ClusterLookup::read(map, bsp.tag).with_context(|| format!("{name} BSP {bsp_index}: reading the BSP's collision tree and cluster table"))?;
    let cluster_of = |p: super::V3| lookup.cluster(p).map(|c| c as u32);
    let geometry = solver::gi_geometry(map, files, bsp, None).with_context(|| format!("{name} BSP {bsp_index}: reading the BSP's geometry"))?;
    let mut warnings = geometry.warnings.clone();
    let by_tag = open.materials(tags);
    let (drawn, shaders) = solver::drawn_tris(map, files, bsp).with_context(|| format!("{name} BSP {bsp_index}: reading the BSP's drawn triangles"))?;
    let materials: Vec<Material> = geometry
        .shaders
        .iter()
        .map(|id| {
            shaders
                .iter()
                .position(|s| s == id)
                .and_then(|j| by_tag.get(j).cloned())
                .unwrap_or(Material { albedo: [0.5; 3], emission: [0.0; 3], glow: None })
        })
        .collect();
    let glows = materials.iter().filter_map(|m| m.glow).map(|g| g + 1).max().unwrap_or(0);
    let mut tris = Vec::with_capacity(geometry.tris.len());
    let mut unplaced = 0;
    for t in &geometry.tris {
        let tri = Tri { p: t.positions, uv: t.uv, material: t.material as u32, cluster: 0 };
        let cluster = match t.cluster {
            Some(c) => Some(c as u32),
            None => tri.normal().and_then(|n| {
                let c: super::V3 = std::array::from_fn(|k| (t.positions[0][k] + t.positions[1][k] + t.positions[2][k]) / 3.0);
                cluster_of(std::array::from_fn(|k| c[k] + n[k] * 0.01)).or_else(|| cluster_of(c))
            }),
        };
        match cluster {
            Some(c) => tris.push(Tri { cluster: c, ..tri }),
            None => unplaced += 1,
        }
    }
    if unplaced > 0 {
        warnings.push(format!("{unplaced} placement triangles lie in no cluster; left out of the transport"));
    }
    let mut world = World::new(tris, materials, &geometry);
    let coverage: Vec<Coverage> = (0..geometry.shaders.len()).map(|m| Coverage::sample(32, 32, |uv| geometry.covers(m, uv))).collect();
    let masks = Masks::new(&coverage);

    // The level's receivers, suns and sky. Every cluster lights by one sky.
    let laid = open.receivers(&drawn, tags);
    warnings.extend(laid.notes.iter().cloned());
    let level_suns = open.suns();
    let disc::Placed { lights: placed_lights, names: light_names, colours: light_colours } =
        disc::placed_lights(map, files, bsp_index, &mut warnings)?;
    let sources = Sources {
        suns: level_suns.iter().map(|s| SunLight { direction: s.direction, sky: 0 }).collect(),
        cluster_sky: vec![Some(0); bsp.clusters.len()],
        skies: 1,
        lights: placed_lights,
        glows,
        definitions: light_names.len() as u32,
        light_colours,
    };
    let sun_ids: Vec<(usize, usize)> = (0..level_suns.len()).map(|k| (0, k)).collect();
    let target = |page: u32, uv: [f32; 2], n: super::V3| open.target(page, uv, n);
    let (receivers, targets, receiver_level) = lvl::texel_receivers(&laid.mesh, &laid.pages, &cluster_of, &target);
    for w in &warnings {
        eprintln!("{name} BSP {bsp_index}: {w}");
    }
    anyhow::ensure!(!receivers.is_empty(), "{name} BSP {bsp_index}: no receiver lies on a chart of the level's own lighting");

    // The transport and the fit to the level's own lighting, cached beside
    // the bundle. Its lighting is linear: no gamma transfer is tried.
    let dir = path.parent().map(Path::to_path_buf).context("the bundle's directory")?;
    let ckey = cache::Key { map: map_name.clone(), map_checksum, bsp: u32::from(bsp_u16), structure_checksum };
    let cached = load_cache(&dir, &ckey, name, bsp_index).filter(|(t, _)| same_receivers(t, receivers.len(), name, bsp_index));
    // A paced bake's progress (light_bake::pace), as lightmaps.rs lays it:
    // the transport traced takes the first part, the pages the rest. With
    // no span the transport's own reached 100% and the pages said nothing.
    let mut bake_from = 0.0;
    let (transport, baseline) = match cached {
        Some((t, Some(fit))) => (t, fit),
        prior => {
            bake_from = if prior.is_some() { 0.05 } else { super::lightmaps::TRANSPORT_SHARE };
            let _span = light_bake::pace::span(0.0, bake_from);
            let config = fit::Config {
                flagged: vec![false; receivers.len()],
                transfers: vec![fit::Transfer::Linear],
                ..fit::Config::default()
            };
            let prior = prior.map(|(t, _)| t);
            let t = bake::trace_and_fit(&world, &sources, receivers, &cluster_of, &targets, &config, prior, Some((device, queue)))
                .with_context(|| format!("{name} BSP {bsp_index}: transport and fit"))?;
            write_cache(&dir, &ckey, &t.transport, &t.baseline)?;
            println!(
                "{name} BSP {bsp_index}: transport {:.1} s, fit {:.1} s, cached in {}",
                t.trace.as_secs_f64(),
                t.fit.as_secs_f64(),
                dir.display()
            );
            (t.transport, t.baseline)
        }
    };
    let light = baseline.page_light(rcp.sky_gain);
    let fill = PageFill::new(&transport.receivers, &baseline.page_fill(rcp.fill), receiver_level, &laid.pages);
    let mut suns: Vec<SunBake> = level_suns
        .iter()
        .enumerate()
        .map(|(k, s)| SunBake { sky: 0, light: k as u32, direction: s.direction, colour: s.colour })
        .collect();
    for gap in fitted_suns(&mut suns, &sun_ids, &light.suns) {
        eprintln!("{name} BSP {bsp_index}: {gap}");
    }
    let placed: Vec<LightBake> = sources
        .lights
        .iter()
        .map(|l: &PointLight| LightBake { light: l.clone(), colour: light.lights.get(l.definition as usize).copied().unwrap_or([0.0; 3]) })
        .collect();
    for m in &mut world.materials {
        if let Some(g) = m.glow {
            let k = light.glows.get(g as usize).copied().unwrap_or([0.0; 3]);
            m.emission = std::array::from_fn(|c| m.emission[c] * k[c]);
        }
    }
    let solved = Solved { surfel: light.surfels, ..Solved::default() };
    let sky_fit = light.sky;
    let sky = |origin: super::V3, dir: super::V3| match cluster_of(origin).and_then(|c| sources.cluster_sky.get(c as usize).copied().flatten()) {
        Some(k) => cache::sky_radiance(&transport.sky_dirs, &sky_fit, k, dir),
        None => [0.0; 3],
    };
    let texel_sky = |p: super::V3| cluster_of(p).and_then(|c| sources.cluster_sky.get(c as usize).copied().flatten());
    let bake_input = BspInput {
        map: &map_name,
        map_checksum,
        structure_checksum,
        bsp: bsp_u16,
        recipe: &rcp,
        state_hash,
        world: &world,
        masks: &masks,
        mesh: &laid.mesh,
        pages: &laid.pages,
        suns: &suns,
        lights: &placed,
        transfer: light.transfer,
        sky: &sky,
        sky_table: Some(light_bake::gpu_paths::SkyTable {
            dirs: &transport.sky_dirs,
            radiance: &sky_fit,
            cluster_sky: &sources.cluster_sky,
            texel_sky: &texel_sky,
        }),
        fill: Some(&fill),
        receivers_cache: Some(&dir),
    };
    let span = light_bake::pace::span(bake_from, 1.0);
    let baked = light_bake::bake_bsp(&bake_input, tier, b.memory, device, queue, Some((&transport, &solved)))
        .with_context(|| format!("{name} BSP {bsp_index}"))?;
    drop(span);
    // Our pages in the common form, laid out as the level's own lighting.
    let pages = lvl::world_pages(&baked.bundle, &laid.mesh, &laid.pages).map_err(|e| anyhow!("{name} BSP {bsp_index}: {e}"))?;
    let bundle = open
        .write(&pages, &key, state_hash, tier.name())
        .map_err(|e| anyhow!("{name} BSP {bsp_index}: {e}"))?;
    bundle.write(&path).with_context(|| format!("write {}", path.display()))?;
    // The live sun's bounce beside it, as the Halo 2 bake writes it
    // (`lightmaps::write_live_bounce`): the transport above, the level's
    // sun (its sky's, else the one its lightmaps fit: `Open::suns`) and
    // the receivers' layout. Dynamic needs it (dynamic-live-gi.md).
    let live = LiveInputs {
        bundle: &path,
        transport: &transport,
        world: &world,
        baseline: &baseline,
        sky_gain: rcp.sky_gain,
        fill: rcp.fill,
        gain: baseline.gain,
        sun: suns.first(),
        sun_ids: &sun_ids,
        sources: &sources,
        pages: &laid.pages,
        mesh: &laid.mesh,
        level: receiver_level,
        state_hash,
    };
    // The level's own pages are on its own layout (`world_pages`): no
    // remap, at their own scale.
    let live_line = live_bounce_line(&live, &[], 1, name, bsp_index);
    let bytes = std::fs::metadata(&path)?.len();
    let line = format!(
        "{name} BSP {bsp_index}: {} {:.1} s ({:.1} s with the read), {} pages, {} texels, {} samples, {bytes} bytes, fitted to {} ({} receivers at page level {receiver_level}), {} suns, state {state_hash}\n  {}\n  phases, memory {}: {}{live_line}",
        tier.name(),
        baked.seconds,
        started.elapsed().as_secs_f64(),
        baked.pages,
        baked.texels,
        baked.samples,
        source.name(),
        transport.receivers.len(),
        suns.len(),
        path.display(),
        baked.memory,
        baked.phases
    );
    Ok(Done {
        line,
        output: BakeOutput { path, state_hash, tier: tier.into(), seconds: baked.seconds, bytes, kept_higher: false },
    })
}
