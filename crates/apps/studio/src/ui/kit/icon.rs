//! Ick's SVG drawings, rasterised at the sizes the current framebuffer uses.

use std::cell::RefCell;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use resvg::{tiny_skia, usvg};

pub(crate) use super::icon_art::Icon;
use crate::app::map_pack::Picture;
use crate::theme::{self, Paint};
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

pub(crate) const VIEW: f32 = 16.0;
const SIDES: [f32; 6] = [10.0, 12.0, 14.0, VIEW, 20.0, 24.0];
const WIDTH: u32 = 1024;
const GUTTER: u32 = 1;
const DISABLED_ALPHA: f32 = 0.35;

thread_local! {
    static SHEETS: RefCell<[Option<Sheet>; 2]> = const { RefCell::new([None, None]) };
}

/// The developer has changed one of the source inks.
#[cfg(debug_assertions)]
#[allow(dead_code)]
pub(crate) fn invalidate() {
    SHEETS.with_borrow_mut(|sheets| *sheets = [None, None]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ink {
    Colour,
    Grey,
    Command,
}

/// One physical size, with a transparent texel on each side of each image.
#[derive(Clone, Copy)]
struct Band {
    pixels: [u32; 2],
    top: u32,
    across: u32,
    ink: Ink,
}

impl Band {
    fn at(self, n: u32) -> [u32; 2] {
        let [w, h] = self.pixels.map(|side| side + 2 * GUTTER);
        [
            n % self.across * w + GUTTER,
            self.top + n / self.across * h + GUTTER,
        ]
    }
}

struct Sheet {
    scale: [f32; 2],
    bands: Vec<Band>,
    picture: Arc<Picture>,
    texture: Option<TextureId>,
}

fn texels(side: f32, scale: [f32; 2]) -> [u32; 2] {
    scale.map(|s| (side * s).round().max(1.0) as u32)
}

fn bands(scale: [f32; 2], limit: u32) -> Option<(Vec<Band>, [u32; 2])> {
    let count = Icon::ALL.len() as u32;
    let (mut width, mut top) = (0_u32, 0_u32);
    let mut bands = Vec::new();
    let mut sizes = SIDES.map(|side| texels(side, scale)).to_vec();
    // Keep detail for previews and graph zoom at low framebuffer scales.
    sizes.push(sizes.last()?.map(|px| px.max(48)));
    sizes.dedup();
    // Give the larger framebuffers room across as well as down the texture.
    let preferred_width = sizes.last()?[0]
        .saturating_add(2 * GUTTER)
        .saturating_mul(40)
        .max(WIDTH)
        .min(limit);
    let small = |ink| [14.0, VIEW].map(move |side| (texels(side, scale), ink));
    for (pixels, ink) in sizes
        .into_iter()
        .map(|pixels| (pixels, Ink::Colour))
        .chain(small(Ink::Grey))
        .chain(small(Ink::Command))
    {
        let [w, h] = pixels.map(|side| side.saturating_add(2 * GUTTER));
        if w > limit || h > limit {
            return None;
        }
        let across = (preferred_width / w).clamp(1, count);
        let height = count.div_ceil(across).checked_mul(h)?;
        let bottom = top.checked_add(height)?;
        if bottom > limit {
            return None;
        }
        bands.push(Band {
            pixels,
            top,
            across,
            ink,
        });
        width = width.max(w * across);
        top = bottom;
    }
    Some((bands, [width, top]))
}

/// The reference's square SVG view box, independent of the output size.
fn svg(icon: Icon, ink: Ink) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16' viewBox='0 0 16 16'>{}</svg>",
        match ink {
            Ink::Command => theme::command_icon_art(icon.art()),
            _ => theme::icon_art(icon.art(), ink == Ink::Grey),
        }
    )
}

fn grey(r: u8, g: u8, b: u8) -> u8 {
    // CSS grayscale(1) operates on the composited SVG's sRGB channels.
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)).round() as u8
}

impl Sheet {
    fn rasterise(scale: [f32; 2], limit: u32) -> Option<Self> {
        let (bands, [width, height]) = bands(scale, limit)?;
        let mut rgba = vec![0; width as usize * height as usize * 4];
        let options = usvg::Options::default();
        let trees = |ink| Icon::ALL
            .iter()
            .map(|&icon| usvg::Tree::from_str(&svg(icon, ink), &options))
            .collect::<Result<Vec<_>, _>>().ok();
        // The small secondary bands carry grey tools in dark mode and
        // reversed icons for the blue surfaces in light mode.
        let normal = trees(Ink::Colour)?;
        let commands = trees(Ink::Command)?;
        let reversed = if theme::is_light() { Some(trees(Ink::Grey)?) } else { None };
        for &band in &bands {
            let [w, h] = band.pixels;
            let mut cell = tiny_skia::Pixmap::new(w, h)?;
            let transform = tiny_skia::Transform::from_scale(w as f32 / VIEW, h as f32 / VIEW);
            let trees = match band.ink {
                Ink::Grey => reversed.as_ref().unwrap_or(&normal),
                Ink::Command => &commands,
                Ink::Colour => &normal,
            };
            for (n, tree) in trees.iter().enumerate() {
                // Clip each drawing to its own SVG viewport.
                cell.fill(tiny_skia::Color::TRANSPARENT);
                resvg::render(tree, transform, &mut cell.as_mut());
                let [x, y] = band.at(n as u32);
                for (line, row) in cell.pixels().chunks_exact(w as usize).enumerate() {
                    let start = ((y as usize + line) * width as usize + x as usize) * 4;
                    for (dst, p) in rgba[start..start + w as usize * 4]
                        .chunks_exact_mut(4)
                        .zip(row)
                    {
                        let c = p.demultiply();
                        let [r, g, b] = [c.red(), c.green(), c.blue()];
                        let rgb = if band.ink == Ink::Grey && reversed.is_none() {
                            [grey(r, g, b); 3]
                        } else {
                            [r, g, b]
                        };
                        dst.copy_from_slice(&[rgb[0], rgb[1], rgb[2], c.alpha()]);
                    }
                }
            }
        }
        Some(Self {
            scale,
            bands,
            picture: Arc::new(Picture {
                width,
                height,
                rgba,
            }),
            texture: None,
        })
    }

    fn band(&self, pixels: [u32; 2], ink: Ink) -> Band {
        let mut bands = self.bands.iter().copied().filter(|band| band.ink == ink);
        let largest = bands.next_back().expect("each ink has an atlas band");
        bands
            .find(|band| band.pixels[0] >= pixels[0] && band.pixels[1] >= pixels[1])
            .unwrap_or(largest)
    }
}

/// Upload the atlas for the current framebuffer. The picture cache replaces
/// the old texture when the framebuffer scale changes.
pub(crate) fn upload(gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    // SAFETY: Studio calls this within the ImGui frame on its UI thread.
    let [x, y] = unsafe {
        let scale = (*dear_imgui_rs::sys::igGetIO_Nil()).DisplayFramebufferScale;
        [scale.x, scale.y]
    };
    let scale = [x, y].map(|s| if s.is_finite() && s > 0.0 { s } else { 1.0 });
    SHEETS.with_borrow_mut(|sheets| {
        let light = theme::is_light();
        let sheet = &mut sheets[usize::from(light)];
        if sheet.as_ref().is_none_or(|sheet| sheet.scale != scale) {
            *sheet = Sheet::rasterise(scale, gpu.device.limits().max_texture_dimension_2d);
        }
        if let Some(sheet) = sheet {
            sheet.texture = pictures.picture(gpu, if light { "kit:icons-light" } else { "kit:icons" }, &sheet.picture);
        }
    });
}

/// The sheet itself, as a picture.
pub(super) fn shown() -> Option<super::card::Shown> {
    SHEETS.with_borrow(|sheets| {
        let sheet = sheets[usize::from(theme::is_light())].as_ref()?;
        Some((sheet.texture?, [sheet.picture.width, sheet.picture.height]))
    })
}

/// A square picture of the product's own (its mark) with its top left at
/// `at`, `side` points wide.
pub(crate) fn mark(ui: &Ui, picture: TextureId, at: [f32; 2], side: f32) {
    part(ui, picture, at, [at[0] + side, at[1] + side], [0.0; 2], [1.0; 2]);
}

/// `picture`, `[pw, ph]` of its own pixels, in the middle of `[w, h]` at
/// the cursor: as big as it fits, up to twice its own size.
pub(crate) fn fitted(ui: &Ui, picture: TextureId, [pw, ph]: [f32; 2], [w, h]: [f32; 2]) {
    super::card::picture::fitted(ui, picture, [pw, ph], [ui.cursor_screen_pos(), [w, h]], 2.0, crate::theme::IMAGE);
}

/// The part of `picture` from `from` to `to`, each a share of it, over
/// `a`..`b`.
pub(crate) fn part(
    ui: &Ui,
    picture: TextureId,
    a: [f32; 2],
    b: [f32; 2],
    from: [f32; 2],
    to: [f32; 2],
) {
    super::card::picture::part(ui, picture, [a, b], [from, to], crate::theme::IMAGE);
}

/// Snap the top left and the extent to the framebuffer's pixel grid.
fn snapped(
    at: [f32; 2],
    origin: [f32; 2],
    scale: [f32; 2],
    pixels: [u32; 2],
) -> ([f32; 2], [f32; 2]) {
    let start = [0, 1].map(|axis| ((at[axis] - origin[axis]) * scale[axis]).round());
    let a = [0, 1].map(|axis| origin[axis] + start[axis] / scale[axis]);
    let b = [0, 1].map(|axis| origin[axis] + (start[axis] + pixels[axis] as f32) / scale[axis]);
    (a, b)
}

fn paint(ui: &Ui, dl: &Paint, icon: Icon, at: [f32; 2], side: f32, opacity: f32, ink: Ink) {
    if !side.is_finite() || side <= 0.0 || opacity <= 0.0 {
        return;
    }
    SHEETS.with_borrow(|sheets| {
        let Some(sheet) = &sheets[usize::from(theme::is_light())] else { return };
        let Some(texture) = sheet.texture else { return };
        let pixels = texels(side, sheet.scale);
        let band = sheet.band(pixels, ink);
        let [x, y] = band.at(icon as u32);
        let [w, h] = band.pixels;
        let [full_w, full_h] = [sheet.picture.width as f32, sheet.picture.height as f32];
        let uv0 = [x as f32 / full_w, y as f32 / full_h];
        let uv1 = [(x + w) as f32 / full_w, (y + h) as f32 / full_h];
        let (a, b) = snapped(at, ui.main_viewport().pos(), sheet.scale, pixels);
        dl.image(texture, a, b, uv0, uv1, theme::white(opacity));
    });
}

/// The drawing for a tool that has one in Ick's art.
pub(crate) fn tool(glyph: theme::tool_glyph::ToolGlyph) -> Option<Icon> {
    glyph
        .design_name()
        .map(|name| Icon::named(name).expect("the tool's design has SVG art"))
}

/// The drawing for a tag class, with the kit's label for unknown classes.
pub(crate) fn tag(group: map::FourCC) -> Icon {
    Icon::named(theme::type_glyph::tag_design(group)).expect("the tag's design has SVG art")
}

/// Push the icons-only face at `size` points. Before the atlas is loaded,
/// the token scales the current font.
pub(crate) fn font_size(ui: &Ui, size: f32) -> dear_imgui_rs::FontStackToken<'_> {
    ui.push_font_with_size(theme::ICON_FONT.get(), size)
}

/// Draw on a caller's draw list. Alpha is multiplied by the style alpha.
/// The source SVG supplies all RGB values.
pub(crate) fn draw_on(ui: &Ui, dl: &Paint, icon: Icon, at: [f32; 2], side: f32, alpha: f32) {
    let opacity = theme::value_ink(theme::white(alpha))[3];
    paint(ui, dl, icon, at, side, opacity, Ink::Colour);
}

/// Draw the icon with its top left at the given point.
pub(crate) fn draw_at(ui: &Ui, icon: Icon, at: [f32; 2], side: f32, alpha: f32) {
    draw_on(ui, &theme::paint(), icon, at, side, alpha);
}

/// Keep cut-outs distinct when a row, tool or tab carries white text.
pub(super) fn on_face(ui: &Ui, icon: Icon, at: [f32; 2], side: f32, alpha: f32, blue: bool) {
    let opacity = theme::value_ink(theme::white(alpha))[3];
    paint(ui, &theme::paint(), icon, at, side, opacity, if blue && theme::is_light() { Ink::Grey } else { Ink::Colour });
}

/// Draw the 16 pt SVG. A disabled tool uses the CSS grayscale and 35% opacity.
pub(crate) fn draw_tool(ui: &Ui, dl: &Paint, icon: Icon, at: [f32; 2], disabled: bool) {
    draw_tool_at(ui, dl, icon, at, VIEW, disabled);
}

pub(super) fn draw_tool_at(ui: &Ui, dl: &Paint, icon: Icon, at: [f32; 2], side: f32, disabled: bool) {
    if disabled {
        paint(ui, dl, icon, at, side, if theme::is_light() { 0.72 } else { DISABLED_ALPHA }, if theme::is_light() { Ink::Colour } else { Ink::Grey });
    } else {
        draw_on(ui, dl, icon, at, side, 1.0);
    }
}

pub(super) fn pane_tool(ui: &Ui, dl: &Paint, icon: Icon, at: [f32; 2], side: f32, disabled: bool) {
    paint(ui, dl, icon, at, side, if disabled { 0.55 } else { 1.0 }, Ink::Command);
}

/// Draw an icon at its own 16 pt size.
pub(crate) fn draw(ui: &Ui, icon: Icon, at: [f32; 2]) {
    draw_at(ui, icon, at, VIEW, 1.0);
}

/// A stroked chevron: an open line of three points, 1.5 thick, `size`
/// across, centred on `centre` (snapped to half points). It is every
/// mark of a menu, combo, tree node and breadcrumb; no filled triangle.
pub fn chevron(dl: &dear_imgui_rs::DrawListMut<'_>, centre: [f32; 2], dir: crate::theme::Chevron, size: f32, colour: [f32; 4]) {
    dl.add_polyline(crate::theme::chevron_points(centre, dir, size), crate::theme::ink(colour)).thickness(1.5).build();
}

/// [`chevron`] on the window's [`crate::theme::Paint`].
pub(crate) fn chevron_on(p: &crate::theme::Paint, centre: [f32; 2], dir: crate::theme::Chevron, size: f32, colour: [f32; 4]) {
    p.add_polyline(crate::theme::chevron_points(centre, dir, size), crate::theme::ink(colour)).thickness(1.5).build();
}

/// A leading glyph for a text heading or path.
pub fn lead(ui: &Ui, (shape, colour): crate::theme::type_glyph::Glyph) {
    crate::ui::kit::words::coloured(ui, colour, shape);
    ui.same_line_with_spacing(0.0, super::tokens::space::icon());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn design_keys_resolve_to_the_reference_drawings() {
        use theme::tool_glyph::ToolGlyph;
        for glyph in ToolGlyph::ALL {
            if let Some(name) = glyph.design_name() {
                assert!(Icon::named(name).is_some(), "{glyph:?} has no SVG");
            }
        }
        assert_eq!(tool(ToolGlyph::Vertex), Some(Icon::Point));
        assert_eq!(tool(ToolGlyph::LoopCut), Some(Icon::Loop));
        assert_eq!(tool(ToolGlyph::Loop), Some(Icon::Repeat));
        assert_eq!(tool(ToolGlyph::ToQuads), None);
        for (code, icon) in [
            (*b"VEHI", Icon::Vehicle),
            (*b"weap", Icon::Weapon),
            (*b"hlmt", Icon::Crate),
            (*b"mode", Icon::Mesh),
            (*b"coll", Icon::Collide),
            (*b"phmo", Icon::Settings),
            (*b"jmad", Icon::Graph),
            (*b"trak", Icon::Camera),
            (*b"????", Icon::Label),
        ] {
            assert_eq!(tag(map::FourCC(code)), icon);
        }
    }

    #[test]
    fn exact_sizes_get_their_own_texels() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0] {
            let bands = bands([scale; 2], 4096).expect("atlas fits").0;
            for side in [14.0, 16.0, 20.0] {
                assert!(
                    bands
                        .iter()
                        .any(|b| b.ink == Ink::Colour && b.pixels == texels(side, [scale; 2]))
                );
            }
        }
        assert_eq!(
            [14.0, 16.0, 20.0].map(|side| texels(side, [2.0; 2])),
            [[28; 2], [32; 2], [40; 2]]
        );
        assert_eq!(
            [14.0, 16.0, 20.0].map(|side| texels(side, [1.25; 2])),
            [[18; 2], [20; 2], [25; 2]]
        );
    }

    #[test]
    fn snapping_keeps_the_extent_independent_of_position() {
        let origin = [12.25, -0.5];
        let (a, b) = snapped([13.0, 0.0], origin, [2.0, 1.5], [28, 21]);
        assert!((a[0] - 13.25).abs() < 0.0001);
        assert!((a[1] - (origin[1] + 1.0 / 1.5)).abs() < 0.0001);
        assert!((b[0] - a[0] - 14.0).abs() < 0.0001);
        assert!((b[1] - a[1] - 14.0).abs() < 0.0001);
    }

    #[test]
    fn light_art_uses_dark_strokes_and_white_on_selection() {
        let _shot = theme::photograph(theme::Theme::Light);
        let source = "<path fill='#d0d0d0'/><path fill='#2d2d30'/>";
        assert_eq!(theme::icon_art(source, false), "<path fill='#303038'/><path fill='#efeff2'/>");
        assert_eq!(theme::icon_art(source, true), "<path fill='#ffffff'/><path fill='#005191'/>");
        assert!(Sheet::rasterise([1.0; 2], 4096).is_some());
    }

    #[test]
    fn every_svg_renders_inside_its_cell() {
        let sheet = Sheet::rasterise([1.0; 2], 4096).expect("the drawings parse");
        let pixel = |x: u32, y: u32| {
            let i = ((y * sheet.picture.width + x) * 4) as usize;
            &sheet.picture.rgba[i..i + 4]
        };
        for &band in &sheet.bands {
            let [w, h] = band.pixels;
            for (n, icon) in Icon::ALL.iter().enumerate() {
                let [x, y] = band.at(n as u32);
                assert!(
                    (y..y + h).any(|v| (x..x + w).any(|u| pixel(u, v)[3] != 0)),
                    "{icon:?} is empty"
                );
                for v in y - 1..=y + h {
                    for u in x - 1..=x + w {
                        let [r, g, b, a] = <[u8; 4]>::try_from(pixel(u, v)).unwrap();
                        if u == x - 1 || u == x + w || v == y - 1 || v == y + h {
                            assert_eq!(a, 0, "{icon:?} bleeds outside its cell");
                        } else if band.ink == Ink::Grey {
                            assert_eq!([r, g, b], [r; 3]);
                        }
                    }
                }
            }
        }
    }
}
