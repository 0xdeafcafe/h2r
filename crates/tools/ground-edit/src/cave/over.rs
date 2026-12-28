//! Caves on the other half of a mirrored ground (docs/apps/studio/ground.md,
//! "Mirror"): one that is all on the kept half is dug on the other as well, in
//! place of those that were there.

use super::{Cave, fill_in};
use crate::edit::{Change, Edit, Work};
use crate::stamp::{Line, Mirror};
use crate::{Ground, Result};

/// What the cave `id` is called on the other half.
pub fn partner(id: &str) -> String {
    id.strip_suffix("-b").map_or_else(|| format!("{id}-b"), str::to_owned)
}

/// Whether `cave` is all on the kept half (true) or all on the other; `None`
/// for one that goes over the line, which stays.
fn kept(cave: &Cave, line: &Line) -> Option<bool> {
    let last = cave.path.len().saturating_sub(1);
    let wall = f64::from(cave.width) / 2.0;
    let sides: Vec<Option<bool>> = (cave.path.iter().enumerate())
        .map(|(k, p)| {
            let reach = if k == last { wall.max(f64::from(cave.room)) } else { wall };
            let left = line.left([p[0], p[1]].map(f64::from));
            (left.abs() >= reach).then_some(left > 0.0)
        })
        .collect();
    let first = (*sides.first()?)?;
    sides.iter().all(|s| *s == Some(first)).then_some(first)
}

/// `cave` as it is on the other half, under the name `id`.
fn across(cave: &Cave, m: &Mirror, line: &Line, id: String) -> Cave {
    let to = |p: &[f32; 3]| {
        let [x, y] = m.partner(line, [p[0], p[1]].map(f64::from));
        [x as f32, y as f32, p[2]]
    };
    Cave { id, path: cave.path.iter().map(to).collect(), ..cave.clone() }
}

impl Mirror {
    /// The caves of the kept half that `ground`, which was mirrored so, has
    /// not on the other: there was no room for them there.
    pub fn caves_left(&self, ground: &Ground) -> Vec<String> {
        let Ok(line) = Line::new("mirror", self.line) else { return Vec::new() };
        let there = |cave: &Cave| {
            let other = across(cave, self, &line, String::new());
            let near = |a: &[f32; 3], b: &[f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01;
            ground.caves().iter().any(|c| c.cave.path.len() == other.path.len() && c.cave.path.iter().zip(&other.path).all(|(a, b)| near(a, b)))
        };
        let own = ground.caves().iter().map(|c| &c.cave).filter(|c| kept(c, &line) == Some(true));
        own.filter(|c| !there(c)).map(|c| c.id.clone()).collect()
    }
}

/// Mirrors a ground with caves in it. One the other half has no room for is
/// left out ([`Mirror::caves_left`]).
pub(crate) fn mirrored(ground: &mut Ground, m: &Mirror) -> Result<Change> {
    let mut steps = Vec::new();
    match each(ground, m, &mut steps) {
        Ok(()) => Ok(whole(steps)),
        Err(why) => {
            for step in steps.iter().rev() {
                ground.replay(&step.edit.inverse())?;
            }
            Err(why)
        }
    }
}

fn each(ground: &mut Ground, m: &Mirror, steps: &mut Vec<Change>) -> Result<()> {
    let line = Line::new("mirror", m.line)?;
    let caves: Vec<(Cave, Option<bool>)> = ground.caves().iter().map(|c| (c.cave.clone(), kept(&c.cave, &line))).collect();
    // Their rims let go of the ground first, so that it is mirrored there too.
    for (cave, _) in caves.iter().filter(|(_, kept)| *kept == Some(false)) {
        let draft = fill_in(ground, &cave.id)?;
        steps.push(ground.commit(draft)?);
    }
    let draft = m.draft(ground)?;
    steps.push(ground.commit(draft)?);
    for (cave, _) in caves.iter().filter(|(_, kept)| *kept == Some(true)) {
        let taken = |id: &String| ground.caves().iter().any(|c| c.cave.id == *id);
        let mut names = std::iter::once(partner(&cave.id)).chain((2..).map(|n| format!("{}-b{n}", cave.id)));
        let Some(id) = names.find(|id| !taken(id)) else { continue };
        if let Ok(draft) = across(cave, m, &line, id).draft(ground)
            && let Ok(step) = ground.commit(draft)
        {
            steps.push(step);
        }
    }
    Ok(())
}

/// The steps as one.
fn whole(steps: Vec<Change>) -> Change {
    let mut out = Change { blocks: Vec::new(), edit: Edit::default(), work: Work::default() };
    for step in steps {
        out.blocks.extend(step.blocks);
        out.edit = out.edit.then(&step.edit);
        let (all, one) = (&mut out.work, step.work);
        all.visited += one.visited;
        all.samples += one.samples;
        all.cells += one.cells;
        all.hand += one.hand;
        all.painted += one.painted;
    }
    out.blocks.sort_unstable();
    out.blocks.dedup();
    out
}
