//! The UI Screens tool's edits (docs/extensions/game/ui-builder.md "Editing in the
//! editor"): the selected widget, and edits of the screen shown as a
//! rect or a text by widget id, sent to the screen's sink.
//!
//! - [`ours`]: our screens, whose presentation is `ScreenDoc`s
//!   (`content/ui/screens/<name>.yaml`, `ui_kit::data`), saved into
//!   the checkout the editor was started from.
//! - [`retail`]: the disc's screens, `wgit` tags of `mainmenu.map` or of
//!   the open level ([`super::ingame`]), edited
//!   through the map's tag document and saved with the map. [`retail_tag`]
//!   has its edits past a rect: a block hidden, a block copied, a string
//!   ID set.
//!
//! Every edit goes through [`EditAction`] ([`crate::app::Action::UiEdit`]),
//! so the window and the agent API make the same edits and the same undo
//! steps. The view the checks run on is the edited one.

pub mod ours;
pub mod retail;
pub mod retail_tag;
pub mod tracks;
pub mod view;

use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use crate::app::art_reads::READING;
use crate::app::screen_kit::ui_kit;
use crate::app::screen_kit::ui_kit::parts::IconTo;
use crate::app::screen_kit::ui_kit::animation::{AnimatedView, Phase, Transition};
use crate::app::screen_kit::ui_kit::preview::motion;
use crate::app::screen_kit::ui_kit::preview::{self, Canvas, RetailBlocks, RetailEdits, RetailPlaces};
use crate::app::screen_kit::ui_kit::view::{View, Widget};
use crate::app::screen_kit::ui_kit::views::Options;

use super::{Pick, UiScreens, place_of};
use crate::App;
use crate::app::screen_kit::ui_kit::data::game_links;
use crate::app::ui_flow::sites;

/// What an edit sets on a widget, in UI units (640 by 480, origin at the
/// centre, Y up).
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// `top, left, bottom, right`.
    Rect([i16; 4]),
    Text(String),
}

/// An edit of the screen shown ([`crate::app::Action::UiEdit`]).
#[derive(Clone, Debug, PartialEq)]
pub enum EditAction {
    /// Select a widget by id, or nothing.
    Select(Option<String>),
    /// Move a widget by `dx`, `dy` units (Y up). `merge` joins the last
    /// step of the same widget (a drag, a run of nudges).
    Move {
        id: String,
        dx: i16,
        dy: i16,
        merge: bool,
    },
    /// Give a widget a rect.
    SetRect {
        id: String,
        rect: [i16; 4],
        merge: bool,
    },
    /// Give a text widget a text.
    SetText { id: String, text: String },
    /// Park a retail text or bitmap off screen, as the disc's spare
    /// blocks are ([`retail_tag`]). Of a screen of ours, take off the part
    /// or the icon the widget is of ([`ours::parts`]).
    Hide { id: String },
    /// Append a copy of a retail text, button or bitmap block to its
    /// block; the copy is selected ([`retail_tag`]). Of a screen of ours,
    /// put another of its part or icon beside it.
    Duplicate { id: String },
    /// Set the string ID of a retail title, text or button to the string
    /// named `string` (added to the map when it has none). `shows` is the
    /// stand-in text the picture draws for that string
    /// ([`retail_tag`]).
    SetString {
        id: String,
        string: String,
        shows: Option<String>,
    },
    /// Set the list skin of a retail screen's list, in every pane that
    /// has one ([`retail_tag`]); the skin sets where the scroll arrows sit.
    SetListSkin { skin: i16 },
    /// Set the rows a retail screen's first list shows at once, as the
    /// picture draws them (the package's `set_list_rows`; the tag is not
    /// written).
    SetListRows { rows: i16 },
    /// Set which image of its bitmap a retail bitmap block draws
    /// ([`retail_tag`]).
    SetImage { id: String, image: i16 },
    /// Put our screen on a view of the kit, with these options ([`view`]).
    SetView { view: String, options: Options },
    /// Set an option of the view our screen is on, or put it back to what
    /// the view has with none.
    SetOption { name: String, value: Option<String> },
    /// Put an icon of the catalogue in the header of our settings dialog.
    SetHeader { icon: String },
    /// Put a part of the kit on our screen, its top left corner at `at`; it
    /// is selected.
    AddPart { part: String, at: [i16; 2] },
    /// Put an icon of the catalogue on our screen's page, where it is
    /// selected, or in one of its texts.
    AddIcon { icon: String, to: IconTo },
    /// Make a part of the kit of the widgets `ids` of our screen, in place
    /// of the one of its name.
    MakePart { ids: Vec<String>, name: String, words: String },
    /// Take a part out of the kit, once no screen has it.
    DropPart { name: String },
    /// Set a number of a track the pieces of the game's menus move on, in
    /// the tag that holds it ([`tracks`]). Every piece on it moves so.
    /// `merge` joins the last step of the same number (a drag).
    SetTrack {
        place: motion::Place,
        part: tracks::Part,
        to: f32,
        merge: bool,
    },
    /// Send the button `id` of our screen `screen` to the screen `to`, in
    /// the screen's own file (`super::super::ui_flow`). Any screen of ours,
    /// not only the one shown.
    SetOpen {
        screen: String,
        id: String,
        to: String,
    },
    /// Make the screen `name` in the checkout's package, and send button
    /// `from` (a screen, and the id of a button of it) there.
    NewScreen {
        name: String,
        title: String,
        from: Option<(String, String)>,
    },
    /// Put a widget (or, with none, the whole screen) back as last loaded
    /// or saved, as one undo step.
    Revert(Option<String>),
    /// Write the edits: ours into the checkout, retail with the map. The
    /// text typed into a field is made an edit first ([`TextDraft`]).
    Save,
    /// End the current merge run (a drag let go).
    Seal,
    /// Read our screens' files again from the checkout.
    Reload,
    /// Make the text typed into a widget's field an edit of its widget
    /// ([`TextDraft`]): the field's Enter, or the field let go.
    CommitText,
    /// Drop the text typed into the field: it shows the widget's text
    /// again (the field's Escape).
    DropText,
}

/// Which sink a pick's edits go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sink {
    Ours,
    Retail,
}

impl Sink {
    pub fn of(pick: &Pick) -> Sink {
        match pick {
            Pick::Native { .. } => Sink::Ours,
            Pick::Retail { .. } => Sink::Retail,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Sink::Ours => "ours",
            Sink::Retail => "retail",
        }
    }
}

/// The tool's edit state.
#[derive(Default)]
pub struct UiEdit {
    /// The selected widget of the screen shown.
    pub selected: Option<String>,
    /// Our screens' documents, edits and history.
    pub ours: ours::Ours,
    /// Each retail screen's widgets as the disc has them, by tag: what
    /// the map's moved fields are read against.
    pub(super) retail_base: BTreeMap<String, View>,
    /// Retail widgets moved in the map's tag document, by tag.
    pub(super) places: BTreeMap<String, RetailPlaces>,
    /// Each edited retail screen's pane blocks as the map's tag document
    /// has them, by tag ([`retail_tag`]); none while they are the disc's.
    pub(super) blocks: BTreeMap<String, RetailBlocks>,
    /// The tracks the menus of the open map play, as its tag document has
    /// them ([`tracks`]); empty while they are the disc's.
    pub(super) tracks: BTreeMap<motion::Place, tags::ui::Animation>,
    /// What differs from the loaded map in each retail screen, by tag.
    pub(super) changes: BTreeMap<String, retail_tag::Changes>,
    /// Stand-in texts by string ID name: what the picture draws for a
    /// string the game's code answers at run time. Not saved.
    pub stand_ins: BTreeMap<String, String>,
    /// [`UiEdit::stand_ins`] by the string IDs the open map gives them.
    pub(super) texts: BTreeMap<u32, String>,
    /// The rows a retail screen's first list shows at once, by tag, as a
    /// `set_list_rows` edit gave them (the picture draws them; the tag is
    /// not written). Cleared by reverting the whole screen.
    pub(super) list_rows: BTreeMap<String, i16>,
    /// Why the last edit did nothing, if it didn't. Cleared when another
    /// screen shows: it was about that one.
    pub last_error: Option<String>,
    /// [`UiEdit::last_error`] was a save's: its edits stay, in memory.
    pub last_error_saving: bool,
    /// The last edit was where a button goes, on whatever screen: Undo is
    /// of our files then, the game's screen shown or not
    /// ([`App::ui_sink`]).
    pub(super) links: bool,
    /// The text field's buffer ([`TextDraft`]).
    draft: Option<TextDraft>,
    /// Fills of the field so far ([`TextDraft::generation`]).
    fills: u64,
}

/// Text typed into a widget's field (the inspector's, or the one over the
/// picture) and not yet an edit: the screen and widget it was filled
/// from, the widget's text then, and the text now. The field's buffer
/// lives here, not in the window, so Save, Undo, a close, another widget
/// and another screen make it an edit first ([`App::ui_commit_text`]),
/// and it counts as unsaved ([`UiEdit::dirty_screens`]). A field is bound
/// to its screen and widget together: two screens' `title`s are two
/// fields.
#[derive(Clone, Debug, PartialEq)]
pub struct TextDraft {
    pub pick: Pick,
    pub id: String,
    /// The widget's text when the field was filled (or last committed).
    pub from: String,
    /// The text in the field.
    pub text: String,
    /// Which fill this is: the window names the field by it, so a refill
    /// (after an undo, a revert, another widget or screen) is a new field
    /// and drops what the old one held.
    pub generation: u64,
}

impl TextDraft {
    /// The field says something other than the widget did.
    pub fn edited(&self) -> bool {
        self.text != self.from
    }
}

impl UiEdit {
    /// Lets go of what was read of retail screen `tag`: its map is not
    /// the one shown any more.
    pub(super) fn forget_retail(&mut self, tag: &str) {
        self.retail_base.remove(tag);
        self.places.remove(tag);
        self.blocks.remove(tag);
        self.changes.remove(tag);
        self.list_rows.remove(tag);
    }

    /// The text field of widget `id` on `pick`, whose text is `shown`: the
    /// draft kept for it, else a fresh one. A draft of another screen or
    /// widget is replaced (they are committed first, as they go), and so
    /// is one not typed into once the widget's text changed under it (an
    /// undo, a revert, a reload).
    pub fn text_field(&mut self, pick: &Pick, id: &str, shown: &str) -> &mut TextDraft {
        let keep = self
            .draft
            .as_ref()
            .is_some_and(|d| d.pick == *pick && d.id == id && (d.edited() || d.from == shown));
        if !keep {
            self.fills += 1;
            self.draft = Some(TextDraft {
                pick: pick.clone(),
                id: id.to_owned(),
                from: shown.to_owned(),
                text: shown.to_owned(),
                generation: self.fills,
            });
        }
        self.draft.as_mut().expect("just filled")
    }

    /// The text typed into the field and not yet an edit, if any.
    pub fn pending_text(&self) -> Option<&TextDraft> {
        self.draft.as_ref().filter(|d| d.edited())
    }

    /// Drops the field's text: the next frame fills it from its widget.
    pub fn drop_text(&mut self) {
        self.draft = None;
    }

    /// Our screens with unsaved edits: the docs that differ from their
    /// files, and the screen whose field holds typed text.
    pub fn dirty_screens(&self) -> Vec<String> {
        let mut out = self.ours.dirty_screens();
        if let Some(TextDraft { pick: Pick::Native { screen, .. }, .. }) = self.pending_text()
            && !out.contains(screen)
        {
            out.push(screen.clone());
            out.sort();
        }
        out
    }

    /// Any of our screens has unsaved edits ([`UiEdit::dirty_screens`]).
    pub fn dirty(&self) -> bool {
        !self.dirty_screens().is_empty()
    }

    /// Retail screen `tag`'s edits as the picture takes them: the moved
    /// widgets, the edited pane's blocks and the stand-in texts.
    pub(super) fn retail_edits(&self, tag: &str) -> RetailEdits {
        RetailEdits {
            places: self.places.get(tag).cloned().unwrap_or_default(),
            blocks: self.blocks.get(tag).cloned(),
            list_rows: self.list_rows.get(tag).copied(),
            texts: self.texts.clone(),
            ..RetailEdits::default()
        }
    }
}

/// A retail screen as the tool draws it: pane [`retail::PANE`], the tag's
/// own texts, no cells, no footer, in the sample variant `sample` names
/// (none: the plain sample).
pub(super) fn retail_pick<'a>(tag: &'a str, sample: Option<&'a str>) -> preview::Retail<'a> {
    preview::Retail {
        tag,
        pane: retail::PANE,
        text: &no_text,
        cells: &[],
        footer: None,
        rows: None,
        sample,
    }
}

/// No string id answered by the tool: every text is the tag's own.
fn no_text(_: u32) -> Option<String> {
    None
}

/// One frame of a transition filmstrip: its tick, its time and where it
/// sits in the strip (left edge, width in pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilmFrame {
    pub tick: u32,
    pub seconds: f32,
    pub x: u32,
    pub w: u32,
}

impl UiScreens {
    /// The resting view of the screen shown: ours, or a retail screen's
    /// widgets (the disc's, with the map's moves).
    pub fn edit_view(&mut self) -> Option<&View> {
        let shot = self.shot()?;
        shot.view.as_ref().or(shot.retail_view.as_ref())
    }

    /// Widget `id` of [`UiScreens::edit_view`], with its own words for editing.
    pub fn edit_widget(&mut self, id: &str) -> Result<Widget, String> {
        let missing = "nothing is shown with widgets: pick a screen (a retail one needs the disc)";
        let shot = self.shot().ok_or(missing)?;
        let view = shot.view.as_ref().or(shot.retail_view.as_ref()).ok_or(missing)?;
        let mut widget = view.widget(id).cloned().ok_or_else(|| {
            format!(
                "{} has no widget {id:?} (ui.widgets lists them)",
                view.screen
            )
        })?;
        if let (super::Kind::Text { text, .. }, Some(source)) = (&mut widget.kind, shot.source_words.get(id)) {
            text.clone_from(source);
        }
        Ok(widget)
    }

    /// Widget `id`'s JSON, as `ui.widgets` lists it (rect in UI units and
    /// pixels), from the resting edited view.
    pub fn edit_widget_json(&mut self, id: &str) -> Option<serde_json::Value> {
        let json = self.edit_view()?.json();
        json["widgets"]
            .as_array()?
            .iter()
            .find(|w| w["id"] == id)
            .cloned()
    }

    /// Draws again after the edits changed outside an edit (discarded).
    pub fn redraw_edits(&mut self) {
        self.redraw();
    }

    /// Goes back to rest, for an edit: edits are made on the resting pose.
    pub(super) fn rest_for_edit(&mut self) {
        if self.animation != Phase::Rest {
            self.animation = Phase::Rest;
        }
        self.redraw();
    }

    /// Retail screen `tag`'s widgets as the disc has them (pane
    /// [`retail::PANE`]).
    pub(super) fn retail_base_view(&mut self, tag: &str) -> Result<View, String> {
        let read = self.drawn(("a screen's own widgets", place_of(&tag)), |s| {
            let d = s.disc_of(tag).context("retail screens need the disc")?;
            d.retail_view(&retail_pick(tag, None), &RetailPlaces::new())
        });
        read.ok_or(READING)?.map_err(|e| format!("{tag}: {e:#}"))
    }

    /// The edited docs our screens are drawn with.
    pub(super) fn shown_docs(&self) -> ours::Docs {
        self.edit.ours.shown()
    }

    /// Transition `t` of the screen shown (ours only) as a filmstrip of
    /// `n` frames from its start to its end, each labelled with its time.
    pub fn filmstrip(&mut self, t: Transition, n: usize) -> Result<(Canvas, Vec<FilmFrame>)> {
        let Some(Pick::Native { state, .. }) = self.pick.clone() else {
            anyhow::bail!("a filmstrip is of our screens: a retail screen has no transition here");
        };
        anyhow::ensure!((1..=32).contains(&n), "frames: 1 to 32, not {n}");
        let docs = self.shown_docs();
        let spec = self.spec().context("no page")?;
        let disc = self.disc();
        let from = match disc {
            Some(d) => preview::From::Disc(d),
            None => preview::From::Synthetic,
        };
        let src = from.source();
        let view = ours::with_docs(&docs, || from.view(&spec, &state))?;
        let mut animated = AnimatedView::new(view, spec.animation, spec.dialog.is_some());
        let ticks = t.frames(n);
        let frames: Vec<(String, Canvas)> = ticks
            .iter()
            .map(|&tick| {
                let v = animated.seek(t.phase(tick));
                (
                    format!("{} t{:.2}s", t.name(), Transition::seconds(tick)),
                    preview::render_view(v, src),
                )
            })
            .collect();
        let (strip, at) = preview::filmstrip(&frames);
        let info = ticks
            .iter()
            .zip(at)
            .map(|(&tick, [x, w])| FilmFrame {
                tick,
                seconds: Transition::seconds(tick),
                x,
                w,
            })
            .collect();
        Ok((strip, info))
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// [`crate::app::Action::UiEdit`]: runs the edit; a refusal or failure
    /// goes to the log and to `ui_screens.edit.last_error`.
    pub(crate) fn run_ui_edit(&mut self, a: EditAction) {
        let saving = a == EditAction::Save;
        let link = matches!(a, EditAction::SetOpen { .. } | EditAction::NewScreen { .. });
        if !matches!(a, EditAction::Select(_) | EditAction::Seal | EditAction::Save | EditAction::DropText) {
            self.menus.words_last = false;
            self.ui_screens.edit.links &= link;
        }
        match self.ui_edit(a) {
            Ok(Some(line)) => {
                self.ui_screens.edit.last_error = None;
                self.ui_screens.edit.links |= link;
                self.info(line);
            }
            Ok(None) => self.ui_screens.edit.last_error = None,
            Err(e) => {
                self.ui_screens.edit.last_error = Some(e.clone());
                self.ui_screens.edit.last_error_saving = saving;
                self.error(e);
            }
        }
    }

    /// Makes the text typed into the field ([`TextDraft`]) an edit of its
    /// own widget: the step's line, none when nothing was typed. Refused
    /// while its screen is not the one shown, or by the sink; the text
    /// stays in the field then.
    pub(crate) fn ui_commit_text(&mut self) -> Result<Option<String>, String> {
        let Some(d) = self.ui_screens.edit.pending_text().cloned() else {
            return Ok(None);
        };
        if self.ui_screens.pick.as_ref() != Some(&d.pick) {
            return Err(format!(
                "{}: the text typed for it ({:?}) is of a screen not shown",
                d.id, d.text
            ));
        }
        self.ui_screens.rest_for_edit();
        let line = self.ui_change(&d.pick, &d.id, Change::Text(d.text.clone()), false)?;
        // The field stays as it is (it may still be typed in): what it
        // says is the widget's text now.
        if let Some(kept) = self.ui_screens.edit.draft.as_mut() {
            kept.from = d.text;
        }
        Ok(line)
    }

    /// Commits the typed text as its field goes (another widget, another
    /// screen). Text the sink refuses is dropped, and the Log keeps it
    /// with why.
    pub(crate) fn ui_settle_text(&mut self) {
        match self.ui_commit_text() {
            Ok(Some(line)) => self.info(line),
            Ok(None) => {}
            Err(e) => {
                let typed = self.ui_screens.edit.draft.take().map(|d| d.text).unwrap_or_default();
                self.error(format!("not kept: the text typed ({typed:?}): {e}"));
            }
        }
    }

    /// Whose edits Undo and Save are of: the screen's that is shown, or our
    /// files' while the last edit was where a button of any screen goes.
    pub(crate) fn ui_sink(&self) -> Option<Sink> {
        let edit = &self.ui_screens.edit;
        if edit.links && (edit.ours.can_undo() || edit.ours.can_redo()) {
            return Some(Sink::Ours);
        }
        self.ui_screens.pick.as_ref().map(Sink::of)
    }

    /// Whether Save has something to write for what is shown: with a screen
    /// of the game, its map's edits or a changed link of its buttons.
    pub(crate) fn ui_unsaved(&self) -> bool {
        match self.ui_sink() {
            Some(Sink::Ours) if self.ui_screens.edit.dirty() => true,
            _ => matches!(self.ui_screens.pick, Some(Pick::Retail { .. })) && self.session.is_dirty(),
        }
    }

    /// Writes what is edited: our files, and the map for a screen of the
    /// game.
    fn ui_save(&mut self) -> Result<Option<String>, String> {
        let shown = self.ui_screens.pick.as_ref().map(Sink::of);
        let sink = self.ui_sink().ok_or("no screen is shown: pick one first")?;
        let mut said = None;
        if sink == Sink::Ours {
            // What the field shows is saved, or nothing is.
            let written = self.ui_save_ours()?;
            said = Some(match written.len() {
                0 => "no edits of our screens to save".to_owned(),
                #[cfg(not(feature = "native"))]
                n => format!("kept {n} changed screen{} in this browser: Export gives you a screen's file", if n == 1 { "" } else { "s" }),
                #[cfg(feature = "native")]
                n => format!("saved {n} screen file{}: {}", if n == 1 { "" } else { "s" }, written.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")),
            });
        }
        if shown == Some(Sink::Retail) && (sink == Sink::Retail || self.session.is_dirty()) {
            self.ui_commit_text()?;
            self.run(crate::app::Action::Save);
        }
        Ok(said)
    }

    /// Writes our screens' edits, the typed text made one first: the
    /// files written. Text the sink refuses stops the save and stays.
    pub(crate) fn ui_save_ours(&mut self) -> Result<Vec<std::path::PathBuf>, String> {
        self.ui_commit_text()?;
        self.ui_written(ours::Ours::save)
    }

    /// Runs `save`, with the package there that the game's buttons are sent
    /// elsewhere by, when it is to be written.
    fn ui_written(&mut self, save: impl FnOnce(&mut ours::Ours) -> Result<Vec<std::path::PathBuf>, String>) -> Result<Vec<std::path::PathBuf>, String> {
        let ours = &self.ui_screens.edit.ours;
        let home = ours.home().filter(|_| ours.edited(ours::SENT)).map(|home| home.id.clone());
        if let Some(id) = &home {
            self.save_package(Some(id))?;
        }
        let written = save(&mut self.ui_screens.edit.ours);
        if home.is_some() {
            self.packages_changed();
        }
        self.ui_screens.redraw();
        written
    }

    /// The buttons of the game's menus that go elsewhere are read from, and
    /// kept in, the package edits go to.
    pub(crate) fn ui_links_home(&mut self) {
        let home = ours::Home { data: self.data_root(), id: self.patch_package(None) };
        if self.ui_screens.edit.ours.set_home(home) {
            self.ui_screens.forget_flow();
        }
    }

    /// How the screens link together now.
    pub fn ui_flow(&mut self) -> std::sync::Arc<crate::app::ui_flow::Graph> {
        self.ui_links_home();
        self.ui_screens.flow()
    }

    /// Why Save is off for the screen shown, when it is one of ours with
    /// edits and Studio has no checkout to write it into: File > Save and
    /// the inspector's Save say so, and the edits stay in memory.
    pub fn ui_save_off(&self) -> Option<&'static str> {
        let ours = self.ui_sink() == Some(Sink::Ours);
        let edit = &self.ui_screens.edit;
        let dirty = edit.dirty_screens().iter().any(|s| s != ours::SENT);
        (ours && dirty && edit.ours.checkout_path().is_none()).then_some(
            "Our screens save into the h2recomp checkout ick was started from, and it was not \
             started from one: the edits stay in memory",
        )
    }

    /// The screen the typed text is of, while text is typed into a field
    /// of one of ours.
    fn typed_screen(&self) -> Option<&str> {
        match self.ui_screens.edit.pending_text().map(|d| &d.pick) {
            Some(Pick::Native { screen, .. }) => Some(screen.as_str()),
            _ => None,
        }
    }

    /// Writes `screen`'s edits alone (the unsaved-edits list's row), its
    /// typed text made one first.
    pub(crate) fn ui_save_screen(&mut self, screen: &str) -> Result<Vec<std::path::PathBuf>, String> {
        if self.typed_screen() == Some(screen) {
            self.ui_commit_text()?;
        }
        self.ui_written(|ours| ours.save_screen(screen))
    }

    /// Drops `screen`'s edits alone, its typed text with them.
    pub(crate) fn ui_discard_screen(&mut self, screen: &str) {
        if self.typed_screen() == Some(screen) {
            self.ui_screens.edit.drop_text();
        }
        self.ui_screens.edit.ours.discard_screen(screen);
        self.ui_screens.redraw();
    }

    /// Sends the button `id` of `screen` to `to`: a screen of ours, and one
    /// the button may open. A button of the game's may go to a few of the
    /// game's own too.
    fn ui_set_open(&mut self, screen: &str, id: &str, to: &str) -> Result<String, String> {
        let ours = game_links::find(screen, id).is_some()
            || ui_kit::screens::NAMES.contains(&to)
            || self.ui_screens.made.iter().any(|n| n == to)
            || ui_kit::screen_registry::is_sheet_screen(to)
            || ui_kit::data::links::opened(to);
        if !ours {
            return Err(format!("{to} is not a screen of ours: a button of ours opens those"));
        }
        let (file, site) = self.ui_link_site(screen, id)?;
        let line = self.ui_screens.edit.ours.edit_doc(&file, &format!("{} goes to {to}", site.id()), |doc| sites::set(doc, &site, to))?;
        self.ui_screens.redraw();
        Ok(line)
    }

    /// The doc and the entry of it that say where the button `id` of `screen`
    /// goes: the screen's own file, `links.yaml` for a screen with none, or
    /// the package's for a button of the game's.
    fn ui_link_site(&mut self, screen: &str, id: &str) -> Result<(String, sites::Site), String> {
        if game_links::find(screen, id).is_some() {
            self.ui_links_home();
            return Ok((ours::SENT.to_owned(), sites::Site::Game(format!("{screen} {id}"))));
        }
        let own = ui_kit::data::baked(screen).is_some() || self.ui_screens.made.iter().any(|n| n == screen);
        let (file, entry) = if own { (screen, id.to_owned()) } else { (ours::SHARED, format!("{screen} {id}")) };
        let found = sites::find(self.ui_screens.edit.ours.doc(file)?, &entry);
        let found = found.ok_or_else(|| format!("{} does not say where {id} of {screen} goes", ours::path_of(file)))?;
        Ok((file.to_owned(), found.site))
    }

    #[cfg(feature = "native")]
    fn ui_new_screen(&mut self, name: &str, title: &str, from: Option<(String, String)>) -> Result<String, String> {
        use crate::app::ui_flow::made::{self, Does};
        // What has to be there for the button is known before a file is made.
        if let Some((screen, id)) = &from {
            let (file, site) = self.ui_link_site(screen, id)?;
            sites::takes(&file, &site, name)?;
        }
        let made = made::make(self, name, title, &[("Close".to_owned(), Does::Act("close".to_owned()))]).map_err(made::Not::words)?;
        if let Some((screen, id)) = from {
            self.ui_set_open(&screen, &id, name)?;
        }
        Ok(format!("made {}", made.file.display()))
    }

    #[cfg(not(feature = "native"))]
    fn ui_new_screen(&mut self, _name: &str, _title: &str, _from: Option<(String, String)>) -> Result<String, String> {
        Err("refused: a new screen is a file of the checkout, which a browser has none of".to_owned())
    }

    fn ui_edit(&mut self, a: EditAction) -> Result<Option<String>, String> {
        // These name their own screen: none need be shown.
        let a = match a {
            EditAction::SetOpen { screen, id, to } => return self.ui_set_open(&screen, &id, &to).map(Some),
            EditAction::NewScreen { name, title, from } => return self.ui_new_screen(&name, &title, from).map(Some),
            EditAction::Save => return self.ui_save(),
            EditAction::DropPart { name } => {
                let line = self.ui_screens.edit.ours.drop_part(&name)?;
                self.ui_screens.redraw();
                return Ok(Some(line));
            }
            a => a,
        };
        let pick = self
            .ui_screens
            .pick
            .clone()
            .ok_or("no screen is shown: pick one first")?;
        let sink = Sink::of(&pick);
        match a {
            EditAction::SetOpen { .. } | EditAction::NewScreen { .. } | EditAction::Save | EditAction::DropPart { .. } => Ok(None),
            EditAction::Select(None) => {
                self.ui_settle_text();
                self.ui_screens.edit.selected = None;
                Ok(None)
            }
            EditAction::Select(Some(id)) => {
                self.ui_screens.edit_widget(&id)?;
                // The text typed into the last widget's field is its own.
                if self.ui_screens.edit.selected.as_deref() != Some(id.as_str()) {
                    self.ui_settle_text();
                }
                self.ui_screens.edit.selected = Some(id);
                Ok(None)
            }
            EditAction::Move { id, dx, dy, merge } => {
                self.ui_screens.rest_for_edit();
                let [t, l, b, r] = self.ui_screens.edit_widget(&id)?.rect;
                let rect = [
                    t.saturating_add(dy),
                    l.saturating_add(dx),
                    b.saturating_add(dy),
                    r.saturating_add(dx),
                ];
                self.ui_change(&pick, &id, Change::Rect(rect), merge)
            }
            EditAction::SetRect { id, rect, merge } => {
                let [t, l, b, r] = rect;
                if t < b || r < l {
                    return Err(format!(
                        "{id}: a rect is top, left, bottom, right with top >= bottom and right >= left, not {rect:?}"
                    ));
                }
                self.ui_screens.rest_for_edit();
                self.ui_change(&pick, &id, Change::Rect(rect), merge)
            }
            EditAction::SetText { id, text } => {
                self.ui_screens.rest_for_edit();
                self.ui_change(&pick, &id, Change::Text(text), false)
            }
            EditAction::Hide { id } => {
                if let Some(line) = self.ui_take_part(&pick, &id)? {
                    return Ok(Some(line));
                }
                let tag = retail_tag::retail_only(&pick, "hiding a widget")?;
                self.ui_screens.rest_for_edit();
                let widget = self.ui_screens.edit_widget(&id)?;
                let line = self.ui_retail_hide(tag, &widget)?;
                if self.ui_screens.edit.selected.as_deref() == Some(id.as_str()) {
                    self.ui_screens.edit.selected = None;
                }
                self.ui_screens.redraw();
                Ok(Some(line))
            }
            EditAction::Duplicate { id } => {
                if let Some(line) = self.ui_copy_part(&pick, &id)? {
                    return Ok(Some(line));
                }
                let tag = retail_tag::retail_only(&pick, "copying a widget")?;
                self.ui_screens.rest_for_edit();
                let widget = self.ui_screens.edit_widget(&id)?;
                let (copy, line) = self.ui_retail_copy(tag, &widget)?;
                self.ui_screens.edit.selected = Some(copy);
                self.ui_screens.redraw();
                Ok(Some(line))
            }
            EditAction::SetString { id, string, shows } => {
                let tag = retail_tag::retail_only(&pick, "setting a string ID")?;
                self.ui_screens.rest_for_edit();
                let line = self.ui_retail_set_string(tag, &id, &string, shows)?;
                self.ui_screens.redraw();
                Ok(Some(line))
            }
            EditAction::SetListSkin { skin } => {
                let tag = retail_tag::retail_only(&pick, "setting a list's skin")?;
                self.ui_screens.rest_for_edit();
                let line = self.ui_retail_set_skin(tag, skin)?;
                self.ui_screens.redraw();
                Ok(Some(line))
            }
            EditAction::SetListRows { rows } => {
                retail_tag::retail_only(&pick, "setting a list's rows")?;
                let max = ui_kit::retail_edits::MAX_ROWS;
                if !(1..=max).contains(&rows) {
                    return Err(format!("rows: {rows} is not 1 to {max}"));
                }
                let Pick::Retail { tag, .. } = &pick else { unreachable!() };
                self.ui_screens.edit.list_rows.insert(tag.clone(), rows);
                self.ui_screens.rest_for_edit();
                self.ui_screens.redraw();
                Ok(Some(format!("{tag}: list shows {rows} rows")))
            }
            EditAction::SetImage { id, image } => {
                let tag = retail_tag::retail_only(&pick, "setting a bitmap's image")?;
                self.ui_screens.rest_for_edit();
                let line = self.ui_retail_set_image(tag, &id, image)?;
                self.ui_screens.redraw();
                Ok(Some(line))
            }
            EditAction::SetView { view, options } => self.ui_set_view(&pick, &view, options).map(Some),
            EditAction::SetOption { name, value } => self.ui_set_option(&pick, &name, value.as_deref()).map(Some),
            EditAction::SetHeader { icon } => self.ui_set_header(&pick, &icon).map(Some),
            EditAction::AddPart { part, at } => self.ui_add_part(&pick, &part, at).map(Some),
            EditAction::AddIcon { icon, to } => self.ui_add_icon(&pick, &icon, &to).map(Some),
            EditAction::MakePart { ids, name, words } => self.ui_make_part(&pick, &ids, &name, &words).map(Some),
            EditAction::SetTrack { place, part, to, merge } => {
                let tag = retail_tag::retail_only(&pick, "changing how it moves")?;
                self.ui_set_track(tag, place, part, to, merge).map(Some)
            }
            EditAction::Revert(id) => {
                // The typed text of what goes back goes with it.
                if id.is_none()
                    || self.ui_screens.edit.draft.as_ref().is_some_and(|d| Some(&d.id) == id.as_ref())
                {
                    self.ui_screens.edit.drop_text();
                }
                let line = match (sink, &pick) {
                    (Sink::Ours, Pick::Native { screen, .. }) => {
                        self.ui_screens.edit.ours.revert(screen, id.as_deref())?
                    }
                    (_, Pick::Retail { tag, .. }) => {
                        if id.is_none() {
                            self.ui_screens.edit.list_rows.remove(tag);
                        }
                        self.ui_retail_revert(tag, id.as_deref())?
                    }
                    _ => unreachable!("the sink follows the pick"),
                };
                self.ui_screens.redraw();
                Ok(Some(line))
            }
            EditAction::Seal => {
                self.ui_screens.edit.ours.seal();
                if sink == Sink::Retail && self.tags.is_open() {
                    self.run_map_tag(crate::app::TagAction::Seal);
                }
                Ok(None)
            }
            EditAction::Reload => {
                // Typed text is an unsaved edit: it stays over the file.
                self.ui_commit_text()?;
                self.ui_screens.forget_flow();
                let n = self.ui_screens.edit.ours.reload()?;
                self.ui_screens.sync_package_art();
                self.ui_screens.redraw();
                Ok(Some(format!("read {n} screen files again")))
            }
            EditAction::CommitText => self.ui_commit_text(),
            EditAction::DropText => {
                self.ui_screens.edit.drop_text();
                Ok(None)
            }
        }
    }

    /// Sends `change` of widget `id` to the pick's sink, then redraws.
    fn ui_change(
        &mut self,
        pick: &Pick,
        id: &str,
        change: Change,
        merge: bool,
    ) -> Result<Option<String>, String> {
        let widget = self.ui_screens.edit_widget(id)?;
        let line = match pick {
            Pick::Native { screen, .. } => {
                self.ui_screens
                    .edit
                    .ours
                    .change(screen, &widget, change, merge)?
            }
            Pick::Retail { tag, .. } => self.ui_retail_change(tag, &widget, change, merge)?,
        };
        self.ui_screens.edit.selected = Some(id.to_owned());
        self.ui_screens.redraw();
        // A drag sends a step every frame: only its first is logged.
        Ok((!merge).then_some(line))
    }

    /// Undo or redo in the UI Screens tool: our screens' history, or the
    /// map's tag document for a retail screen. Whether a step was there.
    /// Text typed into the field is made a step first, so Undo takes it
    /// back; text the sink refuses is the step Undo drops. The field is
    /// filled again from what the step put back.
    pub(crate) fn ui_undo_redo(&mut self, undo: bool) -> bool {
        if self.ui_screens.edit.pending_text().is_some()
            && let Err(e) = self.ui_commit_text()
        {
            if !undo {
                return false;
            }
            let typed = self.ui_screens.edit.draft.take().map(|d| d.text).unwrap_or_default();
            self.info(format!("undid the text typed ({typed:?}), which was not kept: {e}"));
            return true;
        }
        let label = match (self.ui_sink(), self.ui_screens.pick.clone()) {
            (Some(Sink::Ours), _) => {
                let s = &mut self.ui_screens.edit.ours;
                if undo { s.undo() } else { s.redo() }
            }
            (_, Some(Pick::Retail { tag, .. })) => {
                self.sync_tags();
                let r = if undo {
                    self.tags.undo()
                } else {
                    self.tags.redo()
                };
                self.push_tag_patches();
                self.ui_retail_refresh(&tag);
                r
            }
            _ => None,
        };
        match label {
            Some(l) => {
                self.ui_screens.edit.drop_text();
                self.ui_screens.redraw();
                // What the selected text reads now, so the line says what
                // came back rather than only what went.
                let now = self
                    .ui_screens
                    .edit
                    .selected
                    .clone()
                    .and_then(|id| Some((self.ui_screens.edit_widget(&id).ok()?.text()?.to_owned(), id)))
                    .map(|(text, id)| format!("; {id} reads {text:?}"))
                    .unwrap_or_default();
                self.info(format!("{} {l}{now}", if undo { "undid" } else { "redid" }));
                true
            }
            None => false,
        }
    }

    /// The UI Screens tool can undo (`redo` false) or redo; typed text is
    /// a step to undo.
    pub(crate) fn ui_can_undo_redo(&self, redo: bool) -> bool {
        if !redo && self.ui_screens.edit.pending_text().is_some() {
            return true;
        }
        match self.ui_sink() {
            Some(Sink::Ours) => {
                let s = &self.ui_screens.edit.ours;
                if redo { s.can_redo() } else { s.can_undo() }
            }
            Some(Sink::Retail) => {
                if redo {
                    self.tags.can_redo()
                } else {
                    self.tags.can_undo()
                }
            }
            None => false,
        }
    }

    /// The edits as `ui.edits` reports them: the sink of the screen shown,
    /// its edits, and whether anything is unsaved.
    pub fn ui_edits_json(&self) -> serde_json::Value {
        let sink = self.ui_screens.pick.as_ref().map(|p| Sink::of(p).name());
        let retail: serde_json::Map<String, serde_json::Value> = self
            .ui_screens
            .edit
            .places
            .iter()
            .filter(|(_, p)| !p.is_empty())
            .map(|(tag, p)| (tag.clone(), serde_json::json!(p)))
            .collect();
        let blocks: serde_json::Map<String, serde_json::Value> = self
            .ui_screens
            .edit
            .changes
            .iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(tag, c)| (tag.clone(), c.json()))
            .collect();
        let edited = !retail.is_empty() || !blocks.is_empty();
        serde_json::json!({
            "sink": sink,
            "selected": self.ui_screens.edit.selected,
            "ours": self.ui_screens.edit.ours.edits_json(),
            "ours_dirty": self.ui_screens.edit.dirty(),
            "typed": self.ui_screens.edit.pending_text().map(|d| serde_json::json!({"id": d.id, "text": d.text})),
            "retail": retail,
            "retail_blocks": blocks,
            "stand_ins": self.ui_screens.edit.stand_ins,
            "retail_dirty": edited && self.session.is_dirty(),
            "checkout": self.ui_screens.edit.ours.checkout_path().map(|p| p.display().to_string()),
            "changed_on_disk": self.ui_screens.edit.ours.changed_on_disk(),
        })
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
