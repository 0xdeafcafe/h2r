//! The speed reported by the running vehicle, in simulation time.

use std::collections::VecDeque;

use dear_imgui_rs::Ui;

use crate::play::try_it::DriveTelemetry;
use crate::ui::kit::{bar, icon, menu, pane};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Stick};
use crate::ui::kit::plot::{Plot, Point, Trace as Style};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::mid;

const SECONDS: f64 = 8.0;

#[derive(Default)]
pub(super) struct Trace {
    subject: Option<(u64, String)>,
    points: VecDeque<(u64, f32)>,
    frozen: Option<(Vec<(u64, f32)>, usize)>,
    rate: f64,
    from: u64,
}

pub(super) fn kmh(speed: f32) -> f32 {
    speed * 3.048 * 3.6
}

/// What the vehicle says beside its speed.
fn told(telemetry: DriveTelemetry) -> [(&'static str, String); 3] {
    let degrees = telemetry.steering_degrees;
    let turn = match degrees.cmp(&0) {
        std::cmp::Ordering::Less => format!("{}° left", degrees.unsigned_abs()),
        std::cmp::Ordering::Greater => format!("{degrees}° right"),
        std::cmp::Ordering::Equal => "Straight".into(),
    };
    let down = telemetry.wheels_down.into_iter().filter(|down| *down).count();
    [
        ("Engine", format!("{} rpm", telemetry.rpm)),
        ("Steering", turn),
        ("Wheels down", format!("{down} of {}", telemetry.wheels_down.len())),
    ]
}

impl Trace {
    pub(super) fn push(&mut self, thing: &str, (epoch, tick, rate, speed): (u64, u64, f64, f32)) {
        if self.subject.as_ref().is_none_or(|(e, id)| *e != epoch || id != thing)
            || self.points.back().is_some_and(|(t, _)| *t > tick) || rate != self.rate {
            *self = Self { subject: Some((epoch, thing.into())), rate, from: tick, ..Self::default() };
        }
        if self.points.back().is_some_and(|(t, _)| *t == tick) { return; }
        while self.points.front().is_some_and(|(t, _)| (tick - t) as f64 > rate * SECONDS) {
            self.points.pop_front();
        }
        self.points.push_back((tick, speed));
    }

    pub(super) fn draw(&mut self, ui: &Ui, area: Area, fresh: bool, telemetry: Option<DriveTelemetry>) {
        let mut dock = Dock::new(ui, area);
        dock.top(size::PANE_TITLE, |title| {
            let _ = pane::Title {
                id: "drive-readings-title", words: "While driving", focused: ui.is_window_focused(), pin: pane::Pin::None,
                menu: false, closes: false, moves: false, fills: false, key: Bound::None,
            }.show(ui, title.width());
        });
        let paused = self.frozen.is_some();
        let elapsed = self.frozen.as_ref().and_then(|(samples, picked)| samples.get(*picked))
            .or_else(|| self.points.back())
            .map(|(tick, _)| format!("{:.2} s", (tick - self.from) as f64 / self.rate));
        let right = elapsed.as_ref().map_or(0.0, |time| ui.calc_text_size(time)[0].ceil() + size::ICON + space::ICON + space::WORD);
        let mut freeze = false;
        let mut clear = false;
        dock.top(size::PANE_TOOLS, |head| bar::pane_tools(ui, head.width(), right, |end| match end {
            bar::End::Left => {
                let (icon, label) = if paused { (Icon::Play, "Resume") } else { (Icon::Pause, "Freeze") };
                freeze = Tool::new("trace-hold", icon, label, "Hold this trace for inspection while driving continues")
                    .off(self.points.is_empty().then_some("Waiting for a vehicle speed sample")).show(ui);
                bar::next(ui);
                clear = Tool::new("trace-clear", Icon::Refresh, "Clear", "Forget the last eight seconds of readings").show(ui);
                bar::gap(ui);
                bar::said(ui, "Last 8 s");
            }
            bar::End::Right => {
                if let Some(time) = &elapsed {
                    let [x, y] = ui.cursor_screen_pos();
                    bar::action_group_spaced(ui, space::ICON, |row| {
                        row.item(size::ICON, |ui| {
                            icon::draw_at(ui, Icon::Clock, [x, mid(y, size::TOOL, size::ICON)], size::ICON, 1.0);
                            ui.dummy([size::ICON, size::TOOL]);
                        });
                        row.item(ui.calc_text_size(time)[0].ceil(), |ui| bar::said(ui, time));
                    });
                }
            }
        }));
        if clear {
            *self = Self::default();
            return;
        }
        if freeze {
            self.frozen = if paused { None } else { Some((self.points.iter().copied().collect(), self.points.len().saturating_sub(1))) };
        }
        dock.top(size::DRIVE_GRAPH, |graph| self.graph(ui, graph, fresh));
        for (i, (name, value)) in telemetry.map(told).into_iter().flatten().enumerate() {
            dock.top(size::row(), |line| {
                Row::new(&format!("trial-reading-{i}"), name).list().note(&value).show_width(ui, line.width());
            });
        }
    }

    fn graph(&mut self, ui: &Ui, area: Area, fresh: bool) {
        let (samples, picked) = if let Some((samples, picked)) = &self.frozen {
            (samples.as_slice(), Some(*picked))
        } else {
            (&*self.points.make_contiguous(), None)
        };
        let Some(&(end, speed)) = samples.last() else {
            feedback::message(ui, Level::Info, "Waiting for speed from the vehicle", area.width());
            return;
        };
        let speed = picked.map_or(speed, |i| samples[i].1);
        let reading = if fresh || picked.is_some() { format!("{:.0} km/h", kmh(speed)) } else { "Waiting for a fresh reading".into() };
        let points: Vec<_> = samples.iter().map(|&(tick, speed)| Point {
            x: -(((end - tick) as f64 / self.rate) as f32), y: kmh(speed), marked: false, within: None,
        }).collect();

        let style = Style::Speed;
        let mut row = Dock::new(ui, area);
        row.left(Len::Part { share: 0.25, least: size::LABEL_W, most: size::FORM_LABEL_W }, |cell| {
            let pitch = style.height() - size::ROW;
            cell.stick(Stick::Top, [cell.width(), pitch]).draw(ui, |line| {
                let [r, g, b, _] = t::LINK;
                Row::new("trial-speed-reading", "Speed").list().pitch(pitch).swatch([r, g, b]).note(&reading)
                    .does("Vehicle speed from the game").show_width(ui, line.width());
            });
        });
        let age = -points[0].x;
        let first = if age.fract() == 0.0 { format!("{age:.0} s ago") } else { format!("{age:.1} s ago") };
        let chart = Plot {
            id: "trial-speed", name: "Speed", does: "Freeze the trace and pick a tick with the pointer or arrows",
            points: &points, others: &[], level: None, ends: None,
            value: &|v| format!("{v:.1}"),
            said: &|i| format!("Tick {} · {:.1} km/h · {:.2} units/s", samples[i].0, points[i].y, samples[i].1),
            feet: [&first, if picked.is_some() { "Held" } else { "Live" }],
        };
        let Some((next, resume, clear)) = row.fill(|plot| {
            let hit = chart.show_trace(ui, plot.width(), picked, style);
            let mut resume = false;
            let mut clear = false;
            if let Some(_menu) = menu::context(ui, "trace-options", &hit.at) {
                resume = menu::MenuRow::new("trace-unfreeze", "Resume").does("Show the newest speed sample")
                    .off((picked.is_none() && hit.picked.is_none()).then_some("Already following the vehicle")).show(ui);
                clear = menu::MenuRow::new("trace-reset", "Clear").does("Discard this speed history").show(ui);
                menu::MenuRow::new("trial-follow", "Follow").does("Look back at the driver").off(Some("The game has no front-left trial camera")).show(ui);
                menu::MenuRow::new("trial-contact", "Contacts").does("Show the contact points").off(Some("The game does not report wheel contacts")).show(ui);
            }
            (hit.picked, resume, clear)
        }) else { return };
        if clear {
            *self = Self::default();
        } else if resume {
            self.frozen = None;
        } else if let Some(i) = next {
            self.frozen = Some((samples.to_vec(), i));
        }
    }
}

#[test]
fn history_uses_simulation_time_and_the_current_subject_only() {
    let mut trace = Trace::default();
    for tick in 0..=300 {
        trace.push("a", (1, tick, 30.0, 2.0));
        trace.push("a", (1, tick, 30.0, 2.0));
    }
    assert_eq!(trace.from, 0);
    assert_eq!(trace.points.front().unwrap().0, 60);
    assert_eq!(trace.points.len(), 241);
    trace.push("b", (1, 301, 30.0, 3.0));
    assert_eq!(trace.points.len(), 1);
    trace.push("b", (2, 1, 60.0, 4.0));
    assert_eq!(trace.points.front(), Some(&(1, 4.0)));
    assert_eq!(trace.from, 1);
}
