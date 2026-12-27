//! The Script problems pane: what is wrong with the script, errors first, a row
//! each. A press goes to it, and the last column puts it right.

use crate::app::App;
use crate::app::rules_edit::{self, Problem, RulesEditor, outline};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::findings::{self, Finding, FindingHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// The cursor on the next problem (or, `back`, the one before), with the
/// pane in front.
pub(super) fn step(app: &mut App, back: bool) {
    let r = &mut app.rules;
    let rows = rules_edit::problems(&r.text, &r.analysis.diagnostics);
    if let Some(at) = outline::next_problem(&rows, r.cursor, back) {
        r.ask_pane = Some("problems");
        r.jump(at);
    }
}

fn level(severity: &str) -> Level {
    match severity {
        "error" => Level::Error,
        "warning" => Level::Warning,
        _ => Level::Info,
    }
}

/// Where a problem is, and in what: `12:5, on kill`.
fn place(r: &RulesEditor, p: &Problem) -> String {
    match outline::path(&r.analysis.outline, p.at).last() {
        Some(inside) => format!("{}:{}, {inside}", p.line, p.col),
        None => format!("{}:{}", p.line, p.col),
    }
}

/// What the check says of the script as a whole, on no line of it.
fn whole(r: &RulesEditor) -> Vec<String> {
    let check = r.analysis.check.as_ref();
    check.map(|c| c.errors.iter().filter(|e| e.line == 0).map(|e| e.message.clone()).collect()).unwrap_or_default()
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let room = cx.room;
    let r = &mut cx.app.rules;
    let rows = rules_edit::problems(&r.text, &r.analysis.diagnostics);
    let whole = whole(r);
    if rows.is_empty() && whole.is_empty() {
        feedback::empty(ui, "rules-problems-none", Icon::Done, "Nothing is wrong with the script", "It is read again as you type", None, room);
        return;
    }
    let (mut go, mut fix) = (None, None);
    scroll(ui, "##rules-problems", room, || {
        findings::head(ui, "rules-problems", None);
        for (n, words) in whole.iter().enumerate() {
            Finding::new(&format!("rules-whole-{n}"), Level::Error, words, "The whole script").show(ui);
        }
        for (n, p) in rows.iter().enumerate() {
            let id = format!("rules-problem-{n}");
            let first = p.fixes.first().map_or("", |f| f.title.as_str());
            let place = place(r, p);
            let does = if p.fixes.len() > 1 { "Press to go to it. Its other fixes are in its menu" } else { "Press to go to it" };
            let row = Finding::new(&id, level(p.severity), &p.message, &place).does(does).fix(first, "Puts it right in the text, as one step to undo");
            let (hit, on) = row.show(ui);
            match hit {
                Some(FindingHit::Fix) => fix = p.fixes.first(),
                Some(_) => go = Some(p.at),
                None => {}
            }
            if let Some(_menu) = menu::context(ui, &id, &on) {
                if MenuRow::new("rules-problem-go", "Go to it").does("Puts the cursor on it").show(ui) {
                    go = Some(p.at);
                }
                if !p.fixes.is_empty() {
                    menu::rule(ui);
                }
                for (k, f) in p.fixes.iter().enumerate() {
                    if MenuRow::new(&format!("rules-problem-fix-{k}"), &f.title).does("Puts it right in the text").show(ui) {
                        fix = Some(f);
                    }
                }
            }
        }
    });
    if let Some(f) = fix {
        r.apply_fix(f);
    } else if let Some(at) = go {
        r.jump(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_says_what_it_is_in_and_the_next_one_brings_the_pane() {
        let mut app = App::new();
        app.rules.set_text("rules \"T\" 1\ntype slayer\n\non kill(victim, killer) {\n    nothing_like_it(victim)\n}\n".to_owned());
        app.rules.refresh();
        let rows = rules_edit::problems(&app.rules.text, &app.rules.analysis.diagnostics);
        let first = rows.iter().find(|p| p.severity == "error").expect("a call of nothing");
        assert_eq!(first.line, 5);
        assert!(place(&app.rules, first).starts_with("5:"), "{}", place(&app.rules, first));
        step(&mut app, false);
        assert_eq!(app.rules.ask_pane, Some("problems"));
        assert!(app.rules.want_cursor.is_some());
    }
}
