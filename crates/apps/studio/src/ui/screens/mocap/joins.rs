//! How the clip joins the game's: what he does before it and after it, with
//! yours between them, and how long each goes over into the next.

use dear_imgui_rs::Ui;
use mocap::{FPS, Joins as Limits};

use super::{go, toggle};
use crate::app::App;
use crate::app::mocap::put::{Joining, Side, set_words};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::Cx;

const FRAME: f32 = 1.0 / FPS as f32;
const SIDE_W: f32 = 132.0;
/// Yours: the number of its bar.
const YOURS: u32 = 1;
const BEFORE: u32 = 2;
const BLEND: &str = "Drag a white line to blend for longer";

pub(super) struct Joins {
    span: Span,
    held: bool,
}

impl Default for Joins {
    fn default() -> Self {
        Self { span: Span::editor_ruler(size::LEFT.0).tall_rows(), held: false }
    }
}

/// What he can come from and go to: how he stands, and each clip that is
/// asked for by name in the same place. The first is the stance's own.
fn around(app: &mut App) -> Vec<(String, Option<String>)> {
    let mut all = vec![("How he stands".to_owned(), None)];
    let Ok(graph) = app.mocap_graph() else { return all };
    let place = app.mocap_place().map(|(set, _)| set);
    let mode = place.as_ref().map_or("combat", |s| s.mode.as_str()).to_owned();
    let class = place.as_ref().map_or("unarmed", |s| s.class.as_str()).to_owned();
    for (set, _, kind) in graph.sets().into_iter().filter(|(s, ..)| s.mode == mode && s.class == class) {
        for action in &kind.actions {
            // What he does by himself, not what is done to him or the weapon.
            let by_himself = ["idle", "move", "turn", "crouch", "run", "walk"].iter().any(|w| action.name.starts_with(w));
            let Some(name) = graph.clip_name(action.clip).filter(|_| by_himself) else { continue };
            if !all.iter().any(|(_, clip)| clip.as_deref() == Some(name)) {
                all.push((format!("{} ({})", action.name.replace('_', " "), set_words(&set)), Some(name.to_owned())));
            }
        }
    }
    all
}

/// What a clip is asked for by, of its whole name: `combat:rifle:idle` is his
/// `idle`.
fn asked_for(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The two ends of yours that go over, as shares of its seconds.
fn fades(app: &App) -> [f32; 2] {
    let joined = app.mocap.joined();
    [joined.blend_in, joined.blend_out].map(|n| n as f32 * FRAME)
}

impl Joins {
    /// Whether a drag was under way, which is let go of now.
    pub(super) fn let_go(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::TOOLBAR, |head| {
            bar::ground(ui, head.width(), head.height());
            let wide = ui.calc_text_size(BLEND)[0].ceil() + space::EDGE + size::TOOL;
            bar::tools(ui, "mocap-joins-more", head.width(), wide, |end, _| match end {
                bar::End::Left => self.bar(ui, app),
                bar::End::Right => {
                    bar::word(ui, BLEND);
                    bar::next(ui);
                    if Tool::new("mocap-joins-fit", Icon::Fit, "Show all of it", "Puts what comes before, yours and what comes after in sight").show(ui) {
                        crate::ui::kit::touch::acted("fit");
                        self.span.fit();
                    }
                }
            });
        });
        let joining = match app.mocap_joining() {
            Ok(joining) => joining,
            Err(why) => {
                pane.fill(|area| feedback::empty(ui, "mocap-no-joins", Icon::Clock, "Nothing to join yet", &why, None, area.size()));
                return;
            }
        };
        let hits = pane.fill(|area| self.lanes(ui, app, &joining, area.size())).unwrap_or_default();
        for hit in hits {
            match hit {
                Hit::Head { at, .. } => {
                    app.mocap.put.his = false;
                    go(app, at);
                }
                Hit::Play => toggle(app),
                Hit::Faded { clip, fades, .. } => {
                    if let Some(why) = app.mocap_blend_off() {
                        app.mocap.said = Some(Err(why.to_owned()));
                        continue;
                    }
                    let [first, last] = fades.map(|s| ((s * FPS as f32).round().max(0.0) as u32).min(Limits::MOST_BLEND));
                    let now = app.mocap.joined();
                    // The end of the one before is the start of yours.
                    let (into, out) = match clip {
                        YOURS => (first, last),
                        BEFORE => (last, now.blend_out),
                        _ => (now.blend_in, first),
                    };
                    let run = Some(app.mocap.run());
                    app.mocap_joins("Blend", run, |j| (j.blend_in, j.blend_out) = (into, out));
                    self.held = true;
                }
                _ => {}
            }
        }
    }

    fn bar(&mut self, ui: &Ui, app: &mut App) {
        let long = app.mocap_long();
        if Tool::new("mocap-join-start", Icon::ToStart, "To the start", "Puts the playhead on the first frame").key(Bound::Panel("To the start of the take")).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            go(app, 0.0);
        }
        bar::next(ui);
        let (icon, name) = if app.mocap.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if Tool::new("mocap-join-play", icon, name, "Plays what comes before, yours and what comes after").key(Bound::Panel("Record, stop, or play the take")).show(ui) {
            toggle(app);
        }
        bar::next(ui);
        if Tool::new("mocap-join-end", Icon::ToEnd, "To the end", "Puts the playhead on the last frame").key(Bound::Panel("To the end of the take")).show(ui) {
            go(app, long);
        }
        bar::next(ui);
        if Tool::new("mocap-join-repeat", Icon::Repeat, "Go round", "Starts again at the end").switch(app.mocap.looping).show(ui) {
            app.mocap.looping = !app.mocap.looping;
        }
        bar::gap(ui);
        let all = around(app);
        let joined = app.mocap.joined().clone();
        for (n, (name, does, now)) in [("Before", "What he does until yours starts", joined.before), ("After", "What he does once yours is over", joined.after)].into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            bar::word(ui, name);
            let on = all.iter().position(|(_, clip)| *clip == now);
            // One that a call chose is none of these.
            let shown = on.map_or_else(|| now.clone().unwrap_or_default(), |n| all[n].0.clone());
            let words: Vec<&str> = all.iter().map(|(words, _)| words.as_str()).collect();
            if let Some(to) = Combo::new(["mocap-before", "mocap-after"][n], Tip::new(name, does), &shown, SIDE_W).bar().choose(ui, &words, on.unwrap_or(all.len())) {
                let clip = all[to].1.clone();
                app.mocap_joins(name, None, |j| if n == 0 { j.before = clip } else { j.after = clip });
                self.held = true;
            }
        }
    }

    fn lanes(&mut self, ui: &Ui, app: &App, joining: &Joining, room: [f32; 2]) -> Vec<Hit> {
        let [lead, mine, tail] = joining.parts();
        let blends = app.mocap_blend_off().is_none();
        let [into, out] = if blends { fades(app) } else { [0.0; 2] };
        let name = |side: &Result<Side, String>| side.as_ref().map(|s| s.name.clone()).unwrap_or_default();
        let wrong = |side: &Result<Side, String>| side.as_ref().err().cloned();
        let (before, after) = (name(&joining.before), name(&joining.after));
        let wrongs = [wrong(&joining.before), wrong(&joining.after)];
        let beside = Clip { does: "One of his. It is not changed", colour: ink::TITLE, ..Clip::default() };
        let tracks = [
            Track {
                id: 1,
                icon: Some(Icon::Clip),
                name: "Before",
                note: asked_for(&before),
                does: "What he does until yours starts",
                wrong: wrongs[0].as_deref(),
                clips: vec![Clip { id: BEFORE, from: 0.0, to: lead + into.min(mine), fades: Some([0.0, into.min(mine)]), name: &before, ..beside }],
                ..Track::default()
            },
            Track {
                id: 2,
                icon: Some(Icon::Record),
                name: &app.mocap.name,
                note: "yours",
                does: "Yours. A white line at an end is how long it takes to go over",
                clips: vec![Clip { id: YOURS, from: lead, to: lead + mine, name: &app.mocap.name, does: "Yours, as it is in the game", colour: ink::PERSON, fades: blends.then_some([into, out]), ..Clip::default() }],
                ..Track::default()
            },
            Track {
                id: 3,
                icon: Some(Icon::Clip),
                name: "After",
                note: asked_for(&after),
                does: "What he does once yours is over",
                wrong: wrongs[1].as_deref(),
                clips: vec![Clip { id: 3, from: lead + mine - out.min(mine), to: lead + mine + tail, fades: Some([out.min(mine), 0.0]), name: &after, ..beside }],
                ..Track::default()
            },
        ];
        if !self.span.scrubbing() {
            self.span.head = if app.mocap.put.his { 0.0 } else { app.mocap.put.head };
        }
        let timeline = Timeline {
            id: "mocap-joins",
            length: joining.long().max(FRAME),
            clock: Clock::Seconds,
            step: FRAME,
            tracks: &tracks,
            marks: &[],
            range: None,
            snap: app.mocap.snap,
            takes: None,
            off: None,
        };
        timeline.show(ui, room, &mut self.span)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_of_a_clips_name_is_what_it_is_asked_for_by() {
        assert_eq!(asked_for("combat:rifle:idle"), "idle");
        assert_eq!(asked_for("wave"), "wave");
    }
}
