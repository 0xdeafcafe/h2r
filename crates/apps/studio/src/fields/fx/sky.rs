//! The **Sky** view (docs/apps/studio/rich-editors.md, "Effects, particles,
//! decals and sky"): a picture of what the values give beside the rows that
//! set them. The dome is drawn by the model preview renderer; the sun chart
//! and the fog strip are schematic, drawn from the numbers.

use crate::ui::kit::words;
use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::native_view::preview::{self as model, Matrix};
use serde_json::json;

use super::{Canvas, Dome, FxUi, Key, THUMB, colour_row, number_row, tag_row, thumb, write};
use crate::App;
use crate::app::fx::{self, Read, preview};
use crate::app::{Action, TagDoc};
use crate::fields::rich::ViewCx;
use crate::fields::{PanelState, curve};
use crate::theme::{self, icon};
use crate::ui::kit::tips;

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
    let tip = crate::ui::kit::tips::Tip::new(label, "The angle, in degrees");
    crate::ui::kit::field::input_f32(ui, &format!("{label} (degrees)##{path}"), tip, &mut v, 120.0);
    if ui.is_item_deactivated_after_edit() && v.is_finite() && v != was {
        write(doc, tag, path, &json!(v.to_radians()), panel, actions);
    }
}

fn read_only(ui: &Ui, doc: &TagDoc, tag: TagId) -> bool {
    match doc.refusal(tag) {
        Some(why) => {
            words::warning(ui, format!("{} Read only: {why}", icon::ALERT));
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
            words::warning(ui, format!("{} {why}", icon::ALERT));
            words::muted(ui, "Tag data shows every field of this tag.");
            None
        }
        None => None,
    }
}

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
    words::body(ui, "Colours");
    colour_row(ui, doc, tag, &[], 0xa0, "Clear", actions);
    colour_row(ui, doc, tag, &[], 0x34, "Fallback (objects)", actions);
    colour_row(ui, doc, tag, &[], 0x24, "Indoor ambient", actions);
    let _off = crate::ui::kit::touch::disabled::off_if(ui, locked, "Read only: see the note above");
    for f in &s.fogs {
        let name = if f.field == 0x48 { "Fog" } else { "Second fog" };
        let element = [(f.field, 0)];
        ui.separator();
        colour_row(ui, doc, tag, &element, 0, name, actions);
        fog_strip(ui, s.clear, f);
        number_row(ui, doc, tag, &fx::path(&element, 0xc), "Max density", f.max_density, cx.panel, actions);
        number_row(ui, doc, tag, &fx::path(&element, 0x10), "Start (wu)", f.start, cx.panel, actions);
        number_row(ui, doc, tag, &fx::path(&element, 0x14), "Opaque (wu)", f.opaque, cx.panel, actions);
    }
    for l in &s.lights {
        let _id = ui.push_id(format!("fx-sky-light-{}", l.index).as_str());
        let element = [(0x78, l.index)];
        ui.separator();
        words::body(ui, format!("Light {}", l.index));
        angle_row(ui, doc, tag, &fx::path(&element, 0xc), "Yaw", l.yaw, cx.panel, actions);
        angle_row(ui, doc, tag, &fx::path(&element, 0x10), "Pitch", l.pitch, cx.panel, actions);
        if let (Some(_), Some(power)) = (l.colour, l.power) {
            let params = [(0x78, l.index), (0x2c, 0)];
            colour_row(ui, doc, tag, &params, 0x8, "Colour", actions);
            number_row(ui, doc, tag, &fx::path(&params, 0x14), "Power", power, cx.panel, actions);
        }
        tag_row(ui, doc, "Lens flare", l.lens_flare, actions);
    }
    drop(_off);
    ui.separator();
    tag_row(ui, doc, "Dome model", s.model, actions);
    for b in &s.bitmaps {
        let picture = thumb(app, cx.gpu, cx.pictures, cx.fx, *b).map(|texture| (texture, THUMB));
        super::tag_row_with_thumb(ui, doc, "Layer bitmap", *b, actions, picture);
    }
    curve::draw(ui, doc, cx.panel, actions);
}

/// The dome model rendered by the model preview renderer over the sky's
/// clear colour, once per revision of the document.
fn dome(ui: &Ui, app: &App, tag: TagId, s: &fx::Sky, cx: &mut ViewCx<'_, '_>) {
    if s.model == TagId::NULL {
        words::muted(ui, "No dome model.");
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
            crate::ui::kit::tile::media_image(ui, d.id.texture_id(), [w, w * d.size[1] as f32 / d.size[0] as f32]);
        }
        Some(Err(why)) => words::muted(ui, format!("No dome picture: {why}")),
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

/// Keep the words legible on the tag's own sky and fog colours.
fn chart_label(ui: &Ui, [x, y]: [f32; 2], text: &str) {
    use crate::ui::kit::feedback::badge;
    let corner = [x + badge::width(ui, text), y];
    badge::over(ui, &theme::paint(), corner, theme::PRIMARY_INK, theme::PICTURE_TIP, text);
}

/// The sky from above: the rim is the horizon, the middle straight up,
/// each light at its yaw (east right) and pitch, in its colour, larger
/// with more power.
fn sun_chart(ui: &Ui, s: &fx::Sky) {
    let (c, _, _) = Canvas::take(ui, "##fx-sun", 180.0, "Lights: the sky from above, with straight up in the middle and the horizon at the rim");
    let dl = ui.get_window_draw_list();
    let centre = c.at([0.5, 0.5]);
    let radius = c.size[1] * 0.45;
    dl.add_circle(centre, radius, tinted(s.clear, 1.0)).filled(true).build();
    let guide = theme::ink(theme::RULE_STRONG);
    dl.add_circle(centre, radius, guide).build();
    dl.add_circle(centre, radius * 0.5, guide).build();
    dl.add_text([centre[0] + radius + 4.0, centre[1] - 7.0], theme::ink(theme::DIM), "+x");
    dl.add_text([c.origin[0] + 8.0, c.origin[1] + 6.0], theme::ink(theme::DIM), "From above: rim horizon, middle zenith");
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
        dl.add_line(centre, p, theme::ink(theme::DIM)).build();
        dl.add_circle(p, size, colour).filled(true).build();
        chart_label(ui, [p[0] + size + 3.0, p[1] - 7.0], &format!("light {}", l.index));
    }
}

/// The fog over distance: the clear colour at the eye, thickening from
/// the start distance to the fog colour at its maximum density by the
/// opaque distance (a straight ramp, **S**).
fn fog_strip(ui: &Ui, clear: [f32; 3], f: &fx::Fog) {
    let (c, _, _) = Canvas::take(ui, &format!("##fx-fog-{:x}", f.field), 28.0, "Fog: how it thickens from the eye, at the left, to its far distance");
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
    chart_label(ui, [c.origin[0] + 6.0, c.origin[1] + 6.0], &format!("0 to {far:.0} wu"));
}
