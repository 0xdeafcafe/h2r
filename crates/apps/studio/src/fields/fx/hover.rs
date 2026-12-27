//! A card's picture of an effect, a particle or a decal. Its own clock
//! leaves every screen as it was.
use native_render::particle_system::Spawn;

use super::*;
use crate::theme::icon;
use crate::ui::map_list::MapListUi;

/// Behind the particles (sRGB-encoded, as the picture).
const BACKGROUND: [f64; 3] = [0.07, 0.08, 0.1];
/// Where an effect is looked at from: its yaw and pitch, and how far.
const FROM: [f32; 3] = [0.6, 0.35, 4.0];
/// How many of a particle alone are drawn across its life.
const LIVES: usize = 5;

/// How the picture is taken: round an effect, or side on of a particle
/// alone, its births this far apart.
#[derive(Clone, Copy)]
enum Framing {
    Orbit,
    Strip { spacing: f32 },
}

impl FxUi {
    pub(crate) fn hover(&mut self, ui: &Ui, app: &App, tag: TagId, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, width: f32) {
        let size = [width, width * 0.58];
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        let Some(read) = self.read(app, tag) else {
            return;
        };
        match read {
            Err(why) => ui.text_wrapped(why),
            Ok(Read::Effect(e)) => {
                let e = e.clone();
                let dots = preview::effect(&e, self.time);
                let draws = render::births_by_particle(&e, &dots, self.time);
                if draws.is_empty() {
                    if let Some(start) = first_burst(&e) {
                        self.time = start;
                        crate::perf::keep_drawing("effect loop");
                    } else {
                        ui.text_wrapped("No particle burst in the preview range.");
                    }
                    return;
                }
                self.picture(ui, app, gpu, &draws, Framing::Orbit, size);
                self.time += ui.io().delta_time().clamp(0., 0.05);
                crate::perf::keep_drawing("effect preview");
            }
            Ok(Read::Particle(p)) => {
                let spacing = strip_spacing(p);
                self.picture(ui, app, gpu, &[(tag, render::strip(LIVES, 1.0, spacing))], Framing::Strip { spacing }, size);
            }
            Ok(Read::Decal(d)) => {
                let tint = sky::tinted(sky::lerp3(d.colour_lower, d.colour_upper, 0.5), d.opacity(0.0));
                let bitmap = d.bitmap;
                let Some(tex) = thumb(app, gpu, pictures, self, bitmap) else {
                    ui.text_disabled("Decal bitmap unavailable");
                    return;
                };
                let [x, y] = ui.cursor_screen_pos();
                ui.dummy(size);
                let dl = ui.get_window_draw_list();
                dl.add_rect([x, y], [x + size[0], y + size[1]], theme::RULE_STRONG).rounding(theme::CONTAINER_R).filled(true).build();
                let (side, middle) = (0.92 * size[1], x + 0.5 * size[0]);
                let top = y + 0.04 * size[1];
                dl.add_image(tex, [middle - side * 0.5, top], [middle + side * 0.5, top + side], [0., 0.], [1., 1.], tint);
                ui.text_disabled("Decal · midpoint tint on grey");
            }
            _ => {}
        }
    }

    /// `draws` (each particle's births) by the game's particle draw
    /// (`app::fx::render`), and under it what it leaves out. Its room is a
    /// dummy, so the card takes no input.
    fn picture(&mut self, ui: &Ui, app: &App, gpu: &mut Gpu<'_>, draws: &[(TagId, Vec<Spawn>)], framing: Framing, room: [f32; 2]) {
        let [x, y] = ui.cursor_screen_pos();
        ui.dummy(room);
        let size = picture_size(room);
        if self.rendered.as_ref().is_none_or(|r| r.stage.size() != size) {
            if let Some(old) = self.rendered.take() {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
            let stage = render::Stage::new(gpu.device, size);
            match gpu.renderer.register_external_texture(stage.colour_view()) {
                Ok(id) => self.rendered = Some(Rendered { stage, id, drawn: None }),
                Err(e) => {
                    ui.text_colored(theme::WARN, format!("{} No picture: {e}", icon::ALERT));
                    return;
                }
            }
        }
        let tags: Vec<TagId> = draws.iter().map(|(t, _)| *t).collect();
        self.build(app, &tags);
        let rev = app.shown_tags().rev();
        let Some(r) = self.rendered.as_mut() else {
            return;
        };
        let mut refused: Option<String> = None;
        for t in &tags {
            let ready = match self.built.get(t) {
                Some(Ok(system)) => r.stage.prepare(gpu.device, gpu.queue, rev, system),
                Some(Err(e)) => Err(e.clone()),
                None => Ok(()),
            };
            if let Err(why) = ready {
                refused.get_or_insert(why);
            }
        }
        let camera = match framing {
            Framing::Orbit => render::orbit_camera(FROM[0], FROM[1], FROM[2], size),
            Framing::Strip { spacing } => render::strip_camera(LIVES, spacing, size),
        };
        // It is drawn again only when what it shows is another thing.
        let mut key: Vec<u32> = vec![rev as u32, (rev >> 32) as u32];
        key.extend(camera.position.iter().chain(&camera.forward).map(|f| f.to_bits()));
        for (t, births) in draws {
            key.extend([t.0, births.len() as u32]);
            key.extend(births.iter().take(64).flat_map(|b| [b.age.to_bits(), b.position[0].to_bits()]));
        }
        if r.drawn.as_ref() != Some(&key) {
            r.stage.draw(gpu.device, gpu.queue, &camera, BACKGROUND, draws);
            r.drawn = Some(key);
        }
        let corner = [x + room[0], y + room[1]];
        let all = dear_imgui_rs::DrawFlags::ROUND_ALL;
        ui.get_window_draw_list().add_image_rounded(r.id.texture_id(), [x, y], corner, [0.0, 0.0], [1.0, 1.0], [1.0; 4], theme::CONTAINER_R, all);
        match refused {
            Some(why) => ui.text_wrapped(why),
            None => ui.text_disabled("GPU particles · studio motion · unlit"),
        }
    }
}
