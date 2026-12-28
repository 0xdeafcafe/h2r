//! Kit parts: a few pieces drawn together under one name, that a screen on
//! a view adds where the view leaves room (docs/extensions/game/ui-parts.md).
//! `content/ui/parts.yaml` holds the kit's own; a package has a
//! `parts.yaml` of its own, whose parts are `<package>/<name>`.
//!
//! A screen names a part, or an icon of the catalogue, in its `parts:` with
//! its place. Its pieces join what the view places
//! ([`crate::ui_kit::views::Placed`]), so they are drawn, checked and left
//! out of the file as the view's are, and a part changed is changed on
//! every screen that has it ([`changes`]).

use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use indexmap::IndexMap;
use serde::Deserialize;

use crate::ui_kit::data::{self, ArtDoc, DataError, DesignDoc, ScreenDoc, WidgetDoc, docs};
use crate::ui_kit::icons::{self, Art};
use crate::ui_kit::layout::SAFE;
use crate::ui_kit::views::Placed;

const FILE: &str = "parts.yaml";

/// One part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    /// Its name; a package's is `<package>/<name>`.
    pub name: String,
    /// Its plain name in a list.
    pub words: String,
    /// What it is for.
    pub does: String,
    /// Its pieces, by name. A piece's `at` is from the part's top left
    /// corner: x to the right, y 0 or less.
    pub pieces: IndexMap<String, WidgetDoc>,
}

/// A part, or an icon, on a screen: one entry of a doc's `parts:`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartUse {
    /// The part, by name; or
    pub part: Option<String>,
    /// the icon, by its name in `icons.yaml`.
    pub icon: Option<String>,
    /// Its top left corner, UI units, Y up.
    pub at: [i16; 2],
    /// The words of its pieces, where they are not the part's own.
    #[serde(default)]
    pub texts: IndexMap<String, String>,
}

/// Where an icon goes ([`ScreenDoc::with_icon`]).
#[derive(Clone, Debug, PartialEq)]
pub enum IconTo {
    /// On the page, its top left corner here. It is then an entry of the
    /// doc's `parts:`, moved and taken off with the calls a part is.
    Page([i16; 2]),
    /// In widget `id`'s text, before it or at its `end`. Glyphs only.
    Widget { id: String, end: bool },
    /// In row `id`'s text. Glyphs only.
    Row { id: String, end: bool },
    /// In the header of a settings dialog (`settings.icon`):
    /// [`crate::ui_kit::dialog::icon::check`] says which it shows.
    Header,
}

/// A screen a changed part changes ([`changes`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub screen: String,
    pub before: ScreenDoc,
    /// The screen with the part changed, or why it can't be.
    pub after: Result<ScreenDoc, String>,
}

/// A name of a part or of a piece of one: no dots, which part a piece from
/// its part.
fn simple(name: &str) -> bool {
    data::plain(name) && !name.contains('.')
}

/// The names a view, a list and a dialog give their own pieces.
const TAKEN: [&str; 18] = [
    "art", "body", "cell", "cells", "description", "error", "head", "legend", "line", "opener", "page", "panel",
    "progress", "row", "status", "tab", "text", "title",
];

impl Part {
    /// Its size: as far as its pieces reach from its corner.
    pub fn size(&self) -> [u16; 2] {
        self.pieces.values().fold([0, 0], |[w, h], p| {
            let ([x, y], [pw, ph]) = (p.at.unwrap_or_default(), p.size.unwrap_or_default());
            [w.max(x.max(0) as u16 + pw), h.max(y.min(0).unsigned_abs() + ph)]
        })
    }

    /// Whether every piece can be drawn: where in the part, and what to
    /// write instead.
    pub fn check(&self, design: &DesignDoc) -> Result<(), (String, String)> {
        let refuse = |at: &str, what: &str| Err((at.to_string(), what.to_string()));
        let own = self.name.rsplit('/').next().unwrap_or_default();
        if !simple(own) {
            return refuse("", "a part's name is small letters, digits and dashes, and starts with a letter");
        }
        for (field, text) in [("words", &self.words), ("does", &self.does)] {
            if text.trim().is_empty() {
                return refuse(field, "a part says what it is and what it is for");
            }
        }
        if self.pieces.is_empty() {
            return refuse("pieces", "a part has a piece or more");
        }
        for (name, w) in &self.pieces {
            let at = |field: &str| format!("pieces.{name}{field}");
            if !simple(name) {
                return refuse(&at(""), "a piece's name is small letters, digits and dashes, and starts with a letter");
            }
            let Some(c) = w.component.as_ref().and_then(|c| design.components.get(c)) else {
                return refuse(&at(".component"), "a piece names a component of design.yaml");
            };
            match w.at {
                Some([x, y]) if x >= 0 && y <= 0 => {}
                _ => return refuse(&at(".at"), "a piece is right of the part's corner and under it: x 0 or more, y 0 or less"),
            }
            if !w.size.is_some_and(|[width, height]| width > 0 && height > 0) {
                return refuse(&at(".size"), "a piece has a size");
            }
            if w.prompts.is_some() || w.digits.is_some() || w.gap_after.is_some() {
                return refuse(&at(""), "a part has texts and pictures: a legend and a code's digits are the view's");
            }
            match (w.component.as_deref() == Some("art"), w.art.is_some(), &w.text) {
                (true, true, None) => {}
                (true, ..) => return refuse(&at(".art"), "a picture has art, and no text"),
                (false, true, _) => return refuse(&at(".art"), "a piece with art is on the component art"),
                (false, false, _) if c.font.is_none() => {
                    return refuse(&at(".component"), "a text's component has a font: text.label, text.value, description");
                }
                (false, false, Some(t)) if !t.is_empty() && data::slots_of(t).is_ok_and(|s| s.is_empty()) => {}
                (false, false, _) => return refuse(&at(".text"), "a text has words, for a screen that gives none, and no {slot}"),
            }
        }
        Ok(())
    }
}

/// Every part there is, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts(IndexMap<String, Arc<Part>>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    parts: IndexMap<String, PartDoc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartDoc {
    words: String,
    does: String,
    pieces: IndexMap<String, WidgetDoc>,
}

impl Parts {
    /// A `parts.yaml`: the kit's own, or package `package`'s, whose parts
    /// are named `<package>/<name>`.
    pub fn parse(text: &str, package: Option<&str>) -> Result<Parts, DataError> {
        let file = package.map_or_else(|| FILE.to_string(), |p| format!("{p}/{FILE}"));
        if let Some((at, line, first)) = data::key_twice(text) {
            let what = format!("it is written twice: keep line {first}'s or this one's");
            return Err(DataError { line: Some(line), ..DataError::new(&file, &at, what) });
        }
        let doc: File = serde_yaml_ng::from_str(text).map_err(|e| DataError {
            line: e.location().map(|l| l.line()),
            ..DataError::new(&file, "", e.to_string())
        })?;
        let design = data::active_design();
        let mut parts = Parts::default();
        for (own, d) in doc.parts {
            let name = package.map_or_else(|| own.clone(), |p| format!("{p}/{own}"));
            let part = Part { name, words: d.words, does: d.does, pieces: d.pieces };
            part.check(&design).map_err(|(field, what)| {
                let at = if field.is_empty() { format!("parts.{own}") } else { format!("parts.{own}.{field}") };
                DataError { line: data::line_in(text, &at), ..DataError::new(&file, &at, what) }
            })?;
            parts.set(part);
        }
        Ok(parts)
    }

    /// The file of the kit's own parts, or of package `package`'s.
    pub fn to_yaml(&self, package: Option<&str>) -> String {
        let mut out = String::from("parts:\n");
        for p in self.0.values() {
            let (from, own) = p.name.split_once('/').map_or((None, p.name.as_str()), |(from, own)| (Some(from), own));
            if from != package {
                continue;
            }
            let _ = writeln!(out, "  {own}:");
            let _ = writeln!(out, "    words: {}", data::emit::quoted(&p.words));
            let _ = writeln!(out, "    does: {}", data::emit::quoted(&p.does));
            out.push_str("    pieces:\n");
            for (name, w) in &p.pieces {
                for line in data::emit::widget_lines(name, w).lines() {
                    let _ = writeln!(out, "    {line}");
                }
            }
        }
        out
    }

    pub fn all(&self) -> impl Iterator<Item = &Arc<Part>> {
        self.0.values()
    }

    pub fn get(&self, name: &str) -> Option<&Arc<Part>> {
        self.0.get(name)
    }

    /// Adds `part`, or puts it in place of the one of its name.
    pub fn set(&mut self, part: Part) {
        self.0.insert(part.name.clone(), Arc::new(part));
    }

    pub fn remove(&mut self, name: &str) -> Option<Arc<Part>> {
        self.0.shift_remove(name)
    }

    /// With every part of `other` too: a package's beside the kit's.
    pub fn with(mut self, other: Parts) -> Parts {
        self.0.extend(other.0);
        self
    }
}

// ---- the parts in use ----

static INSTALLED: LazyLock<Arc<Parts>> =
    LazyLock::new(|| Arc::new(Parts::parse(&docs::installed().parts, None).unwrap_or_else(|e| panic!("{e}"))));
static RELOADED: RwLock<Option<Arc<Parts>>> = RwLock::new(None);

thread_local! {
    static SCOPED: RefCell<Option<Arc<Parts>>> = const { RefCell::new(None) };
}

/// The parts a doc read now is laid out with. Panics with the named error
/// when the installed file is wrong, as a screen's doc does.
pub fn active() -> Arc<Parts> {
    SCOPED
        .with(|s| s.borrow().clone())
        .or_else(|| RELOADED.read().unwrap_or_else(PoisonError::into_inner).clone())
        .unwrap_or_else(|| Arc::clone(&INSTALLED))
}

/// Every part, the kit's own first.
pub fn all() -> Vec<Arc<Part>> {
    active().all().cloned().collect()
}

pub fn named(name: &str) -> Option<Arc<Part>> {
    active().get(name).cloned()
}

/// Runs `f` with `parts` in use on this thread only.
pub fn with_parts<R>(parts: Arc<Parts>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<Parts>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED.with(|s| *s.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(SCOPED.with(|s| s.borrow_mut().replace(parts)));
    f()
}

/// The screens that have part `name`, sorted.
pub fn used_by(name: &str) -> Vec<String> {
    let has = |d: &ScreenDoc| d.parts.values().any(|u| u.part.as_deref() == Some(name));
    data::known().into_iter().filter(|s| data::screen(s).is_some_and(|d| has(&d))).collect()
}

/// Every screen that `part`, in place of the part of its name, changes: as
/// it is and as it will be, to show before the part is saved.
pub fn changes(part: &Part) -> Vec<Change> {
    let mut parts = (*active()).clone();
    parts.set(part.clone());
    laid_out_with(&Arc::new(parts), &[part.name.as_str()])
}

/// The screens that have a part of `names`, laid out with `parts`.
fn laid_out_with(parts: &Arc<Parts>, names: &[&str]) -> Vec<Change> {
    let mut screens: Vec<String> = names.iter().flat_map(|n| used_by(n)).collect();
    screens.sort();
    screens.dedup();
    let design = data::active_design();
    screens
        .into_iter()
        .filter_map(|screen| {
            let before = (*data::screen(&screen)?).clone();
            let after = with_parts(Arc::clone(parts), || before.bare().finished(&design));
            Some(Change { screen, before, after })
        })
        .collect()
}

/// Uses `parts` from now on, and lays out again each screen that has one
/// that changed. Refused, with nothing changed, when a screen can't have
/// it: one was taken away, or a screen words a piece that is gone.
pub fn reload(parts: Parts) -> Result<(), String> {
    let now = active();
    let changed: Vec<&str> = now.all().filter(|p| parts.get(&p.name) != Some(*p)).map(|p| p.name.as_str()).collect();
    let parts = Arc::new(parts);
    let mut after = Vec::new();
    for c in laid_out_with(&parts, &changed) {
        after.push(c.after.map_err(|e| format!("{}: {e}", c.screen))?);
    }
    *RELOADED.write().unwrap_or_else(PoisonError::into_inner) = Some(parts);
    for doc in after {
        data::reload(doc).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Uses the parts of package `package` too, from its `parts.yaml`.
pub fn add_package(package: &str, text: &str) -> Result<(), String> {
    let theirs = Parts::parse(text, Some(package)).map_err(|e| e.to_string())?;
    let mut parts = (*active()).clone();
    parts.0.retain(|name, _| name.split_once('/').is_none_or(|(p, _)| p != package));
    reload(parts.with(theirs))
}

/// Part `name` alone on a page, in the middle, for a preview
/// ([`crate::ui_kit::views::spec_of`]).
pub fn sample(name: &str) -> Result<ScreenDoc, String> {
    let part = named(name).ok_or_else(|| no_part(name))?;
    let [w, h] = part.size();
    let u = PartUse { part: Some(name.into()), at: [-(w as i16) / 2, h as i16 / 2], ..PartUse::default() };
    let mut widgets = pieces("part", &u, &active()).map_err(|(_, what)| what)?;
    widgets.insert("title".into(), WidgetDoc { component: Some("title".into()), text: Some(part.words.clone()), ..WidgetDoc::default() });
    widgets.insert("legend".into(), WidgetDoc { component: Some("legend".into()), ..WidgetDoc::default() });
    let mut doc = ScreenDoc { screen: "part".into(), ..ScreenDoc::default() };
    doc.widgets = widgets.clone();
    doc.placed = Some(Placed { view: "part", kind: "list", layout: "moved", list: None, second: None, cards: None, widgets });
    Ok(doc)
}

fn no_part(name: &str) -> String {
    let names: Vec<String> = active().0.keys().cloned().collect();
    format!("there is no part {name:?}: one of {}", names.join(", "))
}

// ---- a part on a screen ----

/// The views whose screens have room for parts. The others draw themselves.
pub const ON: [&str; 7] = ["list", "detail", "form", "scoreboard", "message", "notice", "progress"];

/// Part use `u`, entry `id` of a doc, as widgets on the page. An error is
/// where in the entry, and what to write instead.
pub(crate) fn pieces(id: &str, u: &PartUse, parts: &Parts) -> Result<IndexMap<String, WidgetDoc>, (String, String)> {
    let refuse = |at: &str, what: String| Err((at.to_string(), what));
    if !simple(id) || TAKEN.contains(&id) {
        return refuse("", "its name on the screen is small letters, digits and dashes, and no name a view gives its own pieces".into());
    }
    let [x, y] = u.at;
    let mut out = IndexMap::new();
    match (&u.part, &u.icon) {
        (Some(name), None) => {
            let Some(part) = parts.get(name) else {
                return refuse(".part", no_part(name));
            };
            if let Some(t) = u.texts.keys().find(|t| part.pieces.get(*t).is_none_or(|w| w.art.is_some())) {
                let texts: Vec<&str> = part.pieces.iter().filter(|(_, w)| w.art.is_none()).map(|(n, _)| n.as_str()).collect();
                return refuse(&format!(".texts.{t}"), format!("{name} has no text {t:?}: it has {}", texts.join(", ")));
            }
            for (piece, w) in &part.pieces {
                let [px, py] = w.at.unwrap_or_default();
                let mut w = w.clone();
                w.at = Some([x + px, y + py]);
                if let Some(t) = u.texts.get(piece) {
                    w.text = Some(t.clone());
                }
                out.insert(format!("{id}.{piece}"), w);
            }
        }
        (None, Some(name)) => {
            if !u.texts.is_empty() {
                return refuse(".texts", "an icon has no words: take texts out".into());
            }
            out.insert(id.into(), icon_widget(name, u.at).map_err(|e| (".icon".to_string(), e))?);
        }
        _ => return refuse("", "it names a part or an icon, one of them".into()),
    }
    for w in out.values() {
        let ([l, t], [width, height]) = (w.at.unwrap_or_default(), w.size.unwrap_or_default());
        let (r, b) = (l + width as i16, t - height as i16);
        if l < SAFE.left || r > SAFE.right || t > SAFE.top || b < SAFE.bottom {
            return refuse(
                ".at",
                format!("it runs off the page, which is x {} to {} and y {} to {}: write a place inside it", SAFE.left, SAFE.right, SAFE.top, SAFE.bottom),
            );
        }
    }
    Ok(out)
}

/// An icon's bitmap, and the block of the game's menus it is drawn through:
/// the screen, the pane, the bitmap's index and the image that block shows.
/// The game makes a picture of ours from a copy of such a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub tag: &'static str,
    pub screen: i16,
    pub pane: u16,
    pub index: u16,
    pub image: i16,
}

const fn block(tag: &'static str, screen: i16, pane: u16, index: u16, image: i16) -> Block {
    Block { tag, screen, pane, index, image }
}

/// The blocks of the icons' bitmaps. An icon of any other bitmap is in no
/// menu of the game's, and can't be put on a page.
pub const BLOCKS: [Block; 17] = [
    block(r"ui\global_bitmaps\live_icons", 192, 0, 0, 6),
    block(r"ui\global_bitmaps\rank_icons", 26, 0, 4, 1),
    block(r"ui\list_skins\variants\lock", 15, 0, 2, 0),
    block(r"ui\screens\game_shell\dialog_live_password\password", 21, 0, 4, 0),
    block(r"ui\screens\game_shell\difficulty\difficulty_options", 12, 0, 0, 0),
    block(r"ui\screens\game_shell\mp_game_select\mp_games", 60, 0, 4, 0),
    block(r"ui\screens\game_shell\postgame_statistics\spinners", 16, 0, 1, 0),
    block(r"ui\screens\game_shell\pregame_lobby\difficulty_options2", 11, 0, 6, 0),
    block(r"ui\screens\game_shell\pregame_lobby\mp_games2", 222, 0, 1, 0),
    block(r"ui\screens\game_shell\pregame_lobby\speaker", 14, 0, 21, 1),
    block(r"ui\screens\game_shell\profile_picker\unknown", 193, 0, 6, 0),
    block(r"ui\screens\game_shell\settings_screen\player_profile\button_config", 40, 0, 2, 0),
    block(r"ui\screens\game_shell\settings_screen\player_profile\edit_profile", 38, 0, 4, 0),
    block(r"ui\screens\game_shell\settings_screen\player_profile\thumbstick_arrows", 41, 0, 3, 2),
    block(r"ui\screens\game_shell\settings_screen\variant_settings\edit_variant", 178, 0, 4, 0),
    block(r"ui\screens\game_shell\xbox_live\matchmaking_progress_dialog\done", 210, 0, 2, 0),
    block(r"ui\screens\game_shell\xbox_live\xbox_live_main_menu\y_callout", 186, 0, 2, 0),
];

/// The image the block of picture `a` shows in the game's own screen: the
/// picture's, unless it is an icon drawn through another's block.
pub fn image_of_block(a: &ArtDoc) -> i16 {
    BLOCKS.iter().find(|b| (b.screen, b.pane, b.index) == (a.screen, a.pane, a.index)).map_or(a.image, |b| b.image)
}

/// Icon `name` as a widget at `at`: a picture at its own size, or a glyph as
/// a text of its own.
fn icon_widget(name: &str, at: [i16; 2]) -> Result<WidgetDoc, String> {
    let icon = icons::named(name).ok_or_else(|| {
        let near: Vec<&str> = icons::find(name).into_iter().take(3).map(|i| i.name.as_str()).collect();
        let near = if near.is_empty() { String::new() } else { format!(": write {}", near.join(" or ")) };
        format!("there is no icon {name:?}{near}")
    })?;
    Ok(match icon.art() {
        Art::Glyph(c) => WidgetDoc {
            component: Some("text.emphasis".into()),
            text: Some(c.to_string()),
            at: Some(at),
            size: Some([icon.size[0] + 4, icon.size[1].max(20)]),
            ..WidgetDoc::default()
        },
        Art::Picture { tag, image } => {
            let b = BLOCKS.iter().find(|b| b.tag.eq_ignore_ascii_case(tag)).ok_or_else(|| {
                format!("no menu of the game's has the picture {name}, so the game can't draw it on a page: write a glyph, or an icon of another group")
            })?;
            WidgetDoc {
                component: Some("art".into()),
                at: Some(at),
                size: Some(icon.size),
                art: Some(ArtDoc { screen: b.screen, pane: b.pane, index: b.index, image: *image }),
                ..WidgetDoc::default()
            }
        }
    })
}

/// `text` with the glyph `c` before it, or at its end.
fn with_glyph(text: &str, c: char, end: bool) -> String {
    match (text.is_empty(), end) {
        (true, _) => c.to_string(),
        (false, true) => format!("{text} {c}"),
        (false, false) => format!("{c} {text}"),
    }
}

impl ScreenDoc {
    /// The screen with part `part` on it, its top left corner at `at`, and
    /// the id it was given. Refused on a screen with no view, on a view that
    /// draws itself, and off the page. Over another piece is allowed, and
    /// is a finding ([`crate::ui_kit::findings`]), so it can be dragged past.
    pub fn with_part(&self, part: &str, at: [i16; 2]) -> Result<(ScreenDoc, String), String> {
        // A settings dialog owns its layout. Its optional caption becomes
        // a normal text widget, independent of the fixed help and rows.
        if part == "caption" && self.settings.as_ref().is_some_and(|s| s.host == "menu") {
            if self.widgets.contains_key(part) {
                return Err("This dialog already has a caption. Select it to change its words".into());
            }
            let entry = PartUse { part: Some(part.into()), at, ..PartUse::default() };
            let mut placed = pieces(part, &entry, &active()).map_err(|(_, why)| why)?;
            let caption = placed.shift_remove("caption.words").ok_or("The caption needs a text piece")?;
            let mut doc = self.clone();
            doc.widgets.insert(part.into(), caption);
            return Ok((doc.finished(&data::active_design())?, part.into()));
        }
        self.with_use(part, PartUse { part: Some(part.into()), at, ..PartUse::default() })
    }

    fn with_use(&self, name: &str, u: PartUse) -> Result<(ScreenDoc, String), String> {
        let own = name.rsplit('/').next().unwrap_or(name);
        let taken = |id: &str| TAKEN.contains(&id) || self.parts.contains_key(id) || self.widgets.keys().any(|w| w.split('.').next() == Some(id));
        let id = std::iter::once(own.to_string())
            .chain((2..).map(|n| format!("{own}-{n}")))
            .find(|id| !taken(id))
            .unwrap_or_default();
        let mut d = self.bare();
        d.parts.insert(id.clone(), u);
        Ok((d.finished(&data::active_design())?, id))
    }

    /// The screen with part or icon `id` moved whole, its top left corner to
    /// `at`. Over another piece is a finding, not a refusal.
    pub fn with_part_at(&self, id: &str, at: [i16; 2]) -> Result<ScreenDoc, String> {
        self.with_use_changed(id, |u| u.at = at)
    }

    /// The screen with the words of piece `piece` of part `id` set to
    /// `text`. With none, the part's own words come back; the piece is not
    /// left empty. An icon has no words.
    pub fn with_part_text(&self, id: &str, piece: &str, text: Option<&str>) -> Result<ScreenDoc, String> {
        self.with_use_changed(id, |u| match text {
            Some(t) => {
                u.texts.insert(piece.into(), t.into());
            }
            None => {
                u.texts.shift_remove(piece);
            }
        })
    }

    fn with_use_changed(&self, id: &str, change: impl FnOnce(&mut PartUse)) -> Result<ScreenDoc, String> {
        let mut d = self.bare();
        change(d.parts.get_mut(id).ok_or_else(|| format!("the screen has no part {id:?}"))?);
        d.finished(&data::active_design())
    }

    /// The screen without part or icon `id`.
    pub fn without_part(&self, id: &str) -> Result<ScreenDoc, String> {
        let mut d = self.bare();
        d.parts.shift_remove(id).ok_or_else(|| format!("the screen has no part {id:?}"))?;
        d.finished(&data::active_design())
    }

    /// The part, or the icon, that a piece drawn belongs to, by its id on
    /// the screen: a piece's own id, or `art.N`, as a drawn view names its
    /// pictures. A click on any piece picks the part.
    pub fn part_of(&self, widget: &str) -> Option<&str> {
        let piece = self.placed.as_ref()?.piece_named(widget).unwrap_or(widget);
        owner(&self.parts, piece)
    }

    /// The screen with icon `icon` put in, and the id of what now holds it:
    /// on the page, the icon's own, which [`ScreenDoc::with_part_at`] moves
    /// and [`ScreenDoc::without_part`] takes off.
    pub fn with_icon(&self, icon: &str, to: &IconTo) -> Result<(ScreenDoc, String), String> {
        let glyph = || match icons::named(icon).map(icons::Icon::art) {
            Some(Art::Glyph(c)) => Ok(*c),
            Some(Art::Picture { .. }) => Err(format!("{icon} is a picture, which no text can hold: put it on the page, or take a glyph")),
            None => Err(format!("there is no icon {icon:?}")),
        };
        let filled = |t: &str| data::lone_slot(t).then(|| "the screen's code writes these words: put the icon on the page".to_string());
        let mut d = self.bare();
        let id = match to {
            IconTo::Page(at) => return self.with_use(icon, PartUse { icon: Some(icon.into()), at: *at, ..PartUse::default() }),
            IconTo::Widget { id, end } => {
                let c = glyph()?;
                if owner(&self.parts, id).is_some() {
                    return Err("these words are a part's: change them with the part's text".into());
                }
                let text = self.widget(id).and_then(|w| w.text.clone()).ok_or_else(|| format!("{id} has no text to put it in"))?;
                if let Some(why) = filled(&text) {
                    return Err(why);
                }
                d.widgets.entry(id.clone()).or_default().text = Some(with_glyph(&text, c, *end));
                id
            }
            IconTo::Row { id, end } => {
                let c = glyph()?;
                let r = d.rows.get_mut(id).ok_or_else(|| format!("the screen has no row {id:?} in its file"))?;
                if let Some(why) = filled(&r.text) {
                    return Err(why);
                }
                r.text = with_glyph(&r.text, c, *end);
                id
            }
            IconTo::Header => {
                let st = d.settings.as_mut().ok_or("only a settings dialog has an icon in its header")?;
                crate::ui_kit::dialog::icon::check(icon)?;
                st.icon = Some(icon.into());
                return Ok((d.finished(&data::active_design())?, "settings.icon".into()));
            }
        };
        Ok((d.finished(&data::active_design())?, id.clone()))
    }
}

/// The entry of `parts` that the piece `piece` of a page is of.
pub(crate) fn owner<'a>(parts: &'a IndexMap<String, PartUse>, piece: &str) -> Option<&'a str> {
    let of = piece.split('.').next().unwrap_or(piece);
    parts.get_key_value(of).filter(|(_, u)| u.icon.is_none() || piece == of).map(|(id, _)| id.as_str())
}

/// A part named `name` of the pieces `ids` of screen `doc`, as they lie now.
/// Texts that are the screen's to fill get a word of their own. Refused for
/// what a view and a list give a screen: the title, the legend, the
/// description and the rows.
pub fn part_from(doc: &ScreenDoc, ids: &[String], name: &str, words: &str) -> Result<Part, String> {
    let design = data::active_design();
    let mut found: Vec<(&str, WidgetDoc)> = Vec::new();
    for id in ids {
        let id = doc.placed.as_ref().and_then(|p| p.piece_named(id)).unwrap_or(id);
        if found.iter().any(|(other, _)| *other == id) {
            continue;
        }
        if matches!(id, "title" | "legend" | "description" | "cells") || crate::ui_kit::layout::row_of(id).is_some() {
            return Err(format!("{id} is the screen's own, on every screen: leave it out of the part"));
        }
        let w = doc.widget(id).ok_or_else(|| format!("{id} is not a piece of the screen's file"))?;
        let preset = w.component.as_deref().map(|c| design.component(c)).transpose().map_err(|e| e.to_string())?;
        let place = |own: Option<[i16; 2]>| own.or(preset.and_then(|c| c.at));
        let size = w.size.or(preset.and_then(|c| c.size));
        let (Some(at), Some(size)) = (place(w.at), size) else {
            return Err(format!("{id} has no place of its own"));
        };
        let text = w.art.is_none().then(|| match w.text.as_deref() {
            Some(t) if !t.is_empty() && data::slots_of(t).is_ok_and(|s| s.is_empty()) => t.to_string(),
            _ => "Text".into(),
        });
        let piece = WidgetDoc { component: w.component.clone(), text, at: Some(at), size: Some(size), art: w.art, ..WidgetDoc::default() };
        found.push((id, piece));
    }
    let corner = found.iter().filter_map(|(_, w)| w.at).reduce(|[l, t], [x, y]| [l.min(x), t.max(y)]);
    let Some([left, top]) = corner else {
        return Err("pick a piece first: a text or a picture".into());
    };
    let mut part = Part {
        name: name.into(),
        words: words.into(),
        does: format!("made from {}", doc.screen),
        pieces: IndexMap::new(),
    };
    for (id, mut w) in found {
        w.at = w.at.map(|[x, y]| [x - left, y - top]);
        // `server.label` is its `label`; `panel.0` has no name of its own.
        let last = id.rsplit('.').next().filter(|n| simple(n)).map(str::to_string);
        let base = last.unwrap_or_else(|| id.replace('.', "-"));
        let free = |n: &String| !part.pieces.contains_key(n);
        let own = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(free).unwrap_or_default();
        part.pieces.insert(own, w);
    }
    part.check(&design).map_err(|(at, what)| if at.is_empty() { what } else { format!("{at}: {what}") })?;
    Ok(part)
}

#[cfg(test)]
mod tests;
