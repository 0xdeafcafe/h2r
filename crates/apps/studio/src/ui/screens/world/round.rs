//! The round of a clanker's training that is watched
//! (docs/apps/studio/design/training.md, "Watching a round"), or the match
//! of a playtest (docs/apps/studio/playtest.md, "Watching a match"): where
//! in it the picture is, how fast it goes, and how the two sides, or the
//! bots, stand. The picture has the bots as its film has them
//! (`play::bodies`), or marks them (`viewport::round_marks`). A match that is
//! still played is followed at its newest, and goes at the pace picked here.

use dear_imgui_rs::{Key, Ui};

use crate::app::shell::LinkPage;
use crate::app::training::watch::{Op, SPEEDS, Watching};
use crate::app::training::{TrainingAction, View, act};
use crate::app::{Action, frame::plural};
use crate::play::apart::PACES;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, Slider};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::bar;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

pub(super) const ID: &str = "round";
pub(super) const TALL: f32 = size::PANE_TITLE + size::PANE_TOOLS + size::FIELD + space::GROUP + 2.0 * size::ROW;

const SPEED_W: f32 = size::VALUE_ROW_INLINE + space::FIELD;
/// The list of paces a match that is still played can go at.
const PACE_W: f32 = size::FACT_LABEL[1] + space::WORD;

fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A team's colour in words, as `theme::team_color` has it.
fn team(n: u8) -> &'static str {
    ["red", "blue", "green", "yellow", "purple", "pink", "cyan", "brown"].get(usize::from(n)).copied().unwrap_or("")
}

/// What the pane's keys ask.
fn keys(ui: &Ui, w: &Watching) -> Option<Op> {
    let hit = |key| ui.is_key_pressed(key);
    if hit(Key::Space) {
        return Some(Op::Play(!w.playing));
    }
    if hit(Key::Comma) || hit(Key::Period) {
        return Some(Op::Kill { next: hit(Key::Period) });
    }
    if hit(Key::Escape) {
        return Some(Op::Close);
    }
    if w.live && hit(Key::End) {
        return Some(Op::Newest);
    }
    let by = i8::from(hit(Key::RightArrow)) - i8::from(hit(Key::LeftArrow));
    (by != 0).then(|| Op::To(w.at + f32::from(by) * 5.0))
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut pane = Dock::new(ui, Area::here(ui, cx.room));
    let Some(round) = cx.app.training_round() else { return };
    let mut op = (cx.focused && free(ui)).then(|| keys(ui, round)).flatten();
    let mut back = false;
    let played = round.run.is_some();
    let title = if round.live && round.long == 0.0 {
        format!("{}, waiting for it to begin", round.title())
    } else {
        format!("{}, {} of {}{}", round.title(), clock(round.at), clock(round.long), if round.live { " so far" } else { "" })
    };
    let game = cx.app.training.line.as_ref().map(|line| line.said());
    let (list_w, mut pace) = (if round.live { PACE_W } else { SPEED_W }, None);
    pane.top(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), list_w + 2.0 * size::TOOL, |end| match end {
        bar::End::Left => {
            let (icon, name, does) = if round.playing { (Icon::Pause, "Pause", "Holds it where it is") } else { (Icon::Play, "Play", "Lets it go on") };
            if Tool::new("round-play", icon, name, does).key(Bound::Own("Space")).show(ui) {
                op = Some(Op::Play(!round.playing));
            }
            bar::next(ui);
            if Tool::new("round-before", Icon::ToStart, "Kill before", "Goes to a second before the last kill").key(Bound::Own(",")).show(ui) {
                crate::ui::kit::touch::acted("to_the_start");
                op = Some(Op::Kill { next: false });
            }
            bar::next(ui);
            if Tool::new("round-after", Icon::ToEnd, "Next kill", "Goes to a second before the next kill").key(Bound::Own(".")).show(ui) {
                op = Some(Op::Kill { next: true });
            }
            if round.live {
                bar::next(ui);
                if Tool::new("round-newest", Icon::Record, "Newest", "Goes to the end of what is there, and stays with it").key(Bound::Own("End")).show(ui) {
                    op = Some(Op::Newest);
                }
            }
            bar::gap(ui);
            bar::said(ui, &title);
        }
        bar::End::Right => {
            if round.live {
                let names = PACES.map(|(_, name)| name);
                let on = game.as_ref().and_then(|g| PACES.iter().position(|(id, _)| Some(*id) == g.pace.as_deref())).unwrap_or(PACES.len() - 1);
                let tip = Tip::new("Pace", "The most the match itself may go at. It is the same match at any pace");
                if let Some(n) = Combo::new("round-pace", tip, names[on], PACE_W).bar().choose(ui, &names, on) {
                    pace = Some(PACES[n].0);
                }
            }
            let words = SPEEDS.map(|s| format!("{s}x"));
            let words = words.each_ref().map(String::as_str);
            let on = SPEEDS.iter().position(|s| *s == round.speed).unwrap_or(1);
            if !round.live
                && let Some(n) = Combo::new("round-speed", Tip::new("Speed", "How fast it goes by"), words[on], SPEED_W).bar().choose(ui, &words, on)
            {
                op = Some(Op::Speed(SPEEDS[n]));
            }
            bar::next(ui);
            back = Tool::new("round-page", Icon::Graph, "Back to the run", "Opens Bots and training. This stays here").show(ui);
            bar::next(ui);
            if Tool::new("round-close", Icon::Close, "Done", "Puts it and its marks away").key(Bound::Own("Escape")).show(ui) {
                op = Some(Op::Close);
            }
        }
    }));
    pane.top(size::FIELD + space::GROUP, |line| {
        let pad = Pad { bottom: space::GROUP, ..Pad::sides(space::EDGE, 0.0) };
        if let Some(at) = line.pad(pad).draw(ui, |slider| seek(ui, round, slider.width())).flatten() {
            op = Some(Op::To(at));
        }
    });
    let marked = match (&cx.app.training.reel, played) {
        (Some(reel), _) => reel.why(),
        (None, true) => Some("It left no film, so its bots are marks. Films in Setup says which matches leave one".to_owned()),
        (None, false) => None,
    };
    let refused = game.and_then(|g| g.refused);
    pane.rest().scroll(ui, "##round-sides", |col| {
        for why in refused.iter().chain(&marked) {
            col.put(|_| words_in(ui, why));
        }
        col.put(|_| standings(ui, round, played));
    });
    if let Some(op) = op {
        cx.actions.push(act(TrainingAction::Watched(op)));
    }
    if let Some(pace) = pace
        && let Err(why) = cx.app.match_pace(pace)
    {
        cx.app.error(why);
    }
    if back {
        cx.app.training.view = if played { View::Playtest } else { View::Train };
        cx.actions.push(Action::Go(crate::app::shell::Dest::Key(LinkPage::Training.key().into())));
    }
}

fn seek(ui: &Ui, round: &Watching, width: f32) -> Option<f32> {
    let mut at = round.at;
    let slider = Slider {
        id: "round-at",
        tip: Tip::new("Where it is at", "Seconds since it began").key(Bound::Own("Left, Right")),
        width,
        ends: [0.0, round.long.max(1.0)],
        decimals: 0,
        unit: " s",
        usual: 0.0,
        off: None,
    };
    slider.show(ui, &mut at).then_some(at)
}

fn standings(ui: &Ui, round: &Watching, played: bool) {
    if played {
        for t in &round.tracks {
            let (kills, deaths) = round.tally(t);
            let id = format!("round-bot-{}", t.player);
            let note = format!("{}, {}", plural(kills, "kill", "kills"), plural(deaths, "death", "deaths"));
            Row::new(&id, &t.name).list().of(team(t.team)).icon(Icon::Bot).note(&note).does("It has this colour in the World").says(ui);
        }
        return;
    }
    let (mine, theirs) = round.score();
    for (id, name, learner, kills) in [("round-learner", "The one that learns", true, mine), ("round-rival", "Its rival", false, theirs)] {
        let side = |t: &&crate::app::training::watch::Track| t.learner == learner;
        let team = round.tracks.iter().find(side).map_or("", |t| team(t.team));
        let bots = plural(round.tracks.iter().filter(side).count(), "bot", "bots");
        let does = if learner { "Its bots have a ring at their feet" } else { "Its bots have no ring" };
        Row::new(id, name).list().of(team).icon(Icon::Bot).note(&format!("{bots}, {}", plural(kills, "kill", "kills"))).does(does).show(ui);
    }
}
