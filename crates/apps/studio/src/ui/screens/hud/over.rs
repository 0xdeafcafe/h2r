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
use crate::app::pieces::{Check, Fix, Front, Mend, SIZE};
use crate::ui::kit::flat::{Distance, Line, Measure, View, Wrong};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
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
        let lines = measure::guides(&f.front, app.flat_mode(&f.front)).into_iter().map(|g| Line { name: g.name, down: g.down, at: g.at }).collect();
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

/// The marks of the checks, each moved with its first piece (`moved`), which
/// may not be there.
pub(super) fn marks(checks: &[Check], moved: impl Fn(&Check) -> Option<[f32; 2]>) -> Vec<Marked> {
    let all = checks.iter().enumerate().filter(|(_, c)| c.marked());
    all.filter_map(|(n, c)| Some(Marked { check: n, id: n.to_string(), at: by(c.at?, moved(c)?), words: by_how_much(c) })).collect()
}

pub(super) fn wrongs<'a>(marks: &'a [Marked], checks: &'a [Check]) -> Vec<Wrong<'a>> {
    marks.iter().map(|m| Wrong { id: &m.id, at: m.at, words: &m.words, does: &checks[m.check].text }).collect()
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
    menu::group(ui, &check.text);
    for (n, to) in check.mends.iter().enumerate() {
        if MenuRow::new(&format!("hud-mend-{n}"), &to.words).does("Puts it right, as one step of Undo").icon(Icon::Done).off(f.off()).show(ui) {
            mend(cx, &f.front, desk, to);
        }
    }
    if check.mends.is_empty() {
        MenuRow::new("hud-mend-none", "Move or size it by hand").does("Nothing that was tried leaves it clear of the rest").off(Some("No place near it is clear")).show(ui);
    }
    menu::rule(ui);
    if MenuRow::new("hud-mend-list", "Show it in Checks").does("Goes to its row in the list at the foot").icon(Icon::Warning).show(ui) {
        cx.show_pane("checks");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::pieces::Side;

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
