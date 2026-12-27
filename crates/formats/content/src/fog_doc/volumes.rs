//! A level's mist as a renderer's fog volume takes it: every number at one
//! hour, in linear light, with nothing left to look up.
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
/// from its floor up to its ceiling, and none elsewhere.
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
    pub colour: [f32; 3],
    /// The light it gives by itself where one cannot see through it, linear:
    /// its colour times its glow. A place in it gives `gives * (1 - exp(-t))`
    /// for a thickness `t`.
    pub gives: [f32; 3],
    pub shafts: bool,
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
        let whole = self.mist.iter().map(LevelMist::volume);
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
    let colour = linear(colour);
    let Drift { towards, speed } = body.drift;
    let (s, c) = towards.to_radians().sin_cos();
    FogVolume {
        over,
        floor,
        ceiling,
        soft: 0.0,
        thick: 0.0,
        colour,
        gives: colour.map(|v| v * body.glow),
        shafts: body.shafts,
        patches: body.patches,
        blown: [c * speed, s * speed],
    }
}

impl LevelMist {
    /// It as a fog volume, for a renderer that draws one in place of the
    /// game's own plane of fog.
    pub fn volume(&self) -> FogVolume {
        FogVolume {
            soft: self.deep,
            thick: GONE / self.sight.max(0.01),
            ..made(
                None,
                [self.height - DOWN, self.height],
                self.colour,
                &self.body,
            )
        }
    }
}

impl Place {
    /// It at an hour; `None` when there is none of it then.
    pub fn volume(&self, plan: &Plan, hour: f32) -> Option<FogVolume> {
        let at = f64::from(hour);
        let thick = GONE / self.sight.at(at).max(0.01) * self.amount.at(at);
        let empty =
            matches!(self.shape, Shape::Painted { .. }) && plan.bytes().iter().all(|v| *v == 0);
        (thick > 0.0 && !empty).then(|| FogVolume {
            soft: self.soft,
            thick,
            ..made(
                Some(Over {
                    frame: self.shape.frame(),
                    plan: plan.clone(),
                    ground: self.ground.clone(),
                }),
                self.heights(hour),
                self.colour.at(at),
                &self.body,
            )
        })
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
