//! The headset: whether it is found, streamed to and answering, how good
//! its link is, the scene a test starts, the apps on it, and its recorded
//! motion.

use std::time::{SystemTime, UNIX_EPOCH};

use agent_proto_vr::{VrStageMs, VrStreamStatus};
use dear_imgui_rs::Ui;

use super::{Num, Request, buttons, fact, ms, note, part, why_not};
use crate::app::device_hub::told;
use crate::devices::Kind;
use crate::play::vr::{Pose, VrOp};
use crate::play::vr_bench::{BenchOp, SourceMode};
use crate::play::vr_editor::{EditorOp, RecordOp, plain_words};
use crate::play::vr_perf::Metric;
use crate::play::vr_scene::Scene;
use crate::ui::chain_row::{self, LevelPicker};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool, toggle};
use crate::ui::kit::chart::{Bar, Chart, Rule};
use crate::ui::kit::device::Model;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, ink, size, space};
use crate::ui::kit::{bar, live, row, touch};
use crate::ui::screens::devices;
use crate::ui::shell::Cx;

const LINK_H: f32 = size::CHIP * 2.0;
const HEADSET_ROW: f32 = size::ROW * 3.0 + space::GROUP;
const NO_TEST: &str = "Start a VR test first";
const UNSAID: &str = "not reported";
/// Recordings there is room for.
const RECORDINGS: usize = 5;

pub(super) struct Headset {
    picker: LevelPicker,
    open: [bool; 5],
    /// The session whose recordings were asked for.
    asked: Option<u64>,
    pose: bool,
}

impl Default for Headset {
    fn default() -> Self {
        Self { picker: LevelPicker::default(), open: [true, false, true, false, false], asked: None, pose: false }
    }
}

/// The request that starts the chosen scene, and why it cannot now.
pub(super) fn start(cx: &mut Cx<'_, '_>) -> (Request, Option<String>) {
    let app = &*cx.app;
    let play = &mut cx.studio.play.play;
    let link = play.displayed_link(app);
    let scene = play.vr_scene.chosen(&app.data_root()).clone();
    let here = match &scene {
        Scene::ContentStage => true,
        Scene::Map(map) => {
            app.session.map_name().is_some_and(|open| open.eq_ignore_ascii_case(map))
                || app.halo2_map_entries().iter().any(|e| {
                    e.group != editor_core::map_groups::MapGroup::SharedAndMenu && e.stem.eq_ignore_ascii_case(map)
                })
        }
    };
    let request = Request::StartVrScene(scene);
    let off = if !here {
        Some("Choose the content stage, or open a Halo 2 source that has this level")
    } else if play.vr_scene.preparing() || play.vr_scene.starting() {
        Some("The VR test is starting")
    } else {
        request.refusal(&link).or_else(|| app.pairing.resolver.may_replace_map().err())
    };
    let off = off.map(plain_words);
    (request, off)
}

/// What the scene is doing while it is made, or why it is not; whether that
/// is a failure.
pub(super) fn scene_line(cx: &Cx<'_, '_>) -> Option<(String, bool)> {
    let scene = &cx.studio.play.play.vr_scene;
    if scene.preparing() {
        Some(("Making the scene".into(), false))
    } else if scene.starting() {
        Some(("Starting the game".into(), false))
    } else {
        scene.failure.clone().map(|why| (why, true))
    }
}

/// How the headset reaches the game. The way the port listens is no answer:
/// only a client that is there says it.
fn route(s: &VrStreamStatus) -> Option<&'static str> {
    let said = s.perf.transport.route.as_deref()?.to_ascii_lowercase();
    Some(match said.as_str() {
        r if r.contains("usb") || r.contains("adb") => "USB",
        r if r.contains("wifi") || r.contains("wi-fi") => "Wi-Fi",
        r if r.contains("lan") || r.contains("tcp") => "the network",
        _ => "a way it does not name",
    })
}

/// The middle time and what 95 in 100 are under.
fn spread(m: VrStageMs) -> Option<String> {
    let p50 = m.p50?;
    Some(m.p95.map_or_else(|| format!("{} ms", ms(Some(p50))), |p95| format!("{} ms, 95 in 100 under {}", ms(Some(p50)), ms(Some(p95)))))
}

/// How many of the last seconds had a frame in 20 over `limit` on the way,
/// and how many said.
fn late_seconds(p95: &[Option<f32>], limit: f32) -> [usize; 2] {
    let said = p95.iter().flatten();
    [said.clone().filter(|v| **v > limit).count(), said.count()]
}

fn quality([late, of]: [usize; 2]) -> String {
    match (late, of) {
        (_, 0) => "not measured yet".into(),
        (0, n) => format!("on time for {n} s"),
        (late, n) => format!("late in {late} of {n} s"),
    }
}

fn status<'a>(cx: &'a Cx<'_, '_>) -> Option<&'a VrStreamStatus> {
    let play = &cx.studio.play.play;
    cx.app.vr_desk.tour_headset.as_ref().map(|headset| &headset.stream)
        .or_else(|| play.vr.status.as_ref().filter(|s| play.is_paired() && s.on))
}

impl Headset {
    pub(super) fn link(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let status = status(cx).cloned();
        let Self { picker, open, .. } = self;
        let [state, link, scene, apps, game] = open;
        Area::here(ui, room).scroll(ui, "##vr-headset", |column| {
            column.put(|_| head(cx));
            column.put(|_| part(ui, "vr-state", "Tracking", "", state, || steps(cx, status.as_ref())));
            let there = status.as_ref().filter(|s| route(s).is_some());
            let p95 = cx.studio.play.play.vr.perf.series(Metric::OneWayP95);
            let limit = cx.app.vr_desk.pacing.now.link_limit_ms;
            let good = if there.is_some() { quality(late_seconds(&p95, limit)) } else { String::new() };
            column.put(|_| part(ui, "vr-link", "Link", &good, link, || match there {
                Some(s) => link_facts(cx, s, &p95, limit),
                None => note(ui, "Start a VR test and connect a headset to see the stream rate and delays."),
            }));
            column.put(|_| part(ui, "vr-scene", "Scene", "", scene, || scene_row(cx, picker)));
            column.put(|_| part(ui, "vr-apps", "Quest apps", "", apps, || quest(cx)));
            column.put(|_| part(ui, "vr-game", "The game", "", game, || numbers(cx, status.as_ref())));
        });
    }

    /// The recorded motion and the pose for a game with no headset.
    pub(super) fn motion(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let paired = cx.studio.play.play.is_paired();
        let session = cx.app.pairing.resolver.current().map(|s| s.nonce).filter(|_| paired);
        let read = |cx: &mut Cx<'_, '_>| {
            cx.studio.play.play.request(Request::VrEditor(EditorOp::Record(RecordOp::Status)));
            cx.studio.play.play.request(Request::Vr(VrOp::Recordings));
        };
        if session.is_some() && session != self.asked {
            self.asked = session;
            read(cx);
        }
        let held = cx.studio.play.play.editor.record.status.as_ref().filter(|_| paired).map(|s| (s.span_s, s.samples));
        let off = match held {
            _ if !paired => Some(NO_TEST),
            _ if cx.studio.play.play.vr.busy() => Some("Waiting for the game"),
            Some((_, n)) if n > 0 => None,
            _ => Some("The game holds no motion yet"),
        };
        dock.top(size::PANE_TOOLS, |area| bar::pane_tools(ui, area.width(), size::TOOL, |end| match end {
            bar::End::Left => {
                if Tool::new("vr-motion-save", Icon::Save, "Keep the last minutes", "Keeps the motion the game holds as a recording").off(off).show(ui) {
                    super::ask(cx, Request::VrEditor(EditorOp::Record(RecordOp::Save(None))));
                }
            }
            bar::End::Right => {
                if Tool::new("vr-motion-read", Icon::Refresh, "Read again", "Reads what the game holds and has kept").off((!paired).then_some(NO_TEST)).show(ui) {
                    read(cx);
                }
            }
        }));
        dock.rest().scroll(ui, "##vr-motion", |column| column.put(|_| {
            let (span, n) = held.unwrap_or_default();
            let has = if n > 0 { format!("{span:.0} s") } else { "nothing yet".to_owned() };
            fact(ui, "motion", "The game holds", &has, &format!("The head, the hands and the buttons, {n} times"));
            recordings(cx, paired);
            part(ui, "vr-pose", "Test pose", "", &mut self.pose, || test_pose(cx));
        }));
    }
}

/// The headset itself: its picture, its name and what it is, and the way to
/// its page. It is as tall with none, so one that comes moves nothing.
fn head(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let head = Area::here(ui, [ui.content_region_avail()[0], HEADSET_ROW]);
    let device = cx.app.devices.headset();
    let (code, here) = device.map_or(("", false), |d| (d.code.as_str(), d.reach.here()));
    let linked = status(cx).filter(|s| route(s).is_some());
    let refresh = linked.and_then(|s| s.perf.transport.client_display_hz.or(s.perf.frames.display_hz));
    let (name, model, state) = match device {
        Some(d) => (d.name.as_str(), if d.name == d.model { "" } else { d.model.as_str() }, told::reach(d.reach)),
        None if linked.is_some() => ("Headset", "", "Streaming".to_owned()),
        None => ("No headset", "", "Set up in Devices".to_owned()),
    };
    let state = match (linked, refresh) {
        (Some(_), Some(hz)) => format!("Streaming · {hz:.0} Hz"),
        (Some(_), None) => "Streaming".into(),
        _ => state,
    };
    let active = here || linked.is_some();
    let open = head.draw(ui, |area| {
        let row = area.pad(Pad::sides(space::edge(), 0.0));
        let side = area.pad(Pad::all(space::edge())).height();
        let parts = row.columns(&[Len::Is(side), Len::REST, Len::Is(size::TOOL)], space::edge());
        let plate = parts[0].stick(Stick::Centre, [side; 2]);
        if !plate.is_empty() {
            Model::new(Kind::Quest, code).plate(ui, &cx.studio.fonts, plate.corners().0, plate.size(), if here { 1.0 } else { 0.6 });
        }
        let words = parts[1];
        let lines = [(name, t::TEXT), (model, t::DIM), (state.as_str(), if active { t::OK } else { t::DIM })];
        let rows = lines.into_iter().filter(|(text, _)| !text.is_empty());
        let count = rows.clone().count();
        let labels = words.stick(Stick::Left, [words.width(), size::ROW * count as f32]);
        let bands = labels.rows(&[Len::Is(size::ROW); 3][..count], 0.0);
        for ((words, ink), band) in rows.zip(bands) {
            let ([x, y], _) = band.corners();
            touch::text(ui, &crate::theme::paint(), x, y, band.height(), band.width(), ink, words);
        }
        let tool = parts[2].pad(Pad::sides(0.0, space::edge()));
        tool.stick(Stick::TopRight, [size::TOOL; 2]).draw(ui, |_| {
            Tool::new("vr-its-page", Icon::Device, "Open Devices", "Show the headset, its files and setup").key(Bound::Own("D")).show(ui)
        }).unwrap_or(false)
    }).unwrap_or(false);
    if open {
        devices(cx);
    }
}

pub(super) fn devices(cx: &mut Cx<'_, '_>) {
    let hub = &mut cx.app.devices;
    let id = hub.headset().map(|d| d.id.clone());
    hub.adds = id.is_none();
    hub.inspect = id.clone();
    hub.performance = None;
    hub.picked = id;
    devices::open(cx.app);
}

/// The weapon picker and measurements share their column with the headset.
/// The service reports one held pose, never a tracking bit per hand.
pub(super) fn brief(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    head(cx);
    let status = status(cx);
    let path = status.and_then(route);
    let link = path.unwrap_or(if status.is_some() { "Waiting for a headset" } else { "No stream" });
    let tracking = crate::ui::kit::view_head::page_section(ui, "vr-brief-tracking", "Tracking", None, true);
    let pose = if status.is_some_and(|s| s.pose_held) { "Pose received" } else { "No pose" };
    if tracking {
        if let Some(headset) = &cx.app.vr_desk.tour_headset {
            let tracked = |on| if on { "Tracked" } else { "Not tracked" };
            for (id, name, on) in [
                ("tracking-head", "Head", headset.stream.pose_held),
                ("tracking-left", "Left hand", headset.hands[0]),
                ("tracking-right", "Right hand", headset.hands[1]),
            ] {
                fact(ui, id, name, tracked(on), "Tracking from the stand-in headset");
            }
        } else {
            fact(ui, "tracking", "Head", pose, "The game can also hold a test pose. It gives no separate reading per hand");
        }
    }
    if crate::ui::kit::view_head::page_section(ui, "vr-brief-link", "Link", None, true) {
        fact(ui, "connection", "Connection", link, "Route reported by the headset");
        if let Some(s) = status.filter(|_| path.is_some()) {
            let p = &s.perf;
            if let Some(rate) = p.encoding.actual_mbps {
                let words = p.wire.rate_mbps.or(p.encoding.target_mbps)
                    .map_or_else(|| format!("{rate:.0} Mbit/s"), |top| format!("{rate:.0} of {top:.0} Mbit/s"));
                fact(ui, "rate", "Rate", &words, "Measured stream rate, of what the pacing allows");
            }
            for (id, name, value, tip) in [
                ("way", "On the way", p.wire.one_way_ms.p50, "Median time for a frame to reach the headset"),
                ("photon", "Head to panel", p.wire.pose_to_photon_ms.p50, "Median time from head movement to display"),
                ("clock", "Round trip", p.wire.clock_rtt_ms, "Time to exchange clock readings"),
            ] {
                if let Some(value) = value {
                    fact(ui, id, name, &format!("{} ms", ms(Some(value))), tip);
                }
            }
        }
        let streaming = status.is_some();
        stream_buttons(cx, streaming);
    }
}

/// Found, streamed to, paired: each with how it stands.
fn steps(cx: &mut Cx<'_, '_>, status: Option<&VrStreamStatus>) {
    let ui = cx.ui;
    let play = &cx.studio.play.play;
    let mark = |on: bool| if on { Icon::Done } else { Icon::Clock };
    let line = |id: &str, on: bool, name: &str, value: &str, does: &str| {
        row::Row::new(&format!("vr-step-{id}"), name).list().icon(mark(on)).note(value).does(does).show(ui);
    };
    let quest = play.vr.quest.result.as_ref();
    let found = quest.is_some_and(|(_, r)| r.is_ok());
    let value = match quest {
        _ if play.vr.quest.busy() => "checking".to_owned(),
        Some((at, Ok(_))) => format!("Quest on USB, {} s ago", at.elapsed().as_secs()),
        Some((_, Err(_))) => "not found".to_owned(),
        None => "not checked".to_owned(),
    };
    let why = quest.and_then(|(_, r)| r.as_ref().err()).map_or("A headset on the network cannot be looked for: it finds the game", String::as_str);
    line("found", found, "USB check", &value, why);
    let value = status.map_or_else(|| "off".to_owned(), |s| s.port.map_or_else(|| "on".to_owned(), |p| format!("port {p}")));
    line("stream", status.is_some(), "Streaming", &value, "The game draws both eyes and waits for a headset to take them");
    let on = status.and_then(route);
    line("paired", on.is_some(), "Connection", on.unwrap_or("Not connected"), "The headset receives the stream and sends tracking data");
    let held = status.is_some_and(|s| s.pose_held);
    line("pose", held, "Head and hands", if held { "Pose received" } else { "No pose" }, "The game draws where the head is. A test pose counts too");
    let mut said = Vec::new();
    if !play.vr.usb.is_empty() {
        said.push((Level::Info, plain_words(&play.vr.usb)));
    }
    said.extend(quest.and_then(|(_, r)| r.as_ref().err()).map(|why| (Level::Warning, crate::plain::told(why))));
    live::note(ui, "vr-usb", &said);
    stream_buttons(cx, status.is_some());
}

fn stream_buttons(cx: &mut Cx<'_, '_>, streaming: bool) {
    let (ui, play) = (cx.ui, &cx.studio.play.play);
    let (busy, lab) = (play.vr.quest.busy(), play.over_lab());
    let check = Request::Vr(VrOp::CheckQuest);
    let no_check = if busy { Some("Waiting for USB") } else { lab.then_some("The game is on another Mac, and this looks at this one's USB") };
    let (name, tip, stream) = if streaming {
        ("Stop stream", "Stop sending pictures to the headset", Request::Vr(VrOp::Disable))
    } else {
        ("Use network", "Stream both eyes to a headset on this network", Request::Vr(VrOp::Enable { lan: true }))
    };
    let stand_in = cx.app.vr_desk.tour_headset.is_some();
    let off = if stand_in { Some("The headset is a stand-in".into()) } else { why_not(cx, &stream) };
    let buttons = [
        Button::new("vr-check", "Look on USB", "Looks at the Quest on this Mac's USB, and changes nothing on it").off(if stand_in { Some("The headset is a stand-in") } else { no_check }),
        Button::new("vr-network", name, tip).off(off.as_deref()),
    ];
    let sizes = buttons.each_ref().map(|button| [button.natural(ui), size::button()]);
    let mut picked = None;
    layout::column(ui, |column| {
        column.inset(Pad::all(space::edge()), |column| column.put(|w| {
            layout::flow(ui, w, [space::icon(); 2], &sizes, |n, area| {
                if buttons[n].width(area.width()).show(ui) {
                    picked = Some(n);
                }
            });
        }));
    });
    if let Some(what) = picked.map(|n| if n == 0 { check } else { stream }) {
        super::ask(cx, what);
    }
}

/// What the link does, second by second, once a headset is connected.
fn link_facts(cx: &mut Cx<'_, '_>, s: &VrStreamStatus, p95: &[Option<f32>], limit: f32) {
    let ui = cx.ui;
    let p = &s.perf;
    let none = || UNSAID.to_owned();
    let hz = p.transport.client_display_hz.or(p.frames.display_hz);
    fact(ui, "hz", "Its panel", &hz.map_or_else(none, |v| format!("{v:.0} Hz")), "How often the headset shows a picture");
    let picture = p.encoding.eye_width.zip(p.encoding.eye_height).map(|(w, h)| {
        let codec = p.encoding.codec.as_deref().map(|c| format!(", {}", c.to_ascii_uppercase())).unwrap_or_default();
        format!("{w} x {h} an eye{codec}")
    });
    fact(ui, "picture", "Picture sent", &picture.unwrap_or_else(none), "What each eye is encoded as, after its edges are squeezed");
    let rate = p.encoding.actual_mbps.map(|a| match p.wire.rate_mbps.or(p.encoding.target_mbps) {
        Some(to) => format!("{a:.0} of {to:.0} Mbit/s"),
        None => format!("{a:.0} Mbit/s"),
    });
    fact(ui, "rate", "Rate", &rate.unwrap_or_else(none), "What the frames took, of what the pacing allows");
    fact(ui, "way", "On the way", &spread(p.wire.one_way_ms).unwrap_or_else(none), "From the Mac's socket to the last byte in the headset");
    fact(ui, "decode", "In its decoder", &spread(p.wire.decode_ms).unwrap_or_else(none), "From a frame's bytes to its picture");
    fact(ui, "photon", "Head to panel", &spread(p.wire.pose_to_photon_ms).unwrap_or_else(none), "From where the head was to the picture of it, on the headset's own clock");
    fact(ui, "clock", "Round trip", &p.wire.clock_rtt_ms.map_or_else(none, |v| format!("{} ms", ms(Some(v)))), "Of the exchange the two clocks are matched by. Times across the link are out by half of it at most");
    let [lost, again] = match cx.studio.play.play.vr.perf.wire_counts() {
        Some(c) => [
            (format!("{} in a minute", c.lost()), format!("In the last minute: {} let go on the Mac, {} in the headset, {} decoded and never shown", c.dropped_mac, c.dropped_headset, c.superseded)),
            (format!("{} times", c.recoveries), format!("The picture was begun again after a loss, {} times with a whole one", c.keys_asked)),
        ],
        None => [(none(), "Frames that never showed".to_owned()), (none(), "How often the picture was begun again after a loss".to_owned())],
    };
    fact(ui, "lost", "Lost", &lost.0, &lost.1);
    fact(ui, "again", "Mended", &again.0, &again.1);
    let limit_words = format!("{limit:.0} ms, late");
    strip(ui, "vr-way", "On the way", "What 95 in 100 frames of each second were under. Over the line the pacing counts the link as late", p95, &[Rule { at: limit, name: &limit_words }], ink::PARTICLE);
    let rate = cx.studio.play.play.vr.perf.series(Metric::Mbps);
    strip(ui, "vr-rate", "Rate", "What the frames of each second took, Mbit/s", &rate, &[], ink::PICTURE);
}

/// The last minute of one number, a bar for each time it was read. It
/// stands empty before the first.
fn strip(ui: &Ui, id: &str, name: &str, does: &str, values: &[Option<f32>], rules: &[Rule<'_>], colour: [f32; 4]) {
    let mut gap = false;
    let mut bars = Vec::new();
    for (n, v) in values.iter().enumerate() {
        match v {
            Some(value) => bars.push(Bar { id: n as u64, value: *value, marked: false, gap: std::mem::take(&mut gap) }),
            None => gap = !bars.is_empty(),
        }
    }
    let most = bars.iter().map(|b| b.value).chain(rules.iter().map(|r| r.at)).fold(1.0_f32, f32::max);
    super::words_row(ui, name, crate::ui::kit::tokens::LABEL, ui.content_region_avail()[0]);
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::edge(), 0.0), |column| {
            column.band(LINK_H, |area| Chart { id, name, does, bars: &bars, rules, top: most * 1.15, colour, picks: false }.show(ui, area.size(), None));
        });
        column.space(space::icon());
    });
}

/// The scene a VR test starts, and the list it is chosen from.
fn scene_row(cx: &mut Cx<'_, '_>, picker: &mut LevelPicker) {
    let ui = cx.ui;
    let root = cx.app.data_root();
    let chosen = cx.studio.play.play.vr_scene.chosen(&root).clone();
    let title = match &chosen {
        Scene::ContentStage => "Content stage".to_owned(),
        Scene::Map(map) => cx.app.halo2_map_entries().iter().find(|e| e.stem.eq_ignore_ascii_case(map)).map_or_else(|| map.clone(), |e| e.label.to_string()),
    };
    fact(ui, "scene", &title, "", "What a VR test opens. The open document stays as it is");
    let mut at = None;
    buttons(ui, || {
        if Button::new("vr-scene-choose", "Choose a scene", "The levels of the disc, and the content stage").icon(Icon::Level).show(ui) {
            ui.open_popup(chain_row::SCENE_POPUP);
        }
        at = Some([ui.item_rect_min()[0], ui.item_rect_max()[1] + space::icon()]);
    });
    let stem = match &chosen {
        Scene::Map(map) => Some(map.as_str()),
        Scene::ContentStage => None,
    };
    let picked = at.and_then(|at| chain_row::scene_popup(ui, cx.app, picker, &mut cx.studio.map_list, cx.gpu, at, stem));
    if let Some(picked) = picked {
        let scene = &mut cx.studio.play.play.vr_scene;
        scene.failure = None;
        if let Err(why) = scene.choose(&root, picked.map_or(Scene::ContentStage, Scene::Map)) {
            cx.app.error(why);
        }
    }
}

/// What the Quest on USB has, and what to do next.
fn quest(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let apps = cx.studio.play.play.vr.quest.result.as_ref().and_then(|(_, r)| r.as_ref().ok());
    let command = apps.and_then(|a| a.command());
    let has = |on: Option<bool>| on.map_or("not looked at", |on| if on { "installed" } else { "missing" });
    let alone = apps.filter(|a| a.game);
    let files = if apps.is_some() { "none" } else { "not looked at" };
    fact(ui, "viewer", "Viewer", has(apps.map(|a| a.viewer)), "Shows the game this Mac streams");
    fact(ui, "alone", "Standalone", has(apps.map(|a| a.game)), "Runs the game on the headset itself");
    fact(ui, "files", "Its game files", alone.map_or(files, |a| if a.files { "there" } else { "missing" }), "The disc's files the standalone game reads");
    fact(ui, "launch", "Its last start", &alone.map_or_else(|| files.to_owned(), |a| a.last_launch()), "What it said of itself when it was last opened");
    let next = apps.map_or("Look on USB says what the headset has", |a| a.next());
    live::note(ui, "vr-next", &[(Level::Info, next.to_owned())]);
    let mut builds = false;
    buttons(ui, || {
        let off = command.is_none().then_some("There is no command to run now");
        let does = command.unwrap_or("Copies what to run next on this Mac");
        if Button::new("vr-command", "Copy the command", does).icon(Icon::Copy).off(off).show(ui)
            && let Some(command) = command
        {
            interact::set_system_text(ui, command);
        }
        bar::next(ui);
        builds = Button::new("vr-builds", "Quest builds", "Opens Devices, which builds and installs the Quest apps").icon(Icon::Device).show(ui);
    });
    if builds {
        cx.app.device_build.open_target = Some(crate::device_build::Target::Quest);
    }
}

/// The game's own rates and load, and a record of every number read.
fn numbers(cx: &mut Cx<'_, '_>, status: Option<&VrStreamStatus>) {
    let ui = cx.ui;
    let nothing = VrStreamStatus::default();
    let p = &status.unwrap_or(&nothing).perf;
    for (id, name, value, does) in [
        ("drawn", "Draws", p.frames.game_fps.map(|v| format!("{v:.0} a second")), "Pictures of both eyes the game handed over"),
        ("sent", "Sends", p.frames.stream_fps.map(|v| format!("{v:.0} a second")), "Encoded frames that left the Mac"),
        ("cpu", "Processor", p.process.cpu_percent.map(|v| format!("{v:.0}%")), "Of one core. 200% is two of them"),
        ("memory", "Memory", p.process.resident_bytes.map(crate::play::engine::live::bytes), "What the game's process holds"),
    ] {
        fact(ui, id, name, &value.unwrap_or_else(|| UNSAID.into()), does);
    }
    let perf = &mut cx.studio.play.play.vr.perf;
    let recording = perf.recording().is_some();
    let none = (status.is_none() && !recording).then_some("Nothing is streamed yet");
    let (mut record, mut copy) = (false, false);
    buttons(ui, || {
        let (words, does) = if recording { ("Stop the record", "Ends the file") } else { ("Record the numbers", "Writes each second's numbers to a file until it is stopped") };
        record = Button::new("vr-numbers", words, does).off(none).show(ui);
        bar::next(ui);
        copy = Button::new("vr-summary", "Copy a summary", "The last minute in words").icon(Icon::Copy).off(none).show(ui);
    });
    if record && recording {
        perf.stop_recording();
    } else if record {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if let Err(why) = perf.start_recording(&cx.app.data_root(), now) {
            perf.say(why, true);
        }
    }
    if copy {
        interact::set_system_text(ui, &perf.summary());
        perf.say("Summary copied", false);
    }
    if !perf.line.is_empty() {
        note(ui, &plain_words(&perf.line));
    }
}

/// The recordings the game keeps, and the replay of one.
fn recordings(cx: &mut Cx<'_, '_>, paired: bool) {
    let ui = cx.ui;
    let play = &cx.studio.play.play;
    let picked = play.bench.file.clone().or_else(|| play.vr.picked.clone());
    let playing = play.bench.playing;
    let list = play.vr.recordings.clone();
    let mut asked = None;
    let source = play.bench.source;
    let none = if paired { playing.then_some("Stop the replay first") } else { Some(NO_TEST) };
    for (id, words, does, icon, mode) in [
        ("vr-motion-live", "The headset", "Its head and hands move the game's", Icon::Headset, SourceMode::Live),
        ("vr-motion-none", "Nothing", "The head and the hands stay where they are", Icon::Pause, SourceMode::None),
    ] {
        if row::Row::new(id, words).list().icon(icon).does(does).selected(paired && source == mode, cx.focused).off(none).show(ui).clicked {
            asked = Some(BenchOp::Source { mode, file: None, speed: None });
        }
    }
    let empty = if paired { "No recordings: a headset's motion is kept while one is on" } else { "No recordings: start a VR test first" };
    live::list(ui, "##vr-recordings", RECORDINGS, list.len(), empty, || {
        for r in &list {
            let on = source == SourceMode::Replay && picked.as_deref() == Some(r.name.as_str());
            let id = format!("vr-motion-{}", r.name);
            let off = (playing && !on).then_some("Stop the replay first");
            let icon = if on && playing { Icon::Play } else { Icon::Record };
            let hit = row::Row::new(&id, &r.name).list().icon(icon).note(&format!("{:.0} s", r.span_s)).does("Moves the head and the hands of the game as they were").selected(on, cx.focused).off(off).show(ui);
            if hit.opened {
                asked = Some(BenchOp::Play { file: Some(r.name.clone()), speed: None });
            } else if hit.clicked && !on {
                asked = Some(BenchOp::Source { mode: SourceMode::Replay, file: Some(r.name.clone()), speed: None });
            }
            if hit.clicked {
                cx.studio.play.play.vr.picked = Some(r.name.clone());
            }
        }
    });
    let off = if playing { Some("Stop the replay first") } else { (!paired).then_some(NO_TEST) };
    let speed = Num { id: "vr-speed", name: "Speed", does: "How fast it is replayed", unit: "x", ends: [0.25, 2.0], decimals: 2, was: Some(1.0), off, ..Num::default() };
    if let Some(v) = speed.show(ui, cx.studio.play.play.bench.speed as f32) {
        asked = Some(BenchOp::Source { mode: SourceMode::Replay, file: None, speed: Some(f64::from(v)) });
    }
    let none = if paired { picked.is_none().then_some("Pick a recording first") } else { Some(NO_TEST) };
    buttons(ui, || {
        if playing {
            if Button::new("vr-replay-stop", "Stop", "Ends the replay and says how far off its aim was").icon(Icon::Stop).show(ui) {
                asked = Some(BenchOp::Stop);
            }
        } else if Button::new("vr-replay", "Replay", "Moves the head and the hands of the game as they were").icon(Icon::Play).off(none).show(ui) {
            asked = Some(BenchOp::Play { file: None, speed: None });
        }
    });
    if let Some(op) = asked {
        super::ask(cx, Request::Bench(op));
    }
    let aim = cx.studio.play.play.vr.replay.as_ref().map_or_else(|| "nothing replayed yet".to_owned(), |r| format!("{:.2}\u{b0}, {:.2}\u{b0} at most", r.aim.mean_deg, r.aim.max_deg));
    fact(ui, "aim", "Aim off by", &aim, "How far the aim was from where it was recorded");
}

/// A head and hands for the game to draw with no headset on.
fn test_pose(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let home = Pose::default();
    let mut pose = cx.studio.play.play.vr.pose;
    let row = |id, name, does, unit, ends, decimals, was| Num { id, name, does, unit, ends, decimals, was: Some(was), ..Num::default() };
    let set = |to: Option<f32>, place: &mut f32| *place = to.unwrap_or(*place);
    set(row("vr-pose-yaw", "Head turned", "To the left is more", "\u{b0}", [-180.0, 180.0], 0, home.yaw_deg).show(ui, pose.yaw_deg), &mut pose.yaw_deg);
    set(row("vr-pose-pitch", "Head tilted", "Up is more", "\u{b0}", [-80.0, 80.0], 0, home.pitch_deg).show(ui, pose.pitch_deg), &mut pose.pitch_deg);
    set(row("vr-pose-up", "Head height", "Above the floor", "m", [0.2, 2.2], 2, home.head[1]).show(ui, pose.head[1]), &mut pose.head[1]);
    let changed = pose.hands != home.hands;
    layout::column(ui, |column| column.inset(Pad::sides(space::edge(), 0.0), |column| {
        column.put(|_| toggle(ui, "vr-pose-hands", &Tip::new("Hands", "Sends two hands with the head"), &mut pose.hands, changed, None));
    }));
    cx.studio.play.play.vr.pose = pose;
    let what = Request::Vr(VrOp::Pose { yaw_deg: pose.yaw_deg, pitch_deg: pose.pitch_deg, head: pose.head, hands: pose.hands });
    let off = why_not(cx, &what).or_else(|| (!cx.studio.play.play.vr.on()).then(|| "Stream first: the game draws no eyes yet".to_owned()));
    let mut sent = false;
    buttons(ui, || sent = Button::new("vr-pose-send", "Send it", "The game holds a pose for a second. Send it again to keep it").off(off.as_deref()).show(ui));
    if sent {
        super::ask(cx, what);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_is_only_said_when_a_headset_is_there() {
        let mut s = VrStreamStatus { lan: true, ..VrStreamStatus::default() };
        assert_eq!(route(&s), None, "listening is not a headset");
        s.perf.transport.route = Some("usb".into());
        assert_eq!(route(&s), Some("USB"));
        s.perf.transport.route = Some("lan".into());
        assert_eq!(route(&s), Some("the network"));
    }

    #[test]
    fn seconds_with_no_number_are_neither_late_nor_on_time() {
        assert_eq!(late_seconds(&[None, Some(5.0), Some(30.0), None], 12.0), [1, 2]);
        assert_eq!(quality([1, 2]), "late in 1 of 2 s");
        assert_eq!(quality([0, 2]), "on time for 2 s");
        assert_eq!(quality(late_seconds(&[None], 12.0)), "not measured yet");
    }
}
