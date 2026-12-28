//! The Light and background pane's **Lighting** card (docs/apps/studio/pose-studio.md,
//! "Lighting"): the presets as lit spheres, the key (a swatch and its
//! strength, then its direction ball), the fill and the rim (a swatch and a
//! strength each; their directions under a fold), the ambient's sky and
//! ground, Follow camera and the exposure; **Save as...** and **Reset** in
//! the head. Every control sets `app.pose.light` (`app::stage_light`), as
//! `pose.light` does.

use super::*;
use crate::app::stage_light::{self, AMBIENT_MAX, EXPOSURE, FILL_MAX, KEY_MAX, Lamp, PRESETS, RIM_MAX, Rig};
use crate::ui::kit::bar::{action_group, action_group_spaced, action_width};
use crate::ui::kit::button::check;
use crate::ui::kit::card::picture;
use crate::ui::kit::colour::field::{SWATCH, swatch};
use crate::ui::kit::field::Number;
use crate::ui::kit::tokens::space;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tile::Thumb;
use crate::ui::kit::form::Property;

/// A preset tile's picture, square, in points.
const TILE: f32 = crate::ui::kit::tokens::size::SURFACE_PICTURE[1];
/// The key's direction ball, and the fill's and rim's.
const BALL: f32 = crate::ui::kit::tokens::size::VALUE_ROW_NUMBER;
const SMALL_BALL: f32 = crate::ui::kit::tokens::size::NUMBER_WELL;
/// The sphere's radius in a tile, a share of its side.
const SPHERE: f32 = 0.42;

/// The card, after the Background card.
pub(super) fn lighting_card(ui: &Ui, app: &mut App, st: &mut PoseUi, gpu: &mut Gpu<'_>) {
    let changed = app.pose.light.changed();
    crate::ui::kit::words::section(ui, "Lighting");
    action_group(ui, |row| {
        if row.ghost("Save as…", "pose-light-save") {
            st.light_name = Some(String::new());
        }
        tips::says(ui, "Keeps this light under a name of your own");
        if row.action_off("Reset", "pose-light-reset", (!changed).then_some("The light matches its preset")) {
            app.pose.light.reset();
        }
        tips::says(ui, "Returns to the original preset");
    });
    presets(ui, app, st, gpu);
    if st.light_name.as_mut().is_some_and(|name| save_as(ui, app, name)) {
        st.light_name = None;
    }
    controls(ui, app);
}

impl PoseUi {
    pub(in crate::ui) fn light_properties(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        let picked = app.pose.light.preset_shown();
        let ids = ["soft_front", "noon", "dusk", "cold", "rim"];
        let presets: Vec<_> = ids.iter().filter_map(|&id| PRESETS.iter().enumerate().find(|(_, p)| p.id == id)).collect();
        let tiles: Vec<_> = presets.iter().map(|(_, p)| {
            let label = if p.id == "soft_front" { "Soft" } else { p.label };
            Thumb::new(format!("pose-light-{}", p.id), label, p.tip)
        }).collect();
        let on = presets.iter().position(|(i, _)| Some(*i) == picked);
        let rigs: Vec<_> = presets.iter().map(|(_, p)| p.rig).collect();
        let side = crate::ui::kit::tokens::size::POSE_LIGHT_TILE;
        let px = (side * ui.io().display_framebuffer_scale()[0].max(1.0)).round() as u32;
        let ids = sphere_textures(gpu, &mut self.light_property_tiles, &rigs, px);
        let chosen = crate::ui::kit::tile::thumbnail_grid(ui, &tiles, on, [side, side], |_, i, a, b| {
            picture::frame(ui, [a, b], theme::STAGE, None);
            if let Some(Some(id)) = ids.get(i) {
                picture::part(ui, id.texture_id(), [a, b], [[0.0; 2], [1.0; 2]], theme::IMAGE);
            }
        });
        if let Some(i) = chosen {
            app.pose.light.pick(presets[i].0);
        }
        rows(ui, app);
    }
}

/// The light in the Rig's Properties: a row for each lamp, its colour then
/// its strength, as the other rows of that pane.
fn rows(ui: &Ui, app: &mut App) {
    let mut rig = app.pose.light.rig;
    lamp_row(ui, "key", "Key", &mut rig.key, KEY_MAX);
    Property { id: "pose-light-way", tip: Tip::new("Direction", "Where the key light comes from: round him, then above the ground"), ..Property::default() }.show(ui, |w, _| {
        let gap = space::icon();
        let half = ((w - gap) * 0.5).max(1.0);
        action_group_spaced(ui, gap, |row| {
            row.item(half, |ui| {
                let tip = Tip::new("Round him", "Which side of him the key light is on");
                Number::new("pose-light-azimuth", tip, half).step(1.0, 0).unit("°").ends([0.0, 360.0]).show(ui, &mut rig.key.yaw);
            });
            row.item(half, |ui| {
                let tip = Tip::new("Above the ground", "How high the key light is");
                Number::new("pose-light-elevation", tip, half).step(1.0, 0).unit("°").ends([-90.0, 90.0]).show(ui, &mut rig.key.pitch);
            });
        });
    });
    lamp_row(ui, "fill", "Fill", &mut rig.fill, FILL_MAX);
    lamp_row(ui, "rim", "Rim", &mut rig.rim, RIM_MAX);
    Property { id: "pose-light-ambient-row", tip: Tip::new("Ambient", "The light from everywhere: from above, from below, and how strong"), ..Property::default() }.show(ui, |w, _| {
        let gap = space::icon();
        let room = (w - 2.0 * (SWATCH + gap)).max(1.0);
        action_group_spaced(ui, gap, |row| {
            row.item(SWATCH, |ui| {
                swatch(ui, "pose-light-sky", &mut rig.ambient.sky, "From above: The colour of the light from the sky");
            });
            row.item(SWATCH, |ui| {
                swatch(ui, "pose-light-ground", &mut rig.ambient.ground, "From below: The colour of the light off the ground");
            });
            row.item(room, |ui| {
                let tip = Tip::new("Ambient", "How strong the light from everywhere is");
                Number::new("pose-light-ambient", tip, room).step(0.01, 2).unit("×").ends([0.0, AMBIENT_MAX]).show(ui, &mut rig.ambient.strength);
            });
        });
    });
    let tip = Tip::new("Exposure", "Every light brighter or darker, in stops");
    Property { id: "pose-light-exposure-row", tip, ..Property::default() }.show(ui, |w, _| {
        Number::new("pose-light-exposure", tip, w).step(0.1, 1).unit(" EV").ends(EXPOSURE).show(ui, &mut rig.exposure);
    });
    let tip = Tip::new("Follow camera", "The lights turn with your view of him");
    Property { id: "pose-light-follow-row", tip, ..Property::default() }.show(ui, |_, _| {
        check(ui, "pose-light-follow", &tip, &mut rig.follow_camera, false, None);
    });
    let rig = rig.clamped();
    if rig != app.pose.light.rig {
        app.pose.light.rig = rig;
    }
}

/// A lamp of [`rows`]: its colour and its strength.
fn lamp_row(ui: &Ui, id: &str, name: &str, l: &mut Lamp, hi: f32) {
    let does = format!("How strong the {} light is. 0 is off", name.to_lowercase());
    let tip = Tip::new(name, &does);
    Property { id: &format!("pose-light-{id}-row"), tip, ..Property::default() }.show(ui, |w, _| {
        let gap = space::icon();
        let room = (w - SWATCH - gap).max(1.0);
        action_group_spaced(ui, gap, |row| {
            row.item(SWATCH, |ui| {
                swatch(ui, &format!("pose-light-{id}-colour"), &mut l.colour, &format!("{name}: The colour of this light"));
            });
            row.item(room, |ui| {
                Number::new(&format!("pose-light-{id}"), tip, room).step(0.01, 2).unit("×").ends([0.0, hi]).show(ui, &mut l.strength);
            });
        });
    });
}


fn controls(ui: &Ui, app: &mut App) {
    let mut rig = app.pose.light.rig;
    let column = crate::ui::kit::form::layout::field_column(ui, &[("Key", ""), ("Direction", ""), ("Fill", ""), ("Rim", ""), ("Ambient", ""), ("Exposure", "")]);
    crate::ui::kit::form::layout::field_row(ui, "Key", "", column, |w| lamp(ui, "key", "Key", &mut rig.key, KEY_MAX, w));
    crate::ui::kit::form::layout::field_row(ui, "Direction", "", column, |_| {
        let (mut yaw, mut pitch) = (rig.key.yaw, rig.key.pitch);
        if crate::ui::kit::adjust::direction_ball(ui, "pose-light-key-ball", &mut yaw, &mut pitch, BALL, -90.0) {
            rig.key.yaw = yaw;
            rig.key.pitch = pitch;
        }
        tips::says(ui, "Where the key light comes from; the ball's bottom is the camera side (\u{2325}-drag too)");
    });
    crate::ui::kit::form::layout::field_row(ui, "Fill", "", column, |w| lamp(ui, "fill", "Fill", &mut rig.fill, FILL_MAX, w));
    crate::ui::kit::form::layout::field_row(ui, "Rim", "", column, |w| lamp(ui, "rim", "Rim", &mut rig.rim, RIM_MAX, w));
    if !compact && crate::ui::kit::disclosure::fold(ui, "Fill and rim directions##pose-light-more", false) {
        action_group(ui, |row| {
            for (id, l) in [("fill", &mut rig.fill), ("rim", &mut rig.rim)] {
                row.item(SMALL_BALL, |ui| {
                    let (mut yaw, mut pitch) = (l.yaw, l.pitch);
                    if crate::ui::kit::adjust::direction_ball(ui, &format!("pose-light-{id}-ball"), &mut yaw, &mut pitch, SMALL_BALL, -90.0) {
                        l.yaw = yaw;
                        l.pitch = pitch;
                    }
                    tips::says(ui, format!("Where the {id} light comes from"));
                });
            }
        });
    }
    crate::ui::kit::form::layout::field_row(ui, "Ambient", "", column, |w| {
        let gap = space::icon();
        let side = crate::ui::kit::tokens::density::control_h();
        let room = (w - 2.0 * (side + gap)).max(1.0);
        action_group_spaced(ui, gap, |row| {
            row.item(side, |ui| {
                swatch(ui, "pose-light-sky", &mut rig.ambient.sky, "The ambient from above (the sky): click to pick");
            });
            row.item(side, |ui| {
                swatch(ui, "pose-light-ground", &mut rig.ambient.ground, "The ambient from below (the ground): click to pick");
            });
            row.item(room, |ui| {
                let bar = ValueBar { label: "Strength", lo: 0.0, hi: AMBIENT_MAX, decimals: 2, unit: "\u{d7}" };
                crate::ui::kit::number::value_bar(ui, "pose-light-ambient", &mut rig.ambient.strength, room, bar);
                tips::says(ui, "How strong the light from everywhere is");
            });
        });
    });
    crate::ui::kit::form::layout::field_row(ui, "Exposure", "", column, |w| {
        let bar = ValueBar { label: "Stops", lo: EXPOSURE[0], hi: EXPOSURE[1], decimals: 1, unit: " EV" };
        crate::ui::kit::number::value_bar(ui, "pose-light-exposure", &mut rig.exposure, w, bar);
        tips::says(ui, "Brighter or darker by stops: every light times 2 to the exposure");
    });
    crate::ui::kit::button::flip_setting(ui, "Follow camera", "pose-light-follow", &mut rig.follow_camera);
    tips::says(ui, "On, the lights turn with the camera as it orbits; off, they stay with the stage");
    let rig = rig.clamped();
    if rig != app.pose.light.rig {
        app.pose.light.rig = rig;
    }
}

/// A lamp's swatch (a click opens its colour picker) and its strength
/// bar, on one row `w` wide, as the Lighting tool's colour and intensity.
fn lamp(ui: &Ui, id: &str, name: &str, l: &mut Lamp, hi: f32, w: f32) {
    let side = crate::ui::kit::tokens::density::control_h();
    let gap = space::icon();
    let room = (w - side - gap).max(1.0);
    action_group_spaced(ui, gap, |row| {
        row.item(side, |ui| {
            swatch(ui, &format!("pose-light-{id}-colour"), &mut l.colour, &format!("The {} light's colour: click to pick", name.to_lowercase()));
        });
        row.item(room, |ui| {
            let bar = ValueBar { label: "Strength", lo: 0.0, hi, decimals: 2, unit: "\u{d7}" };
            crate::ui::kit::number::value_bar(ui, &format!("pose-light-{id}"), &mut l.strength, room, bar);
            tips::says(ui, format!("How strong the {} light is (0 is off)", name.to_lowercase()));
        });
    });
}

/// The fixed presets as tiles, the saved rigs after them, and the name
/// of the rig under them.
fn presets(ui: &Ui, app: &mut App, st: &mut PoseUi, gpu: &mut Gpu<'_>) {
    let saved: Vec<stage_light::SavedRig> = app.pose_lights_saved().map(<[_]>::to_vec).unwrap_or_default();
    let mut tiles: Vec<Thumb> = PRESETS.iter().map(|p| Thumb::new(format!("pose-light-{}", p.id), p.label, p.tip)).collect();
    tiles.extend(saved.iter().map(|r| Thumb::new(format!("pose-light-saved-{}", r.name), r.name.clone(), "A light of your own")));
    let rigs: Vec<Rig> = PRESETS.iter().map(|p| p.rig).chain(saved.iter().map(|r| r.rig)).collect();
    let on = match &app.pose.light.from {
        stage_light::Source::Preset(i) => Some(*i),
        stage_light::Source::Saved(n) => saved.iter().position(|r| &r.name == n).map(|i| PRESETS.len() + i),
    };
    // Painted at the framebuffer's scale (2 on a Retina screen), so no
    // pixel of the sphere is bigger than the screen's.
    let scale = ui.io().display_framebuffer_scale()[0].max(1.0);
    let px = (TILE * scale).round() as u32;
    let ids = sphere_textures(gpu, &mut st.light_tiles, &rigs, px);
    let picked = crate::ui::kit::tile::thumbnail_grid(ui, &tiles, on, [TILE, TILE], |_, i, a, b| {
        picture::frame(ui, [a, b], theme::STAGE, None);
        if let Some(Some(id)) = ids.get(i) {
            picture::part(ui, id.texture_id(), [a, b], [[0.0; 2], [1.0; 2]], theme::IMAGE);
        }
    });
    match picked {
        Some(i) if i < PRESETS.len() => app.pose.light.pick(i),
        Some(i) => {
            let _ = app.pose_light_pick(&saved[i - PRESETS.len()].name);
        }
        None => {}
    }
    let name = app.pose.light.name();
    crate::ui::kit::words::note(ui, &format!("{name} \u{b7} L steps the presets"), Some(theme::DIM));
}

/// The name field and Save, under the presets while Save as is open:
/// whether the light was saved.
fn save_as(ui: &Ui, app: &mut App, name: &mut String) -> bool {
    let button = action_width(ui, "Save", ButtonKind::Secondary);
    let room = (ui.content_region_avail()[0] - button - ui.clone_style().item_spacing()[0]).max(1.0);
    let save = action_group(ui, |row| {
        row.item(room, |ui| {
            crate::ui::kit::field::TextField::new("pose-light-name", crate::ui::kit::tips::Tip::new("Light name", "What this light is called in the list"), "Name this light", room).show(ui, name);
        });
        let off = name.trim().is_empty().then_some("Name the light first");
        let save = row.action_off("Save", "pose-light-save-name", off);
        tips::says(ui, "Keeps the light under this name, to use on any character");
        save
    });
    if save {
        let r = app.pose_light_save(name).map(|path| format!("Saved the light {} to {}", name.trim(), path.display()));
        let done = r.is_ok();
        app.pose.said = Some(r);
        return done;
    }
    false
}

/// A preset tile's picture: a sphere lit by `rig`'s record, as the
/// character's front faces it, `px` pixels square, RGBA, its edge
/// anti-aliased (each edge pixel's alpha the share of it inside). The
/// record is the one the game's object shaders take (`Rig::object_light`),
/// on a grey of half range.
pub(super) fn sphere_pixels(rig: &Rig, px: u32) -> Vec<u8> {
    // The stage's frame, so a rig that follows the camera shows as one
    // that does not: x right, y away from the viewer.
    let record = Rig { follow_camera: false, ..*rig }.object_light(&Camera::default());
    let n = px.max(1) as usize;
    let c = n as f32 * 0.5;
    let r = n as f32 * SPHERE;
    let mut out = vec![0u8; n * n * 4];
    for j in 0..n {
        for i in 0..n {
            let (dx, dy) = (i as f32 + 0.5 - c, c - (j as f32 + 0.5));
            let dist = (dx * dx + dy * dy).sqrt();
            let cover = (r - dist + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            // On the rim the normal of the sphere's edge.
            let k = if dist > r { r / dist } else { 1.0 };
            let (sx, sy) = (dx * k / r, dy * k / r);
            let sz = (1.0 - sx * sx - sy * sy).max(0.0).sqrt();
            // The stage's frame in the world: x = +y, away = -x, up = +z.
            let lit = stage_light::lit(&record, [sz, sx, sy]);
            let o = (j * n + i) * 4;
            for (d, v) in out[o..o + 3].iter_mut().zip(lit) {
                *d = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            out[o + 3] = (cover * 255.0).round() as u8;
        }
    }
    out
}

/// One tile's picture on the GPU: the rig and size it was painted for.
pub(super) struct SphereTile {
    rig: Rig,
    px: u32,
    texture: wgpu::Texture,
    id: ExternalTextureId,
}

/// Each tile's texture, `rigs` painted at `px` (the tile at the
/// framebuffer's scale): a tile is painted again only when its rig or the
/// scale changes. `None` for a tile the GPU gave no texture.
fn sphere_textures(gpu: &mut Gpu<'_>, tiles: &mut Vec<SphereTile>, rigs: &[Rig], px: u32) -> Vec<Option<ExternalTextureId>> {
    // A new scale paints every tile again; fewer rigs drop the last.
    if tiles.first().is_some_and(|t| t.px != px) {
        drop_spheres(gpu, tiles);
    }
    while tiles.len() > rigs.len() {
        if let Some(t) = tiles.pop() {
            let _ = gpu.renderer.unregister_external_texture(t.id);
        }
    }
    let mut ids = Vec::with_capacity(rigs.len());
    for (i, rig) in rigs.iter().enumerate() {
        if tiles.len() <= i {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("pose light tile"),
                size: wgpu::Extent3d { width: px, height: px, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Shown as the UI's own colours are, no sRGB decode.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let Ok(id) = gpu.renderer.register_external_texture(&view) else {
                // No texture: this tile and those after it show the bare stage.
                ids.resize(rigs.len(), None);
                return ids;
            };
            // A rig no tile has, so the first pass paints it.
            let unpainted = Rig { exposure: f32::NAN, ..*rig };
            tiles.push(SphereTile { rig: unpainted, px, texture, id });
        }
        let t = &mut tiles[i];
        if t.rig != *rig {
            let rgba = sphere_pixels(rig, px);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &t.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * px), rows_per_image: Some(px) },
                wgpu::Extent3d { width: px, height: px, depth_or_array_layers: 1 },
            );
            t.rig = *rig;
        }
        ids.push(Some(t.id));
    }
    ids
}

/// Lets go of the tiles' textures.
pub(super) fn drop_spheres(gpu: &mut Gpu<'_>, tiles: &mut Vec<SphereTile>) {
    for t in tiles.drain(..) {
        let _ = gpu.renderer.unregister_external_texture(t.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_s_sphere_has_a_soft_edge_and_a_clear_corner() {
        let px = 144;
        let rgba = sphere_pixels(&PRESETS[0].rig, px);
        let alpha = |x: usize, y: usize| rgba[(y * px as usize + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "the corner is clear");
        assert_eq!(alpha(72, 72), 255, "the middle is solid");
        let edge: Vec<u8> = (0..72).map(|x| alpha(x, 72)).filter(|a| *a > 0 && *a < 255).collect();
        assert!(!edge.is_empty(), "the rim has partly covered pixels");
        // Flat is one colour all over: the base map whole, 0.5.
        let flat = sphere_pixels(&PRESETS[9].rig, px);
        let o = (72 * px as usize + 72) * 4;
        assert!(flat[o..o + 3].iter().all(|&c| c.abs_diff(128) <= 1), "{:?}", &flat[o..o + 4]);
    }
}
