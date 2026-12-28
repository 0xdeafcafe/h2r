//! Inspect views whose readings have a source today.
use super::*;
use crate::play::engine;
use crate::ui::kit::{field::Combo, menu::MenuRow, row::Row, tips::Tip};

const VIEWS: [(&str, &str, Option<&str>); 7] = [
    ("Face", "Compare adjacent triangles and their lightmap coordinates", None),
    ("Why", "Read the last hit and the light samples from a pixel pick", None),
    ("Layers", "Show, hide or isolate render passes in the paired game", None),
    ("Values", "Read Studio's renderer settings and copy their values", None),
    ("Mind", "Follow a paused actor", Some("The game cannot report the actor’s goal and current target together")),
    ("Targets", "Examine the buffers used to draw a frame", Some("The renderer cannot list its colour, depth and floating-point buffers")),
    ("Sim", "Inspect bodies, contacts, scripts and timers", Some("The game cannot report contacts and timers for this pick")),
];

pub(super) fn choose(ui: &Ui, app: &mut App) {
    let lens = &mut app.pairing.inspect.lens;
    Combo::new("inspect-view", Tip::new("View", "Choose what to inspect"), VIEWS[*lens].0, ui.content_region_avail()[0])
        .list(ui, || {
            for (i, (name, does, off)) in VIEWS.iter().copied().enumerate() {
                if MenuRow::new(&format!("inspect-{i}"), name).does(does).off(off).radio(i == *lens).show(ui) {
                    *lens = i;
                }
            }
        });
}

fn leaf(name: &str) -> String {
    name.rsplit(['\\', '/']).next().unwrap_or(name).replace('_', " ")
}

fn copied(ui: &Ui, id: &str, title: &str, shown: &str, detail: &str) {
    if Row::new(id, title).note(shown).does(&format!("{detail}. Click or press Return to copy")).list().show(ui).clicked {
        crate::ui::interact::copy_table([vec![shown.to_owned()]]);
    }
}

pub(super) fn why(ui: &Ui, app: &mut App) {
    let Some(answer) = &app.pairing.inspect.sample else {
        words::wrapped(ui, "Shift-click in the game to sample a pixel.");
        return;
    };
    if let Some(frame) = answer["frame"].as_u64() {
        words::group_header(ui, &format!("Last pick · Frame {frame}"));
    }
    let mut material = None;
    if let Some(hit) = answer["hits"].as_array().and_then(|hits| hits.first()) {
        if let Some(distance) = hit["distance"].as_f64() {
            let test = if hit["tested"] == "bounding_sphere" { "Object bounds" } else { "Surface" };
            copied(ui, "inspect-distance", test, &format!("{distance:.3} units"), "Distance along the ray");
        }
        if let Some(name) = hit["definition"].as_str() {
            copied(ui, "inspect-object", "Object", &leaf(name), name);
        }
        if let Some(shader) = hit["shader"].as_str() {
            // The name has to identify one shader of this level, never an
            // identically named tag from another map.
            let mut tags = app.shown_tags().tags().iter()
                .filter(|t| t.group.0 == *b"shad" && t.name.eq_ignore_ascii_case(shader));
            let addr = tags.next().filter(|_| tags.next().is_none())
                .and_then(|_| app.shown_map_name())
                .and_then(|map| Address::parse(&format!("tag:shad:{shader}@{map}")).ok());
            let matches = app.pairing.published.as_ref().is_some_and(|s| s["matches"] == "same");
            let off = (!matches || addr.is_none()).then_some("Open the matching level with this shader to follow the link");
            let detail = format!("Open this material in Tags. {shader}");
            if Row::new("inspect-material", &leaf(shader)).note("Material").does(&detail).off(off).show(ui).clicked {
                material = addr;
            }
        }
        if let Some(parts) = hit["parts"].as_array().filter(|p| !p.is_empty()) {
            words::group_header(ui, "Parts with this material");
            for (i, part) in parts.iter().enumerate() {
                if let (Some(layer), Some(n)) = (part["layer"].as_u64(), part["part"].as_u64()) {
                    copied(ui, &format!("inspect-part-{i}"), &format!("Layer {layer}"), &format!("Part {n}"), "Part in the same structure");
                }
            }
        }
    } else {
        words::muted(ui, "No surface or object was hit");
    }
    if let Some(lights) = answer["lights"].as_array() {
        words::group_header(ui, "Dynamic lights");
        if lights.is_empty() {
            words::muted(ui, "No dynamic light reached this point");
        }
        for (i, light) in lights.iter().enumerate() {
            let (Some(n), Some(layer), Some(v)) = (light["n"].as_u64(), light["layer"].as_u64(), light["contribution"].as_f64()) else { continue };
            let kind = match layer { 12 => "Diffuse".into(), 13 => "Specular".into(), _ => format!("Layer {layer}") };
            let tip = format!("Luminance over black. RGB {} at {}", light["rgb"], light["position"]);
            copied(ui, &format!("inspect-light-{i}"), &format!("Light {n} · {kind}"), &format!("{v:.4}"), &tip);
        }
    } else {
        words::wrapped(ui, "Shift-click to include dynamic lights and transparent surfaces.");
    }
    if let Some(parts) = answer["transparents"].as_array().filter(|p| !p.is_empty()) {
        words::group_header(ui, "Transparent surfaces");
        for (i, part) in parts.iter().enumerate() {
            if let Some(layer) = part["layer"].as_u64() {
                let name = part["shader"].as_str().unwrap_or("Unnamed surface");
                let where_ = if part["behind_opaque"] == true { " · Behind" } else { "" };
                copied(ui, &format!("inspect-transparent-{i}"), &leaf(name), &format!("Layer {layer}{where_}"), name);
            }
        }
    }
    words::wrapped(ui, "The renderer does not report the colour change at each pass.");
    if let Some(a) = material { frame::hop(app, a); }
}

pub(super) fn layers(ui: &Ui, app: &mut App) {
    if app.pairing.published.is_none() {
        words::wrapped(ui, "Pair a running game to see its render passes.");
        return;
    }
    let e = &mut app.pairing.engine;
    e.wanted = true;
    let Some(groups) = e.passes.as_ref().and_then(|v| v["passes"].as_array()).filter(|g| !g.is_empty()) else {
        words::wrapped(ui, "No render passes have been reported.");
        if let Some(why) = &e.note { tips::says(ui, why); }
        return;
    };
    words::group_header(ui, "Render passes");
    for (i, g) in groups.iter().enumerate() {
        let Some(id) = g["id"].as_str() else { continue };
        let title = id.trim_start_matches("pass.").replace(['.', '_'], " ");
        let modes = ["on", "off", "solo"];
        let labels = ["On", "Off", "Solo"];
        let Some(current) = modes.iter().position(|m| g["requested"] == *m) else { continue };
        let does = if g["scheduled"] == false { "Not scheduled in this frame" } else { "Change this pass for the game view only" };
        let shown = format!("{title}    {}", labels[current]);
        if let Some(n) = Combo::new(&format!("inspect-pass-{i}"), Tip::new(&title, does), &shown, ui.content_region_avail()[0])
            .choose(ui, &labels, current).filter(|n| *n != current)
        {
            e.asks.push(engine::Ask::Set { id: id.into(), mode: modes[n].into() });
        }
    }
    if Button::new("inspect-reset", "Reset passes", "Clears all temporary render pass overrides in the game").show(ui) {
        e.asks.push(engine::Ask::Reset);
    }
    if let Some(why) = &e.note {
        words::warning(ui, "The game could not update the passes");
        tips::says(ui, why);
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
