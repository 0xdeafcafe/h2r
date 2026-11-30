//! The decal builder's kernels against their lifted bodies (docs/rewrites/sim-effects/decal-builder-port.md,
//! "Proof", rung 1a): each pure member of `sim_effects::decal_build`, the leaves it absorbs and
//! `X87::acos`, run on `ir::interp` from hand-built states over the image's own code, and
//! compared bit for bit: the result register, the memory the function writes, the SSE and x87
//! exception flags. Skipped without the image (docs/runtime/lifted/shadow-exec.md).
//!
//! Lanes B to D add their members' cases below `// Lane B`, `// Lane C`, `// Lane D`.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::code::{StepError, run_until};
use lifted::image::Image;
use lifted::{Code, Original};
use sim_core::det::X87;
use sim_effects::decal_build::clip::{clip_polygon, surface_plane_reach};
use sim_effects::decal_build::emit::{pack_colour, pack_vertex_word};
use sim_effects::decal_build::frame::{
    AXES, Frame, angle_between, basis_from_plane, dominant_axis, frame_build, normalise,
    plane_point, vector_perpendicular,
};
use sim_effects::decal_build::setup::sprite_rect;
use sim_effects::decal_build::{
    Bsp, BspEdge, BspSurface, CallerWords, DecalWorld, Fpu, GameTime, TagData, Tuning,
};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// Scratch the cases build their operands in: above the image, below the stack.
const SCRATCH: u32 = 0x0060_0000;
const BSP: u32 = 0x0061_0000;
const SURFACES: u32 = 0x0061_1000;
const EDGES: u32 = 0x0061_2000;
const VERTICES: u32 = 0x0061_3000;
const TAGS: u32 = 0x0062_0000;
const DECA: u32 = 0x0062_1000;
const BITM: u32 = 0x0062_2000;
const SEQUENCES: u32 = 0x0062_3000;
const SPRITES: u32 = 0x0062_4000;
const IMAGES: u32 = 0x0062_5000;
/// `[0x4e3b44]`: the tag table's pointer.
const TAG_TABLE: u32 = 0x004e_3b44;

/// The three control words the game and its neighbours might run the x87 under: 24, 53 and 64
/// bits, all round to nearest, all masked.
const CONTROLS: [u16; 3] = [0x007f, 0x027f, 0x037f];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 {
        (self.next() >> 20) as u32 % n
    }
    /// A float in `[-range, range]`, sometimes snapped to a coarse grid so that coincident
    /// points, zero lengths and exact ties come up.
    fn float(&mut self, range: f32) -> f32 {
        let unit = (self.next() >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
        let v = unit as f32 * range;
        match self.below(6) {
            0 => (v * 4.0).round() / 4.0,
            1 => (v * 64.0).round() / 64.0,
            _ => v,
        }
    }
}

/// The image's RAM and a lifted original to run on it.
struct Lab {
    code: Original,
    mem: FlatMemory,
}

/// What a lifted call leaves.
struct Ran {
    cpu: Cpu,
}

impl Ran {
    fn ax(&self) -> u16 {
        self.cpu.gpr[0] as u16
    }
    fn al(&self) -> u8 {
        self.cpu.gpr[0] as u8
    }
    fn eax(&self) -> u32 {
        self.cpu.gpr[0]
    }
    fn xmm0(&self) -> u32 {
        self.cpu.xmm[0] as u32
    }
    fn sse_flags(&self) -> u32 {
        self.cpu.mxcsr & 0x3f
    }
    fn x87_flags(&self) -> u16 {
        self.cpu.x87.status & 0x3f
    }
}

impl Lab {
    fn new() -> Option<Lab> {
        let image = Image::get()?;
        let mut mem = image.ram.clone();
        mem.bytes.truncate(RAM);
        Some(Lab {
            code: image.original(),
            mem,
        })
    }

    fn set(&mut self, at: u32, words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            assert!(
                self.mem.load(at + 4 * i as u32, &w.to_le_bytes()),
                "{at:#x}"
            );
        }
    }
    fn set16(&mut self, at: u32, v: u16) {
        assert!(self.mem.load(at, &v.to_le_bytes()));
    }
    fn words(&self, at: u32, n: u32) -> Vec<u32> {
        (0..n)
            .map(|i| self.mem.read_u32(at + 4 * i).unwrap())
            .collect()
    }
    fn byte(&self, at: u32) -> u8 {
        self.mem.bytes[at as usize]
    }

    /// Call the function at `entry` with `regs` (eax, ecx, edx, ebx, esp, ebp, esi, edi order,
    /// esp ignored) and `stack` words above the return address, under `control` and the game's
    /// MXCSR, and run it to its return.
    fn try_call(
        &mut self,
        entry: u32,
        regs: [u32; 8],
        stack: &[u32],
        control: u16,
    ) -> Result<Ran, StepError> {
        let sp = STACK - 4 * (stack.len() as u32 + 1);
        self.set(sp, &[EXIT]);
        self.set(sp + 4, stack);
        let mut cpu = Cpu {
            gpr: regs,
            eip: entry,
            eflags: 0xa93,
            ..Default::default()
        };
        cpu.gpr[4] = sp;
        cpu.x87.control = control;
        cpu.mxcsr = 0x1f80;
        self.code.prime(entry);
        run_until(&mut self.code, &mut cpu, &mut self.mem, 1_000_000, |c| {
            c.eip == EXIT
        })?;
        Ok(Ran { cpu })
    }

    fn call(&mut self, entry: u32, regs: [u32; 8], stack: &[u32]) -> Ran {
        let r = self
            .try_call(entry, regs, stack, 0x027f)
            .unwrap_or_else(|e| panic!("{entry:#x}: {e}"));
        assert_eq!(
            r.cpu.x87.tag, 0xffff,
            "{entry:#x} leaves the x87 stack empty"
        );
        r
    }
}

/// `[eax, ecx, edx, ebx, esp, ebp, esi, edi]` with named slots.
fn regs(eax: u32, ecx: u32, edx: u32, ebx: u32, esi: u32, edi: u32) -> [u32; 8] {
    [eax, ecx, edx, ebx, 0, 0x1357_9bdf, esi, edi]
}

/// The port's `Fpu` under the cpu's words, and the check that it ends where the guest does.
fn fpu(control: u16) -> Fpu {
    Fpu::guest(0x1f80, control)
}

fn assert_flags(f: &Fpu, ran: &Ran, what: &str) {
    assert!(f.exact(), "{what}: the port refused");
    assert_eq!(
        f.fp.mxcsr().unwrap_or(0x1f80) & 0x3f,
        ran.sse_flags(),
        "{what}: SSE flags"
    );
    assert_eq!(f.x87.flags(), ran.x87_flags(), "{what}: x87 flags");
}

/// The BSP, tag table and decal tag in the lab's memory, read back through [`DecalWorld`].
struct LabWorld<'a>(&'a FlatMemory);

impl DecalWorld for LabWorld<'_> {
    fn tag_data(&self, reference: u32) -> Option<TagData> {
        let table = self.read_u32(TAG_TABLE);
        Some(TagData(
            self.read_u32(table + ((reference & 0xffff) << 4) + 8),
        ))
    }
    fn read_u8(&self, addr: u32) -> u8 {
        self.0.bytes[addr as usize]
    }
    fn read_u16(&self, addr: u32) -> u16 {
        u16::from_le_bytes([self.read_u8(addr), self.read_u8(addr + 1)])
    }
    fn read_u32(&self, addr: u32) -> u32 {
        self.0.read_u32(addr).unwrap()
    }
    fn bsp_surface(&self, bsp: Bsp, index: u32) -> BspSurface {
        let at = self.read_u32(bsp.0 + 0x2c) + index * 8;
        BspSurface {
            plane: self.read_u16(at) as i16 as i32,
            first_edge: u32::from(self.read_u16(at + 2)),
        }
    }
    fn bsp_edge(&self, bsp: Bsp, index: u32) -> BspEdge {
        let at = self.read_u32(bsp.0 + 0x34) + index * 12;
        let w = |o: u32| u32::from(self.read_u16(at + o));
        let s = |o: u32| i32::from(self.read_u16(at + o) as i16);
        BspEdge {
            start_vertex: w(0),
            end_vertex: w(2),
            forward_edge: w(4),
            reverse_edge: w(6),
            left_surface: s(8),
            right_surface: s(10),
        }
    }
    fn bsp_vertex(&self, bsp: Bsp, index: u32) -> [u32; 3] {
        let at = self.read_u32(bsp.0 + 0x3c) + index * 16;
        [
            self.read_u32(at),
            self.read_u32(at + 4),
            self.read_u32(at + 8),
        ]
    }
    fn plane(&self, _: Bsp, _: i32) -> [u32; 4] {
        unreachable!("rung 1a does not reach the plane fetch")
    }
    fn sphere_reaches(&self, _: Bsp, _: u32, _: [u32; 3], _: u32) -> bool {
        unreachable!("rung 1a does not reach the geometry test")
    }
    fn game_time(&self) -> GameTime {
        unreachable!()
    }
    fn caller_words(&self) -> CallerWords {
        unreachable!()
    }
    fn shade(&self, _: [u32; 3]) -> [u32; 3] {
        unreachable!()
    }
}

macro_rules! lab {
    () => {
        match Lab::new() {
            Some(lab) => lab,
            None => return,
        }
    };
}

// The constants and the table the port carries, against the image's bytes.

#[test]
fn tuning_is_the_images_floats() {
    let lab = lab!();
    for (name, addr, value) in Tuning::RETAIL.image() {
        assert_eq!(
            lab.mem.read_u32(addr).unwrap(),
            value,
            "{name} at {addr:#x}"
        );
    }
}

#[test]
fn the_axis_table_is_the_images() {
    let lab = lab!();
    for (i, row) in AXES.iter().enumerate() {
        for (j, want) in row.iter().enumerate() {
            let at = 0x0044_0b94 + 6 * i as u32 + 2 * j as u32;
            let got = u16::from_le_bytes([lab.byte(at), lab.byte(at + 1)]);
            assert_eq!(got, *want, "row {i} word {j}");
        }
    }
}

// Lane A: the kernels.

#[test]
fn clip_polygon_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x1357_9bdf_2468_ace1);
    let (input, output, plane, mask, flag) = (
        SCRATCH,
        SCRATCH + 0x400,
        SCRATCH + 0x800,
        SCRATCH + 0x810,
        SCRATCH + 0x814,
    );
    let t = Tuning::RETAIL;
    let mut clipped = 0;
    for case in 0..3000 {
        let n = rng.below(9) as usize;
        let poly: Vec<[u32; 2]> = (0..n)
            .map(|_| [rng.float(4.0).to_bits(), rng.float(4.0).to_bits()])
            .collect();
        let (a, b) = (rng.float(2.0), rng.float(2.0));
        let d = rng.float(3.0);
        let pl = [a.to_bits(), b.to_bits(), d.to_bits()];
        let eps = [1e-4f32, 1e-2, 0.25][rng.below(3) as usize].to_bits();
        let capacity = [12u16, 12, 12, 4, 3][rng.below(5) as usize];
        let in_mask = (rng.below(3) != 0).then(|| rng.next() as u32);

        for (i, p) in poly.iter().enumerate() {
            lab.set(input + 8 * i as u32, p);
        }
        lab.set(plane, &pl);
        lab.set(mask, &[in_mask.unwrap_or(0xdead_beef)]);
        lab.set(flag, &[0x0101_0101]);
        // The output buffer holds junk the function must not need.
        lab.set(output, &[0xcccc_cccc; 64]);
        let ran = lab.call(
            0x0023_a6f0,
            regs(0, 0, output, 0, 0, 0),
            &[
                n as u32,
                input,
                plane,
                u32::from(capacity),
                if in_mask.is_some() { mask } else { 0 },
                flag,
                eps,
            ],
        );

        let mut f = fpu(0x027f);
        let mut out = Vec::new();
        let got = clip_polygon(&mut f, &t, &poly, pl, capacity, in_mask, eps, &mut out);
        assert_eq!(got.count, ran.ax() as i16, "case {case}: count");
        let want_points = if got.count < 0 { n } else { got.count as usize };
        let want = lab.words(output, 2 * want_points as u32);
        let have: Vec<u32> = out.iter().flatten().copied().collect();
        assert_eq!(have, want, "case {case}: points");
        assert_eq!(
            got.crossed,
            lab.byte(flag) == 1,
            "case {case}: the crossing flag"
        );
        if in_mask.is_some() {
            assert_eq!(got.mask, lab.words(mask, 1)[0], "case {case}: the mask");
        }
        assert_flags(&f, &ran, &format!("case {case}"));
        clipped += (got.count > 0 && got.crossed) as u32;
    }
    assert!(clipped > 200, "the cases reach the cutting path: {clipped}");
}

#[test]
fn plane_point_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (out, plane, uv) = (SCRATCH, SCRATCH + 0x100, SCRATCH + 0x200);
    let t = Tuning::RETAIL;
    for case in 0..2000 {
        let pl: Vec<u32> = (0..4).map(|_| rng.float(3.0).to_bits()).collect();
        let pl = [pl[0], pl[1], pl[2], pl[3]];
        let mut f = fpu(0x027f);
        let axis = dominant_axis(&mut f, &[pl[0], pl[1], pl[2]]);
        // Mostly the plane's own dominant axis and sign, sometimes any.
        let (axis, sign) = if rng.below(4) == 0 {
            (rng.below(3) as u16, rng.below(2) as u8)
        } else {
            (axis, f.comiss(pl[axis as usize], 0).ja() as u8)
        };
        let coords = [rng.float(5.0).to_bits(), rng.float(5.0).to_bits()];
        lab.set(plane, &pl);
        lab.set(uv, &coords);
        lab.set(out, &[0xcccc_cccc; 3]);
        // eax out, ebx plane, edi uv, esi axis; stack: the sign.
        let ran = lab.call(
            0x0012_0790,
            regs(out, 0, 0, plane, u32::from(axis), uv),
            &[u32::from(sign)],
        );
        let mut f = fpu(0x027f);
        let got = plane_point(&mut f, &t, &pl, axis, sign, &coords);
        assert_eq!(
            got.to_vec(),
            lab.words(out, 3),
            "case {case}: axis {axis} sign {sign}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

/// One surface's ring in the guest: `ring` vertices, each edge on the surface's right or on
/// its left, so both walks of `0x17d900` run.
fn build_ring(lab: &mut Lab, rng: &mut Rng, ring: u32, surface: u32) {
    lab.set(BSP + 0x2c, &[SURFACES]);
    lab.set(BSP + 0x34, &[EDGES]);
    lab.set(BSP + 0x3c, &[VERTICES]);
    // The surface: a plane index, its first edge.
    lab.set16(SURFACES + 8 * surface, 0);
    let first = rng.below(ring) as u16;
    lab.set16(SURFACES + 8 * surface + 2, first);
    for j in 0..ring {
        let at = EDGES + 12 * j;
        let next = ((j + 1) % ring) as u16;
        let flipped = rng.below(2) == 0;
        let (start, end, forward, reverse, left, right) = if flipped {
            // On the surface's left: its vertex is the end, the ring goes on by the forward edge.
            (
                99u16,
                j as u16,
                next,
                77u16,
                surface as u16,
                surface as u16 + 1,
            )
        } else {
            (j as u16, 99, 77, next, 0xffff, surface as u16)
        };
        for (o, v) in [
            (0, start),
            (2, end),
            (4, forward),
            (6, reverse),
            (8, left),
            (10, right),
        ] {
            lab.set16(at + o, v);
        }
        let v = [rng.float(6.0), rng.float(6.0), rng.float(6.0)];
        lab.set(
            VERTICES + 16 * j,
            &[v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), 0],
        );
    }
}

#[test]
fn surface_plane_reach_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x0dd_ba11_f00d_cafe);
    let plane = SCRATCH;
    let t = Tuning::RETAIL;
    for case in 0..1500 {
        let ring = 3 + rng.below(6);
        let surface = rng.below(40);
        build_ring(&mut lab, &mut rng, ring, surface);
        let pl: Vec<u32> = (0..4).map(|_| rng.float(2.0).to_bits()).collect();
        let pl = [pl[0], pl[1], pl[2], pl[3]];
        lab.set(plane, &pl);
        // edx the BSP, edi the surface, ecx the plane.
        let ran = lab.call(0x0017_d900, regs(0, plane, BSP, 0, 0, surface), &[]);
        let mut f = fpu(0x027f);
        let world = LabWorld(&lab.mem);
        let got = surface_plane_reach(&mut f, &t, &world, Bsp(BSP), surface, &pl);
        assert_eq!(got, ran.xmm0(), "case {case}: ring {ring}");
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_dominant_axis_matches_the_lifted_leaf() {
    let mut lab = lab!();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let v = SCRATCH;
    for case in 0..3000 {
        let words: [u32; 3] = std::array::from_fn(|_| match rng.below(10) {
            0 => 0x7fc0_0000,
            1 => 0,
            _ => rng.float(2.0).to_bits(),
        });
        lab.set(v, &words);
        let ran = lab.call(0x0012_0850, regs(v, 0, 0, 0, 0, 0), &[]);
        let mut f = fpu(0x027f);
        assert_eq!(
            dominant_axis(&mut f, &words),
            ran.ax(),
            "case {case}: {words:x?}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_perpendicular_matches_the_lifted_leaf() {
    let mut lab = lab!();
    let mut rng = Rng(0xfeed_face_dead_beef);
    let (src, out) = (SCRATCH, SCRATCH + 0x100);
    for case in 0..3000 {
        let words: [u32; 3] = std::array::from_fn(|_| match rng.below(8) {
            0 => 0,
            _ => rng.float(2.0).to_bits(),
        });
        lab.set(src, &words);
        lab.set(out, &[0xcccc_cccc; 3]);
        let ran = lab.call(0x0011_d000, regs(out, src, 0, 0, 0, 0), &[]);
        let mut f = fpu(0x027f);
        assert_eq!(
            vector_perpendicular(&mut f, &words).to_vec(),
            lab.words(out, 3),
            "case {case}: {words:x?}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_angle_matches_the_lifted_leaf() {
    let mut lab = lab!();
    let mut rng = Rng(0x1234_5678_9abc_def0);
    let (a, b) = (SCRATCH, SCRATCH + 0x100);
    let t = Tuning::RETAIL;
    for case in 0..3000 {
        // Unit-ish vectors, and the clamp's edges: equal, opposite, a hair past either.
        let unit = |rng: &mut Rng| {
            let v = [rng.float(1.0), rng.float(1.0), rng.float(1.0)];
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
            v.map(|c| (c / len).to_bits())
        };
        let first = unit(&mut rng);
        let second = match rng.below(6) {
            0 => first,
            1 => first.map(|w| (f32::from_bits(w) * -1.0).to_bits()),
            2 => first.map(|w| (f32::from_bits(w) * 1.000_000_1).to_bits()),
            3 => first.map(|w| (f32::from_bits(w) * -1.000_000_1).to_bits()),
            _ => unit(&mut rng),
        };
        lab.set(a, &first);
        lab.set(b, &second);
        // ecx the first vector, eax the second.
        let ran = lab.call(0x0011_cf50, regs(b, a, 0, 0, 0, 0), &[]);
        let mut f = fpu(0x027f);
        assert_eq!(
            angle_between(&mut f, &t, &first, &second),
            ran.xmm0(),
            "case {case}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_normalise_matches_the_lifted_leaf() {
    let mut lab = lab!();
    let mut rng = Rng(0xabcd_ef01_2345_6789);
    let v = SCRATCH;
    let t = Tuning::RETAIL;
    for case in 0..3000 {
        let scale = [1.0f32, 1e-3, 1e-5, 100.0][rng.below(4) as usize];
        let words: [u32; 3] = std::array::from_fn(|_| (rng.float(1.0) * scale).to_bits());
        lab.set(v, &words);
        let ran = lab.call(0x0003_0bf0, regs(v, 0, 0, 0, 0, 0), &[]);
        let mut f = fpu(0x027f);
        let mut w = words;
        let len = normalise(&mut f, &t, &mut w);
        assert_eq!(len, ran.xmm0(), "case {case}: length of {words:x?}");
        assert_eq!(w.to_vec(), lab.words(v, 3), "case {case}: {words:x?}");
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_colour_pack_matches_the_lifted_leaf() {
    let mut lab = lab!();
    let mut rng = Rng(0x5555_aaaa_3333_cccc);
    let c = SCRATCH;
    let t = Tuning::RETAIL;
    for case in 0..3000 {
        let words: [u32; 3] = std::array::from_fn(|_| match rng.below(8) {
            0 => ((rng.below(511) as f32 + 0.5) / 255.0).to_bits(),
            _ => (rng.float(1.5)).to_bits(),
        });
        lab.set(c, &words);
        let ran = lab.call(0x0013_1ed0, regs(0, 0, 0, 0, 0, 0), &[c]);
        let mut f = fpu(0x027f);
        assert_eq!(
            pack_colour(&mut f, &t, &words),
            ran.eax(),
            "case {case}: {words:x?}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_vertex_word_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x7777_1111_9999_bbbb);
    let v = SCRATCH;
    let t = Tuning::RETAIL;
    for case in 0..4000 {
        let words: [u32; 3] = std::array::from_fn(|_| match rng.below(12) {
            0 => 0x7fc0_0000,
            1 => 0x7f80_0000,
            2 => 0xff80_0000,
            3 => (rng.float(40.0)).to_bits(),
            _ => (rng.float(1.2)).to_bits(),
        });
        lab.set(v, &words);
        let ran = lab.call(0x0018_0c60, regs(0, 0, v, 0, 0, 0), &[]);
        let mut f = fpu(0x027f);
        assert_eq!(
            pack_vertex_word(&mut f, &t, &words),
            ran.eax(),
            "case {case}: {words:x?}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_basis_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x0f0f_0f0f_f0f0_f0f0);
    let (plane, out) = (SCRATCH, SCRATCH + 0x100);
    let t = Tuning::RETAIL;
    for case in 0..3000 {
        let scale = [1.0f32, 1e-3, 1e-5][rng.below(3) as usize];
        let n = [
            rng.float(1.0) * scale,
            rng.float(1.0) * scale,
            rng.float(1.0) * scale,
        ];
        let pl = [
            n[0].to_bits(),
            n[1].to_bits(),
            n[2].to_bits(),
            rng.float(40.0).to_bits(),
        ];
        lab.set(plane, &pl);
        lab.set(out, &[0xcccc_cccc; 13]);
        // esi the plane, edi the basis out.
        let ran = lab.call(0x0014_2390, regs(0, 0, 0, 0, plane, out), &[]);
        let mut f = fpu(0x027f);
        let got = basis_from_plane(&mut f, &t, &pl);
        assert_eq!(
            got.to_words().to_vec(),
            lab.words(out, 13),
            "case {case}: {pl:x?}"
        );
        assert_flags(&f, &ran, &format!("case {case}"));
    }
}

#[test]
fn the_frame_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x3141_5926_5358_9793);
    let (basis, extents, frame) = (SCRATCH, SCRATCH + 0x100, SCRATCH + 0x200);
    let t = Tuning::RETAIL;
    let mut full = 0;
    for case in 0..3000 {
        // A basis of a random plane, so the axes are unit and the origin is on it; a
        // fraction with the extents collapsed, so the degenerate exits run.
        let mut f = fpu(0x027f);
        let n = [rng.float(1.0), rng.float(1.0), rng.float(1.0)];
        let pl = [
            n[0].to_bits(),
            n[1].to_bits(),
            n[2].to_bits(),
            rng.float(20.0).to_bits(),
        ];
        let b = basis_from_plane(&mut f, &t, &pl);
        let mut ext: [u32; 4] = std::array::from_fn(|_| rng.float(3.0).to_bits());
        match rng.below(8) {
            0 => ext[1] = ext[0],
            1 => ext[3] = ext[2],
            _ => {}
        }
        // The frame holds `setup`'s words before the call: random, to be left alone.
        let before: [u32; 0x44] = std::array::from_fn(|_| rng.next() as u32);
        lab.set(basis, &b.to_words());
        lab.set(extents, &ext);
        lab.set(frame, &before);
        // ebx the basis; stack: the extents, then the frame.
        let ran = lab.call(0x0017_d9a0, regs(0, 0, 0, basis, 0, 0), &[extents, frame]);
        let mut f = fpu(0x027f);
        let mut got = Frame::from_words(&before);
        frame_build(&mut f, &t, &b, &ext, &mut got);
        let have = got.to_words();
        let want = lab.words(frame, 0x44);
        for i in 0..0x44 {
            assert_eq!(
                have[i],
                want[i],
                "case {case}: frame dword {i} ({:#x})",
                4 * i
            );
        }
        assert_flags(&f, &ran, &format!("case {case}"));
        full += (got.inv_det != 0) as u32;
    }
    assert!(full > 1500, "most cases reach the determinant: {full}");
}

/// The tag table, a `deca`, its `bitm`, one sequence of `sprites` sprites and `images` images.
fn build_bitmap(lab: &mut Lab, rng: &mut Rng, sequences: u32, sprites: u32, images: u32) {
    lab.set(TAG_TABLE, &[TAGS]);
    lab.set(TAGS + 3 * 16 + 8, &[BITM]);
    lab.set(DECA + 0x8c, &[3]);
    lab.mem.bytes[(DECA + 1) as usize] = rng.below(2) as u8;
    lab.set(DECA + 0xa4, &[(rng.float(3.0).abs() + 0.5).to_bits()]);
    lab.set(BITM + 0x3c, &[sequences, SEQUENCES, images, IMAGES]);
    for s in 0..sequences {
        lab.set(SEQUENCES + 0x3c * s + 0x34, &[sprites, SPRITES]);
    }
    for i in 0..sprites {
        let at = SPRITES + 0x20 * i;
        lab.set16(at, rng.below(images + 1) as u16);
        let rect = [
            rng.float(1.0),
            rng.float(1.0) + 1.5,
            rng.float(1.0),
            rng.float(1.0) + 1.5,
        ];
        let reg = [rng.float(1.0), rng.float(1.0)];
        for (k, v) in rect.iter().chain(&reg).enumerate() {
            lab.set(at + 8 + 4 * k as u32, &[v.to_bits()]);
        }
    }
    for i in 0..images {
        lab.set16(IMAGES + 0x74 * i + 4, 1 + rng.below(512) as u16);
        lab.set16(IMAGES + 0x74 * i + 6, 1 + rng.below(512) as u16);
    }
}

#[test]
fn the_sprite_rect_matches_the_lifted_body() {
    let mut lab = lab!();
    let mut rng = Rng(0x2718_2818_2845_9045);
    let (rect, extents) = (SCRATCH, SCRATCH + 0x100);
    let t = Tuning::RETAIL;
    let (mut found, mut refused) = (0, 0);
    for case in 0..3000 {
        let (sequences, sprites, images) = (1 + rng.below(3), 1 + rng.below(4), 1 + rng.below(3));
        build_bitmap(&mut lab, &mut rng, sequences, sprites, images);
        // Up to two past the counts, so the refusals run; the lifted code reads before a
        // table on a negative index, which has no memory to read here.
        let sequence = rng.below(sequences + 2) as i16;
        let sprite = rng.below(sprites + 2) as i16;
        let radius = rng.float(8.0).abs().to_bits();
        lab.set(rect, &[0xcccc_cccc; 4]);
        lab.set(extents, &[0xcccc_cccc; 4]);
        // edi the tag, eax the rect out; stack: sequence, sprite, radius, the extents out.
        let ran = lab.call(
            0x0017_cb00,
            regs(rect, 0, 0, 0, 0, DECA),
            &[
                sequence as u16 as u32,
                sprite as u16 as u32,
                radius,
                extents,
            ],
        );
        let mut f = fpu(0x027f);
        let world = LabWorld(&lab.mem);
        let got = sprite_rect(&mut f, &t, &world, TagData(DECA), sequence, sprite, radius);
        assert_eq!(got.is_some(), ran.al() == 1, "case {case}: found");
        if let Some(g) = got {
            assert_eq!(g.rect.to_vec(), lab.words(rect, 4), "case {case}: rect");
            assert_eq!(
                g.extents.to_vec(),
                lab.words(extents, 4),
                "case {case}: extents"
            );
            found += 1;
        } else {
            refused += 1;
        }
        assert_flags(&f, &ran, &format!("case {case}"));
    }
    assert!(
        found > 500 && refused > 200,
        "found {found}, refused {refused}"
    );
}

/// `0x322bd8`, the CRT `acos`, `st(0)` in and out: push `x`, run it to its return, read `st(0)`.
fn lifted_acos(lab: &mut Lab, x: u32, control: u16) -> Result<(u32, u16), StepError> {
    use x87::F80;
    let sp = STACK - 4;
    lab.set(sp, &[EXIT]);
    let mut cpu = Cpu {
        eip: 0x0032_2bd8,
        eflags: 0xa93,
        ..Default::default()
    };
    cpu.gpr[4] = sp;
    cpu.x87.control = control;
    cpu.mxcsr = 0x1f80;
    // One value on the stack: TOP 7, register 7 valid.
    cpu.x87.status = 7 << 11;
    cpu.x87.tag = 0x3fff;
    cpu.x87.st[7] = F80::from_f32_bits(x).to_bytes();
    lab.code.prime(0x0032_2bd8);
    run_until(&mut lab.code, &mut cpu, &mut lab.mem, 100_000, |c| {
        c.eip == EXIT
    })?;
    let top = ((cpu.x87.status >> 11) & 7) as usize;
    let result = F80::from_bytes(cpu.x87.st[top]);
    let (bits, _) = result.to_f32_bits(x87::Mode::from_cw(control));
    Ok((bits, cpu.x87.status & 0x3f))
}

#[test]
fn acos_matches_the_crts_under_each_precision() {
    let mut lab = lab!();
    let mut rng = Rng(0x6a09_e667_f3bc_c908);
    let mut edges = vec![
        0.0f32,
        -0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        1e-30,
        0.999_999_94,
        -0.999_999_94,
        1e-7,
    ];
    edges.extend((0..30).map(|i| 1.0 - (i as f32) * 6e-8));
    for control in CONTROLS {
        for case in 0..6000 {
            let v = if case < edges.len() {
                edges[case]
            } else {
                let unit = (rng.next() >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
                unit as f32
            };
            let (want, want_flags) = lifted_acos(&mut lab, v.to_bits(), control).unwrap();
            let x = X87::new(control);
            let r = x.acos(x.load32(v.to_bits()));
            let flags = x.flags();
            let got = x.store32(r);
            assert_eq!(got, want, "acos({v}) under {control:#x}");
            // The flags before the store: the lifted status is read the same way.
            assert_eq!(flags, want_flags, "acos({v}) flags under {control:#x}");
        }
    }
}

#[test]
fn acos_outside_its_domain_is_the_indefinite() {
    let mut lab = lab!();
    for v in [
        1.5f32,
        -2.0,
        1.000_000_1,
        1e10,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        let x = X87::new(0x027f);
        let got = x.store32(x.acos(x.load32(v.to_bits())));
        assert_eq!(got, 0xffc0_0000, "acos({v})");
        // The lifted routine reports the domain error through the CRT's handler and answers the
        // same value; where its handler needs machinery the interpreter lacks, the case is skipped.
        if let Ok((want, _)) = lifted_acos(&mut lab, v.to_bits(), 0x027f) {
            assert_eq!(got, want, "acos({v}) against the lifted routine");
        }
    }
}

// Lane B: setup, the record functions.
// Lane C: clip_surface, gather.
// Lane D: emit, the shade members.
