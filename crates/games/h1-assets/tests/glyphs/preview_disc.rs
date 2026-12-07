//! Preview, not shipping: the Halo 1 weapon glyphs of `h1_assets::glyphs`,
//! beside retail's, as a sheet. `#[ignore]`d; writes to `$GLYPH_OUT`
//! (default `$RUSH_KEEP/glyph-preview`), nothing is committed.
//!
//! ```text
//! cargo xtask test -p h1-assets --disc -E 'test(glyph_preview_sheet)'
//! ```
//!
//! Needs the Halo 1 disc (`H1_ISO`), Halo 2's beside it (`halo2.iso`, or
//! `H2_DISC`) for the retail glyphs and fonts, and, for the Custom Edition
//! weapons, `$RUSH_KEEP/halo1-ce/maps`. Draws every weapon the maps have,
//! checks each is within retail's metrics and has its barrel to the right
//! by its markers, and writes `sheet-v2.png`: retail's row, ours, and
//! a pickup line each way (ours through the real font patch, the glyph
//! named by its own code unit).

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use h1_tags::weapons::{self, Set};
use h1_assets::glyphs;
use h1_map::H1Map;
use std::io::Cursor;
use std::path::{Path, PathBuf};

const BG: [u8; 3] = [32, 32, 38];
const RETAIL_MAX_H: usize = 23;

/// The retail glyph that plays each slot's part, if one does.
const RETAIL: [Option<u16>; 14] = [
    Some(0xe112),
    Some(0xe11a),
    Some(0xe123),
    Some(0xe121),
    Some(0xe120),
    Some(0xe11e),
    Some(0xe115),
    Some(0xe11b),
    None,
    None,
    Some(0xe11f),
    Some(0xe113),
    Some(0xe11d),
    None,
];

// ---------------------------------------------------------------- plumbing

fn note(s: &str) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(out_dir().join("notes.txt")).unwrap();
    writeln!(f, "{s}").unwrap();
}

fn out_dir() -> PathBuf {
    let p = std::env::var_os("GLYPH_OUT").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("RUSH_KEEP").expect("set RUSH_KEEP or GLYPH_OUT"))
            .join("glyph-preview")
    });
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn xiso_at(path: &Path) -> xiso::Xiso<std::io::BufReader<std::fs::File>> {
    xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(path).unwrap())).unwrap()
}

fn h1_iso() -> PathBuf {
    PathBuf::from(std::env::var_os("H1_ISO").expect("set H1_ISO"))
}

fn h2_iso() -> PathBuf {
    std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| h1_iso().with_file_name("halo2.iso"))
}

fn conduit(name: &str) -> Vec<u8> {
    let mut iso = xiso_at(&h2_iso());
    let want = format!("/maps/fonts/{name}");
    let e = iso.entries().unwrap().into_iter().find(|e| e.path.eq_ignore_ascii_case(&want)).unwrap();
    iso.read(&e).unwrap()
}

fn write_rgba(path: &Path, w: usize, h: usize, rgba: &[u8]) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut enc = png::Encoder::new(f, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

// ------------------------------------------------------------ small canvas

#[derive(Clone)]
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>, // RGBA, opaque
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        let mut px = vec![255u8; w * h * 4];
        for p in px.chunks_mut(4) {
            p[..3].copy_from_slice(&BG);
        }
        Self { w, h, px }
    }
    fn blend(&mut self, x: i64, y: i64, rgb: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let o = (y as usize * self.w + x as usize) * 4;
        for c in 0..3 {
            self.px[o + c] = (self.px[o + c] as f32 * (1.0 - a) + rgb[c] as f32 * a).round() as u8;
        }
    }
    fn glyph(&mut self, x: i64, y: i64, g: &Glyph) {
        for gy in 0..g.h {
            for gx in 0..g.w {
                self.blend(x + gx as i64, y + gy as i64, [255; 3], g.a[gy * g.w + gx] as f32 / 15.0);
            }
        }
    }
    fn bitmap(&mut self, x: i64, y: i64, b: &font::Bitmap) {
        for by in 0..b.height as usize {
            for bx in 0..b.width as usize {
                let p = &b.rgba[(by * b.width as usize + bx) * 4..][..4];
                self.blend(x + bx as i64, y + by as i64, [p[0], p[1], p[2]], p[3] as f32 / 255.0);
            }
        }
    }
    fn canvas(&mut self, x: usize, y: usize, o: &Canvas) {
        for oy in 0..o.h {
            let d = ((y + oy) * self.w + x) * 4;
            self.px[d..d + o.w * 4].copy_from_slice(&o.px[oy * o.w * 4..(oy + 1) * o.w * 4]);
        }
    }
    fn scaled(&self, k: usize) -> Canvas {
        let mut c = Canvas { w: self.w * k, h: self.h * k, px: vec![255; self.w * k * self.h * k * 4] };
        for y in 0..c.h {
            for x in 0..c.w {
                let s = ((y / k) * self.w + x / k) * 4;
                let d = (y * c.w + x) * 4;
                c.px[d..d + 4].copy_from_slice(&self.px[s..s + 4]);
            }
        }
        c
    }
}

/// Items flowed left to right, wrapped at `max_w`.
fn flow(items: &[Canvas], max_w: usize, gap: usize) -> Canvas {
    let (mut x, mut y, mut row_h, mut used_w) = (0, 0, 0, 0);
    let mut at = vec![];
    for it in items {
        if x > 0 && x + it.w > max_w {
            x = 0;
            y += row_h + gap;
            row_h = 0;
        }
        at.push((x, y));
        x += it.w + gap;
        row_h = row_h.max(it.h);
        used_w = used_w.max(x - gap);
    }
    let mut c = Canvas::new(used_w.max(1), y + row_h);
    for (it, (x, y)) in items.iter().zip(at) {
        c.canvas(x, y, it);
    }
    c
}

fn stack(items: &[Canvas], gap: usize) -> Canvas {
    let w = items.iter().map(|c| c.w).max().unwrap_or(1);
    let h: usize = items.iter().map(|c| c.h).sum::<usize>() + gap * items.len().saturating_sub(1);
    let mut c = Canvas::new(w, h);
    let mut y = 0;
    for it in items {
        c.canvas(0, y, it);
        y += it.h + gap;
    }
    c
}

fn text(f: &font::Font<'_>, s: &str, glyph_colors: bool) -> font::Bitmap {
    let u: Vec<u16> = s.encode_utf16().collect();
    font::render(f, &u, font::RenderOptions { glyph_colors, ..Default::default() }).unwrap()
}

fn label(f: &font::Font<'_>, s: &str) -> Canvas {
    let b = text(f, s, false);
    let mut c = Canvas::new(b.width as usize, b.height as usize);
    c.bitmap(0, 0, &b);
    c
}

// ------------------------------------------------------------------ glyphs

/// A glyph: `a` is 4-bit alpha, 0..=15.
#[derive(Clone)]
struct Glyph {
    w: usize,
    h: usize,
    a: Vec<u8>,
}

fn retail_glyph(f: &font::Font<'_>, unit: u16) -> Glyph {
    let g = f.glyph(unit).unwrap();
    Glyph {
        w: g.record.width as usize,
        h: g.record.height as usize,
        a: g.pixels.iter().map(|p| (p >> 12) as u8).collect(),
    }
}


fn local(g: &weapons::Glyph) -> Glyph {
    Glyph { w: g.width as usize, h: g.height as usize, a: g.alpha.clone() }
}

// ----------------------------------------------------------------- loading

type Said = Vec<Option<Result<String, String>>>;

/// Draw the weapons of `m` not in `set` yet.
fn from(m: &H1Map, set: &mut Set, said: &mut Said, name: &str) {
    let mut here = Set::new();
    for d in glyphs::add_to(&mut here, m) {
        if set.get(d.slot).is_some() {
            continue;
        }
        let s = &weapons::SLOTS[d.slot];
        match d.result {
            Ok(log) => {
                // Barrel to the right, by the model's own markers.
                let wp = glyphs::load(m, &s.group, s.tag).unwrap();
                let view = glyphs::orient(&wp).unwrap();
                let (mz, gr) = (wp.muzzle().unwrap(), wp.grip().unwrap());
                let along: f32 = (0..3).map(|k| (mz[k] - gr[k]) * view.u[k]).sum();
                assert!(along > 0.0, "{}: the barrel is not to the right", s.label);
                let g = here.get(d.slot).unwrap().clone();
                assert!(g.is_retail_shaped(), "{}: {}x{}\n{}", s.label, g.width, g.height, (0..g.height as usize).map(|y| (0..g.width as usize).map(|x| format!("{:x}", g.at(x, y))).collect::<String>()).collect::<Vec<_>>().join("\n"));
                set.put(d.slot, g);
                said[d.slot] = Some(Ok(format!("[{name}] {log}")));
            }
            Err(e) => said[d.slot] = Some(Err(format!("[{name}] {e}"))),
        }
    }
}

/// What drawing every weapon of the maps gave: the set, and for each
/// slot a line saying how, or why not.
fn draw_weapons() -> (Set, Vec<String>) {
    let mut set = Set::new();
    let mut said: Said = vec![None; weapons::SLOTS.len()];
    let mut iso = xiso_at(&h1_iso());
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    for e in d.maps.clone() {
        if (0..11).all(|s| set.get(s).is_some()) {
            break;
        }
        let m = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(d.bump_palette.clone().ok());
        from(&m, &mut set, &mut said, h1_map::disc::map_stem(&e));
    }
    if let Some(keep) = std::env::var_os("RUSH_KEEP") {
        let dir = PathBuf::from(keep).join("halo1-ce/maps");
        for n in ["dangercanyon", "infinity"] {
            if (0..14).filter(|&s| !weapons::SLOTS[s].grenade).all(|s| set.get(s).is_some()) {
                break;
            }
            match H1Map::open_ce(dir.join(format!("{n}.map")), &dir) {
                Ok(m) => from(&m, &mut set, &mut said, &format!("CE {n}")),
                Err(e) => note(&format!("CE {n}: {e}")),
            }
        }
    }
    let set = glyphs::with_grenades(set);
    let log = said
        .into_iter()
        .zip(weapons::SLOTS)
        .map(|(s, slot)| match s {
            Some(Ok(l)) => l,
            Some(Err(e)) => format!("NO GLYPH {e}"),
            None if slot.grenade => format!("{}: drawn in code", slot.label),
            None => format!("{}: not in the maps", slot.label),
        })
        .collect();
    (set, log)
}

// -------------------------------------------------------------------- test

fn line_of(f: &font::Font<'_>, unit: Option<u16>) -> Canvas {
    let mut s = String::from("Hold \u{e102} to pick up ");
    if let Some(u) = unit {
        s.push(char::from_u32(u32::from(u)).unwrap());
    }
    let b = text(f, &s, true);
    let mut c = Canvas::new(b.width as usize + 4, b.height as usize);
    c.bitmap(2, 0, &b);
    c
}

#[test]
#[ignore = "needs the discs (H1_ISO, halo2.iso beside it)"]
fn glyph_preview_sheet() {
    let bytes = conduit("conduit-16");
    let f = font::Font::parse(&bytes).unwrap();
    let dir = out_dir();
    let (set, log) = draw_weapons();
    std::fs::write(dir.join("log-v2.txt"), log.join("\n")).unwrap();
    // The font as the `glyphs` kit serves it: every slot's glyph by its own unit.
    let patched = set.patch(&bytes).unwrap();
    let fp = font::Font::parse(&patched).unwrap();
    for (slot, s) in weapons::SLOTS.iter().enumerate() {
        if set.get(slot).is_some() {
            assert!(weapons::has_glyph(&fp, weapons::unit(slot)), "{}", s.label);
        }
    }

    for (slot, s) in weapons::SLOTS.iter().enumerate() {
        let Some(g) = set.get(slot) else { continue };
        let name = s.label.replace(' ', "-");
        let g = local(g);
        let mut rgba = vec![255u8; g.w * g.h * 4];
        for (p, &a) in rgba.chunks_mut(4).zip(&g.a) {
            p[3] = (u32::from(a) * 255 / 15) as u8;
        }
        write_rgba(&dir.join(format!("glyph-v2-{name}.png")), g.w, g.h, &rgba);
    }

    let cell = |g: Option<Glyph>, name: &str| {
        let l = label(&f, name);
        let gw = g.as_ref().map_or(0, |g| g.w);
        let mut c = Canvas::new(gw.max(l.w) + 8, RETAIL_MAX_H + 4 + l.h);
        if let Some(g) = &g {
            c.glyph(4, 2, g);
        }
        c.canvas(4, RETAIL_MAX_H + 4, &l);
        c
    };
    let short = |s: &str| s.replace("assault rifle", "AR");
    let retail: Vec<Canvas> = weapons::SLOTS
        .iter()
        .zip(RETAIL)
        .map(|(s, r)| cell(r.map(|u| retail_glyph(&f, u)), &short(s.label)))
        .collect();
    let ours: Vec<Canvas> = weapons::SLOTS
        .iter()
        .enumerate()
        .map(|(i, s)| cell(set.get(i).map(local), &short(s.label)))
        .collect();
    let lines: Vec<Canvas> = (0..weapons::SLOTS.len())
        .filter(|&i| set.get(i).is_some())
        .map(|i| {
            let (a, b) = (line_of(&f, RETAIL[i]), line_of(&fp, Some(weapons::unit(i))));
            let mut c = Canvas::new(a.w.max(b.w) + 12, a.h + b.h + 6);
            c.canvas(0, 0, &a);
            c.canvas(0, a.h + 2, &b);
            c
        })
        .collect();

    let block = |k: usize| {
        let max_w = 1800;
        let titles = [
            "retail Halo 2 weapon glyphs (no retail equivalent: blank)",
            "Halo 1 weapons, from their models and markers (grenades drawn in code)",
            "pickup line: retail glyph (top) / ours, through the patched font (bottom)",
        ];
        let bands = [flow(&retail, max_w / k, 4), flow(&ours, max_w / k, 4), flow(&lines, max_w / k, 4)];
        let mut parts = vec![];
        for (t, b) in titles.iter().zip(&bands) {
            parts.push(label(&f, t).scaled(k));
            parts.push(b.scaled(k));
        }
        stack(&parts, 6 * k)
    };
    let (one, four) = (block(1), block(4));
    let all = stack(&[label(&f, "1x").scaled(2), one, label(&f, "4x").scaled(2), four], 16);
    write_rgba(&dir.join("sheet-v2.png"), all.w, all.h, &all.px);
}
