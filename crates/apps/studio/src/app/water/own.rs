//! The water a level came with (docs/apps/studio/water.md, "The level's own
//! water"): read from the open level's tags with the level, under the IDs the
//! game gives it, until a running game lists what it has.

use level_packs::water_authored::Doc;
use scenario_edit::Session;
use scenario_edit::geometry::{Ray, dot, sub};
use scenario_edit::water::LevelWater;

use super::{BuiltIn, Water};
use crate::app::App;

/// The keys of the level's own water in the document begin with this.
const OWN: &str = "bsp:";
/// Why the list is short of a Halo 3 level's water.
const IN_PACK: &str = "A Halo 3 level's own water is in its pack: a running game lists it";
/// Why there is no list.
const UNREAD: &str = "This level's own water could not be read";

/// Who the list of the level's own water is from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Lister {
    /// Nothing has listed it.
    #[default]
    Nobody,
    /// The level's tags, all of it or none of what its pack has.
    Tags { all: bool },
    Game,
}

impl Water {
    /// Whether the list of the level's own water is all of it. Until then an
    /// empty one is not an answer.
    pub fn listed(&self) -> bool {
        matches!(self.own_from, Lister::Tags { all: true } | Lister::Game)
    }

    /// Why the list is not all of the level's own water.
    pub fn short(&self) -> Option<&'static str> {
        match self.own_from {
            Lister::Nobody => Some(UNREAD),
            Lister::Tags { all: false } => Some(IN_PACK),
            Lister::Tags { all: true } | Lister::Game => None,
        }
    }

    /// What of the document is of the level's own water: the styles and the
    /// shores by its IDs.
    pub fn own_doc(&self) -> Doc {
        let own = |key: &String| key.starts_with(OWN);
        let styles = self.doc.styles.iter().filter(|(key, _)| own(key)).map(|(key, style)| (key.clone(), style.clone()));
        let shores = self.doc.shores.iter().filter(|(key, _)| own(key)).map(|(key, shore)| (key.clone(), *shore));
        Doc { styles: styles.collect(), shores: shores.collect(), ..Doc::default() }
    }

    /// Whether [`Self::own_doc`] is `was`.
    pub fn own_is(&self, was: &Doc) -> bool {
        self.doc.styles.iter().filter(|(key, _)| key.starts_with(OWN)).eq(&was.styles)
            && self.doc.shores.iter().filter(|(key, _)| key.starts_with(OWN)).eq(&was.shores)
    }

    /// Lists what `session`'s level came with, unless a running game has or
    /// it is the level that was listed last.
    pub(super) fn follow_own(&mut self, session: &Session) {
        let level = Some(session.world_rev());
        if self.own_from == Lister::Game || self.own_level == level {
            return;
        }
        self.own_level = level;
        self.take_own(session.water());
    }

    fn take_own(&mut self, own: Result<Option<&LevelWater>, &str>) {
        let from = match own {
            Ok(Some(water)) => Lister::Tags { all: water.in_pack == 0 },
            Ok(None) => Lister::Nobody,
            Err(why) => {
                self.own_why = Some(format!("{UNREAD}: {why}"));
                Lister::Nobody
            }
        };
        let bodies = own.ok().flatten().map_or(&[][..], |water| &water.bodies);
        let rows = bodies.iter().map(|body| BuiltIn {
            id: body.id.clone(),
            look: body.look.clone(),
            loaded_style: None,
            centre: body.centre,
        });
        self.list_own(rows.collect(), from);
    }

    /// The level's own water is `list`; a pick that is not in it is let go.
    pub(super) fn list_own(&mut self, list: Vec<BuiltIn>, from: Lister) {
        self.built_in = list;
        self.own_from = from;
        if self.builtin_selected.as_ref().is_some_and(|id| !self.built_in.iter().any(|b| b.id == *id)) {
            self.builtin_selected = None;
        }
    }

    /// Another level: nothing has listed its water.
    pub(super) fn forget_own(&mut self) {
        self.built_in.clear();
        self.builtin_selected = None;
        (self.own_from, self.own_level, self.own_why) = (Lister::Nobody, None, None);
    }

    /// The game that listed it is gone: the level's tags do again, and the
    /// next game is asked.
    pub fn game_gone(&mut self, session: &Session) {
        if self.own_from != Lister::Game {
            return;
        }
        (self.own_from, self.own_level, self.looks_asked) = (Lister::Nobody, None, false);
        self.follow_own(session);
    }
}

impl App {
    /// Keeps the list with the open level, and answers a click on it where no
    /// game has listed it.
    pub(super) fn water_own_keep_up(&mut self) {
        self.water.follow_own(&self.session);
        if let Some(why) = self.water.own_why.take() {
            self.error(why);
        }
        if self.water.own_from == Lister::Game {
            return;
        }
        let Some(ray) = self.water.pick_ray.take() else { return };
        if !self.water.on || self.water.drag.is_some() {
            return;
        }
        let limit = self.water_pick_limit(&ray);
        let hit = self.session.water().ok().flatten().and_then(|own| own.hit(&ray, limit));
        if let Some(id) = hit.map(|body| body.id.clone())
            && let Err(why) = self.water_select_builtin(&id)
        {
            self.info(why);
        }
    }

    /// How far along `ray` the shown level is met: a click on the bank must
    /// not pick a second lake behind it.
    pub(crate) fn water_pick_limit(&self, ray: &Ray) -> Option<f32> {
        let met = self.session.surface_hit_visible(ray, &self.layers)?;
        Some(dot(sub(met, ray.origin), ray.dir) / dot(ray.dir, ray.dir))
    }
}
