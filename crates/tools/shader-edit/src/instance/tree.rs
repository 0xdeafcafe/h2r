//! A shader's animation tables as a tree of writes, and back.
//!
//! The tag keeps them as seven lists of packed ranges: level of detail,
//! layer, pass, implementation, then the writes, the curves each write
//! takes and the curves. Changing which slots are animated moves every
//! range after the change, so the tables are read whole, changed as a tree
//! and laid out again. A document that never does so keeps the tables it
//! read.

use map::FourCC;
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::shader::IndexRange;

use super::read::{block, int, part, range};
use super::template::Template;
use crate::{Refused, Result, refuse};

/// The five kinds of write an implementation has, by their field.
pub const WRITES: [&str; 5] = [
    "bitmap_animations",
    "render_state_animations",
    "stage_state_animations",
    "pixel_constant_animations",
    "vertex_constant_animations",
];
/// [`WRITES`]' index of a picture's frame and movement.
pub const BITMAPS: usize = 0;
/// [`WRITES`]' index of a pixel constant.
pub const PIXELS: usize = 3;
/// [`WRITES`]' index of a vertex constant.
pub const VERTICES: usize = 4;

/// Most writes a shader may unfold to.
const MAX_WRITES: usize = 1 << 16;

/// One write: where it goes, how, and the curves it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    /// The slot, state or register word.
    pub word: u16,
    /// The binding's third byte: a colour's lanes and transform.
    pub how: u8,
    /// (curve, component).
    pub sources: Vec<(i16, i16)>,
}

/// One implementation's writes, by [`WRITES`].
pub type Writes = [Vec<Write>; 5];

/// The tree: level of detail, layer, pass, implementation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub lods: Vec<Vec<Vec<Vec<Writes>>>>,
}

impl Tree {
    /// The tree of a compiled shader. A layer the shader does not mark as
    /// animated reads as one with no writes.
    pub fn read(compiled: &Record) -> Result<Self> {
        let layers = block(compiled, "layers")?;
        let passes = block(compiled, "passes")?;
        let implementations = block(compiled, "implementations")?;
        let bindings = block(compiled, "animations")?;
        let ranges = block(compiled, "property_ranges")?;
        let refs = block(compiled, "property_refs")?;
        let mut total = 0;
        let mut write = |b: &Record| -> Result<Write> {
            total += 1;
            if total > MAX_WRITES {
                return refuse("this shader's animation unfolds to too many writes");
            }
            let at = int(b, "property_range")? as usize;
            let Some(of) = ranges.get(at) else {
                return refuse("an animation names curves the shader does not have");
            };
            let sources = part(refs, range(of, "property_refs")?, "the curves' references")?
                .iter()
                .map(|r| Ok((int(r, "property")? as i16, int(r, "component")? as i16)))
                .collect::<Result<Vec<_>>>()?;
            Ok(Write {
                word: u16::from_le_bytes([int(b, "target")? as u8, int(b, "param_1")? as u8]),
                how: int(b, "param_2")? as u8,
                sources,
            })
        };
        let mut lods = Vec::new();
        for l in block(compiled, "lods")? {
            let mask = int(l, "layer_mask")?;
            let mut of_lod = Vec::new();
            for (layer, row) in part(layers, range(l, "layers")?, "the shader's layers")?
                .iter()
                .enumerate()
            {
                let mut of_layer = Vec::new();
                if layer < 32 && mask >> layer & 1 != 0 {
                    for p in part(passes, range(row, "passes")?, "the shader's passes")? {
                        let mut of_pass = Vec::new();
                        for i in part(
                            implementations,
                            range(p, "implementations")?,
                            "the shader's implementations",
                        )? {
                            let mut writes = Writes::default();
                            for (list, field) in writes.iter_mut().zip(WRITES) {
                                *list =
                                    part(bindings, range(i, field)?, "the shader's animations")?
                                        .iter()
                                        .map(&mut write)
                                        .collect::<Result<Vec<_>>>()?;
                            }
                            of_pass.push(writes);
                        }
                        of_layer.push(of_pass);
                    }
                }
                of_lod.push(of_layer);
            }
            lods.push(of_lod);
        }
        Ok(Self { lods })
    }

    /// The writes of one implementation, made when the shader has none
    /// there yet. The levels above it take the template's own shape, which
    /// is what the game walks beside them.
    pub fn writes_mut(
        &mut self,
        template: &Template,
        at: super::template::PassAt,
        implementation: usize,
    ) -> &mut Writes {
        for (lod, &layers) in template.layers().iter().enumerate() {
            if self.lods.len() <= lod {
                self.lods.push(Vec::new());
            }
            if self.lods[lod].len() < layers {
                self.lods[lod].resize(layers, Vec::new());
            }
        }
        let of_layer = &mut self.lods[at.lod][at.layer];
        for pass in of_layer.len()..=at.pass {
            let count = template.implementations(super::template::PassAt { pass, ..at });
            of_layer.push(vec![Writes::default(); count]);
        }
        let of_pass = &mut of_layer[at.pass];
        if of_pass.len() <= implementation {
            of_pass.resize(implementation + 1, Writes::default());
        }
        &mut of_pass[implementation]
    }

    /// Every write, with [`WRITES`]' index of its kind.
    pub fn each(&self) -> impl Iterator<Item = (usize, &Write)> {
        self.lods
            .iter()
            .flatten()
            .flatten()
            .flatten()
            .flat_map(|w| {
                w.iter()
                    .enumerate()
                    .flat_map(|(kind, list)| list.iter().map(move |w| (kind, w)))
            })
    }

    /// Every write, to change.
    pub fn each_mut(&mut self) -> impl Iterator<Item = (usize, &mut Write)> {
        self.lods
            .iter_mut()
            .flatten()
            .flatten()
            .flatten()
            .flat_map(|w| {
                w.iter_mut()
                    .enumerate()
                    .flat_map(|(kind, list)| list.iter_mut().map(move |w| (kind, w)))
            })
    }

    /// Drops the writes `keep` answers false for.
    pub fn retain(&mut self, mut keep: impl FnMut(usize, &Write) -> bool) {
        for writes in self.lods.iter_mut().flatten().flatten().flatten() {
            for (kind, list) in writes.iter_mut().enumerate() {
                list.retain(|w| keep(kind, w));
            }
        }
    }

    /// Lays the tree out in the compiled shader's tables. The same rows are
    /// laid out once and shared, as the game's own tag tool shares them.
    pub fn write(&self, compiled: &mut Record) -> Result<()> {
        let mut out = Tables::default();
        if self.each().next().is_some() {
            for lod in &self.lods {
                let mut mask = 0u32;
                let mut layers = Vec::new();
                for (layer, passes) in lod.iter().enumerate() {
                    let busy = passes
                        .iter()
                        .flatten()
                        .flatten()
                        .any(|list| !list.is_empty());
                    if !busy {
                        layers.push(0);
                        continue;
                    }
                    if layer >= 32 {
                        return refuse("a shader animates its first 32 layers at most");
                    }
                    mask |= 1 << layer;
                    let mut rows = Vec::new();
                    for implementations in passes {
                        let mut of_pass = Vec::new();
                        for writes in implementations {
                            let mut ranges = [0u16; 5];
                            for (slot, list) in ranges.iter_mut().zip(writes) {
                                let list = list
                                    .iter()
                                    .map(|w| out.binding(w))
                                    .collect::<Result<Vec<_>>>()?;
                                *slot = share(&mut out.bindings, &list, "animations")?;
                            }
                            of_pass.push(ranges);
                        }
                        rows.push(share(
                            &mut out.implementations,
                            &of_pass,
                            "implementations",
                        )?);
                    }
                    layers.push(share(&mut out.passes, &rows, "passes")?);
                }
                let layers = share(&mut out.layers, &layers, "layers")?;
                out.lods.push((mask, layers));
            }
        }
        out.store(compiled)
    }
}

/// The seven tables, being laid out.
#[derive(Default)]
struct Tables {
    lods: Vec<(u32, u16)>,
    layers: Vec<u16>,
    passes: Vec<u16>,
    implementations: Vec<[u16; 5]>,
    bindings: Vec<[u8; 4]>,
    ranges: Vec<u16>,
    refs: Vec<(i16, i16)>,
}

impl Tables {
    fn binding(&mut self, w: &Write) -> Result<[u8; 4]> {
        let refs = share(&mut self.refs, &w.sources, "curve references")?;
        let at = match self.ranges.iter().position(|r| *r == refs) {
            Some(at) => at,
            None => {
                self.ranges.push(refs);
                self.ranges.len() - 1
            }
        };
        let Ok(at) = u8::try_from(at) else {
            return refuse("this shader has as many animated slots as its tables hold");
        };
        let [target, param] = w.word.to_le_bytes();
        Ok([target, param, w.how, at])
    }

    fn store(self, compiled: &mut Record) -> Result<()> {
        let def = compiled_def()?;
        let ints = |fields: &[(&str, i64)]| -> Vec<(String, Val)> {
            fields
                .iter()
                .map(|(n, v)| ((*n).to_owned(), Val::Int(*v)))
                .collect()
        };
        let mut set = |name: &str, rows: Vec<Vec<(String, Val)>>| -> Result<()> {
            let Some(child) = def.child(name) else {
                return refuse(format!("the shader definition has no list `{name}`"));
            };
            let list = rows
                .into_iter()
                .map(|fields| {
                    let mut r = defs::default_record(child);
                    for (field, v) in fields {
                        r.set(&field, v).map_err(|e| Refused(e.to_string()))?;
                    }
                    Ok(r)
                })
                .collect::<Result<Vec<_>>>()?;
            compiled
                .set(name, Val::Block(list))
                .map_err(|e| Refused(e.to_string()))
        };
        set(
            "lods",
            self.lods
                .iter()
                .map(|(m, r)| ints(&[("layer_mask", i64::from(*m)), ("layers", i64::from(*r))]))
                .collect(),
        )?;
        set(
            "layers",
            self.layers
                .iter()
                .map(|r| ints(&[("passes", i64::from(*r))]))
                .collect(),
        )?;
        set(
            "passes",
            self.passes
                .iter()
                .map(|r| ints(&[("implementations", i64::from(*r))]))
                .collect(),
        )?;
        set(
            "implementations",
            self.implementations
                .iter()
                .map(|row| {
                    WRITES
                        .iter()
                        .zip(row)
                        .map(|(n, r)| ((*n).to_owned(), Val::Int(i64::from(*r))))
                        .collect()
                })
                .collect(),
        )?;
        set(
            "animations",
            self.bindings
                .iter()
                .map(|[target, one, two, at]| {
                    ints(&[
                        ("target", i64::from(*target)),
                        ("param_1", i64::from(*one)),
                        ("param_2", i64::from(*two)),
                        ("property_range", i64::from(*at)),
                    ])
                })
                .collect(),
        )?;
        set(
            "property_ranges",
            self.ranges
                .iter()
                .map(|r| ints(&[("property_refs", i64::from(*r))]))
                .collect(),
        )?;
        set(
            "property_refs",
            self.refs
                .iter()
                .map(|(p, c)| ints(&[("property", i64::from(*p)), ("component", i64::from(*c))]))
                .collect(),
        )
    }
}

/// The compiled shader's definition.
pub(super) fn compiled_def() -> Result<&'static StructDef> {
    match Defs::builtin()
        .group(FourCC(*b"shad"))
        .and_then(|d| d.child("postprocess"))
    {
        Some(d) => Ok(d),
        None => refuse("the shader definition is not installed"),
    }
}

/// `rows` in `list`, where they already stand together or at the end, as a
/// packed range.
fn share<T: PartialEq + Clone>(list: &mut Vec<T>, rows: &[T], what: &str) -> Result<u16> {
    if rows.is_empty() {
        return Ok(0);
    }
    let start = match list.windows(rows.len()).position(|w| w == rows) {
        Some(at) => at,
        None => {
            list.extend_from_slice(rows);
            list.len() - rows.len()
        }
    };
    if start > 0x1ff || rows.len() > 0x7f {
        return refuse(format!("this shader has as many {what} as its tables hold"));
    }
    Ok(IndexRange {
        start: start as u16,
        count: rows.len() as u8,
    }
    .encode())
}
