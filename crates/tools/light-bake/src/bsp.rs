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
//! is in `ambient`. The placed lights ([`BspInput::lights`]) light the
//! paths' hits, and each texel takes their direct light, exact, from
//! [`crate::placed`]: retail baked it into the page, and nothing draws it
//! live.
//!
//! The bundle is named by the state hash the caller gives
//! ([`BspInput::state_hash`], `level_packs::lightmap_recipe::state_hash`), and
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
//!
//! The memory profile ([`Memory`]) bounds the page groups ([`Bounds`])
//! and, above `low`, runs a group's shade, sun layers and finish on a
//! thread of their own beside the next group's raster, visibility and
//! paths. The pages come out in order and each is baked as it is alone,
//! so every profile makes the same bundle.
use crate::accumulate::{SunInput, sun_layer};
use crate::finish::{self, Options};
use crate::flat;
use crate::gpu::Tracer;
use crate::gpu_paths::{self, PathTracer, SkyTable};
use crate::mask::Masks;
use crate::memory::Memory;
use crate::page_fill::PageFill;
use crate::paths::{self, Dark, Lights, Look, Plan, Scene, SolvedTail, Tail};
use crate::receivers::{self, Mesh, Rasteriser};
use crate::shade;
use crate::solve::Solved;
use crate::sun::{self, SunParams};
use crate::transport::Transport;
use crate::{PointLight, Sources, SunLight, V3, World};
use anyhow::{Result, ensure};
use content_hash::Sha256;
use level_packs::lightmap_bundle::{self, Basis, Bundle, Manifest, Sun, Transfer};
use level_packs::lightmap_recipe::{self as recipe, Recipe};
use std::time::{Duration, Instant};

/// Bumped whenever the bake's output changes for the same inputs; part of
/// the state hash.
pub use level_packs::lightmap_recipe::BAKE_VERSION;

/// How good a bake is and how long it takes ("Tiers and times").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Draft,
    /// The first look, about a second a BSP: few samples, filtered, a
    /// `Standard` bake then replaces it ([`bake_bsp_progressive`]).
    Preview,
    Standard,
    Final,
}

/// Rays a texel takes at the sun's disc in a [`Tier::Preview`] bake.
pub const PREVIEW_SUN_RAYS: u32 = 4;

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::Draft, Tier::Preview, Tier::Standard, Tier::Final];

    /// The recipe's word for it, and the manifest's.
    pub fn name(self) -> &'static str {
        match self {
            Tier::Draft => "draft",
            Tier::Preview => "preview",
            Tier::Standard => "standard",
            Tier::Final => "final",
        }
    }

    pub fn parse(s: &str) -> Option<Tier> {
        Tier::ALL.into_iter().find(|t| t.name() == s)
    }

    /// Texels a retail texel gives on each axis under `recipe`: Draft,
    /// Preview and Standard 1x, Final the recipe's density.
    pub fn density(self, r: &Recipe) -> u32 {
        u32::from(recipe::Tier::from(self).density(r))
    }

    /// Rays a texel takes at the sun's disc.
    pub fn sun_rays(self) -> u32 {
        match self {
            Tier::Draft => sun::DRAFT,
            Tier::Preview => PREVIEW_SUN_RAYS,
            Tier::Standard => sun::STANDARD,
            Tier::Final => sun::FINAL,
        }
    }

    /// The paths: Draft, Preview and Standard take a fixed number of
    /// samples (8, 8 and 64, filtered by [`crate::denoise`]); Final goes to
    /// a relative standard error of 2% of a texel's irradiance within 128
    /// and 256 samples.
    pub fn plan(self) -> Plan {
        match self {
            Tier::Draft | Tier::Preview => Plan {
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
            Tier::Preview => recipe::Tier::Preview,
            Tier::Standard => recipe::Tier::Standard,
            Tier::Final => recipe::Tier::Final,
        }
    }
}

impl From<recipe::Tier> for Tier {
    fn from(t: recipe::Tier) -> Self {
        match t {
            recipe::Tier::Draft => Tier::Draft,
            recipe::Tier::Preview => Tier::Preview,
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

/// A placed light the bake lights with: its volume and its strength in
/// the bundle's units, the light on a surface facing it at a share of 1
/// (`transport::light_share`; `cache::PageLight::lights` of its definition
/// for a fitted bake).
#[derive(Clone, Debug)]
pub struct LightBake {
    pub light: PointLight,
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
    /// the checksums and [`BAKE_VERSION`] (`level_packs::lightmap_recipe::state_hash`).
    pub state_hash: Sha256,
    pub world: &'a World<'a>,
    /// The coverage the tracer's alpha tests read.
    pub masks: &'a Masks,
    pub mesh: &'a Mesh,
    pub pages: &'a [PageSpec],
    pub suns: &'a [SunBake],
    /// The placed lights: the paths' hits take them, and each texel their
    /// direct light ([`crate::placed`]).
    pub lights: &'a [LightBake],
    /// The transfer the manifest names: how the light, in page units,
    /// stands to the retail page's value (`level_packs::lightmap_bundle::Transfer`).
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
    /// Where the receivers' cache lives ([`crate::receivers_cache`], beside
    /// the transport cache); `None` keeps no cache.
    pub receivers_cache: Option<&'a std::path::Path>,
}

/// What a bake made and what it took.
pub struct Baked {
    pub bundle: Bundle,
    pub state_hash: Sha256,
    /// A bake of some pages only ([`bake_bsp_pages`]): the page indexes it
    /// baked; the bundle holds those and no others, and the caller carries
    /// the rest from the bundle before it (`Bundle::carry_pages_from`).
    /// `None`: every page.
    pub only: Option<Vec<u32>>,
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
    /// The charts repacked onto the bundle's pages (`crate::repack`), the
    /// pages that kept retail's layout, and the target the charts were
    /// drawn at, bundle texels a metre.
    pub packed_charts: usize,
    pub kept_pages: usize,
    pub texels_per_metre: f64,
    /// The memory profile it ran under.
    pub memory: Memory,
    /// Where its time went.
    pub phases: Phases,
}

/// The most a group of pages may hold while its paths run under
/// [`Memory::Low`] ([`group_bytes`]). A group of half-covered pages still
/// fills a chunk of paths under it, so the GPU's passes stay as few.
pub const GROUP_BYTES: usize = Memory::Low.group_bytes();

/// What bounds a page group ([`joins`]): the bytes it holds, its covered
/// texels (one chunk of paths, within the device's bindings) and the
/// read-back buffers its passes in flight map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The most the group holds ([`group_bytes`]).
    pub bytes: usize,
    /// The most covered texels (`gpu_paths::PathTracer::group_covered`).
    pub covered: usize,
    /// The bytes of the passes' read-back buffers mapped at once.
    pub read_back: usize,
}

impl Bounds {
    /// [`Memory::Low`]'s bounds where the device takes a whole chunk of
    /// paths: [`GROUP_BYTES`], [`gpu_paths::CHUNK`] covered texels and one
    /// pass in flight.
    pub const LOW: Bounds = Bounds {
        bytes: GROUP_BYTES,
        covered: gpu_paths::CHUNK,
        read_back: gpu_paths::READ_BACK_BYTES,
    };

    /// `memory`'s bounds where a group holds at most `covered` covered
    /// texels and the passes run `chunk` paths at once (the path tracer's
    /// `group_covered` and `chunk`, which the device caps).
    pub fn new(memory: Memory, covered: usize, chunk: usize) -> Self {
        Bounds {
            bytes: memory.group_bytes(),
            covered,
            read_back: memory.passes_in_flight() * chunk * gpu_paths::SAMPLE_BYTES,
        }
    }
}

/// What a group of pages with `texels` texels, `covered` of them covered,
/// holds at most from its paths to its last page's finish, with `suns`
/// suns, under `bounds`. Held throughout: per texel its receiver, its
/// footprint and each sun's `V`. On top, the most of four steps, which
/// never overlap within a group:
///
/// - the GPU's paths: the covered texels' sums, their inputs on the
///   device, their places and picks, and the larger of an input block
///   being written and the samples mapped for the passes in flight;
/// - the finish: the sums and every page's baked layers as `bake_pages`
///   hands them over, and a page's sun layers;
/// - the CPU's paths (a page the GPU cannot take): its sums, its active
///   texels and their samples, and the baked layers;
/// - the shade step: the baked layers and the waves' pages' strips and
///   seam seeds, `shade::WORK_BYTES` over every page in flight at once
///   ([`shade::plan_page`], `shade_waves`).
///
/// The layers a page's steps make (its bundle page and shade layers) are
/// the BSP's, held to the end, and not in this bound. Where the memory
/// profile overlaps groups ([`Memory::overlap`]), one group's finish and
/// shade run beside the next group's paths: two groups' bounds at once.
pub fn group_bytes(texels: usize, covered: usize, suns: usize, bounds: &Bounds) -> usize {
    let baked = std::mem::size_of::<[f32; 3]>() + 4 * std::mem::size_of::<[f32; 4]>() + 4;
    let held = texels * (std::mem::size_of::<crate::receivers::Texel>() + suns * 4)
        + crate::receivers::Footprints::bytes(texels, covered);
    let sums = crate::accumulate::Accumulator::covered_bytes(texels, covered);
    let gpu = sums
        + covered * (gpu_paths::TEXEL_IN_BYTES + 2 * std::mem::size_of::<usize>() + 4)
        + gpu_paths::UPLOAD_BYTES.max(bounds.read_back);
    let finish = sums + texels * (baked + suns * std::mem::size_of::<[f32; 4]>());
    let cpu = sums
        + covered * (std::mem::size_of::<usize>() + std::mem::size_of::<Option<crate::paths::Sample>>())
        + texels * baked;
    let shading = texels * baked + shade::WORK_BYTES;
    held + gpu.max(finish).max(cpu).max(shading)
}

/// Whether a page of `texels` texels, `covered` covered, joins a group
/// that holds `held` of each: the group stays within `bounds`' covered
/// texels and bytes. An empty group takes any page.
pub fn joins(held: (usize, usize), texels: usize, covered: usize, suns: usize, bounds: &Bounds) -> bool {
    held == (0, 0)
        || (held.1 + covered <= bounds.covered
            && group_bytes(held.0 + texels, held.1 + covered, suns, bounds) <= bounds.bytes)
}

/// Where a bake's time went (the `phases` line `h2 lighting lightmaps`
/// prints). Setup, raster, receivers, sun and paths are the bake's own
/// thread, end to end. A group's last steps (CPU paths, denoise, placed
/// lights, shade, finish) run beside the next group's where the profile
/// overlaps groups: those are each page's time, summed (`shade` on a
/// thread of its own, the rest a page at a time beside it, or on every
/// core for the last group), so they can sum past the bake's seconds;
/// `steps` is their wall time, `last` the last group's, which nothing
/// overlaps. `waited` is the time the next group stood waiting for the
/// group before's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Phases {
    /// The scene flattened, the tracer's and the paths' pipelines.
    pub setup: Duration,
    /// Pages rasterised into their texels.
    pub raster: Duration,
    /// Receivers resolved (`receivers::edge_receivers`,
    /// `receivers::resolve_traced`), or read from the receivers' cache.
    pub receivers: Duration,
    /// Of `receivers`: the edge texels' receivers (`edge_receivers`).
    pub receivers_edges: Duration,
    /// Of `receivers`: the groups' footprints traced (`resolve_traced`).
    pub receivers_resolve: Duration,
    /// Of `receivers`: the cache's key, reads and writes.
    pub receivers_cache: Duration,
    /// The receivers came from the cache ([`crate::receivers_cache`]).
    pub receivers_cached: bool,
    /// The suns' visibility traced (`sun::visibility_pages`).
    pub sun: Duration,
    /// The GPU's paths, inputs to layers: on the device, their sums and
    /// the denoiser too (`gpu_sums`).
    pub paths: Duration,
    /// Of `paths`: its steps ([`gpu_paths::PathTimes`]).
    pub path_times: gpu_paths::PathTimes,
    /// The paths of pages the GPU could not take, on the CPU.
    pub cpu_paths: Duration,
    /// The CPU's denoiser, for pages whose paths were summed on the CPU
    /// (`denoise::filter`).
    pub denoise: Duration,
    /// The placed lights' direct light at the texels (`placed::apply`).
    pub placed: Duration,
    /// The shade layers (`shade::bake_page`).
    pub shade: Duration,
    /// Of `shade`: its steps ([`shade::Times`]), summed over pages.
    pub shade_times: shade::Times,
    /// Of `shade`: the rays it traced, through [`crate::coalesce`].
    pub shade_trace: crate::coalesce::Counts,
    /// The sun layers, the seams found and the finish (`finish::finish`).
    pub finish: Duration,
    /// Of `finish`: the sun layers (`sun_layer`).
    pub sun_layers: Duration,
    /// Of `finish`: the page's seams found (`receivers::seams`).
    pub seams: Duration,
    /// Of `finish`: its steps ([`finish::Times`]).
    pub finish_times: finish::Times,
    /// Every group's last steps, wall time.
    pub steps: Duration,
    /// The last group's last steps, wall time: nothing runs beside them.
    pub last: Duration,
    /// Waiting for the group before's shade and finish.
    pub waited: Duration,
    /// The shade layers' densities settled ([`settle_shades`]).
    pub settle: Duration,
    /// Groups of pages the paths ran in.
    pub groups: usize,
}

impl std::fmt::Display for Phases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = |d: Duration| d.as_secs_f64();
        let (p, t) = (&self.path_times, &self.finish_times);
        write!(
            f,
            "setup {:.2} s, raster {:.2} s, receivers {:.2} s{} (edges {:.2}, resolve {:.2}, cache {:.2}), sun {:.2} s, \
             paths {:.2} s (prep {:.2}, submit {:.2}, wait {:.2}, read {:.2}), cpu paths {:.2} s, denoise {:.2} s, \
             placed {:.2} s, shade {:.2} s, finish {:.2} s (sun layers {:.2}, seams {:.2}, setup {:.2}, fill {:.2}, \
             stitch {:.2}, mips {:.2}), steps {:.2} s wall (last group {:.2} s), waited {:.2} s, settle {:.2} s; {} groups",
            s(self.setup),
            s(self.raster),
            s(self.receivers),
            if self.receivers_cached { " (cached)" } else { "" },
            s(self.receivers_edges),
            s(self.receivers_resolve),
            s(self.receivers_cache),
            s(self.sun),
            s(self.paths),
            s(p.prep),
            s(p.submit),
            s(p.wait),
            s(p.read),
            s(self.cpu_paths),
            s(self.denoise),
            s(self.placed),
            s(self.shade),
            s(self.finish),
            s(self.sun_layers),
            s(self.seams),
            s(t.setup),
            s(t.fill),
            s(t.stitch),
            s(t.mips),
            s(self.steps),
            s(self.last),
            s(self.waited),
            s(self.settle),
            self.groups
        )?;
        let (h, n) = (&self.shade_times, &self.shade_trace);
        write!(
            f,
            "\n  shade phases: lattices {:.2} s, seam seeds {:.2}, raster {:.2}, hard rays {:.2}, void fill {:.2}, \
             seeds/bisect {:.2}, distance {:.2}, thin casters {:.2}, gutter {:.2}; tracer {:.2} s in {} submits of {} \
             requests, {} rays",
            s(h.lattices),
            s(h.ghosts),
            s(h.raster),
            s(h.hard),
            s(h.void),
            s(h.bisect),
            s(h.distance),
            s(h.thin),
            s(h.gutter),
            s(n.traced),
            n.submits,
            n.requests,
            n.rays
        )
    }
}

/// A page rasterised, its sun layers and paths not yet made.
struct Pending {
    index: u32,
    page: crate::receivers::Page,
    /// Its edge texels given a receiver (`receivers::edge_receivers`).
    edges: usize,
    /// Its receivers are resolved (read from the cache); otherwise the
    /// group's flush resolves them together.
    resolved: bool,
}

/// What a group's last steps read: everything but the group itself, all
/// shared with the thread that runs them beside the next group.
struct Finishing<'s, 'a, 'w> {
    scene: &'s Scene<'a, 'w>,
    tracer: &'s Tracer,
    /// The tracer's scene on the CPU, for the traces a paced bake keeps
    /// off the device (`Tracer::trace_or_walk`).
    walk: &'s flat::Scene,
    mesh: &'s Mesh,
    suns: &'s [SunBake],
    sun_params: &'s [SunParams],
    shade_cap: u32,
    tier: Tier,
    fill: Option<&'s PageFill>,
}

/// What a group's last steps made: its pages and their shade, in order.
#[derive(Default)]
struct Finished {
    pages: Vec<(lightmap_bundle::Page, Option<shade::Want>, Vec<bool>)>,
    gpu_pages: usize,
    samples: u64,
    cpu_paths: Duration,
    denoise: Duration,
    placed: Duration,
    shade: Duration,
    shade_times: shade::Times,
    shade_trace: crate::coalesce::Counts,
    finish: Duration,
    sun_layers: Duration,
    seams: Duration,
    finish_times: finish::Times,
    /// The steps' wall time.
    wall: Duration,
}

/// A page's layers, out of [`Finishing::run`]'s workers: the page, its
/// samples and its times.
type Made = (lightmap_bundle::Page, u64, PageTimes);

/// One page's last steps' times, out of [`Finishing::run`]'s workers.
#[derive(Clone, Copy, Default)]
struct PageTimes {
    denoise: Duration,
    placed: Duration,
    sun_layers: Duration,
    seams: Duration,
    finish: finish::Times,
}

/// The framed pages of a group, in shade waves ([`Finishing::run`]): each
/// wave's pages shade side by side and in lockstep, one thread a page,
/// their strips and seam seeds together within [`shade::WORK_BYTES`] (as
/// [`group_bytes`] counts the step), so many small pages go at once, each
/// its whole page in one strip, and a page too big for the budget shades
/// alone over strips of it. Largest first: a wave's pages, alike in size,
/// have alike round counts and finish together.
fn shade_waves(plans: &[Option<shade::Plan>]) -> Vec<Vec<usize>> {
    let mut framed: Vec<(usize, usize)> = plans
        .iter()
        .enumerate()
        .filter_map(|(k, p)| match p {
            Some(shade::Plan::Framed(p)) => Some((k, p.hold)),
            _ => None,
        })
        .collect();
    framed.sort_by(|a, b| b.1.cmp(&a.1));
    let mut waves = Vec::new();
    let (mut wave, mut held) = (Vec::new(), 0usize);
    for (k, hold) in framed {
        if !wave.is_empty() && held + hold > shade::WORK_BYTES {
            waves.push(std::mem::take(&mut wave));
            held = 0;
        }
        wave.push(k);
        held += hold;
    }
    if !wave.is_empty() {
        waves.push(wave);
    }
    waves
}

/// Threads the pages' denoise, placed lights and finish run on
/// ([`Finishing::run`]): one beside the next group's steps (the bake's
/// own thread rasterises, resolves receivers and submits the paths, and
/// the shade beside it fans out over every core already: more workers
/// here oversubscribed the cores and slowed every step of the bake); every
/// core where nothing runs beside them (the last group, or the `low`
/// profile, whose steps run in turn).
pub fn finish_workers(beside_next: bool, cores: usize) -> usize {
    if beside_next { 1 } else { cores.max(1) }
}

impl Finishing<'_, '_, '_> {
    /// The group's pages: first the CPU paths of any page whose GPU paths
    /// are `None`; then, side by side, the group's pages in shade waves
    /// (one thread a page in flight: the pages trace in lockstep, and the
    /// waves hold at most the work budget in all) and each page's denoise
    /// (where the GPU has not), placed lights, fill, sun layers and finish,
    /// on `workers` threads ([`finish_workers`]). `visible` is each sun's
    /// `V` over the group's pages, `baked` each page's paths.
    fn run(
        &self,
        group: Vec<Pending>,
        visible: Vec<Vec<Vec<f32>>>,
        baked: Vec<Option<crate::accumulate::BakedPage>>,
        workers: usize,
    ) -> Finished {
        let wall = Instant::now();
        let mut out = Finished::default();
        let baked: Vec<std::sync::Mutex<Option<crate::accumulate::BakedPage>>> = group
            .iter()
            .zip(baked)
            .map(|(w, on_gpu)| {
                out.gpu_pages += usize::from(on_gpu.is_some());
                let started = Instant::now();
                let b = on_gpu
                    .unwrap_or_else(|| paths::bake_page(self.scene, self.mesh, &w.page, self.tier.plan(), None));
                out.cpu_paths += started.elapsed();
                std::sync::Mutex::new(Some(b))
            })
            .collect();
        // A card's back face shades: no void, no contact (`trace_two_sided`).
        // The pages' rays go through the coalescer's round gate
        // ([`crate::coalesce`]): a wave's round, every page's batch in one
        // submission.
        let merged = crate::coalesce::Coalescer::new(|rays: &[flat::Ray]| self.tracer.trace_two_sided_or_walk(rays, self.walk));
        let trace = |rays: &[flat::Ray]| merged.trace(rays);
        let views = |k: usize| visible.iter().map(|s| s[k].as_slice()).collect::<Vec<_>>();
        let (shades, made) = std::thread::scope(|s| {
            // The group's pages shade in waves, in lockstep: each page's
            // round waits at the coalescer until every page of its wave
            // has asked, so a round of the whole wave reaches the device
            // as one submission and under load what stretches is the
            // rays, not a round trip a page. The layers are the same
            // whatever the strips and the batching; the pages come back in
            // order.
            let shading = s.spawn(|| {
                let shade_page = |k: usize, work: usize| {
                    let started = Instant::now();
                    let (shaded, times) = shade::bake_page_timed(
                        &trace,
                        self.mesh,
                        &group[k].page,
                        &views(k),
                        self.sun_params,
                        self.shade_cap,
                        work,
                    );
                    (shaded, started.elapsed(), times)
                };
                let plans: Vec<Option<shade::Plan>> = (0..group.len())
                    .map(|k| {
                        shade::plan_page(
                            self.mesh,
                            &group[k].page,
                            &views(k),
                            self.sun_params,
                            self.shade_cap,
                        )
                    })
                    .collect();
                let mut shades: Vec<(Option<shade::Baked>, Duration, shade::Times)> =
                    vec![(None, Duration::ZERO, shade::Times::default()); group.len()];
                // Pages whose layer traces no ray shade here on the wave's
                // thread: a round would only wait on them.
                for k in 0..group.len() {
                    if !matches!(plans[k], Some(shade::Plan::Framed(_))) {
                        shades[k] = shade_page(k, shade::WORK_BYTES);
                    }
                }
                for wave in shade_waves(&plans) {
                    let baked = crate::transport::par_each_on(wave.len(), wave.len(), |j| {
                        let k = wave[j];
                        let work = match &plans[k] {
                            Some(shade::Plan::Framed(p)) => p.work,
                            _ => shade::WORK_BYTES,
                        };
                        let _round = merged.page();
                        shade_page(k, work)
                    });
                    for (k, b) in wave.into_iter().zip(baked) {
                        shades[k] = b;
                    }
                }
                shades
            });
            let made: Vec<Made> = crate::transport::par_each_on(group.len(), workers, |k| {
                let w = &group[k];
                let mut baked = baked[k]
                    .lock()
                    .expect("a page's layers")
                    .take()
                    .expect("each page is finished once");
                let started = Instant::now();
                crate::denoise::filter(&w.page, &mut baked);
                let denoise = started.elapsed();
                let started = Instant::now();
                crate::placed::apply(self.scene, self.mesh, &w.page, &mut baked);
                let placed = started.elapsed();
                if let Some(fill) = self.fill {
                    fill.apply(&w.page, &mut baked);
                }
                let mut times = PageTimes {
                    denoise,
                    placed,
                    ..PageTimes::default()
                };
                let started = Instant::now();
                let layers: Vec<Vec<[f32; 4]>> = self
                    .suns
                    .iter()
                    .zip(views(k))
                    .map(|(s, visibility)| {
                        sun_layer(
                            &w.page,
                            SunInput {
                                direction: s.direction,
                                visibility,
                            },
                        )
                    })
                    .collect();
                times.sun_layers = started.elapsed();
                let started = Instant::now();
                let stitches = crate::receivers::seams(self.mesh, w.page.index, w.page.size);
                times.seams = started.elapsed();
                let (page, finished) =
                    finish::finish_timed(&w.page, &baked, &layers, Options::default(), &stitches);
                times.finish = finished;
                (page, baked.samples, times)
            });
            (shading.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), made)
        });
        out.shade_trace = merged.counts();
        for (k, ((mut page, samples, t), (shaded, shade_time, shade_times))) in made.into_iter().zip(shades).enumerate() {
            out.samples += samples;
            out.denoise += t.denoise;
            out.placed += t.placed;
            let f = &mut out.finish_times;
            f.setup += t.finish.setup;
            f.fill += t.finish.fill;
            f.stitch += t.finish.stitch;
            f.mips += t.finish.mips;
            out.sun_layers += t.sun_layers;
            out.seams += t.seams;
            out.finish += t.sun_layers + t.seams + t.finish.setup + t.finish.fill + t.finish.stitch + t.finish.mips;
            out.shade += shade_time;
            out.shade_times += shade_times;
            let want = shaded.as_ref().map(|s| shade::Want {
                crop: s.shade.crop,
                density: s.density,
                edge: s.edge,
            });
            // Which page texels a triangle covers, kept for the gutter's
            // rewrite over the finished pages ([`shade::rewrite_gutter`]).
            let covered = if shaded.is_some() {
                group[k].page.texels.iter().map(|t| t.covered()).collect()
            } else {
                Vec::new()
            };
            page.shade = shaded.map(|s| s.shade);
            out.pages.push((page, want, covered));
        }
        out.wall = wall.elapsed();
        out
    }
}

/// The pages finished so far, in order, and what their steps counted.
#[derive(Default)]
struct Done {
    pages: Vec<lightmap_bundle::Page>,
    wants: Vec<Option<shade::Want>>,
    /// Each page's covered texels (empty for a page with no shade).
    covered: Vec<Vec<bool>>,
    gpu_pages: usize,
    samples: u64,
}

impl Done {
    fn take(&mut self, f: Finished, phases: &mut Phases) {
        for (page, want, covered) in f.pages {
            self.pages.push(page);
            self.wants.push(want);
            self.covered.push(covered);
        }
        self.gpu_pages += f.gpu_pages;
        self.samples += f.samples;
        phases.cpu_paths += f.cpu_paths;
        phases.denoise += f.denoise;
        phases.placed += f.placed;
        phases.shade += f.shade;
        phases.shade_times += f.shade_times;
        let n = &mut phases.shade_trace;
        n.requests += f.shade_trace.requests;
        n.submits += f.shade_trace.submits;
        n.rays += f.shade_trace.rays;
        n.traced += f.shade_trace.traced;
        phases.finish += f.finish;
        phases.sun_layers += f.sun_layers;
        phases.seams += f.seams;
        let t = &mut phases.finish_times;
        t.setup += f.finish_times.setup;
        t.fill += f.finish_times.fill;
        t.stitch += f.finish_times.stitch;
        t.mips += f.finish_times.mips;
        phases.steps += f.wall;
    }
}

/// Bakes one BSP under the memory profile `memory`. `cache` is its
/// transport and the fitted baseline's surfel radiance
/// (`cache::Baseline::surfels` as `Solved::surfel`); without it the paths
/// end dark, with one line on stderr saying so. The paths run on the GPU
/// when `input.sky_table` is given, else on the CPU. Every profile bakes
/// the same bundle.
pub fn bake_bsp(
    input: &BspInput,
    tier: Tier,
    memory: Memory,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: Option<(&Transport, &Solved)>,
) -> Result<Baked> {
    bake_bsp_within(input, tier, memory, None, device, queue, cache)
}

/// [`bake_bsp`] with the page groups held within `bounds` in place of the
/// profile's: the tests' way to bake one BSP in many groups and in one.
pub fn bake_bsp_within(
    input: &BspInput,
    tier: Tier,
    memory: Memory,
    bounds: Option<Bounds>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: Option<(&Transport, &Solved)>,
) -> Result<Baked> {
    bake_bsp_with(input, tier, memory, bounds, None, device, queue, cache)
}

/// [`bake_bsp`] for the pages in `only` and no others: the sun's
/// visibility, the paths, the shade and the finish run for those pages
/// alone, so a change that reaches a few pages (a moved light, a geometry
/// edit in one area) costs their share of the bake
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Baking some pages").
/// The bake reads every page's receivers as a whole bake does (from the
/// receivers' cache, else drawn); while it is writing that cache (the
/// first bake of a BSP) it bakes every page and `Baked::only` is `None`.
/// Page indexes `input.pages` has not are ignored.
pub fn bake_bsp_pages(
    input: &BspInput,
    tier: Tier,
    memory: Memory,
    only: &std::collections::BTreeSet<u32>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: Option<(&Transport, &Solved)>,
) -> Result<Baked> {
    bake_bsp_with(input, tier, memory, None, Some(only), device, queue, cache)
}

#[allow(clippy::too_many_arguments)]
fn bake_bsp_with(
    input: &BspInput,
    tier: Tier,
    memory: Memory,
    bounds: Option<Bounds>,
    only: Option<&std::collections::BTreeSet<u32>>,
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
    let how = How {
        tier,
        memory,
        bounds,
        tail,
        gpu: Some(cache),
        tail_name,
        only,
    };
    bake(input, &how, device, queue)
}

/// A progressive bake (gpu-lightmaps.md, "Progressive bakes"): the
/// [`Tier::Preview`] bake first, handed to `first`, which writes it so the
/// game and Studio draw it at once; then the [`Tier::Standard`] bake of the
/// same state, returned, which the caller writes over it. The second bake
/// reads the receivers the first cached ([`BspInput::receivers_cache`]).
pub fn bake_bsp_progressive(
    input: &BspInput,
    memory: Memory,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: Option<(&Transport, &Solved)>,
    first: impl FnOnce(&Baked) -> Result<()>,
) -> Result<Baked> {
    // Of the progress a paced bake prints (`pace`): the preview's 8
    // samples, then the standard's.
    let span = crate::pace::span(0.0, 0.15);
    let preview = bake_bsp(input, Tier::Preview, memory, device, queue, cache)?;
    drop(span);
    first(&preview)?;
    drop(preview);
    let _span = crate::pace::span(0.15, 1.0);
    bake_bsp(input, Tier::Standard, memory, device, queue, cache)
}

/// What [`prepare_receivers`] reads: the part of a [`BspInput`] the
/// receivers depend on, none of which the transport or the fit makes.
pub struct ReceiversPrep<'a> {
    pub recipe: &'a Recipe,
    pub world: &'a World<'a>,
    pub masks: &'a Masks,
    pub mesh: &'a Mesh,
    pub pages: &'a [PageSpec],
    /// Where the receivers' cache goes ([`BspInput::receivers_cache`]).
    pub cache: &'a std::path::Path,
}

/// Covered texels a page group holds in [`prepare_receivers`] before its
/// rays are traced, in blocks of `receivers::SEGMENT_BLOCK` texels.
const PREPARE_GROUP_COVERED: usize = 1 << 19;

/// Resolves the receivers of every page at `tier`'s density and writes them
/// to the receivers' cache ([`crate::receivers_cache`]), so the bake that
/// follows reads them. The receivers read the geometry and the pages, never
/// the transport or the fit, so the caller runs this beside them
/// (live-gi.md, "Transport, offline"); the bake then finds the cache
/// and resolves nothing. A cache of this key already there is left alone.
/// The pages, their order and the resolve are the ones [`bake_bsp`] makes,
/// so the cache is the one a bake would have written.
pub fn prepare_receivers(prep: &ReceiversPrep, tier: Tier, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<()> {
    ensure!(!prep.pages.is_empty(), "the BSP has no lightmap pages");
    let density = tier.density(prep.recipe);
    let packed = crate::repack::repack(
        prep.mesh,
        prep.pages,
        density,
        prep.recipe.texels_per_metre_at(recipe::Tier::from(tier)),
    );
    let mesh = &packed.mesh;
    let file = crate::receivers_cache::path(prep.cache, density);
    let list: Vec<(u32, [u32; 2])> = prep.pages.iter().map(|s| (s.index, s.size.map(|v| v * density))).collect();
    let key = crate::receivers_cache::key(mesh, prep.world, prep.masks, &list);
    if crate::receivers_cache::Reader::open(&file, &key).is_some() {
        return Ok(());
    }
    let mut writer = crate::receivers_cache::Writer::create(&file, &key, prep.pages.len() as u32)?;
    let scene_gpu = flat::Scene::new(&prep.world.tris, &prep.world.bvh, prep.masks);
    let tracer = Tracer::new(device, queue, &scene_gpu);
    let rasteriser = Rasteriser::new(device, queue);
    let mut group: Vec<(crate::receivers::Page, usize)> = Vec::new();
    let mut covered = 0usize;
    let mut flush = |group: &mut Vec<(crate::receivers::Page, usize)>, covered: &mut usize| -> Result<()> {
        // Each page's edge receivers (already on every core within a page).
        for (page, edges) in group.iter_mut() {
            *edges = receivers::edge_receivers(mesh, page);
        }
        let mut todo: Vec<&mut crate::receivers::Page> = group.iter_mut().map(|(p, _)| p).collect();
        receivers::resolve_traced(mesh, &mut todo, &|rays: &[flat::Ray]| {
            tracer.trace_two_sided_or_walk(rays, &scene_gpu)
        });
        for (page, edges) in group.drain(..) {
            writer.page(&page, edges)?;
        }
        *covered = 0;
        Ok(())
    };
    for spec in prep.pages {
        let page = rasteriser.page(mesh, spec.index, spec.size.map(|v| v * density));
        covered += page.covered();
        group.push((page, 0));
        if covered >= PREPARE_GROUP_COVERED {
            flush(&mut group, &mut covered)?;
        }
    }
    flush(&mut group, &mut covered)?;
    writer.finish()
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
    let how = How {
        tier,
        memory: Memory::Low,
        bounds: None,
        tail,
        gpu: None,
        tail_name,
        only: None,
    };
    bake(input, &how, device, queue)
}

/// How [`bake`] runs. `gpu` is `Some(cache)` to run the paths on the GPU,
/// ending in that cache's solve; `tail` is the CPU's, for the pages the
/// GPU cannot take.
struct How<'a> {
    tier: Tier,
    memory: Memory,
    bounds: Option<Bounds>,
    tail: &'a dyn Tail,
    gpu: Option<Option<(&'a Transport, &'a Solved)>>,
    tail_name: &'static str,
    /// Bake only these pages ([`bake_bsp_pages`]).
    only: Option<&'a std::collections::BTreeSet<u32>>,
}

/// The bake.
fn bake(input: &BspInput, how: &How, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Baked> {
    let started = Instant::now();
    let (tier, memory) = (how.tier, how.memory);
    ensure!(!input.pages.is_empty(), "the BSP has no lightmap pages");
    let mut phases = Phases::default();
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
        lights: input.lights.iter().map(|l| l.light.clone()).collect(),
        ..Sources::default()
    };
    let lights = Lights {
        suns: input.suns.iter().map(|s| s.colour).collect(),
        lights: input.lights.iter().map(|l| l.colour).collect(),
    };
    // The GPU's paths carry no gel: a light with one lights its bounce
    // there flat; its direct light at the texels keeps it (`placed`).
    let gelled = sources.lights.iter().filter(|l| l.cone.as_ref().is_some_and(|c| c.gel.is_some())).count();
    let gpu_sources = (gelled > 0).then(|| Sources {
        lights: sources
            .lights
            .iter()
            .cloned()
            .map(|mut l| {
                if let Some(c) = l.cone.as_mut() {
                    c.gel = None;
                }
                l
            })
            .collect(),
        ..sources.clone()
    });
    let scene = Scene {
        world: input.world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: how.tail,
        sky: input.sky,
    };
    let where_ = format!("light bake: {} BSP {}", input.map, input.bsp);
    let path_tracer = match (how.gpu, &input.sky_table) {
        (None, _) => None,
        (Some(_), None) => {
            eprintln!("{where_}: no sky table; the paths run on the CPU");
            None
        }
        (Some(cache), Some(sky)) => {
            if gelled > 0 {
                eprintln!("{where_}: {gelled} placed lights' gels are left out of their bounce light on the GPU; their direct light keeps them");
            }
            let inputs = gpu_paths::Inputs {
                world: input.world,
                sources: gpu_sources.as_ref().unwrap_or(&sources),
                lights: &lights,
                looks: &looks,
                tail: cache,
                sky,
            };
            match PathTracer::new(&tracer, &inputs) {
                Ok(p) => Some(p.with_memory(memory)),
                Err(e) => {
                    eprintln!("{where_}: {e:#}; the paths run on the CPU");
                    None
                }
            }
        }
    };
    phases.setup = started.elapsed();
    let bounds = how.bounds.unwrap_or_else(|| match &path_tracer {
        Some(p) => Bounds::new(memory, p.group_covered(), p.chunk()),
        None => Bounds::new(memory, gpu_paths::CHUNK, gpu_paths::CHUNK),
    });
    let density = tier.density(input.recipe);
    // The charts on the bundle's pages (gpu-lightmaps.md, "Repacked
    // charts"): every step below reads the repacked mesh.
    let at = Instant::now();
    let packed = crate::repack::repack(
        input.mesh,
        input.pages,
        density,
        input.recipe.texels_per_metre_at(recipe::Tier::from(tier)),
    );
    let mesh = &packed.mesh;
    phases.setup += at.elapsed();
    let (mut texels, mut held_footprints, mut edge_texels) = (0u64, 0u64, 0u64);
    let sun_params: Vec<SunParams> = input
        .suns
        .iter()
        .map(|s| SunParams {
            radius_degrees: input.recipe.sun_radius_deg,
            ..SunParams::new(s.direction, tier.sun_rays())
        })
        .collect();
    let finishing = Finishing {
        scene: &scene,
        tracer: &tracer,
        walk: &scene_gpu,
        mesh,
        suns: input.suns,
        sun_params: &sun_params,
        shade_cap: u32::from(input.recipe.shade_density),
        tier,
        fill: input.fill,
    };
    // A group's suns' visibility in shared batches, then its paths; the
    // sun layers and the shade wait for the paths, a page at a time after
    // them ([`Finishing::run`]), so the paths' window holds only `V`
    // ([`group_bytes`]).
    let head = |group: &[Pending], phases: &mut Phases| {
        let refs: Vec<&crate::receivers::Page> = group.iter().map(|w| &w.page).collect();
        let at = Instant::now();
        // Of the group's progress (`pace`): the suns, the paths, then the
        // shade and finish.
        let span = crate::pace::span(0.0, 0.2);
        let visible: Vec<Vec<Vec<f32>>> = sun_params
            .iter()
            .map(|params| sun::visibility_pages(&tracer, mesh, &refs, params))
            .collect();
        drop(span);
        phases.sun += at.elapsed();
        let _span = crate::pace::span(0.2, 0.9);
        let at = Instant::now();
        let baked: Vec<Option<crate::accumulate::BakedPage>> = match &path_tracer {
            Some(p) => match p.bake_pages(mesh, &refs, tier.plan()) {
                Ok(b) => b.into_iter().map(Some).collect(),
                // A group over the device's limits: each page alone, as
                // a page is baked by itself.
                Err(_) => group
                    .iter()
                    .map(|w| {
                        p.bake_page(mesh, &w.page, tier.plan(), None)
                            .inspect_err(|e| {
                                eprintln!("{where_}: page {}: {e:#}; its paths run on the CPU", w.index)
                            })
                            .ok()
                    })
                    .collect(),
            },
            None => group.iter().map(|_| None).collect(),
        };
        phases.paths += at.elapsed();
        (visible, baked)
    };
    // The receivers' cache: read in page order where its key matches,
    // written in page order where it does not.
    let at = Instant::now();
    let cache_file = input.receivers_cache.map(|dir| crate::receivers_cache::path(dir, density));
    let cache_key = cache_file.as_ref().map(|_| {
        let list: Vec<(u32, [u32; 2])> = input
            .pages
            .iter()
            .map(|s| (s.index, s.size.map(|v| v * density)))
            .collect();
        crate::receivers_cache::key(mesh, input.world, input.masks, &list)
    });
    let mut reader = match (&cache_file, &cache_key) {
        (Some(f), Some(k)) => crate::receivers_cache::Reader::open(f, k),
        _ => None,
    };
    phases.receivers_cached = reader.is_some();
    let mut writer = match (&reader, &cache_file, &cache_key) {
        (None, Some(f), Some(k)) => crate::receivers_cache::Writer::create(f, k, input.pages.len() as u32)
            .inspect_err(|e| eprintln!("{where_}: the receivers' cache is not kept: {e:#}"))
            .ok(),
        _ => None,
    };
    let opened = at.elapsed();
    phases.receivers += opened;
    phases.receivers_cache += opened;
    // A cache being written wants every page's receivers and its first
    // bake is whole.
    let only = how.only.filter(|_| writer.is_none());
    let baking = |index: u32| only.is_none_or(|o| o.contains(&index));
    let to_bake = input.pages.iter().filter(|p| baking(p.index)).count();
    let cores = crate::transport::threads();
    let mut done = Done::default();
    std::thread::scope(|s| {
        // The group before's last steps, running beside this group's.
        let mut behind: Option<std::thread::ScopedJoinHandle<'_, Finished>> = None;
        // Pages flushed so far: a group's span of the progress a paced
        // bake prints (`pace`) is its share of the pages.
        let mut flushed = 0usize;
        let all_pages = to_bake.max(1) as f32;
        // `last`: no group follows, so its last steps run here on every
        // core rather than beside the next group's.
        let mut flush = |group: &mut Vec<Pending>, phases: &mut Phases, done: &mut Done, last: bool| {
            if group.is_empty() {
                return;
            }
            let mut group = std::mem::take(group);
            let _span = crate::pace::span(flushed as f32 / all_pages, (flushed + group.len()) as f32 / all_pages);
            flushed += group.len();
            // The group's receivers not read from the cache, their rays
            // traced together.
            let at = Instant::now();
            let mut todo: Vec<&mut crate::receivers::Page> =
                group.iter_mut().filter(|w| !w.resolved).map(|w| &mut w.page).collect();
            if !todo.is_empty() {
                // A card has no inside to push a centre out of.
                receivers::resolve_traced(mesh, &mut todo, &|rays: &[flat::Ray]| {
                    tracer.trace_two_sided_or_walk(rays, &scene_gpu)
                });
            }
            let resolved = at.elapsed();
            phases.receivers_resolve += resolved;
            let at = Instant::now();
            if let Some(w) = writer.as_mut() {
                let wrote = group.iter().try_for_each(|p| w.page(&p.page, p.edges));
                if let Err(e) = wrote {
                    eprintln!("{where_}: the receivers' cache is not kept: {e:#}");
                    writer = None;
                }
            }
            let wrote = at.elapsed();
            phases.receivers_cache += wrote;
            phases.receivers += resolved + wrote;
            let (visible, baked) = head(&group, phases);
            phases.groups += 1;
            if let Some(h) = behind.take() {
                let at = Instant::now();
                let f = h.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
                phases.waited += at.elapsed();
                done.take(f, phases);
            }
            let finishing = &finishing;
            if memory.overlap() && !last {
                let workers = finish_workers(true, cores);
                behind = Some(s.spawn(move || finishing.run(group, visible, baked, workers)));
            } else {
                let f = finishing.run(group, visible, baked, finish_workers(false, cores));
                if last {
                    phases.last = f.wall;
                }
                done.take(f, phases);
            }
        };
        // Pages wait in a group until their covered texels would pass
        // one chunk of paths (or their bytes the profile's bound), so the
        // GPU's passes take many small pages a submission.
        let mut group: Vec<Pending> = Vec::new();
        let (mut group_covered, mut group_texels) = (0usize, 0usize);
        for (k, spec) in input.pages.iter().enumerate() {
            let size = spec.size.map(|s| s * density);
            let at = Instant::now();
            let cached = reader.as_mut().and_then(|r| {
                r.next(spec.index, size)
                    .inspect_err(|e| eprintln!("{where_}: the receivers' cache: {e:#}; made again"))
                    .ok()
            });
            let (page, edges, resolved) = match cached {
                Some((page, edges)) => {
                    let read = at.elapsed();
                    phases.receivers += read;
                    phases.receivers_cache += read;
                    (page, edges, true)
                }
                None => {
                    if reader.take().is_some() {
                        // A cache that fails partway is made again next
                        // time.
                        if let Some(f) = &cache_file {
                            let _ = std::fs::remove_file(f);
                        }
                        phases.receivers_cached = false;
                    }
                    let mut page = rasteriser.page(mesh, spec.index, size);
                    phases.raster += at.elapsed();
                    let at = Instant::now();
                    let edges = receivers::edge_receivers(mesh, &mut page);
                    let took = at.elapsed();
                    phases.receivers += took;
                    phases.receivers_edges += took;
                    (page, edges, false)
                }
            };
            if !baking(spec.index) {
                continue;
            }
            edge_texels += edges as u64;
            let covered = page.covered();
            texels += covered as u64;
            held_footprints += crate::receivers::held_footprints(mesh, &page) as u64;
            if !group.is_empty()
                && !joins(
                    (group_texels, group_covered),
                    page.texels.len(),
                    covered,
                    input.suns.len(),
                    &bounds,
                )
            {
                flush(&mut group, &mut phases, &mut done, false);
                (group_covered, group_texels) = (0, 0);
            }
            group_covered += covered;
            group_texels += page.texels.len();
            group.push(Pending {
                index: spec.index,
                page,
                edges,
                resolved,
            });
            if path_tracer.is_none() {
                flush(&mut group, &mut phases, &mut done, k + 1 == input.pages.len());
                (group_covered, group_texels) = (0, 0);
            }
        }
        flush(&mut group, &mut phases, &mut done, true);
        if let Some(h) = behind.take() {
            let at = Instant::now();
            let f = h.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
            phases.waited += at.elapsed();
            done.take(f, &mut phases);
        }
    });
    if let Some(w) = writer {
        let at = Instant::now();
        if let Err(e) = w.finish() {
            eprintln!("{where_}: the receivers' cache is not kept: {e:#}");
        }
        let wrote = at.elapsed();
        phases.receivers += wrote;
        phases.receivers_cache += wrote;
    }
    if let Some(p) = &path_tracer {
        phases.path_times = p.take_times();
    }
    let Done {
        mut pages,
        wants,
        covered,
        gpu_pages,
        samples,
    } = done;
    // The seams between pages: each page was finished on its own, so the
    // texels either side of a chart's edge against a chart on another page
    // are stitched here, over the finished pages.
    let at = Instant::now();
    let sizes: std::collections::HashMap<u32, [u32; 2]> =
        pages.iter().map(|p| (p.index, [p.width, p.height])).collect();
    let cross = receivers::cross_seams(mesh, &|p| sizes.get(&p).copied());
    finish::stitch_pages(&mut pages, &cross, input.suns.len());
    // The shade's gutter agrees with the finished `V` there.
    for (page, covered) in pages.iter_mut().zip(&covered) {
        shade::rewrite_gutter(page, covered);
    }
    phases.seams += at.elapsed();
    let at = Instant::now();
    let shade_bytes = settle_shades(&mut pages, &wants, input.suns.len(), shade::BYTE_LIMIT);
    phases.settle = at.elapsed();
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
    manifest.packed = packed.charts.clone();
    Ok(Baked {
        pages: pages.len(),
        bundle: Bundle::halo2(manifest, pages),
        state_hash,
        only: only.map(|o| input.pages.iter().map(|p| p.index).filter(|i| o.contains(i)).collect()),
        texels,
        samples,
        seconds: started.elapsed().as_secs_f64(),
        tail: how.tail_name,
        gpu_pages,
        held_footprints,
        edge_texels,
        skyless_texels: path_tracer.as_ref().map_or(0, PathTracer::skyless),
        shade_bytes,
        packed_charts: packed.charts.len(),
        kept_pages: packed.kept.len(),
        texels_per_metre: packed.target,
        memory,
        phases,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(hold: usize) -> Option<shade::Plan> {
        Some(shade::Plan::Framed(shade::Planned {
            work: shade::WORK_BYTES,
            hold,
        }))
    }

    /// A wave's pages together hold at most the budget: many small pages
    /// at once, largest first, a page that fills the budget alone; pages
    /// that trace no ray are never in a wave.
    #[test]
    fn waves_fill_the_budget() {
        let small = shade::GHOST_BYTES + 1;
        let plans = vec![
            framed(small),
            framed(shade::WORK_BYTES),
            None,
            Some(shade::Plan::Uniform),
            framed(small),
        ];
        let waves = shade_waves(&plans);
        assert_eq!(waves, vec![vec![1], vec![0, 4]]);
        for wave in &waves {
            let held: usize = wave
                .iter()
                .map(|&k| match &plans[k] {
                    Some(shade::Plan::Framed(p)) => p.hold,
                    _ => 0,
                })
                .sum();
            assert!(held <= shade::WORK_BYTES, "{held} over a wave's budget");
        }
        // Small pages share a wave until the budget is full.
        let many = vec![framed(small); 2 * (shade::WORK_BYTES / small)];
        let waves = shade_waves(&many);
        assert!(waves.iter().all(|w| w.len() <= shade::WORK_BYTES / small));
        assert_eq!(waves.iter().map(Vec::len).sum::<usize>(), many.len());
    }

    /// The work a planned small page runs under takes its whole page in
    /// one strip, and the bytes the page really holds never pass the bound
    /// that work came from.
    #[test]
    fn a_whole_page_strip_is_the_planned_work() {
        for &(w, h, d) in &[(64usize, 64usize, 2usize), (256, 128, 4), (1024, 1024, 1)] {
            let whole = shade::strip_bytes(w, h, d);
            assert_eq!(
                shade::strip_rows_within(w, d, whole),
                h,
                "{w} by {h} at {d}x"
            );
            assert!(
                shade::real_strip_bytes(w, h, d) <= whole,
                "{w} by {h} at {d}x"
            );
        }
    }
}
