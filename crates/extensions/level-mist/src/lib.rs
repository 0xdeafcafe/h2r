//! A level's mist as the renderer draws it (docs/engine/native-render/post/mist.md,
//! "From the fog document"): each [`FogVolume`] of the document's at an hour
//! as a [`mist::Volume`]. The game draws with it, and an editor's picture
//! through [`Shown`].
use std::sync::Arc;

use content::fog_doc::{self, FogVolume, LevelFog, Plan, Under, Volumes};
use native_render::cluster_light::PlacedLight;
use native_render::mist::{self, Lamp, Level, Volume};
use serde::{Deserialize, Serialize};

const _: () = assert!(fog_doc::place::SIDE == mist::SIDE && fog_doc::place::WHOLE as f32 == mist::WHOLE);

/// A plan and the ground under it as the renderer has them. The document's
/// are held with them, so theirs stay the same memory for as long.
#[derive(Clone, Debug)]
struct Sent {
    plan: Plan,
    ground: Option<Under>,
    cells: Arc<[u8]>,
    heights: Option<Arc<[f32]>>,
}

impl Sent {
    fn new(over: &fog_doc::Over) -> Self {
        Self {
            plan: over.plan.clone(),
            ground: over.ground.clone(),
            cells: over.plan.bytes().into(),
            heights: over.ground.as_ref().map(|g| g.heights().into()),
        }
    }

    fn is(&self, over: &fog_doc::Over) -> bool {
        let ground = match (&self.ground, &over.ground) {
            (Some(a), Some(b)) => std::ptr::eq(a.heights(), b.heights()),
            (None, None) => true,
            _ => false,
        };
        ground && std::ptr::eq(self.plan.bytes(), over.plan.bytes())
    }
}

/// The mist of a level at an hour, as an editor gives it to its picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// Its mists. An air in it is not drawn by this.
    pub fog: LevelFog,
    pub hour: f32,
}

impl Shown {
    /// Why it cannot be drawn.
    pub fn problem(&self) -> Option<String> {
        if !self.hour.is_finite() {
            return Some("the hour is no number".into());
        }
        self.fog.problem()
    }

    /// Whether it is another picture from one moment to the next: its patches
    /// drift, or its shafts are gathered over a few frames.
    pub fn moves(&self) -> bool {
        let whole = self.fog.mist.iter().filter(|m| !m.hidden).map(|m| &m.body);
        let placed = self.fog.places.iter().filter(|p| !p.hidden && !p.keeps_out).map(|p| &p.body);
        whole.chain(placed).any(|b| b.shafts || b.patches.torn > 0.0 && b.drift.speed != 0.0)
    }
}

/// The mists of a level's fog document. It keeps what it gave last, so a plan
/// that has not changed goes to the GPU once and not every hour.
#[derive(Clone, Debug, Default)]
pub struct LevelMists {
    /// The document `volumes` are of, for a caller that gives it each frame
    /// ([`Self::shown`]).
    fog: Option<LevelFog>,
    volumes: Volumes,
    sent: Vec<Sent>,
}

impl LevelMists {
    pub fn of(fog: &LevelFog) -> Self {
        Self { fog: None, volumes: Volumes::of(fog), sent: Vec::new() }
    }

    /// The mists of `shown`, which may be another document than the last.
    pub fn shown(&mut self, shown: &Shown) -> Vec<Volume> {
        if self.fog.as_ref() != Some(&shown.fog) {
            self.volumes.follow(&shown.fog);
            self.fog = Some(shown.fog.clone());
        }
        self.volumes(shown.hour)
    }

    /// Whether it has a mist over the whole level, which the build writes as
    /// the game's plane of fog too: a renderer that draws these leaves that
    /// one out.
    pub fn has_level_mist(&self) -> bool {
        self.volumes.has_level_mist()
    }

    /// Its mists at an hour of the day, lit by `lamps`.
    pub fn at(&mut self, hour: f32, lamps: impl IntoIterator<Item = Lamp>) -> Level {
        Level::new(self.volumes(hour), lamps)
    }

    /// Its mists at an hour of the day.
    pub fn volumes(&mut self, hour: f32) -> Vec<Volume> {
        let now = self.volumes.at(hour);
        let mut sent: Vec<Sent> = Vec::new();
        for over in now.iter().filter_map(|v| v.over.as_ref()) {
            if !sent.iter().any(|s| s.is(over)) {
                let had = self.sent.iter().find(|s| s.is(over)).cloned();
                sent.push(had.unwrap_or_else(|| Sent::new(over)));
            }
        }
        self.sent = sent;
        now.iter().map(|v| self.volume(v)).collect()
    }

    fn volume(&self, v: &FogVolume) -> Volume {
        let over = v.over.as_ref().and_then(|o| {
            let sent = self.sent.iter().find(|s| s.is(o))?;
            Some(mist::Over {
                at: o.frame.at,
                size: o.frame.size,
                turn: o.frame.turn,
                plan: sent.cells.clone(),
                ground: sent.heights.clone(),
            })
        });
        Volume {
            over,
            floor: v.floor,
            ceiling: v.ceiling,
            soft: v.soft,
            thick: v.thick,
            colour: v.colour,
            gives: v.gives,
            shafts: v.shafts,
            torn: v.patches.torn,
            size: v.patches.size,
            seed: v.patches.seed,
            blown: v.blown,
            towards: v.towards,
            keeps_out: v.keeps_out,
        }
    }
}

/// A level's own light as a lamp in its mist. It shines all round: the
/// cluster lights have no cone.
pub fn lamp_of(light: &PlacedLight) -> Lamp {
    Lamp { at: light.position, reach: light.range, colour: light.colour, cone: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::fog_doc::{FogDoc, Place, Shape};

    const NOON: f32 = 12.0;

    fn place(id: &str, x: f32) -> Place {
        let shape = Shape::Rectangle { at: [x, 0.0], size: [20.0, 10.0], turn: 90.0 };
        Place::new(id, shape, 0.0, 2.0).laid(|_| Some(3.0))
    }

    fn fog(places: Vec<Place>) -> LevelFog {
        LevelFog { places, ..LevelFog::default() }
    }

    #[test]
    fn a_place_goes_over_with_its_box_its_plan_and_its_ground() {
        let doc = fog(vec![place("a", 5.0)]);
        let given = Volumes::of(&doc).at(NOON).remove(0);
        let level = LevelMists::of(&doc).at(NOON, []);
        let [v] = level.volumes() else { panic!("{level:?}") };
        assert_eq!((v.floor, v.ceiling, v.soft, v.thick), (given.floor, given.ceiling, given.soft, given.thick));
        assert_eq!((v.colour, v.gives, v.towards, v.shafts), (given.colour, given.gives, given.towards, given.shafts));
        assert_eq!((v.torn, v.size, v.seed, v.blown), (given.patches.torn, given.patches.size, given.patches.seed, given.blown));
        let (over, of) = (v.over.as_ref().unwrap(), given.over.unwrap());
        assert_eq!((over.at, over.size, over.turn), (of.frame.at, of.frame.size, of.frame.turn));
        assert_eq!(&over.plan[..], of.plan.bytes());
        assert_eq!(over.ground.as_deref(), Some(of.ground.unwrap().heights()));
    }

    #[test]
    fn a_plan_that_is_as_it_was_is_the_same_memory() {
        let doc = fog(vec![place("a", 5.0), place("b", 50.0)]);
        let mut mists = LevelMists::of(&doc);
        let plans = |l: &Level| l.volumes().iter().map(|v| v.over.as_ref().unwrap().plan.clone()).collect::<Vec<_>>();
        let first = plans(&mists.at(NOON, []));
        let later = plans(&mists.at(NOON + 1.0, []));
        assert_eq!((first.len(), later.len()), (2, 2));
        assert!(first.iter().zip(&later).all(|(a, b)| Arc::ptr_eq(a, b)));
    }

    #[test]
    fn an_editor_s_mist_follows_its_document_and_keeps_the_plans_that_stay() {
        let mut shown = Shown { fog: fog(vec![place("a", 5.0), place("b", 50.0)]), hour: NOON };
        let text = serde_json::to_string(&shown).unwrap();
        assert_eq!(serde_json::from_str::<Shown>(&text).unwrap(), shown, "as another process reads it");
        assert_eq!(shown.problem(), None);
        let mut mists = LevelMists::default();
        let first = mists.shown(&shown);
        let given = LevelMists::of(&shown.fog).volumes(NOON);
        assert_eq!(first, given);
        shown.fog.places[1].ceiling = 4.0f32.into();
        let next = mists.shown(&shown);
        let plan = |v: &Volume| v.over.as_ref().unwrap().plan.clone();
        assert!(Arc::ptr_eq(&plan(&first[0]), &plan(&next[0])), "it did not change");
        assert!(next[1].ceiling > first[1].ceiling);
        shown.fog.places.clear();
        assert!(mists.shown(&shown).is_empty());
        shown.hour = f32::NAN;
        assert!(shown.problem().is_some());
    }

    #[test]
    fn mist_moves_where_its_patches_drift_or_it_has_shafts() {
        let mut shown = Shown { fog: fog(vec![place("a", 0.0)]), hour: NOON };
        let body = &mut shown.fog.places[0].body;
        (body.shafts, body.patches.torn, body.drift.speed) = (false, 0.5, 0.0);
        assert!(!shown.moves());
        shown.fog.places[0].body.drift.speed = 0.2;
        assert!(shown.moves());
        shown.fog.places[0].hidden = true;
        assert!(!shown.moves(), "none of it is seen");
    }

    #[test]
    fn the_levels_own_mist_is_first_and_what_keeps_out_stays_so() {
        let text = "version = 1\nmap = 'invented'\nscenario = 'scnr:invented'\n[mist]\nheight = 1.0\ncolour = [0.4, 0.5, 0.3]\nthickest = 0.9\nsight = 9.0\ndeep = 2.0\n";
        let mut doc = FogDoc::parse(text).unwrap().fog;
        doc.places = vec![Place { keeps_out: true, ..place("a", 0.0) }];
        let mut mists = LevelMists::of(&doc);
        assert!(mists.has_level_mist());
        let level = mists.at(NOON, []);
        let [whole, out] = level.volumes() else { panic!("{level:?}") };
        assert!(whole.over.is_none() && !whole.keeps_out && out.over.is_some() && out.keeps_out);
    }
}
