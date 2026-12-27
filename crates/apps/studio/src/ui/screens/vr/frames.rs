//! The eye frames: how far apart the pictures came, where the picked one's
//! time went, what each part takes, and the panes of the late ones, the
//! stream's pacing and the measurements kept.

use std::rc::Rc;
use std::time::Instant;

use agent_proto_vr::{VrHop, VrLane, VrLate, VrSpan, VrStreamMeasureParams};
use dear_imgui_rs::{Key, Ui};
use workspace::vr_tuning::Pacing;

use super::{Does, Num, buttons, ms, note, part, run, words_row};
use crate::app::App;
use crate::app::films::date_line;
use crate::app::vr_desk::View;
use crate::app::vr_desk::dials::Group;
use crate::app::vr_desk::frames::{Beside, Entry, Head, Run, SMOOTH_SAYS, Shown, Told, beside};
use crate::ui::kit::button::Button;
use crate::ui::kit::chart::{self, Bar, Chart, Rule};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clip, Clock, Span, Timeline, Track};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, ink, size, space};
use crate::ui::kit::{feedback, live, row, touch};
use crate::ui::shell::Cx;

const STRIP_H: f32 = 112.0;
/// The strip's top, in refreshes: most gaps are one or two.
const TOP: f32 = 4.0;

/// The gaps between pictures, made again when the frames change.
struct Strip {
    of: Rc<Told>,
    bars: Vec<Bar>,
}

/// The picked frame's parts by lane.
struct Picked {
    of: Rc<Told>,
    n: u64,
    words: String,
    spans: Vec<VrSpan>,
}

pub(super) struct Frames {
    strip: Option<Strip>,
    picked: Option<Picked>,
    span: Span,
    /// The measurement being renamed and its new name; whether the field has
    /// had the keyboard yet.
    rename: Option<(String, String, bool)>,
    open: Open,
}

struct Open {
    pacing: bool,
    stand_in: bool,
    edges: bool,
}

impl Default for Frames {
    fn default() -> Self {
        Self { strip: None, picked: None, span: Span::default(), rename: None, open: Open { pacing: true, stand_in: true, edges: true } }
    }
}

fn colour(lane: VrLane) -> [f32; 4] {
    match lane {
        VrLane::Game => ink::PICTURE,
        VrLane::Encoder => ink::THING,
        VrLane::Network => ink::TITLE,
        VrLane::Headset => ink::PARTICLE,
    }
}

/// A bar for each picture seen after another: how long after it.
fn bars(run: &Run, told: &Told) -> Vec<Bar> {
    let mut before: Option<(u64, f64)> = None;
    let mut lost = false;
    let mut out = Vec::new();
    for (i, r) in run.rows.iter().enumerate() {
        lost |= i > 0 && run.rows[i - 1].n + 1 != r.n;
        let Some(at) = told.judged.at.time(r) else { continue };
        if let Some((_, was)) = before.replace((r.n, at)) {
            // The time over rows nobody read is not a picture's.
            let value = if lost { 0.0 } else { (at - was) as f32 };
            out.push(Bar { id: r.n, value, marked: told.judged.late_at(r.n).is_some(), gap: lost });
        }
        lost = false;
    }
    out
}

/// The frames in one line.
fn facts(told: &Told, was: Option<&Told>) -> String {
    let judged = &told.judged;
    let before = |of: &dyn Fn(&Told) -> Option<String>| was.and_then(of).map(|w| format!(" (was {w})")).unwrap_or_default();
    let fps = |t: &Told| t.fps.map(|v| format!("{v:.1}"));
    let photon = |t: &Told| t.photon.map(|[a, _]| ms(Some(a)));
    let mut out = format!("{} pictures a second{}", fps(told).unwrap_or_else(|| "-".into()), before(&fps));
    let said = if told.refresh_said { "" } else { ", taken for 72: the client did not say" };
    out += &format!("    panel {:.0} Hz{said}", told.refresh_hz);
    out += &match judged.missed() {
        0 => "    none late".to_owned(),
        n => format!("    {n} of {} refreshes had no new picture", judged.refreshes),
    };
    if let Some([middle, most]) = told.photon {
        out += &format!("    head to panel {} ms{}, 95 in 100 under {}", ms(Some(middle)), before(&photon), ms(Some(most)));
    }
    out
}

/// Whose the late pictures were.
fn by_lane(told: &Told) -> String {
    let mut out: Vec<String> = VrLane::ALL
        .into_iter()
        .filter_map(|lane| Some((lane, told.judged.missed_by(lane))).filter(|(_, n)| *n > 0))
        .map(|(lane, n)| format!("{} {n}", lane.name()))
        .collect();
    let known: u32 = VrLane::ALL.into_iter().map(|l| told.judged.missed_by(l)).sum();
    if let Some(rest) = told.judged.missed().checked_sub(known).filter(|n| *n > 0) {
        out.push(format!("not known {rest}"));
    }
    out.join(", ")
}

/// The parts of a frame as the timeline draws them, a track for each lane.
/// Times go to it in seconds.
fn tracks(spans: &[VrSpan]) -> Vec<Track<'static>> {
    let of = |lane: VrLane| {
        let clips = spans.iter().filter(|s| s.hop.lane() == lane && s.ms() > 0.0).map(|s| Clip {
            id: s.hop as u32 + 1,
            from: s.from / 1000.0,
            to: s.to / 1000.0,
            name: s.hop.name(),
            does: s.hop.does(),
            colour: colour(lane),
            ..Clip::default()
        });
        Track { id: lane as u32 + 1, name: lane.name(), does: "What it did with the frame", clips: clips.collect(), ..Track::default() }
    };
    VrLane::ALL.into_iter().map(of).collect()
}

/// `b` less what it was, with its sign.
fn change(b: &Beside) -> String {
    let Some(by) = b.ms.zip(b.was).map(|(a, b)| a - b) else { return "-".into() };
    format!("{}{}", if by >= 0.0 { "+" } else { "-" }, ms(Some(by.abs())))
}

/// What a kept measurement was, for its tooltip.
fn about(head: &Head) -> String {
    let mut out = if head.stand_in { "The game's stand-in took the frames".to_owned() } else { "A headset took the frames".to_owned() };
    if let Some(hz) = head.refresh_hz {
        out += &format!(" at {hz:.0} Hz");
    }
    if let Some(of) = head.of {
        out += if of.still { ", its head moved as a recording was" } else { "" };
        out += &format!(", pretending {:.0} ms on the way and {:.0} ms in the decoder", of.link_ms, of.decode_ms);
    }
    if head.ended > 0 {
        out += &format!(", {}", date_line(head.ended));
    }
    out
}

impl Frames {
    /// The keys that go along the strip.
    pub(super) fn steps(&mut self, ui: &Ui, app: &mut App) {
        let Some(strip) = &self.strip else { return };
        let keys = [(Key::LeftArrow, chart::Step::By(-1)), (Key::RightArrow, chart::Step::By(1)), (Key::Home, chart::Step::First), (Key::End, chart::Step::Last)];
        for (key, step) in keys {
            if ui.is_key_pressed(key)
                && let Some(n) = chart::stepped(&strip.bars, app.vr_desk.frames.picked, step)
            {
                app.vr_desk.frames.pick(Some(n));
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let [x, y] = ui.cursor_screen_pos();
        let run = match cx.app.vr_desk.frames.showing() {
            Ok(run) => run,
            Err(why) => {
                feedback::empty(ui, "vr-frames-unread", Icon::Warning, "The measurement cannot be read", &why, None, cx.room);
                return;
            }
        };
        if run.rows.is_empty() {
            self.strip = None;
            let frames = &cx.app.vr_desk.frames;
            let hint = match (&frames.trouble, frames.paired()) {
                (Some(why), _) => why.clone(),
                (None, false) => "They come from a running VR test, or from a measurement kept here".into(),
                (None, true) if frames.measuring() => "The stand-in is starting".into(),
                (None, true) => "They come while a headset takes the stream. M measures without one".into(),
            };
            feedback::empty(ui, "vr-no-frames", Icon::Measure, "No eye frames yet", &hint, None, cx.room);
            return;
        }
        let told = cx.app.vr_desk.frames.told();
        let was = cx.app.vr_desk.frames.was();
        self.make(cx.app, &run, &told);
        let verdict = told.verdict();
        let on = touch::aside(ui, || touch::touch(ui, "##vr-smooth", [w, size::BAND], &Tip::new("Is it smooth", SMOOTH_SAYS)));
        ui.set_cursor_screen_pos(on.min);
        words_row(ui, &verdict.line, t::TEXT, w);
        if !verdict.change.is_empty() {
            words_row(ui, &verdict.change, t::TEXT, w);
        }
        words_row(ui, &facts(&told, was.as_deref()), t::LABEL, w);
        self.strip(cx, &told, w);
        self.frame(cx, w);
        let at = ui.cursor_screen_pos();
        hops(cx, &told, was.as_deref(), [w, (y + h - at[1]).max(1.0)]);
        touch::end_at(ui, [x, y + h]);
    }

    /// Make what is drawn of the frames, if it is not of `told` already.
    fn make(&mut self, app: &App, run: &Run, told: &Rc<Told>) {
        if self.strip.as_ref().is_none_or(|s| !Rc::ptr_eq(&s.of, told)) {
            self.strip = Some(Strip { of: Rc::clone(told), bars: bars(run, told) });
        }
        let picked = app.vr_desk.frames.picked;
        let Some(row) = picked.and_then(|n| run.row(n)) else {
            // One the live frames have run past stays as it was, so that
            // what is under it does too.
            if self.picked.as_ref().map(|p| p.n) != picked {
                self.picked = None;
            }
            return;
        };
        if self.picked.as_ref().is_some_and(|p| p.n == row.n && Rc::ptr_eq(&p.of, told)) {
            return;
        }
        if self.picked.as_ref().is_none_or(|p| p.n != row.n) {
            self.span.fit();
            self.span.picked.clear();
        }
        let why = match told.judged.late_at(row.n) {
            Some(late) => format!("Late by {}. {}", refreshes(late.missed), late.why.words()),
            None => row.end.map_or("Sent, and not reported on", |e| e.words()).to_owned(),
        };
        let rate = row.rate_mbps.map(|r| format!(", {r} Mbit/s")).unwrap_or_default();
        let kind = if row.key { "a whole picture, " } else { "" };
        let words = format!("Frame {}. {why}    {kind}{} KB{rate}", row.frame, row.bytes / 1000);
        self.picked = Some(Picked { of: Rc::clone(told), n: row.n, words, spans: row.spans() });
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>, told: &Told, w: f32) {
        let ui = cx.ui;
        let Some(strip) = &self.strip else { return };
        let refresh = told.refresh_ms();
        let first = format!("a refresh, {} ms", ms(Some(refresh)));
        // A bar over one and a half refreshes is late (`agent_proto_vr::judged`).
        let rules = [Rule { at: refresh * 1.5, name: "late" }, Rule { at: refresh, name: &first }];
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let does = format!("The time from each picture to the next, {}, the newest at the right. Red came late. Press one to see where its time went", told.judged.at.words());
        let chart = Chart { id: "vr-gaps", name: "Pictures", does: &does, bars: &strip.bars, rules: &rules, top: refresh * TOP, colour: ink::PICTURE, picks: true };
        let hit = chart.show(ui, [w - 2.0 * space::EDGE, STRIP_H], cx.app.vr_desk.frames.picked);
        if let Some(n) = hit.picked {
            cx.app.vr_desk.frames.pick(Some(n));
        }
        touch::end_at(ui, [x, y + STRIP_H + space::ICON]);
        let taken = format!("Times are taken {}", told.judged.at.words());
        let whose = by_lane(told);
        let words = if whose.is_empty() { taken } else { format!("Refreshes with no new picture, by who was behind: {whose}    {taken}") };
        words_row(ui, &words, t::LABEL, w);
    }

    /// The picked frame, by who had it.
    fn frame(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        let Some(picked) = &self.picked else { return };
        words_row(ui, &picked.words, t::TEXT, w);
        let tracks = tracks(&picked.spans);
        let length = picked.spans.last().map_or(0.0, |s| s.to) / 1000.0;
        let room = [w, size::RULER + tracks.len() as f32 * size::TRACK + 2.0];
        let timeline = Timeline {
            id: "vr-frame",
            length: length.max(0.001),
            clock: Clock::Millis,
            step: 0.000_01,
            tracks: &tracks,
            marks: &[],
            range: None,
            snap: false,
            takes: None,
            off: None,
        };
        let [x, y] = ui.cursor_screen_pos();
        // Nothing in it moves, and a bar says itself in its tooltip.
        timeline.show(ui, room, &mut self.span);
        touch::end_at(ui, [x, y + room[1]]);
    }

    // ---- the measurements kept -------------------------------------------

    pub(super) fn kept(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let list: Vec<Entry> = cx.app.vr_desk.frames.runs.list().to_vec();
        let mut delete = None;
        touch::scroll(ui, "##vr-kept", room, || {
            let frames = &cx.app.vr_desk.frames;
            let live = match (frames.active, frames.paired()) {
                (true, _) => "live",
                (false, true) => "no stream",
                (false, false) => "not running",
            };
            let row = row::Row::new("vr-run-live", "The running game").list().icon(Icon::Link).selected(frames.shown == Shown::Live, cx.focused);
            if row.note(live).does("Its newest eye frames").show(ui).clicked {
                show(cx, Shown::Live);
            }
            for e in &list {
                self.entry(cx, e, &mut delete);
            }
            if list.is_empty() {
                note(ui, "K keeps the live frames here, and each measurement is kept when it ends. One can be held against another.");
            }
        });
        if let Some(id) = delete
            && let Err(why) = cx.app.vr_desk.frames.delete(&id)
        {
            cx.app.info(why);
        }
    }

    fn entry(&mut self, cx: &mut Cx<'_, '_>, e: &Entry, delete: &mut Option<String>) {
        let ui = cx.ui;
        if self.named(cx, e) {
            return;
        }
        let frames = &cx.app.vr_desk.frames;
        let on = matches!(&frames.shown, Shown::Kept(id) if *id == e.id);
        let against = frames.against.as_deref() == Some(e.id.as_str());
        let id = format!("vr-run-{}", e.id);
        let icon = if e.head.stand_in { Icon::Measure } else { Icon::Headset };
        let row = row::Row::new(&id, &e.head.name).list().icon(icon).selected(on, cx.focused);
        let hit = row.note(if against { "held against" } else { "" }).does(&about(&e.head)).show(ui);
        if hit.clicked {
            show(cx, Shown::Kept(e.id.clone()));
        }
        if hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
            *delete = Some(e.id.clone());
        }
        let mut rename = hit.rename;
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            let off = on.then_some("It is the one shown");
            if MenuRow::new("vr-run-against", "Hold the others against it").does("Every time is put beside this one's").icon(Icon::Measure).mark(against).off(off).show(ui) {
                cx.app.vr_desk.frames.against = (!against).then(|| e.id.clone());
            }
            menu::rule(ui);
            if MenuRow::new("vr-run-rename", "Rename").does("Gives it another name").key(Bound::Own("F2")).show(ui) {
                rename = true;
            }
            if MenuRow::new("vr-run-delete", "Delete").does("Deletes it from this Mac").icon(Icon::Delete).key(Bound::Own("Delete")).danger().show(ui) {
                *delete = Some(e.id.clone());
            }
        }
        if rename {
            self.rename = Some((e.id.clone(), e.head.name.clone(), false));
        }
    }

    /// The field its new name is typed in, in its row's place.
    fn named(&mut self, cx: &mut Cx<'_, '_>, e: &Entry) -> bool {
        let ui = cx.ui;
        let Some((_, name, begun)) = self.rename.as_mut().filter(|(id, ..)| *id == e.id) else { return false };
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        if !*begun {
            ui.set_keyboard_focus_here();
        }
        TextField::new("vr-run-name", Tip::new("Name", "Return keeps it").key(Bound::Own("Return")), "Name", w - 2.0 * space::EDGE).show(ui, name);
        let left = *begun && !ui.is_item_active();
        *begun |= ui.is_item_active();
        touch::end_at(ui, [x, y + size::ROW]);
        if left {
            let name = std::mem::take(name);
            self.rename = None;
            if let Err(why) = cx.app.vr_desk.frames.runs.rename(&e.id, &name) {
                cx.app.info(why);
            }
        }
        true
    }

    // ---- the stream's settings -------------------------------------------

    pub(super) fn stream(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Open { pacing, stand_in, edges } = &mut self.open;
        touch::scroll(ui, "##vr-stream", room, || {
            super::dials::group(cx, Group::Edges, edges);
            part(ui, "vr-pacing", "Pacing", "", pacing, || pacing_rows(cx));
            part(ui, "vr-stand-in", "Measure without a headset", "", stand_in, || measure_rows(cx));
        });
    }

    // ---- the late ones ---------------------------------------------------

    pub(super) fn late(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let told = cx.app.vr_desk.frames.told();
        let late = &told.judged.late;
        if late.is_empty() {
            let (words, hint) = match told.judged.pictures {
                0 => ("No eye frames yet", "A VR test with a headset, or M, gives some"),
                _ => ("No picture came late", "Every refresh of these frames had a new one"),
            };
            feedback::empty(ui, "vr-none-late", Icon::Done, words, hint, None, [w, h]);
            return;
        }
        words_row(ui, &by_lane(&told), t::LABEL, w);
        touch::scroll(ui, "##vr-late", [w, (h - size::BAND).max(1.0)], || {
            // The newest first, as they come in.
            for l in late.iter().rev() {
                late_row(cx, l);
            }
        });
    }
}

fn show(cx: &mut Cx<'_, '_>, what: Shown) {
    cx.app.vr_desk.frames.show(what);
    cx.app.vr_desk.view = View::Speed;
}

fn refreshes(n: u32) -> String {
    if n == 1 { "1 refresh".into() } else { format!("{n} refreshes") }
}

fn late_row(cx: &mut Cx<'_, '_>, l: &VrLate) {
    let on = cx.app.vr_desk.frames.picked == Some(l.n);
    let why = l.why.words();
    let gap = format!("{} ms", ms(Some(l.gap_ms)));
    let does = format!("{why}. {} went by with the picture before it", refreshes(l.missed));
    let id = format!("vr-late-{}", l.n);
    if row::Row::new(&id, &why).list().icon(Icon::Clock).note(&gap).does(&does).selected(on, cx.focused).show(cx.ui).clicked {
        cx.app.vr_desk.view = View::Speed;
        cx.app.vr_desk.frames.pick(Some(l.n));
    }
}

/// What each part takes as a rule.
fn hops(cx: &mut Cx<'_, '_>, told: &Told, was: Option<&Told>, [w, h]: [f32; 2]) {
    let ui = cx.ui;
    let all = [("Part", 0.0), ("Whose", 88.0), ("Middle, ms", 88.0), ("Was", 72.0), ("Change", 72.0)];
    let columns: Vec<row::Column<'_>> =
        all.iter().take(if was.is_some() { 5 } else { 3 }).enumerate().map(|(n, (title, width))| row::Column { title, width: *width, right: n > 1 }).collect();
    row::table_head(ui, "vr-hops", &columns, None);
    let picked = cx.app.vr_desk.frames.picked;
    touch::scroll(ui, "##vr-hop-rows", [w, (h - size::BAND).max(1.0)], || {
        for b in beside(told, was) {
            let cells = [b.hop.name().to_owned(), b.hop.lane().name().to_owned(), ms(b.ms), ms(b.was), change(&b)];
            let cells: Vec<&str> = cells.iter().take(columns.len()).map(String::as_str).collect();
            let held = picked.and_then(|n| told.judged.late_at(n)).is_some_and(|l| holds(l, b.hop));
            row::table_row(ui, &format!("vr-hop-{}", b.hop as u32), &columns, &cells, held, cx.focused, None);
        }
    });
}

/// Whether `late` was held up in `hop`.
fn holds(late: &VrLate, hop: VrHop) -> bool {
    matches!(late.why, agent_proto_vr::VrWhy::Held { hop: at, .. } if at == hop)
}

fn pacing_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let desk = cx.app.vr_desk.pacing;
    for r in Pacing::ROWS {
        let Some(now) = desk.now.value(r.key) else { continue };
        let running = desk.in_force.and_then(|p| p.value(r.key)).filter(|v| *v != now);
        let more = running.map(|v| format!("The game goes by {v} {}", r.unit)).unwrap_or_default();
        let id = format!("vr-pacing-{}", r.key);
        let row = Num { id: &id, name: r.name, does: r.does, unit: r.unit, ends: r.ends, decimals: usize::from(!r.whole), was: desk.saved.value(r.key), more: &more, off: None };
        if let Some(v) = row.show(ui, now)
            && let Err(why) = cx.app.vr_desk.edit_pacing(r.key, v, true)
        {
            cx.app.info(why);
        }
    }
    let mut usual = false;
    let none = (desk.now == Pacing::default()).then_some("These are the usual values");
    buttons(ui, || usual = Button::new("vr-pacing-usual", "Usual values", "Every row above goes back to what the game is built with").off(none).show(ui));
    if usual && let Err(why) = cx.app.vr_desk.put_pacing("Usual pacing", Pacing::default(), false) {
        cx.app.info(why);
    }
    let said = match (&cx.app.vr_desk.live_trouble, desk.in_force) {
        (Some(why), _) => format!("The game goes by its own: {why}"),
        (None, Some(p)) if p == desk.now => "The running game goes by these.".to_owned(),
        (None, Some(_)) => "The running game takes these in a moment.".to_owned(),
        (None, None) => "A game with VR on goes by these once saved.".to_owned(),
    };
    live::note(ui, "vr-pacing-said", &[(Level::Info, said)]);
}

type Pretend = fn(&mut VrStreamMeasureParams) -> &mut f32;

/// What the stand-in is told to be: id, name, what it does, unit, ends.
const PRETEND: [(&str, &str, &str, &str, [f32; 2], Pretend); 6] = [
    ("seconds", "For", "How long it takes frames", "s", VrStreamMeasureParams::SECONDS, |p| &mut p.seconds),
    ("refresh", "Panel", "How often its panel would refresh, and how many head positions it sends a second", "Hz", VrStreamMeasureParams::REFRESH, |p| &mut p.refresh_hz),
    ("link", "On the way", "How long every frame is said to be on the way", "ms", [0.0, VrStreamMeasureParams::HELD_MS], |p| &mut p.link_ms),
    ("mbps", "The way carries", "How fast bytes are said to cross. 0 is as fast as they come", "Mbit/s", [0.0, 10_000.0], |p| &mut p.link_mbps),
    ("decode", "In the decoder", "How long the decoder is said to take for a frame", "ms", [0.0, VrStreamMeasureParams::HELD_MS], |p| &mut p.decode_ms),
    ("turn", "Head turns", "How far the head turns to each side. A still picture is easier to encode than a moving one", "\u{b0}", [0.0, VrStreamMeasureParams::TURN], |p| &mut p.turn_deg),
];

/// What moves the stand-in's head: its own turning, or a motion recorded
/// with a headset, played again. Why its own turning is not read.
fn motion_row(cx: &mut Cx<'_, '_>, busy: Option<&'static str>) -> Option<&'static str> {
    let ui = cx.ui;
    let kept = cx.studio.play.play.vr.recordings.clone();
    let frames = &mut cx.app.vr_desk.frames;
    let own = "Turns to and fro";
    let names: Vec<&str> = std::iter::once(own).chain(kept.iter().map(|r| r.name.as_str())).collect();
    let shown = frames.motion.as_ref().map_or(own, |m| m.name.as_str()).to_owned();
    let on = names.iter().position(|n| *n == shown).unwrap_or(0);
    let none = busy.or(kept.is_empty().then_some("The game has kept no motion: the Motion pane says how"));
    let tip = Tip::new("Head moves as", "The same motion each time, so that two measurements differ only by what was set");
    let mut to = None;
    let property = Property { id: "vr-ask-motion", tip, value: &shown, fixed: true, off: none, ..Property::default() };
    let _ = property.show(ui, |w, _| to = Combo::new("vr-ask-motion", tip, &shown, w).off(none).choose(ui, &names, on));
    if let Some(n) = to {
        frames.motion = n.checked_sub(1).map(|n| kept[n].clone());
    }
    frames.motion.is_some().then_some("The recorded motion moves the head")
}

fn measure_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let left = cx.app.vr_desk.frames.left(Instant::now());
    let busy = left.map(|_| "It is measuring");
    let played = motion_row(cx, busy);
    for (id, name, does, unit, ends, of) in PRETEND {
        let mut to = cx.app.vr_desk.frames.ask;
        let place = of(&mut to);
        let off = busy.or(played.filter(|_| id == "turn"));
        let row = Num { id: &format!("vr-ask-{id}"), name, does, unit, ends, off, ..Num::default() };
        if let Some(v) = row.show(ui, *place) {
            *place = v;
            cx.app.vr_desk.frames.ask = to;
        }
    }
    for (n, name) in ["Eye, wide", "Eye, high"].into_iter().enumerate() {
        let eye = cx.app.vr_desk.frames.ask.eye[n];
        let row = Num { id: &format!("vr-ask-eye-{n}"), name, does: "The pixels an eye of the headset asks for", unit: "px", ends: VrStreamMeasureParams::EYE, off: busy, ..Num::default() };
        if let Some(v) = row.show(ui, eye as f32) {
            cx.app.vr_desk.frames.ask.eye[n] = v.round() as u32;
        }
    }
    let none = (!cx.app.vr_desk.frames.paired()).then_some("No game is running to measure: start a VR test");
    let words = left.map_or_else(|| "Measure".to_owned(), |l| format!("Stop, {:.0} s left", l.as_secs_f32().ceil()));
    let mut asked = false;
    buttons(ui, || asked = Button::new("vr-measure-run", &words, "The game draws and encodes for a stand-in, and what it gives is kept").key(Bound::Own("M")).off(none).show(ui));
    if asked {
        run(cx, Does::Measure);
    }
    note(ui, "The game and the encoder are measured. The way, the decoder and the panel are pretended with the numbers above, so they say nothing of a real headset.");
}

#[cfg(test)]
mod tests {
    use agent_proto_vr::VrFrameRow;

    use super::*;
    use crate::app::vr_desk::runs::sample_rows;

    fn told(rows: Vec<VrFrameRow>) -> (Run, Told) {
        let run = Run { head: Head { refresh_hz: Some(72.0), ..Head::default() }, rows };
        let told = Told::of(&run);
        (run, told)
    }

    #[test]
    fn a_late_picture_has_a_red_bar_as_long_as_its_gap() {
        let (run, told) = told(sample_rows(30));
        let bars = bars(&run, &told);
        let marked: Vec<u64> = bars.iter().filter(|b| b.marked).map(|b| b.id).collect();
        assert_eq!(marked, told.judged.late.iter().map(|l| l.n).collect::<Vec<_>>());
        for l in &told.judged.late {
            let bar = bars.iter().find(|b| b.id == l.n).unwrap();
            assert!((bar.value - l.gap_ms).abs() < 0.01);
        }
    }

    #[test]
    fn frames_nobody_read_are_a_gap_with_no_time() {
        let mut rows = sample_rows(30);
        rows.drain(3..6);
        let after = rows[3].n;
        let (run, told) = told(rows);
        let bars = bars(&run, &told);
        let bar = bars.iter().find(|b| b.id == after).unwrap();
        assert!(bar.gap && bar.value == 0.0 && !bar.marked);
        assert_eq!(bars.iter().filter(|b| b.gap).count(), 1);
    }

    #[test]
    fn a_frame_lies_on_four_tracks_end_to_end() {
        let rows = sample_rows(5);
        let spans = rows[4].spans();
        let tracks = tracks(&spans);
        assert_eq!(tracks.iter().map(|t| t.name).collect::<Vec<_>>(), VrLane::ALL.map(VrLane::name));
        let mut clips: Vec<(f32, f32)> = tracks.iter().flat_map(|t| &t.clips).map(|c| (c.from, c.to)).collect();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(clips.windows(2).all(|w| (w[1].0 - w[0].1).abs() < 1e-6), "{clips:?}");
        assert!((clips.last().unwrap().1 * 1000.0 - rows[4].last()).abs() < 0.001);
    }

    #[test]
    fn a_time_nobody_measured_is_a_dash() {
        let b = |ms, was| Beside { hop: VrHop::Encode, ms, was };
        assert_eq!(change(&b(Some(12.0), Some(9.5))), "+2.5");
        assert_eq!(change(&b(Some(8.0), Some(9.5))), "-1.5");
        assert_eq!(change(&b(None, Some(9.5))), "-");
        let (_, told) = told(Vec::new());
        assert!(facts(&told, None).starts_with("- pictures a second"));
    }

    #[test]
    fn every_number_of_the_stand_in_is_another_one() {
        let base = VrStreamMeasureParams::default();
        for (n, row) in PRETEND.iter().enumerate() {
            let mut p = base;
            *(row.5)(&mut p) += 1.0;
            assert!(p != base && p.check().is_ok(), "{}", row.0);
            assert!(PRETEND[..n].iter().all(|r| r.0 != row.0));
        }
    }
}
