//! The field panel's row model: one element of a tag as rows a person can
//! read, with no UI calls. The panel draws these rows and `tag.data`
//! returns them, so the two never disagree (`docs/apps/studio/tag-editing.md`,
//! "One row model").
use std::collections::BTreeMap;

use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Hint, Kind, Layout, Unit};

use crate::App;
use crate::app::TagDoc;
use crate::app::tag_api;
use crate::app::tag_doc::STRUCTURAL;
#[cfg(feature = "native")]
use crate::play::LinkState;
use crate::play::issues::IssueIndex;
use crate::play::tag_sync::{self, Effect};
use crate::ui::kit::form::sheet::Mark;

/// Why a scenario placement list is read-only in the Tags tool.
pub const EDITED_IN_SCENE: &str = "Edited in Scene.";
/// Why padding is read-only.
pub const PADDING: &str = "Padding: shown, not edited.";

/// The line over the open Unnamed fields group of an element nothing
/// names.
pub const NO_NAMES: &str = "No field of this kind of tag has a name yet.";

/// Words written in upper case in a derived label.
const ACRONYMS: [&str; 9] = ["lod", "hud", "ai", "bsp", "id", "fov", "uv", "adpcm", "wma"];

/// The game link as the panel shows it: effects show only with a game
/// connected on the same map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// No game, a game on another map, or a browsed map.
    #[default]
    Off,
    Viewing,
    Editing,
}

impl Link {
    /// The open map's link, as the bridge last published it.
    pub fn of(app: &App) -> Self {
        if app.browsing().is_some() {
            return Self::Off;
        }
        #[cfg(feature = "native")]
        match app.pairing.link.as_ref().map(|l| &l.state) {
            Some(LinkState::Viewing { .. }) => return Self::Viewing,
            Some(LinkState::Editing { .. }) => return Self::Editing,
            _ => {}
        }
        // No game runs beside the page in the browser.
        Self::Off
    }

    pub fn connected(self) -> bool {
        self != Self::Off
    }
}

/// What a row needs besides its element.
pub struct Context<'a> {
    pub link: Link,
    /// The link's marks (empty with no game).
    pub issues: &'a IssueIndex,
    /// The element's `tag.set` path: empty for the root, else ending in a
    /// dot (`parts[1].`).
    pub prefix: &'a str,
}

/// A changed field's state in the connected game.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    /// `mismatch` or `refused` (`play::issues::Kind`).
    pub kind: &'static str,
    pub text: String,
}

/// What became of a changed field with a game connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sending {
    /// Edit is on and the game took it.
    Sent,
    /// Viewing: the change waits in Pending until Edit is turned on.
    Waiting,
    /// Sent, and the game reads it when the map reloads.
    WaitingForReload,
    /// The game refused it, or holds another value (`live` says which).
    NotSent,
}

impl Sending {
    /// The id in `tag.data`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Waiting => "waiting",
            Self::WaitingForReload => "waiting_for_reload",
            Self::NotSent => "not_sent",
        }
    }

    /// The row's chip: `Sent` with when the game reads it (`Sent · Not
    /// known`), else the state in words.
    pub fn chip(self, effect: Effect) -> &'static str {
        match (self, effect) {
            (Self::Sent, Effect::Now) => "Sent · Now",
            (Self::Sent, Effect::NextUse) => "Sent · Next use",
            (Self::Sent, Effect::NextSpawn) => "Sent · Next spawn",
            (Self::Sent, Effect::Reload) => "Sent · After reload",
            (Self::Sent, Effect::NotKnown) => "Sent · Not known",
            (Self::Waiting, _) => "Waiting",
            (Self::WaitingForReload, _) => "Waiting for reload",
            (Self::NotSent, _) => "Not sent",
        }
    }
}

/// A changed field's [`Sending`]: none unless a game is connected and the
/// field is changed and editable. `refused` is a mismatch or refusal mark
/// on the field; `reloading` that the tag has a change waiting for a
/// reload.
pub fn sending(
    link: Link,
    edited: bool,
    read_only: bool,
    effect: Effect,
    refused: bool,
    reloading: bool,
) -> Option<Sending> {
    if !link.connected() || !edited || read_only {
        return None;
    }
    Some(if refused {
        Sending::NotSent
    } else if link == Link::Viewing {
        Sending::Waiting
    } else if effect == Effect::Reload && reloading {
        Sending::WaitingForReload
    } else {
        Sending::Sent
    })
}

/// A list's elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List {
    pub count: u32,
    /// The first element's address.
    pub address: u32,
    /// Elements its source has room for.
    pub capacity: u32,
}

/// One field of an element, as the panel shows it.
pub struct Row<'a> {
    pub field: &'a Field,
    /// The field's address.
    pub address: u32,
    /// The name in words.
    pub label: String,
    pub type_words: &'static str,
    pub unit: Option<&'static str>,
    /// Whether the value differs from the loaded file.
    pub edited: bool,
    /// Why the field is not edited here, as a sentence.
    pub read_only: Option<&'static str>,
    /// A zero reference remains storage even when the entire tag is read only.
    reserved_zero: bool,
    pub effect: Effect,
    pub why: &'static str,
    /// The chip at the row's right edge: only with a game connected; a
    /// changed field's [`Sending`], else when a change takes effect (for a
    /// `not_known` field, none).
    pub chip: Option<&'static str>,
    /// A changed field's state in the connected game.
    pub sending: Option<Sending>,
    pub live: Option<Live>,
    /// The `tag.set` path.
    pub path: String,
    /// What a list or data field holds, in words.
    pub summary: Option<String>,
    pub list: Option<List>,
    pub(super) data: Option<super::data::Data>,
    pub(super) script_list: Option<super::data::ScriptList>,
    /// Saved differs from Disc: an enabled package changes the field
    /// ([`saved_differs`]).
    pub saved_edited: bool,
}

/// What the panel drew for a row, kept for tests and the agent API to
/// compare with [`Row::json`].
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub path: String,
    pub label: String,
    pub edited: bool,
    pub chip: Option<&'static str>,
    pub summary: Option<String>,
}

/// The rows of the element at `at` laid out by `layout`, one per field in
/// offset order.
pub fn rows<'a>(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &'a Layout,
    cx: &Context,
) -> Vec<Row<'a>> {
    let refusal = doc.refusal(tag);
    let (def, extension) = root_def(doc, tag, at, layout);
    tags::registry::display_order(layout, def, extension)
        .into_iter()
        .map(|i| row(doc, tag, at, layout, &layout.fields[i], refusal, cx))
        .collect()
}

/// A tag root's definition and whether its engine extension is present,
/// so its fields list in display order (`beside=`) and a retail tag hides
/// the extension (`docs/formats/tags/tag-definitions.md`, "Engine
/// extensions"). Anything but a group root lists in byte order.
fn root_def(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
) -> (Option<&'static tags::defs::StructDef>, Option<tags::repo::TagFormat>) {
    let Some(entry) = doc.tag(tag).filter(|e| e.address == at) else {
        return (None, None);
    };
    let Some(def) = tags::defs::Defs::builtin()
        .group(entry.group)
        .filter(|d| d.root_len(entry.format) == layout.size)
    else {
        return (None, None);
    };
    let present = def.extension_end(entry.format).is_some_and(|end| {
        doc.read(tag, at, end)
            .is_some_and(|b| def.extension_present(entry.format, &b))
    });
    (Some(def), present.then_some(entry.format))
}

fn row<'a>(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
    f: &'a Field,
    refusal: Option<&'static str>,
    cx: &Context,
) -> Row<'a> {
    let a = at + f.offset;
    let width = f.kind.width();
    let now = doc.read(tag, a, width);
    let word = |at: usize, n: usize| now.as_deref().map_or(0, |b| le(&b[at..at + n]));
    let data = (matches!(f.kind, Kind::Data) && now.is_some()).then(|| {
        super::data::Data::read(doc, tag, at, layout, f, (word(0, 4) as u32, word(4, 4) as u32))
    });
    // Against its own element's file value, wherever list edits moved
    // the element (`TagDoc::element_origin`); a new element's fields are
    // all edits.
    let edited = match (&now, doc.read_origin(tag, at, f.offset, width)) {
        (Some(now), Ok(Some(file))) => now.as_slice() != file,
        (Some(_), Ok(None)) => doc.is_changed(tag),
        (Some(_), Err(_)) => true,
        _ => false,
    } || data.as_ref().is_some_and(|d| d.edited);
    let scene = matches!(f.kind, Kind::Block(_)) && doc.scene_block(tag, a).is_some();
    let read_only = reason(&f.kind, scene, refusal).or_else(|| f.storage_refusal());
    // A reserved zero is the format's, never a tag: shown only (finding 14).
    let zero = match f.kind {
        Kind::TagRef { .. } => now.as_deref().is_some_and(|b| le(&b[4..8]) == 0),
        Kind::Datum { .. } => now.as_deref().is_some_and(|b| le(&b[0..4]) == 0),
        _ => false,
    };
    let read_only = read_only.or(zero.then_some(super::reference::RESERVED_ZERO));
    let (effect, why) = tag_sync::effect(doc, tag, a, f);
    let live = cx
        .link
        .connected()
        .then(|| cx.issues.tag_field(tag, a).next())
        .flatten()
        .map(|issue| Live {
            kind: issue.kind.name(),
            text: issue.text.clone(),
        });
    let state = sending(
        cx.link,
        edited,
        read_only.is_some(),
        effect,
        live.is_some(),
        cx.issues.tag_waiting(tag),
    );
    let shown = match state {
        Some(s) => Some(s.chip(effect)),
        None => chip(cx.link, effect, edited, read_only.is_some()),
    };
    let mut script_list = None;
    let (list, summary) = match &f.kind {
        Kind::Block(child) => match doc.block(tag, a, child) {
            Some((count, address)) => {
                let capacity = doc.capacity(tag, a);
                let list = List {
                    count,
                    address,
                    capacity,
                };
                script_list = super::data::ScriptList::read(doc, tag, f, child, list);
                let summary = script_list.as_ref().map_or_else(
                    || items(count, capacity),
                    |script| format!("{}, {}", script.title, script.count),
                );
                (Some(list), Some(summary))
            }
            None => (None, None),
        },
        Kind::Data => (None, data.as_ref().map(super::data::Data::summary)),
        Kind::Enum { bytes: n, values } => (
            None,
            Some(choice_text(values, word(0, usize::from(*n)) as u32)),
        ),
        Kind::Flags { bytes: n, bits } => {
            let n = usize::from(*n);
            (None, Some(switches_text(bits, word(0, n), 8 * n as u32)))
        }
        Kind::TagRef { .. } => (None, Some(reference_text(doc, word(4, 4) as u32))),
        Kind::Datum { .. } => (None, Some(reference_text(doc, word(0, 4) as u32))),
        _ => (None, None),
    };
    Row {
        field: f,
        address: a,
        label: label(f),
        // A colour field of any form reads as a colour.
        type_words: if super::colour::form(f).is_some() {
            "Colour"
        } else {
            type_words(&f.kind)
        },
        unit: unit(f),
        edited,
        read_only,
        reserved_zero: zero,
        effect,
        why,
        chip: shown,
        sending: state,
        live,
        // Unique in its element: a name two fields share is their offset.
        path: format!("{}{}", cx.prefix, tag_api::step_name(layout, f)),
        summary,
        list,
        data,
        script_list,
        saved_edited: saved_differs(doc, tag, at, f),
    }
}

/// The read-only sentence: a placement list belongs to Scene, a refused
/// tag gives its reason, and internal values and padding are shown only.
pub fn reason(kind: &Kind, scene: bool, refusal: Option<&'static str>) -> Option<&'static str> {
    if scene {
        Some(EDITED_IN_SCENE)
    } else if refusal.is_some() {
        refusal
    } else {
        match kind {
            Kind::Raw | Kind::RawSize { .. } | Kind::Bsp => Some(STRUCTURAL),
            Kind::Pad { .. } => Some(PADDING),
            _ => None,
        }
    }
}

/// The chip a row shows: none with no game, on a read-only row or on a
/// row nobody changed (a chip on every row says nothing; the effect is in
/// the row's help, its tooltip and `tag.data`); a changed row's effect.
pub fn chip(link: Link, effect: Effect, edited: bool, read_only: bool) -> Option<&'static str> {
    if !link.connected() || read_only || !edited {
        None
    } else {
        Some(effect.chip())
    }
}

/// The label: a named field's name in words; an unnamed one by its type
/// and offset (`Value at +0x14`, `Padding, 8 bytes at +0x18`).
pub fn label(f: &Field) -> String {
    if let Some(label) = f.label.as_ref().filter(|_| f.named) {
        return label.clone();
    }
    if f.named {
        return words(&f.name);
    }
    match f.kind {
        Kind::Pad { len } => format!("Padding, {} at +{:#x}", bytes(len), f.offset),
        Kind::Unknown { .. } => format!("Value at +{:#x}", f.offset),
        ref k => format!("{} at +{:#x}", type_words(k), f.offset),
    }
}

/// The words a name's lone `t` belongs to: an identifier has no apostrophe.
const SHORTENED: [&str; 14] = [
    "aren", "can", "couldn", "didn", "doesn", "don", "hasn", "haven", "isn", "shouldn", "wasn", "weren", "won", "wouldn",
];

/// A name in words: underscores as spaces, the first letter upper case,
/// [`ACRONYMS`] upper case, and `doesn_t` with its apostrophe back.
pub fn words(name: &str) -> String {
    let mut out = String::new();
    // A name that starts with a digit is written `f_22_khz`: the `f_` is
    // only there to make an identifier.
    let name = name.strip_prefix("f_").filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(name);
    for (i, w) in name.split('_').filter(|w| !w.is_empty()).enumerate() {
        if w == "t" && SHORTENED.contains(&out.rsplit(' ').next().unwrap_or_default().to_ascii_lowercase().as_str()) {
            out.push_str("'t");
            continue;
        }
        if i > 0 {
            out.push(' ');
        }
        if w.eq_ignore_ascii_case("khz") {
            out.push_str("kHz");
        } else if ACRONYMS.contains(&w.to_ascii_lowercase().as_str()) {
            out.push_str(&w.to_ascii_uppercase());
        } else if i == 0 {
            let mut c = w.chars();
            if let Some(first) = c.next() {
                out.extend(first.to_uppercase());
                out.push_str(c.as_str());
            }
        } else {
            out.push_str(w);
        }
    }
    out
}

/// The type in words, for tooltips, details and `tag.data`.
pub fn type_words(kind: &Kind) -> &'static str {
    match kind {
        Kind::Text { .. } => "Text",
        Kind::Int { .. } => "Whole number",
        Kind::Float { hint, .. } => match hint {
            Hint::Plain => "Decimal number",
            Hint::Angle => "Angle",
            Hint::Colour => "Colour",
            Hint::Bounds => "Range",
        },
        Kind::Enum { .. } => "Choice",
        Kind::Flags { .. } => "Switches",
        Kind::StringId => "Name",
        Kind::TagRef { .. } | Kind::Datum { .. } => "Tag reference",
        Kind::Block(_) => "List",
        Kind::Data => "Bytes",
        Kind::Raw | Kind::RawSize { .. } | Kind::Bsp | Kind::Word => "Internal value",
        Kind::Unknown { .. } => "Unnamed value",
        Kind::Pad { .. } => "Padding",
    }
}

/// The definition's component names take priority over inferred bounds.
pub(super) fn axis(f: &Field, index: usize) -> Option<&str> {
    if f.axes.is_empty() && matches!(f.kind, Kind::Float { count: 2, hint: Hint::Bounds }) {
        return ["min", "max"].get(index).copied();
    }
    f.axes.get(index).map(String::as_str)
}

/// The unit in words: the definition's `unit=`, else `degrees` for an
/// angle (stored in radians, shown in degrees).
pub fn unit(f: &Field) -> Option<&'static str> {
    if let Some(u) = f.unit {
        return Some(unit_words(u));
    }
    match f.kind {
        Kind::Float {
            hint: Hint::Angle, ..
        } => Some("degrees"),
        _ => None,
    }
}

/// A unit as it stands in the field, in words but for a sign everyone
/// reads. The field's tip and the API have its whole name; a fraction is
/// shown as it is stored, and a count says so by its label.
pub(crate) fn suffix(u: Unit) -> Option<&'static str> {
    match u {
        Unit::Count | Unit::Index => None,
        Unit::WorldUnits => Some("units"),
        Unit::Percent => Some("%"),
        Unit::Fraction => Some(unit_words(u)),
        _ => Some(crate::app::field_units::word(u)),
    }
}

/// A unit as the row writes it after the value.
pub fn unit_words(u: Unit) -> &'static str {
    match u {
        Unit::Seconds => "seconds",
        Unit::Ticks => "ticks",
        Unit::WorldUnits => "world units",
        Unit::WorldUnitsPerSecond => "world units per second",
        Unit::Degrees => "degrees",
        Unit::DegreesPerSecond => "degrees per second",
        Unit::Fraction => "fraction",
        Unit::Percent => "percent",
        Unit::Pixels => "pixels",
        Unit::Count => "count",
        Unit::Index => "index",
    }
}

/// Little-endian bytes as a number.
pub(crate) fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |v, x| v << 8 | u64::from(*x))
}

/// Whether an enum value or flag bit name names something.
pub fn is_name(name: &str) -> bool {
    !name.is_empty() && name != "_"
}

/// What a choice row shows: the value's name in words, or `Value 7 (not
/// named)`.
pub fn choice_text(values: &[String], v: u32) -> String {
    match values.get(v as usize).filter(|n| is_name(n)) {
        Some(name) => group_kind(name).unwrap_or_else(|| words(name)),
        None => format!("Value {v} (not named)"),
    }
}

/// The kind name (`Weapon`) of a choice named by a tag group's code
/// (`weap`) the registry knows.
fn group_kind(name: &str) -> Option<String> {
    let code = map::FourCC(<[u8; 4]>::try_from(name.as_bytes()).ok()?);
    tags::registry::Registry::builtin().group(code)?;
    Some(tag_api::path_name("", code))
}

/// A bit as the panel names it: its name in words, or `Bit 7`.
pub fn bit_text(bits: &[String], bit: u32) -> String {
    match bits.get(bit as usize).filter(|n| is_name(n)) {
        Some(name) => words(name),
        None => format!("Bit {bit}"),
    }
}

/// What a switches row shows: how many named switches are on, and which
/// (`2 of 9 on: Loud, Quiet`); an unnamed bit that is set is listed by
/// number. With no names, the count is of every bit.
pub fn switches_text(bits: &[String], v: u64, width: u32) -> String {
    let named_bits = (0..width).filter(|&b| bits.get(b as usize).is_some_and(|n| is_name(n)));
    let total = match named_bits.clone().count() {
        0 => width as usize,
        n => n,
    };
    let on: Vec<u32> = (0..width).filter(|b| v >> b & 1 == 1).collect();
    let counted = if named_bits.clone().count() == 0 {
        on.len()
    } else {
        named_bits.filter(|b| v >> b & 1 == 1).count()
    };
    let mut out = format!("{counted} of {total} on");
    if !on.is_empty() {
        let names: Vec<String> = on.iter().map(|&b| bit_text(bits, b)).collect();
        out.push_str(": ");
        out.push_str(&names.join(", "));
    }
    out
}

/// The switches that are on, one word each (a named bit by its name, an
/// unnamed one as `Bit 7`), lowest bit first: the chips a switches row
/// shows.
pub fn flag_chip_texts(bits: &[String], v: u64, width: u32) -> Vec<String> {
    (0..width.min(64)).filter(|b| v >> b & 1 == 1).map(|b| bit_text(bits, b)).collect()
}

/// A tag kind in words: the group's `title=`, else its code.
pub fn kind_words(doc: &TagDoc, group: map::FourCC) -> String {
    match doc.registry().group(group).and_then(|l| l.title.as_ref()) {
        Some(tags::registry::Title::Text(t)) => t.clone(),
        _ => tags::defs::fourcc_text(group),
    }
}

/// A tag kind for the eye: [`kind_words`], and where the group has no
/// title the group table's word, else its lower-case code.
pub fn kind_name(doc: &TagDoc, group: map::FourCC) -> String {
    match doc.registry().group(group).and_then(|l| l.title.as_ref()) {
        Some(tags::registry::Title::Text(t)) => t.clone(),
        _ => crate::app::kinds::group_label(group),
    }
}

/// What a tag reference row shows: the kind and the last segment of the
/// tag's path (`Model  blaster`), `No tag`, `Unused (0)` for a reserved zero,
/// or the datum of a tag the map lacks.
pub fn reference_text(doc: &TagDoc, id: u32) -> String {
    if id == u32::MAX {
        return "No tag".to_owned();
    }
    if id == 0 {
        return "Unused (0)".to_owned();
    }
    match doc.tag(TagId(id)) {
        Some(t) => {
            let last = t.name.rsplit('\\').next().unwrap_or(&t.name);
            format!("{}  {last}", kind_words(doc, t.group))
        }
        None => format!("Missing tag {id:#010x}"),
    }
}

/// A row's change mark from what it knows: `unsaved` (the draft differs
/// from Saved), `edited` (Saved differs from Disc) and `unknown` (a choice
/// the definition does not name). Unsaved first: it is what Save changes.
pub fn mark_of(unsaved: bool, edited: bool, unknown: bool) -> Mark {
    if unsaved {
        Mark::Unsaved
    } else if unknown {
        Mark::Unknown
    } else if edited {
        Mark::Edited
    } else {
        Mark::None
    }
}

/// A row's change mark (docs/apps/studio/tag-editing.md, "One row
/// model"): its 2 pt bar's colour and `tag.data`' `mark`.
pub fn mark(r: &Row) -> Mark {
    let unknown = matches!(r.field.kind, Kind::Enum { .. })
        && r.summary.as_deref().and_then(unnamed_choice).is_some();
    mark_of(r.edited, r.saved_edited, unknown)
}

/// The number of a choice row's value the definition does not name, from
/// its summary (`Value 7 (not named)`, [`choice_text`]).
pub fn unnamed_choice(summary: &str) -> Option<&str> {
    summary.strip_prefix("Value ").and_then(|s| s.strip_suffix(" (not named)"))
}

/// A field's three values in words (docs/apps/studio/bytes-lens.md, "How
/// it works"): Disc, the map as shipped; Saved, with the enabled
/// packages; Draft, what the form shows. `None` where a value is not
/// there (a new element has no disc value).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values {
    pub disc: Option<String>,
    pub saved: Option<String>,
    pub draft: Option<String>,
}

/// The three values of the field `f` of the element at `at`; none for a
/// list, data or padding.
pub fn values(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Option<Values> {
    if matches!(f.kind, Kind::Block(_) | Kind::Data | Kind::Pad { .. }) {
        return None;
    }
    let w = f.kind.width();
    let line = |b: &[u8]| json_line(&tag_api::value_of(doc, tag, at, f, b));
    let disc = disc_bytes(doc, tag, at, f).map(|b| line(b.as_slice()));
    let saved = saved_bytes(doc, tag, at, f).map(|b| line(b.as_slice()));
    let draft = doc.read(tag, at + f.offset, w).map(|b| line(b.as_slice()));
    Some(Values { disc, saved, draft })
}

/// Show saved and disc values in the same units as the form. Structural
/// fields show their count or length, never an address.
pub fn baseline(doc: &TagDoc, tag: TagId, at: u32, f: &Field, disc: bool) -> Option<String> {
    let bytes = if disc { disc_bytes(doc, tag, at, f) } else { saved_bytes(doc, tag, at, f) }?;
    match f.kind {
        Kind::Block(_) => Some(format!("{} elements", le(bytes.get(..4)?))),
        Kind::Data => Some(format!("{} bytes", le(bytes.get(..4)?))),
        Kind::Pad { .. } => Some(format!("{} bytes", bytes.len())),
        _ => {
            let value = tag_api::value_of(doc, tag, at, f, &bytes);
            Some(if is_angle(f) { json_line(&degrees_json(&value)) } else { json_line(&value) })
        }
    }
}

/// The Disc bytes of the field `f` of the element at `at`: the map as
/// shipped, under the enabled packages' patches (`TagDoc::read_disc`).
/// None for a field of an element the disc does not have.
pub fn disc_bytes(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Option<Vec<u8>> {
    let from = doc.element_origin(tag, at).ok()?;
    doc.read_disc(tag, from + f.offset, f.kind.width())
}

/// The Saved bytes of the field `f` of the element at `at`: the loaded
/// file's, the disc's with the enabled packages' patches, which is the
/// baseline a draft is compared with ([`unsaved`]). Where a package
/// changes a field, Saved and Disc differ.
pub fn saved_bytes(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Option<Vec<u8>> {
    doc.read_origin(tag, at, f.offset, f.kind.width()).ok().flatten().map(<[u8]>::to_vec)
}

/// Whether an enabled package changes the field: Saved differs from Disc.
pub fn saved_differs(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> bool {
    if matches!(f.kind, Kind::Block(_) | Kind::Data | Kind::Pad { .. }) {
        return false;
    }
    match (disc_bytes(doc, tag, at, f), saved_bytes(doc, tag, at, f)) {
        (Some(disc), Some(saved)) => disc != saved,
        _ => false,
    }
}

/// A field's value as one line of text, as **Copy value** puts it on the
/// clipboard: the whole value, never cut.
pub fn value_text(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> String {
    let v = tag_api::value(doc, tag, at, f);
    json_line(&clipboard_units(f, v, true))
}

/// Plain text follows the numeric boxes. Percent and fraction boxes both
/// use their stored scale. Only angles (including rates) change units.
pub(crate) fn clipboard_units(f: &Field, mut value: Value, to_text: bool) -> Value {
    if !is_angle(f) {
        return value;
    }
    let convert = |v: &mut Value| {
        let Some(x) = v.as_f64() else { return };
        // Keep the usual short spelling when it reproduces the stored
        // single. Otherwise round only once, on writing the destination.
        *v = if to_text {
            let short = degrees_json(v);
            if short.as_f64().is_some_and(|d| (d.to_radians() as f32).to_bits() == (x as f32).to_bits()) {
                short
            } else {
                json!(x.to_degrees())
            }
        } else {
            json!(x.to_radians())
        };
    };
    match &mut value {
        Value::Array(values) => values.iter_mut().for_each(convert),
        scalar => convert(scalar),
    }
    value
}

fn json_line(v: &Value) -> String {
    match v {
        Value::Null => "none".into(),
        Value::String(s) => s.clone(),
        Value::Array(list) => format!("[{}]", list.iter().map(json_line).collect::<Vec<_>>().join(",")),
        Value::Number(n) if n.is_f64() => {
            let wide = n.as_f64().unwrap_or_default();
            // A tag holds singles: 7.65 is that, not the double nearest to it.
            let single = wide as f32;
            if f64::from(single) == wide { format!("{single:?}") } else { n.to_string() }
        }
        other => other.to_string(),
    }
}

/// Whether the field is an angle: stored in radians, shown in degrees.
pub fn is_angle(f: &Field) -> bool {
    matches!(f.kind, Kind::Float { hint: Hint::Angle, .. })
}

/// Radians as the degrees a row shows, a number or a list of them, to
/// four places; anything else as it is.
pub fn degrees_json(v: &Value) -> Value {
    let one = |x: &Value| match x.as_f64() {
        Some(r) => json!((f64::from((r as f32).to_degrees()) * 1e4).round() / 1e4),
        None => x.clone(),
    };
    match v {
        Value::Array(list) => Value::Array(list.iter().map(one).collect()),
        x => one(x),
    }
}

/// Degrees as the radians an angle stores: what `tag.set` takes for an
/// angle unless `raw` (finding 15).
pub fn radians_json(v: &Value) -> Value {
    let one = |x: &Value| match x.as_f64() {
        Some(d) => json!(f64::from((d as f32).to_radians())),
        None => x.clone(),
    };
    match v {
        Value::Array(list) => Value::Array(list.iter().map(one).collect()),
        x => one(x),
    }
}

/// [`radians_json`], with each number that is what the row shows of the
/// `stored` radians as it is stored: a value read and written back is the
/// same single, not the nearest to its four places.
pub fn radians_keeping(v: &Value, stored: &Value) -> Value {
    let one = |given: &Value, stored: Option<&Value>| match (given.as_f64(), stored.and_then(Value::as_f64)) {
        (Some(d), Some(r)) if degrees_json(&json!(r)).as_f64() == Some(d) || (r as f32).to_degrees() == d as f32 => json!(r),
        _ => radians_json(given),
    };
    match (v, stored) {
        (Value::Array(given), Value::Array(stored)) => {
            Value::Array(given.iter().enumerate().map(|(i, x)| one(x, stored.get(i))).collect())
        }
        (Value::Array(_), _) => radians_json(v),
        (x, stored) => one(x, Some(stored)),
    }
}

/// The bytes a field takes, in words (`4-byte float`, `2-byte signed
/// integer ×3`).
pub fn storage_words(kind: &Kind) -> String {
    let times = |n: u32| if n > 1 { format!(" ×{n}") } else { String::new() };
    match kind {
        Kind::Int { bytes, signed, count } => {
            let sign = if *signed { "signed" } else { "unsigned" };
            format!("{bytes}-byte {sign} integer{}", times(*count))
        }
        Kind::Float { count, .. } => format!("4-byte float{}", times(*count)),
        Kind::Enum { bytes, .. } | Kind::Flags { bytes, .. } => format!("{bytes}-byte word"),
        Kind::TagRef { .. } => "group word and datum, 8 bytes".to_owned(),
        Kind::Datum { .. } => "datum, 4 bytes".to_owned(),
        Kind::Text { len } => format!("NUL-terminated text, {len} bytes"),
        Kind::StringId => "string ID, 4 bytes".to_owned(),
        Kind::Block(_) => "count and address, 8 bytes".to_owned(),
        Kind::Data => "length and address, 8 bytes".to_owned(),
        other => format!("{} bytes", other.width()),
    }
}

/// The whole numbers field `f` takes: its storage type's range
/// ([`int_range`]) within its definition's `min=` and `max=`
/// (`app::field_range`), when it gives them.
pub fn int_bounds(f: &Field) -> Option<(i64, i64)> {
    let (lo, hi) = int_range(&f.kind)?;
    let Some(r) = crate::app::field_range::of(f) else { return Some((lo, hi)) };
    let lo = r.min.map_or(lo, |m| (m.ceil() as i64).max(lo));
    let hi = r.max.map_or(hi, |m| (m.floor() as i64).min(hi));
    Some((lo, hi.max(lo)))
}

/// The least and most an integer field holds: its storage type's bounds.
pub fn int_range(kind: &Kind) -> Option<(i64, i64)> {
    let Kind::Int { bytes, signed, .. } = kind else { return None };
    Some(match (bytes, signed) {
        (1, false) => (0, 0xff),
        (1, true) => (-0x80, 0x7f),
        (2, false) => (0, 0xffff),
        (2, true) => (-0x8000, 0x7fff),
        (_, false) => (0, 0xffff_ffff),
        (_, true) => (i64::from(i32::MIN), i64::from(i32::MAX)),
    })
}

/// Whether the tag's preview reads the field (the preview indicator,
/// docs/apps/studio/editor-tags.md, "The side"): an object's model
/// reference, which the preview draws, and a model's render model. `group`
/// is the tag's.
pub fn fed_by(group: Option<map::FourCC>, f: &Field) -> bool {
    let takes = |code: &[u8; 4]| match &f.kind {
        Kind::TagRef { groups } => groups.iter().any(|g| g.0 == *code),
        _ => false,
    };
    match group.map(|g| g.0) {
        Some(g) if g == *b"hlmt" => takes(b"mode"),
        Some(g) if g == *b"bitm" || g == *b"mode" => false,
        Some(_) => f.name == "model" && takes(b"hlmt"),
        None => false,
    }
}

/// Fields of a tag [`unsaved`] looks at, at most.
const UNSAVED_BUDGET: usize = 20_000;

/// How many of a tag's fields differ from the loaded file, list elements
/// included: the header's `3 unsaved changes`. A list whose size or place
/// changed counts once; an element is compared with its own file value
/// wherever list edits moved it, and each field of a new element counts
/// (`TagDoc::element_origin`).
/// Zero when the tag is unchanged; none when the tag is too big to count.
pub fn unsaved(doc: &TagDoc, tag: TagId) -> Option<usize> {
    if !doc.is_changed(tag) {
        return Some(0);
    }
    let (t, l) = (doc.tag(tag)?, doc.layout(tag)?);
    let mut budget = UNSAVED_BUDGET;
    changed_in(doc, tag, t.address, l, &mut budget)
}

fn changed_in(doc: &TagDoc, tag: TagId, at: u32, l: &Layout, budget: &mut usize) -> Option<usize> {
    let mut n = 0;
    for f in &l.fields {
        *budget = budget.checked_sub(1)?;
        let a = at + f.offset;
        let w = f.kind.width();
        // Against its own element's file value (`TagDoc::element_origin`);
        // a new element's fields are all edits.
        if let Some(now) = doc.read(tag, a, w)
            && match doc.read_origin(tag, at, f.offset, w) {
                Ok(Some(file)) => now.as_slice() != file,
                Ok(None) => false,
                Err(_) => true,
            }
        {
            n += 1;
        }
        if let Kind::Block(child) = &f.kind
            && let Some((count, first)) = doc.block(tag, a, child)
        {
            for i in 0..count {
                n += changed_in(doc, tag, first + i * child.size, child, budget)?;
            }
        }
    }
    Some(n)
}

/// `1 unsaved change`, `3 unsaved changes`; none for no change. A tag too
/// big to count reads `Unsaved changes`.
pub fn unsaved_words(n: Option<usize>) -> Option<String> {
    match n {
        Some(0) => None,
        Some(1) => Some("1 unsaved change".to_owned()),
        Some(n) => Some(format!("{n} unsaved changes")),
        None => Some("Unsaved changes".to_owned()),
    }
}

/// A section rule's words: the embedded struct's `title=`, else the last
/// step of its path in words (`unit.obje` reads `Obje`).
pub fn section_title(layout: &Layout, section: &str) -> String {
    match layout.section_titles.get(section) {
        Some(title) => title.clone(),
        None => words(section.rsplit('.').next().unwrap_or(section)),
    }
}

/// A section rule's words, as [`section_title`], but a section named by a
/// parent group's code (`unit.obje`) reads that group's title (`Object`)
/// when the definition gives the section none.
pub fn section_label(doc: &TagDoc, layout: &Layout, section: &str) -> String {
    if !layout.section_titles.contains_key(section) {
        let last = section.rsplit('.').next().unwrap_or(section);
        if let Ok(code) = <[u8; 4]>::try_from(last.as_bytes()) {
            let group = map::FourCC(code);
            if let Some(tags::registry::Title::Text(t)) =
                doc.registry().group(group).and_then(|l| l.title.as_ref())
            {
                return t.clone();
            }
            // The abstract parents a group embeds have no tags of their own.
            let parent = match &code {
                b"obje" => Some("Object"),
                b"item" => Some("Item"),
                b"unit" => Some("Unit"),
                b"devi" => Some("Device"),
                _ => None,
            };
            if let Some(parent) = parent {
                return parent.to_owned();
            }
            // No title: the group's kind name, not its four letters.
            if doc.registry().group(group).is_some() {
                return tag_api::path_name("", group);
            }
        }
    }
    section_title(layout, section)
}

/// Prefer the definition's title. Empty names and missing references
/// fall through to the next usable field, finally to the row index.
pub fn element_title(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout) -> Option<String> {
    let read = |f: &Field| title_text(doc, tag, at, f).filter(|s| !s.trim().is_empty());
    if let Some(tags::registry::Title::Field(name)) = &layout.title
        && let Some(title) = layout.fields.iter().find(|f| &f.name == name).and_then(read)
    {
        return Some(title);
    }
    let named = || layout.fields.iter().filter(|f| f.named && !f.reserved);
    named().filter(|f| super::titles::text_kind(&f.kind)).find_map(read)
        .or_else(|| named().filter(|f| matches!(f.kind, Kind::StringId)).find_map(read))
        .or_else(|| named().filter(|f| matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. })).find_map(read))
}

/// A field's value as an element title: a name's text, a tag's last path
/// segment, a choice's name, else the value as `tag.read` gives it.
fn title_text(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Option<String> {
    let a = at + f.offset;
    let word = |at: u32| doc.read(tag, at, 4).map(|b| le(&b) as u32);
    let tag_name = |id: u32| {
        doc.tag(TagId(id))
            .map(|t| t.name.rsplit('\\').next().unwrap_or(&t.name).to_owned())
    };
    match &f.kind {
        Kind::StringId => doc
            .string(word(a)?)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        Kind::TagRef { .. } => tag_name(word(a + 4)?),
        Kind::Datum { .. } => tag_name(word(a)?),
        Kind::Enum { bytes: n, values } => {
            let v = le(&doc.read(tag, a, u32::from(*n))?) as u32;
            Some(choice_text(values, v))
        }
        Kind::Block(_) | Kind::Data | Kind::Pad { .. } | Kind::Unknown { .. } => None,
        _ => match tag_api::value(doc, tag, at, f) {
            Value::Null => None,
            Value::String(text) => Some(text),
            other => Some(other.to_string()),
        },
    }
}

/// An element row's words: `1  scope`, or the index alone.
pub fn element_text(index: u32, title: Option<&str>) -> String {
    match title {
        Some(t) => format!("{index}  {t}"),
        None => index.to_string(),
    }
}

/// The indices of a list's elements whose row words match `filter` (every
/// word, case-insensitive): all of them for an empty filter, without
/// reading a title.
pub fn matching(doc: &TagDoc, tag: TagId, list: &List, child: &Layout, filter: &str) -> Vec<u32> {
    let wanted: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    if wanted.is_empty() {
        return (0..list.count).collect();
    }
    (0..list.count)
        .filter(|&i| {
            let title = element_title(doc, tag, list.address + i * child.size, child);
            let text = element_text(i, title.as_deref()).to_lowercase();
            wanted.iter().all(|w| text.contains(w.as_str()))
        })
        .collect()
}

/// The breadcrumbs of an element shown alone: the tag (`weap:
/// objects\test\blaster`), then each list step (`Parts 1  scope`), with
/// the element path each returns to (none for the root).
pub fn breadcrumbs(
    doc: &TagDoc,
    tag: TagId,
    steps: &[tag_api::ElementStep],
) -> Vec<(String, Option<String>)> {
    let mut out = vec![(doc.tag_label(tag.0), None)];
    for s in steps {
        let title = element_title(doc, tag, s.at, &s.layout);
        let text = format!(
            "{} {}",
            label(&s.field),
            element_text(s.index, title.as_deref())
        );
        out.push((text, Some(s.path.clone())));
    }
    out
}

/// A list's size in words.
pub fn items(count: u32, capacity: u32) -> String {
    let n = match count {
        0 => "Empty".to_owned(),
        1 => "1 item".to_owned(),
        n => format!("{n} items"),
    };
    if capacity > count {
        format!("{n}, room for {capacity}")
    } else {
        n
    }
}

fn bytes(n: u32) -> String {
    if n == 1 {
        "1 byte".to_owned()
    } else {
        format!("{n} bytes")
    }
}

/// The same partition drives the card foot and tag.view. Padding,
/// reserved cache fields and reserved zero references are opt-in.
pub fn split<'r, 'a>(rows: &'r [Row<'a>]) -> (Vec<&'r Row<'a>>, Vec<&'r Row<'a>>) {
    rows.iter().partition(|r| r.field.named && !storage(r))
}

pub fn storage(r: &Row) -> bool {
    r.field.reserved || r.reserved_zero || matches!(r.field.kind, Kind::Pad { .. })
}

/// The Unnamed fields group's row label.
pub fn group_label(n: usize) -> String {
    format!("Unnamed fields ({n})")
}

/// Whether an element's Unnamed fields group opens by itself: **Show
/// unnamed fields** is on, nothing in the element has a name, or the group
/// holds a changed field, a field with a mark, or the focused field
/// (`focus`, an address).
pub fn opens(unnamed: &[&Row], toggle: bool, no_names: bool, focus: Option<u32>) -> bool {
    toggle
        || (no_names && unnamed.iter().any(|r| !storage(r)))
        || unnamed
            .iter()
            .any(|r| r.edited || r.live.is_some() || focus == Some(r.address))
}

/// What a group holds, counted by type in words (`1 tag reference, 8
/// values`), padding last as its bytes.
pub fn summary<'f>(fields: impl IntoIterator<Item = &'f Field>) -> String {
    let mut counts: BTreeMap<u8, (u32, &'static str, &'static str)> = BTreeMap::new();
    let mut padding = 0;
    for f in fields {
        if let Kind::Pad { len } = f.kind {
            padding += len;
            continue;
        }
        let (order, one, many) = noun(&f.kind);
        counts.entry(order).or_insert((0, one, many)).0 += 1;
    }
    let mut parts: Vec<String> = counts
        .into_values()
        .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect();
    if padding > 0 {
        parts.push(format!("{} of padding", bytes(padding)));
    }
    parts.join(", ")
}

/// A kind's place in a summary and its noun, one and many.
fn noun(kind: &Kind) -> (u8, &'static str, &'static str) {
    match kind {
        Kind::TagRef { .. } | Kind::Datum { .. } => (0, "tag reference", "tag references"),
        Kind::Block(_) => (1, "list", "lists"),
        Kind::Data => (2, "data reference", "data references"),
        Kind::Text { .. } | Kind::StringId => (3, "name", "names"),
        Kind::Enum { .. } => (4, "choice", "choices"),
        Kind::Flags { .. } => (5, "set of switches", "sets of switches"),
        Kind::Int { .. } => (6, "whole number", "whole numbers"),
        Kind::Float { hint, .. } => match hint {
            Hint::Plain => (7, "decimal number", "decimal numbers"),
            Hint::Angle => (8, "angle", "angles"),
            Hint::Colour => (9, "colour", "colours"),
            Hint::Bounds => (10, "range", "ranges"),
        },
        Kind::Unknown { .. } => (11, "value", "values"),
        Kind::Raw | Kind::RawSize { .. } | Kind::Bsp | Kind::Word | Kind::Pad { .. } => {
            (12, "internal value", "internal values")
        }
    }
}

impl Row<'_> {
    /// What the panel draws for this row.
    pub fn drawn(&self) -> Drawn {
        Drawn {
            path: self.path.clone(),
            label: self.label.clone(),
            edited: self.edited,
            chip: self.chip,
            summary: self.summary.clone(),
        }
    }

    /// The row as `tag.data` returns it. A list's `value` is its count.
    pub fn json(&self, doc: &TagDoc, tag: TagId, at: u32) -> Value {
        let f = self.field;
        let width = f.kind.width();
        let value = match (&f.kind, self.list) {
            (Kind::Block(_), list) => json!(list.map(|l| l.count)),
            _ => tag_api::value(doc, tag, at, f),
        };
        // Its own element's file value (`TagDoc::element_origin`).
        let file = doc.read_origin(tag, at, f.offset, width).ok().flatten();
        let file_value = match (&f.kind, file) {
            (_, None) | (Kind::Data, _) => Value::Null,
            _ if !self.edited => Value::Null,
            (Kind::Block(_), Some(b)) => json!(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            (_, Some(b)) => tag_api::value_of(doc, tag, at, f, b),
        };
        let mut out = json!({
            "name": f.name,
            "offset": f.offset,
            "kind": f.kind.label(),
            "size": width,
            "value": value,
            "description": f.doc,
            "evidence": f.meaning,
            "section": f.section,
            "label": self.label,
            "named": f.named,
            "type": self.type_words,
            "unit": self.unit,
            "view": super::rich::view_json(f),
            "editable": self.read_only.is_none(),
            "read_only": self.read_only,
            "edited": self.edited,
            "file_value": file_value,
            "effect": {
                "id": self.effect.id(),
                "text": self.effect.sentence(),
                "why": self.why,
            },
            "chip": self.chip,
            "sending": self.sending.map(Sending::id),
            "live": self.live.as_ref().map(|l| json!({"kind": l.kind, "text": l.text})),
            "path": self.path,
            "summary": self.summary,
        });
        // An angle answers in the degrees the row shows, its stored radians
        // as `raw` (finding 15).
        if is_angle(f) {
            out["raw"] = out["value"].clone();
            out["raw_unit"] = json!("radians");
            out["value"] = degrees_json(&out["raw"]);
            out["file_value"] = degrees_json(&out["file_value"]);
        }
        // The definition's range, and whether the value is outside it:
        // flagged, never clamped (app/field_range.rs).
        out["range"] = crate::app::field_range::json(f);
        out["out_of_range"] = json!(
            crate::app::field_range::outside(f, &crate::app::field_range::numbers(&tag_api::value(doc, tag, at, f))).is_some()
        );
        // How to show and drag it: the unit, a sensible span and a step
        // (app/field_units.rs).
        out["drag"] = doc
            .tag(tag)
            .and_then(|t| crate::app::field_units::guide(t.group, &self.path, f))
            .map_or(Value::Null, |g| g.json());
        out["mark"] = json!(mark(self).id());
        if axis(f, 0).is_some() {
            out["axes"] = Value::Array((0..).map_while(|i| axis(f, i)).map(Value::from).collect());
        }
        match &f.kind {
            Kind::Enum { values, .. } => {
                out["choices"] = named(values, "value");
            }
            Kind::Flags { bits, .. } => {
                out["bits"] = named(bits, "bit");
            }
            Kind::TagRef { groups } | Kind::Datum { groups } => {
                let g: Vec<String> = groups.iter().map(|g| tags::defs::fourcc_text(*g)).collect();
                out["groups"] = json!(g);
            }
            Kind::Block(_) => {
                out["count"] = json!(self.list.map(|l| l.count));
                out["capacity"] = json!(self.list.map(|l| l.capacity));
            }
            // A function row: its curve's shape (null when the data is not
            // a function blob; the row says why).
            Kind::Data if f.view == Some(tags::defs::FieldView::Function) => {
                out["function"] = self.data.as_ref().map_or(Value::Null, super::data::Data::curve_json);
            }
            // A colour row: its form, hex, channels and (hdr) intensity.
            _ => {
                if let Some(c) = super::colour::row_json(doc, tag, self.address, f) {
                    out["colour"] = c;
                }
            }
        }
        out
    }
}

/// An enum's values or a flag set's bits that have names, by number.
fn named(names: &[String], key: &str) -> Value {
    Value::Array(
        names
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.is_empty() && n.as_str() != "_")
            .map(|(i, n)| json!({ key: i, "name": n }))
            .collect(),
    )
}

#[cfg(test)]
mod tests;
