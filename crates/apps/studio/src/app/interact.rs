//! Interaction (docs/apps/studio/studio-redesign.md, "Interaction"): the one
//! clipboard and the drops, with no UI toolkit in sight.
//!
//! - [`Clip`] is what the clipboard holds: placements, a list element, a
//!   whole list, a field's value, a tag's path or text. The system clipboard
//!   gets a table for placements and groups of fields. The editor keeps the
//!   typed clip and the API can still exchange it as an envelope.
//! - [`ClipAction`] is copy, cut, paste and duplicate; [`Payload`] dropped
//!   on a [`Target`] is a drop. Both run through `App::dispatch` as
//!   [`Action::Clipboard`] and [`Action::Drop`], so the window's keys and
//!   drags and the agent API's `clipboard.*` and `drop.*` make the same
//!   edits, each one undo step.
//! - [`App::drop_check`] says what a drop would do, or why it is refused:
//!   the window's highlight and its refusal line, and `drop.check`.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use map::TagId;
use scenario_edit::edit::Op;
use scenario_edit::layers::LayerId;
use scenario_edit::{BlockKind, Command, FieldType, PaletteSlot, Role};
use serde_json::{Value, json};
use tags::registry::{Field, Kind, Layout};
use tags::repo::TagKey;

mod clipboard_text;
mod editor_clip;
#[cfg(test)]
mod entry_tests;
pub use editor_clip::{DamageCell, LookCell, ModelClip, ModelTable, SoundClip};

use sound_edit::project::{On, Ripple};
use tags::anim_keys::Kind as PoseKind;
pub(crate) use clipboard_text::{row_text, table_text};
mod placement_clip;

#[cfg(feature = "native")]
use super::assets::DropKind;
use super::field_clip::{self, FieldsClip};
use super::tag_doc::{BlockOp, TagAction, TagDoc, TagEntry, TagWrite};
use super::tag_structure::{self as structure, Entry, PasteFrom};
use super::world_tool::WorldTool;
#[cfg(feature = "native")]
use super::ToolKind;
use super::{Action, App, string_ids, tag_api, tag_tree};

/// The key that marks a clip's JSON on the system clipboard.
pub const ENVELOPE: &str = "h2studio";

/// One copied placement: its block and its entry's bytes, placement
/// included.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectClip {
    pub block: BlockKind,
    pub entry: Vec<u8>,
    /// The name of the source level, for display.
    pub map: Option<String>,
    /// The full identity of the tag in the source palette.
    pub palette: Option<TagKey>,
}

/// Where copied elements came from: what their numbers mean. A tag
/// reference and a string ID are numbers of the map, and an entry number
/// counts a list of the tag.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CopiedFrom {
    pub map: Option<String>,
    /// Distinguish different versions of a level with the same name.
    pub checksum: Option<u32>,
    /// `group:name`.
    pub tag: String,
    /// The list's path and its length when they were copied. None once
    /// they were cut out of it.
    pub list: Option<(String, u32)>,
}

impl CopiedFrom {
    fn to_json(&self) -> Value {
        json!({
            "map": self.map,
            "checksum": self.checksum,
            "tag": self.tag,
            "path": self.list.as_ref().map(|l| &l.0),
            "count": self.list.as_ref().map(|l| l.1),
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let count = v["count"].as_u64().and_then(|n| u32::try_from(n).ok());
        Some(Self {
            map: v["map"].as_str().map(str::to_owned),
            checksum: v["checksum"].as_u64().and_then(|n| u32::try_from(n).ok()),
            tag: v["tag"].as_str()?.to_owned(),
            list: v["path"].as_str().map(str::to_owned).zip(count),
        })
    }
}

/// One copied list element: its bytes, and the layout they are laid out by.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementClip {
    pub layout: String,
    pub size: u32,
    pub entry: Entry,
    pub from: Option<CopiedFrom>,
}

/// A copied list: every element.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockClip {
    pub layout: String,
    pub size: u32,
    pub elements: Vec<Entry>,
    pub from: Option<CopiedFrom>,
}

/// What the clipboard holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Objects(Vec<ObjectClip>),
    Element(ElementClip),
    Block(BlockClip),
    /// A field's value as `tag.set` takes it.
    Field { name: String, value: Value },
    /// Several fields of one element, each with its relative path, label,
    /// kind and value ([`field_clip`]).
    Fields(FieldsClip),
    /// A tag's asset id, `tag:<group>:<path>`.
    TagPath(String),
    Text(String),
    Pose { turn: [f32; 4], moved: [f32; 3] },
    Sound(SoundClip),
    Model(ModelClip),
    PackageHud(Vec<String>),
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(v: &Value, what: &str) -> Result<Vec<u8>, String> {
    v.as_str()
        .and_then(crate::fields::parse_hex)
        .ok_or_else(|| format!("{what}: hex bytes wanted"))
}

impl Clip {
    /// The kind's name, as `clipboard.get` gives it.
    pub fn kind(&self) -> &'static str {
        match self {
            Clip::Objects(_) => "placements",
            Clip::Element(_) => "element",
            Clip::Block(_) => "block",
            Clip::Field { .. } => "field",
            Clip::Fields(_) => "fields",
            Clip::TagPath(_) => "tag",
            Clip::Text(_) => "text",
            Clip::Pose { .. } => "bone-pose",
            Clip::Sound(_) => "sound-clips",
            Clip::Model(_) => "model-cells",
            Clip::PackageHud(_) => "package-hud-pieces",
        }
    }

    /// One line for the status bar and `clipboard.get`.
    pub fn summary(&self) -> String {
        match self {
            Clip::Objects(o) if o.len() == 1 => {
                format!("1 {} placement", scenario_edit::layout::block(o[0].block).label)
            }
            Clip::Objects(o) => format!("{} placements", o.len()),
            Clip::Element(e) => format!("1 {} element", e.layout),
            Clip::Block(b) => format!("{} {} elements", b.elements.len(), b.layout),
            Clip::Field { name, value } => format!("{name}: {value}"),
            Clip::Fields(f) => f.summary(),
            Clip::TagPath(asset) => asset.clone(),
            Clip::Pose { .. } => "a bone pose".into(),
            Clip::Sound(_) => "sound clips".into(),
            Clip::Model(data) => data.table().words().into(),
            Clip::PackageHud(pieces) => format!("{} HUD pieces", pieces.len()),
            Clip::Text(text) => {
                let line = text.lines().next().unwrap_or("");
                if line.chars().count() > 60 || text.lines().count() > 1 {
                    format!("{}...", line.chars().take(60).collect::<String>())
                } else {
                    line.to_owned()
                }
            }
        }
    }

    /// The clip as JSON, every kind in the envelope.
    pub fn to_json(&self) -> Value {
        let mut v = match self {
            Clip::Objects(objects) => json!({
                "objects": objects.iter().map(|o| json!({
                    "block": o.block.name(),
                    "entry": hex(&o.entry),
                    "map": o.map,
                    "palette": o.palette.as_ref().map(|tag| json!({
                        "group": tags::defs::fourcc_text(tag.group),
                        "path": tag.path,
                    })),
                })).collect::<Vec<_>>(),
            }),
            Clip::Element(e) => json!({ "layout": e.layout, "size": e.size, "bytes": hex(&e.entry.bytes), "contents": e.entry.contents }),
            Clip::Block(b) => json!({
                "layout": b.layout,
                "size": b.size,
                "elements": b.elements.iter().map(|e| hex(&e.bytes)).collect::<Vec<_>>(),
                "contents": b.elements.iter().map(|e| &e.contents).collect::<Vec<_>>(),
            }),
            Clip::Field { name, value } => json!({ "name": name, "value": value }),
            Clip::Fields(f) => f.to_json(),
            Clip::TagPath(asset) => json!({ "asset": asset }),
            Clip::Text(text) => json!({ "text": text }),
            Clip::Pose { turn, moved } => json!({ "turn": turn, "moved": moved }),
            Clip::Sound(_) => json!({ "local": true }),
            Clip::Model(data) => json!({ "cells": data }),
            Clip::PackageHud(pieces) => json!({ "pieces": pieces }),
        };
        if let Clip::Element(ElementClip { from: Some(from), .. }) | Clip::Block(BlockClip { from: Some(from), .. }) = self {
            v["from"] = from.to_json();
        }
        v[ENVELOPE] = json!(1);
        v["kind"] = json!(self.kind());
        v
    }

    /// A clip from [`Self::to_json`]'s form.
    pub fn from_json(v: &Value) -> Result<Clip, String> {
        let size = |v: &Value| {
            v["size"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("size: a whole number wanted")
        };
        let text = |key: &str| {
            v[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{key}: a string wanted"))
        };
        match v["kind"].as_str() {
            Some("placements") => {
                let list = v["objects"].as_array().ok_or("objects: a list wanted")?;
                let mut objects = Vec::new();
                for o in list {
                    let name = o["block"].as_str().unwrap_or_default();
                    objects.push(ObjectClip {
                        block: BlockKind::from_name(name)
                            .ok_or_else(|| format!("no block {name:?}"))?,
                        entry: unhex(&o["entry"], "entry")?,
                        map: o["map"].as_str().map(str::to_owned),
                        palette: placement_clip::read_palette(&o["palette"])?,
                    });
                }
                Ok(Clip::Objects(objects))
            }
            Some("element") => Ok(Clip::Element(ElementClip {
                layout: text("layout")?,
                size: size(v)?,
                entry: Entry {
                    bytes: unhex(&v["bytes"], "bytes")?,
                    contents: if v.get("contents").is_some() { editor_clip::decode(v, "contents")? } else { Default::default() },
                },
                from: CopiedFrom::from_json(&v["from"]),
            })),
            Some("block") => {
                let list = v["elements"].as_array().ok_or("elements: a list wanted")?;
                let mut elements = list.iter().map(|e| unhex(e, "elements").map(Entry::from)).collect::<Result<Vec<_>, _>>()?;
                if v.get("contents").is_some() {
                    let contents: Vec<_> = editor_clip::decode(v, "contents")?;
                    if elements.len() != contents.len() {
                        return Err("the copied entries and their contents do not match".into());
                    }
                    for (entry, contents) in elements.iter_mut().zip(contents) {
                        entry.contents = contents;
                    }
                }
                Ok(Clip::Block(BlockClip {
                    layout: text("layout")?,
                    size: size(v)?,
                    elements,
                    from: CopiedFrom::from_json(&v["from"]),
                }))
            }
            Some("field") => Ok(Clip::Field { name: text("name")?, value: v["value"].clone() }),
            Some("fields") => Ok(Clip::Fields(FieldsClip::from_json(v)?)),
            Some("tag") => Ok(Clip::TagPath(text("asset")?)),
            Some("text") => Ok(Clip::Text(text("text")?)),
            Some("bone-pose") => Ok(Clip::Pose { turn: editor_clip::decode(v, "turn")?, moved: editor_clip::decode(v, "moved")? }),
            Some("model-cells") => editor_clip::decode(v, "cells").map(Clip::Model),
            Some("package-hud-pieces") => editor_clip::decode(v, "pieces").map(Clip::PackageHud),
            Some("sound-clips") => Err("Sound clips carry audio in the Studio session that copied them".into()),
            other => Err(format!("no clip kind {other:?}")),
        }
    }

    /// The transport text used by the API and Studio's paste review.
    /// Text and tag paths pass through. A single field gives its value.
    /// Typed groups, placements and list entries use the JSON envelope.
    pub fn to_text(&self) -> String {
        match self {
            Clip::Text(text) => text.clone(),
            Clip::TagPath(asset) => asset.clone(),
            Clip::Field { value: Value::String(s), .. } => s.clone(),
            Clip::Field { value, .. } => value.to_string(),
            Clip::Sound(_) => self.summary(),
            Clip::Objects(_) | Clip::Element(_) | Clip::Block(_) | Clip::Fields(_)
            | Clip::Pose { .. } | Clip::Model(_) | Clip::PackageHud(_) => {
                self.to_json().to_string()
            }
        }
    }

    /// System clipboard text as a clip: an envelope as what it holds, a
    /// tag's asset id as that tag's path, anything else as text.
    pub fn from_text(text: &str) -> Clip {
        if text.trim_start().starts_with('{')
            && let Ok(v) = serde_json::from_str::<Value>(text)
            && v.get(ENVELOPE).is_some()
            && let Ok(clip) = Clip::from_json(&v)
        {
            return clip;
        }
        let one = text.trim();
        if one.starts_with("tag:")
            && one.matches(':').count() >= 2
            && !one.contains(char::is_whitespace)
        {
            return Clip::TagPath(one.to_owned());
        }
        Clip::Text(text.to_owned())
    }

    /// The elements the clip holds, one or a list, as a list.
    fn elements(&self) -> Option<BlockClip> {
        match self {
            Clip::Block(b) => Some(b.clone()),
            Clip::Element(e) => Some(BlockClip {
                layout: e.layout.clone(),
                size: e.size,
                elements: vec![e.entry.clone()],
                from: e.from.clone(),
            }),
            _ => None,
        }
    }

    /// The clip once its elements are cut: the list it came from is no
    /// longer the one its entry numbers count.
    fn taken_out(mut self) -> Clip {
        if let Clip::Element(ElementClip { from: Some(from), .. }) | Clip::Block(BlockClip { from: Some(from), .. }) = &mut self {
            from.list = None;
        }
        self
    }

    /// The value the clip gives a field (`tag.set`'s form): a field's
    /// value itself; text as the JSON it reads as, else as a string. A
    /// tag's path is resolved against the open map by the paste.
    pub fn value(&self) -> Option<Value> {
        match self {
            Clip::Field { value, .. } => Some(value.clone()),
            Clip::Text(text) => Some(match serde_json::from_str::<Value>(text.trim()) {
                Ok(v) if !v.is_object() => v,
                _ => Value::String(text.trim().to_owned()),
            }),
            _ => None,
        }
    }
}

/// What copy, cut and duplicate act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// The level's selected placements.
    Selection,
    /// These placements (they become the selection).
    Placements(Vec<(BlockKind, usize)>),
    /// The field at `path` of a tag of the open map; a list field is
    /// every element of the list.
    Field { tag: TagId, path: String },
    /// A list element, `parts[1]`.
    Element { tag: TagId, path: String },
    /// These elements (their indices, in any order) of the list at `path`
    /// (`parts`): a chunk of the list, copied in the list's order.
    Elements { tag: TagId, path: String, indices: Vec<u32> },
    /// These fields (their names) of the element at `element` (`parts[1]`,
    /// empty for the root).
    Fields { tag: TagId, element: String, names: Vec<String> },
    /// A tag, by its asset id.
    Tag(String),
    Text(String),
    Pose(Option<usize>),
    Sound { id: u64, on: Option<On> },
    Model(ModelClip),
    PackageHud { name: String, pieces: Vec<String> },
}

/// Where a paste lands.
#[derive(Clone, Debug, PartialEq)]
pub enum PasteTo {
    Pose(Option<usize>),
    Sound { id: u64, at: Option<u64>, track: Option<u64>, ripple: Ripple },
    Model(ModelTable),
    PackageHud { name: String, at: Option<usize> },
    /// The level, at a point: the cursor's (the viewport's pointer, else
    /// the camera's focus) when none is given.
    Cursor(Option<[f32; 3]>),
    /// A field of a tag of the open map; a list field takes elements at
    /// its end.
    Field { tag: TagId, path: String },
    /// Before a list element, `parts[1]`; the list's count as the index
    /// is its end (after the last element).
    Element { tag: TagId, path: String },
    /// Over a list element, `parts[1]`, and the ones after it when the
    /// clip holds several, replacing their values, lists and data.
    Over { tag: TagId, path: String },
    /// The fields of the element at `element` (empty for the root), as
    /// [`field_clip::plan`] matches them.
    Fields { tag: TagId, element: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClipAction {
    Copy(Source),
    /// A drop copies one selection as a single paste without replacing
    /// the clipboard, even when reading the source fails.
    CopyInto { from: TagId, path: String, indices: Vec<u32>, tag: TagId, list: String, at: Option<u32> },
    Cut(Source),
    /// `system` is the system clipboard's text when the window read it:
    /// text another program put there replaces the clip first.
    Paste { to: PasteTo, system: Option<String> },
    Duplicate(Source),
    /// Remove list elements without copying them: one, or a chunk, as one
    /// undo step. The clipboard is not changed.
    Delete(Source),
    /// Set these fields (their names) of the element at `element` of `from`
    /// in the same place of the tags `to`, as one undo step. The clipboard
    /// is not changed.
    Spread { from: TagId, element: String, names: Vec<String>, to: Vec<TagId> },
    Clear,
    Refuse(String),
}

/// What is dragged.
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    /// A tag from the Browser, by its asset id.
    Tag(String),
    /// The field that takes the tag under the pointer.
    Link(LinkField),
    /// Files from the Finder.
    Files(Vec<PathBuf>),
    /// A list element, `parts[1]`.
    Element { tag: TagId, path: String },
    /// Placements: Scene list rows, or the viewport's selection.
    Placements(Vec<(BlockKind, usize)>),
}

/// Identity of a reference independent of which tab is in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkField {
    pub tag: tags::repo::TagKey,
    pub map: Option<String>,
    pub path: String,
    datum: TagId,
}

impl LinkField {
    pub(crate) fn new(doc: &TagDoc, map: Option<&str>, tag: TagId, path: &str) -> Option<Self> {
        let tag = doc.tag(tag)?;
        Some(Self {
            tag: tags::repo::TagKey::new(tag.group, &tag.name),
            map: map.map(str::to_owned),
            path: path.to_owned(),
            datum: tag.id,
        })
    }

    fn source(&self, doc: &TagDoc) -> Result<TagId, String> {
        doc.tag(self.datum)
            .filter(|tag| tag.group == self.tag.group && tag.name.eq_ignore_ascii_case(&self.tag.path))
            .map(|tag| tag.id)
            .ok_or_else(|| "The field's tag is no longer open".into())
    }

    pub(crate) fn fitting_tags<'a>(&self, doc: &'a TagDoc) -> impl Iterator<Item = &'a TagEntry> {
        let spec = self.source(doc).ok().and_then(|source| {
            let (field, old) = read_link(doc, source, &self.path).ok()?;
            let groups = match field.kind {
                Kind::TagRef { groups } | Kind::Datum { groups } => groups,
                _ => return None,
            };
            Some((source, old, groups))
        });
        doc.tags().iter().filter(move |tag| spec.as_ref().is_some_and(|(source, old, groups)| {
            tag.id != *old && doc.fits(tag.group, groups) && doc.naming_refusal(*source, tag.id).is_none()
        }))
    }

    pub(crate) fn prepare(&self, doc: &TagDoc, target: TagId) -> Result<(TagAction, String), String> {
        let source = self.source(doc)?;
        let (field, old) = read_link(doc, source, &self.path)?;
        let off = field.storage_refusal().or_else(|| doc.refusal(source));
        if let Some(why) = crate::fields::reference::buttons(doc, off, old.0).pick {
            return Err(why.to_owned());
        }
        let groups = match &field.kind {
            Kind::TagRef { groups } | Kind::Datum { groups } => groups,
            _ => return Err("This field does not hold a tag".into()),
        };
        let to = doc.tag(target).ok_or("There is no tag to link here")?;
        if !doc.fits(to.group, groups) {
            let kinds: Vec<_> = groups.iter().map(|g| crate::fields::row::kind_name(doc, *g)).collect();
            return Err(format!("This field takes {}", kinds.join(" or ")));
        }
        if target == old {
            return Err("The field already uses this tag".into());
        }
        let value = json!(format!("{}:{}", tags::defs::fourcc_text(to.group), to.name));
        let mut action = tag_api::set_field(doc, source, &self.path, &value)?;
        if let TagAction::Write(write) = &mut action {
            if let Some(why) = doc.write_refusal(source, write.address, field.kind.width(), false) {
                return Err(why);
            }
            write.label = crate::fields::row::label(&field);
        }
        Ok((action, format!("Link {} to {}", tag_tree::leaf(&to.name), crate::fields::row::label(&field))))
    }
}

fn read_link(doc: &TagDoc, tag: TagId, path: &str) -> Result<(Field, TagId), String> {
    let (at, _, field) = tag_api::resolve(doc, tag, path)?;
    let bytes = doc.read(tag, at + field.offset, field.kind.width())
        .ok_or("The field could not be read")?;
    let id = crate::fields::reference::datum(&field.kind, &bytes).ok_or("This field does not hold a tag")?;
    Ok((field, TagId(id)))
}

impl Payload {
    /// A tag of the shader group (`tag:shad:<path>`).
    pub fn is_shader(&self) -> bool {
        matches!(self, Payload::Tag(a) if a.strip_prefix("tag:").unwrap_or(a).starts_with("shad:"))
    }
}

/// What it is dropped on.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// A reference field.
    Field { tag: TagId, path: String },
    /// A tag in the Library or a tab, by its address.
    Tag(String),
    /// An already resolved tag of the shown level.
    LocalTag(TagId),
    /// The viewport, where the cursor met the level.
    Viewport { at: [f32; 3] },
    /// The level's surface under the pointer's ray: a shader dropped
    /// there changes the material of faces (`app::bsp_surface`). `narrow`
    /// (Alt held) reaches the flat area under the pointer only.
    Surface { origin: [f32; 3], dir: [f32; 3], narrow: bool },
    /// A list (a palette is one): the drop becomes a new element.
    List { tag: TagId, path: String },
    /// A list element: the dragged element takes its place.
    Element { tag: TagId, path: String },
    /// A Scene list row: the dragged placement takes its place.
    Placement(BlockKind, usize),
    /// A layer of the viewport's View list.
    Layer(LayerId),
    /// The window: files go into `package`, else the edit target.
    Window { package: Option<String> },
}

/// What a dropped file is, by its extension.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(feature = "native")]
pub enum FileDrop {
    /// A source file that becomes a package item.
    Item(DropKind),
    /// A map, a disc image or a folder: it opens as the source.
    Source,
    /// A .glb, .gltf or .obj: a new map from it, or a replacement of the
    /// open New map package's structure (`App::mesh_drop`).
    Mesh,
    /// Not imported: why.
    Refused(String),
}

#[cfg(feature = "native")]
impl FileDrop {
    pub fn of(file: &Path) -> FileDrop {
        if let Some(kind) = DropKind::of(file) {
            return FileDrop::Item(kind);
        }
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("h2variant") => FileDrop::Refused(
                "game types are .rules scripts: drop the .rules file, or port the variant with `h2 variants port`"
                    .into(),
            ),
            Some("map" | "iso") | None => FileDrop::Source,
            Some("glb" | "gltf" | "obj") => FileDrop::Mesh,
            Some(other) => FileDrop::Refused(format!(
                "ick does not import .{other} files: it takes a .wav, a .png, a model .yaml, a \
                 .map, a disc image or a folder of maps"
            )),
        }
    }

    /// What the drop does, in words.
    pub fn does(&self, file: &Path) -> Result<String, String> {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("the file");
        match self {
            FileDrop::Item(kind) => Ok(format!("import {name} as a {} item", kind.id())),
            FileDrop::Source => Ok(format!("open {name} as the source")),
            FileDrop::Mesh => Ok(format!("import {name} as a mesh")),
            FileDrop::Refused(why) => Err(why.clone()),
        }
    }
}

/// The clipboard's state.
#[derive(Clone, Debug, Default)]
pub struct Interact {
    /// Open the shortcut editor on a row, optionally showing a clash.
    pub(crate) show_shortcut: Option<(usize, Option<super::shortcuts::Chord>)>,
    clip: Option<Clip>,
    /// Text the window has yet to put on the system clipboard.
    outgoing: Option<String>,
    /// The clip's text as the system clipboard last had it.
    text: Option<String>,
    /// Provenance of an in-editor copy, for references local to its level.
    placement_origin: Option<placement_clip::Origin>,
    /// What the last list command run for the clipboard did.
    done: Option<structure::Outcome>,
    model_paste: Option<ModelClip>,
}

impl Interact {
    pub fn clip(&self) -> Option<&Clip> {
        self.clip.as_ref()
    }

    /// Hold `clip` and send its display text to the system clipboard.
    pub fn set(&mut self, clip: Clip) {
        let text = clipboard_text::export(&clip);
        self.outgoing = Some(text.clone());
        self.text = Some(text);
        self.clip = Some(clip);
        self.placement_origin = None;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Text that is no clip of this clipboard goes to the system's.
    pub(crate) fn hand_over(&mut self, text: String) {
        self.outgoing = Some(text);
    }

    /// The text to put on the system clipboard, once.
    pub fn take_outgoing(&mut self) -> Option<String> {
        self.outgoing.take()
    }

    /// What the list command of the last copy, cut, paste, duplicate or
    /// delete did (`App::structure`), once.
    pub fn take_done(&mut self) -> Option<structure::Outcome> {
        self.done.take()
    }

    /// Read a new clipboard value, recognising our own export even if the
    /// system converted its line endings.
    fn external_clip(&self, system: &str) -> Option<Clip> {
        if system.is_empty() || self.text.as_deref() == Some(system) {
            return None;
        }
        if matches!(self.clip, Some(Clip::Fields(_) | Clip::Objects(_)))
            && system.contains("\r\n")
            && self.text.as_deref() == Some(system.replace("\r\n", "\n").as_str())
        {
            return None;
        }

        // The paste review and API can hand back the current clip's
        // envelope. Keep recognising the table already on the clipboard.
        let clip = Clip::from_text(system);
        (self.clip.as_ref() != Some(&clip)).then_some(clip)
    }

    /// The system clipboard's text as the window read it: a new value
    /// replaces the clip.
    pub fn sync_system(&mut self, system: &str) {
        if let Some(clip) = self.external_clip(system) {
            self.clip = Some(clip);
            self.text = Some(system.to_owned());
            self.placement_origin = None;
        }
    }
}

/// `parts[1]` as the list's path and the index.
pub fn split_element(path: &str) -> Result<(&str, u32), String> {
    let (list, index) = path
        .strip_suffix(']')
        .and_then(|s| s.rsplit_once('['))
        .ok_or_else(|| format!("{path}: an element's path ends with its index (parts[1])"))?;
    let index = index.parse().map_err(|_| format!("bad index in {path:?}"))?;
    Ok((list, index))
}

/// A placement entry's position, read from its bytes.
fn entry_position(kind: BlockKind, entry: &[u8]) -> Option<[f32; 3]> {
    let f = scenario_edit::layout::block(kind).role(Role::Position)?;
    let o = f.offset as usize;
    let b = entry.get(o..o + 12)?;
    Some([0, 1, 2].map(|k| f32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]])))
}

fn set_entry_position(kind: BlockKind, entry: &mut [u8], p: [f32; 3]) {
    let Some(f) = scenario_edit::layout::block(kind).role(Role::Position) else {
        return;
    };
    let o = f.offset as usize;
    if entry.len() < o + 12 {
        return;
    }
    for (k, x) in p.iter().enumerate() {
        entry[o + 4 * k..o + 4 * k + 4].copy_from_slice(&x.to_le_bytes());
    }
}

/// The copies of `objects` with their middle at `at`: each entry's bytes
/// with its position moved by the same offset. Entries with no position
/// are as they were.
pub fn placed_at(objects: &[ObjectClip], at: [f32; 3]) -> Vec<Vec<u8>> {
    let points: Vec<[f32; 3]> = objects
        .iter()
        .filter_map(|o| entry_position(o.block, &o.entry))
        .collect();
    let n = points.len().max(1) as f32;
    let middle = [0, 1, 2].map(|k| points.iter().map(|p| p[k]).sum::<f32>() / n);
    objects
        .iter()
        .map(|o| {
            let mut entry = o.entry.clone();
            if let Some(p) = entry_position(o.block, &entry) {
                let to = [0, 1, 2].map(|k| p[k] + at[k] - middle[k]);
                set_entry_position(o.block, &mut entry, to);
            }
            entry
        })
        .collect()
}

/// The tail of a block's order after entry `from` takes slot `to`: the
/// entries from the lower of the two to the end, by their old index.
pub fn moved_order(len: usize, from: usize, to: usize) -> Vec<usize> {
    let lo = from.min(to);
    let mut order: Vec<usize> = (lo..len).collect();
    let item = order.remove(from - lo);
    order.insert(to - lo, item);
    order
}

/// A list's elements `lo..=hi` after element `from` takes slot `to` (the
/// two are `lo` and `hi`): the rest move one slot towards where it was.
pub fn moved_elements(bytes: &[u8], size: usize, from: u32, to: u32) -> Vec<u8> {
    let mut elements: Vec<&[u8]> = bytes.chunks(size).collect();
    if from < to {
        elements.rotate_left(1);
    } else {
        elements.rotate_right(1);
    }
    elements.concat()
}

/// `indices` of a list of `n` elements in the list's order, each once.
fn element_order(list: &str, indices: &[u32], n: u32) -> Result<Vec<u32>, String> {
    let mut order = indices.to_vec();
    order.sort_unstable();
    order.dedup();
    if order.is_empty() {
        return Err("no element was named".into());
    }
    if let Some(bad) = order.iter().find(|&&i| i >= n) {
        return Err(format!("{list} has {n} elements: none is at {bad}"));
    }
    Ok(order)
}

/// How a tag is placed in the level.
enum PlaceBy {
    /// A block's palette lists it, or takes it as a new entry.
    Palette(PaletteSlot),
    /// The block's entry names it itself, in this field.
    Reference(u32),
}

/// The tag of `doc` an asset id (`tag:<group>:<path>`) or a `group:name`
/// names.
pub(crate) fn asset_tag<'a>(doc: &'a TagDoc, asset: &str) -> Result<&'a TagEntry, String> {
    let not_a_tag = || format!("{asset:?} is not a tag (tag:<group>:<path>)");
    let rest = asset.strip_prefix("tag:").unwrap_or(asset);
    let (group, path) = rest.split_once(':').ok_or_else(not_a_tag)?;
    let group = tags::defs::parse_fourcc(group).ok_or_else(not_a_tag)?;
    let path = path.replace('/', "\\");
    doc.tags()
        .iter()
        .find(|t| t.group == group && t.name == path)
        .ok_or_else(|| {
            format!("{path} is not in the open scenario: a tag is placed and referenced where it lives")
        })
}

/// The list field at `path`: its pair's address and its element's layout.
pub(super) fn list_at(doc: &TagDoc, tag: TagId, path: &str) -> Result<(u32, Arc<Layout>), String> {
    let (at, _, f) = tag_api::resolve(doc, tag, path)?;
    match &f.kind {
        Kind::Block(child) => Ok((at + f.offset, child.clone())),
        _ => Err(format!("{} is not a list", f.name)),
    }
}

/// The reference field of a list's element that takes tag `t`.
fn list_reference(doc: &TagDoc, child: &Layout, t: &TagEntry) -> Option<Field> {
    child
        .fields
        .iter()
        .find(|f| match &f.kind {
            Kind::TagRef { groups } => doc.fits(t.group, groups),
            _ => false,
        })
        .cloned()
}

/// What a drop inside one tag document would do, or why it is refused: a
/// tag on a reference field or on a list of references, a list element
/// on another of its list. The field panel checks its own document (the
/// open map's, or a browsed map's); [`App::drop_check`] checks the one
/// the Tags tool shows.
pub fn doc_drop_check(doc: &TagDoc, payload: &Payload, target: &Target) -> Result<String, String> {
    match (payload, target) {
        (Payload::Tag(asset), Target::Field { tag, path }) => {
            let t = asset_tag(doc, asset)?;
            let (_, _, f) = tag_api::resolve(doc, *tag, path)?;
            let groups = match &f.kind {
                Kind::TagRef { groups } | Kind::Datum { groups } => groups,
                _ => return Err(format!("{} is not a tag reference", f.name)),
            };
            if let Some(why) = doc.refusal(*tag) {
                return Err(why.to_owned());
            }
            if !doc.fits(t.group, groups) {
                let kinds: Vec<String> = groups.iter().map(|g| tags::defs::fourcc_text(*g)).collect();
                return Err(format!(
                    "{} takes {}, not a {}",
                    f.name,
                    kinds.join(", "),
                    tags::defs::fourcc_text(t.group)
                ));
            }
            if let Some(why) = doc.naming_refusal(*tag, t.id) {
                return Err(why);
            }
            Ok(format!("set {} to {}", f.name, tag_tree::leaf(&t.name)))
        }
        (Payload::Tag(asset), Target::List { tag, path }) => {
            let t = asset_tag(doc, asset)?;
            let (pair, child) = list_at(doc, *tag, path)?;
            if list_reference(doc, &child, t).is_none() {
                return Err(format!(
                    "an element of {path} has no reference a {} fits",
                    tags::defs::fourcc_text(t.group)
                ));
            }
            if let Some(why) = doc.refusal(*tag) {
                return Err(why.to_owned());
            }
            if let Some(why) = doc.block_refusal(*tag, pair, &child, &BlockOp::Add) {
                return Err(why.to_owned());
            }
            if let Some(why) = doc.naming_refusal(*tag, t.id) {
                return Err(why);
            }
            Ok(format!("add {} to {path}", tag_tree::leaf(&t.name)))
        }
        (Payload::Element { tag, path }, Target::Element { tag: onto, path: to }) => {
            let (list, from) = split_element(path)?;
            let (to_list, to) = split_element(to)?;
            if tag != onto || list != to_list {
                return Err(
                    "an element moves within its own list: copy and paste it into another".into(),
                );
            }
            let (pair, child) = list_at(doc, *tag, list)?;
            let (n, _) = doc
                .block(*tag, pair, &child)
                .ok_or("the list is outside the tag's address space")?;
            if from >= n || to >= n {
                return Err(format!("{list} has {n} elements"));
            }
            if from == to {
                return Err("it is already there".into());
            }
            if let Some(why) = doc.refusal(*tag) {
                return Err(why.to_owned());
            }
            Ok(format!("move {list}[{from}] to {to}"))
        }
        _ => Err("nothing takes that drop".into()),
    }
}

/// A disc image, a map or a folder: what Home's question takes.
#[cfg(feature = "native")]
fn is_source(path: &Path) -> bool {
    path.is_dir() || path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["iso", "xiso", "map"].contains(&e.to_ascii_lowercase().as_str()))
}

impl App {
    pub(crate) fn link_map(&self) -> Option<&str> {
        self.shown_map_name().or_else(|| self.session.map_name())
    }

    /// Identify the destination and prepare the same write for a drop
    /// check and the edit it authorises.
    fn field_link(&self, from: &LinkField, target: &Target) -> Result<(TagAction, TagId, String), String> {
        use super::graph::Address;

        if from.map.as_deref() != self.link_map() {
            return Err("Return to the level that holds the field".into());
        }
        #[cfg(feature = "native")]
        if let Some(why) = self.edit_refusal() {
            return Err(why.to_owned());
        }
        let doc = self.shown_tags();
        let target = match target {
            Target::Tag(address) => {
                let address = if address.starts_with("tag:") { address.clone() } else { format!("tag:{address}") };
                let Address::Tag { key, map, part: None } = Address::parse(&address)? else {
                    return Err("Choose a tag".into());
                };
                if map.as_deref().is_some_and(|map| self.link_map() != Some(map)) {
                    return Err("That copy belongs to another level".into());
                }
                tag_api::find_key(doc, &key).ok_or("That tag is not in this level")?
            }
            Target::Placement(kind, index) => {
                if self.browsing().is_some() {
                    return Err("This thing is in the open level".into());
                }
                self.session.scenario().and_then(|level| level.object_tag(*kind, *index))
                    .filter(|target| !target.is_none()).map(|target| target.id)
                    .ok_or("This thing does not have a tag")?
            }
            Target::LocalTag(tag) => *tag,
            Target::Field { tag, path } => read_link(doc, *tag, path)?.1,
            _ => return Err("Let go on a tag, a linked field or a thing in the level".into()),
        };
        let (action, words) = from.prepare(doc, target)?;
        Ok((action, target, words))
    }

    /// A file dropped on the window, or picked on Home. A disc is
    /// Home's answer while it asks for one, and one more game while Games
    /// is in front. A film opens in the
    /// player and a screenshot in the viewer (docs/apps/studio/films.md); a
    /// picture becomes a reference on Make or a layer of the picture in front
    /// (docs/apps/studio/design/picture.md); a sound goes on a track of the
    /// one in front, a clip into the graph in front, a camera animation into
    /// the cinematic in front. Any
    /// other source file (a WAV, a PNG, a model YAML) goes into the package
    /// the Packages page shows, else the edit target; a map, a disc image or
    /// a folder opens as the source; what nothing takes is refused with the
    /// reason (`drop.apply`).
    #[cfg(feature = "native")]
    pub fn take_file(&mut self, path: PathBuf) {
        if (self.dialog_open("scenarios") || self.dialog_open("open-package")) && is_source(&path) {
            self.dialogs.open_path = Some(path);
            return;
        }
        // While the assistant is typed in, it goes along with the message.
        if self.frame.assistant.keys {
            return self.assistant_attach(path);
        }
        if self.frame.disc_asked && self.home_front() && is_source(&path) {
            self.frame.disc_dropped = Some(path);
            return;
        }
        // With Games in front it is one more for the list.
        if self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Games) && (is_source(&path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("utoc"))) {
            return self.games_take(&path);
        }
        if let Some(id) = self.cover_drop_target()
            && path.extension().is_some_and(|ext| ["png", "jpg", "jpeg"].iter().any(|e| ext.eq_ignore_ascii_case(*e)))
        {
            let params = serde_json::json!({"id": id, "file": path});
            self.package_command(super::package_doc::method::PACKAGE_PICTURE, params);
            return;
        }
        if self.make_picture_drop(&path) {
            return;
        }
        if self.faces_file_drop(&path) {
            return;
        }
        if self.mocap_file_drop(&path) {
            return;
        }
        if let Some(action) = super::films::opens(&path) {
            self.dispatch(action);
        } else if self.picture_drop(&path) {
            // A picture is put on the one in front.
        } else if let Some(import) = self.mix_file_drop(&path) {
            self.dispatch(import);
        } else if let Some(shot) = self.cinematic_file_drop(&path) {
            for action in shot {
                self.dispatch(action);
            }
        } else {
            let package = match self.frame.chain.current().map(|l| &l.address) {
                Some(super::graph::Address::Other { kind, rest }) if kind == "pkg" => Some(rest.clone()),
                _ => None,
            };
            self.dispatch(Action::Drop { payload: Payload::Files(vec![path]), target: Target::Window { package } });
        }
    }

    /// What the clipboard holds.
    pub fn clip(&self) -> Option<&Clip> {
        self.interact.clip()
    }

    /// What a paste would hold: the system clipboard's text, when another
    /// program put it there, as a clip; else the clip.
    pub fn clip_with(&self, system: Option<&str>) -> Option<Clip> {
        system
            .and_then(|text| self.interact.external_clip(text))
            .or_else(|| self.interact.clip().cloned())
    }

    /// The text the window puts on the system clipboard, once per copy.
    pub fn take_clipboard_text(&mut self) -> Option<String> {
        self.interact.take_outgoing()
    }

    /// Before an edit of the tags the Tags tool shows (the open map's or a
    /// browsed map's): there is somewhere for the edit to go.
    fn tag_gate(&mut self) -> Result<(), String> {
        self.sync_tags();
        #[cfg(feature = "native")]
        if let Some(why) = self.edit_refusal() {
            self.edits.open_picker();
            return Err(why.to_owned());
        }
        Ok(())
    }

    /// Run tag edits as one undo step named `label`: all of them, or none.
    pub(crate) fn tag_step(
        &mut self,
        label: String,
        edit: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        self.tag_gate()?;
        let mark = self.shown_tags().undo_len();
        self.shown_tags_mut().seal();
        self.shown_tags_mut().sorted.clear();
        #[cfg(feature = "native")]
        let was = (mark, self.shown_tags().rev());
        let done = edit(self).and_then(|()| string_ids::keep_order(self.shown_tags_mut(), mark));
        if let Err(e) = done {
            self.shown_tags_mut().rollback(mark);
            return Err(e);
        }
        #[cfg(feature = "native")]
        self.note_reach(self.shown_of(), was);
        self.follow_order(self.shown_of());
        if self.shown_tags().undo_len() > mark + 1 {
            self.shown_tags_mut().squash(mark, label);
        }
        self.shown_tags_mut().seal();
        if self.browsing().is_none() {
            self.push_tag_patches();
        }
        Ok(())
    }

    /// The form shows the entries it showed after an edit put a list the
    /// game searches back in order ([`TagDoc::sorted_path`]), in this tab
    /// and the parked ones. The selected row follows by itself
    /// (`fields::PanelState::keep_selection`).
    pub(crate) fn follow_order(&mut self, of: super::edit_target::TagsOf) {
        for (tag, list, order) in self.tags_of(of).sorted.clone() {
            self.tag_fields.form.reordered(tag, &list, &order);
            self.tag_views.reordered(tag, &list, &order);
        }
    }

    pub(crate) fn tag_edit(&mut self, action: TagAction) -> Result<(), String> {
        match action {
            TagAction::Write(w) => self.shown_tags_mut().write(w),
            TagAction::Block { tag, pair, layout, op } => self.shown_tags_mut().block_op(tag, pair, &layout, &op),
            TagAction::SetString { tag, address, text, label } => {
                self.shown_tags_mut().set_string(tag, address, &text, &label)
            }
            _ => Err("not an edit of a field or a list".into()),
        }
    }

    // --- Copy ---

    fn copy_placements(&self) -> Result<Clip, String> {
        let s = self.session.scenario().ok_or("no scenario is open")?;
        let all = self.session.selection();
        if all.is_empty() {
            return Err("select a placement to copy".into());
        }
        let map = self.session.map_name().map(str::to_owned);
        let mut objects = Vec::new();
        for (kind, i) in all {
            let entry = s.new_entry(kind, Some(i), None).map_err(|e| e.to_string())?;
            objects.push(ObjectClip {
                block: kind,
                entry,
                map: map.clone(),
                palette: placement_clip::palette_key(s, kind, i),
            });
        }
        Ok(Clip::Objects(objects))
    }

    fn copy_field(&self, tag: TagId, path: &str) -> Result<Clip, String> {
        let (at, _, f) = tag_api::resolve(self.shown_tags(), tag, path)?;
        if let Kind::Block(child) = &f.kind {
            let (n, first) = self
                .shown_tags()
                .block(tag, at + f.offset, child)
                .ok_or("the list is outside the tag's address space")?;
            let mut elements = Vec::new();
            for i in 0..n {
                elements.push(Entry::read(self.shown_tags(), tag, first + i * child.size, child)?);
            }
            return Ok(Clip::Block(BlockClip {
                layout: child.name.clone(),
                size: child.size,
                elements,
                from: Some(self.copied_from(tag, path, n)),
            }));
        }
        Ok(Clip::Field { name: f.name.clone(), value: tag_api::value(self.shown_tags(), tag, at, &f) })
    }

    fn copy_element(&self, tag: TagId, path: &str) -> Result<Clip, String> {
        let (list, _) = split_element(path)?;
        let (at, layout) = tag_api::field_element(self.shown_tags(), tag, path)?;
        let entry = Entry::read(self.shown_tags(), tag, at, &layout)?;
        let n = structure::list(self.shown_tags(), tag, list).map_or(0, |l| l.count);
        let from = Some(self.copied_from(tag, list, n));
        Ok(Clip::Element(ElementClip { layout: layout.name.clone(), size: layout.size, entry, from }))
    }

    /// The elements at `indices` of the list at `list`, in the list's
    /// order, as a copied list.
    fn copy_elements(&self, tag: TagId, list: &str, indices: &[u32]) -> Result<Clip, String> {
        let (pair, child) = list_at(self.shown_tags(), tag, list)?;
        let (n, first) = self
            .shown_tags()
            .block(tag, pair, &child)
            .ok_or("the list is outside the tag's address space")?;
        let order = element_order(list, indices, n)?;
        let mut elements = Vec::new();
        for i in order {
            elements.push(Entry::read(self.shown_tags(), tag, first + i * child.size, &child)?);
        }
        let from = Some(self.copied_from(tag, list, n));
        Ok(Clip::Block(BlockClip { layout: child.name.clone(), size: child.size, elements, from }))
    }

    /// Remove the elements at `indices` of the list at `list` as one undo
    /// step with the fields that name an entry of the list by its number.
    fn remove_elements(&mut self, tag: TagId, list: &str, indices: &[u32], verb: &str) -> Result<String, String> {
        self.sync_tags();
        let count = structure::picked(indices).len();
        let done = self.list_command(tag, list, structure::Op::Remove(indices.to_vec()))?;
        Ok(format!(
            "{verb} {count} element{} of {list}{}",
            if count == 1 { "" } else { "s" },
            done.words()
        ))
    }

    /// The clip a source makes, with nothing changed yet.
    fn clip_of(&mut self, source: &Source) -> Result<Clip, String> {
        match source {
            Source::Selection => self.copy_placements(),
            Source::Placements(list) => {
                self.select_placements(list)?;
                self.copy_placements()
            }
            Source::Field { tag, path } => {
                self.sync_tags();
                self.copy_field(*tag, path)
            }
            Source::Element { tag, path } => {
                self.sync_tags();
                self.copy_element(*tag, path)
            }
            Source::Elements { tag, path, indices } => {
                self.sync_tags();
                self.copy_elements(*tag, path, indices)
            }
            Source::Fields { tag, element, names } => {
                self.sync_tags();
                field_clip::copy(self.shown_tags(), *tag, element, names).map(Clip::Fields)
            }
            Source::Tag(asset) => {
                #[cfg(feature = "native")]
                super::assets::AssetId::parse(asset)?;
                if !asset.starts_with("tag:") {
                    return Err(format!("{asset} is not a tag: only a tag's path is copied"));
                }
                Ok(Clip::TagPath(asset.clone()))
            }
            Source::Text(text) => Ok(Clip::Text(text.clone())),
            Source::Pose(node) => {
                let (turn, moved) = self.pose_off_rest(node.ok_or("Pick a bone first")?).map_err(|why| why.to_string())?;
                Ok(Clip::Pose { turn, moved })
            }
            Source::Sound { id, on } => self.copy_sound(*id, on.clone()).map(|copy| Clip::Sound(SoundClip(Arc::new(copy)))),
            Source::Model(data) => Ok(Clip::Model(data.clone())),
            Source::PackageHud { name, pieces } => {
                let copied = self.copy_package_hud(name, pieces)?;
                if copied.is_empty() { return Err("Pick a HUD piece first".into()); }
                Ok(Clip::PackageHud(copied))
            }
        }
    }

    fn select_placements(&mut self, list: &[(BlockKind, usize)]) -> Result<(), String> {
        let s = self.session.scenario().ok_or("no scenario is open")?;
        if list.is_empty() {
            return Err("no placement was named".into());
        }
        for &(kind, i) in list {
            if i >= s.block(kind).len() {
                return Err(format!("no {kind:?} placement {i}"));
            }
        }
        self.session.select_many(list.to_vec());
        Ok(())
    }

    /// Copy: the clip is held, and its text goes to the system clipboard.
    pub fn clip_copy(&mut self, source: &Source) -> Result<String, String> {
        let clip = self.clip_of(source)?;
        let said = format!("copied {}", clip.summary());
        self.hold_copied_clip(clip);
        Ok(said)
    }

    fn hold_copied_clip(&mut self, clip: Clip) {
        let origin = if matches!(&clip, Clip::Objects(_)) {
            placement_clip::Origin::of(&self.session)
        } else {
            None
        };
        self.interact.set(clip);
        self.interact.placement_origin = origin;
    }

    /// Cut: copy, then take the placements or the element out as one undo
    /// step. A field's value, a tag's path and text are not cut.
    pub fn clip_cut(&mut self, source: &Source) -> Result<String, String> {
        match source {
            Source::Selection | Source::Placements(_) => {
                let clip = self.clip_of(source)?;
                if let Some(why) = self.session.remove_selection_refusal() {
                    return Err(why.to_owned());
                }
                let n = self.session.remove_selection().map_err(|e| e.to_string())?;
                self.hold_copied_clip(clip);
                Ok(format!("cut {n} placement{}", if n == 1 { "" } else { "s" }))
            }
            Source::Element { tag, path } => {
                let clip = self.clip_of(source)?.taken_out();
                let (list, index) = split_element(path)?;
                let done = self.list_command(*tag, list, structure::Op::Block(BlockOp::Remove(index)))?;
                self.interact.set(clip);
                Ok(format!("cut {path}{}", done.words()))
            }
            Source::Elements { tag, path, indices } => {
                let clip = self.clip_of(source)?.taken_out();
                let said = self.remove_elements(*tag, path, indices, "cut")?;
                self.interact.set(clip);
                Ok(said)
            }
            Source::Pose(node) => {
                let clip = self.clip_of(source)?;
                let node = node.ok_or("Pick a bone first")?;
                self.pose_rest(&[node], &[PoseKind::Rotation, PoseKind::Translation]).map_err(|why| why.to_string())?;
                self.interact.set(clip);
                Ok("Cut the bone pose".into())
            }
            Source::Sound { id, on } => {
                let clip = self.clip_of(source)?;
                self.cut_sound(*id, on.clone())?;
                self.interact.set(clip);
                Ok("Cut sound clips".into())
            }
            Source::PackageHud { name, pieces } => {
                let clip = self.clip_of(source)?;
                self.cut_package_hud(name, pieces)?;
                self.interact.set(clip);
                Ok("Cut HUD pieces".into())
            }
            Source::Model(_) => Err("Model cells have fixed positions. Copy or clear their values".into()),
            _ => {
                Err("only placements and list elements are cut: copy this instead".into())
            }
        }
    }

    /// Delete list elements: one, or a chunk, as one undo step. The
    /// clipboard keeps what it held.
    pub fn clip_delete(&mut self, source: &Source) -> Result<String, String> {
        match source {
            Source::Element { tag, path } => {
                let (list, index) = split_element(path)?;
                self.remove_elements(*tag, list, &[index], "removed")
            }
            Source::Elements { tag, path, indices } => {
                self.remove_elements(*tag, path, indices, "removed")
            }
            _ => Err("only list elements are deleted here".into()),
        }
    }

    // --- Paste ---

    /// Copy the selected placements to a new point without changing the clipboard.
    pub(crate) fn copy_placements_to(&mut self, at: [f32; 3]) -> Result<(), String> {
        let Clip::Objects(objects) = self.copy_placements()? else {
            return Err("The selection has no placements".into());
        };
        let origin = placement_clip::Origin::of(&self.session);
        let previous = std::mem::replace(&mut self.interact.placement_origin, origin);
        let result = self.paste_objects(&objects, Some(at)).map(drop);
        self.interact.placement_origin = previous;
        result
    }

    fn paste_objects(&mut self, objects: &[ObjectClip], at: Option<[f32; 3]>) -> Result<String, String> {
        let at = at
            .or(self.tool_options.pointer)
            .unwrap_or(self.session.camera().target);
        if !at.iter().all(|x| x.is_finite()) {
            return Err("the paste point is not a finite position".into());
        }
        let s = self.session.scenario().ok_or("no scenario is open")?;
        let same_level = self.interact.placement_origin.as_ref().is_some_and(|origin| {
            origin.is_current(&self.session)
        });
        let entries = placement_clip::entries_for_paste(s, objects, at, same_level)?;
        let mut counts: Vec<(BlockKind, usize)> = Vec::new();
        for o in objects {
            match counts.iter_mut().find(|c| c.0 == o.block) {
                Some(c) => c.1 += 1,
                None => counts.push((o.block, 1)),
            }
        }
        for &(kind, adding) in &counts {
            if let Some(why) = s.add_refusal(kind) {
                return Err(why.to_owned());
            }
            let b = s.block(kind);
            let len = b.len() + adding;
            if let Some(why) = self.session.kind_growth_refusal(kind, len) {
                return Err(why.to_owned());
            }
            if scenario_edit::layout::block(kind).max_count.is_some_and(|m| len > m) {
                return Err("the block is at the engine's entry limit".into());
            }
        }
        let mut ops = Vec::new();
        let mut placed: Vec<(BlockKind, usize)> = Vec::new();
        for (o, entry) in objects.iter().zip(entries) {
            let before = placed.iter().filter(|e| e.0 == o.block).count();
            placed.push((o.block, s.block(o.block).len() + before));
            ops.push(Op::Add { block: o.block, entry });
        }
        let n = ops.len();
        let label = if n == 1 {
            format!("paste {}", objects[0].block.noun())
        } else {
            format!("paste {n} placements")
        };
        self.session
            .apply(Command { label, ops, merge: None })
            .map_err(|e| e.to_string())?;
        self.session.select_many(placed);
        Ok(format!(
            "pasted {n} placement{} at {:.2}, {:.2}, {:.2}",
            if n == 1 { "" } else { "s" },
            at[0],
            at[1],
            at[2]
        ))
    }

    /// Insert `elements` into the list at `list` of `tag`, the first at
    /// index `at` (the end when none), as one undo step.
    fn paste_elements(&mut self, tag: TagId, list: &str, at: Option<u32>, mut clip: BlockClip) -> Result<String, String> {
        self.sync_tags();
        let (pair, child) = list_at(self.shown_tags(), tag, list)?;
        let (n, _) = self
            .shown_tags()
            .block(tag, pair, &child)
            .ok_or("the list is outside the tag's address space")?;
        let first = at.unwrap_or(n);
        if first > n {
            return Err(format!("{list} has {n} elements: nothing is before {first}"));
        }
        let notice = self.prepare_entries(tag, list, first, &child, &mut clip)?;
        let from = self.pasted_from(tag, list, n, clip.from.as_ref());
        let BlockClip { layout, elements, .. } = clip;
        let count = elements.len();
        let done = self.list_command(tag, list, structure::Op::Paste { at: first, elements, from })?;
        let said = format!(
            "pasted {count} {layout} element{} into {list}",
            if count == 1 { "" } else { "s" }
        );
        Ok(said + &done.words() + &notice)
    }

    fn shown_checksum(&self) -> Option<u32> {
        self.browsing().is_none().then(|| self.session.source_checksum()).flatten()
    }

    fn foreign_entries(&self, from: &CopiedFrom) -> bool {
        from.map.as_deref().is_some_and(|map| self.shown_map_name().is_none_or(|here| !map.eq_ignore_ascii_case(here)))
            || from.checksum.zip(self.shown_checksum()).is_some_and(|(a, b)| a != b)
    }

    /// Check every child before changing the tag. Rebind a working copy
    /// so the original clip is still usable in its own map.
    fn prepare_entries(&self, tag: TagId, list: &str, first: u32, child: &Layout, clip: &mut BlockClip) -> Result<String, String> {
        if child.name != clip.layout || child.size != clip.size {
            return Err(format!("a {} element does not fit a list of {}", clip.layout, child.name));
        }
        if clip.elements.is_empty() {
            return Err("the copied list has no elements".into());
        }
        let map = clip.from.as_ref().and_then(|f| f.map.as_deref());
        let other = clip.from.as_ref().is_some_and(|from| self.foreign_entries(from));
        let mut plan = structure::Copied::default();
        let mut missing = Vec::new();
        for (i, entry) in clip.elements.iter_mut().enumerate() {
            entry.check(child, &mut plan)?;
            if other {
                let path = format!("{list}[{}]", first + i as u32);
                entry.rebind(self.shown_tags(), tag, child, &path, &mut missing);
            }
        }
        if !plan.is_empty() && let Some(why) = self.shown_tags().growth_refusal(tag) {
            return Err(why.to_owned());
        }
        Ok(if missing.is_empty() {
            String::new()
        } else {
            format!("; cleared unresolved references from {}: {}", map.unwrap_or_default(), missing.join(", "))
        })
    }

    /// Where a paste into the list at `list`, which has `n` elements, takes
    /// its elements from: the list itself only while it is as long as when
    /// they were copied, as their numbers count its entries of then.
    fn pasted_from(&self, tag: TagId, list: &str, n: u32, from: Option<&CopiedFrom>) -> PasteFrom {
        let here = self.copied_from(tag, list, n);
        match from {
            Some(from) if from.tag != here.tag || self.foreign_entries(from) => PasteFrom::Elsewhere,
            Some(from) if from.list.is_some() && from.list == here.list => PasteFrom::ThisList,
            Some(_) => PasteFrom::ThisTag,
            None => PasteFrom::Elsewhere,
        }
    }

    /// A list of a tag shown, and its length, as a clip says where it
    /// was copied from.
    fn copied_from(&self, tag: TagId, list: &str, n: u32) -> CopiedFrom {
        let doc = self.shown_tags();
        CopiedFrom {
            map: self.shown_map_name().map(str::to_owned),
            checksum: self.shown_checksum(),
            tag: doc
                .tag(tag)
                .map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name))
                .unwrap_or_default(),
            list: Some((tag_api::named_path(doc, tag, list).unwrap_or_else(|_| list.to_owned()), n)),
        }
    }

    /// Run a list command (`App::structure`) for the clipboard, and keep
    /// what it did for the reply ([`Interact::take_done`]).
    fn list_command(&mut self, tag: TagId, list: &str, op: structure::Op) -> Result<structure::Outcome, String> {
        let done = self.structure(structure::Command { tag, path: list.to_owned(), op })?;
        self.interact.done = Some(done);
        Ok(done)
    }

    /// Replace the selected entries in place, including all their children.
    fn paste_over(&mut self, tag: TagId, list: &str, at: u32, mut clip: BlockClip) -> Result<String, String> {
        self.sync_tags();
        let target = structure::list(self.shown_tags(), tag, list)?;
        let (n, first, child) = (target.count, target.address, &target.child);
        let count = clip.elements.len() as u32;
        if at >= n || count > n - at {
            return Err(format!("{list} has {n} elements: {count} do not fit over it from {at}"));
        }
        let mut notice = self.prepare_entries(tag, list, at, child, &mut clip)?;
        let from = self.pasted_from(tag, list, n, clip.from.as_ref());
        if from != PasteFrom::ThisList {
            let group = self.shown_tags().tag(tag).ok_or("the tag is gone")?.group;
            let place = format!("{}{}", super::index_links::place(&target.owner), target.field);
            let only = (from == PasteFrom::ThisTag).then_some(target.field.as_str());
            let unchecked = clip.elements.iter().map(|e| e.unchecked(group, &place, child, only)).sum();
            notice.push_str(&structure::Outcome { unchecked, ..Default::default() }.words());
        }
        let BlockClip { layout, elements, .. } = clip;
        if let Some(why) = self.shown_tags().refusal(tag) {
            return Err(why.to_owned());
        }
        self.tag_step(format!("paste over {count} {layout}"), |app| {
            for (k, entry) in elements.iter().enumerate() {
                let address = first + (at + k as u32) * child.size;
                entry.replace(app.shown_tags_mut(), tag, address, child)?;
            }
            Ok(())
        })?;
        Ok(format!("pasted over {count} {layout} element{} of {list}{notice}", if count == 1 { "" } else { "s" }))
    }

    /// What pasting the copied fields onto `element` would do, with
    /// nothing changed (`clipboard.paste` with `review`).
    pub fn fields_review(
        &mut self,
        tag: TagId,
        element: &str,
        system: Option<&str>,
    ) -> Result<field_clip::Plan, String> {
        if let Some(system) = system {
            self.interact.sync_system(system);
        }
        self.sync_tags();
        match self.interact.clip() {
            Some(Clip::Fields(f)) => field_clip::plan(self.shown_tags(), tag, element, f),
            Some(other) => Err(format!("the clipboard holds {}, not copied fields", describe(other))),
            None => Err("the clipboard is empty".into()),
        }
    }

    /// Paste copied fields onto the element at `element`: every field the
    /// plan changes, as one undo step.
    fn paste_fields(&mut self, tag: TagId, element: &str, clip: &FieldsClip) -> Result<String, String> {
        self.sync_tags();
        let plan = field_clip::plan(self.shown_tags(), tag, element, clip)?;
        if plan.changes.is_empty() {
            return Err(plan.nothing());
        }
        let mut edits = Vec::new();
        for c in &plan.changes {
            edits.push(tag_api::set_field(self.shown_tags(), tag, &c.to, &c.new)?);
        }
        let n = edits.len();
        let at = if element.is_empty() { "the tag" } else { element };
        self.tag_step(format!("paste {n} fields onto {at}"), |app| {
            edits.into_iter().try_for_each(|e| app.tag_edit(e))
        })?;
        let skipped = plan.skipped.len();
        Ok(format!(
            "pasted {n} field{} onto {at}{}",
            if n == 1 { "" } else { "s" },
            if skipped > 0 { format!(", skipped {skipped}") } else { String::new() }
        ))
    }

    /// [`ClipAction::Spread`]. A tag that cannot take a field keeps its
    /// own, and what is said names how many did not.
    fn spread_fields(&mut self, from: TagId, element: &str, names: &[String], to: &[TagId]) -> Result<String, String> {
        self.sync_tags();
        let doc = self.shown_tags();
        let clip = field_clip::copy(doc, from, element, names)?;
        let mut edits = Vec::new();
        let (mut set, mut why_not) = (0usize, Vec::new());
        for &tag in to {
            let plan = field_clip::plan(doc, tag, element, &clip);
            match plan {
                Ok(plan) if plan.changes.is_empty() => why_not.push(plan.nothing()),
                Ok(plan) => {
                    set += 1;
                    for c in &plan.changes {
                        edits.push(tag_api::set_field(doc, tag, &c.to, &c.new)?);
                    }
                }
                Err(why) => why_not.push(why),
            }
        }
        if edits.is_empty() {
            return Err(why_not.into_iter().next().unwrap_or_else(|| "Pick a tag to copy to".to_owned()));
        }
        let count = |n: usize| crate::app::frame::plural(n, "tag", "tags");
        self.tag_step(format!("copy fields to {}", count(set)), |app| edits.into_iter().try_for_each(|e| app.tag_edit(e)))?;
        let left = if why_not.is_empty() { String::new() } else { format!(", {} left as they were", count(why_not.len())) };
        Ok(format!("Copied to {}{left}", count(set)))
    }

    fn paste_value(&mut self, tag: TagId, path: &str, value: &Value) -> Result<String, String> {
        self.sync_tags();
        let set = tag_api::set_field(self.shown_tags(), tag, path, value)?;
        self.tag_step(format!("paste {path}"), |app| app.tag_edit(set))?;
        Ok(format!("pasted {value} onto {path}"))
    }

    /// Paste the clip at `to`. `system` is the system clipboard's text as
    /// the window read it.
    pub fn clip_paste(&mut self, to: &PasteTo, system: Option<&str>) -> Result<String, String> {
        self.interact.model_paste = None;
        let clip = self.checked_clip(to, system)?;
        match (to, &clip) {
            (PasteTo::Pose(node), Clip::Pose { turn, moved }) => {
                let node = node.ok_or("Pick a bone first")?;
                let (turn, at) = self.pose_on_rest(node, *turn, *moved).map_err(|why| why.to_string())?;
                let step = self.pose_drag().map_err(|why| why.to_string())?;
                self.pose_put(node, PoseKind::Rotation, turn, step).map_err(|why| why.to_string())?;
                self.pose_put(node, PoseKind::Translation, at, step).map_err(|why| why.to_string())?;
                Ok("Pasted the bone pose".into())
            }
            (PasteTo::Sound { id, at, track, ripple }, Clip::Sound(held)) => {
                self.paste_sound(*id, *at, *track, *ripple, &held.0)?;
                Ok("Pasted sound clips".into())
            }
            (PasteTo::PackageHud { name, at }, Clip::PackageHud(pieces)) => {
                self.paste_package_hud(name, *at, pieces)?;
                Ok("Pasted HUD pieces".into())
            }
            (PasteTo::Model(_), Clip::Model(data)) => {
                self.interact.model_paste = Some(data.clone());
                Ok(String::new())
            }
            (PasteTo::Cursor(at), Clip::Objects(objects)) => self.paste_objects(objects, *at),
            (PasteTo::Cursor(at), Clip::TagPath(asset)) => {
                let at = at
                    .or(self.tool_options.pointer)
                    .unwrap_or(self.session.camera().target);
                self.drop_apply(&Payload::Tag(asset.clone()), &Target::Viewport { at })
            }
            (PasteTo::Cursor(_), other) => Err(format!(
                "the clipboard holds {}: the level takes placements and tags",
                describe(other)
            )),
            (PasteTo::Field { tag, path }, Clip::Element(_) | Clip::Block(_)) => {
                self.paste_elements(*tag, path, None, clip.elements().ok_or("the clipboard holds no elements")?)
            }
            (PasteTo::Field { tag, path }, Clip::TagPath(asset)) => {
                self.sync_tags();
                let t = asset_tag(self.shown_tags(), asset)?;
                let value = json!(format!("{}:{}", tags::defs::fourcc_text(t.group), t.name));
                self.paste_value(*tag, path, &value)
            }
            (PasteTo::Field { tag, path }, Clip::Field { .. } | Clip::Text(_)) => {
                let mut value = clip.value().ok_or("the clipboard holds no value")?;
                if matches!(clip, Clip::Text(_)) {
                    self.sync_tags();
                    if let Ok((_, _, field)) = tag_api::resolve(self.shown_tags(), *tag, path) {
                        value = crate::fields::row::clipboard_units(&field, value, false);
                    }
                }
                self.paste_value(*tag, path, &value)
            }
            (PasteTo::Element { tag, path }, Clip::Element(_) | Clip::Block(_)) => {
                let (list, index) = split_element(path)?;
                self.paste_elements(*tag, list, Some(index), clip.elements().ok_or("the clipboard holds no elements")?)
            }
            (PasteTo::Over { tag, path }, Clip::Element(_) | Clip::Block(_)) => {
                let (list, index) = split_element(path)?;
                self.paste_over(*tag, list, index, clip.elements().ok_or("the clipboard holds no elements")?)
            }
            (PasteTo::Over { .. }, other) => Err(format!(
                "the clipboard holds {}: only copied elements paste over an element",
                describe(other)
            )),
            (PasteTo::Fields { tag, element }, Clip::Fields(f)) => {
                self.paste_fields(*tag, element, f)
            }
            (PasteTo::Fields { .. }, other) => Err(format!(
                "the clipboard holds {}: only copied fields paste onto an element's fields",
                describe(other)
            )),
            (PasteTo::Field { .. } | PasteTo::Element { .. }, Clip::Fields(_)) => {
                Err("the clipboard holds fields: they paste onto an element's fields".into())
            }
            (PasteTo::Field { .. } | PasteTo::Element { .. }, Clip::Objects(_)) => {
                Err("the clipboard holds placements: they paste into the level".into())
            }
            (PasteTo::Element { .. } | PasteTo::Field { .. }, other) => Err(format!(
                "the clipboard holds {}: a list takes elements",
                describe(other)
            )),
            _ => unreachable!("checked editor clipboard"),
        }
    }

    /// Duplicate in place: the selected placements, a list element (the
    /// copy follows it) or a chunk of a list (the copies follow its last).
    /// One undo step.
    pub fn clip_duplicate(&mut self, source: &Source) -> Result<String, String> {
        match source {
            Source::Selection | Source::Placements(_) => {
                if let Source::Placements(list) = source {
                    self.select_placements(list)?;
                }
                if let Some(why) = self.session.duplicate_selection_refusal() {
                    return Err(why.to_owned());
                }
                let copies = self
                    .session
                    .duplicate_selection()
                    .map_err(|e| e.to_string())?;
                Ok(format!(
                    "duplicated {} placement{}",
                    copies.len(),
                    if copies.len() == 1 { "" } else { "s" }
                ))
            }
            Source::Element { tag, path } => {
                self.sync_tags();
                let (list, index) = split_element(path)?;
                let done = self.list_command(*tag, list, structure::Op::Block(BlockOp::Duplicate(index)))?;
                Ok(format!("duplicated {path}{}", done.words()))
            }
            Source::Elements { tag, path, indices } => {
                self.sync_tags();
                let count = structure::picked(indices).len();
                let done = self.list_command(*tag, path, structure::Op::Duplicate(indices.clone()))?;
                Ok(format!(
                    "duplicated {count} element{} of {path}{}",
                    if count == 1 { "" } else { "s" },
                    done.words()
                ))
            }
            _ => {
                Err("only placements and list elements are duplicated".into())
            }
        }
    }

    /// [`Action::Clipboard`].
    pub(super) fn run_clip(&mut self, action: ClipAction) {
        self.interact.done = None;
        let r = match action {
            ClipAction::Copy(source) => self.clip_copy(&source),
            ClipAction::CopyInto { from, path, indices, tag, list, at } => {
                self.sync_tags();
                self.copy_elements(from, &path, &indices).and_then(|clip| match clip {
                    Clip::Block(block) => self.paste_elements(tag, &list, at, block),
                    _ => Err("Only list entries can be dropped here".to_owned()),
                })
            }
            ClipAction::Cut(source) => self.clip_cut(&source),
            ClipAction::Paste { to, system } => self.clip_paste(&to, system.as_deref()),
            ClipAction::Duplicate(source) => self.clip_duplicate(&source),
            ClipAction::Delete(source) => self.clip_delete(&source),
            ClipAction::Spread { from, element, names, to } => self.spread_fields(from, &element, &names, &to),
            ClipAction::Refuse(why) => Err(why),
            ClipAction::Clear => {
                self.interact.clear();
                Ok("cleared the clipboard".to_owned())
            }
        };
        match r {
            Ok(said) if said.is_empty() => {}
            Ok(said) => self.info(said),
            Err(why) => self.error(why),
        }
    }

    // --- Drops ---

    /// The palette entry that places tag `id`, or the one placing it adds
    /// ([`scenario_edit::Scenario::palette_slot`]): what a drop on the
    /// viewport, `place.scatter {item: {tag}}` and `tag.search` place by.
    pub(crate) fn palette_slot(&self, id: TagId) -> Option<PaletteSlot> {
        self.session.scenario()?.palette_slot(id)
    }

    /// The block and slot a tag is placed by: the palette that lists it or
    /// takes its kind, else a block whose entries name an item themselves.
    fn place_slot(&self, t: &TagEntry) -> Result<(BlockKind, PlaceBy), String> {
        let s = self.session.scenario().ok_or("no scenario is open")?;
        if let Some(slot) = s.palette_slot(t.id) {
            return Ok((slot.kind, PlaceBy::Palette(slot)));
        }
        if scenario_edit::layout::ITEM_GROUPS.contains(&t.group.0) {
            for b in &s.blocks {
                if b.def.role(Role::PaletteIndex).is_none()
                    && b.def.role(Role::Position).is_some()
                    && let Some(f) = b.def.fields.iter().find(|f| f.ty == FieldType::TagRef && f.editable)
                {
                    return Ok((b.def.kind, PlaceBy::Reference(f.offset)));
                }
            }
        }
        Err(format!(
            "{} is not an object a level places: no palette takes a {} tag",
            tag_tree::leaf(&t.name),
            tags::defs::fourcc_text(t.group)
        ))
    }

    fn reorder_refusal(&self, kind: BlockKind, from: usize, to: usize) -> Result<(), String> {
        let s = self.session.scenario().ok_or("no scenario is open")?;
        let def = scenario_edit::layout::block(kind);
        let n = s.block(kind).len();
        if from >= n || to >= n {
            return Err(format!("{} has {n} entries", def.label));
        }
        if from == to {
            return Err("it is already there".into());
        }
        if let Some(why) = s.remove_refusal(kind).or(def.add_refusal) {
            return Err(why.to_owned());
        }
        if kind == BlockKind::NetgameFlags {
            return Err(
                "netgame flags keep their areas and labels by slot: they are not reordered".into(),
            );
        }
        for i in from.min(to)..n {
            if !s.names_of(kind, i).is_empty() {
                return Err(format!(
                    "{} {i} has a scenario object name: a reorder would take the name off it",
                    def.label
                ));
            }
        }
        Ok(())
    }

    /// Entry `from` of a block takes slot `to`; the entries between move
    /// one slot. One undo step.
    fn move_entry(&mut self, kind: BlockKind, from: usize, to: usize) -> Result<String, String> {
        self.reorder_refusal(kind, from, to)?;
        let s = self.session.scenario().ok_or("no scenario is open")?;
        let block = s.block(kind);
        let n = block.len();
        let lo = from.min(to);
        let mut ops = Vec::new();
        // The tail comes off from the end (a swap-remove of the last entry
        // moves nothing) and goes back in its new order.
        for index in (lo..n).rev() {
            ops.push(Op::Remove { block: kind, index });
        }
        for i in moved_order(n, from, to) {
            let entry = block.entry(i).ok_or("the block changed")?.to_vec();
            ops.push(Op::Add { block: kind, entry });
        }
        self.session
            .apply(Command { label: format!("move {} {from} to {to}", kind.noun()), ops, merge: None })
            .map_err(|e| e.to_string())?;
        self.session.select(Some((kind, to)));
        Ok(format!("moved {} {from} to {to}", kind.noun()))
    }

    /// Element `from` of the list at `list` takes slot `to`: one undo
    /// step with the fields that name an entry of the list by its number.
    /// The elements keep their origins, so a Save says it as `move` lines.
    fn move_element(&mut self, tag: TagId, list: &str, from: u32, to: u32) -> Result<String, String> {
        self.sync_tags();
        let n = structure::list(self.shown_tags(), tag, list)?.count;
        if from >= n || to >= n {
            return Err(format!("{list} has {n} elements"));
        }
        if from == to {
            return Err("it is already there".into());
        }
        let order = crate::fields::form::moved_order(n, &[from], to);
        let done = self.list_command(tag, list, structure::Op::Move(order))?;
        Ok(format!("moved {list}[{from}] to {to}{}", done.words()))
    }

    fn placements_layer(list: &[(BlockKind, usize)], layer: LayerId) -> Result<(), String> {
        for &(kind, _) in list {
            if LayerId::Placement(kind) != layer && LayerId::gameplay(kind) != Some(layer) {
                return Err(format!(
                    "a {} placement is on the {} layer, not {}: a layer is the placement's block, \
                     and a placement does not change block",
                    scenario_edit::layout::block(kind).label,
                    LayerId::Placement(kind).label(),
                    layer.label()
                ));
            }
        }
        Ok(())
    }

    /// A dragged tag the open map does not hold but another map does: its
    /// key and the maps that hold it. A drop on the viewport places it
    /// (`app::place_bring`); one on a field copies it into the open map
    /// (`bring_preview_take`), as **Bring into** does.
    #[cfg(feature = "native")]
    pub fn foreign_tag(&self, asset: &str) -> Option<(tags::repo::TagKey, Vec<String>)> {
        if !self.session.is_open() || asset_tag(&self.tags, asset).is_ok() {
            return None;
        }
        let rest = asset.strip_prefix("tag:").unwrap_or(asset);
        let (group, path) = rest.split_once(':')?;
        let group = tags::defs::parse_fourcc(group)?;
        let key = tags::repo::TagKey::new(group, path.replace('/', "\\"));
        // A Halo 1 or Halo 3 thing is in the store, not in the Index.
        if super::cross_game::is_converted(&key) {
            let maps: Vec<String> = self.converted_tags().clean(&key).map(super::cross_game::Provenance::map_name).collect();
            return (!maps.is_empty()).then_some((key, maps));
        }
        let maps = self.index_now()?.reach(&super::graph::Address::tag(&key))?;
        (!maps.is_empty()).then_some((key, maps))
    }

    /// The page has the disc's maps alone, and what it read of them.
    #[cfg(not(feature = "native"))]
    pub fn foreign_tag(&self, asset: &str) -> Option<(tags::repo::TagKey, Vec<String>)> {
        if !self.session.is_open() || asset_tag(&self.tags, asset).is_ok() {
            return None;
        }
        let key = super::place_bring::key_of(asset)?;
        let maps = self.maps_with(&key);
        (!maps.is_empty()).then_some((key, maps))
    }

    /// `does`, then how the dragged tag is shared: an edit of a tag one map
    /// holds stays in that map.
    fn with_sharing(&self, does: String, asset: &str) -> String {
        let shared = asset_tag(&self.tags, asset)
            .ok()
            .map(|t| tags::repo::TagKey::new(t.group, &t.name))
            .and_then(|key| self.sharing_text(&key, self.loaded_map()));
        match shared {
            Some(shared) => format!("{does} \u{b7} {shared}"),
            None => does,
        }
    }

    /// Copy a tag another map holds into the open map: one take patch in
    /// the write target, as **Bring into** writes it.
    #[cfg(feature = "native")]
    pub(super) fn bring_dropped(&mut self, key: &tags::repo::TagKey) -> Result<String, String> {
        let map = self.loaded_map().ok_or("no level is open")?.to_owned();
        let pkg = self.patch_package(None);
        let maps = self.bring_default_maps()?;
        let from = self.bring_donor(key, None)?;
        let preview = self.bring_preview_take(&pkg, key, &from, maps)?;
        self.bring_write(&preview)?;
        Ok(format!(
            "copied {} into {map} from {from}, in {pkg}; it is This scenario's once {pkg} is applied",
            tag_tree::leaf(&key.path)
        ))
    }

    /// What dropping `payload` on `target` would do, or why it is
    /// refused. Reads only: the tag document is as the last frame (or
    /// `drop.check`) synced it.
    pub fn drop_check(&self, payload: &Payload, target: &Target) -> Result<String, String> {
        match (payload, target) {
            (Payload::Link(from), target) => self.field_link(from, target).map(|(_, _, words)| words),
            #[cfg(not(feature = "native"))]
            (Payload::Files(_), _) => Err("the browser opens files with File > Open".into()),
            #[cfg(feature = "native")]
            (Payload::Files(files), _) => {
                if files.is_empty() {
                    return Err("no file was dropped".into());
                }
                if files.len() > 1 && files.iter().any(|f| FileDrop::of(f) == FileDrop::Mesh) {
                    return Err("a mesh is dropped on its own, one at a time".into());
                }
                if files.len() > 1 && files.iter().any(|f| self.clip_drop_target(f).is_some()) {
                    return Err("an animation is dropped on its own, one at a time".into());
                }
                let mut does = Vec::new();
                for file in files {
                    if let Some(mix) = self.drops_into(file) {
                        let name = file.file_name().unwrap_or_default().to_string_lossy();
                        does.push(format!("add {name} to {}", self.doc_title(super::shell::Doc::Sound(mix))));
                        continue;
                    }
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    if self.clip_drop_target(file).is_some() {
                        does.push(format!("bring {name} into the animation graph"));
                        continue;
                    }
                    does.push(match FileDrop::of(file) {
                        FileDrop::Mesh => if let Some(tag) = self.model_drop_target() {
                            if let Some(why) = self.mesh_refusal(tag) {
                                return Err(why);
                            }
                            format!("look at {name} as the model of {}", self.doc_title(super::shell::Doc::Tag(tag)))
                        } else {
                            self.mesh_drop_does(file)?
                        },
                        other => other.does(file)?,
                    });
                }
                Ok(does.join("; "))
            }
            // An object of another map is placed at once, and comes in with
            // the level's package.
            (Payload::Tag(asset), Target::Viewport { at }) if self.brings_placed(asset) => {
                if !at.iter().all(|x| x.is_finite()) {
                    return Err("the drop point is not a finite position".into());
                }
                let (key, maps) = self.foreign_tag(asset).ok_or("the tag is in the open scenario")?;
                let block = self.placing_block(key.group).ok_or("no level places this")?;
                if let Some(why) = self.session.add_refusal(block) {
                    return Err(why.to_owned());
                }
                Ok(format!(
                    "place {} in {}, with what it needs from {}",
                    tag_tree::leaf(&key.path),
                    scenario_edit::layout::block(block).label,
                    maps[0]
                ))
            }
            // A tag the open map does not hold is copied into it first.
            #[cfg(feature = "native")]
            (Payload::Tag(asset), Target::Field { .. } | Target::List { .. } | Target::Viewport { .. })
                if self.foreign_tag(asset).is_some() =>
            {
                let (key, maps) = self.foreign_tag(asset).ok_or("the tag is in the open scenario")?;
                let map = self.loaded_map().ok_or("no level is open")?;
                Ok(format!(
                    "copies {} into {map} ({}); drop it again to use it once {map} holds it",
                    tag_tree::leaf(&key.path),
                    match maps.len() {
                        1 => format!("from {}", maps[0]),
                        n => format!("already shared by {n} maps"),
                    }
                ))
            }
            (Payload::Tag(asset), Target::Field { .. } | Target::List { .. }) => {
                let does = doc_drop_check(self.shown_tags(), payload, target)?;
                Ok(self.with_sharing(does, asset))
            }
            (Payload::Element { .. }, Target::Element { .. }) => {
                doc_drop_check(self.shown_tags(), payload, target)
            }
            (Payload::Tag(asset), Target::Viewport { at }) => {
                if !at.iter().all(|x| x.is_finite()) {
                    return Err("the drop point is not a finite position".into());
                }
                let t = asset_tag(&self.tags, asset).map_err(|why| self.not_here(asset, why))?;
                if &t.group.0 == b"char" {
                    if let Some(why) = self.squad_growth_off() {
                        return Err(why);
                    }
                    return Ok(self.with_sharing(format!("place a squad of {}", tag_tree::leaf(&t.name)), asset));
                }
                let (kind, by) = self.place_slot(t)?;
                let refusal = match &by {
                    PlaceBy::Palette(slot) => self.session.palette_slot_refusal(slot),
                    PlaceBy::Reference(_) => self.session.add_refusal(kind),
                };
                if let Some(why) = refusal {
                    return Err(why.to_owned());
                }
                let does = format!(
                    "place {} in {}",
                    tag_tree::leaf(&t.name),
                    scenario_edit::layout::block(kind).label
                );
                Ok(self.with_sharing(does, asset))
            }
            #[cfg(feature = "native")]
            (Payload::Tag(asset), Target::Surface { origin, dir, narrow }) => {
                self.surface_plan(asset, *origin, *dir, *narrow).map(|p| p.says)
            }
            (Payload::Tag(_), _) => Err(
                "a tag drops on a reference field, on a list of references or on the viewport"
                    .into(),
            ),
            (Payload::Element { .. }, _) => {
                Err("a list element drops on another element of its list".into())
            }
            (Payload::Placements(list), Target::Placement(kind, to)) => {
                let [(from_kind, from)] = list[..] else {
                    return Err("one placement is reordered at a time".into());
                };
                if from_kind != *kind {
                    return Err(format!(
                        "a {} placement stays in its block: it does not become a {}",
                        scenario_edit::layout::block(from_kind).label,
                        scenario_edit::layout::block(*kind).label
                    ));
                }
                self.reorder_refusal(*kind, from, *to)?;
                Ok(format!("move {} {from} to {to}", scenario_edit::layout::block(*kind).label))
            }
            (Payload::Placements(list), Target::Layer(layer)) => {
                if list.is_empty() {
                    return Err("no placement is dragged".into());
                }
                Self::placements_layer(list, *layer)?;
                Ok(format!("show the {} layer", layer.label()))
            }
            (Payload::Placements(_), _) => {
                Err("placements drop on a Scene row of their block, or on their layer".into())
            }
        }
    }

    /// Run a drop: what [`Self::drop_check`] said, as one undo step. The
    /// line for the status bar (empty when the edit logged its own).
    pub fn drop_apply(&mut self, payload: &Payload, target: &Target) -> Result<String, String> {
        self.drop_with_pose(payload, target, None)
    }

    pub(super) fn run_piece(&mut self, asset: String, placed: crate::viewport::placing::Placed) {
        let target = Target::Viewport { at: placed.at };
        match self.drop_with_pose(&Payload::Tag(asset.clone()), &target, Some(placed)) {
            Ok(said) => {
                let rev = self.session.world_rev();
                let count = self.world.last_piece.as_ref().filter(|old| old.0 == rev).map_or(1, |old| old.2 + 1);
                self.world.last_piece = Some((rev, asset, count));
                #[cfg(feature = "native")]
                self.piece_went_down();
                self.info(said);
            }
            Err(why) => self.error(why),
        }
    }

    fn drop_with_pose(&mut self, payload: &Payload, target: &Target, pose: Option<crate::viewport::placing::Placed>) -> Result<String, String> {
        if !matches!(payload, Payload::Files(_) | Payload::Placements(_)) {
            self.sync_tags();
        }
        if let Payload::Link(from) = payload {
            let (action, to, words) = self.field_link(from, target)?;
            self.tag_step(words.clone(), |app| app.tag_edit(action))?;
            self.remember_link(to);
            return Ok(format!("{words}. Undo puts it back."));
        }
        self.drop_check(payload, target)?;
        if let (Payload::Tag(asset), Target::Viewport { at }) = (payload, target)
            && self.brings_placed(asset)
        {
            return self.drop_brought(asset, *at, pose);
        }
        #[cfg(feature = "native")]
        if let Payload::Tag(asset) = payload
            && matches!(target, Target::Field { .. } | Target::List { .. } | Target::Viewport { .. })
            && let Some((key, _)) = self.foreign_tag(asset)
        {
            return self.bring_dropped(&key);
        }
        match (payload, target) {
            #[cfg(feature = "native")]
            (Payload::Files(files), target) => {
                let package = match target {
                    Target::Window { package } => package.clone(),
                    _ => None,
                };
                for file in files {
                    // Into the sound in front, on a track of its own where it
                    // plays from.
                    if let Some(mix) = self.drops_into(file) {
                        let at = self.mix_head(mix);
                        self.run(Action::Mix(super::mixes::MixAction::Import { mix, file: file.clone(), track: None, at }));
                        continue;
                    }
                    if let Some(tag) = self.clip_drop_target(file) {
                        return self.clip_drop_into(tag, file);
                    }
                    match FileDrop::of(file) {
                        FileDrop::Item(_) | FileDrop::Source => self.run(Action::DropFile {
                            file: file.clone(),
                            package: package.clone(),
                        }),
                        FileDrop::Mesh => {
                            if let Some(tag) = self.model_drop_target() {
                                self.preview_model_file(tag, file)?;
                            } else {
                                self.mesh_drop(file.clone());
                            }
                        }
                        FileDrop::Refused(why) => return Err(why),
                    }
                }
                Ok(String::new())
            }
            (Payload::Tag(asset), Target::Field { tag, path }) => {
                let t = asset_tag(self.shown_tags(), asset)?;
                let value = json!(format!("{}:{}", tags::defs::fourcc_text(t.group), t.name));
                let set = tag_api::set_field(self.shown_tags(), *tag, path, &value)?;
                self.tag_step(format!("drop onto {path}"), |app| app.tag_edit(set))?;
                Ok(format!("set {path} to {value}"))
            }
            (Payload::Tag(asset), Target::Viewport { at }) => {
                let t = asset_tag(&self.tags, asset)?;
                let (group, id) = (t.group, t.id);
                let name = tag_tree::leaf(&t.name).to_owned();
                if &group.0 == b"char" {
                    let character = Some(t.name.clone());
                    // It faces the camera.
                    let yaw = super::encounters::yaw_from(self.session.camera().eye(), *at) + std::f32::consts::PI;
                    let place = super::EncounterAction::PlaceSquad { name: None, character, at: *at, yaw };
                    self.encounter_apply(place).map_err(|r| r.message().to_owned())?;
                    let _ = self.take_world_tool(super::world_tool::WorldTool::Squad);
                    return Ok(format!("placed a squad of {name}"));
                }
                let (kind, by) = self.place_slot(t)?;
                let s = self.session.scenario().ok_or("no scenario is open")?;
                let mut entry = s.new_entry(kind, None, Some(*at)).map_err(|e| e.to_string())?;
                let mut ops = Vec::new();
                match by {
                    PlaceBy::Palette(slot) => {
                        if let Some(why) = self.session.palette_slot_refusal(&slot) {
                            return Err(why.to_owned());
                        }
                        ops.extend(slot.op());
                        let f = scenario_edit::layout::block(kind)
                            .role(Role::PaletteIndex)
                            .ok_or("the block has no palette")?;
                        let o = f.offset as usize;
                        entry[o..o + 2].copy_from_slice(&slot.index.to_le_bytes());
                        self.session.lay_on_surface(kind, &mut entry, *at);
                    }
                    PlaceBy::Reference(offset) => {
                        let o = offset as usize;
                        entry[o..o + 4].copy_from_slice(&group.as_u32().to_le_bytes());
                        entry[o + 4..o + 8].copy_from_slice(&id.0.to_le_bytes());
                    }
                }
                let index = s.block(kind).len();
                ops.push(Op::Add { block: kind, entry });
                // Keep the pose in the add command. A failed drop must never
                // rotate the previously selected object.
                if let Some(placed) = pose {
                    use scenario_edit::{Value as FieldValue, edit::SetField};
                    let def = scenario_edit::layout::block(kind);
                    let mut set = |field, value| ops.push(Op::Set(SetField { block: kind, index, field, value }));
                    if placed.turned {
                        if let Some(f) = def.role(Role::Rotation) {
                            set(f.name, FieldValue::Vec3(placed.ypr));
                        } else if let Some(f) = def.role(Role::Facing) {
                            set(f.name, FieldValue::Float(placed.ypr[0]));
                        }
                    }
                    if placed.scale != 1.0 && let Some(f) = def.role(Role::Scale) {
                        set(f.name, FieldValue::Float(placed.scale));
                    }
                }
                self.session
                    .apply(Command { label: format!("place {name}"), ops, merge: None })
                    .map_err(|e| e.to_string())?;
                self.session.select(Some((kind, index)));
                self.palette_placed(&[asset.strip_prefix("tag:").unwrap_or(asset).to_owned()]);
                Ok(format!(
                    "placed {name} as {} {index} at {:.2}, {:.2}, {:.2}",
                    kind.noun(), at[0], at[1], at[2]
                ))
            }
            #[cfg(feature = "native")]
            (Payload::Tag(asset), Target::Surface { origin, dir, narrow }) => {
                self.surface_apply(asset, *origin, *dir, *narrow)
            }
            (Payload::Tag(asset), Target::List { tag, path }) => {
                let t = asset_tag(self.shown_tags(), asset)?;
                let (group, id) = (t.group, t.id);
                let name = tag_tree::leaf(&t.name).to_owned();
                let (pair, child) = list_at(self.shown_tags(), *tag, path)?;
                let field = list_reference(self.shown_tags(), &child, t)
                    .ok_or("the list's elements take no such reference")?;
                let tag = *tag;
                self.tag_step(format!("add {name} to {path}"), |app| {
                    app.shown_tags_mut().block_op(tag, pair, &child, &BlockOp::Add)?;
                    let (n, start) = app
                        .shown_tags()
                        .block(tag, pair, &child)
                        .ok_or("the list is outside the tag's address space")?;
                    let mut bytes = group.as_u32().to_le_bytes().to_vec();
                    bytes.extend_from_slice(&id.0.to_le_bytes());
                    app.shown_tags_mut().write(TagWrite {
                        tag,
                        address: start + (n - 1) * child.size + field.offset,
                        bytes,
                        label: field.name.clone(),
                        merge: None,
                    })
                })?;
                Ok(format!("added {name} to {path}"))
            }
            (Payload::Element { tag, path }, Target::Element { path: to, .. }) => {
                let (list, from) = split_element(path)?;
                let (_, to) = split_element(to)?;
                self.move_element(*tag, list, from, to)
            }
            (Payload::Placements(list), Target::Placement(kind, to)) => {
                let [(_, from)] = list[..] else {
                    return Err("one placement is reordered at a time".into());
                };
                self.move_entry(*kind, from, *to)
            }
            (Payload::Placements(list), Target::Layer(layer)) => {
                let mut layers = self.layers.clone();
                layers.set(*layer, true);
                self.run(Action::SetLayers(layers));
                self.session.select_many(list.clone());
                Ok(format!("showing the {} layer", layer.label()))
            }
            _ => Err("nothing takes that drop".into()),
        }
    }

    pub(crate) fn remember_link(&mut self, target: TagId) {
        if let Some(entry) = self.shown_tags().tag(target) {
            let key = tags::repo::TagKey::new(entry.group, &entry.name);
            self.frame.recent_links.retain(|seen| seen != &key);
            self.frame.recent_links.insert(0, key);
            self.frame.recent_links.truncate(32);
        }
    }

    /// [`Action::Drop`].
    pub(super) fn run_drop(&mut self, payload: Payload, target: Target) {
        match self.drop_apply(&payload, &target) {
            Ok(said) if said.is_empty() => {}
            Ok(said) => self.info(said),
            Err(why) => self.error(why),
        }
    }

    /// The tool whose unsaved edits a drop would lose: a dropped map
    /// replaces the open one, a dropped variant the open variant.
    #[cfg(feature = "native")]
    pub(super) fn drop_discards(&self, payload: &Payload) -> Option<ToolKind> {
        let Payload::Files(files) = payload else {
            return None;
        };
        files.iter().find_map(|file| match FileDrop::of(file) {
            FileDrop::Source => [ToolKind::Scenario, ToolKind::Textures]
                .into_iter()
                .find(|t| self.tool_dirty(*t)),
            FileDrop::Item(_) | FileDrop::Mesh | FileDrop::Refused(_) => None,
        })
    }

    // --- Stepping out, and the Scene list's rows ---

    /// [`Action::StepOut`]: leave the innermost thing. The frame of the
    /// level's picture first, then edit mode,
    /// then the selection (placements, a volume), then the picked BSP
    /// area, then the tool in hand: Select is under them all.
    #[cfg(feature = "native")]
    pub(super) fn step_out(&mut self) {
        // The frame of the level's picture is over all the tools.
        if self.map_picture.framing() {
            let _ = self.frame_picture(false);
            return;
        }
        if self.camera_step_out() {
            return;
        }
        if self.path_tool.on {
            return self.desk_mut().path_step_out();
        }
        // The Water tool: the picked surface first, then the tool.
        if self.water.on {
            return self.water_step_out();
        }
        // Ground and Paint: the stroke, then the weather that runs, then the
        // tool.
        if matches!(self.world_tool(), WorldTool::Ground | WorldTool::Paint) {
            let brush = &mut self.place_tools.scatter.brush;
            if brush.painting() {
                return brush.put_away();
            }
            let ended = {
                let mut desk = self.desk_mut();
                desk.terrain_drop() || desk.terrain_stop()
            };
            if !ended {
                let _ = self.take_world_tool(WorldTool::Select);
            }
            return;
        }
        // The Geometry tool: what is being tried goes back, then the
        // selection goes, then the tool.
        if self.bsp.whole.is_some() && self.areas.mode == super::bsp_areas::AreaMode::Geometry {
            return self.step_out_of_geometry();
        }
        if let Some(target) = self.modeling.session.active {
            return self.run(Action::Model(super::modeling::ModelAction::Close(target)));
        }
        if self.desk().encounter_in_hand().is_some() {
            return self.run_encounter(super::EncounterAction::Select(None));
        }
        if self.desk().creature_in_hand().is_some() {
            return self.run_creature(super::CreatureAction::Select(None));
        }
        if self.session.selected().is_some() || !self.session.selection().is_empty() {
            return self.run(Action::Select(None));
        }
        if self.session.selected_volume().is_some() {
            return self.run(Action::SelectVolume(None));
        }
        if self.session.selected_stood().is_some() {
            return self.run(Action::SelectStructure(None));
        }
        if self.areas.selected.is_some() {
            return self.run(Action::Area(super::bsp_areas::AreaAction::Select(None)));
        }
        // The BSP editor is the Geometry tool: with nothing picked, Esc
        // leaves it, as its Done does.
        if self.level_tab() == Some(super::level_tab::LevelTab::Geometry)
            || self.areas.mode == super::bsp_areas::AreaMode::Geometry
        {
            return self.leave_geometry();
        }
        if self.bsp.whole.is_some() {
            return self.run(Action::Bsp(super::bsp_edit::BspAction::Whole(super::bsp_whole::WholeAction::Close)));
        }
        if self.blockout.on {
            let _ = self.blockout_set_mode(false, None);
            return;
        }
        if std::mem::take(&mut self.world.structure) {
            return;
        }
        // Fog: the handle that is held is let go of.
        if self.fog.drag.take().is_some() {
            return self.fog_let_go();
        }
        if self.world_tool() == WorldTool::Fog && self.mist_step_out() {
            return;
        }
        // Building: an opening being added first, then the work that runs.
        if self.world_tool() == WorldTool::Building {
            if self.building.adding().is_some() {
                return self.building.add_next(None);
            }
            if self.building_stop() {
                return;
            }
        }
        if self.stop_outlines() {
            return;
        }
        // Nothing picked and nothing open: the tool itself goes.
        let _ = self.take_world_tool(WorldTool::Select);
    }

    #[cfg(feature = "native")]
    fn step_out_of_geometry(&mut self) {
        use super::bsp_edit::BspAction;
        use super::bsp_whole::{WholeAction, WholeSelect};
        let desk = self.desk();
        let whole = if desk.whole_trying().is_some() {
            WholeAction::DragEnd { cancel: true }
        } else if desk.whole_frame().1.is_some() {
            WholeAction::Select(WholeSelect::None)
        } else {
            return self.leave_geometry();
        };
        self.run(Action::Bsp(BspAction::Whole(whole)));
    }

    /// The row of the Scene list `step` rows from the primary selection,
    /// in its block (`-1` the one above); none at the block's end.
    pub fn row_step(&self, step: i32) -> Option<(BlockKind, usize)> {
        let (kind, index) = self.session.selected()?;
        let n = self.session.scenario()?.block(kind).len();
        let to = index.checked_add_signed(step as isize)?;
        (to < n).then_some((kind, to))
    }
}

/// A clip in a refusal's words.
fn describe(clip: &Clip) -> String {
    match clip {
        Clip::Objects(_) => "placements".into(),
        Clip::Element(e) => format!("a {} element", e.layout),
        Clip::Block(b) => format!("a list of {}", b.layout),
        Clip::Field { name, .. } => format!("the value of {name}"),
        Clip::Fields(f) => format!("{} copied", f.summary()),
        Clip::TagPath(_) => "a tag's path".into(),
        Clip::Text(_) => "text".into(),
        other => other.summary(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(block: BlockKind, at: [f32; 3]) -> ObjectClip {
        let def = scenario_edit::layout::block(block);
        let mut entry = vec![0u8; def.stride as usize];
        // A byte that is no part of the position, to see it kept.
        *entry.last_mut().unwrap() = 0x5a;
        set_entry_position(block, &mut entry, at);
        ObjectClip { block, entry, map: Some("example".into()), palette: None }
    }

    fn clips() -> Vec<Clip> {
        vec![
            Clip::Objects(vec![
                object(BlockKind::Weapons, [1.0, 2.0, 3.0]),
                object(BlockKind::Scenery, [-4.5, 0.25, 9.0]),
            ]),
            Clip::Element(ElementClip { layout: "parts".into(), size: 4, entry: vec![1, 2, 0xfe, 0xff].into(), from: None }),
            Clip::Block(BlockClip {
                layout: "parts".into(),
                size: 2,
                elements: vec![vec![1, 2].into(), vec![3, 4].into(), vec![0, 0xff].into()],
                from: Some(CopiedFrom { map: Some("example".into()), checksum: None, tag: "weap:rifle".into(), list: Some(("parts".into(), 3)) }),
            }),
            Clip::Field { name: "speed".into(), value: json!(1.5) },
            Clip::Field { name: "flags".into(), value: json!(["loud", "quiet"]) },
            Clip::Field { name: "item".into(), value: json!("itmc:objects\\test\\kit") },
            Clip::Fields(FieldsClip {
                group: "weap".into(),
                layout: "weapon".into(),
                fields: vec![field_clip::FieldClip {
                    path: "speed".into(),
                    label: "Speed".into(),
                    kind: "Decimal number/4".into(),
                    value: json!(1.5),
                }],
            }),
            Clip::TagPath("tag:weap:objects\\weapons\\rifle".into()),
            Clip::Text("two\nlines".into()),
            Clip::Pose { turn: [0.0, 0.0, 0.0, 1.0], moved: [1.0, 2.0, 3.0] },
            Clip::Model(ModelClip::Looks(vec![vec![None, Some(LookCell::Share(0.25))]])),
            Clip::Model(ModelClip::Damage(vec![vec![Some(DamageCell::Step(Box::default()))]])),
            Clip::PackageHud(vec!["piece text".into()]),
        ]
    }

    #[test]
    fn every_clip_round_trips_through_its_json() {
        for clip in clips() {
            let json = clip.to_json();
            assert_eq!(json[ENVELOPE], 1, "{json}");
            assert_eq!(json["kind"], clip.kind());
            assert_eq!(Clip::from_json(&json), Ok(clip.clone()), "{json}");
            // And as text on the way: what the API hands back parses again.
            let again: Value = serde_json::from_str(&json.to_string()).unwrap();
            assert_eq!(Clip::from_json(&again), Ok(clip));
        }
        assert!(Clip::from_json(&json!({"kind": "sprocket"})).is_err());
        assert!(Clip::from_json(&json!({"kind": "element", "layout": "p", "size": 2, "bytes": "zz"})).is_err());
    }

    #[test]
    fn placements_elements_and_lists_round_trip_through_the_system_clipboard() {
        for clip in clips() {
            let text = clip.to_text();
            match &clip {
                Clip::Sound(_) => unreachable!("audio remains in this session"),
                Clip::Objects(_) | Clip::Element(_) | Clip::Block(_) | Clip::Fields(_) | Clip::TagPath(_) | Clip::Text(_)
                | Clip::Pose { .. } | Clip::Model(_) | Clip::PackageHud(_) => {
                    assert_eq!(Clip::from_text(&text), clip, "{text}");
                }
                // A field's value is plain text outside Studio; read back,
                // it is text that gives a field the same value.
                Clip::Field { value, .. } => {
                    let back = Clip::from_text(&text);
                    assert!(matches!(back, Clip::Text(_)), "{back:?}");
                    assert_eq!(back.value().as_ref(), Some(value), "{text}");
                }
            }
        }
    }

    #[test]
    fn text_from_another_program_is_text_a_tag_or_a_value() {
        assert_eq!(Clip::from_text("hello there"), Clip::Text("hello there".into()));
        assert_eq!(
            Clip::from_text(" tag:bitm:ui\\hud\\cross \n"),
            Clip::TagPath("tag:bitm:ui\\hud\\cross".into())
        );
        // Not an asset id: a sentence that starts like one, JSON that is
        // not an envelope, and an envelope that does not read.
        assert_eq!(Clip::from_text("tag: you are it"), Clip::Text("tag: you are it".into()));
        assert_eq!(Clip::from_text("{\"a\":1}"), Clip::Text("{\"a\":1}".into()));
        let broken = "{\"h2studio\":1,\"kind\":\"element\"}";
        assert_eq!(Clip::from_text(broken), Clip::Text(broken.into()));
        // Text gives a field a number, a list or a bare string.
        assert_eq!(Clip::Text(" 2.5 ".into()).value(), Some(json!(2.5)));
        assert_eq!(Clip::Text("[1,2,3]".into()).value(), Some(json!([1, 2, 3])));
        assert_eq!(Clip::Text("auto".into()).value(), Some(json!("auto")));
        assert_eq!(Clip::Text("null".into()).value(), Some(Value::Null));
        assert_eq!(Clip::TagPath("tag:weap:x".into()).value(), None);
    }

    #[test]
    fn the_clipboard_takes_outside_text_once_and_keeps_its_own_clip() {
        let mut board = Interact::default();
        let clip = clips().remove(0);
        board.set(clip.clone());
        let text = board.take_outgoing().expect("the copy goes to the system clipboard");
        assert_eq!(board.take_outgoing(), None, "once");
        // The window reads back what it put there: the clip stays typed.
        board.sync_system(&text);
        assert_eq!(board.clip(), Some(&clip));
        // Another program copied since: its text is the clip now.
        board.sync_system("from elsewhere");
        assert_eq!(board.clip(), Some(&Clip::Text("from elsewhere".into())));
        assert_eq!(board.take_outgoing(), None, "nothing to write back");
        // An empty system clipboard changes nothing.
        board.sync_system("");
        assert_eq!(board.clip(), Some(&Clip::Text("from elsewhere".into())));
        board.clear();
        assert_eq!(board.clip(), None);
    }

    #[test]
    fn pasted_placements_keep_their_layout_about_the_cursor() {
        let objects = vec![
            object(BlockKind::Weapons, [0.0, 0.0, 1.0]),
            object(BlockKind::Weapons, [2.0, 4.0, 1.0]),
        ];
        let placed = placed_at(&objects, [10.0, 10.0, 5.0]);
        let at = |i: usize| entry_position(BlockKind::Weapons, &placed[i]).unwrap();
        // The middle (1, 2, 1) goes to the cursor; each keeps its offset.
        assert_eq!(at(0), [9.0, 8.0, 5.0]);
        assert_eq!(at(1), [11.0, 12.0, 5.0]);
        // Nothing else of the entry changes.
        assert_eq!(placed[0].last(), Some(&0x5a));
        assert_eq!(placed[0].len(), objects[0].entry.len());
        // One placement lands on the cursor itself.
        let one = placed_at(&objects[..1], [3.0, 2.0, 1.0]);
        assert_eq!(entry_position(BlockKind::Weapons, &one[0]), Some([3.0, 2.0, 1.0]));
    }

    #[test]
    fn a_reorder_moves_one_and_shifts_the_rest() {
        // Entry 1 to slot 3 of five: the tail from 1 is 2, 3, 1, 4.
        assert_eq!(moved_order(5, 1, 3), [2, 3, 1, 4]);
        // Entry 3 to slot 1: 3, 1, 2, 4.
        assert_eq!(moved_order(5, 3, 1), [3, 1, 2, 4]);
        assert_eq!(moved_order(2, 0, 1), [1, 0]);
        // The same on a list's bytes, two bytes an element.
        let bytes = [10, 11, 20, 21, 30, 31];
        assert_eq!(moved_elements(&bytes, 2, 0, 2), [20, 21, 30, 31, 10, 11]);
        assert_eq!(moved_elements(&bytes, 2, 2, 0), [30, 31, 10, 11, 20, 21]);
    }

    #[test]
    fn an_elements_path_ends_with_its_index() {
        assert_eq!(split_element("parts[1]"), Ok(("parts", 1)));
        assert_eq!(split_element("parts[0].bones[12]"), Ok(("parts[0].bones", 12)));
        assert!(split_element("parts").is_err());
        assert!(split_element("parts[x]").is_err());
    }

    #[test]
    fn a_dropped_file_is_imported_opened_or_refused_with_a_reason() {
        let of = |f: &str| FileDrop::of(Path::new(f));
        assert_eq!(of("boing.wav"), FileDrop::Item(DropKind::Sound));
        assert_eq!(of("icon.PNG"), FileDrop::Item(DropKind::Bitmap));
        assert_eq!(of("pogo.yaml"), FileDrop::Item(DropKind::Model));
        assert!(matches!(of("slayer pro.h2variant"), FileDrop::Refused(_)));
        assert_eq!(of("lockout.map"), FileDrop::Source);
        assert_eq!(of("halo2.iso"), FileDrop::Source);
        assert_eq!(of("/games/maps"), FileDrop::Source);
        for file in ["crate.obj", "walk.glb", "yard.GLTF"] {
            assert_eq!(of(file), FileDrop::Mesh, "{file}");
        }
        match of("notes.docx") {
            FileDrop::Refused(why) => assert!(why.contains(".docx"), "{why}"),
            other => panic!("notes.docx: {other:?}"),
        }
        let wav = Path::new("/tmp/boing.wav");
        assert_eq!(FileDrop::of(wav).does(wav), Ok("import boing.wav as a sound item".into()));
        assert_eq!(FileDrop::of(Path::new("a.obj")).does(Path::new("a.obj")), Ok("import a.obj as a mesh".into()));
    }

    #[test]
    fn a_placement_drops_on_its_own_layer_only() {
        let weapon = [(BlockKind::Weapons, 0)];
        assert!(App::placements_layer(&weapon, LayerId::Placement(BlockKind::Weapons)).is_ok());
        let why = App::placements_layer(&weapon, LayerId::Placement(BlockKind::Vehicles)).unwrap_err();
        assert!(why.contains("does not change block"), "{why}");
        // A spawn point is on its block's layer and on Spawn points.
        let spawn = [(BlockKind::StartingLocations, 2)];
        assert!(App::placements_layer(&spawn, LayerId::SpawnPoints).is_ok());
        assert!(App::placements_layer(&spawn, LayerId::Placement(BlockKind::StartingLocations)).is_ok());
        assert!(App::placements_layer(&spawn, LayerId::Structure).is_err());
    }
}

#[cfg(feature = "native")]
impl App {
    /// Route every Cancel button to the operation its progress describes.
    pub(crate) fn cancel_work(&mut self, task: &super::activity::Task) {
        if task.cancel.is_none() {
            return;
        }
        match task.key.as_str() {
            "open" => self.cancel_load(),
            "source-open" => self.cancel_source_open(),
            "disc" => self.cancel_workspace_extract(),
            "games-scan" => self.cancel_content_scan(),
            "extract" => self.cancel_extract(),
            _ => {
                if let Some(job) = task.job
                    && let Err(why) = self.jobs.stop(job)
                {
                    self.error(why);
                }
            }
        }
    }
}
