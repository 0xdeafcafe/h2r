use super::*;
use runtime::CpuAbi;

const SCENE: u32 = 0x1000;
const START: u32 = 0xc000;
const DELTA: u32 = 0xc100;
const OUT: u32 = 0xc200;
const STACK: u32 = 0xe000;

/// The guest's memory as far as the query reads, every page mapped.
struct Flat {
    low: Vec<u8>,
    tables: std::collections::HashMap<u32, u8>,
}

impl Memory for Flat {
    fn read_bytes(&self, at: u32, to: &mut [u8], _: u32) -> std::result::Result<(), GuestFault> {
        for (i, b) in to.iter_mut().enumerate() {
            let a = at + i as u32;
            *b = self.low.get(a as usize).copied().unwrap_or_else(|| self.tables.get(&a).copied().unwrap_or(0));
        }
        Ok(())
    }
    fn write_bytes(&mut self, at: u32, from: &[u8], _: u32) -> std::result::Result<(), GuestFault> {
        self.low[at as usize..at as usize + from.len()].copy_from_slice(from);
        Ok(())
    }
}

impl Flat {
    fn new() -> Flat {
        let mut m = Flat { low: vec![0; 0x1_0000], tables: Default::default() };
        m.table(FAR, &f32::MAX.to_le_bytes());
        m.table(ONE, &1f32.to_le_bytes());
        m.table(FLAT, &1e-4f32.to_le_bytes());
        m.table(0x0045_ddfc, &(-1e-4f32).to_le_bytes());
        // The axes left of a face laid along x, y or z, either way round.
        for (row, pair) in [[1u16, 2], [2, 1], [2, 0], [0, 2], [0, 1], [1, 0]].into_iter().enumerate() {
            m.table(TABLE + 6 * row as u32, &pair[0].to_le_bytes());
            m.table(TABLE + 6 * row as u32 + 2, &pair[1].to_le_bytes());
        }
        m
    }
    fn table(&mut self, at: u32, bytes: &[u8]) {
        self.tables.extend(bytes.iter().enumerate().map(|(i, b)| (at + i as u32, *b)));
    }
    fn floats(&mut self, at: u32, values: &[f32]) {
        for (i, v) in values.iter().enumerate() {
            self.set_u32(at + 4 * i as u32, v.to_bits()).unwrap();
        }
    }
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn at(&mut self, far: f32) -> f32 {
        ((self.next() >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0) * far
    }
    fn v(&mut self, far: f32) -> [f32; 3] {
        [self.at(far), self.at(far), self.at(far)]
    }
    fn of(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A scene of fine ground about a sweep: what it is asked and what it says.
fn scene(m: &mut Flat, dice: &mut Dice) {
    let out = [1.0, 40.0, 900.0][dice.of(3) as usize];
    let middle = dice.v(out);
    let near = |dice: &mut Dice, far: f32| {
        let by = dice.v(far);
        [middle[0] + by[0], middle[1] + by[1], middle[2] + by[2]]
    };
    let start = near(dice, 0.5);
    let fast = [0.01, 0.3, 3.0][dice.of(3) as usize];
    let mut delta = dice.v(fast);
    if dice.of(4) == 0 {
        // Straight down, as what falls goes.
        (delta[0], delta[1]) = (0.0, 0.0);
    }
    m.floats(START, &start);
    m.floats(DELTA, &delta);
    let radius = 0.05 + dice.at(0.05).abs() * 6.0;
    let counts = [dice.of(24), dice.of(24), dice.of(24)];
    for (kind, (offset, stride)) in [(8, 32), (0x2008, 44), (0x4c08, 108)].into_iter().enumerate() {
        m.set_u16(SCENE + 2 * kind as u32, counts[kind] as u16).unwrap();
        for i in 0..counts[kind] as u32 {
            let record = SCENE + offset + i * stride;
            m.set_u32(record, dice.next() as u32).unwrap();
            let base = near(dice, 2.5);
            match kind {
                0 => {
                    m.floats(record + 16, &base);
                    m.floats(record + 28, &[radius]);
                }
                1 => {
                    let mut axis = dice.v(1.5);
                    if dice.of(4) == 0 {
                        // Along the sweep, or all but.
                        let by = dice.at(0.01);
                        axis = [delta[0] * 2.0 + by, delta[1] * 2.0, delta[2] * 2.0];
                    }
                    m.floats(record + 16, &base);
                    m.floats(record + 28, &axis);
                    m.floats(record + 40, &[radius]);
                }
                _ => {
                    let n = dice.v(1.0);
                    let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-3);
                    let n = n.map(|x| x / long);
                    let distance = n[0] * base[0] + n[1] * base[1] + n[2] * base[2];
                    let axis = (0..3).max_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs())).unwrap();
                    let (i, j) = [(1, 2), (2, 0), (0, 1)][axis];
                    m.floats(record + 16, &n);
                    m.floats(record + 28, &[distance, 2.0 * radius]);
                    let side = dice.of(2) as u8;
                    m.set_u16(record + 36, axis as u16).unwrap();
                    m.set_u8(record + 38, side).unwrap();
                    m.set_u32(record + 40, 4).unwrap();
                    let wide = 0.1 + dice.at(1.0).abs();
                    let (x, y) = if side == 0 { (base[i], base[j]) } else { (base[j], base[i]) };
                    let mut ring = [[x - wide, y - wide], [x + wide, y - wide], [x + wide, y + wide], [x - wide, y + wide]];
                    if dice.of(2) == 0 {
                        ring.reverse();
                    }
                    m.floats(record + 44, ring.as_flattened());
                }
            }
        }
    }
}

fn asked(m: &mut Flat) -> (bool, Vec<u8>) {
    m.low[OUT as usize..OUT as usize + 64].fill(0);
    for (i, a) in [SCENE, START, DELTA, OUT].into_iter().enumerate() {
        m.set_u32(STACK + 4 + 4 * i as u32, a).unwrap();
    }
    let mut c = CpuAbi { esp: STACK, mxcsr: 0x1f80, ..CpuAbi::default() };
    sweep(&mut c, m, 0).unwrap();
    (c.eax & 0xff != 0, m.low[OUT as usize..OUT as usize + 48].to_vec())
}

/// Leaving out what a sweep is clear of changes no answer, and leaves out
/// a good part of a scene.
#[test]
fn the_answer_is_the_same_with_what_is_apart_left_out() {
    let (mut dice, mut m) = (Dice(0x9e37_79b9_7f4a_7c15), Flat::new());
    let (mut hits, mut left, mut all) = (0, 0, 0);
    for round in 0..40_000 {
        scene(&mut m, &mut dice);
        leave_out(false);
        let long = asked(&mut m);
        leave_out(true);
        let short = asked(&mut m);
        leave_out(false);
        assert_eq!(long, short, "round {round}");
        hits += usize::from(long.0);
        let mut c = CpuAbi::default();
        let fp = regs::begin(&c, WHO);
        let x = X { c: &mut c, g: &mut m, fp };
        let path = Path::new(Ray { start: x.vector(START).unwrap(), delta: x.vector(DELTA).unwrap() });
        for (kind, (offset, stride)) in [(8, 32), (0x2008, 44), (0x4c08, 108)].into_iter().enumerate() {
            for i in 0..u32::from(x.g.u16(SCENE + 2 * kind as u32).unwrap()) {
                all += 1;
                left += usize::from(x.is_apart(&path, kind, SCENE + offset + i * stride).unwrap());
            }
        }
    }
    assert!(hits > 3_000, "{hits} hits");
    assert!(left * 10 > all * 2, "{left} of {all} left out");
}

/// A number that is none never leaves anything out.
#[test]
fn what_is_no_number_goes_the_long_way() {
    let path = Path::new(Ray { start: [0; 3], delta: [f32::NAN.to_bits(), 0, 0] });
    assert!(!path.clears_ball([9.0; 3], 0.1));
    assert!(!path.clears_rod([9.0; 3], [0.0, 1.0, 0.0], 0.1));
    assert!(!path.clears_slab([0.0, f64::NAN, 1.0], 9.0, 0.1));
    assert!(!clears_box([[f64::NAN; 2]; 2], [[1.0, 1.0]].into_iter()));
}
