//! The interval between successive pictures and each picture's own journey.
//! All selections use the stream row number. The frame number identifies the
//! render record, which can have a different numbering sequence.

mod late;

use std::rc::Rc;
use std::time::Instant;

use agent_proto_vr::{VrFrameRow, VrHop, VrLane, VrSeenAt, VrSpan, VrStreamMeasureParams, VrWhy};
use dear_imgui_rs::{Key, TableColumnWidth, Ui};
use workspace::vr_tuning::Pacing;

use super::{Does, Num, buttons, ms, note, part, run, words_in, words_row};
use crate::app::App;
use crate::app::films::date_line;
use crate::app::vr_desk::View;
use crate::app::vr_desk::dials::Group;
use crate::app::vr_desk::frames::{Entry, Head, Run, SMOOTH_SAYS, Shown, Told};
use crate::ui::kit::button::Button;
use crate::ui::kit::chart::{self, Bar, Chart, Rule};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Timeline, Track};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, ink, size, space};
use crate::ui::kit::{bar, feedback, live, row, touch, words};
use crate::ui::shell::Cx;

struct Strip {
    of: Rc<Told>,
    bars: Vec<Bar>,
}

#[derive(Default)]
pub(super) struct Frames {
    strip: Option<Strip>,
    step: Option<chart::Step>,
    picked: Option<u64>,
    span: Span,
    stage: Option<Item>,
    rename: Option<Draft<String>>,
    late: late::Table,
    open: Open,
    /// Bring Highest rate (true) or Edge detail (false) into view in Comfort.
    pub(super) focus: Option<bool>,
}

struct Open {
    pacing: bool,
    stand_in: bool,
    edges: bool,
}

impl Default for Open {
    fn default() -> Self {
        Self { pacing: true, stand_in: true, edges: true }
    }
}

fn colour(lane: VrLane) -> [f32; 4] {
    match lane {
        VrLane::Game => ink::PICTURE,
        VrLane::Encoder => ink::THING,
        VrLane::Network => ink::TITLE,
        VrLane::Headset => ink::PARTICLE,
    }
}

/// A bar for each picture seen after another: how long after it.
fn bars(run: &Run, told: &Told) -> Vec<Bar> {
    let mut before = None;
    let mut late = told.judged.late.iter().peekable();
    let mut lost = false;
    let mut out = Vec::new();
    for (i, r) in run.rows.iter().enumerate() {
        lost |= i > 0 && run.rows[i - 1].n + 1 != r.n;
        let Some(at) = told.judged.at.time(r) else { continue };
        if let Some(was) = before.replace(at) {
            // The time over rows nobody read is not a picture's.
            let value = if lost || at < was { f32::NAN } else { (at - was) as f32 };
            let marked = late.next_if(|l| l.n == r.n).is_some();
            out.push(Bar { id: r.n, value, marked, gap: lost });
        }
        lost = false;
    }
    out
}

/// A stand-in's panel and network are simulated. A client without a panel
/// timestamp may still report arrival at the headset or departure from the Mac.
fn source(told: &Told) -> String {
    let at = match told.judged.at {
        VrSeenAt::Panel => "Panel",
        VrSeenAt::Headset => "Headset arrival",
        VrSeenAt::Socket => "Mac send time",
    };
    let who = if told.stand_in { "Stand-in · " } else { "" };
    let assumed = if told.refresh_said { "" } else { " assumed" };
    format!("{who}{at} · {:.0} Hz{assumed}", told.refresh_hz)
}

fn selected(row: &VrFrameRow, gap: Option<f32>, told: &Told) -> String {
    let gap = gap.map_or_else(|| "Gap unavailable".into(), |g| format!("Gap {} ms", ms(Some(g))));
    let travel = match row.displayed {
        Some(end) => format!("Mac to panel {} ms", ms(Some(end))),
        None => "Panel time unavailable".into(),
    };
    let reason = match told.judged.late_at(row.n) {
        Some(late) => {
            let why = match late.why {
                VrWhy::Held { hop, ms: took, .. } => format!("{} took {} ms", hop.name(), ms(Some(took))),
                _ => late.why.words(),
            };
            let repeats = if late.missed == 1 { "1 repeat".into() } else { format!("{} repeats", late.missed) };
            format!("{repeats} · {why}")
        }
        None => row.end.map_or("No headset report", |e| e.words()).to_owned(),
    };
    let bytes = if row.bytes == 0 { String::new() } else { format!(" · {} KB", row.bytes / 1000) };
    let rate = row.rate_mbps.map(|r| format!(" · {r} Mbit/s")).unwrap_or_default();
    format!("Frame {} · {gap} · {travel} · {reason}{bytes}{rate}", row.frame)
}

fn medians(told: &Told) -> [Option<f32>; 5] {
    let [game, encoder, network, headset] = told.lanes;
    [told.photon.map(|p| p[0]), game, encoder, network, headset]
}

/// Each lane is the median of frame totals, not a sum of the hop medians.
/// The panel reading is taken on the headset's clock alone.
fn comparison(cx: &mut Cx<'_, '_>, run: &Run, told: &Told, was: Option<&Told>) {
    let ui = cx.ui;
    let frames = &cx.app.vr_desk.frames;
    let current = match frames.shown {
        Shown::Kept(_) => &run.head.name[..],
        Shown::Live if frames.held() => "Held stream",
        Shown::Live => "Live stream",
    };
    let saved = frames.against.as_ref().and_then(|id| frames.runs.entry(id));
    let Some(table) = row::Table::data(ui, "##vr-comparison", 8, [0.0; 2]) else { return };
    let pitch = row::TableRow::Dense.height();
    table.column("Medians (ms)", Some(TableColumnWidth::Stretch(2.4)));
    for name in ["Refreshes", "Repeated", "Latency", "Game", "Encoder", "Network", "Headset"] {
        table.column(name, Some(TableColumnWidth::Stretch(1.0)));
    }
    table.head(&[1, 2, 3, 4, 5, 6, 7]);
    let mut inspect = None;
    for (name, sample, other) in std::iter::once((current, told, None)).chain(
        saved.zip(was).map(|(e, t)| (e.head.name.as_str(), t, Some(e)))
    ) {
        table.row(pitch);
        table.next_cell();
        let origin = source(sample);
        if let Some(e) = other {
            let from = if sample.stand_in { "Stand-in" } else if sample.judged.at == VrSeenAt::Socket { "Mac" } else { "" };
            let shown = if from.is_empty() || name.starts_with(from) { name.to_owned() } else { format!("{from} · {name}") };
            let assumed = if sample.refresh_said { shown } else { format!("{:.0} Hz assumed · {shown}", sample.refresh_hz) };
            let label = words::fit(ui, &assumed, ui.content_region_avail()[0]);
            let tip = Tip::new(name, "Inspect this saved measurement").note(&origin);
            if table.pick(&format!("{label}##vr-compare-saved"), &tip, false, pitch) {
                inspect = Some(e.id.clone());
            }
        } else {
            words::body(ui, words::fit(ui, name, ui.content_region_avail()[0]));
            tips::last(ui, &Tip::new(name, &origin));
        }
        let has_pictures = sample.judged.pictures > 0;
        table.next_cell();
        if has_pictures {
            row::cell_right(ui, &sample.judged.refreshes.to_string());
        }
        table.next_cell();
        if has_pictures {
            let missed = sample.judged.missed();
            row::cell_right_coloured(ui, &missed.to_string(), if missed > 0 { t::GOLD } else { t::TEXT });
        }
        let stages = ["Head motion to panel", "Drawing both eyes", "Waiting and encoding", "Sending and transit", "Decoding and waiting for the panel"];
        for (reading, name) in medians(sample).into_iter().zip(stages) {
            table.next_cell();
            let text = ms(reading);
            row::cell_right(ui, &text);
            let detail = reading.map_or_else(|| "Not reported".to_owned(), |_| format!("Median {text} ms"));
            tips::last(ui, &Tip::new(name, &detail).note(&origin));
        }
    }
    if let Some(id) = inspect {
        show(cx, Shown::Kept(id));
    }
}

fn clip_names(spans: &[VrSpan]) -> Vec<String> {
    spans.iter().map(|s| format!("{} · {} ms", s.hop.name(), ms(Some(s.ms())))).collect()
}

/// The parts of a frame as the timeline draws them, a track for each lane.
/// Times go to it in seconds.
fn tracks<'a>(spans: &[VrSpan], labels: &'a [String], totals: &'a [String; 4]) -> Vec<Track<'a>> {
    let of = |(lane, note): (VrLane, &'a String)| {
        let clips = spans.iter().zip(labels).filter(|(s, _)| s.hop.lane() == lane && s.ms() > 0.0).map(|(s, name)| Clip {
            id: s.hop as u32 + 1,
            from: s.from / 1000.0,
            to: s.to / 1000.0,
            name,
            does: s.hop.does(),
            colour: colour(lane),
            ..Clip::default()
        });
        Track { id: lane as u32 + 1, name: lane.name(), note, does: "Time spent in this stage. Open its menu to locate a related setting", clips: clips.collect(), high: size::PANE_TOOLS, fitted: true, ..Track::default() }
    };
    VrLane::ALL.into_iter().zip(totals).map(of).collect()
}

/// What a kept measurement was, for its tooltip.
fn about(head: &Head) -> String {
    let mut out = if head.stand_in { "Measured with a stand-in".to_owned() } else { "Measured with a headset".to_owned() };
    if let Some(hz) = head.refresh_hz {
        out += &format!(" at {hz:.0} Hz");
    }
    if let Some(of) = head.of {
        out += if of.still { ", using recorded motion" } else { "" };
        out += &format!(", simulating {:.0} ms in transit and {:.0} ms in the decoder", of.link_ms, of.decode_ms);
    }
    if head.ended > 0 {
        out += &format!(", {}", date_line(head.ended));
    }
    out
}

impl Frames {
    /// Apply a document key once, after the chart has had its own focused keys.
    pub(super) fn steps(&mut self, ui: &Ui, _app: &mut App) {
        use chart::Step::{By, First, Last};
        let keys = [(Key::LeftArrow, By(-1)), (Key::RightArrow, By(1)), (Key::Home, First), (Key::End, Last)];
        self.step = keys.into_iter().find_map(|(key, step)| ui.is_key_pressed(key).then_some(step));
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let step = self.step.take();
        let run = match cx.app.vr_desk.frames.showing() {
            Ok(run) => run,
            Err(why) => {
                feedback::empty(ui, "vr-frames-unread", Icon::Warning, "The measurement cannot be read", &crate::plain::told(&why), None, room);
                return;
            }
        };
        if run.rows.is_empty() {
            self.strip = None;
            self.picked = None;
            let frames = &cx.app.vr_desk.frames;
            if let Some(why) = &frames.trouble {
                feedback::empty(ui, "vr-no-frames", Icon::Warning, "Can't read the frames", &crate::plain::told(why), None, room);
            } else if frames.measuring() || frames.active {
                feedback::empty(ui, "vr-no-frames", Icon::Clock, "Waiting for frames", "The graph starts with the first two pictures.", None, room);
            } else if let Some(entry) = frames.runs.list().first() {
                let action = ("Open latest measurement", "Show the most recent saved frames");
                if feedback::empty(ui, "vr-no-frames", Icon::Measure, "No live frames", &entry.head.name, Some(action), room) {
                    let id = entry.id.clone();
                    show(cx, Shown::Kept(id));
                }
            } else if !frames.paired() {
                super::picture::idle(cx);
            } else {
                let hint = "Connect a headset or use the settings in Measurements to simulate one.";
                let action = ("Measure", "Record frames with a simulated headset", Bound::Own("M"));
                if feedback::empty_keyed(ui, "vr-no-frames", Icon::Measure, "No live frames", hint, Some(action), room) {
                    super::run(cx, Does::Measure);
                }
            }
            return;
        }
        let told = cx.app.vr_desk.frames.told();
        let was = cx.app.vr_desk.frames.was();
        if self.strip.as_ref().is_none_or(|s| !Rc::ptr_eq(&s.of, &told)) {
            self.strip = Some(Strip { of: Rc::clone(&told), bars: bars(&run, &told) });
            self.picked = None;
        }
        Area::here(ui, room).scroll(ui, "##vr-timing", |column| {
            let verdict = told.verdict();
            let colour = match verdict.smooth {
                Some(true) => t::OK,
                Some(false) => t::GOLD,
                None => t::TEXT,
            };
            let tip = Tip::new(&verdict.line, SMOOTH_SAYS).note(&verdict.change);
            column.put(|w| labelled_band(ui, "##vr-smooth", tip, &verdict.line, colour, w));
            let place = match told.judged.at {
                VrSeenAt::Panel => "At the headset",
                VrSeenAt::Headset => "At headset arrival",
                VrSeenAt::Socket => "At the Mac",
            };
            column.band(size::BAND, |area| refresh_key(ui, area, place, &told));
            column.inset(Pad::sides(space::edge(), 0.0), |column| {
                column.band(size::VR_REFRESH, |area| self.strip(cx, &run, &told, area, step));
            });
            column.put(|w| self.frame(cx, &run, &told, w));
            if !verdict.change.is_empty() {
                column.put(|_| live::note(ui, "vr-stage-advice", &[(Level::Info, verdict.change)]));
            }
            column.put(|_| comparison(cx, &run, &told, was.as_deref()));
        });
    }

    fn strip(&self, cx: &mut Cx<'_, '_>, run: &Run, told: &Told, area: Area, step: Option<chart::Step>) {
        let ui = cx.ui;
        let Some(strip) = &self.strip else { return };
        let refresh = told.refresh_ms();
        let normal = format!("{} ms · refresh", ms(Some(refresh)));
        let late = format!("{} ms · late", ms(Some(refresh * 1.5)));
        let rules = [Rule { at: refresh * 1.5, name: &late }, Rule { at: refresh, name: &normal }];
        let does = "Drag across the gaps to inspect frames. Red marks a repeated picture. The latest is on the right";
        let chart = Chart { id: "vr-gaps", name: "Picture gaps", does, bars: &strip.bars, rules: &rules, top: refresh * 3.0, colour: t::INFO, picks: true };
        let frames = &mut cx.app.vr_desk.frames;
        let frame_number = |id| run.row(id).map_or(id, |row| row.frame);
        let hit = chart.show_numbered_as(ui, area.size(), frames.picked, &frame_number);
        if let Some(n) = hit.picked.or_else(|| chart::stepped(&strip.bars, frames.picked, step?)) {
            frames.pick(Some(n));
        }
        chart.picked_time(ui, &hit, frames.picked);
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>, run: &Run, told: &Told, w: f32) {
        let ui = cx.ui;
        let picked = cx.app.vr_desk.frames.picked;
        let Some(row) = picked.and_then(|n| run.row(n)) else {
            self.picked = None;
            let prompt = if self.strip.as_ref().is_none_or(|s| s.bars.is_empty()) {
                "Two pictures with timing reports are needed to measure a gap"
            } else {
                "Select a gap to inspect the frame. Red marks a repeated picture."
            };
            words_row(ui, prompt, t::DIM, w);
            return;
        };
        if self.picked != picked {
            self.picked = picked;
            self.span = Span::default();
            if let Some(VrWhy::Held { hop, .. }) = told.judged.late_at(row.n).map(|l| l.why) {
                self.span.pick(Item::Clip(hop as u32 + 1));
            }
        }
        let gap = self.strip.as_ref().and_then(|s| s.bars.iter().find(|b| b.id == row.n && b.value.is_finite())).map(|b| b.value);
        let line = selected(row, gap, told);
        let tip = Tip::new(&line, "The gap is measured between pictures. Travel starts when the Mac receives the head pose");
        labelled_band(ui, "##vr-selected-frame", tip, &line, t::TEXT, w);

        let spans = row.spans();
        let totals = VrLane::ALL.map(|lane| row.lane_ms(lane).map_or_else(|| "No time".into(), |v| format!("{} ms", ms(Some(v)))));
        let labels = clip_names(&spans);
        let tracks = tracks(&spans, &labels, &totals);
        let length = spans.last().map_or(0.0, |s| s.to) / 1000.0;
        let room = [w, size::VR_FRAME_TIMELINE];
        let timeline = Timeline {
            id: "vr-frame",
            length: length.max(0.001),
            clock: Clock::Millis,
            step: 0.000_01,
            tracks: &tracks,
            marks: &[],
            range: None,
            snap: false,
            takes: None,
            off: None,
        };
        const MENU: &str = "##vr-frame-stage-menu";
        let hits = Area::here(ui, room).draw(ui, |area| timeline.show(ui, area.size(), &mut self.span)).unwrap_or_default();
        for hit in hits {
            if let Hit::Menu { on: Some(item), anchor, .. } = hit {
                self.stage = Some(item);
                menu::open_at(ui, MENU, anchor);
            }
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            let hop = VrHop::ALL.into_iter().find(|h| self.stage == Some(Item::Clip(*h as u32 + 1)));
            let lane = hop.map(VrHop::lane).or_else(|| VrLane::ALL.into_iter().find(|l| self.stage == Some(Item::Track(*l as u32 + 1))));
            let gpu = hop == Some(VrHop::Gpu) || (hop.is_none() && matches!(told.judged.late_at(row.n).map(|l| l.why), Some(VrWhy::Held { hop: VrHop::Gpu, .. })));
            if let Some(rate) = late::setting_menu(ui, late::suggestion(lane, gpu, told.stand_in)) {
                cx.show_pane("comfort");
                self.focus = Some(rate);
            }
        }
    }

    // ---- the measurements kept -------------------------------------------

    pub(super) fn kept(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.vr_desk.view == View::Speed {
            super::headset::brief(cx);
        }
        let area = Area::here(ui, ui.content_region_avail());
        let list: Vec<Entry> = cx.app.vr_desk.frames.runs.list().to_vec();
        let mut delete = None;
        area.scroll(ui, "##vr-kept", |column| column.put(|_| {
            let frames = &cx.app.vr_desk.frames;
            row::group(ui, "Watching");
            let live = match (frames.held(), frames.active, frames.paired()) {
                (true, _, _) => "Held",
                (_, true, _) => "Live",
                (_, false, true) => "No stream",
                (_, false, false) => "Not running",
            };
            let row = row::Row::new("vr-run-live", "The running game").list().icon(Icon::Link).selected(frames.shown == Shown::Live, cx.focused);
            if row.note(live).does("Its newest eye frames").show(ui).clicked {
                show(cx, Shown::Live);
            }
            row::group(ui, &format!("Kept {}", list.len()));
            for e in &list {
                self.entry(cx, e, &mut delete);
            }
            if list.is_empty() {
                note(ui, "Keep the live frames to compare them with another measurement.");
            }
            part(ui, "vr-stand-in", "Measure without a headset", "", &mut self.open.stand_in, || measure_rows(cx));
        }));
        if let Some(id) = delete
            && let Err(why) = cx.app.vr_desk.frames.delete(&id)
        {
            cx.app.info(crate::plain::told(&why));
        }
    }

    fn entry(&mut self, cx: &mut Cx<'_, '_>, e: &Entry, delete: &mut Option<String>) {
        let ui = cx.ui;
        if self.named(cx, e) {
            return;
        }
        let frames = &cx.app.vr_desk.frames;
        let on = matches!(&frames.shown, Shown::Kept(id) if *id == e.id);
        let against = frames.against.as_deref() == Some(e.id.as_str());
        let id = format!("vr-run-{}", e.id);
        let icon = if e.head.stand_in { Icon::Measure } else { Icon::Headset };
        let row = row::Row::new(&id, &e.head.name).list().icon(icon).selected(on, cx.focused);
        let duration = e.head.of.map(|of| format!("{:.0} s", of.seconds));
        let aside = if against { "Against" } else { duration.as_deref().unwrap_or("") };
        let hit = row.note(aside).does(&about(&e.head)).show(ui);
        if hit.clicked {
            show(cx, Shown::Kept(e.id.clone()));
        }
        if hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
            *delete = Some(e.id.clone());
        }
        let mut rename = hit.rename;
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            let off = on.then_some("It is the one shown");
            if MenuRow::new("vr-run-against", "Compare with this measurement").does("Shows both measurements and their stage medians").icon(Icon::Measure).mark(against).off(off).show(ui) {
                cx.app.vr_desk.frames.against = (!against).then(|| e.id.clone());
            }
            menu::rule(ui);
            if MenuRow::new("vr-run-rename", "Rename").does("Gives it another name").key(Bound::Own("F2")).show(ui) {
                rename = true;
            }
            if MenuRow::new("vr-run-delete", "Delete").does("Deletes it from this Mac").icon(Icon::Delete).key(Bound::Own("Delete")).danger().show(ui) {
                *delete = Some(e.id.clone());
            }
        }
        if rename {
            self.rename = Some(Draft::new(e.id.clone(), &e.head.name));
        }
    }

    /// The field its new name is typed in, in its row's place.
    fn named(&mut self, cx: &mut Cx<'_, '_>, e: &Entry) -> bool {
        let ui = cx.ui;
        let Some(draft) = self.rename.as_mut().filter(|draft| draft.of == e.id) else { return false };
        let area = Area::here(ui, [ui.content_region_avail()[0], size::row()]);
        let field = area.pad(Pad::sides(space::edge(), 0.0));
        let changed = field.draw(ui, |area| {
            let field = TextField::new("vr-run-name", Tip::new("Name", "Return keeps it").key(Bound::Own("Return")), "Name", area.width());
            draft.show_checked(ui, field, |name| cx.app.vr_desk.frames.rename(&e.id, name).map_err(|why| crate::plain::told(&why))).is_some()
        });
        if changed == Some(true) {
            self.rename = None;
        }
        true
    }

    // ---- the stream's settings -------------------------------------------

    pub(super) fn stream(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Open { pacing, edges, .. } = &mut self.open;
        Area::here(ui, room).scroll(ui, "##vr-stream", |column| column.put(|_| {
            super::dials::group(cx, Group::Edges, edges);
            part(ui, "vr-pacing", "Pacing", "", pacing, || pacing_rows(cx, true));
        }));
    }

    pub(super) fn late(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(rate) = self.late.show(cx) {
            cx.show_pane("comfort");
            self.focus = Some(rate);
        }
    }
}

fn refresh_key(ui: &Ui, area: Area, place: &str, told: &Told) {
    let title = "Time between pictures";
    let facts = format!("{place} · {:.0} Hz{}", told.refresh_hz, if told.refresh_said { "" } else { " assumed" });
    let late = format!("Late above {:.1} ms", told.refresh_ms() * 1.5);
    let entries = [("On time", t::INFO), (late.as_str(), t::ERROR)];
    let title_w = ui.calc_text_size(title)[0].ceil();
    let key_w = chart::legend_width(ui, &entries);
    let inside = area.pad(Pad::sides(space::edge(), 0.0));
    let columns = inside.columns(&[Len::Is(title_w), Len::REST, Len::Is(key_w)], space::WORD);
    bar::ground(ui, area.width(), area.height());
    let dl = crate::theme::paint();
    for (column, (label, ink)) in columns.iter().zip([(title, t::TEXT), (facts.as_str(), t::DIM)]) {
        let ([x, y], _) = column.corners();
        touch::text(ui, &dl, x, y, column.height(), column.width(), ink, label);
    }
    columns[2].draw(ui, |key| chart::legend(ui, key.width(), key.height(), &entries));
}

fn labelled_band(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, colour: [f32; 4], w: f32) {
    Area::here(ui, [w, size::BAND]).draw(ui, |area| {
        touch::aside(ui, || touch::touch(ui, id, area.size(), &tip));
        words_in(ui, area, words, colour);
    });
}

fn show(cx: &mut Cx<'_, '_>, what: Shown) {
    cx.app.vr_desk.frames.show(what);
    cx.app.vr_desk.view = View::Speed;
}

fn pacing_values(cx: &mut Cx<'_, '_>, include: impl Fn(&str) -> bool) {
    let ui = cx.ui;
    let desk = cx.app.vr_desk.pacing;
    for r in Pacing::ROWS.into_iter().filter(|r| include(r.key)) {
        let Some(now) = desk.now.value(r.key) else { continue };
        let running = desk.in_force.and_then(|p| p.value(r.key)).filter(|v| *v != now);
        let more = running.map(|v| format!("The game goes by {v} {}", r.unit)).unwrap_or_default();
        let id = format!("vr-pacing-{}", r.key);
        let row = Num { id: &id, name: r.name, does: r.does, unit: r.unit, ends: r.ends, decimals: usize::from(!r.whole), was: desk.saved.value(r.key), more: &more, off: None };
        if let Some(v) = row.show(ui, now)
            && let Err(why) = cx.app.vr_desk.edit_pacing(r.key, v, true)
        {
            cx.app.info(crate::plain::told(&why));
        }
    }
}

pub(super) fn highest_rate(cx: &mut Cx<'_, '_>) {
    pacing_values(cx, |key| key == "max_mbps");
}

pub(super) fn pacing_rows(cx: &mut Cx<'_, '_>, include_highest: bool) {
    let ui = cx.ui;
    let desk = cx.app.vr_desk.pacing;
    pacing_values(cx, |key| include_highest || key != "max_mbps");
    let mut usual = false;
    let none = (desk.now == Pacing::default()).then_some("These are the usual values");
    buttons(ui, || usual = Button::new("vr-pacing-usual", "Usual values", "Every row above goes back to what the game is built with").off(none).show(ui));
    if usual && let Err(why) = cx.app.vr_desk.put_pacing("Usual pacing", Pacing::default(), false) {
        cx.app.info(crate::plain::told(&why));
    }
    let said = match (&cx.app.vr_desk.live_trouble, desk.in_force) {
        (Some(why), _) => format!("The game uses its own settings. {}", crate::plain::told(why)),
        (None, Some(p)) if p == desk.now => "The running game goes by these.".to_owned(),
        (None, Some(_)) => "The running game takes these in a moment.".to_owned(),
        (None, None) => "A game with VR on goes by these once saved.".to_owned(),
    };
    live::note(ui, "vr-pacing-said", &[(Level::Info, said)]);
}

type Pretend = fn(&mut VrStreamMeasureParams) -> &mut f32;

/// What the stand-in is told to be: id, name, what it does, unit, ends.
const PRETEND: [(&str, &str, &str, &str, [f32; 2], Pretend); 5] = [
    ("refresh", "Panel", "How often its panel would refresh, and how many head positions it sends a second", "Hz", VrStreamMeasureParams::REFRESH, |p| &mut p.refresh_hz),
    ("link", "On the way", "How long every frame is said to be on the way", "ms", [0.0, VrStreamMeasureParams::HELD_MS], |p| &mut p.link_ms),
    ("mbps", "Bandwidth", "Simulated link speed. Set to 0 for no limit", "Mbit/s", [0.0, 10_000.0], |p| &mut p.link_mbps),
    ("decode", "In the decoder", "How long the decoder is said to take for a frame", "ms", [0.0, VrStreamMeasureParams::HELD_MS], |p| &mut p.decode_ms),
    ("turn", "Head turns", "How far the head turns to each side. A still picture is easier to encode than a moving one", "\u{b0}", [0.0, VrStreamMeasureParams::TURN], |p| &mut p.turn_deg),
];

/// What moves the stand-in's head: its own turning, or a motion recorded
/// with a headset, played again. Why its own turning is not read.
fn motion_row(cx: &mut Cx<'_, '_>, busy: Option<&'static str>) -> Option<&'static str> {
    let ui = cx.ui;
    let kept = cx.studio.play.play.vr.recordings.clone();
    let frames = &mut cx.app.vr_desk.frames;
    let own = "Turns to and fro";
    let names: Vec<&str> = std::iter::once(own).chain(kept.iter().map(|r| r.name.as_str())).collect();
    let shown = frames.motion.as_ref().map_or(own, |m| m.name.as_str()).to_owned();
    let on = names.iter().position(|n| *n == shown).unwrap_or(0);
    let none = busy.or(kept.is_empty().then_some("The game has kept no motion: the Motion pane says how"));
    let tip = Tip::new("Head motion", "Use the same motion each time to compare settings");
    let mut to = None;
    let property = Property { id: "vr-ask-motion", tip, value: &shown, fixed: true, off: none, ..Property::default() };
    let _ = property.show(ui, |w, _| to = Combo::new("vr-ask-motion", tip, &shown, w).off(none).choose(ui, &names, on));
    if let Some(n) = to {
        frames.motion = n.checked_sub(1).map(|n| kept[n].clone());
    }
    frames.motion.is_some().then_some("The recorded motion moves the head")
}

pub(super) fn measure_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let left = cx.app.vr_desk.frames.left(Instant::now());
    let busy = left.map(|_| "It is measuring");
    let played = motion_row(cx, busy);
    let length = Num {
        id: "vr-ask-seconds", name: "Length", does: "How long to record frames",
        unit: "s", ends: VrStreamMeasureParams::SECONDS, off: busy, ..Num::default()
    };
    if let Some(value) = length.show(ui, cx.app.vr_desk.frames.ask.seconds) {
        cx.app.vr_desk.frames.ask.seconds = value;
    }
    let none = (!cx.app.vr_desk.frames.paired()).then_some("Start a VR test to measure frames");
    let words = left.map_or_else(|| "Measure".to_owned(), |l| format!("Stop, {:.0} s left", l.as_secs_f32().ceil()));
    let mut asked = false;
    let mut compare = false;
    let frames = &cx.app.vr_desk.frames;
    let active = frames.against.is_some();
    let other = frames.runs.list().iter().any(|e| !matches!(&frames.shown, Shown::Kept(id) if *id == e.id));
    buttons(ui, || {
        super::bar::action_group_spaced(ui, super::bar::NEXT, |row| {
            asked = row.show(Button::new("vr-measure-run", &words, "Measure drawing and encoding without a headset and save the result").key(Bound::Own("M")).icon(Icon::Measure).off(none));
            compare = row.show(Button::new("vr-compare-saved-measurements", if active { "Stop comparing" } else { "Compare saved" }, "Compare with the newest other measurement")
                .key(Bound::Own("A")).icon(Icon::Split).off((!active && !other).then_some("Keep another measurement first")));
        });
    });
    if asked {
        run(cx, Does::Measure);
    }
    if compare {
        run(cx, Does::Against);
    }
    if !crate::ui::kit::disclosure::fold(ui, "Simulation settings###vr-simulation", false) {
        return;
    }
    for (id, name, does, unit, ends, of) in PRETEND {
        let mut to = cx.app.vr_desk.frames.ask;
        let place = of(&mut to);
        let off = busy.or(played.filter(|_| id == "turn"));
        let row = Num { id: &format!("vr-ask-{id}"), name, does, unit, ends, off, ..Num::default() };
        if let Some(v) = row.show(ui, *place) {
            *place = v;
            cx.app.vr_desk.frames.ask = to;
        }
    }
    for (n, name) in ["Eye width", "Eye height"].into_iter().enumerate() {
        let eye = cx.app.vr_desk.frames.ask.eye[n];
        let row = Num { id: &format!("vr-ask-eye-{n}"), name, does: "The pixels an eye of the headset asks for", unit: "px", ends: VrStreamMeasureParams::EYE, off: busy, ..Num::default() };
        if let Some(v) = row.show(ui, eye as f32) {
            cx.app.vr_desk.frames.ask.eye[n] = v.round() as u32;
        }
    }
    note(ui, "The stand-in measures drawing and encoding on the Mac. It simulates transit, decoding and display.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::vr_desk::runs::sample_rows;

    fn told(rows: Vec<VrFrameRow>) -> (Run, Told) {
        let run = Run { head: Head { refresh_hz: Some(72.0), ..Head::default() }, rows };
        let told = Told::of(&run);
        (run, told)
    }

    #[test]
    fn a_late_picture_has_a_red_bar_as_long_as_its_gap() {
        let (run, told) = told(sample_rows(30));
        let bars = bars(&run, &told);
        let marked: Vec<u64> = bars.iter().filter(|b| b.marked).map(|b| b.id).collect();
        assert_eq!(marked, told.judged.late.iter().map(|l| l.n).collect::<Vec<_>>());
        for l in &told.judged.late {
            let bar = bars.iter().find(|b| b.id == l.n).unwrap();
            assert!((bar.value - l.gap_ms).abs() < 0.01);
        }
    }

    #[test]
    fn frames_nobody_read_are_a_gap_with_no_time() {
        let mut rows = sample_rows(30);
        rows.drain(3..6);
        let after = rows[3].n;
        let (run, told) = told(rows);
        let bars = bars(&run, &told);
        let bar = bars.iter().find(|b| b.id == after).unwrap();
        assert!(bar.gap && bar.value.is_nan() && !bar.marked);
        assert_eq!(bars.iter().filter(|b| b.gap).count(), 1);
    }

    #[test]
    fn a_frame_lies_on_four_tracks_end_to_end() {
        let rows = sample_rows(5);
        let spans = rows[4].spans();
        let totals = VrLane::ALL.map(|lane| ms(rows[4].lane_ms(lane)));
        let labels = clip_names(&spans);
        let tracks = tracks(&spans, &labels, &totals);
        assert_eq!(tracks.iter().map(|t| t.name).collect::<Vec<_>>(), VrLane::ALL.map(VrLane::name));
        assert!(tracks[1].clips.iter().any(|clip| clip.name == "Encode · 6.0 ms"));
        let mut clips: Vec<(f32, f32)> = tracks.iter().flat_map(|t| &t.clips).map(|c| (c.from, c.to)).collect();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(clips.windows(2).all(|w| (w[1].0 - w[0].1).abs() < 1e-6), "{clips:?}");
        assert!((clips.last().unwrap().1 * 1000.0 - rows[4].last()).abs() < 0.001);
    }

    #[test]
    fn stage_medians_use_whole_frames_and_only_reported_stages() {
        let mut rows = sample_rows(30);
        for row in &mut rows {
            row.received = None;
            row.queued = None;
            row.decoded = None;
            row.displayed = None;
            row.pose_to_photon_ms = None;
        }
        let sample = Told::of(&Run { rows, ..Run::default() });
        let [latency, game, encoder, network, headset] = medians(&sample);
        assert!(latency.is_none() && headset.is_none());
        assert_eq!(ms(game), "9.2");
        assert_eq!(ms(encoder), "6.2");
        assert_eq!(ms(network), "1.0");
        assert_eq!(source(&sample), "Mac send time · 72 Hz assumed");
    }

    #[test]
    fn gap_and_journey_are_separate_measurements() {
        let (run, told) = told(sample_rows(30));
        let row = run.row(10).unwrap();
        let gap = told.judged.late_at(row.n).unwrap().gap_ms;
        let words = selected(row, Some(gap), &told);
        assert!(words.contains("Frame 110 · Gap 41.7 ms · Mac to panel 57.8 ms"), "{words}");
        assert!(words.contains("Encode took 33.8 ms"));
        let missing = selected(&VrFrameRow::default(), None, &told);
        assert!(missing.contains("Gap unavailable") && missing.contains("Panel time unavailable"));
    }

    #[test]
    fn every_number_of_the_stand_in_is_another_one() {
        let base = VrStreamMeasureParams::default();
        for (n, row) in PRETEND.iter().enumerate() {
            let mut p = base;
            *(row.5)(&mut p) += 1.0;
            assert!(p != base && p.check().is_ok(), "{}", row.0);
            assert!(PRETEND[..n].iter().all(|r| r.0 != row.0));
        }
    }
}
