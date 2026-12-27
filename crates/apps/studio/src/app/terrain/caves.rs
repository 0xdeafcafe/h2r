//! The Cave tool of Ground (docs/apps/studio/ground.md, "Caves"): a drag from
//! the opening inwards digs a tunnel, with Control one takes a stretch of a
//! cave away again. How deep a cave runs, its rock and the ground at its
//! mouths are `ground_edit::cave`'s; what is here is the way the pointer
//! went, how the tool is set, and the handles on a cave.

use ground_edit::cave::{HEIGHTS, MAX_ROOM, Plan, WIDTHS};
use ground_edit::{Cave, Climb, Dug, Ground, Op};
use scenario_edit::geometry::Vec3;

use super::grips::{Grip, Which, apart, even};
use super::{Gesture, Halves, Holding, LEAST, ShapeTool, TerrainTool};
use crate::viewport::desk::DeskMut;

/// How near an earlier place of the drag the pointer comes to take back what
/// was dug since.
const BACK: f32 = 0.75;
/// A chamber's walls are at least this much further out than the tunnel's.
const ROOMIER: f32 = 0.5;

/// What is at the far end of a cave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    #[default]
    Chamber,
    /// Rock.
    Wall,
    /// It comes up to the ground.
    Opening,
}

impl End {
    pub const ALL: [End; 3] = [End::Chamber, End::Wall, End::Opening];

    pub const fn id(self) -> &'static str {
        match self {
            End::Chamber => "chamber",
            End::Wall => "wall",
            End::Opening => "opening",
        }
    }

    pub fn from_id(id: &str) -> Option<End> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }
}

/// How the next cave is dug.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaveWays {
    /// World units, as all of these are.
    pub wide: f32,
    pub high: f32,
    /// How much further down it goes than it has to for a roof.
    pub deep: f32,
    pub end: End,
    /// From the middle of the chamber to its walls.
    pub room: f32,
    /// How uneven its rock is.
    pub rough: f32,
}

impl Default for CaveWays {
    fn default() -> Self {
        Self { wide: 3.0, high: 2.0, deep: 0.0, end: End::Chamber, room: 4.0, rough: 0.25 }
    }
}

impl CaveWays {
    /// `[` and `]`: a tenth narrower or wider.
    pub fn resize(&mut self, up: bool) {
        let wide = if up { self.wide * 1.1 } else { self.wide / 1.1 };
        self.wide = ((wide * 10.0).round() / 10.0).clamp(WIDTHS[0], WIDTHS[1]);
    }

    pub fn plan(&self, seed: u32) -> Plan {
        Plan {
            width: self.wide,
            height: self.high,
            room: if self.end == End::Chamber { roomy(self.room, self.wide) } else { 0.0 },
            rough: self.rough,
            seed,
            depth: self.deep,
            out: self.end == End::Opening,
        }
    }
}

fn roomy(room: f32, wide: f32) -> f32 {
    room.max(wide / 2.0 + ROOMIER).min(MAX_ROOM)
}

/// What the cave `id` is called on the other half.
pub(super) fn partner(id: &str) -> String {
    id.strip_suffix("-b").map_or_else(|| format!("{id}-b"), str::to_owned)
}

/// `cave-2` as the pane has it: Cave 2.
pub fn title(id: &str) -> String {
    let words = id.replace(['-', '_'], " ");
    let mut letters = words.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The pointer came to `at`. False when the drag is where it was. Going back
/// along it takes the end of it away, but for one that fills in.
pub(super) fn goes_on(trail: &mut Vec<[f32; 2]>, at: [f32; 2], fill: bool) -> bool {
    let was = trail.len();
    if !fill && let Some(k) = trail.iter().position(|p| apart(*p, at) < BACK) {
        trail.truncate(k + 1);
    }
    if trail.last().is_none_or(|p| apart(*p, at) >= LEAST) {
        trail.push(at);
        return true;
    }
    trail.len() != was
}

fn flat(p: Vec3) -> [f32; 2] {
    [p[0], p[1]]
}

fn way(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let long = apart(a, b).max(f32::EPSILON);
    [(b[0] - a[0]) / long, (b[1] - a[1]) / long]
}

/// Halfway along the tunnel, and the way it goes there.
fn halfway(cave: &Cave) -> ([f32; 2], [f32; 2]) {
    let whole: f32 = cave.path.windows(2).map(|w| apart(flat(w[0]), flat(w[1]))).sum();
    let mut left = (whole - cave.room).max(0.0) / 2.0;
    for w in cave.path.windows(2) {
        let (a, b) = (flat(w[0]), flat(w[1]));
        let (long, on) = (apart(a, b), way(a, b));
        if left <= long {
            return ([a[0] + on[0] * left, a[1] + on[1] * left], on);
        }
        left -= long;
    }
    (cave.path.last().map_or([0.0; 2], |p| flat(*p)), last_way(cave))
}

fn last_way(cave: &Cave) -> [f32; 2] {
    match cave.path[..] {
        [.., a, b] => way(flat(a), flat(b)),
        _ => [1.0, 0.0],
    }
}

/// The handles on `cave`. They lie on the ground over it, where they can be
/// seen from above: its points, its right wall, the wall of its chamber, and
/// the arrows of how high it is, at its opening, and how deep, halfway along.
pub(super) fn grips(cave: &Cave, ground: &Ground) -> Vec<Grip> {
    let on = |which: Which, at: [f32; 2]| ground.sheet_at(at).map(|p| Grip { which, at: [at[0], at[1], p.z] });
    let last = cave.path.len().saturating_sub(1);
    let points = cave.path.iter().enumerate().map(|(k, p)| {
        let which = match k {
            0 => Which::Start,
            k if k == last => Which::End,
            k => Which::Point(k as u8),
        };
        on(which, flat(*p))
    });
    let (mid, along) = halfway(cave);
    let right = |from: [f32; 2], along: [f32; 2], by: f32| [from[0] + along[1] * by, from[1] - along[0] * by];
    let half = cave.width / 2.0;
    let mut out: Vec<Option<Grip>> = points.collect();
    out.push(on(Which::Wide, right(mid, along, half)));
    out.push(on(Which::Deep, right(mid, along, -half)));
    if let [first, next, ..] = cave.path[..] {
        out.push(on(Which::Up, right(flat(first), way(flat(first), flat(next)), -half)));
    }
    if let (true, Some(end)) = (cave.room > 0.0, cave.path.last()) {
        let to = last_way(cave);
        out.push(on(Which::Room, [end[0] + to[0] * cave.room, end[1] + to[1] * cave.room]));
    }
    out.into_iter().flatten().collect()
}

/// `cave` with the handle `which` dragged from `from` to `to`.
pub(super) fn moved(ground: &Ground, cave: &Cave, which: Which, from: Vec3, to: Vec3) -> Cave {
    let by = [to[0] - from[0], to[1] - from[1]];
    let last = cave.path.len().saturating_sub(1);
    let point = |k: usize| match cave.path.get(k) {
        Some(p) => cave.moved(ground, k, [p[0] + by[0], p[1] + by[1]]),
        None => cave.clone(),
    };
    match which {
        Which::Start => point(0),
        Which::End => point(last),
        Which::Point(k) => point(usize::from(k)),
        Which::Wide => {
            let (_, along) = halfway(cave);
            let out = by[0] * along[1] - by[1] * along[0];
            let width = even(cave.width + 2.0 * out).clamp(WIDTHS[0], WIDTHS[1]);
            let room = if cave.room > 0.0 { roomy(cave.room, width) } else { 0.0 };
            Cave { width, room, ..cave.clone() }
        }
        Which::Room if cave.room > 0.0 => {
            let along = last_way(cave);
            let room = roomy(even(cave.room + by[0] * along[0] + by[1] * along[1]), cave.width);
            Cave { room, ..cave.clone() }.under_roof(cave, ground)
        }
        Which::Up => {
            let height = even(cave.height + to[2] - from[2]).clamp(HEIGHTS[0], HEIGHTS[1]);
            Cave { height, ..cave.clone() }.under_roof(cave, ground)
        }
        Which::Deep => cave.deeper(ground, from[2] - to[2]),
        _ => cave.clone(),
    }
}

fn cave_of(op: Option<&Op>) -> Option<&Cave> {
    match op {
        Some(Op::Cave(c)) => Some(c),
        _ => None,
    }
}

/// How long `dug` is, from its opening to its far wall.
pub fn length(dug: &Dug) -> f32 {
    dug.lining.rings().windows(2).map(|w| apart(flat(w[0].at), flat(w[1].at))).sum()
}

impl TerrainTool {
    /// Cave has the pointer.
    pub fn caving(&self) -> bool {
        self.holding == Holding::Shape && self.tool == ShapeTool::Cave
    }

    /// The caves there are, with the one being dug.
    pub fn caves(&self) -> &[Dug] {
        self.sheet.as_ref().map_or(&[], |s| s.ground().caves())
    }

    /// The caves the built map has: a game that runs it has no rock for any
    /// other.
    pub fn built_caves(&self) -> Vec<Cave> {
        self.built.as_ref().map(ground_edit::Recipe::caves).unwrap_or_default()
    }

    /// The cave being dug or changed, or the one dug or pressed last while
    /// the tool is in hand: its handles show.
    pub fn cave(&self) -> Option<&Cave> {
        if !self.caving() {
            return None;
        }
        match &self.gesture {
            Some(Gesture::Dig { fill: false, ops, .. }) => cave_of(ops.first()),
            Some(Gesture::Trial { grip: Some((_, was)), ops, .. }) => cave_of(ops.first().or(Some(was))),
            Some(_) => None,
            None if self.busy() => None,
            None => {
                let id = self.chosen.as_ref()?;
                self.caves().iter().find(|c| c.cave.id == *id).map(|c| &c.cave)
            }
        }
    }

    /// Whether the last step of the ground is `cave` and nothing else: a
    /// handle does that step again. For an older cave it is a step of its own.
    pub(super) fn dug_last(&self, cave: &Cave) -> bool {
        let Some(sheet) = &self.sheet else { return false };
        let last = sheet.undo_name().and(sheet.recipe().steps.last());
        last.is_some_and(|s| s.ops == self.on_both(vec![Op::Cave(cave.clone())]))
    }

    /// A name no cave has, here or on the other half.
    fn free_cave(&self) -> String {
        let taken = |id: &str| self.caves().iter().any(|c| c.cave.id == id);
        let mut n = 1;
        loop {
            let id = format!("cave-{n}");
            if !taken(&id) && !taken(&partner(&id)) {
                return id;
            }
            n += 1;
        }
    }

    /// The cave along `trail`, as the tool is set.
    pub(super) fn burrowed(&self, trail: &[[f32; 2]]) -> Result<Vec<Op>, String> {
        let ground = self.sheet.as_ref().ok_or("there is no ground to dig in")?.ground();
        let plan = self.ways.cave.plan(self.ways.seed);
        let cave = plan.cave(&self.free_cave(), ground, trail).map_err(|e| e.to_string())?;
        Ok(self.on_both(vec![Op::Cave(cave)]))
    }

    /// What takes away the caves along `trail`, and on the other half as well.
    pub(super) fn filled(&self, trail: &[[f32; 2]]) -> Vec<Op> {
        let Some(sheet) = &self.sheet else { return Vec::new() };
        let (ground, reach) = (sheet.ground(), self.ways.cave.wide / 2.0);
        let (halves, middle) = (self.ways.halves, self.middle());
        let across: Vec<[f32; 2]> = trail.iter().map(|p| halves.across(middle, *p)).collect();
        let without = |c: &Dug| {
            let there = || (halves != Halves::One).then(|| ground.cave_without(&c.cave.id, &across, reach)).flatten();
            ground.cave_without(&c.cave.id, trail, reach).or_else(there)
        };
        ground.caves().iter().filter_map(without).flatten().collect()
    }

    /// Who goes in `dug`, and who does not fit or cannot get down.
    pub fn goes_in(&self, dug: &Dug) -> Vec<Climb> {
        self.climbers.iter().map(|who| dug.lets(who)).collect()
    }

    /// What `dug` comes to in a few words.
    pub fn cave_words(&self, dug: &Dug) -> String {
        let c = &dug.cave;
        let who: Vec<String> = self.goes_in(dug).into_iter().filter(|w| w.ok == Some(true)).map(|w| w.name.replace('_', " ")).collect();
        let who = if who.is_empty() { String::new() } else { format!(". Goes in: {}", who.join(", ")) };
        format!("{:.1} wide, {:.1} high, {:.0} long{who}", c.width, c.height, length(dug))
    }

    /// What is said beside the pointer: why there is no cave yet, or what the
    /// one being dug, or the one under the pointer, comes to. True for a
    /// reason why not.
    pub fn cave_says(&self) -> Option<(String, bool)> {
        if !self.caving() {
            return None;
        }
        let dug = match &self.gesture {
            Some(Gesture::Dig { why: Some(why), .. }) => return Some((why.clone(), true)),
            Some(Gesture::Dig { fill: true, .. }) => return None,
            Some(_) => {
                let id = &self.cave()?.id;
                self.caves().iter().find(|c| c.cave.id == *id)
            }
            None => self.cursor.and_then(|at| self.sheet.as_ref()?.ground().cave_at(flat(at))),
        }?;
        Some((self.cave_words(dug), false))
    }
}

impl DeskMut<'_> {
    /// The button came up from a cave along `trail`: the new one is taken in
    /// hand. A press on one that is there takes that. What could not be dug
    /// or taken away is said.
    pub(super) fn terrain_dug(&mut self, trail: &[[f32; 2]], fill: bool, ops: &[Op], why: Option<&str>) {
        match (ops.first(), trail.first()) {
            (Some(Op::Cave(c)), _) if !fill => self.terrain.chosen = Some(c.id.clone()),
            (Some(_), _) | (None, None) => {}
            (None, Some(_)) if fill => self.info(why.unwrap_or("there is no cave there to take away").to_owned()),
            (None, Some(at)) => {
                let pressed = trail.iter().all(|p| apart(*p, *at) < 2.0 * LEAST);
                let there = self.terrain.sheet.as_ref().and_then(|s| s.ground().cave_at(*at)).map(|c| c.cave.id.clone());
                match there.filter(|_| pressed) {
                    Some(id) => self.terrain.chosen = Some(id),
                    None => self.info(why.unwrap_or("drag from its opening inwards").to_owned()),
                }
            }
        }
    }

    /// Digs a cave along `trail` as `ways` says, under the name `id` or a new
    /// one, and takes it in hand. One step.
    pub(crate) fn terrain_cave(&mut self, trail: &[[f32; 2]], ways: CaveWays, id: Option<String>) -> Result<(), String> {
        self.terrain_ready()?;
        let g = &*self.terrain;
        let Some(sheet) = g.sheet.as_ref() else { return Ok(()) };
        let id = id.unwrap_or_else(|| g.free_cave());
        let cave = ways.plan(g.ways.seed).cave(&id, sheet.ground(), trail).map_err(|e| e.to_string())?;
        self.terrain_do("Cave", vec![Op::Cave(cave)])?;
        self.terrain.chosen = Some(id);
        Ok(())
    }

    /// Takes away what is within `wide / 2` of `trail` of the caves, or all
    /// of cave `id` without a trail. One step.
    pub(crate) fn terrain_uncave(&mut self, trail: &[[f32; 2]], wide: f32, id: Option<&str>) -> Result<(), String> {
        self.terrain_ready()?;
        let Some(sheet) = self.terrain.sheet.as_ref() else { return Ok(()) };
        let ground = sheet.ground();
        let ops: Vec<Op> = match (trail, id) {
            ([], Some(id)) => vec![Op::Uncave { id: id.to_owned() }],
            _ => {
                let caves = ground.caves().iter().filter(|c| id.is_none_or(|id| c.cave.id == id));
                caves.filter_map(|c| ground.cave_without(&c.cave.id, trail, wide / 2.0)).flatten().collect()
            }
        };
        if ops.is_empty() {
            return Err("there is no cave there to take away".into());
        }
        self.terrain_do("Fill in a cave", ops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cave() -> Cave {
        let path = vec![[16.0, 4.0, 1.0], [16.0, 14.0, -2.0], [16.0, 24.0, -2.0]];
        Cave { id: "cave-1".into(), path, width: 3.0, height: 2.0, room: 4.0, rough: 0.0, seed: 1 }
    }

    fn at(cave: &Cave, ground: &Ground, which: Which) -> Vec3 {
        grips(cave, ground).into_iter().find(|g| g.which == which).expect("the handle").at
    }

    #[test]
    fn going_back_takes_the_end_of_the_drag_away() {
        let mut trail = Vec::new();
        for y in 0..10 {
            assert!(goes_on(&mut trail, [0.0, y as f32], false));
        }
        assert!(!goes_on(&mut trail, [0.0, 9.2], false), "too near the last");
        assert!(goes_on(&mut trail, [0.1, 4.0], false));
        assert_eq!((trail.len(), trail[4]), (5, [0.0, 4.0]));
        let mut fill = vec![[0.0, 0.0], [0.0, 1.0], [0.0, 2.0]];
        assert!(goes_on(&mut fill, [0.0, 0.0], true));
        assert_eq!(fill.len(), 4, "what is filled in stays so");
    }

    #[test]
    fn each_handle_changes_what_it_is_on() {
        let ground = Ground::flat([0, 0], [1, 1], 1.0).unwrap();
        let was = cave();
        let to = |which: Which, by: Vec3| {
            let from = at(&was, &ground, which);
            moved(&ground, &was, which, from, [from[0] + by[0], from[1] + by[1], from[2] + by[2]])
        };
        assert_eq!(at(&was, &ground, Which::Wide)[0], 17.5, "its right wall, going north");
        assert_eq!(to(Which::Wide, [1.0, 0.0, 0.0]).width, 5.0);
        assert_eq!(to(Which::Wide, [9.0, 0.0, 0.0]).room, 11.0, "its chamber stays wider than the way to it");
        assert_eq!(at(&was, &ground, Which::Room)[1], 28.0);
        assert_eq!(to(Which::Room, [0.0, 2.0, 0.0]).room, 6.0);
        assert_eq!(to(Which::Up, [0.0, 0.0, 1.0]).height, 3.0);
        assert_eq!(to(Which::Up, [0.0, 0.0, -9.0]).height, HEIGHTS[0]);
        let deeper = to(Which::Deep, [0.0, 0.0, -1.0]);
        assert_eq!((deeper.path[0][2], deeper.path[2][2]), (1.0, -3.0), "its opening stays on the ground");
        assert_eq!(to(Which::Point(1), [2.0, 0.0, 0.0]).path[1], [18.0, 14.0, -2.0]);
        assert_eq!(to(Which::Start, [0.0, -2.0, 0.0]).path[0], [16.0, 2.0, 1.0]);
    }

    #[test]
    fn the_other_halfs_name_leads_back() {
        assert_eq!(partner("cave-1"), "cave-1-b");
        assert_eq!(partner("cave-1-b"), "cave-1");
        assert_eq!(title("cave-1"), "Cave 1");
    }
}
