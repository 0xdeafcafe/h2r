//! The Forge side panel and tool strip, drawn once over the final view.
//! The game owns list focus. Leave the world and its markers unobscured.
use super::{Arc, Fonts, Overlay, ViewSlot};
use frame_scene::{ClipRect, OverlayBlend, OverlayGlyph, OverlayMaterial, OverlayVertex};
use game_core::forge_view::{self, Monitor, Panel, PanelAction};

type Colour = [f32; 4];
const TEXT: Colour = [0.96, 0.99, 1., 1.];
const ICE: Colour = [0.68, 0.86, 1., 1.];
const SOFT: Colour = [0.59, 0.73, 0.93, 1.];
const EDGE: Colour = [0.45, 0.72, 1., 0.75];
const DIM: Colour = [0.52, 0.63, 0.77, 1.];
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

    fn glass(&mut self, x: f32, y: f32, h: f32) {
        // The upper-left and lower-right cuts frame the panel without
        // extending any hit target beyond its visible border.
        let deep = [0.008, 0.035, 0.105, 0.96];
        let blue = [0.023, 0.091, 0.216, 0.90];
        let cut = 10.;
        self.band([x, y, WIDTH, cut], cut, deep, blue);
        self.fill(x + WIDTH - cut, y, cut, cut, blue);
        self.band([x, y + cut, WIDTH, h - 2. * cut], 0., deep, blue);
        self.band([x, y + h - cut, WIDTH, cut], cut, deep, blue);
        self.fill(x, y + h - cut, cut, cut, deep);
        self.fill(x + cut, y, WIDTH - cut, 1., EDGE);
        self.fill(x, y + cut, 1., h - cut, EDGE);
        self.fill(x + WIDTH - 1., y, 1., h - cut, EDGE);
        self.fill(x, y + h - 1., WIDTH - cut, 1., EDGE);
        self.band([x, y, cut + 1., cut], cut, ICE, EDGE);
        self.band(
            [x + WIDTH - cut - 1., y + h - cut, cut + 1., cut],
            cut,
            EDGE,
            ICE,
        );
    }

    fn highlight(&mut self, x: f32, y: f32, enabled: bool) {
        let edge = if enabled { ICE } else { DIM };
        let w = WIDTH - 2. * Panel::INSET;
        let x = x + Panel::INSET;
        let tint = if enabled {
            [0.12, 0.37, 0.73, 1.]
        } else {
            [0.13, 0.2, 0.32, 1.]
        };
        self.band([x, y + 1., w, ROW - 2.], 0., tint, [0.08, 0.20, 0.43, 0.78]);
        self.fill(x, y + 1., w, 1., edge);
        self.fill(x, y + ROW - 2., w, 1., EDGE);
        self.band([x + 6., y + 10., 11., 7.], -7., edge, edge);
        self.band([x + 6., y + 17., 11., 7.], 7., edge, edge);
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

    fn fits(&self, text: &str, room: f32, height: f32) -> bool {
        self.fonts
            .layout(FONT, text)
            .is_some_and(|(l, h)| l.width as f32 * height <= room * h as f32)
    }

    /// Avoid shrinking a long row to an illegible size. Selected rows can
    /// use the help area for the full name.
    fn fitted(&self, text: &str, room: f32, min_height: f32) -> String {
        if self.fits(text, room, min_height) {
            return text.into();
        }
        let mut out = String::new();
        for ch in text.chars() {
            out.push(ch);
            if !self.fits(&format!("{out}..."), room, min_height) {
                out.pop();
                break;
            }
        }
        format!("{}...", out.trim_end())
    }

    fn help(&mut self, text: &str, x: f32, y: f32) {
        let room = WIDTH - 36.;
        let mut lines: Vec<String> = Vec::new();
        for para in text.lines() {
            let mut line = String::new();
            for word in para.split_whitespace() {
                if !line.is_empty() && !self.fits(&format!("{line} {word}"), room, 18.) {
                    lines.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        if lines.len() > 3 {
            let rest = lines.split_off(2).join(" ");
            lines.push(self.fitted(&rest, room, 18.));
        }
        for (i, line) in lines.iter().enumerate() {
            let line = self.fitted(line, room, 17.);
            self.text(&line, [x, y + 19. * i as f32], room, 18., SOFT, false);
        }
    }

    fn key(&mut self, x: f32, y: f32, w: f32, key: &str) {
        self.band(
            [x, y, w, 22.],
            0.,
            [0.14, 0.28, 0.49, 1.],
            [0.085, 0.18, 0.35, 1.],
        );
        self.fill(x, y + 21., w, 1., EDGE);
        let natural = self
            .fonts
            .layout(FONT, key)
            .map_or(0., |(l, h)| l.width as f32 * 17. / h.max(1) as f32);
        let offset = (w - natural.min(w - 6.)) / 2.;
        self.text(key, [x + offset, y + 2.], w - 6., 17., TEXT, false);
    }

    fn panel(&mut self, p: &Panel, keyboard: bool) {
        let x = self.overlay.size[0] as f32 - MARGIN - WIDTH;
        let y = Panel::TOP;
        let left = x + 18.;
        let right = x + WIDTH - 18.;
        let base = y + Panel::HEADER;
        let end = p.rows_end();
        let footer = p.footer();
        self.glass(x, y, footer + Panel::FOOTER - y);
        self.band(
            [x + 2., y + 11., WIDTH - 4., Panel::HEADER - 17.],
            0.,
            [0.09, 0.26, 0.52, 0.65],
            [0.06, 0.16, 0.35, 0.08],
        );
        self.fill(x + 2., base - 6., WIDTH - 4., 1., EDGE);
        let title = p.tab.map_or(p.title.as_str(), |(name, ..)| name);
        let section = if p.tab.is_some() {
            "FORGE MENU"
        } else if p.current.is_some() {
            "SELECT VALUE"
        } else {
            "FORGE"
        };
        self.text(section, [left, y + 10.], 121., 16., ICE, false);
        self.text(
            &format!("{} / {}", (p.focus + 1).min(p.total), p.total),
            [right, y + 10.],
            94.,
            17.,
            ICE,
            true,
        );
        if let Some((_, current, count)) = p.tab {
            for i in 0..count {
                let focus = i == current;
                self.fill(
                    x + WIDTH * 0.5 - 8. * count as f32 + 16. * i as f32,
                    y + 17.,
                    12.,
                    if focus { 4. } else { 2. },
                    if focus { TEXT } else { EDGE },
                );
            }
        }
        let title = self.fitted(&title.to_uppercase(), right - left, 21.);
        self.text(&title, [left, y + 27.], right - left, 28., TEXT, false);
        let mut help = p.help.clone();
        for (i, r) in p.rows.iter().enumerate() {
            let top = base + ROW * i as f32;
            let index = p.start + i;
            let selected = index == p.focus;
            let current = p.current == Some(index);
            if selected {
                self.highlight(x, top, r.enabled);
            }
            let colour = if selected {
                TEXT
            } else if r.enabled || r.value.is_some() {
                ICE
            } else {
                DIM
            };
            let label = if r.opens {
                r.label.trim_end_matches("...")
            } else {
                &r.label
            };
            let mut row_right = right;
            if current {
                self.text("Current", [right, top + 8.], 70., 17., ICE, true);
                row_right -= 73.;
            } else if r.opens && r.value.is_none() {
                self.band([right - 8., top + 11., 8., 6.], -6., colour, colour);
                self.band([right - 8., top + 17., 8., 6.], 6., colour, colour);
                row_right -= 18.;
            }
            if let Some(v) = r.value.as_deref().filter(|v| !v.is_empty()) {
                let room = (row_right - left) * 0.47;
                let value = self.fitted(v, room, 17.);
                row_right -= self.text(
                    &value,
                    [row_right, top + 6.],
                    room,
                    21.,
                    if selected { TEXT } else { SOFT },
                    true,
                ) + 14.;
                if selected && value != v {
                    help = format!("{label}   {v}");
                }
            }
            let row_left = x + 31.;
            let room = row_right - row_left;
            let short = self.fitted(label, room, 18.);
            if selected && short != label {
                help = label.into();
            }
            self.text(&short, [row_left, top + 6.], room, 21., colour, false);
        }
        if p.total > p.rows.len() {
            let track = end - base;
            let thumb = (track * p.rows.len() as f32 / p.total as f32).max(10.);
            let offset = (track - thumb) * p.start as f32 / (p.total - p.rows.len()) as f32;
            self.fill(x + WIDTH - 5., base, 2., track, EDGE);
            self.fill(x + WIDTH - 5., base + offset, 2., thumb, TEXT);
        }
        if p.has_help() {
            self.fill(left, end + 2., right - left, 1., [0.35, 0.61, 0.92, 0.35]);
            self.help(&help, left, end + 9.);
        }
        self.fill(x + 2., footer, WIDTH - 4., 1., EDGE);
        for (action, [l, t, r, _]) in p.commands() {
            let (button, label) = match action {
                PanelAction::Select => (
                    if keyboard { "Enter" } else { "A" },
                    if p.selected().is_some_and(|r| r.opens) {
                        "Open"
                    } else {
                        "Select"
                    },
                ),
                PanelAction::Back => (if keyboard { "Esc" } else { "B" }, "Back"),
                PanelAction::Left => (if keyboard || p.nudge { "Left" } else { "LB" }, ""),
                PanelAction::Right => (if keyboard || p.nudge { "Right" } else { "RB" }, ""),
            };
            let w = if label.is_empty() {
                r - l
            } else if keyboard {
                45.
            } else {
                24.
            };
            self.key(x + l, t + 6., w, button);
            if !label.is_empty() {
                self.text(
                    label,
                    [x + l + w + 6., t + 8.],
                    r - l - w - 6.,
                    18.,
                    ICE,
                    false,
                );
            }
        }
    }

    fn monitor(&mut self, m: &Monitor) {
        let width = self.overlay.size[0] as f32;
        let x = width - WIDTH - MARGIN;
        let left = x + 14.;
        let right = x + WIDTH - 14.;
        let height = if m.detail.is_some() { 124. } else { 103. };
        let top = 720. - MARGIN - height;
        self.glass(x, top, height);
        let title = if m.target.is_empty() {
            m.tool
        } else {
            &m.target
        };
        let title = self.fitted(title, 202., 18.);
        self.text(&title, [left, top + 9.], 202., 22., TEXT, false);
        let meter = if m.used >= m.limit { GOLD } else { ICE };
        self.text(
            &format!("{} / {}", m.used, m.limit),
            [right, top + 9.],
            96.,
            17.,
            meter,
            true,
        );
        self.fill(right - 90., top + 30., 90., 2., [0.22, 0.36, 0.57, 1.]);
        if m.used > 0 {
            let n = m.used as f32 / m.limit.max(1) as f32;
            self.fill(right - 90., top + 30., (90. * n).clamp(2., 90.), 2., meter);
        }
        if let Some(detail) = &m.detail {
            let line = self.fitted(detail, right - left, 16.);
            self.text(&line, [left, top + 35.], right - left, 18., SOFT, false);
        }
        let y = top + height - 63.;
        let grid = if m.grid == 0. {
            "Free".into()
        } else {
            format!("Grid {}", m.grid)
        };
        let angle = if m.angle == 0. {
            "Free turn".into()
        } else {
            format!("{} deg", m.angle)
        };
        let axes = if m.local { "Local" } else { "World" };
        let fine = if m.fine { "    Fine" } else { "" };
        self.text(
            &format!("{grid}    {angle}    {axes}{fine}"),
            [left, y],
            226.,
            18.,
            ICE,
            false,
        );
        if m.dirty {
            self.text("Unsaved", [right, y], 76., 17., GOLD, true);
        }
        self.fill(left, y + 24., right - left, 1., EDGE);
        let cell = (right - left) / m.actions.len().max(1) as f32;
        for (i, (button, label)) in m.actions.iter().enumerate() {
            let button = button.strip_prefix("D-pad ").unwrap_or(button);
            let w = (button.chars().count() as f32 * 8. + 10.).clamp(22., 48.);
            let start = left + cell * i as f32;
            self.key(start, y + 31., w, button);
            self.text(
                label,
                [start + w + 5., y + 33.],
                cell - w - 7.,
                17.,
                TEXT,
                false,
            );
        }
        let cx = width * 0.5;
        let c = if m.target.is_empty() { ICE } else { TEXT };
        for offset in [-11., 5.] {
            self.fill(cx + offset, 359., 6., 2., c);
            self.fill(cx - 1., 360. + offset, 2., 6., c);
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
