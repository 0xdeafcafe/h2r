//! The rows of what a person sets in the VR tuning (`app::vr_desk::dials`):
//! comfort with its starting sets, and the menu, the HUD and the lens. Each
//! shows in the picture of Look as it is set.

use dear_imgui_rs::Ui;

use super::{Num, buttons, note, part};
use crate::app::vr_desk::dials::{DIALS, Dial, Group, Kind, STARTS, pointing, set_pointing};
use crate::app::vr_desk::wear::Shows;
use crate::app::vr_desk::{See, View, VrDesk};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, Combo};
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::{bar, live, touch};
use crate::ui::shell::Cx;

/// One dial. What it is set to.
fn row(ui: &Ui, dial: &Dial, desk: &VrDesk) -> Option<f32> {
    let (now, saved) = (&desk.tuning.now, &desk.tuning.saved);
    let (v, was, off) = (dial.of(now), dial.of(saved), desk.dial_off(dial));
    let id = format!("vr-dial-{}", dial.id);
    match dial.kind {
        Kind::Number { unit, ends, decimals } => Num { id: &id, name: dial.name, does: dial.does, unit, ends, decimals, was: Some(was), more: "", off }.show(ui, v),
        Kind::Choice(words) => {
            let tip = Tip::new(dial.name, dial.does);
            let (shown, before) = (dial.words(now), dial.words(saved));
            let change = if v == was { Change::None } else { Change::Everywhere };
            let mut to = None;
            let property = Property { id: &id, tip, change, was: &before, value: &shown, off, ..Property::default() };
            let hit = property.show(ui, |w, _| to = Combo::new(&id, tip, &shown, w).off(off).choose(ui, words, v as usize));
            if hit.reset {
                return Some(was);
            }
            let copied = hit.copied.as_deref().and_then(|t| words.iter().position(|w| *w == t.trim()));
            to.or(copied).map(|n| n as f32)
        }
    }
}

pub(super) fn group(cx: &mut Cx<'_, '_>, group: Group, open: &mut bool) {
    let ui = cx.ui;
    part(ui, &format!("vr-dials-{}", group.id()), group.name(), "", open, || {
        rows(cx, group);
    });
}

pub(super) fn rows(cx: &mut Cx<'_, '_>, group: Group) {
    for dial in DIALS.iter().filter(|d| d.group == group) {
        if dial.id == "menu_view_deg" && !crate::ui::kit::disclosure::fold(cx.ui, "Follow and cutscenes###vr-follow", false) {
            break;
        }
        if let Some(v) = row(cx.ui, dial, &cx.app.vr_desk)
            && let Err(why) = cx.app.vr_desk.turn_dial(dial.id, v, true)
        {
            cx.app.info(crate::plain::told(&why));
        }
    }
    let ui = cx.ui;
    if group == Group::Menu && crate::ui::kit::disclosure::fold(ui, "Pointing###vr-pointing", false) {
        buttons(ui, || {
            if Button::new("vr-pointer-size", "Size", "Open Headset in Controls to set the cursor size")
                .tone(crate::ui::kit::button::Tone::Link)
                .key(crate::ui::kit::tips::Bound::Own("Z"))
                .show(ui)
            {
                super::run(cx, super::Does::PointerSize);
            }
        });
        let desk = &mut cx.app.vr_desk;
        let mut trouble = None;
        for row in pointing(&desk.tuning.now, &desk.tuning.saved) {
            let id = format!("vr-dial-{}", row.id);
            let field = Num { id: &id, name: row.name, does: row.does, unit: row.unit, ends: row.ends,
                decimals: row.decimals, was: Some(row.saved), ..Num::default() };
            if let Some(v) = field.show(ui, row.value) {
                let mut next = desk.tuning.now;
                let result = set_pointing(&mut next, &[(row.id, v)])
                    .and_then(|()| desk.put_tuning(&format!("Set {}", row.name.to_lowercase()), next, true));
                trouble = result.err();
            }
        }
        if let Some(why) = trouble {
            cx.app.info(crate::plain::told(&why));
        }
    }
}

/// Where a change shows, when that is not on the screen now.
fn shows_where(cx: &mut Cx<'_, '_>) {
    let desk = &mut cx.app.vr_desk;
    if desk.view != View::Look || desk.see == See::Here {
        return;
    }
    let mut look = false;
    buttons(cx.ui, || look = Button::new("vr-show-look", "See it in Look", "The open level through the headset that is not there, where each change shows").show(cx.ui));
    if look {
        (desk.view, desk.see) = (View::Look, See::Here);
    }
}

/// Why the running game goes by its own values.
fn said(cx: &Cx<'_, '_>) -> Option<(Level, String)> {
    cx.app.vr_desk.live_trouble.as_ref().map(|why| (Level::Info, format!("The game goes by its own: {why}")))
}

pub(super) fn fixed(ui: &Ui, id: &str, name: &str, value: &str, tip: &str) {
    crate::ui::kit::row::Row::new(&format!("vr-fixed-{id}"), name)
        .list().icon(crate::ui::kit::icon::Icon::Lock).note(value).does(tip).show(ui);
}

/// The starting sets, and the rows of comfort.
pub(super) fn comfort(cx: &mut Cx<'_, '_>, open: &mut [bool; 4]) {
    let ui = cx.ui;
    let [sets, movement, height, menu] = open;
    part(ui, "vr-starts", "Start from", "", sets, || {
        let mut from = None;
        let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let total = STARTS.iter().map(|s| Button::new(s.id, s.name, s.does).natural(ui)).sum::<f32>();
        let count = if total + (STARTS.len() - 1) as f32 * bar::NEXT <= w { STARTS.len() } else { 2 };
        for line in STARTS.chunks(count) {
            let used = line.iter().map(|s| Button::new(s.id, s.name, s.does).natural(ui)).sum::<f32>();
            let extra = (w - used - (line.len() - 1) as f32 * bar::NEXT) / line.len() as f32;
            buttons(ui, || {
                for (n, s) in line.iter().enumerate() {
                    if n > 0 {
                        bar::next(ui);
                    }
                    let on = s.is(&cx.app.vr_desk.tuning.now);
                    let id = format!("vr-from-{}", s.id);
                    let button = Button::new(&id, s.name, s.does).tone(if on { Tone::Primary } else { Tone::Plain });
                    if button.width((button.natural(ui) + extra).floor()).show(ui) && !on {
                        from = Some(s.id);
                    }
                }
            });
        }
        if let Some(id) = from
            && let Err(why) = cx.app.vr_desk.start_from(id)
        {
            cx.app.info(why);
        }
    });
    part(ui, "vr-movement", "Movement", "", movement, || {
        fixed(ui, "forward", "Forward", "Where the head looks", "Movement always follows the headset");
        fixed(ui, "turn", "Turn", "Smooth stick only", "The stick turns continuously while held");
        rows(cx, Group::Turning);
        rows(cx, Group::Walking);
        fixed(ui, "arms", "Arms", "From the shoulders", "Arm movement starts at the shoulders");
    });
    group(cx, Group::Height, height);
    if cx.app.vr_desk.view == View::Speed {
        group(cx, Group::Menu, menu);
    }
    live::note(ui, "vr-comfort-live", said(cx).as_slice());
    shows_where(cx);
}

pub(super) struct Placed {
    open: [bool; 3],
}

impl Default for Placed {
    fn default() -> Self {
        Self { open: [true, true, false] }
    }
}

impl Placed {
    /// Where the menu and the HUD stand, and the lens they are seen through.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        touch::scroll(ui, "##vr-placed", room, || {
            for (one, open) in Group::PLACED.into_iter().zip(&mut self.open) {
                group(cx, one, open);
            }
            let wear = &mut cx.app.vr_desk.wear;
            let hidden = wear.shows == Shows::Nothing;
            let mut show = false;
            buttons(ui, || show = Button::new("vr-show-menu", if hidden { "Show the menu" } else { "Hide it" }, "Stands the menu's panel in the picture, to be dragged").show(ui));
            if show {
                wear.show(if hidden { Shows::Menu } else { Shows::Nothing });
            }
            live::note(ui, "vr-placed-live", said(cx).as_slice());
            shows_where(cx);
            note(ui, "The menu waits where it opened and comes round when it is out of view. The whole HUD goes with the head: the game draws it as one sheet, so no part of it can stay behind.");
        });
    }
}
