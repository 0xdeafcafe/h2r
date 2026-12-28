//! Inspect views whose readings have a source today.
use super::*;
use crate::ui::kit::{field::Combo, menu::MenuRow, row::Row, tips::Tip};

const VIEWS: [(&str, &str, Option<&str>); 7] = [
    ("Face", "Compare adjacent triangles and their lightmap coordinates", None),
    ("Why", "Read the last hit and the light samples from a pixel pick", None),
    ("Layers", "Opens Rendering for render passes and timings", None),
    ("Values", "Read Studio's renderer settings and copy their values", None),
    ("Mind", "Follow a paused actor", Some("The game cannot report the actor’s goal and current target together")),
    ("Targets", "Examine the buffers used to draw a frame", Some("The renderer cannot list its colour, depth and floating-point buffers")),
    ("Sim", "Inspect bodies, contacts, scripts and timers", Some("The game cannot report contacts and timers for this pick")),
];

pub(super) fn choose(ui: &Ui, app: &mut App, width: f32) {
    if width < 1.0 {
        return;
    }
    let order = [1, 0, 2, 3, 4, 5, 6];
    let choices = order.map(|i| (VIEWS[i].0, VIEWS[i].1));
    let lens = &mut app.pairing.inspect.lens;
    let picked = if tabs::switch_width(ui, &choices) <= width {
        let names = choices.map(|(name, _)| name);
        let tips = choices.map(|(_, tip)| tip);
        let off = order.map(|i| VIEWS[i].2);
        let selected = order.iter().position(|&i| i == *lens).unwrap_or_default();
        tabs::segmented_all(ui, &names, &tips, &off, "inspect-lens", selected).map(|i| order[i])
    } else {
        let mut picked = None;
        Combo::new("inspect-view", Tip::new("View", "Choose what to inspect"), VIEWS[*lens].0, width)
            .list(ui, || {
                for i in order {
                    let (name, does, off) = VIEWS[i];
                    if MenuRow::new(&format!("inspect-{i}"), name).does(does).off(off).radio(i == *lens).show(ui) {
                        picked = Some(i);
                    }
                }
            });
        picked
    };
    match picked {
        Some(2) => app.open_tool_page(crate::app::shell::LinkPage::Rendering),
        Some(i) => *lens = i,
        None => {}
    }
}

fn leaf(name: &str) -> String {
    name.rsplit(['\\', '/']).next().unwrap_or(name).to_owned()
}

pub(super) fn pixel(ui: &Ui, sample: &serde_json::Value) {
    if let Some(view) = sample["view"].as_str() {
        property(ui, "inspect-pixel-view", Tip::new("View", "The view that supplied the pick"), view, false);
    }
    if let (Some(w), Some(h)) = (sample["window"][0].as_u64(), sample["window"][1].as_u64()) {
        property(ui, "inspect-pixel-window", Tip::new("Window", "Size in game pixels when picked"), &format!("{w} × {h}"), false);
    }
}

fn copied(ui: &Ui, id: &str, title: &str, shown: &str, detail: &str) {
    if Row::new(id, title).note(shown).does(&format!("{detail}. Click or press Return to copy")).list().show(ui).clicked {
        crate::ui::interact::copy_table([vec![shown.to_owned()]]);
    }
}

pub(super) fn why(ui: &Ui, app: &mut App, picked: Option<&str>, source: Option<&str>) {
    let Some(answer) = &app.pairing.inspect.sample else {
        words::wrapped(ui, "Shift-click in the game to sample a pixel.");
        return;
    };
    let hit = picked
        .and_then(|rest| app.pairing.inspect.hits.get(&format!("game:{rest}")))
        .or_else(|| answer["hits"].as_array().and_then(|hits| hits.first()));
    let mut surface = None;
    let mut face = false;
    let shader = hit.and_then(|hit| hit["shader"].as_str());
    let material = shader.and_then(|shader| material_address(app, shader));
    let mut open_material = false;
    layout::column(ui, |column| {
        let notes = answer["notes"].as_array().map(Vec::as_slice).unwrap_or_default();
        let brightest = answer["lights"].as_array().and_then(|lights| lights.first())
            .and_then(|light| Some((light["n"].as_u64()?, light["contribution"].as_f64()?)));
        if brightest.is_some() || shader.is_some() || notes.iter().any(|note| note.is_string()) {
            column.put(|_| {
                if band(ui, "inspect-why", "Why", "", true) {
                    if let Some((n, contribution)) = brightest {
                        let name = format!("Light {n}");
                        let tip = format!("Luminance over black {contribution:.4}. Click or press Return to copy");
                        if Row::new("inspect-brightest", &name).list().icon(Icon::Light).note("Brightest light")
                            .selected(true, false).does(&tip).show(ui).clicked
                        {
                            crate::ui::interact::copy_table([vec![name, contribution.to_string()]]);
                        }
                    }
                    for note in notes.iter().filter_map(|note| note.as_str()) {
                        inspector_note(ui, &crate::plain::told(note));
                    }
                    if let Some(shader) = shader {
                        open_material = Button::new("inspect-open-material", "Open material", shader).icon(Icon::Material)
                            .off(material.is_none().then_some("Open the matching level with this shader to follow the link"))
                            .show(ui);
                    }
                }
            });
        }
        column.put(|_| {
            if band(ui, "inspect-surface", "Surface", "", true) {
                if let Some(at) = source.and_then(|rest| inspect::FaceAddr::parse(rest).ok()) {
                    let place = match at.area {
                        inspect::Area::Cluster(n) => format!("Cluster {n}"),
                        inspect::Area::Instance(n) => format!("Placement {n}"),
                    };
                    let name = format!("{place}, part {}, face {}", at.part, at.triangle);
                    face = property(ui, "pick-face", Tip::new("Face", "Open the surface under this pixel"), &name, true);
                }
                surface = surface_hit(ui, hit);
            }
        });
        column.put(|_| {
            if (hit.is_some_and(|h| h["shader"].is_string() || h["parts"].is_array())
                || answer["lights"].is_array()
                || answer["transparents"].as_array().is_some_and(|parts| !parts.is_empty()))
                && band(ui, "inspect-colour-sources", "Colour sources", "", true) {
                colour_sources(ui, hit, answer);
            }
        });
        column.put(|_| {
            let why = "The game does not report the colour added by each pass at this pixel";
            Button::new("inspect-pixel-passes", "Passes at this pixel", "Shows what each pass added")
                .off(Some(why)).show(ui);
            inspector_note(ui, why);
        });
    });
    if face && let Some(rest) = source {
        app.pairing.inspect.lens = 0;
        frame::hop(app, Address::Other { kind: "game".into(), rest: rest.to_owned() });
    } else if let Some(address) = surface.or(material.filter(|_| open_material)) {
        frame::hop(app, address);
    }
}

fn surface_hit(ui: &Ui, hit: Option<&serde_json::Value>) -> Option<Address> {
    let Some(hit) = hit else {
        words::muted(ui, "No surface or object was hit");
        return None;
    };
    if let Some(distance) = hit["distance"].as_f64() {
        let test = if hit["tested"] == "bounding_sphere" { "Object bounds" } else { "Surface" };
        let value = format!("{distance:.2} units");
        let precise = format!("{distance:.3} units");
        let detail = format!("{test} · {precise}");
        let tip = Tip::new("Distance", "Distance along the ray. Click or press Return to copy").note(&detail);
        if property(ui, "inspect-distance", tip, &value, false) {
            crate::ui::interact::copy_table([vec![precise]]);
        }
    }
    let mut open = None;
    if let Some(name) = hit["definition"].as_str() {
        if let Some(address) = hit_address(hit) {
            if Row::new("inspect-object", &leaf(name)).note("Running game").does("Opens this object and follows it in Properties").list().show(ui).clicked {
                open = Some(address);
            }
        } else {
            copied(ui, "inspect-object", "Object", &leaf(name), name);
        }
    }
    if (hit["point"].is_array() || hit["bary"].is_array())
        && band(ui, "inspect-hit-details", "Hit details", "", false)
    {
        for (key, name) in [("point", "Hit position"), ("bary", "Corner weights")] {
            if let Some(value) = hit.get(key).and_then(|value| serde_json::from_value::<[f32; 3]>(value.clone()).ok()) {
                copied(ui, &format!("inspect-{key}"), name, &v3(value), name);
            }
        }
    }
    open
}

fn material_address(app: &App, shader: &str) -> Option<Address> {
    if !app.pairing.published.as_ref().is_some_and(|s| s["matches"] == "same") {
        return None;
    }
    let mut tags = app.shown_tags().tags().iter()
        .filter(|t| t.group.0 == *b"shad" && t.name.eq_ignore_ascii_case(shader));
    tags.next().filter(|_| tags.next().is_none())?;
    Address::parse(&format!("tag:shad:{shader}@{}", app.shown_map_name()?)).ok()
}

fn colour_sources(ui: &Ui, hit: Option<&serde_json::Value>, answer: &serde_json::Value) {
    if let Some(shader) = hit.and_then(|hit| hit["shader"].as_str()) {
        copied(ui, "inspect-material", "Material", &leaf(shader), shader);
    }
    if let Some(lights) = answer["lights"].as_array() {
        if lights.is_empty() {
            Row::new("inspect-lights", "Dynamic lights").list().icon(Icon::Light).note("None")
                .does("The light probe found no dynamic lights at this pixel").show(ui);
        } else if band(ui, "inspect-lights", "Dynamic lights", &lights.len().to_string(), true) {
            for (i, light) in lights.iter().enumerate() {
                let (Some(n), Some(layer), Some(v)) = (light["n"].as_u64(), light["layer"].as_u64(), light["contribution"].as_f64()) else { continue };
                let kind = match layer { 12 => "Diffuse".into(), 13 => "Specular".into(), _ => format!("Layer {layer}") };
                let tip = format!("Luminance over black. RGB {} at {}", light["rgb"], light["position"]);
                copied(ui, &format!("inspect-light-{i}"), &format!("Light {n} · {kind}"), &format!("{v:.4}"), &tip);
            }
        }
    }
    if let Some(parts) = hit.and_then(|h| h["parts"].as_array()).filter(|p| !p.is_empty())
        && band(ui, "inspect-material-parts", "Parts with this material", &parts.len().to_string(), false)
    {
        for (i, part) in parts.iter().enumerate() {
            if let (Some(layer), Some(n)) = (part["layer"].as_u64(), part["part"].as_u64()) {
                copied(ui, &format!("inspect-part-{i}"), &format!("Layer {layer}"), &format!("Part {n}"), "Part in the same structure");
            }
        }
    }
    if let Some(parts) = answer["transparents"].as_array().filter(|p| !p.is_empty())
        && band(ui, "inspect-transparents", "Transparent surfaces", &parts.len().to_string(), true)
    {
        for (i, part) in parts.iter().enumerate() {
            if let Some(layer) = part["layer"].as_u64() {
                let name = part["shader"].as_str().unwrap_or("Unnamed surface");
                let where_ = if part["behind_opaque"] == true { " · Behind" } else { "" };
                copied(ui, &format!("inspect-transparent-{i}"), &leaf(name), &format!("Layer {layer}{where_}"), name);
            }
        }
    }
}

pub(super) fn values(ui: &Ui, app: &mut App) {
    let e = &mut app.pairing.engine;
    e.params_wanted = true;
    words::group_header(ui, "Studio renderer");
    words::wrapped(ui, "Session values only. Select a value to copy it.");
    let Some(rows) = e.params.as_ref() else { words::muted(ui, "Reading settings"); return };
    for (i, row) in rows.iter().enumerate() {
        let (Some(name), Some(value)) = (row["name"].as_str(), row["value"].as_f64()) else { continue };
        let title = name.replace(['.', '_'], " ");
        let about = row["about"].as_str().unwrap_or(name);
        copied(ui, &format!("inspect-value-{i}"), &title, &value.to_string(), about);
    }
}
