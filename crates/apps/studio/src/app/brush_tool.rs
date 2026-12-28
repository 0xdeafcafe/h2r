//! The brush in hand (docs/apps/studio/editor-scenario.md, "Painting"):
//! Scatter's Brush area, painted on the level with a drag. A stroke lays as
//! it is drawn ([`Painting`]) and goes in as one undo step when it ends;
//! before the press, what the first touch would lay shows under the pointer.
//!
//! The pointer is `viewport::place_tools`, which calls what is here;
//! `place.scatter` lays a whole stroke at once with the same limits.

use std::sync::Arc;

use scenario_edit::BlockKind;
use scenario_edit::geometry::Vec3;

use super::place_tools::Item;
use crate::viewport::brush::{Brush, Painting, Piece, Pool};
use crate::viewport::desk::DeskMut;
use crate::viewport::scatter::{Point, Spec, reroll};

/// How far a brush keeps from spawns and paths unless told, world units.
pub const KEEP_CLEAR: f32 = 1.5;

/// How far under and over a brush of `radius` the ground may be unless told.
pub fn reach(radius: f32) -> f32 {
    radius.max(2.0)
}

/// The brush's settings and the stroke being drawn.
#[derive(Clone, Debug)]
pub struct BrushTool {
    pub radius: f32,
    /// The things it lays; with none, the section's own item.
    pub pieces: Vec<(Item, Piece)>,
    pub slope: Option<[f32; 2]>,
    pub height: Option<[f32; 2]>,
    /// A drag takes laid plants off, and lays nothing (`super::plants`).
    pub erase: bool,
    /// Where the eraser has been since the button went down.
    rubbed: Vec<Vec3>,
    /// Where the one who holds it looks from.
    pub(crate) eye: Option<Vec3>,
    /// Where the pointer meets the level, between strokes.
    hover: Option<Vec3>,
    /// What would be laid at `hover`.
    resting: Option<Resting>,
    stroke: Option<Stroke>,
    laying: Option<(Key, Result<Arc<Laying>, String>)>,
}

impl Default for BrushTool {
    fn default() -> Self {
        Self {
            radius: 3.0,
            pieces: Vec::new(),
            slope: None,
            height: None,
            erase: false,
            rubbed: Vec::new(),
            eye: None,
            hover: None,
            resting: None,
            stroke: None,
            laying: None,
        }
    }
}

/// What a stroke lays and keeps to, read from the level when it starts.
#[derive(Debug)]
struct Laying {
    items: Vec<Item>,
    brush: Brush,
    others: Vec<Vec3>,
}

/// What a [`Laying`] was made from.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    /// Its geometry, its placements, and how many rocks wait.
    level: (u64, u64, usize),
    pieces: Vec<(Item, Piece)>,
    limits: [Option<[f32; 2]>; 2],
    pools: Vec<Pool>,
}

#[derive(Clone, Debug)]
struct Resting {
    at: Vec3,
    spec: Spec,
    radius: f32,
    laying: Arc<Laying>,
    painting: Painting,
}

#[derive(Clone, Debug)]
struct Stroke {
    level: u64,
    spec: Spec,
    laying: Arc<Laying>,
    painting: Painting,
    /// Where the pointer is, which may be a little past what is painted.
    end: Vec3,
}

impl BrushTool {
    /// Whether a stroke is being drawn, of the eraser too.
    pub fn painting(&self) -> bool {
        self.stroke.is_some() || !self.rubbed.is_empty()
    }

    /// Where it is on the level, in a stroke or between two.
    pub fn at(&self) -> Option<Vec3> {
        self.rubbed.last().copied().or(self.stroke.as_ref().map(|s| s.end)).or(self.hover)
    }

    /// Where the eraser has been in the stroke being drawn.
    pub(crate) fn rubbed(&self) -> &[Vec3] {
        &self.rubbed
    }

    /// The eraser is down at `at`, or drawn on to it. A move of a tenth of
    /// its size waits for a longer one.
    pub(crate) fn rub(&mut self, at: Vec3) {
        let near = |p: &Vec3| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f32>() < (self.radius / 10.0).powi(2);
        if !self.rubbed.last().is_some_and(near) {
            self.rubbed.push(at);
        }
        self.hover = None;
    }

    /// The stroke so far, or what the first touch would lay, as last made
    /// ([`DeskMut::brush_rest`] makes the latter).
    pub fn shown(&self) -> Option<&Painting> {
        let resting = self.resting.as_ref().filter(|r| self.hover == Some(r.at)).map(|r| &r.painting);
        self.stroke.as_ref().map(|s| &s.painting).or(resting)
    }

    /// The points of [`Self::shown`], each with the thing that stands there.
    pub(crate) fn shown_items(&self) -> impl Iterator<Item = (&Item, &Point)> {
        let resting = self.resting.as_ref().filter(|r| self.hover == Some(r.at)).map(|r| (&r.laying, &r.painting));
        let shown = self.stroke.as_ref().map(|s| (&s.laying, &s.painting)).or(resting);
        shown.into_iter().flat_map(|(laying, painting)| {
            let laid = painting.laid();
            laid.pieces.iter().zip(&laid.points).filter_map(move |(i, p)| Some((laying.items.get(*i)?, p)))
        })
    }

    /// Why the brush cannot lay on this level as it is set.
    pub fn problem(&self) -> Option<&str> {
        self.laying.as_ref().and_then(|(_, made)| made.as_ref().err()).map(String::as_str)
    }

    /// Drop the stroke and what shows under the pointer: nothing is placed.
    pub fn put_away(&mut self) {
        (self.stroke, self.hover, self.resting) = (None, None, None);
        self.rubbed.clear();
    }
}

/// What the viewport says of a stroke over its picture.
pub fn said(stroke: &Painting, painting: bool) -> String {
    let n = stroke.laid().points.len();
    match (painting, stroke.laid().short()) {
        (false, _) => format!("Brush: {n} at a touch (drag to paint)"),
        (true, _) if stroke.full() => format!("Brush: {n}, the most one stroke lays"),
        (true, Some(short)) => format!("Brush: {short}"),
        (true, None) => format!("Brush: {n} (Esc drops the stroke)"),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl DeskMut<'_> {
    /// What the brush lays as it is set, made again when the level or a
    /// setting changes.
    fn brush_laying(&mut self) -> Result<Arc<Laying>, String> {
        let pools = self.placed_pools()?;
        let tool = &self.place_tools.scatter;
        let pieces = if tool.brush.pieces.is_empty() {
            let radius = self.read().brush_radius(&tool.item);
            vec![(tool.item, Piece { radius, ..Piece::default() })]
        } else {
            tool.brush.pieces.clone()
        };
        let key = Key {
            level: (self.session.world_rev(), self.session.placement_rev(), self.place_tools.rocks.waiting()),
            pieces,
            limits: [tool.brush.slope, tool.brush.height],
            pools,
        };
        if let Some((was, made)) = &tool.brush.laying
            && *was == key
        {
            return made.clone();
        }
        let made = self.brush_made(&key).map(Arc::new);
        self.place_tools.scatter.brush.laying = Some((key, made.clone()));
        made
    }

    /// The things a stroke would lay, or why it can lay none.
    pub(crate) fn brush_lays(&mut self) -> Result<Vec<(Item, Piece)>, String> {
        self.brush_laying().map(|l| l.items.iter().copied().zip(l.brush.pieces.iter().copied()).collect())
    }

    fn brush_made(&mut self, key: &Key) -> Result<Laying, String> {
        let (items, pieces): (Vec<Item>, Vec<Piece>) = key.pieces.iter().copied().unzip();
        if let Some(why) = items.iter().find_map(|item| self.read().scatter_item_refusal(item)) {
            return Err(why);
        }
        let [slope, height] = key.limits;
        let water = self.brush_water()?;
        let plants = items.iter().all(|item| self.read().plant_set(item).is_some());
        // Decals alone lie on walls, and are in nobody's way at a spawn or
        // on a path.
        let marks = items.iter().all(|item| item.block == BlockKind::Decals);
        let keep = if marks { Vec::new() } else { self.brush_keeps(KEEP_CLEAR) };
        let brush = Brush { pieces, slope, height, walls: true, keep, water, plants, marks };
        match brush.problem() {
            Some(why) => Err(why),
            None => Ok(Laying { items, brush, others: self.read().placement_points() }),
        }
    }

    /// The pointer is over the level at `at`, or over none of it, with no
    /// button down.
    pub(crate) fn brush_over(&mut self, at: Option<Vec3>) {
        self.place_tools.scatter.brush.hover = at;
    }

    /// What the first touch would lay where the pointer is, made again when
    /// it moves.
    pub(crate) fn brush_rest(&mut self) {
        let tool = &self.place_tools.scatter;
        let Some(at) = tool.brush.hover.filter(|_| tool.brush.stroke.is_none()) else { return };
        let (spec, radius) = (tool.spec(), tool.brush.radius);
        let Ok(laying) = self.brush_laying() else {
            self.place_tools.scatter.brush.resting = None;
            return;
        };
        let brush = &mut self.place_tools.scatter.brush;
        if brush
            .resting
            .as_ref()
            .is_some_and(|r| (r.at, r.spec, r.radius) == (at, spec, radius) && Arc::ptr_eq(&r.laying, &laying))
        {
            return;
        }
        let mut painting = Painting::new(spec.seed, radius, reach(radius));
        painting.look_from(brush.eye);
        painting.to(at, false, &spec, &laying.brush, self.session.world().0, &laying.others);
        brush.resting = Some(Resting { at, spec, radius, laying, painting });
    }

    /// The button went down at `at`: a stroke starts.
    pub(crate) fn brush_down(&mut self, at: Vec3) {
        let laying = match self.brush_laying() {
            Ok(laying) => laying,
            Err(why) => return self.error(why),
        };
        let tool = &mut self.place_tools.scatter;
        let (spec, radius) = (tool.spec(), tool.brush.radius);
        let mut painting = Painting::new(spec.seed, radius, reach(radius));
        painting.look_from(tool.brush.eye);
        painting.to(at, false, &spec, &laying.brush, self.session.world().0, &laying.others);
        tool.brush.put_away();
        tool.brush.stroke = Some(Stroke { level: self.session.world_rev(), spec, laying, painting, end: at });
    }

    /// The brush is drawn on to `at`.
    pub(crate) fn brush_drag(&mut self, at: Vec3) {
        let brush = &mut self.place_tools.scatter.brush;
        let Some(stroke) = brush.stroke.as_mut() else { return };
        // Another level opened under it.
        if stroke.level != self.session.world_rev() {
            return brush.put_away();
        }
        let Stroke { spec, laying, painting, end, .. } = stroke;
        *end = at;
        painting.look_from(brush.eye);
        painting.to(at, false, spec, &laying.brush, self.session.world().0, &laying.others);
    }

    /// The button came up: what was laid goes in as one undo step, and the
    /// next stroke draws from another seed. Nothing is left selected, so no
    /// gizmo is in the next one's way.
    pub(crate) fn brush_up(&mut self) {
        let Some(mut stroke) = self.place_tools.scatter.brush.stroke.take() else { return };
        if stroke.level != self.session.world_rev() {
            return;
        }
        let Stroke { spec, laying, painting, end, .. } = &mut stroke;
        painting.to(*end, true, spec, &laying.brush, self.session.world().0, &laying.others);
        let laid = painting.laid();
        if laid.points.is_empty() {
            let why = laid.short().unwrap_or_else(|| "the brush is too small or too sparse for one".into());
            return self.info(format!("nothing painted: {why}"));
        }
        match self.brush_commit(&laying.items, &laid.points, &laid.pieces) {
            Ok(_) => self.session.select_many(Vec::new()),
            Err(why) => self.error(why),
        }
        let seed = &mut self.place_tools.scatter.spec.seed;
        *seed = reroll(*seed) & 0x7fff_ffff_ffff_ffff;
    }
}
