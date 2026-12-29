//! A retail shader tag (`shad`) as a document
//! (docs/tools/shader-edit/shader-documents.md, "A retail shader").
//!
//! The tag is a list of values the template's passes read by number. Here
//! each value is a slot with a name, wired to what reads it, and each
//! animated value is a curve with something driving it. Every edit is one
//! undo step on the decoded tag, so a field no edit touched keeps its
//! bytes, and an untouched document writes back the tag it read.

mod as_graph;
mod glow;
mod names;
mod read;
mod template;
mod tree;
mod view;
mod words;

use std::sync::Arc;

use editor_core::UndoStack;
use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::defs::{self, Change, Defs, Kind, Record, Str, StructDef, Target, Val};
use tags::effects::function::Function;
use tags::repo::{Body, LooseTag, TagKey};

use read::{block, int, named};
use tree::{BITMAPS, PIXELS, Tree, VERTICES, Write};

pub use glow::{Glow, GlowEdit, GlowPart, Swing};
pub use names::{Lane, Named, Names};
pub use template::{Counts, PassAt, SPAS, STEM, Slot, SlotKind, Template, Use};
pub use view::{Field, NodeId, View, ViewNode, Wire};
pub use words::curve_words;

use crate::{Refused, Result, refuse};

/// The shader instance group.
pub const SHAD: FourCC = FourCC(*b"shad");
/// The bitmap group.
const BITM: FourCC = FourCC(*b"bitm");

/// The shader's own parameters, which the compiled shader repeats: the
/// name a person knows the picture by, its field, and its row in the
/// compiled list (`defs/shad.txt`, `parameter_bitmaps`).
const PICTURES: [(&str, &str); 4] = [
    ("Base map", "base_map"),
    ("Self-illumination map", "self_illum_map"),
    ("Alpha test map", "alpha_test_map"),
    ("Specular map", "specular_map"),
];

/// What moves an animated value along its curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Driver {
    /// Game time: once along the curve in this many seconds, then again.
    Time { seconds: f32 },
    /// A function of the object the shader is on (`shield_vitality`), and
    /// the one that blends the curve's two sets when it has two.
    Object {
        function: String,
        range: Option<String>,
    },
}

/// Which part of a slot an animation writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// A colour's red, green and blue together, from a curve of colours.
    Colour,
    /// One number: a colour's red or a vector's x.
    Red,
    Green,
    Blue,
    /// A colour's alpha or a vector's w.
    Alpha,
    /// Which image of a picture draws.
    Image,
}

impl Part {
    /// The game's component mode (docs/formats/tags/shader-instances.md,
    /// "Animated constants").
    fn mode(self) -> Option<u8> {
        match self {
            Self::Red => Some(0),
            Self::Green => Some(1),
            Self::Blue => Some(2),
            Self::Alpha => Some(3),
            Self::Colour => Some(4),
            Self::Image => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Colour => "colour",
            Self::Red => "red (x)",
            Self::Green => "green (y)",
            Self::Blue => "blue (z)",
            Self::Alpha => "alpha (w)",
            Self::Image => "image",
        }
    }
}

/// The value of one of the shader's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plain {
    Number(f32),
    Whole(i64),
    Colour([f32; 3]),
    Text(String),
    /// By its number in the definition's list of choices.
    Choice(u32),
    /// The bits that are set.
    Flags(u32),
}

/// One edit: what a control in the window and an agent both ask for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum Edit {
    /// The picture of a slot, by tag path, and how many images it has.
    /// `None` draws the game's default picture.
    Bitmap {
        slot: usize,
        path: Option<String>,
        images: u16,
    },
    /// Which of the picture's images draws.
    Image {
        slot: usize,
        image: i32,
    },
    /// How many sizes smaller a copy of the picture is loaded from the same
    /// distance. It blurs nothing.
    Softness {
        slot: usize,
        levels: f32,
    },
    /// A colour, `0xaarrggbb`.
    Colour {
        slot: usize,
        argb: u32,
    },
    Vector {
        slot: usize,
        value: [f32; 4],
    },
    /// An animated value's curve, as the game stores one.
    Curve {
        curve: usize,
        function: Vec<u8>,
    },
    /// What moves an animated value.
    Drive {
        curve: usize,
        by: Driver,
    },
    /// Animates part of a slot everywhere the template reads it.
    Animate {
        slot: Slot,
        part: Part,
        by: Driver,
        function: Vec<u8>,
    },
    /// Stops an animated value: the slot's own value draws again.
    Stop {
        curve: usize,
    },
    /// One of [`ShaderTag::settings`], by its path.
    Setting {
        path: String,
        value: Plain,
    },
}

impl Edit {
    /// What it does, in a few words for an undo list.
    pub fn label(&self) -> String {
        match self {
            Self::Bitmap { .. } => "change a picture".to_owned(),
            Self::Image { .. } => "change which image draws".to_owned(),
            Self::Softness { .. } => "change which copy of a picture is loaded".to_owned(),
            Self::Colour { .. } => "change a colour".to_owned(),
            Self::Vector { .. } => "change numbers".to_owned(),
            Self::Curve { .. } => "change a curve".to_owned(),
            Self::Drive { .. } => "change what moves a curve".to_owned(),
            Self::Animate { part, .. } => format!("animate the {}", part.label()),
            Self::Stop { .. } => "stop an animation".to_owned(),
            Self::Setting { path, .. } => {
                let row = SETTINGS.iter().find(|r| r.path == path);
                format!("set {}", row.map_or(path.as_str(), |r| r.label))
            }
        }
    }
}

/// What a slot holds.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotValue {
    /// A picture by its tag path, or the game's default for none; which of
    /// its images; and how many sizes smaller a copy of it is loaded.
    Bitmap {
        path: Option<String>,
        image: i32,
        softness: f32,
    },
    /// `0xaarrggbb`.
    Colour(u32),
    Vector([f32; 4]),
}

/// One of the shader's own settings.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Setting {
    pub path: &'static str,
    pub label: &'static str,
    /// What it changes, and what a person may look for it to change that it
    /// does not.
    pub does: &'static str,
    pub value: Plain,
}

/// A setting's row: its label, its field, and the compiled copy the tag
/// tool keeps of it.
struct SettingRow {
    label: &'static str,
    path: &'static str,
    copy: Option<&'static str>,
}

const fn row(label: &'static str, path: &'static str, copy: Option<&'static str>) -> SettingRow {
    SettingRow { label, path, copy }
}

/// Why a change of the setting at `path` is not seen where the material is
/// drawn, and where what is drawn is changed. None where it is seen.
pub fn not_seen(path: &str) -> Option<&'static str> {
    match path {
        "parameters[0].self_illum_color" => Some("The picture does not change. Its glow is under Colours, or in its picture."),
        "parameters[0].specular_color" => Some("The picture does not change. Its highlight is under Colours and Numbers."),
        p if p.starts_with("parameters[0].lightmap_") => Some("The picture does not change. It counts when a level's light is worked out."),
        _ => None,
    }
}

/// What the setting at `path` changes.
fn does(path: &str) -> &'static str {
    match path {
        "parameters[0].self_illum_color" => {
            "The colour of the light it gives a level. The colour its glow is drawn in is under Colours or in its picture"
        }
        "parameters[0].specular_color" => {
            "The highlight a level's light is worked out with. The highlight that is drawn is under Colours and Numbers"
        }
        p if p.starts_with("parameters[0].lightmap_") => "Read when a level's light is worked out, not when the material is drawn",
        _ => "One of the material's own settings",
    }
}

const SETTINGS: [SettingRow; 15] = [
    row("Surface material", "material_name", None),
    row("Options", "shader_flags", None),
    row("Detail at a distance", "lod_bias_select", None),
    row(
        "Self-illumination colour",
        "parameters[0].self_illum_color",
        Some("postprocess[0].parameter_colors[0].color"),
    ),
    row(
        "Specular colour",
        "parameters[0].specular_color",
        Some("postprocess[0].parameter_colors[1].color"),
    ),
    row(
        "Light given to the lightmap",
        "parameters[0].lightmap_emission",
        Some("postprocess[0].parameter_scalars[0].value"),
    ),
    row(
        "Lightmap resolution",
        "parameters[0].lightmap_resolution_scale",
        Some("postprocess[0].parameter_scalars[1].value"),
    ),
    row(
        "Lightmap half-life",
        "parameters[0].lightmap_half_life",
        Some("postprocess[0].parameter_scalars[2].value"),
    ),
    row(
        "Lightmap diffuse",
        "parameters[0].lightmap_diffuse_scale",
        Some("postprocess[0].parameter_scalars[3].value"),
    ),
    row(
        "Lightmap transparency",
        "parameters[0].lightmap_transparent_alpha",
        Some("postprocess[0].parameter_scalars[4].value"),
    ),
    row(
        "Lightmap foliage",
        "parameters[0].lightmap_foliage_scale",
        Some("postprocess[0].parameter_scalars[5].value"),
    ),
    row("Program choice 1", "int_input_4", None),
    row("Program choice 2", "int_input_5", None),
    row("Object scale", "scalar_input", None),
    row("Object input", "vector_input", None),
];

/// A shader tag being read and changed.
#[derive(Clone, Debug)]
pub struct ShaderTag {
    original: LooseTag,
    before: Record,
    state: State,
    undo: UndoStack<State>,
}

/// What an undo step puts back.
#[derive(Clone, Debug)]
struct State {
    record: Record,
    template: Option<Arc<Template>>,
}

impl ShaderTag {
    /// Opens a shader. `template` names what reads each slot; without it
    /// the slots are still read and changed, and nothing is animated or
    /// stopped that would need it.
    pub fn open(tag: LooseTag, template: Option<Template>) -> Result<Self> {
        if tag.key.group != SHAD {
            return refuse(format!("{} is not a shader", tag.key));
        }
        if let Body::Alias { owner, .. } = &tag.body {
            return refuse(format!(
                "this shader's bytes are part of {owner}, so open that tag instead"
            ));
        }
        let record = template::decoded(&tag)?;
        if block(&record, "postprocess")?.is_empty() {
            return refuse("this shader has nothing compiled in it, so the game does not draw it");
        }
        let mut out = Self {
            original: tag,
            before: record.clone(),
            state: State {
                record,
                template: None,
            },
            undo: UndoStack::default(),
        };
        if let Some(t) = template {
            out.fits(&t)?;
            out.state.template = Some(Arc::new(t));
        }
        Ok(out)
    }

    /// The tag's name.
    pub fn key(&self) -> &TagKey {
        &self.original.key
    }

    /// The decoded tag as it stands.
    pub fn record(&self) -> &Record {
        &self.state.record
    }

    /// The template, when the owner had it.
    pub fn template(&self) -> Option<&Template> {
        self.state.template.as_deref()
    }

    /// The template the tag names.
    pub fn template_path(&self) -> Option<String> {
        named(self.state.record.get("template"))
    }

    /// Every field that differs from the tag as opened, by the path
    /// `tag.set` takes.
    pub fn changes(&self) -> Vec<Change> {
        match definition() {
            Ok(def) => defs::diff(def, &self.before, &self.state.record),
            Err(_) => Vec::new(),
        }
    }

    /// The tag to save. With nothing changed, or everything undone, it is
    /// the tag that was opened, byte for byte.
    pub fn write(&self) -> Result<LooseTag> {
        let def = definition()?;
        let Body::Tree(tree) = &self.original.body else {
            return refuse("an alias has no bytes of its own");
        };
        if defs::diff(def, &self.before, &self.state.record).is_empty() {
            return Ok(self.original.clone());
        }
        defs::encode_as(
            def,
            self.original.key.clone(),
            &self.state.record,
            tree.region,
            tree.format,
        )
        .map_err(|e| Refused(format!("this shader does not write: {e}")))
    }

    /// Makes one edit, one undo step. False when it changes nothing.
    pub fn apply(&mut self, edit: &Edit) -> Result<bool> {
        self.step(edit, None)
    }

    /// Makes one edit of a drag: a run with the same `run` is one undo
    /// step.
    pub fn apply_run(&mut self, edit: &Edit, run: u64) -> Result<bool> {
        self.step(edit, Some(run))
    }

    fn step(&mut self, edit: &Edit, run: Option<u64>) -> Result<bool> {
        let mut next = self.state.record.clone();
        self.edit(&mut next, edit)?;
        if defs::diff(definition()?, &self.state.record, &next).is_empty() {
            return Ok(false);
        }
        let before = self.state.clone();
        self.state.record = next;
        match run {
            Some(run) => self.undo.record_coalesced(before, run),
            None => self.undo.record(before),
        }
        Ok(true)
    }

    pub fn undo(&mut self) -> bool {
        self.undo.undo(&mut self.state)
    }

    pub fn redo(&mut self) -> bool {
        self.undo.redo(&mut self.state)
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    /// Draws the shader through another template. Refused unless every
    /// slot the new one reads is here, and while the shader is animated,
    /// since its animations name the old template's registers.
    pub fn set_template(&mut self, template: Template) -> Result<bool> {
        self.fits(&template)?;
        let same = self
            .state
            .template
            .as_ref()
            .is_some_and(|t| t.key == template.key);
        if !same && Tree::read(self.compiled()?)?.each().next().is_some() {
            return refuse(
                "this shader is animated: its animations belong to the template it has, so stop them first",
            );
        }
        let mut next = self.state.record.clone();
        let target = Target::Key(template.key.clone());
        put(
            &mut next,
            "template",
            Val::Ref {
                group: STEM.as_u32(),
                target: target.clone(),
            },
        )?;
        put(&mut next, "postprocess[0].template", Val::Datum(target))?;
        let changed = !defs::diff(definition()?, &self.state.record, &next).is_empty();
        let state = State {
            record: next,
            template: Some(Arc::new(template)),
        };
        let before = std::mem::replace(&mut self.state, state);
        if changed {
            self.undo.record(before);
        }
        Ok(changed)
    }

    /// The shader's settings that are not slots.
    pub fn settings(&self) -> Vec<Setting> {
        SETTINGS
            .iter()
            .filter_map(|row| {
                Some(Setting {
                    path: row.path,
                    label: row.label,
                    does: does(row.path),
                    value: plain(self.state.record.at(row.path)?)?,
                })
            })
            .collect()
    }

    /// The slots of one kind.
    pub fn slots(&self, kind: SlotKind) -> usize {
        let field = list_of(kind);
        self.compiled()
            .and_then(|c| block(c, field))
            .map_or(0, <[Record]>::len)
    }

    /// What a slot holds, as its [`Edit`]s give it.
    pub fn value(&self, slot: Slot) -> Option<SlotValue> {
        let list = block(self.compiled().ok()?, list_of(slot.kind)).ok()?;
        let r = list.get(slot.index)?;
        let float = |v: &Val| match v {
            Val::Float(f) => Some(*f),
            _ => None,
        };
        Some(match slot.kind {
            SlotKind::Bitmap => SlotValue::Bitmap {
                path: named(r.get("bitmap")),
                image: i32::try_from(int(r, "image").ok()?).ok()?,
                softness: float(r.get("lod_offset")?)?,
            },
            SlotKind::Colour => SlotValue::Colour(int(r, "color").ok()? as u32),
            SlotKind::Vector => {
                let Some(Val::List(l)) = r.get("vector") else {
                    return None;
                };
                let lanes: Option<Vec<f32>> = l.iter().map(float).collect();
                SlotValue::Vector(lanes?.try_into().ok()?)
            }
        })
    }

    /// What the form calls the value at `path`, `names` being
    /// [`Self::names`]; nothing where the form has no name for it.
    pub fn field_name(names: &Names, path: &str) -> Option<String> {
        if let Some(row) = SETTINGS.iter().find(|r| r.path == path || r.copy == Some(path)) {
            return Some(row.label.to_owned());
        }
        let (list, rest) = path.strip_prefix("postprocess[0].")?.split_once('[')?;
        let (index, part) = rest.split_once(']')?;
        let index: usize = index.parse().ok()?;
        let part = part.strip_prefix('.').unwrap_or("");
        let kind = match list {
            "bitmaps" => SlotKind::Bitmap,
            "colors" => SlotKind::Colour,
            "vectors" => SlotKind::Vector,
            "properties" => return Some(format!("What moves {}", index + 1)),
            _ => return None,
        };
        let name = &names.of(Slot::new(kind, index))?.name;
        Some(match part {
            "image" => format!("{name}, which image"),
            "lod_offset" => format!("{name}, which copy is loaded"),
            _ => name.clone(),
        })
    }

    /// What a person calls every slot: the picture's own name where the
    /// shader gives it one, else what the template's passes do with it,
    /// else its kind and number.
    pub fn names(&self) -> Names {
        let kinds = [SlotKind::Bitmap, SlotKind::Colour, SlotKind::Vector];
        let slots = kinds
            .into_iter()
            .flat_map(|kind| (0..self.slots(kind)).map(move |n| Slot::new(kind, n)));
        Names::read(self.template(), slots, |slot| match slot.kind {
            SlotKind::Bitmap => self.picture_row(slot.index).map(|at| PICTURES[at].0),
            _ => None,
        })
    }

    /// What a person calls one slot.
    pub fn name(&self, slot: Slot) -> String {
        let names = self.names();
        let named = names.of(slot).map(|n| n.name.clone());
        named.unwrap_or_else(|| names::unnamed(slot))
    }

    /// The animated values.
    pub fn curves(&self) -> usize {
        self.compiled()
            .and_then(|c| block(c, "properties"))
            .map_or(0, <[Record]>::len)
    }

    /// An animated value's curve.
    pub fn curve(&self, index: usize) -> Result<Function> {
        match self.property(index)?.get("function") {
            Some(Val::Data(bytes)) => {
                Function::parse(bytes).map_err(|e| Refused(format!("curve {index}: {e}")))
            }
            _ => refuse(format!("curve {index} has no data")),
        }
    }

    /// What moves an animated value.
    pub fn driver(&self, index: usize) -> Result<Driver> {
        let p = self.property(index)?;
        Ok(match string(p.get("input")) {
            Some(function) => Driver::Object {
                function,
                range: string(p.get("input_a")),
            },
            None => Driver::Time {
                seconds: match p.get("input_b") {
                    Some(Val::Float(v)) => *v,
                    _ => 1.0,
                },
            },
        })
    }

    fn property(&self, index: usize) -> Result<&Record> {
        match block(self.compiled()?, "properties")?.get(index) {
            Some(p) => Ok(p),
            None => refuse(format!("this shader has no curve {index}")),
        }
    }

    fn compiled(&self) -> Result<&Record> {
        compiled(&self.state.record)
    }

    /// Which of the shader's own named pictures a slot holds.
    fn picture_row(&self, slot: usize) -> Option<usize> {
        let rows = block(self.compiled().ok()?, "parameter_bitmaps").ok()?;
        rows.iter()
            .take(PICTURES.len())
            .position(|r| int(r, "bitmap_index").is_ok_and(|i| i == slot as i64))
    }

    /// Refuses a template that reads slots the shader does not have.
    fn fits(&self, template: &Template) -> Result<()> {
        let needs = template.counts();
        for kind in [SlotKind::Bitmap, SlotKind::Colour, SlotKind::Vector] {
            let (needs, has) = (needs.of(kind), self.slots(kind));
            if needs > has {
                return refuse(format!(
                    "{} reads {needs} {}s and this shader has {has}",
                    read::leaf(&template.key.path),
                    kind.label().to_lowercase()
                ));
            }
        }
        Ok(())
    }

    fn edit(&self, next: &mut Record, edit: &Edit) -> Result<()> {
        match edit {
            Edit::Bitmap { slot, path, images } => {
                self.set_bitmap(next, *slot, path.as_deref(), *images)
            }
            Edit::Image { slot, image } => put(
                next,
                &self.path(Slot::new(SlotKind::Bitmap, *slot), "image")?,
                Val::Int(i64::from(*image)),
            ),
            Edit::Softness { slot, levels } => put(
                next,
                &self.path(Slot::new(SlotKind::Bitmap, *slot), "lod_offset")?,
                Val::Float(finite(*levels)?),
            ),
            Edit::Colour { slot, argb } => put(
                next,
                &self.path(Slot::new(SlotKind::Colour, *slot), "color")?,
                Val::Int(i64::from(*argb)),
            ),
            Edit::Vector { slot, value } => {
                for v in value {
                    finite(*v)?;
                }
                put(
                    next,
                    &self.path(Slot::new(SlotKind::Vector, *slot), "vector")?,
                    Val::floats(value),
                )
            }
            Edit::Curve { curve, function } => {
                self.property(*curve)?;
                checked(function)?;
                put(
                    next,
                    &format!("postprocess[0].properties[{curve}].function"),
                    Val::Data(function.clone()),
                )
            }
            Edit::Drive { curve, by } => {
                self.property(*curve)?;
                drive(next, *curve, by)
            }
            Edit::Animate {
                slot,
                part,
                by,
                function,
            } => self.animate(next, *slot, *part, by, function),
            Edit::Stop { curve } => self.stop(next, *curve),
            Edit::Setting { path, value } => set_setting(next, path, value),
        }
    }

    /// The path of a slot's field, or a refusal when there is no such slot.
    fn path(&self, slot: Slot, field: &str) -> Result<String> {
        let has = self.slots(slot.kind);
        if slot.index >= has {
            return refuse(format!(
                "this shader has {has} {}s, so there is no {} {}",
                slot.kind.label().to_lowercase(),
                slot.kind.label().to_lowercase(),
                slot.index
            ));
        }
        Ok(format!(
            "postprocess[0].{}[{}].{field}",
            list_of(slot.kind),
            slot.index
        ))
    }

    /// Puts a picture in a slot, in the shader's own parameter of that
    /// picture, and in the list of pictures the game loads ahead.
    fn set_bitmap(
        &self,
        next: &mut Record,
        slot: usize,
        path: Option<&str>,
        images: u16,
    ) -> Result<()> {
        let at = self.path(Slot::new(SlotKind::Bitmap, slot), "bitmap")?;
        let before = self.state.record.at(&at).and_then(|v| named(Some(v)));
        let target = path.map_or(Target::Null, |p| Target::Key(TagKey::new(BITM, p)));
        if before.as_deref() == path {
            return Ok(());
        }
        put(next, &at, Val::Datum(target.clone()))?;
        if let Some(row) = self.picture_row(slot) {
            let parameter = format!("parameters[0].{}", PICTURES[row].1);
            if next.at(&parameter).is_some() {
                let group = if path.is_some() {
                    BITM.as_u32()
                } else {
                    u32::MAX
                };
                put(
                    next,
                    &parameter,
                    Val::Ref {
                        group,
                        target: target.clone(),
                    },
                )?;
            }
        }
        self.list_images(next, before.as_deref(), path, images)
    }

    /// Keeps the list of images to load ahead true to the slots: one entry
    /// an image, numbered from 0, of each picture a slot holds.
    fn list_images(
        &self,
        next: &mut Record,
        before: Option<&str>,
        now: Option<&str>,
        images: u16,
    ) -> Result<()> {
        let held: Vec<Option<String>> = block(compiled(next)?, "bitmaps")?
            .iter()
            .map(|b| named(b.get("bitmap")))
            .collect();
        let gone = before.filter(|b| !held.iter().any(|h| h.as_deref() == Some(*b)));
        let mut list = block(next, "bitmap_images")?.to_vec();
        list.retain(|r| gone.is_none() || named(r.get("bitmap")).as_deref() != gone);
        if let Some(now) = now
            && !list
                .iter()
                .any(|r| named(r.get("bitmap")).as_deref() == Some(now))
        {
            let Some(def) = definition()?.child("bitmap_images") else {
                return refuse("the shader definition has no list of images");
            };
            for image in 0..images.max(1) {
                let mut r = defs::default_record(def);
                put(&mut r, "image", Val::Int(i64::from(image)))?;
                put(
                    &mut r,
                    "bitmap",
                    Val::Datum(Target::Key(TagKey::new(BITM, now))),
                )?;
                list.push(r);
            }
        }
        put(next, "bitmap_images", Val::Block(list))
    }

    /// Adds a curve and has every reader of the slot take it.
    fn animate(
        &self,
        next: &mut Record,
        slot: Slot,
        part: Part,
        by: &Driver,
        function: &[u8],
    ) -> Result<()> {
        self.path(slot, "")?;
        let what = format!("the {} of {}", part.label(), self.name(slot));
        let curve = checked(function)?;
        if part == Part::Colour && curve.colour_stops().1.is_empty() {
            return refuse(
                "a colour is animated by a curve of colours: give the curve one to four colours",
            );
        }
        if part != Part::Colour && curve.is_raw_output() {
            return refuse(format!(
                "{what} is one number, and this curve gives colours"
            ));
        }
        let Some(template) = &self.state.template else {
            return refuse(
                "the shader's template is not here, so what reads this slot is not known",
            );
        };
        let mut tree = Tree::read(self.compiled()?)?;
        let property = self.curves();
        let Ok(source) = i16::try_from(property) else {
            return refuse("this shader has as many curves as it can hold");
        };
        let mut wrote = false;
        for u in template.uses(slot) {
            let Some((kind, word, how)) = write_for(slot.kind, part, u) else {
                continue;
            };
            let list = &mut tree.writes_mut(template, u.at, u.implementation)[kind];
            if kind == BITMAPS {
                match list.iter_mut().find(|w| w.word & 0xff == word) {
                    Some(w) if w.sources.contains(&(source, 0)) => {}
                    Some(w) if w.sources.iter().any(|s| s.1 == 0) => {
                        return refuse(format!("{what} is animated already: change its curve"));
                    }
                    Some(w) => w.sources.push((source, 0)),
                    None => list.push(Write {
                        word,
                        how,
                        sources: vec![(source, 0)],
                    }),
                }
            } else {
                let lanes = lanes_written(kind, word, how);
                let same = |w: &&Write| {
                    register(kind, w.word) == register(kind, word)
                        && lanes_written(kind, w.word, w.how) & lanes != 0
                };
                match list.iter().find(same) {
                    // The template reads the slot into this register twice.
                    Some(w) if w.sources == [(source, 0)] => {}
                    Some(_) => {
                        return refuse(format!("{what} is animated already: change its curve"));
                    }
                    None => list.push(Write {
                        word,
                        how,
                        sources: vec![(source, 0)],
                    }),
                }
            }

            wrote = true;
        }
        if !wrote {
            return refuse(format!(
                "this template never reads {what}, so animating it would show nothing"
            ));
        }
        let Some(def) = tree::compiled_def()?.child("properties") else {
            return refuse("the shader definition has no list of curves");
        };
        let mut list = block(compiled(next)?, "properties")?.to_vec();
        let mut row = defs::default_record(def);
        put(&mut row, "input_b", Val::Float(1.0))?;
        put(&mut row, "function", Val::Data(function.to_vec()))?;
        list.push(row);
        put(next, "postprocess[0].properties", Val::Block(list))?;
        drive(next, property, by)?;
        tree.write(compiled_mut(next)?)
    }

    /// Takes a curve out of everything that reads it. A curve that moves a
    /// picture (its scale, offset or turn) stops the whole movement: the
    /// game reads the movement's numbers together, and one left out would
    /// keep whatever the last draw wrote there.
    fn stop(&self, next: &mut Record, curve: usize) -> Result<()> {
        self.property(curve)?;
        let mut tree = Tree::read(self.compiled()?)?;
        let before = read_by(&tree);
        let moves: Vec<u16> = tree
            .each()
            .filter(|(kind, w)| {
                *kind == BITMAPS && w.sources.iter().any(|s| s.0 as usize == curve && s.1 != 0)
            })
            .map(|(_, w)| w.word & 0xff)
            .collect();
        for (kind, w) in tree.each_mut() {
            if kind == BITMAPS && moves.contains(&(w.word & 0xff)) {
                w.sources.retain(|s| s.1 == 0);
            }
            if kind == BITMAPS {
                w.sources.retain(|s| s.0 as usize != curve);
            }
        }
        tree.retain(|kind, w| {
            let movement = kind == VERTICES && (5..=20).contains(&(w.word >> 5 & 0x1f));
            if movement {
                return !moves.contains(&(w.word >> 10 & 7));
            }
            match w.sources.first() {
                Some(first) => kind == BITMAPS || first.0 as usize != curve,
                // A write that named no curve before still names none.
                None => kind != BITMAPS,
            }
        });
        // The curves nothing reads any more go, and the rest close up. One
        // that nothing read before stays: the tag came with it.
        let after = read_by(&tree);
        let list = block(self.compiled()?, "properties")?;
        let keep: Vec<bool> = (0..list.len())
            .map(|i| i != curve && (after.contains(&i) || !before.contains(&i)))
            .collect();
        for (_, w) in tree.each_mut() {
            for s in &mut w.sources {
                let gone = keep
                    .iter()
                    .take(s.0.max(0) as usize)
                    .filter(|k| !**k)
                    .count();
                s.0 -= gone as i16;
            }
        }
        let kept = list
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(r, _)| r.clone())
            .collect();
        put(next, "postprocess[0].properties", Val::Block(kept))?;
        tree.write(compiled_mut(next)?)
    }
}

/// The curves a tree's writes name.
fn read_by(tree: &Tree) -> Vec<usize> {
    tree.each()
        .flat_map(|(_, w)| w.sources.iter().map(|s| s.0 as usize))
        .collect()
}

/// The lanes each component mode writes, x in the low bit
/// (docs/formats/tags/shader-instances.md, the modes of a vector).
const LANES: [u8; 21] = [
    1, 2, 4, 8, 7, 1, 2, 4, 8, 3, 12, 3, 12, 15, 11, 11, 7, 7, 15, 15, 15,
];

/// The lanes a constant's write reaches.
fn lanes_written(kind: usize, word: u16, how: u8) -> u8 {
    let mode = if kind == PIXELS {
        u16::from(how) & 7
    } else {
        word >> 5 & 0x1f
    };
    LANES.get(usize::from(mode)).copied().unwrap_or(0)
}

/// The register of a constant's word.
fn register(kind: usize, word: u16) -> u16 {
    if kind == PIXELS { word } else { word & 0x1f }
}

/// How an animation writes `part` where `u` reads the slot: the kind of
/// write, its word and its third byte. `None` where that reader does not
/// take the part.
fn write_for(kind: SlotKind, part: Part, u: &Use) -> Option<(usize, u16, u8)> {
    match kind {
        SlotKind::Bitmap => (part == Part::Image).then_some((BITMAPS, u.word & 0xff, 0)),
        SlotKind::Colour => {
            let mode = part.mode()?;
            let bound = LANES[usize::from(u.lanes & 7)];
            let wants = LANES[usize::from(mode)];
            (bound & wants == wants).then_some((PIXELS, u.word, mode))
        }
        SlotKind::Vector => {
            let mode = part.mode()?;
            let bound = *LANES.get(usize::from(u.word >> 5 & 0x1f))?;
            let wants = LANES[usize::from(mode)];
            (bound & wants == wants).then_some((
                VERTICES,
                (u.word & 0x1f) | u16::from(mode) << 5,
                0,
            ))
        }
    }
}

fn definition() -> Result<&'static StructDef> {
    match Defs::builtin().group(SHAD) {
        Some(d) => Ok(d),
        None => refuse("the shader definition is not installed"),
    }
}

fn compiled(record: &Record) -> Result<&Record> {
    match block(record, "postprocess")?.first() {
        Some(c) => Ok(c),
        None => refuse("this shader has nothing compiled in it"),
    }
}

fn compiled_mut(record: &mut Record) -> Result<&mut Record> {
    match record.get_mut("postprocess") {
        Some(Val::Block(list)) if !list.is_empty() => Ok(&mut list[0]),
        _ => refuse("this shader has nothing compiled in it"),
    }
}

fn list_of(kind: SlotKind) -> &'static str {
    match kind {
        SlotKind::Bitmap => "bitmaps",
        SlotKind::Colour => "colors",
        SlotKind::Vector => "vectors",
    }
}

fn put(record: &mut Record, path: &str, value: Val) -> Result<()> {
    record.set(path, value).map_err(|e| Refused(e.to_string()))
}

fn finite(v: f32) -> Result<f32> {
    if v.is_finite() {
        Ok(v)
    } else {
        refuse("that is not a number the game can use")
    }
}

/// A curve the game evaluates.
fn checked(bytes: &[u8]) -> Result<Function> {
    let f =
        Function::parse(bytes).map_err(|e| Refused(format!("that curve does not read: {e}")))?;
    if !f.kind.is_evaluated() {
        return refuse(format!(
            "the game draws nothing from a {} curve",
            f.kind.word().replace('_', " ")
        ));
    }
    Ok(f)
}

/// A string ID's text.
fn string(v: Option<&Val>) -> Option<String> {
    match v {
        Some(Val::String(Str::Text(t))) => Some(t.clone()),
        Some(Val::String(Str::Index(i))) => Some(format!("string {i:#x}")),
        _ => None,
    }
}

fn drive(next: &mut Record, curve: usize, by: &Driver) -> Result<()> {
    let at = |field: &str| format!("postprocess[0].properties[{curve}].{field}");
    match by {
        Driver::Time { seconds } => {
            if finite(*seconds)? <= 0.0 {
                return refuse("a curve driven by time takes more than 0 seconds");
            }
            put(next, &at("input"), Val::String(Str::Null))?;
            put(next, &at("input_a"), Val::String(Str::Null))?;
            put(next, &at("input_b"), Val::Float(*seconds))
        }
        Driver::Object { function, range } => {
            if function.is_empty() {
                return refuse("name the object's function that moves this curve");
            }
            put(next, &at("input"), Val::text(function))?;
            put(
                next,
                &at("input_a"),
                Val::text(range.as_deref().unwrap_or_default()),
            )
        }
    }
}

/// The words of a setting that is one of a list, or the names of a
/// setting's options, in their order.
pub fn choices(path: &str) -> &'static [String] {
    match definition()
        .ok()
        .and_then(|d| d.field(path))
        .map(|f| &f.kind)
    {
        Some(Kind::Enum { values, .. }) => values,
        Some(Kind::Flags { bits, .. }) => bits,
        _ => &[],
    }
}

/// A plain field as a setting's value.
fn plain(v: &Val) -> Option<Plain> {
    Some(match v {
        Val::Float(f) => Plain::Number(*f),
        Val::Int(i) => Plain::Whole(*i),
        Val::Enum(e) => Plain::Choice(*e),
        Val::Flags(f) => Plain::Flags(*f),
        Val::String(Str::Null) => Plain::Text(String::new()),
        Val::String(_) => Plain::Text(string(Some(v))?),
        Val::List(l) => match l.as_slice() {
            [Val::Float(r), Val::Float(g), Val::Float(b)] => Plain::Colour([*r, *g, *b]),
            _ => return None,
        },
        _ => return None,
    })
}

fn set_setting(next: &mut Record, path: &str, value: &Plain) -> Result<()> {
    let Some(row) = SETTINGS.iter().find(|r| r.path == path) else {
        return refuse(format!("a shader has no setting `{path}`"));
    };
    let Some(before) = next.at(path) else {
        return refuse(format!(
            "this shader does not have {}",
            row.label.to_lowercase()
        ));
    };
    let v = match (before, value) {
        (Val::Float(_), Plain::Number(v)) => Val::Float(finite(*v)?),
        (Val::Int(_), Plain::Whole(v)) => match u16::try_from(*v) {
            Ok(v) => Val::Int(i64::from(v)),
            Err(_) => return refuse(format!("{} is a whole number from 0 to 65535", row.label)),
        },
        (Val::List(_), Plain::Colour(c)) => {
            for v in c {
                finite(*v)?;
            }
            Val::floats(c)
        }
        (Val::String(_), Plain::Text(t)) => Val::text(t),
        (Val::Enum(_), Plain::Choice(c)) => {
            let has = choices(path).len();
            if *c as usize >= has {
                return refuse(format!("{} has {has} choices, numbered from 0", row.label));
            }
            Val::Enum(*c)
        }

        (Val::Flags(_), Plain::Flags(f)) => Val::Flags(*f),
        _ => return refuse(format!("{} takes another kind of value", row.label)),
    };
    if let Some(copy) = row.copy
        && next.at(copy).is_some()
    {
        put(next, copy, v.clone())?;
    }
    put(next, path, v)
}
