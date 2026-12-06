//! Halo 1's features over a Halo 2 disc structure (docs/rewrites/h1-physics.md,
//! slice 5): `sim_h1::structure::Structure` against the structure BSP's
//! own vector test, on sampled points. Ignored, disc-only (`H2_DISC`; the
//! projection table from `H2_XBE`, else `default.xbe` beside the disc).
//!
//! `cargo xtask test -p sim-h1 --disc -E 'test(h1_structure_disc)'`
//!
//! For each point of a grid over the structure, a ray straight down (the
//! BSP vector test, `Structure`'s `ray`) finds the floor. Then:
//!
//! | Query | Checked |
//! |---|---|
//! | gather (`0x171f10`) at the floor point raised by `r / 2` | finds features |
//! | test (`0x86720`) there | at least as deep as the floor's slab, `r - h`; the floor's own plane and depth for most points |
//! | sweep (`0x864c0`) down from `r + 0.5` above the floor | stops no later than the floor's slab; at it, on the floor's plane, for most points |
//!
//! A point the features cannot build (a named gap) is counted and printed.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

use map::{FourCC, Map};
use sim_collision::{Bsp, Consts, Fault, GuestRead, layout};
use sim_h1::features::Error;
use sim_h1::structure::Structure;
use sim_h1::world::World;

const MAPS: &[&str] = &["coagulation", "lockout", "zanzibar"];
const GRID: usize = 32;
const RADIUS: f32 = 0.25;
/// `sbsp +0x14`: the collision BSP block; its first element is the
/// BSP's eight `{count, pointer}` pairs (`0x40` bytes).
const SBSP_COLLISION: usize = 0x14;
/// The vertex block's pair in the BSP header, and a vertex's bytes.
const VERTICES: usize = 7;
const VERTEX_LEN: u32 = 16;

struct Payload {
    base: u32,
    bytes: Vec<u8>,
}

impl GuestRead for Payload {
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        let at = addr.checked_sub(self.base).ok_or(Fault { addr })? as usize;
        let src = self.bytes.get(at..at + dst.len()).ok_or(Fault { addr })?;
        dst.copy_from_slice(src);
        Ok(())
    }
}

fn disc() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("H2_DISC")?);
    p.exists().then_some(p)
}

/// The image's zero word and projection table (`layout::ZERO`,
/// `layout::PROJECTION`), the constants the BSP decoder takes.
fn consts(disc: &std::path::Path) -> Consts {
    let path = std::env::var_os("H2_XBE")
        .map(PathBuf::from)
        .unwrap_or_else(|| disc.with_file_name("default.xbe"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let x = xbe::Xbe::parse(&bytes).expect("the Halo 2 xbe");
    let zero = x.bytes_at(layout::ZERO, 4).expect("the zero word");
    let b = x.bytes_at(layout::PROJECTION, 36).expect("the projection table");
    Consts {
        zero: u32::from_le_bytes(zero.try_into().unwrap()),
        projection: std::array::from_fn(|row| {
            std::array::from_fn(|k| i16::from_le_bytes([b[6 * row + 2 * k], b[6 * row + 2 * k + 1]]))
        }),
    }
}

fn open(disc: &std::path::Path, name: &str) -> Map<BufReader<File>> {
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(disc).unwrap())).unwrap();
    let partition = iso.partition_offset();
    let want = format!("/maps/{name}.map");
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(&want))
        .unwrap_or_else(|| panic!("no {want} on the disc"));
    Map::from_region(
        BufReader::new(File::open(disc).unwrap()),
        partition + u64::from(e.sector) * xiso::SECTOR,
        u64::from(e.size),
    )
    .unwrap()
}

/// The map's first structure BSP's payload.
fn structure(map: &mut Map<BufReader<File>>) -> Payload {
    let sbsp = map.tags().iter().find(|t| t.group == FourCC(*b"sbsp")).expect("an sbsp").clone();
    let base = sbsp.location.expect("the sbsp's payload").address;
    Payload { base, bytes: map.read_tag_bytes(sbsp.id).unwrap() }
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[derive(Default)]
struct Tally {
    rays: usize,
    floors: usize,
    gathered: usize,
    test_deep_enough: usize,
    test_on_floor: usize,
    swept_in_time: usize,
    swept_on_floor: usize,
    gaps: BTreeMap<String, usize>,
}

impl Tally {
    fn gap(&mut self, e: Option<Error>) -> bool {
        match e {
            Some(e) => {
                *self.gaps.entry(e.to_string()).or_default() += 1;
                true
            }
            None => false,
        }
    }
}

fn run(name: &str, disc: &std::path::Path, consts: &Consts) -> Tally {
    let mut map = open(disc, name);
    let g = structure(&mut map);
    // The block pointer is an address in the structure's own memory (the
    // payload starts at `g.base`), not an offset into it.
    let collision = word(&g.bytes, SBSP_COLLISION + 4);
    let header = Bsp::read_header(&g, collision).expect("the BSP header");
    let bsp = Bsp::decode(&g, collision, header, consts).expect("the BSP decodes");
    let (count, at) = (header[2 * VERTICES], header[2 * VERTICES + 1]);
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for i in 0..count {
        let p = g.vec3(at + VERTEX_LEN * i).unwrap().map(f32::from_bits);
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    // Every material counts as dirt: the material table is not this
    // test's subject.
    let materials = vec![Some(0u16); 0x1_0000];
    let mut s = Structure::new(&bsp, &g, g.base, &[], &materials, (lo, hi));
    let mut t = Tally::default();
    let r = f64::from(RADIUS);
    for i in 0..GRID {
        for j in 0..GRID {
            let f = |k: usize, n: usize| lo[k] + (hi[k] - lo[k]) * ((n as f32 + 0.5) / GRID as f32);
            let origin = [f(0, i), f(1, j), hi[2] + 1.0];
            t.rays += 1;
            let hit = s.ray(origin, [0.0, 0.0, lo[2] - hi[2] - 2.0]);
            if t.gap(s.take_error()) {
                continue;
            }
            let Some(hit) = hit else { continue };
            let n = hit.surface.normal;
            if n[2] < 0.5 {
                continue;
            }
            t.floors += 1;
            let height = |p: [f32; 3]| {
                (f64::from(n[0]) * f64::from(p[0]) + f64::from(n[1]) * f64::from(p[1]))
                    + f64::from(n[2]) * f64::from(p[2])
                    - f64::from(hit.surface.d)
            };
            let up = |k: f32| -> [f32; 3] { std::array::from_fn(|a| hit.point[a] + n[a] * k) };

            // Inside the floor's slab.
            let p = up(RADIUS / 2.0);
            let any = s.gather(p, RADIUS);
            if t.gap(s.take_error()) || !any {
                continue;
            }
            t.gathered += 1;
            let Some(c) = s.test(p) else { continue };
            let slab = r - height(p);
            if f64::from(c.depth) >= slab - 1e-3 {
                t.test_deep_enough += 1;
            }
            if c.surface.normal == n && (f64::from(c.depth) - slab).abs() < 1e-4 {
                t.test_on_floor += 1;
            }

            // Down onto it.
            let q = up(RADIUS);
            if !s.gather(q, RADIUS) || t.gap(s.take_error()) {
                continue;
            }
            let start = [q[0], q[1], q[2] + 0.5];
            let at = s.sweep(start, [0.0, 0.0, -1.0]);
            // The floor's slab is met where the centre is `r` above it.
            let expect = (height(start) - r) / f64::from(n[2]);
            if let Some(h) = at {
                if f64::from(h.t) <= expect + 1e-3 {
                    t.swept_in_time += 1;
                }
                if h.surface.normal == n && (f64::from(h.t) - expect).abs() < 1e-3 {
                    t.swept_on_floor += 1;
                }
            }
        }
    }
    t
}

#[test]
#[ignore = "needs the Halo 2 disc (H2_DISC)"]
fn h1_structure_disc_features_agree_with_the_bsp() {
    let Some(disc) = disc() else {
        eprintln!("H2_DISC not set: skipped");
        return;
    };
    let consts = consts(&disc);
    for name in MAPS {
        let t = run(name, &disc, &consts);
        eprintln!(
            "{name}: {} rays, {} floors, {} gathered; test deep enough {}, on the floor {}; \
             sweep in time {}, on the floor {}; gaps {:?}",
            t.rays,
            t.floors,
            t.gathered,
            t.test_deep_enough,
            t.test_on_floor,
            t.swept_in_time,
            t.swept_on_floor,
            t.gaps
        );
        assert!(t.floors > GRID * GRID / 4, "{name}: few floors under the grid");
        let share = |n: usize| n as f64 / t.gathered as f64;
        assert!(share(t.gathered) > 0.0 && t.gathered * 10 >= t.floors * 9, "{name}: features built at too few floors");
        assert_eq!(t.test_deep_enough, t.gathered, "{name}: a test shallower than the floor's slab");
        assert!(share(t.test_on_floor) >= 0.9, "{name}: the floor answers the test at too few points");
        assert!(share(t.swept_in_time) >= 0.99, "{name}: a sweep passed the floor");
        assert!(share(t.swept_on_floor) >= 0.9, "{name}: the sweep stops on the floor at too few points");
    }
}
