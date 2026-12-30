//! The anchored list on an empty tag field.
use std::collections::{HashMap, HashSet};

use dear_imgui_rs::{ChildFlags, Key, ListClipper, Ui, WindowFlags};
use map::{FourCC, TagId};
use tags::repo::TagKey;

use super::{Open, PanelState, SearchKeys, TagDoc, TagEntry, preview, row};
use crate::app::graph::LinkPeers;
use crate::app::interact::{Payload, Target};
use crate::app::Action;
use crate::ui::kit::field::Search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pane::window;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{weapon_mark, words};

const POPUP: &str = "##link-field-picker";
const WIDTH: f32 = 440.0;
/// The list of kinds at the left of it, for a field that takes several, and
/// the least rows it has room for.
const KINDS: f32 = 176.0;
const KIND_ROWS: f32 = 14.0;
const LIKELY_ROW: f32 = 38.0;
const SHORT_ROW: f32 = 20.0;
const LIKELY: usize = 5;
const RECENT: usize = 4;
const ALL_VISIBLE: usize = 6;

#[derive(Clone, Debug, Default)]
pub(super) struct State {
    more: bool,
    new_groups: Option<Vec<FourCC>>,
    selected: Option<Selected>,
    /// The person moved the choice with the arrow keys. Until then it is the
    /// first tag of the list, whatever the background work puts there.
    moved: bool,
    /// A kind was just pressed: typing goes on in the search box and the list
    /// beside it starts at its top.
    pressed: bool,
    pub(super) text: Option<crate::app::localized_strings::PickerTextJob>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selected {
    Tag(TagId),
    More,
    New,
    Empty,
    Library,
}

pub(crate) struct Likely<'d, 'k> {
    pub key: &'k TagKey,
    pub tag: Option<&'d TagEntry>,
    pub uses: usize,
}

/// Likely links include peers from other levels, with the local tag only
/// when it is available to this field. Recent contains usable targets.
pub(crate) fn link_choices<'d, 'k>(
    candidates: &[&'d TagEntry],
    likely: &'k [(TagKey, usize)],
    recent: &[TagKey],
    allow_external: impl Fn(&TagKey) -> bool,
) -> (Vec<Likely<'d, 'k>>, Vec<&'d TagEntry>) {
    if likely.is_empty() && recent.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let entries: HashMap<_, _> = candidates.iter().map(|t| ((t.group, t.name.as_str()), *t)).collect();
    let mut seen = HashSet::new();
    let likely = likely.iter().filter_map(|(key, uses)| {
        let tag = entries.get(&(key.group, key.path.as_str())).copied();
        if let Some(tag) = tag {
            seen.insert(tag.id);
        } else if !allow_external(key) {
            return None;
        }
        Some(Likely { tag, key, uses: *uses })
    }).collect();
    let recent = recent.iter().filter_map(|key| {
        let tag = entries.get(&(key.group, key.path.as_str()))?;
        seen.insert(tag.id).then_some(*tag)
    }).take(RECENT).collect();
    (likely, recent)
}

/// The rest of the list by kind, for a field that takes several: the kinds
/// of what is suggested first, the most used of them on top, then the others
/// as they come. Each kind is one run of the list; the lengths of the runs.
pub(super) fn by_kind(rest: &mut [&TagEntry], suggested: impl IntoIterator<Item = FourCC>) -> Vec<(FourCC, usize)> {
    let mut order: Vec<FourCC> = Vec::new();
    for group in suggested.into_iter().chain(rest.iter().map(|tag| tag.group)) {
        if !order.contains(&group) {
            order.push(group);
        }
    }
    let place: HashMap<FourCC, usize> = order.iter().enumerate().map(|(i, group)| (*group, i)).collect();
    rest.sort_by_key(|tag| place.get(&tag.group).copied());
    order.into_iter().filter_map(|group| {
        let many = rest.iter().filter(|tag| tag.group == group).count();
        (many > 0).then_some((group, many))
    }).collect()
}

/// The kinds of `tags` and how many there are of each: the suggested first,
/// the others by name.
pub(super) fn kind_rows(tags: &[&TagEntry], suggested: &[FourCC], name: impl Fn(FourCC) -> String) -> Vec<(FourCC, String, usize)> {
    let mut many: HashMap<FourCC, usize> = HashMap::new();
    for tag in tags {
        *many.entry(tag.group).or_default() += 1;
    }
    let mut rows: Vec<_> = many.into_iter().map(|(group, many)| (group, name(group), many)).collect();
    let place = |group: &FourCC| suggested.iter().position(|g| g == group).unwrap_or(usize::MAX);
    rows.sort_by_cached_key(|(group, name, _)| (place(group), name.to_lowercase(), group.0));
    rows
}

/// The kinds to press, one of which the list beside it is kept to.
fn kind_list(ui: &Ui, area: Area, rows: &[(FourCC, String, usize)], kept: Option<FourCC>) -> Option<Option<FourCC>> {
    let mut pressed = None;
    area.draw(ui, |area| window::scroll(ui, "##link-kinds", area.size(), WindowFlags::NO_NAV_INPUTS, ChildFlags::NONE, "The picker owns its arrow keys", || {
        let whole = words::thousands(rows.iter().map(|row| row.2).sum());
        if Row::new("link-kind-all", "All kinds").icon(Icon::Label).note(&whole).pitch(SHORT_ROW)
            .selected(kept.is_none(), true).does("Lists the tags of every kind").show(ui).clicked {
            pressed = Some(None);
        }
        for (group, name, many) in rows {
            let id = format!("link-kind-{}", tags::defs::fourcc_text(*group).trim_end());
            if Row::new(&id, name).icon(crate::ui::tags::class::icon(*group)).note(&words::thousands(*many)).pitch(SHORT_ROW)
                .selected(kept == Some(*group), true).does("Lists the tags of this kind alone").show(ui).clicked {
                pressed = Some(Some(*group));
            }
        }
    }));
    pressed
}

pub(crate) const EXTERNAL: &str = "Bring this tag into the level to link it";

pub(crate) fn external_match(doc: &TagDoc, groups: &[FourCC], kind: Option<FourCC>, query: &str, key: &TagKey) -> bool {
    if kind.is_some_and(|group| group != key.group) || !doc.fits(key.group, groups) {
        return false;
    }
    query.is_empty() || super::hit(&format!("{}:{} {}", key.group, key.path, row::kind_name(doc, key.group)), query)
}

#[derive(Clone, Copy)]
enum Choice<'a> {
    Link(&'a TagEntry),
    More,
    New,
    Empty,
    Library,
}

fn row_at(
    ui: &Ui, doc: &TagDoc, tag: &TagEntry, count: Option<usize>, selected: bool,
    st: &mut PanelState, right: bool, words: Option<&str>,
) -> bool {
    let name = crate::app::tag_tree::leaf(&tag.name);
    let id = format!("link-choice-{}", tag.id.0);
    let icon = crate::ui::tags::class::icon(tag.group);
    let sound = matches!(&tag.group.0, b"snd!" | b"lsnd");
    let folder = tag.name.rsplit_once('\\').map_or("", |(folder, _)| folder);
    let note = count.map(|n| if n == 1 { "1 tag uses it here".into() } else { format!("{n} tags use it here") });
    let mark = weapon_mark::of(&tags::defs::fourcc_text(tag.group), &tag.name);
    let mut row = Row::new(&id, name).icon(icon).mark(mark).selected(selected, true).does("Links this tag");
    if let Some(note) = &note {
        row = row.note(note).subtitle(words.unwrap_or(folder)).pitch(LIKELY_ROW);
    } else {
        row = row.note(folder).pitch(SHORT_ROW);
    }
    if sound {
        row = row.trail(Icon::Play, "Play", "Plays the sound. Right plays the selected sound.");
    }
    let hit = row.show(ui);
    let key = TagKey::new(tag.group, &tag.name);
    let kind = row::kind_name(doc, tag.group);
    preview::offer(ui, &key, words.unwrap_or(&kind));
    if selected {
        preview::offer_keyboard(ui, &key, "Return links this tag");
    }
    if sound && (hit.trail || selected && right) {
        st.play_reference = Some(tag.id);
    }
    hit.clicked
}

fn external_row(ui: &Ui, likely: &Likely<'_, '_>, selected: bool) {
    let key = likely.key;
    let name = crate::app::tag_tree::leaf(&key.path);
    let id = format!("other-level-{}", key);
    let note = if likely.uses == 1 { "1 tag uses it here".into() } else { format!("{} tags use it here", likely.uses) };
    Row::new(&id, name).icon(crate::ui::tags::class::icon(key.group))
        .note(&note).subtitle(EXTERNAL).pitch(LIKELY_ROW).off(Some(EXTERNAL)).selected(selected, true).show(ui);
    preview::offer(ui, key, EXTERNAL);
    if selected {
        preview::offer_keyboard(ui, key, EXTERNAL);
    }
}

fn new_groups(doc: &TagDoc, groups: &[FourCC]) -> Vec<FourCC> {
    #[cfg(feature = "native")]
    {
        crate::app::assets::NewTagScope::Repository.groups()
            .filter(|&g| doc.fits(g, groups))
            .collect()
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = (doc, groups);
        Vec::new()
    }
}

/// True when the popup closes. Typing, Escape and choosing a footer
/// action never write any value into the reference.
pub(super) fn draw(
    ui: &Ui, doc: &TagDoc, open: &mut Open, anchor: Rect, st: &mut PanelState,
    actions: &mut Vec<Action>, opening: bool,
) -> bool {
    use tags::registry::Kind;

    let takes: &[FourCC] = match &open.field.kind {
        Kind::TagRef { groups } | Kind::Datum { groups } => groups,
        _ => return true,
    };
    // The kind that was pressed stands for all the field takes.
    let kept = open.kind;
    let groups = kept.as_ref().map_or(takes, std::slice::from_ref);
    let several = super::kinds(doc, takes).len() > 1;
    if opening {
        ui.open_popup(POPUP);
        crate::ui::kit::keys::take();
    }
    let Some(_popup) = menu::field_popup(ui, POPUP, anchor, if several { WIDTH + KINDS } else { WIDTH }) else {
        if opening {
            open.opening = true;
        }
        return !opening;
    };
    let escape = ui.is_key_pressed_with_repeat(Key::Escape, false);
    if escape {
        ui.close_current_popup();
        crate::ui::interact::consume_escape();
        return true;
    }

    let kind = super::super::reference::group_words(doc, groups);
    let text = open.links.text.as_ref().and_then(|job| job.get());
    let available_text = text.and_then(|result| result.as_ref().ok());
    let hint = if groups == [FourCC(*b"unic")] && available_text.is_some() {
        "Find a text list by name or by its words".to_owned()
    } else if groups.len() == 1 {
        format!("Find a {kind}")
    } else {
        "Find a tag".into()
    };
    let wide = ui.content_region_avail()[0];
    let pressed = std::mem::take(&mut open.links.pressed);
    let (changed, _) = Search::new("pick-link-search", &hint, wide)
        .input(ui, &mut open.query, &mut false, opening || pressed, dear_imgui_rs::InputTextFlags::empty());
    let every = super::tags_for(doc, Some(open.tag), takes, None, &open.query, available_text);
    let all: Vec<_> = every.iter().copied().filter(|tag| kept.is_none_or(|kind| tag.group == kind)).collect();
    st.listed = all.iter().map(|tag| tag.name.clone()).collect();
    let (raw, pending): (&[_], Option<&str>) = match &open.peers {
        LinkPeers::Reading => {
            crate::perf::keep_drawing("reading likely links");
            (&[], Some("Reading likely links"))
        }
        LinkPeers::Unavailable(why) => (&[], Some(why)),
        LinkPeers::Ready(likely) => (likely, None),
    };
    let (likely, recent) = link_choices(&all, raw, &st.recent_links, |key| external_match(doc, groups, None, &open.query, key));
    let n_likely = if open.links.more { likely.len() } else { likely.len().min(LIKELY) };
    let hidden = likely.len() - n_likely;
    let mut shown: HashSet<_> = likely[..n_likely].iter().filter_map(|entry| entry.tag.map(|tag| tag.id)).collect();
    shown.extend(recent.iter().map(|tag| tag.id));
    let mut rest: Vec<_> = all.iter().copied().filter(|tag| !shown.contains(&tag.id)).collect();
    // A field of one kind has one list. A search keeps its best hits on top,
    // whatever their kind.
    let runs = if groups.len() == 1 || !open.query.is_empty() {
        Vec::new()
    } else {
        by_kind(&mut rest, likely.iter().map(|peer| peer.key.group).chain(recent.iter().map(|tag| tag.group)))
    };
    let kept_title = kept.map(|kind| row::kind_name(doc, kind));
    let all_title = match groups {
        _ if kept_title.is_some() => kept_title.as_deref().unwrap_or_default(),
        [g] if &g.0 == b"unic" => "All text lists",
        [g] if &g.0 == b"hmt " => "All message lists",
        [g] if &g.0 == b"snd!" => "All sounds",
        [g] if &g.0 == b"lsnd" => "All looping sounds",
        _ => "All tags",
    };
    let more = hidden > 0;
    let first_recent = n_likely + usize::from(more);
    let first_all = first_recent + recent.len();
    let first_footer = first_all + rest.len();
    let selectable = |i: usize| {
        if i < n_likely {
            likely[i].tag.map(|tag| Selected::Tag(tag.id))
        } else if i < first_recent {
            Some(Selected::More)
        } else if i < first_all {
            Some(Selected::Tag(recent[i - first_recent].id))
        } else if i < first_footer {
            Some(Selected::Tag(rest[i - first_all].id))
        } else {
            [Selected::New, Selected::Empty, Selected::Library].get(i - first_footer).copied()
        }
    };
    let mut choice = None;
    let ask = |key| !opening && ui.is_key_pressed_with_repeat(key, false);
    let keys = SearchKeys {
        changed: changed && first_footer > 0,
        up: ask(Key::UpArrow),
        down: ask(Key::DownArrow),
        enter: ask(Key::Enter) || ask(Key::KeypadEnter),
    };
    if changed || opening {
        open.links.moved = false;
    }
    if !open.links.moved {
        open.cursor = (0..first_footer).find(|&i| selectable(i).is_some());
    } else {
        open.cursor = open.links.selected.and_then(|selected| {
            (0..first_footer + 3).find(|&i| selectable(i) == Some(selected))
        });
    }
    // Arrow keys skip suggestions which need to be brought into the level.
    // Keep a tag selected by identity while the background list arrives.
    if keys.down || keys.up {
        open.links.moved = true;
        open.cursor = if keys.down {
            (open.cursor.map_or(0, |i| i + 1)..first_footer + 3).find(|&i| selectable(i).is_some()).or(open.cursor)
        } else {
            (0..open.cursor.unwrap_or(first_footer + 3)).rev().find(|&i| selectable(i).is_some()).or(open.cursor)
        };
    }
    open.links.selected = open.cursor.and_then(selectable);
    let enter = open.cursor.filter(|_| keys.enter);
    let right = ask(Key::RightArrow);
    let picked = |n| open.cursor == Some(n);
    let heading = size::MENU_ROW;
    let text_status = match text {
        Some(Err(why)) => Some(format!("Text search unavailable: {why}")),
        None if open.links.text.is_some() => {
            crate::perf::keep_drawing("reading text lists");
            Some("Reading the text lists".to_owned())
        }
        _ => None,
    };
    let h = n_likely.min(LIKELY) as f32 * LIKELY_ROW
        + (recent.len() + rest.len().clamp(1, ALL_VISIBLE) + usize::from(more)
            + usize::from(pending.is_some()) + usize::from(text_status.is_some())) as f32 * SHORT_ROW
        + heading * (1 + usize::from(n_likely > 0) + usize::from(!recent.is_empty())) as f32;
    let h = if several { h.max(KIND_ROWS * SHORT_ROW) } else { h };
    let mut place = Area::here(ui, [wide, h]);
    if several {
        let mut suggested: Vec<FourCC> = Vec::new();
        for group in raw.iter().map(|(key, _)| key.group).chain(st.recent_links.iter().map(|key| key.group)) {
            if !suggested.contains(&group) {
                suggested.push(group);
            }
        }
        let mut rows = kind_rows(&every, &suggested, |group| row::kind_name(doc, group));
        // The kind that was pressed stays to be seen, with none by these words.
        if let Some(group) = kept.filter(|kept| rows.iter().all(|(group, ..)| group != kept)) {
            rows.insert(0, (group, row::kind_name(doc, group), 0));
        }
        let parts = place.columns(&[Len::Is(KINDS), Len::REST], space::word());
        if let Some(kind) = kind_list(ui, parts[0], &rows, kept) {
            open.kind = kind;
            open.links.moved = false;
            open.links.pressed = true;
        }
        place = parts[1];
    }
    place.draw(ui, |place| window::scroll(ui, "##link-candidates", place.size(), WindowFlags::NO_NAV_INPUTS, ChildFlags::NONE, "The picker owns its arrow keys", || {
        if pressed {
            ui.set_scroll_y(0.0);
        }
        if let Some(note) = pending {
            words::muted(ui, note);
        }
        if let Some(note) = &text_status {
            words::muted(ui, note);
        }
        let samples = |tag: &TagEntry| available_text.and_then(|text| text.get(&tag.id))
            .map(|lines| lines.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(" · "))
            .filter(|line| !line.is_empty());
        if n_likely > 0 {
            menu::group(ui, "Likely");
        }
        for (i, peer) in likely[..n_likely].iter().enumerate() {
            if let Some(tag) = peer.tag {
                if row_at(ui, doc, tag, Some(peer.uses), picked(i), st, right, samples(tag).as_deref()) || enter == Some(i) {
                    choice = Some(Choice::Link(tag));
                }
            } else {
                external_row(ui, peer, picked(i));
            }
            if picked(i) && (keys.up || keys.down) {
                ui.set_scroll_here_y(0.5);
            }
        }
        if more {
            let words = format!("Show {hidden} more likely links");
            let hit = Row::new("link-more", &words).link().pitch(SHORT_ROW)
                .selected(picked(n_likely), true).does("Shows the other tags used in this field").show(ui);
            if hit.clicked || enter == Some(n_likely) {
                choice = Some(Choice::More);
            }
        }
        if !recent.is_empty() {
            menu::group(ui, "Recent");
        }
        for (i, &tag) in recent.iter().enumerate() {
            let i = first_recent + i;
            if row_at(ui, doc, tag, None, picked(i), st, right, samples(tag).as_deref()) || enter == Some(i) {
                choice = Some(Choice::Link(tag));
            }
            if picked(i) && (keys.up || keys.down) {
                ui.set_scroll_here_y(0.5);
            }
        }
        if runs.is_empty() {
            menu::group(ui, &format!("{all_title}  {}", words::thousands(all.len())));
        }
        if all.is_empty() {
            words::muted(ui, "No matching tags in this level");
        }
        let one = [(None, rest.len())];
        let several: Vec<_> = runs.iter().map(|&(group, many)| (Some(group), many)).collect();
        let mut from = 0;
        for &(group, many) in if several.is_empty() { &one[..] } else { &several } {
            if let Some(group) = group {
                menu::group(ui, &format!("{}  {}", row::kind_name(doc, group), words::thousands(many)));
            }
            let mut clipper = ListClipper::new(many).items_height(SHORT_ROW).begin(ui);
            if (keys.changed || keys.up || keys.down)
                && let Some(i) = open.cursor.and_then(|i| i.checked_sub(first_all + from)).filter(|&i| i < many)
            {
                clipper.include_item_by_index(i);
            }
            for i in clipper.iter() {
                let tag = rest[from + i];
                let i = from + i + first_all;
                if row_at(ui, doc, tag, None, picked(i), st, right, samples(tag).as_deref()) || enter == Some(i) {
                    choice = Some(Choice::Link(tag));
                }
                if picked(i) && (keys.changed || keys.up || keys.down) {
                    ui.set_scroll_here_y(0.5);
                }
            }
            from += many;
        }
    }));
    let groups_to_make: Vec<FourCC> = open.links.new_groups.get_or_insert_with(|| new_groups(doc, takes))
        .iter().copied().filter(|&group| kept.is_none_or(|kind| kind == group)).collect();
    let sound = cfg!(feature = "native") && groups == [FourCC(*b"snd!")];
    let picture = cfg!(feature = "native") && groups == [FourCC(*b"bitm")];
    let title = if groups.len() == 1 { format!("New {kind}…") } else { "New tag…".into() };
    let new_off = if !cfg!(feature = "native") {
        Some("New from a link field is available in desktop ick")
    } else {
        (groups_to_make.is_empty() && !sound && !picture).then_some("New tag has no blank tag of this kind. Import or make one in its editor.")
    };
    let library_off = (!cfg!(feature = "native")).then_some("Search the Library from its pane");
    menu::rule(ui);
    for (i, (button, action)) in [
        (MenuRow::new("link-new", &title).icon(Icon::Add).does("Creates a tag of a kind this field takes").off(new_off), Choice::New),
        (MenuRow::new("link-empty", "Leave empty").icon(Icon::Close).note("as it is now").does("Closes the picker and keeps the field empty"), Choice::Empty),
        (MenuRow::new("link-library", "Find in the Library").icon(Icon::Search).does("Searches the Library for these words").off(library_off), Choice::Library),
    ].into_iter().enumerate() {
        let i = first_footer + i;
        let enabled = match action {
            Choice::New => new_off.is_none(),
            Choice::Library => library_off.is_none(),
            _ => true,
        };
        if button.radio(picked(i)).show(ui) || enabled && enter == Some(i) {
            choice = Some(action);
        }
    }
    match choice {
        Some(Choice::Link(tag)) => {
            if let Some(from) = open.from.clone() {
                actions.push(Action::Drop { payload: Payload::Link(from), target: Target::LocalTag(tag.id) });
            }
        }
        Some(Choice::New) => {
            #[cfg(feature = "native")]
            if sound {
                actions.push(Action::Mix(crate::app::mixes::MixAction::New));
            } else if picture {
                use crate::app::shell::{Dest, LinkPage};
                actions.push(Action::Go(Dest::Key(LinkPage::NewPicture.key().into())));
            } else {
                st.link_new = Some(groups_to_make);
            }
        }
        Some(Choice::Library) => {
            let query = if groups.len() == 1 {
                format!("{}: {}", tags::defs::fourcc_text(groups[0]).trim_end(), open.query)
            } else {
                open.query.clone()
            };
            st.link_search = Some(query);
        }
        Some(Choice::Empty) => {}
        Some(Choice::More) => {
            open.links.more = true;
            return false;
        }
        None => return false,
    }
    ui.close_current_popup();
    true
}
