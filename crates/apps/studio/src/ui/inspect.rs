//! The Face lens and the strip (docs/apps/studio/inspect.md, "A face" and
//! "Time"): a `game:face/..` or `game:pixel/..` link's Inspect pane. The Face is
//! explained from the open level's `sbsp` (`app::inspect`), so it draws with
//! no game; the strip's speed and step size are the game's `game_speed` and
//! the global bar's Step. Every control is provided by `ui::kit`.
use dear_imgui_rs::Ui;

use super::frame;
use crate::app::App;
use crate::app::graph::Address;
use crate::app::inspect::{self, Explained, Place, hit_address};
use crate::play::inspect::{Ask, SPEEDS, STEPS};
use crate::play::pair::Request;
use crate::theme;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::layout::{self, Area, Dock, Pad, Stick};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::{bar, face_pair, field::Shown, form, tabs, words};

mod table;
mod views;

use crate::app::world_tool::WorldTool;
use crate::ui::shell::{Cx, Pane, Place as DockSide, Status};
use crate::ui::kit::button::{Button, Tool as ToolButton};

const FACE_PANE: &str = "inspect-face";

pub(crate) struct Tool;

impl crate::ui::screens::world::Hand for Tool {
    fn tool(&self) -> WorldTool { WorldTool::Inspect }
    fn name(&self) -> &'static str { "Inspect" }
    fn icon(&self) -> Icon { Icon::Search }
    fn does(&self) -> &'static str { "Pick a face or object in the game. Shift-click samples lights at a pixel" }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.show_pane("inspect-details");
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        bar::centred(cx.ui, size::field(), || views::choose(cx.ui, cx.app, cx.room[0]));
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new("inspect-details", "Inspect", Icon::Search, DockSide::Right).size(size::RIGHT.0)];
        if app.pairing.inspect.lens == 0 && current(app).is_some() {
            // The header, tools, three edges, one spare row and the foot tabs.
            let height = size::PANE_TITLE + size::PANE_TOOLS + size::BAND
                + 4.0 * table::ROW.height() + size::FOOT_TAB;
            panes.push(Pane::new(FACE_PANE, "Neighbours", Icon::Graph, DockSide::Foot).size(height));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let rest = current(app);
        if id == FACE_PANE {
            if let Some(e) = rest.and_then(|s| app.explain_face(&s).ok()) {
                face_foot(cx, &e);
            }
            return;
        }
        let picked = app.pairing.inspect.landed.as_ref().and_then(|address| match address {
            Address::Other { rest, .. } => Some(rest.clone()),
            _ => None,
        });
        Area::here(ui, cx.room).scroll(ui, "##inspect-pick", |column| {
            column.put(|_| pane(cx, picked.as_deref(), false));
        });
    }

    fn status(&self, app: &App) -> Status {
        let hint = if app.pairing.inspect.lens == 0 && current(app).is_some() {
            "Select an edge to compare both faces. Double-click a neighbour to go to it."
        } else if app.pairing.published.is_some() {
            "Click a surface or object to inspect it. Shift-click to sample a pixel."
        } else {
            "Play the level to pick a surface, or check the open level for seams."
        };
        Status { hint: hint.into(), ..Default::default() }
    }
}

fn current(app: &App) -> Option<String> {
    let Address::Other { rest, .. } = app.pairing.inspect.landed.as_ref()? else { return None };
    face_of(app, rest).ok()
}

fn v3(v: [f32; 3]) -> String {
    format!("{:.2} {:.2} {:.2}", v[0], v[1], v[2])
}

fn v2(v: [f32; 2]) -> String {
    format!("{:.3} {:.3}", v[0], v[1])
}

/// The face a `game:` address stands for: its own, or the one the pixel's
/// pick met.
fn face_of(app: &App, rest: &str) -> Result<String, String> {
    match inspect::place_of(rest) {
        Place::Face(_) => Ok(rest.to_owned()),
        Place::Pixel => app
            .pairing
            .inspect
            .hits
            .get(&format!("game:{rest}"))
            .and_then(hit_address)
            .and_then(|a| match a {
                Address::Other { rest, .. } => Some(rest),
                _ => None,
            })
            .ok_or_else(|| "The pick met no face of the level at this pixel".to_owned()),
        Place::Other => Err(format!("game:{rest} is not a face")),
    }
}

fn title(rest: &str) -> String {
    match inspect::place_of(rest) {
        Place::Face(f) => format!("Face {} · Part {}", f.triangle, f.part),
        Place::Pixel => {
            let at = rest.rsplit('/').next().unwrap_or_default();
            at.split_once('@').map_or_else(|| "Pixel".into(), |(xy, frame)| {
                let xy = xy.replace(',', ", ");
                format!("Pixel {xy} · Frame {frame}")
            })
        }
        Place::Other => rest.strip_prefix("object/").map_or_else(|| "Object".into(), |id| format!("Object {id}")),
    }
}

/// The same inspector serves a picture pick and an address opened from
/// Problems or the chain.
pub(super) fn pane(cx: &mut Cx<'_, '_>, picked: Option<&str>, show_comparison: bool) {
    let (ui, app) = (cx.ui, &mut *cx.app);
    let source = picked.and_then(|rest| face_of(app, rest).ok());
    layout::column(ui, |column| {
        if show_comparison {
            column.put(|width| views::choose(ui, app, width));
        }
        let lens = app.pairing.inspect.lens;
        let mut face_foot_shown = !show_comparison && lens == 0
            && app.frame.panes.rect(FACE_PANE).is_some();

        if let Some(rest) = picked.filter(|rest| inspect::place_of(rest) == Place::Pixel) {
            let heading = title(rest);
            let (name, note) = heading.split_once(" · ").unwrap_or((&heading, ""));
            column.put(|_| {
                if band(ui, "inspect-pixel", name, note, true)
                    && (lens != 1 || app.pairing.inspect.sample.is_none())
                    && let Some(face) = &source
                {
                    open_face(ui, app, face, &title(face));
                }
            });
        }
        match lens {
            1 => column.put(|_| views::why(ui, app, picked, source.as_deref())),
            2 => column.put(|_| {
                if Button::new("inspect-rendering", "Open Rendering", "Shows the running game's passes and timing").show(ui) {
                    app.open_tool_page(crate::app::shell::LinkPage::Rendering);
                }
            }),
            3 => column.put(|_| views::values(ui, app)),
            _ => {
                let explained = column.put(|_| {
                    if let Some(rest) = &source {
                        details(ui, app, rest)
                    } else {
                        words::wrapped(ui, "Pick a surface in the game or open a face from Problems.");
                        None
                    }
                });
                if show_comparison && let Some(e) = &explained {
                    column.put(|_| comparison(ui, app, e));
                }
                face_foot_shown &= explained.is_some();
                if !face_foot_shown && column.put(|_| check(ui, app)) {
                    cx.studio.problems.only("check", "geometry.seams");
                } else if face_foot_shown && let Some(note) = &app.pairing.inspect.check_note {
                    column.put(|_| words::note(ui, note, None));
                }
            }
        }
        column.put(|_| rail(ui, app, picked, source.as_deref(), lens != 0));
        if lens == 0 && source.is_some() && !show_comparison {
            column.put(|_| {
                if band(ui, "inspect-pixel-colour", "Pixel colour", "", true) {
                    inspector_note(ui, "The game reports the face. It cannot say which passes drew this pixel.");
                }
            });
        }
        if !show_comparison && !face_foot_shown {
            column.put(|width| {
                if band(ui, "inspect-time", "Time", "", true) {
                    strip(ui, app, width);
                    if let Some(note) = &app.pairing.inspect.note {
                        words::note(ui, &crate::plain::told(note), Some(theme::WARN));
                    }
                }
            });
        } else if face_foot_shown && let Some(note) = &app.pairing.inspect.note {
            column.put(|_| words::note(ui, &crate::plain::told(note), Some(theme::WARN)));
        }
    });
}

/// A fold belongs to its pane's ImGui window and ID scope.
fn band(ui: &Ui, id: &str, title: &str, note: &str, initially_open: bool) -> bool {
    let key = ui.get_id(id);
    let mut open = ui.with_current_state_storage(|state| state.get_bool(key, initially_open));
    if form::band(ui, id, title, note, &mut open) {
        ui.with_current_state_storage(|mut state| state.set_bool(key, open));
    }
    open
}

fn property(ui: &Ui, id: &str, tip: Tip<'_>, value: &str, link: bool) -> bool {
    let mut clicked = false;
    form::Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        let mut shown = Shown::new(id, tip, value, width);
        shown.ink = if link { t::LINK } else { t::TEXT };
        clicked = shown.show(ui).clicked;
    });
    clicked
}

fn open_face(ui: &Ui, app: &mut App, rest: &str, words: &str) {
    let tip = Tip::new("Face", "Open the surface under this pixel");
    if property(ui, "pick-face", tip, words, true) {
        app.pairing.inspect.lens = 0;
        frame::hop(app, Address::Other { kind: "game".into(), rest: rest.to_owned() });
    }
}


fn details(ui: &Ui, app: &mut App, rest: &str) -> Option<Explained> {
    let e = match app.explain_face(rest) {
        Ok(e) => e,
        Err(why) => {
            words::wrapped(ui, "This face was not found in the open level. Check the level and its structure.");
            tips::says(ui, why);
            return None;
        }
    };
    show_face(ui, app, rest, &e);
    Some(e)
}

fn select_edge(app: &mut App, e: &Explained) {
    let state = &mut app.pairing.inspect;
    if state.focus_face.as_deref() != Some(e.address.as_str()) {
        state.focus_face = Some(e.address.clone());
        state.edge = e.neighbours.iter().filter(|(_, other)| other.is_some())
            .max_by(|a, b| a.0.lightmap_gap.total_cmp(&b.0.lightmap_gap))
            .map_or(0, |(n, _)| n.edge as usize);
    }
}

fn show_face(ui: &Ui, app: &mut App, rest: &str, e: &Explained) {
    select_edge(app, e);
    let edge = app.pairing.inspect.edge;
    let (near, gap) = e.neighbours.iter().find(|(n, _)| n.edge as usize == edge)
        .map_or((None, None), |(n, a)| (a.as_deref(), a.as_ref().map(|_| n.lightmap_gap)));
    let next = near.and_then(|a| a.strip_prefix("game:"));
    let neighbour = next.and_then(|a| app.explain_face(a).ok());
    let material = e.material.map_or_else(|| "Unknown".to_owned(), |m| m.to_string());
    let mut hop = None;
    layout::column(ui, |column| {
        column.put(|_| face_properties(ui, rest, e, &material, gap, neighbour.as_ref(), edge));
        if !e.findings.is_empty() {
            column.put(|_| face_findings(ui, e));
        }
        if column.put(|_| band(ui, "inspect-lightmap", "Lightmap coordinates", "", true)) {
            let f = &e.face;
            column.inset(Pad { top: t::space::GROUP, bottom: t::space::EDGE, ..Pad::sides(t::space::EDGE, 0.0) }, |picture| {
                picture.band(size::UV_PLOT, |area| {
                    face_pair::show_lightmap(
                        ui, area.width(), f.positions, neighbour.as_ref().map(|n| n.face.positions),
                        f.lightmap_uvs, neighbour.as_ref().map(|n| n.face.lightmap_uvs), edge,
                        [Some(rest), next].map(|s| s.and_then(|s| inspect::FaceAddr::parse(s).ok()).map(|a| a.triangle)),
                    );
                });
            });
            column.put(|_| {
                if let Some(gap) = gap {
                    let mut note = format!("Lightmap gap {gap:.5}");
                    if gap > 0.0 {
                        note.push_str(". Possible seam. Check the brightness on each side in the game.");
                    }
                    property(ui, "inspect-lightmap-gap", Tip::new("Gap", &note), &format!("{gap:.3} of the page"), false);
                } else {
                    words::muted(ui, "No neighbour on this edge");
                }
                if let Some(other) = next.and_then(|a| inspect::FaceAddr::parse(a).ok()) {
                    let tip = Tip::new("Other side", "Open the face on the other side of this edge");
                    if property(ui, "inspect-other-side", tip, &format!("Face {}", other.triangle), true) {
                        hop = Some(other.address());
                    }
                }
            });
            if let Some(other) = next.and_then(|a| inspect::FaceAddr::parse(a).ok()) {
                let go = Button::new("inspect-go-neighbour", "Go to neighbour", "Opens the face on the other side of this edge").icon(Icon::Target);
                column.band(size::TOOL, |row| {
                    if action_right(ui, row, &go) {
                        hop = Some(other.address());
                    }
                });
            }
        }
        column.put(|_| {
            let f = &e.face;
            if band(ui, "inspect-vertices", "Vertices", &f.positions.len().to_string(), false) {
                for (i, &position) in f.positions.iter().enumerate() {
                    let title = format!("Vertex {}", i + 1);
                    let note = format!("Normal {} · Texture UV {} · Lightmap UV {}", v3(f.normals[i]), v2(f.uvs[i]), v2(f.lightmap_uvs[i]));
                    Row::new(&format!("inspect-vertex-{i}"), &title).note(&v3(position)).does(&note).list().show(ui);
                }
            }
        });
    });
    if let Some(address) = hop {
        frame::hop(app, address);
    }
}

fn action_right(ui: &Ui, area: Area, button: &Button<'_>) -> bool {
    area.inset(Stick::Right, [button.natural(ui), size::button()], Pad::sides(t::space::EDGE, 0.0))
        .draw(ui, |slot| button.clone().width(slot.width()).show(ui))
        .unwrap_or(false)
}

fn face_properties(
    ui: &Ui,
    rest: &str,
    e: &Explained,
    material: &str,
    gap: Option<f32>,
    neighbour: Option<&Explained>,
    edge: usize,
) {
    let Ok(at) = inspect::FaceAddr::parse(rest) else { return };
    if !band(ui, "inspect-face-properties", &format!("Face {}", at.triangle), "Level geometry", true) {
        return;
    }
    let f = &e.face;
    let place = match at.area {
        inspect::Area::Cluster(n) => format!("cluster {n}"),
        inspect::Area::Instance(n) => format!("placement {n}"),
    };
    let structure = format!("{}, {place}, part {}", at.bsp, at.part);
    let area = format!("{:.3} square units", f.area);
    let normal = f.face_normal.map(|n| format!("{n:.2}")).join(", ");
    for (id, name, value, note) in [
        ("structure", "Structure", structure.as_str(), e.address.as_str()),
        ("material", "Material", material, "The material index in the level structure"),
        ("area", "Area", area.as_str(), "The surface area of the face"),
        ("normal", "Normal", normal.as_str(), "The normal of the picked face"),
    ] {
        property(ui, &format!("inspect-face-{id}"), Tip::new(name, note), value, false);
    }
    if band(ui, "inspect-face-more", "Face measurements", "", false) {
        let rect = format!("{} to {} on the page", v2(e.lightmap_rect[0]), v2(e.lightmap_rect[1]));
        let scale = format!("{:.4} per unit", f.lightmap_uv_per_unit);
        property(ui, "inspect-lightmap-scale", Tip::new("Lightmap", &rect), &scale, false);
        let copy = Button::new("inspect-copy-face", "Copy face", "Copies the address and measured face properties").icon(Icon::Copy);
        if copy.show(ui) {
            let gap = gap.map(|gap| gap.to_string()).unwrap_or_default();
            crate::ui::interact::copy_table([vec![e.address.clone(), f.area.to_string(), material.to_owned(), v3(f.face_normal), gap]]);
        }
        layout::column(ui, |body| {
            body.inset(Pad::sides(t::space::EDGE, 0.0), |body| {
                body.band(size::UV_PLOT, |area| {
                    face_pair::show(
                        ui, area.size(), f.positions, neighbour.map(|n| n.face.positions),
                        f.lightmap_uvs, neighbour.map(|n| n.face.lightmap_uvs), edge,
                    );
                });
            });
        });
    }
}

fn face_findings(ui: &Ui, e: &Explained) {
    if band(ui, "inspect-findings", "Finding", &e.findings.len().to_string(), true) {
        for (i, finding) in e.findings.iter().enumerate() {
            let words = crate::plain::told(&finding.why);
            let icon = if inspect::severity(finding.kind) == "warning" { Icon::Warning } else { Icon::Info };
            let edge = (0..e.face.positions.len())
                .find(|&n| table::on_edge(e, finding, n))
                .map(|n| format!("Edge {}", table::edge_ends(e, n)));
            Row::new(&format!("inspect-finding-{i}"), table::finding_name(finding.kind))
                .icon(icon).note(edge.as_deref().unwrap_or("")).does(&words).list().show(ui);
            inspector_note(ui, &words);
        }
    }
}

fn inspector_note(ui: &Ui, note: &str) {
    layout::column(ui, |column| {
        column.inset(Pad { top: t::space::WORD - t::space::GROUP, ..Pad::sides(t::space::EDGE, 0.0) }, |body| {
            body.put(|width| words::paragraph(ui, note, t::LABEL, width));
        });
    });
}

fn face_foot(cx: &mut Cx<'_, '_>, e: &Explained) {
    let (ui, app) = (cx.ui, &mut *cx.app);
    select_edge(app, e);
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let seams = seam_button(app);
    let tick = app.pairing.published.as_ref().and_then(|state| state["tick"].as_u64())
        .map(|tick| format!("Tick {tick}"));
    let tick_width = tick.as_ref().map_or(0.0, |tick| ui.calc_text_size(tick)[0].ceil() + t::space::WORD);
    let strip_w = strip_width(ui);
    let action_w = seams.natural(ui) + tick_width;
    let transport_w = 2.0 * size::TOOL + t::space::ICON;
    let ran = if cx.room[0] >= transport_w + strip_w + action_w + 2.0 * t::space::EDGE {
        dock.top(size::PANE_TOOLS, |area| {
            let mut ran = false;
            bar::pane_tools(ui, area.width(), action_w, |end| match end {
                bar::End::Left => {
                    transport(ui, &mut cx.studio.play, app);
                    ui.same_line_with_spacing(0.0, t::space::ICON);
                    strip(ui, app, strip_w);
                }
                bar::End::Right => {
                    if let Some(tick) = &tick {
                        bar::said(ui, tick);
                        ui.same_line_with_spacing(0.0, t::space::WORD);
                    }
                    ran = bar::centred(ui, size::button(), || seams.clone().show(ui));
                }
            });
            ran
        })
    } else {
        let height = if cx.room[0] < strip_w { 2.0 * size::PANE_TOOLS } else { size::PANE_TOOLS };
        dock.top(height, |area| strip(ui, app, area.width()));
        dock.top(size::PANE_TOOLS, |area| action_right(ui, area, &seams))
    };
    if ran == Some(true) && check_seams(app) {
        cx.studio.problems.only("check", "geometry.seams");
    }
    dock.bottom(size::FOOT_TAB, |area| table::foot_tabs(ui, &mut app.pairing.inspect.vertices, area.width()));
    dock.fill(|area| {
        let (mut edge, vertices) = (app.pairing.inspect.edge, app.pairing.inspect.vertices);
        table::body(ui, app, e, &mut edge, vertices, area.size());
        app.pairing.inspect.edge = edge;
    });
}

fn transport(ui: &Ui, play: &mut super::play::PlayUi, app: &App) {
    let view = play.play.displayed_link(app);
    let pause = play.pause_ask(app, &view, false);
    let resume = view.paused || matches!(&pause, Some(Request::Mode { play: true, .. } | Request::Resume));
    let (icon, name, does) = if resume {
        (Icon::Play, "Resume", "Lets the game run on from here")
    } else {
        (Icon::Pause, "Pause", "Freezes the game to look around and edit")
    };
    if ToolButton::new("inspect-pause", icon, name, does)
        .off(pause.is_none().then_some("The game cannot pause or resume here"))
        .show(ui)
        && let Some(request) = pause
    {
        play.play.request(request);
    }
    bar::next(ui);
    if ToolButton::new("inspect-advance", Icon::Forward, "Step", "Runs the selected number of ticks, then pauses again")
        .off(view.step.refusal())
        .show(ui)
    {
        play.step_by(app.pairing.inspect.step_ticks());
    }
}

fn comparison(ui: &Ui, app: &mut App, e: &Explained) {
    let (mut edge, mut vertices) = (app.pairing.inspect.edge, app.pairing.inspect.vertices);
    table::show(ui, app, e, &mut edge, &mut vertices);
    app.pairing.inspect.edge = edge;
    app.pairing.inspect.vertices = vertices;
}

fn seam_button(app: &App) -> Button<'static> {
    Button::new("inspect-seams", "Check all faces", "Checks the level structure for possible seams and opens Problems")
        .off(app.session.source().is_none().then_some("Open a level first"))
}

fn check_seams(app: &mut App) -> bool {
    let mut ran = false;
    app.pairing.inspect.check_note = Some(match app.check_face_seams() {
        Ok(count) => {
            ran = true;
            format!("{count} seam findings in the level structure")
        }
        Err(why) => {
            app.log_only(why);
            "Could not read the level structure. See the Console for details.".into()
        }
    });
    ran
}

fn check(ui: &Ui, app: &mut App) -> bool {
    let mut ran = false;
    if seam_button(app).show(ui) {
        ran = check_seams(app);
    }
    if let Some(note) = &app.pairing.inspect.check_note {
        words::wrapped(ui, note);
    }
    ran
}

fn rail(ui: &Ui, app: &mut App, picked: Option<&str>, source: Option<&str>, initially_open: bool) {
    let state = &app.pairing.inspect;
    let hits: Vec<_> = state.landed.iter().chain(&state.rail).enumerate().filter_map(|(i, a)| {
        let Address::Other { rest, .. } = a else { return None };
        (Some(rest.as_str()) != picked && Some(rest.as_str()) != source).then(|| (i, a.clone(), title(rest)))
    }).collect();
    if hits.is_empty() {
        return;
    }
    if !band(ui, "inspect-other-hits", "Other hits", &hits.len().to_string(), initially_open) {
        return;
    }
    for (i, address, name) in hits {
        if Row::new(&format!("pick-rail-{i}"), &name).list().icon(Icon::Target)
            .does("Open another hit from the same pick").show(ui).clicked
        {
            frame::hop(app, address);
        }
    }
}

fn strip_sizes(ui: &Ui, steps: &[String], speeds: &[String]) -> [[f32; 2]; 5] {
    [
        [ui.calc_text_size("Step")[0].ceil(), size::TOOL],
        [tabs::segmented_width(ui, steps), size::TOOL],
        [ui.calc_text_size("ticks")[0].ceil(), size::TOOL],
        [ui.calc_text_size("Speed")[0].ceil(), size::TOOL],
        [tabs::segmented_width(ui, speeds), size::TOOL],
    ]
}

fn strip_width(ui: &Ui) -> f32 {
    let steps = STEPS.map(|step| step.to_string());
    let speeds = SPEEDS.map(|(label, _)| label.to_owned());
    let sizes = strip_sizes(ui, &steps, &speeds);
    sizes.iter().map(|size| size[0]).sum::<f32>() + (sizes.len() - 1) as f32 * t::space::ICON
}

/// The strip: the speed and the step size. The speed is the game's, so it
/// is off with no game; the game refuses it unless it is Studio's own.
fn strip(ui: &Ui, app: &mut App, width: f32) {
    let paired = app.pairing.published.as_ref().is_some_and(|s| s["paused"].is_boolean());
    let speeds = SPEEDS.map(|(label, _)| label.to_owned());
    let steps = STEPS.map(|step| step.to_string());
    let speed_labels = speeds.each_ref().map(String::as_str);
    let step_labels = steps.each_ref().map(String::as_str);
    let off = [(!paired).then_some("No game is paired"); SPEEDS.len()];
    let sizes = strip_sizes(ui, &steps, &speeds);
    let speed = app.pairing.inspect.speed;
    layout::flow(ui, width, [t::space::ICON, t::space::GROUP], &sizes, |cell, _| match cell {
        0 => bar::said(ui, "Step"),
        1 => {
            if let Some(i) = bar::centred(ui, size::field(), || {
                tabs::segmented_tips(ui, &step_labels, &["Ticks the game advances when Step is pressed"], "inspect-step", app.pairing.inspect.step)
            }) {
                app.pairing.inspect.step = i;
            }
        }
        2 => bar::said(ui, "ticks"),
        3 => bar::said(ui, "Speed"),
        _ => {
            if let Some(i) = bar::centred(ui, size::field(), || {
                tabs::segmented_all(ui, &speed_labels, &["Runs the game at its own speed", "Runs the game at half speed", "Runs the game at a quarter of its speed", "Runs the game at a tenth of its speed"], &off, "inspect-speed", speed)
            }) && i != speed
            {
                app.pairing.inspect.asks.push(Ask::Speed(i));
            }
        }
    });
}

/// Arrow keys move by one texel of the reported game window. Convert
/// back to the pane's fractions before the transport applies overscan.
pub(super) fn keys(ui: &Ui, app: &mut App) {
    use dear_imgui_rs::Key;
    let state = &app.pairing.inspect;
    let Some(answer) = &state.sample else { return };
    let Some(mut point) = state.point else { return };
    let Some((axis, dir)) = [(Key::LeftArrow, 0usize, -1.0), (Key::RightArrow, 0, 1.0),
        (Key::UpArrow, 1, -1.0), (Key::DownArrow, 1, 1.0)].into_iter()
        .find_map(|(key, axis, dir)| ui.is_key_pressed(key).then_some((axis, dir))) else { return };
    let Some(span) = answer["window"][axis].as_u64().filter(|s| *s > 0) else { return };
    point[axis] += dir / span as f32;
    let rect = crate::play::pane_size::pick_rect(app);
    let uv = [0, 1].map(|i| (point[i] - rect[i]) / (rect[i + 2] - rect[i]).max(f32::EPSILON));
    click(app, uv, true);
}

/// The Inspect tool's click on the picture at `uv` (fractions): a pick, sent
/// to the game once a frame. Shift hops to the pixel.
pub(super) fn click(app: &mut App, uv: [f32; 2], shift: bool) {
    app.pairing.inspect.asks.push(Ask::Pick { at: [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)], shift });
}
