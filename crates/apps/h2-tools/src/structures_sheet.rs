//! The pictures `h2 structures` draws
//! (docs/apps/studio/structure-pack.md, "Finding structures"): a level from
//! above with each structure's volume and number on it, and each structure
//! alone twice: from the front as someone standing there sees it, in its
//! materials' own colours, and from higher up with its open edges marked.
use building_kit::geom::{Vec3, add, cross, dot, scale, sub};
use building_kit::{Face, MaterialKind};
use structure_pack::{Backdrop, Kind, Level, Matter, Proposal, Volume, Words, matter};

use super::building_sheet::{FINE, Paint, Pane, Rgb, Sheet, View};

const WIDTH: usize = 1920;
const COLUMNS: usize = 2;
const CELL: usize = WIDTH / COLUMNS;
const HIGH: usize = 400;
/// A structure's two pictures on the sheet, side by side.
const FRONT: [usize; 2] = [600, HIGH];
const MARKED: [usize; 2] = [CELL - 8 - FRONT[0], HIGH];
/// Three lines under a picture.
const LABEL: usize = 50;
const HEADER: usize = 56;
/// A structure's own picture file, one under the other.
const LARGE: [[usize; 2]; 2] = [[1600, 900], [1600, 700]];
/// Metres to a world unit.
pub(super) const METRES: f32 = 3.048;
/// How high the eyes of someone standing are.
const EYES: f32 = 0.62;
/// How far round a structure its ground is drawn.
const ROUND: f32 = 4.0;

const PAPER: Rgb = [30, 32, 36];
const SKY: Rgb = [112, 124, 138];
const INK: Rgb = [236, 236, 232];
const FAINT: Rgb = [160, 164, 170];
const BACK: Rgb = [92, 82, 88];
const OPEN: Rgb = [255, 70, 60];
const PATCH: Rgb = [110, 170, 255];
const GROUND_LINE: Rgb = [60, 220, 110];
/// Told apart by the most common kinds of colour blindness (Okabe and Ito).
const MARKS: [Rgb; 7] = [
    [230, 159, 0],
    [86, 180, 233],
    [0, 158, 115],
    [240, 228, 66],
    [0, 114, 178],
    [213, 94, 0],
    [204, 121, 167],
];
const ANYWHERE: [Vec3; 2] = [[f32::NEG_INFINITY; 3], [f32::INFINITY; 3]];

/// The number a structure goes by in the pictures: its key without the
/// level's name.
fn mark(p: &Proposal) -> &str {
    let level = p.recipe.level.replace('_', "-") + "-";
    let key = &p.recipe.key;
    key.strip_prefix(&level).unwrap_or(key)
}

/// A face's corners, counter-clockwise from the side that shows.
fn shown(face: &Face) -> [Vec3; 3] {
    let [a, b, c] = face.corners.map(|c| c.position);
    let normal = face
        .corners
        .iter()
        .fold([0.0; 3], |sum, c| add(sum, c.normal));
    if dot(cross(sub(b, a), sub(c, a)), normal) < 0.0 {
        [a, c, b]
    } else {
        [a, b, c]
    }
}

fn paint(colour: Rgb, back: Option<Rgb>, lines: bool) -> Paint {
    Paint {
        colour,
        back,
        lines,
        within: ANYWHERE,
    }
}

/// The colour of what a face is made of, the materials of one kind a little
/// apart from each other.
fn colour(is: Matter, material: u16) -> Rgb {
    let base: Rgb = match is {
        Matter::Built => [196, 192, 184],
        Matter::Glow => [250, 232, 130],
        Matter::Glass => [130, 190, 210],
        Matter::Ground => [128, 122, 96],
        Matter::Plant => [84, 120, 76],
        Matter::Water => [70, 100, 150],
        Matter::Unseen => BACK,
    };
    let step = i16::from(material as u8 % 5) * 9 - 18;
    base.map(|c| (i16::from(c) + step).clamp(0, 255) as u8)
}

/// The corners of a volume at one height, seen from above.
fn outlines(volume: &Volume, level: &Level) -> Vec<Vec<[f32; 2]>> {
    match volume {
        Volume::Prism { prism, .. } => vec![prism.clone()],
        Volume::Box { centre, size, turn } => {
            let (s, c) = turn.to_radians().sin_cos();
            let [w, d] = [0.5 * size[0], 0.5 * size[1]];
            let corners = [[-w, -d], [w, -d], [w, d], [-w, d]];
            vec![
                corners
                    .map(|[x, y]| [centre[0] + c * x - s * y, centre[1] + s * x + c * y])
                    .to_vec(),
            ]
        }
        Volume::Rooms { rooms } => rooms
            .iter()
            .filter_map(|r| level.clusters.get(*r as usize))
            .map(|c| {
                let [x0, x1, y0, y1, ..] = c.bounds;
                vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
            })
            .collect(),
    }
}

/// A closed line at one height.
fn round(pane: &mut Pane, view: &View, outline: &[[f32; 2]], z: f32, colour: Rgb) {
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        pane.line(view, [a[0], a[1], z], [b[0], b[1], z], colour);
    }
}

/// A level and what its pictures need to know of it.
pub(super) struct Drawn<'a> {
    pub level: &'a Level,
    pub words: &'a Words,
    /// By material: its texture's average colour.
    pub colours: &'a [Option<Rgb>],
}

impl Drawn<'_> {
    fn matter(&self, material: u16) -> Matter {
        let materials = &self.level.structure.materials;
        let material = materials.get(usize::from(material));
        material.map_or(Matter::Unseen, |m| matter(m, self.words))
    }

    /// A material's own colour, or its kind's when it has none.
    fn own(&self, material: u16) -> Rgb {
        let own = self.colours.get(usize::from(material)).copied().flatten();
        own.unwrap_or_else(|| colour(self.matter(material), material))
    }

    /// The level from above, north up, with every volume outlined and
    /// numbered.
    fn above(&self, proposals: &[&Proposal]) -> (Pane, View, usize) {
        let faces = &self.level.structure.faces;
        let count = self.level.structure.materials.len() as u16;
        let matters: Vec<Matter> = (0..count).map(|m| self.matter(m)).collect();
        let is = |f: &Face| {
            let is = matters.get(usize::from(f.material)).copied();
            is.unwrap_or(Matter::Unseen)
        };
        let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        let mut hold = |p: Vec3| {
            for k in 0..3 {
                bounds[0][k] = bounds[0][k].min(p[k]);
                bounds[1][k] = bounds[1][k].max(p[k]);
            }
        };
        for f in faces.iter().filter(|f| is(f).belongs()) {
            f.corners.iter().for_each(|c| hold(c.position));
        }
        proposals
            .iter()
            .flat_map(|p| p.taken.bounds)
            .for_each(&mut hold);
        if bounds[0][0] > bounds[1][0] {
            bounds = [[-1.0; 3], [1.0; 3]];
        }
        let wide = (bounds[1][0] - bounds[0][0]).max(1.0);
        let high = (bounds[1][1] - bounds[0][1]).max(1.0);
        let height = (WIDTH as f32 * (high / wide).clamp(0.35, 1.0)) as usize;
        // A hair off straight down keeps north up.
        let view = View::new([0.0, -1e-4, 1.0], bounds, [WIDTH, height]);
        let mut pane = Pane::new([WIDTH, height], PAPER);
        for f in faces {
            let is = is(f);
            if !matches!(is, Matter::Unseen | Matter::Plant) {
                let dim = colour(is, f.material).map(|c| (u16::from(c) * 3 / 5) as u8);
                pane.face(&view, shown(f), &paint(dim, None, false));
            }
        }
        // A structure over its level, and a part over its whole.
        let mut order: Vec<usize> = (0..proposals.len()).collect();
        order.sort_by(|a, b| {
            let area = |i: usize| proposals[i].taken.area;
            area(*b).total_cmp(&area(*a))
        });
        for (rank, &i) in order.iter().enumerate() {
            let lift = 0.02 + 0.002 * rank as f32;
            for f in &proposals[i].taken.faces {
                let p = shown(&f.face).map(|p| add(p, [0.0, 0.0, lift]));
                pane.face(&view, p, &paint(MARKS[i % MARKS.len()], None, false));
            }
        }
        let top = bounds[1][2] + 1.0;
        for (i, p) in proposals.iter().enumerate() {
            for outline in p.recipe.cut.iter().flat_map(|v| outlines(v, self.level)) {
                round(&mut pane, &view, &outline, top, MARKS[i % MARKS.len()]);
            }
        }
        (pane, view, height)
    }

    /// A structure from higher up, a third of the way round from its front:
    /// green where ground met it, red round each hole still open, blue what
    /// closes one.
    fn marked(&self, p: &Proposal, size: [usize; 2]) -> Pane {
        let mut pane = Pane::new(size, PAPER);
        let (s, c) = (p.recipe.front + 35.0).to_radians().sin_cos();
        let room = p.recipe.kind == Kind::Room;
        let eye = [c, s, if room { 1.1 } else { 0.5 }];
        let view = View::new(eye, p.taken.bounds, size);
        for f in &p.taken.faces {
            let colour = colour(self.matter(f.face.material), f.face.material);
            let paint = paint(colour, self.back(p, &f.face, BACK), true);
            pane.face(&view, shown(&f.face), &paint);
        }
        let closed = &p.settled.closed;
        for f in closed
            .closed
            .iter()
            .flat_map(|(_, p)| p)
            .flat_map(|p| &p.faces)
        {
            let back = (!room).then_some(PATCH);
            pane.face(&view, shown(&f.face), &paint(PATCH, back, true));
        }
        for [a, b] in &p.settled.foot.line {
            pane.line(&view, *a, *b, GROUND_LINE);
        }
        for i in closed.left.iter().flat_map(|(hole, _)| &hole.edges) {
            let [a, b] = p.settled.edges[*i as usize].ends;
            pane.line(&view, a, b, OPEN);
        }
        pane
    }

    /// A structure as someone who stands in front of it sees it, with the
    /// ground just round it.
    fn front(&self, p: &Proposal, size: [usize; 2]) -> Pane {
        let mut pane = Pane::new(size, SKY);
        let (s, c) = p.recipe.front.to_radians().sin_cos();
        let view = View::standing([c, s, 0.0], p.recipe.ground + EYES, p.taken.bounds, size);
        for f in &p.taken.faces {
            let own = self.own(f.face.material);
            // The back of a face is the same thing in the dark.
            let dark = own.map(|c| (u16::from(c) * 2 / 5) as u8);
            let paint = paint(own, self.back(p, &f.face, dark), false);
            pane.face(&view, shown(&f.face), &paint);
        }
        let patches = p.settled.closed.closed.iter().flat_map(|(_, p)| p);
        for f in patches.flat_map(|p| &p.faces) {
            pane.face(
                &view,
                shown(&f.face),
                &paint(self.own(f.face.material), None, false),
            );
        }
        let [low, high] = p.taken.bounds;
        let within = [
            [low[0] - ROUND, low[1] - ROUND, f32::NEG_INFINITY],
            [high[0] + ROUND, high[1] + ROUND, p.recipe.ground + 1.0],
        ];
        for f in &self.level.structure.faces {
            let near = (0..3).all(|k| {
                let along = || f.corners.iter().map(|c| c.position[k]);
                along().any(|x| x >= within[0][k]) && along().any(|x| x <= within[1][k])
            });
            if near && self.matter(f.material) == Matter::Ground {
                let ground = Paint {
                    within,
                    ..paint(self.own(f.material), None, false)
                };
                pane.face(&view, shown(f), &ground);
            }
        }
        pane
    }

    /// What the back of a face is drawn in, if at all.
    fn back(&self, p: &Proposal, face: &Face, colour: Rgb) -> Option<Rgb> {
        let material = &self.level.structure.materials[usize::from(face.material)];
        // The near walls of a room are looked through, and what is behind a
        // part drawn transparent shows.
        let through = p.recipe.kind == Kind::Room || material.kind == MaterialKind::Clear;
        (!through).then_some(colour)
    }

    /// One structure BSP's sheet: the level from above, then each structure.
    pub(super) fn sheet(&self, title: &str, proposals: &[&Proposal]) -> Sheet {
        let (pane, view, height) = self.above(proposals);
        let rows = proposals.len().div_ceil(COLUMNS);
        let mut sheet = Sheet::new(WIDTH, HEADER + height + 8 + rows * (HIGH + LABEL));
        sheet.text([8, 8], WIDTH - 16, 2, INK, title);
        let mut x = 8;
        for (colour, what) in [
            (OPEN, "a hole still open"),
            (PATCH, "a hole closed with the level's own piece"),
            (GROUND_LINE, "where ground met it"),
            (BACK, "a face's back"),
        ] {
            sheet.fill([x, 32], [14, 14], colour);
            sheet.text([x + 20, 35], WIDTH, 1, INK, what);
            x += 20 + 8 * what.len() + 24;
        }
        let lines = "From above, north up: a number is the structure's below, 2-1 a part of 2. Lines on a structure are 3 m apart.";
        sheet.text([x, 35], WIDTH - x, 1, FAINT, lines);

        sheet.paste([0, HEADER], &pane);
        for (i, p) in proposals.iter().enumerate() {
            // A whole's number at its corner, clear of its parts' own.
            let [low, high] = p.taken.bounds;
            let middle = scale(add(low, high), 0.5);
            let whole = proposals.iter().any(|part| part.of == Some(p.id));
            let at = view.seen(if whole {
                [low[0], high[1], high[2]]
            } else {
                middle
            });
            let text = mark(p);
            let wide = 16 * text.len() + 8;
            let across = (at[0].max(0.0) as usize / FINE)
                .saturating_sub(wide / 2)
                .min(WIDTH - wide);
            let down = (at[1].max(0.0) as usize / FINE)
                .saturating_sub(10)
                .min(height - 20);
            sheet.fill([across, HEADER + down], [wide, 20], MARKS[i % MARKS.len()]);
            sheet.text([across + 4, HEADER + down + 2], wide, 2, PAPER, text);
        }
        for (i, p) in proposals.iter().enumerate() {
            let at = [
                i % COLUMNS * CELL,
                HEADER + height + 8 + i / COLUMNS * (HIGH + LABEL),
            ];
            sheet.paste(at, &self.front(p, FRONT));
            sheet.paste([at[0] + FRONT[0], at[1]], &self.marked(p, MARKED));
            sheet.fill(at, [10, 10], MARKS[i % MARKS.len()]);
            label(&mut sheet, [at[0] + 6, at[1] + HIGH + 4], CELL - 12, p);
        }
        sheet
    }

    /// What the library shows: what someone standing before it sees.
    pub(super) fn portrait(&self, p: &Proposal) -> Sheet {
        let [front, _] = LARGE;
        let mut sheet = Sheet::new(front[0], front[1]);
        sheet.paste([0, 0], &self.front(p, front));
        sheet
    }

    /// One structure's own pictures.
    pub(super) fn single(&self, p: &Proposal) -> Sheet {
        let [front, marked] = LARGE;
        let mut sheet = Sheet::new(front[0], front[1] + marked[1] + LABEL);
        sheet.paste([0, 0], &self.front(p, front));
        sheet.paste([0, front[1]], &self.marked(p, marked));
        let at = [8, front[1] + marked[1] + 4];
        label(&mut sheet, at, front[0] - 16, p);
        sheet
    }
}

/// `1 hole`, `3 holes`.
pub(super) fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    }
}

/// A structure's size, in metres.
pub(super) fn size(p: &Proposal) -> String {
    let [w, d, h] = p.taken.size().map(|s| s * METRES);
    format!("{w:.0} x {d:.0} x {h:.0} m")
}

/// Three lines about a structure.
pub(super) fn about(p: &Proposal) -> [String; 3] {
    let twins = match p.twins.len() {
        0 => String::new(),
        1 => " One more like it.".into(),
        n => format!(" {n} more like it."),
    };
    let backdrop = match p.backdrop {
        None => String::new(),
        Some(Backdrop::Shell(share)) => {
            format!(", {:.0}% backs and nobody goes there", 100.0 * share)
        }
        Some(Backdrop::Far(far)) => {
            format!(", {:.0} m from where players go", far * METRES)
        }
    };
    let note = match p.recipe.note.as_str() {
        "" => String::new(),
        note => format!(" {note}"),
    };
    let closed = &p.settled.closed;
    [
        format!(
            "{} {}, {}{backdrop}",
            mark(p),
            p.recipe.kind.key(),
            p.recipe.style.key()
        ),
        format!(
            "{}, {}, {}, {} left open, {} closed",
            size(p),
            counted(p.taken.faces.len(), "triangle"),
            counted(p.taken.placements.len(), "object"),
            counted(closed.left.len(), "hole"),
            closed.closed.len(),
        ),
        format!("{}.{twins}{note}", p.recipe.name),
    ]
}

fn label(sheet: &mut Sheet, at: [usize; 2], width: usize, p: &Proposal) {
    let [name, size, note] = about(p);
    sheet.text(at, width, 2, INK, &name);
    sheet.text([at[0], at[1] + 20], width, 1, FAINT, &size);
    sheet.text([at[0], at[1] + 32], width, 1, FAINT, &note);
}
