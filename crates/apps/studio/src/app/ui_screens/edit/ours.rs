//! The "our screens" sink (docs/extensions/game/ui-builder.md "Editing in the
//! editor"): an edit of one of our screens sets a field of its
//! `ScreenDoc` (`ui_kit::data`, `content/ui/screens/<name>.yaml`) by
//! widget id: a widget's `text`, `at` and `size`, or a row's `text`. On a
//! settings dialog the header's lines set its `settings:` block and the
//! help under the rows sets the shown row's `help`
//! ([`apply_settings`]). A card's words and a floating menu's actions set
//! their entry in the `cards:` or `floating:` block ([`Part`]). Fields Rust
//! owns are refused with the owner named.
//!
//! The sink keeps the docs as edited, the docs as last read or saved, and
//! an undo stack of whole-doc snapshots. Save writes `data::to_yaml` into
//! the checkout the editor was started from; the folder is polled so a
//! file changed on disk shows: taken when its screen has no unsaved
//! edits, else named, and what Revert puts back from then on.
//!
//! `content/ui/links.yaml`, where the buttons go that are on a screen with
//! no file, is kept as a doc of its own by the name [`SHARED`]: it is
//! edited, undone, saved and read again as a screen's is.
//!
//! Where the buttons of the game's own menus go while a package is on is
//! kept the same way, by the name [`SENT`]. That file is the package's
//! ([`Home`]) and not the checkout's: it is there only while a button goes
//! somewhere else than the game sends it.
//!
//! Everything this module needs of `ui_kit::data` is in the few calls at
//! the top ([`with_docs`], [`baked`], [`parse`], [`to_yaml`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use hostfs::{self as fs, PathExt};
use timeline::host_clock::Instant;

use crate::app::package_doc;
use crate::app::screen_kit::ui_kit::card;
pub use crate::app::screen_kit::ui_kit::data::game_links::SENT;
use crate::app::screen_kit::ui_kit::data::game_links::{self, FILE};
pub use crate::app::screen_kit::ui_kit::data::links::SHARED;
use crate::app::screen_kit::ui_kit::data::{self, ScreenDoc};
use crate::app::screen_kit::ui_kit::parts::Parts;
use crate::app::screen_kit::ui_kit::view::{Kind, Widget};

use super::Change;

pub mod parts;

/// Screen docs by screen name ([`ui_kit::screens::NAMES`]).
pub type Docs = BTreeMap<String, ScreenDoc>;

/// Runs `f` with `docs` standing in for the baked screen files, so the
/// views it makes show them.
pub fn with_docs<R>(docs: &Docs, f: impl FnOnce() -> R) -> R {
    data::with_screens(docs, f)
}

/// Screen `screen`'s doc as the build baked it.
fn baked(screen: &str) -> Result<ScreenDoc, String> {
    if screen == SHARED {
        return parse(screen, &data::docs::installed().links);
    }
    if screen == SENT {
        return parse(screen, "");
    }
    data::baked(screen)
        .map(|d| (*d).clone())
        .ok_or_else(|| format!("{screen}: the screen has no doc"))
}

/// Screen `screen`'s doc from its file's text.
fn parse(screen: &str, text: &str) -> Result<ScreenDoc, String> {
    if screen == SHARED {
        return data::links::parse_shared(text).map(|all| data::links::doc_of(&all)).map_err(|e| e.to_string());
    }
    if screen == SENT {
        return game_links::parse(text).map(|all| data::links::doc_named(SENT, &all)).map_err(|e| e.to_string());
    }
    ScreenDoc::parse(screen, text, data::design()).map_err(|e| e.to_string())
}

fn to_yaml(doc: &ScreenDoc) -> String {
    if doc.screen == SHARED {
        return data::links::shared_to_yaml(&data::links::shared_of(doc));
    }
    if doc.screen == SENT {
        return game_links::to_yaml(&data::links::shared_of(doc));
    }
    data::to_yaml(doc)
}

/// Where the checkout keeps our screens' files.
pub const SCREENS_DIR: &str = "content/ui/screens";

/// The kit's parts, among the files with unsaved edits. No screen is named
/// so.
pub const PARTS: &str = "parts";

/// The kit's parts.
pub const PARTS_FILE: &str = "content/ui/parts.yaml";

/// Where the buttons go that are on a screen with no file.
pub const LINKS_FILE: &str = "content/ui/links.yaml";

/// Screen `screen`'s file as the checkout names it, and the package's own
/// for [`SENT`].
pub fn path_of(screen: &str) -> String {
    match screen {
        SHARED => LINKS_FILE.to_owned(),
        PARTS => PARTS_FILE.to_owned(),
        SENT => format!("{FILE} of the package"),
        _ => format!("{SCREENS_DIR}/{screen}.yaml"),
    }
}

/// The package the buttons of the game's menus are sent elsewhere by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// The folder `packages/` is in.
    pub data: PathBuf,
    pub id: String,
}

impl Home {
    /// Its file. A package not made yet has none.
    fn file(&self) -> Option<PathBuf> {
        package_doc::local_dir(&self.data, &self.id).ok().map(|dir| dir.join(FILE))
    }

    /// The text of its file, when an item of the package names it.
    fn text(&self) -> Result<Option<String>, String> {
        package_doc::item_file(&self.data, &self.id, content::package::Kind::Links, FILE).map_err(|e| e.to_string())
    }

    fn write(&self, text: &str) -> Result<(), String> {
        use content::package::{Kind, MapScope, Maps};
        package_doc::put_item_file(&self.data, &self.id, Kind::Links, FILE, Maps::Scope(MapScope::All), text).map(drop).map_err(|e| e.to_string())
    }
}

/// The package's appended images, beside the screen sources.
pub const ART_DIR: &str = "content/ui/art";

/// The edit target for the project's screen sources.
pub const UI_MANIFEST: &str = "content/ui/package.toml";

/// Screen `screen`'s file in `checkout`.
pub fn file_of(checkout: &Path, screen: &str) -> PathBuf {
    checkout.join(path_of(screen))
}

/// The checkout the editor was started from: the first folder at or
/// above the working directory, then above the executable, then above the
/// `h2` that started it, that has [`UI_MANIFEST`].
#[cfg(feature = "native")]
pub fn find_checkout() -> Option<PathBuf> {
    let starts = [
        std::env::current_dir().ok(),
        std::env::current_exe().ok(),
        // ick.app's program is a copy, away from where it was built.
        std::env::var_os("H2_BIN").map(PathBuf::from),
    ];
    starts.into_iter().flatten().find_map(|start| {
        start
            .ancestors()
            .find(|a| a.join(UI_MANIFEST).is_file())
            .map(Path::to_path_buf)
    })
}

/// The page has no checkout: what is changed is kept among its files, by the
/// checkout's names, and Export gives it to the visitor.
#[cfg(not(feature = "native"))]
pub fn find_checkout() -> Option<PathBuf> {
    Some(PathBuf::from("/data/ui"))
}

/// Whether the checkout's package builds each of `screens` in.
#[cfg(feature = "native")]
fn in_manifest(checkout: &Path, screens: &[String]) -> Result<(), String> {
    let manifest_path = checkout.join(UI_MANIFEST);
    let manifest = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let manifest = content::package::Manifest::from_toml(&manifest)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    for screen in screens {
        let source = path_of(screen).trim_start_matches("content/ui/").to_owned();
        if !manifest.items.iter().any(|item| {
            item.kind == content::package::Kind::Screens && item.inputs.contains(&source)
        }) {
            return Err(format!("{source} is missing from {UI_MANIFEST}'s screens inputs"));
        }
    }
    Ok(())
}

/// How often the checkout's files are looked at for changes.
const POLL: Duration = Duration::from_secs(1);

/// One undo step: a screen's doc before and after.
#[derive(Clone, Debug)]
struct Step {
    screen: String,
    before: ScreenDoc,
    after: ScreenDoc,
    /// The kit's parts before and after, of a step of [`PARTS`], which has
    /// no doc.
    parts: Option<[Arc<Parts>; 2]>,
    label: String,
    /// A step asked to merge joins the last one with the same key.
    merge: Option<String>,
}

/// The sink's state.
#[derive(Default)]
pub struct Ours {
    /// Each screen's doc as shown: the edits over the base.
    docs: Docs,
    /// Each screen's doc as last read from disk (or baked) or saved.
    base: Docs,
    /// Each file's modification time when last read or written.
    read: BTreeMap<String, Option<SystemTime>>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last step may not take a merge (a drag let go).
    sealed: bool,
    checkout: Option<PathBuf>,
    looked: bool,
    /// Whose file [`SENT`] is, and its path: finding it reads every package,
    /// so it is found as the file is read and written.
    home: Option<Home>,
    sent: Option<PathBuf>,
    /// Screens with unsaved edits whose file changed on disk since.
    changed: BTreeSet<String>,
    parts: Option<parts::Kept>,
    parts_rev: u64,
    parts_why: Option<String>,
    polled: Option<Instant>,
}

/// The slots of a template: each `{name}`.
pub fn slots(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if !after[..j].is_empty() && !after[..j].contains('{') => {
                out.insert(after[..j].to_owned());
                rest = &after[j + 1..];
            }
            _ => rest = after,
        }
    }
    out
}

/// Why widget `id` of `screen` is not ours to edit: what fills it.
fn rust_owned(screen: &str, id: &str) -> String {
    let what = if id.starts_with("row.") && id.ends_with(".value") {
        "a row's value, read from its setting by the row's Rust code"
    } else if id == "description" {
        "the focused row's description, which the row's Rust code supplies"
    } else if id == "status" {
        "the page's status line, set by its step code"
    } else if id.starts_with("cell.") {
        "an entry cell, filled as the page is typed into"
    } else if id.starts_with("row.") {
        "part of a row, laid out by the list"
    } else if id == "cards.count" {
        "the count of the cards, kept by the row of cards"
    } else if id.starts_with("card.") || id.starts_with("cards.") {
        "part of a card, laid out by the row of cards"
    } else if id.starts_with("frame.") || id.starts_with("panel.") || id.starts_with("backing.")
    {
        "the layout's frame art, placed by the screen's layout"
    } else {
        "drawn by Rust"
    };
    format!(
        "refused: {id} is {what}; it has no entry in {SCREENS_DIR}/{screen}.yaml"
    )
}

/// `row.N.label`'s row id, `row.N`.
fn label_row(id: &str) -> Option<&str> {
    let row = id.strip_suffix(".label")?;
    let n = row.strip_prefix("row.")?;
    n.parse::<usize>().ok().map(|_| row)
}

/// A text of the doc that is no widget's and no row's, by the id of its
/// entry in its block.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    /// What a list says in place of its rows (`blank:`).
    Blank(String),
    /// A card's words (`cards.items`).
    Name(String),
    Stats(String),
    Help(String),
    /// An action of a floating menu (`floating.actions`).
    Action(String),
}

impl Part {
    /// Its text in `doc`. A card with no help has none.
    fn of<'a>(&self, doc: &'a ScreenDoc) -> Option<&'a str> {
        let card = |id: &str| doc.cards.as_ref()?.items.get(id);
        Some(match self {
            Part::Blank(id) => doc.blank.get(id)?.text.as_str(),
            Part::Name(id) => card(id)?.name.as_str(),
            Part::Stats(id) => card(id)?.stats.as_str(),
            Part::Help(id) => card(id)?.help.as_deref()?,
            Part::Action(id) => doc.floating.as_ref()?.actions.get(id)?.text.as_str(),
        })
    }

    /// Where a text typed over it lands in `doc`.
    fn slot<'a>(&self, doc: &'a mut ScreenDoc) -> Option<Slot<'a>> {
        Some(match self {
            Part::Blank(id) => Slot::Row(&mut doc.blank.get_mut(id)?.text),
            Part::Name(id) => Slot::Row(&mut doc.cards.as_mut()?.items.get_mut(id)?.name),
            Part::Stats(id) => Slot::Row(&mut doc.cards.as_mut()?.items.get_mut(id)?.stats),
            Part::Help(id) => Slot::Widget(&mut doc.cards.as_mut()?.items.get_mut(id)?.help),
            Part::Action(id) => Slot::Row(&mut doc.floating.as_mut()?.actions.get_mut(id)?.text),
        })
    }
}

/// Whether `shown` is `words` as a picture has them: on other lines, or cut
/// with dots where they have no room.
fn says(shown: &str, words: &str) -> bool {
    let line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let (shown, words) = (line(shown), line(words));
    shown == words || shown.strip_suffix("...").is_some_and(|start| words.starts_with(start.trim_end()))
}

/// The part of `doc` that widget `w` shows, when it is one, or why its words
/// are not the file's.
fn part_of(doc: &ScreenDoc, w: &Widget) -> Result<Option<Part>, String> {
    let Kind::Text { text: shown, .. } = &w.kind else { return Ok(None) };
    let id = w.id.as_str();
    let row = label_row(id);
    if let Some(cards) = &doc.cards {
        let ours = row.is_some() || id == "description" || id == "cards.help" || id.ends_with(".name") || id.ends_with(".stats");
        // The file's cards are only a sample of those the code gives
        // (`card::Row::of`), and no picture has them.
        if ours && cards.bind.as_deref().and_then(card::bound).is_some_and(|given| given.len() >= 2) {
            return Err(format!("refused: {id} is of a card the game's code gives, and not one of the file's"));
        }
        // A carousel's names are the rows of its list, and its help the
        // list's description.
        let n = row.and_then(|r| r.strip_prefix("row."));
        let part = if let Some(n) = n {
            Part::Name(format!("card.{n}"))
        } else if let Some(card) = id.strip_suffix(".name").filter(|c| c.starts_with("card.")) {
            Part::Name(card.to_owned())
        } else if let Some(card) = id.strip_suffix(".stats").filter(|c| c.starts_with("card.")) {
            Part::Stats(card.to_owned())
        } else if matches!(id, "cards.help" | "description") {
            let with: Vec<&String> = cards.items.iter().filter(|(_, c)| c.help.as_deref().is_some_and(|h| says(shown, h))).map(|(id, _)| id).collect();
            match with[..] {
                [card] => Part::Help(card.clone()),
                [] => return Err(format!("refused: no card of the file has the help {shown:?}")),
                _ => return Err(format!("refused: {} cards have this help: change it in the file", with.len())),
            }
        } else {
            return Ok(None);
        };
        return Ok(Some(part));
    }
    if doc.floating.is_some() {
        return Ok(row.and_then(|r| r.strip_prefix("row.")).map(|n| Part::Action(format!("action.{n}"))));
    }
    if row != Some("row.0") || doc.rows.get("row.0").is_some_and(|r| r.text == *shown) {
        return Ok(None);
    }
    Ok(doc.blank.iter().find(|(_, b)| b.text == *shown).map(|(which, _)| Part::Blank(which.clone())))
}

/// All the words of `w` where its picture may have cut them: a card's and a
/// floating menu's. They are what is typed over.
pub fn whole(doc: &ScreenDoc, w: &Widget) -> Option<String> {
    part_of(doc, w).ok()??.of(doc).map(str::to_owned)
}

/// The widgets of a settings dialog the `settings` component places
/// (docs/extensions/game/ui-builder.md "The settings dialog"): the header's icon
/// and lines and the help block. Their words are the doc's; their places
/// are `design.yaml`'s.
pub(crate) fn settings_part(id: &str) -> bool {
    matches!(id, "header.name" | "header.about" | "description") || id.starts_with("art.")
}

/// A settings dialog's own edits, `None` for a widget any doc has: the
/// header's name sets `settings.name`; its about line sets
/// `settings.about`, or the caller's `help` when the dialog takes its
/// about from the row that opens it; the help under the rows sets the
/// help of the row it shows; and none of them moves.
fn apply_settings(
    screen: &str,
    doc: &mut ScreenDoc,
    w: &Widget,
    change: &Change,
) -> Option<Result<(), String>> {
    let id = w.id.as_str();
    if !settings_part(id) {
        return None;
    }
    let st = doc.settings.as_mut()?;
    let text = match change {
        Change::Rect(_) => {
            return Some(Err(format!(
                "refused: {id} sits where the settings dialog puts it (`design.yaml` `components.settings.*` places it)"
            )));
        }
        Change::Text(text) => text,
    };
    if id.starts_with("art.") {
        return Some(Err(format!(
            "refused: {id} is the header's icon (`settings.icon` in {SCREENS_DIR}/{screen}.yaml)"
        )));
    }
    if text.trim().is_empty() {
        return Some(Err(format!("refused: {id} says something in every state")));
    }
    if let Some(new) = slots(text).into_iter().next() {
        return Some(Err(format!("refused: Rust fills no {{{new}}} slot in {id}")));
    }
    match id {
        "header.name" => st.name = Some(text.clone()),
        "header.about" => match (&mut st.about, &mut st.caller) {
            (Some(about), _) => *about = text.clone(),
            (None, Some(caller)) => caller.help = text.clone(),
            (None, None) => {
                return Some(Err(format!(
                    "refused: {screen}'s settings: block has no about and no caller"
                )));
            }
        },
        _ => {
            // The help block shows the focused row's help, wrapped: the
            // row whose help it is now.
            let Kind::Text { text: shown, .. } = &w.kind else {
                return Some(Err(format!("refused: {id} is art, not a text")));
            };
            let words = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
            let shown = words(shown);
            let Some(row) = doc
                .rows
                .values_mut()
                .find(|r| r.help.as_deref().map(words).as_deref() == Some(shown.as_str()))
            else {
                return Some(Err(format!(
                    "refused: no row of {SCREENS_DIR}/{screen}.yaml has the help {shown:?}"
                )));
            };
            row.help = Some(text.clone());
        }
    }
    Some(Ok(()))
}

/// Sets `change` of widget `w` in `doc`, or why not.
pub fn apply(screen: &str, doc: &mut ScreenDoc, w: &Widget, change: &Change) -> Result<(), String> {
    if let Some(r) = apply_settings(screen, doc, w, change) {
        return r;
    }
    let id = w.id.as_str();
    if let Some(part) = doc.part_of(id).map(str::to_owned) {
        *doc = parts::changed(doc, &part, w, change)?;
        return Ok(());
    }
    match change {
        Change::Text(text) => {
            if !matches!(w.kind, Kind::Text { .. }) {
                return Err(format!("refused: {id} is art, not a text"));
            }
            let part = part_of(doc, w)?;
            if text.trim().is_empty() {
                match &part {
                    Some(Part::Blank(_)) => return Err(format!("refused: {id} says something in place of the rows")),
                    Some(Part::Name(_)) => return Err("refused: a card has a name".into()),
                    Some(Part::Action(_)) => return Err("refused: an action has a label".into()),
                    Some(Part::Stats(_) | Part::Help(_)) | None => {}
                }
            }
            let slot = match (label_row(id), &part) {
                (_, Some(part)) => part.slot(doc),
                (Some(row), None) => doc.rows.get_mut(row).map(|r| Slot::Row(&mut r.text)),
                (None, None) => match doc.widgets.get_mut(id) {
                    Some(entry) if entry.prompts.is_some() => {
                        return Err(format!(
                            "refused: {id} is made from its prompts (`prompts:` in {SCREENS_DIR}/{screen}.yaml); \
                             edit them there"
                        ));
                    }
                    Some(entry) => Some(Slot::Widget(&mut entry.text)),
                    None => None,
                },
            };
            let Some(mut slot) = slot else {
                return Err(rust_owned(screen, id));
            };
            let Some(old) = slot.get() else {
                return Err(format!(
                    "refused: {id}'s text is Rust's (its entry in {SCREENS_DIR}/{screen}.yaml has no text)"
                ));
            };
            let (had, has) = (slots(old), slots(text));
            if let Some(gone) = had.difference(&has).next() {
                return Err(format!(
                    "refused: {id}'s {{{gone}}} slot is filled by Rust; keep it in the text"
                ));
            }
            if let Some(new) = has.difference(&had).next() {
                return Err(format!(
                    "refused: Rust fills no {{{new}}} slot in {id} (its slots: {})",
                    had.iter().map(|s| format!("{{{s}}}")).collect::<Vec<_>>().join(", ")
                ));
            }
            slot.set(text.clone());
            Ok(())
        }
        Change::Rect([top, left, bottom, right]) => {
            if matches!(id, "title" | "legend") {
                return Err(format!(
                    "refused: {id} sits where the header layout puts it (`layout:` in {SCREENS_DIR}/{screen}.yaml)"
                ));
            }
            if id.starts_with("row.") {
                return Err(format!(
                    "refused: {id} sits where the list's layout puts it (`layout:` in {SCREENS_DIR}/{screen}.yaml)"
                ));
            }
            let Some(entry) = doc.widgets.get_mut(id) else {
                return Err(rust_owned(screen, id));
            };
            entry.at = Some([*left as _, *top as _]);
            entry.size = Some([(right - left) as _, (top - bottom) as _]);
            Ok(())
        }
    }
}

/// Where a text edit lands: a row's label (always there) or a widget's
/// text (none when Rust makes it).
enum Slot<'a> {
    Row(&'a mut String),
    Widget(&'a mut Option<String>),
}

impl Slot<'_> {
    fn get(&self) -> Option<&String> {
        match self {
            Slot::Row(s) => Some(s),
            Slot::Widget(s) => s.as_ref(),
        }
    }

    fn set(&mut self, text: String) {
        match self {
            Slot::Row(s) => **s = text,
            Slot::Widget(s) => **s = Some(text),
        }
    }
}

/// Widget `id`'s entry in `doc` put back as `base` has it. A settings
/// dialog's header line is its `settings:` block; its help block is the
/// rows' helps.
fn revert_widget(doc: &mut ScreenDoc, base: &ScreenDoc, id: &str) -> Result<(), String> {
    if doc.settings.is_some() && id == "caption" && !base.widgets.contains_key(id) {
        doc.widgets.shift_remove(id);
        return Ok(());
    }
    if doc.settings.is_some() && settings_part(id) {
        match id {
            "header.name" | "header.about" => doc.settings = base.settings.clone(),
            "description" => {
                for (row, r) in doc.rows.iter_mut() {
                    if let Some(b) = base.rows.get(row) {
                        r.help = b.help.clone();
                    }
                }
            }
            _ => return Err(format!("{id} has no entry to revert")),
        }
        return Ok(());
    }
    if let (Some(cards), Some(was)) = (&mut doc.cards, &base.cards) {
        if matches!(id, "cards.help" | "description") {
            for (card, c) in &mut cards.items {
                if let Some(b) = was.items.get(card) {
                    c.help.clone_from(&b.help);
                }
            }
            return Ok(());
        }
        let card = id.strip_suffix(".name").or_else(|| id.strip_suffix(".stats")).map(str::to_owned);
        if let Some(card) = card.or_else(|| label_row(id).map(|row| row.replacen("row.", "card.", 1))) {
            let (Some(c), Some(b)) = (cards.items.get_mut(&card), was.items.get(&card)) else {
                return Err(format!("{id} has no card in the file to revert"));
            };
            if id.ends_with(".stats") {
                c.stats.clone_from(&b.stats);
            } else {
                c.name.clone_from(&b.name);
            }
            return Ok(());
        }
    }
    if let (Some(floating), Some(was), Some(row)) = (&mut doc.floating, &base.floating, label_row(id)) {
        let action = row.replacen("row.", "action.", 1);
        let (Some(a), Some(b)) = (floating.actions.get_mut(&action), was.actions.get(&action)) else {
            return Err(format!("{id} has no action in the file to revert"));
        };
        a.text.clone_from(&b.text);
        return Ok(());
    }
    if let Some(row) = label_row(id) {
        match (doc.rows.get_mut(row), base.rows.get(row)) {
            (Some(d), Some(b)) => *d = b.clone(),
            // What stands in for the rows, on a list with none of its own.
            (None, None) if row == "row.0" && !base.blank.is_empty() => doc.blank = base.blank.clone(),
            _ => return Err(format!("{id} has no row entry to revert")),
        }
        return Ok(());
    }
    match (doc.widgets.get_mut(id), base.widgets.get(id)) {
        (Some(d), Some(b)) => {
            *d = b.clone();
            Ok(())
        }
        _ => Err(format!("{id} has no widget entry to revert")),
    }
}

impl Ours {
    /// Sets the checkout (tests, or a window told where it is); `None`
    /// means there is none.
    pub fn set_checkout(&mut self, checkout: Option<PathBuf>) {
        self.checkout = checkout;
        self.looked = true;
    }

    /// The checkout the files are read from and saved into.
    pub fn checkout_path(&self) -> Option<&Path> {
        self.checkout.as_deref()
    }

    /// The package [`SENT`] is kept in.
    pub fn home(&self) -> Option<&Home> {
        self.home.as_ref()
    }

    /// Takes [`SENT`] from package `home` from now on, with none of the steps
    /// made on another's. Edits not saved are of the package they were made
    /// for, which stays until they are. Whether it is another one now.
    pub fn set_home(&mut self, home: Home) -> bool {
        if self.home.as_ref() == Some(&home) || self.edited(SENT) {
            return false;
        }
        self.home = Some(home);
        self.sent = None;
        self.docs.remove(SENT);
        self.base.remove(SENT);
        self.read.remove(SENT);
        self.changed.remove(SENT);
        self.undo.retain(|s| s.screen != SENT);
        self.redo.retain(|s| s.screen != SENT);
        true
    }

    /// The files a game shows in place of its own to open `screen` as it is
    /// here: its own, and those of every screen with unsaved edits. A screen
    /// the game was not built with has none there.
    pub fn for_the_game(&mut self, screen: &str) -> BTreeMap<String, String> {
        let mut names = self.dirty_screens();
        names.push(screen.to_owned());
        names.retain(|name| data::baked(name).is_some());
        names.into_iter().filter_map(|name| self.look(&name).ok().map(|doc| (name, to_yaml(&doc)))).collect()
    }

    /// Whether `screen` has unsaved edits.
    pub fn edited(&self, screen: &str) -> bool {
        self.docs.get(screen).is_some_and(|doc| self.base.get(screen) != Some(doc))
    }

    /// Screen `screen`'s file: in the checkout, or the package's.
    pub fn file(&self, screen: &str) -> Option<PathBuf> {
        if screen == SENT { self.sent.clone() } else { self.checkout.as_deref().map(|c| file_of(c, screen)) }
    }

    /// The HUD bench and headless API can open before the first UI screen.
    /// An explicit checkout (including an explicit None) takes precedence.
    pub(crate) fn package_checkout(&self) -> Option<PathBuf> {
        if self.looked {
            self.checkout.clone()
        } else {
            find_checkout()
        }
    }

    fn checkout(&mut self) -> Option<PathBuf> {
        if !self.looked {
            self.checkout = find_checkout();
            self.looked = true;
            if let Some(checkout) = self.checkout.clone() {
                self.read_parts(&checkout);
            }
        }
        self.checkout.clone()
    }

    /// A check can be the first operation, before a screen doc is read.
    pub fn art_dir(&mut self) -> Option<PathBuf> {
        self.checkout().map(|root| root.join(ART_DIR))
    }

    #[cfg(feature = "native")]
    fn mtime(path: &Path) -> Option<SystemTime> {
        fs::metadata(path).and_then(|m| m.modified()).ok()
    }

    /// The page's files have no times, and nothing else writes them.
    #[cfg(not(feature = "native"))]
    fn mtime(_path: &Path) -> Option<SystemTime> {
        None
    }

    /// Screen `screen`'s doc as the checkout has it, else as baked.
    fn read(&mut self, screen: &str) -> Result<ScreenDoc, String> {
        if screen == SENT {
            self.sent = self.home.as_ref().and_then(Home::file);
            let at = self.sent.as_deref().and_then(Self::mtime);
            self.read.insert(screen.to_owned(), at);
            let Some(home) = self.home.as_ref().filter(|_| self.sent.is_some()) else { return baked(screen) };
            let text = home.text()?.unwrap_or_default();
            return parse(screen, &text).map_err(|e| format!("{}: {e}", home.id));
        }
        if let Some(c) = self.checkout() {
            let path = file_of(&c, screen);
            if path.fs_is_file() {
                let text = fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                self.read.insert(screen.to_owned(), Self::mtime(&path));
                return parse(screen, &text).map_err(|e| format!("{}: {e}", path.display()));
            }
        }
        self.read.insert(screen.to_owned(), None);
        baked(screen)
    }

    /// Screen `screen`'s doc as shown, read on first use.
    pub fn doc(&mut self, screen: &str) -> Result<&ScreenDoc, String> {
        if !self.docs.contains_key(screen) {
            let doc = self.read(screen)?;
            self.base.insert(screen.to_owned(), doc.clone());
            self.docs.insert(screen.to_owned(), doc);
        }
        Ok(&self.docs[screen])
    }

    /// Screen `screen` as its file is, when that is not how ick comes with it:
    /// what the page gives the visitor for the checkout.
    #[cfg(not(feature = "native"))]
    pub fn changed_file(&self, screen: &str) -> Option<String> {
        let doc = self.docs.get(screen)?;
        (baked(screen).as_ref() != Ok(doc)).then(|| to_yaml(doc))
    }

    /// The docs the views are drawn with: every screen read so far, as
    /// shown. Files on disk show unedited; unread screens are baked.
    pub fn shown(&self) -> Docs {
        self.docs.clone()
    }

    /// Screen `screen`'s doc as shown, without keeping it: a look over every
    /// screen leaves none to poll or to draw with.
    pub fn look(&mut self, screen: &str) -> Result<ScreenDoc, String> {
        match self.docs.get(screen) {
            Some(doc) => Ok(doc.clone()),
            None => self.read(screen),
        }
    }

    /// Every screen read so far, as shown.
    pub fn kept(&self) -> &Docs {
        &self.docs
    }

    /// The same screens with no edit, as their files have them.
    pub fn unedited(&self) -> &Docs {
        &self.base
    }

    /// Sets `change` of widget `w` on `screen` as one undo step (or merged
    /// into the last). The step's label.
    pub fn change(
        &mut self,
        screen: &str,
        w: &Widget,
        change: Change,
        merge: bool,
    ) -> Result<String, String> {
        let before = self.doc(screen)?.clone();
        let mut after = before.clone();
        apply(screen, &mut after, w, &change)?;
        if w.id == "caption" && after.settings.is_some() {
            parse(screen, &to_yaml(&after))?;
        }
        let what = match &change {
            Change::Rect(r) => format!("{} to {r:?}", w.id),
            Change::Text(t) => format!("{} text to {t:?}", w.id),
        };
        let label = format!("{screen}: {what}");
        let key = format!(
            "{screen}:{}:{}",
            w.id,
            matches!(change, Change::Rect(_)) as u8
        );
        if after == before {
            return Ok(label);
        }
        self.docs.insert(screen.to_owned(), after.clone());
        self.redo.clear();
        if merge
            && !self.sealed
            && let Some(last) = self.undo.last_mut()
            && last.merge.as_deref() == Some(key.as_str())
        {
            last.after = after;
            last.label = label.clone();
            return Ok(label);
        }
        self.sealed = false;
        self.undo.push(Step {
            screen: screen.to_owned(),
            before,
            after,
            parts: None,
            label: label.clone(),
            merge: Some(key),
        });
        Ok(label)
    }

    /// Changes `screen`'s doc by `edit` as one undo step, when it is a screen
    /// still: the file's own rules say. `what` is the step's label.
    pub fn edit_doc(
        &mut self,
        screen: &str,
        what: &str,
        edit: impl FnOnce(&mut ScreenDoc) -> Result<(), String>,
    ) -> Result<String, String> {
        let before = self.doc(screen)?.clone();
        let mut after = before.clone();
        edit(&mut after)?;
        parse(screen, &to_yaml(&after))?;
        let label = format!("{screen}: {what}");
        if after == before {
            return Ok(label);
        }
        self.docs.insert(screen.to_owned(), after.clone());
        self.redo.clear();
        self.sealed = true;
        self.undo.push(Step {
            screen: screen.to_owned(),
            before,
            after,
            parts: None,
            label: label.clone(),
            merge: None,
        });
        Ok(label)
    }

    /// Ends the current merge run.
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Puts widget `id` (or the whole screen) back as last read or saved:
    /// the disk's doc when the file changed under unsaved edits.
    pub fn revert(&mut self, screen: &str, id: Option<&str>) -> Result<String, String> {
        let before = self.doc(screen)?.clone();
        let base = self.base[screen].clone();
        if id.is_none() {
            self.changed.remove(screen);
        }
        let after = match id {
            None => base,
            Some(id) => match before.part_of(id) {
                Some(part) => parts::reverted(screen, &before, &base, part)?,
                None => {
                    let mut d = before.clone();
                    revert_widget(&mut d, &base, id)?;
                    d
                }
            },
        };
        let label = match id {
            Some(id) => format!("{screen}: reverted {id}"),
            None => format!("{screen}: reverted the screen"),
        };
        if after == before {
            return Ok(format!("{label} (nothing was edited)"));
        }
        self.docs.insert(screen.to_owned(), after.clone());
        self.redo.clear();
        self.sealed = true;
        self.undo.push(Step {
            screen: screen.to_owned(),
            before,
            after,
            parts: None,
            label: label.clone(),
            merge: None,
        });
        Ok(label)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// The label of each step Undo (`undo`), or Redo, takes, the next one
    /// first.
    pub fn labels(&self, undo: bool) -> impl Iterator<Item = &str> {
        let stack = if undo { &self.undo } else { &self.redo };
        stack.iter().rev().map(|s| s.label.as_str())
    }

    /// Undoes the last step; its label.
    pub fn undo(&mut self) -> Option<String> {
        let s = self.undo.pop()?;
        if let Err(why) = self.replay(&s, true) {
            self.parts_why = Some(why);
            self.undo.push(s);
            return None;
        }
        let label = s.label.clone();
        self.redo.push(s);
        self.sealed = true;
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let s = self.redo.pop()?;
        if let Err(why) = self.replay(&s, false) {
            self.parts_why = Some(why);
            self.redo.push(s);
            return None;
        }
        let label = s.label.clone();
        self.undo.push(s);
        self.sealed = true;
        Some(label)
    }

    /// Drops every unsaved edit and the history.
    pub fn discard(&mut self) {
        self.docs = self.base.clone();
        self.discard_parts();
        self.undo.clear();
        self.redo.clear();
        self.changed.clear();
        self.sealed = true;
    }

    /// Drops `screen`'s unsaved edits and its steps; the other screens'
    /// stay.
    pub fn discard_screen(&mut self, screen: &str) {
        if screen == PARTS {
            self.discard_parts();
        } else if let Some(base) = self.base.get(screen) {
            self.docs.insert(screen.to_owned(), base.clone());
        }
        self.undo.retain(|s| s.screen != screen);
        self.redo.retain(|s| s.screen != screen);
        self.changed.remove(screen);
        self.sealed = true;
    }

    /// Screens whose doc differs from the one last read or saved, and
    /// [`PARTS`] when the kit's parts do.
    pub fn dirty_screens(&self) -> Vec<String> {
        let screens = self
            .docs
            .iter()
            .filter(|(s, d)| self.base.get(*s) != Some(*d))
            .map(|(s, _)| s.clone());
        // Its parts first: a screen does not read without them.
        self.parts_dirty().then(|| PARTS.to_owned()).into_iter().chain(screens).collect()
    }

    pub fn dirty(&self) -> bool {
        !self.dirty_screens().is_empty()
    }

    /// Screens with unsaved edits whose file changed on disk since they
    /// were read: their base is the disk's doc now, so Revert takes it.
    pub fn changed_on_disk(&self) -> Vec<String> {
        self.changed
            .iter()
            .filter(|s| self.base.get(*s) != self.docs.get(*s))
            .cloned()
            .collect()
    }

    /// Writes each edited screen into the checkout's UI package.
    pub fn save(&mut self) -> Result<Vec<PathBuf>, String> {
        let dirty = self.dirty_screens();
        self.save_these(dirty)
    }

    /// Writes `screen` alone, when it is edited, with the kit's parts when it
    /// has one of them: it does not read without.
    pub fn save_screen(&mut self, screen: &str) -> Result<Vec<PathBuf>, String> {
        let parts = self.docs.get(screen).is_some_and(|d| d.parts.values().any(|u| u.part.is_some()));
        let dirty = self.dirty_screens().into_iter().filter(|s| s == screen || (parts && s == PARTS)).collect();
        self.save_these(dirty)
    }

    fn save_these(&mut self, mut dirty: Vec<String>) -> Result<Vec<PathBuf>, String> {
        let mut written = Vec::new();
        if let Some(n) = dirty.iter().position(|s| s == SENT) {
            dirty.remove(n);
            written.extend(self.save_sent()?);
        }
        if dirty.is_empty() {
            return Ok(written);
        }
        let Some(checkout) = self.checkout() else {
            return Err(format!(
                "refused: the editor was not started from an h2recomp checkout (no {UI_MANIFEST} \
                 at or above the working directory or the executable), and our screens' files \
                 live there; the edits stay in memory"
            ));
        };
        #[cfg(feature = "native")]
        in_manifest(&checkout, &dirty)?;

        for screen in dirty {
            let path = file_of(&checkout, &screen);
            if let Some(kept) = self.parts.as_mut().filter(|_| screen == PARTS) {
                content::store::write_atomic(&path, kept.now.to_yaml(None).as_bytes())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                kept.base = Arc::clone(&kept.now);
                self.read.insert(screen, Self::mtime(&path));
                written.push(path);
                continue;
            }
            let doc = self.docs[&screen].clone();
            content::store::write_atomic(&path, to_yaml(&doc).as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            self.read.insert(screen.clone(), Self::mtime(&path));
            self.base.insert(screen.clone(), doc);
            self.changed.remove(&screen);
            written.push(path);
        }
        Ok(written)
    }

    /// Writes [`SENT`] into its package, or takes the file out of it when no
    /// button goes elsewhere any more.
    fn save_sent(&mut self) -> Result<Option<PathBuf>, String> {
        let home = self.home.clone().ok_or("refused: no package is there to keep where the game's buttons go; the edits stay in memory")?;
        let doc = self.docs[SENT].clone();
        home.write(&to_yaml(&doc))?;
        let path = home.file();
        self.sent.clone_from(&path);
        self.read.insert(SENT.to_owned(), path.as_deref().and_then(Self::mtime));
        self.base.insert(SENT.to_owned(), doc);
        self.changed.remove(SENT);
        Ok(path)
    }

    /// Reads every screen read so far again from the checkout: a screen
    /// with unsaved edits keeps them. How many were read.
    pub fn reload(&mut self) -> Result<usize, String> {
        let screens: Vec<String> = self.docs.keys().cloned().collect();
        let mut n = 0;
        for screen in screens {
            let doc = self.read(&screen)?;
            let edited = self.base.get(&screen) != self.docs.get(&screen);
            if edited {
                if self.base.get(&screen) != Some(&doc) {
                    self.changed.insert(screen.clone());
                    // The disk's doc is what Revert takes from now on.
                    self.base.insert(screen.clone(), doc);
                }
                continue;
            }
            self.base.insert(screen.clone(), doc.clone());
            self.docs.insert(screen.clone(), doc);
            self.changed.remove(&screen);
            n += 1;
        }
        Ok(n)
    }

    /// Check screen files at most once per [`POLL`]. A due poll also
    /// lets the preview check package images, even if no YAML changed.
    pub fn poll(&mut self) -> Option<bool> {
        if self.polled.is_some_and(|t| t.elapsed() < POLL) {
            return None;
        }
        self.polled = Some(Instant::now());
        let checkout = self.checkout()?;
        let of_parts = Self::mtime(&file_of(&checkout, PARTS));
        // With parts of its own to save, the file's wait.
        let again = !self.parts_dirty() && self.read.get(PARTS).is_some_and(|was| *was != of_parts);
        if again {
            self.read_parts(&checkout);
        }
        let stale: Vec<String> = self
            .docs
            .keys()
            .filter(|s| {
                let now = self.file(s).and_then(|path| Self::mtime(&path));
                self.read.get(*s).is_some_and(|was| *was != now)
            })
            .cloned()
            .collect();
        let mut shown = again;
        for screen in stale {
            let Ok(doc) = self.read(&screen) else {
                continue;
            };
            if self.base.get(&screen) != self.docs.get(&screen) {
                // The edits stay; the disk's doc is what Revert takes.
                if self.base.get(&screen) != Some(&doc) {
                    self.changed.insert(screen.clone());
                    self.base.insert(screen, doc);
                }
                continue;
            }
            self.base.insert(screen.clone(), doc.clone());
            self.docs.insert(screen, doc);
            shown = true;
        }
        Some(shown)
    }

    /// The edits as `ui.edits` reports them: each edited screen's file and
    /// its doc as YAML.
    pub fn edits_json(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.dirty_screens()
                .into_iter()
                .map(|s| {
                    serde_json::json!({
                        "screen": s,
                        "file": self.file(&s).map(|path| path.display().to_string()),
                        "yaml": self.docs.get(&s).map_or_else(|| self.parts().to_yaml(None), to_yaml),
                    })
                })
                .collect(),
        )
    }
}
