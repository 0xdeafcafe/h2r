//! One BSP's lightmap bundle (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake", "Tiers and times" and "Install"): the receivers of every
//! page, the sun's visibility per sky light, the paths up to the tier's
//! bar or cap, the accumulate and the finish, as the `Bundle` the game
//! loads.
//!
//! The paths end in the transport's solve when the BSP has a
//! `transport.h2gi` ([`SolvedTail`]), and dark when it has none. The suns'
//! direct light is never added: the live sun is lit per texel at draw
//! time from the sun layers, and only sun light that arrives by a bounce
//! is in `ambient`. Placed lights reach the bundle through that solve.
//!
//! The bundle is named by the state hash the caller gives
//! ([`BspInput::state_hash`], `content::lightmap_recipe::state_hash`), and
//! the recipe sets Final's density, the sun disc's radius and the cap on
//! the shade layers' density.
//!
//! Each page's `shade` layers ([`crate::shade`]) are baked from its sun
//! visibility as its group's pages go through; once every page is in,
//! [`settle_shades`] drops the pages with the least edge a byte until the
//! bundle fits [`shade::BYTE_LIMIT`].
//!
//! [`bake_bsp`] runs the paths on the GPU ([`crate::gpu_paths`]) when the
//! input carries the sky as a table ([`BspInput::sky_table`]); a page the
//! device cannot hold, or a scene it cannot carry, runs on the CPU
//! ([`paths::bake_page`]) with one line saying why. [`bake_with_tail`]
//! runs them on the CPU with any [`Tail`]: it is the oracle.
use crate::accumulate::{SunInput, sun_layer};
use crate::finish::{self, Options};
use crate::flat;
use crate::gpu::Tracer;
use crate::gpu_paths::{self, PathTracer, SkyTable};
use crate::mask::Masks;
use crate::page_fill::PageFill;
use crate::paths::{self, Dark, Lights, Look, Plan, Scene, SolvedTail, Tail};
use crate::receivers::{self, Mesh, Rasteriser};
use crate::shade;
use crate::solve::Solved;
use crate::sun::{self, SunParams};
use crate::transport::Transport;
use crate::{Sources, SunLight, V3, World};
use anyhow::{Result, ensure};
use content::Sha256;
use content::lightmap_bundle::{self, Basis, Bundle, Manifest, Sun, Transfer};
use content::lightmap_recipe::{self as recipe, Recipe};
use std::time::Instant;

/// Bumped whenever the bake's output changes for the same inputs; part of
/// the state hash.
pub use content::lightmap_recipe::BAKE_VERSION;

/// How good a bake is and how long it takes ("Tiers and times").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Draft,
    Standard,
    Final,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Draft, Tier::Standard, Tier::Final];

    /// The recipe's word for it, and the manifest's.
    pub fn name(self) -> &'static str {
        match self {
            Tier::Draft => "draft",
            Tier::Standard => "standard",
            Tier::Final => "final",
        }
    }

    pub fn parse(s: &str) -> Option<Tier> {
        Tier::ALL.into_iter().find(|t| t.name() == s)
    }

    /// Texels a retail texel gives on each axis under `recipe`: Draft and
    /// Standard 1x, Final the recipe's density.
    pub fn density(self, r: &Recipe) -> u32 {
        u32::from(recipe::Tier::from(self).density(r))
    }

    /// Rays a texel takes at the sun's disc.
    pub fn sun_rays(self) -> u32 {
        match self {
            Tier::Draft => sun::DRAFT,
            Tier::Standard => sun::STANDARD,
            Tier::Final => sun::FINAL,
        }
    }

    /// The paths: Draft and Standard take a fixed number of samples; Final
    /// goes to a relative standard error of 2% of a texel's irradiance
    /// within 128 and 256 samples.
    pub fn plan(self) -> Plan {
        match self {
            Tier::Draft => Plan {
                passes: 8,
                bar: -1.0,
                min: 0,
                relative: false,
            },
            Tier::Standard => Plan {
                passes: 64,
                bar: -1.0,
                min: 0,
                relative: false,
            },
            Tier::Final => Plan {
                passes: 256,
                bar: 0.02,
                min: 128,
                relative: true,
            },
        }
    }
}

impl From<Tier> for recipe::Tier {
    fn from(t: Tier) -> Self {
        match t {
            Tier::Draft => recipe::Tier::Draft,
            Tier::Standard => recipe::Tier::Standard,
            Tier::Final => recipe::Tier::Final,
        }
    }
}

impl From<recipe::Tier> for Tier {
    fn from(t: recipe::Tier) -> Self {
        match t {
            recipe::Tier::Draft => Tier::Draft,
            recipe::Tier::Standard => Tier::Standard,
            recipe::Tier::Final => Tier::Final,
        }
    }
}

/// A sky light that lights the BSP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunBake {
    /// The sky's index in the BSP and the light's within it.
    pub sky: u32,
    pub light: u32,
    /// Unit, towards the sun.
    pub direction: V3,
    /// Its strength in the bundle's units: the light on a surface facing
    /// it, unshadowed. The paths' bounces take it and the manifest's `k`
    /// is it (`cache::PageLight::suns` for a fitted bake).
    pub colour: V3,
}

/// A page's number in the mesh and its retail size in texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSpec {
    pub index: u32,
    pub size: [u32; 2],
}

/// Everything one BSP's bake reads.
pub struct BspInput<'a> {
    pub map: &'a str,
    pub map_checksum: u32,
    pub structure_checksum: u32,
    pub bsp: u16,
    /// The BSP's recipe, resolved over the package stack.
    pub recipe: &'a Recipe,
    /// The state hash the bundle is named by: the recipe, the light state,
    /// the checksums and [`BAKE_VERSION`] (`content::lightmap_recipe::state_hash`).
    pub state_hash: Sha256,
    pub world: &'a World<'a>,
    /// The coverage the tracer's alpha tests read.
    pub masks: &'a Masks,
    pub mesh: &'a Mesh,
    pub pages: &'a [PageSpec],
    pub suns: &'a [SunBake],
    /// The transfer the manifest names: how the light, in page units,
    /// stands to the retail page's value (`content::lightmap_bundle::Transfer`).
    pub transfer: Transfer,
    /// Radiance of the sky along a direction that leaves the level from
    /// `origin`: `sky(origin, direction)`.
    pub sky: &'a (dyn Fn(V3, V3) -> V3 + Sync),
    /// The same sky as the GPU's paths read it; `None` keeps the paths on
    /// the CPU, which read `sky`.
    pub sky_table: Option<SkyTable<'a>>,
    /// The fit's fill in page units, times the recipe's `fill`, added to
    /// each page's `ambient` (`page_fill`); `None` bakes the sources alone.
    pub fill: Option<&'a PageFill>,
}

/// What a bake made and what it took.
pub struct Baked {
    pub bundle: Bundle,
    pub state_hash: Sha256,
    pub pages: usize,
    /// Covered texels at mip 0, and the samples the paths took.
    pub texels: u64,
    pub samples: u64,
    pub seconds: f64,
    /// What ended the paths: `solved` or `dark`.
    pub tail: &'static str,
    /// Pages whose paths ran on the GPU; the rest ran on the CPU.
    pub gpu_pages: usize,
    /// Covered texels whose footprint was drawn in to stay near its
    /// triangle (`receivers::footprint_scale`): triangles with almost no
    /// UV area for their size in the world.
    pub held_footprints: u64,
    /// Texels no triangle's UV covers at their centre that one overlaps,
    /// given a receiver at its nearest point (`receivers::edge_receivers`);
    /// counted in `texels`.
    pub edge_texels: u64,
    /// Covered texels the GPU's paths found no sky for at their lifted
    /// centre (`gpu_paths::PathTracer::skyless`), a face above the play
    /// space: they take the BSP's main sky (`gpu_paths::main_sky`).
    pub skyless_texels: u64,
    /// The bytes the pages' `shade` layers hold ([`settle_shades`]).
    pub shade_bytes: u64,
}

/// The most a group of pages may hold while its paths run
/// ([`group_bytes`]). A group of half-covered pages still fills a chunk of
/// paths under it, so the GPU's passes stay as few.
pub const GROUP_BYTES: usize = 384 << 20;

/// What a group of pages with `texels` texels, `covered` of them covered,
/// holds at most from its paths to its last page's finish, with `suns`
/// suns. Held throughout: per texel its receiver, its footprint and each
/// sun's `V`. On top, the most of four steps, which never overlap:
///
/// - the GPU's paths: the covered texels' sums, their inputs on the
///   device, their places and picks, and the larger of an input block
///   being written and a chunk's samples read back;
/// - the finish: the sums and every page's baked layers as `bake_pages`
///   hands them over, and a page's sun layers;
/// - the CPU's paths (a page the GPU cannot take): its sums, its active
///   texels and their samples, and the baked layers;
/// - a page's shade step: the baked layers and one strip
///   (`shade::WORK_BYTES`, whatever the page's size).
///
/// The layers a page's steps make (its bundle page and shade layers) are
/// the BSP's, held to the end, and not in this bound.
pub fn group_bytes(texels: usize, covered: usize, suns: usize) -> usize {
    let baked = std::mem::size_of::<[f32; 3]>() + 4 * std::mem::size_of::<[f32; 4]>() + 4;
    let held = texels * (std::mem::size_of::<crate::receivers::Texel>() + suns * 4)
        + crate::receivers::Footprints::bytes(texels, covered);
    let sums = crate::accumulate::Accumulator::covered_bytes(texels, covered);
    let gpu = sums
        + covered * (gpu_paths::TEXEL_IN_BYTES + 2 * std::mem::size_of::<usize>() + 4)
        + gpu_paths::UPLOAD_BYTES.max(gpu_paths::READ_BACK_BYTES);
    let finish = sums + texels * (baked + suns * std::mem::size_of::<[f32; 4]>());
    let cpu = sums
        + covered * (std::mem::size_of::<usize>() + std::mem::size_of::<Option<crate::paths::Sample>>())
        + texels * baked;
    let shading = texels * baked + shade::WORK_BYTES;
    held + gpu.max(finish).max(cpu).max(shading)
}

/// Whether a page of `texels` texels, `covered` covered, joins a group
/// that holds `held` of each: the group stays within one chunk of paths
/// and [`GROUP_BYTES`]. An empty group takes any page.
pub fn joins(held: (usize, usize), texels: usize, covered: usize, suns: usize) -> bool {
    held == (0, 0)
        || (held.1 + covered <= gpu_paths::CHUNK
            && group_bytes(held.0 + texels, held.1 + covered, suns) <= GROUP_BYTES)
}

/// A page rasterised, its sun layers and paths not yet made.
struct Pending {
    index: u32,
    page: crate::receivers::Page,
}

/// Bakes one BSP. `cache` is its transport and the fitted baseline's
/// surfel radiance (`cache::Baseline::surfels` as `Solved::surfel`);
/// without it the paths end dark, with one line on stderr saying so. The
/// paths run on the GPU when `input.sky_table` is given, else on the CPU.
pub fn bake_bsp(
    input: &BspInput,
    tier: Tier,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: Option<(&Transport, &Solved)>,
) -> Result<Baked> {
    let solved_tail = cache.map(|(transport, solved)| SolvedTail::new(transport, solved));
    let (tail, tail_name): (&dyn Tail, &'static str) = match &solved_tail {
        Some(t) => (t as &dyn Tail, "solved"),
        None => {
            eprintln!(
                "light bake: {} BSP {} has no transport.h2gi; its paths end dark",
                input.map, input.bsp
            );
            (&Dark as &dyn Tail, "dark")
        }
    };
    bake(input, tier, device, queue, tail, Some(cache), tail_name)
}

/// [`bake_bsp`] with the paths' tail given, the paths on the CPU.
pub fn bake_with_tail(
    input: &BspInput,
    tier: Tier,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tail: &dyn Tail,
    tail_name: &'static str,
) -> Result<Baked> {
    bake(input, tier, device, queue, tail, None, tail_name)
}

/// The bake. `gpu` is `Some(cache)` to run the paths on the GPU, ending in
/// that cache's solve; `tail` is the CPU's, for the pages the GPU cannot
/// take.
fn bake(
    input: &BspInput,
    tier: Tier,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tail: &dyn Tail,
    gpu: Option<Option<(&Transport, &Solved)>>,
    tail_name: &'static str,
) -> Result<Baked> {
    let started = Instant::now();
    ensure!(!input.pages.is_empty(), "the BSP has no lightmap pages");
    let scene_gpu = flat::Scene::new(&input.world.tris, &input.world.bvh, input.masks);
    let tracer = Tracer::new(device, queue, &scene_gpu);
    let rasteriser = Rasteriser::new(device, queue);
    let looks = Look::from_materials(&input.world.materials);
    let sources = Sources {
        suns: input
            .suns
            .iter()
            .map(|s| SunLight {
                direction: s.direction,
                sky: s.sky,
            })
            .collect(),
        ..Sources::default()
    };
    let lights = Lights {
        suns: input.suns.iter().map(|s| s.colour).collect(),
        lights: Vec::new(),
    };
    let scene = Scene {
        world: input.world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail,
        sky: input.sky,
    };
    let where_ = format!("light bake: {} BSP {}", input.map, input.bsp);
    let path_tracer = match (gpu, &input.sky_table) {
        (None, _) => None,
        (Some(_), None) => {
            eprintln!("{where_}: no sky table; the paths run on the CPU");
            None
        }
        (Some(cache), Some(sky)) => {
            let inputs = gpu_paths::Inputs {
                world: input.world,
                sources: &sources,
                lights: &lights,
                looks: &looks,
                tail: cache,
                sky,
            };
            match PathTracer::new(&tracer, &inputs) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!("{where_}: {e:#}; the paths run on the CPU");
                    None
                }
            }
        }
    };
    let density = tier.density(input.recipe);
    let (mut texels, mut samples, mut gpu_pages) = (0u64, 0u64, 0usize);
    let (mut held_footprints, mut edge_texels) = (0u64, 0u64);
    let mut pages = Vec::new();
    // Pages wait in a group until their covered texels would pass one
    // chunk of paths (or their texels a bound on the memory they hold),
    // so the GPU's passes take many small pages a submission.
    let mut group: Vec<Pending> = Vec::new();
    let (mut group_covered, mut group_texels) = (0usize, 0usize);
    let sun_params: Vec<SunParams> = input
        .suns
        .iter()
        .map(|s| SunParams {
            radius_degrees: input.recipe.sun_radius_deg,
            ..SunParams::new(s.direction, tier.sun_rays())
        })
        .collect();
    let shade_cap = u32::from(input.recipe.shade_density);
    // Each page's shade as baked, beside `pages`: the picker weighs them
    // once every page is in.
    let mut wants: Vec<Option<shade::Want>> = Vec::new();
    let mut flush = |group: &mut Vec<Pending>, pages: &mut Vec<lightmap_bundle::Page>| {
        let refs: Vec<&crate::receivers::Page> = group.iter().map(|w| &w.page).collect();
        // Each sun's visibility over the group's pages in shared batches.
        let visible: Vec<Vec<Vec<f32>>> = sun_params
            .iter()
            .map(|params| sun::visibility_pages(&tracer, input.mesh, &refs, params))
            .collect();
        // The sun layers and the shade wait for the paths, a page at a
        // time after them, so the paths' window holds only `V`
        // ([`group_bytes`]).
        let baked: Vec<Option<crate::accumulate::BakedPage>> = match &path_tracer {
            Some(p) if !group.is_empty() => {
                match p.bake_pages(input.mesh, &refs, tier.plan()) {
                    Ok(b) => b.into_iter().map(Some).collect(),
                    // A group over the device's limits: each page alone, as
                    // a page is baked by itself.
                    Err(_) => group
                        .iter()
                        .map(|w| {
                            p.bake_page(input.mesh, &w.page, tier.plan(), None)
                                .inspect_err(|e| {
                                    eprintln!(
                                        "{where_}: page {}: {e:#}; its paths run on the CPU",
                                        w.index
                                    )
                                })
                                .ok()
                        })
                        .collect(),
                }
            }
            _ => group.iter().map(|_| None).collect(),
        };
        drop(refs);
        let trace = |rays: &[flat::Ray]| tracer.trace(rays);
        for (k, (w, on_gpu)) in group.drain(..).zip(baked).enumerate() {
            gpu_pages += usize::from(on_gpu.is_some());
            let mut baked = on_gpu
                .unwrap_or_else(|| paths::bake_page(&scene, input.mesh, &w.page, tier.plan(), None));
            if let Some(fill) = input.fill {
                fill.apply(&w.page, &mut baked);
            }
            samples += baked.samples;
            let v: Vec<&[f32]> = visible.iter().map(|s| s[k].as_slice()).collect();
            let shaded = shade::bake_page(&trace, input.mesh, &w.page, &v, &sun_params, shade_cap);
            let layers: Vec<Vec<[f32; 4]>> = input
                .suns
                .iter()
                .zip(&v)
                .map(|(s, &visibility)| {
                    sun_layer(
                        &w.page,
                        SunInput {
                            direction: s.direction,
                            visibility,
                        },
                    )
                })
                .collect();
            let mut page = finish::finish(&w.page, &baked, &layers, Options::default());
            wants.push(shaded.as_ref().map(|s| shade::Want {
                crop: s.shade.crop,
                density: s.density,
                edge: s.edge,
            }));
            page.shade = shaded.map(|s| s.shade);
            pages.push(page);
        }
    };
    for spec in input.pages {
        let size = spec.size.map(|s| s * density);
        let mut page = rasteriser.page(input.mesh, spec.index, size);
        edge_texels += receivers::resolve(input.mesh, &mut page, &|rays: &[flat::Ray]| tracer.trace(rays)) as u64;
        let covered = page.covered();
        texels += covered as u64;
        held_footprints += crate::receivers::held_footprints(input.mesh, &page) as u64;
        if !group.is_empty()
            && !joins((group_texels, group_covered), page.texels.len(), covered, input.suns.len())
        {
            flush(&mut group, &mut pages);
            (group_covered, group_texels) = (0, 0);
        }
        group_covered += covered;
        group_texels += page.texels.len();
        group.push(Pending {
            index: spec.index,
            page,
        });
        if path_tracer.is_none() {
            flush(&mut group, &mut pages);
            (group_covered, group_texels) = (0, 0);
        }
    }
    flush(&mut group, &mut pages);
    drop(flush);
    let shade_bytes = settle_shades(&mut pages, &wants, input.suns.len(), shade::BYTE_LIMIT);
    let scale = density as u8;
    let state_hash = input.state_hash;
    let mut manifest = Manifest::new(
        input.map,
        input.map_checksum,
        input.structure_checksum,
        input.bsp,
        state_hash,
        tier.name(),
        scale,
        input
            .suns
            .iter()
            .map(|s| Sun {
                sky: s.sky,
                light: s.light,
                direction: s.direction,
                colour: s.colour,
            })
            .collect(),
    );
    manifest.transfer = Some(input.transfer);
    Ok(Baked {
        pages: pages.len(),
        bundle: Bundle::halo2(manifest, pages),
        state_hash,
        texels,
        samples,
        seconds: started.elapsed().as_secs_f64(),
        tail: tail_name,
        gpu_pages,
        held_footprints,
        edge_texels,
        skyless_texels: path_tracer.as_ref().map_or(0, PathTracer::skyless),
        shade_bytes,
    })
}

/// The bytes a page's base layers hold, every mip, with `suns` suns.
fn base_bytes(page: &lightmap_bundle::Page, suns: usize) -> u64 {
    let per = Basis::Halo2.texel_bytes() * (4 + suns as u64);
    page.mips.iter().map(|l| l.ambient.len() as u64 * per).sum()
}

/// "Density per page", rule 3, over the baked pages: the shade layers'
/// densities [`shade::pick`] settles so the bundle stays within `limit`
/// bytes, each dropped page's layer halved to its density
/// ([`shade::halve`]), then every layer's mips. `wants` is each page's
/// shade as baked, in page order. Returns the shade layers' bytes.
pub fn settle_shades(
    pages: &mut [lightmap_bundle::Page],
    wants: &[Option<shade::Want>],
    suns: usize,
    limit: u64,
) -> u64 {
    let base: u64 = pages.iter().map(|p| base_bytes(p, suns)).sum();
    let held: Vec<usize> = (0..pages.len()).filter(|&i| wants.get(i).is_some_and(Option::is_some)).collect();
    let list: Vec<shade::Want> = held.iter().filter_map(|&i| wants[i]).collect();
    let picked = shade::pick(&list, suns, limit.saturating_sub(base));
    let mut bytes = 0;
    for ((&i, want), density) in held.iter().zip(&list).zip(picked) {
        if let Some(s) = pages[i].shade.as_mut() {
            let mut d = want.density;
            while d > density.max(1) {
                shade::halve(s);
                d /= 2;
            }
            shade::with_mips(s);
            bytes += s.bytes();
        }
    }
    bytes
}
