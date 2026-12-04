//! Preview, not shipping: Halo 2-style weapon glyphs derived at import time
//! from Halo 1's own weapon models. `#[ignore]`d; writes to `$GLYPH_OUT`
//! (default `$RUSH_KEEP/glyph-preview`), nothing is committed.
//!
//! ```text
//! cargo xtask test -p h1-assets --disc -E 'test(glyph_preview_sheet)'
//! ```
//!
//! Halo 2's weapon glyphs (conduit-16, U+E112..U+E12B) are one-colour white
//! bitmaps, flush to their bounding box (width = advance, x offset 0), top at
//! 19 px above the baseline, 18..23 px tall, drawn with 3-bit alpha levels
//! (0, 3, 4, 7, 8, 11, 12, 15 of 15): a 7 fill, a 11 one-pixel outline and
//! interior line work, 15 for the brightest lines. The barrel points right.
//! Here the model is rendered side-on into a depth, part and normal buffer
//! at 8x, and the same layers are built from it: fill from the silhouette,
//! outline from its inner edge, interior lines from depth, part and normal
//! discontinuities, then area-averaged to the final size and snapped to
//! those alpha levels.

use h1_assets::models::h1::Model;
use h1_assets::models::mode::world_transforms;
use h1map::{Group, H1Map, TagRef};
use std::io::Cursor;
use std::path::{Path, PathBuf};

const SS: usize = 8;
const LEVELS: [u8; 8] = [0, 3, 4, 7, 8, 11, 12, 15];
const BG: [u8; 3] = [32, 32, 38];
/// Retail glyph top above the baseline, and tallest retail glyph.
const RETAIL_TOP: i64 = 19;
const RETAIL_MAX_H: usize = 23;
/// Width the retail battle rifle (the assault rifle's role) has.
const TARGET_H: f32 = 22.0;
const MAX_W: f32 = 100.0;

#[derive(Clone, Copy)]
enum Scale {
    Fixed(f32),
    Fit,
}

/// Models whose long axis is not x or y: (long, up).
fn axes_of(label: &str) -> Option<(usize, usize)> {
    (label == "flamethrower").then_some((2, 0))
}

/// (label, tag, group, retail glyph that plays this weapon's part)
const TARGETS: &[(&str, &str, &[u8; 4], Option<u16>)] = &[
    ("assault rifle", "weapons\\assault rifle\\assault rifle", b"weap", Some(0xe112)),
    ("pistol", "weapons\\pistol\\pistol", b"weap", Some(0xe11a)),
    ("sniper rifle", "weapons\\sniper rifle\\sniper rifle", b"weap", Some(0xe123)),
    ("shotgun", "weapons\\shotgun\\shotgun", b"weap", Some(0xe121)),
    ("rocket launcher", "weapons\\rocket launcher\\rocket launcher", b"weap", Some(0xe120)),
    ("plasma pistol", "weapons\\plasma pistol\\plasma pistol", b"weap", Some(0xe11e)),
    ("plasma rifle", "weapons\\plasma rifle\\plasma rifle", b"weap", Some(0xe115)),
    ("needler", "weapons\\needler\\needler", b"weap", Some(0xe11b)),
    ("flamethrower", "weapons\\flamethrower\\flamethrower", b"weap", None),
    ("fuel rod gun", "weapons\\fuel rod gun\\fuel rod", b"weap", None),
    ("energy sword", "weapons\\energy sword\\energy sword", b"weap", Some(0xe11f)),
    ("frag grenade", "weapons\\frag grenade\\frag grenade", b"eqip", Some(0xe113)),
    ("plasma grenade", "weapons\\plasma grenade\\plasma grenade", b"eqip", Some(0xe11d)),
    ("plasma cannon (CE)", "weapons\\plasma_cannon\\plasma_cannon", b"weap", None),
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

// ----------------------------------------------------------------- loading

struct Tri {
    p: [[f32; 3]; 3],
    n: [[f32; 3]; 3],
    id: u32,
}

struct Weapon {
    label: &'static str,
    from: String,
    tris: Vec<Tri>,
    /// Marker name, model-space position.
    markers: Vec<(String, [f32; 3])>,
}

fn collect(m: &Model) -> Vec<Tri> {
    let mut geos = vec![];
    for r in &m.regions {
        let Some(p) = r.permutations.iter().find(|p| !p.name.contains("hidden")).or(r.permutations.first())
        else {
            continue;
        };
        if let Some(&g) = p.lods.iter().rev().find(|&&g| g >= 0) {
            if !geos.contains(&g) {
                geos.push(g);
            }
        }
    }
    let mut tris = vec![];
    let mut id = 0;
    for g in geos {
        for part in &m.geometries[g as usize].parts {
            id += 1;
            let s = &part.strip;
            for i in 0..s.len().saturating_sub(2) {
                let t = if i % 2 == 0 { [s[i], s[i + 1], s[i + 2]] } else { [s[i + 1], s[i], s[i + 2]] };
                if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || t.iter().any(|&k| k as usize >= part.vertices.len()) {
                    continue;
                }
                let v = |k: u16| &part.vertices[k as usize];
                tris.push(Tri {
                    p: [v(t[0]).position, v(t[1]).position, v(t[2]).position],
                    n: [v(t[0]).normal, v(t[1]).normal, v(t[2]).normal],
                    id,
                });
            }
        }
    }
    tris
}

fn load_from(m: &H1Map, found: &mut Vec<Option<Weapon>>, from: &str) {
    for (slot, (label, name, group, _)) in TARGETS.iter().enumerate() {
        if found[slot].is_some() {
            continue;
        }
        let Some(tag) = m.find(Group::new(group), name) else { continue };
        let Ok(b) = m.tag_data(tag) else { continue };
        let Some(r) = TagRef::read(b, 0x28) else { continue };
        let Ok(mt) = m.tag(r.id) else { continue };
        let model = match Model::read(m, mt.data_address) {
            Ok(model) => model,
            Err(e) => {
                note(&format!("{label}: {}: {e}", mt.name));
                continue;
            }
        };
        let world = world_transforms(
            &model.nodes.iter().map(|n| (n.parent, n.rotation, n.translation)).collect::<Vec<_>>(),
        );
        let mut markers = vec![];
        for mk in &model.markers {
            if let Some(i) = mk.instances.first() {
                let (rot, pos) = world.get(i.node.max(0) as usize).copied().unwrap_or(([[0.0; 3]; 3], [0.0; 3]));
                let t = i.translation;
                markers.push((
                    mk.name.clone(),
                    std::array::from_fn(|r| pos[r] + (0..3).map(|k| rot[r][k] * t[k]).sum::<f32>()),
                ));
            }
        }
        found[slot] = Some(Weapon { label, from: format!("{from}: {}", mt.name), tris: collect(&model), markers });
    }
}

fn load_weapons() -> Vec<Option<Weapon>> {
    let mut found: Vec<Option<Weapon>> = TARGETS.iter().map(|_| None).collect();
    let mut iso = xiso_at(&h1_iso());
    let d = h1map::disc::Disc::open(&mut iso).unwrap();
    for e in d.maps.clone() {
        if found.iter().take(13).all(|f| f.is_some()) {
            break;
        }
        let m = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
        load_from(&m, &mut found, h1map::disc::map_stem(&e));
    }
    if let Some(keep) = std::env::var_os("RUSH_KEEP") {
        let dir = PathBuf::from(keep).join("halo1-ce/maps");
        for n in ["dangercanyon", "infinity"] {
            if found.iter().all(|f| f.is_some()) {
                break;
            }
            match H1Map::open_ce(dir.join(format!("{n}.map")), &dir) {
                Ok(m) => load_from(&m, &mut found, &format!("CE {n}")),
                Err(e) => note(&format!("CE {n}: {e}")),
            }
        }
    }
    found
}

// ------------------------------------------------------------------ raster

fn dilate(src: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    // Chebyshev dilation, two box passes with prefix sums.
    let pass = |src: &[u32], len: usize, lines: usize, stride_i: usize, stride_l: usize| {
        let mut out = vec![0u32; src.len()];
        for l in 0..lines {
            let mut pre = vec![0u32; len + 1];
            for i in 0..len {
                pre[i + 1] = pre[i] + src[l * stride_l + i * stride_i];
            }
            for i in 0..len {
                let (a, b) = (i.saturating_sub(r), (i + r + 1).min(len));
                out[l * stride_l + i * stride_i] = pre[b] - pre[a];
            }
        }
        out
    };
    let a: Vec<u32> = src.iter().map(|&b| b as u32).collect();
    let a = pass(&a, w, h, 1, w);
    let a = pass(&a, h, w, w, 1);
    a.into_iter().map(|v| v > 0).collect()
}

struct Shot {
    w: usize,
    h: usize,
    mask: Vec<bool>,
    outline: Vec<bool>,
    crease: Vec<bool>,
    depth_edge: Vec<bool>,
}

struct View {
    /// Pixel size of the glyph.
    w: usize,
    h: usize,
    log: String,
}

/// Side-on orthographic view: up is model z, the longer of x and y runs
/// across, barrel to the right (marker `fire`/`primary trigger` beyond the
/// grip's `right hand`, else the +long end).
fn shoot(wp: &Weapon, scale: Scale, flip_up: bool, axes: Option<(usize, usize)>) -> (Shot, View) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for t in &wp.tris {
        for p in &t.p {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
    }
    let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let (long, up) = axes.unwrap_or((if ext[0] >= ext[1] { 0 } else { 1 }, 2));
    let depth_axis = 3 - long - up;
    let mark = |n: &str| wp.markers.iter().find(|m| m.0 == n).map(|m| m.1[long]);
    let centre = (lo[long] + hi[long]) / 2.0;
    let sign = match (mark("fire").or(mark("primary trigger")), mark("right hand")) {
        (Some(f), Some(g)) => (f - g).signum(),
        (Some(f), None) => (f - centre).signum(),
        (None, Some(g)) => (centre - g).signum(),
        _ => 1.0,
    };
    let sign = if sign == 0.0 { 1.0 } else { sign };
    let up_sign = if flip_up { -1.0 } else { 1.0 };
    let mut uvec = [0.0f32; 3];
    uvec[long] = sign;
    let mut vvec = [0.0f32; 3];
    vvec[up] = up_sign;
    let wvec = [
        uvec[1] * vvec[2] - uvec[2] * vvec[1],
        uvec[2] * vvec[0] - uvec[0] * vvec[2],
        uvec[0] * vvec[1] - uvec[1] * vvec[0],
    ];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (eu, ev) = (ext[long], ext[up]);
    let ppu = match scale {
        Scale::Fixed(p) => p,
        // Retail glyphs are about 22 px tall and at most 100 wide.
        Scale::Fit => (TARGET_H / ev).min(MAX_W / eu),
    };
    let w = (eu * ppu).round().max(2.0) as usize;
    let h = (ev * ppu).round().max(2.0) as usize;
    let (gw, gh) = (w * SS, h * SS);
    let (umin, umax) = if sign > 0.0 { (lo[long], hi[long]) } else { (-hi[long], -lo[long]) };
    let (vmin, vmax) = if up_sign > 0.0 { (lo[up], hi[up]) } else { (-hi[up], -lo[up]) };
    let (kx, ky) = (gw as f32 / (umax - umin), gh as f32 / (vmax - vmin));
    let proj = |p: [f32; 3]| ((dot(p, uvec) - umin) * kx, (vmax - dot(p, vvec)) * ky, dot(p, wvec));

    let mut depth = vec![f32::MIN; gw * gh];
    let mut id = vec![0u32; gw * gh];
    let mut nrm = vec![[0.0f32; 3]; gw * gh];
    for t in &wp.tris {
        let a = proj(t.p[0]);
        let b = proj(t.p[1]);
        let c = proj(t.p[2]);
        let area = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
        if area.abs() < 1e-6 {
            continue;
        }
        let x0 = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
        let x1 = (a.0.max(b.0).max(c.0).ceil() as usize).min(gw - 1);
        let y0 = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
        let y1 = (a.1.max(b.1).max(c.1).ceil() as usize).min(gh - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((b.0 - px) * (c.1 - py) - (c.0 - px) * (b.1 - py)) / area;
                let w1 = ((c.0 - px) * (a.1 - py) - (a.0 - px) * (c.1 - py)) / area;
                let w2 = 1.0 - w0 - w1;
                let e = -1e-4;
                if w0 < e || w1 < e || w2 < e {
                    continue;
                }
                let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
                let i = y * gw + x;
                if z > depth[i] {
                    depth[i] = z;
                    id[i] = t.id;
                    let n: [f32; 3] = std::array::from_fn(|k| w0 * t.n[0][k] + w1 * t.n[1][k] + w2 * t.n[2][k]);
                    let mut n = [dot(n, uvec), dot(n, vvec), dot(n, wvec)];
                    if n[2] < 0.0 {
                        n = [-n[0], -n[1], -n[2]];
                    }
                    let l = dot(n, n).sqrt().max(1e-6);
                    nrm[i] = [n[0] / l, n[1] / l, n[2] / l];
                }
            }
        }
    }
    let mask: Vec<bool> = depth.iter().map(|&d| d > f32::MIN).collect();
    let extmax = ext[0].max(ext[1]).max(ext[2]);
    let tz = 0.012 * extmax;
    let mut crease = vec![false; gw * gh];
    let mut depth_edge = vec![false; gw * gh];
    for y in 0..gh - 1 {
        for x in 0..gw - 1 {
            let i = y * gw + x;
            if !mask[i] {
                continue;
            }
            for j in [i + 1, i + gw] {
                if !mask[j] {
                    continue;
                }
                let dz = (depth[i] - depth[j]).abs();
                let near = if depth[i] > depth[j] { i } else { j };
                if dz > tz {
                    depth_edge[near] = true;
                } else if id[i] != id[j] && dz > tz * 0.25 {
                    crease[near] = true;
                } else if dot(nrm[i], nrm[j]) < 0.6 {
                    crease[i] = true;
                }
            }
        }
    }
    let inner = dilate(&mask.iter().map(|m| !m).collect::<Vec<_>>(), gw, gh, SS - 1);
    let outline: Vec<bool> = mask.iter().zip(&inner).map(|(&m, &n)| m && n).collect();
    let crease = dilate(&crease, gw, gh, SS / 2 - 1);
    let depth_edge = dilate(&depth_edge, gw, gh, SS / 2 - 1);
    let log = format!(
        "{} [{}] ext {:.3} {:.3} {:.3}, long axis {long} sign {sign}, depth axis {depth_axis}, markers {:?}",
        wp.label,
        wp.from,
        ext[0],
        ext[1],
        ext[2],
        wp.markers.iter().map(|m| format!("{}@{:.2}", m.0, m.1[long])).collect::<Vec<_>>()
    );
    (Shot { w: gw, h: gh, mask, outline, crease, depth_edge }, View { w, h, log })
}

/// Area-average the layers to the final size and snap to the retail alpha
/// levels.
fn glyph_of(s: &Shot, v: &View) -> Glyph {
    let mut a = vec![0u8; v.w * v.h];
    let n = (SS * SS) as f32;
    for gy in 0..v.h {
        for gx in 0..v.w {
            let (mut fill, mut out, mut cr, mut de) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in 0..SS {
                for x in 0..SS {
                    let i = (gy * SS + y) * s.w + gx * SS + x;
                    fill += s.mask[i] as u8 as f32;
                    out += s.outline[i] as u8 as f32;
                    cr += (s.crease[i] && s.mask[i]) as u8 as f32;
                    de += (s.depth_edge[i] && s.mask[i]) as u8 as f32;
                }
            }
            let boost = |c: f32| (c / n * 1.6).min(1.0);
            let alpha = (7.0 * fill / n)
                .max(11.0 * boost(out))
                .max(11.0 * boost(cr))
                .max(15.0 * boost(de));
            a[gy * v.w + gx] = *LEVELS.iter().min_by_key(|&&l| ((l as f32 - alpha).abs() * 100.0) as i32).unwrap();
        }
    }
    Glyph { w: v.w, h: v.h, a }
}

// -------------------------------------------------------------------- test

fn pickup_line(f: &font::Font<'_>, with: Option<&Glyph>, retail: Option<u16>) -> Canvas {
    let retail_unit = retail.unwrap_or(0xe112);
    let prefix = "Hold \u{e102} to pick up ";
    let full: Vec<u16> = format!("{prefix}{}", char::from_u32(retail_unit as u32).unwrap()).encode_utf16().collect();
    let lay = font::layout(f, &full).unwrap();
    let last = *lay.glyphs.last().unwrap();
    match with {
        None => {
            let full = if retail.is_some() { full } else { prefix.encode_utf16().collect() };
            let b = font::render(f, &full, font::RenderOptions { glyph_colors: true, ..Default::default() }).unwrap();
            let mut c = Canvas::new(b.width as usize + 4, b.height as usize);
            c.bitmap(2, 0, &b);
            c
        }
        Some(g) => {
            let pre = text(f, prefix, true);
            let w = last.x as usize + g.w + 4;
            let mut c = Canvas::new(w.max(pre.width as usize + 4), lay.height as usize);
            c.bitmap(2, 0, &pre);
            c.glyph(2 + last.x, last.y, g);
            c
        }
    }
}

#[test]
#[ignore = "needs the discs (H1_ISO, halo2.iso beside it)"]
fn glyph_preview_sheet() {
    let bytes = conduit("conduit-16");
    let f = font::Font::parse(&bytes).unwrap();
    let dir = out_dir();
    let weapons = load_weapons();

    let flips: Vec<usize> = std::env::var("GLYPH_FLIP_UP")
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default();
    let mut log = String::new();
    let mut mine: Vec<Option<Glyph>> = vec![];
    for (slot, w) in weapons.iter().enumerate() {
        let Some(w) = w else {
            log += &format!("{}: not found\n", TARGETS[slot].0);
            mine.push(None);
            continue;
        };
        let (shot, view) = shoot(w, Scale::Fit, flips.contains(&slot), axes_of(w.label));
        log += &format!("{}; glyph {}x{}\n", view.log, view.w, view.h);
        let g = glyph_of(&shot, &view);
        let name = TARGETS[slot].0.replace([' ', '(', ')'], "-");
        let mut rgba = vec![255u8; g.w * g.h * 4];
        for (p, &a) in rgba.chunks_mut(4).zip(&g.a) {
            p[3] = (a as u32 * 255 / 15) as u8;
        }
        write_rgba(&dir.join(format!("glyph-{name}.png")), g.w, g.h, &rgba);
        let mut big = Canvas::new(g.w * 8 + 16, g.h * 8 + 16);
        let mut tmp = Canvas::new(g.w + 2, g.h + 2);
        tmp.glyph(1, 1, &g);
        big = tmp.scaled(8).tap(big);
        write_rgba(&dir.join(format!("glyph-{name}-8x.png")), big.w, big.h, &big.px);
        mine.push(Some(g));
    }
    std::fs::write(dir.join("log.txt"), log).unwrap();

    // Cells.
    let cell = |g: Option<&Glyph>, name: &str| {
        let l = label(&f, name);
        let gw = g.map_or(0, |g| g.w);
        let mut c = Canvas::new(gw.max(l.w) + 8, RETAIL_MAX_H + 4 + l.h);
        if let Some(g) = g {
            c.glyph(4, 2, g);
        }
        c.canvas(4, RETAIL_MAX_H + 4, &l);
        c
    };
    let short = |s: &str| s.replace("assault rifle", "AR").replace(" (CE)", "");
    let retail: Vec<Canvas> = TARGETS
        .iter()
        .map(|t| cell(t.3.map(|u| retail_glyph(&f, u)).as_ref(), &short(t.0)))
        .collect();
    let ours: Vec<Canvas> = TARGETS.iter().zip(&mine).map(|(t, g)| cell(g.as_ref(), &short(t.0))).collect();
    let lines: Vec<Canvas> = TARGETS
        .iter()
        .zip(&mine)
        .filter_map(|(t, g)| {
            let g = g.as_ref()?;
            let (a, b) = (pickup_line(&f, None, t.3), pickup_line(&f, Some(g), t.3));
            let mut c = Canvas::new(a.w.max(b.w) + 12, a.h + b.h + 6);
            c.canvas(0, 0, &a);
            c.canvas(0, a.h + 2, &b);
            Some(c)
        })
        .collect();

    let block = |k: usize| {
        let max_w = 1800;
        let titles = ["retail Halo 2 weapon glyphs (no retail equivalent: blank)", "Halo 1 weapons, derived from their models", "pickup line: retail glyph (top) / ours (bottom)"];
        let bands = [flow(&retail, max_w / k, 4), flow(&ours, max_w / k, 4), flow(&lines, max_w / k, 4)];
        let mut parts = vec![];
        for (t, b) in titles.iter().zip(&bands) {
            parts.push(label(&f, t).scaled(k));
            parts.push(b.scaled(k));
        }
        stack(&parts, 6 * k)
    };
    let (one, four) = (block(1), block(4));
    for (n, c) in [("sheet-1x", &one), ("sheet-4x", &four)] {
        write_rgba(&dir.join(format!("{n}.png")), c.w, c.h, &c.px);
    }
    let all = stack(&[label(&f, "1x").scaled(2), one, label(&f, "4x").scaled(2), four], 16);
    write_rgba(&dir.join("sheet.png"), all.w, all.h, &all.px);
}

trait Tap {
    fn tap(self, base: Canvas) -> Canvas;
}
impl Tap for Canvas {
    /// `self` centred on `base`.
    fn tap(self, mut base: Canvas) -> Canvas {
        let (x, y) = ((base.w.saturating_sub(self.w)) / 2, (base.h.saturating_sub(self.h)) / 2);
        base.canvas(x, y, &self);
        base
    }
}
