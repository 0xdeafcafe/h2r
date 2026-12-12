//! The VR workspace's **Performance** tab: headline numbers with a
//! sparkline each over the last 60 s, drops and jitter, the stage
//! waterfall, the slowest stage, the process at the foot and Record / Copy
//! summary (docs/apps/studio/game-view.md, "Enable VR"; data in
//! `play::vr_perf`).
use std::ffi::CString;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use agent_proto_vr::{VrStreamStatus, bottleneck};
use dear_imgui_rs::{Ui, sys};

use crate::app::App;
use crate::play::vr_perf::{Metric, WINDOW_MS};
use crate::theme::{self, Fonts};
use crate::ui::controls;

/// The six stages in order: the name the game gives, the words shown and
/// the colour each segment takes.
const STAGES: [(&str, &str, [f32; 4]); 6] = [
    ("draw", "Draw", theme::INFO),
    ("gpu", "GPU", theme::ACCENT),
    ("readback", "Read back", theme::STAGE_READBACK),
    ("copy", "Copy", theme::FAINT),
    ("encode", "Encode", theme::WARN),
    ("send", "Send", theme::OK),
];

impl super::PlayUi {
    /// The tab's body.
    pub(super) fn vr_perf(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        self.play.vr.perf.touch(Instant::now());
        let current = self.play.is_paired() && self.play.vr.on();
        let Some(status) = self.play.vr.perf.latest().filter(|_| current).cloned() else {
            ui.dummy([0.0, 6.0]);
            let line = if !self.play.is_paired() {
                "Start a VR test to see how the headset's picture keeps up."
            } else if !self.play.vr.on() {
                "Turn VR on to measure the headset's stream."
            } else {
                "Waiting for the first numbers from the game."
            };
            controls::readout(ui, line, None);
            if self.play.vr.perf.recording().is_some() && controls::ghost(ui, "Stop recording numbers", "vr-perf-stop") {
                self.play.vr.perf.stop_recording();
            }
            return;
        };
        ui.dummy([0.0, 4.0]);
        controls::readout(ui, "Recent samples (up to 60 seconds)", Some(theme::FAINT));
        let times = self.play.vr.perf.times();
        let cells = [
            (Metric::Fps, "Frame rate", "fps", theme::ACCENT),
            (Metric::Latency, "Latency", "ms", theme::INFO),
            (Metric::Mbps, "Bitrate", "Mbit/s", theme::OK),
        ];
        self.perf_cells(ui, fonts, &times, &cells, true);
        let small = [
            (Metric::Drops, "Drops", "a second", theme::WARN),
            (Metric::Jitter, "Jitter", "ms", theme::FAINT),
            (Metric::HeadsetFps, "Headset", "fps", theme::ACCENT),
        ];
        ui.dummy([0.0, 6.0]);
        self.perf_cells(ui, fonts, &times, &small, false);

        theme::group_header(ui, "Where a frame's time goes");
        waterfall(ui, &status);
        if let Some((stage, ms)) = bottleneck(&status.timing) {
            let words = STAGES.iter().find(|(n, ..)| *n == stage).map_or(stage, |(_, w, _)| *w);
            ui.dummy([0.0, 2.0]);
            ui.text_colored(theme::DIM, "Slowest:");
            ui.same_line();
            ui.text(format!("{words}, {ms:.1} ms median"));
        }
        if theme::fold(ui, "Details###vr-perf-details", false) {
            details(ui, &status);
        }
        self.perf_foot(ui, app, &status);
    }

    /// A row of three cells: the words, the number, its unit and a
    /// sparkline of the last minute.
    fn perf_cells(&self, ui: &Ui, fonts: &Fonts, times: &[u64], cells: &[(Metric, &str, &str, [f32; 4])], big: bool) {
        let width = ui.content_region_avail()[0];
        let gap = 10.0;
        let cell_w = ((width - gap * 2.0) / 3.0).floor();
        let [x0, y0] = ui.cursor_screen_pos();
        let mut bottom = y0;
        for (i, (metric, words, unit, colour)) in cells.iter().enumerate() {
            let x = x0 + i as f32 * (cell_w + gap);
            ui.set_cursor_screen_pos([x, y0]);
            let series = self.play.vr.perf.series(*metric);
            let stats = crate::play::vr_perf::stats(&series);
            {
                let _f = ui.push_font(fonts.caption);
                ui.text_colored(theme::DIM, words);
            }
            ui.set_cursor_screen_pos([x, ui.cursor_screen_pos()[1]]);
            let number = stats.map_or("-".to_owned(), |s| if s.latest >= 100.0 { format!("{:.0}", s.latest) } else { format!("{:.1}", s.latest) });
            {
                let _f = ui.push_font(if big { fonts.hero } else { fonts.title });
                ui.text(&number);
            }
            let [nx, ny] = ui.item_rect_max();
            let line = ui.text_line_height();
            theme::paint().add_text([nx + 4.0, ny - line - 2.0], theme::FAINT, unit);
            ui.set_cursor_screen_pos([x, ny + 4.0]);
            controls::sparkline(ui, cell_w, if big { 26.0 } else { 18.0 }, times, &series, WINDOW_MS, *colour);
            if let Some(s) = stats {
                if ui.is_item_hovered() {
                    ui.tooltip_text(format!("{words}: now {:.1}, mean {:.1}, max {:.1} over the last minute", s.latest, s.mean, s.max));
                }
            }
            bottom = bottom.max(ui.item_rect_max()[1]);
        }
        ui.set_cursor_screen_pos([x0, bottom + 4.0]);
        ui.dummy([0.0, 0.0]);
    }

    /// The process at the foot, and Record and Copy summary.
    fn perf_foot(&mut self, ui: &Ui, app: &mut App, s: &VrStreamStatus) {
        let p = &s.perf;
        ui.dummy([0.0, 6.0]);
        let [x, y] = ui.cursor_screen_pos();
        theme::paint().add_line([x, y], [x + ui.content_region_avail()[0], y], theme::RULE).build();
        ui.dummy([0.0, 6.0]);
        let mut parts = Vec::new();
        if let Some(cpu) = p.process.cpu_percent {
            parts.push(format!("CPU {cpu:.0}%"));
        }
        if let Some(b) = p.process.resident_bytes {
            parts.push(format!("Memory {:.1} GB", b as f64 / (1024.0 * 1024.0 * 1024.0)));
        }
        if let Some(bps) = p.transport.sent_bytes_per_s {
            parts.push(format!("Sent {:.0} Mbit/s", bps * 8.0 / 1e6));
        }
        if !parts.is_empty() {
            controls::readout(ui, &parts.join("   ·   "), None);
        }
        let recording = self.play.vr.perf.recording().is_some();
        if recording {
            if controls::ghost(ui, "Stop recording numbers", "vr-perf-stop") {
                self.play.vr.perf.stop_recording();
            }
        } else if controls::ghost(ui, "Record numbers", "vr-perf-record") {
            let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            if let Err(why) = self.play.vr.perf.start_recording(&app.data_root(), secs) {
                self.play.vr.perf.say(why, true);
            }
        }
        ui.set_item_tooltip("Save each sample as a line of JSON under Studio's data folder, until stopped");
        ui.same_line();
        if controls::ghost(ui, "Copy summary", "vr-perf-copy") {
            set_clipboard(ui, &self.play.vr.perf.summary());
            self.play.vr.perf.say("Summary copied", false);
        }
        let perf = &self.play.vr.perf;
        if !perf.line.is_empty() {
            let line = if perf.error { crate::play::vr_editor::plain_words(&perf.line) } else { perf.line.clone() };
            controls::readout(ui, &line, Some(theme::FAINT));
        }
    }
}

/// The stages as one stacked bar of medians, then a row each: the words,
/// the median's bar with a tick at the 95th percentile, and the numbers.
fn waterfall(ui: &Ui, s: &VrStreamStatus) {
    let t = &s.timing;
    let ms = [t.draw, t.gpu, t.readback, t.copy, t.encode, t.send];
    let total: f32 = ms.iter().filter_map(|m| m.p50).sum();
    if total <= 0.0 {
        controls::readout(ui, "No frames timed yet", None);
        return;
    }
    let width = ui.content_region_avail()[0];
    let [x0, y0] = ui.cursor_screen_pos();
    {
        let paint = theme::paint();
        let mut x = x0;
        for (i, m) in ms.iter().enumerate() {
            let w = m.p50.unwrap_or(0.0) / total * width;
            if w > 0.5 {
                paint.add_rect([x, y0], [x + w - 1.0, y0 + 10.0], STAGES[i].2).filled(true).build();
            }
            x += w;
        }
    }
    ui.dummy([width, 12.0]);
    let whole = t.total.p50.map_or(String::new(), |v| format!(", {v:.1} ms end to end"));
    controls::readout(ui, &format!("{total:.1} ms of stages{whole}"), Some(theme::FAINT));
    ui.dummy([0.0, 2.0]);
    let scale = ms.iter().filter_map(|m| m.p95.or(m.p50)).fold(0.0_f32, f32::max).max(1e-3);
    let name_w = 76.0;
    let num_w = 92.0;
    let bar = (width - name_w - num_w).max(40.0);
    for (i, m) in ms.iter().enumerate() {
        let [rx, ry] = ui.cursor_screen_pos();
        let h = ui.text_line_height_with_spacing() + 2.0;
        let mid = ry + ui.text_line_height() * 0.5;
        let paint = theme::paint();
        paint.add_circle([rx + 4.0, mid], 3.5, STAGES[i].2).filled(true).build();
        paint.add_text([rx + 14.0, ry], theme::DIM, STAGES[i].1);
        paint.add_rect([rx + name_w, mid - 3.0], [rx + name_w + bar, mid + 3.0], theme::faded(theme::RULE, 0.5)).rounding(3.0).filled(true).build();
        if let Some(p50) = m.p50 {
            paint.add_rect([rx + name_w, mid - 3.0], [rx + name_w + (p50 / scale * bar).max(2.0), mid + 3.0], STAGES[i].2).rounding(3.0).filled(true).build();
        }
        if let Some(p95) = m.p95 {
            let tx = rx + name_w + p95 / scale * bar;
            paint.add_line([tx, mid - 6.0], [tx, mid + 6.0], theme::TEXT).thickness(1.5).build();
        }
        let num = match (m.p50, m.p95) {
            (Some(a), Some(b)) => format!("{a:.1} / {b:.1} ms"),
            (Some(a), None) => format!("{a:.1} ms"),
            _ => "-".into(),
        };
        let nw = ui.calc_text_size(&num)[0];
        paint.add_text([rx + width - nw, ry], theme::TEXT, &num);
        drop(paint);
        ui.dummy([width, h]);
    }
    controls::readout(ui, "Median / 95th percentile; the tick marks the 95th.", Some(theme::FAINT));
}

/// The counters behind the headline, in a fold.
fn details(ui: &Ui, s: &VrStreamStatus) {
    let (t, z, p) = (&s.timing, &s.stream, &s.perf);
    let row = |name: &str, value: String| {
        ui.text_colored(theme::DIM, name);
        ui.same_line_with_pos(150.0);
        ui.text(value);
    };
    let eye = match (p.encoding.eye_width, p.encoding.eye_height) {
        (Some(w), Some(h)) => format!("{w} × {h} each eye"),
        _ => "-".into(),
    };
    row("Picture", format!("{} · {eye}", p.encoding.codec.as_deref().unwrap_or("-").to_ascii_uppercase()));
    row("Target bitrate", p.encoding.target_mbps.map_or("-".into(), |m| format!("{m:.0} Mbit/s")));
    row("Keyframes", p.encoding.keyframes_total.to_string());
    row("Frame gap", format!("{} median, {} at worst", ms(p.frames.interval_p50_ms), ms(p.frames.interval_p99_ms)));
    row("Ack round trip", ms(p.transport.ack_rtt_ms.p50));
    row("Send backlog", format!("{} KB, {} stalls", p.transport.send_backlog_bytes / 1024, p.transport.send_stalls_total));
    row("Encoder queue", p.encoding.encoder_queue_depth.to_string());
    row("Skipped", format!("{} replaced, {} ring, {} eye frames", t.encoder_slot_replaced, t.ring_skipped, t.eye_frames_skipped));
    row("Dropped", format!("{} ring, {} records, {} HUD", z.dropped_ring, z.dropped_pending, z.dropped_hud));
    row("Headset decode", ms(p.transport.client_decode_ms));
    row("Headset display", ms(p.transport.client_display_ms));
    row(
        "CPU by part",
        format!(
            "game {} · draw {} · encode {} · send {}",
            pct(p.process.guest_cpu_percent),
            pct(p.process.render_cpu_percent),
            pct(p.process.encoder_cpu_percent),
            pct(p.process.sender_cpu_percent)
        ),
    );
    row("GPU stage", ms(p.process.gpu_ms));
}

fn ms(v: Option<f32>) -> String {
    v.map_or("-".into(), |v| format!("{v:.1} ms"))
}

fn pct(v: Option<f32>) -> String {
    v.map_or("-".into(), |v| format!("{v:.0}%"))
}

fn set_clipboard(ui: &Ui, text: &str) {
    if let Ok(text) = CString::new(text) {
        // SAFETY: the owned C string outlives the synchronous clipboard call.
        ui.with_bound_context(|| unsafe { sys::igSetClipboardText(text.as_ptr()) });
    }
}
