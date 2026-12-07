//! Halo 1's object functions against Halo 1's formulas, on the three tags
//! Halo 2's shapes cannot express: a50's and d20's small door (output B, a
//! sawtooth of the delay mapped by table 1; output C, the position plus
//! output B scaled to fit 0.35 to 1) and a50's holo control sphere (output
//! C, six steps of a wave times the power). The records are the tags'
//! values (V: `h2 h1 tags` on a50 and d20, the elements at `obje +0x15c`).

use std::collections::HashMap;

use h1_contract::functions::{Program, Record, Source};
use sim_objects::functions::evaluator::Decline;
use sim_objects::functions::native::{Host, NativeFunction, NativeFunctions, Output, State};

use super::*;

fn f32_of(v: f64) -> f32 {
    v as f32
}

/// One, scaled by `input`, clip 0 to 1: a function every slot reads as-is.
fn one_of(input: u16) -> Record {
    Record {
        period: 1.0,
        scale_function_by: input,
        bounds: [0.0, 1.0],
        turn_off_with: -1,
        inverse_bounds: 1.0,
        inverse_period: 1.0,
        ..Record::default()
    }
}

/// The small door's four functions (a50 `levels\a50\devices\small door\small
/// door`, d20 `small door (platformicated)`: the same records).
fn small_door() -> [Record; 4] {
    [
        Record { period: 0.5, function: 2, inverse_period: 2.0, ..one_of(1) },
        Record {
            map_to: 1,
            sawtooth_count: 4,
            inverse_sawtooth: f32_of(1.0 / 3.0),
            ..one_of(3)
        },
        Record {
            add: 6,
            bounds_mode: 2,
            bounds: [0.35, 1.0],
            inverse_bounds: f32_of(1.0 / 0.65),
            ..one_of(1)
        },
        one_of(2),
    ]
}

/// The holo control sphere's output C: wave 5 (diagonal, variable period)
/// of period 0.4, times input B (power), six steps of 0.2, clip 0 to 1.
fn holo_c() -> Record {
    Record {
        period: 0.4,
        function: 5,
        step_count: 6,
        inverse_step: 0.2,
        inverse_period: 2.5,
        ..one_of(2)
    }
}

/// A host over plain numbers: the imports by export index, exports by
/// index, the tick and one object's state.
struct Fake {
    handle: u32,
    tick: i32,
    imports: HashMap<u16, f32>,
    exports: HashMap<u16, Output>,
    state: State,
    asks: usize,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            handle: 0xe123_0007,
            tick: 900,
            imports: HashMap::new(),
            exports: HashMap::new(),
            state: State::default(),
            asks: 0,
        }
    }
}

impl Host for Fake {
    fn handle(&self) -> u32 {
        self.handle
    }
    fn tick(&mut self) -> Result<i32, Decline> {
        Ok(self.tick)
    }
    fn import(&mut self, index: u16) -> Result<f32, Decline> {
        self.asks += 1;
        self.imports.get(&index).copied().ok_or(Decline::Import)
    }
    fn export(&mut self, index: u16) -> Result<Output, Decline> {
        self.exports.get(&index).copied().ok_or(Decline::Fault)
    }
    fn state(&mut self) -> State {
        self.state
    }
    fn set_state(&mut self, state: State) {
        self.state = state;
    }
}

/// The carriers' indices: inputs A to C at exports 4 to 6.
const POSITION: u16 = 4;
const LOCKED: u16 = 5;
const DELAY: u16 = 6;

/// The small door's export of function `index` as the converter writes it:
/// A and D Halo 2 exports 0 and 3, B and C carried.
fn small_door_export(index: u8) -> Arc<dyn NativeFunction> {
    let [_, b, c, _] = small_door();
    let p = Program {
        index,
        inputs: [Some(POSITION), Some(LOCKED), Some(DELAY), None],
        native_inputs: 0,
        functions: vec![Source::Export(0), Source::Carried(b), Source::Carried(c), Source::Export(3)],
    };
    Halo1Functions.decode(&p.encode()).expect("a Halo 1 programme")
}

/// Map table 1 by its definition: entry `n` is `floor(255 * sqrt(n /
/// 1023))`, read at `1023 * x` as `0x00173e10` reads it.
fn map_1(x: f32) -> f64 {
    let entry = |n: i32| (255.0 * (f64::from(n) / 1023.0).sqrt()).floor() / 1.0;
    let x = x.clamp(0.0, 1.0);
    let p = f32_of(f64::from(x) * 1023.0);
    let r = f32_of(f64::from(p) % 1.0);
    let i = f64::from(f32_of(f64::from(p) - 0.5)).round_ties_even() as i32;
    let inv = f64::from(1.0f32 / 255.0);
    entry(i) * inv * (1.0 - f64::from(r)) + entry(i + 1) * inv * f64::from(r)
}

/// Output B by Halo 1's steps: the delay times one, wrapped by `1/3`,
/// mapped by table 1, clipped to 0 to 1 (inactive at or under 1e-4).
fn small_door_b(delay: f32) -> (f32, bool) {
    let x = f32_of(f64::from(delay) % f64::from(f32_of(1.0 / 3.0)));
    let x = f32_of(map_1(x));
    if f64::from(1e-4f32) >= f64::from(x) { (0.0, false) } else { (x.min(1.0), true) }
}

/// Output C by Halo 1's steps: the position plus B, held to 1, scaled to
/// fit 0.35 to 1 (inactive at or under 0.35 plus 1e-4).
fn small_door_c(position: f32, b: f32) -> (f32, bool) {
    let sum = f64::from(position) + f64::from(b);
    let x = if sum > 1.0 { 1.0 } else { f32_of(sum) };
    let lo = f64::from(0.35f32);
    let x = f32_of((1.0 - lo) * f64::from(x) + lo);
    (x, lo + f64::from(1e-4f32) < f64::from(x))
}

#[test]
fn the_map_tables_are_their_curves_and_the_waves_start_as_halo_1s() {
    let t = tables();
    let curves: [fn(f64) -> f64; 5] = [|x| x, f64::sqrt, |x| x.powf(0.25), |x| x * x, |x| x.powi(4)];
    for (kind, f) in curves.iter().enumerate() {
        for n in 0..TABLE {
            let want = (255.0 * f(n as f64 / 1023.0)).floor() as u8;
            assert_eq!(t.maps[kind][n], want, "map {kind} entry {n}");
        }
    }
    assert!(t.waves[0].iter().all(|&b| b == 255));
    assert!(t.waves[1].iter().all(|&b| b == 0));
    // The cosine: 28 cycles over the table, normalised to 0..255.
    assert_eq!(t.waves[2][..8], [255, 253, 247, 238, 226, 210, 193, 173]);
    // Noise reads the seed after eight warps of 4096 steps each: these
    // bytes are Halo 2's image table's too (`0x00468d48` slot 8).
    assert_eq!(t.waves[8][..8], [220, 20, 6, 250, 75, 185, 52, 68]);
    // Jitter and wander share one builder entry (`0x001741e4`).
    assert_eq!(t.waves[9], t.waves[10]);
    // The slide: `x1 = 768 * 0.02734374813...` stores as 20.999998, so
    // entry 768 is 254, not 0.
    assert_eq!(t.waves[6][768], 254);
    // The warp rises from 0 to under 1, so the variable-period cosine
    // starts at its top as the plain one does.
    assert_eq!(t.waves[3][0], 255);
}

#[test]
fn a_wave_reads_25_6_entries_a_second_of_phase() {
    let t = tables();
    // 28 cycles in 1024 entries, 25.6 entries per unit of phase: a period
    // of the function is 0.7 of a cosine cycle.
    for phase in [0.0f32, 0.1, 0.37, 0.5, 0.71, 1.0, 1.4285714, 3.3] {
        let want = (f64::cos(std::f64::consts::TAU * 0.7 * f64::from(phase)) + 1.0) / 2.0;
        let got = wave(t, 2, phase).unwrap();
        assert!((got - want).abs() < 0.01, "phase {phase}: {got} want {want}");
    }
    assert_eq!(wave(t, 0, 0.3).unwrap(), 1.0);
    assert_eq!(wave(t, 1, 0.3).unwrap(), 0.0);
    assert_eq!(wave(t, 12, 0.3), Err(Decline::Curve));
}

#[test]
fn small_door_b_is_a_sawtooth_of_the_delay_mapped_by_table_1() {
    let b = small_door_export(1);
    for delay in [0.0f32, 0.1, 0.25, 0.3333, 0.34, 0.5, 0.66, 0.9, 1.0] {
        let mut host = Fake::new();
        host.imports.extend([(POSITION, 0.0), (LOCKED, 0.0), (DELAY, delay)]);
        let got = b.value(&mut host).unwrap();
        let (value, active) = small_door_b(delay);
        assert_eq!((got.value, got.active), (value, active), "delay {delay}");
    }
    // Two points worked by hand: 0.5 wraps to 0.1666..., entry 170 of 103
    // blended with 104 by 0.49998; 1.0 wraps to 0.3333..., entries 340, 341.
    let at = |delay: f32| {
        let mut host = Fake::new();
        host.imports.extend([(POSITION, 0.0), (LOCKED, 0.0), (DELAY, delay)]);
        b.value(&mut host).unwrap().value
    };
    assert_eq!(at(0.5), 0.405_882_33);
    assert_eq!(at(1.0), 0.576_470_6);
    assert_eq!(at(0.0), 0.0);
}

#[test]
fn small_door_c_adds_the_position_to_b_and_scales_to_fit() {
    let c = small_door_export(2);
    for (position, delay) in [(0.0f32, 0.0f32), (0.0, 0.5), (0.25, 0.5), (0.6, 0.9), (1.0, 0.0), (0.5, 1.0)] {
        let mut host = Fake::new();
        host.imports.extend([(POSITION, position), (LOCKED, 1.0), (DELAY, delay)]);
        let got = c.value(&mut host).unwrap();
        let (b, _) = small_door_b(delay);
        let (value, active) = small_door_c(position, b);
        assert_eq!((got.value, got.active), (value, active), "position {position} delay {delay}");
    }
    // Shut and idle, C holds its lower bound, inactive (the mustering
    // door's constant 0.35); open, it is 1.
    let mut host = Fake::new();
    host.imports.extend([(POSITION, 0.0), (LOCKED, 0.0), (DELAY, 0.0)]);
    assert_eq!(c.value(&mut host).unwrap(), Output { value: 0.35, active: false });
    let mut host = Fake::new();
    host.imports.extend([(POSITION, 1.0), (LOCKED, 0.0), (DELAY, 0.25)]);
    assert_eq!(c.value(&mut host).unwrap(), Output { value: 1.0, active: true });
}

#[test]
fn holo_sphere_c_is_six_steps_of_a_wave_times_the_power() {
    let p = Program {
        index: 2,
        inputs: [Some(4), Some(5), None, None],
        native_inputs: 0,
        functions: vec![Source::Export(0), Source::Export(1), Source::Carried(holo_c()), Source::Export(3)],
    };
    let c = Halo1Functions.decode(&p.encode()).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for power in [1.0f32, 0.5, 0.2] {
        for tick in 0..120 {
            let mut host = Fake::new();
            host.tick = tick;
            host.imports.extend([(4, 0.3), (5, power)]);
            let got = c.value(&mut host).unwrap();
            // Halo 1's steps: the wave at `2.5 * t`, times the power,
            // `floor(6 * x) * 0.2`, clipped to 0 to 1.
            let t = time(host.handle, tick);
            let w = f32_of(wave(tables(), 5, f32_of(2.5 * f64::from(t))).unwrap());
            let x = f32_of(f64::from(w) * f64::from(power));
            let x = f32_of((6.0 * f64::from(x)).floor() * f64::from(0.2f32));
            let (value, active) = if f64::from(1e-4f32) >= f64::from(x) { (0.0, false) } else { (x.min(1.0), true) };
            assert_eq!((got.value, got.active), (value, active), "power {power} tick {tick}");
            if power == 1.0 {
                seen.insert(got.value.to_bits());
            }
            // The edges move with the power: at half power the top step is
            // 0.6 (three of six).
            if power == 0.5 {
                assert!(got.value <= 0.6, "{}", got.value);
            }
        }
    }
    // At full power the steps reach several levels over four seconds.
    assert!(seen.len() >= 4, "{seen:?}");
}

#[test]
fn an_objects_pass_runs_once_a_tick_and_reads_its_inputs_then() {
    let b = small_door_export(1);
    let c = small_door_export(2);
    let mut host = Fake::new();
    host.imports.extend([(POSITION, 0.25), (LOCKED, 0.0), (DELAY, 0.5)]);
    let first = c.value(&mut host).unwrap();
    let asks = host.asks;
    // Later asks in the tick read the state: the input changing does not
    // move them, and no import is read again.
    host.imports.insert(POSITION, 0.9);
    assert_eq!(c.value(&mut host).unwrap(), first);
    assert_eq!(b.value(&mut host).unwrap().value, small_door_b(0.5).0);
    assert_eq!(host.asks, asks);
    // The next tick evaluates again.
    host.tick += 1;
    let next = c.value(&mut host).unwrap();
    assert_eq!((next.value, next.active), small_door_c(0.9, small_door_b(0.5).0));
    assert_eq!(host.state.tick, Some(host.tick));
}

#[test]
fn a_declined_input_leaves_the_state_as_it_was() {
    let c = small_door_export(2);
    let mut host = Fake::new();
    host.imports.extend([(POSITION, 0.25), (LOCKED, 0.0)]);
    assert_eq!(c.value(&mut host), Err(Decline::Import));
    assert_eq!(host.state, State::default());
}

/// The accumulator (flag bit 1) adds last tick's output and wraps by 1;
/// a function that turns off with an inactive one is inactive.
#[test]
fn an_accumulator_steps_each_tick_and_a_switch_reads_the_named_bit() {
    let step = Record { flags: 2, ..one_of(1) };
    // One, 1 every tick, switched by function 0.
    let gated = Record { turn_off_with: 0, ..one_of(0) };
    let p = |index| Program {
        index,
        inputs: [Some(4), None, None, None],
        native_inputs: 0,
        functions: vec![Source::Carried(step), Source::Carried(gated)],
    };
    let acc = Halo1Functions.decode(&p(0).encode()).unwrap();
    let sw = Halo1Functions.decode(&p(1).encode()).unwrap();
    let mut host = Fake::new();
    host.imports.insert(4, 0.375);
    let mut want = 0.0f32;
    for _ in 0..5 {
        want = f32_of((0.375 + f64::from(want)) % 1.0);
        assert_eq!(acc.value(&mut host).unwrap().value, want);
        host.tick += 1;
    }
    // The accumulator's bounds saw 0.375 (active), so the gated function
    // is on; an input of 0 turns the first off and the second with it,
    // whose value stays 1.
    assert_eq!(sw.value(&mut host).unwrap(), Output { value: 1.0, active: true });
    let mut host = Fake::new();
    host.imports.insert(4, 0.0);
    assert_eq!(sw.value(&mut host).unwrap(), Output { value: 1.0, active: false });
}

/// An object with an accumulator asks the library to run its pass every
/// tick (`Library::tick`), as Halo 1 steps it; one without does not, so
/// it costs nothing on ticks nothing reads it.
#[test]
fn only_an_accumulator_asks_for_every_tick() {
    let p = |functions: Vec<Source>| Program { index: 0, inputs: [Some(4), None, None, None], native_inputs: 0, functions };
    let acc = Record { flags: 2, ..one_of(1) };
    let asks = |p: Program| Halo1Functions.decode(&p.encode()).unwrap().every_tick();
    assert!(asks(p(vec![Source::Carried(acc)])));
    assert!(asks(p(vec![Source::Carried(one_of(1)), Source::Carried(acc)])));
    assert!(!asks(p(vec![Source::Carried(one_of(1)), Source::Export(5)])));
    for index in [1, 2] {
        assert!(!small_door_export(index).every_tick());
    }
}

#[test]
fn the_export_flag_is_the_engines() {
    assert_eq!(h1_contract::functions::EXPORT_FLAG, sim_objects::functions::native::NATIVE);
}

/// A vehicle input export decodes to Halo 1's vehicle input, and reads 0
/// and inactive for an object whose step has published nothing.
#[test]
fn a_vehicle_input_export_reads_the_published_input() {
    let input = Halo1Functions
        .decode(&h1_contract::functions::Input { slot: 1 }.encode())
        .expect("a vehicle input");
    assert!(!input.every_tick());
    let mut host = Fake::new();
    host.handle = 0xffff_fff0;
    assert_eq!(input.value(&mut host).unwrap(), Output { value: 0.0, active: false });
}

/// A carried function reads a vehicle input from the export's own value,
/// where it reads any other input from the export's import.
#[test]
fn a_carried_function_reads_a_vehicle_input_from_its_export() {
    let p = |native_inputs| Program {
        index: 0,
        inputs: [Some(4), None, None, None],
        native_inputs,
        functions: vec![Source::Carried(one_of(1))],
    };
    let mut host = Fake::new();
    host.imports.insert(4, 0.25);
    host.exports.insert(4, Output { value: 0.75, active: true });
    let read = |p: Program, host: &mut Fake| Halo1Functions.decode(&p.encode()).unwrap().value(host).unwrap().value;
    assert_eq!(read(p(0), &mut host), 0.25);
    let mut host2 = Fake::new();
    host2.imports.insert(4, 0.25);
    host2.exports.insert(4, Output { value: 0.75, active: true });
    assert_eq!(read(p(1), &mut host2), 0.75);
}
