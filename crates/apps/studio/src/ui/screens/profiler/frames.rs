//! The frames: a bar for each at the top, the GPU's own under them, the
//! picked frame by thread, and what took the time, the most first.

use std::rc::Rc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use perf_recording::bars::Laid;
use perf_recording::costs::{Beside, Kind, Lane};
use perf_recording::Recording;

use super::{ms, paint_words, words_row};
use crate::app::profiler::{Jump, Line, Shown, Told, View};
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::chart::{self, Bar, Chart, Rule};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Timeline, Track};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, ink, size, space};
use crate::ui::kit::{bar, feedback, row, tabs, words};
use crate::ui::shell::Cx;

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

fn summary(ui: &Ui, area: Area, told: &Told, name: &str) {
    let inner = area.pad(Pad::sides(space::EDGE, 0.0));
    let mut dock = Dock::new(ui, inner);
    dock.gap(space::WORD);
    {
        let _bold = words::push_bold(ui);
        let name_w = ui.calc_text_size(name)[0].ceil();
        let width = Len::Part { share: 0.45, least: 0.0, most: name_w };
        paint_words(ui, dock.cut(Edge::Left, width), name, t::TEXT);
    }
    if let Some(spread) = &told.spread {
        let mut say = |label: &str, colour| {
            let width = ui.calc_text_size(label)[0].ceil();
            paint_words(ui, dock.cut(Edge::Left, Len::Is(width)), label, colour);
        };
        say(&format!("{:.0} fps", spread.fps()), t::TEXT);
        say(&format!("Mean {:.2} ms", spread.mean), t::DIM);
        if let Some(before) = &told.was {
            let change = spread.mean - before.mean;
            say(&format!("{change:+.2} ms"), change_ink(change));
        }
    }
    let over = format!("Over {} ms", ms(told.key.line.ms()));
    let labels = [("Game", t::INFO), (over.as_str(), t::GOLD), ("Hitch", t::ERROR)];
    dock.fill(|area| chart::legend(ui, area.width(), area.height(), &labels));
}

fn change_ink(change: f64) -> [f32; 4] {
    if change > 0.0 {
        t::GOLD
    } else if change < 0.0 {
        t::OK
    } else {
        t::TEXT
    }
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
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let told = cx.app.profiler.told();
        self.make(cx.app, &told);
        let name = match &cx.app.profiler.shown {
            Shown::Kept(id) => cx.app.profiler.files.entry(id).map_or("Recording", |e| e.head.name.as_str()),
            Shown::Live => "The running game",
        };
        dock.top(size::BAND, |bar| summary(ui, bar, &told, name));
        self.strips(cx, &told, &mut dock);
        let laid = self.picked.as_ref().and_then(|p| p.laid.as_ref()).is_some();
        if laid {
            self.threads(cx, dock.rest());
        } else if cx.app.profiler.picked.is_none() {
            dock.top(size::BAND, |band| words_row(ui, band, "Pick a frame to see where its time went.", t::DIM));
        }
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

    fn strips(&mut self, cx: &mut Cx<'_, '_>, told: &Told, dock: &mut Dock<'_>) {
        let has_pick = cx.app.profiler.picked.is_some();
        let ui = cx.ui;
        let Some(strip) = &self.strip else { return };
        let line = told.key.line;
        // The first guide is the threshold for gold. The other rates are reference points.
        let mut rates = Line::ALL;
        rates.sort_by_key(|rate| (*rate != line, rate.fps()));
        let names = rates.map(|rate| format!("{} fps, {} ms", rate.fps(), ms(rate.ms())));
        let rules: [Rule<'_>; Line::ALL.len()] = std::array::from_fn(|i| Rule { at: rates[i].ms() as f32, name: &names[i] });
        let detail = told.spread.map(|s| format!(" {} over {} ms. Longest {} ms.", told.over, ms(line.ms()), ms(s.max))).unwrap_or_default();
        let does = format!("How long each frame took, the newest at the right. Gold is over the line, red is a hitch. Press one to see what ran in it.{detail}");
        let chart = Chart {
            id: "profiler-frames",
            name: "Frames",
            does: &does,
            bars: &strip.frames,
            rules: &rules,
            top: told.top.max(Line::Thirty.ms()) as f32,
            colour: t::INFO,
            picks: true,
        };
        let strip_size = if has_pick {
            Len::Part { share: 0.35, least: size::BAND, most: size::FRAME_CHART }
        } else {
            Len::Part { share: 0.49, least: size::BAND, most: f32::MAX }
        };
        dock.cut(Edge::Top, strip_size).draw(ui, |area| {
            let hit = chart.show_numbered(ui, area.size(), cx.app.profiler.picked);
            chart.picked_time(ui, &hit, cx.app.profiler.picked);
            if let Some(n) = hit.picked.filter(|_| ui.is_mouse_down(MouseButton::Left)) {
                cx.app.profiler.pick(Some(n));
            }
        });
        let words = match (&told.gpu, cx.app.profiler.showing().and_then(|r| r.no_gpu.as_deref())) {
            (Some(s), _) => format!("GPU · {} frames, counted separately    Mean {} ms    Longest {} ms", s.frames, ms(s.mean), ms(s.max)),
            (None, Some(why)) => format!("No GPU times: {}", crate::plain::told(why)),
            (None, None) => "No frame has been timed on the GPU yet".to_owned(),
        };
        dock.top(size::BAND, |bar| words_row(ui, bar, &words, t::LABEL));
        if strip.gpu.is_empty() {
            return;
        }
        let gpu_guide = Rule { at: Line::OneTwenty.ms() as f32, name: "120 fps, 8.3 ms" };
        let gpu_rules = [rules[0], gpu_guide];
        let rules = if line == Line::OneTwenty { &gpu_rules[..1] } else { &gpu_rules[..] };
        let chart = Chart {
            id: "profiler-gpu",
            name: "GPU frames",
            does: "How long the GPU took over each picture it timed",
            bars: &strip.gpu,
            rules,
            top: (told.top as f32).min(told.gpu.map_or(f32::MAX, |s| (s.max * 1.2) as f32)).max(gpu_guide.at * 1.1),
            colour: t::OK,
            picks: false,
        };
        dock.cut(Edge::Top, Len::Part { share: 0.20, least: size::BAND, most: size::LEVEL_PICTURE })
            .draw(ui, |area| chart.show_numbered(ui, area.size(), None));
    }

    /// The picked frame, by thread.
    fn threads(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        let Some((number, laid)) = self.picked.as_ref().and_then(|p| Some((p.number, p.laid.as_ref()?))) else { return };
        let how = if laid.placed { "Each bar is where it ran" } else { "Durations laid end to end within each row" };
        let picked = self.span.picked.iter().find_map(|item| match item {
            Item::Clip(id) => bar_of(laid, *id),
            _ => None,
        });
        let duration = cx.app.profiler.showing().and_then(|r| r.frame(number)).map(|f| format!(" · {} ms", ms(f.ms))).unwrap_or_default();
        let heading = picked.map_or_else(|| format!("Frame {number}{duration}    {how}"), |clip| format!("{} · {:.2} ms    {how}", clip.name, clip.ms));
        dock.top(size::BAND, |bar| words_row(ui, bar, &heading, t::LABEL));
        let tracks = tracks(laid);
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
        dock.top(size::PROFILER_THREADS, |area| {
            if area.height() < size::RULER + size::TRACK {
                return;
            }
            let mut to = None;
            for hit in timeline.show(ui, area.size(), &mut self.span) {
                // Nothing in it moves: a picked bar is said in the Frame pane,
                // and one opened goes to what it was given.
                if let Hit::Open(Item::Clip(id)) = hit {
                    to = bar_of(laid, id).and_then(|b| b.given.iter().find(|(k, w)| crate::app::profiler::object_argument(k, w))).map(|(_, word)| word.clone());
                }
            }
            if let Some(object) = to {
                cx.app.profiler.jump = Some(Jump { object, tag: false });
            }
        });
    }

    pub(super) fn costs(&mut self, cx: &mut Cx<'_, '_>) {
        let told = cx.app.profiler.told();
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let kind = cx.app.profiler.list();
        let on = Kind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let reference = told.key.against.as_deref().and_then(|id| cx.app.profiler.files.entry(id))
            .map(|entry| entry.head.name.clone());
        let against = reference.as_ref().map(|name| format!("Compared with {name}")).unwrap_or_default();
        let right_w = ui.calc_text_size(&against)[0].ceil();
        dock.top(size::PANE_TOOLS, |tools| {
            let inner = tools.pad(Pad::sides(space::EDGE, 0.0));
            let show_ref = !against.is_empty() && inner.width() >= tabs::switch_width(ui, &KINDS) + right_w;
            bar::pane_tools(ui, tools.width(), if show_ref { right_w } else { 0.0 }, |end| match end {
                bar::End::Left => {
                    if let Some(n) = tabs::switch(ui, "profiler-kind", &KINDS, on) {
                        cx.app.profiler.kind = Some(Kind::ALL[n]);
                        self.cost = None;
                    }
                }
                bar::End::Right if show_ref => bar::said(ui, &against),
                bar::End::Right => {}
            });
        });
        if told.costs.is_empty() {
            let why = told.lacks.as_deref().unwrap_or("Nothing here took any time");
            dock.fill(|area| feedback::empty(ui, "profiler-no-costs", Icon::Profile, "Nothing to list", why, None, area.size()));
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
        let all = [(label, 0.0), ("Of", 0.0), ("Mean, ms", size::MEAN_COLUMN), ("Longest, ms", size::DIALOG_LABEL), (reference, size::MEAN_COLUMN), ("Change", size::CHANGE_COLUMN), ("Difference in ms", size::DIFFERENCE_COLUMN)];
        let wide = all[2..].iter().map(|(_, width)| width).sum::<f32>() + size::FORM_VALUE_MIN;
        let visible = [0, 2, 4, 5, 6, 3].into_iter()
            .filter(|&n| n <= 3 || (comparing && (n != 6 || cx.room[0] >= wide))).collect::<Vec<_>>();
        let columns = visible.iter().map(|&n| {
            let (title, width) = all[n];
            row::Column { title, width, right: n != 0 && n != 6 }
        }).collect::<Vec<_>>();
        let sorted = self.sorted.and_then(|(by, down)| visible.iter().position(|&n| by == n).map(|i| (i, down)));
        if let Some(by) = dock.top(size::BAND, |_| row::table_head(ui, "profiler-costs", &columns, sorted)).flatten() {
            row::sort_by(&mut self.sorted, visible[by]);
        }
        let mut rows: Vec<&Beside> = told.costs.iter().collect();
        let maximum = rows.iter().filter_map(|b| b.change()).map(f64::abs).fold(0.0, f64::max);
        order(&mut rows, self.sorted.filter(|(n, _)| *n == 1 || visible.contains(n)));
        dock.rest().scroll(ui, "##profiler-cost-rows", |column| column.put(|_| {
            for b in rows {
                self.cost_row(cx, b, &columns, &visible, maximum);
            }
        }));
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
        let selected = self.cost.as_ref() == Some(&mine);
        let on = row::TableRow::Dense.drawn(ui, &id, &tip, columns, selected, cx.focused, |n, at, width, colour| {
            match visible[n] {
                6 => row::difference(at, width, b.change(), maximum, colour),
                5 if !selected => row::cell(ui, &columns[n], at, width, size::row(), b.change().map_or(colour, change_ink), cells[n]),
                _ => row::cell(ui, &columns[n], at, width, size::row(), colour, cells[n]),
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
