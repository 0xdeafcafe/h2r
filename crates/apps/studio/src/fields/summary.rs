//! Read-only facts at the head of Tag data. Paths are the form's own,
//! including list indices. No offsets or pointers come from the table.
use super::{Cx, PanelState, Row, empty_list, find, row, titles};
use crate::app::{TagDoc, tag_api};
use crate::theme;
use crate::ui::controls::{self, sheet};
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use map::{FourCC, TagId};
use std::sync::Arc;
use tags::registry::{Field, Kind, Layout};

const PAGE: usize = 6;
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

type Picture = (TextureId, [u32; 2]);

#[derive(Default)]
pub(super) struct State {
    tag: Option<TagId>,
    page: usize,
    pub(super) focus: Option<usize>,
    picture: Option<Picture>,
    changed: Option<usize>,
    filtered: bool,
    /// The Changed button's index: the last place Tab stops at.
    pub(super) last: usize,
    /// The card is scrolled out of the form: Tab passes it by.
    pub(super) out: bool,
    /// Set by the form before the card draws: this frame's Tab moves
    /// inside the card.
    pub(super) takes: bool,
    /// The rows handed the keys back: the card takes them at its end.
    pub(super) enter_end: bool,
}

impl PanelState {
    /// The page owns both the Changes account and the preview texture.
    pub(crate) fn prepare_summary(&mut self, tag: TagId, changed: usize, picture: Option<Picture>) {
        if self.summary.tag != Some(tag) {
            self.summary = State { tag: Some(tag), ..State::default() };
        }
        self.summary.changed = Some(changed);
        self.summary.picture = picture;
    }

    pub(crate) fn summary_changed_clicked(&mut self) -> bool {
        std::mem::take(&mut self.summary.filtered)
    }
}

impl Cx<'_, '_> {
    pub(super) fn summary(&mut self, at: u32, layout: &Arc<Layout>, named: &[&Row]) {
        let Some(t) = self.doc.tag(self.tag) else { return };
        let root = Root { doc: self.doc, tag: self.tag, at, rows: named };
        let facts = root.facts(t.group, |field| self.numeric_default(field));
        let state = &mut self.st.summary;
        let changed = state.changed.take().or_else(|| row::unsaved(self.doc, self.tag)).unwrap_or(controls::UNCOUNTED);
        let path = state.draw(self.ui, &facts, changed, t.group);
        if state.filtered {
            self.st.settings.search.clear();
            self.st.settings.changed = true;
            self.st.settings_changed = true;
        }
        if let Some(path) = path {
            self.jump_to_fact(at, layout, named, path);
        }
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

const TILE_H: f32 = 44.0;
const PAD: f32 = sheet::GAP;
const EDGE: f32 = theme::WINDOW_PADDING[0];

impl State {
    fn draw<'a>(&mut self, ui: &Ui, facts: &'a Facts, changed: usize, group: FourCC) -> Option<&'a str> {
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0].max(1.0);
        let inner = (width - 2.0 * EDGE).max(1.0);
        let pages = facts.tiles.len().div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        let tiles = &facts.tiles[self.page * PAGE..facts.tiles.len().min((self.page + 1) * PAGE)];
        let picture = self.picture.take();
        // A weapon's picture accompanies its six facts. On a biped the
        // picture is itself the value of the Model tile.
        let portrait = group.0 == *b"weap" && inner >= 3.0 * sheet::S && picture.is_some();
        let lead = if portrait { TILE_H + 2.0 * PAD } else { 0.0 };
        let room = inner - lead;
        let n = tiles.len();
        let across = (((room + PAD) / (sheet::S + 3.0 * PAD)) as usize).max(1).min(n.max(1));
        let lines = n.div_ceil(across);
        let cols = n.div_ceil(lines.max(1)).max(1);
        let step = (room + PAD) / cols as f32;
        let top = y + sheet::TITLE_H + PAD;
        let foot = top + lines as f32 * (TILE_H + PAD);
        let height = foot - y + theme::control_h() + sheet::SECTION_PAD[1];
        theme::panel_rect([x, y], [width, height], false);
        let dl = theme::paint();
        let _clip = dl.clip([x, y], [x + width, y + height]);
        {
            let _title = theme::push_title_at(ui, theme::PANE_TITLE_SIZE);
            dl.add_text([x + EDGE, y + ((sheet::TITLE_H - ui.text_line_height()) * 0.5).round()], theme::TEXT, "Summary");
        }
        let rule = y + sheet::TITLE_H - 0.5;
        dl.add_line([x + 1.0, rule], [x + width - 1.0, rule], theme::LINE).build();
        if pages > 1 {
            let size = theme::control_h();
            let right = x + width - EDGE - size;
            ui.set_cursor_screen_pos([right - size, y + 1.0]);
            if theme::chevron_button(ui, "summary-prev", "Previous facts", theme::Chevron::Left) {
                self.page = (self.page + pages - 1) % pages;
            }
            ui.set_cursor_screen_pos([right, y + 1.0]);
            if theme::chevron_button(ui, "summary-next", "Next facts", theme::Chevron::Right) {
                self.page = (self.page + 1) % pages;
            }
            let _caption = theme::push_caption(ui);
            let page = format!("{} of {pages}", self.page + 1);
            dl.add_text([right - size - PAD - ui.calc_text_size(&page)[0], y + 7.0], theme::DIM, page);
        }
        if portrait && let Some(pic) = picture {
            image(ui, pic, [x + EDGE, top], [lead - PAD, foot - top - PAD]);
        }
        // Scope Tab to this pane. The application does not enable global
        // ImGui keyboard navigation. Leave text edits and other panes alone.
        let io = ui.io();
        let tab = ui.is_key_pressed_with_repeat(Key::Tab, false)
            && !io.want_text_input() && !io.key_super() && !io.key_ctrl() && !io.key_alt();
        // The form (`PanelState::begin_rows`) says whose key Tab is this
        // frame: the card's, or the rows' once Tab has left the card.
        self.out = ui.scroll_y() >= foot - y + theme::control_h();
        self.last = n;
        if !ui.is_window_focused() || ui.is_any_item_active() || ui.is_mouse_clicked(MouseButton::Left)
            || ui.is_key_pressed(Key::Escape) || self.out
        {
            self.focus = None;
        } else if tab && self.takes {
            self.focus = if io.key_shift() {
                self.focus.map_or(Some(n), |i| i.checked_sub(1))
            } else {
                self.focus.map_or(Some(0), |i| (i < n).then_some(i + 1))
            };
        }
        if std::mem::take(&mut self.enter_end) {
            self.focus = Some(n);
        }
        let mut jump = None;
        for (i, tile) in tiles.iter().enumerate() {
            let left = x + EDGE + lead + (step * (i % cols) as f32).round();
            let y = top + (TILE_H + PAD) * (i / cols) as f32;
            ui.set_cursor_screen_pos([left, y]);
            if tab && self.focus == Some(i) {
                ui.set_keyboard_focus_here();
            }
            let model = if tile.path == "model" { picture } else { None };
            if tile.draw(ui, (step - PAD).floor().max(1.0), model, self.focus == Some(i)) {
                jump = Some(tile.path.as_str());
            }
        }
        ui.set_cursor_screen_pos([x + EDGE, foot]);
        {
            let _caption = theme::push_caption(ui);
            let text = if changed == controls::UNCOUNTED { "Changed".into() } else { format!("{changed} changed") };
            let w = ui.calc_text_size(&text)[0] + PAD;
            let h = theme::control_h();
            if tab && self.focus == Some(n) {
                ui.set_keyboard_focus_here();
            }
            let (click, hot, _) = theme::press_box(ui, &format!("{text}###summary-changed"), [w.min(inner), h]);
            let baseline = foot + ((h - ui.text_line_height()) * 0.5).round();
            dl.add_text([x + EDGE, baseline], theme::ACCENT_BRIGHT, &text);
            if hot {
                dl.add_line([x + EDGE, foot + h - 2.0], [x + EDGE + w - PAD, foot + h - 2.0], theme::ACCENT_BRIGHT).build();
            }
            ui.set_item_tooltip("Show changed fields in this tag");
            self.filtered = click || enter(ui, self.focus == Some(n), false);
            let count = format!("{} of {} set", facts.set, facts.total);
            dl.add_text([x + EDGE + w + PAD, baseline], theme::DIM, count);
        }
        if jump.is_some() || self.filtered {
            self.focus = None;
        }
        ui.set_cursor_screen_pos([x, y + height]);
        ui.dummy([width, 0.0]);
        jump
    }
}

impl Tile {
    fn draw(&self, ui: &Ui, w: f32, model: Option<Picture>, focus: bool) -> bool {
        let [x, y] = ui.cursor_screen_pos();
        let id = format!("{}###summary-{}", self.label, self.path);
        let (clicked, hot, held) = theme::press_box(ui, &id, [w, TILE_H]);
        let dl = theme::paint();
        let end = [x + w, y + TILE_H];
        let fill = if held { theme::CONTROL_PRESS } else if hot { theme::CONTROL_HOVER } else { theme::PANE };
        dl.add_rect([x, y], end, fill).rounding(theme::container_r(0.0)).filled(true).build();
        let line = if hot { theme::LINE_HOVER } else { theme::LINE };
        dl.add_rect([x + 0.5, y + 0.5], [end[0] - 0.5, end[1] - 0.5], line).rounding(theme::container_r(0.0)).build();
        let room = (w - 2.0 * PAD).max(1.0);
        if let Some(pic) = model {
            image(ui, pic, [x + PAD, y + theme::TIGHT], [room, TILE_H - 2.0 * theme::TIGHT]);
        } else {
            let pair_h = theme::MICRO_SIZE + theme::TIGHT + theme::PANE_TITLE_SIZE;
            let top = y + ((TILE_H - pair_h) * 0.5).round();
            {
                let _medium = theme::push_medium(ui);
                let _small = ui.push_font_with_size(None, theme::MICRO_SIZE);
                dl.add_text([x + PAD, top], theme::FAINT, controls::fit_text(ui, &self.label, room));
            }
            let _value = theme::push_title_at(ui, theme::PANE_TITLE_SIZE);
            let ink = if self.set { theme::TEXT } else { theme::DIM };
            dl.add_text([x + PAD, top + theme::MICRO_SIZE + theme::TIGHT], ink, controls::fit_text(ui, &self.value, room));
        }
        let value = self.value.trim_end_matches('.').replace(['\n', '\r'], " ");
        ui.set_item_tooltip(format!("Go to {} · {value}", self.label));
        clicked || enter(ui, focus, true)
    }
}

fn enter(ui: &Ui, focus: bool, card: bool) -> bool {
    match (card, focus) {
        (true, true) => theme::card_key_ring(ui),
        (true, false) => theme::card_nav_ring(ui),
        (false, true) => theme::key_ring(ui),
        (false, false) => theme::nav_ring(ui),
    }
    focus && ui.is_item_visible() && controls::enter_pressed(ui)
}

fn image(ui: &Ui, (id, [w, h]): Picture, [x, y]: [f32; 2], [width, height]: [f32; 2]) {
    let fit = (width / w.max(1) as f32).min(height / h.max(1) as f32);
    let (a, b) = (w as f32 * fit, h as f32 * fit);
    let p = [x + (width - a) * 0.5, y + (height - b) * 0.5];
    ui.get_window_draw_list().add_image_rounded(id, p, [p[0] + a, p[1] + b], [0.0; 2], [1.0; 2], theme::IMAGE, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
}

#[cfg(test)]
mod tests;
