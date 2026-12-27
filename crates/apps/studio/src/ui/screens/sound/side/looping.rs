//! The loop of a sound, in the pane at the right: where it goes round, where
//! its end meets its start, drawn sample by sample, and which track of a
//! looping sound it goes into.

use sound_edit::project::Loop;
use sound_edit::{Looping, Project, Target, When};

use super::{Side, said};
use crate::app::audition::SoundInfo;
use crate::app::mixes::{Edit, MixAction, Takes};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::plot::{Level as At, Plot, Point};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::end_at;
use crate::ui::screens::sound::{Held, act, ask, edit, tracks};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// How much is drawn on each side of the join, ms: about as much as a click
/// is heard in.
const NEAR_MS: f64 = 5.0;
const PLOT_H: f32 = 112.0;
/// The longest blend its field goes to, ms.
const LONGEST: f32 = 1000.0;

/// What of a looping sound is where, as the page says when no part of the
/// sound is marked.
const UNMARKED: &str = "Shift and a drag on the ruler marks the part that goes round. I and O set its ends at the playhead";

/// The longest a detail's fields let it wait, seconds.
const LONGEST_WAIT: f32 = 600.0;
/// When a detail is heard, in words.
const WHENS: [(When, &str); 3] = [(When::Always, "Always"), (When::Usual, "Not in the alternate"), (When::Alternate, "Only in the alternate")];

/// What a save does where there is no package to save into.
const DOWNLOADED: &str = "Save downloads its start, its loop and its end as WAVs. h2studio puts them in the game";

/// Plays the join, or stops it.
pub(in crate::ui::screens::sound) fn join(cx: &mut Cx<'_, '_>, id: u64) {
    let on = cx.app.mix_joining(id);
    cx.actions.push(act(if on { MixAction::Stop { stay: false } } else { MixAction::Join(id) }));
}

/// The last part of a path.
fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

impl Side {
    /// The part that goes round, when there is one or should be.
    pub(super) fn round(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held) {
        let ui = cx.ui;
        let goes = project.target.as_ref().is_some_and(|t| t.looping.is_some());
        if !(goes || project.loop_points.is_some()) || !self.band(ui, "sound-loop", "Loop", "") {
            return;
        }
        let Some(points) = project.loop_points else {
            land::say(ui, Level::Info, UNMARKED);
            return;
        };
        let rate = project.rate;
        let end = tracks::secs(project.end().max(points.to), rate);
        for (key, name, does, from) in [
            ("sound-loop-from", "Goes round from", "What is before it is the start, which plays once", true),
            ("sound-loop-to", "Up to", "What is after it is the end, which plays once when the loop is stopped", false),
        ] {
            let tip = Tip::new(name, does).key(Bound::Panel(if from { "The part that repeats starts here" } else { "The part that repeats ends here" }));
            let mut at = tracks::secs(if from { points.from } else { points.to }, rate);
            let mut changed = false;
            land::property(ui, key, tip, None, |w| changed = Number::new(key, tip, w).ends([0.0, end]).step(0.001, 3).unit("s").show(ui, &mut at));
            if changed && at.is_finite() {
                let at = tracks::frames(at, rate);
                let to = if from { Loop { from: at.min(points.to - 1), ..points } } else { Loop { to: at.max(points.from + 1), ..points } };
                cx.actions.push(edit(id, Edit::Repeat(Some(to)), Some(held.run())));
            }
        }
        let tip = Tip::new("Blend", "How long its end turns into its start, so the jump back is not heard. The longer, the softer");
        let mut blend = project.seam_ms as f32;
        let was = (blend != 0.0).then_some("None");
        let mut changed = false;
        if land::property(ui, "sound-loop-blend", tip, was, |w| changed = Number::new("sound-loop-blend", tip, w).ends([0.0, LONGEST]).step(1.0, 0).unit("ms").show(ui, &mut blend)) {
            ask(cx, id, Edit::Seam(0.0));
        } else if changed && blend.is_finite() {
            cx.actions.push(edit(id, Edit::Seam(f64::from(blend)), Some(held.run())));
        }
        self.join(cx, id);
        let on = cx.app.mix_joining(id);
        let (icon, words, does) = if on { (Icon::Stop, "Stop", "Goes back to where the playhead was") } else { (Icon::Repeat, "Hear the join", "The end of the loop into its start, over and over") };
        let mut hit = false;
        land::acts(ui, |w| hit = Button::new("sound-loop-hear", words, does).icon(icon).key(Bound::Panel("Hear the loop join, or stop")).width(w).show(ui));
        if hit {
            join(cx, id);
        }
    }

    /// The end of the loop beside its start, as they are saved, and whether
    /// the jump is heard.
    fn join(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Some(parts) = cx.app.mixes.get_mut(id).ok().and_then(|m| m.parts()) else {
            land::say(ui, Level::Info, "Working out how it joins");
            return;
        };
        let join = parts.join(NEAR_MS);
        let first = join.samples.len() / 2;
        let ms = |n: usize| (n as f32 - first as f32) * 1000.0 / parts.body.rate as f32;
        let points: Vec<Point> = join.samples.iter().enumerate().map(|(n, &y)| Point { x: ms(n), y, within: None, marked: n == first }).collect();
        let loudest = join.samples.iter().fold(0.01f32, |a, s| a.max(s.abs()));
        let plot = Plot {
            id: "sound-loop-join",
            name: "The join",
            does: "The last of the loop and then the first of it, sample by sample. The gold dot is where it goes back",
            points: &points,
            others: &[],
            level: Some(At { at: 0.0, name: "" }),
            ends: Some([-loudest, loudest]),
            value: &|v| format!("{v:.2}"),
            said: &|n| join.samples.get(n).map(|s| format!("{:+.2} ms: {s:.3}", ms(n))).unwrap_or_default(),
            feet: ["The end", "The start"],
        };
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::ICON;
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON]);
        if let Some(n) = plot.show(ui, [w.max(1.0), PLOT_H], self.near.filter(|n| *n < points.len())).picked {
            self.near = Some(n);
        }
        end_at(ui, [x, y + PLOT_H + 2.0 * space::ICON]);
        if join.clicks() {
            land::say(ui, Level::Warning, "It clicks where it goes back. A longer blend hides that, or an end where the sound is as it is at its start");
        } else {
            land::say(ui, Level::Info, "It goes back without a click");
        }
    }

    /// Whether a new sound is one that goes round, once a part of it is
    /// marked or it is one.
    pub(super) fn repeats(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project) {
        let was = project.target.clone();
        let mut on = was.as_ref().is_some_and(|t| t.looping.is_some());
        if !on && project.loop_points.is_none() {
            return;
        }
        let tip = Tip::new("Loops", "The game plays what is before the loop once, the loop until it is stopped, and then what is after it");
        if super::check(cx.ui, "sound-into-loops", tip, "It goes round", &mut on) {
            let new = || cx.app.mixes.get(id).map(|m| Target::new(&m.new_path())).unwrap_or_default();
            // Its takes were the other kind's.
            let to = Target { looping: on.then(Looping::default), permutation: 0, range: 0, every: None, when: None, ..was.unwrap_or_else(new) };
            ask(cx, id, Edit::Target(Some(to)));
        }
    }

    /// Which part of a looping sound `now` says, one of the level's or of the
    /// package's own.
    pub(super) fn goes_round(&mut self, cx: &mut Cx<'_, '_>, id: u64, now: &Target, own: Option<&SoundInfo>, held: &mut Held) {
        let ui = cx.ui;
        let Some(into) = now.looping else { return };
        let level = cx.app.has_loop(&now.tag);
        let takes = cx.app.mix_takes(id);
        let on = takes.places.iter().position(|p| p.0 == into);
        if takes.places.is_empty() {
            let words = if cfg!(feature = "native") { "Save makes a new looping sound of it, with a sound for its start, its loop and its end" } else { DOWNLOADED };
            land::say(ui, Level::Info, words);
        } else {
            let mut words: Vec<&str> = takes.places.iter().map(|p| p.1.as_str()).collect();
            // It is asked for what it has not.
            words.extend(on.is_none().then_some("None it has"));
            let tip = Tip::new("Part", "A looping sound plays all its tracks at once, three at most. The alternate is what a script of the level turns it to, and what is heard now and then is of no track");
            let at = on.unwrap_or(words.len() - 1);
            if let Some((looping, _)) = land::one_of(ui, "sound-into-round", tip, &words, at).and_then(|n| takes.places.get(n)) {
                ask(cx, id, Edit::Target(Some(Target { looping: Some(*looping), permutation: 0, every: None, when: None, ..now.clone() })));
            }
        }
        if on.is_none() && level {
            // It says why.
            let why = cx.app.loop_round(now).err().unwrap_or_else(|| "the package has taken it out of the looping sound".to_owned());
            land::say(ui, Level::Warning, &sentence(&why));
            return;
        }
        if !super::take(cx, id, now, own) && on.is_some() {
            land::say(ui, Level::Info, "Saved as a part the looping sound does not have yet");
        }
        let round = cx.app.loop_round(now).ok().filter(|_| into.goes_round());
        if let Some(round) = round {
            let doc = cx.app.shown_tags();
            let names = round.pieces.map(|p| p.and_then(|t| doc.tag(t)).map_or_else(|| "A new sound".to_owned(), |t| leaf(&t.name).to_owned()));
            for (shown, (key, words, does)) in names.iter().zip([
                ("sound-into-start", "Start is", "The sound that what is before the loop is saved over"),
                ("sound-into-loop", "Loop is", "The sound that the loop is saved over"),
                ("sound-into-end", "End is", "The sound that what is after the loop is saved over"),
            ]) {
                said(ui, key, Tip::new(words, does), shown);
            }
            if cfg!(not(feature = "native")) {
                land::say(ui, Level::Info, DOWNLOADED);
            }
        }
        if into.detail.is_some() && cfg!(feature = "native") {
            detail(cx, id, now, &takes, held);
        }
        if takes.part {
            let mut hit = false;
            let (words, does) = match into {
                Looping { detail: None, way_out: false, alternate: false, .. } => (
                    "Take this track out",
                    "The looping sound no longer plays it, nor its alternate, and the tracks after it move up. The tracks here stay open, and go nowhere",
                ),
                Looping { detail: None, way_out: false, .. } => (
                    "Take the alternate out",
                    "The looping sound no longer has it, nor the way out of it. The tracks here stay open, and go nowhere",
                ),
                _ => ("Take it out", "The looping sound no longer plays it. The tracks here stay open, and go nowhere"),
            };
            land::acts(ui, |w| hit = Button::new("sound-into-remove", words, does).width(w).show(ui));
            if hit {
                cx.actions.push(act(MixAction::LoopOut(id)));
            }
        }
        // The parts of a track of the level's keep what they are heard as.
        if !level || !into.goes_round() {
            self.kind(cx, id, now, own, held);
        }
    }
}

/// How often a detail is heard, and when.
fn detail(cx: &mut Cx<'_, '_>, id: u64, now: &Target, takes: &Takes, held: &mut Held) {
    let ui = cx.ui;
    let to = |target: Target| Edit::Target(Some(target));
    let every = now.every.unwrap_or(takes.every);
    let was = now.every.is_some().then_some("As it is");
    for (i, key, name, does) in [
        (0, "sound-into-soonest", "Once in", "The shortest it waits before it is heard, again and again"),
        (1, "sound-into-latest", "And up to", "The longest it waits"),
    ] {
        let tip = Tip::new(name, does);
        let mut shown = every[i] as f32;
        let mut changed = false;
        let back = land::property(ui, key, tip, was, |w| changed = Number::new(key, tip, w).ends([0.0, LONGEST_WAIT]).step(0.1, 1).unit("s").show(ui, &mut shown));
        if back {
            ask(cx, id, to(Target { every: None, ..now.clone() }));
        } else if changed && shown.is_finite() {
            // The other end goes with one that passes it.
            let at = f64::from(shown).max(if i == 1 { 0.1 } else { 0.0 });
            let every = if i == 0 { [at, every[1].max(at).max(0.1)] } else { [every[0].min(at), at] };
            cx.actions.push(edit(id, to(Target { every: Some(every), ..now.clone() }), Some(held.run())));
        }
    }
    let on = WHENS.iter().position(|w| w.0 == now.when.unwrap_or(takes.when)).unwrap_or(0);
    let tip = Tip::new("Heard", "Always, or only while the looping sound is one of the two ways a script turns it to");
    if let Some(n) = land::one_of(ui, "sound-into-when", tip, &WHENS.map(|w| w.1), on) {
        ask(cx, id, to(Target { when: Some(WHENS[n].0), ..now.clone() }));
    }
}

/// `why` with a capital.
fn sentence(why: &str) -> String {
    let mut chars = why.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
