//! The field panel's pick dialog: one modal for a choice (an enum's named
//! values and **Enter a number...**), a tag reference (**No tag**, then
//! every tag of the allowed kinds, with a chip per kind when several are
//! allowed and a **Recent** row of the tags last picked) and an unnamed
//! value's `Show as`. A search box narrows the list by words (a tag's
//! group, path and kind name); the list is never capped (it is clipped as
//! it scrolls).
//!
//! The lists come from the functions here, which `tag.choices` returns
//! too, so the agent API sees the dialog's list.
use crate::ui::controls;
use ::tags::registry::{Field, Kind};
use dear_imgui_rs::{Key, ListClipper, Ui};
use map::{FourCC, TagId};

use super::{PanelState, View, le, row, write_action};
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, TagAction, TagDoc};
use crate::theme;

/// What the dialog picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// An enum's value.
    Choice,
    /// A tag reference's tag.
    Reference,
    /// How an unnamed value is shown.
    ShowAs,
}

/// The open dialog.
#[derive(Clone, Debug)]
pub struct Open {
    pub tag: TagId,
    /// The field's address.
    pub address: u32,
    pub field: Field,
    /// The row's label, the dialog's title.
    pub label: String,
    /// The field's `Show as` key ([`super::show_as_key`]).
    pub key: String,
    pub what: What,
    pub query: String,
    /// The kind a reference's list is narrowed to.
    pub kind: Option<FourCC>,
    /// The number being typed, once **Enter a number...** is pressed.
    pub number: Option<String>,
    /// Why the typed number was not taken.
    pub problem: Option<String>,
    opening: bool,
    focus_number: bool,
    cursor: Option<usize>,
}

impl Open {
    pub fn new(
        tag: TagId,
        address: u32,
        field: &Field,
        label: &str,
        key: String,
        what: What,
    ) -> Self {
        Self {
            tag,
            address,
            field: field.clone(),
            label: label.to_owned(),
            key,
            what,
            query: String::new(),
            kind: None,
            number: None,
            problem: None,
            opening: true,
            focus_number: false,
            cursor: None,
        }
    }
}

/// An enum value the dialog lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub value: u32,
    /// Its name in words.
    pub name: String,
}

/// A bit of a switches field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bit {
    pub bit: u32,
    /// Its definition name, if one names it.
    pub name: Option<String>,
    /// Its name in words, or `Bit 7`.
    pub label: String,
}

/// Whether every word of `query` is in `text` (case-insensitive). An
/// empty query matches all.
fn hit(text: &str, query: &str) -> bool {
    let text = text.to_ascii_lowercase();
    query
        .split_whitespace()
        .all(|w| text.contains(&w.to_ascii_lowercase()))
}

/// An enum's named values matching `query` (by name or number), in value
/// order.
pub fn values(names: &[String], query: &str) -> Vec<Choice> {
    names
        .iter()
        .enumerate()
        .filter(|(_, n)| row::is_name(n))
        .map(|(i, n)| Choice {
            value: i as u32,
            name: row::words(n),
        })
        .filter(|c| hit(&format!("{} {}", c.name, c.value), query))
        .collect()
}

/// Every bit of a switches field `width` bits wide.
pub fn bits(names: &[String], width: u32) -> Vec<Bit> {
    (0..width)
        .map(|bit| Bit {
            bit,
            name: names.get(bit as usize).filter(|n| row::is_name(n)).cloned(),
            label: row::bit_text(names, bit),
        })
        .collect()
}

/// The kinds of the map's tags a reference allowing `groups` takes, by
/// their code.
pub fn kinds(doc: &TagDoc, groups: &[FourCC]) -> Vec<FourCC> {
    let mut out: Vec<FourCC> = Vec::new();
    for t in doc.tags() {
        if doc.fits(t.group, groups) && !out.contains(&t.group) {
            out.push(t.group);
        }
    }
    out.sort_by_key(|g| ::tags::defs::fourcc_text(*g));
    out
}

/// The map's tags a reference allowing `groups` takes, of `kind` when one
/// is given, matching `query` by words of the tag's group, path and kind
/// name (`weap:objects\weapons\rifle\battle_rifle Weapon`). Every one: the
/// list has no cap. With a query, tags whose name (the path's last part)
/// starts with its first word come first, then those whose name holds a
/// word, then the rest; each band in the map's order.
pub fn tags<'d>(
    doc: &'d TagDoc,
    groups: &[FourCC],
    kind: Option<FourCC>,
    query: &str,
) -> Vec<&'d TagEntry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_ascii_lowercase).collect();
    // Each kind's words once, not once a tag.
    let mut kind_words: Vec<(FourCC, String)> = Vec::new();
    let mut out: Vec<(u8, &TagEntry)> = Vec::new();
    for t in doc.tags() {
        if !doc.fits(t.group, groups) || kind.is_some_and(|k| t.group != k) {
            continue;
        }
        if words.is_empty() {
            out.push((0, t));
            continue;
        }
        let at = match kind_words.iter().position(|(g, _)| *g == t.group) {
            Some(at) => at,
            None => {
                kind_words.push((t.group, row::kind_name(doc, t.group).to_ascii_lowercase()));
                kind_words.len() - 1
            }
        };
        let hay = format!("{}:{} {}", ::tags::defs::fourcc_text(t.group), t.name, kind_words[at].1).to_ascii_lowercase();
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        out.push((rank(&t.name, &words), t));
    }
    out.sort_by_key(|(band, _)| *band);
    out.into_iter().map(|(_, t)| t).collect()
}

/// A search hit's band ([`tags`]): 0 when the tag's name starts with the
/// first word, 1 when it holds any word, 2 for a hit on its folders or kind.
fn rank(name: &str, words: &[String]) -> u8 {
    let leaf = name.rsplit(['\\', '/']).next().unwrap_or(name).to_ascii_lowercase();
    if words.first().is_some_and(|w| leaf.starts_with(w.as_str())) {
        0
    } else if words.iter().any(|w| leaf.contains(w.as_str())) {
        1
    } else {
        2
    }
}

/// Tags the pick dialog's **Recent** row shows at most.
pub const RECENT: usize = 8;

/// Of the tags visited last (`recent`, newest first: the map's recent
/// tags, `App::saved_tags`), those a reference allowing `groups` takes, of
/// `kind` when one is given, at most [`RECENT`]: the dialog's **Recent** row.
pub fn recent<'d>(doc: &'d TagDoc, recent: &[TagId], groups: &[FourCC], kind: Option<FourCC>) -> Vec<&'d TagEntry> {
    recent
        .iter()
        .filter_map(|id| doc.tag(*id))
        .filter(|t| doc.fits(t.group, groups) && kind.is_none_or(|k| t.group == k))
        .take(RECENT)
        .collect()
}

/// The views an unnamed value of `len` bytes can be shown as (decimal
/// needs four).
pub fn views(len: u32) -> Vec<View> {
    View::ALL
        .into_iter()
        .filter(|v| *v != View::Float || len == 4)
        .collect()
}

/// A typed number (decimal, or hex after `0x`) that a field of `bytes`
/// bytes holds.
pub fn number(text: &str, bytes: usize) -> Result<u64, String> {
    let max = match bytes {
        8.. => u64::MAX,
        n => (1u64 << (8 * n)) - 1,
    };
    let t = text.trim();
    let parsed = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    };
    match parsed {
        Some(v) if v <= max => Ok(v),
        _ => Err(format!("Type a whole number from 0 to {max}.")),
    }
}

/// The list's width, in points.
const WIDTH: f32 = 420.0;
/// Rows the list shows before it scrolls.
const ROWS: usize = 14;

/// Draw the open dialog (call once per panel, after its rows, so it opens
/// at the panel's ID level). A pick is pushed as a write and sealed.
pub(super) fn draw(ui: &Ui, doc: &TagDoc, st: &mut PanelState, actions: &mut Vec<Action>) {
    let Some(mut open) = st.pick.take() else {
        st.listed.clear();
        return;
    };
    let opening = std::mem::take(&mut open.opening);
    let title = format!("{}###field-picker", open.label);
    if opening {
        ui.open_popup(&title);
    }
    let mut shown = true;
    let Some(_modal) = controls::auto_dialog(ui, &title, Some(&mut shown)) else {
        st.listed.clear();
        return;
    };
    let mut done = ui.is_key_pressed(Key::Escape);
    let now = doc
        .read(open.tag, open.address, open.field.kind.width())
        .unwrap_or_default();
    match (open.what, open.field.kind.clone()) {
        (
            What::Choice,
            Kind::Enum {
                bytes,
                values: names,
            },
        ) => {
            done |= choice(
                ui,
                &mut open,
                &names,
                usize::from(bytes),
                &now,
                st,
                actions,
                opening,
            );
        }
        (What::Reference, Kind::TagRef { groups } | Kind::Datum { groups }) => {
            done |= reference(ui, doc, &mut open, &groups, &now, st, actions, opening);
        }
        (What::ShowAs, Kind::Unknown { len }) => {
            let v = le(&now, 0, now.len().min(4)) as u32;
            let shown = super::shown_as(&st.settings, &open.key, &open.field, v);
            let list = views(len);
            st.listed = list.iter().map(|v| v.words().to_owned()).collect();
            ui.text_disabled("Kept for this field of every tag of the kind.");
            for to in list {
                let label = format!("{}##pick-{}", to.words(), to.id());
                if controls::option_row(ui, label, shown == to) {
                    let mut settings = st.settings.clone();
                    settings.show_as.insert(open.key.clone(), to);
                    st.set_settings(settings);
                    done = true;
                }
            }
            ui.separator();
            done |= theme::button(ui, "Cancel##pick-cancel", theme::ButtonKind::Ghost);
        }
        _ => done = true,
    }
    if done {
        ui.close_current_popup();
        st.listed.clear();
    } else {
        st.pick = Some(open);
    }
}

/// The search box, focused as the dialog opens.
fn search(ui: &Ui, open: &mut Open, opening: bool) -> SearchKeys {
    if opening {
        ui.set_keyboard_focus_here();
    }
    ui.set_next_item_width(if open.what == What::Reference { reference_width(ui) } else { controls::dialog_width(ui, WIDTH) });
    let enter = ui.input_text("##pick-search", &mut open.query)
        .hint("Search · ↑ ↓ to choose · Enter to apply")
        .enter_returns_true(true)
        .build();
    let active = ui.is_item_active();
    SearchKeys {
        changed: ui.is_item_edited(),
        up: active && ui.is_key_pressed(Key::UpArrow),
        down: active && ui.is_key_pressed(Key::DownArrow),
        enter,
    }
}

#[derive(Default)]
struct SearchKeys {
    changed: bool,
    up: bool,
    down: bool,
    enter: bool,
}

impl SearchKeys {
    // Cursor indices refer only to results. An empty search result must
    // never turn Enter into a request to clear a tag reference.
    fn step(&self, cursor: &mut Option<usize>, count: usize) -> Option<usize> {
        if count == 0 {
            *cursor = None;
            return None;
        }
        if self.changed {
            *cursor = Some(0);
        }
        if self.down {
            *cursor = Some(cursor.map_or(0, |i| i.saturating_add(1).min(count - 1)));
        } else if self.up {
            *cursor = Some(cursor.map_or(count - 1, |i| i.saturating_sub(1)));
        }
        *cursor = cursor.filter(|i| *i < count);
        cursor.filter(|_| self.enter)
    }

    fn reveal(&self, ui: &Ui, cursor: Option<usize>, offset: usize) {
        if self.changed || self.up || self.down {
            let row = cursor.map_or(0, |i| i + offset);
            ui.set_scroll_y((row as f32 * theme::row_h() - ui.window_size()[1] * 0.4).max(0.0));
        }
    }
}

/// The write of a pick, sealed as one undo step.
fn pick(open: &Open, bytes: Vec<u8>, actions: &mut Vec<Action>) {
    actions.push(write_action(
        open.tag,
        open.address,
        bytes,
        &open.field.name,
    ));
    actions.push(Action::Tag(TagAction::Seal));
}

/// An enum's dialog; true when it is done.
fn choice(
    ui: &Ui,
    open: &mut Open,
    names: &[String],
    n: usize,
    now: &[u8],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
    opening: bool,
) -> bool {
    let current = le(now, 0, n.min(now.len())) as u32;
    if !names.get(current as usize).is_some_and(|s| row::is_name(s)) {
        ui.text_disabled(format!("Now: {}", row::choice_text(names, current)));
    }
    let keys = search(ui, open, opening);
    let list = values(names, &open.query);
    st.listed = list.iter().map(|c| c.name.clone()).collect();
    let mut chosen = keys.step(&mut open.cursor, list.len()).map(|i| u64::from(list[i].value));
    let height = theme::row_h();
    theme::bounded_list(ui, "##pick-list", controls::dialog_width(ui, WIDTH), height, list.len(), ROWS, || {
        keys.reveal(ui, open.cursor, 0);
        if list.is_empty() {
            ui.text_disabled("No named value matches.");
        }
        for i in ListClipper::new(list.len())
            .items_height(height)
            .begin(ui)
            .iter()
        {
            let c = &list[i];
            let label = format!("{}##pick-{}", c.name, c.value);
            if controls::list_row(ui, &label, open.cursor.map_or(c.value == current, |at| at == i)) {
                chosen = Some(u64::from(c.value));
            }
        }
    });
    match open.number.as_mut() {
        None => {
            if theme::button(ui, "Enter a number...##pick-number", theme::ButtonKind::Secondary) {
                open.number = Some(current.to_string());
                open.focus_number = true;
            }
        }
        Some(text) => {
            if std::mem::take(&mut open.focus_number) {
                ui.set_keyboard_focus_here();
            }
            ui.set_next_item_width(WIDTH * 0.5);
            let entered = ui
                .input_text("##pick-number-text", text)
                .enter_returns_true(true)
                .build();
            ui.same_line();
            if entered | theme::button(ui, "Set##pick-number-set", theme::ButtonKind::Primary) {
                match number(text, n) {
                    Ok(v) => chosen = Some(v),
                    Err(why) => open.problem = Some(why),
                }
            }
        }
    }
    if let Some(why) = &open.problem {
        ui.text_colored(theme::WARN, why);
    }
    ui.separator();
    let cancel = theme::button(ui, "Cancel##pick-cancel", theme::ButtonKind::Ghost);
    if let Some(v) = chosen {
        pick(open, v.to_le_bytes()[..n].to_vec(), actions);
        return true;
    }
    cancel
}

/// A tag reference's dialog; true when it is done.
fn reference_width(ui: &Ui) -> f32 {
    controls::dialog_width(ui, 760.0)
}

fn reference_name(t: &TagEntry) -> String {
    let mut name = format!("{}:{}", ::tags::defs::fourcc_text(t.group), t.name);
    if !t.format.suffix().is_empty() {
        name.push_str("  · ");
        name.push_str(t.format.suffix());
    }
    name
}

fn reference(
    ui: &Ui,
    doc: &TagDoc,
    open: &mut Open,
    groups: &[FourCC],
    now: &[u8],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
    opening: bool,
) -> bool {
    let tagref = matches!(open.field.kind, Kind::TagRef { .. });
    let (group, current) = match (tagref, now.len()) {
        (true, 8..) => (le(now, 0, 4) as u32, le(now, 4, 4) as u32),
        (false, 4..) => (u32::MAX, le(now, 0, 4) as u32),
        _ => (u32::MAX, u32::MAX),
    };
    let width = reference_width(ui);
    // What the field holds now, on one line over the search.
    let current_name = doc.tag(TagId(current))
        .map(reference_name).unwrap_or_else(|| doc.tag_label(current));
    ui.align_text_to_frame_padding();
    theme::caption_label(ui, "Now");
    ui.same_line();
    ui.text(controls::fit_text(ui, &current_name, (width - ui.cursor_pos()[0]).max(40.0)));
    // The kinds the field takes, in place: tabs while they fit, else a
    // menu; never a second dialog.
    let all = kinds(doc, groups);
    if all.len() > 1 {
        let words: Vec<String> = all.iter().map(|g| row::kind_words(doc, *g)).collect();
        let options: Vec<&str> = std::iter::once("All kinds").chain(words.iter().map(String::as_str)).collect();
        let selected = open.kind.and_then(|k| all.iter().position(|g| *g == k)).map_or(0, |i| i + 1);
        if let Some(i) = controls::choice(ui, "Kind", &options, "pick-kind", selected, width) {
            open.kind = i.checked_sub(1).map(|i| all[i]);
            open.cursor = None;
        }
    }
    let keys = search(ui, open, opening);
    // The tags visited last that this field takes: one click each.
    let others: Vec<TagId> = st.recent.iter().copied().filter(|id| *id != open.tag).collect();
    let recents = if open.query.is_empty() {
        recent(doc, &others, groups, open.kind)
    } else {
        Vec::new()
    };
    let mut chosen: Option<(Option<FourCC>, u32)> = None;
    if !recents.is_empty() {
        controls::action_group(ui, |row| {
            row.item(ui.calc_text_size("Recent")[0], |ui| {
                ui.align_text_to_frame_padding();
                theme::caption_label(ui, "Recent");
            });
            for (i, t) in recents.iter().enumerate() {
                let leaf = t.name.rsplit(['\\', '/']).next().unwrap_or(&t.name);
                let glyph = theme::type_glyph::tag(t.group);
                let w = controls::filter_chip_width(ui, Some(glyph.0), leaf);
                let on = t.id.0 == current;
                if row.item(w, |ui| controls::filter_chip(ui, Some(glyph), leaf, &format!("pick-recent-{i}"), on)) {
                    chosen = Some((Some(t.group), t.id.0));
                }
                if ui.is_item_hovered() {
                    ui.set_item_tooltip(reference_name(t));
                }
            }
        });
    }
    let list = tags(doc, groups, open.kind, &open.query);
    st.listed = list.iter().map(|t| t.name.clone()).collect();
    if let Some(i) = keys.step(&mut open.cursor, list.len()) {
        chosen = Some((Some(list[i].group), list[i].id.0));
    }
    let height = theme::row_h();
    let mut pointed = open.cursor.map(|i| reference_name(list[i]));
    theme::bounded_list(ui, "##pick-list", width, height, list.len() + 1, ROWS, || {
        keys.reveal(ui, open.cursor, 1);
        // The dialog opens scrolled to the tag the field holds.
        if opening && let Some(at) = list.iter().position(|t| t.id.0 == current) {
            ui.set_scroll_y((((at + 1) as f32) * height - ui.window_size()[1] * 0.4).max(0.0));
        }
        if controls::list_row(ui, "No tag##pick-none", open.cursor.is_none() && current == u32::MAX) {
            chosen = Some((None, u32::MAX));
        }
        for i in ListClipper::new(list.len()).items_height(height).begin(ui).iter() {
            let t = list[i];
            // Keep the group in the same label so it never paints over
            // the path. Show leaf first if the whole path won't fit.
            let full = reference_name(t);
            let label = if ui.calc_text_size(&full)[0] <= width - 36.0 {
                full.clone()
            } else {
                let leaf = t.name.rsplit(['\\', '/']).next().unwrap_or_default();
                format!("{}:{}    {}", ::tags::defs::fourcc_text(t.group), leaf, t.name)
            };
            if controls::list_row(ui, &format!("{label}##pick-t{i}"), open.cursor.map_or(t.id.0 == current, |at| at == i)) {
                chosen = Some((Some(t.group), t.id.0));
            }
            if ui.is_item_hovered() {
                pointed = Some(full);
                crate::ui::tags::preview::offer(ui, &::tags::repo::TagKey::new(t.group, &t.name), "Click to choose · Enter chooses the highlighted one");
            }
        }
    });
    // Fixed space keeps hover from moving the popup under the pointer.
    crate::theme::fixed_pane(ui, "##pick-full-path", [width, 3.0 * ui.text_line_height_with_spacing()], || {
        let _wrap = ui.push_text_wrap_pos(0.0);
        if let Some(name) = pointed {
            ui.text(name);
        } else {
            ui.text_disabled(format!("{} matches", list.len()));
        }
    });
    ui.separator();
    // **Open**: the highlighted tag, else the one the field holds, in a
    // tab beside; the reference is left as it is.
    let target = open.cursor.and_then(|i| list.get(i)).map(|t| t.id)
        .or_else(|| doc.tag(TagId(current)).map(|t| t.id));
    let mut done = false;
    if controls::action_off(ui, "Open in tab", "pick-open", target.is_none().then_some("Highlight a tag to open it"))
        && let Some(id) = target
    {
        actions.push(Action::OpenTagBeside(id));
        done = true;
    }
    if ui.is_item_hovered() && target.is_some() {
        ui.set_item_tooltip("Open the highlighted tag, else the one the field holds, in a tab beside; the field keeps its tag");
    }
    ui.same_line();
    done |= theme::button(ui, "Cancel##pick-cancel", theme::ButtonKind::Ghost);
    let Some((g, id)) = chosen else {
        return done;
    };
    let bytes = if tagref {
        // No tag keeps the group the field had.
        let g = g.map_or(group, FourCC::as_u32);
        let mut out = g.to_le_bytes().to_vec();
        out.extend_from_slice(&id.to_le_bytes());
        out
    } else {
        id.to_le_bytes().to_vec()
    };
    pick(open, bytes, actions);
    true
}

#[cfg(test)]
mod tests;
