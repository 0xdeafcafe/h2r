//! The map's one undo timeline (docs/apps/studio/click-to-edit.md, "Undo,
//! save and live apply"): the placement edits of
//! [`scenario_edit::Session`], the tag edits of the open map's
//! [`super::TagDoc`], the edits of the level's events
//! ([`super::events`]), the moves of its ready-made structures
//! ([`super::standing`]), the changes of its picture and words
//! ([`super::map_picture`]), and its colours and its pictures changed
//! together ([`super::colours`]), newest first wherever each was made. The
//! clouds and the world of a map that holds their tag are its tags', and the
//! Sky tool takes those in their turn with its own list
//! ([`App::environment_step`]). With the
//! Fog, the Light or the Water tool in hand the sky's, the dials' and the
//! level's own water's changes are in it too ([`super::environment_undo`]),
//! with the Water tool the rectangles of water ([`super::water`]), and with
//! the Water tool, Ground or Paint the ground ([`super::terrain`]). All number
//! their steps on one counter ([`super::TagDoc::next_step`],
//! [`scenario_edit::Session::share_steps`]), so the order is the numbers'
//! and no stack knows of another. A tool with documents of its own keeps their
//! steps in a [`super::step_order::Steps`] and is a [`Stack`] here.
//!
//! Redo takes the oldest undone step, unless a newer one was made after it
//! was undone: that step made it wrong. With one of those tools in hand it is
//! gone though the newer one is undone as well ([`App::map_made`]). A tag's tab
//! still steps its own
//! edits alone (`App::undo_redo_doc`). A model's page steps the timeline
//! with the meshes' steps in their place in it, and what was painted on a
//! picture since one of those repainted it ([`App::model_step`]): the
//! geometry session numbers its steps on the same counter. The level's shape
//! has Undo to itself while it is open and has a step to take
//! ([`App::geometry_takes_undo`]). Put away its edits are the level's still,
//! and they are in the timeline too.
use super::App;
use super::modeling::ModelAction;
use super::shell::Page;
use super::terrain::sheet::Sheet;
#[cfg(feature = "native")]
use super::world_tool::WorldTool;
use scenario_edit::CARRIED;

/// The number of a step that has its name with it.
fn number<T>((number, _): (u64, T)) -> u64 {
    number
}

/// The name of a mesh's step that only selects (`mesh_edit::MeshOp::does`).
const SELECTED: &str = "select";

/// Whether the Sky tool changes the tags of `group`: the clouds and the world
/// of a map that holds them. The page keeps a level's clouds itself.
pub(super) fn of_the_sky(group: [u8; 4]) -> bool {
    cfg!(feature = "native") && [sky_clouds::tag::GROUP, sky_light::world::tag::GROUP].contains(&group)
}

/// Which stack a step of the map is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Stack {
    /// The scenario session's: placements, volumes, encounters.
    Placements,
    /// Edits before the path is placed.
    Path,
    /// The tag document's.
    Tags,
    /// The level's events, in the open script.
    Events,
    /// Where the ready-made structures stand ([`super::standing`]).
    Structures,
    /// The Sky tool's history ([`super::environment_undo`]): many colours of
    /// the level's sky, water and lights, or its air and its mist, changed
    /// together, and all of it in its turn with the Fog, the Light or the
    /// Water tool.
    Environment,
    /// The rectangles of water ([`super::water`]), with the Water tool.
    Water,
    /// The ground ([`super::terrain`]), with Ground, Paint or the Water tool.
    Ground,
    /// Many of the level's pictures recoloured ([`super::colours::pictures`]).
    #[cfg(feature = "native")]
    Pictures,
    /// The level's picture and words ([`super::map_picture`]).
    Picture,
    /// The open meshes' edits, once none is worked on ([`App::mesh_away`]).
    Mesh,
    /// What was painted on a picture since it was repainted with a mesh's
    /// step ([`super::textures`]). On a model's page alone.
    Painted(map::TagId),
}

impl App {
    /// The mesh and Geometry's room and surface properties share this order.
    pub(super) fn geometry_steps(&self, undo: bool) -> Vec<(u64, &str, bool)> {
        let property = |&(_, label): &(u64, &str)| super::bsp_edit::properties::is_step(label);
        let whole = self.bsp.whole.is_some();
        let mesh = &self.modeling.session;
        let floor = if undo { 0 } else {
            let tag_top = self.tags.steps(true, None).filter(property).map(number).max().filter(|_| whole);
            mesh.step_serial().max(tag_top).unwrap_or_default()
        };
        let made = mesh.steps(true).chain(mesh.steps(false)).map(number).max().unwrap_or_default();
        let tags = self.tags.steps_in_turn(undo, made).filter(property).filter(|_| whole);
        let mut steps: Vec<_> = mesh.steps(undo).map(|(serial, label)| (serial, label, false))
            .chain(tags.map(|(serial, label)| (serial, label, true)))
            .filter(|&(serial, _, _)| serial > floor)
            .collect();
        steps.sort_by(|a, b| if undo { b.0.cmp(&a.0) } else { a.0.cmp(&b.0) });
        steps
    }

    pub(super) fn geometry_can(&self) -> (bool, bool) {
        (self.geometry_takes_undo(true), self.geometry_takes_undo(false))
    }

    /// The edited shapes are the open level's, not those of one that went
    /// and that nothing has looked at since ([`Self::sync_modeling`]).
    fn geometry_is_here(&self) -> bool {
        self.modeling.for_rev == Some(self.session.world_rev())
    }

    /// A mesh is being worked on, or the whole level's shape. In the browser
    /// that is with the World in front.
    pub(super) fn geometry_open(&self) -> bool {
        self.geometry_is_here()
            && (self.modeling.session.active.is_some() || self.bsp.whole.is_some())
            && (cfg!(feature = "native") || self.front_page() == Page::World)
    }

    /// Whether Undo (`undo`), or Redo, of the level takes a step of the shape
    /// that is open. With none left that way the rest of the map's follow.
    pub(super) fn geometry_takes_undo(&self, undo: bool) -> bool {
        self.geometry_open() && !self.geometry_steps(undo).is_empty()
    }

    /// The meshes' steps while none is worked on, the next one first: they
    /// are saved with the level, and Undo reaches them in their turn. What was
    /// only selected shows nowhere then and is no step.
    pub(super) fn mesh_away(&self, undo: bool) -> impl Iterator<Item = (u64, &'static str)> {
        let open = self.modeling.session.active.is_some() || self.bsp.whole.is_some();
        let away = !open && self.geometry_is_here();
        away.then(|| self.modeling.session.steps(undo).filter(|(_, does)| *does != SELECTED)).into_iter().flatten()
    }

    /// Step `serial` of [`Self::mesh_away`], with what was selected on the
    /// way to it.
    fn mesh_away_step(&mut self, serial: u64, undo: bool) {
        while self.modeling.session.steps(undo).next().is_some_and(|step| step.0 != serial && step.1 == SELECTED) {
            let session = &mut self.modeling.session;
            if !(if undo { session.undo() } else { session.redo() }) {
                break;
            }
        }
        self.run_model(if undo { ModelAction::Undo } else { ModelAction::Redo });
    }

    pub(super) fn geometry_step(&mut self, undo: bool) {
        let next = self.geometry_steps(undo).first().map(|&(serial, _, tag)| (serial, tag));
        match next {
            Some((serial, true)) => {
                self.map_tags_step(serial, undo);
            }
            Some((_, false)) => self.run_model(if undo { ModelAction::Undo } else { ModelAction::Redo }),
            None => self.edit_nothing(undo),
        }
    }

    /// The map's step Undo takes next, and its number.
    fn map_top(&self) -> Option<(Stack, u64)> {
        [
            (Stack::Placements, self.placements_next(true, 0)),
            (Stack::Tags, self.tags.newest_step()),
            (Stack::Events, self.events_newest()),
            (Stack::Path, self.path_steps(true).next().map(number)),
            (Stack::Structures, self.structures_newest()),
            (Stack::Environment, self.environment_next(true)),
            (Stack::Water, self.sheets_steps(true).next().map(number)),
            (Stack::Ground, self.ground_steps(true).next().map(number)),
            #[cfg(feature = "native")]
            (Stack::Pictures, self.pictures_newest()),
            (Stack::Picture, self.picture_newest()),
            (Stack::Mesh, self.mesh_away(true).next().map(number)),
        ]
        .into_iter()
        .filter_map(|(stack, serial)| Some((stack, serial?)))
        .max_by_key(|(_, serial)| *serial)
    }

    /// The map's step Redo takes next, and its number.
    fn map_redo(&self) -> Option<(Stack, u64)> {
        self.map_redo_over(self.map_top().map_or(0, |(_, serial)| serial))
    }

    /// The map's oldest undone step newer than `floor`. With none to undo that
    /// is any: one the ground's file had is before all others, at 0.
    fn map_redo_over(&self, floor: u64) -> Option<(Stack, u64)> {
        let over = |serial: &u64| floor == 0 || *serial > floor;
        let made = self.map_made();
        [
            (Stack::Placements, self.placements_next(false, made).filter(over)),
            (Stack::Environment, self.environment_next(false).filter(over)),
            (Stack::Water, self.sheets_steps(false).next().map(number).filter(over)),
            // Those have none that a newer step made wrong, and `terrain.undo`
            // may have taken one from under the newest.
            (Stack::Ground, self.ground_steps(false).next().map(number)),
            (Stack::Tags, self.tags_undone(made).map(number).filter(over).min()),
            (Stack::Events, self.events_undone(floor)),
            (Stack::Path, self.path_steps(false).next().map(number).filter(over)),
            (Stack::Structures, self.structures_undone(floor)),
            #[cfg(feature = "native")]
            (Stack::Pictures, self.pictures_undone(floor)),
            (Stack::Picture, self.picture_undone(floor)),
            // One whose picture was painted since is wrong by now.
            (Stack::Mesh, self.mesh_away(false).next().map(number).filter(over).filter(|step| self.carried_refusal(*step, false).is_none())),
        ]
        .into_iter()
        .filter_map(|(stack, serial)| Some((stack, serial?)))
        .min_by_key(|(_, serial)| *serial)
    }

    /// The number of the placements' step Undo (`undo`), or Redo, takes. One
    /// that goes with a step of the ground is taken with that
    /// ([`super::terrain`]) and is none here.
    fn placements_next(&self, undo: bool, made: u64) -> Option<u64> {
        let mut steps = self.session.steps(undo, made).map(number);
        let next = steps.next()?;
        if !self.goes_with_ground(next, undo) {
            return Some(next);
        }
        // `terrain.undo` takes a step of the ground out of its turn, and what
        // was set right for that lies over the level's own steps. It is taken
        // before those once the ground has none left.
        let bare = undo && self.ground_steps(true).next().is_none();
        (bare && steps.any(|step| !self.goes_with_ground(step, true))).then_some(next)
    }

    /// The placements' steps Undo (`undo`), or Redo, takes one by one, without
    /// those that go with a step of the ground.
    pub(super) fn placements_steps(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, &str)> {
        let next = self.placements_next(undo, made);
        self.session.steps(undo, made).filter(move |step| Some(step.0) == next || !self.goes_with_ground(step.0, undo))
    }

    /// The undone steps of the tags the map's Redo takes while `made` is the
    /// number of its newest step, each with its number. The map's Redo follows
    /// the Sky tool's, so with that in hand one that a newer change of the sky
    /// dropped ([`Self::sky_made`]) is gone here as well.
    pub(super) fn tags_undone(&self, made: u64) -> impl Iterator<Item = (u64, &str)> {
        let sky = self.environment_takes_undo().then(|| self.sky_made());
        let of_sky = move |serial: u64, made: u64| self.tags.group_steps(false, made, of_the_sky).any(|step| step.0 == serial);
        let gone = move |serial: u64| sky.is_some_and(|made| of_sky(serial, 0) && !of_sky(serial, made));
        self.tags.steps_in_turn(false, made).filter(move |step| !gone(step.0))
    }

    /// Whether the documents of the Water tool are in the timeline: it is in
    /// hand over the World.
    pub(super) fn water_in_turn(&self) -> bool {
        self.water.takes_undo() && self.front_page() == Page::World
    }

    /// The steps of the rectangles of water the map's Undo, or Redo, takes,
    /// each with its number, the next one first.
    pub(super) fn sheets_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &str)> {
        let made = self.map_made();
        self.water_in_turn().then(|| self.water.in_turn(undo, made)).into_iter().flatten()
    }

    /// The same of the ground, with Ground or Paint in hand as well.
    pub(super) fn ground_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &str)> {
        self.ground_turns(undo, self.map_made()).into_iter()
    }

    /// The number of the newest step of the level and of the documents of the
    /// tool in hand, undone or not; 0 with a tool that has none. What was
    /// undone before that step was made is gone.
    pub(super) fn map_made(&self) -> u64 {
        if self.environment_turn().is_none() && !self.ground_in_turn() {
            return 0;
        }
        // What stands on the ground goes with that, and is no change of its own.
        let placed = self.session.steps(true, 0).chain(self.session.steps(false, 0)).filter(|step| step.1 != CARRIED).map(number).max();
        let tags = self.tags.steps_in_turn(true, 0).chain(self.tags.steps_in_turn(false, 0)).map(number).max();
        let water = self.water.made().filter(|_| self.water_in_turn());
        let ground = self.terrain.sheet().and_then(Sheet::made).filter(|_| self.ground_in_turn());
        placed.max(tags).max(self.environment_made()).max(water).max(ground).unwrap_or(0)
    }

    /// The number of the newest step the Sky tool's Undo or Redo has, undone or
    /// not. What was undone before that step was made is gone.
    pub(super) fn sky_made(&self) -> u64 {
        let tags = self.tags.group_steps(true, 0, of_the_sky).chain(self.tags.group_steps(false, 0, of_the_sky));
        tags.map(number).max().max(self.environment_list_made()).unwrap_or(0)
    }

    /// The step the Sky tool's Undo takes next, and its number: of its own
    /// list, or the step of a tag it changes.
    fn sky_top(&self) -> Option<(Stack, u64)> {
        let listed = self.environment_list(true, 0).map(number).next();
        let tags = self.tags.group_steps(true, 0, of_the_sky).map(number).max();
        [(Stack::Environment, listed), (Stack::Tags, tags)]
            .into_iter()
            .filter_map(|(stack, serial)| Some((stack, serial?)))
            .max_by_key(|(_, serial)| *serial)
    }

    /// The step the Sky tool's Redo takes next, and its number.
    fn sky_redo(&self) -> Option<(Stack, u64)> {
        let (floor, made) = (self.sky_newest(), self.sky_made());
        let over = |serial: &u64| floor == 0 || *serial > floor;
        let listed = self.environment_list(false, made).map(number).next().filter(over);
        let tags = self.tags.group_steps(false, made, of_the_sky).map(number).filter(over).min();
        [(Stack::Environment, listed), (Stack::Tags, tags)]
            .into_iter()
            .filter_map(|(stack, serial)| Some((stack, serial?)))
            .min_by_key(|(_, serial)| *serial)
    }

    /// The number of the step the Sky tool's Undo takes next; 0 with none.
    pub(super) fn sky_newest(&self) -> u64 {
        self.sky_top().map_or(0, |(_, serial)| serial)
    }

    /// Whether the Sky tool can undo (`undo`), or redo.
    pub(crate) fn environment_can_undo(&self, undo: bool) -> bool {
        if undo { self.sky_top().is_some() } else { self.sky_redo().is_some() }
    }

    /// One step of the Sky tool back (`undo`) or again. `false` with none to
    /// take (the map's own Undo follows).
    pub(crate) fn environment_step(&mut self, undo: bool) -> bool {
        self.sync_tags();
        let next = if undo { self.sky_top() } else { self.sky_redo() };
        next.is_some_and(|(stack, serial)| self.map_step_of(stack, serial, undo))
    }

    /// Whether the step Undo (`undo`), or Redo, takes next is a change of the
    /// level's own sky or water, with another of the level's tools in hand:
    /// `skybox.arrange` and its like change them whatever is held. It is then
    /// the newest of those, the ground's and the map's, or the oldest undone.
    /// A tool whose steps have no number on the map's counter takes its own.
    #[cfg(feature = "native")]
    pub(super) fn sky_next(&self, undo: bool) -> bool {
        let own = self.world_tool() == WorldTool::Building || self.cameras_take_undo() || self.plan_takes_undo();
        if self.front_page() != Page::World || own || self.blockout.takes_undo() || self.geometry_open() {
            return false;
        }
        let sheet = self.terrain.sheet().filter(|_| self.terrain.takes_undo());
        let ground = |undo, made| sheet.and_then(|sheet| sheet.in_turn(undo, made).next()).map(number);
        let made = ground(true, 0).max(self.map_newest()).unwrap_or(0);
        if undo {
            return self.level_docs_next(true, 0).is_some_and(|serial| serial > made);
        }
        let others = ground(false, made).into_iter().chain(self.map_next_serial(false)).min();
        // One undone before the newest step of the timeline was made is gone.
        let next = self.level_docs_next(false, made.max(self.map_made()));
        next.is_some_and(|serial| serial > made && others.is_none_or(|other| serial < other))
    }

    /// Whether the step Undo (`undo`), or Redo, takes next is a recolour of
    /// the level's pictures while the tool in hand has steps of its own that
    /// the map's are not among: the Textures pane and `bitmap.recolour` change
    /// them whatever is held. It is then newer than what was done with the
    /// tool, or older than what was undone with it. A tool whose steps have no
    /// number on the map's counter takes its own first ([`App::edit_owner`]).
    #[cfg(feature = "native")]
    pub(super) fn recolour_next(&self, undo: bool) -> bool {
        if self.front_page() != Page::World {
            return false;
        }
        let Some((Stack::Pictures, serial)) = self.map_next(undo) else { return false };
        let mesh = |undo| self.geometry_open().then(|| self.geometry_steps(undo).first().map(|step| step.0)).flatten();
        let sheet = self.terrain.sheet().filter(|_| self.terrain.takes_undo());
        let ground = |undo, made| sheet.and_then(|sheet| sheet.in_turn(undo, made).next()).map(number);
        let sky = |undo| {
            let next = if undo { self.sky_top() } else { self.sky_redo() };
            next.filter(|_| self.environment_takes_undo()).map(|(_, serial)| serial)
        };
        let made = mesh(true).max(ground(true, 0)).max(sky(true)).unwrap_or(0);
        if made >= serial {
            return false;
        }
        undo || [mesh(false), ground(false, made), sky(false)].into_iter().flatten().all(|other| serial < other)
    }

    /// The number of the step Undo takes next.
    pub(super) fn map_newest(&self) -> Option<u64> {
        self.map_top().map(|(_, serial)| serial)
    }

    /// Whether the map can undo, and redo.
    pub(super) fn map_can(&self) -> (bool, bool) {
        (self.map_top().is_some(), self.map_redo().is_some())
    }

    /// The step Undo (`undo`) or Redo takes next on a model's page: a
    /// mesh's (`None`), or one of the map's.
    fn model_next(&self, undo: bool) -> Option<Option<(Stack, u64)>> {
        let mesh = &self.modeling.session;
        let painted = |undo| self.textures.painted_since(undo).map(|(tag, serial)| (Stack::Painted(tag), serial));
        let number = |step: Option<(Stack, u64)>| step.map(|(_, serial)| serial);
        let top = self.map_top().into_iter().chain(painted(true)).max_by_key(|(_, serial)| *serial);
        let mesh_top = mesh.step_serial();
        if undo {
            return if mesh_top > number(top) { Some(None) } else { top.map(Some) };
        }
        let floor = number(top).max(mesh_top).unwrap_or(0);
        let redo = self.map_redo_over(floor).into_iter().chain(painted(false).filter(|(_, serial)| *serial > floor)).min_by_key(|(_, serial)| *serial);
        // One whose picture was painted since is wrong by now.
        let mesh_redo = mesh.redo_serial().filter(|serial| *serial > floor && self.carried_refusal(*serial, false).is_none());
        match (redo, mesh_redo) {
            (Some((_, map)), Some(mesh)) if mesh < map => Some(None),
            (Some(step), _) => Some(Some(step)),
            (None, Some(_)) => Some(None),
            (None, None) => None,
        }
    }

    /// Whether a model's page can undo, and redo.
    pub(crate) fn model_can(&self) -> (bool, bool) {
        (self.model_next(true).is_some(), self.model_next(false).is_some())
    }

    /// One step of the model in front back (`undo`) or again: the newest of
    /// the map's and the open meshes'. `false` with none to take.
    pub(super) fn model_step(&mut self, undo: bool) -> bool {
        self.sync_tags();
        match self.model_next(undo) {
            None => false,
            Some(Some(step)) => self.take_map_step(step, undo),
            Some(None) => {
                self.run_model(if undo { ModelAction::Undo } else { ModelAction::Redo });
                true
            }
        }
    }

    /// One step of the map back (`undo`) or again, said in the log.
    /// `false` with none to take. One a compiled script stands on is not
    /// taken, and the log says why. Colours and pictures of the level that
    /// were changed together are two stacks' and one step.
    pub(super) fn map_step(&mut self, undo: bool) -> bool {
        self.sync_tags();
        self.map_next(undo).is_some_and(|step| self.take_map_step(step, undo))
    }

    /// Step `step` back (`undo`) or again, with the steps that were made
    /// together with it ([`super::together`]). It stops at one that is
    /// refused.
    fn take_map_step(&mut self, step: (Stack, u64), undo: bool) -> bool {
        let done = self.take_one_step(step, undo);
        let (mut last, mut more) = (step.1, false);
        while let Some(next) = self.map_next(undo).filter(|next| next.1 != last && self.together.join(last, next.1)) {
            self.take_one_step(next, undo);
            (last, more) = (next.1, true);
        }
        if let Some(group) = self.together.of(last).filter(|_| more) {
            let said = format!("{} {}", if undo { "undid" } else { "redid" }, group.label);
            self.info(said);
        }
        done
    }

    /// Step `top` of tag `id` is about to be undone. What was undone in any
    /// of the tag's histories before it was made is gone for good: with `top`
    /// undone nothing would tell it from what Redo may take.
    pub(super) fn doc_forget_undone(&mut self, id: map::TagId, top: u64) {
        self.tags.forget_undone(id, top);
        self.textures.forget_undone(id, top);
        self.anim_forget_undone(id, top);
        self.sound_mouth_forget_undone(id, top);
    }

    /// The number of the step Undo (`undo`), or Redo, of the map takes next.
    pub(super) fn map_next_serial(&self, undo: bool) -> Option<u64> {
        self.map_next(undo).map(|(_, serial)| serial)
    }

    /// Step `serial` of `stack` back (`undo`) or again.
    #[cfg(not(feature = "native"))]
    fn take_one_step(&mut self, (stack, serial): (Stack, u64), undo: bool) -> bool {
        self.map_step_of(stack, serial, undo)
    }

    /// Step `serial` of `stack` back (`undo`) or again, with the pictures
    /// that were changed with it.
    #[cfg(feature = "native")]
    fn take_one_step(&mut self, (stack, serial): (Stack, u64), undo: bool) -> bool {
        let with = self.pictures_go_with(undo, serial);
        let done = self.map_step_of(stack, serial, undo);
        match self.map_next(undo) {
            Some((stack, next)) if with == Some(next) => self.map_step_of(stack, next, undo) || done,
            _ => done,
        }
    }

    fn map_next(&self, undo: bool) -> Option<(Stack, u64)> {
        if undo { self.map_top() } else { self.map_redo() }
    }

    /// Step `serial` of the tags back (`undo`) or again, with the images that
    /// were added with it.
    pub(super) fn map_tags_step(&mut self, serial: u64, undo: bool) -> bool {
        self.map_step_of(Stack::Tags, serial, undo)
    }

    /// Whether step `serial` of the open map can be taken back now: any of
    /// a tag's, else the map's newest.
    #[cfg(feature = "native")]
    pub(crate) fn can_take_back(&self, serial: u64) -> bool {
        self.tags.has_step(serial, true) || self.map_newest() == Some(serial)
    }

    /// Whether Undo took step `serial` back already: Redo has it.
    #[cfg(feature = "native")]
    pub(crate) fn undo_took(&self, serial: u64) -> bool {
        self.tags.has_step(serial, false) || self.map_next_serial(false) == Some(serial)
    }

    /// Takes step `serial` back, as Undo does it.
    #[cfg(feature = "native")]
    pub(crate) fn take_back(&mut self, serial: u64) -> Result<(), String> {
        if !self.can_take_back(serial) {
            return Err("Later changes sit on top of it: undo those first".to_owned());
        }
        // The newest goes with what was done together with it.
        if self.map_newest() == Some(serial) {
            self.map_step(true);
        } else {
            self.map_tags_step(serial, true);
        }
        match self.can_take_back(serial) {
            // The log says why.
            true => Err(self.log().last().map_or_else(|| "It could not be undone".to_owned(), |l| l.status.text().to_owned())),
            false => Ok(()),
        }
    }

    pub(super) fn map_step_of(&mut self, stack: Stack, serial: u64, undo: bool) -> bool {
        match stack {
            Stack::Placements => {
                if let Some(why) = self.session.step_refusal(undo) {
                    self.error(format!("refused: {why}"));
                    return true;
                }
                if let Some(result) = self.step_script_rename(serial, undo) {
                    match result {
                        Ok(()) => self.info(self.session.status().to_owned()),
                        Err(why) => self.error(why),
                    }
                    return true;
                }
                let done = if undo { self.session.undo() } else { self.session.redo() };
                if done {
                    self.info(self.session.status().to_owned());
                }
                done
            }
            Stack::Path => self.step_path(undo),
            Stack::Events => {
                let label = self.events_step(undo);
                if let Some(label) = label {
                    self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                }
                label.is_some()
            }
            Stack::Painted(tag) => {
                let done = self.textures_undo_in(tag, undo);
                if done {
                    self.info(if undo { "undid what was painted on its picture" } else { "redid what was painted on its picture" });
                }
                done
            }
            Stack::Mesh => {
                self.mesh_away_step(serial, undo);
                true
            }
            Stack::Structures => {
                let label = self.structures_step(undo);
                if let Some(label) = &label {
                    self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                }
                label.is_some()
            }
            Stack::Environment => self.environment_undo_redo(undo),
            Stack::Water => self.desk_mut().water_undo_redo(undo),
            // While it is still changing the step waits, and the log says so.
            Stack::Ground => {
                self.desk_mut().terrain_undo_redo(undo);
                true
            }
            #[cfg(feature = "native")]
            Stack::Pictures => {
                match self.pictures_step(undo) {
                    Ok(label) => self.info(format!("{} {label}", if undo { "undid" } else { "redid" })),
                    Err(why) => self.error(why),
                }
                true
            }
            Stack::Picture => {
                match self.level_picture_step(undo) {
                    Ok(label) => self.info(format!("{} {label}", if undo { "undid" } else { "redid" })),
                    Err(why) => self.error(why),
                }
                true
            }
            Stack::Tags => {
                #[cfg(feature = "native")]
                if let Some(why) = self.carried_refusal(serial, undo) {
                    self.error(why);
                    return true;
                }
                let step = if undo { self.tags.undo_step(serial) } else { self.tags.redo_step(serial) };
                self.push_tag_patches();
                match step {
                    Ok(label) => {
                        #[cfg(feature = "native")]
                        self.carried_follow(serial, undo);
                        self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                        true
                    }
                    Err(why) => {
                        self.error(why);
                        true
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "map_undo_tests.rs"]
mod tests;
