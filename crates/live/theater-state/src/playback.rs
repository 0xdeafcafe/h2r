//! Playback from the state track, with no simulation running: a fixed
//! 30 Hz clock over the track's frames, the particles stepped on that
//! clock, and a [`Sample`] between two frames for drawing.
//!
//! ```text
//! display frame ──> Playback::advance(dt) ── whole ticks ──> particles.tick + starts
//!                                         └─ remainder ───> alpha
//! Sample { frame t, frame t + 1, alpha } ──> camera::Rig, scene::build ──> FrameScene
//! ```

use std::io::{Read, Seek};

use anyhow::{Context, Result};
use film::file::{FilmReader, StateBlock};
use film::state::{Frame, Object, SoundStart, Transform};

use frame_scene::RenderCamera;
use sim_effects::particle::stepper::Scene;

use crate::particles::{EffectDefs, MAX_LIFE_TICKS, Particles, TICK};

/// Blocks kept decoded: the one playing, the next, and one a seek left.
const CACHED_BLOCKS: usize = 3;
/// A move this far in one tick is a teleport or a respawn: drawn at its
/// new place, not slid there.
pub const SNAP_DISTANCE: f32 = 4.0;

/// Where a track's blocks come from: a film file, or blocks in memory.
pub trait Blocks {
    /// The blocks, in tick order, each following the one before.
    fn blocks(&self) -> &[StateBlock];
    /// A block's frames, keyframe first.
    fn read(&mut self, block: &StateBlock) -> Result<Vec<Frame>>;
}

impl<R: Read + Seek> Blocks for FilmReader<R> {
    fn blocks(&self) -> &[StateBlock] {
        &self.state_blocks
    }
    fn read(&mut self, block: &StateBlock) -> Result<Vec<Frame>> {
        self.read_state(block)
    }
}

/// Blocks held in memory, as [`film::state::BlockEncoder::finish`] made
/// them: a live recording's, or a test's.
#[derive(Default)]
pub struct Memory {
    blocks: Vec<StateBlock>,
    raw: Vec<Vec<u8>>,
}

impl Memory {
    pub fn push(&mut self, raw: Vec<u8>) -> Result<()> {
        let (first, count) = film::state::block_range(&raw)?;
        if let Some(last) = self.blocks.last() {
            anyhow::ensure!(last.end() == first, "a state block at tick {first} follows one ending before {}", last.end());
        }
        self.blocks.push(StateBlock { first, count, offset: self.raw.len() as u64, len: raw.len() as u32 });
        self.raw.push(raw);
        Ok(())
    }
}

impl Blocks for Memory {
    fn blocks(&self) -> &[StateBlock] {
        &self.blocks
    }
    fn read(&mut self, block: &StateBlock) -> Result<Vec<Frame>> {
        let raw = self.raw.get(block.offset as usize).context("no such state block")?;
        film::state::decode_block(raw)
    }
}

/// A film's state track, decoded a block at a time.
pub struct Track<B: Blocks> {
    source: B,
    cache: Vec<(StateBlock, Vec<Frame>)>,
}

impl<B: Blocks> Track<B> {
    pub fn new(source: B) -> Self {
        Self { source, cache: Vec::new() }
    }

    pub fn source(&self) -> &B {
        &self.source
    }

    /// The first tick the track holds, `None` for a film without one.
    pub fn first(&self) -> Option<u32> {
        self.source.blocks().first().map(|b| b.first)
    }

    /// The last tick the track holds.
    pub fn last(&self) -> Option<u32> {
        self.source.blocks().last().map(|b| b.end() - 1)
    }

    /// The block holding `tick`.
    pub fn block_at(&self, tick: u32) -> Option<StateBlock> {
        let blocks = self.source.blocks();
        let i = blocks.partition_point(|b| b.end() <= tick);
        blocks.get(i).copied().filter(|b| b.holds(tick))
    }

    /// Decode the block holding `tick` if it is not decoded. `false` when
    /// the track does not hold `tick`.
    pub fn load(&mut self, tick: u32) -> Result<bool> {
        if let Some(i) = self.cache.iter().position(|(b, _)| b.holds(tick)) {
            // Most recently used last: the cache drops from the front.
            let hit = self.cache.remove(i);
            self.cache.push(hit);
            return Ok(true);
        }
        let Some(block) = self.block_at(tick) else {
            return Ok(false);
        };
        let frames = self.source.read(&block).with_context(|| format!("state block at tick {}", block.first))?;
        if self.cache.len() >= CACHED_BLOCKS {
            self.cache.remove(0);
        }
        self.cache.push((block, frames));
        Ok(true)
    }

    /// The frame of `tick`, if its block is decoded ([`Track::load`]).
    pub fn get(&self, tick: u32) -> Option<&Frame> {
        let (block, frames) = self.cache.iter().find(|(b, _)| b.holds(tick))?;
        frames.get((tick - block.first) as usize)
    }

    /// The frames of `from ..= to` the track holds, decoding as it goes.
    pub fn frames(&mut self, from: u32, to: u32) -> Result<Vec<Frame>> {
        let mut out = Vec::new();
        let mut tick = from;
        while tick <= to {
            if !self.load(tick)? {
                // A tick before the track's first: go on from its first.
                match self.source.blocks().iter().find(|b| b.first > tick).copied() {
                    Some(b) if b.first <= to => {
                        tick = b.first;
                        continue;
                    }
                    _ => break,
                }
            }
            if let Some(f) = self.get(tick) {
                out.push(f.clone());
            }
            tick += 1;
        }
        Ok(out)
    }
}

/// One object as drawn between two frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub id: u32,
    pub kind: u8,
    pub tag: u32,
    pub transform: Transform,
    /// World space, blended.
    pub nodes: Vec<[f32; 13]>,
    pub sphere: ([f32; 3], f32),
    pub permutations: Vec<u8>,
}

/// Two frames and how far between them a display frame is.
pub struct Sample<'a> {
    pub frame: &'a Frame,
    /// The next tick's frame; `None` at the track's end (the last frame holds).
    pub next: Option<&'a Frame>,
    pub alpha: f32,
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn far(a: [f32; 3], b: [f32; 3]) -> bool {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > SNAP_DISTANCE * SNAP_DISTANCE
}

/// Blend two nodes: scale, axes and position, each linearly (the axes stay
/// near unit length over one tick's turn).
fn blend_node(a: &[f32; 13], b: &[f32; 13], t: f32) -> [f32; 13] {
    let mut out = [0f32; 13];
    for i in 0..13 {
        out[i] = a[i] + (b[i] - a[i]) * t;
    }
    out
}

impl Sample<'_> {
    /// Object `id` as drawn: blended toward the next frame, or the next
    /// frame's place when it moved past [`SNAP_DISTANCE`] or changed its
    /// node count. `None` when the frame does not hold it.
    pub fn object(&self, id: u32) -> Option<Pose> {
        let a = self.frame.object(id)?;
        Some(self.pose(a, self.next.and_then(|n| n.object(id))))
    }

    fn pose(&self, a: &Object, b: Option<&Object>) -> Pose {
        let t = self.alpha.clamp(0.0, 1.0);
        let b = b.filter(|b| {
            b.nodes.len() == a.nodes.len() && b.tag == a.tag && !far(a.transform.position, b.transform.position)
        });
        let (transform, nodes, sphere) = match b {
            Some(b) => (
                Transform {
                    position: lerp3(a.transform.position, b.transform.position, t),
                    forward: lerp3(a.transform.forward, b.transform.forward, t),
                    up: lerp3(a.transform.up, b.transform.up, t),
                    scale: a.transform.scale + (b.transform.scale - a.transform.scale) * t,
                },
                a.nodes.iter().zip(&b.nodes).map(|(x, y)| blend_node(&x.0, &y.0, t)).collect(),
                {
                    let c = lerp3([a.sphere[0], a.sphere[1], a.sphere[2]], [b.sphere[0], b.sphere[1], b.sphere[2]], t);
                    (c, a.sphere[3].max(b.sphere[3]))
                },
            ),
            None => (a.transform, a.nodes.iter().map(|n| n.0).collect(), ([a.sphere[0], a.sphere[1], a.sphere[2]], a.sphere[3])),
        };
        Pose {
            id: a.id,
            kind: a.kind,
            tag: a.tag,
            transform,
            nodes,
            sphere,
            permutations: a.permutations.clone(),
        }
    }

    /// Every object of the frame, as drawn.
    pub fn objects(&self) -> impl Iterator<Item = Pose> + '_ {
        self.frame.objects.iter().map(move |a| self.pose(a, self.next.and_then(|n| n.object(a.id))))
    }
}

/// The fixed-step clock: the film tick shown and the time past it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub tick: u32,
    /// Seconds past `tick`, under one [`TICK`].
    pub carry: f32,
    /// Film seconds a second.
    pub speed: f32,
    pub paused: bool,
}

impl Clock {
    pub fn at(tick: u32) -> Self {
        Self { tick, carry: 0.0, speed: 1.0, paused: false }
    }

    /// The fraction of the way to the next tick.
    pub fn alpha(&self) -> f32 {
        (self.carry / TICK).clamp(0.0, 1.0)
    }

    /// Move on by `dt` wall seconds; the whole ticks passed.
    pub fn advance(&mut self, dt: f32) -> u32 {
        if self.paused || !(dt > 0.0) {
            return 0;
        }
        self.carry += dt * self.speed;
        let ticks = (self.carry / TICK).floor();
        self.carry -= ticks * TICK;
        ticks as u32
    }
}

/// Theater playing a film from its state track.
pub struct Playback<B: Blocks> {
    pub track: Track<B>,
    pub clock: Clock,
    pub particles: Particles,
    /// The view the particle inputs 12 and 13 read: position, forward and
    /// up, set from the camera the frame was last drawn with.
    view: [f32; 9],
    /// The sound starts of the ticks stepped since [`Playback::take_sounds`].
    sounds: Vec<SoundStart>,
}

impl<B: Blocks> Playback<B> {
    /// Playback at the track's first tick.
    pub fn new(track: Track<B>, defs: &dyn EffectDefs) -> Result<Self> {
        let first = track.first().context("the film holds no state track")?;
        let mut p = Self { track, clock: Clock::at(first), particles: Particles::new(), view: Scene::default().view, sounds: Vec::new() };
        p.seek(first, defs)?;
        Ok(p)
    }

    /// Show tick `tick` (held to the track): the frame, and the sparks a
    /// straight run would hold there. The time past the tick is dropped.
    pub fn seek(&mut self, tick: u32, defs: &dyn EffectDefs) -> Result<()> {
        let (first, last) = (self.track.first().unwrap_or(0), self.track.last().unwrap_or(0));
        let tick = tick.clamp(first, last);
        let frames = self.track.frames(tick.saturating_sub(MAX_LIFE_TICKS), tick)?;
        self.particles.rebuild(&frames, tick, self.view, defs);
        self.track.load(tick)?;
        self.clock.tick = tick;
        self.clock.carry = 0.0;
        self.sounds.clear();
        Ok(())
    }

    /// Move on by `dt` wall seconds. Each whole tick passed steps the
    /// particles and takes its starts. At the track's end the clock holds.
    pub fn advance(&mut self, dt: f32, defs: &dyn EffectDefs) -> Result<u32> {
        let ticks = self.clock.advance(dt);
        let last = self.track.last().unwrap_or(self.clock.tick);
        let mut stepped = 0;
        for _ in 0..ticks {
            if self.clock.tick >= last {
                self.clock.carry = 0.0;
                break;
            }
            self.step(defs)?;
            stepped += 1;
        }
        // The next frame, for drawing between.
        self.track.load(self.clock.tick + 1)?;
        Ok(stepped)
    }

    /// One tick forward, paused or not (a frame step).
    pub fn step(&mut self, defs: &dyn EffectDefs) -> Result<()> {
        let tick = self.clock.tick + 1;
        if !self.track.load(tick)? {
            return Ok(());
        }
        self.clock.tick = tick;
        self.particles.tick(defs, Scene { ticks: tick as i32, view: self.view, dt: TICK });
        if let Some(frame) = self.track.get(tick) {
            for start in &frame.effects {
                self.particles.start(start, frame, defs);
            }
            self.sounds.extend_from_slice(&frame.sounds);
        }
        Ok(())
    }

    /// Take the particle view from the camera the scene is drawn with.
    pub fn set_view(&mut self, camera: &RenderCamera) {
        let [p, f, u] = [camera.position, camera.forward, camera.up];
        self.view = [p[0], p[1], p[2], f[0], f[1], f[2], u[0], u[1], u[2]];
    }

    /// What to draw now.
    pub fn sample(&self) -> Option<Sample<'_>> {
        let frame = self.track.get(self.clock.tick)?;
        Some(Sample { frame, next: self.track.get(self.clock.tick + 1), alpha: self.clock.alpha() })
    }

    /// The sounds started since the last call, for the audio feed.
    pub fn take_sounds(&mut self) -> Vec<SoundStart> {
        std::mem::take(&mut self.sounds)
    }
}
