//! The script's text (docs/apps/studio/design/game-types.md, "The script"):
//! the source editor and its language services. The World's Events
//! pane shows the same text ([`text_alone`]).

use std::ops::Range;

use code_edit::{Completion, Language, Token};
use dear_imgui_rs::Ui;
use rules::ide;

use super::outline::Outline;
use crate::app::rules_edit::{self, CodeOffsets, LensAction, MenuKind, RulesEditor};
use crate::app::rules_edit::cases::ScoreFix;
use crate::app::{Action, App, Doc};
use crate::theme::Fonts;
use crate::ui::kit::code::{Fault, FaultAction, LineMark, View, Went};

/// A handler runs whole inside one tick of the match.
pub(super) const NO_STOPS: &str = "A game type can not be held part way: each handler runs whole in one tick";

#[derive(Default)]
pub(super) struct Said {
    pub lens: Option<LensAction>,
    pub apply_score: bool,
}

/// The script's text alone, `size` large, for the World's Events pane: the
/// same text, cursor and undo as this screen's.
pub(in crate::ui) fn text_alone(ui: &Ui, app: &mut App, fonts: &Fonts, size: [f32; 2]) {
    if text(ui, app, fonts, size, &mut Outline::default(), None).lens == Some(LensAction::Check) {
        app.rules.ask_pane = Some("check");
        app.dispatch(Action::FocusDoc(Doc::Rules));
    }
}

/// The text, `size` large. **Run in game** on the header reloads it; the
/// check asked for there is the caller's to show.
pub(super) fn text(ui: &Ui, app: &mut App, fonts: &Fonts, size: [f32; 2], outline: &mut Outline, score: Option<&ScoreFix>) -> Said {
    app.sync_rules_names();
    let (mut notes, mut said) = (Vec::new(), Said::default());
    crate::ui::kit::pane::window::code(ui, "##rules-body", size, || {
        (notes, said) = editor(ui, &mut app.rules, fonts, score, outline.fold.take());
    });
    for note in notes {
        app.info(note);
    }
    if let Some(target) = app.rules.name_jump.take()
        && let Err(why) = app.open_script_target(target)
    {
        app.info(why);
    }
    if said.lens == Some(LensAction::Run) {
        super::game::reload(app);
    }
    said
}

struct Rules<'a> {
    names: Option<&'a script_names::Index>,
    diagnostics: &'a [ide::Diagnostic],
}

impl Rules<'_> {
    fn menu(&self, text: &str, byte: usize, manual: bool) -> Vec<Completion> {
        let from = rules_edit::completion_start(text, byte);
        rules_edit::code_menu(text, byte, self.names, manual).into_iter()
            .map(|choice| rules_edit::code_completion(text, from..byte, choice))
            .collect()
    }

    fn level_name(&self, text: &str, byte: usize) -> Option<script_names::Name> {
        ide::map_name_at(text, rules_edit::position_at(text, byte), self.names?)
    }
}

impl Language for Rules<'_> {
    fn id(&self) -> &str { "rules" }

    fn tokens(&self, text: &str) -> Vec<Token> {
        let semantic = ide::semantic_tokens(text);
        rules_edit::code_tokens(text, &rules_edit::spans(text, &semantic))
    }

    fn completions(&self, text: &str, byte: usize) -> Vec<Completion> {
        self.menu(text, byte, true)
    }

    fn completion_menu(&self, text: &str, byte: usize, typed: Option<char>, manual: bool, already_open: bool) -> Vec<Completion> {
        if typed.map(rules_edit::trigger) == Some(rules_edit::Trigger::Close)
            || (typed.is_none() && !already_open && !manual)
        {
            return Vec::new();
        }
        self.menu(text, byte, manual)
    }

    fn hover(&self, text: &str, byte: usize) -> Option<String> {
        let hover = self.level_name(text, byte).map(|name| {
            if name.target.is_some() {
                format!("{} · {}\n\n{}\n\nF12 or Cmd+click to open", name.name, name.kind, name.detail)
            } else {
                format!("{} · {}\n\n{}", name.name, name.kind, name.detail)
            }
        }).or_else(|| ide::hover(text, rules_edit::position_at(text, byte)).map(|h| h.markdown));
        let quick_fixes = rules_edit::diagnostics_at(self.diagnostics, rules_edit::position_at(text, byte))
            .iter().any(|d| !d.fixes.is_empty());
        match (hover, quick_fixes) {
            (Some(hover), true) => Some(format!("Cmd+. for quick fixes\n\n{hover}")),
            (None, true) => Some("Cmd+. for quick fixes".into()),
            (hover, false) => hover,
        }
    }

    fn signature(&self, text: &str, byte: usize) -> Option<String> {
        rules_edit::code_signature(text, byte)
    }

    fn definition(&self, text: &str, byte: usize) -> Option<usize> {
        rules_edit::definition_at(text, byte)
    }

    fn is_link(&self, text: &str, byte: usize) -> bool {
        self.definition(text, byte).is_some()
            || self.level_name(text, byte).is_some_and(|name| name.target.is_some())
    }

    fn uses(&self, text: &str, byte: usize) -> Vec<Range<usize>> {
        let offsets = CodeOffsets::new(text);
        ide::references(text, offsets.position(byte)).into_iter()
            .map(|reference| offsets.range(reference.range))
            .collect()
    }

    fn rename(&self, text: &str, byte: usize, name: &str) -> Vec<(Range<usize>, String)> {
        let offsets = CodeOffsets::new(text);
        ide::rename(text, offsets.position(byte), name).unwrap_or_default().into_iter()
            .map(|edit| (offsets.range(edit.range), edit.new_text))
            .collect()
    }

    fn format(&self, text: &str) -> Option<String> { ide::format(text).ok() }

    fn folds(&self, text: &str) -> Vec<Range<usize>> {
        rules_edit::code_folds(text, ide::folding_ranges(text).into_iter().map(|f| (f.start_line, f.end_line)))
    }

    fn pairs(&self) -> &[(char, char)] { &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"')] }

    fn line_comment(&self) -> &str { "//" }
}

/// What the match says of the lines: a bar beside each that ran, its value
/// at its end, and in words what it did in the game. A game that can not be
/// watched only says where each handler left off.
fn marks(r: &mut RulesEditor) -> Vec<LineMark> {
    let lines = r.watched_lines();
    if lines.is_empty() {
        return r.lit().into_iter().map(|lit| LineMark { line: lit.line, went: Went::Ran, words: lit.words(), ..Default::default() }).collect();
    }
    lines.into_iter().map(|l| LineMark {
        line: l.line,
        went: match (&l.did, l.ran) {
            (Some(_), _) => Went::Ran,
            (None, true) => Went::Past,
            (None, false) => Went::Quiet,
        },
        words: l.did.map(|d| format!("Ran {}. {}", d.when(), d.words)).unwrap_or_default(),
        value: l.value,
        ..Default::default()
    }).collect()
}

fn editor(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, score: Option<&ScoreFix>, fold: Option<usize>) -> (Vec<String>, Said) {
    r.refresh();
    let lines: Vec<LineMark> = if r.live.runs() {
        r.said.want();
        r.match_watch.want();
        marks(r)
    } else {
        Vec::new()
    };
    let offsets = CodeOffsets::new(&r.text);
    let mut faults: Vec<_> = r.analysis.diagnostics.iter().map(|d| Fault {
        range: offsets.range(d.range),
        severity: rules_edit::severity_name(d.severity),
        message: &d.message,
        action: None,
    }).collect();
    let score_message;
    let score_fault = if let Some((score, (from, to))) = score.and_then(|s| Some((s, s.award_in(&r.text)?))) {
        score_message = format!("Player {} scored {}, expected {}", score.player, score.got, score.expected);
        let index = faults.len();
        faults.push(Fault {
            range: from..to,
            severity: "error",
            message: &score_message,
            action: Some(FaultAction {
                id: "score-use-option",
                label: "Use option",
                preview: &score.after,
                help: "Checks the replacement, changes the award and runs the scenario again (Option+Return)",
            }),
        });
        Some(index)
    } else { None };
    let line_notes = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses);
    let fixes = r.menu.as_ref().filter(|m| m.kind == MenuKind::Fixes)
        .map_or(&[][..], |m| m.choices.as_slice());
    let language = Rules { names: r.level_names.as_ref(), diagnostics: &r.analysis.diagnostics };
    let result = r.code_editor.show(ui, fonts, "##rules-text", &mut r.text, &language, View {
        cursor: r.want_cursor.take(),
        edit: r.edit.take(),
        reveal: std::mem::take(&mut r.reveal),
        quiet: std::mem::take(&mut r.quiet),
        faults: &faults,
        notes: &line_notes,
        lines: &lines,
        overview: true,
        stops: Some(Err(NO_STOPS)),
        fixes,
        fold,
        diagnostic_stamp: r.level_names_revision,
        ..Default::default()
    });
    r.cursor = result.cursor;
    r.typing = result.focused;
    r.drawn = Some(result.rect);
    if result.changed || result.close_fixes {
        r.menu = None;
    }
    let mut notes = Vec::new();
    if result.fixes && let Err(why) = r.open_fixes() {
        notes.push(why);
    }
    if result.rename && let Err(why) = r.start_rename() {
        notes.push(why);
    }
    if let Some(byte) = result.definition && let Err(why) = r.go_to_definition(byte) {
        notes.push(why);
    }
    if result.format && let Err(why) = r.format() {
        notes.push(why);
    }
    r.refresh();
    (notes, Said {
        lens: result.lens,
        apply_score: result.fault_action.is_some() && result.fault_action == score_fault,
    })
}

/// The other half of the split page: the same text at another place, `size`
/// large. Whether the keyboard went to it.
pub(super) fn beside(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, size: [f32; 2], other: &mut crate::ui::kit::code::Editor) -> bool {
    let offsets = CodeOffsets::new(&r.text);
    let faults: Vec<_> = r.analysis.diagnostics.iter().map(|d| Fault {
        range: offsets.range(d.range),
        severity: rules_edit::severity_name(d.severity),
        message: &d.message,
        action: None,
    }).collect();
    let language = Rules { names: r.level_names.as_ref(), diagnostics: &r.analysis.diagnostics };
    let mut text = r.text.clone();
    let mut said = None;
    crate::ui::kit::pane::window::code(ui, "##rules-body-beside", size, || {
        said = Some(other.show(ui, fonts, "##rules-text-beside", &mut text, &language, View {
            faults: &faults,
            overview: true,
            stops: Some(Err(NO_STOPS)),
            diagnostic_stamp: r.level_names_revision,
            ..Default::default()
        }));
    });
    let Some(said) = said else { return false };
    if said.changed {
        r.apply(rules_edit::Edit::to(text, said.cursor));
    }
    said.focused
}
