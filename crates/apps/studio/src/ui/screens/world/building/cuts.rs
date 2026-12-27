//! What the Buildings pane says of the levels a style is cut from, in the
//! browser (docs/apps/studio/building-tool.md, "In the browser"): what the
//! first cut costs, and how far one is that no work waits for.

use building_kit::Style;

use crate::app::building::cuts::Cutting;
use crate::app::building::work::kept;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// What the first cut of `style` takes and leaves, while none was made.
pub(super) fn cost(cx: &Cx<'_, '_>, style: &Style) -> Option<String> {
    if !cx.app.building_uncut(style) {
        return None;
    }
    let read = match style.levels.len() {
        1 => "The level is read off your disc and cut into its buildings, which takes some minutes the first time.".to_owned(),
        n => format!("Its {n} levels are read off your disc and cut into their buildings, which takes some minutes each the first time. The first buildings show after the first level."),
    };
    let size = kept(style).map(|mb| format!(", about {mb} MB,")).unwrap_or_default();
    Some(format!("{read} What is cut{size} is built from your disc: it stays in this browser and is never uploaded."))
}

/// The words of the button that makes the first ones: how much is kept.
pub(super) fn first(style: &Style) -> String {
    match kept(style) {
        Some(mb) => format!("Make buildings, {mb} MB"),
        None => "Make buildings".into(),
    }
}

/// How far the rest of the levels is, with a button that stops it or goes on.
pub(super) fn show(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(cutting) = cx.app.building.cutting() else { return };
    let runs = matches!(cutting, Cutting::Runs(_));
    match cutting {
        Cutting::Runs(at) => {
            let far = if at.of > 0 { format!(", {} of {}", at.done, at.of) } else { String::new() };
            let words = format!("{}{far}. Buildings are made of what is there until then", at.doing);
            land::say(ui, Level::Info, &words);
            land::progress(ui, (at.of > 0).then(|| at.done as f32 / at.of as f32));
        }
        Cutting::Held([done, of], why) => {
            let words = format!("{done} of {of} levels of the style are there");
            match why {
                Some(why) => land::say(ui, Level::Warning, &format!("{words}. {why}")),
                None => land::say(ui, Level::Info, &words),
            }
        }
    }
    land::acts(ui, |_| {
        let (words, does) = if runs {
            ("Stop cutting", "Keeps the levels that are done, and leaves the rest for another time")
        } else {
            ("Cut the rest", "Goes on with the levels of the style that are left")
        };
        if Button::new("building-cut", words, does).show(ui) {
            cx.app.building_cut_on(!runs);
        }
    });
}
