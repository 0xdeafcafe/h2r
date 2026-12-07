//! The VR **Performance** view: headline numbers, a sparkline per metric
//! over the last 60 s, the stage waterfall, the counters, the bottleneck
//! and Record / Copy summary (docs/apps/studio/game-view.md, "Enable VR";
//! data in `play::vr_perf`).
use std::ffi::CString;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use agent_proto_vr::VrStreamStatus;
use dear_imgui_rs::{Ui, sys};

use crate::app::App;
use crate::play::vr_perf::{Metric, WINDOW_MS};
use crate::theme;
use crate::ui::controls;

/// The six stages in order, with the colour each segment takes.
const STAGE_COLOURS: [[f32; 4]; 6] = [theme::INFO, theme::ACCENT, theme::OK, theme::FAINT, theme::WARN, theme::ERROR];

impl super::PlayUi {
    /// The view's body; the caller has already opened its fold.
    pub(super) fn vr_perf(&mut self, ui: &Ui, app: &mut App) {
        self.play.vr.perf.touch(Instant::now());
        let Some(status) = self.play.vr.perf.latest().cloned() else {
            controls::readout(ui, "Waiting for the first samples...", None);
            self.vr_perf_actions(ui, app);
            return;
        };
        headline(ui, &status);
        if let Some(line) = self.play.vr.perf.bottleneck_line() {
            ui.text_colored(theme::WARN, line);
        }
        let times = self.play.vr.perf.times();
        let mut missing = Vec::new();
        for metric in Metric::ALL {
            let series = self.play.vr.perf.series(metric);
            match crate::play::vr_perf::stats(&series) {
                Some(s) => {
                    ui.text(format!("{}  {:.1} {}", metric.label(), s.latest, metric.unit()));
                    ui.same_line();
                    ui.text_disabled(format!("mean {:.1}  max {:.1}", s.mean, s.max));
                    spark(ui, &times, &series);
                }
                None => missing.push(metric.label()),
            }
        }
        if !missing.is_empty() {
            controls::readout(ui, &format!("Not reported: {}", missing.join(", ")), None);
        }
        theme::section(ui, "Stages");
        waterfall(ui, &status);
        theme::section(ui, "Counters");
        counters(ui, &status);
        self.vr_perf_actions(ui, app);
    }

    fn vr_perf_actions(&mut self, ui: &Ui, app: &mut App) {
        let recording = self.play.vr.perf.recording().is_some();
        if recording {
            if controls::action(ui, "Stop record", "vr-perf-stop") {
                self.play.vr.perf.stop_recording();
            }
        } else if controls::action(ui, "Record", "vr-perf-record") {
            let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            if let Err(why) = self.play.vr.perf.start_recording(&app.data_root(), secs) {
                self.play.vr.perf.say(why, true);
            }
        }
        ui.set_item_tooltip("Save each sample as a JSON line under Studio's data folder, until stopped");
        ui.same_line();
        if controls::action(ui, "Copy summary", "vr-perf-copy") {
            set_clipboard(ui, &self.play.vr.perf.summary());
            self.play.vr.perf.say("Summary copied", false);
        }
        let perf = &self.play.vr.perf;
        if !perf.line.is_empty() {
            if perf.error {
                ui.text_colored(theme::WARN, &perf.line);
            } else {
                controls::readout(ui, &perf.line, None);
            }
        }
    }
}

fn headline(ui: &Ui, s: &VrStreamStatus) {
    let p = &s.perf;
    let cell = |v: Option<f32>, unit: &str| v.map_or(format!("- {unit}"), |v| format!("{v:.1} {unit}"));
    ui.text(cell(p.frames.stream_fps, "fps"));
    ui.same_line();
    ui.text(cell(Metric::Latency.of(s), "ms"));
    ui.same_line();
    ui.text(cell(p.encoding.actual_mbps, "Mbit/s"));
    ui.same_line();
    ui.text(format!("{:.1} drops/s", p.frames.dropped_per_s + p.frames.skipped_per_s));
    let route = p.transport.route.as_deref().unwrap_or("no client");
    let codec = p.encoding.codec.as_deref().unwrap_or("-");
    let eye = match (p.encoding.eye_width, p.encoding.eye_height) {
        (Some(w), Some(h)) => format!("{w}x{h}"),
        _ => "-".into(),
    };
    let target = p.encoding.target_mbps.map_or("-".into(), |m| format!("{m:.0}"));
    ui.text_disabled(format!("{codec} {eye} per eye · target {target} Mbit/s · {route} · {} keyframes", p.encoding.keyframes_total));
}

/// A sparkline of `series` against time, newest at the right, over the
/// whole window.
fn spark(ui: &Ui, times: &[u64], series: &[Option<f32>]) {
    let width = ui.content_region_avail()[0].max(80.0);
    let height = 28.0;
    let [x0, y0] = ui.cursor_screen_pos();
    let (x1, y1) = (x0 + width, y0 + height);
    let paint = theme::paint();
    paint.add_rect([x0, y0], [x1, y1], theme::PANEL).filled(true).build();
    let hi = series.iter().filter_map(|v| *v).fold(0.0_f32, f32::max).max(1e-3) * 1.1;
    let end = times.last().copied().unwrap_or(0);
    let points: Vec<[f32; 2]> = times
        .iter()
        .zip(series)
        .filter_map(|(t, v)| {
            let age = end.saturating_sub(*t).min(WINDOW_MS) as f32 / WINDOW_MS as f32;
            Some([x1 - age * width, y1 - (v.as_ref()? / hi).clamp(0.0, 1.0) * (height - 2.0) - 1.0])
        })
        .collect();
    if points.len() >= 2 {
        paint.add_polyline(points, theme::ACCENT).thickness(1.5).build();
    }
    ui.dummy([width, height]);
}

/// The stages as one stacked bar of medians, then a row each: the median's
/// bar and a tick at the 95th percentile.
fn waterfall(ui: &Ui, s: &VrStreamStatus) {
    let t = &s.timing;
    let stages = [("draw", t.draw), ("gpu", t.gpu), ("readback", t.readback), ("copy", t.copy), ("encode", t.encode), ("send", t.send)];
    let total: f32 = stages.iter().filter_map(|(_, ms)| ms.p50).sum();
    if total <= 0.0 {
        controls::readout(ui, "No timing window yet", None);
        return;
    }
    let width = ui.content_region_avail()[0].max(80.0);
    let [x0, y0] = ui.cursor_screen_pos();
    let paint = theme::paint();
    let mut x = x0;
    for (i, (_, ms)) in stages.iter().enumerate() {
        let w = ms.p50.unwrap_or(0.0) / total * width;
        paint.add_rect([x, y0], [x + w, y0 + 16.0], STAGE_COLOURS[i]).filled(true).build();
        x += w;
    }
    ui.dummy([width, 18.0]);
    ui.text_disabled(format!("p50 total {total:.1} ms; whole path p50 {}", t.total.p50.map_or("-".into(), |v| format!("{v:.1} ms"))));
    let scale = stages.iter().filter_map(|(_, ms)| ms.p95.or(ms.p50)).fold(0.0_f32, f32::max).max(1e-3);
    for (i, (name, ms)) in stages.iter().enumerate() {
        let [rx, ry] = ui.cursor_screen_pos();
        let bar = (width - 150.0).max(40.0);
        let paint = theme::paint();
        if let Some(p50) = ms.p50 {
            paint.add_rect([rx + 70.0, ry + 3.0], [rx + 70.0 + p50 / scale * bar, ry + 13.0], STAGE_COLOURS[i]).filled(true).build();
        }
        if let Some(p95) = ms.p95 {
            let tx = rx + 70.0 + p95 / scale * bar;
            paint.add_line([tx, ry + 1.0], [tx, ry + 15.0], theme::TEXT).thickness(1.5).build();
        }
        ui.text(name);
        ui.same_line_with_pos(bar + 78.0);
        match (ms.p50, ms.p95) {
            (Some(a), Some(b)) => ui.text_disabled(format!("{a:.1} / {b:.1} ms")),
            _ => ui.text_disabled("-"),
        }
    }
}

fn counters(ui: &Ui, s: &VrStreamStatus) {
    let (t, z, p) = (&s.timing, &s.stream, &s.perf);
    for line in [
        format!("Encoder inbox replaced {} · ring skipped {} · eye frames skipped {} (last second)", t.encoder_slot_replaced, t.ring_skipped, t.eye_frames_skipped),
        format!("Dropped since open: ring {} · records {} · HUD {} · landed {}", z.dropped_ring, z.dropped_pending, z.dropped_hud, z.dropped_landed),
        format!("Send stalls {} (window {}) · backlog {} KB · encoder queue {}", p.transport.send_stalls_total, p.transport.send_stalls, p.transport.send_backlog_bytes / 1024, p.encoding.encoder_queue_depth),
        format!(
            "Frame interval p50 {} · p99 {} · p99-p50 {} ms",
            fmt(p.frames.interval_p50_ms),
            fmt(p.frames.interval_p99_ms),
            fmt(p.frames.interval_p99_minus_p50_ms)
        ),
        format!(
            "Process {} % CPU (guest {}, render {}, encoder {}, sender {}) · {} MB resident · GPU stage {} ms",
            fmt(p.process.cpu_percent),
            fmt(p.process.guest_cpu_percent),
            fmt(p.process.render_cpu_percent),
            fmt(p.process.encoder_cpu_percent),
            fmt(p.process.sender_cpu_percent),
            p.process.resident_bytes.map_or("-".into(), |b| (b / (1024 * 1024)).to_string()),
            fmt(p.process.gpu_ms)
        ),
        format!(
            "Headset decode {} ms · display {} ms · fps {} · refresh {} Hz",
            fmt(p.transport.client_decode_ms),
            fmt(p.transport.client_display_ms),
            fmt(p.transport.client_fps),
            fmt(p.transport.client_display_hz)
        ),
    ] {
        ui.text_wrapped(line);
    }
}

fn fmt(v: Option<f32>) -> String {
    v.map_or("-".into(), |v| format!("{v:.1}"))
}

fn set_clipboard(ui: &Ui, text: &str) {
    if let Ok(text) = CString::new(text) {
        // SAFETY: the owned C string outlives the synchronous clipboard call.
        ui.with_bound_context(|| unsafe { sys::igSetClipboardText(text.as_ptr()) });
    }
}
