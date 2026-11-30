//! The light colour functions against the lifted originals on the IR
//! interpreter over the image's RAM (docs/rewrites/sim-bridge/lifted-to-rust-map.md,
//! "Objects, units, weapons, vehicles"):
//!
//! - `hsv_matches_lifted`: `0x1318d0` (RGB to HSV) and `0x00131a00` (HSV to
//!   RGB) as `sim_objects::lights::colour::{to_hsv, to_rgb}`.
//! - `blend_matches_lifted`: `0x00131c20` (every function bit pair, weights
//!   from 0 to 1) as `colour::blend`.
//! - `curve_matches_lifted`: `0x00131d60` (the weights below and above the
//!   near-zero one, with and without the owner's colour) as `colour::curve`.
//!
//! The inputs are seeded colours in 0..1 with grey, saturated, tied and
//! zero channels; a case whose hue the Rust names a sector retail has no
//! code for (a hue of one) is counted, not compared.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory, Flow, Memory};
use sim_objects::lights::colour::{self, Consts};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const OUT: u32 = 0x0078_2000;
const A: u32 = 0x0078_2100;
const B: u32 = 0x0078_2110;
const OWNER: u32 = 0x0078_2200;
const FIRST: u32 = 0x0078_2300;
const SECOND: u32 = 0x0078_2330;

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, words: &[u32]) {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert!(mem.load(at, &bytes), "{at:#x}");
}

fn word(mem: &mut FlatMemory, at: u32) -> u32 {
    let mut b = [0; 4];
    mem.read(at, &mut b).expect("a word");
    u32::from_le_bytes(b)
}

fn triple(mem: &mut FlatMemory, at: u32) -> [u32; 3] {
    [0, 4, 8].map(|o| word(mem, at + o))
}

fn consts(mem: &mut FlatMemory) -> Consts {
    Consts {
        one: word(mem, 0x0045_dbc0),
        zero: word(mem, 0x0045_dbd8),
        small: word(mem, 0x0045_dbdc),
        half: word(mem, 0x0045_dbbc),
        six: word(mem, 0x0045_dbfc),
        green: word(mem, 0x0045_dc0c),
        blue: word(mem, 0x0045_dc10),
        sixth: word(mem, 0x0045_dca8),
    }
}

/// The lifted function at `entry` run to its return, its stack
/// `[EXIT, args...]`, under the tick's control words.
fn lifted_call(entry: u32, mem: &mut FlatMemory, args: &[u32], setup: impl FnOnce(&mut Cpu)) -> Cpu {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    for f in [0x131d60, 0x131c20, 0x1318d0, 0x131a00] {
        lifted::Code::prime(&mut code, f);
    }
    put(mem, STACK, &[EXIT]);
    put(mem, STACK + 4, args);
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.x87.control = 0x027f;
    setup(&mut cpu);
    for _ in 0..100_000 {
        if cpu.eip == EXIT {
            return cpu;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return cpu,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

struct Seed(u64);

impl Seed {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    /// A channel: zero, one, a tie with another, or a random float in 0..1.
    fn channel(&mut self) -> f32 {
        match self.next() % 8 {
            0 => 0.0,
            1 => 1.0,
            2 => 0.5,
            _ => (self.next() % 100_001) as f32 / 100_000.0,
        }
    }

    fn colour(&mut self) -> [u32; 3] {
        let c = [self.channel(), self.channel(), self.channel()];
        // Ties: grey, and two equal maxima or minima.
        let c = match self.next() % 6 {
            0 => [c[0]; 3],
            1 => [c[0], c[0], c[2]],
            2 => [c[0], c[1], c[1]],
            _ => c,
        };
        c.map(f32::to_bits)
    }

    fn weight(&mut self) -> u32 {
        [0.0f32, 1.0, 0.25, 0.5, 0.999, (self.next() % 1001) as f32 / 1000.0][self.next() as usize % 6].to_bits()
    }
}

/// `f` with its panics counted as skipped: a hue retail has no sector for.
fn guarded<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> Option<T> {
    std::panic::catch_unwind(f).ok()
}

#[test]
fn hsv_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED hsv_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut seed = Seed(0x9e37_79b9_7f4a_7c15);
    let mut k = ram.clone();
    let k = consts(&mut k);
    let (mut checked, mut skipped) = (0, 0);
    for _ in 0..4000 {
        let rgb = seed.colour();
        let mut mem = ram.clone();
        put(&mut mem, A, &rgb);
        // `1318d0`: `ecx` rgb, `edx` out.
        lifted_call(0x1318d0, &mut mem, &[], |cpu| {
            cpu.gpr[1] = A;
            cpu.gpr[2] = OUT;
        });
        let want = triple(&mut mem, OUT);
        assert_eq!(colour::to_hsv(&k, rgb), want, "to_hsv({rgb:x?})");
        // `131a00`: `edx` hsv, `ecx` out.
        let mut mem = ram.clone();
        put(&mut mem, A, &want);
        let rust = guarded(|| colour::to_rgb(&k, want));
        let Some(rust) = rust else {
            skipped += 1;
            continue;
        };
        lifted_call(0x131a00, &mut mem, &[], |cpu| {
            cpu.gpr[1] = OUT;
            cpu.gpr[2] = A;
        });
        assert_eq!(rust, triple(&mut mem, OUT), "to_rgb({want:x?})");
        checked += 1;
    }
    assert!(checked > 3500, "{checked} checked, {skipped} skipped");
}

#[test]
fn blend_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED blend_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut seed = Seed(0x2545_f491_4f6c_dd1d);
    let mut k = ram.clone();
    let k = consts(&mut k);
    let (mut checked, mut skipped) = (0, 0);
    for case in 0..6000u32 {
        let (a, b, weight) = (seed.colour(), seed.colour(), seed.weight());
        let function = case % 4;
        let Some(rust) = guarded(|| colour::blend(&k, function, a, b, weight)) else {
            skipped += 1;
            continue;
        };
        let mut mem = ram.clone();
        put(&mut mem, A, &a);
        put(&mut mem, B, &b);
        // `eax` function, `ecx` a, `esi` b, `edi` out, `xmm5` weight.
        let cpu = lifted_call(0x131c20, &mut mem, &[], |cpu| {
            cpu.gpr[0] = function;
            cpu.gpr[1] = A;
            cpu.gpr[6] = B;
            cpu.gpr[7] = OUT;
            cpu.xmm[5] = u128::from(weight);
        });
        assert_eq!(cpu.gpr[0], OUT, "eax is the out pointer");
        assert_eq!(rust, triple(&mut mem, OUT), "blend({function}, {a:x?}, {b:x?}, {weight:#x})");
        checked += 1;
    }
    assert!(checked > 5500, "{checked} checked, {skipped} skipped");
}

#[test]
fn curve_matches_lifted() {
    let Some(ram) = image_ram() else {
        eprintln!("SKIPPED curve_matches_lifted: no XBE (set H2_XBE)");
        return;
    };
    let mut seed = Seed(0x1234_5678_9abc_def1);
    let mut k = ram.clone();
    let k = consts(&mut k);
    let leading = [1.0f32, 0.0, 0.00005, 0.3];
    let (mut checked, mut skipped) = (0, 0);
    for case in 0..6000u32 {
        let (a, b, owner, weight) = (seed.colour(), seed.colour(), seed.colour(), seed.weight());
        let function = case % 4;
        let first = leading[seed.next() as usize % 4].to_bits();
        let second = leading[seed.next() as usize % 4].to_bits();
        let Some(rust) = guarded(|| colour::curve(&k, function, weight, (first, a), (second, b), Some(owner))) else {
            skipped += 1;
            continue;
        };
        let mut mem = ram.clone();
        put(&mut mem, OWNER, &owner);
        put(&mut mem, FIRST, &[first, a[0], a[1], a[2]]);
        put(&mut mem, SECOND, &[second, b[0], b[1], b[2]]);
        // `eax` function, `ecx` out, `ebx` the owner's colour, `xmm7` weight;
        // the stack: the first and second structs.
        let cpu = lifted_call(0x131d60, &mut mem, &[FIRST, SECOND], |cpu| {
            cpu.gpr[0] = function;
            cpu.gpr[1] = OUT;
            cpu.gpr[3] = OWNER;
            cpu.xmm[7] = u128::from(weight);
        });
        assert_eq!(cpu.gpr[0], OUT, "eax is the out pointer");
        assert_eq!(rust, triple(&mut mem, OUT), "curve({function}, {first:#x}, {a:x?}, {second:#x}, {b:x?}, {weight:#x})");
        checked += 1;
    }
    assert!(checked > 5500, "{checked} checked, {skipped} skipped");
}
