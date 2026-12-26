//! The pictures `h2 structures` draws
//! (docs/apps/studio/structure-pack.md, "Finding structures"): a level from
//! above with each structure's volume and number on it, and each structure
//! alone from the front, a little to one side.
use building_kit::geom::{Vec3, add, cross, dot, scale, sub};
use building_kit::{Face, MaterialKind};
use structure_pack::{Kind, Level, Matter, Proposal, Volume, Words, matter};

use super::building_sheet::{FINE, Paint, Pane, Rgb, Sheet, View};

const WIDTH: usize = 1920;
const COLUMNS: usize = 4;
const TILE: [usize; 2] = [WIDTH / COLUMNS, 360];
/// Three lines under a picture.
const LABEL: usize = 50;
const HEADER: usize = 56;
/// A structure's own picture file.
const LARGE: [usize; 2] = [1200, 900];
/// Metres to a world unit.
const METRES: f32 = 3.048;

const PAPER: Rgb = [30, 32, 36];
const INK: Rgb = [236, 236, 232];
const FAINT: Rgb = [160, 164, 170];
const BACK: Rgb = [92, 82, 88];
const CUT: Rgb = [255, 70, 60];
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

/// The number a structure goes by in the pictures: its key's last part.
fn mark(p: &Proposal) -> &str {
    p.recipe.key.rsplit('-').next().unwrap_or(&p.recipe.key)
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

/// The level from above, north up, with every volume outlined and numbered.
fn above(level: &Level, words: &Words, proposals: &[&Proposal]) -> (Pane, View, usize) {
    let matters: Vec<Matter> = level
        .structure
        .materials
        .iter()
        .map(|m| matter(m, words))
        .collect();
    let is = |f: &Face| {
        matters
            .get(usize::from(f.material))
            .copied()
            .unwrap_or(Matter::Unseen)
    };
    let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    let mut hold = |p: Vec3| {
        for k in 0..3 {
            bounds[0][k] = bounds[0][k].min(p[k]);
            bounds[1][k] = bounds[1][k].max(p[k]);
        }
    };
    for f in level.structure.faces.iter().filter(|f| is(f).belongs()) {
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
    for f in &level.structure.faces {
        let is = is(f);
        if !matches!(is, Matter::Unseen | Matter::Plant) {
            let dim = colour(is, f.material).map(|c| (u16::from(c) * 3 / 5) as u8);
            pane.face(&view, shown(f), &paint(dim, None, false));
        }
    }
    // A structure over its level, and a part over its whole.
    let mut order: Vec<usize> = (0..proposals.len()).collect();
    order.sort_by(|a, b| {
        proposals[*b]
            .taken
            .area
            .total_cmp(&proposals[*a].taken.area)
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
        for outline in p.recipe.cut.iter().flat_map(|v| outlines(v, level)) {
            round(&mut pane, &view, &outline, top, MARKS[i % MARKS.len()]);
        }
    }
    (pane, view, height)
}

/// Where to look at a structure from: its front, 35 degrees round, and from
/// higher up into a room.
fn eye(p: &Proposal) -> Vec3 {
    let (s, c) = (p.recipe.front + 35.0).to_radians().sin_cos();
    [
        c,
        s,
        if p.recipe.kind == Kind::Room {
            1.1
        } else {
            0.5
        },
    ]
}

/// A structure on its own: red where it was cut, green at its ground line.
fn alone(level: &Level, words: &Words, p: &Proposal, size: [usize; 2]) -> Pane {
    let mut pane = Pane::new(size, PAPER);
    let view = View::new(eye(p), p.taken.bounds, size);
    // The near walls of a room are looked through.
    let back = (p.recipe.kind != Kind::Room).then_some(BACK);
    for f in &p.taken.faces {
        let material = &level.structure.materials[usize::from(f.face.material)];
        let is = matter(material, words);
        // A part drawn transparent shows what is behind it by its lines.
        let back = if material.kind == MaterialKind::Clear {
            None
        } else {
            back
        };
        pane.face(
            &view,
            shown(&f.face),
            &paint(colour(is, f.face.material), back, true),
        );
    }
    for volume in &p.recipe.cut {
        if let Volume::Prism { .. } | Volume::Box { .. } = volume {
            for outline in outlines(volume, level) {
                round(&mut pane, &view, &outline, p.recipe.ground, GROUND_LINE);
            }
        }
    }
    for c in &p.taken.cuts {
        let at = p.taken.faces[c.face as usize].face.corners;
        let (a, b) = (usize::from(c.corner), (usize::from(c.corner) + 1) % 3);
        pane.line(&view, at[a].position, at[b].position, CUT);
    }
    pane
}

/// Three lines about a structure.
pub(super) fn about(p: &Proposal) -> [String; 3] {
    let [w, d, h] = p.taken.size().map(|s| s * METRES);
    let twins = match p.twins.len() {
        0 => String::new(),
        n => format!("{n} more like it. "),
    };
    [
        format!(
            "{} {}, {}",
            mark(p),
            p.recipe.kind.key(),
            p.recipe.style.key()
        ),
        format!(
            "{w:.0} x {d:.0} x {h:.0} m, {} triangles, {} objects, {} cut edges",
            p.taken.faces.len(),
            p.taken.placements.len(),
            p.taken.cuts.len()
        ),
        format!("{} {twins}{}", p.recipe.name, p.recipe.note),
    ]
}

fn label(sheet: &mut Sheet, at: [usize; 2], width: usize, p: &Proposal) {
    let [name, size, note] = about(p);
    sheet.text(at, width, 2, INK, &name);
    sheet.text([at[0], at[1] + 20], width, 1, FAINT, &size);
    sheet.text([at[0], at[1] + 32], width, 1, FAINT, &note);
}

/// One structure BSP's sheet: the level from above, then each structure.
pub(super) fn sheet(level: &Level, words: &Words, title: &str, proposals: &[&Proposal]) -> Sheet {
    let (pane, view, height) = above(level, words, proposals);
    let rows = proposals.len().div_ceil(COLUMNS);
    let mut sheet = Sheet::new(WIDTH, HEADER + height + 8 + rows * (TILE[1] + LABEL));
    sheet.text([8, 8], WIDTH - 16, 2, INK, title);
    let mut x = 8;
    for (colour, what) in [
        (CUT, "where it was cut"),
        (GROUND_LINE, "the ground line"),
        (BACK, "a face's back"),
    ] {
        sheet.fill([x, 32], [14, 14], colour);
        sheet.text([x + 20, 35], WIDTH, 1, INK, what);
        x += 20 + 8 * what.len() + 24;
    }
    let lines = "From above, north up: a number is the structure's below. Lines on a structure are 3 m apart.";
    sheet.text([x, 35], WIDTH - x, 1, FAINT, lines);

    sheet.paste([0, HEADER], &pane);
    for (i, p) in proposals.iter().enumerate() {
        // A whole's number at its corner, clear of its parts' own.
        let [low, high] = p.taken.bounds;
        let middle = scale(add(low, high), 0.5);
        let whole = p.recipe.note.starts_with("Whole");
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
            i % COLUMNS * TILE[0],
            HEADER + height + 8 + i / COLUMNS * (TILE[1] + LABEL),
        ];
        sheet.paste(at, &alone(level, words, p, TILE));
        sheet.fill(at, [10, 10], MARKS[i % MARKS.len()]);
        label(
            &mut sheet,
            [at[0] + 6, at[1] + TILE[1] + 4],
            TILE[0] - 12,
            p,
        );
    }
    sheet
}

/// One structure's own picture.
pub(super) fn single(level: &Level, words: &Words, p: &Proposal) -> Sheet {
    let mut sheet = Sheet::new(LARGE[0], LARGE[1] + LABEL);
    sheet.paste([0, 0], &alone(level, words, p, LARGE));
    label(&mut sheet, [8, LARGE[1] + 4], LARGE[0] - 16, p);
    sheet
}
