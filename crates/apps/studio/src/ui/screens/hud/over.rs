//! What is drawn over the picture besides its pieces: what it is measured by
//! (`app::menus::measure`), and what the checks say is wrong on it, in red
//! with by how much. A press on one of those picks its piece and offers what
//! puts it right.

use hud_edit::Mode;

use super::{Desk, Facts};
use crate::app::Action;
use crate::app::App;
use crate::app::menus::MenusAction;
use crate::app::menus::measure::{self, Gap};
use crate::app::pieces::{Check, Fix, Front, Mend, SIZE, Side};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::flat::{Distance, Line, Measure, View, Wrong};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::screens::parts::{button, says};
use crate::ui::shell::Cx;

const MENU: &str = "##hud-wrong-menu";

/// What a window is measured in, in the picture's own pixels.
pub(super) struct Ground {
    /// The box of the piece picked, and of the others with it.
    pub at: Option<[f32; 4]>,
    pub others: Vec<[f32; 4]>,
    /// The one under the pointer, while Option is held.
    pub to: Option<[f32; 4]>,
    /// The whole of the window.
    pub screen: [f32; 4],
    /// How far a piece that is held to the middle is moved in it, and the one
    /// picked.
    pub middle: [f32; 2],
    pub moved: [f32; 2],
}

/// What it is measured by, ready to draw.
pub(super) struct Rule {
    lines: Vec<Line<'static>>,
    ink: Option<[f32; 4]>,
    gaps: Vec<(Gap, String)>,
    from: [f32; 2],
}

fn by(at: [f32; 4], [x, y]: [f32; 2]) -> [f32; 4] {
    [at[0] + x, at[1] + y, at[2] + x, at[3] + y]
}

/// How far the middle of a window as wide as `screen` is from that of `mode`
/// at 4:3.
pub(super) fn middle(screen: [f32; 4], mode: Mode) -> [f32; 2] {
    let wide = if mode == Mode::Quarter { SIZE[0] * 0.5 } else { SIZE[0] };
    [screen[0] + ((screen[2] - screen[0] - wide) * 0.5).round(), screen[1]]
}

/// It is measured now: the tool is on, a piece is dragged, or Option is held
/// over the picture.
pub(super) fn measures(cx: &Cx<'_, '_>, view: &View) -> bool {
    cx.app.menus.measure || view.drags() || cx.focused && cx.ui.io().key_alt()
}

impl Rule {
    pub(super) fn of(app: &mut App, f: &Facts, ground: &Ground) -> Self {
        let lines = match ground.at {
            Some([left, top, ..]) if f.front.is_menu() => vec![
                Line { name: "Column", down: true, at: left - ground.middle[0] },
                Line { name: "", down: false, at: top - ground.middle[1] },
            ],
            _ => measure::guides(&f.front, app.flat_mode(&f.front)).into_iter().map(|g| Line { name: g.name, down: g.down, at: g.at }).collect(),
        };
        let ink = f.piece().and_then(|p| app.menus_inks(&f.front)?.get(&p.id).copied()).map(|ink| by(ink, ground.moved));
        let panel = app.menus_panel(&f.front).map(|p| by(p, ground.middle));
        let gaps = match (ground.at, ground.to) {
            (Some(at), Some(to)) => measure::between(at, 0, to),
            (Some(at), None) => measure::gaps(at, &ground.others, panel, ground.screen),
            _ => Vec::new(),
        };
        // Two that touch have nothing between them to draw.
        let gaps = gaps.into_iter().filter(|g| g.px.abs() >= 0.5).map(|g| (g, format!("{:.0}", g.px))).collect();
        Self { lines, ink, gaps, from: ground.middle }
    }

    pub(super) fn distances(&self) -> Vec<Distance<'_>> {
        self.gaps.iter().map(|(g, words)| Distance { from: g.from, to: g.to, words }).collect()
    }

    pub(super) fn measure<'a>(&'a self, distances: &'a [Distance<'a>]) -> Measure<'a> {
        Measure { lines: &self.lines, ink: self.ink, distances, from: self.from }
    }
}

/// A check with a place on the picture, as its red mark.
pub(super) struct Marked {
    /// Its number among the checks.
    pub check: usize,
    id: String,
    at: [f32; 4],
    words: String,
}

/// By how much, on the mark of `check`.
pub(super) fn by_how_much(check: &Check) -> String {
    match check.past {
        Some((_, px)) if px >= 1.0 => format!("{px:.0} px"),
        _ if check.kind == "no_glyph" => "No letter".to_owned(),
        _ => "Look".to_owned(),
    }
}

/// A text check names its box and reports the missing strip separately.
/// Without a measured overflow there is no strip to hatch.
fn clipped(check: &Check) -> Option<(Side, f32)> {
    check.past.filter(|(_, px)| check.kind == "cut_off" && px.is_finite() && *px > 0.0)
}

/// Other checks already name the area to mark, such as an intersection.
fn marked_area(check: &Check) -> Option<[f32; 4]> {
    let at @ [l, t, r, b] = check.at?;
    let Some((side, px)) = clipped(check) else { return Some(at) };
    Some(match side {
        Side::Left => [l - px, t, l, b],
        Side::Top => [l, t - px, r, t],
        Side::Right => [r, t, r + px, b],
        Side::Bottom => [l, b, r, b + px],
    })
}

/// The marks of the checks, each moved with its first piece (`moved`), which
/// may not be there.
pub(super) fn marks(checks: &[Check], moved: impl Fn(&Check) -> Option<[f32; 2]>) -> Vec<Marked> {
    let all = checks.iter().enumerate().filter(|(_, c)| c.marked());
    all.filter_map(|(n, c)| Some(Marked { check: n, id: n.to_string(), at: by(marked_area(c)?, moved(c)?), words: by_how_much(c) })).collect()
}

pub(super) fn wrongs<'a>(marks: &'a [Marked], checks: &'a [Check]) -> Vec<Wrong<'a>> {
    marks.iter().map(|m| {
        let check = &checks[m.check];
        Wrong { id: &m.id, at: m.at, words: &m.words, does: &check.text, hatch: clipped(check).is_some() }
    }).collect()
}

pub(super) fn problem(check: &Check) -> String {
    if check.kind == "cut_off" && let Some((side, px)) = check.past {
        return format!("{px:.0} px cut off on the {}", side.key());
    }
    let text = &check.text;
    if let Some((id, words)) = text.split_once(": ") && check.pieces.iter().any(|piece| piece == id) {
        return words.to_owned();
    }
    text.clone()
}

/// Checks can suggest moving a box whose position belongs to the layout,
/// or wrapping a disc string whose words are edited in the string table.
fn off<'a>(f: &'a Facts, mend: &Mend) -> Option<&'a str> {
    if let Some(why) = f.off() {
        return Some(why);
    }
    match &mend.fix {
        Fix::Place { piece, to } => {
            let Some(p) = f.pieces.iter().find(|p| p.id == *piece) else { return Some("This piece is not drawn here") };
            let changes_size = (0..2).any(|i| (to[i + 2] - to[i] - (p.at[i + 2] - p.at[i])).abs() >= 1.0);
            p.stays.or(if changes_size { p.keeps } else { None })
        }
        Fix::Wrap { .. } if !matches!(f.front, Front::Ours(_)) => Some("Change the words in the string table"),
        Fix::Words { piece } | Fix::Wrap { piece } if !f.pieces.iter().any(|p| p.id == *piece && p.text.is_some()) => Some("This piece has no words to edit"),
        _ => None,
    }
}

pub(super) fn first<'a>(f: &Facts, check: &'a Check) -> Option<&'a Mend> {
    check.mends.iter().find(|m| check.warning && off(f, m).is_none())
}

pub(super) fn label(mend: &Mend) -> &str {
    match &mend.fix {
        Fix::Words { .. } => "Shorten the words",
        Fix::Wrap { .. } => "Wrap the words",
        Fix::Place { .. } => "Adjust the box",
        Fix::Option { .. } => &mend.words,
    }
}

pub(super) fn does(mend: &Mend) -> &str {
    if matches!(mend.fix, Fix::Words { .. }) { "Type over the words on the picture. Return keeps them, Escape cancels" } else { &mend.words }
}

/// Repeat the Checks link at its field. A placement warning can also name
/// the piece it overlaps, which is not the one the link would move.
pub(super) fn inline(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, words: bool) {
    let Some(piece) = f.piece() else { return };
    let here = f.checks.iter().filter_map(|check| {
        let to = first(f, check)?;
        let (target, text) = match &to.fix {
            Fix::Words { piece } | Fix::Wrap { piece } => (piece, true),
            Fix::Place { piece, .. } => (piece, false),
            Fix::Option { .. } => (check.pieces.first()?, check.kind == "cut_off"),
        };
        (target == &piece.id && text == words).then_some((check, to))
    }).min_by_key(|(check, _)| check.kind != "cut_off");
    let Some((check, to)) = here else { return };
    let id = if words { "hud-mend-words" } else { "hud-mend-place" };
    says(cx.ui, if check.marked() { Level::Error } else { Level::Warning }, &problem(check));
    if button(cx.ui, Button::new(id, label(to), does(to))) {
        mend(cx, &f.front, desk, to);
    }
}

/// `check` was pressed on the picture: its piece is picked, and what puts it
/// right is offered.
pub(super) fn press(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, check: usize) {
    let Some(check) = f.checks.get(check) else { return };
    if let Some(piece) = check.pieces.first() {
        cx.actions.push(App::piece_pick(&f.front, Some(piece)));
    }
    desk.wrong = Some(check.clone());
    menu::open_here(cx.ui, MENU);
}

/// Puts `check` right by `mend`. Words are for whoever writes them.
pub(super) fn mend(cx: &mut Cx<'_, '_>, front: &Front, desk: &mut Desk, mend: &Mend) {
    if let Fix::Words { piece } = &mend.fix {
        cx.app.board.show = crate::app::pieces::Show::Now;
        if cx.app.menus.apart {
            cx.actions.push(Action::Menus(MenusAction::Apart(false)));
        }
        cx.actions.push(App::piece_pick(front, Some(piece)));
        desk.type_over = Some(piece.clone());
        return;
    }
    cx.actions.push(Action::Menus(MenusAction::Mend(front.clone(), mend.fix.clone())));
}

/// The menu of the fault that was pressed.
pub(super) fn offer(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
    let ui = cx.ui;
    let Some(_menu) = menu::here(ui, MENU) else { return };
    let Some(check) = desk.wrong.clone() else { return };
    menu::group(ui, &problem(&check));
    for (n, to) in check.mends.iter().enumerate() {
        let target = match &to.fix {
            Fix::Place { piece, .. } => f.pieces.iter().find(|p| p.id == *piece).map(|p| format!("Adjust {}", p.name)),
            _ => None,
        };
        let name = target.as_deref().unwrap_or_else(|| label(to));
        if MenuRow::new(&format!("hud-mend-{n}"), name).does(does(to)).icon(Icon::Done).off(off(f, to)).show(ui) {
            mend(cx, &f.front, desk, to);
        }
    }
    if check.mends.is_empty() {
        MenuRow::new("hud-mend-none", "Move or size it by hand").does("Nothing that was tried leaves it clear of the rest").off(Some("No place near it is clear")).show(ui);
    }
    menu::rule(ui);
    if MenuRow::new("hud-mend-list", "Show it in Checks").does("Goes to its row in the list at the foot").icon(Icon::Warning).show(ui) {
        desk.reveal = Some(check);
        cx.show_pane("checks");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ui_screens::edit::EditAction;
    use crate::script::{Button as Mouse, Step};
    use crate::ui::screens::menus::tests::{frames, page, press as click};
    use dear_imgui_rs::Key;

    #[test]
    fn only_the_cut_strip_is_hatched_at_the_current_window() {
        let at = [76.0, 320.0, 324.0, 344.0];
        let cut = |side| Check {
            warning: true, kind: "cut_off".into(), at: Some(at), past: Some((side, 32.0)), ..Check::default()
        };
        let checks = [
            cut(Side::Right),
            Check { kind: "text_overlap".into(), ..cut(Side::Right) },
            Check { past: None, ..cut(Side::Right) },
            Check { past: Some((Side::Right, 0.0)), ..cut(Side::Right) },
        ];
        let shown = marks(&checks, |_| Some([107.0, 10.0]));
        let faults = wrongs(&shown, &checks);
        assert_eq!(faults[0].at, [431.0, 330.0, 463.0, 354.0]);
        assert_eq!(faults.len(), checks.len());
        assert!(faults[0].hatch);
        for fault in &faults[1..] {
            assert!(!fault.hatch);
            assert_eq!(fault.at, by(at, [107.0, 10.0]));
        }
        assert_eq!(problem(&checks[0]), "32 px cut off on the right");
        assert_eq!(marked_area(&cut(Side::Left)), Some([44.0, 320.0, 76.0, 344.0]));
        assert_eq!(marked_area(&cut(Side::Bottom)), Some([76.0, 344.0, 324.0, 376.0]));
    }

    #[test]
    fn shortening_in_properties_types_over_the_selection_and_undo_restores_the_check() {
        page(|h, app| {
            let front = Front::Ours("kit.example".into());
            app.dispatch(Action::Menus(MenusAction::Design(front.clone())));
            let long = "W".repeat(200);
            app.dispatch(Action::UiEdit(EditAction::SetText { id: "title".into(), text: long.clone() }));
            app.dispatch(App::piece_pick(&front, Some("title")));
            frames(h, app, 5);
            let title = |app: &mut App| app.pieces(&front).unwrap().iter().find(|p| p.id == "title").unwrap().clone();
            let was = title(app);
            assert_eq!(was.text.as_ref(), Some(&long));
            let n = app.piece_checks(&front).iter().position(|c| c.kind == "cut_off" && c.pieces[0] == "title").unwrap();
            let action = "Shorten the words###hud-mend-words";
            assert!(h.scene.find(&format!("Shorten the words###hud-check-{n}-fix")).is_ok());
            click(h, app, action, Mouse::Left);
            assert!(h.scene.find("##hud-typing-words").is_ok());
            assert_eq!(title(app), was, "asking to type never changes the words");
            h.step(app, &Step::Type("Short".into())).unwrap();
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            frames(h, app, 3);
            assert_eq!(app.piece_picked(&front).as_deref(), Some("title"));
            assert_eq!(title(app).text.as_deref(), Some("Short"));
            assert_eq!(title(app).at, was.at);
            assert!(h.scene.find(action).is_err());
            app.dispatch(Action::Undo);
            frames(h, app, 3);
            assert_eq!(title(app).text, was.text);
            assert!(h.scene.find(action).is_ok());
        });
    }

    #[test]
    fn show_it_there_keeps_the_piece_and_edits_its_source_words() {
        use crate::app::menus::elsewhere::Where;
        use tags::say::Say;

        page(|h, app| {
            let front = Front::Ours("kit.example".into());
            app.dispatch(Action::Menus(MenusAction::Design(front.clone())));
            let widget = app.ui_screens.edit_widget("title").unwrap();
            // Fill the title with one word at the synthetic font's six pixels per letter.
            let original = "A".repeat(widget.pixels()[2] as usize / 6);
            app.dispatch(Action::UiEdit(EditAction::SetText { id: "title".into(), text: original.clone() }));
            app.dispatch(App::piece_pick(&front, Some("description")));
            frames(h, app, 5);
            let here = app.piece_checks(&front);
            let n = app.menus.elsewhere.others(&here).position(|(place, check)| {
                place == Where::Say(Say::Stretched) && check.kind == "cut_off" && check.pieces[0] == "title"
            }).unwrap();
            click(h, app, &format!("###hud-check-there-{n}-fix"), Mouse::Left);
            assert_eq!(app.piece_picked(&front).as_deref(), Some("title"));
            assert_eq!(app.menus.said(), Say::Stretched);
            for say in [Say::Stretched, Say::Ids] {
                app.dispatch(Action::Menus(MenusAction::Say(say)));
                frames(h, app, 3);
                assert_ne!(app.ui_screens.edit_view().unwrap().widget("title").unwrap().text(), Some(original.as_str()));
                assert_eq!(app.ui_screens.edit_widget("title").unwrap().text(), Some(original.as_str()));
                let pieces = app.pieces(&front).unwrap();
                assert_eq!(pieces.iter().find(|p| p.id == "title").unwrap().text.as_ref(), Some(&original));
            }
        });
    }

    #[test]
    fn the_right_grip_resizes_the_selected_piece_and_settings_help_has_none() {
        page(|h, app| {
            let front = Front::Ours("kit.example".into());
            app.dispatch(Action::Menus(MenusAction::Design(front.clone())));
            app.dispatch(App::piece_pick(&front, Some("description")));
            frames(h, app, 5);
            let rect = |app: &mut App| app.pieces(&front).unwrap().iter().find(|p| p.id == "description").unwrap().at;
            let count = |h: &crate::headless::Headless| h.scene.items.iter().filter(|item| item.label.starts_with("##hud-grip-")).count();
            let was = rect(app);
            assert_eq!(count(h), 8);
            click(h, app, "tools-menus>##hud-snap", Mouse::Left);
            let grip = "##hud-grip-1-0";
            let (_, [x, y]) = h.scene.find(grip).unwrap();
            for step in [Step::Move(grip.into()), Step::Down, Step::Move(format!("{},{y}", x + 24.0)), Step::Up] {
                h.step(app, &step).unwrap();
            }
            let now = rect(app);
            assert!(now[2] > was[2]);
            assert_eq!([now[0], now[1], now[3]], [was[0], was[1], was[3]]);
            assert!(h.scene.find("hud-box-2").is_ok());
            let dialog = Front::Ours("kit.dialog".into());
            app.dispatch(Action::Menus(MenusAction::Design(dialog.clone())));
            app.dispatch(App::piece_pick(&dialog, Some("description")));
            frames(h, app, 5);
            let pieces = app.pieces(&dialog).unwrap();
            let help = pieces.iter().find(|p| p.id == "description").unwrap();
            assert!(help.stays.is_some() && help.keeps.is_some() && help.text.is_some());
            assert_eq!(count(h), 0);
        });
    }

    #[test]
    fn a_mark_stands_with_its_first_piece_and_says_by_how_much() {
        let check = |warning, at| Check { warning, at, pieces: vec!["a".into(), "b".into()], past: Some((Side::Right, 12.4)), ..Check::default() };
        let checks = [check(false, Some([0.0; 4])), check(true, None), check(true, Some([1.0, 2.0, 3.0, 4.0]))];
        let marks = marks(&checks, |c| (c.pieces[0] == "a").then_some([10.0, 20.0]));
        assert_eq!(marks.len(), 1, "a note and one with no place have none");
        assert_eq!((marks[0].check, marks[0].at, marks[0].words.as_str()), (2, [11.0, 22.0, 13.0, 24.0], "12 px"));
        assert_eq!(by_how_much(&Check { kind: "no_glyph".into(), ..Check::default() }), "No letter");
    }

    #[test]
    fn the_middle_of_a_wide_window_is_where_the_menu_stands() {
        assert_eq!(middle([0.0, 0.0, 640.0, 480.0], Mode::Full), [0.0, 0.0]);
        assert_eq!(middle([100.0, 10.0, 953.0, 490.0], Mode::Full), [207.0, 10.0]);
        assert_eq!(middle([0.0, 0.0, 320.0, 240.0], Mode::Quarter), [0.0, 0.0]);
    }
}
