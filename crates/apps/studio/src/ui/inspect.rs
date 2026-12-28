//! The Face lens and the strip (docs/apps/studio/inspect.md, "A face" and
//! "Time"): a `game:face/..` or `game:pixel/..` link's bench. The Face is
//! explained from the open level's `sbsp` (`app::inspect`), so it draws with
//! no game; the strip's speed and step size are the game's `game_speed` and
//! the global bar's Step. Every control is provided by `ui::kit`.
use dear_imgui_rs::{Ui, WindowFlags};

use super::frame::{self, Rect, pinned};
use crate::app::App;
use crate::app::graph::Address;
use crate::app::inspect::{self, Explained, Place, hit_address};
use crate::play::inspect::{Ask, SPEEDS, STEPS};
use crate::theme;
use crate::ui::kit::{bar::{ActionGroup, action_group}, button::inline::chip_width, tabs, words};

mod table;
mod views;

use crate::app::world_tool::WorldTool;
use crate::ui::shell::{Cx, Pane, Place as Dock, Status};
use crate::ui::kit::{button::Button, icon::Icon, tips};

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
        strip(cx.ui, cx.app);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new("inspect-details", "Inspect", Icon::Search, Dock::Right).size(336.0)];
        if app.pairing.inspect.lens == 0 && current(app).is_some() {
            panes.push(Pane::new("inspect-face", "Face", Icon::Graph, Dock::Foot).size(172.0));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let rest = current(app);
        if id == "inspect-face" {
            if let Some(e) = rest.and_then(|s| app.explain_face(&s).ok()) {
                comparison(ui, app, &e);
            }
            return;
        }
        views::choose(ui, app);
        match app.pairing.inspect.lens {
            1 => views::why(ui, app),
            2 => views::layers(ui, app),
            3 => views::values(ui, app),
            _ => {
                match rest {
                    Some(rest) => details(ui, app, &rest),
                    None => words::wrapped(ui, "Pick a surface in the game or open a face from Problems."),
                }
                if check(ui, app) {
                    cx.studio.problems.only("check", "geometry.seams");
                }
            }
        }
        rail(ui, app);
    }

    fn status(&self, app: &App) -> Status {
        let hint = if app.pairing.published.is_some() {
            "Click in the game to inspect. Shift-click for lights and transparent surfaces."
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

/// Links opened from the address chain use the same inspection as World.
pub(super) fn face_window(ui: &Ui, app: &mut App, r: Rect, rest: &str) {
    pinned(ui.window("Face###bench-face"), r, WindowFlags::empty()).build(|| {
        strip(ui, app);
        views::choose(ui, app);
        match app.pairing.inspect.lens {
            1 => views::why(ui, app),
            2 => views::layers(ui, app),
            3 => views::values(ui, app),
            _ => {
                if let Ok(face) = face_of(app, rest) {
                    if let Some(e) = details(ui, app, &face) {
                        comparison(ui, app, &e);
                    }
                } else {
                    words::wrapped(ui, "No level face was found at this point.");
                }
                check(ui, app);
            }
        }
        rail(ui, app);
    });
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
    let f = &e.face;
    let state = &mut app.pairing.inspect;
    if state.focus_face.as_deref() != Some(e.address.as_str()) {
        state.focus_face = Some(e.address.clone());
        state.edge = e.neighbours.iter().filter(|(_, other)| other.is_some())
            .max_by(|a, b| a.0.lightmap_gap.total_cmp(&b.0.lightmap_gap))
            .map_or(0, |(n, _)| n.edge as usize);
    }
    let (near, gap) = e.neighbours.iter().find(|(n, _)| n.edge as usize == state.edge)
        .map_or((None, None), |(n, a)| (a.as_deref(), a.as_ref().map(|_| n.lightmap_gap)));
    let neighbour = near.and_then(|a| a.strip_prefix("game:")).and_then(|a| app.explain_face(a).ok());
    if let Ok(at) = inspect::FaceAddr::parse(rest) {
        words::group_header(ui, &format!("Face {} · Part {}", at.triangle, at.part));
        tips::says(ui, &e.address);
    }
    let width = ui.content_region_avail()[0].max(1.0);
    crate::ui::kit::face_pair::show(ui, [width, (width * 0.45).clamp(100.0, 248.0)],
        f.positions, neighbour.as_ref().map(|n| n.face.positions), f.lightmap_uvs,
        neighbour.as_ref().map(|n| n.face.lightmap_uvs), app.pairing.inspect.edge);
    if let Some(gap) = gap {
        words::readout(ui, &format!("Lightmap gap  {gap:.5}"), None);
        if gap > 0.0 {
            words::wrapped(ui, "Possible seam. Check the brightness on each side in the game.");
        }
    } else {
        words::muted(ui, "No neighbour on this edge");
    }
    let material = e.material.map_or_else(|| "Unknown".to_owned(), |m| m.to_string());
    words::group_header(ui, "Open level");
    words::body(ui, format!("Area  {:.3}     Material  {material}", f.area));
    words::body(ui, format!("Normal  {}", v3(f.face_normal)));
    words::body(ui, format!("Lightmap  {:.4} per unit", f.lightmap_uv_per_unit));
    tips::says(ui, format!("{} to {} on the page", v2(e.lightmap_rect[0]), v2(e.lightmap_rect[1])));
    if !e.findings.is_empty() {
        words::group_header(ui, &format!("Findings ({})", e.findings.len()));
        for finding in &e.findings {
            let tone = (inspect::severity(finding.kind) == "warning").then_some(theme::WARN);
            words::note(ui, &crate::plain::told(&finding.why), tone);
        }
    }
    if Button::new("inspect-copy-face", "Copy face", "Copies the address and measured face properties").icon(Icon::Copy).show(ui) {
        crate::ui::interact::copy_table([vec![e.address.clone(), f.area.to_string(), material, v3(f.face_normal),
            gap.map(|g| g.to_string()).unwrap_or_default()]]);
    }
    Some(e)
}

fn comparison(ui: &Ui, app: &mut App, e: &Explained) {
    let (mut edge, mut vertices) = (app.pairing.inspect.edge, app.pairing.inspect.vertices);
    table::show(ui, app, e, &mut edge, &mut vertices);
    app.pairing.inspect.edge = edge;
    app.pairing.inspect.vertices = vertices;
}

fn check(ui: &Ui, app: &mut App) -> bool {
    let mut ran = false;
    if Button::new("inspect-seams", "Check all faces", "Checks the level structure for possible seams and opens Problems")
        .off(app.session.source().is_none().then_some("Open a level first")).show(ui)
    {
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
    }
    if let Some(note) = &app.pairing.inspect.check_note {
        words::wrapped(ui, note);
    }
    ran
}

/// The other hits of the last pick: each a chip that hops.
fn rail(ui: &Ui, app: &mut App) {
    let rail = app.pairing.inspect.rail.clone();
    if rail.is_empty() {
        return;
    }
    crate::ui::kit::words::group_header(ui, "Other hits");
    action_group(ui, |row| {
        for (i, a) in rail.into_iter().enumerate() {
            hop_chip(row, app, a, &format!("pick-rail-{i}"));
        }
    });
}

fn hop_chip(row: &mut ActionGroup<'_>, app: &mut App, a: Address, id: &str) {
    let width = chip_width(row.ui(), theme::type_glyph::address(&a).0, &crate::app::frame::short_name(&a));
    if row.item(width, |ui| frame::chip(ui, app, &a, id)) {
        frame::hop(app, a);
    }
}

/// The strip: the speed and the step size. The speed is the game's, so it
/// is off with no game; the game refuses it unless it is Studio's own.
fn strip(ui: &Ui, app: &mut App) {

    let paired = app.pairing.published.as_ref().is_some_and(|s| s["paused"].is_boolean());
    let speeds: Vec<String> = SPEEDS.iter().map(|s| s.0.to_owned()).collect();
    let labels: Vec<&str> = speeds.iter().map(String::as_str).collect();
    let off: Vec<Option<&str>> = labels.iter().map(|_| (!paired).then_some("No game is paired")).collect();
    let speed = app.pairing.inspect.speed;
    let steps: Vec<String> = STEPS.iter().map(|s| s.to_string()).collect();
    let step_labels: Vec<&str> = steps.iter().map(String::as_str).collect();
    action_group(ui, |row| {
        let picked = row.item(tabs::segmented_width(ui, &speeds), |ui| {
            tabs::segmented_all(ui, &labels, &["Runs the game at its own speed", "Runs the game at half speed", "Runs the game at a quarter of its speed", "Runs the game at a tenth of its speed"], &off, "inspect-speed", speed)
        });
        if let Some(i) = picked && i != speed {
            app.pairing.inspect.asks.push(Ask::Speed(i));
        }
        let picked = row.item(tabs::segmented_width(ui, &steps), |ui| {
            tabs::segmented_tips(ui, &step_labels, &["Ticks the game advances when Step is pressed"], "inspect-step", app.pairing.inspect.step)
        });
        if let Some(i) = picked {
            app.pairing.inspect.step = i;
        }
        let unit = "ticks per step";
        row.item(ui.calc_text_size(unit)[0], |ui| words::readout(ui, unit, None));
    });
    if let Some(note) = &app.pairing.inspect.note {
        crate::ui::kit::words::readout(ui, &crate::plain::told(note), Some(theme::WARN));
    }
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
