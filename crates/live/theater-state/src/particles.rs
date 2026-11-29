//! Playback's particles: each effect start's sparks, stepped at the fixed
//! 30 Hz tick from the start's seed alone and interpolated only for
//! drawing. The same film gives the same sparks at 60 fps, 120 fps or
//! stepped a tick at a time, and a seek gives the sparks a straight run
//! would have shown at that tick ([`Particles::rebuild`]).
//!
//! What an effect tag emits is [`EffectDefs`]': the tag loader's answer for
//! the effect's particle systems. A tag it does not answer is a named gap,
//! logged once by the caller ([`Particles::missing`]), with nothing drawn.

use std::collections::BTreeSet;

use film::state::{EffectStart, Frame};

/// Seconds a tick: playback steps at the game's rate, whatever the display.
pub const TICK: f32 = 1.0 / 30.0;
/// The most sparks alive at once. Past it a start's sparks are dropped
/// (counted in [`Particles::dropped`]); sized for big games, not a table.
pub const MAX_PARTICLES: usize = 1 << 17;
/// Ticks of starts a seek replays before its target, so the sparks alive
/// at the target are there: the longest spark life [`Emitter`] allows.
pub const MAX_LIFE_TICKS: u32 = 30 * 20;

/// One emitter of an effect: how many sparks its start makes and how they
/// move. Ranges are `[low, high]`, drawn uniformly from the start's seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    pub count: u16,
    /// World units a second, along the start's direction spread by `cone`.
    pub speed: [f32; 2],
    /// Half-angle of the spread, radians.
    pub cone: f32,
    /// Seconds, at most [`MAX_LIFE_TICKS`] ticks.
    pub life: [f32; 2],
    /// World units a second squared, down the world's z.
    pub gravity: f32,
    /// The fraction of speed kept each second.
    pub drag: f32,
    /// World units across.
    pub size: [f32; 2],
    /// What the renderer draws a spark with (`frame_scene::effect::EffectMaterial`).
    pub material: frame_scene::effect::EffectMaterial,
    /// A `D3DCOLOR`.
    pub colour: u32,
}

/// The effect tags' emitters.
pub trait EffectDefs {
    /// The emitters of effect tag `tag`; `None` for a tag the loader has
    /// not answered.
    fn emitters(&self, tag: u32) -> Option<&[Emitter]>;
}

/// A splitmix64 stream: the spark draws of one emitter of one start.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(start: &EffectStart, emitter: usize) -> Self {
        Self(start.seed ^ u64::from(start.id).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (emitter as u64) << 56)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, r: [f32; 2]) -> f32 {
        r[0] + (r[1] - r[0]) * self.unit()
    }
}

/// One spark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub effect: u32,
    pub emitter: u16,
    /// Its place at the tick before and at this tick: drawing blends them.
    pub previous: [f32; 3],
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub age: u32,
    pub life: u32,
    pub size: f32,
    pub material: frame_scene::effect::EffectMaterial,
    pub colour: u32,
    gravity: f32,
    drag: f32,
}

/// One spark as a frame draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spark {
    pub position: [f32; 3],
    pub size: f32,
    /// 1 when made, 0 at the end of its life.
    pub fade: f32,
    pub material: frame_scene::effect::EffectMaterial,
    pub colour: u32,
}

#[derive(Default)]
pub struct Particles {
    live: Vec<Particle>,
    /// Effect tags [`EffectDefs`] did not answer, for the caller's log.
    pub missing: BTreeSet<u32>,
    /// Starts with no place: no position and no object in the frame.
    pub unplaced: u64,
    /// Sparks past [`MAX_PARTICLES`].
    pub dropped: u64,
}

fn normalise(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// A direction within `cone` of `axis`, from two draws.
fn spread(axis: [f32; 3], cone: f32, rng: &mut Rng) -> [f32; 3] {
    let axis = normalise(axis).unwrap_or([0.0, 0.0, 1.0]);
    let (cos_max, turn) = (cone.cos(), rng.unit() * std::f32::consts::TAU);
    let cos = 1.0 - rng.unit() * (1.0 - cos_max);
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    // Any two axes square to `axis`.
    let other = if axis[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let a = normalise(cross(axis, other)).unwrap_or([1.0, 0.0, 0.0]);
    let b = cross(axis, a);
    let (c, s) = (turn.cos() * sin, turn.sin() * sin);
    [0, 1, 2].map(|i| axis[i] * cos + a[i] * c + b[i] * s)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Particles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub fn clear(&mut self) {
        self.live.clear();
    }

    /// The sparks of `start`, made on its tick, placed by the start or else
    /// by its object in `frame`.
    pub fn start(&mut self, start: &EffectStart, frame: &Frame, defs: &dyn EffectDefs) {
        let Some(emitters) = defs.emitters(start.tag) else {
            self.missing.insert(start.tag);
            return;
        };
        let object = frame.object(start.object);
        let Some(origin) = start
            .position
            .or_else(|| object.map(|o| o.nodes.first().map_or(o.transform.position, |n| [n.0[10], n.0[11], n.0[12]])))
        else {
            self.unplaced += 1;
            return;
        };
        let axis = start
            .direction
            .or_else(|| object.map(|o| o.transform.forward))
            .unwrap_or([0.0, 0.0, 1.0]);
        for (index, e) in emitters.iter().enumerate() {
            let mut rng = Rng::new(start, index);
            let life_cap = MAX_LIFE_TICKS as f32 * TICK;
            for _ in 0..e.count {
                if self.live.len() >= MAX_PARTICLES {
                    self.dropped += 1;
                    continue;
                }
                let dir = spread(axis, e.cone, &mut rng);
                let speed = rng.range(e.speed);
                let life = (rng.range(e.life).clamp(TICK, life_cap) / TICK).round() as u32;
                let size = rng.range(e.size);
                self.live.push(Particle {
                    effect: start.id,
                    emitter: index as u16,
                    previous: origin,
                    position: origin,
                    velocity: dir.map(|d| d * speed),
                    age: 0,
                    life,
                    size,
                    material: e.material,
                    colour: e.colour,
                    gravity: e.gravity,
                    drag: e.drag,
                });
            }
        }
    }

    /// One fixed tick: every spark moves and ages; the spent ones go.
    pub fn tick(&mut self) {
        for p in &mut self.live {
            p.previous = p.position;
            let keep = p.drag.clamp(0.0, 1.0).powf(TICK);
            p.velocity = p.velocity.map(|v| v * keep);
            p.velocity[2] -= p.gravity * TICK;
            for i in 0..3 {
                p.position[i] += p.velocity[i] * TICK;
            }
            p.age += 1;
        }
        self.live.retain(|p| p.age < p.life);
    }

    /// The sparks as drawn `alpha` (0 to 1) of the way to the next tick.
    pub fn draw(&self, alpha: f32) -> impl Iterator<Item = Spark> + '_ {
        let alpha = alpha.clamp(0.0, 1.0);
        self.live.iter().map(move |p| Spark {
            position: [0, 1, 2].map(|i| p.previous[i] + (p.position[i] - p.previous[i]) * alpha),
            size: p.size,
            fade: 1.0 - (p.age as f32 + alpha) / p.life.max(1) as f32,
            material: p.material,
            colour: p.colour,
        })
    }

    /// The sparks a straight run from the film's start would hold at
    /// `tick`: the starts of the ticks before it, up to [`MAX_LIFE_TICKS`]
    /// back, each made and stepped as playing made and stepped it.
    /// `frames` holds the frames of `tick - MAX_LIFE_TICKS ..= tick` it has,
    /// in tick order.
    pub fn rebuild<'a>(&mut self, frames: impl IntoIterator<Item = &'a Frame>, tick: u32, defs: &dyn EffectDefs) {
        self.live.clear();
        let from = tick.saturating_sub(MAX_LIFE_TICKS);
        let mut last = None;
        for frame in frames {
            if frame.tick < from || frame.tick > tick {
                continue;
            }
            if let Some(last) = last {
                for _ in last..frame.tick {
                    self.tick();
                }
            }
            for start in &frame.effects {
                self.start(start, frame, defs);
            }
            last = Some(frame.tick);
        }
        if let Some(last) = last {
            for _ in last..tick {
                self.tick();
            }
        }
    }
}
