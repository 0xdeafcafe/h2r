//! Effects to start from. Their numbers are ours, not a retail tag's, and
//! they name no tags: each item says what to choose for it.

use key_curves::{Curve, Key, Keyed, Value};
use serde::{Deserialize, Serialize};
use tags::defs::{self, Record, Val};

use crate::clip::{Clip, add, copy, marker_index};
use crate::curve::Shape;
use crate::drive::{CurveName, Drive};
use crate::edit::{blank, set_drive, set_shape};
use crate::fields::{block_mut, slot};
use crate::place::{Need, definition, insert_event};
use crate::view::{ItemId, Kind, List};
use crate::{Refused, Result, TICK};

/// An effect to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    /// One event with nothing in it.
    Blank,
    Spark,
    Explosion,
    Smoke,
    MuzzleFlash,
    Teleport,
}

impl Template {
    pub const ALL: [Self; 6] = [
        Self::Blank,
        Self::Spark,
        Self::Explosion,
        Self::Smoke,
        Self::MuzzleFlash,
        Self::Teleport,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Blank => "Blank",
            Self::Spark => "Spark",
            Self::Explosion => "Explosion",
            Self::Smoke => "Smoke",
            Self::MuzzleFlash => "Muzzle flash",
            Self::Teleport => "Teleport",
        }
    }

    /// What to choose for each of its items, in a new effect made from it.
    /// An item nobody chose a tag for does not play.
    pub fn wants(self) -> Result<Vec<(ItemId, &'static str)>> {
        Ok(self.build()?.wants)
    }

    pub(crate) fn record(self) -> Result<Record> {
        Ok(self.build()?.effect)
    }

    /// Everything in it, to paste.
    pub(crate) fn clip(self) -> Result<Clip> {
        let built = self.build()?;
        let items: Vec<ItemId> = built.wants.iter().map(|w| w.0).collect();
        copy(&built.effect, &items)
    }

    fn build(self) -> Result<Build> {
        let mut b = Build::new()?;
        match self {
            Self::Blank => {
                b.event(0.0, TICK)?;
            }
            Self::Spark => spark(&mut b)?,
            Self::Explosion => explosion(&mut b)?,
            Self::Smoke => smoke(&mut b)?,
            Self::MuzzleFlash => muzzle_flash(&mut b)?,
            Self::Teleport => teleport(&mut b)?,
        }
        Ok(b)
    }
}

/// The inputs the templates use, by their place in [`crate::INPUTS`].
const AGE: u8 = 0;
const EVENT: u8 = 4;
const RANDOM: [u8; 3] = [2, 3, 14];

/// Emitter shapes, by the game's number.
const SPRAYER: i64 = 0;
const DISC: i64 = 1;
const GLOBE: i64 = 2;
const IMPLODE: i64 = 3;
const HALO: i64 = 5;

/// An effect as it is put together.
struct Build {
    effect: Record,
    wants: Vec<(ItemId, &'static str)>,
}

impl Build {
    fn new() -> Result<Self> {
        let mut effect = defs::default_record(definition("")?);
        *slot(&mut effect, "loop_start_event")? = Val::Int(-1);
        *slot(&mut effect, "location_index")? = Val::Int(-1);
        // Where the effect is.
        marker_index(&mut effect, None)?;
        Ok(Self {
            effect,
            wants: Vec::new(),
        })
    }

    /// The next event, by its number.
    fn event(&mut self, wait: f64, length: f64) -> Result<usize> {
        let at = block_mut(&mut self.effect, "events")?.len();
        let need = Need {
            length: [length; 2],
            ..Need::moment()
        };
        insert_event(&mut self.effect, at, wait, need)?;
        Ok(at)
    }

    fn put(&mut self, event: usize, list: List, r: Record, want: &'static str) -> Result<()> {
        let id = add(&mut self.effect, event, list, r)?;
        self.wants.push((id, want));
        Ok(())
    }

    /// Something that happens as an event starts.
    fn part(&mut self, event: usize, kind: Kind, want: &'static str) -> Result<()> {
        self.put(event, kind.list(), blank(kind)?, want)
    }

    /// A particle system with one emitter.
    fn particles(
        &mut self,
        event: usize,
        want: &'static str,
        shape: i64,
        curves: Vec<(CurveName, Shape, Drive)>,
    ) -> Result<()> {
        let mut system = blank(Kind::Particles)?;
        let emitter = block_mut(&mut system, "emitters")?
            .first_mut()
            .ok_or_else(|| Refused("a new particle system has no emitter".into()))?;
        *slot(emitter, "emission_shape")? = Val::Int(shape);
        for (name, shape, by) in curves {
            set_shape(emitter, name, &shape)?;
            set_drive(emitter, name, by)?;
        }
        self.put(event, List::Particles, system, want)
    }
}

/// A curve that never changes.
fn fixed(name: CurveName, v: f64) -> (CurveName, Shape, Drive) {
    (name, Shape::number(v), Drive::by(AGE))
}

/// Between two values, each particle its own. Curves with the same `which`
/// draw the same number.
fn mixed(name: CurveName, low: f64, high: f64, which: usize) -> (CurveName, Shape, Drive) {
    let by = Drive {
        range: RANDOM[which % RANDOM.len()],
        ..Drive::by(AGE)
    };
    (name, Shape::between(low, high), by)
}

fn line<V: Value>(keys: &[(f64, V)]) -> Result<Keyed<V>> {
    Curve::new(keys.iter().map(|(at, v)| Key::new(*at, *v)).collect())
        .map(Keyed::Curve)
        .map_err(|e| Refused(e.to_string()))
}

/// Keys along an input.
fn along(name: CurveName, input: u8, keys: &[(f64, f64)]) -> Result<(CurveName, Shape, Drive)> {
    let shape = Shape::Number {
        value: line(keys)?,
        to: None,
    };
    Ok((name, shape, Drive::by(input)))
}

/// Colours over a particle's life.
fn colours(keys: &[(f64, [f64; 3])]) -> Result<(CurveName, Shape, Drive)> {
    let keys: Vec<_> = keys
        .iter()
        .map(|(at, [r, g, b])| (*at, [*r, *g, *b, 1.0]))
        .collect();
    let shape = Shape::Colour {
        value: line(&keys)?,
        to: None,
    };
    Ok((CurveName::Tint, shape, Drive::by(AGE)))
}

fn spark(b: &mut Build) -> Result<()> {
    use CurveName::*;
    let hit = b.event(0.0, TICK)?;
    b.particles(
        hit,
        "a small bright streak that points the way it flies",
        SPRAYER,
        vec![
            fixed(SpawnRate, 12.0),
            mixed(Lifespan, 0.25, 0.6, 0),
            mixed(Speed, 1.0, 3.0, 1),
            fixed(Spread, 60.0),
            mixed(Size, 0.015, 0.03, 2),
            colours(&[(0.0, [1.0, 0.95, 0.8]), (1.0, [1.0, 0.4, 0.1])])?,
            along(Alpha, AGE, &[(0.5, 1.0), (1.0, 0.0)])?,
        ],
    )?;
    b.part(hit, Kind::Light, "a short, warm light")?;
    b.part(hit, Kind::Sound, "a crackle")
}

fn explosion(b: &mut Build) -> Result<()> {
    use CurveName::*;
    let blast = b.event(0.0, TICK)?;
    b.particles(
        blast,
        "a puff of fire",
        GLOBE,
        vec![
            fixed(SpawnRate, 24.0),
            mixed(Lifespan, 0.3, 0.6, 0),
            mixed(Speed, 0.5, 2.5, 1),
            fixed(ShapeSize, 0.25),
            along(Size, AGE, &[(0.0, 0.3), (1.0, 1.0)])?,
            colours(&[
                (0.0, [1.0, 0.95, 0.75]),
                (0.35, [1.0, 0.5, 0.12]),
                (1.0, [0.25, 0.08, 0.03]),
            ])?,
            along(Alpha, AGE, &[(0.0, 1.0), (0.4, 0.9), (1.0, 0.0)])?,
        ],
    )?;
    b.particles(
        blast,
        "a small bright streak that points the way it flies",
        GLOBE,
        vec![
            fixed(SpawnRate, 30.0),
            mixed(Lifespan, 0.5, 1.2, 0),
            mixed(Speed, 4.0, 9.0, 1),
            fixed(ShapeSize, 0.1),
            mixed(Size, 0.02, 0.05, 2),
            colours(&[(0.0, [1.0, 0.9, 0.6]), (1.0, [1.0, 0.3, 0.05])])?,
            along(Alpha, AGE, &[(0.6, 1.0), (1.0, 0.0)])?,
        ],
    )?;
    b.part(
        blast,
        Kind::Light,
        "a bright, warm light that dies in half a second",
    )?;
    b.part(blast, Kind::Sound, "the bang")?;
    b.part(blast, Kind::Decal, "a scorch mark")?;
    b.part(
        blast,
        Kind::Damage,
        "the damage it does, or take this out where something else does it",
    )?;
    let after = b.event(0.0, 0.5)?;
    b.particles(
        after,
        "a puff of dark smoke",
        GLOBE,
        vec![
            along(SpawnRate, EVENT, &[(0.0, 2.0), (1.0, 0.25)])?,
            mixed(Lifespan, 1.0, 2.0, 0),
            mixed(Speed, 0.2, 0.7, 1),
            fixed(ShapeSize, 0.4),
            along(Size, AGE, &[(0.0, 0.4), (1.0, 1.4)])?,
            colours(&[(0.0, [0.3, 0.26, 0.22]), (1.0, [0.12, 0.12, 0.12])])?,
            along(Alpha, AGE, &[(0.0, 0.0), (0.15, 0.6), (1.0, 0.0)])?,
        ],
    )
}

fn smoke(b: &mut Build) -> Result<()> {
    use CurveName::*;
    let rising = b.event(0.0, 4.0)?;
    b.particles(
        rising,
        "a soft puff of smoke",
        DISC,
        vec![
            fixed(SpawnRate, 0.5),
            mixed(Lifespan, 2.0, 4.0, 0),
            mixed(Speed, 0.25, 0.5, 1),
            fixed(Spread, 12.0),
            fixed(ShapeSize, 0.1),
            along(Size, AGE, &[(0.0, 0.2), (1.0, 1.2)])?,
            colours(&[(0.0, [0.45, 0.45, 0.45]), (1.0, [0.7, 0.7, 0.7])])?,
            along(Alpha, AGE, &[(0.0, 0.0), (0.2, 0.5), (1.0, 0.0)])?,
        ],
    )?;
    // It goes on for as long as something plays it.
    *slot(&mut b.effect, "loop_start_event")? = Val::Int(rising as i64);
    Ok(())
}

fn muzzle_flash(b: &mut Build) -> Result<()> {
    use CurveName::*;
    let shot = b.event(0.0, TICK)?;
    b.particles(
        shot,
        "a flash, with a few pictures to take turns",
        SPRAYER,
        vec![
            fixed(SpawnRate, 1.0),
            fixed(Lifespan, 0.06),
            mixed(Size, 0.18, 0.3, 0),
            colours(&[(0.0, [1.0, 0.97, 0.85]), (1.0, [1.0, 0.65, 0.3])])?,
            along(Alpha, AGE, &[(0.0, 1.0), (1.0, 0.0)])?,
        ],
    )?;
    b.part(shot, Kind::Light, "a warm light that lasts a tick or two")?;
    b.part(
        shot,
        Kind::Sound,
        "the shot, unless the weapon plays its own",
    )?;
    let wisps = b.event(0.0, 0.15)?;
    b.particles(
        wisps,
        "a thin wisp of smoke",
        SPRAYER,
        vec![
            fixed(SpawnRate, 0.7),
            mixed(Lifespan, 0.3, 0.6, 0),
            mixed(Speed, 0.2, 0.6, 1),
            fixed(Spread, 15.0),
            along(Size, AGE, &[(0.0, 0.04), (1.0, 0.2)])?,
            colours(&[(0.0, [0.8, 0.8, 0.8]), (1.0, [0.6, 0.6, 0.6])])?,
            along(Alpha, AGE, &[(0.0, 0.3), (1.0, 0.0)])?,
        ],
    )
}

fn teleport(b: &mut Build) -> Result<()> {
    use CurveName::*;
    let gather = b.event(0.0, 1.0)?;
    b.particles(
        gather,
        "a small soft glow",
        IMPLODE,
        vec![
            along(SpawnRate, EVENT, &[(0.0, 0.5), (1.0, 6.0)])?,
            mixed(Lifespan, 0.3, 0.5, 0),
            fixed(Speed, 2.0),
            fixed(ShapeSize, 0.8),
            mixed(Size, 0.03, 0.08, 1),
            colours(&[(0.0, [0.3, 0.6, 1.0]), (1.0, [0.85, 0.95, 1.0])])?,
            along(Alpha, AGE, &[(0.0, 0.0), (0.3, 1.0), (1.0, 1.0)])?,
        ],
    )?;
    b.part(gather, Kind::Sound, "a rising hum, a second long")?;
    let flash = b.event(0.0, TICK)?;
    b.particles(
        flash,
        "a large soft glow",
        SPRAYER,
        vec![
            fixed(SpawnRate, 2.0),
            fixed(Lifespan, 0.25),
            along(Size, AGE, &[(0.0, 0.6), (1.0, 1.6)])?,
            colours(&[(0.0, [1.0, 1.0, 1.0]), (1.0, [0.3, 0.6, 1.0])])?,
            along(Alpha, AGE, &[(0.0, 1.0), (1.0, 0.0)])?,
        ],
    )?;
    b.part(
        flash,
        Kind::Light,
        "a bright blue light that dies in half a second",
    )?;
    b.part(flash, Kind::Sound, "a snap")?;
    let ring = b.event(0.0, 0.2)?;
    b.particles(
        ring,
        "a small soft glow",
        HALO,
        vec![
            fixed(SpawnRate, 6.0),
            mixed(Lifespan, 0.4, 0.9, 0),
            mixed(Speed, 0.5, 1.5, 1),
            fixed(ShapeSize, 0.4),
            mixed(Size, 0.02, 0.05, 2),
            colours(&[(0.0, [0.85, 0.95, 1.0]), (1.0, [0.2, 0.4, 1.0])])?,
            along(Alpha, AGE, &[(0.0, 1.0), (1.0, 0.0)])?,
        ],
    )
}
