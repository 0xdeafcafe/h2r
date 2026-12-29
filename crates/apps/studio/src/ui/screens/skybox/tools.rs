//! The bar over the picture: what a drag does, where the sky is seen from,
//! the clock, and at its right the World's own looks and the build.

#[cfg(feature = "native")]
use serde_json::json;
#[cfg(feature = "native")]
use studio_proto::method as m;

use super::told;
#[cfg(feature = "native")]
use crate::app::Action;
use crate::app::environment as env;
use crate::app::environment::level_sky::Built;
#[cfg(not(feature = "native"))]
use crate::app::package_levels::NO_SKY;
use crate::app::sky_screen::{From, Hand};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::bar;
use crate::ui::screens::world::sky::held;
use crate::ui::screens::world::view;
use crate::ui::shell::Cx;

/// The page's button says Download too.
const BUILD_W: f32 = if cfg!(feature = "native") { size::VALUE_ROW_INLINE } else { size::DIALOG_MIN_BUTTON };
const FROM: [&str; 2] = ["From the level", "From outside"];

/// The hands: the icon of each, its name, what it does and its key's row.
const HANDS: [(Hand, Icon, &str, &str, &str); 4] = [
    (Hand::Pick, Icon::Select, "Pick", "A click picks what is there, and a drag on it takes it round the eye", "Pick"),
    (Hand::Move, Icon::Move, "Move", "A drag takes what is picked round the eye. An arm takes it one way only", "Move"),
    (Hand::Turn, Icon::Rotate, "Turn", "A drag turns what is picked over, or a piece about its middle", "Turn"),
    (Hand::Size, Icon::Scale, "Size", "A drag out from what is picked makes it larger, and in smaller", "Size"),
];

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let (ui, w) = (cx.ui, cx.room[0]);
    let right = view::SHOW_W + bar::gap_width() + view::LIGHT_W + bar::gap_width() + BUILD_W;
    bar::tools(ui, "skybox-more", w, right, |end, _| match end {
        bar::End::Left => left(cx),
        bar::End::Right => {
            view::show(cx);
            bar::gap(ui);
            view::light(cx);
            bar::gap(ui);
            build(cx);
        }
    });
    // The page's keys go on after a press here.
    interact::viewport(ui);
}

fn left(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    for (n, (hand, icon, name, does, row)) in HANDS.into_iter().enumerate() {
        if n > 0 {
            bar::next(ui);
        }
        let id = format!("skybox-{}", name.to_ascii_lowercase());
        if Tool::new(&id, icon, name, does).one_of(cx.app.sky_screen.hand == hand).key(Bound::Panel(row)).show(ui) {
            cx.app.sky_screen.hand = hand;
        }
    }
    bar::gap(ui);
    camera(cx);
    bar::gap(ui);
    let runs = cx.app.pairing.environment.playing();
    let does = "The day goes on from this hour, here and in the game. Again, it stops where it is";
    let icon = if runs { Icon::Pause } else { Icon::Play };
    if Tool::new("skybox-run", icon, "Run the day", does).switch(runs).off(held(cx.app)).show(ui) {
        let done = env::set_playing(cx.app, !runs).map(drop);
        told(cx.app, done);
    }
}

fn camera(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let on = usize::from(cx.app.sky_screen.from == From::Outside);
    let tips = ["See the sky as it is seen from the level. Tab changes view", "Orbit the level and see how the sky surrounds it. Tab changes view"];
    if let Some(n) = bar::centred(ui, crate::ui::kit::tokens::size::field(), || {
        crate::ui::kit::tabs::segmented_tips(ui, &FROM, &tips, "skybox-from", on)
    }) {
        cx.app.sky_screen.from = [From::Level, From::Outside][n];
    }
    bar::next(ui);
    let names: Vec<String> = cx.app.sky_spots().iter().map(|s| s.0.clone()).collect();
    let words: Vec<&str> = std::iter::once("The middle").chain(names.iter().map(String::as_str)).collect();
    let on = cx.app.sky_screen.stand.as_ref().and_then(|at| names.iter().position(|n| n == at)).map_or(0, |n| n + 1);
    let tip = Tip::new("Standing at", "Where in the level the sky is seen from");
    // Its icon stands before the words, which keep their room.
    let width = crate::ui::kit::tokens::size::COMBO_MIN + crate::ui::kit::tokens::size::ICON + crate::ui::kit::tokens::space::icon();
    if let Some(n) = Combo::new("skybox-stand", tip, words[on], width).bar().icon(Icon::Players).choose(ui, &words, on) {
        cx.app.sky_screen.stand = n.checked_sub(1).map(|n| names[n].clone());
    }
}

/// Puts the sky in the open level: builds a map made here again under it, and
/// a level of the disc by the package the sky is in, to download. Ends the
/// build while one runs.
#[cfg(not(feature = "native"))]
fn build(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if cx.app.new_map_running().is_some() {
        crate::perf::keep_drawing("skybox-build");
        if Button::new("skybox-build", "Stop", "Ends the build. The map stays as it was").width(BUILD_W).beside_field().show(ui) {
            cx.app.stop_new_map();
        }
        return;
    }
    if cx.app.package_levels.running.is_some() {
        crate::perf::keep_drawing("skybox-build");
        if Button::new("skybox-build", "Stop", "Ends the build of the package").width(BUILD_W).beside_field().show(ui) {
            cx.app.stop_package_build();
        }
        return;
    }
    if cx.app.opened_package().is_none() {
        return build_level(cx);
    }
    let off = match cx.app.level_sky_built() {
        Built::Never => Some("This map has no sky of its own to change".to_owned()),
        Built::Yes => Some("The map has this sky already".to_owned()),
        _ => None,
    };
    let does = "Puts the sky and its clouds in the map: builds it again out of your disc, as it is saved";
    if Button::new("skybox-build", "Build", does).tone(Tone::Primary).width(BUILD_W).beside_field().off(off.as_deref()).show(ui) {
        let done = cx.app.level_sky_build().map_err(|e| e.to_string());
        told(cx.app, done);
    }
}

/// A level of the disc: Build, then Download until its sky, or anything of the
/// packages, changes.
#[cfg(not(feature = "native"))]
fn build_level(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if let Some(map) = cx.app.level_with_sky().map(str::to_owned) {
        let does = format!("Gives you {map}.map with this sky in it, built from your disc");
        if Button::new("skybox-build", "Download", &does).tone(Tone::Primary).width(BUILD_W).beside_field().show(ui) {
            cx.app.download_level(&map);
        }
        return;
    }
    let off = (!cx.app.level_sky_builds()).then_some(NO_SKY).or(cx.app.package_build_off());
    let does = "Puts the sky and its clouds in the level: builds it out of your disc with the package they are in, for you to download";
    if Button::new("skybox-build", "Build", does).tone(Tone::Primary).width(BUILD_W).beside_field().off(off).show(ui) {
        let done = cx.app.build_level_sky().map_err(|e| e.to_string());
        told(cx.app, done);
    }
}

/// Puts the sky in the map of the package.
#[cfg(feature = "native")]
fn build(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let package = cx.app.opened_package().map(str::to_owned).or_else(|| cx.app.edit_target());
    let off = match cx.app.level_sky_built() {
        _ if cx.app.level_sky().is_none() => Some("There is no sky of the level's own to build"),
        Built::Never => Some("This level has no sky of its own to change"),
        Built::Yes => Some("The map has this sky already"),
        _ if package.is_none() => Some("Say which package this saves to first, in the toolbar"),
        _ => None,
    };
    let does = "Puts the sky in the level: builds the maps of the package this saves to";
    if Button::new("skybox-build", "Build", does).tone(Tone::Primary).width(BUILD_W).beside_field().off(off).show(ui)
        && let Some(id) = package
    {
        cx.actions.push(Action::PackageCommand { method: m::PACKAGE_BUILD, params: json!({"id": id}) });
    }
}
