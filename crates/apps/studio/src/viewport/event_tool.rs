//! The Event tool on the picture (docs/apps/studio/events.md, "On the
//! picture"): a press that does not move picks, one that moves draws an
//! area, and what either picks goes into the event
//! ([`EventAction::Here`]).
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;
use scenario_edit::gameplay_view::Target;
use scenario_edit::layers::LayerId;
use scenario_edit::geometry::Vec3;
use scenario_edit::volumes::Frame;

use super::desk::Desk;
use super::stage::Stage;
use super::tools::{Pointer, Press, drawn_volume};
use super::world_marks::{MARK_WIDTH, Marks};
use super::{StageAction, ViewportView, encounters, gameplay, pick_action_at};
use crate::app::events::EventAction;
use crate::app::events::make::Put;
use crate::theme;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::marks;
use crate::ui::kit::tokens::{self, size, space};

/// How far a press moves, in points, before it draws.
const SLOP: f32 = 4.0;

#[derive(Default)]
pub(crate) struct EventInput {
    /// The tool is in hand: its hand says so.
    pub(crate) on: bool,
    /// What it puts in: a door is picked, and no press draws one.
    pub(crate) put: Put,
    /// The trigger volume the picked event happens in.
    pub(crate) area: Option<usize>,
    /// The level's squads the picked event uses, each with where it stands
    /// and what is said of it there.
    pub(crate) squads: Vec<(Vec3, String)>,
    press: Option<Held>,
}

/// A press that is still down.
#[derive(Clone, Copy)]
struct Held {
    /// Where on the picture, in points.
    from: [f32; 2],
    /// Where on the level.
    at: Option<Vec3>,
    area: Option<Frame>,
}

impl EventInput {
    /// Put away, with what it had under way.
    pub(crate) fn put_away(&mut self) {
        *self = Self::default();
    }

    pub(super) fn drawing(&self) -> bool {
        self.press.is_some()
    }

    /// The name of the event's area and of each squad it uses, where they
    /// stand. One that would cover another goes above it.
    pub(super) fn names(&self, ui: &Ui, desk: &Desk<'_>, over: &super::Over<'_>) {
        if !self.on {
            return;
        }
        let aspect = over.size[0] / over.size[1].max(1.0);
        let picture = marks::Over::new(over.origin, over.size);
        let pixel = |p: Vec3| {
            let uv = over.camera.project(p, aspect)?;
            uv.iter().all(|c| (0.0..=1.0).contains(c)).then(|| [0, 1].map(|i| over.origin[i] + uv[i] * over.size[i]))
        };
        let area = self.area.and_then(|i| {
            let volumes = desk.session.volumes()?;
            let corners = volumes.triggers.get(i)?.frame.corners()?;
            let top = corners.into_iter().max_by(|a, b| a[2].total_cmp(&b[2]))?;
            Some((Icon::Volume, top, volumes.label(i)))
        });
        let squads = self.squads.iter().map(|(at, words)| (Icon::Squad, *at, words.clone()));
        let cursor = ui.cursor_screen_pos();
        let mut taken: Vec<[f32; 4]> = Vec::new();
        for (icon, at, words) in area.into_iter().chain(squads) {
            let Some([x, y]) = pixel(at) else { continue };
            let wide = ui.calc_text_size(&words)[0] + icon::VIEW + 3.0 * space::WORD;
            let left = x - wide * 0.5;
            let top = clear([left, y - size::TOOL - space::WORD, wide, size::TOOL], &taken, space::ICON);
            taken.push([left, top, wide, size::TOOL]);
            picture.chip_of(ui, [left, top], Some(icon), &words, tokens::TEXT);
        }
        ui.set_cursor_screen_pos(cursor);
    }

    /// The area being drawn, and the squads a press can pick.
    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        if self.on && self.put == Put::Squad {
            encounters::members(desk, marks);
        }
        if let Some(corners) = self.area.filter(|_| self.on)
            .and_then(|i| desk.session.volumes()?.triggers.get(i)?.frame.corners())
        {
            marks.wire_box(corners, theme::WARN, MARK_WIDTH);
        }
        if let Some(corners) = self.press.and_then(|p| p.area).and_then(|f| f.corners()) {
            marks.wire_box(corners, theme::WARN, MARK_WIDTH);
        }
    }
}

/// The top of `of` (left, top, width and height) once it is above every one
/// of `taken` it would cover, `gap` apart.
fn clear([x, mut y, w, h]: [f32; 4], taken: &[[f32; 4]], gap: f32) -> f32 {
    while let Some(under) = taken.iter().find(|[a, b, c, d]| x < a + c && *a < x + w && y < b + d && *b < y + h) {
        y = under[1] - h - gap;
    }
    y
}

impl ViewportView {
    /// Its frame. `free` is a pointer on the picture and off every handle;
    /// `press.double` is the second press of a double click.
    pub(crate) fn event_input(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        if !self.tools.event.on || self.tool_armed() {
            self.tools.event.press = None;
            return false;
        }
        if press.cancel && self.tools.event.press.take().is_some() {
            return true;
        }
        let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
        let inside = free && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
        if press.pressed && inside && !press.extend {
            // It would put the same thing in twice.
            if press.double {
                return true;
            }
            let at = self.level_hit(stage, pointer).map(|h| h.point);
            self.tools.event.press = Some(Held { from: pixel, at, area: None });
        }
        let Some(mut held) = self.tools.event.press.take() else { return false };
        let moved = (pixel[0] - held.from[0]).hypot(pixel[1] - held.from[1]) > SLOP;
        if self.tools.event.put != Put::Door
            && (moved || held.area.is_some())
            && let Some(from) = held.at
            // Off the level it stays as it was last.
            && let Some(to) = self.level_hit(stage, pointer)
        {
            held.area = drawn_volume(from, to.point);
        }
        if !press.released {
            self.tools.event.press = Some(held);
            crate::perf::keep_drawing("event area");
            return true;
        }
        match held.area {
            Some(area) => {
                // What was refused is said by the command.
                if stage.perform(StageAction::AddVolume { frame: Some(area), kill: false }).is_ok() {
                    stage.dispatch(StageAction::Event(EventAction::Here));
                }
            }
            None if moved => {}
            None => self.event_pick(stage, pointer, pixel, size),
        }
        true
    }

    /// A press on a thing of the level picks it for the event. One on
    /// nothing clears the selection, and leaves the event.
    fn event_pick(&mut self, stage: &mut dyn Stage, pointer: &Pointer, pixel: [f32; 2], size: [f32; 2]) {
        let projected = self.picture_marks.projected();
        let desk = stage.desk();
        // A member of one of the level's squads stands for its squad.
        if self.tools.event.put == Put::Squad
            && let Some(state) = desk.session.encounters().filter(|s| s.error.is_none())
            && let Some(squad) = encounters::pick_squad(state, &pointer.camera, pointer.aspect, size, pixel)
        {
            stage.dispatch(StageAction::Event(EventAction::Squad(squad)));
            return;
        }
        // The tool shows every area, so it picks one the layers hide.
        let mut layers = desk.layers.clone();
        LayerId::VOLUMES.into_iter().for_each(|id| layers.set(id, true));
        let area = || gameplay::pick_volume(desk.session, &pointer.ray, &layers, None);
        let action = match projected.dot_at(pixel) {
            Some(Target::Volume(i)) => StageAction::SelectVolume(Some(i)),
            // An area is what is wanted, whatever stands in it.
            _ if self.tools.event.put == Put::Area => area().map_or(StageAction::Select(None), |i| StageAction::SelectVolume(Some(i))),
            Some(Target::Placement(kind, i)) => StageAction::Select(Some((kind, i))),
            _ => pick_action_at(desk.session, &pointer.ray, &layers, &BTreeSet::new(), Some(projected), 0),
        };
        let hit = matches!(action, StageAction::Select(Some(_)) | StageAction::SelectVolume(Some(_)));
        stage.dispatch(action);
        if hit {
            stage.dispatch(StageAction::Event(EventAction::Here));
        }
    }
}

#[cfg(test)]
mod tests {
    use rules::events::{Action as Does, Trigger};
    use scenario_edit::fixture;
    use scenario_edit::geometry::{Camera, Ray, Tri, add};

    use super::*;
    use crate::app::shell_tests::Temp;
    use crate::app::{Action, App};

    const SIZE: [f32; 2] = [1600.0, 900.0];

    /// An invented level over a floor, with an area named `yard`, and the
    /// tool in hand.
    fn level(t: &Temp) -> (App, ViewportView) {
        level_of(t, fixture::fixture_with_named_volumes())
    }

    fn level_of(t: &Temp, bytes: Vec<u8>) -> (App, ViewportView) {
        let map = t.0.join("arena.map");
        std::fs::write(&map, bytes).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::SetAllowGrowth(true));
        let c = |x: f32, y: f32| [x, y, -40.0];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![
            Tri { p: [c(-1e3, -1e3), c(1e3, -1e3), c(1e3, 1e3)], n },
            Tri { p: [c(-1e3, -1e3), c(1e3, 1e3), c(-1e3, 1e3)], n },
        ]);
        app.event_apply(EventAction::Start).unwrap();
        let mut view = ViewportView::new();
        view.tools.event.on = true;
        (app, view)
    }

    /// Straight down on `at`, with the pointer at `uv` of the picture.
    fn over(at: Vec3, uv: [f32; 2]) -> Pointer {
        let ray = Ray { origin: add(at, [0.0, 0.0, 50.0]), dir: [0.0, 0.0, -1.0] };
        Pointer { camera: Camera::default(), ray, uv, aspect: SIZE[0] / SIZE[1] }
    }

    fn frame(app: &mut App, view: &mut ViewportView, pointer: Pointer, press: Press) -> bool {
        view.event_input(app, &pointer, press, true, SIZE)
    }

    fn down() -> Press {
        Press { pressed: true, ..Press::default() }
    }

    fn up() -> Press {
        Press { released: true, ..Press::default() }
    }

    fn area_of(app: &mut App) -> Option<String> {
        app.events_now().list.events.first().and_then(|e| match &e.when {
            Trigger::Enters { area, .. } => Some(area.clone()),
            _ => None,
        })
    }

    #[test]
    fn a_drag_draws_an_area_and_puts_it_into_the_event() {
        let t = Temp::new("event-tool-drag");
        let (mut app, mut view) = level(&t);
        let count = |app: &App| app.session.volumes().unwrap().triggers.len();
        let before = count(&app);
        let far = [200.0, 200.0, 0.0];
        assert!(frame(&mut app, &mut view, over(far, [0.4, 0.4]), down()));
        assert!(frame(&mut app, &mut view, over(add(far, [4.0, 3.0, 0.0]), [0.6, 0.6]), Press::default()));
        assert_eq!(count(&app), before, "nothing is added while it is drawn");
        assert!(frame(&mut app, &mut view, over(add(far, [4.0, 3.0, 0.0]), [0.6, 0.6]), up()));
        assert_eq!(count(&app), before + 1);
        assert_eq!(app.session.selected_volume(), Some(before));
        assert_eq!(area_of(&mut app).as_deref(), Some("event_area"));
        // Escape puts one that is being drawn back.
        frame(&mut app, &mut view, over(far, [0.4, 0.4]), down());
        assert!(frame(&mut app, &mut view, over(far, [0.6, 0.6]), Press { cancel: true, ..Press::default() }));
        assert!(!frame(&mut app, &mut view, over(far, [0.6, 0.6]), up()));
        assert_eq!(count(&app), before + 1);
    }

    #[test]
    fn a_name_that_would_cover_another_goes_above_it() {
        let taken = [[0.0, 100.0, 50.0, 20.0], [0.0, 74.0, 50.0, 20.0]];
        assert_eq!(clear([200.0, 100.0, 50.0, 20.0], &taken, 6.0), 100.0);
        assert_eq!(clear([40.0, 110.0, 50.0, 20.0], &taken[..1], 6.0), 74.0);
        assert_eq!(clear([40.0, 110.0, 50.0, 20.0], &taken, 6.0), 48.0);
    }

    #[test]
    fn a_press_on_a_member_spawns_its_squad() {
        let t = Temp::new("event-tool-squad");
        let (mut app, mut view) = level_of(&t, fixture::fixture_with_encounters_at_end());
        view.tools.event.put = Put::Squad;
        app.event_apply(EventAction::Aim(Put::Squad)).unwrap();
        // The one member of `elites`.
        let at = [20.0, 5.0, 0.0];
        let camera = Camera { target: [12.0, 2.0, 0.0], distance: 30.0, ..Camera::default() };
        let uv = camera.project(at, SIZE[0] / SIZE[1]).expect("in the picture");
        let mut click = |app: &mut App, uv: [f32; 2]| {
            let pointer = || Pointer { camera, ..over(at, uv) };
            frame(app, &mut view, pointer(), down());
            frame(app, &mut view, pointer(), up());
        };
        click(&mut app, uv);
        let does = Does::SpawnSquad { squad: "elites".into(), order: None };
        let now = app.events_now();
        assert_eq!(now.list.events[0].actions.last(), Some(&does));
        assert!(now.findings.is_empty(), "{:?}", now.findings);
    }

    #[test]
    fn a_press_picks_the_area_under_it_and_one_on_nothing_leaves_the_event() {
        let t = Temp::new("event-tool-press");
        let (mut app, mut view) = level(&t);
        let yard = app.session.volumes().unwrap().triggers[0].frame.center().unwrap();
        let mut click = |app: &mut App, at: Vec3| {
            frame(app, &mut view, over(at, [0.5, 0.5]), down());
            frame(app, &mut view, over(at, [0.5, 0.5]), up());
        };
        click(&mut app, yard);
        assert_eq!(area_of(&mut app).as_deref(), Some("yard"));
        let text = app.rules.text.clone();
        click(&mut app, [500.0, 500.0, 0.0]);
        assert_eq!((app.session.selected_volume(), app.rules.text == text), (None, true));
        view.tools.event.put_away();
        assert!(!frame(&mut app, &mut view, over(yard, [0.5, 0.5]), down()), "it is not in hand");
    }
}
