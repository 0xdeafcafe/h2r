//! Typed Rust structs from the tag definitions: the source of
//! `crates/engine/sim-tags/src/generated.rs` (docs/engine/sim-tags/tag-store.md).
//!
//! `cargo xtask tags-gen` writes the text [`generate`] returns, and a test in
//! `sim-tags` fails when the checked-in file differs from it.
//!
//! What a definition field becomes:
//!
//! | Field | Rust |
//! |---|---|
//! | integer, enum, flags | the unsigned or signed integer of that width (`[T; n]` for an array) |
//! | `f32` | `f32` (`[f32; n]`) |
//! | `string` | `StringId` |
//! | `tagref`, `datum` | `TagRef<G>`, `G` the one group named by `groups=`, else `AnyGroup` |
//! | `block` | `Vec<T>`, `T` a struct generated for the element |
//! | `struct` | the embedded struct's type |
//! | `word` | `u32` |
//!
//! Each struct also gets a `layout::` view over the tag in guest memory
//! ([`Gen::layout`]): a typed offset per field inside the retail tag.
//!
//! Live-only views expose a `data` header as its byte count and guest
//! address. The store skips these payloads.
//!
//! Left out: `unknown`, `pad`, `raw`, `rawsize`, `bsp` fields, a
//! field whose name only records its type (`ref_f4`, `block_5c`:
//! [`FieldDef::typed_only`]), and a field marked `runtime=1`, which the game
//! writes while it plays.

use crate::defs::{Defs, FieldDef, Kind, StructDef, fourcc_text, parse_fourcc};
use map::FourCC;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The groups the simulation reads through the store, in generated order.
pub const SIM_GROUPS: &[&str] = &["bipd", "eqip", "proj", "vehi", "weap"];

/// The groups the store decodes when a reader asks (`TagStore::get`), not at
/// map load: `hlmt` and `jpt!`, whose Halo 3 extensions the Halo 3 biped
/// step reads (docs/games/h3/bipeds.md), and `mode` and `shad`, which the
/// render side reads for a model's glowing materials and `hlmt` for its
/// level-of-detail distances (docs/engine/sim-tags/tag-store.md,
/// "Interfaces"). Not in `SIM_GROUPS`, so `load_all` never decodes them.
pub const LAZY_GROUPS: &[&str] = &["hlmt", "jpt!", "mode", "shad"];

/// The shared layers every tag of those groups starts with. Each is a
/// record of its own that any tag of a group built on it can be read as.
pub const SIM_LAYERS: &[&str] = &["item", "obje", "unit"];

/// Live tag views used by kernels that only read individual fields.
/// Groups and shared layers here have no decoder or store dispatch.
pub const GUEST_VIEWS: &[&str] = &[
    "bitm", "bsdt", "crea", "deca", "devi", "effe", "fpch", "jmad", "lsnd", "matg", "nhdt", "PRTM",
    "prt3", "sbsp", "scnr", "sfx+", "sky ", "sncl", "snd!", "snmx", "spas", "stem", "unic", "vrtx",
    "wgtz", "wigl",
];

/// Only these blocks of the live views need their own element accessors.
const GUEST_BLOCKS: &[&str] = &[
    "BitmImages",
    "BitmSequences",
    "BitmSequencesSprites",
    "BsdtParticleEffects",
    "EffeEvents",
    "EffeEventsParticleSystems",
    "EffeEventsParticleSystemsEmitters",
    "JmadAnimations",
    "JmadAnimationsEffectEvents",
    "JmadAnimationsFrameEvents",
    "JmadAnimationsSoundEvents",
    "JmadDataResources",
    "JmadEffectReferences",
    "JmadInheritance",
    "JmadModes",
    "JmadModesClasses",
    "JmadModesClassesTypes",
    "JmadModesClassesTypesActions",
    "JmadModesClassesTypesOverlays",
    "JmadModesClassesTypesPreloadedResourcesA",
    "JmadNodes",
    "JmadSoundReferences",
    "LsndTracks",
    "MatgFallingDamage",
    "MatgInterface",
    "MatgPlayerInformation",
    "MatgPlayerRepresentations",
    "MatgProfileColors",
    "MatgRasterizerData",
    "MatgSoundGlobals",
    "SbspClusters",
    "SbspCollisionBsp",
    "SbspCollisionBspSurfaces",
    "SbspInstancedGeometryDefinitions",
    "SbspInstancedGeometryDefinitionsBspPhysics",
    "SbspInstancedGeometryInstances",
    "ScnrSkies",
    "SfxSoundEffects",
    "SnclSoundClasses",
    "SpasPostprocess",
    "SpasPostprocessImplementations",
    "StemPostprocess",
    "StemPostprocessLods",
    "StemPostprocessLayers",
    "StemPostprocessPasses",
    "VrtxPrograms",
];

/// Compiled fields that live kernels read but editors must preserve.
const GUEST_RESERVED_WORDS: &[(&str, &str)] = &[
    ("EffeEventsParticleSystemsEmitters", "property_evaluation_mask"),
    ("EffeEventsParticleSystemsEmitters", "input_mask"),
    ("PRTM", "mesh_cache_state"),
    ("SbspInstancedGeometryDefinitionsBspPhysics", "runtime_bsp"),
    ("SpasPostprocessImplementations", "implementation_flags"),
];

/// Raw reference slots read by the Xbox code despite having no cache
/// fixup. Only the live views expose their datum, leaving editor storage
/// reserved and the store's decoders unchanged.
const GUEST_RESERVED_REFERENCES: &[(&str, &str)] = &[
    ("MatgPlayerInformation", "binoculars_zoom_in_sound_reference"),
    ("MatgPlayerInformation", "binoculars_zoom_out_sound_reference"),
];

/// The generated module's text: structs for `groups`, `layers` and
/// everything they embed, the group markers, and the dispatch the store
/// decodes through. `lazy` groups are decoded on request and left out of
/// the `SIM_GROUPS` list `load_all` takes.
pub fn generate(defs: &Defs, groups: &[&str], lazy: &[&str], layers: &[&str], views: &[&str]) -> String {
    let mut g = Gen {
        types: BTreeMap::new(),
        markers: BTreeSet::new(),
        layers: layers.iter().map(|l| camel(l)).collect(),
        views_only: false,
        layouts: BTreeMap::new(),
        layout_text: BTreeMap::new(),
    };
    let mut roots = Vec::new();
    for text in groups.iter().chain(lazy) {
        let fc = parse_fourcc(text).unwrap_or_else(|| panic!("bad group {text}"));
        let def = defs
            .group(fc)
            .unwrap_or_else(|| panic!("no definition for group {text}"));
        g.markers.insert(fc);
        let name = camel(text);
        g.emit(&name, def, Root::Group(fc));
        roots.push(name);
    }
    for text in layers {
        let def = defs
            .structs
            .get(*text)
            .unwrap_or_else(|| panic!("no definition for struct {text}"));
        g.emit(&camel(text), def, Root::Layer);
    }
    let mut out = String::new();
    out.push_str(
        "//! @generated by `cargo xtask tags-gen` from `crates/formats/tag-defs-data/defs/*.txt`.\n\
         //! Do not edit: change the definitions and generate again\n\
         //! (docs/engine/sim-tags/tag-store.md).\n\n\
         #![allow(non_camel_case_types, unused_imports, clippy::all)]\n\n\
         use crate::read::{block, bytes, extended, extended_by, f32_at, i16_at, i32_at, i8_at, u16_at, u32_at, u8_at};\n\
         use crate::{AnyGroup, Decode, Fault, Group, Record, StringId, TagBytes, TagRef};\n\
         use std::any::{Any, TypeId};\n\
         use std::sync::Arc;\n\n",
    );
    for fc in &g.markers {
        let name = marker(*fc);
        let _ = write!(
            out,
            "/// The `{}` group.\n#[derive(Clone, Copy, Debug)]\npub struct {name};\n\
             impl Group for {name} {{\n    const FOURCC: [u8; 4] = {};\n}}\n\n",
            fourcc_text(*fc),
            bytes_lit(*fc),
        );
    }
    for text in g.types.values() {
        out.push_str(text);
        out.push('\n');
    }
    let _ = write!(
        out,
        "/// The groups a store decodes: {} of them.\npub const SIM_GROUPS: &[[u8; 4]] = &[\n",
        groups.len()
    );
    for text in groups {
        let fc = parse_fourcc(text).expect("checked above");
        let _ = writeln!(out, "    {},", bytes_lit(fc));
    }
    out.push_str("];\n\n");
    out.push_str(
        "/// Decode the tag of `group` at `at`; `None` for a group not generated.\n\
         pub fn decode_any(\n    group: [u8; 4],\n    r: &dyn TagBytes,\n    at: u32,\n) \
         -> Option<Result<(TypeId, Arc<dyn Any + Send + Sync>), Fault>> {\n",
    );
    for name in &roots {
        let _ = write!(
            out,
            "    if group == <<{name} as Record>::G as Group>::FOURCC {{\n        \
             return Some({name}::decode(r, at).map(|x| (TypeId::of::<{name}>(), Arc::new(x) as Arc<dyn Any + Send + Sync>)));\n    }}\n",
        );
    }
    out.push_str("    None\n}\n");
    // Generate the extra guest layouts after the store's types. Shared
    // layers already emitted above keep their own views.
    g.views_only = true;
    for text in views {
        if let Some(fc) = parse_fourcc(text)
            && let Some(def) = defs.group(fc)
        {
            g.emit(&camel(text), def, Root::Group(fc));
        } else {
            let def = defs.structs.get(*text).unwrap_or_else(|| panic!("no group or layer for view {text}"));
            g.emit(&camel(text), def, Root::Layer);
        }
    }
    out.push_str(LAYOUT_HEAD);
    for text in g.layout_text.values() {
        out.push_str(text);
    }
    out.push_str("}\n");
    out
}

/// What a generated struct is to the store.
#[derive(Clone, Copy)]
enum Root {
    /// An element or an embedded struct: not a record.
    No,
    /// A group's root: a record of that group.
    Group(FourCC),
    /// A shared layer: a record that takes a tag of any group.
    Layer,
}

struct Gen {
    /// Rust type name to its text, so output is ordered and each type once.
    types: BTreeMap<String, String>,
    markers: BTreeSet<FourCC>,
    /// The Rust names of the layers.
    layers: BTreeSet<String>,
    /// Each type's guest-memory fields, for `layout::` and the structs that
    /// embed it.
    layouts: BTreeMap<String, Vec<LField>>,
    views_only: bool,
    /// Each type's `layout!` text.
    layout_text: BTreeMap<String, String>,
}

/// What one kept field is: its identifier, type and decode expression.
struct Kept {
    ident: String,
    ty: String,
    expr: String,
    offset: u32,
    doc: Option<String>,
    /// The guest-memory fields it gives the type's `layout`: one for a
    /// scalar or a reference, two for a block or data header, the fields of a
    /// struct.
    lay: Vec<LField>,
}

/// One field of a generated `layout::` view: where it sits in the tag in
/// guest memory and the guest type it holds.
#[derive(Clone)]
struct LField {
    ident: String,
    offset: u32,
    ty: String,
    size: u32,
    doc: Option<String>,
}

impl Gen {
    /// Emit `s` as the type `name`, and the types of its blocks and embedded
    /// structs first.
    fn emit(&mut self, name: &str, s: &StructDef, root: Root) {
        if self.types.contains_key(name) {
            return;
        }
        // A layer is a record wherever it is first reached from.
        let root = match root {
            Root::No if self.layers.contains(name) => Root::Layer,
            r => r,
        };
        // Reserve the name so a recursive path does not loop.
        self.types.insert(name.to_owned(), String::new());
        let mut kept = Vec::new();
        let mut embeddings = BTreeMap::new();
        for f in &s.fields {
            if let Some(k) = self.field(name, f) {
                if matches!(f.kind, Kind::Struct(_)) {
                    *embeddings.entry(k.ty.clone()).or_insert(0) += 1;
                }
                kept.push(k);
            }
        }
        // Each instance of a repeated struct owns its own names, even
        // when only some of its fields collide with the outer record.
        for k in &mut kept {
            if embeddings.get(&k.ty).is_some_and(|&n| n > 1) {
                for l in &mut k.lay {
                    l.ident = format!("{}_{}", k.ident, l.ident);
                }
            }
        }
        self.layout(name, s, root, &kept);
        if self.views_only {
            return;
        }
        let mut t = String::new();
        let _ = writeln!(t, "#[derive(Clone, Debug, PartialEq)]\npub struct {name} {{");
        for k in &kept {
            match &k.doc {
                Some(d) => {
                    let _ = writeln!(t, "    /// `+{:#x}`: {}", k.offset, one_line(d));
                }
                None => {
                    let _ = writeln!(t, "    /// `+{:#x}`", k.offset);
                }
            }
            let _ = writeln!(t, "    pub {}: {},", k.ident, k.ty);
        }
        t.push_str("}\n\n");
        let _ = writeln!(
            t,
            "impl Decode for {name} {{\n    const SIZE: u32 = {:#x};\n",
            s.size
        );
        let _ = writeln!(
            t,
            "    #[allow(unused_variables)]\n    fn decode(r: &dyn TagBytes, at: u32) -> Result<Self, Fault> {{"
        );
        match (root, s.retail) {
            // A group with an engine extension: the retail root, and the
            // area past it only when its signature word is there.
            (Root::Group(_), Some(retail)) => {
                use crate::repo::TagFormat;
                if s.h1.is_none() {
                    let _ = writeln!(t, "        let b = extended(r, at, {retail:#x}, Self::SIZE)?;");
                } else {
                    // A group with a Halo 1 area too: each format reads
                    // the area of its own.
                    let h3_end = s.extension_area(TagFormat::Halo3).map_or(retail, |a| a.1);
                    let h1_from = s.extension_area(TagFormat::Halo1).map_or(s.size, |a| a.0);
                    let _ = writeln!(
                        t,
                        "        let b = extended_by(r, at, {retail:#x}, {h3_end:#x}, {h1_from:#x}, Self::SIZE)?;"
                    );
                }
            }
            _ => {
                let _ = writeln!(t, "        let b = bytes(r, at, Self::SIZE)?;");
            }
        }
        let _ = writeln!(t, "        Ok(Self {{");
        for k in &kept {
            let _ = writeln!(t, "            {}: {},", k.ident, k.expr);
        }
        t.push_str("        })\n    }\n}\n");
        match root {
            Root::No => {}
            Root::Group(fc) => {
                let _ = write!(
                    t,
                    "\nimpl Record for {name} {{\n    type G = {};\n}}\n",
                    marker(fc)
                );
            }
            Root::Layer => {
                let _ = write!(t, "\nimpl Record for {name} {{\n    type G = AnyGroup;\n}}\n");
            }
        }
        self.types.insert(name.to_owned(), t);
    }

    fn field(&mut self, owner: &str, f: &FieldDef) -> Option<Kept> {
        let off = f.offset;
        let o = off as usize;
        let skip_typed = !matches!(f.kind, Kind::Struct(_)) && f.typed_only();
        let key = (owner, f.name.as_str());
        let reserved_reference = self.views_only && f.reserved && GUEST_RESERVED_REFERENCES.contains(&key);
        let reserved_word = self.views_only && f.reserved && GUEST_RESERVED_WORDS.contains(&key);
        if f.runtime || (f.reserved && !reserved_reference && !reserved_word) || skip_typed {
            return None;
        }
        let ident = ident(&f.name);
        let (ty, expr) = match &f.kind {
            Kind::Int {
                bytes,
                signed,
                count,
            } => {
                let t = format!("{}{}", if *signed { 'i' } else { 'u' }, bytes * 8);
                let rd = match (bytes, signed) {
                    (1, false) => "u8_at",
                    (1, true) => "i8_at",
                    (2, false) => "u16_at",
                    (2, true) => "i16_at",
                    (4, false) => "u32_at",
                    (4, true) => "i32_at",
                    _ => panic!("{owner}.{}: integer of {bytes} bytes", f.name),
                };
                array(&t, rd, o, *bytes as usize, *count)
            }
            Kind::Text { len } => array("u8", "u8_at", o, 1, *len),
            Kind::Float { count } => array("f32", "f32_at", o, 4, *count),
            Kind::Enum { bytes, .. } | Kind::Flags { bytes, .. } => {
                let (t, rd) = match bytes {
                    1 => ("u8", "u8_at"),
                    2 => ("u16", "u16_at"),
                    _ => ("u32", "u32_at"),
                };
                array(t, rd, o, *bytes as usize, 1)
            }
            Kind::StringId => (
                "StringId".to_owned(),
                format!("StringId(u32_at(&b, {o:#x}))"),
            ),
            Kind::TagRef { groups } => {
                let g = self.group_of(groups);
                (
                    format!("TagRef<{g}>"),
                    format!("TagRef::new(u32_at(&b, {:#x}))", o + 4),
                )
            }
            Kind::Datum { groups } => {
                let g = self.group_of(groups);
                (
                    format!("TagRef<{g}>"),
                    format!("TagRef::new(u32_at(&b, {o:#x}))"),
                )
            }
            Kind::Word | Kind::NodeData => ("u32".to_owned(), format!("u32_at(&b, {o:#x})")),
            Kind::Block(e) => {
                let elem = format!("{owner}{}", camel(&f.name));
                if !self.views_only || GUEST_BLOCKS.contains(&elem.as_str()) {
                    self.emit(&elem, e, Root::No);
                }
                (
                    format!("Vec<{elem}>"),
                    format!("block::<{elem}>(r, &b, {o:#x})?"),
                )
            }
            Kind::Struct(s) => {
                let name = camel(&s.name);
                self.emit(&name, s, Root::No);
                (name.clone(), format!("{name}::decode(r, at + {o:#x})?"))
            }
            // No store type or decoder. The live view only reads the header.
            Kind::Data { .. } | Kind::Raw if self.views_only => (String::new(), String::new()),
            Kind::Unknown { .. }
            | Kind::Pad { .. }
            | Kind::Raw
            | Kind::RawSize { .. }
            | Kind::Bsp
            | Kind::Data { .. } => return None,
        };
        let doc = f.doc.clone();
        let one = |ty: &str, offset: u32, size: u32| LField {
            ident: ident.clone(),
            offset,
            ty: ty.to_owned(),
            size,
            doc: doc.clone(),
        };
        let lay = match &f.kind {
            _ if reserved_reference => {
                assert!(
                    matches!(f.kind, Kind::Int { bytes: 1, signed: false, count: 8 }),
                    "{owner}.{ident} must be an eight-byte cache reference",
                );
                vec![one("Datum", off + 4, 4)]
            }
            Kind::Int { bytes, signed, count } => {
                let t = format!("{}{}", if *signed { 'i' } else { 'u' }, bytes * 8);
                let t = if *count == 1 { t } else { format!("[{t}; {count}]") };
                vec![one(&t, off, u32::from(*bytes) * count)]
            }
            Kind::Float { count } => {
                let t = if *count == 1 { "f32".to_owned() } else { format!("[f32; {count}]") };
                vec![one(&t, off, 4 * count)]
            }
            Kind::Enum { bytes, .. } | Kind::Flags { bytes, .. } => {
                let b = u32::from(*bytes).clamp(1, 4).next_power_of_two();
                vec![one(&format!("u{}", b * 8), off, b)]
            }
            Kind::StringId | Kind::Word | Kind::NodeData | Kind::Raw => vec![one("u32", off, 4)],
            // The datum half of a reference, the part the game reads.
            Kind::TagRef { .. } => vec![one("Datum", off + 4, 4)],
            Kind::Datum { .. } => vec![one("Datum", off, 4)],
            Kind::Data { .. } => vec![
                LField {
                    ident: format!("{ident}_size"),
                    doc: Some(format!("Byte length of [`Self::{}`].", upper(&ident))),
                    ..one("u32", off, 4)
                },
                one("u32", off + 4, 4),
            ],
            Kind::Block(_) => {
                let elem = ty.trim_start_matches("Vec<").trim_end_matches('>');
                let stride = if self.types.contains_key(elem) {
                    format!(" ([`{elem}`], `{elem}::SIZE` apart)")
                } else {
                    String::new()
                };
                vec![
                    LField {
                        ident: format!("{ident}_count"),
                        offset: off,
                        ty: "i32".to_owned(),
                        size: 4,
                        doc: Some(format!("The element count of [`Self::{}`].", upper(&ident))),
                    },
                    LField {
                        ident: ident.clone(),
                        offset: off + 4,
                        ty: "u32".to_owned(),
                        size: 4,
                        doc: Some(format!(
                            "The address of the first element{stride}{}",
                            doc.as_deref().map(|d| format!(": {}", one_line(d))).unwrap_or_default()
                        )),
                    },
                ]
            }
            // An embedded struct's fields, from where it sits.
            Kind::Struct(_) => self
                .layouts
                .get(&ty)
                .map(|inner| {
                    inner
                        .iter()
                        .map(|l| LField {
                            offset: l.offset + off,
                            ..l.clone()
                        })
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        Some(Kept {
            ident,
            ty,
            expr,
            offset: off,
            doc,
            lay,
        })
    }

    /// Record `name`'s guest-memory fields and write its `layout!`: every
    /// kept field that lies inside the tag as retail holds it (a group's
    /// root stops at `retail=`; the engine extension past it is not in a
    /// retail tag). The first field at an offset wins and a later one at
    /// the same offset is left out; a name already taken is prefixed with
    /// the struct's.
    fn layout(&mut self, name: &str, s: &StructDef, root: Root, kept: &[Kept]) {
        let end = match root {
            Root::Group(_) => s.retail.unwrap_or(s.size),
            _ => s.size,
        };
        let mut fields: Vec<LField> = Vec::new();
        let mut names = BTreeSet::new();
        for l in kept.iter().flat_map(|k| k.lay.iter()) {
            if l.offset + l.size > end {
                continue;
            }
            let mut l = l.clone();
            if RESERVED.contains(&l.ident.trim_end_matches('_')) {
                l.ident = format!("{}_field", l.ident.trim_end_matches('_'));
            }
            if fields.iter().any(|f| f.offset == l.offset) {
                continue;
            }
            // A name an embedded layer already took (`Proj`'s `flags`
            // after `Obje`'s) gets the struct's name: `proj_flags`.
            if !names.insert(upper(&l.ident)) {
                l.ident = format!("{}_{}", name.to_ascii_lowercase(), l.ident);
                assert!(
                    names.insert(upper(&l.ident)),
                    "duplicate guest field {name}::{} at {:#x}",
                    l.ident, l.offset
                );
            }
            fields.push(l);
        }
        fields.sort_by_key(|f| f.offset);
        let mut t = String::new();
        let source = if self.views_only { format!("`{name}`") } else { format!("[`super::{name}`]") };
        let _ = writeln!(
            t,
            "    guest_layout::layout! {{\n        /// {source} as guest memory holds it.\n        pub struct {name}: {end:#x} {{"
        );
        for f in &fields {
            match &f.doc {
                Some(d) => {
                    let _ = writeln!(t, "            /// `+{:#x}`: {}", f.offset, one_line(d));
                }
                None => {
                    let _ = writeln!(t, "            /// `+{:#x}`", f.offset);
                }
            }
            let _ = writeln!(
                t,
                "            {} {} @ {:#x}: {},",
                upper(&f.ident),
                f.ident,
                f.offset,
                f.ty
            );
        }
        t.push_str("        }\n    }\n\n");
        self.layout_text.insert(name.to_owned(), t);
        self.layouts.insert(name.to_owned(), fields);
    }

    /// The marker type of a reference's one group, else `AnyGroup`.
    fn group_of(&mut self, groups: &[FourCC]) -> String {
        match groups {
            [one] => {
                self.markers.insert(*one);
                marker(*one)
            }
            _ => "AnyGroup".to_owned(),
        }
    }
}

/// A scalar, or an array of `count` read by `rd` every `width` bytes.
fn array(ty: &str, rd: &str, at: usize, width: usize, count: u32) -> (String, String) {
    if count == 1 {
        (ty.to_owned(), format!("{rd}(&b, {at:#x})"))
    } else {
        (
            format!("[{ty}; {count}]"),
            format!("std::array::from_fn(|k| {rd}(&b, {at:#x} + {width} * k))"),
        )
    }
}

/// The `layout` module's opening: one `guest_layout::layout!` view per
/// generated struct, so a reader of a tag in guest memory names a field
/// instead of an offset (`layout::Vehi::SUSPENSION_SOUND`).
const LAYOUT_HEAD: &str = "\n/// Each struct above as a view over the tag in guest memory: a typed\n\
/// offset per field (`layout::Vehi::SUSPENSION_SOUND`), for the kernels that\n\
/// read a definition where the game left it. A reference is its datum (the\n\
/// half the game reads); a block is two fields, its count (`X_COUNT`) and\n\
/// the address of its first element (`X`); an embedded struct's fields\n\
/// appear at their place in the outer one.\n\
pub mod layout {\n    use guest_layout::Datum;\n\n";

/// Field names `layout!` takes for its own items; such a field gets
/// `_field` added.
const RESERVED: &[&str] = &["at", "get", "set", "addr", "addr_of", "size", "fields"];

/// `suspension_sound` to `SUSPENSION_SOUND`.
fn upper(ident: &str) -> String {
    ident.trim_start_matches("r#").trim_end_matches('_').to_ascii_uppercase()
}

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
    "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "try",
    "type", "unsafe", "use", "where", "while", "yield",
];

/// A field name as a Rust identifier.
fn ident(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    if KEYWORDS.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

/// `weap` to `Weap`, `powered_seats` to `PoweredSeats`.
fn camel(text: &str) -> String {
    let mut out = String::new();
    for part in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        let mut cs = part.chars();
        if let Some(c) = cs.next() {
            out.push(c.to_ascii_uppercase());
            out.push_str(cs.as_str());
        }
    }
    out
}

/// The marker type of a group: its camel name and `Group`, and the hex of
/// every character that is not a letter or digit, so `snd!` and `snd_` stay
/// apart.
fn marker(fc: FourCC) -> String {
    let mut out = String::new();
    for (i, b) in fc.0.iter().enumerate() {
        if b.is_ascii_alphanumeric() {
            out.push(if i == 0 {
                b.to_ascii_uppercase() as char
            } else {
                *b as char
            });
        } else {
            let _ = write!(out, "X{b:02x}");
        }
    }
    out.push_str("Group");
    out
}

fn bytes_lit(fc: FourCC) -> String {
    format!(
        "[{:#04x}, {:#04x}, {:#04x}, {:#04x}]",
        fc.0[0], fc.0[1], fc.0[2], fc.0[3]
    )
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(camel("weap"), "Weap");
        assert_eq!(camel("powered_seats"), "PoweredSeats");
        assert_eq!(marker(FourCC(*b"snd!")), "SndX21Group");
        assert_eq!(marker(FourCC(*b"weap")), "WeapGroup");
        assert_eq!(ident("type"), "type_");
        assert_eq!(ident("2d"), "_2d");
    }

    #[test]
    fn the_sim_groups_generate() {
        let text = generate(Defs::builtin(), SIM_GROUPS, LAZY_GROUPS, SIM_LAYERS, GUEST_VIEWS);
        assert!(text.contains("pub struct Weap {"));
        assert!(text.contains("pub struct VehiSeats {"));
        assert!(text.contains("impl Record for Obje {"));
        assert!(text.contains("pub const SIM_GROUPS"));
        assert!(!text.contains("impl Record for Devi {"));
        for view in GUEST_VIEWS {
            let name = camel(view);
            assert!(text.contains(&format!("pub struct {name}: ")), "no guest view for {name}");
            assert!(!text.contains(&format!("impl Decode for {name} {{")), "{name} must stay live");
        }
        assert_eq!(
            text,
            generate(Defs::builtin(), SIM_GROUPS, LAZY_GROUPS, SIM_LAYERS, GUEST_VIEWS),
            "deterministic"
        );
    }

    #[test]
    fn only_live_views_expose_data_headers() {
        let mut defs = Defs::default();
        defs.parse_into(
            "t.txt",
            "group test 0xc\n  0x0 u32 flags\n  0x4 data payload align 4\n",
        )
        .unwrap();
        let live = generate(&defs, &[], &[], &[], &["test"]);
        assert!(live.contains("PAYLOAD_SIZE payload_size @ 0x4: u32"));
        assert!(live.contains("PAYLOAD payload @ 0x8: u32"));
        let stored = generate(&defs, &["test"], &[], &[], &[]);
        assert!(!stored.contains("payload"));
    }

    #[test]
    fn a_runtime_field_is_not_generated() {
        let mut defs = Defs::default();
        defs.parse_into(
            "t.txt",
            "group test 0x8\n  0x0 f32 kept\n  0x4 f32 written runtime=1\n",
        )
        .unwrap();
        let text = generate(&defs, &["test"], &[], &[], &[]);
        assert!(text.contains("pub kept: f32"));
        assert!(!text.contains("pub written"));
    }
}
