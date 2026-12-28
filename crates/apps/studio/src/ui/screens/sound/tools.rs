//! The bar over the tracks, the menu on them, and the small panel a change
//! that needs a number asks for it in. The change is heard and seen as the
//! number moves, and is one step of Undo when the panel closes.

use sound_edit::Project;
use sound_edit::envelope::Shape;
use sound_edit::project::{Change, Loop, On, Ripple};

use super::{EVEN, Held, PROPERTIES, RECORD, SPECTROGRAM, act, ask, edit, heard, import, line, look, needs, on, picked, play, remove, repeat, says_time, side, tracks};
use crate::app::mixes::{ClipSet, Edit, LineOp, Lines, MixAction, TrackSet, Whose};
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
const IMPORT_W: f32 = size::VALUE_ROW_INLINE;
const CHANGE_W: f32 = size::VALUE_ROW_INLINE;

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
    /// The bar. Whether the tracks are to be looked at as near as fits.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held, free: &mut bool) -> bool {
        let (ui, w) = (cx.ui, cx.room[0]);
        let mut fit = false;
        bar::ends(ui, w, IMPORT_W, |end| match end {
            bar::End::Left => fit = self.left(cx, id, project, held, free),
            bar::End::Right => {
                let does = "Puts a WAV or a FLAC on the picked track, at the playhead";
                let shown = bar::centred(ui, size::BUTTON, || Button::new("sound-bring", "Import", does).width(IMPORT_W).key(Bound::Panel("Import a sound")).show(ui));
                if shown {
                    import(cx, id);
                }
            }
        });
        fit
    }

    fn left(&mut self, cx: &mut Cx<'_, '_>, id: u64, project: &Project, held: &mut Held, free: &mut bool) -> bool {
        let ui = cx.ui;
        let nothing = (project.end() == 0).then_some("There is no sound in it yet");
        let playing = cx.app.mix_playing() == Some(id);
        let (icon, name, does) = if playing { (Icon::Stop, "Stop", "Goes back to where it began. With Shift, stays where it is") } else { (Icon::Play, "Play", "Plays the stretch, or from the playhead") };
        if Tool::new("sound-play", icon, name, does).key(Bound::Panel("Play it, or stop")).off(nothing).show(ui) {
            play(cx, id);
        }
        bar::next(ui);
        let over = cx.app.mixes.get(id).is_ok_and(|m| m.repeat);
        if Tool::new("sound-repeat", Icon::Repeat, "Repeat", "Plays the marked part over and over, else the stretch, else all of it").switch(over).key(Bound::Panel("Repeat, or not")).show(ui) {
            repeat(cx.app, id);
        }
        bar::next(ui);
        let (on, taking) = cx.app.mix_recorder(id).map_or((false, false), |r| (true, r.is_taking()));
        let (name, does) = match (on, taking) {
            (false, _) => ("Record", "Turns the microphone on and shows how loud it hears. Pressed again, it starts a take at the playhead"),
            (true, false) => ("Start a take", "Records from the playhead, on the picked track"),
            (true, true) => ("End the take", "Keeps it, as a clip"),
        };
        #[cfg(feature = "native")]
        let never = None;
        #[cfg(not(feature = "native"))]
        let never = Some(crate::app::mixes::NOT_HERE);
        if Tool::new("sound-record", if taking { Icon::Stop } else { Icon::Record }, name, does).switch(on).key(Bound::Panel(RECORD)).off(never).show(ui) {
            side::press(cx, id);
            cx.show_pane(PROPERTIES);
        }
        bar::next(ui);
        let rate = project.rate;
        bar::word(ui, &format!("{} / {}", says_time(cx.app.mix_head(id), rate), says_time(project.end(), rate)));
        bar::gap(ui);
        let some = picked(cx.app, id);
        if Tool::new("sound-cut", Icon::Split, "Cut", "Takes it out and closes the gap").key(Bound::Panel("Cut what is picked")).off(needs(some)).show(ui) {
            ask(cx, id, Edit::Cut(None));
        }
        bar::next(ui);
        if Tool::new("sound-copy", Icon::Copy, "Copy", "For this sound or another").key(Bound::Panel("Copy what is picked")).off(needs(some)).show(ui) {
            ask(cx, id, Edit::Copy(None));
        }
        bar::next(ui);
        let to = crate::app::interact::PasteTo::Sound { id, at: None, track: None, ripple: Ripple::Tracks };
        let system = crate::ui::interact::system_text(ui);
        let none = cx.app.editor_paste_refusal(&to, system.as_deref());
        if Tool::new("sound-paste", Icon::Paste, "Paste", "Puts it at the playhead, and moves what is after it along").key(Bound::Panel("Paste at the playhead")).off(none.as_deref()).show(ui) {
            ask(cx, id, Edit::Paste { at: None, track: None, ripple: Ripple::Tracks });
        }
        bar::gap(ui);
        if Tool::new("sound-silence", Icon::Eraser, "Silence", "Takes the sound out and leaves the gap").key(Bound::Panel("Leave silence there")).off(needs(some)).show(ui) {
            ask(cx, id, Edit::Remove { on: None, ripple: Ripple::Off });
        }
        for (id_, icon, name, does, key, one) in [
            ("sound-rise", Icon::FadeIn, "Fade in", "From silence, across all that is picked", "Fade in", tracks::change(Change::FadeIn { shape: Shape::Linear })),
            ("sound-fall", Icon::FadeOut, "Fade out", "To silence, across all that is picked", "Fade out", tracks::change(Change::FadeOut { shape: Shape::Linear })),
            ("sound-across", Icon::FadeAcross, "Fade across", "Turns one clip into the next, over the stretch or 20 ms", "Fade across", Edit::Across { on: None, frames: None, shape: Shape::EqualPower }),
        ] {
            bar::next(ui);
            if Tool::new(id_, icon, name, does).key(Bound::Panel(key)).off(nothing).show(ui) {
                ask(cx, id, one);
            }
        }
        bar::gap(ui);
        let change = || Button::new("sound-change", "Change", "Volume, pitch, length and more").width(CHANGE_W).off(nothing).show(ui);
        if bar::centred(ui, size::BUTTON, change) {
            menu::open_below(ui, CHANGES, false);
        }
        self.ask(cx, id, held);
        if let Some(_list) = menu::popup(ui, CHANGES) {
            self.changes(cx, id);
        }
        bar::next(ui);
        if Tool::new("sound-new-track", Icon::Add, "New track", "Under the others").key(Bound::Panel("A new track")).show(ui) {
            ask(cx, id, Edit::AddTrack { name: None });
        }
        bar::gap(ui);
        let lines = cx.app.mixes.get(id).map(|m| m.look.lines).unwrap_or_default();
        let does = "Draws how loud each clip or each track is over its waveform, to drag up and down";
        if Tool::new("sound-lines", Icon::Curve, "Volume lines", does).key(Bound::Panel("Volume lines of clips, of tracks or none")).switch(lines != Lines::None).more().off(nothing).show(ui) {
            menu::open_below(ui, LINES, false);
        }
        if let Some(_list) = menu::popup(ui, LINES) {
            for which in Lines::ALL {
                let (key, words, does) = line::words(which);
                if row(key, words, does, Icon::Curve).radio(lines == which).show(ui) {
                    look(cx.app, id, |l| l.lines = which);
                }
            }
        }
        bar::next(ui);
        if Tool::new("sound-snap", Icon::Snap, "Snap", "What is dragged catches on the ends of clips and the playhead").switch(!*free).show(ui) {
            *free = !*free;
        }
        bar::next(ui);
        Tool::new("sound-fit", Icon::Fit, "Fit", "Shows the stretch, the picked clip or all of it").key(Bound::Panel("Fit what is picked, or all of it")).off(nothing).show(ui)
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
