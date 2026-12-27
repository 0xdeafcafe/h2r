//! The Preview pane's **Drive**, **Fire** and **Damage** tabs
//! (docs/apps/studio/design/tags.md, "Trying it in the game"): the running
//! game's own picture, played in the pane, and for damage the model hurt a
//! part at a time before it is shot at. What the tabs do is
//! `play::try_it`'s, which `preview.try` asks too.

use std::time::Instant;

use dear_imgui_rs::Ui;
use map::TagId;

use super::preview::model;
use crate::app::model_damage::hit::Blow;
use crate::app::game_window::Surface;
use crate::app::{App, tag_tree};
use crate::play::pane_size;
use crate::play::picture::State;
use crate::play::need::{self, Need};
use crate::play::try_it::{self, Kind, Op, Part};
use crate::ui::game_view;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::shell::Cx;

fn icon(kind: Kind) -> Icon {
    match kind {
        Kind::Drive => Icon::Vehicle,
        Kind::Fire => Icon::Target,
        Kind::Damage => Icon::Skull,
    }
}

fn ask(app: &mut App, op: Op) {
    if let Err(why) = try_it::request(app, op) {
        app.error(why);
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, kind: Kind, id: TagId, room: [f32; 2]) {
    let trying = &mut cx.app.pairing.trying;
    if trying.on == Some((kind, id)) {
        trying.seen();
        playing(cx, kind, room);
    } else if kind == Kind::Damage {
        hurting(cx, id, room);
    } else {
        waiting(cx, kind, id, room);
    }
}

/// Nothing is tried yet: what it does, or why it cannot.
fn waiting(cx: &mut Cx<'_, '_>, kind: Kind, id: TagId, room: [f32; 2]) {
    if starting(cx, kind, id, room) {
        return;
    }
    let off = try_it::off(cx.app, kind, id);
    let (words, hint) = match kind {
        Kind::Drive => ("Drive it", "On a stage over this level, with a ramp, a slope and a drop"),
        _ => ("Fire it", "On a stage over this level, at boards 5, 10, 20 and 30 units off"),
    };
    let hint = off.clone().or_else(|| cx.app.pairing.trying.ended(kind, id).map(str::to_owned)).unwrap_or_else(|| hint.to_owned());
    let act = off.is_none().then_some(("Try it", "Starts it in the game. Escape gives the keys back"));
    if feedback::empty(cx.ui, "tag-try", icon(kind), words, &hint, act, room) {
        ask(cx.app, Op::Try { kind, tag: id, seat: None });
    }
}

/// The game is on its way for it: why, and the way out of that.
fn starting(cx: &mut Cx<'_, '_>, kind: Kind, id: TagId, room: [f32; 2]) -> bool {
    if !try_it::waits(cx.app, kind, id) {
        return false;
    }
    let words = need::waiting(cx.app).map_or("Starting the game", Need::reason);
    let hint = "It begins here as soon as the game has the level";
    if feedback::empty(cx.ui, "tag-try-start", icon(kind), words, hint, Some(("Cancel", "Drops it. The game goes on starting")), room) {
        cx.app.pairing.play_due = None;
    }
    true
}

/// The game's picture, and what is done to the thing in it.
fn playing(cx: &mut Cx<'_, '_>, kind: Kind, [w, h]: [f32; 2]) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    tools(ui, cx.app, kind, x + w - space::ICON);
    end_at(ui, [x, y + size::PANE_TOOLS]);
    let room = [w, (h - size::PANE_TOOLS).max(1.0)];
    let view = &cx.app.pairing.trying;
    let held = cx.app.pairing.input.captured();
    let popped = !cx.app.game_window.feeds(Surface::Panel);
    let words = match (&view.busy, &view.why) {
        (Some(busy), _) => (*busy).to_owned(),
        (None, Some(why)) => why.clone(),
        _ if popped => "It is played in the Game window".to_owned(),
        _ if held => "Escape gives the keys back".to_owned(),
        _ => format!("Click the picture to {}", if kind == Kind::Drive { "drive" } else { "fire" }),
    };
    let busy = view.busy.is_some();
    let now = Instant::now();
    let mut texture = None;
    let mut shape = room;
    if let Some(picture) = cx.app.pairing.picture.as_mut() {
        picture.show(now);
        picture.poll(now);
        let failed = matches!(picture.stats(now).state, State::Failed(_));
        if !failed {
            texture = cx.studio.play.game_view.upload(picture, cx.gpu);
            if let Some(f) = picture.frame() {
                shape = pane_size::letterbox(room, [f.width, f.height]);
            }
        }
        let scale = ui.io().display_framebuffer_scale();
        cx.app.pairing.pane.want(Some([0, 1].map(|i| (room[i] * scale[i]).round() as u32)), now);
    }
    let at = [x + ((w - shape[0]) * 0.5).round(), y + size::PANE_TOOLS + ((room[1] - shape[1]) * 0.5).round()];
    ui.set_cursor_screen_pos(at);
    let tip = Tip::new("The running game", "A click gives it the keys, the mouse and the controller. Escape takes them back");
    let hit = Stage { id: "tag-try-game", tip, picture: texture, icon: icon(kind), words: &words, busy }.show_as(ui, shape, &[], None);
    if texture.is_some() && !busy && !popped {
        game_view::play_input(ui, cx.app, hit.touch.hovered, at, shape);
    }
    end_at(ui, [x, y + h]);
}

fn tools(ui: &Ui, app: &mut App, kind: Kind, right: f32) {
    let view = app.pairing.trying.clone();
    let off = if view.leaving { Some("The level is being put back") } else { view.busy.map(|_| "Wait until it is ready") };
    let mut op = None;
    let stopping = view.leaving.then_some("The level is being put back");
    if Tool::new("tag-try-stop", Icon::Stop, "Stop", "Puts the level back as it was").off(stopping).show(ui) {
        op = Some(Op::Stop);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if Tool::new("tag-try-again", Icon::Refresh, "Start over", "A new one, at the start").off(off).show(ui) {
        op = Some(Op::Again);
    }
    ui.same_line_with_spacing(0.0, 0.0);
    if kind == Kind::Drive {
        if Tool::new("tag-try-upright", Icon::Rotate, "Upright", "Turns it back on its wheels").off(off).show(ui) {
            op = Some(Op::Upright);
        }
        let flat = off.or((!view.stage).then_some("There was no room for the stage here"));
        for (id, icon, name, does, part, off) in [
            ("tag-try-ramp", Icon::Ramp, "Ramp", "Puts it before the ramp, 30 degrees and open at its end", Part::Ramp, flat),
            ("tag-try-slope", Icon::Raise, "Slope", "Puts it on the slope, 15 degrees", Part::Slope, flat),
            ("tag-try-drop", Icon::Drop, "Drop", "Puts it over a drop", Part::Drop, off),
        ] {
            ui.same_line_with_spacing(0.0, 0.0);
            if Tool::new(id, icon, name, does).off(off).show(ui) {
                op = Some(Op::Go(part));
            }
        }
        if view.seats.len() > 1 {
            ui.same_line_with_spacing(0.0, space::ICON);
            let names: Vec<&str> = view.seats.iter().map(String::as_str).collect();
            let on = view.seat.as_deref().and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
            let tip = Tip::new("Seat", "Where you sit in it");
            let width = (right - ui.cursor_screen_pos()[0]).max(size::TOOL);
            if let Some(n) = Combo::new("tag-try-seat", tip, names[on], width).bar().off(off).choose(ui, &names, on) {
                op = Some(Op::Seat(names[n].to_owned()));
            }
        }
    } else {
        let doc = &app.tags;
        let weapons: Vec<(TagId, &str)> = doc.tags().iter().filter(|t| &t.group.0 == b"weap").map(|t| (t.id, tag_tree::leaf(&t.name))).collect();
        let names: Vec<&str> = weapons.iter().map(|(_, name)| *name).collect();
        let on = view.holds.and_then(|id| weapons.iter().position(|(w, _)| *w == id));
        ui.same_line_with_spacing(0.0, space::ICON);
        let tip = Tip::new("Weapon", "What is in your hands");
        let width = (right - ui.cursor_screen_pos()[0]).max(size::TOOL);
        let shown = on.map_or("Your own", |n| names[n]);
        if let Some(n) = Combo::new("tag-try-weapon", tip, shown, width).bar().off(off).choose(ui, &names, on.unwrap_or(names.len())) {
            op = Some(Op::Hold(weapons[n].0));
        }
    }
    if let Some(op) = op {
        ask(app, op);
    }
}

/// The model in the pane, hurt a part at a time.
fn hurting(cx: &mut Cx<'_, '_>, id: TagId, [w, h]: [f32; 2]) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let hurt = cx.app.model_hurt(id);
    let known = hurt.as_ref().err().map(String::as_str);
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    let waits = try_it::waits(cx.app, Kind::Damage, id).then(|| "The game is starting for it".to_owned());
    let off = waits.or_else(|| try_it::off(cx.app, Kind::Damage, id));
    if Tool::new("tag-try-damage", Icon::Play, "Try it", "Stands one before you in the running game, to shoot at").off(off.as_deref()).show(ui) {
        ask(cx.app, Op::Try { kind: Kind::Damage, tag: id, seat: None });
    }
    ui.same_line_with_spacing(0.0, 0.0);
    let mut blow = None;
    if Tool::new("tag-try-destroy", Icon::Skull, "Destroy it", "Shows it with nothing left").off(known).show(ui) {
        blow = Some(Blow::Left(0.0));
    }
    ui.same_line_with_spacing(0.0, 0.0);
    let whole = hurt.as_ref().is_ok_and(|(_, hurt)| hurt.is_new());
    let mend_off = known.or(whole.then_some("It is as new"));
    let mend = Tool::new("tag-try-mend", Icon::Undo, "Mend it", "Shows it as new").off(mend_off).show(ui);
    ui.same_line_with_spacing(0.0, space::ICON);
    let left = match &hurt {
        Err(why) => why.clone(),
        Ok((_, hurt)) if hurt.destroyed => "Destroyed".to_owned(),
        Ok((_, hurt)) if hurt.dead => "Dead".to_owned(),
        Ok((_, hurt)) => format!("{:.0}% left", hurt.whole * 100.0),
    };
    let starts = need::waiting(cx.app).filter(|_| try_it::waits(cx.app, Kind::Damage, id)).map(Need::reason);
    bar::word(ui, starts.or(cx.app.pairing.trying.ended(Kind::Damage, id)).unwrap_or(&left));
    end_at(ui, [x, y + size::PANE_TOOLS]);

    let parts = hurt.as_ref().map_or(0, |(plan, _)| plan.parts.len());
    let body = (h - size::PANE_TOOLS).max(1.0);
    let list = (parts as f32 * size::ROW).min((body * 0.4).max(size::ROW)).min(body - 1.0).max(0.0);
    model(cx, id, [w, body - list]);
    if let Ok((plan, hurt)) = &hurt
        && list > 0.0
    {
        ui.set_cursor_screen_pos([x, y + h - list]);
        scroll(ui, "##tag-try-parts", [w, list], || {
            for (n, part) in plan.parts.iter().enumerate() {
                let section = part.section.and_then(|s| plan.sections.get(s));
                let off = section.is_none().then_some("Nothing hits it: its damage is the whole's");
                let state = hurt.state(&part.name);
                let row = format!("tag-try-part-{n}");
                let row = Row::new(&row, &part.name).list().note(state.label()).does("A click hurts it until its next state shows").off(off);
                if row.show(ui).clicked
                    && let Some(section) = section
                {
                    // One hit brings one step however hard it is.
                    blow = Some(Blow::Hit { section: part.section, damage: plan.points(section).max(1.0) });
                }
            }
        });
    }
    end_at(ui, [x, y + h]);
    if mend {
        cx.app.model_mend(id);
    }
    if let Some(blow) = blow
        && let Err(why) = cx.app.model_blow(id, blow, 1)
    {
        cx.app.error(why);
    }
}
