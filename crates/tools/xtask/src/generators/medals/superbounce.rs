//! The superbounce medals (U+E2A0..U+E2A6 and the Monster Bounce, U+E2A8),
//! drawn from discs, chevrons and shapes; `scripts/superbounce-medals.py`'s
//! drawing, in the same float operation order.

use std::sync::Arc;

use anyhow::{Result, bail};

use super::{
    Args, LIVE_MARK, Rgb, Rgba, SIZE, art_rs_path, chevron_dist, chevrons, clamp, default_jobs, draw_words, mix,
    par_map, pymod, rs_const, strip, write_file, write_medal_files,
};

/// Code points, names and lines, in the order of `font::medals::MEDALS`.
pub const MEDALS: [(u32, &str, &str); 8] = [
    (0xE2A0, "SUPERBOUNCE", "Superbounce!"),
    (0xE2A1, "DOUBLE_BOUNCE", "Double bounce!"),
    (0xE2A2, "TRIPLE_BOUNCE", "Triple bounce!"),
    (0xE2A3, "QUAD_BOUNCE", "Quad bounce!"),
    (0xE2A4, "CHAIN_BOUNCE", "Chain bounce!"),
    (0xE2A5, "BOUNCETACULAR", "Bouncetacular!"),
    (0xE2A6, "BOUNCED", "Bounced!"),
    (0xE2A8, "MONSTER_BOUNCE", "Monster bounce!"),
];

/// A medal's id (the file's name): its name, lowercase, with dashes.
pub fn medal_id(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

#[derive(Clone)]
pub struct Style {
    top: Rgb,
    bottom: Rgb,
    face: [Rgb; 2],
    edge: Rgb,
    strip: Rgb,
    rows: &'static [usize],
    fall: bool,
    rim: Option<[Rgb; 2]>,
    monster: Option<&'static str>,
}

pub fn style(name: &str) -> Option<Style> {
    let s = |top, bottom, face, edge, strip, rows| Style {
        top,
        bottom,
        face,
        edge,
        strip,
        rows,
        fall: false,
        rim: None,
        monster: None,
    };
    Some(match name {
        "SUPERBOUNCE" => s(
            [0.42, 0.54, 0.72],
            [0.72, 0.82, 0.94],
            [[0.92, 1.0, 1.0], [0.40, 0.84, 0.98]],
            [0.04, 0.18, 0.36],
            [0.22, 0.30, 0.46],
            &[1],
        ),
        "DOUBLE_BOUNCE" => s(
            [1.0, 0.86, 0.42],
            [1.0, 1.0, 0.70],
            [[0.42, 0.58, 1.0], [0.14, 0.22, 0.78]],
            [0.04, 0.06, 0.36],
            [0.66, 0.46, 0.10],
            &[1, 1],
        ),
        "TRIPLE_BOUNCE" => s(
            [0.55, 0.66, 0.72],
            [0.80, 0.88, 0.90],
            [[0.40, 1.0, 0.90], [0.0, 0.62, 0.60]],
            [0.0, 0.20, 0.24],
            [0.26, 0.34, 0.40],
            &[1, 1, 1],
        ),
        "QUAD_BOUNCE" => s(
            [0.80, 0.50, 0.24],
            [0.98, 0.76, 0.48],
            [[0.60, 1.0, 0.45], [0.12, 0.62, 0.16]],
            [0.03, 0.24, 0.05],
            [0.42, 0.22, 0.08],
            &[2, 2],
        ),
        "CHAIN_BOUNCE" => s(
            [0.80, 0.78, 0.92],
            [0.97, 0.97, 1.0],
            [[0.90, 0.58, 1.0], [0.46, 0.14, 0.74]],
            [0.18, 0.03, 0.32],
            [0.46, 0.42, 0.62],
            &[1, 2, 2],
        ),
        "BOUNCETACULAR" => Style {
            rim: Some([[1.0, 0.88, 0.48], [0.72, 0.44, 0.12]]),
            ..s(
                [1.0, 0.92, 0.66],
                [1.0, 1.0, 0.90],
                [[1.0, 0.62, 0.30], [0.80, 0.10, 0.06]],
                [0.32, 0.02, 0.0],
                [0.70, 0.52, 0.20],
                &[2, 2, 2],
            )
        },
        "BOUNCED" => Style {
            fall: true,
            ..s(
                [0.50, 0.12, 0.12],
                [0.86, 0.36, 0.28],
                [[1.0, 0.94, 0.45], [0.98, 0.58, 0.08]],
                [0.30, 0.10, 0.0],
                [0.24, 0.04, 0.04],
                &[],
            )
        },
        "MONSTER_BOUNCE" => Style {
            monster: Some("horned"),
            rim: Some([[1.0, 0.46, 0.20], [0.52, 0.05, 0.04]]),
            ..s(
                [1.0, 0.34, 0.10],
                [1.0, 0.80, 0.26],
                [[0.92, 1.0, 1.0], [0.40, 0.84, 0.98]],
                [0.04, 0.18, 0.36],
                [0.40, 0.05, 0.02],
                &[],
            )
        },
        _ => return None,
    })
}

const BLACK: Rgb = [0.0, 0.0, 0.0];

/// Straight RGBA (0..1) of a bounce medal (not the monster) at (x, y).
pub fn bounce_sample(p: &Style, x: f64, y: f64) -> Rgba {
    let c = SIZE as f64 / 2.0;
    let (cx, cy) = (c, c);
    let (dx, dy) = (x - cx, y - cy);
    let r = dx.hypot(dy);
    let ang = dy.atan2(dx);
    let frame = p.rim.is_some();
    let disc_r = if frame { 9.6 } else { 11.95 };
    let mut col: Option<Rgb> = None;
    if let Some(rim) = p.rim {
        let k = 12.0;
        let a = pymod(ang + std::f64::consts::PI / 2.0, 2.0 * std::f64::consts::PI / k)
            / (2.0 * std::f64::consts::PI / k);
        let spike = 12.0 - (a - 0.5).abs() * 2.0 * 3.2;
        if disc_r - 0.5 <= r && r <= spike {
            let light = clamp(0.5 - (dx + dy) / (2.0 * SIZE as f64) * 1.4);
            let mut cc = mix(rim[1], rim[0], light);
            if r < disc_r + 0.6 {
                cc = mix(cc, [0.2, 0.12, 0.05], 0.55);
            }
            col = Some(cc);
        }
    }
    if r > disc_r {
        return match col {
            Some(c) => [c[0], c[1], c[2], 1.0],
            None => [0.0; 4],
        };
    }
    let t = clamp((y - (cy - disc_r)) / (2.0 * disc_r));
    let mut col = mix(p.top, p.bottom, t.powf(1.3));
    let lit = -(dx + dy) / (2.0f64.sqrt() * r.max(1e-6));
    if disc_r - r < 1.3 {
        if lit > 0.0 {
            col = mix(col, [1.0, 1.0, 1.0], clamp(lit) * 0.85);
        } else {
            col = mix(col, mix(p.top, BLACK, 0.35), clamp(-lit) * 0.6);
        }
    }
    let shade = mix(p.top, BLACK, 0.4);
    let marks: Vec<(f64, f64, f64, f64, f64)>;
    if p.fall {
        let (sy, sh, sw) = (cy + 2.4, 2.0, disc_r * 0.7);
        if dx.abs() <= sw && sy <= y && y <= sy + sh && dx.abs() >= 4.2 + (y - sy) * 0.8 {
            col = p.strip;
            if y < sy + 0.6 {
                col = mix(p.strip, p.bottom, 0.6);
            }
        }
        marks = vec![(cx, cy + 7.6, 5.8, -8.0, 3.0)];
    } else {
        let (sy, sh, sw) = strip(disc_r);
        if dx.abs() <= sw && sy <= y && y <= sy + sh {
            col = p.strip;
            if y > sy + sh - 0.6 {
                col = mix(p.strip, p.bottom, 0.7);
            }
        }
        marks = chevrons(p.rows, disc_r);
    }
    for &(mx, tip, hw, h, th) in &marks {
        if chevron_dist(x - 0.6, y - 0.8, mx, tip, hw, h, th) < 0.0 {
            col = mix(col, shade, 0.25);
        }
    }
    for &(mx, tip, hw, h, th) in &marks {
        let d = chevron_dist(x, y, mx, tip, hw, h, th);
        if d < 0.0 {
            let lo = tip.min(tip + h) - th / 2.0;
            let hi = tip.max(tip + h) + th / 2.0;
            let mut face = mix(p.face[0], p.face[1], clamp((y - lo) / (hi - lo)));
            if d > -(0.75f64).min(th * 0.3) {
                face = mix(face, p.edge, 0.8);
            }
            col = face;
        }
    }
    [col[0], col[1], col[2], 1.0]
}

// ---------------------------------------------------------------------------
// The Monster Bounce: a disc as the others', and shapes over and behind it.
// ---------------------------------------------------------------------------

pub type Shape = Arc<dyn Fn(f64, f64) -> f64 + Send + Sync>;

pub fn s_circle(cx: f64, cy: f64, r: f64) -> Shape {
    Arc::new(move |x: f64, y: f64| (x - cx).hypot(y - cy) - r)
}

pub fn s_seg(ax: f64, ay: f64, bx: f64, by: f64, th: f64) -> Shape {
    let (dx, dy) = (bx - ax, by - ay);
    let ll = dx * dx + dy * dy;
    Arc::new(move |x: f64, y: f64| {
        let (px, py) = (x - ax, y - ay);
        let t = clamp((px * dx + py * dy) / ll);
        (px - dx * t).hypot(py - dy * t) - th / 2.0
    })
}

/// Signed distance to a polygon, any winding.
pub fn s_poly(pts: &[(f64, f64)]) -> Shape {
    let pts = pts.to_vec();
    let n = pts.len();
    Arc::new(move |x: f64, y: f64| {
        let mut d = 1e18f64;
        let mut s = 1.0f64;
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = pts[i];
            let (xj, yj) = pts[j];
            let (ex, ey) = (xj - xi, yj - yi);
            let (wx, wy) = (x - xi, y - yi);
            let t = clamp((wx * ex + wy * ey) / (ex * ex + ey * ey));
            let (bx, by) = (wx - ex * t, wy - ey * t);
            d = d.min(bx * bx + by * by);
            let (c1, c2, c3) = (y >= yi, y < yj, ex * wy > ey * wx);
            if (c1 && c2 && c3) || (!c1 && !c2 && !c3) {
                s = -s;
            }
            j = i;
        }
        s * d.sqrt()
    })
}

pub fn s_union(fs: Vec<Shape>) -> Shape {
    Arc::new(move |x: f64, y: f64| fs.iter().map(|f| f(x, y)).fold(f64::INFINITY, f64::min))
}

pub fn s_inter(fs: Vec<Shape>) -> Shape {
    Arc::new(move |x: f64, y: f64| fs.iter().map(|f| f(x, y)).fold(f64::NEG_INFINITY, f64::max))
}

pub fn s_chevron(cx: f64, tip: f64, half_w: f64, height: f64, thick: f64) -> Shape {
    Arc::new(move |x: f64, y: f64| chevron_dist(x, y, cx, tip, half_w, height, thick))
}

/// A shape and its mirror image across the medal's middle.
pub fn s_mirror(f: Shape) -> Shape {
    let g = f.clone();
    let h: Shape = Arc::new(move |x: f64, y: f64| g(SIZE as f64 - x, y));
    s_union(vec![f, h])
}

/// (top, bottom) of a shape, to a quarter pixel: its face runs between.
pub fn s_bounds(shape: &Shape) -> (f64, f64) {
    let n = SIZE as i32 * 4 + 8;
    let mut ys = Vec::new();
    for iy in -8..=n {
        let y = iy as f64 / 4.0;
        if (-8..=n).any(|ix| shape(ix as f64 / 4.0, y) < 0.0) {
            ys.push(y);
        }
    }
    match (ys.first(), ys.last()) {
        (Some(a), Some(b)) => (*a, *b + 0.25),
        _ => (0.0, SIZE as f64),
    }
}

pub struct MonsterMark {
    shape: Shape,
    ew: f64,
    shadow: bool,
    lo: f64,
    hi: f64,
}

fn m_mark(shape: Shape, ew: f64, shadow: bool) -> MonsterMark {
    let (lo, hi) = s_bounds(&shape);
    MonsterMark { shape, ew, shadow, lo, hi }
}

pub struct Monster {
    cy: f64,
    r: f64,
    spikes: u32,
    back: Vec<Shape>,
    flats: Vec<Shape>,
    marks: Vec<MonsterMark>,
}

/// A horn up from the disc's upper left, curving in to its point.
fn horn(cy: f64) -> Shape {
    s_poly(&[(3.6, cy - 2.2), (0.7, cy - 6.4), (2.4, cy - 12.0), (4.0, cy - 8.2), (7.4, cy - 6.8)])
}

fn monster_launch() -> Monster {
    Monster {
        cy: 12.0,
        r: 9.6,
        spikes: 12,
        back: vec![],
        flats: vec![s_chevron(12.0, 20.3, 3.3, -6.6, 1.4)],
        marks: vec![m_mark(s_chevron(12.0, 2.7, 6.2, 8.6, 3.2), 0.75, true)],
    }
}

fn monster_maw() -> Monster {
    let cy = 12.7;
    let eye = s_poly(&[(3.7, 6.9), (8.5, 8.3), (8.2, 10.0), (4.7, 9.9)]);
    let teeth = s_mirror(s_union(vec![
        s_poly(&[(6.5, 17.6), (8.9, 20.2), (9.3, 16.4)]),
        s_poly(&[(9.6, 20.7), (11.9, 21.3), (11.1, 17.8)]),
    ]));
    Monster {
        cy,
        r: 9.3,
        spikes: 0,
        back: vec![s_mirror(horn(cy))],
        flats: vec![s_circle(12.0, 15.5, 5.9)],
        marks: vec![
            m_mark(s_mirror(eye), 0.4, false),
            m_mark(teeth, 0.35, false),
            m_mark(s_chevron(12.0, 7.4, 4.2, 6.0, 2.7), 0.7, true),
        ],
    }
}

fn monster_horned() -> Monster {
    let cy = 12.7;
    let eye = s_poly(&[(5.0, 9.7), (10.7, 12.3), (10.1, 14.0), (5.9, 13.1)]);
    let mouth = s_inter(vec![s_circle(12.0, 12.6, 7.6), shape_fn(|y| 15.9 - y)]);
    let fangs = s_union(vec![
        s_poly(&[(6.3, 15.8), (9.7, 15.8), (8.0, 19.6)]),
        s_poly(&[(14.3, 15.8), (17.7, 15.8), (16.0, 19.6)]),
        s_poly(&[(10.2, 15.8), (11.9, 15.8), (11.05, 17.6)]),
        s_poly(&[(12.1, 15.8), (13.8, 15.8), (12.95, 17.6)]),
    ]);
    Monster {
        cy,
        r: 9.3,
        spikes: 0,
        back: vec![s_mirror(horn(cy))],
        flats: vec![mouth, s_chevron(12.0, 12.3, 6.8, -4.6, 1.5)],
        marks: vec![
            m_mark(s_mirror(eye), 0.4, false),
            m_mark(fangs, 0.35, false),
            m_mark(s_chevron(12.0, 2.3, 4.0, 4.6, 2.7), 0.7, true),
        ],
    }
}

fn monster_grin() -> Monster {
    let cy = 12.7;
    let eye = s_poly(&[(4.6, 7.4), (10.7, 10.4), (10.1, 12.3), (5.6, 11.4)]);
    let mouth = s_inter(vec![s_circle(12.0, 12.0, 8.0), shape_fn(|y| 14.2 - y)]);
    let teeth = s_union([7.2, 12.0, 16.8].iter().map(|&cx| s_chevron(cx, 15.4, 1.9, 2.6, 1.5)).collect());
    Monster {
        cy,
        r: 9.3,
        spikes: 0,
        back: vec![s_mirror(horn(cy))],
        flats: vec![mouth],
        marks: vec![m_mark(s_mirror(eye), 0.45, false), m_mark(teeth, 0.4, false)],
    }
}

pub const MONSTER_VARIANTS: [&str; 4] = ["horned", "maw", "grin", "launch"];

fn monster_variant(name: &str) -> Monster {
    match name {
        "maw" => monster_maw(),
        "grin" => monster_grin(),
        "launch" => monster_launch(),
        _ => monster_horned(),
    }
}

/// Straight RGBA (0..1) of the Monster Bounce at (x, y): the disc and its
/// light as `bounce_sample` draws them, horns and a spiked rim behind it,
/// flat dark shapes on it, the marks' shadows, then the marks.
pub fn monster_sample(p: &Style, v: &Monster, x: f64, y: f64) -> Rgba {
    let rim = p.rim.expect("the monster has a rim");
    let c = SIZE as f64 / 2.0;
    let (cx, cy, disc_r) = (c, v.cy, v.r);
    let (dx, dy) = (x - cx, y - cy);
    let r = dx.hypot(dy);
    let mut col: Option<Rgb> = None;
    if r > disc_r - 0.5 {
        let light = clamp(0.5 - (dx + dy) / (2.0 * SIZE as f64) * 1.4);
        let behind = mix(rim[1], rim[0], light);
        let dark = mix(rim[1], BLACK, 0.7);
        if v.spikes != 0 {
            let k = v.spikes as f64;
            let a = pymod((dy.atan2(dx)) + std::f64::consts::PI / 2.0, 2.0 * std::f64::consts::PI / k)
                / (2.0 * std::f64::consts::PI / k);
            if r <= 12.0 - (a - 0.5).abs() * 2.0 * 3.2 {
                col = Some(behind);
            }
        }
        for shape in &v.back {
            let d = shape(x, y);
            if d < 0.0 {
                col = Some(if d > -0.45 { mix(behind, dark, 0.6) } else { behind });
            }
        }
        if let Some(cc) = col
            && r < disc_r + 0.6
        {
            col = Some(mix(cc, dark, 0.55));
        }
    }
    if r <= disc_r {
        let t = clamp((y - (cy - disc_r)) / (2.0 * disc_r));
        let mut cc = mix(p.top, p.bottom, t.powf(1.3));
        let lit = -(dx + dy) / (2.0f64.sqrt() * r.max(1e-6));
        if disc_r - r < 1.3 {
            if lit > 0.0 {
                cc = mix(cc, [1.0, 1.0, 1.0], clamp(lit) * 0.85);
            } else {
                cc = mix(cc, mix(p.top, BLACK, 0.35), clamp(-lit) * 0.6);
            }
        }
        for shape in &v.flats {
            if shape(x, y) < 0.0 {
                cc = if shape(x, y + 0.6) >= 0.0 { mix(p.strip, p.bottom, 0.7) } else { p.strip };
            }
        }
        col = Some(cc);
    }
    if let Some(mut cc) = col {
        let shade = mix(if r <= disc_r { p.top } else { rim[1] }, BLACK, 0.4);
        for k in &v.marks {
            if k.shadow && (k.shape)(x - 0.6, y - 0.8) < 0.0 {
                cc = mix(cc, shade, 0.25);
            }
        }
        col = Some(cc);
    }
    for k in &v.marks {
        let d = (k.shape)(x, y);
        if d < 0.0 {
            let mut cc = mix(p.face[0], p.face[1], clamp((y - k.lo) / (k.hi - k.lo)));
            if d > -k.ew {
                cc = mix(cc, p.edge, 0.8);
            }
            col = Some(cc);
        }
    }
    match col {
        Some(c) => [c[0], c[1], c[2], 1.0],
        None => [0.0; 4],
    }
}

/// A sampler for a medal by name; `monster` overrides the Monster Bounce's
/// drawing.
pub fn sampler(name: &str, monster: Option<&str>) -> Result<Box<super::Sampler<'static>>> {
    let Some(mut p) = style(name) else { bail!("no medal named {name}") };
    if let Some(m) = monster {
        if p.monster.is_some() {
            p.monster = MONSTER_VARIANTS.iter().find(|v| **v == m).copied();
        }
    }
    Ok(match p.monster {
        Some(m) => {
            let v = monster_variant(m);
            Box::new(move |x, y| monster_sample(&p, &v, x, y))
        }
        None => Box::new(move |x, y| bounce_sample(&p, x, y)),
    })
}

pub fn render(name: &str, monster: Option<&str>) -> Result<Vec<u16>> {
    let f = sampler(name, monster)?;
    Ok(draw_words(&*f))
}

/// The tail kept from an existing art.rs: Live's marker line and what
/// follows it, behind a blank line.
fn kept_tail(existing: &str) -> String {
    match existing.split_once(LIVE_MARK) {
        Some((_, after)) => format!("\n{LIVE_MARK}{after}"),
        None => String::new(),
    }
}

const RS_HEAD: &str = "\
//! The superbounce medal glyphs' pictures (docs/tools/hud-kit/hud-kit.md, \"The
//! medals\"): 24 by 24, ARGB 4444, row-major, top row first. Written by
//! `cargo xtask gen medals superbounce`, but for the part after the marker line
//! near the end (Incel), which `cargo xtask gen medals live --font-art` writes;
//! each generator keeps the other's part. New art is a new file of the same
//! shape. Do not edit the rows by hand unless the art is meant to change.

/// Width and height of each picture.
pub const SIZE: u16 = 24;

";

pub fn run(rest: &[String]) -> Result<bool> {
    let (mut rs, mut art, mut only, mut monster) = (art_rs_path(), None, None::<Vec<String>>, None::<String>);
    let mut jobs = default_jobs();
    let mut args = Args::new(rest);
    while let Some(flag) = args.next_flag() {
        match flag {
            "--rs" => rs = args.value(flag)?.into(),
            "--art" => art = Some(std::path::PathBuf::from(args.value(flag)?)),
            "--only" => only = Some(args.value(flag)?.split(',').map(str::to_string).collect()),
            "--monster" => {
                let m = args.value(flag)?;
                if !MONSTER_VARIANTS.contains(&m.as_str()) {
                    bail!("--monster is one of {}", MONSTER_VARIANTS.join(", "));
                }
                monster = Some(m);
            }
            "--jobs" => jobs = args.value(flag)?.parse()?,
            "--preview" | "--variants" | "--before" | "--h2" | "--disc" => {
                bail!("{flag} needs Pillow and a built h2 and is not ported")
            }
            f => bail!("unknown argument {f}\n\n{}", super::USAGE),
        }
    }
    let pics: Vec<Vec<u16>> = par_map(MEDALS.len(), jobs, &|i| render(MEDALS[i].1, monster.as_deref()))
        .into_iter()
        .collect::<Result<_>>()?;
    let tail = match std::fs::read_to_string(&rs) {
        Ok(text) => kept_tail(&text),
        Err(_) => String::new(),
    };
    let mut out = String::from(RS_HEAD);
    for (i, ((unit, name, line), pic)) in MEDALS.iter().zip(&pics).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!("/// U+{unit:04X}, `{line}`.\n"));
        out.push_str(&rs_const(name, pic));
    }
    out.push_str(&tail);
    write_file(&rs, out.as_bytes())?;
    println!("{}", rs.display());
    if let Some(dir) = art {
        for ((_, name, _), pic) in MEDALS.iter().zip(&pics) {
            let id = medal_id(name);
            if only.as_ref().is_some_and(|o| !o.contains(&id)) {
                continue;
            }
            let f = sampler(name, monster.as_deref())?;
            write_medal_files(&dir, &id, pic, Some(&*f))?;
        }
        println!("{}", dir.display());
    }
    Ok(true)
}

/// The shape "everything over the line": `f(y)` alone.
fn shape_fn(f: fn(f64) -> f64) -> Shape {
    Arc::new(move |_x: f64, y: f64| f(y))
}
