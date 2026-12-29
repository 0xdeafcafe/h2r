//! What is edited in the browser and not saved, under the native build's
//! names (`app/pending_edits.rs`): the open map's level and its tags, each
//! script of the level with text it does not have, its cinematics, its
//! Firefight and Siege setups, our menus' screens, the skull set and the
//! campaign that are open, the open font and short film, string drafts, and each material, game
//! type script, sound and picture of the visitor's own. Nothing waits on
//! these here: a map with edits is asked about as another opens
//! (`web::shell`), and a document as its tab closes.

use super::game_setup::{MapMode, Saved, SetupAction};
use super::material::MaterialAction;
use super::mixes::MixAction;
use super::shell::{Doc, LinkPage};
use super::{Action, App, CinematicAction, Refused};
use crate::web::start::Ask;

/// What Save all does.
pub const SAVE_ALL: &str = "Saves every open edit. The level, its cinematics and setups, tags, string drafts, a game type script, a skull set and a campaign go into the package saves go to, and the rest are downloads";

/// How the text of a script gets into its level.
const COMPILE: &str = "Save to the level, on the Scripts page, compiles it into the level. Review opens it";

/// Why a shot of the level's own is not in it.
const SHOTS: &str = "The script it is in does not compile. Review opens it, with why";

/// Which edits are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every one.
    Exit,
    /// The open level's own.
    Map,
}

/// Edits that are not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingEdit {
    /// The changes of the open map's tags and pictures.
    Tags,
    /// What is typed of a level's scripts and is not compiled into it.
    Scripts,
    /// The cinematics of the package saves go to.
    Cinematics,
    /// The shots of the level's own that did not compile into it.
    Shots,
    /// The open map's setup for a mode.
    MapMode(MapMode),
    /// The font that is open.
    Font,
    /// The short film that is open.
    Film,
    /// The cursor and button sets in the working package.
    Controls,
    /// Localised text typed on the Strings page.
    Strings,
    /// What is placed on the open map and changed of the meshes
    /// (`Doc::Map`), or a document.
    Doc(Doc),
}

impl PendingEdit {
    /// It goes when the level is closed.
    fn is_the_levels(&self) -> bool {
        matches!(self, Self::Tags | Self::Scripts | Self::Cinematics | Self::Shots | Self::MapMode(_) | Self::Strings | Self::Doc(Doc::Map))
    }

    /// What saving it does.
    pub fn saves(&self) -> &'static str {
        match self {
            Self::Tags => "Saves them into the package saves go to",
            Self::Scripts => COMPILE,
            Self::Cinematics => "Saves them into the package saves go to",
            Self::Shots => SHOTS,
            Self::MapMode(_) => "Saves it, as a variant of the map, into the package saves go to",
            Self::Strings => "Saves them into the packages they were typed for",
            Self::Font => "Gives you its file",
            Self::Film => "Keeps it in this browser",
            Self::Controls => "Saves the sets into their package",
            Self::Doc(Doc::Map) => "Saves it into the package saves go to",
            Self::Doc(Doc::SourceAsset(_)) => "Saves it into its package",
            Self::Doc(Doc::Ui) => "Keeps them in this browser",
            Self::Doc(Doc::Rules | Doc::Skulls | Doc::Campaigns | Doc::Playlists | Doc::Forge) => "Saves it into the package saves go to",
            Self::Doc(_) => "Gives you its file",
        }
    }

    /// Where Save puts it, as the Changes pane says it.
    pub fn kept_in(&self, app: &App) -> String {
        match self {
            Self::Scripts | Self::Shots => "Save it on its own page".to_owned(),
            Self::Font => "A file you download".to_owned(),
            Self::Strings | Self::Controls | Self::Doc(Doc::SourceAsset(_)) => "Save to its package".to_owned(),
            Self::Film | Self::Doc(Doc::Ui) => "This browser".to_owned(),
            Self::Tags | Self::Cinematics | Self::MapMode(_) | Self::Doc(Doc::Map | Doc::Rules | Doc::Skulls | Doc::Campaigns | Doc::Playlists | Doc::Forge) => {
                format!("Save to {}", app.working_summary().name)
            }
            Self::Doc(_) => "A file you download".to_owned(),
        }
    }

    /// Whether it is the open level, with the tags it holds.
    pub fn is_level(&self) -> bool {
        matches!(self, Self::Tags | Self::Doc(Doc::Map))
    }

    /// Whether it is of the open map, and has no place once that goes.
    pub(crate) fn goes_with_the_map(&self) -> bool {
        self.is_level() || matches!(self, Self::Scripts | Self::Shots | Self::Strings | Self::MapMode(_))
    }

    /// The browser has no list of the sky's changes.
    pub fn is_sky(&self) -> bool {
        false
    }
}

impl App {
    /// What is placed on the open map, or a mesh of it, has edits that are not
    /// saved. A tag's are [`PendingEdit::Tags`].
    pub(crate) fn map_edited(&self) -> bool {
        self.forge_base_dirty() || self.own_shapes_unsaved()
    }

    /// [`Self::map_edited`] of what is placed on it alone.
    pub(crate) fn placed_edited(&self) -> bool {
        if self.forge_mode_on() { self.forge_base_dirty() } else { self.session.is_placed_dirty() }
    }

    pub fn pending_edits(&self, scope: Scope) -> Vec<PendingEdit> {
        let tags = self.tags_unsaved().then_some(PendingEdit::Tags);
        let scripts = (!self.unsaved_script_drafts().is_empty()).then_some(PendingEdit::Scripts);
        let films = (!self.cinematic_authored_unsaved().is_empty()).then_some(PendingEdit::Cinematics);
        let shots = (!self.cinematic_drafts().is_empty()).then_some(PendingEdit::Shots);
        let modes = self.modes_unsaved().into_iter().map(PendingEdit::MapMode);
        let map = self.map_edited().then_some(Doc::Map);
        let own = self.tabs().iter().map(|t| t.doc).filter(|&d| matches!(d, Doc::Material(_) | Doc::Rules | Doc::Ui | Doc::Skulls | Doc::Campaigns | Doc::Playlists | Doc::Forge | Doc::Sound(_) | Doc::SourceAsset(_)));
        let docs = map.into_iter().chain(own.filter(|&d| self.doc_dirty(d))).map(PendingEdit::Doc);
        let font = self.font_edit.open.as_ref().is_some_and(|f| f.unsaved()).then_some(PendingEdit::Font);
        let film = self.film.unsaved().then_some(PendingEdit::Film);
        let controls = self.controls.dirty().then_some(PendingEdit::Controls);
        let strings = (!self.string_drafts.is_empty()).then_some(PendingEdit::Strings);
        tags.into_iter().chain(strings).chain(scripts).chain(films).chain(shots).chain(modes).chain(font).chain(film).chain(controls).chain(docs).filter(|edit| scope == Scope::Exit || edit.is_the_levels()).collect()
    }

    /// Each with its name.
    pub fn unsaved_rows(&self) -> Vec<(PendingEdit, String)> {
        let map = || self.name_of_map(self.loaded_map().unwrap_or("The level"));
        let name = |e: &PendingEdit| match *e {
            PendingEdit::Tags => {
                let n = self.tags.tags().iter().filter(|t| self.doc_dirty(Doc::Tag(t.id))).count();
                format!("{}, {}", map(), super::frame::plural(n, "changed tag", "changed tags"))
            }
            PendingEdit::Doc(Doc::Map) => {
                let what = [(self.placed_edited(), "what is placed on it"), (self.meshes_unsaved(), "changed meshes")];
                let what: Vec<&str> = what.into_iter().filter_map(|(there, what)| there.then_some(what)).collect();
                format!("{}, {}", map(), what.join(", "))
            }
            PendingEdit::Scripts => match &self.unsaved_script_drafts()[..] {
                [one] => one.title(),
                all => super::frame::plural(all.len(), "HaloScript draft", "HaloScript drafts"),
            },
            PendingEdit::Cinematics => match &self.cinematic_authored_unsaved()[..] {
                [(_, title)] => format!("{title}, a cinematic"),
                all => super::frame::plural(all.len(), "changed cinematic", "changed cinematics"),
            },
            PendingEdit::Shots => match &self.cinematic_drafts()[..] {
                [(name, _)] => format!("The shots of {name}"),
                all => format!("The shots of {} cutscenes", all.len()),
            },
            PendingEdit::MapMode(mode) => format!("{}, set up for {}", map(), mode.label()),
            PendingEdit::Strings => super::frame::plural(self.string_drafts.len(), "string draft", "string drafts"),
            PendingEdit::Font => self.font_draft().unwrap_or_default(),
            PendingEdit::Film => self.film.title(),
            PendingEdit::Controls => "Cursors and buttons".into(),
            PendingEdit::Doc(Doc::Skulls) => format!("{}, a skull set", self.game_setup.skulls.set.name),
            PendingEdit::Doc(Doc::Campaigns) => format!("{}, a campaign", self.game_setup.campaign.info.name),
            PendingEdit::Doc(doc) => self.doc_title(doc),
        };
        self.pending_edits(Scope::Exit).into_iter().map(|e| (e, name(&e))).collect()
    }

    /// Save `edits`. Those that did not save, with why.
    pub fn save_pending(&mut self, edits: &[PendingEdit]) -> Vec<(PendingEdit, String)> {
        let mut left = Vec::new();
        for &edit in edits {
            let action = match edit {
                PendingEdit::Tags => {
                    if let Err(why) = self.save_map_tags() {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::Scripts => {
                    left.push((edit, COMPILE.to_owned()));
                    continue;
                }
                PendingEdit::Cinematics => {
                    let (kept, not) = self.save_cinematics();
                    kept.into_iter().for_each(|line| self.info(format!("saved {line}")));
                    left.extend(not.into_iter().map(|why| (edit, why)));
                    continue;
                }
                PendingEdit::Shots => {
                    left.push((edit, SHOTS.to_owned()));
                    continue;
                }
                PendingEdit::Strings => {
                    left.extend(self.save_string_drafts(&Default::default()).into_iter().map(|why| (edit, why)));
                    continue;
                }
                PendingEdit::Controls => Action::SaveControls,
                PendingEdit::Film => {
                    if let Err(why) = self.film_act(&super::film::Act::Save {}) {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::Font => {
                    if let Err(why) = self.save_font_draft() {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::MapMode(mode) => Action::GameSetup(SetupAction::Save(Saved::of(mode))),
                PendingEdit::Doc(Doc::Map) if self.forge_mode_on() => {
                    left.push((edit, super::forge_page::LEAVE_FIRST.to_owned()));
                    continue;
                }
                PendingEdit::Doc(Doc::Map) => {
                    // What no package can hold is in the patched copy.
                    let copy = !self.edits_beyond_lines().is_empty();
                    let saved = self.perform(Action::Save, false);
                    if copy {
                        self.start.ask(Ask::Copy);
                    } else if let Err(Refused::Failed(why)) = saved {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::Doc(Doc::Ui) => {
                    if let Err(why) = self.save_screens() {
                        left.push((edit, why));
                    }
                    continue;
                }
                PendingEdit::Doc(Doc::Skulls) => Action::GameSetup(SetupAction::Save(Saved::Skulls)),
                PendingEdit::Doc(Doc::Campaigns) => Action::GameSetup(SetupAction::Save(Saved::Campaign)),
                PendingEdit::Doc(Doc::Playlists) => Action::SaveHopper,
                PendingEdit::Doc(Doc::Forge) => Action::Forge(super::forge_variants::ForgeAction::Save),
                PendingEdit::Doc(Doc::Material(id)) => Action::Material(MaterialAction::Save(id)),
                PendingEdit::Doc(Doc::Sound(id)) => Action::Mix(MixAction::Save(id)),
                PendingEdit::Doc(doc @ Doc::SourceAsset(_)) => Action::SavePicture(doc),
                PendingEdit::Doc(_) => Action::SaveRules,
            };
            if let Err(Refused::Failed(why)) = self.perform(action, false) {
                left.push((edit, why));
            }
        }
        left
    }

    /// Bring `edit` to the front.
    pub fn review_pending(&mut self, edit: &PendingEdit) {
        match *edit {
            // The first that changed.
            PendingEdit::Tags => {
                let changed = self.tags.tags().iter().map(|t| t.id).find(|&id| self.doc_dirty(Doc::Tag(id)));
                if let Some(id) = changed {
                    self.open_doc(Doc::Tag(id));
                }
            }
            PendingEdit::Scripts => {
                if let Err(why) = self.review_script_drafts() {
                    self.error(why);
                }
            }
            PendingEdit::Cinematics | PendingEdit::Shots => {
                let named = if *edit == PendingEdit::Shots { self.cinematic_drafts() } else { self.cinematic_authored_unsaved() };
                match self.open_page("cinematics") {
                    Ok(()) => self.dispatch(Action::Cinematic(CinematicAction::Select(named.into_iter().next().map(|(name, _)| name).unwrap_or_default()))),
                    Err(why) => self.error(why),
                }
            }
            PendingEdit::Strings => {
                self.string_drafts.show = self.string_drafts.groups().into_iter().next().map(|(group, _)| group);
                self.open_tool_page(LinkPage::Strings);
            }
            PendingEdit::Font => self.open_tool_page(LinkPage::Fonts),
            PendingEdit::Film => self.open_tool_page(LinkPage::ShortFilm),
            PendingEdit::Controls => self.open_tool_page(LinkPage::Controls),
            PendingEdit::MapMode(mode) => self.dispatch(Action::GameSetup(SetupAction::OpenMode(mode))),
            PendingEdit::Doc(doc) => self.open_doc(doc),
        }
    }

    /// Save every open edit.
    pub(super) fn save_all(&mut self) {
        let edits = self.pending_edits(Scope::Exit);
        if edits.is_empty() {
            return self.info("Everything is saved");
        }
        for (_, why) in self.save_pending(&edits) {
            self.error(why);
        }
    }
}
