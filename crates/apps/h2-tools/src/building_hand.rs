//! `h2 building make --by-hand`: which storeys, roofs, openings and stairs
//! of a style's own structures can be changed by themselves, as Studio's
//! Building tool changes them (docs/tools/building-chunks/building-chunks.md,
//! "By hand"), and one change of each kind in pictures.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use building_chunks::{Fit, Held, Kind, Part, Puts, Styled};
use building_kit::Style;
use building_kit::picture::Rgb;
use level_read::side_by_side;

use super::building_make::{Shown, sheet, told};

/// Openings of a structure that others are looked for in the place of.
const SWAPPED: usize = 4;
/// What fits in one place, at most, and changes of one kind that are drawn.
const FITS: usize = 4;
const DRAWN: usize = 6;
/// How high over the ground a wall is looked for, in units.
const OVER: f32 = 0.6;

/// How many there are, and how many of them could be changed.
#[derive(Copy, Clone, Default)]
struct Count {
    all: usize,
    done: usize,
}

impl Count {
    fn add(&mut self, is_done: bool) {
        self.all += 1;
        self.done += usize::from(is_done);
    }

    fn says(self) -> String {
        match self.all {
            0 => "-".into(),
            all => format!("{} of {all}", self.done),
        }
    }
}

/// What came of one structure.
#[derive(Default)]
struct Tried {
    storeys: Count,
    /// Openings and stairs taken away.
    closed: Count,
    stairs: Count,
    /// Openings others fit in the place of.
    swapped: Count,
    roofs: usize,
    /// Sides of it that took an opening, and stairs.
    opened: Count,
    climbed: Count,
    /// One change of each kind.
    shown: Vec<(&'static str, Held)>,
}

impl Tried {
    fn show(&mut self, what: &'static str, held: Option<Held>) {
        if let Some(held) = held.filter(|_| self.shown.iter().all(|(had, _)| *had != what)) {
            self.shown.push((what, held));
        }
    }
}

fn best(fits: Vec<Fit>) -> Option<Held> {
    fits.into_iter().next().map(|f| f.held)
}

fn one(styled: &Styled, source: usize) -> Tried {
    let mut out = Tried::default();
    let Ok(held) = styled.hold(source, &[]) else {
        return out;
    };
    let parts = styled.parts(&held);
    let of = |kind: Kind| parts.iter().filter(move |p: &&Part| p.kind == kind);
    for storey in of(Kind::Storey) {
        let own = storey.block.high[2] - storey.block.low[2];
        let higher = (1.5 * own).min(storey.ends[1]);
        let done = (higher > own + 0.1).then(|| styled.raise(&held, storey, higher));
        let done = done.and_then(|done| done.ok());
        out.storeys.add(done.is_some());
        out.show("A storey higher", done);
    }
    for roof in of(Kind::Roof) {
        let fits = styled.fits_for(&held, roof, 1, FITS);
        out.roofs += fits.len();
        out.show("Another roof", best(fits));
    }
    for (n, opening) in of(Kind::Opening).enumerate() {
        let done = styled.close(&held, opening).ok();
        out.closed.add(done.is_some());
        out.show("An opening taken away", done);
        if n < SWAPPED {
            let mut fits = styled.fits_for(&held, opening, 1, FITS);
            fits.retain(|f| {
                !matches!(
                    f.step,
                    building_chunks::Step::Swap {
                        puts: Puts::Wall,
                        ..
                    }
                )
            });
            out.swapped.add(!fits.is_empty());
            out.show("Another opening in its place", best(fits));
        }
    }
    for flight in of(Kind::Stairs) {
        let done = styled.close(&held, flight).ok();
        out.stairs.add(done.is_some());
        out.show("Stairs taken away", done);
    }
    // In the middle of each side, where that is wall.
    let [low, high] = held.mass.bounds();
    let middle = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
    for at in [
        [low[0], middle[1], OVER],
        [high[0], middle[1], OVER],
        [middle[0], low[1], OVER],
        [middle[0], high[1], OVER],
    ] {
        let Some(wall) = styled.wall_at(&held, at) else {
            continue;
        };
        let fits = styled.fits_on(&held, &wall, Puts::Opening, FITS);
        out.opened.add(!fits.is_empty());
        out.show("An opening put in", best(fits));
        let fits = styled.fits_on(&held, &wall, Puts::Stairs, FITS);
        out.climbed.add(!fits.is_empty());
        out.show("Stairs put in", best(fits));
    }
    out
}

/// Tries every structure buildings are begun from, writes the pictures and
/// answers the table.
pub(super) fn report(
    out: &Path,
    style: &Style,
    styled: &Styled,
    colours: &[Option<Rgb>],
    pictures: bool,
) -> Result<String> {
    let used: Vec<usize> = (0..styled.sources.len())
        .filter(|i| styled.weight(*i) > 0.0)
        .collect();
    let tried = side_by_side(usize::MAX, used.len(), |n| one(styled, used[n]));
    let mut text = format!(
        "\n{:<26}{:>12}{:>7}{:>12}{:>12}{:>12}{:>12}{:>12}\n",
        "Changed by hand",
        "storeys",
        "roofs",
        "closed",
        "swapped",
        "opened",
        "stairs off",
        "stairs on"
    );
    for (i, t) in used.iter().zip(&tried) {
        let _ = writeln!(
            text,
            "{:<26}{:>12}{:>7}{:>12}{:>12}{:>12}{:>12}{:>12}",
            styled.sources[*i].key,
            t.storeys.says(),
            t.roofs,
            t.closed.says(),
            t.swapped.says(),
            t.opened.says(),
            t.stairs.says(),
            t.climbed.says()
        );
    }
    if !pictures {
        return Ok(text);
    }
    let mut shown: Vec<Shown> = Vec::new();
    let mut drawn: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, t) in used.iter().zip(&tried) {
        let source = &styled.sources[*i];
        for (what, held) in &t.shown {
            let count = drawn.entry(*what).or_default();
            *count += 1;
            if *count > DRAWN {
                continue;
            }
            let [size, more] = told(&held.judged);
            let how: Vec<String> = held.steps.iter().map(|s| s.says()).collect();
            shown.push(Shown {
                mass: &held.mass,
                front: source.front,
                seams: Vec::new(),
                lines: [
                    format!("{}: {}", source.key, what.to_lowercase()),
                    size,
                    more,
                    how.join(". "),
                ],
            });
        }
    }
    if !shown.is_empty() {
        let title = format!("{}: the game's own, one thing changed by hand", style.name);
        let file = format!("{}-by-hand.png", style.key);
        sheet(&title, &shown, colours).write(&out.join(file))?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_says_how_many_of_how_many() {
        let mut count = Count::default();
        assert_eq!(count.says(), "-");
        count.add(true);
        count.add(false);
        assert_eq!(count.says(), "1 of 2");
    }
}
