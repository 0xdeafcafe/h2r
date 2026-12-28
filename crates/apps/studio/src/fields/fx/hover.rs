//! A card's picture of an effect, a particle or a decal. Its own clock
//! leaves every screen as it was.
use crate::ui::kit::words;
use super::*;
use crate::app::fx::render::{Batch, Look};
use crate::theme::icon;
use crate::ui::kit::card::picture;
use crate::ui::kit::layout::{self, Area, Stick};
use crate::ui::kit::tokens::space;
use crate::ui::map_list::MapListUi;

/// Behind the particles (sRGB-encoded, as the picture).
const BACKGROUND: [f64; 3] = [0.07, 0.08, 0.1];
/// Where an effect is looked at from: its yaw and pitch, and how far.
const FROM: [f32; 2] = [0.6, 0.35];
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
        let Some(read) = self.read(app, tag) else {
            return;
        };
        match read {
            Err(why) => words::paragraph(ui, why, theme::TEXT, width),
            Ok(Read::Effect(e)) => {
                let e = e.clone();
                let dots = preview::effect(&e, self.time);
                let draws = render::births_by_particle(&e, &dots, self.time);
                if draws.is_empty() {
                    if let Some(start) = first_burst(&e) {
                        self.time = start;
                        crate::perf::keep_drawing("effect loop");
                    } else {
                        words::paragraph(ui, "No particle burst in the preview range.", theme::TEXT, width);
                    }
                    return;
                }
                self.picture(ui, app, gpu, &draws, Framing::Orbit, size);
                self.time += ui.io().delta_time().clamp(0., 0.05);
                crate::perf::keep_drawing("effect preview");
            }
            Ok(Read::Particle(p)) => {
                let spacing = strip_spacing(p);
                self.picture(ui, app, gpu, &[Batch { particle: tag, look: Look::ONE, births: render::strip(LIVES, 1.0, spacing) }], Framing::Strip { spacing }, size);
            }
            Ok(Read::Decal(d)) => {
                let rgb: [f32; 3] = std::array::from_fn(|i| {
                    let lo = d.colour_lower[i];
                    let colour = lo + (d.colour_upper[i] - lo) * 0.5;
                    if colour.is_finite() { colour.clamp(0.0, 1.0) } else { 0.0 }
                });
                let tint = [rgb[0], rgb[1], rgb[2], d.opacity(0.0)];
                let bitmap = d.bitmap;
                let Some(tex) = thumb(app, gpu, pictures, self, bitmap) else {
                    words::muted(ui, "Decal bitmap unavailable");
                    return;
                };
                layout::column_wide(ui, width, |column| {
                    column.gap(space::FIELD);
                    column.band(size[1], |area| {
                        let (a, b) = area.corners();
                        picture::frame(ui, [a, b], theme::RULE_STRONG, None);
                        let decal = area.stick(Stick::Centre, [0.92 * area.height(); 2]);
                        let (a, b) = decal.corners();
                        picture::part(ui, tex, [a, b], [[0.0; 2], [1.0; 2]], tint);
                    });
                    column.put(|_| words::muted(ui, "Decal · midpoint tint on grey"));
                });
            }
            _ => {}
        }
    }

    /// The particle picture, followed by its render status.
    fn picture(&mut self, ui: &Ui, app: &App, gpu: &mut Gpu<'_>, draws: &[Batch], framing: Framing, room: [f32; 2]) {
        layout::column_wide(ui, room[0], |column| {
            column.gap(space::FIELD);
            if let Some(result) = column.band(room[1], |area| self.draw_picture(ui, app, gpu, draws, framing, area)) {
                column.put(|width| match result {
                    Ok(Some(why)) => words::paragraph(ui, &why, theme::TEXT, width),
                    Ok(None) => words::muted(ui, "GPU particles · studio motion · unlit"),
                    Err(why) => words::paragraph(ui, &why, theme::WARN, width),
                });
            }
        });
    }

    fn draw_picture(
        &mut self, ui: &Ui, app: &App, gpu: &mut Gpu<'_>, draws: &[Batch], framing: Framing, area: Area,
    ) -> Result<Option<String>, String> {
        let size = picture_size(area.size());
        if self.rendered.as_ref().is_none_or(|r| r.stage.size() != size) {
            if let Some(old) = self.rendered.take() {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
            let stage = render::Stage::new(gpu.device, size);
            match gpu.renderer.register_external_texture(stage.colour_view()) {
                Ok(id) => self.rendered = Some(Rendered { stage, id, drawn: None }),
                Err(e) => return Err(format!("{} No picture: {e}", icon::ALERT)),
            }
        }
        let tags = render::particles(draws);
        self.build(app, &tags);
        let rev = app.shown_tags().rev();
        let Some(r) = self.rendered.as_mut() else {
            return Err("No picture".to_owned());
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
            Framing::Orbit => render::fit_camera(draws, [FROM[0], -FROM[1]], size, 0.6),
            Framing::Strip { spacing } => render::strip_camera(LIVES, spacing, size),
        };
        // It is drawn again only when what it shows is another thing.
        let grid = app.model_view.backdrop == crate::app::pose_background::Backdrop::Grid;
        let mut key: Vec<u32> = vec![rev as u32, (rev >> 32) as u32, u32::from(grid)];
        key.extend(camera.position.iter().chain(&camera.forward).map(|f| f.to_bits()));
        draws.iter().for_each(|b| b.key(&mut key));
        if r.drawn.as_ref() != Some(&key) {
            r.stage.draw_on(gpu.device, gpu.queue, &camera, BACKGROUND, draws, grid);
            r.drawn = Some(key);
        }
        let (a, b) = area.corners();
        picture::part(ui, r.id.texture_id(), [a, b], [[0.0; 2], [1.0; 2]], theme::IMAGE);
        Ok(refused)
    }
}
