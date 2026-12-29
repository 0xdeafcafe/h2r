//! Loose rocks laid by the brush (docs/apps/studio/editor-scenario.md,
//! "Rocks"). A rock of the palettes is a piece of some level's own ground,
//! so it goes into this level's ground: a stroke of them waits, drawn as
//! rings, and one press builds every one that waits into the level.
//!
//! The build saves the level, cuts what the player's pack lacks from their
//! disc (`level_read::pack::add`), stands the rocks in the map
//! (`starter_map::place_structures`) and opens it again as it was seen. Only
//! a map made by New map can be built again so. The page has its worker
//! do it (`app/browser/ground_builds.rs`).

use std::collections::BTreeSet;

use level_palettes::{Footing, Recipe, Route};
#[cfg(feature = "native")]
use scenario_edit::BlockKind;
#[cfg(feature = "native")]
use scenario_edit::geometry::Camera;
use scenario_edit::geometry::{Tri, Vec3};
use starter_map::placed::Add;
#[cfg(feature = "native")]
use starter_map::placed::{Change, Pack};

use super::place_tools::{Item, PlaceTools};
use super::App;
#[cfg(feature = "native")]
use super::SaveTarget;
use crate::viewport::brush;
use crate::viewport::desk::DeskMut;
use crate::viewport::scatter::Point;

/// The most rocks that wait at once: each is built into the ground with all
/// its faces.
const MOST: usize = 200;
/// How many places round the foot of a rock the ground is measured at.
const ROUND: usize = 12;
/// Of what shows of a rock on level ground, the most a slope sinks. The rest
/// stays in sight on the steepest bank.
const SLOPE_MOST: f32 = 0.5;
/// A rock this near the ground was laid on it; one laid higher or lower was
/// given its height by hand.
const ON_GROUND: f32 = 0.05;
/// Ground further up or down than this, for each unit across from the middle
/// of a rock, is another floor.
const STEEPEST: f32 = 2.0;
/// Why the level takes no edit while it is built.
pub(super) const BUILDING: &str = "the rocks are being built into this level: it opens again when they are in";

/// A rock on the brush or laid.
#[derive(Clone, Debug, PartialEq)]
struct Rock {
    /// Its id in the palettes.
    id: String,
    recipe: Recipe,
    radius: f32,
    /// How it stood in its own level.
    footing: Option<Footing>,
}

impl Rock {
    /// How far from where it is laid its foot reaches.
    fn reach(&self) -> f32 {
        let far = |f: &Footing| f.across.iter().map(|p| p[0].hypot(p[1])).fold(0.0, f32::max);
        1.0 + STEEPEST * self.footing.as_ref().map_or(0.0, far)
    }

    /// The height it stands at, laid at `p` on the ground of `near`. Its foot
    /// is as deep in the ground as it was in its own level (its recipe's
    /// ground), all round: on a slope it goes by the lowest ground under its
    /// edge, so none of what was buried shows downhill.
    fn height(&self, p: &Point, near: &[Tri]) -> f32 {
        let [x, y, z] = p.at;
        let Some(foot) = &self.footing else { return z };
        let ground = |xy: [f32; 2]| brush::height(near, xy, z, self.reach());
        if ground([x, y]).is_none_or(|h| (h - z).abs() > ON_GROUND) {
            return z;
        }
        let [low, high] = foot.across;
        let middle = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
        let half = [0, 1].map(|k| 0.5 * (high[k] - low[k]));
        let edge = (0..ROUND).map(|n| {
            let (s, c) = (std::f32::consts::TAU * n as f32 / ROUND as f32).sin_cos();
            [middle[0] + c * half[0], middle[1] + s * half[1]]
        });
        let (s, c) = p.ypr[0].sin_cos();
        let turned = |[u, v]: [f32; 2]| [x + c * u - s * v, y + s * u + c * v];
        let lowest = edge.chain([middle]).filter_map(|at| ground(turned(at))).reduce(f32::min);
        lowest.unwrap_or(z).max(z - SLOPE_MOST * foot.shows)
    }
}

/// Where one is laid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Laid {
    /// Which of [`Rocks::known`].
    rock: usize,
    at: Vec3,
    /// Its turn about the upright, in degrees.
    turn: f32,
}

/// One stroke of them.
#[derive(Clone, Debug, PartialEq)]
struct Stroke {
    laid: Vec<Laid>,
    /// The level's last undo step when it was laid.
    after: Option<u64>,
}

/// What was in sight when the build started.
#[cfg(feature = "native")]
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    package: String,
    camera: Camera,
    selected: Vec<(BlockKind, usize)>,
}

/// The rocks that wait to be built in.
#[derive(Clone, Debug, Default)]
pub struct Rocks {
    known: Vec<Rock>,
    strokes: Vec<Stroke>,
    undone: Vec<Stroke>,
    /// The build was asked for and waits for the level's save.
    wanted: bool,
    /// How many of [`Self::strokes`] the build that runs has.
    building: Option<usize>,
    #[cfg(feature = "native")]
    seen: Option<Seen>,
}

impl Rocks {
    /// How many wait.
    pub fn waiting(&self) -> usize {
        self.strokes.iter().map(|s| s.laid.len()).sum()
    }

    /// Whether they are being built in.
    pub fn building(&self) -> bool {
        self.wanted || self.building.is_some()
    }

    /// Where each that waits is, and how far it reaches.
    /// The build that takes them in was asked for, or runs.
    pub(super) fn asked_for(&self) -> bool {
        self.wanted || self.building.is_some()
    }

    pub(crate) fn marks(&self) -> impl Iterator<Item = (Vec3, f32)> {
        let laid = self.strokes.iter().flat_map(|s| &s.laid);
        laid.filter_map(|l| Some((l.at, self.known.get(l.rock)?.radius)))
    }

    pub(crate) fn radius(&self, rock: usize) -> f32 {
        self.known.get(rock).map_or(0.0, |r| r.radius)
    }

    /// The id a rock has in the palettes.
    pub(crate) fn id(&self, rock: usize) -> Option<&str> {
        self.known.get(rock).map(|r| r.id.as_str())
    }

    /// Why `more` cannot be laid as well, if they cannot.
    pub(super) fn full(&self, more: usize) -> Option<String> {
        if more > 0 && self.building() {
            return Some(BUILDING.into());
        }
        let n = self.waiting() + more;
        (n > MOST).then(|| format!("{n} rocks would wait to be built in, and the most is {MOST}: build in those that wait first"))
    }

    /// Lay one stroke, over the level as its undo step `after` left it.
    pub(super) fn lay(&mut self, points: &[(usize, Point)], after: Option<u64>) {
        if points.is_empty() {
            return;
        }
        let laid = points.iter().map(|(rock, p)| Laid { rock: *rock, at: p.at, turn: p.ypr[0].to_degrees() });
        self.strokes.push(Stroke { laid: laid.collect(), after });
        self.undone.clear();
    }

    /// Whether the last thing done to the level, whose undo step is `now`,
    /// was to lay rocks; and whether the last undone was.
    pub(super) fn can(&self, now: Option<u64>) -> (bool, bool) {
        let newest = |s: &[Stroke]| !self.building() && s.last().is_some_and(|s| s.after == now);
        (newest(&self.strokes), newest(&self.undone))
    }

    /// How many rocks each of those strokes laid, the next one first.
    pub(super) fn steps(&self, undo: bool, now: Option<u64>) -> impl Iterator<Item = usize> {
        let stack = if undo { &self.strokes } else { &self.undone };
        stack.iter().rev().take_while(move |s| s.after == now).map(|s| s.laid.len())
    }

    pub(super) fn step(&mut self, undo: bool) {
        let (from, to) = match undo {
            true => (&mut self.strokes, &mut self.undone),
            false => (&mut self.undone, &mut self.strokes),
        };
        to.extend(from.pop());
    }

    /// Take every one that waits up again. How many.
    pub(crate) fn clear(&mut self) -> usize {
        if self.building() {
            return 0;
        }
        let n = self.waiting();
        self.strokes.clear();
        self.undone.clear();
        n
    }

    /// The structures the first `strokes` strokes stand in the map, and what
    /// they are cut from.
    fn asked(&self, strokes: usize) -> (Vec<Add>, Vec<Recipe>) {
        let laid = || self.strokes[..strokes].iter().flat_map(|s| &s.laid);
        let add = |l: &Laid| Add { key: self.known[l.rock].recipe.key.clone(), at: l.at, turn: l.turn, played: false.into() };
        let used = (0..self.known.len()).filter(|n| laid().any(|l| l.rock == *n));
        (laid().map(add).collect(), used.map(|n| self.known[n].recipe.clone()).collect())
    }

    /// [`Self::asked`] of every stroke there is.
    #[cfg(not(feature = "native"))]
    pub(super) fn asked_all(&self) -> (Vec<Add>, Vec<Recipe>) {
        self.asked(self.strokes.len())
    }

    /// The build that has every stroke there is runs.
    #[cfg(not(feature = "native"))]
    pub(super) fn build_started(&mut self) {
        self.building = Some(self.strokes.len());
    }
}

impl PlaceTools {
    /// Which rock `item` lays, if it is one.
    pub(crate) fn rock_of(&self, item: &Item) -> Option<usize> {
        item.rock.filter(|n| *n < self.rocks.known.len())
    }
}

impl DeskMut<'_> {
    /// Lay `points`, each with which rock stands there, to be built in. Each
    /// is sunk to stand in the ground there ([`Rock::height`]).
    pub(super) fn rocks_lay(&mut self, points: &[(usize, Point)]) {
        if points.is_empty() {
            return;
        }
        let known = &self.place_tools.rocks.known;
        let reach = points.iter().filter_map(|(rock, _)| known.get(*rock)).map(Rock::reach).fold(0.0, f32::max);
        let spots: Vec<Vec3> = points.iter().map(|(_, p)| p.at).collect();
        let world = brush::round(self.session.world().0, &spots, reach);
        let stood = points.iter().map(|(rock, p)| {
            let mut p = *p;
            if let Some(known) = known.get(*rock) {
                let near = brush::round(&world, &[p.at], known.reach());
                p.at[2] = known.height(&p, &near);
            }
            (*rock, p)
        });
        let points: Vec<(usize, Point)> = stood.collect();
        self.place_tools.rocks.lay(&points, self.session.step_serial());
        let used: BTreeSet<usize> = points.iter().map(|(rock, _)| *rock).collect();
        let ids: Vec<String> = used.into_iter().filter_map(|n| self.place_tools.rocks.id(n).map(str::to_owned)).collect();
        self.place_tools.laid.extend(ids);
        self.info(format!("{} laid: Build them in puts them into the ground", words(points.len())));
    }
}

/// `n` rocks, in words.
fn words(n: usize) -> String {
    format!("{n} rock{}", if n == 1 { "" } else { "s" })
}

impl App {
    /// Why no rock can be laid on the open level, if none can.
    pub fn rocks_refusal(&self) -> Option<&'static str> {
        let none = "A rock goes into the level's own ground, and only a map made with New map can be built again";
        self.structure_package().is_none().then_some(none)
    }

    /// The item that lays the rock `id` of the palettes.
    pub(crate) fn rock_item(&mut self, id: &str) -> Result<Item, String> {
        let (catalogue, reading) = self.palettes_stand()?;
        let catalogue = catalogue.ok_or_else(|| reading.unwrap_or_default().said())?;
        let entry = catalogue.get(id).ok_or_else(|| format!("no {id} in the palettes"))?;
        let recipe = match entry.route(|_, _| false) {
            Route::Structure(recipe) => recipe.clone(),
            Route::No(why) => return Err(format!("{}: {why}", entry.name)),
            Route::Here { .. } | Route::Bring { .. } => return Err(format!("{} is not a rock", entry.name)),
        };
        let rock = Rock { id: entry.id(), recipe, radius: entry.footprint(), footing: entry.footing };
        if let Some(why) = self.rocks_refusal() {
            return Err(why.into());
        }
        let known = &mut self.place_tools.rocks.known;
        // One that was laid keeps its place in the list.
        let n = known.iter().position(|have| *have == rock).unwrap_or_else(|| {
            known.push(rock);
            known.len() - 1
        });
        Ok(Item { palette: None, rock: Some(n), ..Item::default() })
    }

    /// Build the rocks that wait into the level: it is saved, built on a
    /// thread of its own, and opens again as it is seen now.
    #[cfg(feature = "native")]
    pub fn rocks_build(&mut self) -> Result<(), String> {
        if self.place_tools.rocks.waiting() == 0 {
            return Err("no rocks wait to be built in".into());
        }
        if let Some(why) = self.rocks_refusal() {
            return Err(why.into());
        }
        if self.place_tools.rocks.building() {
            return Err(BUILDING.into());
        }
        if self.new_map_running().is_some() {
            return Err("a map is being built already: ask again when it is done".into());
        }
        if !matches!(self.save_target(), SaveTarget::Package(_)) {
            return Err("this level is not saved in a package of its own, so it cannot be built again".into());
        }
        self.place_tools.rocks.wanted = true;
        if self.session.is_dirty() {
            // Not Save itself: that lights the level, which is about to
            // change.
            self.save_map_package_open();
        }
        self.poll_rocks()
    }

    /// Starts the build that was asked for once the level is saved.
    #[cfg(feature = "native")]
    pub(crate) fn poll_rocks(&mut self) -> Result<(), String> {
        if !self.place_tools.rocks.wanted || self.saves.busy() {
            return Ok(());
        }
        self.place_tools.rocks.wanted = false;
        if self.session.is_dirty() {
            return Err("the level was not saved, so the rocks were not built in: they wait".into());
        }
        let name = self.structure_package().ok_or("the level is not open any more")?;
        let (_, kind) = self.made_by_new_map(&name, "rocks are built into").map_err(|e| e.to_string())?;
        let source = self.whole_disc().ok_or("rocks are cut from the levels of a Halo 2 disc: open one, or its maps folder")?;
        let rocks = &self.place_tools.rocks;
        let strokes = rocks.strokes.len();
        let (add, recipes) = rocks.asked(strokes);
        let doing = format!("building {} into {name}...", words(add.len()));
        self.start_map_work(&name, kind, doing, move |data, name, disc| {
            let broke = |why: String| starter_map::Error::Structure(why);
            level_read::pack::add(&source, data, &recipes).map_err(|e| broke(format!("{e:#}")))?;
            let mut placed = starter_map::load_placed(&content::store::maps_dir(data).join(name), name)?;
            let pack = Pack::open(data)?;
            placed.change(&pack.index, &Change { add, ..Change::default() }).map_err(broke)?;
            starter_map::place_structures(data, name, &placed, disc)
        })?;
        self.bake_when_built();
        self.session.hold(Some(BUILDING));
        self.keep_view(&name);
        self.place_tools.rocks.building = Some(strokes);
        Ok(())
    }

    /// `package` opens again after a build, looked at as now.
    #[cfg(feature = "native")]
    pub(super) fn keep_view(&mut self, package: &str) {
        let seen = Seen { package: package.to_owned(), camera: *self.session.camera(), selected: self.session.selection() };
        self.place_tools.rocks.seen = Some(seen);
    }

    /// The build came to nothing: the level is still open.
    #[cfg(feature = "native")]
    pub(super) fn drop_view(&mut self) {
        self.place_tools.rocks.seen = None;
    }

    /// The build is over. The rocks that went in wait no more; with one that
    /// failed they still do.
    pub(super) fn rocks_built(&mut self, done: bool) {
        let rocks = &mut self.place_tools.rocks;
        let Some(strokes) = rocks.building.take() else { return };
        if done {
            rocks.strokes.drain(..strokes);
            rocks.undone.clear();
        } else {
            #[cfg(feature = "native")]
            {
                rocks.seen = None;
            }
            self.session.hold(None);
        }
    }

    /// Another level is about to be shown, or the same one again.
    pub(super) fn rocks_left(&mut self) {
        self.session.hold(None);
        let n = self.place_tools.rocks.clear();
        if n > 0 {
            self.notice(format!("{} were laid and never built in: they are gone with the level", words(n)));
        }
        self.terrain.picked.stale();
    }

    /// `package` is open: look at it as before the build, when it is the one
    /// the rocks went into.
    #[cfg(feature = "native")]
    pub(super) fn rocks_seen_again(&mut self, package: &str) {
        let Some(seen) = self.place_tools.rocks.seen.take().filter(|s| s.package == package) else { return };
        *self.session.camera_mut() = seen.camera;
        (self.frame.level_framed, self.frame.level_fit) = (true, None);
        let there = |(block, index): &(BlockKind, usize)| self.session.scenario().is_some_and(|s| *index < s.block(*block).len());
        let selected: Vec<_> = seen.selected.into_iter().filter(there).collect();
        self.session.select_many(selected);
    }
}

#[cfg(test)]
#[path = "rocks_tests.rs"]
mod tests;
