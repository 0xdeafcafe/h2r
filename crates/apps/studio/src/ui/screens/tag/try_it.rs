//! The Preview pane's **Drive**, **Fire** and **Damage** tabs
//! (docs/apps/studio/design/tags.md, "Trying it in the game"). The offline
//! preview stays in place until the trial has a fresh game picture.

use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, TextureId, Ui, sys};
use map::TagId;

use super::preview::model;
use crate::app::game_window::Surface;
use crate::app::model_damage::hit::Blow;
use crate::app::{App, tag_tree};
use crate::play::need::{self, Need};
use crate::play::pane_size;
use crate::play::picture::State;
use crate::play::try_it::{self, Kind, Op, Part, Place};
use crate::theme;
use crate::ui::{game_view, interact};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, toggle};
use crate::ui::kit::{icon, menu};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{mid, text};
use crate::ui::shell::Cx;

mod readings;
use readings::{Trace, kmh};

#[derive(Default)]
pub(super) struct TrialUi {
    /// A command refused before the game could take it.
    error: Option<String>,
    /// A request waiting for the open level's game to start.
    waiting: bool,
    gun: Option<TagId>,
    next: Option<Kind>,
    trace: Trace,
}

impl TrialUi {
    pub(super) fn live(&self, app: &App, kind: Kind, tag: TagId) -> bool {
        let view = &app.pairing.trying;
        view.live && !view.leaving && self.subject(app, kind, tag).is_some_and(|id| view.on == Some((kind, id)))
    }

    fn subject(&self, app: &App, kind: Kind, tag: TagId) -> Option<TagId> {
        if kind == Kind::Fire && app.tags.tag(tag).is_some_and(|t| &t.group.0 == b"vehi") { self.gun } else { Some(tag) }
    }

    /// A trial owns the player until its Stop has put the level back.
    pub(super) fn switch(&mut self, app: &mut App, tag: TagId, from: Option<Kind>, to: Option<Kind>) {
        self.error = None;
        self.trace = Trace::default();
        let vehicle = app.tags.tag(tag).is_some_and(|t| &t.group.0 == b"vehi");
        let owns = from.and_then(|kind| self.subject(app, kind, tag).map(|id| (kind, id)))
            .is_some_and(|(kind, id)| app.pairing.trying.on == Some((kind, id)) || try_it::waits(app, kind, id));
        if owns {
            self.error = try_it::request(app, Op::Stop).err();
        }
        self.next = if vehicle && (owns || self.next.is_some()) && self.error.is_none() { to } else { None };
        self.waiting = false;
    }
}

pub(super) fn draw(
    cx: &mut Cx<'_, '_>,
    kind: Kind,
    id: TagId,
    room: [f32; 2],
    state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) {
    let ui = cx.ui;
    Area::here(ui, room).draw(ui, |area| trial(cx, kind, id, area, None, state, still));
}

pub(super) fn draw_joined(
    cx: &mut Cx<'_, '_>,
    kind: Kind,
    id: TagId,
    area: Area,
    tools: Area,
    state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) {
    trial(cx, kind, id, area, Some(tools), state, still);
}

fn trial(
    cx: &mut Cx<'_, '_>,
    kind: Kind,
    id: TagId,
    area: Area,
    tools_area: Option<Area>,
    state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, area);
    let vehicle = cx.app.tags.tag(id).is_some_and(|t| &t.group.0 == b"vehi");
    let id = if vehicle && kind == Kind::Fire {
        let gun = if state.live(cx.app, kind, id) {
            state.gun
        } else {
            dock.top(size::PANE_TOOLS, |row| weapon_to_fire(ui, cx.app, state, row.width())).flatten()
        };
        let Some(gun) = gun else {
            trial_wait(cx, dock, "Choose a weapon to start the firing trial on foot.", still);
            return;
        };
        gun
    } else { id };
    if state.next == Some(kind) {
        if ui.is_key_pressed(Key::Escape) {
            state.next = None;
        } else if cx.app.pairing.trying.on.is_none() {
            state.next = None;
            state.error = try_it::request(cx.app, Op::Try { kind, tag: id, seat: None }).err();
            state.waiting = state.error.is_none();
        } else {
            crate::perf::keep_drawing("leaving the previous trial");
            trial_wait(cx, dock, "Leaving the previous trial. Escape cancels the next one.", still);
            return;
        }
    }
    let active = cx.app.pairing.trying.on == Some((kind, id));
    let waits = try_it::waits(cx.app, kind, id);
    if active {
        cx.app.pairing.trying.seen();
    }
    let pending = active || waits;
    if state.waiting && !pending && let Some(why) = &cx.app.pairing.start_failure {
        state.error = Some(why.clone());
    }
    state.waiting = waits && !active;
    let leaving = active && cx.app.pairing.trying.leaving;
    let live = active && cx.app.pairing.trying.live;
    if kind == Kind::Drive && active {
        let view = &cx.app.pairing.trying;
        if let (Some(thing), Some(sample)) = (&view.thing, view.speed) {
            state.trace.push(thing, sample);
        }
    } else {
        state.trace = Trace::default();
    }
    let readings = (kind == Kind::Drive && live && dock.rest().height() >= size::DRIVE_MIN)
        .then(|| dock.gap(size::PANE_GAP).cut(Edge::Bottom, Len::Is(size::DRIVE_PANEL)));
    let stage = dock.rest();
    let damage_tab = kind == Kind::Damage;
    let head = tools_area.unwrap_or_else(|| {
        if pending || damage_tab { dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS)) } else { stage }
    });
    let foot = damage_tab.then(|| dock.cut(Edge::Bottom, Len::Is(size::MESSAGE_ROW)));
    let body = dock.rest();
    let docked = cx.app.game_window.feeds(Surface::Panel);
    let cancel = pending && !leaving && escape(cx, docked);
    let (frame, picture_error) = if pending && !leaving && !body.is_empty() {
        crate::perf::keep_drawing("tag trial picture");
        match picture(cx, body.size(), live) {
            Ok(frame) => (frame, None),
            Err(why) => (None, Some(why)),
        }
    } else {
        (None, None)
    };

    let (op, off, damage) = if let Some(frame) = frame {
        let op = head.draw(ui, |head| if kind == Kind::Drive { drive_tools(ui, cx.app, head.width()) } else { tools(ui, cx.app, kind, head.width()) }).flatten();
        let input = docked && !cancel && !matches!(&op, Some(Op::Stop)) && cx.app.pairing.trying.busy.is_none();
        game(cx, body, frame, kind, input);
        (op, None, None)
    } else if damage_tab {
        let mut toolbar = Dock::new(ui, head.pad(Pad::sides(space::icon(), 0.0)));
        let damage_tools = toolbar.gap(bar::NEXT).cut(Edge::Right, Len::Is(2.0 * size::TOOL + bar::NEXT));
        let (op, off) = toolbar.fill(|area| {
            if pending {
                (stop_trial(ui, kind, area, live, leaving), None)
            } else {
                launch(ui, cx.app, kind, id, area, &mut state.error, Tone::Primary)
            }
        }).unwrap_or_default();
        (op, off, Some(hurting(cx, id, damage_tools, body)))
    } else {
        stage.draw(ui, |stage| still(cx, stage.size()));
        let mut outcome = (None, None);
        let foot = stage.inset(Stick::Bottom, [stage.width(), size::CHIP], Pad::all(space::word()));
        foot.overlay_controls(ui, "##tag-trial-foot", |area| {
            bar::glass(ui, area.size());
            let content = area.pad(Pad::sides(space::word(), 0.0));
            outcome = if pending {
                (stop_trial(ui, kind, content, live, leaving), None)
            } else {
                launch(ui, cx.app, kind, id, content, &mut state.error, Tone::Link)
            };
        });
        let (op, off) = outcome;
        (op, off, None)
    };

    if let Some(op) = if cancel { Some(Op::Stop) } else { op } {
        if matches!(&op, Op::Again | Op::Stop | Op::Try { .. }) { state.trace = Trace::default(); }
        let starts = matches!(&op, Op::Try { .. });
        state.error = try_it::request(cx.app, op).err();
        state.waiting = starts && state.error.is_none();
        if state.waiting {
            crate::perf::keep_drawing("tag trial starts");
        }
    }

    let view = &cx.app.pairing.trying;
    let why = if active {
        view.why.as_deref()
    } else if pending || state.waiting {
        None
    } else {
        view.ended(kind, id)
    };
    let failure = state.error.as_deref().or(why);
    let restarting = if active { view.restart.as_deref() } else { None };
    let (level, words) = if let Some(why) = failure.or(picture_error.as_deref()) {
        (Level::Error, why)
    } else if let Some(why) = off.as_deref() {
        (Level::Info, why)
    } else if let Some(why) = restarting {
        (Level::Info, why)
    } else if leaving {
        (Level::Info, "Putting the trial away")
    } else if waits || state.waiting {
        (Level::Info, need::waiting(cx.app).map_or("Starting the game", Need::reason))
    } else if active {
        let words = if let Some(busy) = view.busy {
            busy
        } else if frame.is_none() {
            "Waiting for the trial's first game picture"
        } else if !docked {
            "Playing in the Game window"
        } else if cx.app.pairing.input.captured() {
            if kind == Kind::Drive && view.place == Place::Range {
                "Driving in the range. Escape ends the trial and returns to the level."
            } else {
                "Escape ends the trial"
            }
        } else {
            "Click or press Return for game controls or a controller"
        };
        (Level::Info, words)
    } else {
        (Level::Info, damage.as_deref().unwrap_or(""))
    };
    let detail = words;
    let words = if matches!(level, Level::Error) { "Trial unavailable. Hover for details." } else { words };
    if !words.is_empty() {
        let notice = |row: Area| {
            feedback::message(ui, level, words, row.width());
            ui.set_item_tooltip(detail);
        };
        if let Some(foot) = foot {
            foot.pad(Pad::sides(space::icon(), 0.0)).draw(ui, notice);
        } else {
            let image = frame.map_or(stage, |(_, shape)| body.stick(Stick::Centre, shape));
            let pad = Pad { bottom: space::word() + size::CHIP + space::GROUP, ..Pad::all(space::word()) };
            let width = feedback::state_width(ui, words) + size::ICON + space::WORD;
            let notice_area = image.inset(Stick::BottomLeft, [width, size::MESSAGE_ROW], pad);
            if notice_area.height() == size::MESSAGE_ROW {
                notice_area.overlay(ui, |area| {
                    bar::glass(ui, area.size());
                    area.pad(Pad::sides(space::word(), 0.0)).draw(ui, notice);
                });
            }
        }
    }
    if let Some(readings) = readings {
        let fresh = view.speed.is_some();
        readings.paint(t::PANE).scroll(ui, "##drive-readings", |column| {
            column.put(|width| state.trace.draw(ui, Area::here(ui, [width, readings.height()]), fresh, view.drive));
        });
    }
}

fn weapon_to_fire(ui: &Ui, app: &App, state: &mut TrialUi, width: f32) -> Option<TagId> {
    let weapons: Vec<_> = app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
    let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
    let selected = state.gun.and_then(|id| weapons.iter().position(|(tag, _)| *tag == id));
    let tip = Tip::new("Weapon to fire", "Choose a weapon from this level. You leave the vehicle before firing");
    let off = app.pairing.trying.on.is_some().then_some("Leave the current trial first");
    if let Some(n) = Combo::new("trial-gun", tip, selected.map_or("Choose a weapon", |i| names[i]), width)
        .icon(Icon::Weapon).off(off.or(names.is_empty().then_some("This level has no weapons"))).choose(ui, &names, selected.unwrap_or(names.len())) {
        state.gun = Some(weapons[n].0);
    }
    state.gun.filter(|tag| weapons.iter().any(|(t, _)| tag == t))
}

fn trial_wait(cx: &mut Cx<'_, '_>, mut dock: Dock<'_>, words: &str, still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2])) {
    dock.top(size::PANE_TOOLS, |row| {
        feedback::message(cx.ui, Level::Info, words, row.width());
        cx.ui.set_item_tooltip(words);
    });
    dock.fill(|body| still(cx, body.size()));
}

fn stop_trial(ui: &Ui, kind: Kind, area: Area, live: bool, leaving: bool) -> Option<Op> {
    let (words, does) = if live { (stop_words(kind), "Ends the trial") } else { ("Cancel", "Cancels this trial") };
    let stop = Button::new("tag-try-stop", words, does).key(Bound::Own("Esc")).off(leaving.then_some("The trial is being put away"));
    area.stick(Stick::Right, [stop.natural(ui), size::button()]).draw(ui, |cell| stop.width(cell.width()).show(ui)).unwrap_or(false).then_some(Op::Stop)
}

fn stop_words(kind: Kind) -> &'static str {
    if kind == Kind::Fire { "End trial" } else { "Get out" }
}

fn escape(cx: &Cx<'_, '_>, docked: bool) -> bool {
    let ui = cx.ui;
    if !(cx.focused || (docked && cx.app.pairing.input.captured()))
        || cx.studio.popup_was_open
        || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
        || interact::text_active(ui)
    {
        return false;
    }
    // SAFETY: this is the UI thread's context. The shell can own the same
    // press to return focus to the document before the pane is drawn.
    unsafe {
        let key = &*sys::igGetKeyData_Key(Key::Escape as sys::ImGuiKey);
        key.Down && key.DownDuration == 0.0
    }
}

fn launch(
    ui: &Ui,
    app: &mut App,
    kind: Kind,
    id: TagId,
    area: Area,
    error: &mut Option<String>,
    tone: Tone,
) -> (Option<Op>, Option<String>) {
    let (label, does) = match kind {
        Kind::Drive => ("Drive it", "Drive this vehicle in the game"),
        Kind::Fire => ("Try firing…", "Fire this weapon or try its shot in the game"),
        Kind::Damage => ("Try it", "Shoot at this object in the game"),
    };
    let button = Button::new("tag-try-launch", label, does).tone(tone);
    let button = if kind == Kind::Fire { button.icon(Icon::Weapon) } else { button };
    let launch_width = button.natural(ui);
    let has_range_options = app.pairing.trial_options.place == Place::Range;
    let overlay = tone == Tone::Link;
    let preferred = size::dialog_label() + launch_width + space::ICON + if has_range_options { size::TOOL + bar::NEXT } else { 0.0 };
    let area = if overlay { area } else { area.stick(Stick::Left, [preferred, area.height()]) };
    let mut dock = Dock::new(ui, area);
    let start = dock.gap(space::ICON).cut(Edge::Right, Len::Is(launch_width));
    if !overlay {
        dock.gap(bar::NEXT).left(Len::Is(size::dialog_label()), |pick| {
            pick.stick(Stick::Left, [pick.width(), size::TOOL]).draw(ui, |pick| choose_place(ui, app, pick.width(), error));
        });
    }
    if overlay || has_range_options {
        dock.left(Len::Is(size::TOOL), |options| {
            options.stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
                const OPTIONS: &str = "##tag-range-options";
                let glyph = if kind == Kind::Drive { Icon::Settings } else { Icon::More };
                if Tool::new("tag-try-options", glyph, "Range options", "Change the look of the range").side(cell.width()).show(ui) {
                    menu::open_below(ui, OPTIONS, false);
                }
                if let Some(_popup) = menu::popup(ui, OPTIONS) {
                    if overlay {
                        choose_place(ui, app, size::dialog_label(), error);
                    }
                    if app.pairing.trial_options.place == Place::Range && range_effects(ui, &mut app.pairing.trial_options.effects) {
                        *error = None;
                    }
                }
            });
        });
    }
    let off = try_it::off(app, kind, id);
    let op = start.stick(Stick::Centre, [launch_width, size::button()]).draw(ui, |start| {
        button.width(start.width()).off(off.as_deref()).show(ui)
    }).unwrap_or(false).then_some(Op::Try { kind, tag: id, seat: None });
    (op, off)
}

fn choose_place(ui: &Ui, app: &mut App, width: f32, error: &mut Option<String>) {
    let places = ["Range", "Open level"];
    let on = usize::from(app.pairing.trial_options.place == Place::Level);
    let tip = Tip::new("Test location", "Choose the grid range or the level open in Studio");
    if let Some(n) = Combo::new("tag-try-place", tip, places[on], width).bar()
        .icon(place_icon(on)).choose(ui, &places, on)
    {
        app.pairing.trial_options.place = [Place::Range, Place::Level][n];
        *error = None;
    }
}

fn place_icon(on: usize) -> Icon {
    if on == 0 { Icon::Grid } else { Icon::Level }
}

/// Keep the stream and resize request going while the offline preview is up.
/// The running game's newest frame and the size it has in `room`; none
/// while it connects.
pub(in crate::ui::screens) fn picture(cx: &mut Cx<'_, '_>, room: [f32; 2], live: bool) -> Result<Option<(TextureId, [f32; 2])>, String> {
    let now = Instant::now();
    let scale = cx.ui.io().display_framebuffer_scale();
    cx.app.pairing.pane.want(Some([0, 1].map(|i| (room[i] * scale[i]).round() as u32)), now);
    let Some(picture) = cx.app.pairing.picture.as_mut() else { return Ok(None) };
    picture.show(now);
    picture.poll(now);
    match picture.state(now) {
        State::Failed(why) => return Err(why),
        State::Closed if live => return Err("The game's picture closed".to_owned()),
        State::Closed | State::Connecting => return Ok(None),
        State::Open | State::Stalled => {}
    }
    if !live {
        return Ok(None);
    }
    let Some(frame) = picture.frame() else { return Ok(None) };
    let shape = pane_size::letterbox(room, [frame.width, frame.height]);
    let texture = cx.studio.play.game_view.upload(picture, cx.gpu);
    Ok(texture.map(|texture| (texture, shape)))
}

/// Draw the active trial in another document that owns the same subject.
pub(in crate::ui::screens) fn show_trial_game(cx: &mut Cx<'_, '_>, area: Area, tag: TagId) -> Result<bool, String> {
    let Some((kind, active)) = cx.app.pairing.trying.on else { return Ok(false) };
    if active != tag {
        return Ok(false);
    }
    let live = cx.app.pairing.trying.live && !cx.app.pairing.trying.leaving;
    cx.app.pairing.trying.seen();
    if let Some(frame) = picture(cx, area.size(), live)? {
        game(cx, area, frame, kind, true);
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Only interpret the picture against the very map its handles belong to.
pub(in crate::ui::screens) fn targets(app: &App, tag: Option<TagId>) -> Option<(u64, Vec<u32>)> {
    let sample = app.pairing.shown.as_ref()?;
    if sample.stale || !app.pairing.matches_sample(app, sample) || app.browsing().is_some() {
        return None;
    }
    let ids = sample.objects.iter().filter(|o| tag.is_some() && o.tag == tag.map(|t| t.0)).map(|o| o.id).collect();
    Some((sample.epoch, ids))
}

pub(in crate::ui::screens) fn offer_play(cx: &mut Cx<'_, '_>) {
    use crate::play::pair::Request;
    let off = Request::Play.refusal(&cx.studio.play.play.displayed_link(cx.app));
    let tip = "Use Play to build and reload the level with pending edits when needed";
    if Button::new("effect-reload", "Play level", tip).off(off).show(cx.ui) {
        cx.studio.play.play.request(Request::Play);
    }
}

/// A ray into the level, never a guess about a moving object's depth.
pub(in crate::ui::screens) fn level_point(cx: &mut Cx<'_, '_>, room: [f32; 2], pick: bool)
    -> Result<Option<[[f32; 3]; 2]>, &'static str> {
    use scenario_edit::geometry::{Ray, add, cross, normalize, scale};
    let Some((texture, shape)) = picture(cx, room, true).map_err(|_| "The game picture closed. Reconnect the game")? else {
        return Err("Waiting for a picture from the game");
    };
    let ui = cx.ui;
    let tip = Tip::new("Running game", if pick {
        "Click the level or press Enter for the centre. Moving objects are ignored"
    } else { "Choose an object and marker above" });
    let Some(hit) = Area::here(ui, room).stick(Stick::Centre, shape).draw(ui, |area| {
        Stage { id: "effect-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false }
            .show_as(ui, area.size(), &[], None)
    }) else { return Ok(None) };
    let Some([u, v]) = hit.at.or_else(|| hit.touch.key(ui, Key::Enter).then_some([0.5; 2])).filter(|_| pick) else {
        return Ok(None);
    };
    let camera = cx.app.pairing.picture.as_ref().and_then(|p| p.frame()).and_then(|f| f.camera)
        .ok_or("This picture has no camera. Choose a marker instead")?;
    let right = normalize(cross(camera.forward, camera.up));
    let up = cross(right, camera.forward);
    let half = (camera.fov * 0.5).tan();
    let shift = add(scale(right, (2.0 * u - 1.0) * half * shape[0] / shape[1].max(1.0)), scale(up, (1.0 - 2.0 * v) * half));
    let ray = Ray { origin: camera.position, dir: normalize(add(camera.forward, shift)) };
    let surface = crate::viewport::placing::surface_hit(cx.app.session.world().0, &ray)
        .ok_or("No level surface here. Try a wall or the ground")?;
    Ok(Some([surface.point, surface.normal]))
}

fn game(cx: &mut Cx<'_, '_>, room: Area, (texture, shape): (TextureId, [f32; 2]), kind: Kind, input: bool) {
    let ui = cx.ui;
    let tip = Tip::new("The running game", "Click to play with the keyboard, mouse or controller. Escape ends the trial");
    room.stick(Stick::Centre, shape).draw(ui, |image| {
        let hit = Stage { id: "tag-try-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false }
            .show_as(ui, image.size(), &[], None);
        game_facts(ui, cx.app, image, kind);
        if input {
            if cx.app.pairing.input.captured() {
                game_view::play_input(ui, cx.app, hit.touch.hovered, image.corners().0, image.size());
            } else if hit.touch.key(ui, Key::Enter) || (hit.touch.hovered && ui.is_mouse_clicked(MouseButton::Left)) {
                cx.app.pairing.input.request_capture();
            }
        }
    });
}

fn game_facts(ui: &Ui, app: &App, image: Area, kind: Kind) {
    let view = &app.pairing.trying;
    let inset = Pad::all(space::word());
    let available = image.pad(inset);
    if available.height() < size::CHIP {
        return;
    }
    if kind == Kind::Damage {
        if let Some([body, shield]) = view.vitality {
            let percent = |fraction: f32| fraction.clamp(0.0, 1.0) * 100.0;
            let chip = available.stick(Stick::BottomLeft, [available.width(), size::CHIP]);
            chip.overlay(ui, |chip| {
                let ([left, _], [_, bottom]) = chip.corners();
                bar::facts(ui, [left, bottom], chip.width(), &format!("Body {:.0}%", percent(body)), &format!("Shield {:.0}%", percent(shield)));
            });
        }
        return;
    }
    let place = match view.place {
        Place::Range if kind == Kind::Drive && view.drive.is_some() => "Range  ·  Flat ground",
        Place::Range => "Range",
        _ => "Open level",
    };
    let location = chip_width(ui, Some(Icon::Play), place);
    picture_fact(ui, image.inset(Stick::TopLeft, [location, size::CHIP], inset), Some(Icon::Play), place);
    let status = if kind == Kind::Drive { "Driving" } else { "Firing trial" };
    let mut foot = Dock::new(ui, available.stick(Stick::Bottom, [available.width(), size::CHIP]));
    let status_area = foot.gap(space::WORD).cut(Edge::Right, Len::Is(chip_width(ui, Some(Icon::Controller), status)));
    picture_fact(ui, status_area, Some(Icon::Controller), status);

    if kind == Kind::Drive {
        if let Some((_, _, _, speed)) = view.speed {
            let mut words = format!("{:.0} km/h", kmh(speed));
            if let Some(drive) = view.drive {
                words += &gear_and_wheels(drive);
            }
            let area = foot.rest().stick(Stick::Left, [chip_width(ui, None, &words), size::CHIP]);
            picture_fact(ui, area, None, &words);
        }
    } else if let Some(weapon) = view.holds.and_then(|id| app.tags.tag(id)) {
        let name = tag_tree::leaf(&weapon.name);
        let area = foot.rest().stick(Stick::Left, [chip_width(ui, Some(Icon::Weapon), name), size::CHIP]);
        picture_fact(ui, area, Some(Icon::Weapon), name);
    }
}

fn gear_and_wheels(drive: try_it::DriveTelemetry) -> String {
    let suffix = match drive.gear {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    let down = drive.wheels_down.into_iter().filter(|down| *down).count();
    format!("  ·  {}{suffix} gear  ·  {down} wheels down", drive.gear)
}

fn chip_width(ui: &Ui, icon: Option<Icon>, words: &str) -> f32 {
    2.0 * space::WORD + ui.calc_text_size(words)[0].ceil() + icon.map_or(0.0, |_| size::ICON + space::ICON)
}

pub(in crate::ui::screens) fn stage_fact(ui: &Ui, area: Area, icon: Icon, words: &str) {
    let width = chip_width(ui, Some(icon), words);
    picture_fact(ui, area.inset(Stick::TopLeft, [width, size::CHIP], Pad::all(space::word())), Some(icon), words);
}

fn picture_fact(ui: &Ui, area: Area, icon: Option<Icon>, words: &str) {
    if area.height() != size::CHIP || area.width() <= 2.0 * space::WORD {
        return;
    }
    area.overlay(ui, |chip| {
        bar::glass(ui, chip.size());
        let content = chip.pad(Pad::sides(space::word(), 0.0));
        let mut row = Dock::new(ui, content);
        if let Some(glyph) = icon.filter(|_| content.width() > size::ICON + space::ICON) {
            row.gap(space::ICON).left(Len::Is(size::ICON), |cell| {
                let ([x, y], _) = cell.corners();
                icon::draw_at(ui, glyph, [x, mid(y, cell.height(), size::ICON)], size::ICON, 1.0);
            });
        }
        row.fill(|cell| {
            let ([x, y], _) = cell.corners();
            text(ui, &theme::paint(), x, y, cell.height(), cell.width(), t::TEXT, words);
        });
    });
}

fn range_effects(ui: &Ui, on: &mut bool) -> bool {
    let tip = Tip::new("Ground and Chief effects", "At launch, light the grid and use simulator armour. Reduced motion keeps the glow without rings");
    toggle(ui, "tag-range-effects", &tip, on, false, None)
}

/// The active driving trial keeps its range commands to the left and its exit to the right.
fn drive_tools(ui: &Ui, app: &mut App, width: f32) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| "Wait until it is ready");
    let range = view.place == Place::Range;
    let effects = &mut app.pairing.trial_options.effects;
    let stop = Button::new("tag-try-stop", "Get out", "Ends the trial").icon(Icon::Stop).key(Bound::Own("Esc"));
    let mut op = None;
    bar::pane_bar(ui, "tag-try-drive-more", width, stop.natural(ui), |end, _| {
        if matches!(end, bar::End::Right) {
            if bar::centred(ui, size::button(), || stop.show(ui)) {
                op = Some(Op::Stop);
            }
            return;
        }
        let places = ["Range", "Open level"];
        let on = usize::from(!range);
        let tip = Tip::new("Test location", "Choose the grid range or the level open in Studio");
        let _ = Combo::new("tag-try-place", tip, places[on], size::dialog_label() + space::WORD).bar()
            .icon(place_icon(on)).off(Some("End this trial to choose another location")).choose(ui, &places, on);
        const OPTIONS: &str = "##tag-range-options";
        if range || view.seats.len() > 1 {
            bar::next(ui);
            if Tool::new("tag-try-options", Icon::Settings, "Range options", "Change the look of the range or choose another seat").more().show(ui) {
                menu::open_below(ui, OPTIONS, false);
            }
            if let Some(_popup) = menu::popup(ui, OPTIONS) {
                if range {
                    range_effects(ui, effects);
                    feedback::message(ui, Level::Info, "For the next run", ui.content_region_avail()[0]);
                }
                if view.seats.len() > 1 {
                    let names: Vec<_> = view.seats.iter().map(String::as_str).collect();
                    let on = view.seat.as_deref().and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
                    let tip = Tip::new("Seat", "Where you sit in it");
                    let room = ui.content_region_avail()[0].max(size::TOOL);
                    if let Some(n) = Combo::new("tag-try-seat", tip, names[on], room).off(off).choose(ui, &names, on) {
                        op = Some(Op::Seat(names[n].to_owned()));
                    }
                }
            }
        }
        bar::gap(ui);
        if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
            op = Some(Op::Again);
        }
        let flat = off.or((!view.stage).then_some("There was no room for the stage here"));
        for (id, icon, name, does, command, off) in [
            ("tag-try-upright", Icon::Rotate, "Upright", "Turns it back on its wheels", Op::Upright, off),
            ("tag-try-ramp", Icon::Ramp, "Ramp", "Puts it before the ramp, 30 degrees and open at its end", Op::Go(Part::Ramp), flat),
            ("tag-try-slope", Icon::Raise, "Slope", "Puts it on the slope, 15 degrees", Op::Go(Part::Slope), flat),
            ("tag-try-drop", Icon::Drop, "Drop", "Puts it over a drop", Op::Go(Part::Drop), off),
        ] {
            bar::next(ui);
            let button = Button::new(id, name, does).icon(icon).off(off);
            if bar::centred(ui, size::button(), || button.show(ui)) {
                op = Some(command);
            }
        }
    });
    op
}

fn tools(ui: &Ui, app: &App, kind: Kind, width: f32) -> Option<Op> {
    let view = &app.pairing.trying;
    let off = view.busy.map(|_| "Wait until it is ready");
    let stop = Button::new("tag-try-stop", stop_words(kind), "Ends the trial").icon(Icon::Stop).key(Bound::Own("Esc"));
    let mut op = None;
    bar::pane_bar(ui, "tag-try-tools-more", width, stop.natural(ui), |end, room| match end {
        bar::End::Left => {
            let weapons: Vec<_> = app.tags.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
            let names: Vec<_> = weapons.iter().map(|(_, name)| *name).collect();
            let on = view.holds.and_then(|id| weapons.iter().position(|(w, _)| *w == id));
            let tip = Tip::new("Weapon", "What is in your hands");
            let shown = on.map_or("Your own", |n| names[n]);
            if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
                op = Some(Op::Again);
            }
            bar::gap(ui);
            let width = (room - size::TOOL - bar::GAP).min(size::FORM_INLINE_MIN).max(size::TOOL);
            if let Some(n) = Combo::new("tag-try-weapon", tip, shown, width).icon(Icon::Weapon).bar().off(off).choose(ui, &names, on.unwrap_or(names.len())) {
                op = Some(Op::Hold(weapons[n].0));
            }
        }
        bar::End::Right => {
            if bar::centred(ui, size::button(), || stop.show(ui)) {
                op = Some(Op::Stop);
            }
        }
    });
    op
}

/// The offline Damage preview, including its part list, stays put at launch.
fn hurting(cx: &mut Cx<'_, '_>, id: TagId, actions: Area, body: Area) -> String {
    let ui = cx.ui;
    let hurt = cx.app.model_hurt(id);
    let known = hurt.as_ref().err().map(String::as_str);
    let mut blow = None;
    let buttons = actions.columns(&[Len::Is(size::TOOL); 2], bar::NEXT);
    if buttons[0].stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
        Tool::new("tag-try-destroy", Icon::Skull, "Destroy it", "Shows it with nothing left").off(known).side(cell.width()).show(ui)
    }).unwrap_or(false) {
        blow = Some(Blow::Left(0.0));
    }
    let mend_off = known.or(hurt.as_ref().is_ok_and(|(_, hurt)| hurt.is_new()).then_some("It is as new"));
    let mend = buttons[1].stick(Stick::Centre, [size::TOOL; 2]).draw(ui, |cell| {
        Tool::new("tag-try-mend", Icon::Undo, "Mend it", "Shows it as new").off(mend_off).side(cell.width()).show(ui)
    }).unwrap_or(false);

    let mut dock = Dock::new(ui, body);
    if let Ok((plan, hurt)) = &hurt
        && !plan.parts.is_empty()
    {
        let rows = (plan.parts.len() as f32 * size::row()).min((body.height() * 0.4).max(size::row()));
        let list = dock.cut(Edge::Bottom, Len::Is(rows));
        dock.fill(|body| model(cx, id, body.size()));
        list.scroll(ui, "##tag-try-parts", |column| {
            column.put(|width| {
                for (n, part) in plan.parts.iter().enumerate() {
                    let section = part.section.and_then(|s| plan.sections.get(s));
                    let off = section.is_none().then_some("Nothing hits it: its damage is the whole's");
                    let state = hurt.state(&part.name);
                    let row = format!("tag-try-part-{n}");
                    let row = Row::new(&row, &part.name).list().note(state.label()).does("A click hurts it until its next state shows").off(off);
                    if row.show_width(ui, width).clicked
                        && let Some(section) = section
                    {
                        blow = Some(Blow::Hit { section: part.section, damage: plan.points(section).max(1.0) });
                    }
                }
            });
        });
    } else {
        dock.fill(|body| model(cx, id, body.size()));
    }
    if mend {
        cx.app.model_mend(id);
    }
    if let Some(blow) = blow
        && let Err(why) = cx.app.model_blow(id, blow, 1)
    {
        cx.app.error(why);
    }
    match &hurt {
        Err(why) => why.clone(),
        Ok((_, hurt)) if hurt.destroyed => "Destroyed".to_owned(),
        Ok((_, hurt)) if hurt.dead => "Dead".to_owned(),
        Ok((_, hurt)) => format!("{:.0}% left", hurt.whole * 100.0),
    }
}
