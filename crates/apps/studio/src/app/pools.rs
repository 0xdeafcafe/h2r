//! What the Water tool does to the water a level has of its own
//! (docs/apps/studio/water-and-sky.md, "The Water tool"): sheets, water that
//! fills the ground, and streams. The document and its edits are
//! `environment::level_water`; here is which body is picked, what a gesture
//! makes of it, and what a press on the picture meets.
//!
//! The rectangles of `app::water` are another document. One body is picked
//! at a time, of either. Undo takes the steps of both and of the ground in the
//! order they were made (`app::map_undo`).

use scenario_edit::geometry::{Ray, Vec3};
use water_edit::{Bend, Body, LEVEL, Op, Shape, Waters, lake, river};

use super::App;
use super::rays::ground_hit;
use super::water::snap;
use crate::viewport::stage::Pools;

/// How far over the place it was begun at a sheet stands, in world units:
/// one drag on level ground is water, not a sheet on the ground.
pub const LIFT: f32 = 0.125;
/// How high water that is held in by nothing stands over the place it was
/// put.
const FILLS: f32 = 0.5;
/// Hollows shallower than this are no place for a lake to stop at.
const BRIM: f32 = 0.25;
/// A stream as it is first laid, in world units.
const WIDE: f32 = 2.0;
const DEEP: f32 = 0.4;
const SPEED: f32 = 1.0;
/// The least a sheet is across.
pub const LEAST: f32 = 0.25;
/// Water this little behind the ground is still in front of it.
const BEHIND: f32 = 0.05;

pub const NO_SHEET: &str = "This level has no ground of its own for water to run on: make some with the Ground tool, or draw a sheet";

/// What a press on the picture does: the first three make water, the others
/// work on what is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Sheet,
    Fill,
    Stream,
    /// Takes the look of the water it is pressed on.
    Look,
    /// A line dragged beside the picked water: a copy of it goes on the other
    /// side.
    Mirror,
}

impl Way {
    /// In the order of the bar, which is that of the keys 1 to 5.
    pub const ALL: [Way; 5] = [Way::Sheet, Way::Fill, Way::Stream, Way::Look, Way::Mirror];
    pub const MAKES: [Way; 3] = [Way::Sheet, Way::Fill, Way::Stream];

    pub fn makes(self) -> bool {
        Way::MAKES.contains(&self)
    }

    /// It needs ground water can run on.
    pub fn runs(self) -> bool {
        matches!(self, Way::Fill | Way::Stream)
    }
}

/// A gesture under way.
#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    /// A press that may become a sheet: from there to here on the ground, and
    /// the pixel it began at.
    Press {
        from: Option<Vec3>,
        to: Option<Vec3>,
        pixel: [f32; 2],
        moved: bool,
    },
    /// The height of a body: its arrow taken at `grab` along it, over `from`.
    Height {
        at: Vec3,
        grab: f32,
        holds: Vec<f32>,
    },
    Corner(usize),
    /// The whole body, from where it was taken.
    Move {
        from: Vec3,
        pixel: [f32; 2],
        was: Shape,
        moved: bool,
    },
}

/// What the tool holds.
#[derive(Clone, Debug, Default)]
pub struct Tool {
    pub way: Way,
    /// The id of the picked body, or [`LEVEL`].
    pub picked: Option<String>,
    /// The picked corner or bend of it, for Delete.
    pub corner: Option<usize>,
    pub drag: Option<Drag>,
    /// Number of the latest pointer gesture.
    pub gesture: u64,
    /// The bends of the stream being drawn.
    pub stream: Vec<Vec3>,
    /// The look the next water takes; none is the usual one of its way.
    pub look: Option<String>,
}

impl Tool {
    /// Lets go of what is under way. Whether anything was.
    pub fn let_go(&mut self) -> bool {
        let drawing = !std::mem::take(&mut self.stream).is_empty();
        self.drag.take().is_some() || drawing
    }

    pub fn pick(&mut self, id: Option<String>) {
        (self.picked, self.corner) = (id, None);
    }

    /// The look of the next water.
    pub fn next_look(&self) -> String {
        let usual = if self.way == Way::Stream { "river" } else { "lake" };
        self.look.clone().unwrap_or_else(|| usual.to_owned())
    }
}

/// A body's id in words: `lake-2` is Lake 2.
pub fn words(id: &str) -> String {
    let mut spaced = id.replace(['-', '_'], " ");
    if let Some(first) = spaced.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    spaced
}

/// An id made of `words`; empty when nothing of them can be in one.
pub fn id_of(words: &str) -> String {
    let plain: String = words.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c.to_ascii_lowercase() } else { '-' }).take(64).collect();
    plain.trim_matches('-').to_owned()
}

/// What kind of water it is, in a word.
pub fn kind(shape: &Shape) -> &'static str {
    match shape {
        Shape::Rectangle { .. } | Shape::Outline { .. } => "Sheet",
        Shape::Lake { .. } => "Fills the ground",
        Shape::River { .. } => "Stream",
    }
}

/// The places of a shape one can take hold of, in order round it or down it.
pub fn corners(shape: &Shape) -> Vec<[f32; 2]> {
    match shape {
        Shape::Rectangle { at, size, turn, .. } => {
            let (s, c) = turn.to_radians().sin_cos();
            let corner = |[x, y]: [f32; 2]| {
                let (x, y) = (x * size[0], y * size[1]);
                [at[0] + x * c - y * s, at[1] + x * s + y * c]
            };
            [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(corner).to_vec()
        }
        Shape::Outline { points, .. } => points.clone(),
        Shape::Lake { at, .. } => vec![*at],
        Shape::River { path, .. } => path.iter().map(|b| b.at).collect(),
    }
}

/// Its last corner goes on to its first.
pub fn closed(shape: &Shape) -> bool {
    matches!(shape, Shape::Rectangle { .. } | Shape::Outline { .. })
}

/// The middle of its box, where its height's arrow is.
pub fn middle(shape: &Shape) -> [f32; 2] {
    let all = corners(shape);
    let side = |a: usize| {
        let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[a]), hi.max(p[a])));
        (lo + hi) * 0.5
    };
    [side(0), side(1)]
}

/// How far across it is, along x and y.
pub fn across(shape: &Shape) -> f32 {
    let (all, at) = (corners(shape), middle(shape));
    all.iter().flat_map(|p| [(p[0] - at[0]).abs(), (p[1] - at[1]).abs()]).fold(0.0, f32::max) * 2.0
}

/// `shape` with corner `n` at `to`. A rectangle stays one: the corner across
/// from it is kept, and how it is turned.
pub fn with_corner(shape: &Shape, n: usize, to: [f32; 2]) -> Shape {
    let mut next = shape.clone();
    match &mut next {
        Shape::Rectangle { at, size, turn, .. } => {
            let kept = corners(shape)[(n + 2) % 4];
            let (s, c) = turn.to_radians().sin_cos();
            let d = [to[0] - kept[0], to[1] - kept[1]];
            let ways = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]][n % 4];
            // It stops short of the corner that is kept, never past it.
            *size = [((d[0] * c + d[1] * s) * ways[0]).max(LEAST), ((d[1] * c - d[0] * s) * ways[1]).max(LEAST)];
            let (x, y) = (size[0] * ways[0] * 0.5, size[1] * ways[1] * 0.5);
            *at = [kept[0] + x * c - y * s, kept[1] + x * s + y * c];
        }
        Shape::Outline { points, .. } => {
            if let Some(p) = points.get_mut(n) {
                *p = to;
            }
        }
        Shape::Lake { at, .. } => *at = to,
        Shape::River { path, .. } => {
            if let Some(bend) = path.get_mut(n) {
                bend.at = to;
            }
        }
    }
    next
}

/// `shape` with one more corner at `at`, after corner `n`. A rectangle is an
/// outline from then on. A lake has no edge of its own.
pub fn with_more(shape: &Shape, n: usize, at: [f32; 2]) -> Shape {
    match shape {
        Shape::Rectangle { z, .. } | Shape::Outline { z, .. } => {
            let mut points = corners(shape);
            points.insert((n + 1).min(points.len()), at);
            Shape::Outline { points, z: *z }
        }
        Shape::Lake { .. } => shape.clone(),
        Shape::River { path, deep, speed } => {
            let mut path = path.clone();
            let width = path.get(n).or(path.last()).map_or(WIDE, |b| b.width);
            path.insert((n + 1).min(path.len()), Bend { at, width });
            Shape::River { path, deep: *deep, speed: *speed }
        }
    }
}

/// `shape` with corner `n` taken out; `None` when it would be no shape then.
pub fn without(shape: &Shape, n: usize) -> Option<Shape> {
    match shape {
        Shape::Rectangle { z, .. } | Shape::Outline { z, .. } => {
            let mut points = corners(shape);
            if n >= points.len() || points.len() <= 3 {
                return None;
            }
            points.remove(n);
            Some(Shape::Outline { points, z: *z })
        }
        Shape::Lake { .. } => None,
        Shape::River { path, deep, speed } => {
            if n >= path.len() || path.len() <= 2 {
                return None;
            }
            let mut path = path.clone();
            path.remove(n);
            Some(Shape::River { path, deep: *deep, speed: *speed })
        }
    }
}

pub fn moved(shape: &Shape, by: [f32; 2]) -> Shape {
    let to = |p: &mut [f32; 2]| *p = [p[0] + by[0], p[1] + by[1]];
    let mut next = shape.clone();
    match &mut next {
        Shape::Rectangle { at, .. } | Shape::Lake { at, .. } => to(at),
        Shape::Outline { points, .. } => points.iter_mut().for_each(to),
        Shape::River { path, .. } => path.iter_mut().for_each(|b| to(&mut b.at)),
    }
    next
}

/// `shape` as a mirror along the line from `a` to `b` shows it, as high as it
/// was. `None` while the line is too short to have a direction.
pub fn mirrored(shape: &Shape, a: [f32; 2], b: [f32; 2]) -> Option<Shape> {
    let along = unit(a, b)?;
    let to = |p: &mut [f32; 2]| {
        let [x, y] = reflected([p[0] - a[0], p[1] - a[1]], along);
        *p = [a[0] + x, a[1] + y];
    };
    let mut next = shape.clone();
    match &mut next {
        Shape::Rectangle { at, turn, .. } => {
            to(at);
            // A rectangle is its own mirror image, so a turn is all it takes.
            *turn = (2.0 * along[1].atan2(along[0]).to_degrees() - *turn).rem_euclid(360.0);
        }
        Shape::Lake { at, .. } => to(at),
        Shape::Outline { points, .. } => {
            points.iter_mut().for_each(to);
            // It goes round the way it did.
            points.reverse();
        }
        Shape::River { path, .. } => path.iter_mut().for_each(|b| to(&mut b.at)),
    }
    Some(next)
}

/// The way from `a` to `b`, one unit long.
fn unit(a: [f32; 2], b: [f32; 2]) -> Option<[f32; 2]> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0].hypot(d[1]);
    (long >= LEAST).then(|| [d[0] / long, d[1] / long])
}

/// `v` on the other side of a line that goes `along`.
fn reflected(v: [f32; 2], along: [f32; 2]) -> [f32; 2] {
    let k = 2.0 * (v[0] * along[0] + v[1] * along[1]);
    [k * along[0] - v[0], k * along[1] - v[1]]
}

/// What water of `shape` is called before its number.
fn stem(shape: &Shape) -> &'static str {
    match shape {
        Shape::Rectangle { .. } | Shape::Outline { .. } => "water",
        Shape::Lake { .. } => "lake",
        Shape::River { .. } => "stream",
    }
}

/// `shape` at height `to`. A stream has none of its own.
pub fn at_height(shape: &Shape, to: f32) -> Shape {
    let mut next = shape.clone();
    match &mut next {
        Shape::Rectangle { z, .. } | Shape::Outline { z, .. } | Shape::Lake { z, .. } => *z = to,
        Shape::River { .. } => {}
    }
    next
}

/// The sheet a drag from `from` to `to` draws; `None` while it is too small
/// to be meant.
pub fn sheet(from: Vec3, to: Vec3) -> Option<Shape> {
    let size = [(to[0] - from[0]).abs(), (to[1] - from[1]).abs()];
    size.iter().all(|side| *side >= LEAST).then(|| Shape::Rectangle { at: [(from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5], size, turn: 0.0, z: snap(from[2]) + LIFT })
}

#[cfg_attr(test, heard_macro::heard(looks(pool_at)))]
impl App {
    /// The picked body, while the level still has it.
    pub fn pool(&self) -> Option<&Body> {
        self.level_water()?.body(self.water.pools.picked.as_deref()?)
    }

    /// The picked water is the ground's own level.
    pub fn pool_level(&self) -> bool {
        self.water.pools.picked.as_deref() == Some(LEVEL)
    }

    /// The bodies of the level's own water.
    pub fn pool_count(&self) -> usize {
        self.level_water().map_or(0, |w| w.bodies.len())
    }

    /// Why water cannot fill the ground or run down it here.
    pub fn pools_need_ground(&self) -> Option<&'static str> {
        self.terrain.sheet().is_none().then_some(NO_SHEET)
    }

    /// Picks a body of the level's own water, its [`LEVEL`], or none.
    pub fn pool_pick(&mut self, id: Option<String>) {
        self.water.deselect();
        self.water.pools.pick(id);
    }

    /// Does `ops` as one step of Undo.
    pub fn pools_do(&mut self, ops: &[Op]) -> Result<(), String> {
        self.level_water_edit_all(ops)
    }

    /// Changes a body to `body`.
    pub fn pool_put(&mut self, body: Body) -> Result<(), String> {
        self.pools_do(&[Op::Put { body, at: None }])
    }

    /// Lays new water of `shape` and picks it. Answers its id.
    pub fn pool_new(&mut self, shape: Shape) -> Result<String, String> {
        let named = stem(&shape);
        let id = self.level_water().map_or_else(|| Waters::default().new_id(named), |w| w.new_id(named));
        let known = |look: &String| self.level_water().map_or_else(|| Waters::default().look(look), |w| w.look(look)).is_some();
        let look = Some(self.water.pools.next_look()).filter(known).unwrap_or_else(|| "lake".to_owned());
        let of = self.water_next_of();
        let body = Body { id: id.clone(), look, of, shape, floats: true, flow: [0.0; 2], deep: 4.0, under: water_edit::Under::default() };
        self.pool_put(body)?;
        self.pool_pick(Some(id.clone()));
        Ok(id)
    }

    /// Takes `way` in hand. What makes water lets go of the picked water; the
    /// others work on it.
    pub fn pool_way(&mut self, way: Way) -> Result<(), String> {
        if way.runs() && let Some(why) = self.pools_need_ground() {
            return Err(why.to_owned());
        }
        self.water.pools.let_go();
        self.water.pools.way = way;
        if way.makes() {
            self.pool_pick(None);
        }
        Ok(())
    }

    /// Copies the picked water to the other side of the line from `a` to `b`,
    /// and picks the copy: all that is set of it is the same, and it moves as
    /// a mirror shows. Answers its id.
    pub fn pool_mirror(&mut self, a: [f32; 2], b: [f32; 2]) -> Result<String, String> {
        let Some(body) = self.pool().cloned() else { return Err("Pick the water to mirror first".to_owned()) };
        let Some((shape, along)) = mirrored(&body.shape, a, b).zip(unit(a, b)) else {
            return Err("Drag a longer line to mirror it over".to_owned());
        };
        let id = self.level_water().map_or_else(|| Waters::default().new_id(stem(&shape)), |w| w.new_id(stem(&shape)));
        self.pool_put(Body { id: id.clone(), shape, flow: reflected(body.flow, along), ..body })?;
        self.pool_pick(Some(id.clone()));
        Ok(id)
    }

    /// Gives the picked water the look of the water `id`, or the next water
    /// made while none is picked.
    pub fn pool_take_look(&mut self, id: &str) -> Result<(), String> {
        let waters = self.level_water().ok_or("This level has no water of its own")?;
        let look = if id == LEVEL { Some(&waters.level.look) } else { waters.body(id).map(|b| &b.look) };
        let look = look.cloned().ok_or("That water is gone")?;
        let op = if self.pool_level() {
            let level = waters.level.clone();
            (level.look != look).then(|| Op::Level { level: water_edit::Level { look: look.clone(), ..level } })
        } else if let Some(body) = self.pool() {
            (body.look != look).then(|| Op::Put { body: Body { look: look.clone(), ..body.clone() }, at: None })
        } else {
            self.water.pools.look = Some(look);
            self.info(format!("The next water looks like {}", if id == LEVEL { "all low ground".to_owned() } else { words(id) }));
            return Ok(());
        };
        op.map_or(Ok(()), |op| self.level_water_once(op))
    }

    /// Water that fills the ground round `at` up to where it would run over.
    pub fn pool_fill(&mut self, at: Vec3) -> Result<String, String> {
        if let Some(why) = self.pools_need_ground() {
            return Err(why.to_owned());
        }
        let place = [at[0], at[1]];
        let ground = self.terrain.on_ground(place).map_or(at[2], |p| p[2]);
        let z = self.pool_holds(place).into_iter().find(|brim| *brim > ground).unwrap_or(ground + FILLS);
        self.pool_new(Shape::Lake { at: place, z })
    }

    /// The heights at which a lake at `at` would run over.
    pub fn pool_holds(&self, at: [f32; 2]) -> Vec<f32> {
        self.terrain.sheet().map_or_else(Vec::new, |s| lake::brims(s.ground(), at, BRIM))
    }

    /// The stream that was drawn, laid down its points.
    pub fn pool_run(&mut self) -> Result<Option<String>, String> {
        let mut path: Vec<Bend> = Vec::new();
        for p in std::mem::take(&mut self.water.pools.stream) {
            let at = [p[0], p[1]];
            if path.last().is_none_or(|was| was.at != at) {
                path.push(Bend { at, width: WIDE });
            }
        }
        if path.len() < 2 {
            return Ok(None);
        }
        self.pool_new(Shape::River { path, deep: DEEP, speed: SPEED }).map(Some)
    }

    /// Gives the picked stream a bed that goes down all the way: one step of
    /// the ground.
    pub fn pool_dig(&mut self) -> Result<(), String> {
        let Some(Shape::River { path, deep, .. }) = self.pool().map(|b| &b.shape) else {
            return Err("Pick a stream first".to_owned());
        };
        let Some(sheet) = self.terrain.sheet() else { return Err(NO_SHEET.to_owned()) };
        let ops = river::dig(sheet.ground(), path, *deep).map_err(|e| e.to_string())?;
        self.desk_mut().terrain_do("Stream bed", ops)
    }

    /// The height all lower ground is under water to; `None` for none.
    pub fn pool_set_level(&mut self, level: Option<f32>) -> Result<(), String> {
        self.desk_mut().terrain_do("Water", vec![ground_edit::Op::Water { level }])?;
        self.water_flooded()
    }

    /// Calls the picked body `words`.
    pub fn pool_rename(&mut self, words: &str) -> Result<(), String> {
        let id = id_of(words);
        let Some(body) = self.pool().cloned().filter(|b| b.id != id) else { return Ok(()) };
        if id.is_empty() {
            return Err("A name needs a letter or a digit".to_owned());
        }
        if self.level_water().is_some_and(|w| w.body(&id).is_some()) {
            return Err(format!("Another water is called {}", self::words(&id)));
        }
        let at = self.level_water().and_then(|w| w.bodies.iter().position(|b| b.id == body.id));
        let was = body.id.clone();
        self.pools_do(&[Op::Remove { id: was }, Op::Put { body: Body { id: id.clone(), ..body }, at }])?;
        self.pool_pick(Some(id));
        Ok(())
    }

    /// Takes the picked corner out, or the picked body when none is or the
    /// shape could not do without it.
    pub fn pool_remove(&mut self) -> Result<(), String> {
        let Some(body) = self.pool().cloned() else { return Ok(()) };
        if let Some(shape) = self.water.pools.corner.take().and_then(|n| without(&body.shape, n)) {
            return self.pool_put(Body { shape, ..body });
        }
        self.pool_remove_whole(&body.id)
    }

    pub fn pool_remove_whole(&mut self, id: &str) -> Result<(), String> {
        self.pools_do(&[Op::Remove { id: id.to_owned() }])?;
        if self.water.pools.picked.as_deref() == Some(id) {
            self.water.pools.pick(None);
        }
        Ok(())
    }

    /// The water `ray` meets before the ground at `ground`: a body's id, or
    /// [`LEVEL`].
    pub fn pool_at(&mut self, ray: &Ray, ground: Option<Vec3>) -> Option<String> {
        let laid = self.level_water_laid().ok()?;
        let off = |p: Vec3| (0..3).map(|a| (p[a] - ray.origin[a]).powi(2)).sum::<f32>().sqrt();
        let most = ground.map_or(f32::MAX, off) + BEHIND;
        let flat = laid.pools.all.iter().filter_map(|l| {
            let p = ground_hit(ray, l.z?)?;
            let wet = laid.pools.at(&laid.ground, [p[0], p[1]])?;
            (wet.id == l.id && off(p) <= most).then(|| (off(p), wet.id))
        });
        let nearest = flat.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| id);
        // A stream lies on the ground it runs down.
        let stream = || {
            let p = ground?;
            let wet = laid.pools.at(&laid.ground, [p[0], p[1]])?;
            laid.pools.get(&wet.id).is_some_and(|l| l.z.is_none()).then_some(wet.id)
        };
        nearest.or_else(stream)
    }

    fn pools_say<T>(&mut self, done: Result<T, String>) {
        if let Err(why) = done {
            self.error(why);
        }
    }
}

impl Pools for App {
    fn waters(&self) -> Option<&Waters> {
        self.level_water()
    }

    fn picked(&self) -> Option<&Body> {
        self.pool()
    }

    fn on_ground(&self, at: [f32; 2]) -> Option<Vec3> {
        self.terrain.on_ground(at)
    }

    fn pick(&mut self, id: Option<String>) {
        self.pool_pick(id);
    }

    fn put(&mut self, body: Body) {
        let done = self.pool_put(body);
        self.pools_say(done);
    }

    fn put_drag(&mut self, body: Body, gesture: u64) {
        let done = self.level_water_drag(&Op::Put { body, at: None }, gesture);
        self.pools_say(done);
    }

    fn at(&mut self, ray: &Ray, ground: Option<Vec3>) -> Option<String> {
        self.pool_at(ray, ground)
    }

    fn holds(&self, at: [f32; 2]) -> Vec<f32> {
        self.pool_holds(at)
    }

    fn lay(&mut self, shape: Shape) {
        let done = self.pool_new(shape);
        self.pools_say(done);
    }

    fn take(&mut self, way: Way) {
        let done = self.pool_way(way);
        self.pools_say(done);
    }

    fn mirror(&mut self, a: [f32; 2], b: [f32; 2]) {
        let done = self.pool_mirror(a, b);
        self.pools_say(done);
    }

    fn take_look(&mut self, id: &str) {
        let done = self.pool_take_look(id);
        self.pools_say(done);
    }

    fn fill(&mut self, at: Vec3) {
        let done = self.pool_fill(at);
        self.pools_say(done);
    }

    fn run(&mut self) {
        let done = self.pool_run();
        self.pools_say(done);
    }

    fn remove(&mut self) {
        let done = self.pool_remove();
        self.pools_say(done);
    }
}

#[cfg(test)]
#[path = "pools_tests.rs"]
mod tests;
