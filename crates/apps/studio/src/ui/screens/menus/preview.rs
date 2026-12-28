//! The bar every view of the page is drawn by: how large the window is, whose
//! part of a split screen, in which words, and what is marked on it
//! (docs/apps/studio/design/hud-ui.md, "The preview bar"). It is kept from
//! one screen to the next.

use dear_imgui_rs::Ui;
use tags::localization::Language;
use tags::say::Say;

use crate::app::Action;
use crate::app::menus::elsewhere::Where;
use crate::app::menus::texts::{language_name, say_name};
use crate::app::menus::{MenusAction, OWN, Size};
use crate::app::pieces::Front;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::bar;
use crate::ui::screens::hud::splits;
use crate::ui::shell::Cx;

const WORDS: [&str; 2] = ["Text", "String IDs"];
const POSITIONS: [&str; 2] = ["Edges", "Centred"];

/// What the checks found there of what is in front, for its entry in a
/// picker: "2 faults". Empty for nothing.
fn faults(cx: &Cx<'_, '_>, there: Where) -> String {
    match cx.app.menus.elsewhere.at(there).len() {
        0 => String::new(),
        1 => "1 fault".to_owned(),
        n => format!("{n} faults"),
    }
}

/// An entry of a picker, marked when something is wrong there.
fn entry<'a>(row: MenuRow<'a>, faults: &'a str) -> MenuRow<'a> {
    if faults.is_empty() { row } else { row.icon(Icon::Warning).note(faults) }
}

/// The picker's own icon: a warning while something is wrong at another of
/// its entries.
fn icon_of(icon: Icon, wrong: bool) -> Icon {
    if wrong { Icon::Warning } else { icon }
}

/// Draws it over the document and answers how tall it is. `front` is what is
/// drawn.
pub(super) fn draw(cx: &mut Cx<'_, '_>, front: Option<&Front>) -> f32 {
    let (ui, room) = (cx.ui, cx.room);
    let top = ui.cursor_screen_pos()[1];
    let right = 3.0 * size::TOOL + 2.0 * bar::NEXT;
    bar::pane_bar(ui, "menus-preview", room[0], right, |end, _| match end {
        bar::End::Left => Settings::popup(ui, "menus-settings", || settings(cx, front)),
        bar::End::Right => {
            super::walk::button(cx, front);
            bar::next(ui);
            let safe = cx.app.menus.safe;
            let does = "Marks how much of a menu every television shows, and where a HUD is held";
            if Tool::new("menus-safe", Icon::Marquee, "Safe area", does).key(Bound::Own("G")).switch(safe).show(ui) {
                cx.actions.push(Action::Menus(MenusAction::Safe(!safe)));
            }
            bar::next(ui);
            let every = cx.app.shapes.on;
            let does = "Shows every size side by side, a HUD in each split screen too";
            if Tool::new("menus-every", Icon::Grid, "All sizes", does).key(Bound::Own("A")).switch(every).show(ui) {
                cx.actions.push(Action::Menus(MenusAction::AllSizes(!every)));
            }
        }
    });
    missing(cx, front);
    ui.cursor_screen_pos()[1] - top
}

fn settings(cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let ui = cx.ui;
    let own = cx.app.menus.size == Size::Own;
    let wide = cx.app.shapes.on || cx.app.menus.window().size[0] > 640;
    let position = wide && front.is_some_and(Front::is_hud);
    let mut labels = vec!["Size", "Split screen", "Language", "Text mode"];
    labels.extend(own.then_some("Width"));
    labels.extend(position.then_some("HUD position"));
    let rows = Settings::new(ui, &labels);
    rows.show(ui, "Size", |width| sizes(cx, width));
    if own {
        rows.show(ui, "Width", |width| {
            let mut wide = cx.app.menus.own as f32;
            let tip = Tip::new("Width", "The window's width at 480 lines");
            if Number::new("menus-own", tip, width).step(1.0, 0).ends(OWN.map(|v| v as f32)).unit("px").show(ui, &mut wide) {
                cx.actions.push(Action::Menus(MenusAction::Own(wide.round() as u32)));
            }
        });
    }
    rows.show(ui, "Split screen", |width| players(cx, front, width));
    if position {
        let on = usize::from(cx.app.shapes.centred);
        let tip = Tip::new("HUD position", "At the edges of a wide window, or in its 4:3 centre");
        if let Some(n) = rows.show(ui, "HUD position", |width| Combo::new("menus-position", tip, POSITIONS[on], width).choose(ui, &POSITIONS, on)) {
            cx.app.shapes.centred = n == 1;
        }
    }
    rows.show(ui, "Language", |width| words(cx, width));
    let on = usize::from(cx.app.menus.ids);
    let tip = Tip::new("Text mode", "The words or the string IDs that stand in for them");
    if let Some(n) = rows.show(ui, "Text mode", |width| Combo::new("menus-ids", tip, WORDS[on], width).choose(ui, &WORDS, on)) {
        cx.actions.push(Action::Menus(MenusAction::Ids(n == 1)));
    }
}

fn sizes(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let on = cx.app.menus.size;
    let wrong = Size::ALL.into_iter().any(|size| size != on && !faults(cx, Where::Size(size)).is_empty());
    let does = if wrong { "Another window size has a fault" } else { "How large the window is that everything is drawn in" };
    let tip = Tip::new("Size", does);
    let mut to = None;
    Combo::new("menus-size", tip, on.words().0, width).icon(icon_of(Icon::Device, wrong)).list(ui, || {
        for size in Size::ALL {
            let (words, does) = size.words();
            let (id, faults) = (format!("menus-size-{}", size.key()), faults(cx, Where::Size(size)));
            if entry(MenuRow::new(&id, words).does(does).radio(size == on), &faults).show(ui) {
                to = Some(size);
            }
        }
    });
    if let Some(to) = to {
        cx.actions.push(Action::Menus(MenusAction::Size(to)));
    }
}

fn players(cx: &mut Cx<'_, '_>, front: Option<&Front>, width: f32) {
    let ui = cx.ui;
    let on = cx.app.menus.players.clamp(1, 4);
    let off = match front {
        Some(front) if front.is_menu() => Some("A menu takes the whole screen, however many play"),
        Some(front) if !splits(front) => Some("It is put together for one player"),
        _ => None,
    };
    let shown = Where::Players(if off.is_some() { 1 } else { on }).words();
    let wrong = off.is_none() && (1..=4).any(|n| n != on && !faults(cx, Where::Players(n)).is_empty());
    let tip = Tip::new("Split screen", "How many play on one screen, from 1 to 4");
    let mut to = None;
    Combo::new("menus-players", tip, &shown, width).icon(icon_of(Icon::Players, wrong)).off(off).list(ui, || {
        for n in 1..=4 {
            let (id, words, faults) = (format!("menus-players-{n}"), Where::Players(n).words(), faults(cx, Where::Players(n)));
            if entry(MenuRow::new(&id, &words).does("Draws the HUD of one of them").radio(n == on), &faults).show(ui) {
                to = Some(n);
            }
        }
    });
    if let Some(n) = to {
        cx.actions.push(Action::Menus(MenusAction::Players(n)));
    }
}

fn words(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let on = cx.app.menus.say;
    let wrong = |say: Say| !cx.app.menus.elsewhere.at(Where::Say(say)).is_empty();
    let wrong = Language::ALL.map(Say::In).into_iter().chain([Say::Longest, Say::Stretched]).any(|say| say != on && wrong(say));
    let tip = Tip::new("Language", if wrong { "Another language has a fault" } else { "The words everything is drawn in" });
    let mut to = None;
    Combo::new("menus-language", tip, say_name(on), width).icon(icon_of(Icon::Text, wrong)).list(ui, || {
        for language in Language::ALL {
            let coverage = cx.app.ui_screens.coverage(language);
            let does = match &coverage {
                Some(c) if c.texts == 0 => "The disc has no words in it. The game's own are left out".to_owned(),
                Some(c) if c.no_font() => format!("The disc has {} texts in it, and no font that draws them", c.texts),
                Some(c) if c.broken > 0 => format!("{} of its {} texts have a letter no font has", c.broken, c.texts),
                _ => String::new(),
            };
            let (id, faults) = (format!("menus-language-{}", language.code()), faults(cx, Where::Say(Say::In(language))));
            let mut row = entry(MenuRow::new(&id, language_name(language)).does(&does).radio(on.language() == Some(language)), &faults);
            if coverage.is_some_and(|c| c.no_font()) {
                row = row.icon(Icon::Warning);
            }
            if row.show(ui) {
                to = Some(Say::In(language));
            }
        }
        menu::rule(ui);
        let more = [
            (Say::Longest, "Each text in the language it is longest in"),
            (Say::Stretched, "The English drawn out as long as a translation may be, its vowels said again"),
        ];
        for (say, does) in more {
            let words = say_name(say);
            let (id, faults) = (format!("menus-language-{}", words.to_lowercase()), faults(cx, Where::Say(say)));
            if entry(MenuRow::new(&id, words).does(does).radio(on == say), &faults).show(ui) {
                to = Some(say);
            }
        }
    });
    if let Some(to) = to {
        cx.actions.push(Action::Menus(MenusAction::Say(to)));
    }
}

/// Says so where the disc has words in the language, and nothing to draw them
/// with, or where a screen has one language.
fn missing(cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let Some(language) = cx.app.menus.said().language() else { return };
    if matches!(front, Some(Front::Ours(_) | Front::Package(_))) {
        if language != Language::English {
            let words = format!("The words of ick's own screens are English alone. {} shows on the game's", language_name(language));
            feedback::message(cx.ui, Level::Info, &words, cx.room[0]);
        }
        return;
    }
    let Some(coverage) = cx.app.ui_screens.coverage(language) else { return };
    let name = language_name(language);
    let words = if coverage.no_font() {
        format!("The disc has {} texts in {name} and no font that draws them. Letters it lacks are boxes", coverage.texts)
    } else if coverage.texts == 0 && language != Language::English {
        format!("The disc has no words in {name}. Texts are left as they are in English")
    } else {
        return;
    };
    feedback::message(cx.ui, Level::Warning, &words, cx.room[0]);
}

/// The keys of the bar, for the document and the panes about what is in it.
/// Playing it goes on in the document, so that starts it.
pub(super) fn keys(ui: &Ui, cx: &mut Cx<'_, '_>, document: bool) {
    use dear_imgui_rs::Key;
    let io = ui.io();
    if io.key_ctrl() || io.key_super() || io.key_alt() || io.key_shift() {
        return;
    }
    let hit = |key| ui.is_key_pressed_with_repeat(key, false);
    for (n, key) in [Key::Key1, Key::Key2, Key::Key3, Key::Key4].into_iter().enumerate() {
        if hit(key) {
            cx.actions.push(Action::Menus(MenusAction::Players(n as u8 + 1)));
        }
    }
    if document && hit(Key::P) {
        let on = cx.app.menus.walk.on;
        cx.actions.push(Action::Menus(MenusAction::Play(!on)));
    }
    let (safe, ids, every) = (cx.app.menus.safe, cx.app.menus.ids, cx.app.shapes.on);
    for (key, act) in [(Key::G, MenusAction::Safe(!safe)), (Key::I, MenusAction::Ids(!ids)), (Key::A, MenusAction::AllSizes(!every))] {
        if hit(key) {
            cx.actions.push(Action::Menus(act));
        }
    }
}
