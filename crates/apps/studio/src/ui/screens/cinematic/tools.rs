//! The bar over the picture: what to add, what the picture shows, the
//! lock and the lens at its left, and the World's own looks at its right.

use super::{act, drag, fixed, guides, menus, own, stage};
use crate::app::CinematicAction;
use crate::app::cinematics::{See, acts, line};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, menu, tabs};
use crate::ui::screens::world::view;
use crate::ui::shell::Cx;

const ADD: &str = "##cine-bar-add-list";
const LENS_W: f32 = size::CINEMATIC_LENS;
/// The widest and the narrowest a shot sees, degrees.
pub(super) const LENS: [f32; 2] = [5.0, 120.0];
const SEE: [(&str, &str); 3] = [
    ("The shot", "Through the camera, at this moment (1)"),
    ("The level", "From anywhere, with each camera, its path and each mark (2)"),
    ("Both", "The level, with the shot in the corner (3)"),
];

/// The width of the right end.
const RIGHT: f32 = view::SHOW_W + bar::NEXT + size::TOOL + bar::GAP + view::LIGHT_W;

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let (ui, w) = (cx.ui, cx.room[0]);
    let playing = super::game::captured(cx.app).then_some("Release the game's keyboard and mouse first");
    let _rests = crate::ui::kit::touch::disabled::off(ui, playing);
    bar::ends(ui, w, RIGHT, |end| match end {
        bar::End::Left => left(cx),
        bar::End::Right => {
            view::show(cx);
            bar::next(ui);
            let on = cx.app.cinematics.view.guides;
            let does = "Draws the thirds over the shot, and the two edges words and action stay inside";
            if Tool::new("cine-guides", Icon::Grid, "Thirds and safe areas", does).switch(on).key(Bound::Panel("Draw the thirds and the safe areas, or not")).show(ui) {
                guides(cx);
            }
            bar::gap(ui);
            view::light(cx);
        }
    });
    // The page's keys go on after a press here.
    interact::viewport(ui);
}

fn left(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if Tool::new("cine-add", Icon::Add, "Add", "A shot, a title, somebody, a light, a mark or another cinematic").show(ui) {
        menu::open_below(ui, ADD, false);
    }
    if let Some(_list) = menu::popup(ui, ADD) {
        let head = cx.app.cinematics.playhead;
        menus::add(cx, head);
    }
    bar::gap(ui);
    bar::word(ui, "See");
    let tick = cx.app.cinematics.shown_tick();
    let eye = stage::eye(cx.app, tick);
    let see = if eye.is_some() { cx.app.cinematics.see } else { See::Level };
    let on = See::ALL.iter().position(|s| *s == see).unwrap_or(0);
    if let Some(n) = tabs::switch(ui, "cine-see", &SEE, on) {
        super::see(cx, See::ALL[n]);
    }
    bar::gap(ui);
    let held = cx.app.cinematics.held;
    let does = "On, moving the view through a shot moves its camera. Off, the view comes back to the shot";
    let theirs = if eye.is_none() {
        Some("There is no shot at the playhead")
    } else {
        (see != See::Shot).then_some("Look through the shot first")
    };
    if Tool::new("cine-lock", Icon::Lock, "The view moves the camera", does).switch(!held).off(theirs).show(ui) {
        cx.actions.push(act(CinematicAction::Steer(held)));
    }
    bar::next(ui);
    lens(cx, tick, eye);
}

/// The lens of the shot at the playhead.
fn lens(cx: &mut Cx<'_, '_>, tick: u32, eye: Option<stage::Eye>) {
    let ui = cx.ui;
    bar::word(ui, "Lens");
    let line = own(cx.app).map(|(_, line)| line);
    let shot = line.as_ref().and_then(|l| line::shot_at(l, tick));
    let off = fixed(cx.app).or(shot.is_none().then_some("There is no shot at the playhead"));
    let mut lens = eye.map_or(crate::camera::DEFAULT_FOV, |e| e.lens);
    let tip = Tip::new("Lens", "How wide the camera sees. Where the shot has keys for it, this puts one at the playhead").note("Degrees");
    let field = Number::new("cine-lens", tip, LENS_W).ends(LENS).step(0.25, 0).unit("\u{b0}").off(off);
    if bar::centred(ui, size::FIELD, || field.show(ui, &mut lens))
        && let Some(change) = shot.and_then(|s| acts::lens(s, tick, f64::from(lens)))
    {
        cx.actions.push(drag(vec![change]));
    }
}
