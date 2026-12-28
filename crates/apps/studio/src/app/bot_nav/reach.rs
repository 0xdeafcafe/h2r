//! Whether a player can get into a trigger volume, from the bots' mesh
//! ([`scenario_edit::nav_view::BotNav::area_reach`]). What the mesh cannot
//! know is said, never guessed: it is of the level as it was opened, so
//! ground that was changed since has no answer until it is built.
use std::sync::Arc;

use scenario_edit::BlockKind;
use scenario_edit::nav_view::{AreaReach, BotNav};

use super::{App, BotNavState};

/// What is known of the way into a trigger.
#[derive(Clone, Debug, PartialEq)]
pub enum VolumeReach {
    /// A player on foot stands in it, here.
    Way([f32; 3]),
    /// It has ground in it that no player start gets to on foot.
    NoWay,
    /// The mesh is still read.
    Reading,
    /// Why it cannot be known.
    Unknown(String),
}

impl VolumeReach {
    /// The name the agent API uses.
    pub const fn id(&self) -> &'static str {
        match self {
            Self::Way(_) => "yes",
            Self::NoWay => "no_way_found",
            Self::Reading => "reading",
            Self::Unknown(_) => "cannot_tell",
        }
    }

    pub fn words(&self) -> String {
        match self {
            Self::Way(_) => "A player can reach the trigger".into(),
            Self::NoWay => "No way on foot from a player start to the trigger was found".into(),
            Self::Reading => "Finding the way from the player starts to the trigger".into(),
            Self::Unknown(why) => format!("Can\u{2019}t tell whether a player can reach the trigger: {why}"),
        }
    }
}

/// Where the player starts get to, for the mesh and the starts it was
/// followed with.
#[derive(Default)]
pub(super) struct Followed {
    of: Option<(Arc<BotNav>, Vec<[f32; 3]>)>,
    reached: Option<Vec<bool>>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether a player can get into trigger `index`. The first time a level
    /// is asked about, its mesh is read on a thread of its own. None when
    /// there is no such trigger.
    pub fn volume_reach(&mut self, index: usize) -> Option<VolumeReach> {
        let unknown = |why: &str| Some(VolumeReach::Unknown(why.to_owned()));
        let volume = self.session.volumes()?.triggers.get(index)?;
        if !volume.in_world() {
            return unknown("it moves with a placed object, which only a running game puts in its place");
        }
        let frame = volume.frame;
        if self.ground_is_ahead() {
            return unknown("the ground has changed since the level was built");
        }
        self.want_bot_nav();
        self.poll_bot_nav();
        let nav = match self.bot_nav_state() {
            BotNavState::Ready => self.session.bot_nav()?.clone(),
            BotNavState::Failed => {
                let why = self.bot_nav_error().unwrap_or_default().to_owned();
                return unknown(&format!("the ways through the level did not read. {why}"));
            }
            BotNavState::NoMap => return None,
            BotNavState::Idle | BotNavState::Loading => return Some(VolumeReach::Reading),
        };
        let starts: Vec<[f32; 3]> = self.session.markers().iter().filter(|m| m.block == BlockKind::StartingLocations).map(|m| m.position).collect();
        if starts.is_empty() {
            return unknown("the level has no player starts");
        }
        let kept = &mut self.bot_nav.followed;
        if !kept.of.as_ref().is_some_and(|(of, from)| Arc::ptr_eq(of, &nav) && *from == starts) {
            kept.reached = nav.reached(&starts);
            kept.of = Some((nav.clone(), starts));
        }
        let Some(reached) = &kept.reached else {
            return unknown("no player start stands on ground the bots know");
        };
        match nav.area_reach(reached, &frame) {
            Some(AreaReach::Way(at)) => Some(VolumeReach::Way(at)),
            Some(AreaReach::NoWay) => Some(VolumeReach::NoWay),
            Some(AreaReach::NoGround) => unknown("no ground a player stands on is in it"),
            None => unknown("the box has no usable shape"),
        }
    }

    /// The level's ground is not as the file it was opened from has it.
    fn ground_is_ahead(&self) -> bool {
        let brushes = self.blockout.live.baked.as_ref().is_some_and(|built| Some(built) != self.blockout.doc());
        let painted = self.terrain.sheet().is_some() && !self.terrain.as_built();
        let faces = || {
            let bsps = self.session.scenario().and_then(|s| s.structure_bsps().ok()).unwrap_or_default();
            bsps.into_iter().any(|id| self.tags.is_changed(id) || self.shape_edited(id))
        };
        brushes || painted || faces()
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::nav_view::{BotLink, BotLinkKind, BotPoly};
    use scenario_edit::volumes::Frame;

    use super::*;
    use crate::app::Action;
    use crate::app::shell_tests::Temp;

    /// The invented level with two triggers.
    fn level(t: &Temp) -> App {
        let map = t.0.join("volumes.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_volumes()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        app
    }

    /// Ground two units across under `at`, ground beside it that a link leads
    /// to, and ground far away that none does.
    fn nav(at: [f32; 3]) -> BotNav {
        let ground = |right: f32| {
            let corner = |x: f32, y: f32| [at[0] + right + x, at[1] + y, at[2]];
            let verts = vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
            BotPoly { bsp: 0, poly: 0, verts, normal: [0.0, 0.0, 1.0], out_of_map: false }
        };
        let walk = BotLink { bsp: 0, link: 0, from: 0, to: 1, a: [0.0; 3], b: [0.0; 3], kind: BotLinkKind::Walk, one_way: true };
        BotNav { polys: vec![ground(0.0), ground(2.0), ground(500.0)], links: vec![walk], ..BotNav::default() }
    }

    #[test]
    fn a_trigger_is_reached_from_the_player_starts_or_says_why_it_is_not_known() {
        let t = Temp::new("volume-reach");
        let mut app = level(&t);
        let start = app.session.markers().iter().find(|m| m.block == BlockKind::StartingLocations).unwrap().position;
        app.session.set_bot_nav(Some(Arc::new(nav(start))));
        let put = |app: &mut App, right: f32| {
            let origin = [start[0] + right - 0.5, start[1] - 0.5, start[2]];
            let frame = Frame { origin, forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: [1.0; 3] };
            app.dispatch(Action::SetVolumeFrame { index: 0, frame, merge: None });
            app.volume_reach(0).unwrap()
        };
        assert!(matches!(put(&mut app, 2.0), VolumeReach::Way(_)));
        assert_eq!(put(&mut app, 500.0), VolumeReach::NoWay);
        assert!(matches!(put(&mut app, 250.0), VolumeReach::Unknown(why) if why.contains("no ground")));
        assert_eq!(app.volume_reach(99), None);
        let off = [start[0] + 1000.0, start[1] + 1000.0, start[2] + 1000.0];
        app.session.set_bot_nav(Some(Arc::new(nav(off))));
        assert!(matches!(put(&mut app, 0.0), VolumeReach::Unknown(why) if why.contains("no player start")));
    }

    #[test]
    fn each_answer_has_its_words() {
        assert_eq!(VolumeReach::Way([0.0; 3]).words(), "A player can reach the trigger");
        let unknown = VolumeReach::Unknown("the level has no player starts".into());
        assert!(unknown.words().starts_with("Can\u{2019}t tell") && unknown.words().ends_with("no player starts"));
    }
}
