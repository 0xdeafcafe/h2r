//! Live's own medals (today Incel, U+E2A7), drawn in the superbounce medals'
//! manner; `scripts/live-medals.py`'s drawing. The bounce medals are drawn by
//! `superbounce` (the script copied that drawing verbatim); `--hires` uses it
//! for their 512 and 256 files too.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, bail};

use super::superbounce::{self, Shape, s_circle, s_poly, s_seg, s_union};
use super::{
    Args, LIVE_MARK, Rgb, Rgba, SIZE, clamp, default_jobs, draw_words, mix, par_map, rs_const, write_file,
    write_medal_files,
};

/// id (the site's medal id, the file's name), name, the rule, a HUD line,
/// the glyph's code point if the game is to draw it.
pub const MEDALS: [(&str, &str, &str, &str, Option<u32>); 1] =
    [("incel", "Incel", "a whole game, no teabag given or taken", "Incel!", Some(0xE2A7))];

const BLACK: Rgb = [0.0, 0.0, 0.0];

type Cols = [Rgb; 2];

const CREAM: Cols = [[0.90, 0.84, 0.70], [1.0, 0.98, 0.90]];

/// A mark's style: its face (top and bottom) and edge.
type MarkStyle = (Cols, Rgb);

const M_WHITE: MarkStyle = ([[1.0, 1.0, 1.0], [0.78, 0.84, 0.92]], [0.10, 0.14, 0.26]);
const M_DARK: MarkStyle = ([[0.30, 0.30, 0.36], [0.08, 0.08, 0.12]], [0.0, 0.0, 0.02]);
const M_SIGN: MarkStyle = ([[1.0, 0.36, 0.30], [0.78, 0.06, 0.06]], [0.30, 0.0, 0.0]);
const M_TEA: MarkStyle = ([[0.92, 0.72, 0.42], [0.58, 0.34, 0.12]], [0.24, 0.10, 0.0]);

struct Mark {
    shape: Shape,
    face: Cols,
    edge: Rgb,
    ew: f64,
    shadow: bool,
    lo: f64,
    hi: f64,
}

struct Body {
    shape: Shape,
    cols: Cols,
    band: f64,
    lo: f64,
    hi: f64,
}

struct Medal {
    body: Body,
    marks: Vec<Mark>,
}

fn ring(cx: f64, cy: f64, r: f64, th: f64) -> Shape {
    Arc::new(move |x: f64, y: f64| ((x - cx).hypot(y - cy) - r).abs() - th / 2.0)
}

fn rbox(cx: f64, cy: f64, hw: f64, hh: f64, rnd: f64) -> Shape {
    Arc::new(move |x: f64, y: f64| {
        let (qx, qy) = ((x - cx).abs() - hw + rnd, (y - cy).abs() - hh + rnd);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rnd
    })
}

/// Top and bottom of a shape, by a scan.
fn bounds(shape: &Shape) -> (f64, f64) {
    let n = SIZE as i32 * 4;
    let (mut lo, mut hi) = (None, 0.0);
    for iy in 0..=n {
        let y = iy as f64 / 4.0;
        if (0..=n).any(|ix| shape(ix as f64 / 4.0, y) < 0.0) {
            if lo.is_none() {
                lo = Some(y);
            }
            hi = y;
        }
    }
    match lo {
        Some(l) => (l - 0.125, hi + 0.125),
        None => (0.0, SIZE as f64),
    }
}

fn mark(shape: Shape, style: MarkStyle, ew: f64, shadow: bool) -> Mark {
    let (lo, hi) = bounds(&shape);
    Mark { shape, face: style.0, edge: style.1, ew, shadow, lo, hi }
}

fn disc_body(cols: Cols) -> Body {
    let shape = s_circle(SIZE as f64 / 2.0, SIZE as f64 / 2.0, 11.95);
    let (lo, hi) = bounds(&shape);
    Body { shape, cols, band: 1.3, lo, hi }
}

/// A teabag: the bag, its fold, and its string out to the tag.
fn teabag(cx: f64, cy: f64, s: f64) -> Vec<Mark> {
    let pts: Vec<(f64, f64)> =
        [(-2.6, -4.4), (2.6, -4.4), (4.8, -2.0), (4.8, 5.8), (-4.8, 5.8), (-4.8, -2.0)]
            .iter()
            .map(|&(x, y): &(f64, f64)| (cx + x * s, cy + y * s))
            .collect();
    let bag = s_poly(&pts);
    let (tx, ty) = (cx + 6.0 * s, cy - 7.6 * s);
    let fold_col = M_TEA.1;
    vec![
        mark(s_seg(cx, cy - 4.4 * s, tx, ty, 0.9), M_DARK, 0.0, false),
        mark(rbox(tx, ty, 2.1, 1.7, 0.3), M_WHITE, 0.4, true),
        mark(bag, M_TEA, 0.6, true),
        mark(
            s_seg(cx - 2.6 * s, cy - 1.6 * s, cx + 2.6 * s, cy - 1.6 * s, 0.8),
            ([fold_col, fold_col], fold_col),
            0.0,
            false,
        ),
    ]
}

fn no_sign() -> Vec<Mark> {
    let c = 12.0;
    let k = 9.6 / 2.0f64.sqrt();
    vec![mark(
        s_union(vec![ring(c, c, 10.0, 1.8), s_seg(c - k, c - k, c + k, c + k, 1.7)]),
        M_SIGN,
        0.5,
        true,
    )]
}

/// No teabags: a teabag (bag, string and tag) under a no sign.
fn incel() -> Medal {
    let mut marks = teabag(10.8, 13.2, 1.1);
    marks.extend(no_sign());
    Medal { body: disc_body(CREAM), marks }
}

fn build(mid: &str) -> Result<Medal> {
    match mid {
        "incel" => Ok(incel()),
        _ => bail!("no Live medal {mid}"),
    }
}

/// Straight RGBA (0..1) of a medal at (x, y), in glyph pixels: the disc and
/// its light, then the marks' shadows, then the marks. (No rimmed disc: the
/// script's rim path is only for a medal body with a `rim`, which none has.)
fn sample(m: &Medal, x: f64, y: f64) -> Rgba {
    let b = &m.body;
    let [top, bottom] = b.cols;
    let d = (b.shape)(x, y);
    if d > 0.0 {
        return [0.0; 4];
    }
    let t = clamp((y - b.lo) / (b.hi - b.lo));
    let mut col = mix(top, bottom, t.powf(1.3));
    if -d < b.band {
        let e = 0.05;
        let gx = (b.shape)(x + e, y) - (b.shape)(x - e, y);
        let gy = (b.shape)(x, y + e) - (b.shape)(x, y - e);
        let mut g = gx.hypot(gy);
        if g == 0.0 {
            g = 1e-6;
        }
        let lit = -(gx + gy) / (2.0f64.sqrt() * g);
        if lit > 0.0 {
            col = mix(col, [1.0, 1.0, 1.0], clamp(lit) * 0.85);
        } else {
            col = mix(col, mix(top, BLACK, 0.35), clamp(-lit) * 0.6);
        }
    }
    let shade = mix(top, BLACK, 0.4);
    for k in &m.marks {
        if k.shadow && (k.shape)(x - 0.6, y - 0.8) < 0.0 {
            col = mix(col, shade, 0.25);
        }
    }
    for k in &m.marks {
        let dk = (k.shape)(x, y);
        if dk < 0.0 {
            let mut face = mix(k.face[0], k.face[1], clamp((y - k.lo) / (k.hi - k.lo)));
            if dk > -k.ew {
                face = mix(face, k.edge, 0.8);
            }
            col = face;
        }
    }
    [col[0], col[1], col[2], 1.0]
}

fn sampler(mid: &str) -> Result<Box<super::Sampler<'static>>> {
    let m = build(mid)?;
    Ok(Box::new(move |x, y| sample(&m, x, y)))
}

const RS_HEAD: &str = "\
//! Live's own medals and Incel, drawn in the superbounce medals' manner
//! (crates/formats/font/src/medals/art.rs): 24 by 24, ARGB 4444, row-major,
//! top row first. Written by `cargo xtask gen medals live`; new art is a new file of the
//! same shape. Do not edit the rows by hand unless the art is meant to change.

/// Width and height of each picture.
pub const SIZE: u16 = 24;

";

fn const_name(mid: &str) -> String {
    mid.to_uppercase().replace('-', "_")
}

pub fn run(rest: &[String]) -> Result<bool> {
    let (mut out, mut font_art, mut hires, mut only) = (None::<PathBuf>, None::<PathBuf>, false, None::<Vec<String>>);
    let mut jobs = default_jobs();
    let mut args = Args::new(rest);
    while let Some(flag) = args.next_flag() {
        match flag {
            "--out" => out = Some(args.value(flag)?.into()),
            "--font-art" => font_art = Some(args.value(flag)?.into()),
            "--hires" => hires = true,
            "--only" => only = Some(args.value(flag)?.split(',').map(str::to_string).collect()),
            "--jobs" => jobs = args.value(flag)?.parse()?,
            "--repo" | "--h2" | "--disc" => {
                // The contact sheet's inputs; the sheet needs Pillow.
                args.value(flag)?;
            }
            f => bail!("unknown argument {f}\n\n{}", super::USAGE),
        }
    }
    let Some(out) = out else { bail!("--out DIR is required") };
    let ids: Vec<&str> =
        MEDALS.iter().map(|m| m.0).filter(|id| only.as_ref().is_none_or(|o| o.iter().any(|x| x == id))).collect();
    let done: Vec<Vec<u16>> = par_map(ids.len(), jobs, &|i| {
        sampler(ids[i]).map(|f| draw_words(&*f))
    })
    .into_iter()
    .collect::<Result<_>>()?;
    for (id, words) in ids.iter().zip(&done) {
        write_medal_files(&out, id, words, None)?;
    }
    let row = |id: &str| MEDALS.iter().find(|m| m.0 == id).unwrap();
    // DIR/art.rs: every picture as data.
    let mut rs = String::from(RS_HEAD);
    for (n, (id, words)) in ids.iter().zip(&done).enumerate() {
        let (_, name, rule, line, unit) = *row(id);
        if n > 0 {
            rs.push('\n');
        }
        let at = unit.map_or(String::new(), |u| format!("U+{u:04X}, "));
        rs.push_str(&format!("/// {at}`{line}` {name}: {rule}.\n"));
        rs.push_str(&rs_const(&const_name(id), words));
    }
    write_file(&out.join("art.rs"), rs.as_bytes())?;
    if let Some(path) = font_art {
        // The medals with a code point, after the marker line; everything
        // above the marker (the superbounce medals) is kept.
        let text = std::fs::read_to_string(&path)?;
        let head = text.split(LIVE_MARK).next().unwrap_or("").trim_end_matches('\n');
        let mut s = format!("{head}\n\n{LIVE_MARK}");
        for (id, words) in ids.iter().zip(&done) {
            let (_, name, rule, line, unit) = *row(id);
            let Some(unit) = unit else { continue };
            s.push('\n');
            s.push_str(&format!("/// U+{unit:04X}, `{line}` {name}: {rule}.\n"));
            s.push_str(&rs_const(&const_name(id), words));
        }
        write_file(&path, s.as_bytes())?;
    }
    if hires {
        // The new medals, and (without --only) the bounce set, at 512 and 256.
        let mut hi_ids: Vec<(String, String)> = ids.iter().map(|i| (i.to_string(), i.to_string())).collect();
        if only.is_none() {
            for (_, name, _) in superbounce::MEDALS.iter().filter(|m| m.1 != "MONSTER_BOUNCE") {
                hi_ids.push((superbounce::medal_id(name), name.to_string()));
            }
        }
        let results: Vec<Result<()>> = par_map(hi_ids.len(), jobs, &|i| -> Result<()> {
            let (id, name) = &hi_ids[i];
            let f = if superbounce::style(name).is_some() { superbounce::sampler(name, None)? } else { sampler(id)? };
            let big = super::draw_hires(super::HIRES, &*f);
            let dir = out.join("hires");
            write_file(&dir.join(format!("{id}-512.png")), &super::png(super::HIRES, super::HIRES, &big))?;
            write_file(
                &dir.join(format!("{id}-256.png")),
                &super::png(super::HIRES / 2, super::HIRES / 2, &super::halve(&big, super::HIRES)),
            )
        });
        for r in results {
            r?;
        }
    }
    println!("{}", out.display());
    Ok(true)
}
