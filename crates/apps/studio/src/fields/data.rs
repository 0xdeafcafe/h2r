//! Human-readable contents of a tag's length-and-address data field.
use std::borrow::Cow;
use std::sync::Arc;

use map::{FourCC, RawPointer, TagId};
use serde_json::{Value, json};
use tags::effects::function::Function;
use tags::registry::{Field, FieldView, Layout};

use super::{Cx, Row, RowAt, curve, hex, row::List};
use crate::app::{Action, TagDoc};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{self, Search, Shown};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{lines, row::Row as ListRow, words};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Function,
    ScriptStrings,
    HudText,
    Recording,
    Picture,
    Sized(&'static str),
    Binary,
    Unknown,
}

/// The named formats follow the data declarations in tag-defs-data.
/// A binary format with a failed decode still falls through to Bytes.
fn format(group: [u8; 4], field: &str, function_view: bool) -> Format {
    if function_view {
        return Format::Function;
    }
    match (&group, field) {
        (b"scnr", "script_strings") => Format::ScriptStrings,
        (b"scnr", "stream") => Format::Recording,
        (b"hmt ", "text") => Format::HudText,
        (b"hmt ", "pixels") => Format::Picture,
        (b"vrtx", "compiled_shader") => Format::Sized("Vertex shader"),
        (b"coll" | b"sbsp", "mopp_code")
        | (b"phmo", "mopp_codes")
        | (b"sbsp", "instance_mopp" | "collision_mopp_code" | "breakable_surface_mopp_codes") => {
            Format::Sized("Collision code")
        }
        (b"sbsp" | b"ltmp", "visibility_mopp_code") => Format::Sized("Visibility code"),
        (b"ugh!", "runtime_permutation_flags") => Format::Sized("Sound permutation flags"),
        (b"sfx+", "template_override_descriptors") => Format::Sized("Sound effect overrides"),
        (b"sbsp", "cluster_data" | "cluster_distances" | "machine_door_mapping")
        | (b"tdtl", "displacement") => Format::Binary,
        _ => Format::Unknown,
    }
}

enum Contents {
    Empty,
    Text(Vec<String>),
    Curve(Box<Function>),
    Known(String),
    Bytes(String),
    Unavailable,
}

pub(super) struct Data {
    pub(super) length: u32,
    start: u32,
    pub(super) edited: bool,
    format: Format,
    contents: Contents,
}

impl Data {
    /// Read exactly the payload the current descriptor names. A moved or edited
    /// payload is read from the same overlay as the rest of the form.
    pub(super) fn read(
        doc: &TagDoc,
        tag: TagId,
        at: u32,
        layout: &Layout,
        field: &Field,
        pair: (u32, u32),
    ) -> Self {
        let (length, start) = pair;
        let group = doc.tag(tag).map_or([0; 4], |t| t.group.0);
        let format = format(group, &field.name, field.view == Some(FieldView::Function));
        let payload = if length == 0 {
            Some(Cow::Borrowed(&[][..]))
        } else {
            doc.read_view(tag, start, length)
        };
        let edited = matches!(&payload, Some(Cow::Owned(bytes)) if doc.read_source(tag, start, length).is_some_and(|src| bytes.as_slice() != src));
        let sibling = |name: &str, width: u32| {
            let f = layout
                .fields
                .iter()
                .find(|f| f.name == name && f.kind.width() == width)?;
            doc.read(tag, at.checked_add(f.offset)?, width)
        };
        let contents = match payload.as_deref() {
            None => Contents::Unavailable,
            Some(bytes) => describe(format, bytes, sibling),
        };
        Self {
            length,
            start,
            edited,
            format,
            contents,
        }
    }

    pub(super) fn summary(&self) -> String {
        match &self.contents {
            Contents::Empty => "Empty".to_owned(),
            Contents::Text(strings) => text_summary(strings),
            Contents::Curve(curve) => curve::well_words(curve),
            Contents::Known(words) => words.clone(),
            Contents::Bytes(_) | Contents::Unavailable => byte_size(self.length as usize),
        }
    }

    pub(super) fn curve_json(&self) -> Value {
        match &self.contents {
            Contents::Curve(f) => json!({
                "type": f.kind.word(),
                "ranged": f.is_ranged(),
                "range": f.range,
                "length": self.length,
            }),
            _ => Value::Null,
        }
    }

    fn detail(&self) -> Option<String> {
        let bytes = exact_bytes(self.length);
        match &self.contents {
            Contents::Empty => Some(format!("{bytes} set aside.")),
            Contents::Unavailable => Some(format!(
                "{bytes} declared. The data is outside the tag's address space."
            )),
            Contents::Bytes(_) if self.format == Format::Function => {
                Some(format!("{bytes}. The curve could not be decoded."))
            }
            _ => None,
        }
    }

    fn jump(&self) -> Option<(Icon, &'static str, &'static str)> {
        match self.format {
            Format::ScriptStrings | Format::Recording => {
                Some((Icon::Script, "Open Scripts", "scripts"))
            }
            Format::HudText => Some((Icon::Text, "Open Strings", "strings")),
            _ => None,
        }
    }
}

fn describe(
    format: Format,
    bytes: &[u8],
    sibling: impl Fn(&str, u32) -> Option<Vec<u8>>,
) -> Contents {
    if is_filler(bytes) {
        return Contents::Empty;
    }
    let sized = |name| Contents::Known(format!("{name}, {}", byte_size(bytes.len())));
    match format {
        Format::Function => {
            if let Ok(curve) = Function::parse(bytes) {
                return Contents::Curve(Box::new(curve));
            }
        }
        Format::ScriptStrings | Format::HudText | Format::Unknown => {
            let strings = match format {
                Format::HudText => utf16_strings(bytes),
                _ => utf8_strings(bytes),
            };
            if let Some(strings) = strings {
                return Contents::Text(strings);
            }
        }
        Format::Recording => {
            #[cfg(any(feature = "native", feature = "web"))]
            if sibling("version", 1).as_deref()
                == Some(&[crate::app::recordings::STREAM_VERSION][..])
                && let Some(control) = sibling("control_version", 1)
                && let Ok(recording) =
                    hs::recording::walk(hs::recording::Game::Halo2, control[0], bytes)
            {
                return Contents::Known(format!(
                    "Recorded animation, {}",
                    quantity(recording.ticks as usize, "tick", "ticks")
                ));
            }
            return sized("Recorded animation");
        }
        Format::Picture => {
            let dimension = |name| -> Option<usize> {
                Some(u16::from_le_bytes(sibling(name, 2)?.try_into().ok()?) as usize)
            };
            // The HUD glyph atlas stores one packed ARGB4444 word per pixel.
            if let (Some(w), Some(h)) = (dimension("width"), dimension("height"))
                && w.checked_mul(h).and_then(|pixels| pixels.checked_mul(2)) == Some(bytes.len())
            {
                return Contents::Known(format!("Picture pixels, {w} × {h}"));
            }
            return sized("Picture pixels");
        }
        Format::Sized(name) => return sized(name),
        Format::Binary => {}
    }
    const PREVIEW: usize = 6;
    let mut line = hex(&bytes[..bytes.len().min(PREVIEW)]).to_ascii_uppercase();
    if bytes.len() > PREVIEW {
        line.push_str(" …");
    }
    Contents::Bytes(line)
}

pub(super) fn is_filler(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| matches!(b, 0 | 0xcd))
}

fn printable(text: &str) -> bool {
    text.chars()
        .all(|c| !c.is_control() || matches!(c, '\t' | '\r' | '\n'))
}

/// All non-empty runs must be readable and terminated. Filler is allowed
/// after the last terminator, while invalid data inside a string stays hex.
fn utf8_strings(bytes: &[u8]) -> Option<Vec<String>> {
    let end = bytes.iter().rposition(|&b| !matches!(b, 0 | 0xcd))? + 1;
    if bytes.get(end) != Some(&0) {
        return None;
    }
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    let runs = text.split('\0').filter(|s| !s.is_empty());
    if !runs.clone().all(printable) {
        return None;
    }
    Some(runs.map(str::to_owned).collect())
}

fn utf16_strings(bytes: &[u8]) -> Option<Vec<String>> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.iter().all(|&b| b == 0xcd) {
        return None;
    }
    let end = pairs.iter().rposition(|pair| *pair != [0xcd, 0xcd])? + 1;
    let units: Vec<_> = pairs[..end]
        .strip_suffix(&[[0, 0]])?
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    let runs = units.split(|&u| u == 0).filter(|s| !s.is_empty());
    let strings: Vec<String> = runs
        .map(|s| String::from_utf16(s).ok().filter(|s| printable(s)))
        .collect::<Option<_>>()?;
    (!strings.is_empty()).then_some(strings)
}

fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains(['\n', '\r', '\t']) {
        Cow::Owned(text.replace(['\n', '\r', '\t'], " "))
    } else {
        Cow::Borrowed(text)
    }
}

fn text_summary(strings: &[String]) -> String {
    use std::fmt::Write as _;
    let mut out = quantity(strings.len(), "string", "strings");
    let mut sep = ": ";
    for text in strings.iter().take(3) {
        let text = one_line(text);
        let cut = text.char_indices().nth(28).map(|(i, _)| i);
        let _ = write!(out, "{sep}{}", &text[..cut.unwrap_or(text.len())]);
        if cut.is_some() {
            out.push('…');
        }
        sep = ", ";
    }
    if strings.len() > 3 {
        out.push_str(", …");
    }
    out
}

pub(super) fn quantity(n: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        words::thousands(n),
        if n == 1 { one } else { many }
    )
}

fn exact_bytes(n: u32) -> String {
    quantity(n as usize, "byte", "bytes")
}

/// Scenario script rows stored as lists of records in the cache layout.
pub(super) struct ScriptList {
    pub(super) title: &'static str,
    pub(super) count: String,
}

impl ScriptList {
    pub(super) fn read(
        doc: &TagDoc,
        tag: TagId,
        field: &Field,
        child: &Layout,
        list: List,
    ) -> Option<Self> {
        if doc.tag(tag)?.group.0 != *b"scnr" {
            return None;
        }
        match field.name.as_str() {
            "script_source" => Some(Self {
                title: "Script source",
                count: quantity(list.count as usize, "reference", "references"),
            }),
            "script_syntax_nodes" if child.size as usize == hs::Node::SIZE => {
                let steps = if list.count == 0 {
                    0
                } else {
                    let bytes =
                        doc.read_view(tag, list.address, list.count.checked_mul(child.size)?)?;
                    script_steps(&bytes)
                };
                Some(Self {
                    title: "Compiled scripts",
                    count: quantity(steps, "step", "steps"),
                })
            }
            _ => None,
        }
    }
}

fn script_steps(bytes: &[u8]) -> usize {
    bytes
        .chunks_exact(hs::Node::SIZE)
        .filter(|bytes| {
            !is_filler(bytes) && hs::Node::decode(bytes).ok().is_some_and(hs::Node::live)
        })
        .count()
}

/// Some caches store the payload outside the tag. Summarize the resource
/// descriptor itself without loading the external bytes.
pub(super) fn resource_fact(
    doc: &TagDoc,
    tag: TagId,
    list: &str,
    at: u32,
    width: u32,
) -> Option<String> {
    let group = doc.tag(tag)?.group.0;
    let read = || {
        doc.read_view(tag, at, width)
            .filter(|record| !is_filler(record))
    };
    match (&group, list) {
        (b"ugh!", "chunks") => {
            let chunk = tags::sound::Chunk::decode(&read()?).ok()?;
            Some(format!("Sound, {}", byte_size(chunk.size as usize)))
        }
        (b"jmad", "data_resources") => {
            let anim = tags::anim::DataResource::decode(&read()?).ok()?;
            anim.pointer?;
            Some(format!("Animation data, {}", byte_size(anim.size as usize)))
        }
        (b"mode" | b"sbsp" | b"ltmp" | b"PRTM", "resources") => {
            use tags::geometry::{BlockResource, ResourceKind};
            let vertex = BlockResource::decode(&read()?).ok()?;
            vertex.offset?;
            (vertex.kind == ResourceKind::VertexBuffer)
                .then(|| format!("Vertex data, {}", byte_size(vertex.size as usize)))
        }
        (b"bitm", "images") => {
            use tags::{records::BitmapImage, wire::BinaryRecord};
            let image = BitmapImage::decode(&read()?).ok()?;
            if image.signature != FourCC(*b"bitm").as_u32() {
                return None;
            }
            let size = image
                .lod_pointers
                .iter()
                .copied()
                .zip(image.lod_sizes)
                .find_map(|(ptr, size)| {
                    (size != 0 && RawPointer::decode(ptr).is_some()).then_some(size)
                })?;
            Some(format!(
                "Picture pixels, {} × {}, {}",
                image.width,
                image.height,
                byte_size(size as usize)
            ))
        }
        _ => None,
    }
}

pub(super) fn byte_size(n: usize) -> String {
    let (divisor, label) = match n {
        n if n >= 1_000_000_000 => (1_000_000_000, "GB"),
        n if n >= 1_000_000 => (1_000_000, "MB"),
        n if n >= 1_000 => (1_000, "KB"),
        _ => return quantity(n, "byte", "bytes"),
    };
    let rounded = format!("{:.1}", n as f64 / divisor as f64);
    format!("{} {label}", rounded.strip_suffix(".0").unwrap_or(&rounded))
}

impl Cx<'_, '_> {
    pub(super) fn data(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, data: &Data) {
        if let Contents::Curve(function) = &data.contents {
            return curve::row(self, layout, r, function);
        }
        let Some(place) = self.row else { return };
        let ui = self.ui;
        let key = (self.tag, r.address);
        let strings = match &data.contents {
            Contents::Text(strings) => Some(strings.as_slice()),
            _ => None,
        };
        let can_fold = !matches!(&data.contents, Contents::Empty | Contents::Unavailable);
        let was_open = can_fold && self.st.data_open.contains_key(&key);
        let mut open = was_open;
        let mut activate = false;
        let mut bytes = false;
        if self.form && self.st.cursor.field(r.address) {
            match self.st.cursor.key {
                Some("edit") => activate = true,
                Some("left") => open = false,
                Some("right") if can_fold => open = true,
                _ => {}
            }
        }

        let detail = data.detail().unwrap_or_else(|| self.facts(r));
        let (does, bound) = if strings.is_some() {
            (
                "Opens or closes the searchable list of strings",
                Bound::Own("Return, Left, Right"),
            )
        } else {
            ("Shows the data in the Bytes tab", Bound::Focused("Return"))
        };
        let tip = Tip::new(&r.label, does).note(&detail).key(bound);
        let height = size::field();
        let jump = data.jump().filter(|_| !self.st.browsing);
        let mut cells = vec![Len::REST];
        if can_fold {
            cells.push(Len::Is(height));
        }
        if jump.is_some() {
            cells.push(Len::Is(height));
        }

        ui.group(|| {
            layout::across(ui, [place.place.w, height], &cells, 0.0, |i, cell| {
                if i == 0 {
                    let shown = Shown {
                        change: self.change(r),
                        ink: if matches!(&data.contents, Contents::Empty | Contents::Unavailable) {
                            t::DIM
                        } else {
                            t::TEXT
                        },
                        suffix: match &data.contents {
                            Contents::Bytes(hex) => hex,
                            _ => "",
                        },
                        ..Shown::opens(
                            "data-view",
                            tip,
                            r.summary.as_deref().unwrap_or_default(),
                            cell.width(),
                        )
                    };
                    activate |= shown.show(ui).clicked;
                } else if i == 1 && can_fold {
                    let side = cell.width().min(cell.height());
                    if strings.is_some() {
                        bytes |= Tool::new(
                            "data-bytes",
                            Icon::Bytes,
                            "Show in Bytes",
                            "Shows the data in the Bytes tab",
                        )
                        .side(side)
                        .show(ui);
                    } else {
                        let icon = if open { Icon::Opened } else { Icon::Closed };
                        let title = if r.read_only.is_some() {
                            "View as hex"
                        } else {
                            "Edit as hex"
                        };
                        if Tool::new("data-fold", icon, title, "Shows the hex digits here")
                            .side(side)
                            .show(ui)
                        {
                            open = !open;
                        }
                    }
                } else if let Some((icon, title, page)) = jump
                    && Tool::new("data-editor", icon, title, "Opens the editor for this data")
                        .side(cell.width().min(cell.height()))
                        .show(ui)
                {
                    self.actions.push(Action::Go(crate::app::shell::Dest::Key(page.to_owned())));
                }
            })
        });

        if activate {
            if strings.is_some() {
                self.select(at, layout, r);
                open = !open;
            } else {
                bytes = true;
            }
        }
        if bytes {
            self.select(at, layout, r);
            self.st.open_bytes.set(true);
        }
        self.tail(r);
        if open {
            if let Some(strings) = strings {
                let search = self.st.data_open.entry(key).or_default();
                if was_open {
                    strings_list(ui, place, strings, search);
                } else {
                    field::seeking(|| strings_list(ui, place, strings, search));
                }
            } else {
                self.st.data_open.entry(key).or_default();
                self.data_bytes(r, place, data.length, data.start);
            }
        } else {
            self.st.data_open.remove(&key);
        }
    }
}

fn strings_list(ui: &dear_imgui_rs::Ui, place: RowAt, strings: &[String], query: &mut String) {
    let pad = Pad {
        left: place.place.x,
        bottom: size::form_field(),
        ..Pad::default()
    };
    layout::column_wide(ui, place.area.width(), |column| {
        column.inset(pad, |value| {
            value.put(|width| {
                let width = width.min(place.place.w);
                let mut caret = false;
                let (changed, _) =
                    Search::new("data-find", "Find a string", width).show(ui, query, &mut caret);
                let found = matching(strings, query);
                if found.is_empty() {
                    words::muted(ui, "No matching strings");
                    return;
                }
                let height = size::TABLE_ROW * found.len().min(8) as f32 + 2.0 * space::EDGE;
                lines::list(
                    ui,
                    "data-strings",
                    [width, height],
                    found.len(),
                    false,
                    changed.then_some(0),
                    |i| {
                        let (index, text) = found[i];
                        let text = one_line(text);
                        let id = format!("data-string-{index}");
                        ListRow::new(&id, &text)
                            .does("Stored string, read only")
                            .show(ui);
                    },
                );
            })
        })
    });
}

fn matching<'a>(strings: &'a [String], query: &str) -> Vec<(usize, &'a str)> {
    let query = query.trim().to_lowercase();
    strings
        .iter()
        .enumerate()
        .filter(|(_, s)| query.is_empty() || s.to_lowercase().contains(&query))
        .map(|(i, s)| (i, s.as_str()))
        .collect()
}

#[cfg(test)]
mod tests;
