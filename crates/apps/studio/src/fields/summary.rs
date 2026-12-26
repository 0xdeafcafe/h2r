//! **Overview**, the facts at the head of a tag's form (docs/apps/studio/
//! tag-fields.md): folded until it is opened, a row a fact, and a press goes
//! to its field. Paths are the form's own,
//! including list indices. No offsets or pointers come from the table.
use super::cursor::Place;
use super::{Cx, PanelState, Row, empty_list, find, row, titles};
use crate::app::{TagDoc, tag_api};
use crate::theme;
use crate::ui::controls;
use crate::ui::kit::form::Head;
use crate::ui::kit::row as list_row;
use map::{FourCC, TagId};
use std::sync::Arc;
use tags::registry::{Field, Kind, Layout};

const LOADED: &str = "magazines[0].rounds_loaded_maximum";

/// The first path is also the destination of a compound fact.
fn curated(group: FourCC) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match &group.0 {
        b"weap" => &[
            ("Class", "weapon_class"), ("Magazine", LOADED), ("Autoaim", "autoaim_angle"),
            ("Zoom levels", "magnification_levels"), ("Triggers", "triggers"), ("Barrels", "barrels"),
        ],
        b"bipd" => &[
            ("Model", "model"), ("Default team", "default_team"), ("Bounding radius", "bounding_radius"),
            ("Camera FOV", "camera_field_of_view"), ("Seats", "seats"), ("Weapons", "weapons"),
        ],
        b"styl" => &[
            ("Attitude", "attitude"), ("Decay", "combat_status_decay_options"),
            ("Behaviours on", "behaviors_1"), ("Special movement", "special_movement"),
        ],
        b"snd!" => &[
            ("Class", "sound_class"), ("Sample rate", "sample_rate"), ("Encoding", "encoding"),
            ("Compression", "compression"), ("Pitch ranges", "pitch_range_count"), ("Duration", "max_play_time"),
        ],
        b"bitm" => &[
            ("Layout", "texture_layout"), ("Usage", "image_usage"), ("Format", "import_format"),
            ("Requested mips", "requested_mips"), ("Sequences", "sequences"), ("Images", "images"),
        ],
        b"effe" => &[
            ("Events", "events"), ("Locations", "locations"), ("Loop start", "loop_start_event"),
            ("Looping sound", "looping_sound"), ("Always play", "always_play_distance"),
            ("Never play", "never_play_distance"),
        ],
        _ => return None,
    })
}

#[derive(Debug)]
struct Tile {
    label: String,
    path: String,
    value: String,
    set: bool,
}

struct Facts {
    tiles: Vec<Tile>,
    set: usize,
    total: usize,
}

/// Named, non-storage rows in display order, shared with the sections.
struct Root<'a> {
    doc: &'a TagDoc,
    tag: TagId,
    at: u32,
    rows: &'a [&'a Row<'a>],
}

impl Root<'_> {
    fn facts(&self, group: FourCC, default: impl Fn(&Field) -> Option<f64>) -> Facts {
        let table = curated(group);
        let mut tiles = Vec::new();
        let mut scalars = Vec::new();
        let mut refs = 0;
        let mut first_ref = None;
        let mut set = 0;
        for r in self.rows.iter().copied() {
            let on = self.is_set(r, &default);
            set += usize::from(on);
            if table.is_some() {
                continue;
            }
            match &r.field.kind {
                Kind::TagRef { .. } | Kind::Datum { .. } => {
                    if first_ref.is_none() || (on && refs == 0) {
                        first_ref = Some(r);
                    }
                    refs += usize::from(on);
                }
                Kind::Block(_) => {
                    if let Some(list) = r.list {
                        tiles.push(Tile {
                            label: r.label.clone(), path: r.path.clone(), value: list.count.to_string(), set: on,
                        });
                    }
                }
                kind if on && scalars.len() < 4 && titles::scalar(kind) => {
                    if let Some(value) = self.value(r) {
                        scalars.push(Tile { label: r.label.clone(), path: r.path.clone(), value, set: true });
                    }
                }
                _ => {}
            }
        }
        if let Some(table) = table {
            for &(label, path) in table {
                let root = path.split('[').next().unwrap_or(path);
                if let Some(r) = self.rows.iter().find(|r| r.path == root)
                    && let Some(tile) = self.tile(label, path, self.is_set(r, &default))
                {
                    tiles.push(tile);
                }
            }
        } else {
            if let Some(r) = first_ref {
                tiles.push(Tile {
                    label: "References set".into(), path: r.path.clone(), value: refs.to_string(), set: refs > 0,
                });
            }
            tiles.extend(scalars);
        }
        Facts { tiles, set, total: self.rows.len() }
    }

    fn is_set(&self, r: &Row, default: &impl Fn(&Field) -> Option<f64>) -> bool {
        if let Some(list) = r.list {
            return list.count > 0;
        }
        let Some(b) = self.doc.read(self.tag, r.address, r.field.kind.width()) else { return false };
        match &r.field.kind {
            Kind::Datum { .. } | Kind::TagRef { .. } | Kind::StringId => {
                !matches!(row::le(&b[b.len() - 4..]), 0 | 0xffff_ffff)
            }
            Kind::Data => row::le(&b[..4]) != 0,
            Kind::Block(_) => false,
            Kind::Enum { values, .. } => values.get(row::le(&b) as usize)
                .is_none_or(|s| !matches!(s.as_str(), "none" | "default" | "unused")),
            Kind::Float { .. } => {
                let d = default(r.field);
                b.chunks_exact(4).any(|c| {
                    let v = f32::from_bits(row::le(c) as u32);
                    let shown = if row::is_angle(r.field) { v.to_degrees() } else { v };
                    v != 0.0 && d != Some(f64::from(shown))
                })
            }
            Kind::Int { bytes, signed, .. } => {
                let d = default(r.field);
                b.chunks_exact(*bytes as usize).any(|c| {
                    let raw = row::le(c);
                    let v = if *signed { super::sign(raw, c.len()) } else { raw as i64 };
                    v != 0 && d != Some(v as f64)
                })
            }
            _ => b.iter().any(|&v| v != 0),
        }
    }

    fn number(&self, path: &str) -> Option<f64> {
        let (at, _, f) = tag_api::resolve(self.doc, self.tag, path).ok()?;
        tag_api::value(self.doc, self.tag, at, &f).as_f64()
    }

    fn value(&self, r: &Row) -> Option<String> {
        self.doc.read(self.tag, r.address, r.field.kind.width())?;
        Some(match &r.field.kind {
            Kind::Block(_) => r.list?.count.to_string(),
            Kind::Float { count: 1, .. } if row::is_angle(r.field) => {
                format!("{}°", decimal(self.number(&r.path)?.to_degrees()))
            }
            _ => find::value_text(self.doc, self.tag, self.at, r),
        })
    }

    fn tile(&self, label: &str, path: &str, mut set: bool) -> Option<Tile> {
        let value = match path {
            LOADED => {
                let rounds = self.number(path)? as i64;
                let total = self.number("magazines[0].rounds_total_maximum")? as i64;
                if rounds <= 0 || total < 0 {
                    return None;
                }
                let rest = total % rounds;
                let extra = if rest == 0 { String::new() } else { format!(" + {rest}") };
                format!("{rounds} × {}{extra}", total / rounds)
            }
            "autoaim_angle" => {
                let degrees = self.number(path)?.to_degrees();
                let range = self.number("autoaim_range")? as f32;
                set |= range != 0.0;
                format!("{degrees:.2}° · {range} wu")
            }
            "camera_field_of_view" => format!("{}°", decimal(self.number(path)?.to_degrees())),
            "bounding_radius" | "always_play_distance" | "never_play_distance" => {
                format!("{} wu", decimal(self.number(path)?))
            }
            "max_play_time" => format!("{} ms", self.number(path)?),
            "behaviors_1" => {
                // Slots include the unnamed entries in the behaviour list.
                // Mask the spare high bits of the final word.
                let mut on = 0;
                let mut total = 0;
                for i in 1..=5 {
                    let (at, _, f) = tag_api::resolve(self.doc, self.tag, &format!("behaviors_{i}")).ok()?;
                    let Kind::Flags { bytes, bits } = &f.kind else { return None };
                    let b = self.doc.read(self.tag, at + f.offset, u32::from(*bytes))?;
                    let n = bits.len().min(b.len() * 8);
                    total += n;
                    on += (row::le(&b) & ((1u64 << n) - 1)).count_ones();
                }
                set = on > 0;
                format!("{on} of {total}")
            }
            _ => self.value(self.rows.iter().find(|r| r.path == path)?)?,
        };
        Some(Tile {
            label: label.to_owned(), path: path.to_owned(),
            value: if value.is_empty() { "None".into() } else { value }, set,
        })
    }
}

fn decimal(n: f64) -> String {
    format!("{n:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[derive(Default)]
pub(super) struct State {
    tag: Option<TagId>,
    /// The section is unfolded, for every tag until it is folded again.
    open: bool,
    changed: Option<usize>,
    filtered: bool,
}

impl PanelState {
    /// The page owns the Changes account.
    pub(crate) fn prepare_summary(&mut self, tag: TagId, changed: usize) {
        self.summary = State { tag: Some(tag), changed: Some(changed), open: self.summary.open, filtered: false };
    }

    /// Unfold the overview for a capture, or fold it.
    #[cfg(test)]
    pub(crate) fn open_overview(&mut self, open: bool) {
        self.summary.open = open;
    }

    pub(crate) fn summary_changed_clicked(&mut self) -> bool {
        std::mem::take(&mut self.summary.filtered)
    }
}

/// The section's name to the row cursor: no struct has it.
const SECTION: &str = "\u{1}overview";
/// The row that lists what changed.
const CHANGED: &str = "changed";

impl Cx<'_, '_> {
    /// **Overview**: the tag's facts, folded until it is opened. A press
    /// goes to the field a fact is from.
    pub(super) fn summary(&mut self, at: u32, layout: &Arc<Layout>, named: &[&Row]) {
        let ui = self.ui;
        if self.st.summary.tag != Some(self.tag) {
            return;
        }
        let mut open = self.st.summary.open;
        let pressed = self.fact_key(at, SECTION);
        match pressed {
            Some("left") => open = false,
            Some("right") => open = true,
            Some("edit") => open = !open,
            _ => {}
        }
        let here = self.st.cursor.by_keys && self.on_fact(at, SECTION);
        let mut picked = None;
        let head = Head { id: "overview", words: "Overview", note: "", ink: Some(theme::DIM), here, tools_w: 0.0 };
        head.show(ui, &mut open, |_| (), || (), || {
            let Some(t) = self.doc.tag(self.tag) else { return };
            let root = Root { doc: self.doc, tag: self.tag, at, rows: named };
            let facts = root.facts(t.group, |field| self.numeric_default(field));
            let changed = self.st.summary.changed.or_else(|| row::unsaved(self.doc, self.tag)).unwrap_or(controls::UNCOUNTED);
            let words = if changed == controls::UNCOUNTED { "Changed".to_owned() } else { format!("{changed} changed") };
            let set = format!("{} of {} set", facts.set, facts.total);
            for tile in &facts.tiles {
                if self.fact(at, &tile.path, &tile.label, &tile.value, !tile.set, "Goes to the field") {
                    picked = Some(tile.path.clone());
                }
            }
            if self.fact(at, CHANGED, &words, &set, false, "Lists the changed fields of this tag") {
                self.st.summary.filtered = true;
            }
        });
        self.st.summary.open = open;
        if self.st.summary.filtered {
            self.st.settings.search.clear();
            self.st.settings.changed = true;
            self.st.settings_changed = true;
        }
        if let Some(path) = picked {
            self.jump_to_fact(at, layout, named, &path);
        }
    }

    fn on_fact(&self, at: u32, name: &str) -> bool {
        self.st.cursor.here == Some(Place::Section(at, name.to_owned()))
    }

    /// Put the row `name` of the section in the cursor's way: the page's
    /// key on it, when it is the cursor's.
    fn fact_key(&mut self, at: u32, name: &str) -> Option<&'static str> {
        if self.st.cursor.visit(Place::Section(at, name.to_owned())) { self.st.cursor.key } else { None }
    }

    /// One fact as a row: its name, and its value at the right. Whether it
    /// was pressed.
    fn fact(&mut self, at: u32, path: &str, words: &str, value: &str, unset: bool, does: &str) -> bool {
        let ui = self.ui;
        let name = format!("{SECTION}.{path}");
        let key = self.fact_key(at, &name);
        let here = self.on_fact(at, &name);
        let id = format!("summary-{path}");
        let hit = list_row::Row::new(&id, words).list().note(value).does(does).dim(unset).selected(here, self.st.cursor.by_keys).show(ui);
        if here && self.st.cursor.moved {
            ui.set_scroll_here_y(0.5);
        }
        hit.clicked || key == Some("edit")
    }

    /// Use the same selection as a row click and the same one-shot reveal
    /// as a search result. Keep an empty list visible after focus clears.
    fn jump_to_fact(&mut self, at: u32, layout: &Arc<Layout>, named: &[&Row], path: &str) {
        let Ok(focus) = tag_api::field_focus(self.doc, self.tag, path) else { return };
        if let Some(r) = named.iter().find(|r| r.path == path) {
            if empty_list(r)
                && let Some(first) = named.iter().find(|other| other.field.section == r.field.section)
            {
                self.st.show_empty.insert((self.tag, first.address));
            }
            self.select(at, layout, r);
        } else if let Ok((child, def, _)) = tag_api::resolve(self.doc, self.tag, path)
            && let Some((prefix, _)) = path.rsplit_once('.')
        {
            self.prefix = format!("{prefix}.");
            let rows = row::rows(self.doc, self.tag, child, &def, &self.st.context(&self.prefix));
            if let Some(r) = rows.iter().find(|r| r.path == path) {
                self.select(child, &def, r);
            }
            self.prefix.clear();
        }
        self.st.focus_field(self.tag, focus);
    }
}

#[cfg(test)]
mod tests;
