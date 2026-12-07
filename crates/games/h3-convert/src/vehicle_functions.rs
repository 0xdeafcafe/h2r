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
use tags::effects::function::{Function, FunctionType, HEADER_LEN};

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

/// Halo 3's mapping function bytes as a Halo 2 blob. Both are one layout (a
/// `0x14` header, two sets of per-type data: `tags::effects::function`),
/// Halo 3's floats big-endian: the header's range (`+4`, `+8`) and every word
/// of the sets swap, the type, flags and sub types (`+0..+4`) and the
/// header's last eight bytes (`+0xc`) stay. `None` when the result is not a
/// blob of its type's length (a layout Halo 3 changed).
pub fn blob(h3: &[u8]) -> Option<Vec<u8>> {
    if h3.len() < HEADER_LEN || (h3.len() - HEADER_LEN) % 4 != 0 {
        return None;
    }
    let mut out = h3.to_vec();
    for w in (4..0xc).step_by(4).chain((HEADER_LEN..out.len()).step_by(4)) {
        out[w..w + 4].reverse();
    }
    let f = Function::parse(&out).ok()?;
    f.range[0].is_finite().then_some(())?;
    f.range[1].is_finite().then_some(())?;
    Some(out)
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
