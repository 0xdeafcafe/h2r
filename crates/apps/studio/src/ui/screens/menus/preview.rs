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
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, tabs};
use crate::ui::screens::hud::splits;
use crate::ui::shell::Cx;

const WORDS: [(&str, &str); 2] = [
    ("Words", "Shows the text in the chosen language"),
    ("String IDs", "Shows each string ID in place of its words"),
];
const POSITIONS: [(&str, &str); 2] = [
    ("Edges", "Holds the HUD at the edges of a wide window"),
    ("Centred", "Holds the HUD in the 4:3 centre of a wide window"),
];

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
pub(super) fn draw(cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let (ui, room) = (cx.ui, cx.room);
    let playing = cx.app.menus.walk.on;
    let play = (playing || front.is_some_and(Front::is_menu)).then(|| {
        let button = super::walk::button(front, playing);
        if playing { button } else { button.icon(Icon::Controller) }
    });
    let right = play.map_or(0.0, |button| button.natural(ui) + bar::DOCUMENT_GAP) + 2.0 * size::TOOL + bar::DOCUMENT_NEXT;
    bar::pane_bar(ui, "menus-preview", room[0], right, |end, available| bar::document_tools(|| match end {
        bar::End::Left => settings(cx, front, available),
        bar::End::Right => {
            if let Some(play) = play {
                if bar::centred(ui, size::field(), || play.show(ui)) {
                    cx.actions.push(Action::Menus(MenusAction::Play(!playing)));
                }
                bar::gap(ui);
            }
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
    }));
}

/// Each control lives either on the bar or in the settings popup. Keep both
/// halves of a switch together, even as the side panes are dragged.
#[derive(Clone, Copy)]
enum Field {
    Size,
    Width,
    Players,
    Position,
    Language,
    Words,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Self::Size => "Size",
            Self::Width => "Width",
            Self::Players => "Split screen",
            Self::Position => "HUD position",
            Self::Language => "Language",
            Self::Words => "Text mode",
        }
    }

    fn width(self, ui: &Ui) -> f32 {
        match self {
            Self::Size => size::SCREEN_THUMB[1],
            Self::Width => size::VALUE_ROW_NUMBER,
            Self::Players => size::MENU_SPLIT,
            Self::Position => tabs::switch_width(ui, &POSITIONS),
            Self::Language => size::LANGUAGE_FIELD,
            Self::Words => tabs::switch_width(ui, &WORDS),
        }
    }

    fn draw(self, cx: &mut Cx<'_, '_>, front: Option<&Front>, width: f32, inline: bool) {
        let ui = cx.ui;
        let choice = |id, options: [(&str, &str); 2], on: bool, tip| {
            let on = usize::from(on);
            if inline {
                tabs::switch(ui, id, &options, on)
            } else {
                Combo::new(id, tip, options[on].0, width).choose(ui, &options.map(|(name, _)| name), on)
            }
        };
        match self {
            Self::Position => {
                let tip = Tip::new(self.name(), "At the edges of a wide window, or in its 4:3 centre");
                if let Some(n) = choice("menus-position", POSITIONS, cx.app.shapes.centred, tip) {
                    cx.app.shapes.centred = n == 1;
                }
            }
            Self::Words => {
                let tip = Tip::new(self.name(), "The words or the string IDs that stand in for them").key(Bound::Own("I"));
                if let Some(n) = choice("menus-ids", WORDS, cx.app.menus.ids, tip) {
                    cx.actions.push(Action::Menus(MenusAction::Ids(n == 1)));
                }
            }
            Self::Size => sizes(cx, width),
            Self::Players => players(cx, front, width),
            Self::Language => words(cx, width),
            Self::Width => {
                let mut wide = cx.app.menus.own as f32;
                let tip = Tip::new(self.name(), "The window's width at 480 lines");
                if Number::new("menus-own", tip, width).step(1.0, 0).ends(OWN.map(|v| v as f32)).unit("px").show(ui, &mut wide) {
                    cx.actions.push(Action::Menus(MenusAction::Own(wide.round() as u32)));
                }
            }
        }
    }
}

fn settings(cx: &mut Cx<'_, '_>, front: Option<&Front>, available: f32) {
    let ui = cx.ui;
    let own = cx.app.menus.size == Size::Own;
    let wide = cx.app.shapes.on || cx.app.menus.window().size[0] > 640;
    let position = wide && front.is_some_and(Front::is_hud);
    let fields = [
        Some(Field::Size), own.then_some(Field::Width), Some(Field::Players),
        position.then_some(Field::Position), Some(Field::Language), Some(Field::Words),
    ];
    let fields: Vec<_> = fields.into_iter().flatten().map(|field| (field, field.width(ui))).collect();
    let mut used = 0.0;
    let mut count = 0;
    for &(field, width) in &fields {
        let more = if count + 1 < fields.len() { bar::next_width() + size::TOOL } else { 0.0 };
        let gap = if count == 0 { 0.0 } else if matches!(field, Field::Language) { bar::gap_width() } else { bar::next_width() };
        if used + gap + width + more > available {
            break;
        }
        used += gap + width;
        count += 1;
    }
    let (shown, rest) = fields.split_at(count);
    for (n, &(field, width)) in shown.iter().enumerate() {
        if n > 0 {
            if matches!(field, Field::Language) { bar::gap(ui); } else { bar::next(ui); }
        }
        let height = if matches!(field, Field::Position | Field::Words) { size::TOOL } else { size::field() };
        bar::centred(ui, height, || field.draw(cx, front, width, true));
    }
    if !rest.is_empty() {
        if !shown.is_empty() {
            bar::next(ui);
        }
        Settings::popup(ui, "menus-settings", || {
            let labels: Vec<_> = rest.iter().map(|(field, _)| field.name()).collect();
            let rows = Settings::new(ui, &labels);
            for &(field, _) in rest {
                rows.show(ui, field.name(), |width| field.draw(cx, front, width, false));
            }
        });
    }
}

fn sizes(cx: &mut Cx<'_, '_>, width: f32) {
    let ui = cx.ui;
    let on = cx.app.menus.size;
    let wrong = Size::ALL.into_iter().any(|size| size != on && !cx.app.menus.elsewhere.at(Where::Size(size)).is_empty());
    let does = if wrong { "Another window size has a fault" } else { "How large the window is that everything is drawn in" };
    let tip = Tip::new("Size", does);
    let mut to = None;
    Combo::new("menus-size", tip, on.words().0, width).icon(icon_of(Icon::Picture, wrong)).list(ui, || {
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

fn players_off(front: Option<&Front>) -> Option<&'static str> {
    match front {
        Some(front) if front.is_menu() => Some("A menu takes the whole screen, however many play"),
        Some(front) if !splits(front) => Some("It is put together for one player"),
        Some(_) => None,
        None => Some("Pick a HUD to preview split screen"),
    }
}

fn players(cx: &mut Cx<'_, '_>, front: Option<&Front>, width: f32) {
    let ui = cx.ui;
    let on = cx.app.menus.players.clamp(1, 4);
    let off = players_off(front);
    let shown = Where::Players(if off.is_some() { 1 } else { on }).words();
    let wrong = off.is_none() && (1..=4).any(|n| n != on && !cx.app.menus.elsewhere.at(Where::Players(n)).is_empty());
    let does = if wrong { "Another player count has a fault" } else { "How many play on one screen" };
    let tip = Tip::new("Split screen", does).key(if off.is_none() { Bound::Own("1 to 4") } else { Bound::None });
    let mut to = None;
    Combo::new("menus-players", tip, &shown, width).icon(icon_of(Icon::Players, wrong)).off(off).list(ui, || {
        for n in 1..=4 {
            let (id, words, faults) = (format!("menus-players-{n}"), Where::Players(n).words(), faults(cx, Where::Players(n)));
            if entry(MenuRow::new(&id, &words).does("Draws the HUD of one of them").radio(n == on), &faults).show(ui) {
                to = Some(n);
            }
        }
    });
    if let Some(n) = to.filter(|_| off.is_none()) {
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
                _ => "Shows the words in this language".to_owned(),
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
pub(super) fn missing(cx: &mut Cx<'_, '_>, front: Option<&Front>) -> Option<(Level, String)> {
    let language = cx.app.menus.said().language()?;
    if matches!(front, Some(Front::Ours(_) | Front::Package(_))) {
        return (language != Language::English).then(|| {
            let words = format!("The words of ick's own screens are English alone. {} shows on the game's", language_name(language));
            (Level::Info, words)
        });
    }
    let coverage = cx.app.ui_screens.coverage(language)?;
    let name = language_name(language);
    let words = if coverage.no_font() {
        format!("The disc has {} texts in {name} and no font that draws them. Letters it lacks are boxes", coverage.texts)
    } else if coverage.texts == 0 && language != Language::English {
        format!("The disc has no words in {name}. Texts are left as they are in English")
    } else {
        return None;
    };
    Some((Level::Warning, words))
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
        if hit(key) && players_off(cx.app.menus_picked().as_ref()).is_none() {
            cx.actions.push(Action::Menus(MenusAction::Players(n as u8 + 1)));
        }
    }
    if document && hit(Key::P) && cx.app.menus_picked().is_some_and(|front| front.is_menu()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{frames, page, press};
    use crate::script::{Button, Step};
    use dear_imgui_rs::Key;

    #[test]
    fn only_a_split_hud_takes_the_player_keys_and_offers_position_when_wide() {
        page(|h, app| {
            app.dispatch(Action::Menus(MenusAction::Pick(Front::Package("tried".into()))));
            frames(h, app, 4);
            assert!(h.scene.find("##menus-position-0").is_err());
            press(h, app, "screen-menus>##menus-size", Button::Left);
            press(h, app, "###menu-menus-size-720p", Button::Left);
            press(h, app, "screen-menus>##menus-position-1", Button::Left);
            assert!(app.shapes.centred);
            h.step(app, &Step::Key(Key::Key2, 1)).unwrap();
            assert_eq!(app.menus.players, 2);
            assert!(h.scene.find("2 players###menus-players").is_ok());

            app.dispatch(Action::Menus(MenusAction::Pick(Front::Ours("signin-code".into()))));
            frames(h, app, 4);
            assert!(h.scene.find("##menus-position-0").is_err());
            press(h, app, "screen-menus>1 player###menus-players", Button::Left);
            assert!(h.scene.find("###menu-menus-players-3").is_err());
            h.step(app, &Step::Key(Key::Key3, 1)).unwrap();
            assert_eq!(app.menus.players, 2, "a menu leaves the HUD split alone");
            h.step(app, &Step::Key(Key::I, 1)).unwrap();
            assert!(app.menus.ids, "the preview still receives keys");
        });
    }

    #[test]
    fn a_custom_width_and_language_survive_the_bar_narrowing() {
        page(|h, app| {
            press(h, app, "screen-menus>##menus-size", Button::Left);
            press(h, app, "###menu-menus-size-own", Button::Left);
            press(h, app, "screen-menus>##menus-own", Button::Left);
            h.step(app, &Step::Type("1234".into())).unwrap();
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            assert_eq!(app.menus.window().size, [1234, 480]);
            assert!(h.scene.find("screen-menus>##menus-settings").is_err());

            h.resize([960.0, 900.0]);
            frames(h, app, 4);
            assert!(h.scene.find("screen-menus>##menus-language").is_err());
            press(h, app, "screen-menus>##menus-settings", Button::Left);
            for id in ["##menus-size", "##menus-players", "##menus-language", "##menus-ids"] {
                assert_eq!(h.scene.items.iter().filter(|item| item.label.ends_with(id)).count(), 1, "{id}");
            }
            press(h, app, "##menus-language", Button::Left);
            press(h, app, "###menu-menus-language-stretched", Button::Left);
            assert_eq!(app.menus.say, Say::Stretched);
            h.resize([1440.0, 900.0]);
            frames(h, app, 4);
            assert!(h.scene.find("screen-menus>Stretched###menus-language").is_ok());
            assert!(h.scene.find("screen-menus>##menus-settings").is_err());
            assert_eq!(app.menus.window().size, [1234, 480]);
        });
    }
}
