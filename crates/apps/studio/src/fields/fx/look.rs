//! The **Decal**, **Sky**, **Flare** and **Light** tabs
//! (docs/apps/studio/rich-editors.md, "Effects, particles, decals and
//! sky"): a picture of what the values give beside the rows that set
//! them. The decal's bitmap on a test surface and the sky's dome are real
//! (the bitmap decoded from the map; the dome drawn by the model preview
//! renderer); the sun chart, the fog strip, the flare's reflections and
//! the light's reach are schematic, drawn from the numbers.

use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::native_view::preview::{self as model, Matrix};
use serde_json::json;

use super::{
    Canvas, Dome, FxUi, Key, THUMB, clock, number_row, pair_row, refused, swatch, tag_row,
    thumb, write,
};
use crate::App;
use crate::app::fx::{self, Read, preview};
use crate::app::{Action, NavAction, TagDoc};
use crate::fields::rich::ViewCx;
use crate::fields::{PanelState, colour, curve};
use crate::theme::{self, icon};
use crate::ui::controls;

/// The dome picture's size, in pixels.
const DOME: [u32; 2] = [480, 240];

pub(super) fn tinted(c: [f32; 3], a: f32) -> [f32; 4] {
    let k = |x: f32| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
    [k(c[0]), k(c[1]), k(c[2]), a]
}

pub(super) fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// An angle stored in radians, shown and typed in degrees.
#[allow(clippy::too_many_arguments)]
fn angle_row(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    label: &str,
    radians: f32,
    panel: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    let was = radians.to_degrees();
    let mut v = was;
    ui.set_next_item_width(120.0);
    ui.input_float(format!("{label} (degrees)##{path}"), &mut v);
    if ui.is_item_deactivated_after_edit() && v.is_finite() && v != was {
        write(doc, tag, path, &json!(v.to_radians()), panel, actions);
    }
}

fn read_only(ui: &Ui, doc: &TagDoc, tag: TagId) -> bool {
    match doc.refusal(tag) {
        Some(why) => {
            ui.text_colored(theme::WARN, format!("{} Read only: {why}", icon::ALERT));
            true
        }
        None => false,
    }
}

/// The view's read of `tag`, or why there is none (drawn).
fn the_read(ui: &Ui, app: &App, st: &mut FxUi, tag: TagId) -> Option<Read> {
    match st.read(app, tag) {
        Some(Ok(r)) => Some(r.clone()),
        Some(Err(why)) => {
            let why = why.clone();
            refused(ui, &why);
            None
        }
        None => None,
    }
}

// ---- Decal -----------------------------------------------------------

/// The points a world unit takes at true scale.
const TRUE_SCALE: f32 = 64.0;

/// The decal view's scale for a decal of `radius` world units in a view
/// `height` high: points per world unit (fitted: the decal fills 70% of
/// the height) and the world units a test tile spans, a power of ten that
/// keeps tiles 16 to 160 points.
fn decal_scale(radius: f32, height: f32, true_scale: bool) -> (f32, f32) {
    let px = if true_scale {
        TRUE_SCALE
    } else {
        height * 0.7 / (2.0 * radius.max(1e-3))
    };
    let mut power = 0;
    while 10f32.powi(power) * px < 16.0 {
        power += 1;
    }
    while 10f32.powi(power) * px >= 160.0 {
        power -= 1;
    }
    (px, 10f32.powi(power))
}

/// The **Decal** tab: the bitmap on a grey test surface, fitted or at true
/// scale, tinted between its two colours and faded
/// by the clock over its lifetime and decay; the rows; and where the open
/// level places it (`scnr` `decals`), each highlighted in the level
/// viewport.
pub fn draw_decal(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let Some(Read::Decal(d)) = the_read(ui, app, cx.fx, tag) else {
        return;
    };
    let locked = read_only(ui, doc, tag);
    let life = 0.5 * (d.lifetime[0] + d.lifetime[1]);
    let decay = 0.5 * (d.decay[0] + d.decay[1]);
    clock(ui, cx.fx, (life + decay).max(1.0));
    let opacity = d.opacity(cx.fx.time);
    ui.set_next_item_width(200.0);
    ui.slider_config("Tint (lower to upper colour)##fx-tint", 0.0, 1.0)
        .build(&mut cx.fx.tint);
    let tint = lerp3(d.colour_lower, d.colour_upper, cx.fx.tint);
    let tex = thumb(app, cx.gpu, cx.pictures, cx.fx, d.bitmap);
    controls::toggle(ui, "True scale", "fx-decal-scale", &mut cx.fx.decal_true_scale);
    let radius = d.radius[1].max(d.radius[0]);
    let radius = if radius.is_finite() && radius > 0.0 { radius } else { 0.5 };
    let (c, _, _) = Canvas::take(ui, "##fx-decal", 220.0);
    let (px, tile_wu) = decal_scale(radius, c.size[1], cx.fx.decal_true_scale);
    {
        let dl = ui.get_window_draw_list();
        let _clip = dl.push_clip_rect(c.origin, c.corner(), true);
        // The test surface: tiles of two greys, `tile_wu` world units.
        let tile = tile_wu * px;
        let centre = c.at([0.5, 0.5]);
        let cols = (c.size[0] / tile).ceil() as i32 + 1;
        let rows = (c.size[1] / tile).ceil() as i32 + 1;
        for i in -cols / 2 - 1..=cols / 2 + 1 {
            for j in -rows / 2 - 1..=rows / 2 + 1 {
                let x = centre[0] + i as f32 * tile;
                let y = centre[1] + j as f32 * tile;
                let g = if (i + j).rem_euclid(2) == 0 { 0.34 } else { 0.40 };
                dl.add_rect([x, y], [x + tile, y + tile], [g, g, g, 1.0]).filled(true).build();
            }
        }
        let half = (radius * px).max(1.0);
        let min = [centre[0] - half, centre[1] - half];
        let max = [centre[0] + half, centre[1] + half];
        match tex {
            Some(t) => dl.add_image(t, min, max, [0.0, 0.0], [1.0, 1.0], tinted(tint, opacity)),
            None => {
                let why = if d.bitmap == TagId::NULL {
                    "No bitmap"
                } else {
                    "Bitmap not decoded from this map"
                };
                dl.add_text([min[0] + 6.0, centre[1]], theme::WARN, why);
            }
        }
        dl.add_rect(min, max, theme::ACCENT).build();
        dl.add_text(
            [c.origin[0] + 8.0, c.origin[1] + 6.0],
            theme::TEXT,
            format!(
                "{:.2} wu across, {:.0} % at {:.1} s  \u{b7}  tiles {tile_wu} wu, {:.0} points a wu{}",
                2.0 * radius,
                opacity * 100.0,
                cx.fx.time,
                px,
                if 2.0 * half > c.size[1] { "  (larger than the view)" } else { "" }
            ),
        );
        dl.add_text(
            [c.origin[0] + 8.0, c.corner()[1] - 6.0 - ui.text_line_height()],
            theme::DIM,
            "Bitmap and tint on a test surface: not projected, blended or lit as in the game",
        );
    }
    let _off = theme::off_if(ui, locked, "Read only: see the note above");
    tag_row(ui, doc, "Bitmap", d.bitmap, actions);
    pair_row(ui, doc, tag, "+0x10", "Radius (wu)", d.radius, cx.panel, actions);
    pair_row(ui, doc, tag, "+0x34", "Lifetime (s)", d.lifetime, cx.panel, actions);
    pair_row(ui, doc, tag, "+0x3c", "Decay time (s)", d.decay, cx.panel, actions);
    swatch(ui, doc, tag, &[], 0x1c, "Colour (lower)", d.colour_lower, cx.panel);
    swatch(ui, doc, tag, &[], 0x28, "Colour (upper)", d.colour_upper, cx.panel);
    for (path, label, v) in [
        ("+0x2", "Type", d.kind),
        ("+0x4", "Layer", d.layer),
        ("+0x6", "Max overlapping", d.max_overlapping),
    ] {
        let mut n = i32::from(v);
        ui.set_next_item_width(120.0);
        if ui.input_int(format!("{label}##fx-{path}"), &mut n) && (0..=0xffff).contains(&n) {
            write(doc, tag, path, &json!(n), cx.panel, actions);
        }
    }
    ui.text_disabled(
        "Type and layer are unnamed in deca.txt (0 to 3 and 1 to 5 on the disc); how they blend is not traced.",
    );
    tag_row(ui, doc, "Next decal", d.next, actions);
    drop(_off);
    placements(ui, app, tag, actions);
    colour::draw(ui, doc, cx.panel, actions);
}

/// Where the open level places decal `tag`, with **Show** (the
/// scenario's `decals` element in the Tags tool). The level viewport
/// marks each of them while the decal is shown.
fn placements(ui: &Ui, app: &App, tag: TagId, actions: &mut Vec<Action>) {
    if app.browsing().is_some() {
        return;
    }
    let all = fx::level_decals(&app.tags);
    let here: Vec<_> = all.iter().filter(|p| p.decal == tag).collect();
    if !theme::fold(ui, format!("In this level ({} of {})##fx-placed", here.len(), all.len()), true) {
        return;
    }
    if here.is_empty() {
        ui.text_disabled("The open level places no decal of this tag.");
        return;
    }
    let scenario = app
        .tags
        .tags()
        .iter()
        .find(|t| t.group == fx::SCNR && t.size != 0)
        .map(|t| t.id);
    for p in here {
        let _id = ui.push_id(format!("fx-placed-{}", p.index).as_str());
        ui.text(format!(
            "Decal {}  at {:.2}, {:.2}, {:.2}",
            p.index, p.position[0], p.position[1], p.position[2]
        ));
        if let Some(s) = scenario {
            ui.same_line();
            if controls::ghost(ui, "Show", "show") {
                actions.push(Action::Navigate(NavAction::Go {
                    tag: s,
                    path: Some(format!("decals[{}]", p.index)),
                    element: None,
                }));
            }
        }
    }
    ui.text_disabled("Placed decals are the Scenario tool's; their places are read here, not written.");
}

// ---- Sky -------------------------------------------------------------

/// The **Sky** tab: the dome model rendered over the clear colour, a sun
/// chart (each light where it sits in the sky, in its colour), the
/// colours as swatches, a fog strip, and the rows. The level viewport
/// draws the same sky's sun and fog live (`ui::sky`).
pub fn draw_sky(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let Some(Read::Sky(s)) = the_read(ui, app, cx.fx, tag) else {
        return;
    };
    let locked = read_only(ui, doc, tag);
    dome(ui, app, tag, &s, cx);
    sun_chart(ui, &s);
    ui.text("Colours");
    swatch(ui, doc, tag, &[], 0xa0, "Clear", s.clear, cx.panel);
    swatch(ui, doc, tag, &[], 0x34, "Fallback (objects)", s.fallback, cx.panel);
    swatch(ui, doc, tag, &[], 0x24, "Indoor ambient", s.indoor_ambient, cx.panel);
    let _off = theme::off_if(ui, locked, "Read only: see the note above");
    for f in &s.fogs {
        let name = if f.field == 0x48 { "Fog" } else { "Second fog" };
        let element = [(f.field, 0)];
        ui.separator();
        swatch(ui, doc, tag, &element, 0, name, f.colour, cx.panel);
        fog_strip(ui, s.clear, f);
        number_row(ui, doc, tag, &fx::path(&element, 0xc), "Max density", f.max_density, cx.panel, actions);
        number_row(ui, doc, tag, &fx::path(&element, 0x10), "Start (wu)", f.start, cx.panel, actions);
        number_row(ui, doc, tag, &fx::path(&element, 0x14), "Opaque (wu)", f.opaque, cx.panel, actions);
    }
    for l in &s.lights {
        let _id = ui.push_id(format!("fx-sky-light-{}", l.index).as_str());
        let element = [(0x78, l.index)];
        ui.separator();
        ui.text(format!("Light {}", l.index));
        angle_row(ui, doc, tag, &fx::path(&element, 0xc), "Yaw", l.yaw, cx.panel, actions);
        angle_row(ui, doc, tag, &fx::path(&element, 0x10), "Pitch", l.pitch, cx.panel, actions);
        if let (Some(c), Some(power)) = (l.colour, l.power) {
            let params = [(0x78, l.index), (0x2c, 0)];
            swatch(ui, doc, tag, &params, 0x8, "Colour", c, cx.panel);
            number_row(ui, doc, tag, &fx::path(&params, 0x14), "Power", power, cx.panel, actions);
        }
        tag_row(ui, doc, "Lens flare", l.lens_flare, actions);
    }
    drop(_off);
    ui.separator();
    tag_row(ui, doc, "Dome model", s.model, actions);
    for b in &s.bitmaps {
        if let Some(tex) = thumb(app, cx.gpu, cx.pictures, cx.fx, *b) {
            controls::media_image(ui, tex, [THUMB, THUMB]);
            ui.same_line();
        }
        tag_row(ui, doc, "Layer bitmap", *b, actions);
    }
    colour::draw(ui, doc, cx.panel, actions);
    curve::draw(ui, doc, cx.panel, actions);
}

/// The dome model rendered by the model preview renderer over the sky's
/// clear colour, once per revision of the document.
fn dome(ui: &Ui, app: &App, tag: TagId, s: &fx::Sky, cx: &mut ViewCx<'_, '_>) {
    if s.model == TagId::NULL {
        ui.text_disabled("No dome model.");
        return;
    }
    let doc = app.shown_tags();
    let key = Key {
        tag,
        rev: doc.rev(),
        map: app.shown_map_name().map(str::to_owned),
    };
    let st = &mut *cx.fx;
    if st.dome.as_ref().is_none_or(|(k, _)| *k != key) {
        if let Some((_, Ok(old))) = st.dome.take() {
            let _ = cx.gpu.renderer.unregister_external_texture(old.id);
        }
        let background = s.clear.map(|x| f64::from(if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 }));
        st.dome = Some((key, render_dome(app, s.model, background, cx.gpu)));
    }
    match st.dome.as_ref().map(|(_, d)| d) {
        Some(Ok(d)) => {
            let w = ui.content_region_avail()[0].min(d.size[0] as f32);
            controls::media_image(ui, d.id.texture_id(), [w, w * d.size[1] as f32 / d.size[0] as f32]);
        }
        Some(Err(why)) => ui.text_disabled(format!("No dome picture: {why}")),
        None => {}
    }
}

fn render_dome(app: &App, model_tag: TagId, background: [f64; 3], gpu: &mut crate::viewport::Gpu<'_>) -> Result<Dome, String> {
    let mut map = app.open_shown_map_edited()?;
    let mut files = app.shown_raw_files()?;
    let piece = model::render_model(&mut map, &mut files, model_tag)?;
    let bounds = piece.bounds().ok_or("the dome has no visible bounds")?;
    let camera = model::framing_fill(bounds, 0.8, 0.35, DOME, 0.9);
    let texture = model::render(gpu.device, gpu.queue, &[(&piece, Matrix::IDENTITY)], &camera, DOME, background, true);
    let view = texture.create_view(&Default::default());
    let id = gpu
        .renderer
        .register_external_texture(&view)
        .map_err(|e| e.to_string())?;
    Ok(Dome {
        id,
        _texture: texture,
        size: DOME,
    })
}

/// The sky from above: the rim is the horizon, the middle straight up,
/// each light at its yaw (east right) and pitch, in its colour, larger
/// with more power.
fn sun_chart(ui: &Ui, s: &fx::Sky) {
    let (c, _, _) = Canvas::take(ui, "##fx-sun", 180.0);
    let dl = ui.get_window_draw_list();
    let centre = c.at([0.5, 0.5]);
    let radius = c.size[1] * 0.45;
    dl.add_circle(centre, radius, tinted(s.clear, 1.0)).filled(true).build();
    dl.add_circle(centre, radius, theme::RULE).build();
    dl.add_circle(centre, radius * 0.5, theme::RULE).build();
    dl.add_text([centre[0] + radius + 4.0, centre[1] - 7.0], theme::DIM, "+x");
    dl.add_text([c.origin[0] + 8.0, c.origin[1] + 6.0], theme::DIM, "From above: rim horizon, middle zenith");
    for l in &s.lights {
        let d = preview::sun_direction(l.yaw, l.pitch);
        if !d.iter().all(|x| x.is_finite()) {
            continue;
        }
        // Elevation to the distance from the middle.
        let up = d[2].clamp(-1.0, 1.0).asin();
        let out = (1.0 - up / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.2);
        let flat = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
        let p = [
            centre[0] + d[0] / flat * out * radius,
            centre[1] - d[1] / flat * out * radius,
        ];
        let size = 4.0 + l.power.unwrap_or(1.0).clamp(0.0, 8.0) * 1.5;
        let colour = tinted(l.colour.unwrap_or([1.0, 1.0, 0.8]), 1.0);
        dl.add_line(centre, p, theme::DIM).build();
        dl.add_circle(p, size, colour).filled(true).build();
        dl.add_text([p[0] + size + 3.0, p[1] - 7.0], theme::TEXT, format!("light {}", l.index));
    }
}

/// The fog over distance: the clear colour at the eye, thickening from
/// the start distance to the fog colour at its maximum density by the
/// opaque distance (a straight ramp, **S**).
fn fog_strip(ui: &Ui, clear: [f32; 3], f: &fx::Fog) {
    let (c, _, _) = Canvas::take(ui, &format!("##fx-fog-{:x}", f.field), 28.0);
    let dl = ui.get_window_draw_list();
    let far = (f.opaque.max(f.start) * 1.25).max(1.0);
    let n = 48;
    for i in 0..n {
        let d = far * (i as f32 + 0.5) / n as f32;
        let span = (f.opaque - f.start).max(1e-3);
        let k = ((d - f.start) / span).clamp(0.0, 1.0) * f.max_density.clamp(0.0, 1.0);
        let col = lerp3(clear, f.colour, k);
        let x0 = c.origin[0] + c.size[0] * i as f32 / n as f32;
        let x1 = c.origin[0] + c.size[0] * (i + 1) as f32 / n as f32;
        dl.add_rect([x0, c.origin[1]], [x1, c.origin[1] + c.size[1]], tinted(col, 1.0))
            .filled(true)
            .build();
    }
    dl.add_text(
        [c.origin[0] + 6.0, c.origin[1] + 6.0],
        theme::TEXT,
        format!("0 to {far:.0} wu"),
    );
}

// ---- Lens flare ------------------------------------------------------

/// The **Flare** tab: the flare's bitmap at a light up and left of the
/// middle, its reflections along the line through the middle at their
/// positions, radii and tints (schematic: 0 at the light, 1 at its mirror
/// across the middle, **S**), and the rows.
pub fn draw_lens(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let Some(Read::Lens(l)) = the_read(ui, app, cx.fx, tag) else {
        return;
    };
    let locked = read_only(ui, doc, tag);
    let tex = thumb(app, cx.gpu, cx.pictures, cx.fx, l.bitmap);
    let (c, _, _) = Canvas::take(ui, "##fx-lens", 220.0);
    {
        let dl = ui.get_window_draw_list();
        let _clip = dl.push_clip_rect(c.origin, c.corner(), true);
        dl.add_rect(c.origin, c.corner(), theme::DOME_SKY).filled(true).build();
        let source = c.at([0.22, 0.28]);
        let middle = c.at([0.5, 0.5]);
        let mirror = [2.0 * middle[0] - source[0], 2.0 * middle[1] - source[1]];
        dl.add_line(source, mirror, theme::GUIDE_SOFT).build();
        let unit = c.size[1] * 0.12;
        for r in &l.reflections {
            let p = r.position;
            let at = [
                source[0] + (mirror[0] - source[0]) * p,
                source[1] + (mirror[1] - source[1]) * p,
            ];
            let radius = (r.radius[1].max(r.radius[0]) * unit).clamp(2.0, c.size[1] * 0.4);
            let bright = r.brightness[1].max(r.brightness[0]).clamp(0.05, 1.0);
            dl.add_circle(at, radius, tinted(r.tint, 0.35 * bright)).filled(true).build();
            dl.add_circle(at, radius, tinted(r.tint, bright)).build();
        }
        let half = 28.0;
        match tex {
            Some(t) => dl.add_image(
                t,
                [source[0] - half, source[1] - half],
                [source[0] + half, source[1] + half],
                [0.0, 0.0],
                [1.0, 1.0],
                theme::IMAGE_FULL,
            ),
            None => {
                dl.add_circle(source, 8.0, theme::LIGHT_POINT).filled(true).build();
            }
        }
        dl.add_text([c.origin[0] + 8.0, c.origin[1] + 6.0], theme::DIM, "Schematic: the light, its reflections through the middle");
    }
    let _off = theme::off_if(ui, locked, "Read only: see the note above");
    tag_row(ui, doc, "Bitmap", l.bitmap, actions);
    angle_row(ui, doc, tag, "+0x0", "Falloff angle", l.falloff_angle, cx.panel, actions);
    angle_row(ui, doc, tag, "+0x4", "Cutoff angle", l.cutoff_angle, cx.panel, actions);
    ui.text_disabled("The cosines at +0x8 and +0xc follow each angle on the disc; Tag data writes them.");
    number_row(ui, doc, tag, "+0x10", "Occlusion radius (wu)", l.occlusion_radius, cx.panel, actions);
    number_row(ui, doc, tag, "+0x18", "Near fade (wu)", l.near_fade, cx.panel, actions);
    number_row(ui, doc, tag, "+0x1c", "Far fade (wu)", l.far_fade, cx.panel, actions);
    for r in &l.reflections {
        let _id = ui.push_id(format!("fx-reflection-{}", r.index).as_str());
        let element = [(0x40, r.index)];
        ui.separator();
        ui.text(format!("Reflection {} (sprite {})", r.index, r.bitmap_index));
        number_row(ui, doc, tag, &fx::path(&element, 0x8), "Position", r.position, cx.panel, actions);
        pair_row(ui, doc, tag, &fx::path(&element, 0x10), "Radius", r.radius, cx.panel, actions);
        pair_row(ui, doc, tag, &fx::path(&element, 0x18), "Brightness", r.brightness, cx.panel, actions);
        swatch(ui, doc, tag, &element, 0x24, "Tint", r.tint, cx.panel);
    }
    drop(_off);
    colour::draw(ui, doc, cx.panel, actions);
}

// ---- Light -----------------------------------------------------------

/// The **Light** tab: the light's reach from the side, a sphere as rings
/// fading from its upper diffuse colour, a frustum as a cone of its field
/// of view to its cutoff distance (schematic), its gel bitmap, and the
/// rows.
pub fn draw_light(ui: &Ui, app: &App, tag: TagId, cx: &mut ViewCx<'_, '_>, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let Some(Read::Light(l)) = the_read(ui, app, cx.fx, tag) else {
        return;
    };
    let locked = read_only(ui, doc, tag);
    let (c, _, _) = Canvas::take(ui, "##fx-light", 200.0);
    {
        let dl = ui.get_window_draw_list();
        let _clip = dl.push_clip_rect(c.origin, c.corner(), true);
        dl.add_rect(c.origin, c.corner(), theme::STAGE_BG).filled(true).build();
        let colour = l.diffuse[1];
        if l.kind == 0 {
            let centre = c.at([0.5, 0.5]);
            let r = c.size[1] * 0.45;
            for k in (1..=12).rev() {
                let t = k as f32 / 12.0;
                let col = lerp3(l.diffuse[1], l.diffuse[0], t);
                dl.add_circle(centre, r * t, tinted(col, 0.12 + 0.5 * (1.0 - t))).filled(true).build();
            }
            dl.add_text([c.origin[0] + 8.0, c.origin[1] + 6.0], theme::DIM, format!("Sphere, radius {:.2} wu", l.radius));
        } else {
            let apex = c.at([0.08, 0.5]);
            let reach = c.size[0] * 0.84;
            let half = (0.5 * l.field_of_view).clamp(0.01, 1.5);
            let fall = if l.cutoff_distance > 0.0 {
                (l.falloff_distance / l.cutoff_distance).clamp(0.0, 1.0)
            } else {
                1.0
            };
            for k in (1..=16).rev() {
                let t = k as f32 / 16.0;
                let len = reach * t;
                let spread = len * half.tan();
                let a = if t <= fall { 0.35 } else { 0.35 * (1.0 - (t - fall) / (1.0 - fall).max(1e-3)) };
                dl.add_triangle(
                    apex,
                    [apex[0] + len, apex[1] - spread],
                    [apex[0] + len, apex[1] + spread],
                    tinted(colour, a.max(0.04)),
                )
                .filled(true)
                .build();
            }
            let kind = fx::LIGHT_KINDS.get(usize::from(l.kind)).copied().unwrap_or("light");
            dl.add_text(
                [c.origin[0] + 8.0, c.origin[1] + 6.0],
                theme::DIM,
                format!(
                    "{kind}, {:.0} degrees, fades from {:.1} to {:.1} wu",
                    l.field_of_view.to_degrees(),
                    l.falloff_distance,
                    l.cutoff_distance
                ),
            );
        }
    }
    let _off = theme::off_if(ui, locked, "Read only: see the note above");
    swatch(ui, doc, tag, &[], 0x58, "Diffuse (lower)", l.diffuse[0], cx.panel);
    swatch(ui, doc, tag, &[], 0x64, "Diffuse (upper)", l.diffuse[1], cx.panel);
    swatch(ui, doc, tag, &[], 0x40, "Specular (lower)", l.specular[0], cx.panel);
    swatch(ui, doc, tag, &[], 0x4c, "Specular (upper)", l.specular[1], cx.panel);
    pair_row(ui, doc, tag, "+0x70", "Brightness", l.brightness, cx.panel, actions);
    if l.kind == 0 {
        number_row(ui, doc, tag, "+0x18", "Radius (wu)", l.radius, cx.panel, actions);
    } else {
        angle_row(ui, doc, tag, "+0x28", "Field of view", l.field_of_view, cx.panel, actions);
        number_row(ui, doc, tag, "+0x20", "Near width (wu)", l.near_width, cx.panel, actions);
        number_row(ui, doc, tag, "+0x2c", "Falloff distance (wu)", l.falloff_distance, cx.panel, actions);
        number_row(ui, doc, tag, "+0x30", "Cutoff distance (wu)", l.cutoff_distance, cx.panel, actions);
    }
    number_row(ui, doc, tag, "+0xb0", "Duration (s, 0 for always)", l.duration, cx.panel, actions);
    drop(_off);
    if let Some(tex) = thumb(app, cx.gpu, cx.pictures, cx.fx, l.bitmap) {
        controls::media_image(ui, tex, [THUMB, THUMB]);
        ui.same_line();
    }
    tag_row(ui, doc, "Gel bitmap", l.bitmap, actions);
    tag_row(ui, doc, "Lens flare", l.lens_flare, actions);
    colour::draw(ui, doc, cx.panel, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_decal_is_fitted_and_tiles_stay_readable() {
        for radius in [0.01, 0.1, 1.0, 25.0] {
            let (px, tile) = decal_scale(radius, 220.0, false);
            assert!((2.0 * radius * px - 154.0).abs() < 0.01, "{radius}");
            assert!((15.9..160.1).contains(&(tile * px)), "{radius}: {}", tile * px);
            let (px, tile) = decal_scale(radius, 220.0, true);
            assert_eq!((px, tile), (TRUE_SCALE, 1.0));
        }
    }
}
