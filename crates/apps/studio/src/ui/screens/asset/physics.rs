//! The Physics and seats page: marks on the model for its wheels, lift,
//! seats, weight, muzzle, lamps and exhaust. They start where the model says
//! they are and are dragged from there; a seat's way in is dragged along the
//! ground.

use asset_flow::doc::UNITS_PER_METRE;
use asset_flow::guess::side_of;
use asset_flow::{Asset, Drive, Kind, Mark, Seat, Shaped, Side, Sits, StepId, Way as Made, What, Wheel, shape};
use dear_imgui_rs::{Key, MouseButton, Ui};
use dear_imguizmo::{GuizmoExt, Mode, MoveType, Operation};
use map::FourCC;
use scenario_edit::geometry;

use super::model::{Seen, View, projection};
use super::things::Things;
use super::{Way, act, each_way, edit, needs_model, nothing, say};
use crate::app::asset_docs::AssetAction;
use crate::app::model_build::{Surface, on_level};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, button_width};
use crate::ui::kit::field::{Change, Combo, Number, TextField, Vector};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Pad};
use crate::ui::kit::marks::Over;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::model::parts::property;
use crate::ui::shell::Cx;
use crate::viewport::gizmo_look;

/// The corners a ring is drawn with.
const RING: usize = 40;
const ADD: &str = "##asset-mark-add";
const COPY: &str = "##asset-marks-donor";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Shows {
    #[default]
    All,
    Wheels,
    Weight,
    Seats,
}

impl Shows {
    const ALL: [Self; 4] = [Self::All, Self::Wheels, Self::Weight, Self::Seats];

    fn has(self, what: &What) -> bool {
        match self {
            Self::All => true,
            Self::Wheels => matches!(what, What::Wheel(_) | What::Lift { .. }),
            Self::Weight => matches!(what, What::Balance),
            Self::Seats => matches!(what, What::Seat(_)),
        }
    }
}

#[derive(Default)]
pub(super) struct PhysicsPage {
    view: View,
    things: Things,
    shows: Shows,
    /// The mark picked, by name.
    picked: Option<(u64, String)>,
    /// The seat whose way in is dragged.
    entering: Option<String>,
    on_gizmo: bool,
    handle: Option<MoveType>,
}

const DRIVES: [(Drive, &str); 5] = [
    (Drive::Wheels, "Wheels"),
    (Drive::Tracks, "Tracks"),
    (Drive::Hover, "Hovers"),
    (Drive::Fly, "Flies"),
    (Drive::Still, "Stands still"),
];
const SIDES: [(Side, &str); 5] = [(Side::Left, "Left side"), (Side::Right, "Right side"), (Side::Back, "Back"), (Side::Front, "Front"), (Side::Top, "Top")];
const SITS: [(Sits, &str); 3] = [(Sits::Driver, "Driver"), (Sits::Gunner, "Gunner"), (Sits::Passenger, "Passenger")];

fn mark_icon(what: &What) -> Icon {
    match what {
        What::Wheel(_) => Icon::Wheel,
        What::Lift { .. } => Icon::Raise,
        What::Seat(_) => Icon::Players,
        What::Balance => Icon::Weight,
        What::Lamp => Icon::Light,
        What::Exhaust => Icon::Fog,
        What::Muzzle => Icon::Weapon,
    }
}

fn mark_ink(what: &What) -> [f32; 4] {
    match what {
        What::Seat(s) if s.enter.is_none() => t::STAGE_GOLD,
        What::Balance => t::STAGE_GOLD,
        _ => t::STAGE_LINK,
    }
}

/// The name of the next mark that begins with `stem`.
fn free(marks: &[Mark], stem: &str) -> String {
    let there = |name: &str| marks.iter().any(|m| m.name == name);
    if !there(stem) {
        return stem.to_owned();
    }
    (2..).map(|n| format!("{stem}_{n}")).find(|n| !there(n)).unwrap_or_else(|| stem.to_owned())
}

/// A new mark of each sort there is, in the middle of `whole`.
fn new_marks(whole: &Shaped) -> [(&'static str, &'static str, What); 9] {
    let radius = (whole.size()[2] * 0.25).max(0.01);
    let seat = |role| What::Seat(Seat { role, enter: None, from: None, reach: 0.15, moves_like: None });
    [
        ("Wheel", "wheel", What::Wheel(Wheel { radius, width: radius * 0.6, driven: true, steers: 0.0, spring: radius * 0.5 })),
        ("Lift", "lift", What::Lift { radius }),
        ("Driver's seat", "driver", seat(Sits::Driver)),
        ("Passenger's seat", "passenger", seat(Sits::Passenger)),
        ("Gunner's seat", "gunner", seat(Sits::Gunner)),
        ("Balance", "balance", What::Balance),
        ("Muzzle", "muzzle", What::Muzzle),
        ("Lamp", "lamp", What::Lamp),
        ("Exhaust", "exhaust", What::Exhaust),
    ]
}

fn change_mark(cx: &mut Cx<'_, '_>, id: u64, words: &str, field: Option<&str>, name: &str, change: impl FnOnce(&mut Mark)) {
    edit(cx, id, words, field, |a| {
        a.physics.way = Made::Build;
        if let Some(mark) = a.physics.marks.iter_mut().find(|m| m.name == name) {
            change(mark);
        }
    });
}

impl PhysicsPage {
    fn picked<'a>(&self, id: u64, asset: &'a Asset) -> Option<&'a Mark> {
        let (on, name) = self.picked.as_ref()?;
        asset.physics.marks.iter().find(|m| *on == id && m.name == *name)
    }

    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        let loaded = open.loaded().cloned();
        let off = needs_model(&asset);
        let copy_off = cx.app.asset_marks_copy_off(id).err();
        let copies = if asset.kind == Kind::Vehicle { "Copy a vehicle in the game" } else { "Only for vehicles" };
        let mut dock = Dock::new(ui, area);
        each_way(ui, &mut dock, [
            Way { id: "asset-marks-copy", name: "Import", note: copies, does: "Replaces the marks with the ones copied from a vehicle", icon: Icon::Download, on: asset.physics.way == Made::Import, off: copy_off.as_deref() },
            Way { id: "asset-marks-build", name: "Build here", note: "Drag the marks on the model", does: "Pick a mark and drag it, or add one", icon: Icon::Wheel, on: asset.physics.way == Made::Build, off },
            Way { id: "asset-marks-guess", name: "AI first guess", note: "Sets the marks from the model", does: "Puts every mark where the parts say it goes, in place of the ones there are. It is worked out here and nothing is sent", icon: Icon::Star, on: asset.physics.way == Made::Ai, off },
        ], |picked| match picked {
            0 => self.things.open(ui, cx.app, COPY, &[FourCC(*b"vehi")]),
            1 => edit(cx, id, "Build here", None, |a| a.physics.way = Made::Build),
            2 => act(cx, AssetAction::Guess(id)),
            _ => {}
        });
        if let Some(from) = self.things.show(ui, COPY) {
            act(cx, AssetAction::MarksCopy { id, from });
        }
        let Some(loaded) = loaded else {
            dock.fill(|area| nothing(ui, area, Icon::Wheel, "No model yet", "The marks stand on the model: make that first"));
            return;
        };
        let whole = shape::whole(&loaded.shapes);
        dock.top(size::PANE_TOOLS, |area| area.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |_| bar::document_tools(|| {
            let on = Shows::ALL.iter().position(|s| *s == self.shows).unwrap_or_default();
            let tips = ["Shows every mark", "Shows wheels and lift points", "Shows the balance mark", "Shows seats and their ways in"];
            if let Some(at) = tabs::segmented_tips(ui, &["All", "Wheels", "Weight", "Seats"], &tips, "asset-marks-shown", on) {
                self.shows = Shows::ALL[at];
            }
            if asset.kind == Kind::Vehicle {
                bar::next(ui);
                if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                    bar::word(ui, "Truck");
                    let tip = Tip::new("Truck", "See through fades the truck to reveal the ground and its marks");
                    let options = ["Solid", "See through"];
                    let on = usize::from(open.see_through);
                    if let Some(at) = Combo::new("asset-marks-truck", tip, options[on], button_width(ui, "See through")).choose(ui, &options, on) {
                        open.see_through = at == 1;
                    }
                    self.view.surface(if open.see_through { Surface::SeeThrough } else { Surface::Opaque });
                }
            } else {
                self.view.surface(Surface::Opaque);
            }
            bar::next(ui);
            projection(ui, cx.app, id, "asset-marks-perspective", None);
            bar::next(ui);
            if Button::new("asset-mark-add", "Add a mark", "Puts a wheel, a seat, a muzzle or another mark on the model").icon(Icon::Add).show(ui) {
                menu::open_below(ui, ADD, false);
            }
            let mut add = None;
            if let (Some(_menu), Some(whole)) = (menu::popup(ui, ADD), &whole) {
                for (words, stem, what) in new_marks(whole) {
                    if MenuRow::new(&format!("asset-add-{stem}"), words).icon(mark_icon(&what)).show(ui) {
                        add = Some((words, stem, what));
                    }
                }
            }
            if let (Some((words, stem, what)), Some(whole)) = (add, &whole) {
                let name = free(&asset.physics.marks, stem);
                self.picked = Some((id, name.clone()));
                edit(cx, id, &format!("Add {}", words.to_lowercase()), None, |a| {
                    a.physics.way = Made::Build;
                    a.physics.marks.push(Mark { name, at: whole.middle(), facing: 0.0, on: None, what });
                });
            }
        })));
        dock.fill(|area| {
            self.view.take(id, &loaded);
            let shown: Vec<Mark> = asset.physics.marks.iter().filter(|m| self.shows.has(&m.what)).cloned().collect();
            let mut view = std::mem::take(&mut self.view);
            // A press on a seat's way in, or on a seat that has none, drags
            // it along the ground; the picture turns under any other.
            let seen = view.show(cx, area, "Click a mark to pick it, and drag it. Drag beside it to turn the model", |seen| {
                self.enters(ui, seen, &shown);
                self.entering.is_none() && !self.on_gizmo
            });
            self.view = view;
            let Some(seen) = seen else { return };
            if let Some(name) = self.entering.clone()
                && let Some([x, y]) = on_level(&seen.camera, seen.aspect, seen.mouse, 0.0)
                && let Some(whole) = &whole
            {
                change_mark(cx, id, "Way in", Some("enter"), &name, |m| {
                    if let What::Seat(s) = &mut m.what {
                        (s.enter, s.from) = (Some([x, y, 0.0]), Some(side_of([x, y, 0.0], whole)));
                    }
                });
            }
            let over = Over::new(seen.corner, seen.room);
            let names = draw(&over, &seen, &shown);
            let mouse = ui.io().mouse_pos();
            let near = over.point_at(&names, mouse).filter(|_| seen.hit.touch.hovered);
            if seen.hit.at.is_some() && !self.on_gizmo {
                self.picked = near.map(|n| (id, names[n].0.clone()));
            }
            let picked = self.picked(id, &asset).cloned();
            over.named_points(ui, &names, picked.as_ref().map(|m| m.name.as_str()), near);
            if let Some(mark) = picked.filter(|m| self.shows.has(&m.what)) {
                self.gizmo(cx, id, &seen, &mark);
                self.keys(cx, id, &mark);
            } else {
                (self.on_gizmo, self.handle) = (false, None);
            }
            let hint = if asset.physics.marks.is_empty() {
                "Press AI first guess to put the marks on, or add them one at a time"
            } else if shown.iter().any(|m| matches!(m.what, What::Seat(_))) {
                "Drag from a seat to the ground to set where a player gets in."
            } else {
                "Click a mark to pick it, and drag its arrows"
            };
            over.hint(ui, hint);
        });
    }

    /// Takes hold of a way in where it is pressed, and lets go of it.
    fn enters(&mut self, ui: &Ui, seen: &Seen, marks: &[Mark]) {
        if !ui.is_mouse_down(MouseButton::Left) {
            self.entering = None;
        }
        if !seen.hit.touch.pressed || self.on_gizmo {
            return;
        }
        let over = Over::new(seen.corner, seen.room);
        let mut spots = Vec::new();
        for mark in marks {
            let What::Seat(seat) = &mark.what else { continue };
            let picked = self.picked.as_ref().is_some_and(|(_, name)| *name == mark.name);
            // The arrows stand on the seat that is picked.
            let at = seat.enter.or((!picked).then_some(mark.at));
            if let Some(uv) = at.and_then(|p| seen.camera.project(p, seen.aspect)) {
                spots.push((mark.name.clone(), uv));
            }
        }
        self.entering = over.point_at(&spots, ui.io().mouse_pos()).map(|n| spots[n].0.clone());
    }

    /// The arrows on the mark picked. A drag of one is one step.
    fn gizmo(&mut self, cx: &mut Cx<'_, '_>, id: u64, seen: &Seen, mark: &Mark) {
        let ui = cx.ui;
        let handle = self.handle.take().unwrap_or(MoveType::NONE);
        let g = ui.guizmo();
        let _id = g.push_id_str("asset-gizmo");
        g.set_drawlist_window();
        g.set_rect(seen.corner[0], seen.corner[1], seen.room[0], seen.room[1]);
        g.set_orthographic(seen.camera.ortho.is_some());
        gizmo_look::begin(&g, seen.room, handle);
        let view = geometry::flat(&seen.camera.view());
        let projection = geometry::flat(&seen.camera.proj(seen.aspect));
        let mut matrix = gizmo_look::matrix(mark.at, [mark.facing.to_radians(), 0.0, 0.0]);
        let changed = g.manipulate_config(&view, &projection, &mut matrix).operation(Operation::TRANSLATE).mode(Mode::World).build();
        let using = g.is_using();
        let was = self.on_gizmo;
        self.on_gizmo = using || (g.is_over() && !seen.hit.touch.held && !ui.is_mouse_down(MouseButton::Left));
        self.handle = Some(if using { g.active_move_type() } else { g.hovered_move_type() });
        if self.on_gizmo != was {
            crate::perf::keep_drawing("the handle under the pointer");
        }
        if changed {
            let at = [matrix[12], matrix[13], matrix[14]];
            change_mark(cx, id, "Move a mark", Some("gizmo"), &mark.name, |m| m.at = at);
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>, id: u64, mark: &Mark) {
        let ui = cx.ui;
        if cx.focused && !crate::ui::interact::text_active(ui) && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) {
            self.remove(cx, id, &mark.name);
        }
    }

    fn remove(&mut self, cx: &mut Cx<'_, '_>, id: u64, name: &str) {
        self.picked = None;
        edit(cx, id, "Take a mark off", None, |a| a.physics.marks.retain(|m| m.name != name));
    }

    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        if let Some(why) = needs_model(&asset) {
            return say(ui, why);
        }
        if let Some(mark) = self.picked(id, &asset).cloned() {
            self.numbers(cx, id, &mark);
        }
        if asset.kind == Kind::Vehicle {
            weight(cx, id, &asset);
            wheels(cx, id, &asset);
            if let Some(from) = &asset.physics.copied_from {
                let path = crate::ui::screens::model::parts::short(from);
                let mut show = true;
                band(ui, "asset-marks-copied", "Marks copied from", path, &mut show);
            }
        }
        let mut show = true;
        band(ui, "asset-marks", "Marks", &asset.physics.marks.len().to_string(), &mut show);
        let (mut pick, mut out) = (None, None);
        for (n, mark) in asset.physics.marks.iter().enumerate() {
            let on = self.picked.as_ref().is_some_and(|(on, name)| *on == id && *name == mark.name);
            let row = format!("asset-mark-{n}");
            let note = match &mark.what {
                What::Seat(s) if s.enter.is_none() => "No way in",
                _ => mark.on.as_deref().unwrap_or(""),
            };
            let words = super::steps::sentence(&mark.name);
            let hit = Row::new(&row, &words).icon(mark_icon(&mark.what)).note(note).list().selected(on, cx.focused)
                .does("Picks it, to move it and see its numbers").trail_on_hover(Icon::Remove, "Take it off", "Takes the mark off the model").show(ui);
            if hit.trail {
                out = Some(mark.name.clone());
            } else if hit.clicked {
                pick = Some(mark.name.clone());
            }
        }
        if let Some(name) = pick {
            self.picked = Some((id, name));
        }
        if let Some(name) = out {
            self.remove(cx, id, &name);
        }
        if asset.physics.marks.is_empty() {
            say(ui, "None yet. Press AI first guess to start from what the model shows.");
        }
        super::rest::borrowed(cx, &asset, StepId::Physics);
    }

    /// The numbers of the mark picked.
    fn numbers(&mut self, cx: &mut Cx<'_, '_>, id: u64, mark: &Mark) {
        let ui = cx.ui;
        let mut show = true;
        let title = match &mark.what {
            What::Seat(s) => match s.role {
                Sits::Driver => "Driver's seat".to_owned(),
                Sits::Gunner => "Gunner's seat".to_owned(),
                Sits::Passenger => "Passenger's seat".to_owned(),
            },
            _ => super::steps::sentence(&mark.name),
        };
        band(ui, "asset-mark-picked", &title, "", &mut show);
        let mut now = mark.clone();
        let mut field = None;
        let place = if matches!(now.what, What::Seat(_)) { "Sits at" } else { "Stands at" };
        let tip = Tip::new(place, "Ahead, left and up from the middle of its foot, in world units");
        property(ui, "asset-mark-at", tip, "", None, |w| {
            let v = Vector { id: "asset-mark-at-field", tip, width: w, speed: 0.005, decimals: 2, unit: "", steers: false, change: Change::None, off: None };
            if v.show(ui, &mut now.at).changed {
                field = Some("at");
            }
        });
        let mut number = |id: &'static str, name: &'static str, does: &'static str, unit: &'static str, ends: [f32; 2], value: &mut f32| {
            let tip = Tip::new(name, does);
            property(ui, id, tip, "", None, |w| {
                let speed = ((ends[1] - ends[0]) * 0.002).max(0.001);
                if Number::new(id, tip, w).step(speed, if ends[1] > 50.0 { 0 } else { 2 }).unit(unit).ends(ends).show(ui, value) {
                    field = Some(id);
                }
            });
        };
        let mut chose = None;
        match &mut now.what {
            What::Wheel(wheel) => {
                number("asset-wheel-radius", "Radius", "From its middle to the ground", "units", [0.01, 5.0], &mut wheel.radius);
                number("asset-wheel-width", "Width", "How wide the tyre is", "units", [0.01, 5.0], &mut wheel.width);
                number("asset-wheel-steers", "Steers", "How far it turns to steer; nothing for one that does not", "\u{b0}", [0.0, 80.0], &mut wheel.steers);
                number("asset-wheel-spring", "Spring", "How far it moves up and down", "units", [0.0, 2.0], &mut wheel.spring);
                let tip = Tip::new("Driven", "Whether the engine turns it");
                property(ui, "asset-wheel-driven", tip, "", None, |w| {
                    if let Some(at) = Combo::new("asset-wheel-driven-field", tip, if wheel.driven { "Yes" } else { "No" }, w).choose(ui, &["Yes", "No"], usize::from(!wheel.driven)) {
                        wheel.driven = at == 0;
                        chose = Some("Driven by");
                    }
                });
            }
            What::Lift { radius } => number("asset-lift-radius", "Radius", "How wide the push is", "units", [0.01, 5.0], radius),
            What::Seat(seat) => {
                let whose = SITS.iter().position(|s| s.0 == seat.role).unwrap_or_default();
                let tip = Tip::new("Who sits here", "A driver steers, a gunner fires");
                property(ui, "asset-seat-role", tip, "", None, |w| {
                    if let Some(at) = Combo::new("asset-seat-role-field", tip, SITS[whose].1, w).choose(ui, &SITS.map(|s| s.1), whose) {
                        seat.role = SITS[at].0;
                        chose = Some("Who sits here");
                    }
                });
                let from = seat.from.and_then(|s| SIDES.iter().position(|(side, _)| *side == s));
                let tip = Tip::new("Gets in from", "Puts the way in on the ground at that side");
                property(ui, "asset-seat-from", tip, "", None, |w| {
                    let shown = from.map_or("No way in", |n| SIDES[n].1);
                    if let Some(at) = Combo::new("asset-seat-from-field", tip, shown, w).choose(ui, &SIDES.map(|s| s.1), from.unwrap_or(usize::MAX)) {
                        seat.from = Some(SIDES[at].0);
                        chose = Some("Gets in from");
                    }
                });
                number("asset-seat-reach", "Reach", "How near they must stand to get in", "units", [0.01, 2.0], &mut seat.reach);
                let tip = Tip::new("Animations", "The rider animation mode, such as warthog_d. Clear it to match the donor's seat role");
                let mut mode = seat.moves_like.clone().unwrap_or_default();
                property(ui, "asset-seat-animations", tip, "", None, |w| {
                    if TextField::new("asset-seat-animations-field", tip, "As the donor", w).show(ui, &mut mode) {
                        seat.moves_like = (!mode.trim().is_empty()).then(|| mode.trim().to_owned());
                        field = Some("animations");
                    }
                });
            }
            What::Balance | What::Lamp | What::Exhaust | What::Muzzle => {
                number("asset-mark-facing", "Faces", "Turned left from ahead", "\u{b0}", [-180.0, 180.0], &mut now.facing);
            }
        }
        // A side picked in the list puts the way in there.
        if chose == Some("Gets in from")
            && let Some(whole) = cx.app.asset_docs.get(id).ok().and_then(|o| o.loaded()).and_then(|l| shape::whole(&l.shapes))
            && let What::Seat(Seat { enter, from: Some(side), .. }) = &mut now.what
        {
            *enter = Some(asset_flow::guess::beside(now.at, &whole, *side));
        }
        if now != *mark {
            let name = mark.name.clone();
            change_mark(cx, id, chose.unwrap_or("Mark's numbers"), field, &name, |m| *m = now);
        }
    }
}

/// How it moves, and what it weighs.
fn weight(cx: &mut Cx<'_, '_>, id: u64, asset: &Asset) {
    let ui = cx.ui;
    let mut show = true;
    band(ui, "asset-weight", "Weight", "", &mut show);
    let at = DRIVES.iter().position(|d| d.0 == asset.physics.drive).unwrap_or_default();
    let tip = Tip::new("Moves on", "What holds it up and moves it");
    let mut drive = None;
    property(ui, "asset-drive", tip, "", None, |w| drive = Combo::new("asset-drive-field", tip, DRIVES[at].1, w).choose(ui, &DRIVES.map(|d| d.1), at));
    if let Some(n) = drive {
        edit(cx, id, "Moves on", None, |a| a.physics.drive = DRIVES[n].0);
    }
    let mut kilos = asset.physics.weight.unwrap_or_default();
    let tip = Tip::new("Weighs", "In kilograms. Nothing takes it from its size");
    let mut changed = false;
    property(ui, "asset-weighs", tip, if asset.physics.weight.is_none() { "By its size" } else { "" }, None, |w| {
        changed = Number::new("asset-weighs-field", tip, w).step(5.0, 0).unit("kg").ends([0.0, 200_000.0]).show(ui, &mut kilos);
    });
    if changed {
        edit(cx, id, "Weight", Some("weight"), |a| a.physics.weight = (kilos > 0.0).then_some(kilos));
    }
    if let Some(mark) = asset.physics.marks.iter().find(|m| matches!(m.what, What::Balance)) {
        let mut at = mark.at;
        let tip = Tip::new("Balances at", "The centre of mass, measured ahead, left and up");
        let mut changed = false;
        property(ui, "asset-balance", tip, "", None, |w| {
            changed = Vector { id: "asset-balance-field", tip, width: w, speed: 0.005, decimals: 2, unit: "", steers: false, change: Change::None, off: None }.show(ui, &mut at).changed;
        });
        if changed {
            change_mark(cx, id, "Balance", Some("balance"), &mark.name, |m| m.at = at);
        }
    }
    let mut speed = asset.physics.speed.unwrap_or_default() / UNITS_PER_METRE * 3.6;
    let tip = Tip::new("Top speed", "Straight ahead on the flat. Nothing takes it from what lends it its physics");
    let mut changed = false;
    property(ui, "asset-speed", tip, if asset.physics.speed.is_none() { "As the lender" } else { "" }, None, |w| {
        changed = Number::new("asset-speed-field", tip, w).step(0.5, 0).unit("km/h").ends([0.0, 1000.0]).show(ui, &mut speed);
    });
    if changed {
        edit(cx, id, "Top speed", Some("speed"), |a| a.physics.speed = (speed > 0.0).then_some(speed / 3.6 * UNITS_PER_METRE));
    }
}

fn wheels(cx: &mut Cx<'_, '_>, id: u64, asset: &Asset) {
    let ui = cx.ui;
    let count = asset.physics.wheels().count();
    if count == 0 {
        return;
    }
    let mut show = true;
    band(ui, "asset-wheels", "Wheels", &count.to_string(), &mut show);
    let powered = asset.physics.wheels().filter(|(_, w)| w.driven).count();
    let on = if powered == count { 0 } else if powered == 0 { 1 } else { 2 };
    let words = ["All wheels", "No wheels", "Selected wheels"];
    let tip = Tip::new("Driven by", "Powers all or none. Pick individual wheels to power a subset");
    let mut choose = None;
    property(ui, "asset-wheels-driven", tip, "", None, |w| {
        choose = Combo::new("asset-wheels-driven-field", tip, words[on], w).choose(ui, &words[..2], on);
    });
    if let Some(to) = choose {
        edit(cx, id, "Driven wheels", None, |asset| {
            for mark in &mut asset.physics.marks {
                if let What::Wheel(wheel) = &mut mark.what {
                    wheel.driven = to == 0;
                }
            }
        });
    }
    let mut steering = asset.physics.wheels().find_map(|(_, wheel)| (wheel.steers > 0.0).then_some(wheel.steers)).unwrap_or_default();
    let mut spring = asset.physics.wheels().next().map_or(0.0, |(_, wheel)| wheel.spring);
    let various_steering = asset.physics.wheels().any(|(_, wheel)| wheel.steers != 0.0 && wheel.steers != steering);
    let various_springs = asset.physics.wheels().any(|(_, wheel)| wheel.spring != spring);
    let mut steered = false;
    let tip = Tip::new("Steers", "Changes how far the steering wheels turn");
    let off = (steering == 0.0).then_some("Pick a wheel and give it a steering angle first");
    property(ui, "asset-wheels-steers", tip, "", None, |w| {
        steered = Number::new("asset-wheels-steers-field", tip, w).unit("\u{b0}").ends([0.0, 80.0])
            .differs(various_steering).off(off).show(ui, &mut steering);
    });
    if steered {
        edit(cx, id, "Steers", Some("wheels-steer"), |asset| {
            for mark in &mut asset.physics.marks {
                if let What::Wheel(wheel) = &mut mark.what && wheel.steers != 0.0 {
                    wheel.steers = steering;
                }
            }
        });
    }
    let mut sprung = false;
    let tip = Tip::new("Spring", "Changes the travel of every wheel");
    property(ui, "asset-wheels-spring", tip, "", None, |w| {
        sprung = Number::new("asset-wheels-spring-field", tip, w).unit("units").ends([0.0, 2.0])
            .differs(various_springs).show(ui, &mut spring);
    });
    if sprung {
        edit(cx, id, "Spring", Some("wheel-springs"), |asset| {
            for mark in &mut asset.physics.marks {
                if let What::Wheel(wheel) = &mut mark.what {
                    wheel.spring = spring;
                }
            }
        });
    }
    let why = "The drive donor supplies the contact material";
    let tip = Tip::new("Tyre", why);
    property(ui, "asset-wheels-tyre", tip, "", None, |w| {
        Combo::new("asset-wheels-tyre-field", tip, "As the drive donor", w).off(Some(why)).choose(ui, &[], 0);
    });
}

/// A ring of `radius` about `at`, standing along the way it rolls or lying
/// on the ground.
fn ring(seen: &Seen, at: [f32; 3], radius: f32, stands: bool) -> Vec<Option<[f32; 2]>> {
    (0..=RING).map(|n| {
        let (sin, cos) = (n as f32 / RING as f32 * std::f32::consts::TAU).sin_cos();
        let p = if stands { [at[0] + cos * radius, at[1], at[2] + sin * radius] } else { [at[0] + cos * radius, at[1] + sin * radius, at[2]] };
        seen.camera.project(p, seen.aspect)
    }).collect()
}

/// Draws the marks over the picture. Their names and where they are in it.
fn draw(over: &Over, seen: &Seen, marks: &[Mark]) -> Vec<(String, [f32; 2])> {
    let on = |p: [f32; 3]| seen.camera.project(p, seen.aspect);
    let mut names = Vec::new();
    for mark in marks {
        let ink = mark_ink(&mark.what);
        match &mark.what {
            What::Wheel(wheel) => {
                over.trace(&ring(seen, mark.at, wheel.radius, true), ink, false);
                over.trace(&ring(seen, [mark.at[0], mark.at[1], mark.at[2] - wheel.radius], wheel.radius, false), ink, true);
                let up = [mark.at[0], mark.at[1], mark.at[2] + wheel.spring];
                if let (Some(a), Some(b)) = (on(mark.at), on(up)) {
                    over.lines(&[[a, b]], ink, false);
                }
            }
            What::Lift { radius } => over.trace(&ring(seen, mark.at, *radius, false), ink, false),
            What::Seat(seat) => {
                if let Some(enter) = seat.enter {
                    over.trace(&ring(seen, enter, seat.reach, false), ink, false);
                    if let (Some(a), Some(b)) = (on(mark.at), on(enter)) {
                        over.dashed(&[[a, b]], ink);
                        over.dots(&[b], ink);
                    }
                }
            }
            What::Balance => {
                if let (Some(a), Some(b)) = (on(mark.at), on([mark.at[0], mark.at[1], 0.0])) {
                    over.dashed(&[[a, b]], ink);
                }
            }
            What::Lamp | What::Exhaust | What::Muzzle => {
                let (sin, cos) = mark.facing.to_radians().sin_cos();
                let ahead = [mark.at[0] + cos * 0.2, mark.at[1] + sin * 0.2, mark.at[2]];
                if let (Some(a), Some(b)) = (on(mark.at), on(ahead)) {
                    over.lines(&[[a, b]], ink, true);
                }
            }
        }
        if let Some(uv) = on(mark.at) {
            over.dots(&[uv], ink);
            names.push((mark.name.clone(), uv));
        }
    }
    names
}
