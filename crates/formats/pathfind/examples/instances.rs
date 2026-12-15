//! Facts for designing AI pathfinding around instanced geometry.
//!   instances <map name or .map path> [x,y ...]
//! Per structure BSP: instance placements (collision, walkable area), the
//! retail instance refs (when the BSP has pathfinding), generated sectors
//! covered by an instance, and generated two-sided links walled by one.
#[path = "common/disc.rs"]
mod disc;
use anyhow::{Context, Result, bail};
use pathfind::generate::{Options, generate, is_walkable, surface_normal};
use pathfind::geom::{V3, centroid, contains_xy, cross, dot, newell, sub};
use std::collections::BTreeMap;
use tags::geometry::TagView;
use tags::pathfinding::{PathfindingData, RefTarget};
use tags::structure::{InstancedGeometryDefinition, InstancedGeometryInstance};

// cos 45 degrees to four places, as the walkable test has always used it.
#[allow(clippy::approx_constant)]
const WALKABLE_Z: f32 = 0.7071;
const TOP: usize = 40;

struct Placement {
    index: usize,
    definition: usize,
    position: V3,
    scale: f32,
    min: V3,
    max: V3,
    surfaces: usize,
    walkable: usize,
    area: f32,
    tris: Vec<[V3; 3]>,
}

impl Placement {
    fn has_geometry(&self) -> bool {
        self.surfaces > 0
    }
    fn inside_xy(&self, x: f32, y: f32) -> bool {
        self.has_geometry()
            && x >= self.min[0]
            && x <= self.max[0]
            && y >= self.min[1]
            && y <= self.max[1]
    }
    fn xy_distance(&self, x: f32, y: f32) -> f32 {
        let dx = (self.min[0] - x).max(x - self.max[0]).max(0.0);
        let dy = (self.min[1] - y).max(y - self.max[1]).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }
    fn aabb(&self) -> String {
        if !self.has_geometry() {
            return "none".into();
        }
        format!(
            "[{:.1},{:.1},{:.1} .. {:.1},{:.1},{:.1}]",
            self.min[0], self.min[1], self.min[2], self.max[0], self.max[1], self.max[2]
        )
    }
    fn row(&self) -> String {
        format!(
            "{:>4} def {:>3} pos ({:.1},{:.1},{:.1}) scale {:.2} aabb {} surf {} walk {} area {:.1}",
            self.index,
            self.definition,
            self.position[0],
            self.position[1],
            self.position[2],
            self.scale,
            self.aabb(),
            self.surfaces,
            self.walkable,
            self.area
        )
    }
    /// Whether a world segment may touch this placement's triangles.
    fn near_segment(&self, a: V3, b: V3) -> bool {
        self.has_geometry()
            && (0..3).all(|k| a[k].max(b[k]) >= self.min[k] && a[k].min(b[k]) <= self.max[k])
    }
}

/// Moller-Trumbore on the segment `a..b`.
fn segment_hits(a: V3, b: V3, t: &[V3; 3]) -> bool {
    let dir = sub(b, a);
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return false;
    }
    let inv = 1.0 / det;
    let s = sub(a, t[0]);
    let u = dot(s, p) * inv;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return false;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return false;
    }
    let along = dot(e2, q) * inv;
    (0.0..=1.0).contains(&along)
}

fn read_placements(bytes: &[u8], base: u32) -> Result<(Vec<Placement>, usize)> {
    let view = TagView::new(bytes, base);
    let definitions = tags::structure::instance_definitions(&view)?;
    let placements = InstancedGeometryInstance::placements(&view, definitions.len())?;
    let mut local: Vec<Option<Vec<(V3, Vec<V3>)>>> = vec![None; definitions.len()];
    let mut out = Vec::new();
    for (index, p) in placements.iter().enumerate() {
        let d = p.definition as usize;
        if local[d].is_none() {
            let bsp = InstancedGeometryDefinition::collision(&view, definitions[d])?;
            let surfaces = (0..bsp.surfaces.len())
                .filter_map(|s| {
                    let n = surface_normal(&bsp, s)?;
                    let ring: Vec<V3> = bsp
                        .surface_ring(s)
                        .into_iter()
                        .filter_map(|v| bsp.vertices.get(v).map(|v| v.point))
                        .collect();
                    Some((n, ring))
                })
                .collect();
            local[d] = Some(surfaces);
        }
        let mut pl = Placement {
            index,
            definition: d,
            position: p.position,
            scale: p.scale,
            min: [f32::MAX; 3],
            max: [f32::MIN; 3],
            surfaces: 0,
            walkable: 0,
            area: 0.0,
            tris: Vec::new(),
        };
        for (n, ring) in local[d].iter().flatten() {
            if ring.len() < 3 {
                continue;
            }
            let world: Vec<V3> = ring.iter().map(|&q| p.transform(q)).collect();
            let wn = p.rotate(*n);
            let len = dot(wn, wn).sqrt().max(1e-9);
            pl.surfaces += 1;
            for v in &world {
                for k in 0..3 {
                    pl.min[k] = pl.min[k].min(v[k]);
                    pl.max[k] = pl.max[k].max(v[k]);
                }
            }
            if wn[2] / len >= WALKABLE_Z {
                pl.walkable += 1;
                let nw = newell(&world);
                pl.area += dot(nw, nw).sqrt() * 0.5;
            }
            for i in 1..world.len() - 1 {
                pl.tris.push([world[0], world[i], world[i + 1]]);
            }
        }
        out.push(pl);
    }
    Ok((out, definitions.len()))
}

fn flag_histogram(flags: impl Iterator<Item = u16>) -> String {
    let mut h: BTreeMap<u16, usize> = BTreeMap::new();
    for f in flags {
        *h.entry(f).or_default() += 1;
    }
    if h.is_empty() {
        return "none".into();
    }
    h.iter()
        .map(|(f, n)| format!("{f:04x}:{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn retail(pf: &PathfindingData, placements: &[Placement], bsp_refs: &[tags::pathfinding::Ref]) {
    let sectors = pf.sectors.len();
    println!(
        "retail pathfinding: {} sectors, {} links, {} instance refs ({} placements)",
        sectors,
        pf.links.len(),
        pf.instance_refs.len(),
        placements.len()
    );
    let centroid_of = |s: usize| {
        let poly = pf.sector_polygon(s)?;
        let pts: Vec<V3> = poly
            .iter()
            .filter_map(|&v| pf.vertices.get(v).copied())
            .collect();
        (!pts.is_empty()).then(|| centroid(&pts))
    };
    let (mut none, mut named, mut other) = (0, 0, 0);
    let (mut inside, mut checked, mut no_ring) = (0, 0, 0);
    let mut by_instance = vec![false; sectors];
    println!("instance refs: placement ref lo hi | sector flags | centroid in aabb");
    for (i, &r) in pf.instance_refs.iter().enumerate() {
        let (lo, hi) = (r as u16, (r >> 16) as u16);
        let mut note = String::new();
        if lo == 0xffff {
            none += 1;
        } else if usize::from(lo) < sectors {
            named += 1;
            by_instance[usize::from(lo)] = true;
            let flags = pf.sectors[usize::from(lo)].flags;
            match (centroid_of(usize::from(lo)), placements.get(i)) {
                (Some(c), Some(p)) if p.has_geometry() => {
                    checked += 1;
                    let inb = (0..3).all(|k| c[k] >= p.min[k] && c[k] <= p.max[k]);
                    inside += usize::from(inb);
                    note = format!("flags {flags:04x} | centroid {}", if inb { "in" } else { "out" });
                }
                (Some(_), _) => note = format!("flags {flags:04x} | placement has no geometry"),
                (None, _) => {
                    no_ring += 1;
                    note = format!("flags {flags:04x} | no ring");
                }
            }
        } else {
            other += 1;
        }
        println!("{i:>5} {lo:04x} {hi:04x} | {note}");
    }
    println!(
        "first u16 (low half of the u32): 0xffff {none}, < sectors {named}, other {other}; of named, centroid inside placement aabb {inside}/{checked} ({:.3}), no sector ring {no_ring}",
        if checked > 0 { inside as f32 / checked as f32 } else { 0.0 }
    );
    let mut by_refs = vec![false; sectors];
    for r in bsp_refs {
        if let RefTarget::Sector(s) = r.target()
            && let Some(f) = by_refs.get_mut(s as usize)
        {
            *f = true;
        }
    }
    let group = |pick: &dyn Fn(usize) -> bool| {
        let v: Vec<u16> = (0..sectors)
            .filter(|&s| pick(s))
            .map(|s| pf.sectors[s].flags)
            .collect();
        format!("{:>6} sectors, flags {}", v.len(), flag_histogram(v.into_iter()))
    };
    println!("sectors named by instance refs: {}", group(&|s| by_instance[s]));
    println!("sectors named by structure refs: {}", group(&|s| by_refs[s]));
    println!(
        "sectors named by neither:        {}",
        group(&|s| !by_instance[s] && !by_refs[s])
    );
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(name) = args.next() else {
        bail!("usage: instances <map name or .map path> [x,y ...]");
    };
    let name = std::path::Path::new(&name)
        .file_stem()
        .and_then(|s| s.to_str())
        .context("bad map name")?
        .to_string();
    let points: Vec<(f32, f32)> = args
        .map(|a| {
            let (x, y) = a.split_once(',').context("point must be x,y")?;
            Ok((x.trim().parse()?, y.trim().parse()?))
        })
        .collect::<Result<_>>()?;

    let opts = Options::default();
    let mut map = disc::open_map(&name)?;
    let n = disc::scenario_bsps(&mut map)?.len();
    for bi in 0..n {
        let (bsp, pf, bytes, base) = disc::load_bsp(&mut map, bi)?;
        let (placements, defs) = read_placements(&bytes, base)?;
        println!("== {name} bsp {bi}");
        let with_geo = placements.iter().filter(|p| p.has_geometry()).count();
        let surf: usize = placements.iter().map(|p| p.surfaces).sum();
        let walk: usize = placements.iter().map(|p| p.walkable).sum();
        let area: f32 = placements.iter().map(|p| p.area).sum();
        println!(
            "instances: {} definitions, {} placements ({} with collision), {} surfaces, {} walkable, walkable area {:.1}",
            defs,
            placements.len(),
            with_geo,
            surf,
            walk,
            area
        );
        let mut top: Vec<&Placement> = placements.iter().collect();
        top.sort_by(|a, b| b.area.total_cmp(&a.area));
        println!("top {TOP} placements by walkable area:");
        for p in top.iter().take(TOP) {
            println!("{}", p.row());
        }

        if let Some(pf) = &pf {
            retail(pf, &placements, &pf.refs);
        } else {
            println!("retail pathfinding: none");
        }

        // Generated data.
        let view = TagView::new(&bytes, base);
        let root = view.at(0, 0x148)?;
        let checksum = u32::from_le_bytes(root[8..12].try_into().unwrap());
        let g = generate(&bsp, placements.len(), checksum, &opts)
            .map_err(anyhow::Error::msg)
            .context("generate")?;
        let covered_by = |c: V3| -> Option<usize> {
            placements
                .iter()
                .find(|p| p.inside_xy(c[0], c[1]) && c[2] < p.max[2])
                .map(|p| p.index)
        };
        let sector_centroid = |s: usize| -> Option<V3> {
            let poly = g.sector_polygon(s)?;
            let pts: Vec<V3> = poly
                .iter()
                .filter_map(|&v| g.vertices.get(v).copied())
                .collect();
            (!pts.is_empty()).then(|| centroid(&pts))
        };
        let covered: Vec<Option<usize>> = (0..g.sectors.len())
            .map(|s| sector_centroid(s).and_then(covered_by))
            .collect();
        let n_cov = covered.iter().flatten().count();

        let walled: Vec<Option<bool>> = g
            .links
            .iter()
            .map(|l| {
                if l.left_sector == 0xffff || l.right_sector == 0xffff {
                    return None;
                }
                let (a, b) = (*g.vertices.get(usize::from(l.vertex1))?, *g.vertices.get(usize::from(l.vertex2))?);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let len = (dx * dx + dy * dy).sqrt();
                if len < 1e-6 {
                    return Some(false);
                }
                let (px, py) = (-dy / len * 0.15, dx / len * 0.15);
                let (mx, my) = ((a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5);
                let z = a[2].max(b[2]);
                Some([0.25, 0.5].iter().any(|h| {
                    let s0 = [mx - px, my - py, z + h];
                    let s1 = [mx + px, my + py, z + h];
                    placements
                        .iter()
                        .filter(|p| p.near_segment(s0, s1))
                        .any(|p| p.tris.iter().any(|t| segment_hits(s0, s1, t)))
                }))
            })
            .collect();
        let two_sided = walled.iter().flatten().count();
        let n_walled = walled.iter().flatten().filter(|&&w| w).count();
        println!(
            "generated: {} sectors, {} links ({} two-sided); covered sectors {}/{}; walled two-sided links {}/{}",
            g.sectors.len(),
            g.links.len(),
            two_sided,
            n_cov,
            g.sectors.len(),
            n_walled,
            two_sided
        );

        for &(x, y) in &points {
            println!("-- point ({x},{y})");
            let mut near: Vec<&Placement> = placements
                .iter()
                .filter(|p| p.has_geometry() && p.xy_distance(x, y) <= 3.0)
                .collect();
            near.sort_by_key(|p| p.index);
            println!("placements within 3 wu: {}", near.len());
            for p in near {
                println!("{}", p.row());
            }
            let mut best: Option<(f32, usize, u32)> = None;
            for s in 0..bsp.surfaces.len() {
                if !is_walkable(&bsp, s, &opts) {
                    continue;
                }
                let ring: Vec<V3> = bsp
                    .surface_ring(s)
                    .into_iter()
                    .filter_map(|v| bsp.vertices.get(v).map(|v| v.point))
                    .collect();
                if !contains_xy(&ring, x, y) {
                    continue;
                }
                let Some(n) = surface_normal(&bsp, s) else { continue };
                let Some(a) = ring.first() else { continue };
                if n[2].abs() < 1e-6 {
                    continue;
                }
                let z = a[2] - (n[0] * (x - a[0]) + n[1] * (y - a[1])) / n[2];
                let Some(r) = g.refs.get(s).copied() else { continue };
                let RefTarget::Sector(sector) = r.target() else { continue };
                if best.is_none_or(|b| z > b.0) {
                    best = Some((z, s, sector));
                }
            }
            match best {
                None => println!("sector under point: none"),
                Some((z, surface, sector)) => {
                    let sector = sector as usize;
                    let cov = covered.get(sector).copied().flatten();
                    let ring = g.sector_ring(sector).unwrap_or_default();
                    let sided = ring.iter().filter(|&&l| walled[l].is_some()).count();
                    let w = ring.iter().filter(|&&l| walled[l] == Some(true)).count();
                    println!(
                        "sector under point: {sector} (surface {surface}, z {z:.2}), covered {}, links {} ({} two-sided, {} walled)",
                        match cov {
                            Some(i) => format!("by placement {i}"),
                            None => "no".into(),
                        },
                        ring.len(),
                        sided,
                        w
                    );
                }
            }
        }
    }
    Ok(())
}
