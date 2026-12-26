//! What a shader's template (`stem`) and its passes (`spas`) say about the
//! shader's slots: which pass of which layer reads each one, and through
//! what. The template is only read; a shader's document never writes one.

use std::collections::BTreeMap;

use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::defs::{self, Defs, Record};
use tags::repo::{LooseTag, TagKey};

use super::read::{block, int, named, part, range};
use crate::{Refused, Result, refuse};

/// The template group.
pub const STEM: FourCC = FourCC(*b"stem");
/// The pass group.
pub const SPAS: FourCC = FourCC(*b"spas");

/// Most rows one template may unfold to: ranges can name the same rows
/// again, so a small tag could otherwise unfold without end.
const MAX_ROWS: usize = 1 << 16;

/// Which of a shader's three lists a slot is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    Bitmap,
    Colour,
    Vector,
}

impl SlotKind {
    /// In a sentence, with a capital.
    pub fn label(self) -> &'static str {
        match self {
            Self::Bitmap => "Bitmap",
            Self::Colour => "Colour",
            Self::Vector => "Vector",
        }
    }
}

/// One slot of a shader: a picture, a colour or four numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Slot {
    pub kind: SlotKind,
    pub index: usize,
}

impl Slot {
    pub fn new(kind: SlotKind, index: usize) -> Self {
        Self { kind, index }
    }
}

/// A pass of the template by where it draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PassAt {
    pub lod: usize,
    pub layer: usize,
    pub pass: usize,
}

/// One place a slot is read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    pub at: PassAt,
    pub implementation: usize,
    /// The binding's word: the register it writes and how
    /// (docs/formats/tags/shader-instances.md, "Parameter bindings").
    pub word: u16,
    /// A colour's lane mask.
    pub lanes: u8,
    /// In words: `texture stage 1`, `final combiner c0`.
    pub reads: String,
}

/// How many slots of each kind a template reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub bitmaps: usize,
    pub colours: usize,
    pub vectors: usize,
}

impl Counts {
    pub fn of(self, kind: SlotKind) -> usize {
        match kind {
            SlotKind::Bitmap => self.bitmaps,
            SlotKind::Colour => self.colours,
            SlotKind::Vector => self.vectors,
        }
    }
}

/// A template, read for its shaders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub key: TagKey,
    uses: BTreeMap<Slot, Vec<Use>>,
    /// Each pass's tag.
    passes: BTreeMap<PassAt, String>,
    /// The implementations of each pass.
    implementations: BTreeMap<PassAt, usize>,
    /// The layers of each level of detail, drawn or not.
    layers: Vec<usize>,
    /// What did not read, each in a sentence.
    pub problems: Vec<String>,
}

impl Template {
    /// Reads a template. `pass` hands over the pass tags it names; one it
    /// does not have leaves that pass's stages unnamed and says so in
    /// [`Template::problems`].
    pub fn read(tag: &LooseTag, pass: &mut dyn FnMut(&TagKey) -> Option<LooseTag>) -> Result<Self> {
        if tag.key.group != STEM {
            return refuse(format!("{} is not a shader template", tag.key));
        }
        let record = decoded(tag)?;
        let Some(compiled) = block(&record, "postprocess")?.first() else {
            return refuse("this template has nothing compiled in it");
        };
        let mut out = Self {
            key: tag.key.clone(),
            uses: BTreeMap::new(),
            passes: BTreeMap::new(),
            implementations: BTreeMap::new(),
            layers: Vec::new(),
            problems: Vec::new(),
        };
        let mut stages: BTreeMap<TagKey, Option<Vec<Stages>>> = BTreeMap::new();
        let mut rows = 0;
        let layers = block(compiled, "layers")?;
        let passes = block(compiled, "passes")?;
        let implementations = block(compiled, "implementations")?;
        let bindings = block(compiled, "bindings")?;
        for (lod, l) in block(compiled, "lods")?.iter().enumerate() {
            let mask = int(l, "layer_mask")?;
            let of_lod = part(layers, range(l, "layers")?, "the template's layers")?;
            out.layers.push(of_lod.len());
            for (layer, row) in of_lod.iter().enumerate() {
                if layer >= 32 || mask >> layer & 1 == 0 {
                    continue;
                }
                let of_layer = part(passes, range(row, "passes")?, "the template's passes")?;
                for (index, p) in of_layer.iter().enumerate() {
                    let at = PassAt {
                        lod,
                        layer,
                        pass: index,
                    };
                    let key = named(p.get("pass")).map(|path| TagKey::new(SPAS, path));
                    out.passes
                        .insert(at, key.as_ref().map(|k| k.path.clone()).unwrap_or_default());
                    let found = match &key {
                        Some(k) => stages
                            .entry(k.clone())
                            .or_insert_with(|| match pass(k).map(|t| Stages::read(&t)) {
                                Some(Ok(s)) => Some(s),
                                Some(Err(e)) => {
                                    out.problems.push(format!("{k}: {e}"));
                                    None
                                }
                                None => {
                                    out.problems.push(format!(
                                        "{k} is not here, so its stages are not named"
                                    ));
                                    None
                                }
                            })
                            .clone(),
                        None => None,
                    };
                    let of_pass = part(
                        implementations,
                        range(p, "implementations")?,
                        "the template's implementations",
                    )?;
                    out.implementations.insert(at, of_pass.len());
                    for (implementation, i) in of_pass.iter().enumerate() {
                        for (kind, field) in [
                            (SlotKind::Bitmap, "bitmaps"),
                            (SlotKind::Colour, "pixel_constants"),
                            (SlotKind::Vector, "vertex_constants"),
                        ] {
                            for b in part(bindings, range(i, field)?, "the template's bindings")? {
                                rows += 1;
                                if rows > MAX_ROWS {
                                    return refuse("this template unfolds to too many rows");
                                }
                                let word = int(b, "target")? as u16;
                                let lanes = int(b, "lane_mask")? as u8;
                                let slot = Slot::new(kind, int(b, "source")? as usize);
                                let reads = match kind {
                                    SlotKind::Bitmap => {
                                        stage_words(found.as_deref(), implementation, word as u8)
                                    }
                                    SlotKind::Colour => colour_words(word),
                                    SlotKind::Vector => vector_words(word),
                                };
                                out.uses.entry(slot).or_default().push(Use {
                                    at,
                                    implementation,
                                    word,
                                    lanes,
                                    reads,
                                });
                            }
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// Where a slot is read, by level of detail, layer and pass.
    pub fn uses(&self, slot: Slot) -> &[Use] {
        self.uses.get(&slot).map_or(&[], Vec::as_slice)
    }

    /// The passes and their tags, in drawing order.
    pub fn passes(&self) -> impl Iterator<Item = (PassAt, &str)> {
        self.passes.iter().map(|(at, name)| (*at, name.as_str()))
    }

    /// The implementations a pass has.
    pub fn implementations(&self, at: PassAt) -> usize {
        self.implementations.get(&at).copied().unwrap_or(0)
    }

    /// The layers of each level of detail.
    pub fn layers(&self) -> &[usize] {
        &self.layers
    }

    /// The slots a shader needs for this template to find every one it
    /// reads.
    pub fn counts(&self) -> Counts {
        let of = |kind| {
            self.uses
                .keys()
                .filter(|s| s.kind == kind)
                .map(|s| s.index + 1)
                .max()
                .unwrap_or(0)
        };
        Counts {
            bitmaps: of(SlotKind::Bitmap),
            colours: of(SlotKind::Colour),
            vectors: of(SlotKind::Vector),
        }
    }
}

/// A tag through its group's definition.
pub(super) fn decoded(tag: &LooseTag) -> Result<Record> {
    let Some(def) = Defs::builtin().group(tag.key.group) else {
        return refuse(format!("{} has no definition", tag.key));
    };
    defs::decode(def, tag).map_err(|e| Refused(format!("{}: {e}", tag.key)))
}

/// The (slot, stage) pairs of one implementation of a pass.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stages(Vec<(u8, u8)>);

impl Stages {
    fn read(tag: &LooseTag) -> Result<Vec<Self>> {
        let record = decoded(tag)?;
        let Some(compiled) = block(&record, "postprocess")?.first() else {
            return refuse("this pass has nothing compiled in it");
        };
        let textures = block(compiled, "texture_bindings")?;
        block(compiled, "implementations")?
            .iter()
            .map(|i| {
                part(textures, range(i, "textures")?, "the pass's textures")?
                    .iter()
                    .map(|t| Ok((int(t, "slot")? as u8, int(t, "stage")? as u8)))
                    .collect::<Result<Vec<_>>>()
                    .map(Stages)
            })
            .collect()
    }
}

/// What reads a texture slot, in words.
fn stage_words(stages: Option<&[Stages]>, implementation: usize, slot: u8) -> String {
    let Some(stages) = stages else {
        return format!("texture slot {slot}");
    };
    let of: Vec<String> = stages
        .get(implementation)
        .map(|s| s.0.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|(from, _)| *from == slot)
        .map(|(_, stage)| stage.to_string())
        .collect();
    match of.as_slice() {
        [] => format!("texture slot {slot}, which no stage samples"),
        [one] => format!("texture stage {one}"),
        many => format!("texture stages {}", many.join(" and ")),
    }
}

/// The constant a colour's word writes, in words.
pub(super) fn colour_words(word: u16) -> String {
    let c = if word & 0x400 != 0 { "c1" } else { "c0" };
    match word >> 6 & 0xf {
        8 => format!("final combiner {c}"),
        stage => format!("combiner stage {stage} {c}"),
    }
}

/// The register a vector's word writes, in words.
pub(super) fn vector_words(word: u16) -> String {
    let register = word & 0xf;
    if word >> 4 & 1 == 0 {
        format!("vertex default v{register}")
    } else {
        format!("vertex constant c{}", 18 + register)
    }
}
