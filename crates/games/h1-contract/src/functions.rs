//! Halo 1's object functions carried with a converted object, for the ones
//! Halo 2's function shapes cannot express
//! (docs/engine/sim-objects/object-functions-native.md, "Halo 1"):
//! `h1_objects::functions` writes them,
//! `h1_sim::functions` evaluates them with Halo 1's own formulas through the
//! engine's native function seam (`sim_objects::functions::native`).
//!
//! A carried output is an ordinary `obje +0x64` element (export `b_out`, ...)
//! whose flags have bit 31 ([`EXPORT_FLAG`]) and whose function data is
//! [`Program::encode`]'s:
//!
//! | Bytes | Holds |
//! |---|---|
//! | `+0x00` | a Halo 2 function header Halo 2 answers 0 for: type [`HALO2_KIND`] (no Halo 2 type; `0x0013b390` answers 0), range 0 to 0 |
//! | `+0x0c` | [`MAGIC`] `H1FN` |
//! | `+0x10` | `u8` [`VERSION`], `u8` the export's function (0 to 3), `u8` the functions' count, `u8` the inputs read from a vehicle input export (bit `k` input `k`, [`Program::native_inputs`]) |
//! | `+0x14` | four `u16`: for Halo 1's inputs A to D, the index in `obje +0x64` of the export whose import (`+4`) is that input's Halo 2 name (or, with its bit at `+0x13`, the vehicle input export whose own value it is), or [`NO_EXPORT`] (reads 0) |
//! | `+0x1c` | four `u16`: for Halo 1's functions 0 to 3, [`CARRIED`] (its [`Record`] follows), the index of the Halo 2 export that converts it, or [`NO_EXPORT`] (none) |
//! | `+0x24` | each carried function's [`Record`], [`RECORD_LEN`] bytes, in function order |
//!
//! A [`Record`] is Halo 1's function element (`obje +0x15c`, `0x168` bytes)
//! as the evaluator `0x0008bd50` reads it: bytes `0x00..0x3c`, then the four
//! words the tag build computes at `0x138..0x148`.
//!
//! A vehicle input is an export (`a_in` to `d_in`) with [`EXPORT_FLAG`]
//! whose data is [`Input::encode`]'s: the same Halo 2 header, [`INPUT_MAGIC`]
//! `H1VI` at `+0x0c`, then `u8` [`VERSION`] and `u8` the input (0 to 3) at
//! `+0x10`. Its value is Halo 1's vehicle function export `0x35a70` for that
//! input, as the vehicle's step publishes it (`h1_sim::outputs`): what a
//! Halo 1 vehicle's object writes at `+0xd4 + 4 * input`.

/// `obje +0x64` element flags bit 31: `sim_objects::functions::native::NATIVE`.
pub const EXPORT_FLAG: u32 = 1 << 31;
/// Byte 0 of the data: a function type Halo 2 has none of. Halo 2's curve
/// (`0x0013b390`, `sim_objects::functions::curve`) answers 0 for it, so a
/// path that does not know the mark reads the export as 0.
pub const HALO2_KIND: u8 = 0x80;
/// Bytes of the Halo 2 header (`tags::effects::function::HEADER_LEN`).
pub const HEADER_LEN: usize = 0x14;
/// `+0x0c`.
pub const MAGIC: [u8; 4] = *b"H1FN";
pub const VERSION: u8 = 1;
/// A function slot whose [`Record`] the data carries.
pub const CARRIED: u16 = 0xfffe;
/// No export: an input that reads 0, a function with no output.
pub const NO_EXPORT: u16 = 0xffff;
/// Bytes of one carried [`Record`].
pub const RECORD_LEN: usize = 0x4c;
/// Halo 1's functions an object has at most (outputs A to D).
pub const FUNCTIONS: usize = 4;
/// Bytes of one Halo 1 function element (`obje +0x158` block).
pub const ELEMENT_LEN: usize = 0x168;
/// `+0x0c` of a vehicle input's data ([`Input`]).
pub const INPUT_MAGIC: [u8; 4] = *b"H1VI";
/// Bytes of a vehicle input's data.
pub const INPUT_LEN: usize = HEADER_LEN + 4;

/// One Halo 1 object function, as the evaluator `0x0008bd50` reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Record {
    /// `+0x00`: bit 0 invert, bit 1 additive, bit 2 always active.
    pub flags: u32,
    /// `+0x04`: the period, seconds (the evaluator reads
    /// [`Self::inverse_period`]).
    pub period: f32,
    /// `+0x08`: the slot that divides the frequency (0 none, 1 to 4 inputs
    /// A to D, 5 to 8 outputs A to D, as every slot below).
    pub scale_period_by: u16,
    /// `+0x0a`: 0 one, 1 zero, 2 to 11 the waves.
    pub function: u16,
    /// `+0x0c`: the slot the wave is multiplied by.
    pub scale_function_by: u16,
    /// `+0x0e`, `+0x10`, `+0x14`: the wobble's wave, its time factor, its
    /// magnitude (0: none).
    pub wobble_function: u16,
    pub wobble_period: f32,
    pub wobble_magnitude: f32,
    /// `+0x18`: when not 0, the value is 1 above it and 0 otherwise.
    pub square_threshold: f32,
    /// `+0x1c`: steps (more than 1: floored to steps).
    pub step_count: i16,
    /// `+0x1e`: the map-to table (0 linear).
    pub map_to: u16,
    /// `+0x20`: sawtooth count (the evaluator reads
    /// [`Self::inverse_sawtooth`]).
    pub sawtooth_count: i16,
    /// `+0x22`: the slot added, `+0x24`: the slot the result is multiplied by.
    pub add: u16,
    pub scale_result_by: u16,
    /// `+0x26`: 0 clip, 1 clip and normalise, 2 scale to fit; `+0x28` the
    /// bounds.
    pub bounds_mode: u16,
    pub bounds: [f32; 2],
    /// `+0x36`: the function whose active bit gates this one, -1 none.
    pub turn_off_with: i16,
    /// `+0x38`: a positive one multiplies the mapped value.
    pub result_scale: f32,
    /// `+0x138`: `1 / (bounds[1] - bounds[0])`.
    pub inverse_bounds: f32,
    /// `+0x13c`: `1 / (sawtooth_count - 1)`, 0 for none.
    pub inverse_sawtooth: f32,
    /// `+0x140`: `1 / (step_count - 1)`, 0 for none.
    pub inverse_step: f32,
    /// `+0x144`: `1 / period`.
    pub inverse_period: f32,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(b, at))
}

impl Record {
    /// The record from bytes laid out as Halo 1's element up to `0x3c`,
    /// with the four computed words at `tail`.
    fn read_at(b: &[u8], tail: usize) -> Record {
        Record {
            flags: u32_at(b, 0),
            period: f32_at(b, 4),
            scale_period_by: u16_at(b, 8),
            function: u16_at(b, 0xa),
            scale_function_by: u16_at(b, 0xc),
            wobble_function: u16_at(b, 0xe),
            wobble_period: f32_at(b, 0x10),
            wobble_magnitude: f32_at(b, 0x14),
            square_threshold: f32_at(b, 0x18),
            step_count: u16_at(b, 0x1c) as i16,
            map_to: u16_at(b, 0x1e),
            sawtooth_count: u16_at(b, 0x20) as i16,
            add: u16_at(b, 0x22),
            scale_result_by: u16_at(b, 0x24),
            bounds_mode: u16_at(b, 0x26),
            bounds: [f32_at(b, 0x28), f32_at(b, 0x2c)],
            turn_off_with: u16_at(b, 0x36) as i16,
            result_scale: f32_at(b, 0x38),
            inverse_bounds: f32_at(b, tail),
            inverse_sawtooth: f32_at(b, tail + 4),
            inverse_step: f32_at(b, tail + 8),
            inverse_period: f32_at(b, tail + 0xc),
        }
    }

    /// The record of a Halo 1 function element (`ELEMENT_LEN` bytes).
    pub fn from_element(element: &[u8]) -> Option<Record> {
        (element.len() >= ELEMENT_LEN).then(|| Record::read_at(element, 0x138))
    }

    /// The record from its carried bytes ([`Self::to_bytes`]).
    pub fn from_bytes(b: &[u8]) -> Option<Record> {
        (b.len() >= RECORD_LEN).then(|| Record::read_at(b, 0x3c))
    }

    /// The carried bytes: Halo 1's layout to `0x3c`, then the four computed
    /// words.
    pub fn to_bytes(&self) -> [u8; RECORD_LEN] {
        let mut b = [0u8; RECORD_LEN];
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(0, &self.flags.to_le_bytes());
        put(4, &self.period.to_le_bytes());
        put(8, &self.scale_period_by.to_le_bytes());
        put(0xa, &self.function.to_le_bytes());
        put(0xc, &self.scale_function_by.to_le_bytes());
        put(0xe, &self.wobble_function.to_le_bytes());
        put(0x10, &self.wobble_period.to_le_bytes());
        put(0x14, &self.wobble_magnitude.to_le_bytes());
        put(0x18, &self.square_threshold.to_le_bytes());
        put(0x1c, &self.step_count.to_le_bytes());
        put(0x1e, &self.map_to.to_le_bytes());
        put(0x20, &self.sawtooth_count.to_le_bytes());
        put(0x22, &self.add.to_le_bytes());
        put(0x24, &self.scale_result_by.to_le_bytes());
        put(0x26, &self.bounds_mode.to_le_bytes());
        put(0x28, &self.bounds[0].to_le_bytes());
        put(0x2c, &self.bounds[1].to_le_bytes());
        put(0x36, &self.turn_off_with.to_le_bytes());
        put(0x38, &self.result_scale.to_le_bytes());
        put(0x3c, &self.inverse_bounds.to_le_bytes());
        put(0x40, &self.inverse_sawtooth.to_le_bytes());
        put(0x44, &self.inverse_step.to_le_bytes());
        put(0x48, &self.inverse_period.to_le_bytes());
        b
    }

    /// The slots (1 to 8) the function reads: scale period by, scale
    /// function by, add, scale result by, where not 0.
    pub fn slots(&self) -> impl Iterator<Item = u16> {
        [self.scale_period_by, self.scale_function_by, self.add, self.scale_result_by]
            .into_iter()
            .filter(|&s| s != 0)
    }
}

/// What one of the object's Halo 1 functions is to the programme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// Carried: evaluated with Halo 1's formulas.
    Carried(Record),
    /// Converted to the Halo 2 export at this index of `obje +0x64`.
    Export(u16),
    /// No output.
    None,
}

/// One carried export's data: which function it answers and the object's
/// functions and inputs.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// The function this export answers (0 to 3).
    pub index: u8,
    /// Inputs A to D: the export whose import names it, or `None` (0).
    pub inputs: [Option<u16>; FUNCTIONS],
    /// Bit `k`: input `k`'s export is a vehicle input ([`Input`]), read
    /// as the export's own value rather than its import's.
    pub native_inputs: u8,
    /// The object's functions, at most [`FUNCTIONS`].
    pub functions: Vec<Source>,
}

impl Program {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_LEN];
        b[0] = HALO2_KIND;
        b[0xc..0x10].copy_from_slice(&MAGIC);
        b[0x10] = VERSION;
        b[0x11] = self.index;
        b[0x12] = self.functions.len() as u8;
        b[0x13] = self.native_inputs & 0xf;
        for i in self.inputs {
            b.extend(i.unwrap_or(NO_EXPORT).to_le_bytes());
        }
        for k in 0..FUNCTIONS {
            let word = match self.functions.get(k) {
                Some(Source::Carried(_)) => CARRIED,
                Some(Source::Export(i)) => *i,
                Some(Source::None) | None => NO_EXPORT,
            };
            b.extend(word.to_le_bytes());
        }
        for f in &self.functions {
            if let Source::Carried(r) = f {
                b.extend(r.to_bytes());
            }
        }
        b
    }

    /// The programme in `data`, or `None` when the bytes are not one
    /// (another game's, or malformed).
    pub fn decode(data: &[u8]) -> Option<Program> {
        if data.len() < HEADER_LEN + 0x10 || data[0] != HALO2_KIND || data[0xc..0x10] != MAGIC || data[0x10] != VERSION {
            return None;
        }
        let index = data[0x11];
        let count = usize::from(data[0x12]);
        let native_inputs = data[0x13] & 0xf;
        if count > FUNCTIONS || usize::from(index) >= count {
            return None;
        }
        let word = |k: usize| u16_at(data, HEADER_LEN + 2 * k);
        let inputs = std::array::from_fn(|k| Some(word(k)).filter(|&w| w != NO_EXPORT));
        let mut at = HEADER_LEN + 0x10;
        let mut functions = Vec::with_capacity(count);
        for k in 0..count {
            functions.push(match word(FUNCTIONS + k) {
                CARRIED => {
                    let r = Record::from_bytes(data.get(at..)?)?;
                    at += RECORD_LEN;
                    Source::Carried(r)
                }
                NO_EXPORT => Source::None,
                i => Source::Export(i),
            });
        }
        matches!(functions[usize::from(index)], Source::Carried(_)).then_some(Program {
            index,
            inputs,
            native_inputs,
            functions,
        })
    }

    /// Whether input `k` (0 to 3) is read from a vehicle input export.
    pub fn native_input(&self, k: usize) -> bool {
        k < FUNCTIONS && self.native_inputs >> k & 1 != 0
    }
}

/// A vehicle input export's data: Halo 1's vehicle input `slot` (A to D,
/// 0 to 3), the value `0x35a70` writes at object `+0xd4 + 4 * slot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub slot: u8,
}

impl Input {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![0u8; INPUT_LEN];
        b[0] = HALO2_KIND;
        b[0xc..0x10].copy_from_slice(&INPUT_MAGIC);
        b[0x10] = VERSION;
        b[0x11] = self.slot;
        b
    }

    /// The input in `data`, or `None` when the bytes are not one.
    pub fn decode(data: &[u8]) -> Option<Input> {
        if data.len() < INPUT_LEN || data[0] != HALO2_KIND || data[0xc..0x10] != INPUT_MAGIC || data[0x10] != VERSION {
            return None;
        }
        let slot = data[0x11];
        (usize::from(slot) < FUNCTIONS).then_some(Input { slot })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a50's small door output B, as its element holds it: one, scaled by
    /// input C, a sawtooth of 4, map-to table 1, clip 0 to 1.
    fn small_door_b() -> Record {
        Record {
            period: 1.0,
            scale_function_by: 3,
            map_to: 1,
            sawtooth_count: 4,
            bounds: [0.0, 1.0],
            turn_off_with: -1,
            inverse_bounds: 1.0,
            inverse_sawtooth: 1.0 / 3.0,
            inverse_period: 1.0,
            ..Record::default()
        }
    }

    #[test]
    fn a_record_reads_from_halo_1s_element_and_round_trips() {
        let r = small_door_b();
        let mut element = vec![0u8; ELEMENT_LEN];
        let carried = r.to_bytes();
        element[..0x3c].copy_from_slice(&carried[..0x3c]);
        element[0x138..0x148].copy_from_slice(&carried[0x3c..]);
        assert_eq!(Record::from_element(&element), Some(r));
        assert_eq!(Record::from_bytes(&carried), Some(r));
        assert_eq!(r.slots().collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn a_programme_round_trips_and_its_header_is_no_halo_2_type() {
        let p = Program {
            index: 1,
            inputs: [Some(4), None, Some(5), None],
            native_inputs: 0b100,
            functions: vec![Source::Export(0), Source::Carried(small_door_b()), Source::None],
        };
        let b = p.encode();
        assert_eq!(b.len(), HEADER_LEN + 0x10 + RECORD_LEN);
        assert_eq!(b[0], HALO2_KIND);
        // Range 0 to 0: Halo 2 maps its 0 onto 0.
        assert!(b[4..0xc].iter().all(|&x| x == 0));
        assert_eq!(Program::decode(&b), Some(p.clone()));
        // An export must answer a carried function; other bytes are not one.
        let mut wrong = p.clone();
        wrong.index = 0;
        assert_eq!(Program::decode(&wrong.encode()), None);
        let mut other = b.clone();
        other[0xc] = b'X';
        assert_eq!(Program::decode(&other), None);
        assert_eq!(Program::decode(&b[..b.len() - 1]), None);
        assert!(p.native_input(2) && !p.native_input(0));
    }

    #[test]
    fn a_vehicle_input_round_trips_and_is_no_programme() {
        let i = Input { slot: 2 };
        let b = i.encode();
        assert_eq!(b.len(), INPUT_LEN);
        assert_eq!(b[0], HALO2_KIND);
        assert!(b[4..0xc].iter().all(|&x| x == 0), "range 0 to 0");
        assert_eq!(Input::decode(&b), Some(i));
        assert_eq!(Program::decode(&b), None);
        let p = Program { index: 0, inputs: [None; 4], native_inputs: 0, functions: vec![Source::Carried(small_door_b())] };
        assert_eq!(Input::decode(&p.encode()), None);
        // An input past D is not one.
        assert_eq!(Input::decode(&Input { slot: 4 }.encode()), None);
    }
}
