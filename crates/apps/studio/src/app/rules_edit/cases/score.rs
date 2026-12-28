//! A score miss identifies a handler, not a particular call. A suggestion
//! needs a single observed award, a unique literal and a passing replay of
//! the exact edit. Do that work on a run, never while drawing the editor.

use std::sync::Arc;

use rules::Ty;
use rules::expect::{self, Tested};
use rules::lang::lex::{Tok, Token, lex};
use rules::scenario::Scenario;
use rules::vm::Arg;

use super::{Case, RulesEditor, run};
use crate::app::rules_edit::definition_at;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScoreFix {
    pub line: u32,
    pub byte: usize,
    award: std::ops::Range<usize>,
    pub before: String,
    pub after: String,
    pub player: u8,
    pub got: i32,
    pub expected: i32,
    case: Case,
    source: Arc<str>,
    scenario: Arc<Scenario>,
}

impl ScoreFix {
    /// The literal flagged by this replay, only in the source it checked.
    pub(crate) fn award_in(&self, source: &str) -> Option<(usize, usize)> {
        (source == self.source.as_ref()).then_some((self.award.start, self.award.end))
    }

    fn patched(&self) -> String {
        let mut text = self.source.to_string();
        text.replace_range(self.byte..self.byte + self.before.len(), &self.after);
        text
    }
}

fn only<T>(mut found: impl Iterator<Item = T>) -> Option<T> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

fn award(tested: &Tested) -> Option<(u8, i32)> {
    let calls = tested.run.ticks.iter().flat_map(|t| &t.calls);
    let call = only(calls.filter(|c| c.entry == "score"))?;
    let [Arg::Player(Some(player)), Arg::Int(points)] = call.args.as_slice() else { return None };
    Some((*player, *points))
}

/// The lexer reports one-based byte columns. Restrict the replacement to
/// a single line and keep all the author's spacing around the literal.
fn start(src: &str, token: &Token) -> Option<usize> {
    let line = src.split_inclusive('\n').take(token.pos.line.checked_sub(1)? as usize).map(str::len).sum::<usize>();
    line.checked_add(token.pos.col.checked_sub(1)? as usize)
}

pub(super) fn propose(src: &str, case: &Case, scenario: &Arc<Scenario>, tested: &Tested) -> Option<ScoreFix> {
    if tested.misses.len() != 1 || tested.run.script_error.is_some() {
        return None;
    }
    let (player, got) = award(tested)?;
    let expected = *scenario.expect.as_ref()?.scores.get(&player)?;
    if got == expected || tested.run.game.players.get(&player)?.score != got
        || scenario.players.iter().find(|p| p.slot == player)?.score != 0
    {
        return None;
    }

    // A coincidentally matching timer, flag type or player count is not
    // evidence of an award. Use only a single points option.
    let (ir, _) = rules::build(src).ok()?;
    let bits = scenario.options.unwrap_or_else(|| ir.default_options());
    let name = only(ir.options.iter().enumerate().filter_map(|(i, opt)| {
        let name = ir.option_name(i);
        (opt.ty == Ty::Int && (name == "points" || name.ends_with("_points"))
            && opt.default == expected && ir.option_value(bits, name) == Some(expected)).then_some(name)
    }))?;

    let tokens = lex(src).ok()?;
    let decl = only(tokens.windows(2).filter(|pair| {
        matches!(&pair[0].tok, Tok::Ident(word) if word == "option")
            && matches!(&pair[1].tok, Tok::Ident(word) if word == name)
    }))?;
    let call = only(tokens.windows(6).filter(|t| {
        matches!(&t[0].tok, Tok::Ident(word) if word == "score")
            && t[1].tok == Tok::Punct("(") && matches!(t[2].tok, Tok::Ident(_))
            && t[3].tok == Tok::Punct(",") && t[4].tok == Tok::Int(i64::from(got))
            && t[5].tok == Tok::Punct(")") && t[0].pos.line == t[5].pos.line
    }))?;
    let byte = start(src, &call[0])?;
    let literal = start(src, &call[4])?;
    let before = src.get(byte..=start(src, &call[5])?)?.to_owned();
    let mut after = before.clone();
    let digits = got.to_string();
    let from = literal.checked_sub(byte)?;
    let range = from..from + digits.len();
    if after.get(range.clone())? != digits || !after.get(range.end..)?.trim_start().starts_with(')') {
        return None;
    }
    after.replace_range(range, name);
    let fix = ScoreFix {
        line: call[0].pos.line,
        byte,
        award: literal..literal + digits.len(),
        before,
        after,
        player,
        got,
        expected,
        case: case.clone(),
        source: Arc::from(src),
        scenario: scenario.clone(),
    };
    let patched = fix.patched();
    // Require the reference to resolve to this declaration, even if a
    // local with the same spelling could make the script build.
    let declared = start(src, &decl[1])?;
    if declared >= byte || definition_at(&patched, literal) != Some(declared) {
        return None;
    }
    let checked = expect::test(&patched, scenario).ok()?;
    (checked.passed() && award(&checked) == Some((player, expected))).then_some(fix)
}

impl RulesEditor {
    pub(crate) fn score_fix(&self, name: &str) -> Option<ScoreFix> {
        let fix = self.cases.run_of(name)?.fix.as_ref()?;
        (self.text.as_str() == fix.source.as_ref() && self.cases.of.as_ref()?.0 == self.path).then(|| fix.clone())
    }

    /// Check the exact preview the user saw, including the scenario file.
    /// No source write occurs before the corrected replay succeeds.
    pub(crate) fn use_score_option(&mut self, fix: &ScoreFix) -> Result<(), String> {
        const CHANGED: &str = "The script or scenario has changed. Run the scenario again.";
        let name = &fix.case.name;
        if self.score_fix(name).as_ref() != Some(fix) {
            return Err(CHANGED.into());
        }
        self.cases_read();
        let case = self.cases.list.iter().find(|c| c.name == *name).ok_or(CHANGED)?;
        let text = fix.patched();
        let verified = run(&text, case);
        if *case != fix.case || verified.scenario.as_ref() != Some(&fix.scenario) || !verified.passed() {
            return Err(CHANGED.into());
        }
        self.form.seal();
        self.form_write(text, format!("score {name}"));
        self.form.seal();
        self.refresh();
        self.jump(fix.byte);
        self.cases.runs.insert(name.clone(), verified);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::builtin::CTF;

    const CAPTURE: &str = "ctf_capture";
    const OPTION: &str = "score(p, flag_points)";
    const LITERAL: &str = "score(p, 2)";

    fn run_capture(text: String) -> RulesEditor {
        let mut r = RulesEditor::default();
        r.open_starter("Capture the Flag").unwrap();
        r.set_text(text);
        assert_eq!(r.cases_run(Some(CAPTURE)).unwrap(), (1, 0));
        r
    }

    #[test]
    fn use_option_repairs_only_the_capture_award_in_one_step() {
        let broken = CTF.replacen(OPTION, LITERAL, 1);
        let mut r = run_capture(broken.clone());
        let fix = r.score_fix(CAPTURE).unwrap();
        assert_eq!((fix.player, fix.got, fix.expected), (0, 2, 1));
        assert_eq!(fix.line, 239);
        assert_eq!(fix.byte, broken.find(LITERAL).unwrap());
        assert_eq!(fix.before, LITERAL);
        assert_eq!(fix.after, OPTION);
        let run = r.cases.run_of(CAPTURE).unwrap();
        let (_, line, _) = run.timeline.iter().find(|(_, _, call)| call.entry == "score").unwrap();
        assert!(run.printout.lines().nth(*line).unwrap().trim_start().starts_with("score("));
        r.use_score_option(&fix).unwrap();
        assert_eq!(r.text, CTF);
        assert!(r.cases.run_of(CAPTURE).unwrap().passed());
        assert!(r.score_fix(CAPTURE).is_none());
        assert!(r.form_step(true));
        assert_eq!(r.text, broken);
        assert!(!r.form_step(true));
        assert!(r.form_step(false));
        assert_eq!(r.text, CTF);
    }

    #[test]
    fn a_stale_preview_cannot_overwrite_an_edit_or_another_run() {
        let broken = CTF.replacen(OPTION, LITERAL, 1);
        let mut r = run_capture(broken.clone());
        let fix = r.score_fix(CAPTURE).unwrap();
        let changed = format!("\n{broken}");
        r.set_text(changed.clone());
        assert!(r.score_fix(CAPTURE).is_none());
        r.cases_run(Some(CAPTURE)).unwrap();
        assert_eq!(r.score_fix(CAPTURE).unwrap().line, fix.line + 1);
        assert!(r.use_score_option(&fix).is_err());
        assert_eq!(r.text, changed);
    }

    #[test]
    fn a_setting_change_a_mismatched_default_or_two_possible_calls_do_not_offer_an_edit() {
        let changed = CTF.replace("flag_points: int 1..5 = 1", "flag_points: int 1..5 = 3");
        for text in [changed.clone(), changed.replacen(OPTION, LITERAL, 1), CTF.replace(OPTION, LITERAL)] {
            let r = run_capture(text);
            assert!(r.score_fix(CAPTURE).is_none());
            assert!(matches!(r.cases.run_of(CAPTURE).unwrap().outcome, super::super::Outcome::Failed(_)));
        }
    }
}
