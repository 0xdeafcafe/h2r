//! The training view: a voice's one-time setup ([`crate::app::new_line`],
//! the chain of `app::voices` jobs) drawn inline in the **New line** pane.
//! A stepper of the chain's four steps ([`STEPS`]), a headline, the step's
//! numbers with an ETA, a progress bar, and the live feed of the step: the
//! clips as the Whisper writes them out (each with its envelope and its
//! text typing in), the fine-tune's loss curve with its step, epoch and
//! rate, the model's install lines. A cancel stops it; a ready chain ends
//! on **Voice ready** with the first line said in the new voice.
//! docs/apps/studio/voice-cloning.md, "The training view".
//!
//! Everything on it is a real event of the job ([`JobView`], its
//! [`crate::app::voices::Feed`]). It moves only while one settles (the
//! bar easing to a new count, a clip's text typing, a new loss point, the
//! ready burst), asking [`crate::perf::keep_drawing`] for exactly that
//! long; between events the editor idles at its tick.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use dear_imgui_rs::{StyleColor, Ui};

use crate::app::App;
use crate::app::new_line::{STEPS, Setup, Step, Take};
use crate::app::voice_batch::RowState;
use crate::app::voices::{Heard, JobView, share_of};
use crate::theme::{self, ButtonKind, icon};

/// How long the bar takes to ease to a new count.
const EASE: Duration = Duration::from_millis(350);
/// A clip's text types in at this many characters a second (a long one
/// faster, so none types for longer than [`TYPE_MAX`]).
const TYPE_CPS: f32 = 60.0;
const TYPE_MAX: f32 = 1.2;
/// A batch of clips comes in at once: each shows this long after the one
/// before, at most [`LAG_MAX`] after it came.
const STAGGER: Duration = Duration::from_millis(90);
const LAG_MAX: Duration = Duration::from_millis(1500);
/// A new loss point's pulse.
const PULSE: Duration = Duration::from_millis(600);
/// The ready burst.
const CELEBRATE: Duration = Duration::from_millis(1400);
/// The clips the feed shows.
const FEED_ROWS: usize = 5;
/// Why the view asks for frames.
const MOVING: &str = "voice training";

/// What the pane does around the view.
pub(super) struct Shown {
    /// The chain runs: the line editor waits under it.
    pub running: bool,
    /// The chain failed or was cancelled: the view holds the pane's one
    /// primary command (**Try again**).
    pub stopped: bool,
}

/// The view's motion between frames, per character: the bar's last
/// target and where it eases from, and the loss points last seen.
#[derive(Clone, Copy, Default)]
struct Motion {
    from: f32,
    to: f32,
    since: Option<Instant>,
    losses: usize,
    loss_at: Option<Instant>,
}

thread_local! {
    static MOTION: RefCell<HashMap<String, Motion>> = RefCell::new(HashMap::new());
}

/// The view for `character`'s setup, when there is one. `name` is the
/// character's name.
pub(super) fn view(ui: &Ui, app: &mut App, character: &str, name: &str) -> Option<Shown> {
    let setup = app.voices.new_lines.setup(character).cloned()?;
    let job = setup.step.job().and_then(|j| app.voices.job_view(j));
    let now = Instant::now();
    let shown = Shown {
        running: setup.step.running(),
        stopped: matches!(setup.step, Step::Failed(_) | Step::Cancelled),
    };
    let mut act = None;
    let full = ui.content_region_avail()[0].max(120.0 + 2.0 * PAD);
    theme::beneath(
        ui,
        || {
            ui.dummy([0.0, 4.0]);
            ui.indent_by(PAD);
            let w = full - 2.0 * PAD;
            stepper(ui, &setup, w, now);
            ui.dummy([0.0, 6.0]);
            act = match &setup.step {
                Step::Ready => ready(ui, &setup, name, w, now),
                Step::Failed(_) | Step::Cancelled => stopped(ui, &setup, w),
                _ => running(ui, app, &setup, job.as_ref(), name, w, now),
            };
            ui.unindent_by(PAD);
            ui.dummy([0.0, 4.0]);
        },
        |min, max| card(&setup, min, [min[0] + full, max[1]], now),
    );
    match act {
        Some(Act::Cancel) => {
            app.new_line_cancel(character);
        }
        Some(Act::Again) => {
            let (train, min) = (setup.train, setup.min_minutes);
            let _ = app.new_line_setup(character, train, min);
        }
        Some(Act::PlaySample) => {
            let _ = app.new_line_sample_play(character);
        }
        None => {}
    }
    Some(shown)
}

/// The card's inset.
const PAD: f32 = 12.0;

enum Act {
    Cancel,
    Again,
    PlaySample,
}

/// The card behind the view: a raised well, a wash of the state's colour
/// across its top, and the burst's wash once a voice is ready.
fn card(s: &Setup, min: [f32; 2], max: [f32; 2], now: Instant) {
    let dl = theme::paint();
    let tone = tone(&s.step);
    dl.add_rect(min, max, theme::INPUT).rounding(theme::container_r(theme::POPUP_R)).filled(true).build();
    let wash = (max[1] - min[1]).min(72.0);
    let glow = match (&s.step, s.ended) {
        (Step::Ready, Some(at)) => 0.10 + 0.22 * (1.0 - settle(at, now, CELEBRATE)),
        _ => 0.10,
    };
    dl.add_rect_down([min[0] + 1.0, min[1] + 1.0], [max[0] - 1.0, min[1] + wash], theme::faded(tone, glow), theme::faded(tone, 0.0));
    dl.add_rect(min, max, theme::faded(tone, 0.35)).rounding(theme::container_r(theme::POPUP_R)).build();
}

/// The colour of a chain's state: the accent while it runs, done's green
/// once ready, attention's amber once stopped.
fn tone(step: &Step) -> [f32; 4] {
    match step {
        Step::Ready => theme::OK,
        Step::Failed(_) | Step::Cancelled => theme::WARN,
        _ => theme::ACCENT,
    }
}

/// 0 at `at`, 1 once `span` has passed.
fn settle(at: Instant, now: Instant, span: Duration) -> f32 {
    (now.saturating_duration_since(at).as_secs_f32() / span.as_secs_f32()).clamp(0.0, 1.0)
}

/// Ease-out cubic.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// ---- the stepper ----

/// How a step of the stepper is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Done,
    Current,
    Todo,
    /// Where a failed or cancelled chain stopped.
    Stopped,
}

/// Each step's mark for `s`.
pub(super) fn marks(s: &Setup) -> [Mark; 4] {
    let (at, stop) = match &s.step {
        Step::Ready => (5, false),
        Step::Failed(_) | Step::Cancelled => (s.reached, true),
        running => (running.number(), false),
    };
    std::array::from_fn(|i| match (i + 1).cmp(&at) {
        std::cmp::Ordering::Less => Mark::Done,
        std::cmp::Ordering::Equal if stop => Mark::Stopped,
        std::cmp::Ordering::Equal => Mark::Current,
        std::cmp::Ordering::Greater => Mark::Todo,
    })
}

/// How long step `i` took, when it ran: to the next step's start or the
/// chain's end.
fn took(s: &Setup, i: usize) -> Option<Duration> {
    let start = s.began[i]?;
    let end = s.began[i + 1..].iter().flatten().next().copied().or(s.ended)?;
    Some(end.saturating_duration_since(start))
}

/// The four steps across `w`: a circle each (ticked when done, lit in the
/// accent while current, dim to come), joined by a rail, each named under
/// it with how long it took.
fn stepper(ui: &Ui, s: &Setup, w: f32, now: Instant) {
    let marks = marks(s);
    let [x0, y0] = ui.cursor_screen_pos();
    let r = 11.0;
    let col = w / 4.0;
    let cy = y0 + r + 4.0;
    let centre = |i: usize| x0 + col * (i as f32 + 0.5);
    let dl = theme::paint();
    let lh = ui.text_line_height();
    for i in 0..3 {
        let (a, b) = (centre(i) + r + 5.0, centre(i + 1) - r - 5.0);
        if b <= a {
            continue;
        }
        let colour = |m: Mark| match m {
            Mark::Done => theme::OK,
            Mark::Current => theme::ACCENT,
            Mark::Stopped => theme::WARN,
            Mark::Todo => theme::RULE_STRONG,
        };
        // Into a step to come the rail is dim; else it runs from one
        // step's colour to the next's.
        let (l, rr) = match marks[i + 1] {
            Mark::Todo => (theme::RULE_STRONG, theme::RULE_STRONG),
            next => (colour(marks[i]), colour(next)),
        };
        dl.add_rect_across([a, cy - 1.0], [b, cy + 1.0], l, rr);
    }
    for (i, m) in marks.iter().enumerate() {
        let c = [centre(i), cy];
        let (fill, ink, glyph) = match m {
            Mark::Done => (theme::OK, theme::BG, icon::CHECK.to_owned()),
            Mark::Current => (theme::ACCENT, theme::BG, (i + 1).to_string()),
            Mark::Stopped => (theme::WARN, theme::BG, icon::ALERT.to_owned()),
            Mark::Todo => (theme::INPUT, theme::FAINT, (i + 1).to_string()),
        };
        if *m == Mark::Current {
            dl.add_circle(c, r + 4.0, theme::faded(theme::ACCENT, 0.18)).build();
        }
        dl.add_circle(c, r, fill).build();
        if *m == Mark::Todo {
            dl.add_circle(c, r, theme::RULE_STRONG).filled(false).thickness(1.5).build();
        }
        let gw = ui.calc_text_size(&glyph)[0];
        dl.add_text([(c[0] - gw * 0.5).round(), (c[1] - lh * 0.5).round()], ink, &glyph);
        // The name, and under it how long the step took.
        let name = theme::fit(ui, STEPS[i].0, col - 6.0);
        let label_colour = match m {
            Mark::Todo => theme::FAINT,
            Mark::Current => theme::ACCENT,
            _ => theme::TEXT,
        };
        let nw = ui.calc_text_size(&name)[0];
        let ly = cy + r + 6.0;
        dl.add_text([(c[0] - nw * 0.5).round(), ly], label_colour, &name);
        let note = match (m, took(s, i)) {
            (Mark::Done, Some(d)) if d < Duration::from_secs(1) => "done before".to_owned(),
            (Mark::Done, Some(d)) => span_words(d),
            (Mark::Done, None) => "not needed".to_owned(),
            (Mark::Current, _) => s.began[i].map(|b| span_words(now.saturating_duration_since(b))).unwrap_or_default(),
            _ => String::new(),
        };
        if !note.is_empty() {
            let _f = theme::push_caption(ui);
            let note = theme::fit(ui, &note, col - 6.0);
            let w = ui.calc_text_size(&note)[0];
            dl.add_text([(c[0] - w * 0.5).round(), ly + lh + 1.0], theme::FAINT, &note);
        }
    }
    ui.dummy([w, 2.0 * r + 8.0 + 2.0 * lh + 4.0]);
}

// ---- running ----

/// The headline, the numbers, the bar and the feed of the step running.
fn running(ui: &Ui, app: &App, s: &Setup, job: Option<&JobView>, name: &str, w: f32, now: Instant) -> Option<Act> {
    let n = s.step.number();
    let headline = match &s.step {
        Step::Queued | Step::Dataset(_) => format!("Gathering {name}'s lines"),
        Step::Transcribe(_) => format!("Listening to {name}'s clips"),
        Step::Install(_) => "Preparing the voice model".to_owned(),
        _ => format!("Teaching the model {name}'s voice"),
    };
    let cancel_off = match &s.step {
        Step::Dataset(Some(_)) => Some("Stops before the next map is read"),
        Step::Install(Some(_)) => Some("Stops the setup here. The shared model's install finishes on its own"),
        _ => None,
    };
    let act = headline_row(ui, &headline, w, Some(("Cancel", cancel_off)), &s.character)
        .then_some(Act::Cancel);

    let p = job.map(|j| &j.progress);
    let share = match (&s.step, p) {
        (Step::Install(_), Some(p)) => Some(install_share(p)),
        (_, Some(p)) if p.total > 0 => Some(share_of(p)),
        _ => None,
    };
    let (rate, eta) = job.map(|j| rate_eta(j, now)).unwrap_or((None, None));
    let status = match (&s.step, job) {
        (Step::Dataset(Some(_)), Some(j)) if j.progress.total > 0 => {
            let mut t = format!(
                "{} of {} maps read · {} clips found",
                thousands(j.progress.done),
                thousands(j.progress.total),
                thousands(j.feed.found)
            );
            if let Some(e) = eta {
                t.push_str(&format!(" · {}", eta_words(e)));
            }
            t
        }
        (Step::Queued | Step::Dataset(None), _) if app.voices.is_busy() => "Waiting for the voice job before it to end".to_owned(),
        (Step::Queued | Step::Dataset(_), _) => "Reading the maps on your disc: nothing leaves this Mac".to_owned(),
        (Step::Transcribe(_), Some(j)) if j.progress.total > 0 => {
            let mut t = format!("{} of {} clips written out", thousands(j.progress.done), thousands(j.progress.total));
            if let Some(r) = rate {
                t.push_str(&format!(" · {r:.1} clips/s"));
            }
            if let Some(e) = eta {
                t.push_str(&format!(" · {}", eta_words(e)));
            }
            t
        }
        (Step::Transcribe(_), _) => "Starting the local Whisper".to_owned(),
        (Step::Install(_), Some(j)) => format!("{}: one time, shared by every voice", install_stage(&j.progress.stage)),
        (Step::Install(_), None) => "Checking the local voice model".to_owned(),
        (Step::Train(_), Some(j)) if j.feed.per_epoch > 0 => {
            format!("Learning from {} of {name}'s lines, a pass of them each epoch", thousands(j.feed.per_epoch))
        }
        _ => STEPS[n - 1].1.to_owned(),
    };
    {
        let _c = ui.push_style_color(StyleColor::Text, theme::DIM);
        ui.text_wrapped(&status);
    }
    bar(ui, &s.character, share, w, now);
    ui.dummy([0.0, 4.0]);
    match (&s.step, job) {
        (Step::Transcribe(_), Some(j)) => clips(ui, &j.feed.clips, w, now),
        (Step::Train(_), Some(j)) => training(ui, &s.character, j, rate, eta, w, now),
        // The maps as they are read, and the install's lines.
        (Step::Dataset(_) | Step::Install(_), Some(j)) => log(ui, &j.log, w),
        _ => {}
    }
    act
}

/// The headline in the title font, with a command at the row's right (on
/// its own row when both do not fit). True when the command was clicked.
fn headline_row(ui: &Ui, text: &str, w: f32, command: Option<(&str, Option<&str>)>, id: &str) -> bool {
    let start = ui.cursor_screen_pos()[0];
    let cw = command.map_or(0.0, |(l, _)| theme::action_width(ui, l, ButtonKind::Secondary));
    let room = w - if cw > 0.0 { cw + 8.0 } else { 0.0 };
    let tw = {
        let _t = theme::push_title(ui);
        ui.calc_text_size(text)[0]
    };
    let together = tw <= room;
    {
        let _t = theme::push_title(ui);
        ui.align_text_to_frame_padding();
        if together {
            ui.text(text);
        } else {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + w);
            ui.text_wrapped(text);
        }
    }
    let Some((label, tip)) = command else {
        return false;
    };
    if together {
        ui.same_line();
        let y = ui.cursor_screen_pos()[1];
        ui.set_cursor_screen_pos([start + w - cw, y]);
    }
    let clicked = ButtonKind::Secondary.draw(ui, format!("{label}##voice-training-{id}"));
    if let Some(tip) = tip {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// The bar: the rule track, the fill easing to `share` in the accent with
/// its share at the right, or an empty track when the step has no count.
fn bar(ui: &Ui, character: &str, share: Option<f32>, w: f32, now: Instant) {
    let shown = share.map(|target| {
        MOTION.with(|m| {
            let mut m = m.borrow_mut();
            let e = m.entry(character.to_owned()).or_default();
            if (e.to - target).abs() > f32::EPSILON {
                let at = e.since.map_or(1.0, |t| ease(settle(t, now, EASE)));
                e.from = e.from + (e.to - e.from) * at;
                e.to = target;
                e.since = Some(now);
            }
            let t = e.since.map_or(1.0, |t| settle(t, now, EASE));
            if t < 1.0 {
                crate::perf::keep_drawing(MOVING);
            }
            e.from + (e.to - e.from) * ease(t)
        })
    });
    let label = shown.map(|v| format!("{:.0} %", v * 100.0)).unwrap_or_default();
    let lw = if label.is_empty() { 0.0 } else { ui.calc_text_size("100 %")[0] + 8.0 };
    let [x, y] = ui.cursor_screen_pos();
    let h = 8.0;
    let lh = ui.text_line_height();
    let ty = y + ((lh - h) * 0.5).max(0.0);
    let bw = (w - lw).max(40.0);
    let dl = theme::paint();
    dl.add_rect([x, ty], [x + bw, ty + h], theme::RULE).rounding(h * 0.5).filled(true).build();
    if let Some(v) = shown {
        let fx = x + bw * v.clamp(0.0, 1.0);
        if fx > x + 1.0 {
            dl.add_rect([x, ty], [fx, ty + h], theme::PRIMARY).rounding(h * 0.5).filled(true).build();
            dl.add_rect_across([x + h * 0.5, ty + 1.0], [(fx - h * 0.5).max(x + h * 0.5), ty + h - 1.0], theme::PRIMARY, theme::ACCENT);
            dl.add_circle([fx - h * 0.5, ty + h * 0.5], h * 0.5, theme::ACCENT).build();
        }
        let tw = ui.calc_text_size(&label)[0];
        dl.add_text([x + w - tw, y], theme::TEXT, &label);
    }
    ui.dummy([w, lh.max(h)]);
}

/// The model's install as one share: its three stages, then installed.
fn install_share(p: &crate::voice::sidecar::Progress) -> f32 {
    match p.stage.as_str() {
        "venv" => 0.05,
        "packages" => 1.0 / 3.0,
        "weights" if p.total > 0 => (2.0 + share_of(p)) / 3.0,
        "weights" => 2.0 / 3.0,
        "installed" => 1.0,
        _ if p.total > 0 => share_of(p),
        _ => 0.5,
    }
}

/// An install stage in words.
fn install_stage(stage: &str) -> &'static str {
    match stage {
        "venv" => "Making the model's own environment",
        "packages" => "Installing its packages",
        "weights" => "Downloading its weights",
        "installed" => "Installed",
        _ => "Installing the local voice model",
    }
}

/// The job's rate in counts a second since its stage's first count, and
/// the time left at that rate. Neither until two seconds have passed.
pub(super) fn rate_eta(j: &JobView, now: Instant) -> (Option<f32>, Option<Duration>) {
    let p = &j.progress;
    let Some((t0, d0)) = j.feed.first else {
        return (None, None);
    };
    let secs = now.saturating_duration_since(t0).as_secs_f32();
    if secs < 2.0 || p.done <= d0 || p.total == 0 {
        return (None, None);
    }
    let rate = (p.done - d0) as f32 / secs;
    let left = p.total.saturating_sub(p.done) as f32 / rate;
    (Some(rate), Some(Duration::from_secs_f32(left)))
}

/// `about 3 min left`, `under a minute left`, `about 1 h 20 min left`.
pub(super) fn eta_words(d: Duration) -> String {
    let s = d.as_secs();
    if s < 45 {
        "under a minute left".to_owned()
    } else if s < 3600 {
        format!("about {} min left", (s + 30) / 60)
    } else {
        format!("about {} h {} min left", s / 3600, (s % 3600 + 30) / 60)
    }
}

/// `35 s`, `4 min`, `1 h 12 min`.
pub(super) fn span_words(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", s / 60)
    } else {
        format!("{} h {} min", s / 3600, s % 3600 / 60)
    }
}

/// `12,345`.
pub(super) fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ---- the feeds ----

/// When each clip shows: as it came, but at least [`STAGGER`] after the
/// one before (a batch comes at once), at most [`LAG_MAX`] late.
pub(super) fn reveals(clips: &[Heard]) -> Vec<Instant> {
    let mut out: Vec<Instant> = Vec::with_capacity(clips.len());
    for c in clips {
        let after = out.last().map_or(c.at, |p| (*p + STAGGER).max(c.at));
        out.push(after.min(c.at + LAG_MAX));
    }
    out
}

/// How many characters of a clip's text show `since` its reveal, and
/// whether it is still typing.
pub(super) fn typed(text: &str, since: Duration) -> (usize, bool) {
    let n = text.chars().count();
    let cps = TYPE_CPS.max(n as f32 / TYPE_MAX);
    let shown = (since.as_secs_f32() * cps).floor() as usize;
    (shown.min(n), shown < n)
}

/// The clips as the Whisper writes them out, newest on top: each its
/// envelope, its length and its text typing in.
fn clips(ui: &Ui, clips: &std::collections::VecDeque<Heard>, w: f32, now: Instant) {
    let list: Vec<Heard> = clips.iter().cloned().collect();
    let at = reveals(&list);
    let lh = ui.text_line_height();
    let row = lh + 10.0;
    let mut moving = false;
    let shown: Vec<(usize, Instant)> = at.iter().copied().enumerate().filter(|(_, t)| *t <= now).collect();
    moving |= shown.len() < list.len();
    let [x, y0] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let env_w = 64.0;
    let len_w = ui.calc_text_size("00.0 s")[0];
    for (k, (i, t)) in shown.iter().rev().take(FEED_ROWS).enumerate() {
        let c = &list[*i];
        let y = y0 + k as f32 * row;
        let since = now.saturating_duration_since(*t);
        // The newest row's wash fades as it settles.
        let fresh = 1.0 - settle(*t, now, Duration::from_millis(700));
        if fresh > 0.0 {
            moving = true;
            dl.add_rect([x - 6.0, y], [x + w, y + row - 2.0], theme::faded(theme::ACCENT, 0.14 * fresh))
                .rounding(theme::control_r(theme::CONTROL_R))
                .filled(true)
                .build();
        }
        envelope(&dl, &c.envelope, [x, y + 3.0], [env_w, row - 8.0], theme::faded(theme::ACCENT, 0.55 + 0.45 * fresh));
        let len = format!("{:.1} s", c.duration_ms as f32 / 1000.0);
        dl.add_text([x + env_w + 8.0, y + 5.0], theme::FAINT, &len);
        let tx = x + env_w + 8.0 + len_w + 10.0;
        let room = (x + w - tx).max(20.0);
        match &c.text {
            Some(text) => {
                let (n, typing) = typed(text, since);
                moving |= typing;
                let part: String = text.chars().take(n).collect();
                let line = theme::fit(ui, &format!("\u{201c}{part}{}", if typing { "" } else { "\u{201d}" }), room - 8.0);
                dl.add_text([tx, y + 5.0], theme::TEXT, &line);
                if typing {
                    let cx = tx + ui.calc_text_size(&line)[0] + 1.0;
                    dl.add_rect([cx, y + 5.0], [cx + 2.0, y + 5.0 + lh], theme::ACCENT).filled(true).build();
                }
            }
            None => dl.add_text([tx, y + 5.0], theme::FAINT, theme::fit(ui, "heard nothing: left out", room)),
        }
    }
    let rows = shown.len().min(FEED_ROWS);
    if rows == 0 {
        let _c = ui.push_style_color(StyleColor::Text, theme::FAINT);
        ui.text("The first clips appear here as they are written out");
    } else {
        ui.dummy([w, rows as f32 * row]);
    }
    if moving {
        crate::perf::keep_drawing(MOVING);
    }
}

/// An envelope's bars in `size` at `at`, centred on the middle line.
fn envelope(dl: &theme::Paint, env: &[u8], at: [f32; 2], size: [f32; 2], colour: [f32; 4]) {
    if env.is_empty() {
        return;
    }
    let step = size[0] / env.len() as f32;
    let mid = at[1] + size[1] * 0.5;
    for (i, v) in env.iter().enumerate() {
        let hh = (f32::from(*v) / 255.0).sqrt() * size[1] * 0.5;
        let x = at[0] + i as f32 * step;
        dl.add_rect([x, mid - hh.max(0.5)], [x + (step - 0.6).max(0.8), mid + hh.max(0.5)], colour).filled(true).build();
    }
}

/// The fine-tune: its step, epoch, rate and time left as tiles, and the
/// loss curve growing across the steps to come.
fn training(ui: &Ui, character: &str, j: &JobView, rate: Option<f32>, eta: Option<Duration>, w: f32, now: Instant) {
    let p = &j.progress;
    let epochs = (j.feed.per_epoch > 0).then(|| (p.done / j.feed.per_epoch + 1, p.total.div_ceil(j.feed.per_epoch)));
    let tiles = [
        ("step", if p.total > 0 { format!("{} / {}", thousands(p.done), thousands(p.total)) } else { "starting".to_owned() }),
        ("epoch", epochs.map(|(e, of)| format!("{} of {}", e.min(of.max(1)), of.max(1))).unwrap_or_else(|| "-".to_owned())),
        ("rate", rate.map(|r| format!("{r:.1} steps/s")).unwrap_or_else(|| "measuring".to_owned())),
        ("left", eta.map(|e| span_words(e)).unwrap_or_else(|| "-".to_owned())),
    ];
    stat_tiles(ui, &tiles, w);
    ui.dummy([0.0, 4.0]);
    loss_curve(ui, character, &j.feed.losses, p.total, w, now);
}

/// Value-over-label tiles in a row of four, or two rows of two when the
/// pane is narrow.
fn stat_tiles(ui: &Ui, tiles: &[(&str, String)], w: f32) {
    let per_row = if w >= 4.0 * 110.0 { 4 } else { 2 };
    let tw = w / per_row as f32;
    let lh = ui.text_line_height();
    let th = lh + 22.0 + 6.0;
    let [x0, y0] = ui.cursor_screen_pos();
    let dl = theme::paint();
    for (i, (label, value)) in tiles.iter().enumerate() {
        let (cx, cy) = (x0 + (i % per_row) as f32 * tw, y0 + (i / per_row) as f32 * (th + 4.0));
        dl.add_rect([cx, cy], [cx + tw - 4.0, cy + th], theme::CANVAS).rounding(theme::container_r(theme::CONTROL_R)).filled(true).build();
        {
            let _t = theme::push_title(ui);
            dl.add_text([cx + 8.0, cy + 4.0], theme::TEXT, theme::fit(ui, value, tw - 20.0));
        }
        let _c = theme::push_caption(ui);
        dl.add_text([cx + 8.0, cy + th - ui.text_line_height() - 4.0], theme::FAINT, theme::fit(ui, label, tw - 20.0));
    }
    let rows = tiles.len().div_ceil(per_row);
    ui.dummy([w, rows as f32 * (th + 4.0) - 4.0]);
}

/// The loss over the steps: the line grows from the left as the steps run
/// (its x is the step over all the steps), the area under it washed in the
/// accent, its newest point pulsing as it comes. Over it, the last mean
/// loss and how far it fell from the first.
fn loss_curve(ui: &Ui, character: &str, losses: &[(u64, f32)], total: u64, w: f32, now: Instant) {
    let h = 72.0;
    let lh = ui.text_line_height();
    let [x0, y0] = ui.cursor_screen_pos();
    let dl = theme::paint();
    dl.add_rect([x0, y0], [x0 + w, y0 + h + lh + 8.0], theme::CANVAS).rounding(theme::container_r(theme::CONTROL_R)).filled(true).build();
    let (cx0, cy0, cx1, cy1) = (x0 + 8.0, y0 + lh + 8.0, x0 + w - 8.0, y0 + h + lh);
    let Some(&(_, last)) = losses.last() else {
        dl.add_text([cx0, y0 + 4.0], theme::FAINT, theme::fit(ui, "The loss curve draws here from the first steps", w - 16.0));
        ui.dummy([w, h + lh + 8.0]);
        return;
    };
    let first = losses[0].1;
    let head = format!("loss {last:.3}");
    dl.add_text([cx0, y0 + 4.0], theme::TEXT, &head);
    if first > 0.0 && losses.len() > 1 {
        let fell = (first - last) / first * 100.0;
        let (words, colour) = if fell >= 0.0 {
            (format!("down {fell:.0} % from the first steps"), theme::OK)
        } else {
            (format!("up {:.0} % from the first steps", -fell), theme::WARN)
        };
        let hx = cx0 + ui.calc_text_size(&head)[0] + 10.0;
        let _c = theme::push_caption(ui);
        dl.add_text([hx, y0 + 5.0], colour, theme::fit(ui, &words, (cx1 - hx).max(0.0)));
    }
    let (lo, hi) = losses.iter().fold((f32::MAX, f32::MIN), |(a, b), (_, l)| (a.min(*l), b.max(*l)));
    let span = (hi - lo).max(1e-4);
    let total = total.max(losses.last().map_or(1, |l| l.0)).max(1) as f32;
    let pt = |(s, l): (u64, f32)| [cx0 + (cx1 - cx0) * (s as f32 / total), cy1 - (l - lo) / span * (cy1 - cy0)];
    let pts: Vec<[f32; 2]> = losses.iter().copied().map(pt).collect();
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b[0] - a[0] >= 0.5 {
            dl.add_rect_down([a[0], a[1].min(b[1])], [b[0], cy1], theme::faded(theme::ACCENT, 0.22), theme::faded(theme::ACCENT, 0.02));
        }
    }
    dl.add_line([cx0, cy1 + 0.5], [cx1, cy1 + 0.5], theme::faded(theme::RULE_STRONG, 0.7)).build();
    if pts.len() >= 2 {
        dl.add_polyline(pts.clone(), theme::ACCENT).thickness(1.75).build();
    }
    // The newest point pulses once as it comes.
    let pulse = MOTION.with(|m| {
        let mut m = m.borrow_mut();
        let e = m.entry(character.to_owned()).or_default();
        if e.losses != losses.len() {
            e.losses = losses.len();
            e.loss_at = Some(now);
        }
        e.loss_at.map_or(1.0, |t| settle(t, now, PULSE))
    });
    let tip = *pts.last().expect("a point");
    if pulse < 1.0 {
        crate::perf::keep_drawing(MOVING);
        dl.add_circle(tip, 3.0 + 7.0 * ease(pulse), theme::faded(theme::ACCENT, 0.45 * (1.0 - pulse))).build();
    }
    dl.add_circle(tip, 3.0, theme::ACCENT).build();
    ui.dummy([w, h + lh + 8.0]);
}

/// The install's last lines, as the tools print them.
fn log(ui: &Ui, lines: &[String], w: f32) {
    let _c = theme::push_caption(ui);
    let _ink = ui.push_style_color(StyleColor::Text, theme::FAINT);
    for l in lines.iter().rev().take(3).rev() {
        ui.text(theme::fit(ui, l.trim(), w));
    }
}

// ---- stopped ----

/// A failed or cancelled chain: where it stopped, why, and **Try again**.
fn stopped(ui: &Ui, s: &Setup, w: f32) -> Option<Act> {
    let step = STEPS[s.reached.clamp(1, 4) - 1].0;
    let (headline, why) = match &s.step {
        Step::Failed(why) => (format!("Training stopped at {step}"), crate::voice::readable(why)),
        _ => (
            "Training cancelled".to_owned(),
            format!("Stopped at {step}. What the steps before it made is kept: starting again passes over them."),
        ),
    };
    headline_row(ui, &headline, w, None, &s.character);
    {
        let _c = ui.push_style_color(StyleColor::Text, if matches!(s.step, Step::Failed(_)) { theme::WARN } else { theme::DIM });
        ui.text_wrapped(&why);
    }
    ui.dummy([0.0, 2.0]);
    let label = if matches!(s.step, Step::Failed(_)) { "Try again" } else { "Start again" };
    ButtonKind::Primary
        .draw(ui, format!("{label}##voice-training-again-{}", s.character))
        .then_some(Act::Again)
}

// ---- ready ----

/// **Voice ready**: a burst as it lands, what it was made from, and the
/// first line said in it to play.
fn ready(ui: &Ui, s: &Setup, name: &str, w: f32, now: Instant) -> Option<Act> {
    let lh = ui.text_line_height();
    let r = 16.0;
    let [x, y] = ui.cursor_screen_pos();
    let c = [x + r + 2.0, y + r + 2.0];
    let dl = theme::paint();
    let burst = s.ended.map_or(1.0, |t| settle(t, now, CELEBRATE));
    if burst < 1.0 {
        crate::perf::keep_drawing(MOVING);
        let t = ease(burst);
        for k in 0..10 {
            let a = k as f32 / 10.0 * std::f32::consts::TAU + 0.3;
            let d = r + 4.0 + 26.0 * t;
            let p = [c[0] + a.cos() * d, c[1] + a.sin() * d];
            let colour = if k % 2 == 0 { theme::OK } else { theme::ACCENT };
            dl.add_circle(p, 2.5 * (1.0 - t) + 0.5, theme::faded(colour, 1.0 - burst)).build();
        }
        dl.add_circle(c, r + 2.0 + 14.0 * t, theme::faded(theme::OK, 0.5 * (1.0 - burst)))
            .filled(false)
            .thickness(2.0)
            .build();
    }
    dl.add_circle(c, r, theme::OK).build();
    {
        let _big = theme::icon_size(ui, 18.0);
        let g = icon::CHECK;
        let gs = ui.calc_text_size(g);
        dl.add_text([(c[0] - gs[0] * 0.5).round(), (c[1] - gs[1] * 0.5).round()], theme::BG, g);
    }
    let tx = x + 2.0 * r + 14.0;
    let room = (x + w - tx).max(40.0);
    {
        let _t = theme::push_title_at(ui, theme::HERO_SIZE);
        dl.add_text([tx, y - 1.0], theme::TEXT, theme::fit(ui, &format!("{name}'s voice is ready"), room));
    }
    let made = match &s.trained {
        Some(t) => format!(
            "Fine-tuned on {} lines, {:.0} min of speech, {} steps",
            thousands(t["lines"].as_u64().unwrap_or(0)),
            t["minutes"].as_f64().unwrap_or(0.0),
            thousands(t["steps"].as_u64().unwrap_or(0)),
        ),
        None => "Its dataset is built: it says lines from its own clips".to_owned(),
    };
    let took = s
        .ended
        .map(|e| format!(" · {}", span_words(e.saturating_duration_since(s.started()))))
        .unwrap_or_default();
    {
        let _c = theme::push_caption(ui);
        dl.add_text([tx, y + theme::HERO_SIZE + 4.0], theme::DIM, theme::fit(ui, &format!("{made}{took}"), room));
    }
    ui.dummy([w, (2.0 * r + 4.0).max(theme::HERO_SIZE + lh + 6.0)]);
    let t = s.sample.as_ref()?;
    ui.dummy([0.0, 4.0]);
    sample(ui, t, name, w).then_some(Act::PlaySample)
}

/// The first line: being said, or **Play**, its waveform and its words.
/// True when Play was clicked.
fn sample(ui: &Ui, t: &Take, name: &str, w: f32) -> bool {
    let wrap_at = ui.cursor_pos()[0] + w;
    match &t.state {
        RowState::Idle | RowState::Queued | RowState::Running => {
            let _c = ui.push_style_color(StyleColor::Text, theme::ACCENT);
            let _wrap = ui.push_text_wrap_pos(wrap_at);
            ui.text_wrapped(format!("Saying a first line in {name}'s voice..."));
            false
        }
        RowState::Failed(why) => {
            let _c = ui.push_style_color(StyleColor::Text, theme::WARN);
            let _wrap = ui.push_text_wrap_pos(wrap_at);
            ui.text_wrapped(format!("{} The first line was not said: {}", icon::ALERT, crate::voice::readable(why)));
            false
        }
        RowState::Done => {
            let Some(said) = &t.said else {
                return false;
            };
            let right = ui.cursor_screen_pos()[0] + w;
            let clicked = ButtonKind::Secondary.draw(ui, format!("{} Play##voice-training-sample", icon::PLAY));
            ui.same_line();
            let [x, y] = ui.cursor_screen_pos();
            let h = theme::control_h();
            let ww = ((right - x) * 0.4).clamp(48.0, 220.0);
            let env = crate::app::voices::envelope(&said.pcm, 48);
            envelope(&theme::paint(), &env, [x, y + 3.0], [ww, h - 6.0], theme::OK);
            ui.dummy([ww, h]);
            ui.same_line();
            ui.align_text_to_frame_padding();
            let _wrap = ui.push_text_wrap_pos(wrap_at);
            ui.text_wrapped(format!("\u{201c}{}\u{201d}", t.text));
            clicked
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(at: Instant) -> Heard {
        Heard { at, text: Some("Hold on".into()), duration_ms: 1200, envelope: vec![0; 4] }
    }

    #[test]
    fn a_training_view_staggers_a_batch_of_clips_and_types_each_in() {
        let t0 = Instant::now();
        // Three clips of one batch come at once: each shows a stagger
        // after the one before; a later one shows as it comes.
        let late = t0 + Duration::from_secs(5);
        let at = reveals(&[heard(t0), heard(t0), heard(t0), heard(late)]);
        assert_eq!(at[0], t0);
        assert_eq!(at[1], t0 + STAGGER);
        assert_eq!(at[2], t0 + 2 * STAGGER);
        assert_eq!(at[3], late);
        // A batch far larger than the lag lets shows by the lag at most.
        let many: Vec<Heard> = (0..100).map(|_| heard(t0)).collect();
        assert_eq!(*reveals(&many).last().unwrap(), t0 + LAG_MAX);

        // The text types in, then rests.
        assert_eq!(typed("Hold on, Chief.", Duration::ZERO), (0, true));
        let (n, typing) = typed("Hold on, Chief.", Duration::from_millis(100));
        assert!(n > 0 && typing, "{n}");
        assert_eq!(typed("Hold on, Chief.", Duration::from_secs(2)), (15, false));
        // A long line types no longer than the most.
        let long = "x".repeat(400);
        assert!(!typed(&long, Duration::from_secs_f32(TYPE_MAX + 0.01)).1);
    }

    #[test]
    fn a_training_view_says_its_eta_and_numbers_in_words() {
        assert_eq!(eta_words(Duration::from_secs(20)), "under a minute left");
        assert_eq!(eta_words(Duration::from_secs(170)), "about 3 min left");
        assert_eq!(eta_words(Duration::from_secs(4800)), "about 1 h 20 min left");
        assert_eq!(span_words(Duration::from_secs(35)), "35 s");
        assert_eq!(span_words(Duration::from_secs(4320)), "1 h 12 min");
        assert_eq!(thousands(2000), "2,000");
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");

        // The rate runs from the stage's first count: none for two seconds.
        let t0 = Instant::now();
        let mut j = JobView {
            kind: "train",
            state: "running",
            progress: crate::voice::sidecar::Progress::new("train", 10, 2000),
            feed: Default::default(),
            log: Vec::new(),
            started: t0,
            result: None,
        };
        j.feed.first = Some((t0, 10));
        assert_eq!(rate_eta(&j, t0 + Duration::from_secs(1)), (None, None));
        j.progress.done = 110;
        let (rate, eta) = rate_eta(&j, t0 + Duration::from_secs(10));
        assert!((rate.unwrap() - 10.0).abs() < 0.01, "{rate:?}");
        assert_eq!(eta.unwrap().as_secs(), 189);
    }
}
