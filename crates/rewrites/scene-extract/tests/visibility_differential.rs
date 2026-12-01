//! The Rust visibility (`scene_extract::visibility`) against the lifted
//! guest producers, over the disc's own structure BSPs
//! (docs/rewrites/native-render/world/native-visibility.md, "The
//! differential").
//!
//! The oracle runs the lifted gather on the IR interpreter: the main
//! view's caller `0x0003f2c0` (the view frustum `0x000441b0`, then the
//! gather `0x001320f0`: the setup `0x00132b80`, the reset `0x001348e0`, the
//! mode's producer and the object gather `0x00132220`) over memory holding
//! the XBE image and one structure BSP tag of a map at its own address.
//! The projection is the lifted `0x0002fd90` over the camera record, so the
//! lens the guest floods with is the one Rust reads from `0x004b9e14`.
//!
//! Needs the disc: `H2_XBE` and `H2_DISC` (`cargo xtask test --disc`).
//! `H2_VIS_MAPS` (a substring of the map path), `H2_VIS_CAMERAS` (cameras
//! a structure) and `H2_VIS_SEED` narrow or move the run.

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

use guest_layout::memory::{GuestMemory, MemFault};
use ir::interp::{Cpu, Memory};
use lifted::code::{Original, step};
use lifted::image::{Image, Rng};
use map::{FourCC, Map};
use scene_extract::GuestRead;
use scene_extract::layout::camera::{RENDER_CAMERA, read as read_camera};
use scene_extract::visibility::frusta::{self, WindowFrusta};
use scene_extract::visibility::guest::{self, ViewInputs};
use scene_extract::visibility::{GameSections, GraphCache};

static REPORT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

macro_rules! say {
    ($($a:tt)*) => {{
        let line = format!($($a)*);
        eprintln!("{line}");
        let mut r = REPORT.lock().unwrap();
        r.push_str(&line);
        r.push('\n');
    }};
}

const EXIT: u32 = 0xffff_fffc;
const PROJECTION: u32 = 0x004b_9e14;
const VIEW_CLUSTER: u32 = 0x004b_9ee4;
const COLLISION_BSP: u32 = 0x004e_033c;
const STRUCTURE: u32 = 0x004e_0348;
const BSP_INDEX: u32 = 0x0046_86c4;
const WIDESCREEN: u32 = 0x0048_5ac2;
const OPEN_PORTALS: u32 = 0x004f_93a4;
const VIS: u32 = 0x0054_7f88;
const STACK: u32 = 0x00e0_0000;
const SCRATCH: u32 = 0x0100_0000;

/// The image's flat RAM, one structure tag above it, and a journal of every
/// byte written so a case can be undone.
struct World {
    ram: Vec<u8>,
    tag_base: u32,
    tag: Vec<u8>,
    journal: Vec<(u32, u8)>,
}

impl World {
    fn slot(&self, a: u32) -> Option<(bool, usize)> {
        if (a as usize) < self.ram.len() {
            Some((false, a as usize))
        } else if a >= self.tag_base && ((a - self.tag_base) as usize) < self.tag.len() {
            Some((true, (a - self.tag_base) as usize))
        } else {
            None
        }
    }
    fn byte(&self, a: u32) -> Option<u8> {
        self.slot(a).map(|(t, i)| if t { self.tag[i] } else { self.ram[i] })
    }
    fn put(&mut self, a: u32, v: u8) -> bool {
        let Some((t, i)) = self.slot(a) else { return false };
        let cell = if t { &mut self.tag[i] } else { &mut self.ram[i] };
        self.journal.push((a, *cell));
        *cell = v;
        true
    }
    fn mark(&self) -> usize {
        self.journal.len()
    }
    fn rollback(&mut self, mark: usize) {
        while self.journal.len() > mark {
            let (a, v) = self.journal.pop().unwrap();
            let (t, i) = self.slot(a).unwrap();
            if t { self.tag[i] = v } else { self.ram[i] = v }
        }
    }
    fn w32(&mut self, a: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            assert!(self.put(a + i as u32, b), "write {a:#x}");
        }
    }
    fn w16(&mut self, a: u32, v: u16) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            assert!(self.put(a + i as u32, b), "write {a:#x}");
        }
    }
    fn w8(&mut self, a: u32, v: u8) {
        assert!(self.put(a, v), "write {a:#x}");
    }
    fn wf(&mut self, a: u32, v: f32) {
        self.w32(a, v.to_bits());
    }
    fn r32(&self, a: u32) -> u32 {
        GuestRead::read_u32(self, a).unwrap_or_else(|| panic!("read {a:#x}"))
    }
    fn r16(&self, a: u32) -> u16 {
        u16::from_le_bytes([self.byte(a).unwrap(), self.byte(a + 1).unwrap()])
    }
    fn rf(&self, a: u32) -> f32 {
        f32::from_bits(self.r32(a))
    }
}

impl Memory for World {
    fn read(&mut self, a: u32, buf: &mut [u8]) -> Result<(), ir::interp::MemFault> {
        for (i, b) in buf.iter_mut().enumerate() {
            let at = a.wrapping_add(i as u32);
            *b = self.byte(at).ok_or(ir::interp::MemFault { addr: at, write: false })?;
        }
        Ok(())
    }
    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), ir::interp::MemFault> {
        for (i, &b) in data.iter().enumerate() {
            let at = a.wrapping_add(i as u32);
            if !self.put(at, b) {
                return Err(ir::interp::MemFault { addr: at, write: true });
            }
        }
        Ok(())
    }
}

impl GuestRead for World {
    fn read_u32(&self, a: u32) -> Option<u32> {
        let mut v = [0u8; 4];
        for (i, b) in v.iter_mut().enumerate() {
            *b = self.byte(a.wrapping_add(i as u32))?;
        }
        Some(u32::from_le_bytes(v))
    }
}

impl GuestMemory for World {
    fn read(&self, a: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        for (i, b) in buf.iter_mut().enumerate() {
            let at = a.wrapping_add(i as u32);
            *b = self.byte(at).ok_or(MemFault { addr: at, len: 1, write: false })?;
        }
        Ok(())
    }
    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), MemFault> {
        for (i, &b) in data.iter().enumerate() {
            let at = a.wrapping_add(i as u32);
            if !self.put(at, b) {
                return Err(MemFault { addr: at, len: 1, write: true });
            }
        }
        Ok(())
    }
}

fn cpu() -> Cpu {
    let mut c = Cpu::default();
    c.mxcsr = 0x1f80;
    c.x87.control = 0x027f;
    c.gpr[4] = STACK;
    c
}

/// Calls `entry` with `stack` words pushed (first is the lowest) and the
/// harness exit as its return address; runs until it returns.
fn call(code: &mut Original, w: &mut World, c: &mut Cpu, entry: u32, stack: &[u32]) -> Result<u64, String> {
    for &word in stack.iter().rev() {
        c.gpr[4] -= 4;
        w.w32(c.gpr[4], word);
    }
    c.gpr[4] -= 4;
    w.w32(c.gpr[4], EXIT);
    c.eip = entry;
    let mut recent = [0u32; 48];
    for n in 0..20_000_000u64 {
        recent[(n % 48) as usize] = c.eip;
        if c.eip == EXIT {
            return Ok(n);
        }
        let at = c.eip;
        if let Err(e) = step(code, c, w) {
            return Err(format!("at {at:#x}: {e}"));
        }
    }
    let mut tail: Vec<u32> = recent.to_vec();
    tail.sort_unstable();
    tail.dedup();
    Err(format!("step limit at {:#x}, recent {:x?}", c.eip, tail))
}

/// The memory the gather reads that a running game has set: the active
/// structure, the collision BSP, the visibility struct's buffers and
/// lists, the portal bits, and empty cluster object references.
fn install(w: &mut World, root: u32, closed: &[u32]) {
    w.w32(STRUCTURE, root);
    let bsp = w.r32(root + 0x18);
    w.w32(COLLISION_BSP, bsp);
    w.w16(BSP_INDEX, 0);
    // The portal bits: every portal open but `closed`.
    let portals = w.r32(root + 0x5c);
    let bits = SCRATCH + 0x20_0000;
    for i in 0..portals.div_ceil(32) {
        w.w32(bits + 4 * i, u32::MAX);
    }
    for &p in closed {
        let word = bits + 4 * (p / 32);
        w.w32(word, w.r32(word) & !(1 << (p % 32)));
    }
    w.w32(OPEN_PORTALS, bits);
    // The visibility struct: its region buffer and four lists.
    w.w32(VIS, SCRATCH);
    for (i, at) in [0xc, 0x10, 0x14, 0x18].into_iter().enumerate() {
        let list = SCRATCH + 0x10_0000 + 0x100 * i as u32;
        w.w32(VIS + at, list);
        w.w32(list, 0x100);
        for (k, off) in [8u32, 0xc, 0x10, 0x14].into_iter().enumerate() {
            w.w32(list + off, SCRATCH + 0x11_0000 + 0x1000 * (4 * i as u32 + k as u32));
        }
    }
    // Cluster object references: no objects.
    let clusters = w.r32(root + 0x9c);
    let heads = SCRATCH + 0x30_0000;
    for c in 0..clusters.max(1) {
        w.w32(heads + 4 * c, u32::MAX);
        w.w32(heads + 4 * c + 0x4000, u32::MAX);
    }
    let pool = SCRATCH + 0x31_0000;
    // The third partition the gather walks (`0x0013244a`), the objects' pool
    // and their render-state pool: empty.
    let third = SCRATCH + 0x32_0000;
    for c in 0..clusters.max(1) {
        w.w32(third + 4 * c, u32::MAX);
    }
    w.w32(0x004e_0310, third);
    for (at, stride, base) in [(0x004e_0314u32, 12u32, SCRATCH + 0x33_0000), (0x004e_0300, 12, SCRATCH + 0x34_0000), (0x004e_030c, 0x110, SCRATCH + 0x35_0000)] {
        w.w32(at, base);
        w.w32(base + 0x24, stride);
        w.w32(base + 0x38, 0);
        w.w32(base + 0x44, base + 0x800);
    }
    for (heads_at, pool_at, h, p) in [(0x004d_e2e0, 0x004d_e2e4, heads, pool), (0x004d_e2d4, 0x004d_e2d8, heads + 0x4000, pool + 0x100)] {
        w.w32(heads_at, h);
        w.w32(pool_at, p);
        w.w32(p + 0x24, 12);
        w.w32(p + 0x38, 0);
        w.w32(p + 0x44, p + 0x800);
    }
}

struct Case {
    position: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    fov: f32,
    viewport: [i16; 4],
    widescreen: bool,
}

fn put_camera(w: &mut World, k: &Case) {
    let at = RENDER_CAMERA;
    for i in 0..3 {
        w.wf(at + 4 * i as u32, k.position[i]);
        w.wf(at + 0xc + 4 * i as u32, k.forward[i]);
        w.wf(at + 0x18 + 4 * i as u32, k.up[i]);
    }
    w.wf(at + 0x28, k.fov);
    for (i, v) in k.viewport.into_iter().enumerate() {
        w.w16(at + 0x30 + 2 * i as u32, v as u16);
    }
    w.wf(at + 0x40, 0.0625);
    w.wf(at + 0x44, 2000.0);
    w.w8(WIDESCREEN, u8::from(k.widescreen));
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Random cameras around the structure's portals: either side, near and
/// far from the plane, looking at a portal or anywhere.
fn cases(graph: &scene_extract::visibility::graph::PortalGraph, rng: &mut Rng, n: usize) -> Vec<Case> {
    let mut out = Vec::new();
    if graph.portals.is_empty() {
        return out;
    }
    let unit = |rng: &mut Rng| -> f32 { rng.u32() as f32 / u32::MAX as f32 * 2.0 - 1.0 };
    let centroid = |p: &scene_extract::visibility::graph::Portal| -> [f32; 3] {
        let n = p.vertices.len().max(1) as f32;
        let mut c = [0.0f32; 3];
        for v in &p.vertices {
            for i in 0..3 {
                c[i] += v[i] / n;
            }
        }
        c
    };
    while out.len() < n {
        let p = &graph.portals[rng.below(graph.portals.len() as u32) as usize];
        let c = centroid(p);
        let side = if rng.below(2) == 0 { 1.0 } else { -1.0 };
        let dist = [0.02f32, 0.2, 0.7, 2.0, 6.0, 15.0][rng.below(6) as usize];
        let jitter = [0.0f32, 0.3, 2.0][rng.below(3) as usize];
        let position = [
            c[0] + p.plane[0] * side * dist + unit(rng) * jitter,
            c[1] + p.plane[1] * side * dist + unit(rng) * jitter,
            c[2] + p.plane[2] * side * dist + unit(rng) * jitter,
        ];
        let forward = if rng.below(3) != 0 {
            let q = &graph.portals[rng.below(graph.portals.len() as u32) as usize];
            let t = if rng.below(2) == 0 { c } else { centroid(q) };
            let wob = [0.0f32, 0.05, 0.4][rng.below(3) as usize];
            norm([t[0] - position[0] + unit(rng) * wob * 3.0, t[1] - position[1] + unit(rng) * wob * 3.0, t[2] - position[2] + unit(rng) * wob * 3.0])
        } else {
            norm([unit(rng), unit(rng), unit(rng) * 0.4])
        };
        if !forward.iter().all(|v| v.is_finite()) {
            continue;
        }
        let mut up = [0.0, 0.0, 1.0];
        if rng.below(5) == 0 {
            let r = norm(cross(forward, [unit(rng), unit(rng), unit(rng)]));
            up = cross(r, forward);
        }
        if !norm(cross(forward, up)).iter().all(|v| v.is_finite()) || cross(forward, up).iter().map(|v| v * v).sum::<f32>() < 1e-4 {
            continue;
        }
        let wide = rng.below(2) == 0;
        out.push(Case {
            position,
            forward,
            up,
            fov: [0.9f32, 1.2217305, 1.5][rng.below(3) as usize],
            viewport: if wide { [0, 0, 720, 1280] } else { [0, 0, 480, 640] },
            widescreen: wide && rng.below(2) == 0,
        });
    }
    out
}

fn region_clusters(w: &World) -> Vec<u16> {
    let buf = w.r32(VIS);
    let count = w.r16(buf + 0xa6c);
    (0..u32::from(count)).map(|i| w.r16(buf + 0xa6e + 0x1a * i)).collect()
}

fn for_each_structure(mut visit: impl FnMut(&str, u32, Vec<u8>)) {
    let disc = std::env::var_os("H2_DISC").map(PathBuf::from).expect("H2_DISC");
    let only = std::env::var("H2_VIS_MAPS").ok();
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc).unwrap())).unwrap();
    let part = iso.partition_offset();
    let mut entries = iso.entries().unwrap();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    for file in entries {
        let path = file.path.to_ascii_lowercase();
        if file.is_dir || !path.starts_with("/maps/") || !path.ends_with(".map") {
            continue;
        }
        if only.as_ref().is_some_and(|s| !path.contains(s.as_str())) {
            continue;
        }
        let Ok(mut map) = Map::from_region(
            BufReader::new(File::open(&disc).unwrap()),
            part + u64::from(file.sector) * xiso::SECTOR,
            u64::from(file.size),
        ) else {
            continue;
        };
        let tags: Vec<_> = map
            .tags()
            .iter()
            .filter(|t| t.group == FourCC(*b"sbsp"))
            .filter_map(|t| Some((t.id, t.location?)))
            .collect();
        for (id, loc) in tags {
            let bytes = map.read_tag_bytes(id).unwrap();
            visit(&path, loc.address, bytes);
        }
    }
}

/// The flood's context in the stale stack frame the producer left: the
/// structure, its collision BSP and a frustum record in the region buffer
/// are its first three words. Its portal records are `0x28` bytes from
/// `+0x5c`: the flags, the kind at `+4` (0 culled, 1 back, 2 front, 3
/// straddle) and the nearest depth at `+0xc`.
fn find_context(w: &World, root: u32) -> Option<u32> {
    let bsp = w.r32(root + 0x18);
    let buffer = w.r32(VIS);
    let mut at = STACK - 0x40000;
    while at < STACK {
        if w.r32(at) == root && w.r32(at + 4) == bsp {
            let f = w.r32(at + 8);
            if f >= buffer && f < buffer + 0x1000 {
                return Some(at);
            }
        }
        at += 4;
    }
    None
}

struct Tally {
    cameras: u32,
    started: u32,
    clusters_equal: u32,
    clusters_order: u32,
    clusters_differ: u32,
    windows_differ: u32,
    declined: u32,
    shown: u32,
    start_checked: u32,
    start_differ: u32,
}

#[test]
#[ignore = "reads the owner's Halo 2 ISO (H2_DISC) and XBE (H2_XBE)"]
fn the_rust_flood_equals_the_lifted_gather_over_the_discs_structures() {
    let Some(image) = Image::get() else { return };
    let per: usize = std::env::var("H2_VIS_CAMERAS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let seed: u64 = std::env::var("H2_VIS_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut code = image.original();
    let mut world = World { ram: image.ram.bytes.clone(), tag_base: 0, tag: Vec::new(), journal: Vec::new() };
    let mut cache = GraphCache::default();
    let mut epoch = 0u64;
    let mut t = Tally {
        cameras: 0, started: 0, clusters_equal: 0, clusters_order: 0, clusters_differ: 0,
        windows_differ: 0, declined: 0, shown: 0, start_checked: 0, start_differ: 0,
    };
    for_each_structure(|path, root, bytes| {
        world.rollback(0);
        assert!(root as usize >= world.ram.len(), "tag {root:#x} inside RAM");
        world.tag_base = root;
        world.tag = bytes;
        epoch += 1;
        install(&mut world, root, &[]);
        let base = world.mark();
        let graph = match cache.graph(&world, epoch, root) {
            Ok(g) => g.clone(),
            Err(why) => {
                say!("{path} {root:#x}: graph declines: {why}");
                return;
            }
        };
        let mut rng = Rng(seed ^ u64::from(root) | 1);
        let list = cases(&graph, &mut rng, per);
        say!("{path} {root:#x}: {} clusters, {} portals, {} cameras", graph.clusters.len(), graph.portals.len(), list.len());
        for k in list {
            t.cameras += 1;
            world.rollback(base);
            put_camera(&mut world, &k);
            // The start cluster: the Rust walk, as `environment` stores it.
            let loc = engine::visibility_setup::locate(&world, k.position).expect("locate");
            let start = if loc.0 == u32::MAX { u32::MAX } else { loc.1 as i16 as i32 as u32 };
            // The same walk by the lifted `0x0014a280`.
            {
                let point = SCRATCH + 0x40_0000;
                for i in 0..3 {
                    world.wf(point + 4 * i, k.position[i as usize]);
                }
                let bsp = world.r32(COLLISION_BSP);
                let mut c = cpu();
                c.gpr[1] = bsp;
                c.gpr[0] = 0;
                c.gpr[2] = point;
                call(&mut code, &mut world, &mut c, 0x0014_a280, &[]).unwrap_or_else(|e| panic!("walk {e}"));
                let leaf = c.gpr[0];
                t.start_checked += 1;
                if leaf != loc.0 {
                    t.start_differ += 1;
                    if t.start_differ <= 5 {
                        say!("START WALK differs at {:?}: guest leaf {leaf:#x}, rust {:#x}", k.position, loc.0);
                    }
                }
            }
            world.w32(VIEW_CLUSTER, start);
            let mark = world.mark();
            let mut c = cpu();
            c.gpr[6] = RENDER_CAMERA; // esi
            c.gpr[3] = PROJECTION; // ebx
            c.gpr[2] = 0; // edx: default extents
            if let Err(e) = call(&mut code, &mut world, &mut c, 0x0002_fd90, &[]) {
                panic!("projection: {e}");
            }
            let mut c = cpu();
            c.gpr[0] = PROJECTION; // eax
            c.gpr[1] = RENDER_CAMERA; // ecx
            c.gpr[7] = u32::MAX; // edi: no player unit
            if let Err(e) = call(&mut code, &mut world, &mut c, 0x0003_f2c0, &[]) {
                panic!("gather: {e} (camera {:?} fwd {:?})", k.position, k.forward);
            }
            let _ = mark;
            let guest_clusters = region_clusters(&world);
            let guest_windows = guest::window_frusta(&world);
            let camera = read_camera(&world, RENDER_CAMERA).expect("camera");
            let view = ViewInputs {
                structure: root,
                start: start as u16,
                mode: 0,
                frusta: 1,
                flags: 0,
                capacity: 0x100,
            };
            let rust: GameSections = match cache.game_sections(&world, epoch, &camera, &view) {
                Ok(s) => s,
                Err(why) => {
                    t.declined += 1;
                    if t.declined <= 5 {
                        say!("rust declines: {why} (camera {:?})", k.position);
                    }
                    continue;
                }
            };
            t.started += 1;
            let mut gs = guest_clusters.clone();
            gs.sort_unstable();
            let mut rs = rust.clusters.clone();
            rs.sort_unstable();
            let same_set = gs == rs;
            if same_set && guest_clusters == rust.clusters {
                t.clusters_equal += 1;
            } else if same_set {
                t.clusters_order += 1;
            } else {
                t.clusters_differ += 1;
            }
            let rust_windows = match &rust.clip {
                scene_extract::visibility::objects::Clip::Frusta(w) => w.clone(),
                _ => WindowFrusta::default(),
            };
            let windows_differ = match &guest_windows {
                Ok(g) => frusta::compare(&rust_windows, g).first.is_some(),
                Err(_) => true,
            };
            if windows_differ {
                t.windows_differ += 1;
            }
            if !same_set && t.shown < 6 {
                if let Some(ctx) = find_context(&world, root) {
                    let lens = scene_extract::visibility::flood::Lens::new(&camera).unwrap();
                    let tuning = guest::tuning(&world).unwrap();
                    let mut lines = 0;
                    for (i, portal) in graph.portals.iter().enumerate() {
                        let word = world.r32(ctx + 0x1c + 4 * (i as u32 / 32));
                        if word & (1 << (i % 32)) == 0 {
                            continue;
                        }
                        let rec = ctx + 0x5c + 0x28 * i as u32;
                        let gk = world.byte(rec + 4).unwrap();
                        let rk = match scene_extract::visibility::flood::project(portal, &lens, &tuning) {
                            None => 0,
                            Some(p) => match p.facing {
                                scene_extract::visibility::flood::Facing::Back => 1,
                                scene_extract::visibility::flood::Facing::Front => 2,
                                scene_extract::visibility::flood::Facing::Straddle => 3,
                            },
                        };
                        if gk != rk && lines < 8 {
                            lines += 1;
                            say!("  portal {i} {:?}: guest kind {gk} (w {}), rust {rk}; plane {:?}", portal.clusters, world.rf(rec + 0xc), portal.plane);
                        }
                    }
                    if lines == 0 {
                        say!("  every projected portal's kind agrees");
                    }
                } else {
                    say!("  (flood context not found on the stack)");
                }
            }
            if (!same_set || windows_differ) && t.shown < 12 {
                t.shown += 1;
                say!(
                    "DIFF {path} start {} pos {:?} fwd {:?} fov {} view {:?} wide {}\n  guest {:?}\n  rust  {:?}\n  windows {}",
                    start as i32, k.position, k.forward, k.fov, k.viewport, k.widescreen, guest_clusters, rust.clusters,
                    match &guest_windows {
                        Ok(g) => format!("{:?}", frusta::compare(&rust_windows, g)),
                        Err(e) => format!("guest windows unreadable: {e}"),
                    }
                );
            }
        }
    });
    say!(
        "cameras {}, started {}, clusters equal {}, same set other order {}, differ {}, windows differ {}, rust declined {}, start walks {} ({} differ)",
        t.cameras, t.started, t.clusters_equal, t.clusters_order, t.clusters_differ, t.windows_differ, t.declined, t.start_checked, t.start_differ
    );
    let path = std::env::var("H2_VIS_REPORT").unwrap_or_else(|_| "/tmp/h2-vis-report.txt".into());
    std::fs::write(path, REPORT.lock().unwrap().as_bytes()).unwrap();
    assert!(t.started > 0, "no camera reached the oracle");
    assert_eq!(t.start_differ, 0, "the start cluster walk differs");
    assert_eq!(t.clusters_differ + t.clusters_order, 0, "the cluster lists differ");
    assert_eq!(t.windows_differ, 0, "the window frusta differ");
}
