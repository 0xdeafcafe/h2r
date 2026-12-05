//! One BSP's lightmap bundle (docs/rewrites/native-render/lighting/gpu-lightmaps.md,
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
use crate::paths::{self, Dark, Lights, Look, Plan, Scene, SolvedTail, Tail};
use crate::receivers::{Mesh, Rasteriser};
use crate::solve::Solved;
use crate::sun::{self, SunParams};
use crate::transport::Transport;
use crate::{Sources, SunLight, V3, World};
use anyhow::{Result, ensure};
use content::lightmap_bundle::{Bundle, Manifest, Sun};
use content::{Hasher, Sha256};
use std::time::Instant;

/// Bumped whenever the bake's output changes for the same inputs; part of
/// the state hash.
pub const BAKE_VERSION: u32 = 1;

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

    /// Texels a retail texel gives on each axis.
    pub fn density(self) -> u32 {
        match self {
            Tier::Draft | Tier::Standard => 1,
            Tier::Final => 2,
        }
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

/// A sky light that lights the BSP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunBake {
    /// The sky's index in the BSP and the light's within it.
    pub sky: u32,
    pub light: u32,
    /// Unit, towards the sun.
    pub direction: V3,
    /// Its colour times its power: the strength of the sun light that
    /// arrives by a bounce.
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
    pub world: &'a World<'a>,
    /// The coverage the tracer's alpha tests read.
    pub masks: &'a Masks,
    pub mesh: &'a Mesh,
    pub pages: &'a [PageSpec],
    pub suns: &'a [SunBake],
    /// Radiance of the sky along a direction that leaves the level from
    /// `origin`: `sky(origin, direction)`.
    pub sky: &'a (dyn Fn(V3, V3) -> V3 + Sync),
    /// The same sky as the GPU's paths read it; `None` keeps the paths on
    /// the CPU, which read `sky`.
    pub sky_table: Option<SkyTable<'a>>,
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
}

/// The provisional state hash: the BSP's checksums, the tier, the page
/// scale, the suns and the bake's version. Slice 4's hash (the recipe,
/// patches, fixtures and glow inputs) replaces it; the manifest's
/// checksums are what the game matches a bundle by until then.
pub fn state_hash(
    map_checksum: u32,
    structure_checksum: u32,
    tier: Tier,
    scale: u8,
    suns: &[SunBake],
    version: u32,
) -> Sha256 {
    let mut h = Hasher::default();
    h.update(b"h2lm-state-provisional");
    for v in [map_checksum, structure_checksum, version] {
        h.update(&v.to_le_bytes());
    }
    h.update(tier.name().as_bytes());
    h.update(&[scale]);
    h.update(&(suns.len() as u32).to_le_bytes());
    for s in suns {
        h.update(&s.sky.to_le_bytes());
        h.update(&s.light.to_le_bytes());
        for v in s.direction.into_iter().chain(s.colour) {
            h.update(&v.to_bits().to_le_bytes());
        }
    }
    h.finish()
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
    let density = tier.density();
    let (mut texels, mut samples, mut gpu_pages) = (0u64, 0u64, 0usize);
    let mut pages = Vec::new();
    for spec in input.pages {
        let size = spec.size.map(|s| s * density);
        let page = rasteriser.page(input.mesh, spec.index, size);
        texels += page.covered() as u64;
        let layers: Vec<Vec<[f32; 4]>> = input
            .suns
            .iter()
            .map(|s| {
                let params = SunParams::new(s.direction, tier.sun_rays());
                let visibility = sun::visibility(&tracer, input.mesh, &page, &params);
                sun_layer(
                    &page,
                    SunInput {
                        direction: s.direction,
                        visibility: &visibility,
                    },
                )
            })
            .collect();
        let on_gpu = path_tracer.as_ref().and_then(|p| {
            p.bake_page(input.mesh, &page, tier.plan(), None)
                .inspect_err(|e| {
                    eprintln!("{where_}: page {}: {e:#}; its paths run on the CPU", spec.index)
                })
                .ok()
        });
        gpu_pages += usize::from(on_gpu.is_some());
        let baked = on_gpu
            .unwrap_or_else(|| paths::bake_page(&scene, input.mesh, &page, tier.plan(), None));
        samples += baked.samples;
        pages.push(finish::finish(&page, &baked, &layers, Options::default()));
    }
    let scale = density as u8;
    let state_hash = state_hash(
        input.map_checksum,
        input.structure_checksum,
        tier,
        scale,
        input.suns,
        BAKE_VERSION,
    );
    let manifest = Manifest::new(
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
    Ok(Baked {
        pages: pages.len(),
        bundle: Bundle::halo2(manifest, pages),
        state_hash,
        texels,
        samples,
        seconds: started.elapsed().as_secs_f64(),
        tail: tail_name,
        gpu_pages,
    })
}
