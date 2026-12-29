//! Who owns the front edit: the one answer Undo, Redo, the Edit menu's
//! text, the `doc.undo` and `doc.redo` calls and the unsaved-changes
//! prompt all take (docs/apps/studio/studio-flow.md, "Undo and unsaved
//! changes").
//!
//! The owner of a direction is the first of the front chain
//! ([`App::edit_chain`]: the document in front, Water, the ground, Environment, then
//! the active tool) that has a step to take. A change of the level's own sky
//! made after the ground's and the map's newest goes before those
//! ([`App::sky_next`]), and so does a recolour of its pictures made with a tool
//! in hand that has steps of its own ([`App::recolour_next`]). When none has
//! and the map is
//! dirty, the stacks the map's unsaved mark counts (the scenario session,
//! tags, bitmaps, scripts) and the other dirty tools follow
//! ([`App::edit_fallback`]). The Fonts page with a font open and the Pose
//! page with a character are the link pages with stacks of their own: the
//! font, or the pose (its graph's document, `EditOwner::Doc(Doc::Tag(graph))`,
//! its steps named "Undo Rotate l_forearm"), is the whole chain, and a step it lacks is off rather than taken
//! from an editor behind the page. The VR page is the same with its own
//! history ([`EditOwner::Vr`]), and so is the Strings page
//! ([`EditOwner::Strings`]), with the changes of the level's names in their
//! place in it ([`EditOwner::Names`]). The Cinematics page is the cinematic's
//! history alone ([`EditOwner::Cinematic`]). In Forge mode the open variant
//! is the whole chain. The game type page's Presets lens is its
//! own history (`App::presets_step`). A document drawn over the Engine bench
//! (Skulls, Campaigns, the game type page, Game content) is its own stack,
//! never the Playlists tool's behind it, and while it holds unsaved edits
//! it has no step for, nothing behind it is taken either: its newest edit
//! comes first.
//! Whether a direction can run, what runs and
//! what the menu says are all this one lookup, so they cannot disagree. A
//! dirty editor that has no step still shows in [`App::dirty_names`], and
//! Undo's message names it.

use super::step_words::capital;
use super::pose::RigBench;
use super::{App, Doc, ToolKind};

/// One edit stack Undo and Redo can take a step from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOwner {
    /// A document's own stack (a tag tab in front, the picture that was
    /// last chosen).
    Doc(Doc),
    /// The map's timeline with the Water tool's documents in it: the level's
    /// water, the rectangles and the ground (`app::map_undo`).
    Water,
    /// The rocks Paint laid that wait to be built in, while laying them was
    /// the last thing done to the level (`app::rocks`).
    Rocks,
    /// A recolour of the level's pictures, while a tool with steps of its own
    /// is in hand and it is the newest of all (`App::recolour_next`).
    #[cfg(feature = "native")]
    Recolour,
    /// The map's timeline with the ground's steps in it, while Ground or Paint
    /// is in hand: the level's height sheet, and what was placed, taken off or
    /// changed in the level meanwhile (`app::map_undo`).
    Terrain,
    /// The Building tool's, while it is in hand: the steps of the building
    /// and what was stood in the level (`app::building`).
    Building,
    /// The Environment tab's history.
    Environment,
    /// The open font's own stack, while the Fonts page is in front: the
    /// header's Undo and Redo and the keys take the same step
    /// (`App::font_step`).
    Font,
    /// All the cursor, headset and button sets of the selected package.
    Controls,
    /// The cinematic's history, while the Cinematics page is in front: its
    /// points, shots and curves in the order they were edited. The page's
    /// Undo and Redo and the keys run the same call
    /// (`App::cinematic_history_step`). With the World's Camera tool in hand
    /// it is the cameras that were moved (`App::cameras_take_undo`).
    Cinematic,
    /// The map's timeline with the meshes' steps in it, while a model is in
    /// front: what is changed there is in several tags and in the open
    /// meshes (`App::model_step`).
    Model,
    /// The VR page's own history: the hold, the scope, the pacing, the
    /// buttons and the settings changed there (`app::vr_desk`).
    Vr,
    /// What is decided about the takes, while Motion capture is in front
    /// (`app::mocap`).
    Mocap,
    /// What is decided about the takes of a face, while My face is in front
    /// (`app::faces`).
    Faces,
    /// The short film that is open, while its page is in front (`app::film`).
    #[cfg(feature = "native")]
    ShortFilm,
    /// The strings that are not saved (`app::string_drafts`), or the labels
    /// on the map (`app::map_text`), while the page of either is in front.
    Strings,
    /// A change of the level's names, while the Strings page is in front and
    /// it is the newest there and on the map (`App::names_next`).
    Names,
    /// The file of the package's HUD in front (`app::package_hud`).
    PackageHud,
    /// The saved clips, while the Captures page is in front
    /// (`app::films::gallery`).
    Captures,
    /// A mark on a saved play-check fault.
    LevelChecks,
    /// A tool's stack: for the scenario, the plan draft, block-out
    /// document, edit-mode target or the map's timeline in that order (the
    /// one `App::undo_redo` runs). The timeline is the placements' and the
    /// tags' edits in the order they were made (`app::map_undo`).
    Tool(ToolKind),
}

impl App {
    /// The owners Undo (`undo`), or Redo, tries, front first.
    fn edit_chain(&self, undo: bool) -> Vec<EditOwner> {
        // Every edit in Forge mode is the variant's (`forge_mode_gate`).
        if self.forge_mode_on() {
            return vec![EditOwner::Doc(Doc::Forge)];
        }
        if self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Controls) {
            return vec![EditOwner::Controls];
        }
        if self.front_page() == super::shell::Page::Link(super::shell::LinkPage::LevelChecks) {
            return vec![EditOwner::LevelChecks];
        }
        // The Fonts page with a font open claims the keys for the font.
        if self.fonts_in_front() {
            return vec![EditOwner::Font];
        }
        // The Pose page with a character on it claims the keys for the pose,
        // a document of its graph: the Edit menu, Cmd+Z and pose.undo take
        // the same step.
        if self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Pose)
            && let Some(c) = &self.pose.character
        {
            return match self.pose.bench {
                RigBench::Pose => vec![EditOwner::Doc(Doc::Tag(c.graph))],
                // A change of his bones is in several tags, a step of the map's.
                RigBench::Bones => vec![EditOwner::Tool(ToolKind::Tags)],
                // What is picked for a bone is kept, no step.
                RigBench::Match => Vec::new(),
            };
        }
        if self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Films) {
            return vec![EditOwner::Captures];
        }
        if self.vr_in_front() {
            return vec![EditOwner::Vr];
        }
        if self.mocap_in_front() {
            return vec![EditOwner::Mocap];
        }
        if self.faces_in_front() {
            // The sound's own steps come after those of its takes.
            let tag = self.undo_target().map(EditOwner::Doc);
            return std::iter::once(EditOwner::Faces).chain(tag).collect();
        }
        #[cfg(feature = "native")]
        if self.film_in_front() {
            return vec![EditOwner::ShortFilm];
        }
        if self.strings_in_front() {
            // A string table's tab has the tag's own steps after those.
            let tag = self.undo_target().map(EditOwner::Doc);
            let names = (!self.map_text.front).then_some(EditOwner::Names);
            return names.into_iter().chain([EditOwner::Strings]).chain(tag).collect();
        }

        // Home and a link page (Session, Devices, ...) show no
        // editor's stack: the tool behind them is not in front, so a step
        // from it reveals it first ([`Self::edit_run`]).
        if matches!(self.front_page(), super::shell::Page::Link(_)) {
            return Vec::new();
        }
        // The Cinematics page claims the keys for the cinematic: a step it
        // lacks falls to the stacks the map's unsaved mark counts, brought
        // forward and named, never silently to the session behind the page.
        if matches!(self.front_page(), super::shell::Page::Cinematics) {
            return vec![EditOwner::Cinematic];
        }
        // The Scripts page claims them for the compiles, whichever of the
        // level's tools is in hand behind it.
        if self.front_page() == super::shell::Page::Scripts {
            return vec![EditOwner::Tool(ToolKind::Scripts)];
        }
        // A model's own page: a change to it can be in any of its tags.
        if self.model_in_front() {
            return vec![EditOwner::Model];
        }
        // The words of the menus and the HUDs are drafts of their strings, the
        // rest is their documents': the one changed last goes first.
        let words = |then: EditOwner| {
            if !self.of_menus(self.front_page()) {
                vec![then]
            } else if self.menus.words_last {
                vec![EditOwner::Strings, then]
            } else {
                vec![then, EditOwner::Strings]
            }
        };
        if self.package_hud_front().is_some() {
            return words(EditOwner::PackageHud);
        }
        // A document in front claims the key outright.
        if let Some(doc) = self.undo_target() {
            return words(EditOwner::Doc(doc));
        }
        if self.of_menus(self.front_page()) {
            return words(EditOwner::Tool(self.tool));
        }
        let mut chain = Vec::new();
        // The steps of these have no number to compare: theirs go first.
        #[cfg(feature = "native")]
        let alone = self.plan_takes_undo()
            || self.blockout.takes_undo()
            || self.world_tool() == super::world_tool::WorldTool::Building
            || self.cameras_take_undo();
        #[cfg(feature = "native")]
        let recolour = self.recolour_next(undo);
        #[cfg(feature = "native")]
        if recolour && !alone {
            chain.push(EditOwner::Recolour);
        }
        if self.water_in_turn() {
            chain.push(EditOwner::Water);
        }
        if self.paints_things() {
            chain.push(EditOwner::Rocks);
        }
        if self.sky_next(undo) {
            chain.push(EditOwner::Environment);
        }
        if self.terrain.takes_undo() {
            chain.push(EditOwner::Terrain);
        }
        if self.world_tool() == super::world_tool::WorldTool::Building {
            chain.push(EditOwner::Building);
        }
        if self.cameras_take_undo() {
            chain.push(EditOwner::Cinematic);
        }
        if self.environment_takes_undo() {
            chain.push(EditOwner::Environment);
        }
        chain.push(EditOwner::Tool(self.tool));
        #[cfg(feature = "native")]
        if recolour && alone {
            chain.push(EditOwner::Recolour);
        }
        chain
    }

    /// The stacks the dirty mark counts that are not in front: the map's
    /// session, tags, bitmaps and scripts while the map is dirty, and any
    /// other dirty tool.
    fn edit_fallback(&self, undo: bool) -> Vec<EditOwner> {
        // Undo looks only where there is something unsaved; Redo looks at
        // every stack, since the Undo it follows can leave everything clean.
        let map = !undo || self.session.is_dirty();
        [
            ToolKind::Scenario,
            ToolKind::Tags,
            ToolKind::Textures,
            ToolKind::Scripts,
            ToolKind::Playlists,
            ToolKind::UiScreens,
            ToolKind::Hud,
        ]
        .into_iter()
        .filter(|&t| match t {
            ToolKind::Tags => map || self.tool_dirty(t),
            ToolKind::Scripts | ToolKind::Scenario => map,
            t => !undo || self.tool_dirty(t),
        })
        .map(EditOwner::Tool)
        .collect()
    }

    /// `owner`'s stack can undo, and redo.
    pub fn edit_can(&self, owner: EditOwner) -> (bool, bool) {
        match owner {
            EditOwner::Doc(doc) => self.doc_can(doc),
            EditOwner::Water | EditOwner::Terrain => self.map_can(),
            // It owns a step only while that is the next.
            #[cfg(feature = "native")]
            EditOwner::Recolour => (self.recolour_next(true), self.recolour_next(false)),
            EditOwner::Rocks => self.place_tools.rocks.can(self.session.step_serial()),
            EditOwner::Building => (self.building.can_undo(), self.building.can_redo()),
            EditOwner::Environment => (self.environment_can_undo(true), self.environment_can_undo(false)),
            EditOwner::Font => self.font_edit.open.as_ref().map_or((false, false), |o| (o.can_undo(), o.can_redo())),
            EditOwner::Controls => (self.controls.can_undo(false), self.controls.can_undo(true)),
            EditOwner::Cinematic => self.cinematic_can(),
            EditOwner::Model => self.model_can(),
            EditOwner::Vr => (self.vr_desk.can_undo(), self.vr_desk.can_redo()),
            EditOwner::Mocap => self.mocap.edits.can(),
            EditOwner::Faces => self.faces.doc().map_or((false, false), |d| d.edits.can()),
            #[cfg(feature = "native")]
            EditOwner::ShortFilm => self.film.can(),
            EditOwner::Strings if self.map_text.front => self.map_text.can_step(),
            EditOwner::Strings => self.string_drafts.can_step(),
            EditOwner::Names => (self.names_next(true).is_some(), self.names_next(false).is_some()),
            EditOwner::PackageHud => self.package_hud_front().map_or((false, false), |name| self.package_huds.can(&name)),
            EditOwner::Captures => self.films.can_step(),
            EditOwner::LevelChecks => self.play_check.known_can(),
            EditOwner::Tool(tool) => match tool {
                ToolKind::Scenario => {
                    if self.plan_takes_undo() {
                        let draft = self.blockout.map().and_then(|m| self.plan.draft_of(m));
                        return draft.map_or((false, false), |d| (!d.undo.is_empty(), !d.redo.is_empty()));
                    }
                    if self.blockout.takes_undo() {
                        return (self.blockout.can_undo(), self.blockout.can_redo());
                    }
                    let (shape, map) = (self.geometry_can(), self.map_can());
                    (shape.0 || map.0, shape.1 || map.1)
                }
                ToolKind::Playlists => (self.hoppers.can_undo(), self.hoppers.can_redo()),
                ToolKind::UiScreens => (self.ui_can_undo_redo(false), self.ui_can_undo_redo(true)),
                ToolKind::Hud => self.hud_can(),
                // The open map's tags are the map's (`app::map_undo`); a
                // browsed map's draft is its own.
                ToolKind::Tags => match &self.tag_browse {
                    Some(b) => (b.doc.can_undo(), b.doc.can_redo()),
                    None => self.map_can(),
                },
                // The compiles into the map's scripts.
                ToolKind::Scripts => self.scripts.edit.as_ref().map_or((false, false), |d| {
                    let (undo, redo) = d.depth();
                    (undo > 0 || self.level_rename_is_next(), redo > 0)
                }),
                ToolKind::Textures => (self.textures.can_undo(), self.textures.can_redo()),
                ToolKind::Package => (false, false),
            },
        }
    }

    /// The owner Undo (`undo`) or Redo takes its step from, if any has one.
    pub fn edit_owner(&self, undo: bool) -> Option<EditOwner> {
        let can = |o: &EditOwner| {
            let (u, r) = self.edit_can(*o);
            if undo { u } else { r }
        };
        let front = self.edit_chain(undo).into_iter().find(can);
        // With a font open on the Fonts page, a step it lacks is off: it
        // never falls through to an editor behind the page (undoing another
        // document stays an explicit choice, made in that document). Nor does it from a
        // document page holding unsaved edits it has no step for, nor from a
        // clip being matched, whose choices are no steps.
        let own = self.forge_mode_on()
            || self.fonts_in_front()
            || self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Controls)
            || self.pose_in_front()
            || self.match_in_front()
            || self.vr_in_front()
            || self.mocap_in_front()
            || self.faces_in_front()
            || self.film_in_front()
            || self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Strings)
            || self.front_page() == super::shell::Page::Link(super::shell::LinkPage::LevelChecks)
            || self.front_doc_unstepped();
        if front.is_some() || own {
            return front;
        }
        self.edit_fallback(undo).into_iter().find(can)
    }

    /// The document page in front holds unsaved edits it has no step
    /// for (a script's text, whose undo is the text's own): a step from an
    /// editor behind it would jump ahead of its newer edits, so there is
    /// none.
    fn front_doc_unstepped(&self) -> bool {
        match self.front_page() {
            super::shell::Page::Doc(doc) => !matches!(doc, Doc::Tag(_)) && self.doc_dirty(doc),
            _ => false,
        }
    }

    /// A model of the open map is in front, with its tag's tab: a browsed
    /// map's steps are its own draft's.
    fn model_in_front(&self) -> bool {
        self.tag_browse.is_none() && self.front_tag_doc().is_some() && self.shows_model(self.front_page())
    }

    /// The Fonts page is in front with a font open: Undo and Redo are the
    /// font's alone.
    fn fonts_in_front(&self) -> bool {
        matches!(self.front_page(), super::shell::Page::Link(super::shell::LinkPage::Fonts)) && self.font_edit.open.is_some()
    }

    /// The Pose page is in front with a character on it to pose: Undo and
    /// Redo are its graph's document's, and a step it lacks is off.
    /// A short film, or the page one starts on.
    pub(crate) fn film_in_front(&self) -> bool {
        self.front_page() == super::shell::Page::Link(super::shell::LinkPage::ShortFilm)
    }

    pub(crate) fn pose_in_front(&self) -> bool {
        self.character_in_front(RigBench::Pose)
    }

    /// The same page, with a clip matched to him.
    fn match_in_front(&self) -> bool {
        self.character_in_front(RigBench::Match)
    }

    fn character_in_front(&self, bench: RigBench) -> bool {
        matches!(self.front_page(), super::shell::Page::Link(super::shell::LinkPage::Pose))
            && self.pose.character.is_some()
            && self.pose.bench == bench
    }

    /// The VR page is in front: Undo and Redo are its own.
    fn vr_in_front(&self) -> bool {
        matches!(self.front_page(), super::shell::Page::Link(super::shell::LinkPage::Vr))
    }

    /// The Strings page is in front, or a string table on the strings it
    /// holds, which is the same screen.
    pub(crate) fn strings_in_front(&self) -> bool {
        use super::shell::{LinkPage, Page};
        match self.front_page() {
            Page::Link(LinkPage::Strings) => true,
            Page::Tag | Page::Doc(Doc::Tag(_)) => self.string_table().is_some(),
            _ => false,
        }
    }

    /// The path of the string table (`unic`) whose strings are in front.
    pub(crate) fn string_table(&self) -> Option<&str> {
        let link = self.frame.chain.current()?;
        match &link.address {
            super::graph::Address::Tag { key, .. } if key.group.0 == *b"unic" && link.lens == "primary" => Some(&key.path),
            _ => None,
        }
    }

    /// The package's HUD in front, by its name.
    pub(super) fn package_hud_front(&self) -> Option<String> {
        match self.flat_front() {
            Some(super::pieces::Front::Package(name)) => Some(name),
            _ => None,
        }
    }

    /// Undo can run: the menu enables it on this, and `Action::Undo` runs
    /// the owner it names.
    pub fn can_undo(&self) -> bool {
        self.edit_owner(true).is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.edit_owner(false).is_some()
    }

    /// What the owner is called to the person: the tab, the tool or the map.
    pub fn edit_owner_name(&self, owner: EditOwner) -> String {
        match owner {
            EditOwner::Doc(Doc::Skulls) if !self.game_setup.skulls.set.name.is_empty() => self.game_setup.skulls.set.name.clone(),
            EditOwner::Doc(Doc::Campaigns) if !self.game_setup.campaign.info.name.is_empty() => {
                self.game_setup.campaign.info.name.clone()
            }
            EditOwner::Doc(doc) => self.doc_title(doc),
            EditOwner::Water => "Water".into(),
            EditOwner::Rocks => "Rocks".into(),
            #[cfg(feature = "native")]
            EditOwner::Recolour => "Textures".into(),
            EditOwner::Building => "Building".into(),
            EditOwner::Terrain => "Ground".into(),
            EditOwner::Environment => "Environment".into(),
            EditOwner::Font => self.font_edit.open.as_ref().map_or("Fonts", |o| o.name.as_str()).to_owned(),
            EditOwner::Controls => "Cursors and buttons".into(),
            EditOwner::Model => self.front_tag_doc().map_or_else(|| "Model".to_owned(), |id| self.doc_title(Doc::Tag(id))),
            EditOwner::Cinematic => self.cinematics.selected.clone().unwrap_or_else(|| "Cinematics".to_owned()),
            EditOwner::Vr => "VR".into(),
            EditOwner::Mocap => "Motion capture".into(),
            EditOwner::Faces => "My face".into(),
            #[cfg(feature = "native")]
            EditOwner::ShortFilm => self.film.title(),
            EditOwner::Strings | EditOwner::Names => "Strings".into(),
            EditOwner::PackageHud => self.package_hud_front().unwrap_or_else(|| "HUD".to_owned()),
            EditOwner::Captures => "Captures".into(),
            EditOwner::LevelChecks => "Level checks".into(),
            EditOwner::Tool(ToolKind::Scenario) => self.loaded_map().map_or_else(|| "Level".to_owned(), |map| self.name_of_map(map)),
            // The Tags tool's own edits are the browsed maps'.
            EditOwner::Tool(ToolKind::Tags) if self.tool_dirty(ToolKind::Tags) => {
                format!("Tags \u{b7} {}", self.browse_unsaved().join(", "))
            }
            EditOwner::Tool(tool) => tool.title().to_owned(),
        }
    }

    /// Take one step from the owner of `undo`, or say why there is none.
    /// A step from an editor behind the page in front brings that editor
    /// forward first, so the change happens in sight, and says whose step
    /// it was ("Undid in ascension").
    pub(super) fn edit_run(&mut self, undo: bool) {
        let owner = self.edit_owner(undo);
        let behind = owner.filter(|o| !self.edit_chain(undo).contains(o));
        if let Some(owner) = behind {
            self.bring_owner_forward(owner);
        }
        match owner {
            Some(EditOwner::Doc(doc)) => self.undo_redo_doc(doc, undo),
            Some(EditOwner::Water | EditOwner::Terrain) => {
                if !self.map_step(undo) {
                    self.edit_nothing(undo);
                }
            }
            #[cfg(feature = "native")]
            Some(EditOwner::Recolour) => {
                self.map_step(undo);
            }
            Some(EditOwner::Rocks) => self.place_tools.rocks.step(undo),
            Some(EditOwner::Building) => {
                if let Err(why) = self.building_undo_redo(undo) {
                    self.error(why.to_string());
                }
            }
            Some(EditOwner::Environment) => {
                self.environment_step(undo);
            }
            Some(EditOwner::Font) => self.font_step(!undo),
            Some(EditOwner::Controls) => {
                if let Err(why) = self.controls_undo(!undo) {
                    self.error(why);
                }
            }
            Some(EditOwner::Cinematic) => self.run_cinematic(super::CinematicAction::Undo { redo: !undo }),
            Some(EditOwner::Model) => {
                if !self.model_step(undo) {
                    self.edit_nothing(undo);
                }
            }
            Some(EditOwner::Vr) => {
                if let Some(name) = self.vr_desk.step(undo) {
                    self.info(format!("{}: {name}", if undo { "Undid" } else { "Redid" }));
                }
            }
            Some(EditOwner::Mocap) => self.mocap_history(undo),
            Some(EditOwner::Faces) => self.faces_history(undo),
            #[cfg(feature = "native")]
            Some(EditOwner::ShortFilm) => self.film_history(undo),
            Some(EditOwner::Strings) => {
                let done = if self.map_text.front { self.map_text.step(undo) } else { Ok(self.string_drafts.step(undo)) };
                match done {
                    Ok(Some(name)) => self.info(format!("{}: {name}", if undo { "Undid" } else { "Redid" })),
                    Ok(None) => self.edit_nothing(undo),
                    Err(why) => self.error(why),
                }
            }
            Some(EditOwner::Names) => {
                self.names_step(undo);
            }
            Some(EditOwner::PackageHud) => {
                if let Some(name) = self.package_hud_front()
                    && let Err(why) = self.package_step(&name, undo)
                {
                    self.error(why);
                }
            }
            Some(EditOwner::Captures) => match self.films.step(undo) {
                Ok(name) => self.info(format!("{} {name}", if undo { "Undid" } else { "Redid" })),
                Err(why) => self.error(why),
            },
            Some(EditOwner::LevelChecks) => {
                if let Err(why) = self.play_check_mark_step(undo) {
                    self.error(why);
                }
            }
            Some(EditOwner::Tool(tool)) => self.undo_redo(tool, undo),
            None => self.edit_nothing(undo),
        }
        if let Some(owner) = behind {
            let name = self.edit_owner_name(owner);
            self.info(format!("{} in {name}", if undo { "Undid" } else { "Redid" }));
        }
    }

    /// Put `owner`'s editor in front, by the route opening it takes.
    fn bring_owner_forward(&mut self, owner: EditOwner) {
        match owner {
            EditOwner::Doc(doc) => self.focus_tab(doc),
            EditOwner::Water | EditOwner::Rocks | EditOwner::Terrain | EditOwner::Building => self.bring_tool_forward(ToolKind::Scenario),
            EditOwner::Environment => {
                self.choose_level_tab(super::level_tab::LevelTab::Environment);
            }
            EditOwner::Font => self.open_link_page(super::shell::LinkPage::Fonts),
            EditOwner::Controls => self.open_link_page(super::shell::LinkPage::Controls),
            EditOwner::Vr => self.open_link_page(super::shell::LinkPage::Vr),
            EditOwner::Mocap => self.open_link_page(super::shell::LinkPage::Mocap),
            #[cfg(feature = "native")]
            EditOwner::ShortFilm => self.open_link_page(super::shell::LinkPage::ShortFilm),
            EditOwner::Cinematic => {
                if let Err(why) = self.open_page("cinematics") {
                    self.error(why);
                }
            }
            // The page in front, or nothing.
            EditOwner::Model => {}
            #[cfg(feature = "native")]
            EditOwner::Recolour => {}
            // It owns a step only while it is in front.
            EditOwner::PackageHud | EditOwner::Captures | EditOwner::Strings | EditOwner::Names | EditOwner::Faces | EditOwner::LevelChecks => {}
            EditOwner::Tool(tool) => self.bring_tool_forward(tool),
        }
        // A link page or Home in front still hides it: the one resolver
        // brings the tool's page forward (World for a level's tools).
        if matches!(self.front_page(), super::shell::Page::Link(_))
            && let EditOwner::Tool(tool) = owner
            && let Err(why) = self.go(super::shell::Dest::Tool(tool))
        {
            self.error(why);
        }
    }

    /// The line for an Undo or Redo with no step to take. It names the
    /// editors that hold unsaved changes, so it never says there is nothing
    /// while the prompt offers to discard something.
    pub(super) fn edit_nothing(&mut self, undo: bool) {
        let text = self.edit_nothing_text(undo);
        self.info(text);
    }

    fn edit_nothing_text(&self, undo: bool) -> String {
        let verb = if undo { "undo" } else { "redo" };
        let dirty = self.dirty_names();
        // A document page whose edits have no step says so by name.
        let verb = match self.front_page() {
            super::shell::Page::Doc(doc) if self.front_doc_unstepped() => format!("{verb} in {}", self.doc_title(doc)),
            _ => verb.to_owned(),
        };
        if dirty.is_empty() {
            format!("nothing to {verb}")
        } else {
            format!("nothing to {verb}; unsaved changes in {} (Discard drops them)", dirty.join(", "))
        }
    }

    /// The Edit menu's text for Undo or Redo: the step it takes
    /// (`app::step_names`), with whose it is when that editor is behind the
    /// page in front, or that there is nothing and which editors are dirty.
    pub fn edit_menu_text(&self, undo: bool) -> String {
        let verb = if undo { "Undo" } else { "Redo" };
        match self.edit_owner(undo) {
            Some(owner) => {
                let whose = self.edit_owner_name(owner);
                match self.edit_step_title(owner, undo) {
                    Some(step) if self.edit_chain(undo).contains(&owner) => format!("{verb} {step}"),
                    Some(step) => format!("{verb} {step} in {whose}"),
                    None => format!("{verb} in {whose}"),
                }
            }
            None => capital(&self.edit_nothing_text(undo)),
        }
    }

    /// Every editor with unsaved changes, by name: the dirty tools, then
    /// the drafts. [`App::is_dirty`] is whether this has any, and the
    /// unsaved-changes prompt lists it.
    pub fn dirty_names(&self) -> Vec<String> {
        let mut names: Vec<String> = ToolKind::ALL
            .into_iter()
            .filter(|&t| self.tool_dirty(t))
            .map(|t| self.edit_owner_name(EditOwner::Tool(t)))
            .collect();
        names.extend(self.unsaved_drafts());
        names
    }

    /// [`Self::dirty_names`] without `tool`'s own: what the prompt about
    /// `tool` adds ("Also unsaved").
    pub fn other_dirty_names(&self, tool: ToolKind) -> Vec<String> {
        let own = self.edit_owner_name(EditOwner::Tool(tool));
        let mut names = self.dirty_names();
        if let Some(i) = names.iter().position(|n| *n == own) {
            names.remove(i);
        }
        names
    }
}
