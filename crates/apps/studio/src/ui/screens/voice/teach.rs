//! Teach: the lines the voice learns from, each with a tick, and why the
//! rest are left out; and while it learns, the same three lines as it said
//! them at each point, to hear beside a real one and pick from.
//! docs/apps/studio/design/voice-teach.md.

use dear_imgui_rs::{Key, ListClipper, Ui};
use voice_teach::Why;

use super::{Ears, MARGIN, Shows, Sound, secs, tell, wave_in};
use crate::app::App;
use crate::app::voice_cast::pronouns;
use crate::app::voice_setup::{long, share_of_job};
use crate::app::voice_teach::{Board, Change, How, Stage, Stop, Taught};
use crate::theme;
use crate::ui::kit::button::{Button, Tone, check, tick_cell};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::row::{self, Column as Head};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, label, text, touch};
use crate::ui::kit::words::{self, body, muted, paragraph, push_bold};
use crate::ui::screens::parts::opens;
use crate::ui::shell::Cx;
use crate::voice::f5;

/// The lines of each part that are listed before "Show all".
const FIRST: [usize; 2] = [4, 6];
const TICK_W: f32 = size::ICON + 2.0 * space::EDGE;
const POINT_W: f32 = size::LEVEL_CARD;
const SAYS_W: f32 = 2.0 * size::SCREEN_THUMB[1];
const SAID_H: f32 = size::WAVE_TRACK;
const EMPTY_H: f32 = size::LIST_SIDE_MIN;

/// Which of the lines are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Listed {
    #[default]
    Every,
    Ticked,
    LeftOut,
}

impl Listed {
    pub(super) const ALL: [(Listed, &'static str); 3] =
        [(Listed::Every, "Every line"), (Listed::Ticked, "The lines it learns from"), (Listed::LeftOut, "The lines that are left out")];
}

#[derive(Default)]
pub(super) struct Teach {
    pub(super) listed: Listed,
    folded: [bool; 2],
    all: [bool; 2],
    /// The lines as they were listed last, for the arrows.
    rows: Vec<String>,
    /// The line that is picked; none while a point is.
    line: Option<String>,
    go: bool,
    /// The point that is picked, by its step (the newest until one is), and
    /// which of the three lines.
    step: Option<u64>,
    said: usize,
    /// A point is played by itself, without the real line before it.
    alone: bool,
}

/// What a press on the page asks for.
enum Ask {
    Fetch,
    Stop,
    Start { again: bool },
    Use(u64),
}

/// `312`.
fn megabytes(bytes: u64) -> String {
    format!("{:.0}", bytes as f64 / 1e6)
}

/// `Before`, `Step 200`.
fn point_name(step: u64) -> String {
    if step == 0 { "Before".to_owned() } else { format!("Step {step}") }
}

impl Teach {
    /// The point that is picked, of those there are.
    fn at(&self, b: &Board) -> Option<u64> {
        self.step.filter(|s| b.stops.iter().any(|p| p.step == *s)).or_else(|| b.stops.last().map(|s| s.step))
    }

    fn sound(&self, b: &Board) -> Option<Sound> {
        match &self.line {
            Some(id) => Some(Sound::Learns(id.clone())),
            None => self.at(b).map(|step| Sound::Point(step, self.said, !self.alone)),
        }
    }

    /// What Space and Play play.
    pub(super) fn front(&self, app: &mut App, voice: &str) -> Option<Sound> {
        app.voice_board(voice).and_then(|b| self.sound(&b))
    }

    /// The page's keys that are this pane's.
    pub(super) fn keys(&mut self, ui: &Ui, app: &mut App, voice: &str, ears: &mut Ears) {
        let Some(b) = app.voice_board(voice) else { return };
        let hit = |key| ui.is_key_pressed_with_repeat(key, false);
        if hit(Key::Space)
            && let Some(what) = self.sound(&b)
        {
            ears.press(app, voice, what);
        }
        if hit(Key::Enter) || hit(Key::KeypadEnter) {
            if let Some(line) = self.line.as_ref().and_then(|id| b.lines.iter().find(|l| l.id == *id)) {
                tick(app, voice, line);
            }
        }
        if hit(Key::C)
            && self.line.is_none()
            && let Some(step) = self.at(&b)
        {
            ears.press(app, voice, Sound::Point(step, self.said, true));
        }
        for (key, by) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
            if !ui.is_key_pressed(key) {
                continue;
            }
            let now = self.line.as_ref().and_then(|id| self.rows.iter().position(|r| r == id));
            let points = !b.stops.is_empty();
            match now {
                // Over the first line are the points, where there are any.
                Some(0) if by < 0 && points => (self.line, self.said) = (None, 2),
                None if points && (by < 0 || self.said < 2 || self.rows.is_empty()) => self.said = self.said.saturating_add_signed(by).min(2),
                _ => {
                    let last = self.rows.len().saturating_sub(1);
                    let to = now.map_or(0, |i| i.saturating_add_signed(by).min(last));
                    self.line = self.rows.get(to).cloned();
                    self.go = true;
                }
            }
        }
        for (key, by) in [(Key::LeftArrow, -1), (Key::RightArrow, 1)] {
            if ui.is_key_pressed(key)
                && let Some(i) = self.at(&b).and_then(|s| b.stops.iter().position(|p| p.step == s))
            {
                self.line = None;
                self.step = b.stops.get(i.saturating_add_signed(by).min(b.stops.len() - 1)).map(|p| p.step);
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, voice: &str, ears: &mut Ears) {
        let ui = cx.ui;
        let Some(b) = cx.app.voice_board(voice) else {
            let hint = "Fish Audio has its own voice for the announcer";
            feedback::empty(ui, "voice-teach-none", Icon::Mic, "There is nothing to teach this voice", hint, None, cx.room);
            return;
        };
        if b.job.is_some() || b.listened < b.lines.len() {
            crate::perf::keep_drawing("voice teach");
        }
        let mut ask = None;
        Area::here(ui, cx.room).scroll(ui, "##voice-teach", |page| {
            page.inset(Pad::sides(MARGIN, space::EDGE), |head| self.head(ui, &b, head, &mut ask));
            if matches!(b.stage, Stage::Learning | Stage::Stopped | Stage::Done) {
                self.real(cx, &b, page, ears);
                self.points(cx, &b, page, ears, &mut ask);
            }
            if b.stage != Stage::Learning {
                page.put(|w| self.lines(cx, &b, w, ears));
            }
        });
        if let Some(ask) = ask {
            run(cx.app, voice, ask);
        }
    }

    /// The one thing the page is about: whether there is enough, how far it
    /// is, or what is missing.
    fn head(&self, ui: &Ui, b: &Board, head: &mut Column<'_>, ask: &mut Option<Ask>) {
        let of = pronouns(&b.voice);
        let (step, steps) = b.at();
        let share = |a: u64, b: u64| (b > 0).then(|| (a as f32 / b as f32).clamp(0.0, 1.0));
        let left = b.left.clone().map(|l| format!("{l}. ")).unwrap_or_default();
        let (mark, title, bar, words) = match b.stage {
            Stage::NoBase => match &b.job {
                Some(j) => {
                    let p = &j.progress;
                    let words = format!("{} of {} MB. {left}Stopped, it goes on later from there.", megabytes(p.done), megabytes(p.total.max(f5::base_bytes())));
                    (Icon::Clock, "Fetching a voice to start from".to_owned(), Some((share_of_job(j), t::ACCENT)), words)
                }
                None => {
                    let words = format!(
                        "F5, a voice model that learns another voice from its lines. It is fetched once, {} MB, and is not for commercial use ({}).",
                        megabytes(f5::base_bytes()),
                        f5::TERMS
                    );
                    (Icon::Info, host_shell::words::fixed("This Mac needs a voice to start from").to_owned(), None, words)
                }
            },
            Stage::Choosing => {
                let enough = b.ready.ms >= b.needs_ms;
                let mut words = format!("Needs {}. {} of {} lines are ticked.", long(b.needs_ms), b.ready.lines, b.ready.of);
                if b.listened < b.lines.len() {
                    words = format!("Listening to the lines, to leave out the ones that would teach it wrong. {} of {}.", b.listened, b.lines.len());
                }
                let ink = if enough { t::OK } else { t::ACCENT };
                let title = if b.ready.ms == 0 { "Nothing to learn from yet".to_owned() } else { format!("{} ready", long(b.ready.ms)) };
                (if enough { Icon::Done } else { Icon::Info }, title, Some((share(b.ready.ms, b.needs_ms), ink)), words)
            }
            Stage::Learning => {
                let saying = b.job.as_ref().and_then(|j| j.feed.saying);
                let words = match saying {
                    Some((n, of)) => format!("Saying line {n} of {of}, to hear how far it is. You can work on anything else."),
                    None if step == 0 || left.is_empty() => "You can work on anything else. Stopped, it goes on later from there.".to_owned(),
                    None => format!("{}, by its own speed. You can work on anything else. Stopped, it goes on later from there.", left.trim_end_matches(['.', ' '])),
                };
                let title = if steps == 0 { format!("{} is getting ready to learn", b.name) } else { format!("{} is learning, step {step} of {steps}", b.name) };
                (Icon::Clock, title, Some((share(step, steps), t::ACCENT)), words)
            }
            Stage::Stopped => {
                let words = "It goes on from there, with the lines it had. What is ticked now is for when it starts again.".to_owned();
                (Icon::Clock, format!("{} stopped learning at step {step} of {steps}", b.name), Some((share(step, steps), t::ACCENT)), words)
            }
            Stage::Done => {
                let lines = b.run.as_ref().map(|r| format!("From {} lines, {}. ", r.ask.lines, long(r.ask.ms))).unwrap_or_default();
                (Icon::Done, format!("{} has learnt, {steps} steps", b.name), None, format!("{lines}Pick the one that sounds most like {}.", of.them))
            }
        };
        let teach = format!("Teach {}", b.name);
        let fetch = format!("Fetch it, {} MB", megabytes(f5::base_bytes()));
        let off = b.off.as_deref();
        let again = "Starts from nothing with the lines that are ticked. What was learnt before and not kept goes";
        let mut buttons: Vec<(Button<'_>, Ask)> = Vec::new();
        match b.stage {
            Stage::NoBase if b.job.is_some() => buttons.push((Button::new("voice-teach-stop", "Stop", "Stops fetching. It goes on later from there").icon(Icon::Stop), Ask::Stop)),
            Stage::NoBase => {
                let does = "Fetches the voice that every other starts from, from huggingface.co. Nothing of yours is sent";
                buttons.push((Button::new("voice-teach-fetch", &fetch, does).icon(Icon::Download).tone(Tone::Primary).off(off), Ask::Fetch));
            }
            Stage::Choosing => {
                let does = "Learns the voice from the ticked lines, on this computer alone, behind everything else it does";
                buttons.push((Button::new("voice-teach-start", &teach, does).icon(Icon::Mic).tone(Tone::Primary).off(off), Ask::Start { again: false }));
            }
            Stage::Learning => buttons.push((Button::new("voice-teach-stop", "Stop", "Stops the learning. It goes on later from there").icon(Icon::Stop), Ask::Stop)),
            Stage::Stopped => {
                buttons.push((Button::new("voice-teach-start", "Go on", "Learns on from where it was stopped").icon(Icon::Mic).tone(Tone::Primary).off(off), Ask::Start { again: false }));
                buttons.push((Button::new("voice-teach-again", "Start again", again).off(off), Ask::Start { again: true }));
            }
            Stage::Done => buttons.push((Button::new("voice-teach-again", "Teach it again", again).off(off), Ask::Start { again: true })),
        }
        let wide = buttons.iter().map(|(b, _)| b.natural(ui)).fold(0.0, f32::max);
        head.beside(&[Len::Is(size::ICON), Len::REST, Len::Is(wide)], space::WORD, |n, part| match n {
            0 => {
                part.band(size::ROW, |area| icon::draw(ui, mark, area.stick(Stick::Centre, [size::ICON; 2]).corners().0));
            }
            1 => {
                part.gap(space::ICON);
                part.put(|w| {
                    let shown = words::fit(ui, &title, w);
                    let _bold = push_bold(ui);
                    body(ui, shown);
                });
                if let Some((done, ink)) = bar {
                    part.put(|w| feedback::progress_labelled(ui, [w, space::ICON], done, ink, ""));
                }
                part.put(|w| paragraph(ui, &words, t::DIM, w));
                if let Some(why) = &b.failed {
                    part.put(|w| paragraph(ui, why, t::WARN, w));
                }
                if let Some(why) = &b.cannot {
                    part.put(|w| paragraph(ui, why, t::WARN, w));
                }
            }
            _ => {
                part.gap(space::ICON);
                for (button, does) in buttons.drain(..) {
                    if part.put(|w| button.width(w).show(ui)) {
                        *ask = Some(does);
                    }
                }
            }
        });
    }

    /// The real line that each point is heard beside.
    fn real(&mut self, cx: &mut Cx<'_, '_>, b: &Board, page: &mut Column<'_>, ears: &mut Ears) {
        let ui = cx.ui;
        let Some(real) = &b.real else { return };
        let what = Sound::Learns(real.id.clone());
        let mut before = !self.alone;
        page.band(size::WAVE_TRACK, |band| {
            let long = secs(real.ms);
            let sizes = [Len::Is(size::ICON), Len::Is(size::FACT_LABEL[0]), Len::Is(POINT_W), Len::REST, Len::Is(size::VALUE_ROW_INLINE), Len::Is(size::LEVEL_CARD)];
            let inner = band.paint(t::WELL).pad(Pad::sides(space::EDGE, 0.0));
            for (n, part) in inner.columns(&sizes, space::WORD).into_iter().enumerate() {
                part.draw(ui, |part| {
                    let (from, to) = part.corners();
                    let words = |ink, words: &str| {
                        text(ui, &theme::paint(), from[0], from[1], part.height(), part.width(), ink, words);
                    };
                    match n {
                        0 => {
                            let tip = Tip::new("A real line", "Plays the line of the game that each of these copies");
                            let on = touch(ui, &label("", "voice-real"), part.size(), &tip);
                            icon::draw(ui, if ears.on(&what) { Icon::Stop } else { Icon::Play }, part.stick(Stick::Centre, [size::ICON; 2]).corners().0);
                            on.ring(ui, &theme::paint(), false);
                            if on.clicked {
                                ears.press(cx.app, &b.voice, what.clone());
                            }
                        }
                        1 => {
                            let _bold = push_bold(ui);
                            words(t::TEXT, "A real line");
                        }
                        2 => wave_in(&theme::paint(), from, to, &real.envelope, ears.along(cx.app, &what, real.ms), t::GOLD),
                        3 => words(t::TEXT, real.words.as_deref().unwrap_or_default()),
                        4 => words(t::DIM, &long),
                        _ => {
                            let tip = Tip::new("Play it before each one", "The real line first, then what the voice said: to hear whether they are one person").key(Bound::Panel("Hear it beside a real line"));
                            check(ui, "voice-real-first", &tip, &mut before, false, None);
                        }
                    }
                });
            }
        });
        self.alone = !before;
    }

    /// The three lines as they were said at each point.
    fn points(&mut self, cx: &mut Cx<'_, '_>, b: &Board, page: &mut Column<'_>, ears: &mut Ears, ask: &mut Option<Ask>) {
        let ui = cx.ui;
        let Some(run) = &b.run else { return };
        let of = pronouns(&b.voice);
        let picked = self.at(b);
        let newest = b.stops.last().map(|s| s.step);
        // Those there is room for: the first one, then the ones about the
        // one that is picked.
        let steps = run.ask.points();
        let fit = (((page.width() - SAYS_W) / POINT_W) as usize).clamp(2, steps.len().max(2));
        let near = picked.and_then(|p| steps.iter().position(|s| *s == p)).unwrap_or(0);
        let from = (near + 2).saturating_sub(fit).clamp(1, (steps.len() + 1).saturating_sub(fit).max(1));
        let shown: Vec<u64> = steps.iter().take(1).chain(steps.iter().skip(from).take(fit - 1)).copied().collect();
        let mut sizes = vec![Len::REST];
        sizes.extend(shown.iter().map(|_| Len::Is(POINT_W)));
        let on_points = self.line.is_none();
        let ground = |area: Area, step: u64| {
            if Some(step) == picked && on_points {
                area.paint(t::SELECTED_CARD);
            }
        };

        page.band(size::BAND, |band| {
            for (n, part) in band.paint(t::WINDOW).columns(&sizes, 0.0).into_iter().enumerate() {
                let step = n.checked_sub(1).map(|i| shown[i]);
                if let Some(step) = step {
                    ground(part, step);
                }
                part.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |part| {
                    let ([x, y], _) = part.corners();
                    let (name, note) = match step {
                        None => (format!("{} {}", cap(of.they), of.says), "the same three each time"),
                        Some(s) => (point_name(s), if Some(s) == newest && s > 0 { "newest" } else { "" }),
                    };
                    let dl = theme::paint();
                    let wide = {
                        let _bold = push_bold(ui);
                        text(ui, &dl, x, y, part.height(), part.width(), t::TEXT, &name);
                        ui.calc_text_size(&name)[0]
                    };
                    text(ui, &dl, x + wide + space::WORD, y, part.height(), part.width() - wide - space::WORD, t::DIM, note);
                });
            }
        });
        for (line, says) in run.ask.say.iter().enumerate() {
            page.band(SAID_H, |band| {
                for (n, part) in band.columns(&sizes, 0.0).into_iter().enumerate() {
                    let Some(step) = n.checked_sub(1).map(|i| shown[i]) else {
                        part.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |part| {
                            let ([x, y], _) = part.corners();
                            text(ui, &theme::paint(), x, y, part.height(), part.width(), t::TEXT, says);
                        });
                        continue;
                    };
                    ground(part, step);
                    let stop = b.stops.iter().find(|s| s.step == step);
                    let hit = part.draw(ui, |part| self.said(cx.app, ui, part, stop, step, line, says, b, ears)).flatten();
                    if let Some(on) = hit.filter(|on| on.clicked) {
                        (self.line, self.step, self.said) = (None, Some(step), line);
                        // On its icon it plays.
                        if on.focused || ui.io().mouse_pos()[0] < on.min[0] + size::ICON + 2.0 * space::EDGE {
                            ears.press(cx.app, &b.voice, Sound::Point(step, line, !self.alone));
                        }
                    }
                }
            });
        }
        page.band(size::BAND + space::WORD, |band| {
            for (n, part) in band.columns(&sizes, 0.0).into_iter().enumerate() {
                let step = n.checked_sub(1).map(|i| shown[i]);
                if let Some(step) = step {
                    ground(part, step);
                }
                part.pad(Pad::sides(space::EDGE, space::ICON)).draw(ui, |part| match step {
                    None => muted(ui, if steps.len() > shown.len() { "The left and right arrows go to the others".to_owned() } else { format!("Pick the one that sounds most like {}", of.them) }),
                    Some(s) if Some(s) == picked => {
                        let off = (!b.stops.iter().any(|p| p.step == s && p.learnt)).then_some("Before the first step nothing is learnt yet");
                        let does = format!("Keeps what was learnt by step {s}, and says {} new lines with it", of.their);
                        if Button::new("voice-teach-use", "Use this voice", &does).icon(Icon::Done).tone(Tone::Primary).width(part.width()).off(off).show(ui) {
                            *ask = Some(Ask::Use(s));
                        }
                    }
                    Some(_) => {}
                });
            }
        });
    }

    /// One of the three lines at one point: its waveform, to press.
    #[allow(clippy::too_many_arguments)]
    fn said(&self, app: &App, ui: &Ui, part: Area, stop: Option<&Stop>, step: u64, line: usize, says: &str, b: &Board, ears: &Ears) -> Option<Touch> {
        let inner = part.pad(Pad::sides(space::EDGE, space::ICON));
        let (from, to) = inner.corners();
        let Some(take) = stop.and_then(|s| s.takes.get(line)).and_then(Option::as_ref) else {
            let words = if stop.is_some() { "It said nothing" } else { "not there yet" };
            text(ui, &theme::paint(), from[0], from[1], inner.height(), inner.width(), t::DIM, words);
            return None;
        };
        let what = Sound::Point(step, line, !self.alone);
        let name = format!("{says} {}", point_name(step));
        let tip = Tip::new(&name, "Picks it. On its icon it plays").key(Bound::Panel("Play what is picked, or stop"));
        let on = touch(ui, &label("", &format!("voice-point-{step}-{line}")), part.size(), &tip);
        let picked = self.line.is_none() && self.at(b) == Some(step) && self.said == line;
        if picked {
            part.paint(t::SELECTED);
        } else if on.hovered {
            part.paint(t::ROW_LIT);
        }
        icon::draw(ui, if ears.on(&what) { Icon::Stop } else { Icon::Play }, inner.stick(Stick::Left, [size::ICON; 2]).corners().0);
        // The real line comes first, when it does.
        let lead = if self.alone { 0 } else { b.real.as_ref().map_or(0, |r| r.ms + crate::app::voice_teach::GAP_MS as u64) };
        let along = ears.on(&what).then(|| app.sound_state().position_ms.saturating_sub(lead) as f32 / take.ms.max(1) as f32);
        let x = from[0] + size::ICON + space::WORD;
        wave_in(&theme::paint(), [x, from[1]], to, &take.envelope, along, if picked { t::ON_SELECTED } else { t::ink::SOUND });
        on.ring(ui, &theme::paint(), picked);
        Some(on)
    }

    /// The lines: the ticked ones, and those that are left out with why.
    fn lines(&mut self, cx: &mut Cx<'_, '_>, b: &Board, w: f32, ears: &mut Ears) {
        let ui = cx.ui;
        self.rows.clear();
        if b.lines.is_empty() {
            let act = Some(("Go to Set up", "Shows the steps that find its lines"));
            if feedback::empty(ui, "voice-teach-lines-none", Icon::Mic, "It has no lines yet", "Set up finds them, and writes down what they say", act, [w, EMPTY_H]) {
                cx.app.voices.pane = Shows::Setup;
            }
            return;
        }
        let find = cx.app.voices.view.find.trim().to_lowercase();
        let holds = |l: &Taught| find.is_empty() || l.name.to_lowercase().contains(&find) || l.words.as_ref().is_some_and(|w| w.to_lowercase().contains(&find));
        let col = |title, width, right| Head { title, width, right };
        let columns = [
            col("", TICK_W, false),
            col("Line", size::SCREEN_THUMB[1], false),
            col("Sound", size::LEVEL_CARD, false),
            col("Length", size::VALUE_ROW_INLINE, true),
            col("Words", 0.0, false),
            col("Left out because", size::BROWSER_EMPTY, false),
        ];
        row::table_head(ui, "voice-teach-lines", &columns, None);
        let left_out = b.ready.of - b.ready.lines;
        let parts = [
            (true, "Learns from these", format!("{} lines, {}", b.ready.lines, long(b.ready.ms))),
            (false, "Left out", format!("{left_out} lines. Tick one to use it all the same")),
        ];
        let mut flip = None;
        for (n, (on, name, note)) in parts.iter().enumerate() {
            if matches!((self.listed, on), (Listed::Ticked, false) | (Listed::LeftOut, true)) {
                continue;
            }
            let mut open = !self.folded[n];
            opens(ui, &format!("voice-teach-part-{n}"), name, note, &mut open);
            self.folded[n] = !open;
            if !open {
                continue;
            }
            let rows: Vec<&Taught> = b.lines.iter().filter(|l| l.on == *on && holds(l)).collect();
            let most = if self.all[n] || !find.is_empty() || self.listed != Listed::Every { rows.len() } else { rows.len().min(FIRST[n]) };
            self.rows.extend(rows[..most].iter().map(|l| l.id.clone()));
            if self.go
                && let Some(i) = rows[..most].iter().position(|l| self.line.as_deref() == Some(l.id.as_str()))
            {
                self.go = false;
                let ([_, top], _) = Area::here(ui, [w, size::ROW]).corners();
                ui.set_scroll_from_pos_y(top + size::ROW * i as f32 - ui.window_pos()[1], 0.5);
            }
            for i in ListClipper::new(most).items_height(size::ROW).begin(ui).iter() {
                if self.row(cx, b, rows[i], &columns, ears) {
                    flip = Some(rows[i].clone());
                }
            }
            if most < rows.len() {
                layout::column_wide(ui, w, |column| {
                    column.inset(Pad::sides(space::EDGE, space::ICON), |inner| {
                        inner.put(|_| {
                            let words = format!("Show all {}", rows.len());
                            if Button::new(&format!("voice-teach-all-{n}"), &words, "Lists every line of this part").tone(Tone::Link).show(ui) {
                                self.all[n] = true;
                            }
                        });
                    });
                });
            }
        }
        self.go = false;
        if let Some(line) = flip {
            tick(cx.app, &b.voice, &line);
        }
    }

    /// A line. Whether its tick was pressed.
    fn row(&mut self, cx: &mut Cx<'_, '_>, b: &Board, l: &Taught, columns: &[Head<'_>], ears: &mut Ears) -> bool {
        let ui = cx.ui;
        let what = Sound::Learns(l.id.clone());
        let playing = ears.on(&what);
        let along = ears.along(cx.app, &what, l.ms);
        let long = secs(l.ms);
        let why = l.why.filter(|_| !l.on).map_or(if l.on { "" } else { "You left it out" }, Why::words);
        let shut = l.why.is_some_and(Why::shut);
        let picked = self.line.as_deref() == Some(l.id.as_str());
        let tip = Tip::new(&l.name, l.words.as_deref().unwrap_or("Not written down yet")).note(why);
        let play_at = TICK_W + space::EDGE + size::ICON + space::ICON;
        let on = row::drawn_row(ui, &format!("voice-taught-{}", l.id), &tip, columns, picked, cx.focused, |n, [x, y], w, ink| {
            let dl = theme::paint();
            let part = Area::new([x, y], [w, size::ROW]).pad(Pad::sides(space::EDGE, 0.0));
            let (from, to) = part.corners();
            let quiet = if ink == t::TEXT && !l.on { t::DIM } else { ink };
            match n {
                0 => tick_cell(part, l.on, shut),
                1 => {
                    icon::draw(ui, if playing { Icon::Stop } else { Icon::Play }, part.stick(Stick::Left, [size::ICON; 2]).corners().0);
                    let inset = size::ICON + space::ICON;
                    text(ui, &dl, from[0] + inset, y, size::ROW, part.width() - inset, ink, &l.name);
                }
                2 => {
                    let ink = if ink == t::ON_SELECTED { ink } else if l.on { t::ink::SOUND } else { t::DIM };
                    wave_in(&dl, [from[0], y + 3.0], [to[0], y + size::ROW - 3.0], &l.envelope, along, ink);
                }
                3 => row::cell(ui, &columns[3], [x, y], w, size::ROW, ink, &long),
                4 => row::cell(ui, &columns[4], [x, y], w, size::ROW, quiet, l.words.as_deref().unwrap_or("not written down yet")),
                _ if why.is_empty() => {}
                _ => {
                    icon::draw(ui, Icon::Warning, part.stick(Stick::Left, [size::ICON; 2]).corners().0);
                    let inset = size::ICON + space::ICON;
                    text(ui, &dl, from[0] + inset, y, size::ROW, part.width() - inset, ink, why);
                }
            }
        });
        if !on.clicked {
            return false;
        }
        self.line = Some(l.id.clone());
        let at = ui.io().mouse_pos()[0] - on.min[0];
        if !on.focused && at >= TICK_W && at < play_at {
            ears.press(cx.app, &b.voice, what);
        }
        !on.focused && at < TICK_W
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Ticks `line`, or leaves it out.
fn tick(app: &mut App, voice: &str, line: &Taught) {
    let done = app.voice_teach_set(voice, Change::Tick(line.id.clone(), !line.on));
    tell(app, done);
}

fn run(app: &mut App, voice: &str, ask: Ask) {
    let done = match ask {
        Ask::Fetch => app.voice_teach_fetch(voice).map(drop),
        Ask::Stop => {
            app.voice_teach_stop(voice);
            Ok(())
        }
        Ask::Start { again } => app.voice_teach_start(voice, How { again, ..How::default() }).map(drop),
        Ask::Use(step) => app.voice_teach_keep(voice, step).map(|_| {
            let name = app.voice_name(voice).unwrap_or_default();
            app.info(format!("{name} says new lines as it learnt by step {step}. Type one"));
            app.voices.pane = Shows::Lines;
        }),
    };
    tell(app, done);
}

/// What the status line says while this pane is in front: the hint, and its
/// cells as id, words and what they are.
pub(super) fn status(b: &Board) -> (&'static str, Vec<(&'static str, String, &'static str)>) {
    let (step, steps) = b.at();
    let mut cells = Vec::new();
    let points = matches!(b.stage, Stage::Learning | Stage::Stopped | Stage::Done);
    if points {
        cells.push(("teach-step", format!("Step {step} of {steps}"), "How far it has learnt"));
        cells.extend(b.left.clone().map(|l| ("teach-left", l, "By how long it took so far")));
    } else {
        cells.push(("teach-ready", format!("{} lines, {}", b.ready.lines, long(b.ready.ms)), "The lines that are ticked, and how long they are together"));
    }
    cells.push((
        "teach-where",
        host_shell::words::fixed("What it learns stays on this Mac").to_owned(),
        "No package, upload or publish takes a voice that learnt from the game. The lines it says may go in a package",
    ));
    let hint = if points && !b.stops.is_empty() { "Arrows go from one to the next, Space plays it, C plays the real line first" } else { "Space plays a line, Return ticks it" };
    (hint, cells)
}
