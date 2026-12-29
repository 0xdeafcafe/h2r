//! The bar over the tracks, the menu on them, and the small panel a change
//! that needs a number asks for it in. The change is heard and seen as the
//! number moves, and is one step of Undo when the panel closes.

use sound_edit::Project;
use sound_edit::fx::Effect;
use sound_edit::envelope::Shape;
use sound_edit::project::{Change, Loop, On, Ripple};

use super::{EVEN, Held, RECORD, SPECTROGRAM, act, ask, edit, heard, import, line, look, needs, on, picked, remove, repeat, tracks};
use crate::app::mixes::{ClipSet, Edit, EffectOp, LineOp, Lines, MixAction, PlaySpeed, SoundPage, TrackSet, Whose};
use crate::theme;
use crate::ui::kit::layout::{self, Len};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::Item;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, touch};
use crate::ui::shell::Cx;

const CHANGES: &str = "##sound-changes";
const ASKED: &str = "##sound-asked";
const LINES: &str = "##sound-lines-menu";
/// The panel a number is asked for in.
const ASKED_W: f32 = size::LEFT.0;

/// A change that asks for a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Volume,
    Even,
    Pitch,
    Length,
}

/// One of them as it is asked for.
struct Asked {
    what: Ask,
    value: f32,
    /// What it is on, and its step.
    on: On,
    run: u64,
    /// The panel is not open yet.
    opening: bool,
}

impl Ask {
    const ALL: [Ask; 4] = [Ask::Volume, Ask::Even, Ask::Pitch, Ask::Length];

    const fn words(self) -> (&'static str, &'static str, &'static str, Icon) {
        match self {
            Ask::Volume => ("sound-volume", "Louder or quieter", "Turns it up or down by so many dB", Icon::Sound),
            Ask::Even => ("sound-even", "Even out", "Brings the loudest point of each clip to a level", Icon::Flatten),
            Ask::Pitch => ("sound-pitch", "Pitch", "Higher or lower, and as long as it was", Icon::Curve),
            Ask::Length => ("sound-length", "Longer or shorter", "Stretches it, and leaves the pitch as it was", Icon::Scale),
        }
    }

    /// What its number starts at, its least and most, its places and unit.
    const fn number(self) -> (f32, [f32; 2], usize, &'static str) {
        match self {
            Ask::Volume => (0.0, [-36.0, 24.0], 1, "dB"),
            Ask::Even => (EVEN as f32, [-36.0, 0.0], 1, "dB"),
            Ask::Pitch => (0.0, [-24.0, 24.0], 1, "semitones"),
            Ask::Length => (100.0, [25.0, 400.0], 0, "%"),
        }
    }

    const fn key(self) -> Bound {
        match self {
            Ask::Volume => Bound::Panel("One dB louder"),
            Ask::Even => Bound::Panel("Even out"),
            Ask::Pitch | Ask::Length => Bound::None,
        }
    }

    fn change(self, value: f32) -> Change {
        let value = f64::from(value);
        match self {
            Ask::Volume => Change::Volume { db: value },
            Ask::Even => Change::Level { dbfs: value },
            Ask::Pitch => Change::Pitch { semitones: value },
            Ask::Length => Change::Stretch { percent: value },
        }
    }
}

#[derive(Default)]
pub(super) struct Tools {
    asked: Option<Asked>,
    /// One that the menu wants asked.
    want: Option<Ask>,
}

fn row<'a>(id: &'a str, words: &'a str, does: &'a str, icon: Icon) -> MenuRow<'a> {
    MenuRow::new(id, words).does(does).icon(icon)
}

/// The row that takes a whole volume line away, where there is one.
fn clear(cx: &mut Cx<'_, '_>, id: u64, project: &Project, whose: Whose) {
    let some = whose.line(project).is_some_and(|l| !l.is_empty());
    if some && row("sound-menu-line", "Take its volume line away", "All its points. It is as loud all through as before them", Icon::Curve).show(cx.ui) {
        ask(cx, id, Edit::Line(vec![(whose, LineOp::Clear)]));
    }
}

impl Tools {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held) -> (Option<SoundPage>, bool) {
        let ui = cx.ui;
        let mut destination = None;
        let add = Button::new("sound-new-track", "New track", "Add a track under the others").icon(Icon::Add).key(Bound::Panel("A new track"));
        let recording = cx.app.mix_recorder(id).is_some_and(|r| r.is_taking());
        let record = Button::new("sound-record", "Record", "Open the microphone on the Record page")
            .icon(Icon::Record).key(Bound::Panel(RECORD))
            .off(crate::app::mixes::ByHand::of(cx.studio).is_none().then_some("The microphone needs a Studio window"));
        let commands = add.natural(ui) + record.natural(ui) + bar::next_width();
        let mut begin = false;
        bar::tools(ui, "sound-edit-tools", cx.room[0], commands, |end, _| match end {
            bar::End::Left => {
                destination = pages(ui, SoundPage::Edit, recording).or(destination);
                bar::gap(ui);
                self.editing(cx, id, project, held);
            }
            bar::End::Right => {
                if bar::centred(ui, size::BUTTON, || add.show(ui)) {
                    ask(cx, id, Edit::AddTrack { name: None });
                }
                bar::next(ui);
                begin |= bar::centred(ui, size::BUTTON, || record.show(ui));
            }
        });
        (if begin { Some(SoundPage::Record) } else { destination }, begin)
    }

    fn editing(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held) {
        let ui = cx.ui;
        let (pencil, lines) = cx.app.mixes.get(id).map(|m| (m.look.pencil, m.look.lines)).unwrap_or_default();
        let nothing = (project.end() == 0).then_some("There is no sound in it yet");
        if Tool::new("sound-select", Icon::Select, "Select", "Drag over a clip to select a stretch").switch(!pencil && lines == Lines::None).show(ui) {
            look(cx.app, id, |l| {
                l.pencil = false;
                l.lines = Lines::None;
            });
        }
        bar::next(ui);
        if Tool::new("sound-split", Icon::Split, "Split", "Cut the clips in two at the playhead").key(Bound::Panel("Cut the clips at the playhead")).off(nothing).show(ui) {
            ask(cx, id, Edit::Split { clips: None, at: None });
        }
        bar::next(ui);
        if Tool::new("sound-lines", Icon::Curve, "Volume lines", "Draw how loud a clip or track is over its waveform")
            .key(Bound::Panel("Volume lines of clips, of tracks or none")).switch(lines != Lines::None && !pencil).more().off(nothing).show(ui)
        {
            menu::open_below(ui, LINES, false);
        }
        if let Some(_list) = menu::popup(ui, LINES) {
            for which in Lines::ALL {
                let (key, words, does) = line::words(which);
                if row(key, words, does, Icon::Curve).radio(lines == which).show(ui) {
                    look(cx.app, id, |l| {
                        l.lines = which;
                        l.pencil = false;
                    });
                }
            }
        }
        bar::next(ui);
        let draw_off = if pencil { None } else { super::pencil::available(cx.app, id) };
        if Tool::new("sound-draw", Icon::Pencil, "Draw samples", "Zoom to individual samples and draw the sound by hand")
            .key(Bound::Own("D")).switch(pencil).off(draw_off).show(ui)
        {
            look(cx.app, id, |l| l.pencil = !pencil);
        }
        bar::gap(ui);
        for (key, name, does, bound, off, one) in [
            ("sound-rise", "Fade in", "Rise from silence across what is picked", "Fade in", nothing, tracks::change(Change::FadeIn { shape: Shape::Linear })),
            ("sound-fall", "Fade out", "Fall to silence across what is picked", "Fade out", nothing, tracks::change(Change::FadeOut { shape: Shape::Linear })),
            ("sound-silence", "Silence", "Take it out and leave the gap", "Leave silence there", needs(picked(cx.app, id)), Edit::Remove { on: None, ripple: Ripple::Off }),
            ("sound-keep", "Keep only this", "Trim the selected tracks to the stretch", "Keep the picked stretch", cx.app.mixes.get(id).ok().and_then(|m| m.stretch.is_none().then_some("Pick a stretch first")), Edit::Keep(None)),
        ] {
            if key == "sound-keep" {
                if bar::centred(ui, size::BUTTON, || Button::new("sound-louder", "Louder", "Adjust the level and listen to it as it changes").off(nothing).show(ui)) {
                    self.want = Some(Ask::Volume);
                }
                bar::next(ui);
            }
            if bar::centred(ui, size::BUTTON, || Button::new(key, name, does).key(Bound::Panel(bound)).off(off).show(ui)) {
                ask(cx, id, one);
            }
            bar::next(ui);
        }
        let noise = super::effects::noise(cx.app, id);
        if bar::centred(ui, size::BUTTON, || Button::new("sound-noise", "Take out the noise", "Learn the noise from the selected stretch").off(noise.as_ref().err().copied()).show(ui))
            && let Ok(sample) = noise
        {
            let on = cx.app.mixes.get(id).ok().and_then(|m| m.stretch.as_ref()).and_then(|s| s.tracks.first()).copied().map_or(Whose::Mix, Whose::Track);
            ask(cx, id, Edit::Effect { on, op: EffectOp::Add { effect: Effect::NoiseRemoval { sample, reduce_db: 18.0, sensitivity_db: 6.0, smooth_bins: 3 }, at: None } });
        }
        bar::next(ui);
        let change = || Button::new("sound-change", "Change", "Volume, pitch, length and more").icon(Icon::Down).off(nothing).show(ui);
        if bar::centred(ui, size::BUTTON, change) {
            menu::open_below(ui, CHANGES, false);
        }
        self.ask(cx, id, held);
        if let Some(_list) = menu::popup(ui, CHANGES) {
            self.changes(cx, id);
        }
    }

    pub(super) fn transport(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, view: &mut tracks::View) {
        use crate::ui::kit::field::{Combo, Slider};
        let ui = cx.ui;
        let nothing = (project.end() == 0).then_some("There is no sound in it yet");
        let (repeat_on, free, speed) = cx.app.mixes.get(id).map(|m| (m.repeat, m.look.free, m.look.speed)).unwrap_or_default();
        const SPEEDS: [&str; 5] = ["0.5×", "0.75×", "1×", "1.5×", "2×"];
        let chosen = PlaySpeed::ALL.iter().position(|&s| s == speed).unwrap_or(2);
        bar::ends(ui, cx.room[0], 120.0 + 2.0 * size::TOOL + 3.0 * bar::next_width(), |end| match end {
            bar::End::Left => {
                if Tool::new("sound-first", Icon::ToStart, "To the start", "Move the playhead to the start").key(Bound::Own("Home")).off(nothing).show(ui) {
                    cx.actions.push(act(MixAction::Seek { mix: id, at: 0, heard: false }));
                }
                bar::next(ui);
                let playing = cx.app.mix_playing() == Some(id);
                let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
                if Tool::new("sound-play", icon, name, "Play the stretch or from the playhead").key(Bound::Panel("Play it, or stop")).off(nothing).show(ui) {
                    cx.actions.push(act(if playing { MixAction::Stop { stay: true } } else { MixAction::Play(id) }));
                }
                bar::next(ui);
                if Tool::new("sound-last", Icon::ToEnd, "To the end", "Move the playhead to the end").key(Bound::Own("End")).off(nothing).show(ui) {
                    cx.actions.push(act(MixAction::Seek { mix: id, at: project.end(), heard: false }));
                }
                bar::next(ui);
                if Tool::new("sound-repeat", Icon::Repeat, "Repeat", "Play the marked part, the stretch, or all of it repeatedly").switch(repeat_on).key(Bound::Panel("Repeat, or not")).off(nothing).show(ui) {
                    repeat(cx.app, id);
                }
                bar::next(ui);
                bar::word(ui, "Speed");
                bar::next(ui);
                if let Some(n) = Combo::new("sound-play-speed", Tip::new("Speed", "Play at this rate without editing the sound"), SPEEDS[chosen], 60.0).off(nothing).choose(ui, &SPEEDS, chosen)
                    && let Err(why) = cx.app.mix_speed(id, PlaySpeed::ALL[n])
                {
                    cx.app.error(why);
                }
                bar::gap(ui);
                if Tool::new("sound-snap", Icon::Snap, "Snap", "What is dragged catches on the ends of clips and the playhead").switch(!free).show(ui) {
                    look(cx.app, id, |l| l.free = !free);
                }
                bar::next(ui);
                if Tool::new("sound-effects", Icon::Curve, "Effects", "Show the effects, EQ and comparison").show(ui) {
                    cx.show_pane(super::EFFECTS);
                }
            }
            bar::End::Right => {
                let head = cx.app.mix_head(id);
                let mut fraction = view.zoom(project, head, None);
                if (Slider { id: "sound-zoom", tip: Tip::new("Zoom", "Show more or less of the timeline around the playhead"), width: 120.0, ends: [0.0, 100.0], decimals: 0, unit: "%", usual: 0.0, off: nothing }).show(ui, &mut fraction) {
                    view.zoom(project, head, Some(fraction));
                    look(cx.app, id, |l| l.pencil = false);
                }
                bar::next(ui);
                if Tool::new("sound-fit", Icon::Fit, "Fit", "Show the stretch, the picked clip or all of it").key(Bound::Panel("Fit what is picked, or all of it")).off(nothing).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    view.find(project);
                    look(cx.app, id, |l| l.pencil = false);
                }
            }
        });
    }

    /// The changes, as rows of a menu.
    fn changes(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let nothing = on(cx.app, id).is_none().then_some("There is no sound there");
        for what in Ask::ALL {
            let (key, words, does, icon) = what.words();
            if row(key, &format!("{words}..."), does, icon).key(what.key()).off(nothing).show(ui) {
                self.want = Some(what);
            }
        }
        if row("sound-reverse", "Reverse", "Plays it backwards", Icon::Back).key(Bound::Panel("Reverse")).off(nothing).show(ui) {
            ask(cx, id, tracks::change(Change::Reverse));
        }
        menu::rule(ui);
        let swept = cx.app.mixes.get(id).is_ok_and(|m| m.stretch.is_some());
        let only = (!swept).then_some("Pick a stretch of time first");
        if row("sound-keep", "Keep only this", "Takes everything else out of those tracks", Icon::Marquee).key(Bound::Panel("Keep only the stretch")).off(only).show(ui) {
            ask(cx, id, Edit::Keep(None));
        }
        if row("sound-round", "Go round this", "Marks it as the part that repeats. What is before it is the start and what is after it the end", Icon::Repeat).off(only).show(ui) {
            let part = cx.app.mixes.get(id).ok().and_then(|m| m.stretch.as_ref()).map(|s| Loop { from: s.from, to: s.to });
            ask(cx, id, Edit::Repeat(part));
        }
        if row("sound-split", "Cut in two here", "Cuts the clips at the playhead", Icon::Knife).key(Bound::Panel("Cut the clips at the playhead")).off(nothing).show(ui) {
            ask(cx, id, Edit::Split { clips: None, at: None });
        }
    }

    /// The panel that asks for a number, under the last tool.
    fn ask(&mut self, cx: &mut Cx<'_, '_>, id: u64, held: &mut Held) {
        let ui = cx.ui;
        if let Some(what) = self.want.take()
            && let Some(on) = on(cx.app, id)
        {
            let asked = Asked { what, value: what.number().0, on, run: held.fresh(), opening: true };
            // It is to a level at once. The others start at no change.
            if what == Ask::Even {
                cx.actions.push(asked.edit(id));
            }
            self.asked = Some(asked);
        }
        let Some(asked) = &mut self.asked else { return };
        let opening = std::mem::take(&mut asked.opening);
        if opening {
            menu::open_below(ui, ASKED, false);
        }
        let (key, words, does, _) = asked.what.words();
        let Some(_panel) = menu::popup(ui, ASKED) else {
            // Closed with Escape or a press beside it: what it is, it stays.
            if !opening {
                self.asked = None;
            }
            return;
        };
        let (keep, back) = layout::column_wide(ui, ASKED_W, |column| {
            column.band(size::ROW, |area| {
                let ([x, y], _) = area.corners();
                touch::text(ui, &theme::paint(), x, y, area.height(), area.width(), crate::ui::kit::tokens::TEXT, words);
            });
            column.put(|width| {
                let (_, ends, places, unit) = asked.what.number();
                let id_ = format!("{key}-by");
                if Number::new(&id_, Tip::new(words, does), width).ends(ends).step((ends[1] - ends[0]) / ASKED_W, places).unit(unit).show(ui, &mut asked.value) {
                    cx.actions.push(asked.edit(id));
                }
            });
            column.space(space::ICON);
            let mut answer = [false; 2];
            column.put(|width| {
                let buttons = [
                    Button::new("sound-asked-keep", "Keep", "Keeps it as it is heard now"),
                    Button::new("sound-asked-back", "Put back", "Leaves the sound as it was"),
                ];
                layout::across(ui, [width, size::BUTTON], &[Len::REST; 2], space::icon(), |n, cell| {
                    answer[n] = buttons[n].width(cell.width()).show(ui);
                });
            });
            (answer[0], answer[1])
        });
        if back {
            cx.actions.push(act(MixAction::PutBack { mix: id, run: asked.run }));
            // A longer stretch was a longer stretch of time too.
            if let (On::Range(sel), Ok(mix)) = (&asked.on, cx.app.mixes.get_mut(id)) {
                mix.stretch = Some(sel.clone());
            }
        }
        if keep || back {
            ui.close_current_popup();
            self.asked = None;
        }
    }

    /// The menu on the tracks, over `item` or over none, asked at `at`.
    /// `point` is whose volume point `item` is.
    pub(super) fn menu(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, item: Option<Item>, point: Option<(Whose, usize)>, at: u64) {
        let ui = cx.ui;
        if row("sound-menu-here", "Playhead here", "Puts the playhead where you pressed", Icon::Target).show(ui) {
            cx.actions.push(act(MixAction::Seek { mix: id, at, heard: false }));
        }
        if let Some(Item::Track(track)) = item {
            self.track(cx, id, project, u64::from(track));
            return;
        }
        if let Some((whose, n)) = point {
            menu::rule(ui);
            if row("sound-menu-point", "Delete the point", "The line goes straight past it", Icon::Delete).key(Bound::Panel("Delete what is picked")).show(ui) {
                ask(cx, id, Edit::Line(vec![(whose, LineOp::Remove(vec![n]))]));
            }
            clear(cx, id, project, whose);
            return;
        }
        menu::rule(ui);
        let off = needs(picked(cx.app, id));
        if row("sound-menu-cut", "Cut", "Takes it out and closes the gap", Icon::Split).key(Bound::Panel("Cut what is picked")).off(off).show(ui) {
            ask(cx, id, Edit::Cut(None));
        }
        if row("sound-menu-copy", "Copy", "For this sound or another", Icon::Copy).key(Bound::Panel("Copy what is picked")).off(off).show(ui) {
            ask(cx, id, Edit::Copy(None));
        }
        let to = crate::app::interact::PasteTo::Sound { id, at: None, track: None, ripple: Ripple::Tracks };
        let system = crate::ui::interact::system_text(ui);
        let none = cx.app.editor_paste_refusal(&to, system.as_deref());
        if row("sound-menu-paste", "Paste here", "Moves what is after it along", Icon::Paste).off(none.as_deref()).show(ui) {
            ask(cx, id, Edit::Paste { at: Some(at), track: None, ripple: Ripple::Tracks });
        }
        if row("sound-menu-lay", "Paste over", "Plays with what is there", Icon::Layers).off(none.as_deref()).show(ui) {
            ask(cx, id, Edit::Paste { at: Some(at), track: None, ripple: Ripple::Off });
        }
        if row("sound-menu-twice", "Copy after itself", "Plays it twice", Icon::Duplicate).key(Bound::Panel("Copy it after itself")).off(off).show(ui) {
            ask(cx, id, Edit::Double(None));
        }
        if row("sound-menu-delete", "Delete", "Takes it out and closes the gap", Icon::Delete).key(Bound::Panel("Delete what is picked")).off(off).show(ui) {
            remove(cx, id);
        }
        if row("sound-menu-silence", "Silence", "Takes it out and leaves the gap", Icon::Eraser).key(Bound::Panel("Leave silence there")).off(off).show(ui) {
            ask(cx, id, Edit::Remove { on: None, ripple: Ripple::Off });
        }
        menu::rule(ui);
        self.changes(cx, id);
        if let Some(Item::Clip(clip)) = item
            && let Ok(clip) = project.clip(u64::from(clip))
        {
            menu::rule(ui);
            if clip.take && clip.mute && row("sound-menu-take", "Use this take", "The others over it stay here and are not heard", Icon::Mic).show(ui) {
                ask(cx, id, Edit::UseTake(clip.id));
            }
            let (words, does) = if clip.mute { ("Play this clip", "It is left out of the sound") } else { ("Leave this clip out", "It stays here and is not heard") };
            if row("sound-menu-mute", words, does, Icon::Sound).show(ui) {
                ask(cx, id, Edit::Clips { clips: vec![clip.id], set: ClipSet { mute: Some(!clip.mute), ..ClipSet::default() } });
            }
            clear(cx, id, project, Whose::Clip(clip.id));
        }
    }

    /// The rows of a track's menu.
    fn track(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, track: u64) {
        let ui = cx.ui;
        let Some((n, t)) = project.tracks.iter().enumerate().find(|(_, t)| t.id == track) else { return };
        menu::rule(ui);
        if row("sound-menu-off", if t.mute { "Turn it on" } else { "Turn it off" }, "Leaves the track out of the sound", Icon::Sound).key(Bound::Panel("Turn the picked track off or on")).show(ui) {
            ask(cx, id, Edit::Track { track, set: TrackSet { mute: Some(!t.mute), ..TrackSet::default() } });
        }
        clear(cx, id, project, Whose::Track(track));
        let on = cx.app.mixes.get(id).is_ok_and(|m| m.look.spectrograms.contains(&track));
        let words = if on { "Show its waveform" } else { "Show its spectrogram" };
        if row("sound-menu-heard", words, "Which notes are in it, the low ones at the foot and the loud ones light", Icon::Ramp).key(Bound::Panel(SPECTROGRAM)).show(ui) {
            heard(cx.app, id, track);
        }
        if row("sound-menu-alone", if t.solo { "Play the others too" } else { "Play it alone" }, "Leaves every other track out", Icon::Headset).key(Bound::Panel("Play the picked track alone")).show(ui) {
            ask(cx, id, Edit::Track { track, set: TrackSet { solo: Some(!t.solo), ..TrackSet::default() } });
        }
        menu::rule(ui);
        for (key, words, icon, to, off) in [
            ("sound-menu-up", "Move up", Icon::Upload, n.checked_sub(1), "It is the first"),
            ("sound-menu-down", "Move down", Icon::Download, Some(n + 1).filter(|to| *to < project.tracks.len()), "It is the last"),
        ] {
            if row(key, words, "Changes the order only", icon).off(to.is_none().then_some(off)).show(ui)
                && let Some(to) = to
            {
                ask(cx, id, Edit::MoveTrack { track, to });
            }
        }
        if row("sound-menu-new", "New track", "Under the others", Icon::Add).key(Bound::Panel("A new track")).show(ui) {
            ask(cx, id, Edit::AddTrack { name: None });
        }
        if row("sound-menu-bring", "Import...", "Puts a WAV or a FLAC on it, at the playhead", Icon::Download).key(Bound::Panel("Import a sound")).show(ui) {
            import(cx, id);
        }
        if row("sound-menu-gone", "Remove the track", "With every clip on it", Icon::Delete).show(ui) {
            ask(cx, id, Edit::RemoveTrack(track));
        }
    }
}

impl Asked {
    fn edit(&self, id: u64) -> crate::app::Action {
        edit(id, Edit::Change { on: Some(self.on.clone()), change: self.what.change(self.value) }, Some(self.run))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_that_is_asked_for_starts_at_no_change() {
        for what in Ask::ALL {
            let (start, [lo, hi], ..) = what.number();
            assert!((lo..=hi).contains(&start), "{what:?}");
        }
        assert_eq!(Ask::Volume.change(Ask::Volume.number().0), Change::Volume { db: 0.0 });
        assert_eq!(Ask::Length.change(Ask::Length.number().0), Change::Stretch { percent: 100.0 });
    }
}

pub(super) fn pages(ui: &dear_imgui_rs::Ui, page: SoundPage, taking: bool) -> Option<SoundPage> {
    let pages = [SoundPage::Edit, SoundPage::Record, SoundPage::Game];
    let on = pages.iter().position(|&p| p == page).unwrap_or(0);
    let off = taking.then_some("Stop the recording before leaving this page");
    crate::ui::kit::tabs::named_choices(
        ui, "sound-page", &["sound-page-edit", "sound-page-record", "sound-page-game"],
        &[("Edit", "Cut, mix and add effects to the sound"), ("Record", "Record, clean and choose the best parts of takes"), ("In the game", "Set what plays the sound and how it is heard")],
        &[off, None, off], on, None,
    ).map(|n| pages[n])
}
