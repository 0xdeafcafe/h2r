//! The VR workspace's **Performance** tab: the game's, stream's and
//! headset's frame rates, latency, bitrate, drops and jitter with a
//! sparkline each over the last 60 s, the stage waterfall, the slowest
//! stage, the headset's link, the process at the foot and Record / Copy
//! summary (docs/apps/studio/game-view.md, "Enable VR"; data in
//! `play::vr_perf`).
use std::ffi::CString;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use agent_proto_vr::{VrStageMs, VrStreamStatus, bottleneck};
use dear_imgui_rs::{Ui, sys};

use crate::app::App;
use crate::play::vr_perf::{LatencySource, Metric, WINDOW_MS, WireCounts, latency};
use crate::theme::{self, Fonts};
use crate::ui::controls;

/// The seven stages in order: the name the game gives, the words shown and
/// the colour each segment takes.
const STAGES: [(&str, &str, [f32; 4]); 7] = [
    ("draw", "Draw", theme::INFO),
    ("record", "Record", theme::STAGE_RECORD),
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
            let line = if current {
                "Waiting for the first sample…"
            } else {
                "Streaming shows frame rate, latency and dropped frames here."
            };
            let recording = self.play.vr.perf.recording().is_some();
            let [w, h] = ui.content_region_avail();
            let reserve = if recording { theme::control_h() + 12.0 } else { 0.0 };
            controls::empty_view(ui, [w, (h - reserve).max(60.0)], "", "Frame timing", line, None);
            if recording && controls::ghost(ui, "Stop recording numbers", "vr-perf-stop") {
                self.play.vr.perf.stop_recording();
            }
            return;
        };
        ui.dummy([0.0, 4.0]);
        controls::readout(ui, "Recent samples (up to 60 seconds)", Some(theme::FAINT));
        let times = self.play.vr.perf.times();
        let rates = [
            (Metric::GameFps, "Game", "fps", theme::INFO),
            (Metric::StreamFps, "Stream", "fps", theme::ACCENT),
            (Metric::HeadsetFps, "Headset", "fps", theme::OK),
        ];
        self.perf_cells(ui, fonts, &times, &rates, true);
        let link = [
            (Metric::Latency, "Latency", "ms", theme::INFO),
            (Metric::Mbps, "Bitrate", "Mbit/s", theme::OK),
        ];
        ui.dummy([0.0, 6.0]);
        self.perf_cells(ui, fonts, &times, &link, true);
        if let Some((_, source)) = latency(&status) {
            let colour = if source == LatencySource::Measured { theme::FAINT } else { theme::WARN };
            controls::readout(ui, &format!("Latency is {}.", source.words()), Some(colour));
        }
        let small = [
            (Metric::Drops, "Drops", "a second", theme::WARN),
            (Metric::Jitter, "Jitter", "ms", theme::FAINT),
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
        theme::group_header(ui, "From the Mac to the eyes");
        headset_link(ui, &status, self.play.vr.perf.wire_counts());
        if theme::fold(ui, "Details###vr-perf-details", false) {
            details(ui, &status);
        }
        self.perf_foot(ui, app, &status);
    }

    /// A row of up to three cells, each a third wide: the words, the number, its unit and a
    /// sparkline of the last minute.
    fn perf_cells(&self, ui: &Ui, fonts: &Fonts, times: &[u64], cells: &[(Metric, &str, &str, [f32; 4])], big: bool) {
        let width = ui.content_region_avail()[0];
        let gap = 10.0;
        let columns = cells.len().max(1) as f32;
        let cell_w = ((width - gap * (columns - 1.0)) / columns).floor();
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
    let ms = [t.draw, t.record, t.gpu, t.readback, t.copy, t.encode, t.send];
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
    let whole = t.total.p50.map_or(String::new(), |v| format!(", {v:.1} ms pose to socket"));
    controls::readout(ui, &format!("{total:.1} ms of stages{whole}"), Some(theme::FAINT));
    ui.dummy([0.0, 2.0]);
    let inside = [("Queue", t.encode_queue), ("Work", t.encode_work)];
    let scale = scale_of(ms.iter().copied());
    for (i, m) in ms.iter().enumerate() {
        stage_row(ui, STAGES[i].1, Some(STAGES[i].2), *m, scale);
        if STAGES[i].0 == "encode" {
            for (name, part) in inside {
                stage_row(ui, name, None, part, scale);
            }
        }
    }
    controls::note(ui, "The tick marks the 95th percentile. Encode includes Queue and Work.", Some(theme::FAINT));
}

/// The longest figure among some stages: the bars' full width.
fn scale_of(stages: impl Iterator<Item = VrStageMs>) -> f32 {
    stages.filter_map(|m| m.p95.or(m.p50)).fold(0.0_f32, f32::max).max(1e-3)
}

/// One stage: the words, the median's bar with a tick at the 95th
/// percentile, and the numbers. `colour` is `None` for a part of the row
/// above, which is indented and grey.
fn stage_row(ui: &Ui, name: &str, colour: Option<[f32; 4]>, m: VrStageMs, scale: f32) {
    let width = ui.content_region_avail()[0];
    let name_w = 102.0;
    let num_w = 92.0;
    let bar = (width - name_w - num_w).max(40.0);
    let [rx, ry] = ui.cursor_screen_pos();
    let h = ui.text_line_height_with_spacing() + 2.0;
    let mid = ry + ui.text_line_height() * 0.5;
    let paint = theme::paint();
    let indent = match colour {
        Some(c) => {
            paint.add_circle([rx + 4.0, mid], 3.5, c).filled(true).build();
            14.0
        }
        None => 24.0,
    };
    paint.add_text([rx + indent, ry], if colour.is_some() { theme::DIM } else { theme::FAINT }, name);
    paint.add_rect([rx + name_w, mid - 3.0], [rx + name_w + bar, mid + 3.0], theme::faded(theme::RULE, 0.5)).rounding(3.0).filled(true).build();
    if let Some(p50) = m.p50 {
        paint.add_rect([rx + name_w, mid - 3.0], [rx + name_w + (p50 / scale * bar).max(2.0), mid + 3.0], colour.unwrap_or(theme::FAINT)).rounding(3.0).filled(true).build();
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

/// What happens past the socket, from the eye wire's reports: the times,
/// which overlap the stages above and so are not stacked, pose to display,
/// and what the window lost.
fn headset_link(ui: &Ui, s: &VrStreamStatus, counts: Option<WireCounts>) {
    let w = &s.perf.wire;
    let rows = [
        ("One way", theme::OK, w.one_way_ms),
        ("Decoder queue", theme::FAINT, w.app_queue_ms),
        ("Decode", theme::WARN, w.decode_ms),
        ("Display", theme::ACCENT, w.display_ms),
    ];
    if w.protocol.is_some() {
        let scale = scale_of(rows.iter().map(|r| r.2));
        for (name, colour, m) in rows {
            stage_row(ui, name, Some(colour), m, scale);
        }
        controls::note(ui, "One way starts when Send does, so these don't add to the stages.", Some(theme::FAINT));
    } else {
        controls::readout(ui, "No headset is reporting each frame's times.", Some(theme::FAINT));
    }
    let row = |name: &str, value: String| {
        ui.text_colored(theme::DIM, name);
        ui.same_line_with_pos(150.0);
        ui.text(value);
    };
    let measured = w.pose_to_photon_ms;
    row(
        "Measured",
        match (measured.p50, measured.p95) {
            (Some(a), Some(b)) => format!("{a:.1} / {b:.1} ms"),
            _ => "-".into(),
        },
    );
    row("Estimate", ms(s.perf.transport.pose_to_photon_ms));
    if let Some(hz) = s.perf.frames.display_hz {
        row("XR refresh", format!("{hz:.1} Hz"));
    }
    if s.perf.frames.headset_fps.is_some() && s.perf.transport.client_fps.is_none() {
        controls::note(ui, "Headset fps counts receipts until the first display report.", Some(theme::FAINT));
    }
    if let Some(c) = counts {
        row("Lost, last minute", format!("{} ({} Mac, {} headset)", c.lost(), c.dropped_mac, c.dropped_headset));
        row("Superseded", c.superseded.to_string());
        row("Recoveries", format!("{} ({} asked a key)", c.recoveries, c.keys_asked));
    }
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
    row("Frame gap", format!("{} median, {} p99", ms(p.frames.interval_p50_ms), ms(p.frames.interval_p99_ms)));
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
