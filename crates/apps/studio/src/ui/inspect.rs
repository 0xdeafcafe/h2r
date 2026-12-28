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

/// The stream calls a hit by its salted datum. The query service calls a
/// player by index and everything else by kind and full datum.
fn query_id(app: &App, rest: &str) -> Option<String> {
    use crate::app::places;
    use agent_proto::{Kind, ObjectId};
    let o = places::find_object(app, rest)?;
    let id = if let Some(player) = places::shown(app)?.players.iter().find(|p| p.unit == Some(o.id)) {
        ObjectId { kind: Kind::Player, key: u32::from(player.index) }
    } else {
        let kind = match o.kind {
            0 if o.body <= 0.0 => Kind::Body,
            0 => Kind::Actor,
            1 => Kind::Vehicle,
            7 => Kind::Machine,
            t => Kind::of_object_type(t)?,
        };
        ObjectId { kind, key: o.id }
    };
    Some(id.to_string())
}

/// Convert the destination in place so Back still goes to the pick's source.
/// A new selection made in the table then survives the next frame.
pub(super) fn follow_object(app: &mut App) {
    let Some(i) = app.frame.chain.cursor else { return };
    let Some(link) = app.frame.chain.links.get(i) else { return };
    let Address::Other { kind, rest } = &link.address else { return };
    if kind != "game" || !(rest.starts_with("object/") || rest.is_empty()) {
        return;
    }
    let id = query_id(app, rest);
    let pass = link.lens == "passes";
    let hit = !rest.is_empty();
    let link = &mut app.frame.chain.links[i];
    link.address = Address::Other {
        kind: "game".into(),
        rest: if pass { "rendering" } else { "objects" }.into(),
    };
    link.lens = "primary".into();
    if hit {
        if id.is_none() {
            app.info("That object is no longer in the live list");
        }
        app.pairing.engine_live.select(id);
    }
}

/// A tag or placement's Game view opens the same table as a World pick.
pub(super) fn show_objects(app: &mut App, address: Option<&str>, filter: Option<&str>) {
    let id = address.and_then(|s| s.strip_prefix("game:")).and_then(|rest| query_id(app, rest));
    let live = &mut app.pairing.engine_live;
    live.set_filter(filter.unwrap_or_default());
    live.set_offset(0);
    live.select(id);
    app.hop_to(Address::Other { kind: "game".into(), rest: "objects".into() }, "primary");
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

/// The Face lens of link `rest` in `r`.
pub(super) fn face_window(ui: &Ui, app: &mut App, r: Rect, rest: &str) {
    let window = pinned(ui.window("Face###bench-face"), r, WindowFlags::empty());
    window.build(|| {
        let explained = face_of(app, rest).and_then(|face| app.explain_face(&face));
        strip(ui, app);
        match &explained {
            Ok(e) => face(ui, app, e),
            Err(why) => {
                crate::ui::kit::words::group_header(ui, &format!("Face {rest}"));
                crate::ui::kit::words::note(ui, why, Some(theme::WARN));
            }
        }
        rail(ui, app);
    });
}

fn face(ui: &Ui, app: &mut App, e: &Explained) {
    let f = &e.face;
    let short = e.address.strip_prefix("game:face/").unwrap_or(&e.address);
    crate::ui::kit::words::group_header(ui, &format!("Face {short} · Draft geometry"));
    let material = e.material.map_or("none".to_owned(), |m| m.to_string());
    crate::ui::kit::words::note(
        ui,
        &format!(
            "Area {:.3}   Normal {}   Material {material}",
            f.area,
            v3(f.face_normal)
        ),
        None,
    );
    crate::ui::kit::words::note(
        ui,
        &format!(
            "Lightmap {} to {}   {:.3} of the page per unit",
            v2(e.lightmap_rect[0]),
            v2(e.lightmap_rect[1]),
            f.lightmap_uv_per_unit
        ),
        None,
    );
    crate::ui::kit::words::group_header(ui, "Vertices");
    for k in 0..3 {
        crate::ui::kit::words::note(
            ui,
            &format!(
                "v{k}  {}   n {}   uv {}   lm {}",
                v3(f.positions[k]),
                v3(f.normals[k]),
                v2(f.uvs[k]),
                v2(f.lightmap_uvs[k])
            ),
            None,
        );
    }
    crate::ui::kit::words::group_header(ui, "Neighbours");
    for (n, address) in &e.neighbours {
        let facts = format!(
            "edge {}  {}  angle {:.1} degrees  uv gap {:.3}  lightmap gap {:.3}",
            n.edge,
            n.shared.name(),
            n.normal_angle.to_degrees(),
            n.uv_gap,
            n.lightmap_gap
        );
        action_group(ui, |row| {
            row.item(ui.calc_text_size(&facts)[0], |ui| words::note(ui, &facts, None));
            if let Some(a) = address.as_deref().and_then(|a| Address::parse(a).ok()) {
                hop_chip(row, app, a, &format!("face-neighbour-{}", n.edge));
            }
        });
    }
    if e.findings.is_empty() {
        crate::ui::kit::words::readout(ui, "No seam on this face", None);
        return;
    }
    crate::ui::kit::words::group_header(ui, &format!("Findings ({})", e.findings.len()));
    for finding in &e.findings {
        let tone = (inspect::severity(finding.kind) == "warning").then_some(theme::WARN);
        crate::ui::kit::words::note(ui, &format!("{}  {}", finding.kind.name(), finding.why), tone);
    }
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
    crate::ui::kit::words::group_header(ui, "Time");
    let paired = app.pairing.published.is_some();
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
            tabs::segmented_tips(ui, &step_labels, &["Ticks a step moves the game on by. The game runs 60 a second"], "inspect-step", app.pairing.inspect.step)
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

/// The Inspect tool's click on the picture at `uv` (fractions): a pick, sent
/// to the game once a frame. Shift hops to the pixel.
pub(super) fn click(app: &mut App, uv: [f32; 2], shift: bool) {
    app.pairing.inspect.asks.push(Ask::Pick { at: [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)], shift });
}
