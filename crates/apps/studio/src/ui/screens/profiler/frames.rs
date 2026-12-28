//! The frames: a bar for each at the top, the GPU's own under them, the
//! picked frame by thread, and what took the time, the most first.

use std::rc::Rc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use perf_recording::bars::Laid;
use perf_recording::costs::{Beside, Kind, Lane};
use perf_recording::Recording;

use super::{ms, words_row};
use crate::app::profiler::{Jump, Shown, Told, View};
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::chart::{self, Bar, Chart, Rule};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Timeline, Track};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, ink, size, space};
use crate::ui::kit::{bar, feedback, row, tabs, touch};
use crate::ui::shell::Cx;

const STRIP_H: f32 = 144.0;
const GPU_H: f32 = 84.0;
const THREADS_H: f32 = 136.0;

const KINDS: [(&str, &str); 6] = [
    ("Threads", "The parts of the frame, by the thread that runs them"),
    ("Systems", "The systems of the game tick"),
    ("Steps", "What the game's thread does round the tick"),
    ("Calls", "Calls and copies the systems made: the eight longest of each frame"),
    ("GPU", "The stages of the picture"),
    ("Crates", "The crates of the build, by sampled functions"),
];

/// What the strips draw, made again when what they show changes.
struct Strip {
    of: Rc<Told>,
    frames: Vec<Bar>,
    gpu: Vec<Bar>,
}

/// The picked frame by thread.
struct Picked {
    of: Rc<Told>,
    number: u64,
    laid: Option<Laid>,
}

#[derive(Default)]
pub(super) struct Frames {
    strip: Option<Strip>,
    picked: Option<Picked>,
    span: Span,
    /// The row of the costs picked, by its name and whose it is.
    cost: Option<(String, String)>,
    sorted: Option<(usize, bool)>,
}

fn strip(r: &Recording, told: &Rc<Told>) -> Strip {
    let hitches: std::collections::BTreeSet<u64> = told.hitches.iter().map(|h| h.frame.number).collect();
    let mut last = None;
    let frame = |f: &perf_recording::Frame| {
        let gap = last.replace(f.number).is_some_and(|l: u64| f.number > l + 1);
        Bar { id: f.number, value: f.ms as f32, marked: hitches.contains(&f.number), gap }
    };
    Strip {
        of: told.clone(),
        frames: r.frames.iter().map(frame).collect(),
        gpu: r.gpu.iter().map(|f| Bar { id: f.number, value: f.ms as f32, ..Bar::default() }).collect(),
    }
}

/// A recording in one line.
fn facts(told: &Told, name: &str) -> String {
    let Some(s) = &told.spread else { return String::new() };
    let change = told.was.as_ref().map(|before| format!("    {:+.2} ms", s.mean - before.mean)).unwrap_or_default();
    format!("{name}    {:.0} fps    Mean {:.2} ms{change}", s.fps(), s.mean)
}

/// The picked frame's bars as the timeline draws them. Times go to it in
/// seconds.
fn tracks(laid: &Laid) -> Vec<Track<'_>> {
    let mut id = 0;
    let mut out = Vec::new();
    for (n, r) in laid.rows.iter().enumerate() {
        let colour = match r.lane {
            Lane::Game => ink::PICTURE,
            Lane::Renderer => ink::SOUND,
            Lane::Gpu => t::OK,
        };
        let clips = r.bars.iter().map(|b| {
            id += 1;
            Clip {
                id,
                from: (b.from / 1000.0) as f32,
                to: ((b.from + b.ms) / 1000.0) as f32,
                name: &b.name,
                does: &b.does,
                colour: if b.waits { ink::LIGHT } else { colour },
                ..Clip::default()
            }
        });
        let clips = clips.collect();
        out.push(Track { id: n as u32 + 1, depth: r.depth, name: &r.name, does: &r.does, clips, ..Track::default() });
    }
    out
}

/// Bar `id` of [`tracks`].
fn bar_of(laid: &Laid, id: u32) -> Option<&perf_recording::bars::Bar> {
    laid.rows.iter().flat_map(|r| &r.bars).nth((id as usize).checked_sub(1)?)
}

/// `rows` in the order asked for: by the first column's words, or by a
/// number, the most first.
fn order(rows: &mut [&Beside], sorted: Option<(usize, bool)>) {
    let Some((column, down)) = sorted else { return };
    let number = |b: &Beside| match column {
        2 => Some(b.cost.mean),
        3 => b.cost.worst,
        4 => b.was,
        _ => b.change(),
    };
    match column {
        0 => rows.sort_by_key(|b| b.cost.name.to_lowercase()),
        1 => rows.sort_by_key(|b| b.cost.of.to_lowercase()),
        // One with no number is last either way up.
        _ => rows.sort_by(|a, b| {
            let (a, b) = (number(a), number(b));
            b.is_some().cmp(&a.is_some()).then_with(|| {
                let up = a.unwrap_or(0.0).total_cmp(&b.unwrap_or(0.0));
                if down { up.reverse() } else { up }
            })
        }),
    }
    if column < 2 && !down {
        rows.reverse();
    }
}

impl Frames {
    /// The keys that go along the strip.
    pub(super) fn steps(&mut self, ui: &Ui, app: &mut App) {
        let Some(strip) = &self.strip else { return };
        let keys = [(Key::LeftArrow, chart::Step::By(-1)), (Key::RightArrow, chart::Step::By(1)), (Key::Home, chart::Step::First), (Key::End, chart::Step::Last)];
        for (key, step) in keys {
            if ui.is_key_pressed(key)
                && let Some(n) = chart::stepped(&strip.frames, app.profiler.picked, step)
            {
                app.profiler.pick(Some(n));
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let [x, y] = ui.cursor_screen_pos();
        let told = cx.app.profiler.told();
        self.make(cx.app, &told);
        let name = match &cx.app.profiler.shown {
            Shown::Kept(id) => cx.app.profiler.files.entry(id).map_or("Recording", |e| e.head.name.as_str()),
            Shown::Live => "The running game",
        };
        let summary = facts(&told, name);
        let over = format!("Over {} ms", ms(told.key.line.ms()));
        let labels = [("Game", t::LINK), (over.as_str(), t::GOLD), ("Hitch", t::ERROR)];
        let mut right = x + w - space::EDGE;
        let widths = labels.map(|(label, _)| ui.calc_text_size(label)[0].ceil());
        let key = widths.iter().sum::<f32>() + labels.len() as f32 * space::EDGE;
        if w >= ui.calc_text_size(&summary)[0] + key + 2.0 * space::EDGE {
            for ((label, colour), width) in labels.into_iter().zip(widths).rev() {
                right -= width;
                touch::text(ui, &crate::theme::paint(), right, y, size::BAND, width, colour, label);
                right -= space::EDGE;
            }
        }
        words_row(ui, &summary, t::TEXT, w);
        self.strips(cx, &told, w, h);
        let laid = self.picked.as_ref().and_then(|p| p.laid.as_ref()).is_some();
        if laid {
            let left = y + h - ui.cursor_screen_pos()[1];
            self.threads(cx, w, left);
        }
        if !laid && cx.app.profiler.picked.is_none() {
            words_row(ui, "Pick a frame to see where its time went.", t::DIM, w);
        }
        touch::end_at(ui, [x, y + h]);
    }

    /// Make what is drawn of the recording, if it is not of `told` already.
    fn make(&mut self, app: &App, told: &Rc<Told>) {
        let p = &app.profiler;
        let Some(r) = p.showing() else { return };
        if self.strip.as_ref().is_none_or(|s| !Rc::ptr_eq(&s.of, told)) {
            self.strip = Some(strip(r, told));
        }
        let Some(number) = p.picked else {
            self.picked = None;
            return;
        };
        if self.picked.as_ref().is_none_or(|l| l.number != number || !Rc::ptr_eq(&l.of, told)) {
            if self.picked.as_ref().is_none_or(|l| l.number != number) {
                self.span.fit();
                self.span.picked.clear();
            }
            // One the live frames have run past stays as it was, so that
            // what is under it does too.
            let before = self.picked.take().filter(|p| p.number == number).and_then(|p| p.laid);
            let laid = r.laid(number).map(|mut timeline| {
                for clip in timeline.rows.iter_mut().flat_map(|row| &mut row.bars) {
                    let name = super::side::legible(&clip.name);
                    clip.does = format!("{} · {:.2} ms · {}", clip.name, clip.ms, clip.does);
                    clip.name = name;
                }
                timeline
            }).or(before);
            self.picked = Some(Picked { of: told.clone(), number, laid });
        }
    }

    fn strips(&mut self, cx: &mut Cx<'_, '_>, told: &Told, w: f32, height: f32) {
        let has_pick = cx.app.profiler.picked.is_some();
        let strip_h = if has_pick { STRIP_H.min(height * 0.35) } else { height * 0.49 }.max(size::BAND);
        let gpu_h = GPU_H.min(height * 0.20).max(size::BAND);
        let ui = cx.ui;
        let Some(strip) = &self.strip else { return };
        let (line, other) = (told.key.line, if told.key.line.fps() == 120 { 60 } else { 120 });
        let first = format!("{} fps, {} ms", line.fps(), ms(line.ms()));
        let second = format!("{other} fps, {} ms", ms(1000.0 / f64::from(other)));
        let rules = [Rule { at: line.ms() as f32, name: &first }, Rule { at: 1000.0 / other as f32, name: &second }];
        let detail = told.spread.map(|s| format!(" {} over {} ms. Longest {} ms.", told.over, ms(line.ms()), ms(s.max))).unwrap_or_default();
        let does = format!("How long each frame took, the newest at the right. Gold is over the line, red is a hitch. Press one to see what ran in it.{detail}");
        let chart = Chart {
            id: "profiler-frames",
            name: "Frames",
            does: &does,
            bars: &strip.frames,
            rules: &rules,
            top: told.top as f32,
            colour: t::LINK,
            picks: true,
        };
        let hit = chart.show(ui, [w, strip_h], cx.app.profiler.picked);
        chart.picked_time(ui, &hit, cx.app.profiler.picked);
        if let Some(n) = hit.picked.filter(|_| ui.is_mouse_down(MouseButton::Left)) {
            cx.app.profiler.pick(Some(n));
        }
        let words = match (&told.gpu, cx.app.profiler.showing().and_then(|r| r.no_gpu.as_deref())) {
            (Some(s), _) => format!("GPU · {} frames, counted separately    Mean {} ms    Longest {} ms", s.frames, ms(s.mean), ms(s.max)),
            (None, Some(why)) => format!("No GPU times: {}", crate::plain::told(why)),
            (None, None) => "No frame has been timed on the GPU yet".to_owned(),
        };
        words_row(ui, &words, t::LABEL, w);
        if strip.gpu.is_empty() {
            return;
        }
        let chart = Chart {
            id: "profiler-gpu",
            name: "GPU frames",
            does: "How long the GPU took over each picture it timed",
            bars: &strip.gpu,
            rules: &rules[..1],
            top: (told.top as f32).min(told.gpu.map_or(f32::MAX, |s| (s.max * 1.2) as f32)).max(1.0),
            colour: t::OK,
            picks: false,
        };
        chart.show(ui, [w, gpu_h], None);
    }

    /// The picked frame, by thread.
    fn threads(&mut self, cx: &mut Cx<'_, '_>, w: f32, left: f32) {
        let ui = cx.ui;
        let Some((number, laid)) = self.picked.as_ref().and_then(|p| Some((p.number, p.laid.as_ref()?))) else { return };
        let how = if laid.placed { "Each bar is where it ran" } else { "Durations laid end to end within each row" };
        let picked = self.span.picked.iter().find_map(|item| match item {
            Item::Clip(id) => bar_of(laid, *id),
            _ => None,
        });
        let duration = cx.app.profiler.showing().and_then(|r| r.frame(number)).map(|f| format!(" · {} ms", ms(f.ms))).unwrap_or_default();
        let heading = picked.map_or_else(|| format!("Frame {number}{duration}    {how}"), |clip| format!("{} · {:.2} ms    {how}", clip.name, clip.ms));
        words_row(ui, &heading, t::LABEL, w);
        let tracks = tracks(laid);
        let room = [w, THREADS_H.min(left - size::BAND).max(size::RULER + size::TRACK)];
        let timeline = Timeline {
            id: "profiler-threads",
            length: (laid.length / 1000.0) as f32,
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
        let mut to = None;
        for hit in timeline.show(ui, room, &mut self.span) {
            // Nothing in it moves: a picked bar is said in the Frame pane,
            // and one opened goes to what it was given.
            if let Hit::Open(Item::Clip(id)) = hit {
                to = bar_of(laid, id).and_then(|b| b.given.iter().find(|(k, w)| crate::app::profiler::object_argument(k, w))).map(|(_, word)| word.clone());
            }
        }
        if let Some(object) = to {
            cx.app.profiler.jump = Some(Jump { object, tag: false });
        }
        touch::end_at(ui, [x, y + room[1]]);
    }

    pub(super) fn costs(&mut self, cx: &mut Cx<'_, '_>) {
        let [w, h] = cx.room;
        let told = cx.app.profiler.told();
        let ui = cx.ui;
        let kind = cx.app.profiler.list();
        let on = Kind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let reference = told.key.against.as_deref().and_then(|id| cx.app.profiler.files.entry(id))
            .map(|entry| entry.head.name.clone());
        let against = reference.as_ref().map(|name| format!("Compared with {name}")).unwrap_or_default();
        let right_w = ui.calc_text_size(&against)[0].ceil();
        let show_ref = !against.is_empty() && w >= tabs::switch_width(ui, &KINDS) + right_w + 2.0 * space::EDGE;
        bar::pane_tools(ui, w, if show_ref { right_w } else { 0.0 }, |end| match end {
            bar::End::Left => {
                if let Some(n) = tabs::switch(ui, "profiler-kind", &KINDS, on) {
                    cx.app.profiler.kind = Some(Kind::ALL[n]);
                    self.cost = None;
                }
            }
            bar::End::Right if show_ref => bar::said(ui, &against),
            bar::End::Right => {}
        });
        let room = [w, (h - size::PANE_TOOLS).max(1.0)];
        if told.costs.is_empty() {
            let why = told.lacks.as_deref().unwrap_or("Nothing here took any time");
            feedback::empty(ui, "profiler-no-costs", Icon::Profile, "Nothing to list", why, None, room);
            return;
        }
        let label = match kind {
            Kind::System => "System",
            Kind::Call => "Call",
            Kind::Stage => "Stage",
            Kind::Crate => "Crate",
            _ => "Name",
        };
        let reference = reference.as_deref().unwrap_or("Reference");
        let comparing = told.key.against.is_some();
        let visible = [0, 2, 4, 5, 6, 3].into_iter()
            .filter(|&n| n <= 3 || (comparing && (n != 6 || w >= 680.0))).collect::<Vec<_>>();
        let all = [(label, 0.0), ("Of", 0.0), ("Mean, ms", 108.0), ("Longest, ms", 112.0), (reference, 108.0), ("Change", 104.0), ("Difference in ms", 172.0)];
        let columns = visible.iter().map(|&n| {
            let (title, width) = all[n];
            row::Column { title, width, right: n != 0 && n != 6 }
        }).collect::<Vec<_>>();
        let sorted = self.sorted.and_then(|(by, down)| visible.iter().position(|&n| by == n).map(|i| (i, down)));
        if let Some(by) = row::table_head(ui, "profiler-costs", &columns, sorted) {
            row::sort_by(&mut self.sorted, visible[by]);
        }
        let mut rows: Vec<&Beside> = told.costs.iter().collect();
        let maximum = rows.iter().filter_map(|b| b.change()).map(f64::abs).fold(0.0, f64::max);
        order(&mut rows, self.sorted.filter(|(n, _)| *n == 1 || visible.contains(n)));
        touch::scroll(ui, "##profiler-cost-rows", [w, (room[1] - size::BAND).max(1.0)], || {
            for b in rows {
                self.cost_row(cx, b, &columns, &visible, maximum);
            }
        });
    }

    fn cost_row(&mut self, cx: &mut Cx<'_, '_>, b: &Beside, columns: &[row::Column<'_>], visible: &[usize], maximum: f64) {
        let ui = cx.ui;
        let c = &b.cost;
        let measured = |v: Option<f64>| v.map_or_else(String::new, |v| format!("{v:.2}"));
        let change = b.change().map_or_else(String::new, |v| if v == 0.0 { "0.00".to_owned() } else { format!("{v:+.2}") });
        let label = super::side::legible(&c.name);
        let name = if c.waits { format!("{label} (waits)") } else { label };
        let all = [name, c.of.clone(), format!("{:.2}", c.mean), measured(c.worst), measured(b.was), change, String::new()];
        let cells = visible.iter().map(|&n| all[n].as_str()).collect::<Vec<_>>();
        let id = format!("profiler-cost-{}-{}", c.name, c.of);
        let mine = (c.name.clone(), c.of.clone());
        let detail = format!("{} · {}", c.name, c.of);
        let tip = Tip::new(cells[0], "Double-click for the longest frame. Shift F10 opens actions.").note(&detail);
        let on = row::drawn_row(ui, &id, &tip, columns, self.cost.as_ref() == Some(&mine), cx.focused, |n, at, width, colour| {
            if visible[n] == 6 {
                row::difference(at, width, b.change(), maximum, colour);
            } else {
                row::cell(ui, &columns[n], at, width, size::row(), colour, cells[n]);
            }
        });
        interact::copy_row(ui, &cells);
        if on.clicked {
            self.cost = Some(mine);
        }
        if ((on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || (on.focused && ui.is_key_pressed(Key::Enter)))
            && let Some(n) = c.worst_at
        {
            cx.app.profiler.pick(Some(n));
        }
        let Some(_menu) = menu::context(ui, &id, &on) else { return };
        let none = c.worst_at.is_none().then_some("No frame says it was the longest here");
        if MenuRow::new("cost-worst", "Go to its longest frame").does("Picks the frame it took the most of").icon(Icon::Clock).off(none).show(ui)
            && let Some(n) = c.worst_at
        {
            cx.app.profiler.pick(Some(n));
        }
        if MenuRow::new("cost-owner", "Sort by owner").does("Sorts by the thread, crate or slot this cost belongs to").show(ui) {
            row::sort_by(&mut self.sorted, 1);
        }
        if c.kind == Kind::Call {
            self.objects(cx, b);
        }
        if c.kind == Kind::Stage && MenuRow::new("cost-stage", "Open Rendering").does("The passes of the picture, each with Off and Solo").icon(Icon::Picture).show(ui) {
            cx.actions.push(Action::Go(crate::app::shell::Dest::Key("rendering".into())));
        }
        if c.kind == Kind::Stage && MenuRow::new("cost-drawing", "See its draws").does("The draws and triangles of one frame, by pass").icon(Icon::Mesh).key(Bound::Own("2")).show(ui) {
            cx.app.profiler.view = View::Drawing;
        }
        menu::rule(ui);
        if MenuRow::new("cost-copy", "Copy").does("Copies the row").icon(Icon::Copy).show(ui) {
            interact::set_system_text(ui, &cells.join("\t"));
        }
    }

    /// The objects the call was given in its longest frame.
    fn objects(&self, cx: &mut Cx<'_, '_>, b: &Beside) {
        let ui = cx.ui;
        let given = b.cost.worst_at.map(|n| cx.app.profiler.objects(n, &b.cost.name)).unwrap_or_default();
        if given.is_empty() {
            MenuRow::new("cost-no-object", "Go to the object").does("Shows it in the World").icon(Icon::Target).off(Some("The game did not say which object it was given")).show(ui);
        }
        for object in given {
            for (tag, words, does, icon) in [(false, "Go to", "Shows it in the World", Icon::Target), (true, "Open the tag of", "Opens the tag it was made from", Icon::Crate)] {
                let id = format!("cost-{object}-{tag}");
                if MenuRow::new(&id, &format!("{words} {object}")).does(does).icon(icon).show(ui) {
                    cx.app.profiler.jump = Some(Jump { object: object.clone(), tag });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use perf_recording::costs::Cost;

    use super::*;

    #[test]
    fn rows_with_no_number_are_last_either_way() {
        let row = |name: &str, mean: f64, worst: Option<f64>| Beside {
            cost: Cost { kind: Kind::Call, name: name.into(), of: "Call".into(), does: String::new(), mean, worst, worst_at: None, waits: false },
            was: None,
        };
        let all = [row("a", 1.0, None), row("B", 3.0, Some(2.0)), row("c", 2.0, Some(9.0))];
        let names = |sorted| {
            let mut rows: Vec<&Beside> = all.iter().collect();
            order(&mut rows, sorted);
            rows.iter().map(|b| b.cost.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(None), ["a", "B", "c"]);
        assert_eq!(names(Some((3, true))), ["c", "B", "a"]);
        assert_eq!(names(Some((3, false))), ["B", "c", "a"]);
        assert_eq!(names(Some((0, true))), ["a", "B", "c"]);
        assert_eq!(names(Some((0, false))), ["c", "B", "a"]);
    }
}
