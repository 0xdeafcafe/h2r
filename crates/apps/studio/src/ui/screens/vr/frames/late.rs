//! Late pictures in display order, or by the value of a column. Sorting
//! never changes the frame order used by the chart and navigation keys.

use std::cmp::Ordering;

use agent_proto_vr::{VrHop, VrLane, VrLate, VrWhy};
use dear_imgui_rs::{ListClipper, Ui};

use super::{View, ms};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column, TableRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Table {
    sorted: Option<(usize, bool)>,
    revealed: Option<u64>,
}

fn stage(why: VrWhy) -> &'static str {
    match why {
        VrWhy::Held { hop, .. } => hop.name(),
        VrWhy::LetGo { end, .. } => end.words(),
        VrWhy::NoFrame { .. } => "No new frame started",
        VrWhy::Unknown => "Cause unknown",
    }
}

/// A gap before the game started drawing is not time spent in a stage.
fn times(why: VrWhy) -> Option<[f32; 3]> {
    match why {
        VrWhy::Held { ms, usual, .. } => Some([ms, usual, ms - usual]),
        _ => None,
    }
}

fn cells(late: &VrLate) -> [String; 7] {
    let lane = late.why.lane().map_or("", VrLane::name);
    let [took, usual, extra] = times(late.why).map(|[took, usual, extra]| {
        let sign = if extra >= 0.0 { '+' } else { '-' };
        [
            format!("{} ms", ms(Some(took))),
            format!("{} ms", ms(Some(usual))),
            format!("{sign}{} ms", ms(Some(extra.abs()))),
        ]
    }).unwrap_or_default();
    [late.frame.to_string(), lane.into(), stage(late.why).into(), took, usual, extra, late.missed.to_string()]
}

fn order(a: &VrLate, b: &VrLate, by: usize, ascending: bool) -> Ordering {
    let cmp = match by {
        0 => a.frame.cmp(&b.frame),
        1 => a.why.lane().map(VrLane::name).cmp(&b.why.lane().map(VrLane::name)),
        2 => stage(a.why).cmp(stage(b.why)),
        3..=5 => match (times(a.why), times(b.why)) {
            (Some(a), Some(b)) => a[by - 3].total_cmp(&b[by - 3]),
            // Unmeasured stages follow all measurements in either direction.
            (None, Some(_)) => return Ordering::Greater,
            (Some(_), None) => return Ordering::Less,
            (None, None) => Ordering::Equal,
        },
        _ => a.missed.cmp(&b.missed),
    };
    if ascending { cmp } else { cmp.reverse() }
}

/// Highest rate affects delivery and decoding. Edge detail affects GPU
/// work and encoding. Neither can speed up the game's own simulation.
fn setting(why: VrWhy, stand_in: bool) -> Result<bool, &'static str> {
    suggestion(why.lane(), matches!(why, VrWhy::Held { hop: VrHop::Gpu, .. }), stand_in)
}

pub(super) fn suggestion(lane: Option<VrLane>, gpu: bool, stand_in: bool) -> Result<bool, &'static str> {
    match lane {
        Some(VrLane::Network | VrLane::Headset) if stand_in => Err("The stand-in simulates transit and display"),
        Some(VrLane::Network | VrLane::Headset) => Ok(true),
        Some(VrLane::Encoder) => Ok(false),
        Some(VrLane::Game) if gpu => Ok(false),
        _ => Err("These timings do not point to a setting"),
    }
}

pub(super) fn setting_menu(ui: &Ui, suggestion: Result<bool, &'static str>) -> Option<bool> {
    let name = match suggestion {
        Ok(true) => "Show Highest rate",
        Ok(false) => "Show Edge detail",
        Err(_) => "Show suggested setting",
    };
    let show = MenuRow::new("vr-stage-focus", name).does("Finds the setting in Comfort without changing it").off(suggestion.err()).show(ui);
    suggestion.ok().filter(|_| show)
}

impl Table {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>) -> Option<bool> {
        let (ui, [w, h]) = (cx.ui, cx.room);
        let told = cx.app.vr_desk.frames.told();
        let late = &told.judged.late;
        if late.is_empty() {
            self.revealed = None;
            let (icon, words, hint) = if told.judged.pictures < 2 {
                (Icon::Measure, "Waiting for picture gaps", "Open a saved measurement or start a VR test")
            } else {
                (Icon::Done, "No late pictures", "No measured gap exceeded one and a half refreshes")
            };
            feedback::empty(ui, "vr-none-late", icon, words, hint, None, [w, h]);
            return None;
        }
        let area = Area::here(ui, [w, h]);
        let mut dock = Dock::new(ui, area);
        let part = |share, most| Len::Part { share, least: size::VALUE_ROW_INLINE, most };
        let [frame, location, time, usual, extra, missed] = size::VR_LATE_COLUMNS;
        let lengths = [
            part(0.105, frame),
            part(0.136, location),
            Len::REST,
            part(0.122, time),
            part(0.122, usual),
            part(0.127, extra),
            part(0.136, missed),
        ];
        let titles = ["Frame", "Where", "Stage", "Time", "Usual", "Extra", "Missed"];
        let columns: Vec<_> = titles.into_iter().zip(area.columns(&lengths, 0.0)).map(|(title, area)| {
            Column { title, width: area.width(), right: !matches!(title, "Where" | "Stage") }
        }).collect();
        let sort = dock.top(size::BAND, |_| row::table_head(ui, "vr-late-by", &columns, self.sorted)).flatten();
        if let Some(by) = sort {
            row::sort_by(&mut self.sorted, by);
        }
        let mut rows: Vec<_> = late.iter().collect();
        if let Some((by, ascending)) = self.sorted {
            rows.sort_by(|a, b| order(a, b, by, ascending));
        }
        let picked = cx.app.vr_desk.frames.picked;
        let reveal = sort.is_some() || self.revealed != picked;
        self.revealed = picked;
        let mut focus = None;
        dock.rest().scroll(ui, "##vr-late", |column| column.put(|_| {
            let pitch = TableRow::Dense.height();
            let mut clip = ListClipper::new(rows.len()).items_height(pitch).begin(ui);
            if reveal && let Some(i) = rows.iter().position(|l| Some(l.n) == picked) {
                clip.include_item_by_index(i);
            }
            for i in clip.iter() {
                let late = rows[i];
                let selected = Some(late.n) == picked;
                let id = format!("vr-late-{}", late.n);
                let name = format!("Frame {} · {} ms gap", late.frame, ms(Some(late.gap_ms)));
                let why = late.why.words();
                let tip = Tip::new(&name, "Inspect this frame and its four timing tracks").note(&why);
                let text = cells(late);
                let hit = TableRow::Dense.drawn(ui, &id, &tip, &columns, selected, cx.focused, |n, at, width, ink| {
                    row::cell(ui, &columns[n], at, width, pitch, ink, &text[n]);
                });
                if selected && reveal {
                    ui.set_scroll_here_y(0.5);
                }
                let asked = hit.asks_menu(ui);
                if hit.clicked || asked {
                    cx.app.vr_desk.view = View::Speed;
                    cx.app.vr_desk.frames.pick(Some(late.n));
                    self.revealed = Some(late.n);
                }
                if let Some(_menu) = menu::context_at(ui, &id, hit.rect(), asked) {
                    focus = setting_menu(ui, setting(late.why, told.stand_in));
                }
            }
        }));
        focus
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto_vr::VrFrameEnd;

    fn late(why: VrWhy) -> VrLate {
        VrLate { n: 9, frame: 109, gap_ms: 27.8, missed: 1, why }
    }

    fn encode(ms: f32, usual: f32) -> VrWhy {
        VrWhy::Held { hop: VrHop::Encode, ms, usual }
    }

    #[test]
    fn a_stage_uses_its_own_time_and_median() {
        assert_eq!(cells(&late(encode(14.6, 3.1))), ["109", "Encoder", "Encode", "14.6 ms", "3.1 ms", "+11.5 ms", "1"]);
    }

    #[test]
    fn a_lost_frame_or_late_start_has_no_stage_time() {
        let lost = VrWhy::LetGo { end: VrFrameEnd::Busy, frames: 1 };
        assert_eq!(cells(&late(lost))[1], "Headset");
        for why in [lost, VrWhy::NoFrame { ms: 14.0, most: Some((VrHop::Gpu, 4.0)) }, VrWhy::Unknown] {
            assert!(cells(&late(why))[3..6].iter().all(String::is_empty));
        }
    }

    #[test]
    fn numeric_order_uses_the_column_and_keeps_missing_times_last() {
        let (a, b, c) = (late(encode(10.0, 7.0)), late(encode(8.0, 3.0)), late(VrWhy::Unknown));
        assert_eq!(order(&a, &b, 3, true), Ordering::Greater);
        assert_eq!(order(&a, &b, 4, false), Ordering::Less);
        assert_eq!(order(&a, &b, 5, true), Ordering::Less);
        for col in 3..=5 {
            assert_eq!(order(&c, &a, col, true), Ordering::Greater);
            assert_eq!(order(&c, &a, col, false), Ordering::Greater);
        }
    }

    #[test]
    fn simulated_link_times_never_suggest_a_real_rate_change() {
        let link = VrWhy::Held { hop: VrHop::Link, ms: 15.0, usual: 2.0 };
        assert!(setting(link, true).is_err());
        assert_eq!(setting(link, false), Ok(true));
        assert_eq!(setting(encode(11.0, 3.0), true), Ok(false));
        assert!(setting(VrWhy::Unknown, false).is_err());
    }
}
