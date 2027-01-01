//! The field panel's dialogs for a raw enum number, a tag reference
//! (**No tag**, then
//! every tag of the allowed kinds, with a chip per kind when several are
//! allowed and a **Recent** row of the tags last picked) and an unnamed
//! value's `Show as`. A search box narrows the list by words (a tag's
//! group, path and kind name); the list is never capped (it is clipped as
//! it scrolls). A single click previews the choice. Use it, Return or
//! double-click commits it, including an explicit No tag.
//!
//! The lists come from the functions here, which `tag.choices` returns
//! too, so the agent API sees the dialog's list.
use crate::ui::kit::words;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::tips;
use crate::ui::kit::dialog::{Body, Dialog, Foot};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::size;
use crate::ui::tags::preview;
use ::tags::registry::{Field, Kind};
use dear_imgui_rs::{ListClipper, Ui};
use map::{FourCC, TagId};

use super::{PanelState, View, le, row, write_action};
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App, TagAction, TagDoc};
use crate::app::graph::LinkPeers;
use crate::app::interact::{LinkField, Payload, Target};
use crate::theme;

mod link;
pub(crate) use link::{EXTERNAL, external_match, link_choices};

/// What the dialog picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A raw value entered from the row menu.
    Number,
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
    pub path: String,
    pub(crate) anchor: Option<crate::ui::kit::popup_anchor::Rect>,
    pub(crate) from: Option<LinkField>,
    /// The row's label, the dialog's title.
    pub label: String,
    /// The field's `Show as` key ([`super::show_as_key`]).
    pub key: String,
    pub what: What,
    pub query: String,
    /// The kind a reference's list is narrowed to.
    pub kind: Option<FourCC>,
    /// The number being typed, once **Enter a number...** is pressed.
    number: String,
    /// Why the typed number was not taken.
    pub problem: Option<String>,
    opening: bool,
    cursor: Option<usize>,
    /// An empty result or an unselected row must never clear a reference.
    clear: bool,
    links: link::State,
    peers: LinkPeers,
}

impl Open {
    pub fn new(
        tag: TagId,
        address: u32,
        field: &Field,
        path: &str,
        label: &str,
        key: String,
        what: What,
    ) -> Self {
        Self {
            tag,
            address,
            field: field.clone(),
            path: path.to_owned(),
            anchor: None,
            from: None,
            label: label.to_owned(),
            key,
            what,
            query: String::new(),
            kind: None,
            number: String::new(),
            problem: None,
            opening: true,
            cursor: None,
            clear: false,
            links: link::State::default(),
            peers: LinkPeers::Reading,
        }
    }

    fn empty_link(&self, app: &App) -> bool {
        self.what == What::Reference && self.anchor.is_some()
            && app.shown_tags().read(self.tag, self.address, self.field.kind.width())
                .and_then(|bytes| super::reference::datum(&self.field.kind, &bytes)) == Some(u32::MAX)
    }

    pub(super) fn update_link_peers(&mut self, app: &App) {
        if matches!(self.peers, LinkPeers::Reading) && self.empty_link(app) {
            self.peers = app.likely_links(self.tag, &self.path);
        }
    }

    pub(super) fn request_link_peers(&self, app: &mut App) {
        if matches!(self.peers, LinkPeers::Reading) && self.empty_link(app) {
            app.request_link_peers(self.tag);
        }
    }

    pub(super) fn load_link_text(&mut self, app: &App) {
        if self.links.text.is_none() && self.empty_link(app)
            && let Kind::TagRef { groups } | Kind::Datum { groups } = &self.field.kind
            && (groups.contains(&FourCC(*b"unic")) || !self.query.trim().is_empty() && groups.is_empty())
        {
            self.links.text = Some(app.start_picker_text());
        }
    }
}

/// A named value in a segmented row or dropdown.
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
        .map(|(i, _)| Choice {
            value: i as u32,
            name: row::choice_text(names, i as u32),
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
    tags_for(doc, None, groups, kind, query, None)
}

pub(crate) fn tags_for<'d>(
    doc: &'d TagDoc,
    source: Option<TagId>,
    groups: &[FourCC],
    kind: Option<FourCC>,
    query: &str,
    texts: Option<&crate::app::localized_strings::PickerText>,
) -> Vec<&'d TagEntry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_ascii_lowercase).collect();
    // Each kind's words once, not once a tag.
    let mut kind_words: Vec<(FourCC, String)> = Vec::new();
    let mut out: Vec<(u8, &TagEntry)> = Vec::new();
    for t in doc.tags() {
        let package_off = doc.copied(t.id).is_some() && source.is_none_or(|from| doc.naming_refusal(from, t.id).is_some());
        if !doc.fits(t.group, groups) || kind.is_some_and(|k| t.group != k) || package_off {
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
        if words.iter().all(|w| hay.contains(w.as_str())) {
            out.push((rank(&t.name, &words), t));
        } else if texts.and_then(|texts| texts.get(&t.id))
            .is_some_and(|lines| lines.iter().any(|line| hit(line, query)))
        {
            out.push((3, t));
        }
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
        .filter(|t| doc.fits(t.group, groups) && kind.is_none_or(|k| t.group == k) && doc.copied(t.id).is_none())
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

/// Draw the open dialog (call once per panel, after its rows, so it opens
/// at the panel's ID level). A pick is pushed as a write and sealed.
pub(super) fn draw(ui: &Ui, doc: &TagDoc, st: &mut PanelState, actions: &mut Vec<Action>) {
    let Some(mut open) = st.pick.take() else {
        st.listed.clear();
        return;
    };
    let opening = std::mem::take(&mut open.opening);
    let title = format!("{}###field-picker", open.label);
    let mut shown = true;
    let now = doc
        .read(open.tag, open.address, open.field.kind.width())
        .unwrap_or_default();
    if open.what == What::Reference
        && let Some(anchor) = open.anchor
        && super::reference::datum(&open.field.kind, &now) == Some(u32::MAX)
    {
        if link::draw(ui, doc, &mut open, anchor, st, actions, opening) {
            st.listed.clear();
        } else {
            st.pick = Some(open);
        }
        return;
    }
    let dialog = Dialog::new(&title);
    let dialog = match open.what {
        What::Reference => dialog.preview().lead("Choose the tag this field refers to."),
        What::Number => dialog.lead("Set the value of this field."),
        What::ShowAs => dialog.lead("Use this format for the field in every tag of this kind."),
    };
    dialog.show(ui, &mut shown, |d| match (open.what, open.field.kind.clone()) {
        (What::Number, Kind::Enum { bytes, .. }) => number_dialog(d, &mut open, usize::from(bytes), &now, actions, opening),
        (What::Reference, Kind::TagRef { groups } | Kind::Datum { groups }) => {
            reference(d, ui, doc, &mut open, &groups, &now, st, actions, opening)
        }
        (What::ShowAs, Kind::Unknown { len }) => {
            let v = le(&now, 0, now.len().min(4)) as u32;
            let current = super::shown_as(&st.settings, &open.key, &open.field, v);
            let list = views(len);
            st.listed = list.iter().map(|v| v.words().to_owned()).collect();
            let mut at = d.step(open.cursor.unwrap_or_else(|| list.iter().position(|v| *v == current).unwrap_or_default()), list.len());
            let mut clicked = false;
            d.body(|| d.list("##pick-views", list.len(), false, || {
                for (i, to) in list.iter().enumerate() {
                    let label = format!("{}##pick-{}", to.words(), to.id());
                    if d.pick(Row::from_label(&label).does("Displays the field this way"), at == i) {
                        at = i;
                        clicked = true;
                    }
                }
            }));
            open.cursor = Some(at);
            let answer = d.action("pick", "Use format", false, list.is_empty().then_some("No format fits"));
            if (clicked || answer == Some(true)) && let Some(to) = list.get(at) {
                let mut settings = st.settings.clone();
                settings.show_as.insert(open.key.clone(), *to);
                st.set_settings(settings);
            }
            clicked || answer.is_some()
        }
        _ => true,
    });
    if shown { st.pick = Some(open); } else { st.listed.clear(); }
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
            ui.set_scroll_y((row as f32 * size::dialog_row() - ui.window_size()[1] * 0.4).max(0.0));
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

fn number_dialog(d: &Body<'_>, open: &mut Open, n: usize, now: &[u8], actions: &mut Vec<Action>, opening: bool) -> bool {
    if opening {
        open.number = le(now, 0, n.min(now.len())).to_string();
    }
    d.body(|| {
        let tip = tips::Tip::new("Number", "Type a whole number or start a hexadecimal number with 0x");
        let field = crate::ui::kit::field::TextField::new("pick-number-text", tip, "", d.width()).select_all();
        d.input_field("Number", field, &mut open.number, open.problem.as_deref());
    });
    let parsed = number(&open.number, n);
    open.problem = parsed.as_ref().err().cloned();
    let set = Button::new("pick-number-set", "Set", "Stores the number").tone(Tone::Primary).off(open.problem.as_deref());
    let cancel = Button::new("pick-cancel", "Cancel", "Leaves the field as it is");
    let answer = d.buttons(&[(Foot::Does, set), (Foot::Leaves, cancel)]);
    if answer == Some(Foot::Does) && let Ok(v) = parsed {
        pick(open, v.to_le_bytes()[..n].to_vec(), actions);
    }
    answer.is_some()
}

fn reference(
    d: &Body<'_>,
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
    let list = d.body(|| {
        let width = d.width();
        // What the field holds now, on one line over the search.
        let current_name = row::reference_text(doc, current);
        d.form("Current tag", |room| {
            words::body(ui, words::fit_middle(ui, &current_name, room));
            if let Some(t) = doc.tag(TagId(current)) {
                preview::offer(ui, &::tags::repo::TagKey::new(t.group, &t.name), "The tag the field holds");
            }
        });
        // The kinds the field takes, in place: tabs while they fit, else a
        // menu; never a second dialog.
        let all = kinds(doc, groups);
        if all.len() > 1 {
            let words: Vec<String> = all.iter().map(|g| row::kind_name(doc, *g)).collect();
            let options: Vec<&str> = std::iter::once("All kinds").chain(words.iter().map(String::as_str)).collect();
            let selected = open.kind.and_then(|k| all.iter().position(|g| *g == k)).map_or(0, |i| i + 1);
            if let Some(i) = crate::ui::kit::tabs::choice(ui, "Kind", &options, &["Shows every kind the field can hold", "Shows the tags of this kind only"], "pick-kind", selected, width) {
                open.kind = i.checked_sub(1).map(|i| all[i]);
                open.cursor = None;
                open.clear = false;
            }
        }
        let (down, up) = d.arrows();
        let mut keys = SearchKeys {
            changed: d.search("pick-search", "Find a tag", &mut open.query),
            up,
            down,
            enter: false,
        };
        let list = tags(doc, groups, open.kind, &open.query);
        st.listed = list.iter().map(|t| t.name.clone()).collect();
        if opening {
            open.cursor = list.iter().position(|t| t.id.0 == current);
        }
        keys.step(&mut open.cursor, list.len());
        if keys.changed || open.cursor.is_some() {
            open.clear = false;
        }
        // A recent tag changes the selection just like a result row.
        let others: Vec<TagId> = st.recent.iter().copied().filter(|id| *id != open.tag).collect();
        let recents = if open.query.is_empty() {
            recent(doc, &others, groups, open.kind)
        } else {
            Vec::new()
        };
        if !recents.is_empty() {
            crate::ui::kit::bar::action_group(ui, |row| {
                row.item(ui.calc_text_size("Recent")[0], |ui| {
                    ui.align_text_to_frame_padding();
                    words::caption_label(ui, "Recent");
                });
                for (i, t) in recents.iter().enumerate() {
                    let leaf = t.name.rsplit(['\\', '/']).next().unwrap_or(&t.name);
                    let glyph = theme::type_glyph::tag(t.group);
                    let w = crate::ui::kit::button::filter_chip_width(ui, Some(glyph.0), leaf);
                    let on = open.cursor.is_some_and(|at| list[at].id == t.id);
                    if row.item(w, |ui| {
                        tips::told(ui, crate::ui::kit::button::filter_chip(ui, Some(glyph), leaf, &format!("pick-recent-{i}"), on), "Selects this recent tag")
                    }) {
                        open.cursor = list.iter().position(|item| item.id == t.id);
                        open.clear = false;
                        keys.changed = true;
                    }
                    preview::offer(ui, &::tags::repo::TagKey::new(t.group, &t.name), "Click to preview this tag");
                }
            });
        }
        let height = size::dialog_row();
        let pointed = std::cell::Cell::new(None::<&TagEntry>);
        let rows = (list.len() + 1).max(4);
        d.preview_named("##pick-full-path", d.list_height(rows), |_| {
            keys.changed |= opening;
            d.list("##pick-list", rows, false, || {
                keys.reveal(ui, open.cursor, 1);
                if d.pick(Row::from_label("No tag##pick-none").does("Clears the reference when you choose Use it"), open.clear) {
                    open.cursor = None;
                    open.clear = true;
                }
                if list.is_empty() {
                    words::muted(ui, "No matching tags");
                }
                // One name column: a weapon's glyph widens every row.
                let glyphs = list.iter().any(|t| t.group.0 == *b"weap");
                for i in ListClipper::new(list.len()).items_height(height).begin(ui).iter() {
                    let t = list[i];
                    let leaf = crate::app::tag_tree::leaf(&t.name);
                    let label = format!("{leaf}##{}##pick-t{i}", t.name);
                    let kind = row::kind_name(doc, t.group);
                    let mark = crate::ui::kit::weapon_mark::of(&::tags::defs::fourcc_text(t.group), &t.name)
                        .or(glyphs.then_some(crate::ui::kit::weapon_mark::Mark::Icon));
                    let item = Row::from_label(&label).icon(crate::ui::tags::class::icon(t.group)).mark_in(mark, crate::ui::kit::weapon_mark::NARROW)
                        .note(&kind).does("Click to preview or double-click to use this tag");
                    if d.pick(item, open.cursor == Some(i)) {
                        open.cursor = Some(i);
                        open.clear = false;
                    }
                    if ui.is_item_hovered() {
                        pointed.set(Some(t));
                        preview::offer(ui, &::tags::repo::TagKey::new(t.group, &t.name), "Double-click to use this tag");
                    } else if open.cursor == Some(i) {
                        // The picture loads after a short delay. Keep offering
                        // the selected row while the keyboard cursor rests.
                        preview::offer_keyboard(ui, &::tags::repo::TagKey::new(t.group, &t.name), "Return uses this tag");
                    }
                }
            });
            pointed.set(pointed.get().or_else(|| open.cursor.map(|i| list[i])));
        }, |_| {
            if let Some(t) = pointed.get() {
                words::wrapped(ui, &t.name);
                words::muted(ui, row::kind_name(doc, t.group));
            } else {
                words::muted(ui, "Choose a tag to preview it");
            }
        });
        d.note(if open.clear { "Use it clears this reference".into() } else {
            let found = words::thousands(list.len());
            if open.query.is_empty() { format!("{found} tags") } else { format!("{found} matching tags") }
        });
        list
    });
    // **Open**: the highlighted tag, else the one the field holds, in a
    // tab beside; the reference is left as it is.
    let target = open.cursor.and_then(|i| list.get(i)).map(|t| t.id)
        .or_else(|| doc.tag(TagId(current)).map(|t| t.id));
    let beside = Button::new("pick-open", "Open in tab", "Opens the highlighted tag beside this one without changing the field")
        .off(target.is_none().then_some("Highlight a tag to open it"));
    let off = (open.cursor.is_none() && !open.clear).then_some("Choose a tag or No tag");
    let apply = Button::new("pick-use", "Use it", "Sets this reference to the selected value").tone(Tone::Primary).off(off);
    let cancel = Button::new("pick-cancel", "Cancel", "Leaves the reference unchanged");
    let answer = d.buttons(&[(Foot::Other, beside), (Foot::Does, apply), (Foot::Leaves, cancel)]);
    if answer == Some(Foot::Other) && let Some(id) = target {
        actions.push(Action::OpenTagBeside(id));
    }
    if answer != Some(Foot::Does) {
        return answer.is_some();
    }
    if let Some(t) = open.cursor.and_then(|i| list.get(i)) {
        if t.id.0 != current
            && let Some(from) = open.from.clone()
        {
            actions.push(Action::Drop { payload: Payload::Link(from), target: Target::LocalTag(t.id) });
        }
    } else if open.clear {
        let mut bytes = if tagref { group.to_le_bytes().to_vec() } else { Vec::new() };
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        pick(open, bytes, actions);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests;
