//! The Preview pane's **Drive**, **Fire** and **Damage** tabs in the browser
//! (docs/apps/studio-web/web-play.md, "Trying a tag"): the tag stands still in
//! the pane until the page's game has it, and the game's picture is there then.
//! The desktop's other place, the open level, and its ground and armour effects
//! are not here.

use dear_imgui_rs::{Key, TextureId, Ui};
use map::TagId;

use super::trial_tools::{drive_buttons, launch_words, refusal, seat_box, stop_trial, tools, trial_wait, weapon_to_fire};
use crate::app::App;
use crate::play::try_it::{self, Kind, Op};
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(in super::super) struct TrialUi {
    /// What was refused before the game could take it.
    error: Option<String>,
    /// What a vehicle's Fire tab puts in the Spartan's hands.
    gun: Option<TagId>,
}

impl TrialUi {
    /// Another tab is picked: the trial of the one before ends.
    pub(in super::super) fn switch(&mut self, app: &mut App, _: TagId, _: Option<Kind>, _: Option<Kind>) {
        self.error = None;
        if app.pairing.trying.on.is_some() {
            self.error = try_it::request(app, Op::Stop).err();
        }
    }
}

pub(in super::super) fn draw(
    cx: &mut Cx<'_, '_>,
    kind: Kind,
    id: TagId,
    room: [f32; 2],
    state: &mut TrialUi,
    still: impl FnOnce(&mut Cx<'_, '_>, [f32; 2]),
) {
    let ui = cx.ui;
    let mut dock = Dock::new(ui, Area::here(ui, room));
    let vehicle = cx.app.tags.tag(id).is_some_and(|t| &t.group.0 == b"vehi");
    let id = if vehicle && kind == Kind::Fire {
        let gun = dock.top(size::PANE_TOOLS, |row| weapon_to_fire(ui, cx.app, &mut state.gun, row.width())).flatten();
        let Some(gun) = gun else {
            return trial_wait(cx, dock, "Choose a weapon to start the firing trial on foot.", still);
        };
        gun
    } else {
        id
    };
    let on = cx.app.pairing.trying.on == Some((kind, id));
    if on {
        cx.app.pairing.game.trial_seen();
        crate::perf::keep_drawing("a tag tried in the game");
    }
    let picture = cx.app.pairing.game_picture.filter(|_| on && cx.app.pairing.game.shows());
    let op = match picture {
        Some(picture) => {
            let head = dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
            let op = head.draw(ui, |head| bar_of(ui, cx.app, kind, head.width())).flatten();
            dock.fill(|body| game(cx, body, picture.texture));
            op
        }
        None => {
            let body = dock.rest();
            let foot = body.stick(Stick::Bottom, [body.width(), size::PANE_TOOLS]);
            let pane = Dock::new(ui, body).cut(Edge::Top, Len::Is((body.height() - size::PANE_TOOLS).max(0.0)));
            size_of(cx, pane.size());
            pane.draw(ui, |stage| still(cx, stage.size()));
            foot.draw(ui, |foot| start(ui, cx.app, state, kind, id, foot)).flatten()
        }
    };
    // Escape gives the mouse back first, which the page itself hears.
    let out = on && cx.focused && !interact::text_active(ui) && ui.is_key_pressed(Key::Escape);
    if let Some(op) = if out { Some(Op::Stop) } else { op } {
        state.error = try_it::request(cx.app, op).err();
    }
    said(cx, state, kind, id, room);
}

/// The room the game's picture has, in pixels: it is drawn at that size, and
/// nothing is stretched.
fn size_of(cx: &mut Cx<'_, '_>, room: [f32; 2]) {
    if cx.app.pairing.game.trial().is_none() {
        return;
    }
    let scale = cx.ui.io().display_framebuffer_scale();
    cx.app.pairing.game.room([0, 1].map(|i| (room[i] * scale[i]).max(1.0) as u32));
}

fn game(cx: &mut Cx<'_, '_>, area: Area, texture: TextureId) {
    size_of(cx, area.size());
    let ui = cx.ui;
    let tip = Tip::new("The running game", "Click to play with the keyboard, mouse or controller. Escape gives the mouse back");
    area.draw(ui, |image| {
        let hit = Stage { id: "tag-try-game", tip, picture: Some(texture), icon: Icon::Play, words: "", busy: false }
            .show_as(ui, image.size(), &[], None);
        if hit.at.is_some() || hit.touch.key(ui, Key::Enter) {
            cx.app.pairing.game.focus(true);
        }
    });
}

fn bar_of(ui: &Ui, app: &App, kind: Kind, width: f32) -> Option<Op> {
    if kind != Kind::Drive {
        return tools(ui, app, kind, width);
    }
    let stop = Button::new("tag-try-stop", "Get out", "Ends the trial").icon(Icon::Stop);
    let mut op = None;
    bar::pane_bar(ui, "tag-try-drive-more", width, stop.natural(ui), |end, _| {
        let asked = match end {
            bar::End::Left => {
                let seat = seat_box(ui, app, size::dialog_label());
                if app.pairing.trying.seats.len() > 1 {
                    bar::gap(ui);
                }
                drive_buttons(ui, app).or(seat)
            }
            bar::End::Right => bar::centred(ui, size::button(), || stop.show(ui)).then_some(Op::Stop),
        };
        if asked.is_some() {
            op = asked;
        }
    });
    op
}

/// The button that starts it, or what it is at and the way out.
fn start(ui: &Ui, app: &App, state: &TrialUi, kind: Kind, id: TagId, foot: Area) -> Option<Op> {
    let foot = foot.pad(Pad::sides(space::icon(), 0.0));
    if app.pairing.trying.on == Some((kind, id)) {
        return stop_trial(ui, kind, foot, false, false);
    }
    let (label, does) = launch_words(kind);
    let off = try_it::off(app, kind, id);
    let tone = if state.error.is_some() { Tone::Plain } else { Tone::Primary };
    let button = Button::new("tag-try-launch", label, does).tone(tone).off(off.as_deref());
    let at = foot.stick(Stick::Right, [button.natural(ui), size::button()]);
    let pressed = at.draw(ui, |cell| button.width(cell.width()).show(ui)).unwrap_or(false);
    pressed.then_some(Op::Try { kind, tag: id, seat: None })
}

/// What it is at, or why it is not.
fn said(cx: &Cx<'_, '_>, state: &TrialUi, kind: Kind, id: TagId, room: [f32; 2]) {
    let (ui, app) = (cx.ui, &*cx.app);
    let view = &app.pairing.trying;
    let on = view.on == Some((kind, id));
    let failure = state.error.clone().or_else(|| if on { view.why.clone() } else { try_it::ended(app, kind, id) });
    let (level, words) = if let Some(why) = failure {
        (Level::Error, why)
    } else if !on {
        match try_it::off(app, kind, id) {
            Some(why) => (Level::Info, why),
            None => return,
        }
    } else if let Some((step, _)) = app.pairing.game.step() {
        (Level::Info, step.to_owned())
    } else if let Some(busy) = view.busy {
        (Level::Info, busy.to_owned())
    } else if view.old(app) {
        (Level::Info, "End the trial and start it again to use what you changed".to_owned())
    } else if !app.pairing.game.focused() {
        (Level::Info, "Click the picture to play".to_owned())
    } else {
        return;
    };
    if level == Level::Error {
        return refusal(ui, Area::here(ui, room), size::PANE_TOOLS + space::word(), &words);
    }
    let width = (feedback::state_width(ui, &words) + size::ICON + space::WORD).min(room[0] - 2.0 * space::word());
    let pad = Pad { bottom: size::PANE_TOOLS + space::word(), ..Pad::all(space::word()) };
    let notice = Area::here(ui, room).inset(Stick::BottomLeft, [width, size::MESSAGE_ROW], pad);
    if notice.height() != size::MESSAGE_ROW {
        return;
    }
    notice.overlay(ui, |area| {
        bar::plate(ui, area.size());
        area.pad(Pad::sides(space::word(), 0.0)).draw(ui, |row| {
            feedback::message(ui, level, &words, row.width());
            crate::ui::kit::tips::on_last(ui, &words);
        });
    });
}
