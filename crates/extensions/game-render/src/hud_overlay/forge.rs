//! The Forge side panel and tool strip, drawn once over the final view.
//! The game owns list focus. Leave the world and its markers unobscured.
use super::{Arc, Fonts, Overlay, ViewSlot};
use frame_scene::{ClipRect, OverlayBlend, OverlayGlyph, OverlayMaterial, OverlayVertex};
use game_core::forge_view::{self, Monitor, Panel};

type Colour = [f32; 4];
const TEXT: Colour = [0.96, 0.99, 1., 1.];
const ICE: Colour = [0.68, 0.86, 1., 1.];
const SOFT: Colour = [0.59, 0.73, 0.93, 1.];
const EDGE: Colour = [0.45, 0.72, 1., 0.75];
const DIM: Colour = [0.34, 0.49, 0.69, 1.];
const GOLD: Colour = [1., 0.77, 0.34, 1.];
const FONT: i16 = 1;
const WIDTH: f32 = Panel::WIDTH;
const ROW: f32 = Panel::ROW;
const MARGIN: f32 = Panel::MARGIN;

pub(crate) fn covers_menu() -> bool {
    forge_view::panel().is_some() && super::fonts().is_some()
}

struct Canvas<'a> {
    fonts: &'a Fonts,
    overlay: Overlay,
    clip: ClipRect,
}

impl Canvas<'_> {
    fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, colour: Colour) {
        if width > 0. && height > 0. {
            let _ = self.overlay.push_fill(
                self.clip,
                [x, y, x + width, y + height],
                colour,
                OverlayBlend::ALPHA,
            );
        }
    }

    // Tinted glass and the diagonal cuts use the same untextured material
    // as a fill. Interpolate across the quad instead of stacking strips.
    fn band(&mut self, [x, y, w, h]: [f32; 4], cut: f32, left: Colour, right: Colour) {
        let corner = |x, y, color| OverlayVertex {
            position: [x, y],
            uv: [0.; 2],
            color,
        };
        let _ = self.overlay.push_quad(
            OverlayMaterial::fill(OverlayBlend::ALPHA),
            self.clip,
            [
                corner(x + cut.max(0.), y, left),
                corner(x + w + cut.min(0.), y, right),
                corner(x + w - cut.max(0.), y + h, right),
                corner(x - cut.min(0.), y + h, left),
            ],
        );
    }

    fn glass(&mut self, x: f32, y: f32, h: f32, accent: Colour) {
        let navy = [0.015, 0.052, 0.16, 0.94];
        let blue = [0.035, 0.12, 0.28, 0.86];
        let bevel = 9.;
        self.band([x, y, WIDTH, bevel], bevel, navy, blue);
        self.band([x, y + bevel, WIDTH - bevel, h - bevel], 0., navy, blue);
        self.fill(x + bevel, y, WIDTH - bevel, 1., accent);
        self.fill(x, y + h - 1., WIDTH - bevel, 1., EDGE);
        self.fill(x, y + bevel, 1., h - bevel, EDGE);
        self.fill(x + WIDTH - bevel, y + bevel, 1., h - bevel, EDGE);
        self.band([x, y, bevel + 1., bevel], bevel, accent, EDGE);
        self.band([x + WIDTH - bevel, y, bevel + 1., bevel], bevel, EDGE, EDGE);
    }

    fn highlight(&mut self, x: f32, y: f32, enabled: bool) {
        let edge = if enabled { ICE } else { GOLD };
        let w = WIDTH - 18.;
        self.band(
            [x + 4., y, w, ROW - 1.],
            0.,
            [0.16, 0.44, 0.8, 0.97],
            [0.1, 0.26, 0.56, 0.64],
        );
        self.fill(x + 4., y, w, 1., edge);
        self.fill(x + 4., y + ROW - 2., w, 1., EDGE);
        // The arrow and both rules stay visible over a bright sky.
        self.band([x + 9., y + 9., 10., 6.], -6., edge, edge);
        self.band([x + 9., y + 15., 10., 6.], 6., edge, edge);
    }

    fn text(
        &mut self,
        text: &str,
        [x, y]: [f32; 2],
        room: f32,
        height: f32,
        colour: Colour,
        right: bool,
    ) -> f32 {
        let Some((laid, line)) = self.fonts.layout(FONT, text) else {
            return 0.;
        };
        let scale = (height / line.max(1) as f32).min(room / laid.width.max(1) as f32);
        let width = laid.width as f32 * scale;
        let x = if right { x - width } else { x };
        let y = y + (height - line as f32 * scale) / 2.;
        let glyphs: Vec<_> = laid
            .glyphs
            .iter()
            .filter(|g| g.width != 0 && g.height != 0)
            .map(|g| OverlayGlyph {
                index: g.index,
                rect: [
                    x + g.x as f32 * scale,
                    y + g.y as f32 * scale,
                    x + (g.x + i64::from(g.width)) as f32 * scale,
                    y + (g.y + i64::from(g.height)) as f32 * scale,
                ],
            })
            .collect();
        if !glyphs.is_empty() {
            let _ = self.overlay.push_text_run(
                OverlayMaterial::text(FONT as u16),
                self.clip,
                colour,
                &glyphs,
            );
        }
        width
    }

    fn lines(&self, text: &str) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty()
                && self
                    .fonts
                    .layout(FONT, &next)
                    .is_some_and(|(l, h)| l.width as f32 * 17. > (WIDTH - 39.) * h as f32)
            {
                lines.push(line);
                line = word.to_owned();
            } else {
                line = next;
            }
        }
        if !line.is_empty() {
            lines.push(line)
        }
        lines
    }

    fn panel(&mut self, p: &Panel, keyboard: bool) {
        let x = self.overlay.size[0] as f32 - MARGIN - WIDTH;
        let y = Panel::TOP;
        let left = x + 16.;
        let right = x + WIDTH - 23.;
        let help = self.lines(&p.help);
        let base = y + Panel::HEADER;
        let end = base + ROW * p.rows.len() as f32;
        let footer = end
            + if help.is_empty() {
                4.
            } else {
                16. + 18. * help.len() as f32
            };
        self.glass(x, y, footer + 34. - y, ICE);
        self.band(
            [x + 2., y + 10., WIDTH - 13., Panel::HEADER - 16.],
            0.,
            [0.13, 0.32, 0.64, 0.55],
            [0.07, 0.19, 0.46, 0.08],
        );
        self.fill(x + 2., base - 6., WIDTH - 13., 1., EDGE);
        let mut label = "F O R G E";
        let mut title = p.title.as_str();
        if let Some((tab, current, count)) = p.tab {
            title = tab;
            label = "F O R G E   M E N U";
            for i in 0..count {
                self.fill(
                    left + 124. + i as f32 * 12.,
                    y + 16.,
                    9.,
                    3.,
                    if i == current { ICE } else { EDGE },
                );
            }
        }
        self.text(label, [left, y + 8.], 120., 15., ICE, false);
        self.text(
            &format!("{:02}   /   {:02}", (p.focus + 1).min(p.total), p.total),
            [right, y + 8.],
            80.,
            16.,
            SOFT,
            true,
        );
        self.text(
            &title.to_uppercase(),
            [left, y + 24.],
            WIDTH - 39.,
            26.,
            TEXT,
            false,
        );
        let mut selectable = false;
        for (i, r) in p.rows.iter().enumerate() {
            let top = base + ROW * i as f32;
            let selected = p.start + i == p.focus;
            let colour = if selected {
                selectable = r.enabled;
                self.highlight(x, top, r.enabled);
                if r.enabled { TEXT } else { GOLD }
            } else if r.enabled {
                ICE
            } else {
                DIM
            };
            let row_left = left + 9.;
            let room = right - row_left;
            let extra = r.value.as_deref().map_or(0., |value| {
                self.text(value, [right, top + 5.], room * 0.47, 20., colour, true) + 12.
            });
            self.text(
                &r.label,
                [row_left, top + 5.],
                room - extra,
                20.,
                colour,
                false,
            );
        }
        if p.total > p.rows.len() {
            let track = end - base;
            let thumb = (track * p.rows.len() as f32 / p.total as f32).max(10.);
            let offset = (track - thumb) * p.start as f32 / (p.total - p.rows.len()) as f32;
            self.fill(x + WIDTH - 13., base, 2., track, EDGE);
            self.fill(x + WIDTH - 13., base + offset, 2., thumb, ICE);
        }
        for (i, line) in help.iter().enumerate() {
            self.text(
                line,
                [left, end + 8. + 18. * i as f32],
                WIDTH - 39.,
                17.,
                SOFT,
                false,
            );
        }
        self.fill(left, footer, WIDTH - 39., 1., EDGE);
        let legend = match (keyboard, selectable) {
            (true, true) => "Enter   Select       Esc   Back",
            (false, true) => "A   Select       B   Back",
            (true, false) => "Esc   Back",
            (false, false) => "B   Back",
        };
        self.text(legend, [left, footer + 8.], 190., 17., TEXT, false);
        if p.tab.is_some() {
            self.text(
                if keyboard { "Left / Right" } else { "LB / RB" },
                [right, footer + 8.],
                83.,
                17.,
                ICE,
                true,
            );
        }
    }

    fn monitor(&mut self, m: &Monitor) {
        let width = self.overlay.size[0] as f32;
        let x = width - WIDTH - MARGIN;
        let right = width - MARGIN - 21.;
        let top = 606.;
        self.glass(x, top, 80., if m.dirty { GOLD } else { ICE });
        let title = if m.target.is_empty() {
            m.tool
        } else {
            &m.target
        };
        self.text(title, [x + 14., top + 6.], 195., 21., TEXT, false);
        self.text(
            &format!("{} / {}", m.used, m.limit),
            [right, top + 7.],
            82.,
            18.,
            if m.used >= m.limit { GOLD } else { SOFT },
            true,
        );
        let grid = if m.grid == 0. {
            "Free".into()
        } else {
            format!("Grid {}", m.grid)
        };
        let axes = if m.local { "Local" } else { "World" };
        let fine = if m.fine { "     FINE" } else { "" };
        self.text(
            &format!("{grid}     {} deg     {axes}{fine}", m.angle),
            [x + 14., top + 29.],
            WIDTH - 35.,
            17.,
            ICE,
            false,
        );
        self.fill(x + 14., top + 51., WIDTH - 35., 1., EDGE);
        self.text(
            &m.action,
            [x + 14., top + 56.],
            WIDTH - 35.,
            17.,
            TEXT,
            false,
        );
        let cx = width * 0.5;
        let c = if m.target.is_empty() { TEXT } else { ICE };
        for offset in [-10., 5.] {
            self.fill(cx + offset, 359., 5., 2., c);
            self.fill(cx - 1., 360. + offset, 2., 5., c);
        }
    }
}

/// Reuse the shaped glyphs and geometry as long as the visible content
/// stays the same. Navigation changes this key on the very next frame.
#[derive(PartialEq)]
struct View {
    panel: Option<Arc<Panel>>,
    hud: Option<Arc<Monitor>>,
    size: [u32; 2],
    keyboard: bool,
}

impl View {
    fn layout(self, fonts: &Fonts) -> Arc<Overlay> {
        static LAST: std::sync::Mutex<Option<(View, Arc<Overlay>)>> = std::sync::Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((old, picture)) = &*last
            && *old == self
        {
            return picture.clone();
        }
        let mut c = Canvas {
            fonts,
            overlay: Overlay::new(self.size),
            clip: ClipRect::full(self.size),
        };
        if let Some(p) = &self.panel {
            c.panel(p, self.keyboard);
        } else if let Some(h) = &self.hud {
            c.monitor(h);
        }
        c.overlay.set_slot(ViewSlot::Ui);
        let picture = Arc::new(c.overlay);
        *last = Some((self, picture.clone()));
        picture
    }
}

pub(crate) fn draw() {
    let panel = forge_view::panel();
    let hud = forge_view::monitor_hud();
    if panel.is_none() && hud.is_none() {
        return;
    }
    let Some(fonts) = super::fonts() else { return };
    let output = crate::render_aspect::layout_output();
    let keyboard = panel.is_some() && crate::icons::keyboard_select_word_now().is_some();
    let picture = View {
        panel,
        hud,
        size: Panel::canvas(output),
        keyboard,
    }
    .layout(&fonts);
    let assets = super::SLOT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .assets
        .clone();
    let (scale, side) = super::atlas_for(output);
    {
        let mut a = assets.lock().unwrap_or_else(|e| e.into_inner());
        super::fit_glyph_pages(&mut a, scale, side);
        if let Err(why) = super::fill_glyphs(&mut a.glyphs, &picture, &fonts, scale) {
            render_bridge::gap::once(format_args!("Forge overlay glyph missing: {why:?}"));
        }
    }
    let (colour, depth) = native_render::frame_graph::FRAME_TARGETS;
    native_render::frame_builder().push(native_render::FrameOp::Bind { colour, depth });
    native_render::frame_builder().push(super::screen_stage(picture, assets));
}
