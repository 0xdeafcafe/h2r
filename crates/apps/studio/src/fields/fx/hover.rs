//! Passive tag card. Its own clock and selection leave the editor untouched.
use super::*;
use crate::ui::map_list::MapListUi;

impl FxUi {
    pub(crate) fn hover(
        &mut self,
        ui: &Ui,
        app: &App,
        tag: TagId,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
        width: f32,
    ) {
        let size = [width, width * 0.58];
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        let Some(read) = self.read(app, tag) else {
            return;
        };
        let (draws, framing) = match read {
            Err(why) => {
                ui.text_wrapped(why);
                return;
            }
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
                (draws, Framing::Orbit)
            }
            Ok(Read::Particle(p)) => {
                let n = 5;
                let spacing = strip_spacing(p);
                (
                    vec![(tag, render::strip(n, 1.0, spacing))],
                    Framing::Strip {
                        n,
                        spacing,
                        age: 0.0,
                    },
                )
            }
            Ok(Read::Decal(d)) => {
                let tint = look::tinted(
                    look::lerp3(d.colour_lower, d.colour_upper, 0.5),
                    d.opacity(0.0),
                );
                let bitmap = d.bitmap;
                let Some(tex) = thumb(app, gpu, pictures, self, bitmap) else {
                    ui.text_disabled("Decal bitmap unavailable");
                    return;
                };
                let c = Canvas {
                    origin: ui.cursor_screen_pos(),
                    size,
                };
                ui.dummy(size);
                let dl = ui.get_window_draw_list();
                dl.add_rect(c.origin, c.corner(), crate::theme::RULE_STRONG)
                    .rounding(crate::theme::container_r(0.0)).filled(true)
                    .build();
                let half = 0.46 * size[1] / size[0];
                dl.add_image(
                    tex,
                    c.at([0.5 - half, 0.04]),
                    c.at([0.5 + half, 0.96]),
                    [0., 0.],
                    [1., 1.],
                    tint,
                );
                ui.text_disabled("Decal · midpoint tint on grey");
                return;
            }
            _ => return,
        };
        render_picture(ui, app, gpu, self, &draws, framing, Some(size));
        if matches!(framing, Framing::Orbit) {
            self.time += ui.io().delta_time().clamp(0., 0.05);
            crate::perf::keep_drawing("effect preview");
        }
    }
}
