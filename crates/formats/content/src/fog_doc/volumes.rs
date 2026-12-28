//! A level's mist as a renderer's fog volume takes it: every number at one
//! hour, in linear light, with nothing left to look up.
use super::keys::at;
use super::place::{Body, Drift, Frame, Patches, Place, Plan, Shape, Under};
use super::{LevelFog, LevelMist};

/// Mist hides 19 parts in 20 of what is `sight` off: `exp(-3)` is left.
const GONE: f32 = 3.0;
/// The mist over a whole level goes so far down under its height.
const DOWN: f32 = 2000.0;

/// One mist at one hour. At a place in it the thickness for a world unit is
///
/// ```text
/// thick * plan * min(1, (ceiling - z) / soft)        (as patches tear it)
/// ```
///
/// from its floor up to its ceiling, and none elsewhere. One that
/// [`FogVolume::keeps_out`] thins the others.
#[derive(Clone, Debug, PartialEq)]
pub struct FogVolume {
    /// Where it lies, seen from above; `None` is the whole level.
    pub over: Option<Over>,
    /// Heights of the world, or over [`Over::ground`] at each place.
    pub floor: f32,
    pub ceiling: f32,
    /// It thins out over so much under its ceiling; 0 is not at all.
    pub soft: f32,
    /// What a world unit takes of what is behind it, as an exponent.
    pub thick: f32,
    /// The share of the light on it that it gives back, by colour, linear.
    /// It can be over 1.
    pub colour: [f32; 3],
    /// The light it gives by itself where one cannot see through it, linear:
    /// its colour times its glow. A place in it gives `gives * (1 - exp(-t))`
    /// for a thickness `t`.
    pub gives: [f32; 3],
    /// How much brighter it is towards the light than away from it, 0 to
    /// 0.9: the `g` of a phase function.
    pub towards: f32,
    pub shafts: bool,
    /// It is no mist, and gives no light: [`FogVolume::thick_at`] is the
    /// share of every other mist it takes away at a place, 0 to 1
    /// ([`thick_among`]).
    pub keeps_out: bool,
    pub patches: Patches,
    /// World units a second along x and y.
    pub blown: [f32; 2],
}

/// The part of a level a mist lies over.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    pub frame: Frame,
    pub plan: Plan,
    pub ground: Option<Under>,
}

/// The mists of a [`LevelFog`], with what takes long to work out kept from
/// one hour and one change to the next.
#[derive(Clone, Debug, Default)]
pub struct Volumes {
    mist: Option<LevelMist>,
    places: Vec<(Place, Plan)>,
}

impl Volumes {
    pub fn of(fog: &LevelFog) -> Self {
        let mut out = Self::default();
        out.follow(fog);
        out
    }

    /// Takes the fog as it is after a change.
    pub fn follow(&mut self, fog: &LevelFog) {
        self.mist.clone_from(&fog.mist);
        let was = std::mem::take(&mut self.places);
        let seen = fog.places.iter().filter(|p| !p.hidden);
        self.places = seen
            .map(|p| {
                let same = |w: &&(Place, Plan)| {
                    w.0.shape == p.shape && w.0.edge == p.edge && w.0.brushed == p.brushed
                };
                let plan = was
                    .iter()
                    .find(same)
                    .map_or_else(|| p.plan(), |w| w.1.clone());
                (p.clone(), plan)
            })
            .collect();
    }

    /// Whether the document has a mist over the whole level. The build writes
    /// it as the game's plane of fog too ([`super::MIST_TAG`]), and a renderer
    /// that draws it from here leaves that one out.
    pub fn has_level_mist(&self) -> bool {
        self.mist.is_some()
    }

    /// Every mist there is at an hour, the whole level's first.
    pub fn at(&self, hour: f32) -> Vec<FogVolume> {
        let whole = self.mist.iter().filter_map(|m| m.volume(hour));
        let placed = self
            .places
            .iter()
            .filter_map(|(p, plan)| p.volume(plan, hour));
        whole.chain(placed).collect()
    }
}

/// A colour as a screen shows it, as linear light.
pub fn linear(shown: [f32; 3]) -> [f32; 3] {
    shown.map(|v| v.max(0.0).powf(2.2))
}

fn made(
    over: Option<Over>,
    [floor, ceiling]: [f32; 2],
    colour: [f32; 3],
    body: &Body,
) -> FogVolume {
    let shown = linear(colour);
    let Drift { towards, speed, .. } = body.drift;
    let (s, c) = towards.to_radians().sin_cos();
    FogVolume {
        over,
        floor,
        ceiling,
        soft: 0.0,
        thick: 0.0,
        colour: shown.map(|v| v * body.takes),
        gives: shown.map(|v| v * body.glow),
        towards: body.towards,
        keeps_out: false,
        shafts: body.shafts,
        patches: body.patches,
        blown: [c * speed, s * speed],
    }
}

impl LevelMist {
    /// It at an hour as a fog volume, for a renderer that draws one in place
    /// of the game's own plane of fog; `None` when there is none of it then.
    pub fn volume(&self, hour: f32) -> Option<FogVolume> {
        let now = self.at(hour)?;
        Some(FogVolume {
            soft: now.deep,
            thick: GONE / now.sight,
            ..made(
                None,
                [now.height - DOWN, now.height],
                now.colour,
                &self.body,
            )
        })
    }
}

impl Place {
    /// It at an hour; `None` when there is none of it then.
    pub fn volume(&self, plan: &Plan, hour: f32) -> Option<FogVolume> {
        let amount = at(&self.amount, hour);
        let thick = if self.keeps_out {
            amount
        } else {
            GONE / at(&self.sight, hour).max(0.01) * amount
        };
        let empty =
            matches!(self.shape, Shape::Painted { .. }) && plan.bytes().iter().all(|v| *v == 0);
        if thick <= 0.0 || empty {
            return None;
        }
        let over = Over {
            frame: self.shape.frame(),
            plan: plan.clone(),
            ground: self.ground.clone(),
        };
        let mut out = FogVolume {
            soft: self.soft,
            thick,
            ..made(
                Some(over),
                self.heights(hour),
                at(&self.colour, hour),
                &self.body,
            )
        };
        if self.keeps_out {
            out.keeps_out = true;
            out.gives = [0.0; 3];
            out.patches.torn = 0.0;
        }
        Some(out)
    }
}

impl FogVolume {
    /// Its thickness at a place, before patches tear it.
    pub fn thick_at(&self, p: [f32; 3]) -> f32 {
        let (mut over, mut up) = (1.0, p[2]);
        if let Some(Over {
            frame,
            plan,
            ground,
        }) = &self.over
        {
            let share = frame.share([p[0], p[1]]);
            if !share.iter().all(|v| (0.0..=1.0).contains(v)) {
                return 0.0;
            }
            over = plan.at(share);
            up -= ground.as_ref().map_or(0.0, |g| g.at(share));
        }
        if !(self.floor..self.ceiling).contains(&up) {
            return 0.0;
        }
        let top = if self.soft > 0.0 {
            ((self.ceiling - up) / self.soft).min(1.0)
        } else {
            1.0
        };
        self.thick * over * top
    }
}

/// What a world unit takes at a place of all the mists together, before
/// patches tear them, with what [`FogVolume::keeps_out`] taken away.
pub fn thick_among(volumes: &[FogVolume], p: [f32; 3]) -> f32 {
    let of = |out: bool| {
        let these = volumes.iter().filter(move |v| v.keeps_out == out);
        these.map(|v| v.thick_at(p))
    };
    of(false).sum::<f32>() * of(true).map(|share| 1.0 - share.min(1.0)).product::<f32>()
}
