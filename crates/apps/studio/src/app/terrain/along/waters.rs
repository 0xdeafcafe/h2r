//! The level's water on the other half of a mirrored ground
//! (docs/apps/studio/ground.md, "Mirror").

use std::collections::BTreeSet;

use level_packs::water_authored::Placed;
use scenario_edit::Across;
use scenario_edit::halves::Side;
use water_edit::doc::Op;
use water_edit::{Bend, Body, Shape, Waters};

use super::{Count, Went, fine, free_id, lift, over, turned};
use crate::app::App;
use crate::app::water::{placed_key, put_style};

/// The longest name water has.
const NAME: usize = 64;
/// Bends nearer than this are one.
const APART: f32 = 0.05;

/// The corners of a rectangle about `at`.
fn corners(at: [f32; 2], size: [f32; 2], turn: f32) -> [[f32; 2]; 4] {
    let (s, c) = turn.to_radians().sin_cos();
    [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[i, j]| {
        let [x, y] = [i * size[0], j * size[1]];
        [at[0] + x * c - y * s, at[1] + x * s + y * c]
    })
}

/// Which half a stream is on. One over the line is in the `parts` of it that
/// are on the kept half.
enum Stream {
    One(Side),
    Parts(Vec<Vec<Bend>>),
}

fn stream(path: &[Bend], across: &Across<'_>) -> Stream {
    if path.iter().any(|b| !across.on_both(b.at)) {
        return Stream::One(Side::Stays);
    }
    let sides: Vec<Side> = path.iter().map(|b| across.plane.side(b.at)).collect();
    let has = |side| sides.contains(&side);
    match (has(Side::Copied), has(Side::Gone)) {
        (true, false) => return Stream::One(Side::Copied),
        (false, true) => return Stream::One(Side::Gone),
        (false, false) => return Stream::One(Side::Stays),
        (true, true) => {}
    }
    let mut parts: Vec<Vec<Bend>> = vec![Vec::new()];
    // One past the line ends the part there is.
    let mut add = |bend: Option<Bend>| {
        let Some(bend) = bend else { return parts.push(Vec::new()) };
        let Some(part) = parts.last_mut() else { return };
        let near = |b: &Bend| (b.at[0] - bend.at[0]).hypot(b.at[1] - bend.at[1]) < APART;
        if !part.last().is_some_and(near) {
            part.push(bend);
        }
    };
    let left = |b: &Bend| across.plane.left(b.at);
    for (k, bend) in path.iter().enumerate() {
        if let Some(before) = k.checked_sub(1).map(|k| &path[k])
            && left(before) * left(bend) < 0.0
        {
            // Where it is on the line.
            let t = left(before) / (left(before) - left(bend));
            let mix = |a: f32, b: f32| fine(a + (b - a) * t);
            let at = [0, 1].map(|a| mix(before.at[a], bend.at[a]));
            add(Some(Bend { at, width: mix(before.width, bend.width) }));
        }
        add((left(bend) >= 0.0).then_some(*bend));
    }
    parts.retain(|part| part.len() > 1);
    Stream::Parts(parts)
}

/// `body` on the other half, under the name `id`.
fn copy(body: &Body, id: String, across: &Across<'_>) -> Body {
    let shape = match &body.shape {
        Shape::Rectangle { at, size, turn, z } => {
            Shape::Rectangle { at: over(across, *at), size: *size, turn: turned(across, *turn), z: fine(z + lift(across, *at)) }
        }
        Shape::Outline { points, z } => {
            let n = points.len().max(1) as f32;
            let middle = [0, 1].map(|a| points.iter().map(|p| p[a]).sum::<f32>() / n);
            Shape::Outline { points: points.iter().map(|p| over(across, *p)).collect(), z: fine(z + lift(across, middle)) }
        }
        Shape::Lake { at, z } => Shape::Lake { at: over(across, *at), z: fine(z + lift(across, *at)) },
        Shape::River { path, deep, speed } => {
            let path = path.iter().map(|b| Bend { at: over(across, b.at), width: b.width }).collect();
            Shape::River { path, deep: *deep, speed: *speed }
        }
    };
    Body { id, shape, flow: across.plane.way(body.flow).map(fine), ..body.clone() }
}

/// What makes the water of one half the other's. `spans` says whether a lake
/// is at a place too: one over the line is the same lake on both halves.
fn plan(waters: &Waters, across: &Across<'_>, spans: &dyn Fn(&str, [f32; 2]) -> bool) -> (Vec<Op>, Count) {
    let mut gone: Vec<&str> = Vec::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let (mut kept, mut copies) = (Vec::new(), Vec::new());
    for body in &waters.bodies {
        let side = match &body.shape {
            Shape::Rectangle { at, size, turn, .. } => across.covers(&corners(*at, *size, *turn)),
            Shape::Outline { points, .. } => across.covers(points),
            Shape::Lake { at, .. } if spans(&body.id, across.plane.partner(*at)) => Side::Stays,
            Shape::Lake { at, .. } => across.side(*at),
            Shape::River { path, deep, speed } => match stream(path, across) {
                Stream::One(side) => side,
                Stream::Parts(parts) if parts.is_empty() => Side::Gone,
                Stream::Parts(parts) => {
                    taken.insert(body.id.clone());
                    let part = |path| Body { shape: Shape::River { path, deep: *deep, speed: *speed }, ..body.clone() };
                    kept.extend(parts.into_iter().enumerate().map(|(k, path)| (k, part(path))));
                    continue;
                }
            },
        };
        match side {
            Side::Gone => gone.push(&body.id),
            Side::Stays => {
                taken.insert(body.id.clone());
            }
            Side::Copied => {
                taken.insert(body.id.clone());
                copies.push(body.clone());
            }
        }
    }
    let mut puts = Vec::new();
    // The first part of a stream that was cut is still that stream.
    for (k, mut body) in kept {
        if k > 0 {
            body.id = free_id(&body.id, NAME, |id| taken.contains(id));
            taken.insert(body.id.clone());
        }
        puts.push(body.clone());
        copies.push(body);
    }
    for body in &copies {
        let id = free_id(&body.id, NAME, |id| taken.contains(id));
        taken.insert(id.clone());
        puts.push(copy(body, id, across));
    }
    let count = Count { copied: copies.len(), taken: gone.len() };
    // What another takes the place of keeps its place in the list.
    let removed = gone.into_iter().filter(|id| !taken.contains(*id)).map(|id| Op::Remove { id: id.to_owned() });
    (removed.chain(puts.into_iter().map(|body| Op::Put { body, at: None })).collect(), count)
}

/// The rectangle `r` on the other half, when it is one along x and y there.
fn rect_over(r: [f32; 4], across: &Across<'_>) -> Option<[f32; 4]> {
    let there = ring(r).map(|p| over(across, p));
    let ends = |a: usize| there.iter().map(|p| p[a]).fold([f32::MAX, f32::MIN], |[lo, hi], v| [lo.min(v), hi.max(v)]);
    let ([x0, x1], [y0, y1]) = (ends(0), ends(1));
    let on = |v: f32, lo: f32, hi: f32| (v - lo).abs().min((v - hi).abs()) < 0.01;
    there.iter().all(|p| on(p[0], x0, x1) && on(p[1], y0, y1)).then_some([x0, y0, x1, y1])
}

fn ring([x0, y0, x1, y1]: [f32; 4]) -> [[f32; 2]; 4] {
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The level's own water. The number of its step.
    pub(super) fn waters_over(&mut self, across: &Across<'_>, first: u64, went: &mut Went) -> Option<u64> {
        let laid = self.level_water_laid();
        if let Some(why) = self.level_water_problem() {
            went.stays.push(format!("the water stays as it was: {why}"));
            return None;
        }
        let waters = self.level_water().filter(|w| !w.bodies.is_empty())?;
        let laid = match laid {
            Ok(laid) => laid,
            Err(why) => {
                went.stays.push(format!("the water stays as it was: {why}"));
                return None;
            }
        };
        let spans = |id: &str, at: [f32; 2]| laid.pools.at(&laid.ground, at).is_some_and(|wet| wet.id == id);
        let (ops, count) = plan(waters, across, &spans);
        let newest = |app: &App| app.environment_list(true, 0).next().map(|(n, _)| n);
        let before = newest(self);
        if let Err(why) = self.level_water_edit_all(&ops) {
            went.stays.push(format!("the water stays as it was: {why}"));
            return None;
        }
        went.waters += count;
        self.along_step(before, newest(self), first)
    }

    /// The rectangles of water laid in a level of the disc.
    pub(super) fn sheets_over(&mut self, across: &Across<'_>, first: u64, went: &mut Went) -> Option<u64> {
        // A level that keeps none has nowhere to follow them to.
        self.desk_mut().water_follow().ok()?;
        let doc = self.water.doc().clone();
        if doc.surfaces.is_empty() {
            return None;
        }
        let (mut next, mut copied) = (doc.clone(), 0);
        let side = |s: &Placed| across.covers(&ring(s.rect));
        next.surfaces.retain(|s| side(s) != Side::Gone);
        let taken = doc.surfaces.len() - next.surfaces.len();
        for s in doc.surfaces.iter().filter(|s| side(s) == Side::Copied) {
            let Some(rect) = rect_over(s.rect, across) else {
                went.stays.push(format!("{} lies along the map, and would not on the other half", s.id));
                continue;
            };
            let id = free_id(&s.id, NAME, |id| next.get(id).is_some());
            let height = fine(s.height + lift(across, [(s.rect[0] + s.rect[2]) / 2.0, (s.rect[1] + s.rect[3]) / 2.0]));
            next.surfaces.push(Placed { id: id.clone(), rect, height, look: s.look.clone() });
            if let Some(style) = doc.styles.get(&placed_key(&s.id)) {
                put_style(&mut next, placed_key(&id), style);
            }
            copied += 1;
        }
        let there = |id: &str| next.get(id).is_some();
        let lost: Vec<String> = doc.surfaces.iter().filter(|s| !there(&s.id)).map(|s| placed_key(&s.id)).collect();
        for key in lost {
            next.styles.remove(&key);
        }
        let before = self.water.in_turn(true, 0).next().map(|(n, _)| n);
        if next != doc
            && let Err(why) = next.check().and_then(|()| self.desk_mut().water_commit(next, "mirror".into()))
        {
            went.stays.push(format!("the rectangles of water stay as they were: {why}"));
            return None;
        }
        went.waters += Count { copied, taken };
        self.along_step(before, self.water.in_turn(true, 0).next().map(|(n, _)| n), first)
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::halves::HalfPlane;

    use super::*;

    fn level(_: [f32; 2]) -> Option<f32> {
        Some(0.0)
    }

    /// Keeps what is east of x = 0.
    fn east(turned: bool) -> Across<'static> {
        Across { plane: HalfPlane::new([[0.0, 20.0], [0.0, -20.0]], turned).unwrap(), ground: &level }
    }

    fn body(id: &str, shape: Shape) -> Body {
        Body { id: id.into(), look: "sea".into(), of: Default::default(), shape, floats: true, flow: [1.0, 0.5], deep: 4.0, under: Default::default() }
    }

    fn after(mut waters: Waters, across: &Across<'_>, spans: &[&str]) -> (Waters, Count) {
        let (ops, count) = plan(&waters, across, &|id, _| spans.contains(&id));
        for op in &ops {
            waters.apply(op).unwrap();
        }
        (waters, count)
    }

    fn ids(waters: &Waters) -> Vec<&str> {
        waters.bodies.iter().map(|b| b.id.as_str()).collect()
    }

    #[test]
    fn water_is_on_both_halves_and_once_more_changes_nothing() {
        let sheet = Shape::Rectangle { at: [10.0, 4.0], size: [6.0, 2.0], turn: 30.0, z: 0.5 };
        let old = Shape::Lake { at: [-9.0, 0.0], z: 0.2 };
        let round = Shape::Outline { points: vec![[4.0, 0.0], [6.0, 0.0], [5.0, 3.0]], z: 0.1 };
        let all = Waters { bodies: vec![body("pond", sheet), body("old", old), body("round", round)], ..Waters::default() };
        let (once, count) = after(all, &east(false), &[]);
        assert_eq!((ids(&once), count), (vec!["pond", "round", "pond-b", "round-b"], Count { copied: 2, taken: 1 }));
        let pond = once.body("pond-b").unwrap();
        assert_eq!(pond.shape, Shape::Rectangle { at: [-10.0, 4.0], size: [6.0, 2.0], turn: 150.0, z: 0.5 });
        assert_eq!(pond.flow, [-1.0, 0.5]);
        assert_eq!(after(once.clone(), &east(false), &[]).0, once);
    }

    #[test]
    fn a_lake_or_a_sheet_over_the_line_is_one_on_both_halves() {
        let lake = body("lake", Shape::Lake { at: [3.0, 0.0], z: 0.2 });
        let sheet = body("sheet", Shape::Rectangle { at: [1.0, 0.0], size: [8.0, 2.0], turn: 0.0, z: 0.2 });
        let all = Waters { bodies: vec![lake, sheet], ..Waters::default() };
        assert_eq!(after(all.clone(), &east(false), &["lake"]).0, all);
        assert_eq!(ids(&after(all, &east(false), &[]).0), ["lake", "sheet", "lake-b"]);
    }

    #[test]
    fn a_stream_over_the_line_is_cut_there() {
        let bends = [[20.0, 0.0], [4.0, 0.0], [-4.0, 4.0], [-4.0, 8.0], [4.0, 12.0], [20.0, 12.0]];
        let path = bends.map(|at| Bend { at, width: 2.0 }).to_vec();
        let all = Waters { bodies: vec![body("run", Shape::River { path, deep: 1.0, speed: 2.0 })], ..Waters::default() };
        let (cut, count) = after(all, &east(false), &[]);
        assert_eq!((cut.bodies.len(), count), (4, Count { copied: 2, taken: 0 }));
        let path = |id: &str| match &cut.body(id).unwrap().shape {
            Shape::River { path, .. } => path.iter().map(|b| b.at).collect::<Vec<_>>(),
            _ => panic!("a stream"),
        };
        assert_eq!(path("run"), [[20.0, 0.0], [4.0, 0.0], [0.0, 2.0]]);
        assert!(cut.bodies.iter().any(|b| b.id != "run" && path(&b.id) == [[-20.0, 0.0], [-4.0, 0.0], [0.0, 2.0]]));
        assert!(cut.bodies.iter().any(|b| path(&b.id) == [[0.0, 10.0], [4.0, 12.0], [20.0, 12.0]]));
        assert_eq!(after(cut.clone(), &east(false), &[]).0, cut, "its ends on the line are on both halves");
    }

    #[test]
    fn a_rectangle_along_the_map_stays_one_or_stays() {
        assert_eq!(rect_over([2.0, 1.0, 6.0, 3.0], &east(false)), Some([-6.0, 1.0, -2.0, 3.0]));
        assert_eq!(rect_over([2.0, 1.0, 6.0, 3.0], &east(true)), Some([-6.0, -3.0, -2.0, -1.0]));
        let slant = Across { plane: HalfPlane::new([[0.0, 0.0], [2.0, 1.0]], false).unwrap(), ground: &level };
        assert_eq!(rect_over([2.0, 4.0, 6.0, 6.0], &slant), None);
    }
}
