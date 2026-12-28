//! What is in this sky, the nearest at the top: the rows of
//! `world::sky::layers`, with a search over them, and under them the colours
//! behind it all as they go from overhead down to the horizon.

use dear_imgui_rs::Ui;
use sky_edit::{Backdrop, Gradient, Op, Sky, Worth};

use super::open::Open;
use super::{act, arrange, edit, told};
use crate::app::App;
use crate::app::shortcuts::Command;
use crate::app::sky_list::{Arrange, SkyAction};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::colour::{Stop, Upright};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick, column};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::field;
use crate::ui::screens::world::land;
use crate::ui::screens::world::sky::{Sky as SkyInspector, dials::Dials};
use crate::ui::screens::world::sky::layers::{self, List};
use crate::ui::shell::Cx;

/// How high the bar of colours is, and how many of them it has.
const COLOURS: usize = 46;

/// A colour of the way up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mark {
    #[default]
    Top,
    /// A stop, by its place in the document.
    Stop(usize),
    Horizon,
}

impl Mark {
    /// The dial of its colour.
    fn field(self) -> String {
        match self {
            Mark::Top => "top".to_owned(),
            Mark::Stop(n) => format!("stop{}", n + 1),
            Mark::Horizon => "horizon".to_owned(),
        }
    }
}

#[derive(Default)]
pub(super) struct Left {
    /// The search wants the keyboard.
    pub find: bool,
    typed: String,
    list: List,
    mark: Mark,
    /// The frame the colours last had the keyboard in.
    focused: Option<usize>,
}

/// The marks of `gradient` at `hour`, from the top down.
fn marks(gradient: &Gradient, hour: f32) -> Vec<Mark> {
    let mut stops: Vec<(f32, usize)> = gradient.stops.iter().enumerate().map(|(n, s)| (sky_edit::day::at(&s.up, hour), n)).collect();
    stops.sort_by(|a, b| b.0.total_cmp(&a.0));
    std::iter::once(Mark::Top).chain(stops.into_iter().map(|(_, n)| Mark::Stop(n))).chain([Mark::Horizon]).collect()
}

impl Left {
    /// Whether the arrows and Delete are the colours'.
    pub(super) fn focused(&self, ui: &Ui) -> bool {
        self.focused.is_some_and(|frame| ui.frame_count() - frame <= 1)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, open: &mut Open, air: Option<&mut SkyInspector>) {
        let Some(sky) = cx.app.level_sky().cloned() else {
            return made_with(cx, open);
        };
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |area| self.tools(cx, open, &sky, area.width()));
        dock.search(|area| {
            if std::mem::take(&mut self.find) {
                ui.set_keyboard_focus_here();
            }
            let find = Tip::new("Search this sky", "Shows only what has this in its name").key(Bound::Shell(Command::Find));
            field::search(ui, "skybox-find", find, "Search this sky", &mut self.typed, area.width());
        });
        dock.rest().scroll(ui, "##skybox-left", |body| {
            let hour = cx.app.sky_hour();
            let (ops, done) = body.put(|_| self.list.rows(cx, hour, &self.typed));
            told(cx.app, done);
            edit(cx.app, &ops);
            let runs = cx.app.pairing.environment.playing();
            let dials = Dials::new(&sky, hour, runs);
            if "sun".contains(&self.typed.trim().to_lowercase()) {
                let up = sky_edit::angles(sky.day.sun(hour))[1];
                let note = if up >= 0.0 { format!("{up:.0}° up") } else { "Below horizon".into() };
                let sun = Row::new("skybox-pick-sun", "Sun").icon(Icon::Sky).list().selected(cx.app.sky_sun_picked(), cx.focused)
                    .note(&note).does("Shows the sun at this hour, its place, colour and light");
                if body.put(|width| sun.show_width(ui, width)).clicked {
                    cx.app.sky_pick_sun();
                    cx.show_pane(super::PICKED);
                }
            }
            body.put(|_| self.behind(cx, &dials));
            if let Some(air) = air {
                body.put(|_| air.draw_skybox_air(cx, &dials));
            }
        });
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, open: &mut Open, sky: &Sky, width: f32) {
        let ui = cx.ui;
        bar::pane_tools(ui, width, size::TOOL, |end| match end {
            End::Left => {
                let add = Tool::new("skybox-add", Icon::Add, "Add to the sky", "Adds a layer to this sky").show(ui);
                crate::ui::kit::button::fly_out(ui, "skybox-add", add, || {
                    if let Some(op) = layers::add_rows(ui, cx.app, sky) {
                        edit(cx.app, &[op]);
                    }
                });
                bar::next(ui);
                tools(ui, cx.app);
            }
            End::Right => {
                let does = "Any level's sky of the disc, to take whole or a piece of";
                if Tool::new("skybox-open", Icon::Open, "Open one of the game's skies", does).key(Bound::Panel("Open one of the game's skies")).show(ui) {
                    open.ask();
                }
            }
        });
    }

    /// The colours behind everything.
    fn behind(&mut self, cx: &mut Cx<'_, '_>, dials: &Dials<'_>) {
        let ui = cx.ui;
        let (sky, hour) = (dials.sky, dials.hour);
        let what = match &sky.backdrop {
            Backdrop::Gradient(_) => "gradient",
            Backdrop::Picture(_) => "a picture",
            Backdrop::Plain(_) => "one colour",
        };
        let picked = cx.app.sky_picked().all().is_empty() && !cx.app.sky_sun_picked();
        let does = "Behind all of the sky. Its numbers are under Sky, at the right";
        if Row::new("skybox-behind", "Behind it all").icon(Icon::Colour).list().selected(picked, cx.focused).note(what).does(does).show(ui).clicked {
            cx.app.sky_pick(Vec::new());
            cx.app.pairing.environment.picked = Some(crate::app::environment::SkyPick::Sky);
            cx.show_pane(super::SKY);
        }
        if sky.layers.is_empty() {
            land::say(ui, Level::Info, "Nothing is in the sky but its colours");
        }
        let Backdrop::Gradient(gradient) = &sky.backdrop else { return };
        let marks = marks(gradient, hour);
        if !marks.contains(&self.mark) {
            self.mark = Mark::Top;
        }
        let keyed = |field: &str| dials.has_key(&format!("sky.{field}"));
        let stops: Vec<Stop<'_>> = marks
            .iter()
            .map(|mark| {
                let (name, does, up, colour) = match *mark {
                    Mark::Top => ("Overhead", "The colour straight up", 90.0, &gradient.top),
                    Mark::Horizon => ("Horizon", "The colour at the horizon", 0.0, &gradient.horizon),
                    Mark::Stop(n) => {
                        let stop = &gradient.stops[n];
                        ("", "Drag it to where that colour lies. Delete takes it out", sky_edit::day::at(&stop.up, hour), &stop.colour)
                    }
                };
                let name = if name.is_empty() { "On the way up" } else { name };
                Stop { name, does, up, colour: sky_edit::day::at(colour, hour), moves: matches!(mark, Mark::Stop(_)), keyed: keyed(&mark.field()) }
            })
            .collect();
        let colours: Vec<[f32; 3]> = (0..COLOURS).map(|n| gradient.colour(90.0 - n as f32 * 90.0 / (COLOURS - 1) as f32, hour)).collect();
        let picked = marks.iter().position(|m| *m == self.mark).unwrap_or(0);
        let hit = column(ui, |body| body.inset(Pad::sides(space::EDGE, space::GROUP), |strip| {
            strip.put(|width| Upright { id: "skybox-colours", stops: &stops, colours: &colours, ends: [90.0, 0.0], high: size::SKYBOX_RAMP, picked }.show(ui, width))
        }));
        self.focused = hit.focused.then(|| ui.frame_count());
        if let Some(n) = hit.picked {
            self.mark = marks[n];
        }
        if let Some((n, up)) = hit.moved
            && let Some(op) = lifted(sky, marks[n], up, hour)
        {
            edit(cx.app, &[op]);
        }
        let made = match (hit.added, hit.taken.map(|n| marks[n])) {
            (Some(up), _) => Some(gradient.with_stop(up, hour)),
            (None, Some(Mark::Stop(n))) => Some(gradient.without_stop(n)),
            _ => None,
        };
        match made {
            Some(Ok(next)) => {
                self.mark = if hit.added.is_some() { Mark::Stop(next.stops.len() - 1) } else { Mark::Top };
                edit(cx.app, &[Op::Backdrop { backdrop: Backdrop::Gradient(next) }]);
                return;
            }
            Some(Err(why)) => told(cx.app, Err(why.to_string())),
            None => {}
        }
        let field = self.mark.field();
        let op = dials.show(cx, "sky", &[&field]);
        edit(cx.app, op.as_slice());
        if let Mark::Stop(_) = self.mark {
            let op = dials.show(cx, "sky", &[&format!("{field}_up")]);
            edit(cx.app, op.as_slice());
        }
    }
}

/// The change that puts a stop so far up.
fn lifted(sky: &Sky, mark: Mark, up: f32, hour: f32) -> Option<Op> {
    let Mark::Stop(_) = mark else { return None };
    let range = sky_edit::gradient::STOP_UP;
    let worth = Worth::Number { value: up.clamp(range[0], range[1]), range, unit: "degrees" };
    sky.turn_dial(&format!("sky.{}_up", mark.field()), hour, worth).ok()
}

/// What is done to all that is picked.
fn tools(ui: &Ui, app: &mut App) {
    let none = app.sky_picked().layers().is_empty().then_some("Pick something in the list first");
    let twice = "Another one like it, before it";
    if Tool::new("skybox-twice", Icon::Duplicate, "Duplicate", twice).key(Bound::Shell(Command::Duplicate)).off(none).show(ui) {
        act(app, &SkyAction::Duplicate);
    }
    bar::next(ui);
    let does = "Takes it half way round the sky";
    if Tool::new("skybox-across", Icon::Mirror, "To the other side", does).key(Bound::Panel("To the other side of the sky")).off(none).show(ui) {
        arrange(app, &Arrange::OtherSide);
    }
    bar::next(ui);
    let does = "Takes it out of the sky";
    if Tool::new("skybox-remove", Icon::Delete, "Remove", does).key(Bound::Shell(Command::Delete)).off(none).show(ui) {
        act(app, &SkyAction::Remove);
    }
}

/// The level has the sky it was made with: no part of it can be changed until
/// it is the author's.
fn made_with(cx: &mut Cx<'_, '_>, open: &mut Open) {
    let (ui, room) = (cx.ui, cx.room);
    let map = cx.app.session.is_open();
    let (words, hint) = if map {
        ("The sky it was made with", "Make it yours to have each part of it here")
    } else {
        ("No level is open", "Open a level to change its sky")
    };
    if !map {
        feedback::empty(ui, "skybox-no-level", Icon::Sky, words, hint, None, room);
        return;
    }
    if cx.app.sky_waits() {
        let hint = "Each part of it is here once the level is read from your disc";
        feedback::empty(ui, "skybox-take", Icon::Sky, "The sky is being read", hint, None, room);
        return;
    }
    let act_words = ("Change this sky", "Takes the sky the level was made with apart, each part of it a piece");
    let button = Button::new("skybox-open-first", "Open one of the game's skies", "Any level's sky of the disc, in place of this one").tone(Tone::Link);
    let mut dock = Dock::new(ui, Area::here(ui, room));
    let foot = dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS));
    let took = dock.fill(|area| feedback::empty(ui, "skybox-take", Icon::Sky, words, hint, Some(act_words), area.size()));
    if took == Some(true) {
        act(cx.app, &SkyAction::Take { map: None, path: None });
    }
    if foot.stick(Stick::Centre, [button.natural(ui), size::BUTTON]).draw(ui, |_| button.show(ui)) == Some(true) {
        open.ask();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks_go_from_the_top_down_however_the_document_has_them() {
        let mut gradient = Gradient::default();
        gradient.stops = vec![sky_edit::gradient::Stop::new(15.0, [0.1; 3]), sky_edit::gradient::Stop::new(34.0, [0.2; 3])];
        assert_eq!(marks(&gradient, 12.0), [Mark::Top, Mark::Stop(1), Mark::Stop(0), Mark::Horizon]);
    }

    #[test]
    fn a_stop_that_is_dragged_changes_its_own_height_and_no_other_mark_has_one() {
        let sky = Sky { backdrop: Backdrop::Gradient(Gradient::default()), ..Sky::default() };
        let mut next = sky.clone();
        next.apply(&lifted(&sky, Mark::Stop(0), 200.0, 12.0).unwrap()).unwrap();
        let Backdrop::Gradient(gradient) = &next.backdrop else { panic!() };
        assert_eq!(sky_edit::day::at(&gradient.stops[0].up, 12.0), sky_edit::gradient::STOP_UP[1]);
        assert!(lifted(&sky, Mark::Top, 20.0, 12.0).is_none());
    }
}
