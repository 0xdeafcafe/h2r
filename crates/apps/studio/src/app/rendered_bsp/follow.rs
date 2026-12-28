//! One owner of the current structure, even with no game connected.
use super::{App, RenderedBsp, Why};
use crate::app::{shell::Page, world_tool::WorldTool};
use scenario_edit::{BlockKind, encounters::{Target, audit::zone_bsp, start_position}};

type Point = [f32; 3];

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Picks {
    encounter: Option<Target>,
    placement: Option<(BlockKind, usize)>,
    volume: Option<usize>,
    room: Option<geometry_edit::Target>,
    tool: Option<WorldTool>,
}

#[derive(Default)]
pub(super) struct Follow {
    last: Picks,
    selected: Option<WhySelected>,
    eye: Option<Point>,
    border: Option<(u16, Point)>,
}

#[derive(Clone, Copy)]
enum WhySelected { Encounter, Placement, Volume, Room }

impl Follow {
    /// `told` is whether the level can say where things stand yet. A pick
    /// made before then holds until it can, wherever the camera went.
    fn changed(&mut self, now: Picks, eye: Point, told: bool) -> Option<WhySelected> {
        let old = std::mem::replace(&mut self.last, now);
        let picked = if now.encounter.is_some() && (old.encounter != now.encounter
            || old.tool != now.tool && now.tool == Some(WorldTool::Squad)) {
            Some(WhySelected::Encounter)
        } else if now.room.is_some() && old.room != now.room {
            Some(WhySelected::Room)
        } else if now.volume.is_some() && old.volume != now.volume {
            Some(WhySelected::Volume)
        } else if now.placement.is_some() && old.placement != now.placement {
            Some(WhySelected::Placement)
        } else { None };
        if picked.is_some() {
            self.selected = picked;
            self.eye = Some(eye);
        } else if !told && self.selected.is_some() {
            self.eye = Some(eye);
        } else if self.eye != Some(eye) || old.tool != now.tool {
            self.selected = None;
        }
        self.selected
    }

    // Within a narrow strip at a seam keep the previous side until the
    // eye is clearly inside. A jump well past the seam resolves at once.
    fn across(&mut self, current: Option<u16>, at: Option<u16>, eye: Point, deep: bool) -> Option<u16> {
        if at == current || current.is_none() || deep || at.is_none() {
            self.border = None;
            return at.or(current);
        }
        if let Some((b, from)) = self.border
            && Some(b) == at
            && (0..3).any(|i| (from[i] - eye[i]).abs() >= 0.1)
        {
            self.border = None;
            return at;
        }
        if self.border.map(|b| b.0) != at {
            self.border = at.map(|b| (b, eye));
        }
        current
    }
}

impl RenderedBsp {
    fn choose(&mut self, game: Option<u16>, shot: Option<u16>, picked: Option<u16>, camera: Option<u16>) {
        let answer = game.map(|b| (b, Why::Game))
            .or_else(|| (!self.follow).then_some(self.pinned.or(self.current)).flatten().map(|b| (b, Why::Picked)))
            .or_else(|| shot.map(|b| (b, Why::Cinematic)))
            .or_else(|| picked.map(|b| (b, Why::Selected)))
            .or_else(|| camera.map(|b| (b, Why::Camera)));
        (self.current, self.why) = answer.unzip();
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub fn bsp_now(&self) -> Option<u16> {
        self.areas.rendered.current
    }

    pub fn bsp_only(&self) -> bool {
        self.areas.rendered.only && self.bsp_now().is_some()
    }

    /// The level's collision is read, which says what stands in which BSP.
    /// It comes some seconds after the picture.
    pub(crate) fn bsps_told(&self) -> bool {
        self.session.collision().is_some()
    }

    /// An explicit pick also counts when the user returns to the same
    /// row after flying away from it.
    pub(in crate::app) fn note_encounter_pick(&mut self) {
        self.areas.rendered.tracking.last.encounter = None;
        self.update_bsp();
    }

    pub fn encounter_bsp(&self, target: Target) -> Option<u16> {
        let e = &self.session.encounters()?.now;
        let zone = |z: usize| u16::try_from(zone_bsp(&e.zones.get(z)?.raw)?).ok();
        match target {
            Target::Squad(s) => {
                let squad = e.squads.get(s)?;
                squad.starts.iter().filter(|r| r[0x10..0x12] == [255, 255]).find_map(|r| {
                    let p = start_position(r);
                    self.session.collision()?.locate(p, None)?;
                    self.bsp_at(p)
                })
                    .or_else(|| zone(usize::try_from(squad.zone()).ok()?))
            }
            Target::Zone(z) | Target::Area(z, _) => self.encounter_point(target)
                .and_then(|p| {
                    self.session.collision()?.locate(p, None)?;
                    self.bsp_at(p)
                }).or_else(|| zone(z)),
            Target::Start(s, i) if e.squads.get(s)?.starts.get(i)?[0x10..0x12] != [255, 255] => {
                zone(usize::try_from(e.squads[s].zone()).ok()?)
            }
            Target::Position(z, i) if e.zones.get(z)?.positions.get(i)?[0xc..0xe] != [255, 255] => zone(z),
            _ => self.bsp_at(self.encounter_point(target)?),
        }
    }

    pub fn update_bsp(&mut self) {
        let list = self.scenario_bsps();
        if list.is_empty() { return; }
        let now = Picks {
            encounter: self.encounters.selected, placement: self.session.selected(),
            volume: self.session.selected_volume(), room: self.areas.selected,
            tool: Some(self.world_tool()),
        };
        let eye = self.session.camera().eye();
        let told = self.bsps_told();
        let kind = self.areas.rendered.tracking.changed(now, eye, told);
        let selected = match kind {
            Some(WhySelected::Encounter) => now.encounter.and_then(|t| self.encounter_bsp(t)),
            Some(WhySelected::Placement) => self.session.selected_transform().and_then(|t| self.bsp_at(t.position)),
            Some(WhySelected::Volume) => self.session.selected_volume_frame().and_then(|f| f.center()).and_then(|p| self.bsp_at(p)),
            Some(WhySelected::Room) => now.room.and_then(|t| list.iter().find(|b| b.tag == t.tag).map(|b| b.index)),
            None => None,
        };
        let shot = if self.front_page() == Page::Cinematics {
            let tick = self.cinematics.shown_tick();
            self.cinematic_shot_bsp(tick)
        } else { None };
        let r = &self.areas.rendered;
        let game = (r.live.on_level && !r.live.held).then(|| r.shown()).flatten();
        let old = r.current;
        let candidate = self.bsp_at(eye);
        let deep = candidate != old && (0..3).all(|axis| [-0.1, 0.1].into_iter().all(|d| {
            let mut probe = eye;
            probe[axis] += d;
            self.bsp_at(probe) == candidate
        }));
        let r = &mut self.areas.rendered;
        let camera = r.tracking.across(old, candidate, eye, deep).or(r.shown()).or(Some(list[0].index));
        let valid = |b: &u16| list.iter().any(|entry| entry.index == *b);
        r.choose(game.filter(valid), shot.filter(valid), selected.filter(valid), camera);
        self.session.set_current_bsp(r.current.map(usize::from));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_then_pin_then_shot_then_selection_then_camera() {
        let mut r = RenderedBsp::default();
        for (game, shot, selected, expected) in [
            (Some(4), Some(3), Some(2), (4, Why::Game)),
            (None, Some(3), Some(2), (3, Why::Cinematic)),
            (None, None, Some(2), (2, Why::Selected)),
            (None, None, None, (1, Why::Camera)),
        ] {
            r.choose(game, shot, selected, Some(1));
            assert_eq!(r.current.zip(r.why), Some(expected));
        }
        r.follow = false;
        r.pinned = Some(2);
        r.choose(Some(4), None, None, None);
        assert_eq!(r.current, Some(4));
        r.choose(None, Some(3), None, None);
        assert_eq!(r.current.zip(r.why), Some((2, Why::Picked)));
    }

    #[test]
    fn a_pick_made_while_the_level_is_read_waits_for_it() {
        let mut f = Follow::default();
        let squad = Picks { encounter: Some(Target::Squad(3)), ..Picks::default() };
        let (here, there) = ([0.0; 3], [9.0, 0.0, 0.0]);
        assert!(matches!(f.changed(squad, here, false), Some(WhySelected::Encounter)));
        assert!(matches!(f.changed(squad, there, false), Some(WhySelected::Encounter)), "the camera went to it");
        assert!(matches!(f.changed(squad, there, true), Some(WhySelected::Encounter)));
        assert!(f.changed(squad, here, true).is_none(), "and flew away from it");
    }

    #[test]
    fn crossing_the_border_requires_more_than_a_wobble() {
        let mut f = Follow::default();
        for (x, at) in [(0.01, 1), (-0.01, 0), (0.01, 1)] {
            assert_eq!(f.across(Some(0), Some(at), [x, 0., 0.], false), Some(0));
        }
        assert_eq!(f.across(Some(0), Some(1), [0.2, 0., 0.], true), Some(1));
    }
}
