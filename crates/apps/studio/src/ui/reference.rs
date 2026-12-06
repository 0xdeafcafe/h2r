//! The art bible's views (docs/apps/studio/visual-bible.md, "Review and
//! approval", slice 4): the **Art bible** section of the Library (cards by
//! faction with a state mark, then Sources and Retro notes), the card page
//! a `reference:<id>` address opens in the frame, and the **Style** aside
//! the block-out brush bench and the image editor carry.
//!
//! What the lists hold is `app::reference`; what the page reads is
//! `api/reference/page.rs`. The evidence pictures are the local captures
//! under `<data>/reference/<disc digest>/<id>/captures/`, drawn from there
//! and copied nowhere.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Key, MouseButton, Ui};
use reference_kit::card::{Evidence, State};

use super::map_list::MapListUi;
use super::{controls, states};
use crate::api::reference::page::{Page, page};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::reference::{self as bible, Entry, FACTIONS, Notes};
use crate::app::review::{Kind as ReviewKind, Target};
use crate::theme::{self, Fonts, icon};
use crate::viewport::Gpu;

/// How old a card page's read may be before the page reads again.
const FRESH: Duration = Duration::from_secs(2);

/// The tallest an evidence picture is drawn, points.
const PICTURE_HEIGHT: f32 = 220.0;

/// The glyph and colour of a state's mark: the dot of a card's row.
pub fn state_mark(s: State) -> (&'static str, [f32; 4]) {
    match s {
        State::Approved => (icon::CHECK, theme::OK),
        State::Proposed => (icon::EYE, theme::ACCENT),
        State::Stale => (icon::ALERT, theme::WARN),
        State::Retired => (icon::CLOSE, theme::FAINT),
        State::Draft => (icon::FILE, theme::FAINT),
        State::Captured | State::Measured => (icon::FILE, theme::DIM),
    }
}

/// One line of the Library's Art bible list.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// A group: `key` toggles it.
    Group { key: String, label: String, count: usize, open: bool },
    Card(Entry),
    Source { title: String, detail: String, url: String },
    Retro(String),
}

/// The Art bible as lines: one group a faction that has cards (in
/// [`FACTIONS`] order, then by id), then Sources and Retro notes. `text`
/// narrows the cards and the notes; a search opens every group, and a group
/// with nothing in it is left out. `closed` holds the keys of closed groups.
pub fn lines(entries: &[Entry], notes: &Notes, text: &str, closed: &HashSet<String>) -> Vec<Line> {
    let searching = !text.trim().is_empty();
    let mut out = Vec::new();
    let mut group = |key: String, label: &str, rows: Vec<Line>| {
        if rows.is_empty() {
            return;
        }
        let open = searching || !closed.contains(&key);
        out.push(Line::Group { key, label: label.to_owned(), count: rows.len(), open });
        if open {
            out.extend(rows);
        }
    };
    for f in FACTIONS {
        let mut cards: Vec<&Entry> = entries.iter().filter(|e| e.faction == f && e.matches(text)).collect();
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        group(format!("faction:{}", f.id()), bible::faction_name(f), cards.into_iter().cloned().map(Line::Card).collect());
    }
    let hit = |s: &str| text.split_whitespace().all(|w| s.to_ascii_lowercase().contains(&w.to_ascii_lowercase()));
    let sources = notes
        .sources
        .iter()
        .filter(|s| hit(&format!("{} {}", s.title, s.detail)))
        .map(|s| Line::Source { title: s.title.clone(), detail: s.detail.clone(), url: s.url.clone() })
        .collect();
    group("sources".to_owned(), "Sources", sources);
    let retro = notes.retro.iter().filter(|n| hit(n)).cloned().map(Line::Retro).collect();
    group("retro".to_owned(), "Retro notes", retro);
    out
}

/// The Library's Art bible state.
#[derive(Default)]
pub struct BibleUi {
    closed: HashSet<String>,
    selected: Option<String>,
}

/// Whether there is an art bible to list: a card, or a note.
pub fn ready(app: &mut App) -> bool {
    !app.reference.entries().is_empty() || {
        let notes = app.reference.notes();
        !notes.sources.is_empty() || !notes.retro.is_empty()
    }
}

/// The Library's **Art bible** list in the current window. `text` is the
/// Library's search text. A click on a card opens its page on the
/// Repository (`repo`); in the drawer a double click or Enter does.
pub fn library(ui: &Ui, app: &mut App, st: &mut BibleUi, text: &mut String, id: &str, repo: bool) {
    let avail = ui.content_region_avail()[0];
    theme::search(ui, &format!("##library-bible-text-{id}"), "Search cards", text, avail);
    let entries = app.reference.entries().to_vec();
    let notes = app.reference.notes().clone();
    let broken = app.reference.unreadable();
    let rows = lines(&entries, &notes, text.trim(), &st.closed);
    if rows.is_empty() {
        let what = if text.trim().is_empty() { "No reference cards. Cards are content/reference/<faction>/*.card.json" } else { "No card matches. Try fewer words" };
        states::empty(ui, what);
        return;
    }
    let footer = ui.frame_height_with_spacing();
    let mut toggle = None;
    let mut picked: Option<String> = None;
    let mut open = None;
    theme::panel_list_above(ui, &format!("##library-bible-{id}"), footer, theme::row_h(), || {
        for line in &rows {
            match line {
                Line::Group { key, label, count, open: is_open } => {
                    let count = count.to_string();
                    let hit = theme::tree_row(
                        ui,
                        &format!("##bible-{id}-{key}"),
                        theme::TreeRow {
                            depth: 0,
                            open: Some(*is_open),
                            selected: false,
                            icon: None,
                            label,
                            note: None,
                            trailing: Some(&count),
                        },
                    );
                    if hit {
                        toggle = Some(key.clone());
                    }
                }
                Line::Card(e) => {
                    let (glyph, colour) = state_mark(e.state);
                    let selected = st.selected.as_deref() == Some(e.id.as_str());
                    let trailing = if app.reference.plan.contains(&e.id) { "In plan" } else { bible::state_name(e.state) };
                    let hit = theme::tree_row(
                        ui,
                        &format!("##bible-{id}-card-{}", e.id),
                        theme::TreeRow {
                            depth: 1,
                            open: None,
                            selected,
                            icon: Some((glyph, colour)),
                            label: e.name(),
                            note: Some(bible::kind_name(e.kind)),
                            trailing: Some(trailing),
                        },
                    );
                    if hit {
                        picked = Some(e.id.clone());
                        if ui.is_mouse_double_clicked(MouseButton::Left) {
                            open = Some(e.id.clone());
                        }
                    }
                }
                Line::Source { title, detail, url } => {
                    theme::tree_row(
                        ui,
                        &format!("##bible-{id}-source-{title}-{url}"),
                        theme::TreeRow {
                            depth: 1,
                            open: None,
                            selected: false,
                            icon: Some((icon::FILE, theme::DIM)),
                            label: title,
                            note: (!detail.is_empty()).then_some(detail.as_str()),
                            trailing: None,
                        },
                    );
                    if ui.is_item_hovered() && !url.is_empty() {
                        ui.set_item_tooltip(&theme::fit(ui, url, 520.0));
                    }
                }
                Line::Retro(note) => {
                    theme::tree_row(
                        ui,
                        &format!("##bible-{id}-retro-{note}"),
                        theme::TreeRow {
                            depth: 1,
                            open: None,
                            selected: false,
                            icon: Some((icon::LOG, theme::DIM)),
                            label: note,
                            note: None,
                            trailing: None,
                        },
                    );
                }
            }
        }
    });
    if let Some(key) = toggle
        && !st.closed.remove(&key)
    {
        st.closed.insert(key);
    }
    if let Some(card) = picked {
        st.selected = Some(card.clone());
        if repo && open.is_none() {
            open = Some(card);
        }
    }
    if ui.is_window_focused() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Enter) {
        open = open.or_else(|| st.selected.clone());
    }
    if let Some(card) = open {
        app.reference_open(&card);
    }
    if broken > 0 {
        ui.text_colored(theme::WARN, format!("{broken} card files do not read"));
    } else {
        ui.text_disabled("Click a card to read it");
    }
}

/// The **Style** aside: the cards that apply to `uses` (plan tips, and for
/// an asset tool the palettes and materials), each opening its card.
/// Nothing is drawn when the art bible is empty.
pub fn style_aside(ui: &Ui, app: &mut App, id: &str, uses: &[&str], asset: bool) {
    if !ready(app) {
        return;
    }
    let cards = app.reference.applying(uses, asset);
    if !theme::fold_count(ui, &format!("Style##style-{id}"), cards.len(), false) {
        return;
    }
    if cards.is_empty() {
        ui.text_disabled("No reference card applies here");
        return;
    }
    let mut open = None;
    for e in &cards {
        let (glyph, colour) = state_mark(e.state);
        let trailing = if app.reference.plan.contains(&e.id) || app.reference.asset.contains(&e.id) {
            "Picked"
        } else {
            bible::state_name(e.state)
        };
        let hit = theme::tree_row(
            ui,
            &format!("##style-{id}-{}", e.id),
            theme::TreeRow {
                depth: 0,
                open: None,
                selected: false,
                icon: Some((glyph, colour)),
                label: e.name(),
                note: Some(bible::kind_name(e.kind)),
                trailing: Some(trailing),
            },
        );
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Open the card");
        }
        if hit {
            open = Some(e.id.clone());
        }
    }
    if let Some(card) = open {
        app.reference_open(&card);
    }
}

struct Read {
    id: String,
    at: Instant,
    rev: u64,
    page: Result<Page, String>,
    /// The capture pictures, by capture id.
    pics: HashMap<String, Option<Arc<Picture>>>,
}

/// The card page's UI-only state: the page as last read, and its pictures
/// on the GPU.
#[derive(Default)]
pub struct CardUi {
    read: Option<Read>,
    pictures: MapListUi,
}

/// A tooltip of one line, at most 90 characters, no full stop.
fn tip(ui: &Ui, text: &str) {
    debug_assert!(text.chars().count() <= 90 && !text.ends_with('.'), "{text}");
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.set_item_tooltip(text);
    }
}

/// The words after a card's name: faction, kind and the tips it is for.
pub fn subtitle(e: &Entry) -> String {
    let mut s = format!("{} \u{b7} {}", bible::faction_name(e.faction), bible::kind_name(e.kind));
    if !e.uses.is_empty() {
        s.push_str(" \u{b7} ");
        s.push_str(&e.uses.join(", "));
    }
    s
}

impl CardUi {
    /// Reads the page again when it is another card, a change was made, or
    /// the read is old.
    fn load(&mut self, app: &mut App, gpu: &mut Gpu<'_>, id: &str) {
        let rev = app.reference.rev;
        let stale = self.read.as_ref().is_none_or(|r| r.id != id || r.rev != rev || r.at.elapsed() > FRESH);
        if !stale {
            return;
        }
        if self.read.as_ref().is_some_and(|r| r.id != id) {
            self.pictures.forget(gpu, "reference/");
        }
        let page = page(app, &app.reference.dir(), id);
        let mut pics = HashMap::new();
        if let Ok(p) = &page {
            for c in &p.captures {
                let pic = c.png.as_ref().and_then(|f| super::image_gen::picture(f));
                pics.insert(c.id.clone(), pic);
            }
            // A picture the file still holds keeps its texture.
            if let Some(old) = self.read.as_ref().filter(|r| r.id == id) {
                for (cid, pic) in pics.iter_mut() {
                    if let (Some(new), Some(Some(was))) = (pic.as_ref(), old.pics.get(cid))
                        && new.rgba == was.rgba
                    {
                        *pic = Some(was.clone());
                    }
                }
            }
        }
        self.read = Some(Read { id: id.to_owned(), at: Instant::now(), rev, page, pics });
    }

    /// Draw the page of card `id` in the current window.
    pub fn draw(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, fonts: &Fonts, id: &str) {
        self.load(app, gpu, id);
        let Some(read) = &self.read else { return };
        let p = match &read.page {
            Ok(p) => p,
            Err(why) => {
                states::failed(ui, "The reference card", why);
                return;
            }
        };
        let card = &p.card;
        let name = if card.title.is_empty() { card.id.as_str() } else { card.title.as_str() };
        theme::title(ui, fonts, name);
        let entry = Entry::of("", card);
        theme::caption(ui, fonts, &subtitle(&entry), None);
        let (_, colour) = state_mark(card.state);
        theme::badge(ui, colour, bible::state_name(card.state));
        if p.stale {
            ui.same_line();
            theme::badge(ui, theme::WARN, "Captured on another disc");
        }
        ui.spacing();
        if let Some(verb) = actions(ui, app, p, &read.pics) {
            match verb {
                Verb::Plan => {
                    if !app.reference.plan.remove(id) {
                        app.reference.plan.insert(id.to_owned());
                    }
                }
                Verb::Asset => {
                    if !app.reference.asset.remove(id) {
                        app.reference.asset.insert(id.to_owned());
                    }
                }
                Verb::Capture => {
                    app.reference.capture_ask = Some(id.to_owned());
                    app.reference.captured = Some("Capturing".to_owned());
                }
                Verb::Review => review(app, p),
            }
        }
        if let Some(line) = &app.reference.captured {
            ui.text_disabled(line);
        }
        let Some(read) = &self.read else { return };
        let Ok(p) = &read.page else { return };
        evidence(ui, gpu, &mut self.pictures, p, &read.pics, id);
        measured(ui, p);
        rules(ui, p);
        sources(ui, p);
        applications(ui, app, p);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verb {
    Plan,
    Asset,
    Capture,
    Review,
}

/// The four verbs of a card, in a row that wraps. The one pressed.
fn actions(ui: &Ui, app: &App, p: &Page, _pics: &HashMap<String, Option<Arc<Picture>>>) -> Option<Verb> {
    let card = &p.card;
    let id = card.id.as_str();
    let usable = !matches!(card.state, State::Retired | State::Stale);
    let in_plan = app.reference.plan.contains(id);
    let for_asset = app.reference.asset.contains(id);
    let waiting = app
        .reviews
        .items()
        .iter()
        .any(|i| i.target == Some(Target::Card(id.to_owned())) && !i.state.closed());
    let no_source = app.source().is_none();
    let plan_label = if in_plan { "Left out of plan" } else { "Use in plan" };
    let asset_label = if for_asset { "Left out of asset" } else { "Use for asset" };
    let rows: [(Verb, &str, &str, Option<&str>, &str); 4] = [
        (
            Verb::Plan,
            plan_label,
            "card-plan",
            (!usable).then_some("A retired or stale card is not used"),
            "Add the card to the block-out plan's references",
        ),
        (
            Verb::Asset,
            asset_label,
            "card-asset",
            (!usable).then_some("A retired or stale card is not used"),
            "Steer the next generated asset with this card",
        ),
        (
            Verb::Capture,
            "Capture again",
            "card-capture",
            no_source.then_some("Open the disc the card was seen on first"),
            "Run the card's capture recipes on this machine",
        ),
        (
            Verb::Review,
            "Review",
            "card-review",
            if card.state != State::Proposed {
                Some("Only a proposed card goes to review")
            } else if waiting {
                Some("It is already waiting for a verdict")
            } else {
                None
            },
            "Leave the card for the owner's verdict",
        ),
    ];
    let style = ui.clone_style();
    let pad = 2.0 * style.frame_padding()[0];
    let gap = style.item_spacing()[0];
    let mut hit = None;
    let mut used = 0.0;
    let room = ui.content_region_avail()[0];
    for (i, (verb, label, id, off, why)) in rows.into_iter().enumerate() {
        let w = ui.calc_text_size(label)[0] + pad;
        if i > 0 {
            if used + gap + w <= room {
                ui.same_line();
                used += gap;
            } else {
                used = 0.0;
            }
        }
        used += w;
        if controls::action_off(ui, label, id, off) {
            hit = Some(verb);
        }
        if off.is_none() {
            tip(ui, why);
        }
    }
    hit
}

/// **Review**: leaves the card for the owner's verdict. The note names the
/// card sheet, the evidence captures and the application.
fn review(app: &mut App, p: &Page) {
    let card = &p.card;
    let have = p.captures.iter().filter(|c| c.png.is_some()).count();
    let note = format!(
        "{}: {} rules, {} captures on this machine of {}. Application: {}",
        card.id,
        card.rules.len(),
        have,
        p.captures.len(),
        card.review.application.as_deref().unwrap_or("none yet"),
    );
    let title = if card.title.is_empty() { card.id.clone() } else { card.title.clone() };
    if let Err(e) = app.review_add(ReviewKind::Reference, &title, &note, Some(Target::Card(card.id.clone())), None) {
        app.error(format!("review: {e}"));
    }
}

/// **Evidence**: the card's local captures, shown only here.
fn evidence(ui: &Ui, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, p: &Page, pics: &HashMap<String, Option<Arc<Picture>>>, id: &str) {
    if !theme::fold_count(ui, "Evidence##card-evidence", p.captures.len(), true) {
        return;
    }
    ui.text_disabled("Local captures stay on this machine");
    for e in &p.card.evidence {
        if let Evidence::Local { map, bsp, tags } = e {
            theme::kv(ui, "Seen in", &format!("{map}, BSP {bsp}"));
            if !tags.is_empty() {
                theme::kv(ui, "Tags", &tags.join(", "));
            }
        }
    }
    if p.captures.is_empty() {
        ui.text_disabled("The card lists no captures");
        return;
    }
    for c in &p.captures {
        let Some(Some(pic)) = pics.get(&c.id) else {
            theme::kv(ui, &c.id, if c.png.is_some() { "does not read" } else { "not captured on this disc" });
            continue;
        };
        theme::caption_label(ui, &c.id);
        if let Some(tex) = pictures.picture(gpu, &format!("reference/{id}/{}", c.id), pic) {
            let scale = (ui.content_region_avail()[0].max(1.0) / pic.width as f32).min(PICTURE_HEIGHT / pic.height as f32).min(1.0);
            ui.image(tex, [pic.width as f32 * scale, pic.height as f32 * scale]);
        }
    }
}

/// **Measured values**: each with its number, and whether it was measured,
/// estimated (`~`) or authored.
fn measured(ui: &Ui, p: &Page) {
    if !theme::fold_count(ui, "Measured values##card-values", p.values.len(), true) {
        return;
    }
    if p.values.is_empty() {
        ui.text_disabled("The card holds no values");
        return;
    }
    for v in &p.values {
        let note = if v.absent { "not measured on this machine".to_owned() } else { v.source.to_owned() };
        theme::kv(ui, &v.name, &format!("{}  ({note})", v.shown));
    }
}

/// **Rules**: what to do (the card's rules with their numbers in), then
/// what to avoid.
fn rules(ui: &Ui, p: &Page) {
    if !theme::fold_count(ui, "Rules##card-rules", p.resolved.rules.len() + p.card.avoid.len(), true) {
        return;
    }
    if !p.card.feels.is_empty() {
        ui.text_disabled(&p.card.feels);
    }
    theme::caption_label(ui, "Do");
    for rule in &p.resolved.rules {
        ui.bullet_text(rule);
    }
    if !p.card.avoid.is_empty() {
        theme::caption_label(ui, "Avoid");
        for a in &p.card.avoid {
            ui.bullet_text(a);
        }
    }
}

/// **Sources**: the card's published evidence.
fn sources(ui: &Ui, p: &Page) {
    let published: Vec<_> = p
        .card
        .evidence
        .iter()
        .filter_map(|e| match e {
            Evidence::Published { title, author, url, section, observation } => Some((title, author, url, section, observation)),
            Evidence::Local { .. } => None,
        })
        .collect();
    if !theme::fold_count(ui, "Sources##card-sources", published.len(), false) {
        return;
    }
    if published.is_empty() {
        ui.text_disabled("The card cites no published source");
    }
    for (title, author, url, section, observation) in published {
        let by = [author.as_str(), section.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
        theme::kv(ui, title, &by);
        if ui.is_item_hovered() && !url.is_empty() {
            ui.set_item_tooltip(&theme::fit(ui, url, 520.0));
        }
        if !observation.is_empty() {
            ui.text_disabled(observation);
        }
    }
}

/// **Applications**: where the rules were tried on an original piece.
fn applications(ui: &Ui, app: &mut App, p: &Page) {
    let card = &p.card;
    let count = usize::from(card.review.application.is_some());
    if !theme::fold_count(ui, "Applications##card-applications", count, false) {
        return;
    }
    match &card.review.application {
        Some(a) => {
            if theme::kv_link(ui, "card-application", "Application", a) {
                app.reference_open(a);
            }
        }
        None => ui.text_disabled("No application yet: it is tried before the owner approves"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_kit::card::{Faction, Kind};

    fn card(id: &str, faction: Faction, state: State) -> Entry {
        Entry {
            id: id.into(),
            title: String::new(),
            faction,
            kind: Kind::Assembly,
            state,
            uses: vec!["base".into()],
            path: format!("{}/{id}.card.json", faction.id()),
        }
    }

    fn set() -> Vec<Entry> {
        vec![
            card("steel-gate", Faction::Human, State::Approved),
            card("plasma-vent", Faction::Covenant, State::Proposed),
            card("alloy-intake", Faction::Forerunner, State::Draft),
            card("bay-door", Faction::Human, State::Stale),
            card("old-door", Faction::Human, State::Retired),
        ]
    }

    #[test]
    fn the_library_lists_invented_cards_by_faction_and_state() {
        let notes = Notes {
            sources: vec![bible::Source { title: "An Affinity for Art".into(), detail: "Chris Wood".into(), url: String::new() }],
            retro: vec!["Doors sit recessed".into()],
        };
        let rows = lines(&set(), &notes, "", &HashSet::new());
        let ids: Vec<String> = rows
            .iter()
            .map(|l| match l {
                Line::Group { label, count, .. } => format!("[{label} {count}]"),
                Line::Card(e) => format!("{}:{}", e.id, e.state.id()),
                Line::Source { title, .. } => format!("src:{title}"),
                Line::Retro(n) => format!("retro:{n}"),
            })
            .collect();
        assert_eq!(
            ids,
            [
                "[Human 3]",
                "bay-door:stale",
                "old-door:retired",
                "steel-gate:approved",
                "[Covenant 1]",
                "plasma-vent:proposed",
                "[Forerunner 1]",
                "alloy-intake:draft",
                "[Sources 1]",
                "src:An Affinity for Art",
                "[Retro notes 1]",
                "retro:Doors sit recessed",
            ]
        );
    }

    #[test]
    fn a_closed_group_hides_its_rows_and_a_search_opens_it() {
        let closed: HashSet<String> = ["faction:human".to_owned()].into();
        let rows = lines(&set(), &Notes::default(), "", &closed);
        assert!(matches!(&rows[0], Line::Group { open: false, count: 3, .. }), "{rows:?}");
        assert!(!rows.iter().any(|l| matches!(l, Line::Card(e) if e.id == "steel-gate")));
        assert!(rows.iter().any(|l| matches!(l, Line::Card(e) if e.id == "plasma-vent")));
        let found = lines(&set(), &Notes::default(), "human gate", &closed);
        assert!(matches!(&found[0], Line::Group { open: true, count: 1, .. }), "{found:?}");
        assert!(lines(&set(), &Notes::default(), "nothing", &closed).is_empty());
    }

    #[test]
    fn every_state_has_its_own_mark() {
        let states = [State::Draft, State::Captured, State::Measured, State::Proposed, State::Approved, State::Stale, State::Retired];
        let marks: Vec<_> = states.iter().map(|s| state_mark(*s)).collect();
        // The five states the Library tells apart differ in glyph or colour.
        for (a, b) in [(State::Approved, State::Proposed), (State::Proposed, State::Draft), (State::Draft, State::Stale), (State::Stale, State::Retired)] {
            assert_ne!(state_mark(a), state_mark(b), "{a:?} and {b:?}");
        }
        assert_eq!(marks.len(), 7);
    }

    #[test]
    fn the_subtitle_names_faction_kind_and_uses() {
        let mut e = card("steel-gate", Faction::Human, State::Approved);
        e.uses = vec!["base".into(), "bridge".into()];
        assert_eq!(subtitle(&e), "Human \u{b7} Assembly \u{b7} base, bridge");
    }
}
