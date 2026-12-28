//! What the model can play, in the Clips pane: the clips of its graph and
//! of those it inherits from, the one the picture plays, and one laid over
//! it. What plays is the app's (`app::model_view`), as `anim.play` has it.

use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;

use super::Facts;
use super::parts::{short, words_in};
use crate::app::anim::player::Entry;
use crate::app::anim::{HZ, Transport};
use crate::app::art_reads::is_reading;
use crate::app::frame;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Combo, Number, Slider, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Clips {
    typed: String,
}

/// A row of the list.
enum Line<'a> {
    Rest,
    Group(String),
    Clip(&'a Entry),
}

/// Who plays it and with what.
fn whose(e: &Entry) -> (&str, &str) {
    let (who, with, _) = e.groups();
    (who, with)
}

/// The clips with the words typed, under who plays them and with what.
fn lines<'a>(clips: &'a [Entry], typed: &str) -> Vec<Line<'a>> {
    let typed = typed.trim().to_lowercase();
    let mut found: Vec<&Entry> = clips.iter().filter(|e| e.name.to_lowercase().contains(&typed)).collect();
    found.sort_by(|a, b| whose(a).cmp(&whose(b)));
    let mut out = if typed.is_empty() { vec![Line::Rest] } else { Vec::new() };
    let mut last = None;
    for e in found {
        let (who, with) = whose(e);
        if last != Some((who, with)) {
            last = Some((who, with));
            let words = [who, with].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", ");
            if !words.is_empty() {
                out.push(Line::Group(words));
            }
        }
        out.push(Line::Clip(e));
    }
    out
}

/// What a clip says at its right.
fn about(e: &Entry) -> String {
    let mut words = frame::plural(e.frames, "frame", "frames");
    if e.kind == "overlay" {
        words.push_str(", goes over another");
    }
    if e.inherited {
        words = format!("{words}, from {}", short(&e.graph_name));
    }
    words
}

impl Clips {
    /// Moves the clip that plays on, once a frame.
    pub(super) fn advance(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let state = &cx.app.model_view.state;
        if !state.transport.playing {
            return;
        }
        let Some(name) = state.animation.clone() else { return };
        let frames = cx.app.model_clip_frames(tag, &name).unwrap_or(1).max(1);
        cx.app.model_view.state.transport.advance(cx.ui.io().delta_time(), frames);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        let room = cx.room;
        let clips = match cx.app.model_view_animations(f.tag) {
            Ok(clips) if !clips.is_empty() => clips,
            Ok(_) => {
                let (words, hint) = match f.setup.target.graph {
                    Some(_) => ("Its graph has no clips", "Bring some from another thing, in Bring clips"),
                    None => ("It plays nothing", "Its model names no graph of clips"),
                };
                feedback::empty(ui, "model-clips-none", Icon::Film, words, hint, None, room);
                return;
            }
            Err(why) if is_reading(&why) => {
                feedback::empty(ui, "model-clips-reading", Icon::Film, "Reading its clips", "They come off your disc", None, room);
                return;
            }
            Err(why) => {
                feedback::empty(ui, "model-clips-bad", Icon::Warning, "Its clips could not be read", &why, None, room);
                return;
            }
        };
        let mut pane = Dock::new(ui, Area::here(ui, room));
        pane.top(size::PANE_TOOLS, |area| self.player(cx, &clips, area));
        pane.gap(space::ICON).top(size::SEARCH, |bar| {
            search(ui, "model-clip-find", Tip::new("Search the clips", "Shows only the clips with these words"), "Search the clips", &mut self.typed, bar.width());
        });
        let notes = cx.app.model_view_chain_notes(f.tag);
        let foot = (!notes.is_empty()).then(|| pane.gap(0.0).cut(Edge::Bottom, Len::Is(size::WAVE_TRACK)));
        let lines = lines(&clips, &self.typed);
        let list = pane.rest();
        list.scroll(ui, "##model-clips", |column| {
            column.put(|width| {
                if lines.is_empty() {
                    feedback::empty(ui, "model-clip-unfound", Icon::Search, "No clip by that name", "Search for part of its name", None, [width, list.height()]);
                    return;
                }
                let rows = ListClipper::new(lines.len()).items_height(size::ROW).begin(ui);
                for line in rows.iter().filter_map(|n| lines.get(n)) {
                    self.line(cx, line);
                }
            });
        });
        if let Some(foot) = foot {
            foot.scroll(ui, "##model-clip-notes", |column| {
                column.put(|_| words_in(ui, &notes.join(". ")));
            });
        }
    }

    fn line(&mut self, cx: &mut Cx<'_, '_>, line: &Line<'_>) {
        let ui = cx.ui;
        let state = &mut cx.app.model_view.state;
        match line {
            Line::Group(words) => row::group(ui, words),
            Line::Rest => {
                let on = state.animation.is_none();
                if Row::new("model-clip-rest", "At rest").icon(Icon::Bone).list().selected(on, cx.focused).does("Plays nothing: it stands as it was made").show(ui).clicked {
                    state.animation = None;
                    state.overlay = None;
                    state.transport = Transport { looping: state.transport.looping, speed: state.transport.speed, ..Transport::default() };
                }
            }
            Line::Clip(e) => {
                let (_, _, name) = e.groups();
                let on = state.animation.as_deref() == Some(e.name.as_str());
                let over = state.overlay.as_ref().is_some_and(|(n, _)| *n == e.name);
                let (id, note) = (format!("model-clip-{}", e.name), about(e));
                let row = Row::new(&id, name).icon(Icon::Film).note(&note).list().selected(on, cx.focused).does("A press shows it, a double click plays it");
                let row = match e.kind {
                    "overlay" if over => row.trail(Icon::Close, "Take it off", "The clip that plays goes on without it"),
                    "overlay" if state.animation.is_some() && !on => row.trail_on_hover(Icon::Add, "Lay it over", "Plays it on top of the clip in the picture"),
                    _ => row,
                };
                let hit = row.show(ui);
                if hit.trail {
                    state.overlay = (!over).then(|| (e.name.clone(), 1.0));
                } else if hit.clicked && !on {
                    state.animation = Some(e.name.clone());
                    state.transport.frame = 0.0;
                }
                if hit.opened {
                    state.transport.frame = 0.0;
                    state.transport.playing = true;
                }
            }
        }
    }

    /// Play, stop, a frame on or back, and where in it the picture is.
    fn player(&mut self, cx: &mut Cx<'_, '_>, clips: &[Entry], area: Area) {
        let ui = cx.ui;
        let state = &mut cx.app.model_view.state;
        let frames = state.animation.as_ref().and_then(|n| clips.iter().find(|e| e.name == *n)).map(|e| e.frames.max(1));
        let off = frames.is_none().then_some("Pick a clip first");
        let frames = frames.unwrap_or(1);
        let mut bar = Dock::new(ui, area);
        let seek = bar.cut(Edge::Right, Len::Part { share: 0.5, least: 0.0, most: size::FORM_W });
        let transport = &mut state.transport;
        bar.fill(|tools| {
            bar::pane_bar(ui, "model-clip-tools", tools.width(), 0.0, |end, _| {
                if end != End::Left {
                    return;
                }
                let t = &mut *transport;
                let (icon, name, does) = if t.playing { (Icon::Pause, "Pause", "Holds the clip where it is") } else { (Icon::Play, "Play", "Plays the clip in the picture") };
                if Tool::new("model-clip-play", icon, name, does).off(off).show(ui) {
                    t.toggle(frames);
                }
                bar::next(ui);
                if Tool::new("model-clip-stop", Icon::Stop, "Stop", "Goes back to the first frame").off(off).show(ui) {
                    t.scrub(0.0, frames);
                }
                for (id, icon, name, by) in [("model-clip-back", Icon::Back, "A frame back", -1), ("model-clip-on", Icon::Forward, "A frame on", 1)] {
                    bar::next(ui);
                    if Tool::new(id, icon, name, "Moves one frame and holds there").off(off).show(ui) {
                        t.step(by, frames);
                    }
                }
                bar::gap(ui);
                if Tool::new("model-clip-loop", Icon::Repeat, "Again and again", "Starts over when it ends").switch(t.looping).show(ui) {
                    t.looping = !t.looping;
                }
                bar::next(ui);
                if Tool::new("model-clip-travel", Icon::Path, "Travel", "Lets the clip carry it along. Off, it plays on the spot").switch(state.root_motion).show(ui) {
                    state.root_motion = !state.root_motion;
                }
                bar::gap(ui);
                let speeds = Transport::SPEEDS.map(|s| format!("{s}x"));
                let names: Vec<&str> = speeds.iter().map(String::as_str).collect();
                let on = Transport::SPEEDS.iter().position(|s| *s == t.speed).unwrap_or(names.len());
                let shown = names.get(on).copied().unwrap_or("Other");
                let tip = Tip::new("Speed", "How fast it plays, next to the game");
                if let Some(n) = Combo::new("model-clip-speed", tip, shown, size::VALUE_ROW_INLINE).bar().choose(ui, &names, on) {
                    t.speed = Transport::SPEEDS[n];
                }
                if let Some((name, weight)) = &mut state.overlay {
                    bar::gap(ui);
                    bar::word(ui, name.rsplit(':').next().unwrap_or(name));
                    let tip = Tip::new("How much", "How much of the clip laid over it shows");
                    let mut share = *weight * 100.0;
                    let number = Number::new("model-clip-weight", tip, size::VALUE_ROW_INLINE).step(0.5, 0).unit("%").ends([0.0, 100.0]);
                    if bar::centred(ui, size::FIELD, || number.show(ui, &mut share)) {
                        *weight = (share / 100.0).clamp(0.0, 1.0);
                    }
                }
            });
        });
        let field = seek.pad(Pad::sides(space::EDGE, 0.0));
        field.stick(Stick::Right, [field.width(), size::FIELD]).draw(ui, |field| {
            head(ui, transport, frames, off, field.width());
        });
    }
}

/// Where in the clip the picture is, over the room that is left.
fn head(ui: &Ui, t: &mut Transport, frames: usize, off: Option<&str>, width: f32) {
    let last = frames.saturating_sub(1).max(1) as f32;
    let (unit, does) = (format!(" of {last}"), format!("{:.2} seconds in. Drag it to look at another", t.frame / HZ));
    let slider = Slider { id: "model-clip-head", tip: Tip::new("Frame", &does), width, ends: [0.0, last], decimals: 0, unit: &unit, usual: 0.0, off };
    let mut at = t.frame;
    if slider.show(ui, &mut at) {
        t.scrub(at.round(), frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::anim::player::Clip;

    fn clip(name: &str, kind: &'static str, inherited: bool) -> Entry {
        Entry { name: name.into(), clip: Clip::Doc(1), graph: TagId(1), graph_name: r"objects\characters\elite".into(), kind, frames: 12, inherited }
    }

    fn words(lines: &[Line<'_>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Rest => "-".into(),
                Line::Group(words) => format!("[{words}]"),
                Line::Clip(e) => e.name.clone(),
            })
            .collect()
    }

    #[test]
    fn clips_stand_under_who_plays_them_and_with_what() {
        let clips = [clip("combat:rifle:idle", "base", false), clip("crouch:pistol:idle", "base", false), clip("combat:rifle:fire", "overlay", false), clip("wave", "base", false)];
        assert_eq!(
            words(&lines(&clips, "")),
            ["-", "wave", "[combat, rifle]", "combat:rifle:idle", "combat:rifle:fire", "[crouch, pistol]", "crouch:pistol:idle"]
        );
        // A search leaves out the pose at rest and the groups with nothing.
        assert_eq!(words(&lines(&clips, " Fire ")), ["[combat, rifle]", "combat:rifle:fire"]);
        assert!(lines(&clips, "swim").is_empty());
    }

    #[test]
    fn a_clip_says_how_long_it_is_and_whose() {
        assert_eq!(about(&clip("a", "base", false)), "12 frames");
        assert_eq!(about(&clip("a", "overlay", true)), "12 frames, goes over another, from elite");
    }
}
