//! Help and Properties at the right of a game type's script
//! (docs/apps/studio/design/game-types.md, "Help and Properties"): what is
//! under the cursor and where else it is named, and what the handler the
//! cursor is in costs.

use super::check::is_handler;
use crate::app::rules_edit::outline::Item;
use crate::app::rules_edit::{self, RulesEditor};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{feedback, markdown};
use crate::ui::screens::parts::{button, fact, inset, level_things as thing, opens};
use crate::ui::shell::Cx;

/// The declaration the cursor is in: the handler, the function, the option.
pub(super) fn here(r: &RulesEditor) -> Option<&Item> {
    let script = |i: usize, s: &Item| i == 0 && s.detail.starts_with("rules, version");
    r.analysis.outline.iter().enumerate().filter(|(i, s)| !script(*i, s)).map(|(_, s)| s)
        .find(|s| s.range.0 <= r.cursor && r.cursor <= s.range.1)
}

pub(super) struct Side {
    uses: bool,
    here: bool,
    whole: bool,
}

impl Default for Side {
    fn default() -> Self {
        Self { uses: true, here: true, whole: true }
    }
}

/// Which line of `text`, from 1, byte `at` is on.
fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

impl Side {
    pub(super) fn help(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        cx.app.rules.refresh();
        let r = &mut cx.app.rules;
        let at = r.cursor;
        let name = r.level_name_at(at);
        let about = r.hover_cached(at).map(str::to_owned);
        if name.is_none() && about.is_none() {
            feedback::empty(ui, "rules-help-none", Icon::Help, "Nothing under the cursor", "Put the cursor on a name or in a call to read about it", None, room);
            return;
        }
        let call = r.signature();
        let marks = r.marks().to_vec();
        let goes = rules_edit::definition_at(&r.text, at).filter(|to| *to != at);
        let mut jump = None;
        Area::here(ui, room).scroll(ui, "##rules-help", |col| {
            if let Some(name) = &name {
                col.put(|w| thing::picture(cx, name, Area::here(ui, [w, size::SCRIPT_PICTURE])));
                if let Some(target) = &name.target {
                    let go = Button::new("rules-help-show", "Show in level", "Goes to it where the level keeps it").tone(Tone::Link);
                    if col.put(|_| button(ui, go)) {
                        cx.actions.push(Action::Script(ScriptAction::OpenName(target.clone())));
                    }
                }
            }
            if let Some(call) = &call {
                col.put(|_| Row::new("rules-help-call", call).icon(Icon::Script).does("The call the cursor is in").show(ui));
            }
            if let Some(about) = &about {
                col.put(|_| inset(ui, Pad::sides(space::EDGE, space::WORD), |w| markdown::show(ui, "rules-help-about", about, w)));
            }
            if let Some(to) = goes {
                let go = Button::new("rules-help-goes", "Go to where it is declared", "Puts the cursor there. Back returns here").tone(Tone::Link);
                if col.put(|_| button(ui, go)) {
                    jump = Some(to);
                }
            }
            if marks.is_empty() || !col.put(|_| opens(ui, "rules-help-uses", "Named on", &marks.len().to_string(), &mut self.uses)) {
                return;
            }
            let text = &cx.app.rules.text;
            col.put(|_| for (n, mark) in marks.iter().enumerate() {
                let words = text.lines().nth(mark.line).unwrap_or_default().trim();
                let hit = Row::new(&format!("rules-help-use-{n}"), words).list().note(&(mark.line + 1).to_string()).does("Goes to the line").show(ui);
                if hit.clicked {
                    jump = Some(text.split_inclusive('\n').take(mark.line).map(str::len).sum::<usize>() + mark.start);
                }
            });
        });
        if let Some(to) = jump {
            cx.app.rules.jump(to);
        }
    }

    pub(super) fn properties(&mut self, cx: &mut Cx<'_, '_>, saves: &str) {
        let (ui, room) = (cx.ui, cx.room);
        cx.app.rules.refresh();
        let r = &cx.app.rules;
        let check = r.analysis.check.as_ref();
        let report = check.and_then(|c| c.report.as_ref());
        Area::here(ui, room).scroll(ui, "##rules-properties", |col| {
            if let Some(on) = here(r)
                && col.put(|_| opens(ui, "rules-here", &on.name, "", &mut self.here))
            {
                let (from, to) = (line_of(&r.text, on.range.0), line_of(&r.text, on.range.1));
                let lines = if from == to { from.to_string() } else { format!("{from} to {to}") };
                col.put(|_| fact(ui, "rules-here-kind", "Declared as", "What the script says it is", &on.detail));
                col.put(|_| fact(ui, "rules-here-lines", "Lines", "Where it stands in the script", &lines));
                if let Some(cost) = report.and_then(|rep| rep.handlers.iter().find(|h| is_handler(&on.name, &on.detail, &h.event))) {
                    col.put(|_| fact(ui, "rules-here-cost", "Costs at most", "The longest it can take each time it runs, in the game's ops", &format!("{} ops", cost.worst_ops)));
                }
            }
            if !col.put(|_| opens(ui, "rules-whole", "Game type", "", &mut self.whole)) {
                return;
            }
            let name = check.and_then(|c| c.name.clone()).unwrap_or_else(|| r.display_name());
            col.put(|_| fact(ui, "rules-whole-name", "Name", "What the lobby calls it", &name));
            if let Some(version) = check.and_then(|c| c.version) {
                col.put(|_| fact(ui, "rules-whole-version", "Version", "Its own version, as the script says it", &version.to_string()));
            }
            if let Some(rep) = report {
                col.put(|_| fact(ui, "rules-whole-tick", "A tick costs", "The most a tick of the match can take, of what a game type may", &format!("{} of {} ops", rep.worst_tick_ops, rep.budget)));
                col.put(|_| fact(ui, "rules-whole-size", "Size", "What it takes built, of what a game type may", &format!("{} of {} bytes", rep.ir_bytes, rep.ir_limit)));
            }
            let source = if r.dirty() { "Changed since it was saved" } else { "As it was saved" };
            col.put(|_| fact(ui, "rules-whole-source", "Source", "How the text here stands with its file", source));
            col.put(|_| fact(ui, "rules-whole-saves", "File", "Where Save writes it", saves));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_is_in_the_handler_round_it() {
        let mut r = RulesEditor::default();
        r.open_starter("Capture the Flag").unwrap();
        r.refresh();
        r.look(r.text.find("on tick").unwrap() + 20);
        assert_eq!(here(&r).map(|i| i.name.as_str()), Some("on tick"));
        assert_eq!(line_of("a\nb\nc", 2), 2);
    }
}
