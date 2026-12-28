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
use crate::ui::kit::bar::action_group;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::{disclosure, field, tabs, words};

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

fn fact(ui: &Ui, id: &str, name: &str, text: &str) {
    let tip = Tip::new(name, text);
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        field::note(ui, &words::fit(ui, text, w));
    });
}

fn title(rest: &str) -> String {
    match inspect::place_of(rest) {
        Place::Face(f) => format!("Face {} · Part {}", f.triangle, f.part),
        Place::Pixel => {
            let at = rest.rsplit('/').next().unwrap_or_default();
            at.split_once('@').map_or_else(|| "Pixel".into(), |(xy, frame)| format!("Pixel {xy} · Frame {frame}"))
        }
        Place::Other => rest.strip_prefix("object/").map_or_else(|| "Object".into(), |id| format!("Object {id}")),
    }
}

/// Keep the pick beside the World. A pixel can still name the surface
/// under it when the level that supplied that surface is no longer open.
pub(super) fn face_window(ui: &Ui, app: &mut App, r: Rect, rest: &str) {
    let window = pinned(ui.window("Pick details###bench-face"), r, WindowFlags::empty());
    window.build(|| {
        let pixel = inspect::place_of(rest) == Place::Pixel;
        words::group_header(ui, &title(rest));
        let hit = app.pairing.inspect.hits.get(&format!("game:{rest}"));
        if let Some(hit) = hit {
            if let Some(distance) = hit["distance"].as_f64() {
                fact(ui, "pick-distance", "Distance", &format!("{distance:.3} world units"));
            }
            if let Some(point) = hit.get("point").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()) {
                fact(ui, "pick-point", "Hit position", &v3(point));
            }
            if let Some(weights) = hit.get("bary").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()) {
                fact(ui, "face-bary", "Corner weights", &v3(weights));
            }
        }
        let source = face_of(app, rest);
        if pixel && let Ok(face) = &source {
            let hit = Row::new("pick-face", &title(face)).list().icon(Icon::Mesh).does("Open the surface under this pixel").show(ui);
            if hit.clicked {
                frame::hop(app, Address::Other { kind: "game".into(), rest: face.clone() });
            }
        }
        let pick = &app.pairing.inspect;
        let others: Vec<_> = pick.landed.iter().chain(&pick.rail).cloned().collect();
        let other_hits = others.iter().enumerate().filter(|(_, a)| {
            !matches!(a, Address::Other { rest: link, .. } if link == rest || source.as_ref().ok() == Some(link))
        });
        for (i, a) in other_hits {
            let Address::Other { rest, .. } = a else { continue };
            let hit = Row::new(&format!("pick-rail-{i}"), &title(rest)).list().icon(Icon::Target)
                .does("Open another hit from the same pick").show(ui);
            if hit.clicked {
                frame::hop(app, a.clone());
            }
        }
        match source {
            Err(_) => words::note(ui, "No surface was recorded at this pixel.", None),
            Ok(face_id) => match app.explain_face(&face_id) {
                Ok(e) => face(ui, app, e),
                Err(why) => {
                    words::note(ui, "Open the level this face belongs to for its geometry.", Some(theme::WARN));
                    tips::last(ui, &Tip::new("Geometry unavailable", &why));
                }
            },
        }
        if disclosure::fold(ui, "Time###pick-time", app.pairing.published.is_some()) {
            strip(ui, app);
        }
    });
}

fn face(ui: &Ui, app: &mut App, e: Explained) {
    let f = &e.face;
    words::group_header(ui, "Draft geometry");
    if let Some(Place::Face(at)) = e.address.strip_prefix("game:").map(inspect::place_of) {
        let part = match at.area {
            inspect::Area::Cluster(n) => format!("Cluster {n}"),
            inspect::Area::Instance(n) => format!("Placement {n}"),
        };
        fact(ui, "face-source", "Structure", &format!("{} · {part}", at.bsp));
    }
    fact(ui, "face-area", "Area", &format!("{:.3}", f.area));
    fact(ui, "face-normal", "Normal", &v3(f.face_normal));
    fact(ui, "face-material", "Material", &e.material.map_or_else(|| "None".into(), |m| m.to_string()));
    fact(ui, "face-rectangle", "Lightmap", &format!("{} to {}", v2(e.lightmap_rect[0]), v2(e.lightmap_rect[1])));
    fact(ui, "face-density", "Page per unit", &format!("{:.3}", f.lightmap_uv_per_unit));
    if disclosure::fold_count(ui, "Vertices###face-vertices", 3, false) {
        for k in 0..3 {
            for (name, value) in [
                ("Position", v3(f.positions[k])), ("Normal", v3(f.normals[k])),
                ("Texture", v2(f.uvs[k])), ("Lightmap", v2(f.lightmap_uvs[k])),
            ] {
                fact(ui, &format!("face-{k}-{name}"), &format!("{} · {name}", k + 1), &value);
            }
        }
    }
    if disclosure::fold(ui, "Neighbours###face-neighbours", true) {
        for (n, address) in &e.neighbours {
            let name = format!("Edge {} · {}", n.edge, n.shared.name());
            let measurements = format!("Angle {:.1}° · UV gap {:.3} · Lightmap gap {:.3}", n.normal_angle.to_degrees(), n.uv_gap, n.lightmap_gap);
            let target = address.as_deref().and_then(|a| Address::parse(a).ok());
            let does = if target.is_some() { "Open the neighbouring face" } else { "No neighbouring face" };
            let id = format!("face-neighbour-{}", n.edge);
            let hit = Row::new(&id, &name).list().icon(Icon::Mesh).note(&format!("{:.1}°", n.normal_angle.to_degrees()))
                .does(does).off(target.is_none().then_some("No neighbouring face")).show(ui);
            tips::last(ui, &Tip::new(&name, does).note(&measurements));
            if hit.clicked && let Some(a) = target {
                frame::hop(app, a);
            }
        }
    }
    if e.findings.is_empty() {
        words::readout(ui, "No seam on this face", None);
    } else if disclosure::fold_count(ui, "Findings###face-findings", e.findings.len(), true) {
        for finding in &e.findings {
            let tone = (inspect::severity(finding.kind) == "warning").then_some(theme::WARN);
            words::note(ui, &format!("{}  {}", finding.kind.name(), finding.why), tone);
        }
    }
}

/// The strip: the speed and the step size. The speed is the game's, so it
/// is off with no game; the game refuses it unless it is Studio's own.
fn strip(ui: &Ui, app: &mut App) {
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
