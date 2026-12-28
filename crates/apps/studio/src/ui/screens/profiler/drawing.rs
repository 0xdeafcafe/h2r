//! One frame's drawing, by pass, with what each costs the GPU, and what
//! the game holds: its memory, its counts, its pictures' targets and its
//! threads.

use perf_recording::Recording;

use super::{bytes, count, ms, part, run, words_row};
use crate::app::profiler::Reader;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::{feedback, row};
use crate::ui::shell::Cx;

pub(super) struct Drawing {
    pass: Option<u64>,
    counts: bool,
    targets: bool,
    threads: bool,
}

impl Default for Drawing {
    fn default() -> Self {
        Self { pass: None, counts: true, targets: true, threads: true }
    }
}

/// What the GPU took a frame over the stages named in `stages`, which a
/// pass and the GPU's own list both name. `None` when none was timed.
fn gpu_ms(r: &Recording, stages: &[String]) -> Option<f64> {
    if r.gpu_frames <= 0.0 {
        return None;
    }
    let timed: Vec<f64> = r.stages.iter().filter(|s| stages.contains(&s.name)).map(|s| s.total_ms / r.gpu_frames).collect();
    (!timed.is_empty()).then(|| timed.iter().sum())
}

/// The formats of the pictures a pass read, the most used first.
fn formats(textures: &std::collections::BTreeMap<String, u64>) -> String {
    let mut all: Vec<(&String, &u64)> = textures.iter().collect();
    all.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    all.iter().map(|(name, n)| format!("{name} {}", count(**n))).collect::<Vec<_>>().join(", ")
}

/// A count or a size of the game's census, by its name.
fn census(name: &str, v: f64) -> String {
    if name.ends_with("_bytes") || name == "bytes" { bytes(v.max(0.0) as u64) } else if v.fract() == 0.0 { count(v.max(0.0) as u64) } else { format!("{v:.2}") }
}

impl Drawing {
    pub(super) fn passes(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let p = &cx.app.profiler;
        let why = p.trouble(Reader::Drawing).map(crate::plain::told);
        let Some((r, d)) = p.showing().and_then(|r| Some((r, r.drawing.as_ref()?))) else {
            let act = p.paired().then_some(("Look at one frame", "Asks the game for the next frame's passes and draws"));
            let hint = why.as_deref().unwrap_or("Every draw of a frame is listed only when it is asked for");
            if dock.fill(|area| feedback::empty(ui, "profiler-no-drawing", Icon::Mesh, "No frame has been looked at", hint, act, area.size())).unwrap_or(false) {
                run(cx.app, super::Does::Look);
            }
            return;
        };
        let triangles = d.triangles.map_or_else(|| "triangles not known: the game did not list every draw".to_owned(), |n| format!("{} triangles", count(n)));
        let title = format!("Frame {}: {} draws in {} passes, {} vertices, {triangles}", d.number, count(d.draws), d.passes.len(), count(d.vertices));
        dock.top(size::BAND, |bar| words_row(ui, bar, &title, t::TEXT));
        let words = why.map_or_else(
            || "Triangles are counted from the draws, those of no size too. GPU time is a mean over every frame timed, by the stages a pass names.".to_owned(),
            |why| format!("The last look found nothing: {why}"),
        );
        dock.top(size::BAND, |bar| words_row(ui, bar, &words, t::LABEL));
        let columns = [("Pass", 0.0), ("On", size::FORM_INLINE_MIN), ("Draws", size::VALUE_ROW_INLINE), ("Triangles", size::DIALOG_BUTTON[0]), ("Vertices", size::DIALOG_BUTTON[0]), ("GPU, ms", size::VALUE_ROW_INLINE), ("Blended", size::VALUE_ROW_INLINE), ("Pictures", size::LEFT.1[0])]
            .map(|(title, width)| row::Column { title, width, right: matches!(title, "Draws" | "Triangles" | "Vertices" | "GPU, ms" | "Blended") });
        // They stand in the order they are drawn, which is what they are
        // read for: a column pressed changes nothing.
        dock.top(size::BAND, |_| row::table_head(ui, "profiler-passes", &columns, None));
        let mut picked = self.pass;
        dock.rest().scroll(ui, "##profiler-pass-rows", |column| column.put(|_| {
            for pass in &d.passes {
                let name = if pass.stages.is_empty() { format!("Pass {}", pass.index) } else { pass.stages.join(", ") };
                let cells = [
                    name,
                    pass.target.clone(),
                    count(pass.draws),
                    pass.triangles.map_or_else(|| "-".to_owned(), count),
                    count(pass.vertices),
                    gpu_ms(r, &pass.stages).map_or_else(|| "-".to_owned(), ms),
                    count(pass.blended),
                    formats(&pass.textures),
                ];
                let cells = cells.each_ref().map(String::as_str);
                let on = row::table_row(ui, &format!("profiler-pass-{}", pass.index), &columns, &cells, picked == Some(pass.index), cx.focused, None);
                if on.clicked {
                    picked = Some(pass.index);
                }
            }
        }));
        self.pass = picked;
    }

    pub(super) fn held(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let Some(r) = cx.app.profiler.showing() else { return };
        let words = match (r.memory.last(), r.memory.first()) {
            (Some(now), Some(then)) => {
                let grew = now.bytes as i64 - then.bytes as i64;
                let sign = if grew < 0 { "-" } else { "+" };
                format!("The game holds {}, at most {} so far, {sign}{} since the first of these frames", bytes(now.bytes), bytes(now.peak), bytes(grew.unsigned_abs()))
            }
            _ => "The game has not said how much memory it holds".to_owned(),
        };
        dock.top(size::BAND, |bar| words_row(ui, bar, &words, t::TEXT));
        dock.top(size::BAND, |bar| words_row(ui, bar, "No one says how much memory a tag's picture takes on the GPU: the game counts them together.", t::LABEL));
        let two = |a, b| [row::Column { title: a, width: 0.0, right: false }, row::Column { title: b, width: size::LIST_SIDE_MIN, right: true }];
        dock.rest().scroll(ui, "##profiler-held", |column| column.put(|_| {
            let line = |id: &str, columns: &[row::Column<'_>], cells: &[&str]| {
                row::table_row(ui, &format!("profiler-held-{id}"), columns, cells, false, cx.focused, None);
            };
            part(ui, "profiler-counts", "What it holds", &r.census.len().to_string(), &mut self.counts, || {
                for (name, v) in &r.census {
                    line(name, &two("Name", "Amount"), &[&name.replace('_', " "), &census(name, *v)]);
                }
            });
            let whole: u64 = r.targets.values().sum();
            part(ui, "profiler-targets", "The renderer's targets", &bytes(whole), &mut self.targets, || {
                for (name, n) in &r.targets {
                    line(&format!("target-{name}"), &two("Name", "Size"), &[&name.replace('_', " "), &bytes(*n)]);
                }
            });
            let cpu = r.cpu.map_or_else(String::new, |c| format!("{c:.0}% of one core"));
            part(ui, "profiler-cpu", "Its threads", &cpu, &mut self.threads, || {
                let columns = [("Name", 0.0, false), ("Threads", size::VALUE_ROW_NUMBER, true), ("Of one core", size::COMBO_MIN, true)].map(|(title, width, right)| row::Column { title, width, right });
                for th in &r.threads {
                    line(&format!("thread-{}", th.name), &columns, &[&th.name, &th.count.to_string(), &format!("{:.1}%", th.cpu)]);
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use perf_recording::Stage;

    use super::*;

    #[test]
    fn a_pass_costs_what_its_own_stages_do() {
        let stage = |name: &str, total_ms| Stage { name: name.into(), path: format!("0/main/{name}"), total_ms };
        let r = Recording { gpu_frames: 10.0, stages: vec![stage("world", 30.0), stage("sky", 10.0)], ..Recording::default() };
        assert_eq!(gpu_ms(&r, &["world".into()]), Some(3.0));
        assert_eq!(gpu_ms(&r, &["world".into(), "sky".into()]), Some(4.0));
        assert_eq!(gpu_ms(&r, &["glass".into()]), None, "not timed is not free");
        assert_eq!(gpu_ms(&Recording::default(), &["world".into()]), None);
    }

    #[test]
    fn a_census_row_is_a_size_or_a_count_by_its_name() {
        assert_eq!(census("texture_bytes", 2048.0), "2.0 KiB");
        assert_eq!(census("textures", 12345.0), "12,345");
        assert_eq!(formats(&[("dxt1".to_owned(), 3), ("a8r8g8b8".to_owned(), 9)].into()), "a8r8g8b8 9, dxt1 3");
    }
}
