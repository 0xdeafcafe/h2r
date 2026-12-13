//! Map Review's offline dark-area checks: floors the level's lightmap
//! leaves dark, and starting locations that stand on them.
//!
//! The light is the map's own lightmap as shipped in the cache: each
//! structure BSP's first lightmap group (`geometry::select_group`), its
//! `P8` pages through their palettes (`scene::lightmap_page`), read at
//! each floor point's lightmap coordinates. Nothing is baked and no game
//! runs. Not measured: dynamic lights, object and sky lighting, fog,
//! exposure and our own relight bakes (`<data>/lightmaps`). A finding
//! states the measured luminance beside the level's median; it does not
//! claim a player cannot see.
//!
//! Bounded: at most [`MAX_SAMPLES`] floor points, spread by area; each
//! referenced page is decoded once and kept as one luminance byte a texel.

use std::collections::{BTreeMap, HashMap};

use map::TagId;
use scenario_edit::MapSource;
use scenario_edit::geometry::{self, LightmapRef, LitWorld, Vec3};

/// The least upward part of a normal a player stands on (as the geometry
/// checks' `WALKABLE`).
const WALKABLE: f32 = 0.6;
/// The least area of a floor triangle that is sampled, square world units.
const MIN_AREA: f32 = 1e-5;
/// Floor samples per square world unit, before [`MAX_SAMPLES`] thins them.
const DENSITY: f32 = 4.0;
/// The most floor points sampled over the whole level.
const MAX_SAMPLES: usize = 50_000;
/// Dark-area cells: this wide in x and y, world units (about 6 m).
const CELL: f32 = 2.0;
/// And this tall, so floors of different storeys stay apart.
const STOREY: f32 = 1.0;
/// A cell needs this many samples before it can be called dark.
const MIN_CELL_SAMPLES: usize = 3;
/// A dark patch smaller than this is not reported, square world units.
const MIN_PATCH: f32 = 4.0;
/// Dark: luminance (0 to 1) under this …
const ABS_DARK: f32 = 0.06;
/// … and under this share of the level's median floor luminance.
const REL_DARK: f32 = 0.25;
/// A start's floor is looked for from this far over it …
const LIFT: f32 = 0.25;
/// … down to this far under it.
const DROP: f32 = 2.0;
/// A start is measured at its foot and at six points this far around it.
const FOOT_RING: f32 = 0.5;
/// A dark patch farther than this from every start is said to be possibly
/// out of play.
const NEAR_START: f32 = 30.0;
/// The most dark patches listed one by one.
const MAX_PATCHES: usize = 8;
/// The most starting locations measured.
const MAX_STARTS: usize = 512;
/// The cell of the floor index for start lookups, world units.
const INDEX_CELL: f32 = 2.0;

/// One problem, before it becomes a [`super::Finding`].
#[derive(Clone, Debug, PartialEq)]
struct Issue {
    kind: &'static str,
    message: String,
    at: Option<Vec3>,
}

/// One lightmapped floor triangle and the page that lights it (an index
/// into the decoded pages).
#[derive(Clone, Debug)]
struct Floor {
    p: [Vec3; 3],
    uv: [[f32; 2]; 3],
    page: usize,
    area: f32,
}

/// A lightmap page as luminance, one byte a texel (0 to 255).
#[derive(Clone, Debug)]
struct Luma {
    width: usize,
    height: usize,
    texels: Vec<u8>,
}

impl Luma {
    fn decode_page(width: u32, height: u32, rgba: &[u8]) -> Self {
        let texels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| luminance(p[0], p[1], p[2]))
            .collect();
        Self {
            width: width as usize,
            height: height as usize,
            texels,
        }
    }

    /// The texel at `uv` (nearest, clamped to the page), 0 to 1. Nearest,
    /// not filtered: a filter would bleed the black padding between charts
    /// into their edges.
    fn at(&self, uv: [f32; 2]) -> Option<f32> {
        if self.width == 0 || self.height == 0 || !uv[0].is_finite() || !uv[1].is_finite() {
            return None;
        }
        let x = ((uv[0].clamp(0.0, 1.0) * self.width as f32) as usize).min(self.width - 1);
        let y = ((uv[1].clamp(0.0, 1.0) * self.height as f32) as usize).min(self.height - 1);
        self.texels
            .get(y * self.width + x)
            .map(|&t| f32::from(t) / 255.0)
    }
}

/// Rec. 709 luma of a palette colour, rounded to a byte.
fn luminance(r: u8, g: u8, b: u8) -> u8 {
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)).round() as u8
}

/// Measure the dark floors of the map at `source` and whether `starts`
/// (their index in the starting locations block, and where each is) stand
/// on them. Reads the map's structure and lightmaps from `source` (the
/// saved map: unsaved BSP edits are not in it). An error when the map has
/// no lightmap to measure.
pub(super) fn scan(
    source: &MapSource,
    starts: &[(usize, [f32; 3])],
) -> Result<Vec<super::Finding>, String> {
    let mut map = source
        .open()
        .map_err(|e| format!("the map did not open: {e}"))?;
    let mut raw = geometry::RawFiles::open(source)
        .map_err(|e| format!("the map's resources did not open: {e}"))?;
    let lit = geometry::world_parts_lit(&mut map, &mut raw)
        .map_err(|e| format!("the structure did not read: {e}"))?;
    let mut issues = unlit_bsps(&lit);
    let (floors, keys) = floors(&lit);
    if floors.is_empty() {
        let why: Vec<String> = lit
            .bsps
            .iter()
            .enumerate()
            .map(|(i, b)| format!("BSP {i}: {}", b.lighting.name()))
            .collect();
        return Err(if why.is_empty() {
            "the map has no structure BSP to measure".to_string()
        } else {
            format!("no lightmapped floor to measure ({})", why.join(", "))
        });
    }
    let (pages, failed) = decode_pages(&mut map, source, &lit, &keys);
    if failed > 0 {
        issues.push(Issue {
            kind: "lighting",
            message: format!(
                "{failed} of {} lightmap pages did not decode: the floors they light were not measured",
                keys.len()
            ),
            at: None,
        });
    }
    issues.extend(assess(&floors, &pages, starts)?);
    Ok(issues
        .into_iter()
        .map(|i| super::Finding::warning(i.kind, i.message, i.at))
        .collect())
}

/// A "lighting" issue for each BSP the lightmap does not light: its
/// floors are not measured.
fn unlit_bsps(lit: &LitWorld) -> Vec<Issue> {
    lit.bsps
        .iter()
        .enumerate()
        .filter(|(_, b)| b.lighting != geometry::BspLighting::Lightmapped)
        .map(|(i, b)| Issue {
            kind: "lighting",
            message: format!(
                "BSP {i} has {}: its floors were not measured for dark areas",
                b.lighting.name()
            ),
            at: None,
        })
        .collect()
}

/// The lightmapped, walkable, opaque triangles of the world, and the
/// pages they name (a floor's `page` indexes this list).
fn floors(lit: &LitWorld) -> (Vec<Floor>, Vec<LightmapRef>) {
    let mut keys: Vec<LightmapRef> = Vec::new();
    let mut index: HashMap<LightmapRef, usize> = HashMap::new();
    let mut out = Vec::new();
    for part in &lit.parts {
        let Some(r) = part.lightmap else { continue };
        if part.transparent || part.lightmap_uvs.len() != part.positions.len() {
            continue;
        }
        let normals = part.normals.len() == part.positions.len();
        for t in &part.tris {
            let [a, b, c] = (*t).map(|i| i as usize);
            let (Some(&pa), Some(&pb), Some(&pc)) = (
                part.positions.get(a),
                part.positions.get(b),
                part.positions.get(c),
            ) else {
                continue;
            };
            let n = cross(sub(pb, pa), sub(pc, pa));
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let area = 0.5 * len;
            if area.is_nan() || area <= MIN_AREA {
                continue;
            }
            // Which way is up: the vertex normals when the part has them
            // (its winding is the renderer's business), else the winding.
            let up = if normals {
                (part.normals[a][2] + part.normals[b][2] + part.normals[c][2]) / 3.0
            } else {
                n[2] / len
            };
            if up < WALKABLE {
                continue;
            }
            let page = *index.entry(r).or_insert_with(|| {
                keys.push(r);
                keys.len() - 1
            });
            out.push(Floor {
                p: [pa, pb, pc],
                uv: [
                    part.lightmap_uvs[a],
                    part.lightmap_uvs[b],
                    part.lightmap_uvs[c],
                ],
                page,
                area,
            });
        }
    }
    (out, keys)
}

/// Each named page as luminance (`None` where it did not decode), and how
/// many did not.
fn decode_pages<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    source: &MapSource,
    lit: &LitWorld,
    keys: &[LightmapRef],
) -> (Vec<Option<Luma>>, usize) {
    let mut files = scenario_edit::scene::resource_files(source);
    let mut bitmaps: HashMap<TagId, Option<Box<tags::Bitmap>>> = HashMap::new();
    let pages: Vec<Option<Luma>> = keys
        .iter()
        .map(|r| {
            let src = lit.lightmaps.get(r.pages)?;
            let bitmap = bitmaps
                .entry(src.bitmap)
                .or_insert_with(
                    || match tags::DecodedTag::read(map, src.bitmap).ok()?.data {
                        tags::TagData::Bitmap(b) => Some(b),
                        _ => None,
                    },
                )
                .as_ref()?;
            let image = bitmap.images.get(usize::from(r.page))?;
            let palette = src.palettes.get(usize::from(r.palette))?;
            let page = scenario_edit::scene::lightmap_page(image, palette, &mut files)?;
            Some(Luma::decode_page(page.width, page.height, &page.rgba))
        })
        .collect();
    let failed = pages.iter().filter(|p| p.is_none()).count();
    (pages, failed)
}

/// One measured floor point.
#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Vec3,
    luma: f32,
}

/// The dark patches of `floors` lit by `pages`, and the `starts` that
/// stand in the dark. An error when no floor point could be measured.
fn assess(
    floors: &[Floor],
    pages: &[Option<Luma>],
    starts: &[(usize, Vec3)],
) -> Result<Vec<Issue>, String> {
    let measured: Vec<&Floor> = floors
        .iter()
        .filter(|f| pages.get(f.page).is_some_and(Option::is_some))
        .collect();
    let total: f32 = measured.iter().map(|f| f.area).sum();
    if measured.is_empty() || total.is_nan() || total <= 0.0 {
        return Err("no lightmap page of the level's floors decoded".to_string());
    }
    let density = DENSITY.min(MAX_SAMPLES as f32 / total);
    let samples = sample(&measured, pages, density);
    if samples.is_empty() {
        return Err("no floor point could be measured".to_string());
    }
    let median = median(samples.iter().map(|s| s.luma).collect());
    let dark = ABS_DARK.min(REL_DARK * median);
    let mut out = Vec::new();
    if median < ABS_DARK {
        out.push(Issue {
            kind: "dark",
            message: format!(
                "the level's floors are dark overall: median lightmap luminance {median:.3} (dark is under {ABS_DARK})"
            ),
            at: None,
        });
    }
    out.extend(patches(&samples, 1.0 / density, dark, median, starts));
    out.extend(dark_starts(&measured, pages, starts, dark, median));
    Ok(out)
}

/// Points spread over `floors` by area, `density` to a square unit, each
/// with its lightmap luminance. Deterministic: the same map gives the same
/// points.
fn sample(floors: &[&Floor], pages: &[Option<Luma>], density: f32) -> Vec<Sample> {
    // The R2 sequence: well spread in the unit square, folded into the
    // triangle.
    const A1: f32 = 0.754_877_7;
    const A2: f32 = 0.569_840_3;
    let mut out = Vec::new();
    let mut carry = 0.0f32;
    let mut k = 0u32;
    for f in floors {
        let Some(Some(page)) = pages.get(f.page) else {
            continue;
        };
        let want = f.area * density + carry;
        let n = want.floor();
        carry = want - n;
        for _ in 0..n as usize {
            k = k.wrapping_add(1);
            let (mut u, mut v) = ((0.5 + A1 * k as f32).fract(), (0.5 + A2 * k as f32).fract());
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let w = [1.0 - u - v, u, v];
            if let Some(luma) = page.at(mix2(&f.uv, w)) {
                out.push(Sample {
                    at: mix3(&f.p, w),
                    luma,
                });
            }
            if out.len() >= MAX_SAMPLES {
                return out;
            }
        }
    }
    out
}

type CellKey = (i32, i32, i32);

fn cell_of(p: Vec3) -> CellKey {
    (
        (p[0] / CELL).floor() as i32,
        (p[1] / CELL).floor() as i32,
        (p[2] / STOREY).floor() as i32,
    )
}

/// The connected dark cells of `samples` (each standing for `weight`
/// square units), largest first, as "dark" issues. Patches under
/// [`MIN_PATCH`] are dropped; past [`MAX_PATCHES`] one issue counts the
/// rest.
fn patches(
    samples: &[Sample],
    weight: f32,
    dark: f32,
    median: f32,
    starts: &[(usize, Vec3)],
) -> Vec<Issue> {
    let mut cells: BTreeMap<CellKey, Vec<usize>> = BTreeMap::new();
    for (i, s) in samples.iter().enumerate() {
        cells.entry(cell_of(s.at)).or_default().push(i);
    }
    let is_dark = |ids: &Vec<usize>| {
        ids.len() >= MIN_CELL_SAMPLES
            && ids.iter().map(|&i| samples[i].luma).sum::<f32>() / (ids.len() as f32) < dark
    };
    let dark_cells: BTreeMap<CellKey, &Vec<usize>> = cells
        .iter()
        .filter(|(_, ids)| is_dark(ids))
        .map(|(k, v)| (*k, v))
        .collect();
    // Connected components, cells touching by face, edge or corner.
    let mut seen: std::collections::BTreeSet<CellKey> = Default::default();
    let mut found: Vec<(f32, f32, Vec3, Option<(usize, f32)>)> = Vec::new();
    for &start in dark_cells.keys() {
        if !seen.insert(start) {
            continue;
        }
        let mut stack = vec![start];
        let mut members: Vec<usize> = Vec::new();
        while let Some(c) = stack.pop() {
            members.extend(dark_cells[&c].iter().copied());
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let n = (c.0 + dx, c.1 + dy, c.2 + dz);
                        if dark_cells.contains_key(&n) && seen.insert(n) {
                            stack.push(n);
                        }
                    }
                }
            }
        }
        let area = members.len() as f32 * weight;
        if area < MIN_PATCH {
            continue;
        }
        let count = members.len() as f32;
        let luma = members.iter().map(|&i| samples[i].luma).sum::<f32>() / count;
        let centre = members.iter().fold([0.0; 3], |a, &i| {
            let p = samples[i].at;
            [
                a[0] + p[0] / count,
                a[1] + p[1] / count,
                a[2] + p[2] / count,
            ]
        });
        // A real floor point: the member nearest the centre.
        let at = members
            .iter()
            .map(|&i| samples[i].at)
            .min_by(|a, b| dist(*a, centre).total_cmp(&dist(*b, centre)))
            .unwrap_or(centre);
        let nearest = starts
            .iter()
            .map(|&(i, p)| (i, dist(p, at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        found.push((area, luma, at, nearest));
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Issue> = found
        .iter()
        .take(MAX_PATCHES)
        .map(|&(area, luma, at, nearest)| {
            let near = match nearest {
                Some((i, d)) if d <= NEAR_START => format!("; {d:.0} units from start {i}"),
                Some((i, d)) => {
                    format!("; nearest start {i} is {d:.0} units away, it may be out of play")
                }
                None => String::new(),
            };
            Issue {
                kind: "dark",
                message: format!(
                    "dark floor of about {area:.0} square units: lightmap luminance {luma:.3}, level median {median:.3}{near}"
                ),
                at: Some(at),
            }
        })
        .collect();
    if found.len() > MAX_PATCHES {
        let rest = &found[MAX_PATCHES..];
        let area: f32 = rest.iter().map(|f| f.0).sum();
        out.push(Issue {
            kind: "dark",
            message: format!(
                "{} more dark floor patches not listed, about {area:.0} square units in all",
                rest.len()
            ),
            at: None,
        });
    }
    out
}

/// The `starts` whose floor (the highest lightmapped floor from [`LIFT`]
/// over to [`DROP`] under, at the foot and around it) is darker than
/// `dark`, and one issue naming the starts with no lightmapped floor.
fn dark_starts(
    floors: &[&Floor],
    pages: &[Option<Luma>],
    starts: &[(usize, Vec3)],
    dark: f32,
    median: f32,
) -> Vec<Issue> {
    if starts.is_empty() {
        return Vec::new();
    }
    let index = FloorIndex::new(floors);
    let mut out = Vec::new();
    let mut unmeasured = Vec::new();
    for &(i, p) in starts.iter().take(MAX_STARTS) {
        let foot = index.floor_under(floors, p);
        let ring = (0..6).map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 6.0;
            [p[0] + FOOT_RING * a.cos(), p[1] + FOOT_RING * a.sin(), p[2]]
        });
        let lumas: Vec<f32> = foot
            .into_iter()
            .chain(ring.filter_map(|q| index.floor_under(floors, q)))
            .filter_map(|(f, w)| pages.get(f.page)?.as_ref()?.at(mix2(&f.uv, w)))
            .collect();
        if lumas.is_empty() {
            unmeasured.push(i);
            continue;
        }
        let luma = lumas.iter().sum::<f32>() / lumas.len() as f32;
        if luma < dark {
            let at = foot.map(|(f, w)| mix3(&f.p, w)).unwrap_or(p);
            out.push(Issue {
                kind: "dark",
                message: format!(
                    "start {i} stands on dark floor: lightmap luminance {luma:.3}, level median {median:.3}"
                ),
                at: Some(at),
            });
        }
    }
    if starts.len() > MAX_STARTS {
        out.push(Issue {
            kind: "lighting",
            message: format!(
                "{} starts past the first {MAX_STARTS} were not measured",
                starts.len() - MAX_STARTS
            ),
            at: None,
        });
    }
    if !unmeasured.is_empty() {
        let listed: Vec<String> = unmeasured.iter().take(16).map(usize::to_string).collect();
        let more = if unmeasured.len() > 16 {
            format!(" and {} more", unmeasured.len() - 16)
        } else {
            String::new()
        };
        out.push(Issue {
            kind: "lighting",
            message: format!(
                "no lightmapped floor under start {}{more}: its light was not measured (it may stand on an object or an unlit BSP)",
                listed.join(", ")
            ),
            at: None,
        });
    }
    out
}

/// The floors by the x-y cells their bounds touch, for the starts' floor
/// lookups.
struct FloorIndex {
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl FloorIndex {
    fn new(floors: &[&Floor]) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let c = |v: f32| (v / INDEX_CELL).floor() as i32;
        for (i, f) in floors.iter().enumerate() {
            let (lo, hi) =
                f.p.iter()
                    .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
                        (
                            [lo[0].min(p[0]), lo[1].min(p[1])],
                            [hi[0].max(p[0]), hi[1].max(p[1])],
                        )
                    });
            // A huge triangle (a terrain sheet) is listed in at most this
            // many cells a side; past that it is not indexed.
            if c(hi[0]) - c(lo[0]) > 256 || c(hi[1]) - c(lo[1]) > 256 {
                continue;
            }
            for x in c(lo[0])..=c(hi[0]) {
                for y in c(lo[1])..=c(hi[1]) {
                    cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        Self { cells }
    }

    /// The highest floor whose surface at `p`'s x and y is from [`DROP`]
    /// under `p` to [`LIFT`] over it, with `p`'s barycentric weights in it.
    fn floor_under<'f>(&self, floors: &[&'f Floor], p: Vec3) -> Option<(&'f Floor, [f32; 3])> {
        let key = (
            (p[0] / INDEX_CELL).floor() as i32,
            (p[1] / INDEX_CELL).floor() as i32,
        );
        self.cells
            .get(&key)?
            .iter()
            .filter_map(|&i| {
                let f = floors[i];
                let w = barycentric_xy(&f.p, p)?;
                let z = mix3(&f.p, w)[2];
                (z <= p[2] + LIFT && z >= p[2] - DROP).then_some((f, w, z))
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(f, w, _)| (f, w))
    }
}

/// `p`'s barycentric weights in the triangle seen from above, when inside.
fn barycentric_xy(t: &[Vec3; 3], p: Vec3) -> Option<[f32; 3]> {
    let [a, b, c] = t;
    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if d.abs() < 1e-9 {
        return None;
    }
    let w0 = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / d;
    let w1 = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / d;
    let w2 = 1.0 - w0 - w1;
    const E: f32 = -1e-5;
    (w0 >= E && w1 >= E && w2 >= E).then_some([w0, w1, w2])
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

fn mix2(t: &[[f32; 2]; 3], w: [f32; 3]) -> [f32; 2] {
    [0, 1].map(|k| t[0][k] * w[0] + t[1][k] * w[1] + t[2][k] * w[2])
}

fn mix3(t: &[Vec3; 3], w: [f32; 3]) -> Vec3 {
    [0, 1, 2].map(|k| t[0][k] * w[0] + t[1][k] * w[1] + t[2][k] * w[2])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
