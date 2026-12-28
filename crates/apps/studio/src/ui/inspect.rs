//! The Face lens and the strip (docs/apps/studio/inspect.md, "A face" and
//! "Time"): a `game:face/..` or `game:pixel/..` link's Inspect pane. The Face is
//! explained from the open level's `sbsp` (`app::inspect`), so it draws with
//! no game; the strip's speed and step size are the game's `game_speed` and
//! the global bar's Step. Every control is provided by `ui::kit`.
use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::seams::Finding;

use super::frame;
use crate::app::App;
use crate::app::graph::Address;
use crate::app::inspect::{self, Explained, Place, hit_address};
use crate::app::level_structure::room_words;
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
mod lightmap;
mod picture;

pub(crate) use picture::{click_edge, overlay};

use crate::app::world_tool::WorldTool;
use crate::ui::screens::running::Passes;
use crate::ui::shell::{Cell, Cx, Pane, Place as DockSide, Status};
use crate::ui::kit::button::{Button, Tool as ToolButton};

const FACE_PANE: &str = "inspect-face";
const VERTEX_PANE: &str = "inspect-vertices";
const HIT_PANE: &str = "inspect-hits";
const PASS_PANE: &str = "inspect-passes";

#[derive(Default)]
pub(crate) struct Tool {
    passes: Passes,
}

impl crate::ui::screens::world::Hand for Tool {
    fn tool(&self) -> WorldTool { WorldTool::Inspect }
    fn name(&self) -> &'static str { "Inspect" }
    fn icon(&self) -> Icon { Icon::Eyedrop }
    fn does(&self) -> &'static str { "Pick a face or object in the game. Shift-click samples lights at a pixel" }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.show_pane("inspect-details");
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut width = cx.room[0];
        let title = ui.calc_text_size("Inspect")[0].ceil() + size::TOOL + t::space::WORD;
        if width >= title + bar::gap_width() + size::COMBO_MIN {
            if Row::new("inspect-show", "Inspect").list().icon(Icon::Eyedrop).pitch(size::TOOL)
                .does("Shows the Inspect pane").show_width(ui, title).clicked
            {
                cx.show_pane("inspect-details");
            }
            bar::gap(ui);
            width -= title + bar::gap_width();
        }
        let was = cx.app.pairing.inspect.lens;
        bar::centred(ui, size::field(), || views::choose(ui, cx.app, width));
        if was != 2 && cx.app.pairing.inspect.lens == 2 {
            cx.show_pane(PASS_PANE);
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new("inspect-details", "Inspect", Icon::Eyedrop, DockSide::Right).size(size::RIGHT.0)];
        // The shell owns the tabs. Reserve room for three edges and one spare row.
        let height = size::PANE_TITLE + size::PANE_TOOLS + size::BAND
            + 4.0 * table::ROW.height() + size::FOOT_TAB;
        if app.pairing.inspect.lens == 0 && current(app).is_some() {
            panes.push(Pane::new(FACE_PANE, "Neighbours", Icon::Graph, DockSide::Foot).size(height));
            panes.push(Pane::new(VERTEX_PANE, "Vertices", Icon::Mesh, DockSide::Foot).size(height));
        } else if app.pairing.inspect.lens == 1 && app.pairing.inspect.sample.is_some() {
            panes.push(Pane::new(PASS_PANE, "Passes", Icon::Layers, DockSide::Foot).size(height));
            panes.push(Pane::new(HIT_PANE, "Other hits", Icon::Target, DockSide::Foot).size(height));
        } else if app.pairing.inspect.lens == 2 {
            panes.push(Pane::new(PASS_PANE, "Passes", Icon::Layers, DockSide::Foot).size(height));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let rest = current(app);
        if id == PASS_PANE {
            self.layers(cx);
            return;
        }
        if id == HIT_PANE {
            foot(cx, None, false);
            return;
        }
        if matches!(id, FACE_PANE | VERTEX_PANE) {
            if let Some(e) = rest.and_then(|s| app.explain_face(&s).ok()) {
                foot(cx, Some(&e), id == VERTEX_PANE);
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
        let face = (app.pairing.inspect.lens == 0).then(|| current(app)).flatten();
        let hint = if face.is_some() {
            "Click a gold edge or a Neighbours row to compare both faces. Double-click a neighbour to go to it."
        } else if app.pairing.has_game() {
            "Click a surface or object to inspect it. Shift-click to sample a pixel. F6 pauses or resumes the game."
        } else {
            "Play the level to pick a surface, or check the open level for seams."
        };
        let cells = face.as_deref().and_then(|face| app.inspect_findings(face)).map(|count| Cell {
            id: "inspect-finding-count",
            words: if count == 1 { "1 finding".into() } else { format!("{count} findings") },
            does: "Seam findings on the selected face",
            acts: false,
        }).into_iter().collect();
        Status { hint: hint.into(), cells }
    }
}

impl Tool {
    /// The game's passes beside the pick, below the same transport.
    fn layers(&mut self, cx: &mut Cx<'_, '_>) {
        let mut dock = Dock::new(cx.ui, Area::here(cx.ui, cx.room));
        let reset = Button::new("inspect-passes-reset", "Reset all", "Draws every pass as the game does")
            .off((self.passes.turned() == 0).then_some("Every pass is drawn"));
        if foot_bar(cx, &mut dock, Some(&reset)) {
            self.passes.reset(cx);
        }
        self.passes.layers(cx, dock.rest());
    }
}

fn current(app: &App) -> Option<String> {
    let Address::Other { rest, .. } = app.pairing.inspect.landed.as_ref()? else { return None };
    face_of(app, rest).ok()
}

fn tick_label(app: &App) -> Option<String> {
    app.pairing.published.as_ref().and_then(|state| state["tick"].as_u64())
        .or_else(crate::api::tour_state::paused_tick)
        .map(|tick| format!("Tick {}", words::thousands(tick as usize)))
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

/// Where a face is, by the name the Level pane gives it.
fn place_words(area: inspect::Area) -> String {
    match area {
        inspect::Area::Cluster(n) => room_words(n.into()),
        inspect::Area::Instance(n) => format!("Placement {n}"),
    }
}

fn place_name(area: inspect::Area) -> &'static str {
    match area {
        inspect::Area::Cluster(_) => "Room",
        inspect::Area::Instance(_) => "Built in",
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
        let mut foot_shown = !show_comparison && match lens {
            0 => [FACE_PANE, VERTEX_PANE].iter().any(|id| app.frame.panes.rect(id).is_some()),
            1 => [PASS_PANE, HIT_PANE].iter().any(|id| app.frame.panes.rect(id).is_some()),
            2 => app.frame.panes.rect(PASS_PANE).is_some(),
            _ => false,
        };

        if let Some(rest) = picked.filter(|rest| inspect::place_of(rest) == Place::Pixel) {
            let heading = title(rest);
            let (name, note) = heading.split_once(" · ").unwrap_or((&heading, ""));
            column.put(|_| {
                if !band_tools(ui, "inspect-pixel", name, note, true, size::TOOL, || {
                    if ToolButton::new("inspect-copy-pixel", Icon::Copy, "Copy pixel", "Copies the pixel address and frame").show(ui) {
                        crate::ui::interact::copy_table([vec![format!("game:{rest}")]]);
                    }
                }) {
                    return;
                }
                if lens == 1 && let Some(sample) = &app.pairing.inspect.sample {
                    views::pixel(ui, sample);
                } else if let Some(face) = &source {
                    open_face(ui, app, face, &title(face));
                }
            });
        }
        match lens {
            1 => column.put(|_| views::why(ui, app, picked, source.as_deref())),
            2 => column.put(|_| {
                words::wrapped(ui, "Turn a pass off or draw it alone under Passes, and watch the picture.");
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
                foot_shown &= explained.is_some();
                if !foot_shown && column.put(|_| check(ui, app)) {
                    cx.studio.problems.only("check", "geometry.seams");
                } else if foot_shown && let Some(note) = &app.pairing.inspect.check_note {
                    column.put(|_| words::note(ui, note, None));
                }
            }
        }
        column.put(|_| rail(ui, app, picked, source.as_deref(), lens != 0));
        if lens == 0 && source.is_some() && !show_comparison {
            column.put(|_| {
                if band(ui, "inspect-pixel-colour", "Pixel colour", "", true) {
                    inspector_note(ui, "This game can show the face only. It cannot say which passes drew this pixel.");
                }
            });
        }
        if !show_comparison && !foot_shown {
            column.put(|width| {
                if band(ui, "inspect-time", "Time", "", true) {
                    strip(ui, app, width);
                    if let Some(note) = &app.pairing.inspect.note {
                        words::note(ui, &crate::plain::told(note), Some(theme::WARN));
                    }
                }
            });
        } else if foot_shown && let Some(note) = &app.pairing.inspect.note {
            column.put(|_| words::note(ui, &crate::plain::told(note), Some(theme::WARN)));
        }
    });
}

/// A fold belongs to its pane's ImGui window and ID scope.
fn band(ui: &Ui, id: &str, title: &str, note: &str, initially_open: bool) -> bool {
    band_tools(ui, id, title, note, initially_open, 0.0, || {})
}

fn band_tools(ui: &Ui, id: &str, title: &str, note: &str, initially_open: bool, width: f32, tools: impl FnOnce()) -> bool {
    let key = ui.get_id(id);
    let mut open = ui.with_current_state_storage(|state| state.get_bool(key, initially_open));
    if form::band_with(ui, id, title, note, &mut open, width, tools) {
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
            column.put(|_| face_findings(ui, e, &mut app.pairing.inspect.edge));
        }
        if lightmap::plot(ui, column, e, neighbour.as_ref(), edge) {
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
    let key = ui.get_id("inspect-show-measurements");
    let mut measurements = ui.with_current_state_storage(|s| s.get_bool(key, false));
    if !band_tools(ui, "inspect-face-properties", &format!("Face {}", at.triangle), "Level geometry", true, size::TOOL, || {
        if ToolButton::new("#inspect-face-more", Icon::More, "Face measurements", "Shows the lightmap scale, local projection and Copy face")
            .switch(measurements).show(ui)
        {
            measurements = !measurements;
            ui.with_current_state_storage(|mut s| s.set_bool(key, measurements));
        }
    }) {
        return;
    }
    let f = &e.face;
    let place = place_words(at.area);
    let structure = format!("{}, part {}", at.bsp, at.part);
    let area = format!("{:.3} square units", f.area);
    let normal = f.face_normal.map(|n| format!("{n:.2}")).join(", ");
    for (id, name, value, note) in [
        ("room", place_name(at.area), place.as_str(), "Where in the level the face is"),
        ("structure", "Structure", structure.as_str(), e.address.as_str()),
        ("material", "Material", material, "The material index in the level structure"),
        ("area", "Area", area.as_str(), "The surface area of the face"),
        ("normal", "Normal", normal.as_str(), "The normal of the picked face"),
    ] {
        property(ui, &format!("inspect-face-{id}"), Tip::new(name, note), value, false);
    }
    if measurements {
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

/// The findings of one kind together, in the order of the first of each: a
/// face with nineteen of one kind has one row for them, opened by a click.
fn alike(findings: &[Finding]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, finding) in findings.iter().enumerate() {
        match groups.iter_mut().find(|g| findings[g[0]].kind == finding.kind) {
            Some(group) => group.push(i),
            None => groups.push(vec![i]),
        }
    }
    groups
}

fn face_findings(ui: &Ui, e: &Explained, edge: &mut usize) {
    if !band(ui, "inspect-findings", "Finding", &e.findings.len().to_string(), true) {
        return;
    }
    let edges: Vec<_> = e.findings.iter().map(|finding| {
        (0..e.face.positions.len()).find(|&n| table::on_edge(e, finding, n))
    }).collect();
    // Several findings can belong to one edge. Keep the chosen explanation
    // until the user moves to a different edge in the table.
    let key = ui.get_id("inspect-selected-finding");
    let owner = ui.get_id("inspect-finding-owner");
    let face_edge = |n: usize| ui.get_id(&format!("{}-{n}", e.address)).raw() as i32;
    let active = face_edge(*edge);
    let mut selected = ui.with_current_state_storage(|s| {
        let last = s.get_int(key, -1) as usize;
        (s.get_int(owner, -1) == active && last < edges.len()).then_some(last)
    }).or_else(|| edges.iter().position(|&n| n == Some(*edge)))
        .or_else(|| edges.iter().position(Option::is_none));
    let mut picked = None;
    for group in alike(&e.findings) {
        let (finding, several) = (&e.findings[group[0]], group.len() > 1);
        let name = table::finding_name(finding.kind);
        if several {
            let fold = ui.get_id(&format!("inspect-findings-{name}"));
            let open = ui.with_current_state_storage(|s| s.get_bool(fold, false));
            let hit = Row::new(&format!("inspect-findings-{name}"), name)
                .icon(table::finding_icon(finding.kind)).tree(0, Some(open)).note(&group.len().to_string())
                .does("Several that say the same. Opens the list of them")
                .selected(!open && selected.is_some_and(|i| group.contains(&i)), false).show(ui);
            if let Some(to) = hit.fold.or_else(|| hit.clicked.then_some(!open)) {
                ui.with_current_state_storage(|mut s| s.set_bool(fold, to));
            }
            if !open {
                continue;
            }
        }
        for i in group {
            let finding = &e.findings[i];
            let detail = crate::plain::told(&finding.why);
            let edge_note = edges[i].map(|n| format!("Edge {}", table::edge_ends(e, n)));
            // Inside a fold the name is said already: the rows say how they differ.
            let note = edge_note.unwrap_or_else(|| if several { format!("{:.4}", finding.size) } else { String::new() });
            let id = format!("inspect-finding-{i}");
            let row = Row::new(&id, name).icon(table::finding_icon(finding.kind)).note(&note).does(&detail).selected(selected == Some(i), false);
            let row = if several { row.tree(1, None) } else { row.list() };
            if row.show(ui).clicked {
                picked = Some(i);
            }
        }
    }
    if let Some(i) = picked {
        if let Some(side) = edges[i] {
            *edge = side;
        }
        selected = Some(i);
        let active = face_edge(*edge);
        ui.with_current_state_storage(|mut s| {
            s.set_int(key, i as i32);
            s.set_int(owner, active);
        });
    }
    if let Some(i) = selected {
        let finding = &e.findings[i];
        let detail = if finding.kind == geometry_edit::mesh_edit::seams::Kind::LightmapSeam {
            "The faces meet in the level. Their shared edge falls in two places on the lightmap.".to_owned()
        } else {
            crate::plain::told(&finding.why)
        };
        inspector_note(ui, &detail);
    }
}

fn inspector_note(ui: &Ui, note: &str) {
    layout::column(ui, |column| {
        column.inset(Pad { top: t::space::WORD - t::space::GROUP, ..Pad::sides(t::space::EDGE, 0.0) }, |body| {
            body.put(|width| words::paragraph(ui, note, t::LABEL, width));
        });
    });
}

fn foot(cx: &mut Cx<'_, '_>, face: Option<&Explained>, vertices: bool) {
    let (ui, app) = (cx.ui, &mut *cx.app);
    if let Some(e) = face {
        select_edge(app, e);
    }
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let seams = face.map(|_| seam_button(app));
    if foot_bar(cx, &mut dock, seams.as_ref()) && check_seams(cx.app) {
        cx.studio.problems.only("check", "geometry.seams");
    }
    let app = &mut *cx.app;
    dock.fill(|area| {
        if let Some(e) = face {
            let mut edge = app.pairing.inspect.edge;
            table::body(ui, app, e, &mut edge, vertices, area.size());
            app.pairing.inspect.edge = edge;
        } else {
            table::hits(ui, app, area.size());
        }
    });
}

/// The tools over a foot pane: the transport, the strip, the tick, and
/// `act` at the end. Whether `act` was pressed.
fn foot_bar(cx: &mut Cx<'_, '_>, dock: &mut Dock<'_>, act: Option<&Button<'_>>) -> bool {
    let (ui, app) = (cx.ui, &mut *cx.app);
    let tick = tick_label(app);
    let tick_width = tick.as_ref().map_or(0.0, |tick| ui.calc_text_size(tick)[0].ceil() + size::TOOL + t::space::WORD);
    let strip_w = strip_width(ui);
    let act_w = act.map_or(0.0, |b| b.natural(ui));
    let action_w = act_w + tick_width
        + if act.is_some() && tick.is_some() { bar::strip_rule_width() } else { 0.0 };
    let transport_w = 2.0 * size::TOOL + t::space::ICON;
    let ran = if cx.room[0] >= transport_w + strip_w + action_w + 2.0 * t::space::EDGE {
        dock.top(size::PANE_TOOLS, |area| {
            let mut ran = false;
            bar::pane_tools(ui, area.width(), action_w, |end| match end {
                bar::End::Left => {
                    transport(ui, &mut cx.studio.play, app);
                    bar::next(ui);
                    strip(ui, app, strip_w);
                }
                bar::End::Right => {
                    if let Some(tick) = &tick {
                        if Row::new("inspect-tick", tick).list().icon(Icon::Clock).pitch(size::TOOL)
                            .does("Copies the current game tick").show_width(ui, tick_width).clicked
                        {
                            crate::ui::interact::copy_table([vec![tick.clone()]]);
                        }
                        if act.is_some() {
                            bar::gap(ui);
                        }
                    }
                    if let Some(act) = act {
                        ran = bar::centred(ui, size::button(), || act.show(ui));
                    }
                }
            });
            ran
        })
    } else {
        let height = if cx.room[0] < strip_w { 2.0 * size::PANE_TOOLS } else { size::PANE_TOOLS };
        dock.top(height, |area| strip(ui, app, area.width()));
        dock.top(size::PANE_TOOLS, |area| {
            let mut ran = false;
            bar::pane_tools(ui, area.width(), act_w, |end| match end {
                bar::End::Left => transport(ui, &mut cx.studio.play, app),
                bar::End::Right => {
                    if let Some(act) = act {
                        ran = bar::centred(ui, size::button(), || act.show(ui));
                    }
                }
            });
            ran
        })
    };
    ran == Some(true)
}

fn transport(ui: &Ui, play: &mut super::play::PlayUi, app: &App) {
    let view = play.play.displayed_link(app);
    let pause = play.pause_ask(app, &view, false);
    let resume = view.paused || crate::api::tour_state::paused_tick().is_some()
        || matches!(&pause, Some(Request::Mode { play: true, .. } | Request::Resume));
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
        let hit = app.pairing.inspect.hits.get(&address.to_string());
        let asset = hit.and_then(|h| h["shader"].as_str().or_else(|| h["definition"].as_str()))
            .and_then(|path| path.rsplit(['/', '\\']).next());
        let (target, detail) = name.split_once(" · ").unwrap_or((&name, ""));
        let (title, note) = asset.map_or((target, detail), |asset| (asset, target));
        let icon = if target.starts_with("Face ") { Icon::Mesh } else { Icon::Target };
        let tip = format!("Open another hit from the same pick. {name}");
        if Row::new(&format!("pick-rail-{i}"), title).list().icon(icon).note(note)
            .does(&tip).show(ui).clicked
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

fn speed_labels() -> [String; SPEEDS.len()] {
    SPEEDS.map(|(label, _)| label.replace('x', "×"))
}

fn strip_width(ui: &Ui) -> f32 {
    let steps = STEPS.map(|step| step.to_string());
    let speeds = speed_labels();
    let sizes = strip_sizes(ui, &steps, &speeds);
    sizes.iter().map(|size| size[0]).sum::<f32>() + (sizes.len() - 1) as f32 * t::space::ICON
}

/// The strip: the speed and the step size. The speed is the game's, so it
/// is off with no game; the game refuses it unless it is Studio's own.
fn strip(ui: &Ui, app: &mut App, width: f32) {
    let paired = app.pairing.published.as_ref().is_some_and(|s| s["paused"].is_boolean());
    let speeds = speed_labels();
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

/// Arrow keys move by one texel of the reported game window.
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
    click(app, point, true);
}

/// The Inspect tool's click on the picture at `uv` (fractions): a pick, sent
/// to the game once a frame. Shift hops to the pixel.
pub(super) fn click(app: &mut App, uv: [f32; 2], shift: bool) {
    app.pairing.inspect.asks.push(Ask::Pick { at: [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)], shift });
}

#[cfg(test)]
mod tests {
    use geometry_edit::mesh_edit::seams::Kind;

    use super::*;

    fn finding(kind: Kind, triangle: u32) -> Finding {
        Finding { kind, triangle, at: [0.0; 3], size: 0.0, edge: None, why: format!("{triangle}") }
    }

    #[test]
    fn findings_of_one_kind_are_one_row_in_the_order_they_came() {
        let mut all: Vec<Finding> = (0..19).map(|n| finding(Kind::LightmapBleed, n)).collect();
        all.insert(1, finding(Kind::LightmapSeam, 40));
        let groups = alike(&all);
        assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [19, 1]);
        assert_eq!((groups[0][0], groups[1][0]), (0, 1));
        assert!(alike(&[]).is_empty());
    }
}
