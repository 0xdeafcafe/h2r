//! The screen shown taken apart, for what measures and checks it
//! (docs/apps/studio/design/hud-ui.md, "Measure" and "Faults in red"): what
//! each piece really draws, some of its pieces alone, and what the checks
//! would find in other words than those it is shown in.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result};
use tags::say::Say;

use super::{Pick, UiScreens, edit, over_words};
use crate::app::pieces::{Check, of_found};
use crate::app::screen_kit::ui_kit::findings::{self, StateReport};
use crate::app::screen_kit::ui_kit::layout::Rules;
use crate::app::screen_kit::ui_kit::preview::{Canvas, Disc, From, Retail, RetailEdits, inspect, words};
use crate::app::screen_kit::ui_kit::spec::{self, ScreenSpec};
use crate::app::screen_kit::ui_kit::view::{Kind, View, Widget};

/// The words typed over a map's tables, by their string.
pub(super) type Typed = BTreeMap<u32, [Option<String>; 9]>;

/// A screen of ours in the words of `say`, and what its checks find.
pub(super) fn ours(from: &From<'_>, spec: &ScreenSpec, state: &str, say: Say) -> Result<(View, StateReport)> {
    let mut view = from.view(spec, state)?;
    words::say_over(&mut view, say, from.source());
    let report = findings::of_state(from, spec, &view)?;
    Ok((view, report))
}

/// What the checks find of `view`, a screen of the game's own. The rules of
/// ours that are of its looks are not the game's: its have a place and a
/// distance, or are of its words.
fn games(d: &Disc, view: &View) -> Vec<Check> {
    let report = findings::of_view(&d.broken(view), d, Rules::default(), d.faults(view, true));
    report.findings.iter().filter(|f| f.check == "words" || f.past.is_some()).map(of_found).collect()
}

/// Compare like for like, including sample, pane and language. A longer
/// overrun or a different missing letter on the same piece is a new issue.
fn note_unchanged(now: &mut [Check], before: &[Check]) {
    for issue in now {
        if before.iter().any(|old| old.same(issue) && old.past == issue.past && old.text == issue.text) {
            issue.warning = false;
        }
    }
}

#[test]
fn disc_words_are_notes_but_changed_overruns_and_missing_letters_are_marked() {
    let problem = |kind: &str, text: &str| Check {
        warning: true, kind: kind.into(), text: text.into(), pieces: vec!["text.1".into()],
        at: Some([0.0; 4]), ..Check::default()
    };
    let before = [problem("cut_off", "6 px"), problem("no_glyph", "x")];
    let mut now = before.to_vec();
    now.extend([problem("cut_off", "12 px"), problem("no_glyph", "y")]);
    note_unchanged(&mut now, &before);
    assert_eq!(now.iter().map(Check::marked).collect::<Vec<_>>(), [false, false, true, true]);
}

pub(super) fn retail_checks(d: &Disc, r: &Retail<'_>, edits: &RetailEdits, view: &View) -> Result<Vec<Check>> {
    let mut found = games(d, view);
    if edits.is_empty() {
        for issue in &mut found {
            issue.warning = false;
        }
    } else if !found.is_empty() {
        let before = d.retail_view_edited(r, &RetailEdits::default())?;
        note_unchanged(&mut found, &games(d, &before));
    }
    Ok(found)
}

/// `edits` with the words typed over the tables', as `say` says them.
pub(super) fn over_typed(d: &Disc, r: &Retail<'_>, edits: &RetailEdits, typed: &Typed, say: Say) -> Result<RetailEdits> {
    let mut edits = edits.clone();
    if say != Say::Ids && !typed.is_empty() {
        for t in d.retail_told(r, &edits)? {
            let Some(over) = typed.get(&t.id) else { continue };
            let words = over_words(&t.words, Some(over));
            if let Some(said) = say.words(&|language| words[language as usize].clone(), &|| t.name.clone()) {
                edits.texts.insert(t.id, said);
            }
        }
    }
    Ok(edits)
}

impl UiScreens {
    /// The words typed over the tables of the map `tag` is in.
    pub(super) fn typed_in(&mut self, tag: &str) -> Typed {
        let map = self.map_of(tag);
        self.typed.iter().filter(|((of, _), _)| *of == map).map(|((_, id), words)| (*id, words.clone())).collect()
    }

    /// `job` on the pieces of the screen shown, the lines of the game's own
    /// texts broken, and on what they are drawn from. Nothing while it is
    /// read.
    fn apart<T>(&mut self, what: &'static str, job: impl FnOnce(&View, &From<'_>) -> T) -> Option<T> {
        let retail = matches!(self.pick, Some(Pick::Retail { .. }));
        let view = self.edit_view()?.clone();
        let read = self.drawn((what, 0), |s| {
            Ok(match s.shown_disc() {
                Some(d) if retail => job(&d.broken(&view), &From::Disc(d)),
                Some(d) => job(&view, &From::Disc(d)),
                None => job(&view, &From::Synthetic),
            })
        });
        read?.ok()
    }

    /// The box of what each piece of the screen shown really draws, by its
    /// id, in pixels.
    pub fn inks(&mut self) -> Option<BTreeMap<String, [f32; 4]>> {
        self.apart("what the pieces of a screen draw", |view, from| inspect::inks(view, from.source()))
    }

    /// The pieces `keep` of the screen shown, on nothing.
    pub fn layer(&mut self, keep: &BTreeSet<&str>) -> Option<Canvas> {
        self.apart("a layer of a screen", |view, from| inspect::layer(view, from.source(), &|w| keep.contains(w.id.as_str())))
    }

    /// The words of `w`, a piece of the screen shown, over as many lines as
    /// they take at its width.
    pub fn broken_over(&mut self, w: &Widget) -> Option<String> {
        let Kind::Text { text, font, caption_scale, .. } = &w.kind else { return None };
        let text = text.replace('\n', " ");
        let room = (w.rect().width() as f32 / caption_scale.unwrap_or(1.0)).ceil() as i32;
        self.apart("a text of a screen", |_, from| spec::wrap(&text, room, &|t| from.source().width(*font, t)).join("\n"))
    }

    /// What the checks find of the screen shown in the words of `say`,
    /// without drawing it so. Nothing while it is read.
    pub fn checks_in(&mut self, say: Say) -> Option<Vec<Check>> {
        let read = match self.pick.clone()? {
            Pick::Native { state, .. } => {
                let docs = self.shown_docs();
                self.drawn(("a screen in other words", 0), |s| {
                    edit::ours::with_docs(&docs, || {
                        let spec = s.scoped_spec().context("no page")?;
                        let from = s.disc().map_or(From::Synthetic, From::Disc);
                        let (_, report) = ours(&from, &spec, &state, say)?;
                        Ok(report.findings.iter().map(of_found).collect())
                    })
                })
            }
            Pick::Retail { tag, sample } => {
                let (edits, typed, shown) = (self.edit.retail_edits(&tag), self.typed_in(&tag), self.say);
                self.drawn(("a menu in other words", 0), |s| {
                    let d = s.disc_of(&tag).context("retail screens need the disc")?;
                    let r = edit::retail_pick(&tag, sample.as_deref());
                    d.set_say(say);
                    let found = over_typed(d, &r, &edits, &typed, say).and_then(|edits| {
                        retail_checks(d, &r, &edits, &d.retail_view_edited(&r, &edits)?)
                    });
                    d.set_say(shown);
                    found
                })
            }
        };
        read?.ok()
    }
}
