//! The edges a slice left open, and what bridges two of them or fills one
//! (docs/apps/studio/whole-levels.md, "Open edges").
//!
//! ```text
//!   the parts, as they stand ──> those no other thing's edge runs along
//!                                   │ Bridge, Fill
//!                                   ▼
//!              a try: faces in the picture only ──> kept: a thing of its own
//!                                                └─> put back: nothing
//! ```

use starter_map::placed::Wear;
use structure_pack::joining::{Shore, Surface, bridge, fill};

use super::*;

/// The least that is looked over for an edge to bridge to.
const LOOKED: f32 = 4.0;

/// One open edge of a thing, where it is in the map.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Opening {
    /// Into [`Shape::lines`].
    pub line: usize,
    pub at: CutLine,
    /// How wide it is and how high.
    pub size: [f32; 2],
    /// The one it would be bridged to.
    pub near: Option<Near>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Near {
    pub id: u32,
    pub line: usize,
    /// At the nearest place.
    pub apart: f32,
    /// How much higher that one is.
    pub up: f32,
}

/// The last list, and what of.
pub(super) struct Listed {
    of: Placements,
    id: u32,
    /// How many shapes there were: another may have edges too.
    shapes: usize,
    openings: Vec<Opening>,
}

/// A bridge or a fill that is looked at before it is kept.
#[derive(Clone, Debug)]
pub(crate) struct Joining {
    /// The thing and its edge.
    pub from: (u32, usize),
    /// None for a fill.
    pub to: Option<Near>,
    /// What it is between, or in, by name.
    pub of: String,
    pub faces: Vec<HandFace>,
    pub surface: Surface,
    /// What is beside its edges, the most of it first.
    pub wears: Vec<Wear>,
    shores: (Shore, Option<Shore>),
    /// A place on the side the thing is on.
    kept: Vec3,
}

impl Joining {
    pub(crate) fn name(&self) -> &'static str {
        if self.to.is_some() { "Bridge" } else { "Fill" }
    }

    fn make(&mut self) -> Result<(), String> {
        self.faces = match &self.shores {
            (from, Some(to)) => bridge(from, to, &self.surface)?,
            (from, None) => fill(from, self.kept, &self.surface)?,
        };
        Ok(())
    }

    /// How many materials its faces wear.
    pub(crate) fn materials(&self) -> usize {
        let mut seen: Vec<&Wear> = Vec::new();
        for f in &self.faces {
            if !seen.contains(&&f.wear) {
                seen.push(&f.wear);
            }
        }
        seen.len()
    }
}

impl Standing {
    /// The edges a slice left open, of everything that stands in the map.
    pub(crate) fn open_lines(&self) -> Vec<[Vec3; 2]> {
        let all = self.now.placed.iter().flat_map(|p| self.list_openings(p.id));
        all.flat_map(|o| o.at.segments().collect::<Vec<_>>()).collect()
    }

    /// The ways along the open edges of `p`, in the map.
    fn lines_of(&self, p: &Placed) -> Vec<CutLine> {
        let stand = p.stand();
        self.shape_of(p).map(|s| s.lines.iter().map(|l| l.stood(&stand)).collect()).unwrap_or_default()
    }

    fn list_openings(&self, id: u32) -> Vec<Opening> {
        let Some(p) = self.get(id).filter(|p| !p.cuts.is_empty()) else { return Vec::new() };
        let others: Vec<(u32, Vec<CutLine>)> = self.now.placed.iter().filter(|q| q.id != id).map(|q| (q.id, self.lines_of(q))).collect();
        let mut edges: Vec<[Vec3; 2]> = others.iter().flat_map(|(_, lines)| lines).flat_map(CutLine::segments).collect();
        for q in &self.now.placed {
            let Some(shape) = self.shape_of(q) else { continue };
            let stand = q.stand();
            edges.extend(shape.rim.iter().map(|e| e.map(|p| stand.point(p))));
        }
        let open = self.lines_of(p).into_iter().enumerate().filter(|(_, at)| !at.meets(&edges));
        open.map(|(line, at)| {
            let size = at.size();
            let reach = LOOKED.max(size[0]).max(size[1]);
            let each = others.iter().flat_map(|(id, lines)| lines.iter().enumerate().map(move |(n, l)| (*id, n, l)));
            let near = each.map(|(id, line, other)| {
                let [apart, mean] = at.apart(other);
                (mean, Near { id, line, apart, up: other.middle()[2] - at.middle()[2] })
            });
            let near = near.filter(|(mean, _)| *mean <= reach).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, near)| near);
            Opening { line, at, size, near }
        }).collect()
    }

    /// The open edges of number `id`, as they were listed last. None while
    /// they were not.
    pub(crate) fn openings(&self, id: u32) -> Option<&[Opening]> {
        let listed = self.openings.as_ref().filter(|l| l.id == id)?;
        Some(&listed.openings)
    }

    pub(crate) fn joining(&self) -> Option<&Joining> {
        self.joining.as_ref()
    }
}

impl App {
    /// Lists the open edges of number `id` again when anything moved since.
    pub(crate) fn follow_openings(&mut self, id: u32) {
        let s = &mut self.standing;
        let shapes = s.shapes.values().filter(|r| matches!(r, Reading::There(_))).count();
        if s.openings.as_ref().is_some_and(|l| l.id == id && l.shapes == shapes && l.of.stands_as(&s.now)) {
            return;
        }
        let openings = s.list_openings(id);
        s.openings = Some(Listed { of: s.now.clone(), id, shapes, openings });
    }

    /// The edge `line` of number `id`, with what is beside it.
    fn shore(&self, id: u32, line: usize) -> Result<Shore, String> {
        let s = &self.standing;
        let p = s.get(id).ok_or_else(|| gone(id))?;
        let at = s.lines_of(p).into_iter().nth(line).ok_or("That edge is not there any more")?;
        let made = s.made_by_hand(&p.key);
        let own = s.building(id).is_some() || made.is_some_and(|m| m.looks.iter().any(|w| w.own));
        let whole = s.shape(&p.key).and_then(|shape| shape.whole.clone());
        let packed = match (whole, made) {
            (Some(whole), _) => p.of(&whole),
            (_, Some(made)) => p.of(&made.packed()),
            _ if own => p.of(&starter_map::placed::building(&self.data_root(), &p.key).map_err(|e| e.to_string())?),
            _ => {
                let pack = s.pack.as_ref().ok_or("There is no pack of structures")?;
                p.of(&pack.read(&p.key).map_err(|e| e.to_string())?)
            }
        };
        Ok(Shore::new(&at, &packed, &p.stand(), own))
    }

    /// Shows what would bridge edge `line` of number `id` to the nearest one,
    /// or fill it. Nothing of the map changes until it is kept.
    pub(crate) fn try_join(&mut self, id: u32, line: usize, fills: bool) -> Result<(), String> {
        self.follow_openings(id);
        let opening = self.standing.openings(id).and_then(|all| all.iter().find(|o| o.line == line));
        let near = opening.ok_or("That edge meets another now")?.near.filter(|_| !fills);
        if near.is_none() && !fills {
            return Err("Nothing is near that edge to bridge it to: fill it".into());
        }
        let from = self.shore(id, line)?;
        let to = near.map(|n| self.shore(n.id, n.line)).transpose()?;
        let name = self.structure_name(id)?;
        let of = match near {
            Some(near) => format!("{} and {name}", self.structure_name(near.id)?),
            None => name,
        };
        let mut wears = from.wears();
        for wear in to.iter().flat_map(Shore::wears) {
            if !wears.contains(&wear) {
                wears.push(wear);
            }
        }
        let kept = self.session.stood().iter().find(|s| s.id == id).map_or([0.0; 3], |s| s.point(s.bounds.center()));
        let surface = Surface::default();
        let mut joining = Joining { from: (id, line), to: near, of, faces: Vec::new(), surface, wears, shores: (from, to), kept };
        joining.make()?;
        self.standing.joining = Some(joining);
        Ok(())
    }

    /// What its faces wear from here on.
    pub(crate) fn dress_join(&mut self, surface: Surface) -> Result<(), String> {
        let joining = self.standing.joining.as_mut().ok_or("Nothing is being bridged or filled")?;
        joining.surface = surface;
        joining.make()
    }

    /// Stands what is tried in the map, one undo step. What it was made for
    /// stays selected, for its next edge.
    pub(crate) fn keep_join(&mut self) -> Result<u32, String> {
        let joining = self.standing.joining.take().ok_or("Nothing is being bridged or filled")?;
        let made = self.stand_handmade(joining.name(), &joining.faces)?;
        self.pick_structure(Some(joining.from.0));
        Ok(made)
    }

    pub(crate) fn drop_join(&mut self) {
        self.standing.joining = None;
    }

    /// Tries the open edge after the one that is tried, or the first one of
    /// what is selected: bridged where another is near, else filled.
    pub(crate) fn next_join(&mut self) -> Result<(), String> {
        let id = self.standing.joining.as_ref().map(|j| j.from.0);
        let id = id.or_else(|| self.session.selected_stood().map(|s| s.id)).ok_or("Select what was sliced first")?;
        let last = self.standing.joining.take().map(|j| j.from.1);
        self.follow_openings(id);
        let all = self.standing.openings(id).unwrap_or_default();
        let at = last.and_then(|line| all.iter().position(|o| o.line == line)).map_or(0, |at| at + 1);
        let (line, fills) = all.get(at % all.len().max(1)).map(|o| (o.line, o.near.is_none())).ok_or("No edge of it is open")?;
        self.try_join(id, line, fills)
    }

    /// A try is of what is selected, as it stood when it began.
    pub(super) fn follow_join(&mut self) {
        let picked = self.session.selected_stood().map(|s| s.id);
        if self.standing.joining.as_ref().is_some_and(|j| Some(j.from.0) != picked) {
            self.drop_join();
        }
    }
}
