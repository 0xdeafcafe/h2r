//! A Halo 3 vehicle's object functions beside its graph's object overlays,
//! so the converted vehicle's moving parts move (docs/games/h3/vehicles.md,
//! "Moving parts").
//!
//! Halo 3 and Halo 2 drive a wheel, a tread, a rotor, a flap or a barrel the
//! same way: an *object overlay* of the graph plays an animation at the value
//! of an object function (`obje` `functions`, an export name), which reads an
//! *import* of the vehicle's handlers (`left_tread_position`,
//! `front_left_tire_velocity`, `engine_rpm`, `thrust`, `hover`, `barrel_spin`,
//! `aiming_change`, `engine_power`, ...). Halo 2's handlers answer these
//! names too (V: Derelict's string table holds every import name Halo 3's
//! vehicle functions read), so an import carries as its name. What does not
//! carry by name is the function: the vehicle is written over a Halo 2
//! template whose own functions stay, and the overlays name Halo 3's.
//! [`wanted`] picks the Halo 3 functions the graph's overlays name (and the
//! ones those scale by or turn off with); [`records`] writes them as Halo 2
//! `functions` elements, after the template's. One the template already
//! exports keeps the template's.

use std::collections::BTreeSet;

use h3_map::tag::Struct;
use tags::defs::{self, Record, Str, StructDef, Val};
use tags::effects::function::{Function, FunctionType, HEADER_LEN, Set};

use crate::{Result, invalid};

/// Halo 2's function flags Halo 3's carry (invert, mapping does not control
/// active, always active, random time offset).
pub const FLAGS_H2: u32 = 0xf;

/// A Halo 3 object function (`vehi` `functions`, `0x2c` each).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FunctionSource {
    pub flags: u32,
    pub import: String,
    pub export: String,
    pub turn_off_with: String,
    pub minimum: f32,
    /// The mapping function's bytes, as Halo 3 stores them (big-endian).
    pub data: Vec<u8>,
    pub scale_by: String,
}

/// The functions of the Halo 3 object `s`, string ids through `strings`; one
/// whose export name the table does not know is left out.
pub fn read(s: &Struct, strings: &dyn Fn(u32) -> Option<String>) -> Vec<FunctionSource> {
    let Some(block) = s.block("functions") else { return Vec::new() };
    let text = |e: &Struct, name: &str| -> Option<String> {
        match e.int(name).unwrap_or(0) as u32 {
            0 => Some(String::new()),
            id => strings(id),
        }
    };
    block
        .iter()
        .filter_map(|e| {
            Some(FunctionSource {
                flags: e.int("flags").unwrap_or(0) as u32,
                import: text(e, "import_name")?,
                export: text(e, "export_name")?,
                turn_off_with: text(e, "turn_off_with")?,
                minimum: e.float("minimum_value").unwrap_or(0.0),
                data: e.data("default_function").map(|d| d.data.clone()).unwrap_or_default(),
                scale_by: text(e, "scale_by")?,
            })
        })
        .collect()
}

/// The functions of `all` that `names` ask for, with every function those
/// scale by or turn off with, in source order. A name no function exports is
/// left to the caller (the template may export it).
pub fn wanted<'a>(all: &'a [FunctionSource], names: &[String]) -> Vec<&'a FunctionSource> {
    let mut keep: BTreeSet<usize> = BTreeSet::new();
    let mut todo: Vec<String> = names.to_vec();
    while let Some(n) = todo.pop() {
        if n.is_empty() {
            continue;
        }
        for (i, f) in all.iter().enumerate() {
            if f.export == n && keep.insert(i) {
                todo.push(f.scale_by.clone());
                todo.push(f.turn_off_with.clone());
            }
        }
    }
    keep.into_iter().map(|i| &all[i]).collect()
}

/// Bytes of Halo 3's mapping function header: the type, flags and two
/// sub bytes, the output range's two floats at `+4` and `+8`, 16 bytes
/// this does not read, and at `+0x1c` the length of the sets that follow.
pub const H3_HEADER_LEN: usize = 0x20;

/// Halo 2's shape table (linear, sqrt, x^0.25, x^2, x^4, cosine ease) and
/// wave table (12 slots) sizes: a shape or wave byte past them is not a
/// Halo 2 one.
const SHAPES: u8 = 6;
const WAVES: u8 = 12;

/// Halo 3's mapping function bytes as a Halo 2 blob (V: the retail
/// `jpt!` player responses, docs/games/h3/weapons.md, "Effects and sounds" and "Not verified").
/// Halo 3 stores the function big-endian: a `0x20` byte header (byte 0 the
/// type, byte 1 the flags, the output range at `+4` and `+8`, the length
/// of the rest at `+0x1c`), then one set of per-type data, a second when
/// flag bit 0 (ranged) is set. A set is by type:
///
/// | Halo 3 type | A set | Halo 2 |
/// |---|---|---|
/// | 0 identity | none | identity |
/// | 1 constant | none (the value is the header's range) | constant, the raw-output flag nibble cleared so the range maps |
/// | 2 transition | a shape byte and 3 pad bytes, then `from`, `to` | transition, the shape in the header's sub byte |
/// | 3 periodic | a wave byte and 3 pad bytes, then frequency, phase, minimum, maximum | periodic, the wave in the sub byte |
/// | 8 multi-spline of one linear piece | a count of 1, a piece (a type byte 4 and 3 pad bytes, the end of its range at `FLT_MAX`, slope, intercept) | linear, which Halo 2's engine evaluates where it has no evaluator for type 8 |
///
/// The header's range and flags carry over. `None` for any other type (a
/// multi-spline of several pieces, a spline, a linear key), a shape or wave
/// past Halo 2's tables, a non-finite range or a length the header does
/// not state.
pub fn blob(h3: &[u8]) -> Option<Vec<u8>> {
    let be = |o: usize| h3.get(o..o + 4).map(|b| u32::from_be_bytes(b.try_into().expect("4")));
    let f = |o: usize| be(o).map(f32::from_bits).filter(|x| x.is_finite());
    if h3.len() < H3_HEADER_LEN || be(0x1c)? as usize != h3.len() - H3_HEADER_LEN {
        return None;
    }
    let flags = h3[1];
    let range = [f(4)?, f(8)?];
    let ranged = flags & 1 != 0;
    let sets = if ranged { 2 } else { 1 };
    let mut at = H3_HEADER_LEN;
    let mut read = Vec::new();
    for _ in 0..sets {
        let (kind, sub, set, used) = h3_set(h3, at)?;
        read.push((kind, sub, set));
        at += used;
    }
    if at != h3.len() || read.iter().any(|(k, ..)| *k != read[0].0) {
        return None;
    }
    let kind = read[0].0;
    let len = kind.blob_len()?;
    let mut out = Function {
        kind,
        flags: if kind == FunctionType::Constant { flags & 0x0f } else { flags },
        sub_types: [0, 0],
        range,
        unknown_0c: [0; 8],
        payload: vec![0; len - HEADER_LEN],
    };
    for i in 0..2 {
        // An unranged function's second set is never read: it repeats the first.
        let (_, sub, set) = &read[i.min(read.len() - 1)];
        out.sub_types[i] = *sub;
        out.write_set(i, set).ok()?;
    }
    Some(out.to_bytes())
}

/// The set of Halo 3's function bytes `h3` at `at`: the Halo 2 type it
/// becomes, the sub byte, the set and the bytes it takes.
fn h3_set(h3: &[u8], at: usize) -> Option<(FunctionType, u8, Set, usize)> {
    let f = |o: usize| h3.get(at + o..at + o + 4).map(|b| f32::from_bits(u32::from_be_bytes(b.try_into().expect("4"))));
    match h3[0] {
        0 => Some((FunctionType::Identity, 0, Set::Identity, 0)),
        1 => Some((FunctionType::Constant, 0, Set::Words(vec![0.0]), 0)),
        2 => {
            let shape = *h3.get(at)?;
            (shape < SHAPES).then_some(())?;
            Some((FunctionType::Transition, shape, Set::Transition { from: f(4)?, to: f(8)? }, 12))
        }
        3 => {
            let wave = *h3.get(at)?;
            (wave < WAVES).then_some(())?;
            let set = Set::Periodic { frequency: f(4)?, phase: f(8)?, minimum: f(12)?, maximum: f(16)? };
            Some((FunctionType::Periodic, wave, set, 20))
        }
        8 => {
            let count = h3.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().expect("4")))?;
            let end = f(8)?;
            // One linear piece (type 4) that runs to the end of the input.
            (count == 1 && h3.get(at + 4) == Some(&4) && end == f32::MAX).then_some(())?;
            Some((FunctionType::Linear, 0, Set::Linear { slope: f(12)?, intercept: f(16)? }, 20))
        }
        _ => None,
    }
}

/// A Halo 2 identity function over 0 to 1: what a function whose bytes do
/// not convert falls back to, so its overlay still follows its import.
pub fn identity() -> Vec<u8> {
    let len = FunctionType::Identity.blob_len().expect("identity has a length");
    Function {
        kind: FunctionType::Identity,
        flags: 0,
        sub_types: [0, 0],
        range: [0.0, 1.0],
        unknown_0c: [0; 8],
        payload: vec![0; len - HEADER_LEN],
    }
    .to_bytes()
}

/// Adds the Halo 3 functions `names` ask for to the template record `r`'s
/// `functions` block at `path` (`ed` is an element's definition), after the
/// template's, and names what it could not carry in `losses`.
pub fn records(
    r: &mut Record,
    ed: &StructDef,
    path: &str,
    all: &[FunctionSource],
    names: &[String],
    losses: &mut Vec<String>,
) -> Result<()> {
    let Some(Val::Block(mut have)) = r.at(path).cloned() else {
        return Err(invalid(format!("vehi {path}: not a block")));
    };
    let exported = |have: &[Record], name: &str| {
        have.iter().any(|e| matches!(e.get("output"), Some(Val::String(Str::Text(t))) if t == name))
    };
    let mut kept = Vec::new();
    for f in wanted(all, names) {
        if exported(&have[..], &f.export) {
            kept.push(f.export.clone());
            continue;
        }
        let mut e = defs::default_record(ed);
        let (bytes, converted) = match blob(&f.data) {
            Some(b) => (b, true),
            None => (identity(), false),
        };
        if !converted {
            losses.push(format!("function {}: its mapping bytes do not read as a Halo 2 function, an identity over 0 to 1 stands in", f.export));
        }
        if f.flags & !FLAGS_H2 != 0 {
            losses.push(format!("function {}: flags {:#x} have no Halo 2 bit", f.export, f.flags & !FLAGS_H2));
        }
        let put = |e: &mut Record, name: &str, v: Val| e.set(name, v).map_err(|x| invalid(format!("vehi {path}.{name}: {x}")));
        put(&mut e, "flags", Val::Flags(f.flags & FLAGS_H2))?;
        put(&mut e, "import_name", Val::text(&f.import))?;
        put(&mut e, "output", Val::text(&f.export))?;
        put(&mut e, "turn_off_with", Val::text(&f.turn_off_with))?;
        put(&mut e, "minimum_value", Val::Float(f.minimum))?;
        put(&mut e, "default_function", Val::Data(bytes))?;
        put(&mut e, "scale_by", Val::text(&f.scale_by))?;
        have.push(e);
    }
    if !kept.is_empty() {
        losses.push(format!("functions {} are the template's: it exports their names already", kept.join(", ")));
    }
    r.set(path, Val::Block(have)).map_err(|x| invalid(format!("vehi {path}: {x}")))
}
