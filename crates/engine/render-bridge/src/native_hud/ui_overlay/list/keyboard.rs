//! The virtual keyboard screen's own draw (`0x00237c04`): the two quads it
//! makes after `0x00238cba` has copied the typed buffer into the name box.
//! The keys are buttons and the name box a text widget, each its own list
//! entry (`list::button_art`, `text::read_widget`); what is left is a
//! highlight under the typed text and a pulsing bar over it. See
//! docs/engine/native-render/ui/native-menus-overlay.md.
use frame_scene::{Combiner, OverlayBlend, OverlayGlyph, OverlayTexture, Sampler};
use scene_extract::{
    GuestRead,
    ui::{self, UiBitmap, UiContent, UiText, Unread},
};

use sim_tags::generated::layout::{Bitm, BitmSequences, Matg, MatgRasterizerData, Wigl};
use super::super::{shared_globals, text};
use super::{Gap, Read, Reader, bitmaps};

/// The screen's typed buffer (`+0x818`) and its end (`+0x81c`), in `u16`s.
const BUFFER: u32 = 0x818;
const BUFFER_END: u32 = 0x81c;
/// The screen's byte at `+0x828`: the highlight is drawn when it is set.
const HIGHLIGHT: u32 = 0x828;
/// The frame counter (`0x0054d5b8`).
const TICK: u32 = 0x0054_d5b8;
/// The shared UI globals' pointer (`0x004e034c`): their count (`+0x108`),
/// block (`+0x10c`) and, in its first element, a bitmap datum (`+0x64`).
const GLOBALS: u32 = guest_layout::global::GLOBALS_TAG.base;
/// The text field's first visible tick (`+0x50`) and flag byte (`+0x42`).
const FIELD_TICK: u32 = 0x50;
const FIELD_FLAGS: u32 = 0x42;
/// The most characters the measure copies (`0x0022d13d`'s buffer).
const MEASURED: i32 = 0x400;

/// The draw's quads, in its order: the highlight (when the screen's `+0x828`
/// byte is set and the buffer is not empty), then the pulsing bar. Each is
/// the bounds of the typed text laid out in the name box; empty when the
/// draw makes none.
pub(in super::super) fn quads(
    mem: &dyn GuestRead,
    screen: u32,
    viewport: u32,
    fonts: &dyn UiText,
) -> Read<Vec<UiBitmap>> {
    let r = Reader(mem);
    let Some(field) = text::nth_child_of_kind(mem, screen, text::KEYBOARD_FIELD_KIND, text::KEYBOARD_FIELD)? else {
        return Ok(Vec::new());
    };
    let buffer = r.word(screen, BUFFER)?;
    if buffer == 0 {
        return Ok(Vec::new());
    }
    // `0x00237c3a`: a field not yet shown, or hidden (flags bit 1), draws
    // nothing; the quad submit's own enable word (`0x00052051`) too.
    if r.word(field, FIELD_TICK)? > r.word(TICK, 0)?
        || r.byte(field.wrapping_add(FIELD_FLAGS))? >> 1 & 1 != 0
        || r.short(bitmaps::at::QUADS_OFF, 0)? != 0
    {
        return Ok(Vec::new());
    }
    // The measure projects about the full canvas, as the text draw does.
    if viewport == 0
        || mem.read_u32(viewport) != Some(0)
        || mem.read_u32(viewport.wrapping_add(4)) != Some((ui::CANVAS[0] << 16) | ui::CANVAS[1])
    {
        return Err(Gap::text("text_viewport"));
    }
    let highlight = r.byte(screen.wrapping_add(HIGHLIGHT))? != 0 && r.short(buffer, 0)? != 0;
    let span = (r.word(screen, BUFFER_END)?.wrapping_sub(buffer) as i32) >> 1;
    if !(0..=MEASURED).contains(&span) {
        return Err(Gap::text("keyboard_span"));
    }
    let w = text::read_widget(mem, field, r.float(field, 0x60)?, false)?;
    let UiContent::Text { font, text: typed, justify, layout, .. } = &w.content else {
        return Ok(Vec::new());
    };
    let rect = ui::widget_rect(&w);
    let measure = |units: &[u16]| -> Read<Option<[f32; 4]>> {
        let glyphs = fonts.shape_layout(*font, units, rect, *justify, layout).ok_or(Gap::text("font"))?;
        Ok(ink(glyphs.iter().map(|g| g.glyph)))
    };
    let whole = measure(typed)?;
    let bar = measure(&typed[..typed.len().min(span as usize)])?;
    let first = if highlight { art_by_image(&r)? } else { None };
    let second = art_by_sequence(&r)?;
    let alpha = pulse(
        r.word(TICK, 0)?,
        r.float(0x0045_e508, 0)?,
        [r.float(0x0045_dbc0, 0)?, r.float(0x0045_dbbc, 0)?, r.float(screen, 0x64)?, r.float(0x0045_dc38, 0)?],
    );
    let blend = bitmaps::blend(mem, 0).ok_or(Unread::Unreadable)?;
    Ok(emit(whole.zip(first), bar.zip(second), alpha, blend))
}

/// The union of the glyphs' rectangles with an area, `[x0, y0, x1, y1]`.
fn ink(glyphs: impl Iterator<Item = OverlayGlyph>) -> Option<[f32; 4]> {
    glyphs
        .map(|g| g.rect)
        .filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0)
        .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

/// The highlight's art: image 1 of the bitmap the globals' first element
/// names (`0x00237c6f` to `0x00237ca5`: the record at `+0x48` plus `0x74`).
/// The guest reads through a null block for a count of 0, so that is a gap.
fn art_by_image(r: &Reader) -> Read<Option<(u32, u16)>> {
    let globals = r.word(GLOBALS, 0)?;
    if r.word(globals, Matg::RASTERIZER_DATA_COUNT.offset)? == 0 {
        return Err(Gap::class("keyboard_art"));
    }
    let datum = r.word(r.word(globals, Matg::RASTERIZER_DATA.offset)?, MatgRasterizerData::DEFAULT_2D.offset)?;
    let Some(bitm) = r.tag(datum)? else { return Ok(None) };
    if r.word(bitm, Bitm::IMAGES_COUNT.offset)? < 2 {
        return Err(Gap::new(Unread::Bitmap, "art_image"));
    }
    Ok(Some((datum, 1)))
}

/// The bar's art (`0x00236235` with sequence 0, `0x00137590`, `0x00137610`):
/// the first image of the first sequence of the bitmap the interface
/// globals' `+0x114` names; none when any step is absent.
fn art_by_sequence(r: &Reader) -> Read<Option<(u32, u16)>> {
    let Some(globals) = shared_globals(r.0).ok_or(Unread::Unreadable)? else { return Ok(None) };
    let datum = r.word(globals.addr, Wigl::BITMAP.offset)?;
    let Some(bitm) = r.tag(datum)? else { return Ok(None) };
    if (r.word(bitm, Bitm::SEQUENCES_COUNT.offset)? as i32) <= 0 {
        return Ok(None);
    }
    let sequence = r.word(bitm, Bitm::SEQUENCES.offset)?;
    if r.short(sequence, BitmSequences::IMAGE_COUNT.offset)? <= 0 {
        // The guest's other path (`0x001375e5`) is not read.
        return Err(Gap::class("keyboard_art"));
    }
    let image = r.short(sequence, BitmSequences::FIRST_IMAGE.offset)?;
    if image < 0 || i32::from(image) >= r.word(bitm, Bitm::IMAGES_COUNT.offset)? as i32 {
        return Ok(None);
    }
    Ok(Some((datum, image as u16)))
}

/// The bar's alpha byte (`0x00237d30` to `0x00237d68`): the tick times the
/// rate, its cosine plus one, times a half, the screen's alpha and 255,
/// rounded to nearest even, then shifted into the top byte (`shl 24`), so
/// only the low 8 bits stay. `k` is `[one, half, screen alpha, 255]`.
fn pulse(tick: u32, rate: f32, k: [f32; 4]) -> u8 {
    let phase = f64::from(tick) * f64::from(rate);
    let v = (phase.cos() + f64::from(k[0])) * f64::from(k[1]) * f64::from(k[2]) * f64::from(k[3]);
    (v.round_ties_even() as i32 as u32 & 0xff) as u8
}

/// A quad over `rect` with `art`'s image (`0x00235e5e`: the whole image over
/// the rectangle) in white at `alpha`.
fn quad((tag, image): (u32, u16), rect: [f32; 4], alpha: f32, blend: OverlayBlend) -> UiBitmap {
    UiBitmap {
        texture: OverlayTexture::Bitmap { tag, image },
        rect,
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [1.0, 1.0, 1.0, alpha],
        combiner: Combiner::Texture,
        sampler: Sampler::default(),
        blend,
    }
}

/// The draw's quads from what its two measures and arts gave.
fn emit(
    highlight: Option<([f32; 4], (u32, u16))>,
    bar: Option<([f32; 4], (u32, u16))>,
    alpha: u8,
    blend: OverlayBlend,
) -> Vec<UiBitmap> {
    let mut out = Vec::new();
    if let Some((rect, art)) = highlight {
        out.push(quad(art, rect, 1.0, blend));
    }
    if let Some((rect, art)) = bar {
        out.push(quad(art, rect, f32::from(alpha) / 255.0, blend));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_extract::testing::Mem;

    const BLEND: OverlayBlend = OverlayBlend::Off;

    fn glyph(rect: [f32; 4]) -> OverlayGlyph {
        OverlayGlyph { index: 1, rect }
    }

    #[test]
    fn the_ink_is_the_union_of_the_glyphs_with_an_area() {
        let glyphs = [glyph([10.0, 5.0, 20.0, 15.0]), glyph([30.0, 4.0, 30.0, 40.0]), glyph([22.0, 6.0, 40.0, 18.0])];
        assert_eq!(ink(glyphs.into_iter()), Some([10.0, 5.0, 40.0, 18.0]));
        assert_eq!(ink(std::iter::empty()), None);
    }

    #[test]
    fn the_pulse_is_the_cosine_in_the_top_byte() {
        let k = |alpha| [1.0, 0.5, alpha, 255.0];
        assert_eq!(pulse(0, 0.1, k(1.0)), 255);
        assert_eq!(pulse(0, 0.1, k(0.5)), 128, "127.5 rounds to even");
        // Past 255 the shift drops the high bits: 510 is 0x1fe.
        assert_eq!(pulse(0, 0.1, k(2.0)), 0xfe);
        // A half turn is the cosine's trough.
        assert_eq!(pulse(10, std::f32::consts::PI / 10.0, k(1.0)), 0);
    }

    #[test]
    fn the_quads_are_the_highlight_then_the_bar() {
        let rect = [10.0, 5.0, 40.0, 18.0];
        let quads = emit(Some((rect, (7, 1))), Some(([10.0, 5.0, 30.0, 18.0], (8, 2))), 51, BLEND);
        assert_eq!(quads.len(), 2);
        assert_eq!(quads[0].texture, OverlayTexture::Bitmap { tag: 7, image: 1 });
        assert_eq!(quads[0].rect, rect);
        assert_eq!(quads[0].color, [1.0; 4]);
        assert_eq!(quads[0].uv, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(quads[1].texture, OverlayTexture::Bitmap { tag: 8, image: 2 });
        assert_eq!(quads[1].rect, [10.0, 5.0, 30.0, 18.0]);
        assert_eq!(quads[1].color, [1.0, 1.0, 1.0, 0.2]);
        assert_eq!(emit(None, None, 255, BLEND), Vec::new());
        assert_eq!(emit(None, Some((rect, (8, 2))), 255, BLEND).len(), 1);
    }

    const SCREEN: u32 = 0x1000;
    const FIELD: u32 = 0x1100;
    const VIEWPORT: u32 = 0x1f00;

    /// A keyboard screen with three text children, the third its name box.
    fn screen() -> Mem {
        let mut m = Mem::default();
        let kids = [0x1200, 0x1300, FIELD];
        m.w(SCREEN + 0x14, kids[0]);
        for (i, kid) in kids.into_iter().enumerate() {
            m.w(kid + 4, 6);
            m.w(kid + 0x18, kids.get(i + 1).copied().unwrap_or(0));
        }
        m.w(SCREEN + BUFFER, 0x2000);
        m.w(TICK, 100);
        m.w(FIELD + FIELD_TICK, 50);
        // The flag byte `+0x42` is the third byte of the word at `+0x40`.
        m.w(FIELD + 0x40, 0);
        // The quads-off short (`0x00485602`) is the high half of its word.
        m.w(bitmaps::at::QUADS_OFF & !3, 0);
        m
    }

    #[test]
    fn a_draw_that_shows_nothing_makes_no_quads() {
        struct NoFont;
        impl UiText for NoFont {
            fn shape(&self, _: u16, _: &[u16], _: [f32; 4], _: ui::Justify) -> Option<Vec<OverlayGlyph>> {
                None
            }
        }
        let run = |m: &Mem| quads(m, SCREEN, VIEWPORT, &NoFont);
        assert_eq!(run(&screen()), Err(Gap::text("text_viewport")), "reaches the viewport check");
        let mut m = screen();
        m.w(SCREEN + BUFFER, 0);
        assert_eq!(run(&m), Ok(Vec::new()), "no buffer");
        let mut m = screen();
        m.w(FIELD + FIELD_TICK, 101);
        assert_eq!(run(&m), Ok(Vec::new()), "field not shown yet");
        let mut m = screen();
        m.w(FIELD + 0x40, 2 << 16);
        assert_eq!(run(&m), Ok(Vec::new()), "field hidden");
        let mut m = screen();
        m.w(bitmaps::at::QUADS_OFF & !3, 1 << 16);
        assert_eq!(run(&m), Ok(Vec::new()), "quads off");
        let mut m = screen();
        m.w(SCREEN + 0x14, 0x1300);
        assert_eq!(run(&m), Ok(Vec::new()), "no third text widget");
    }

    #[test]
    fn the_arts_are_found_through_the_globals() {
        let mut m = Mem::default();
        let (table, globals, block, ui, bitm, seq) = (0x3000, 0x3100, 0x3200, 0x3300, 0x3400, 0x3500);
        m.w(0x004e_3b44, table);
        m.w(GLOBALS, globals);
        m.w(globals + 0x108, 1);
        m.w(globals + 0x10c, block);
        m.w(block + 0x64, 5);
        m.w(table + 5 * 16 + 8, bitm);
        m.w(bitm + 0x44, 3);
        assert_eq!(art_by_image(&Reader(&m)), Ok(Some((5, 1))));
        m.w(bitm + 0x44, 1);
        assert_eq!(art_by_image(&Reader(&m)), Err(Gap::new(Unread::Bitmap, "art_image")));
        m.w(block + 0x64, u32::MAX);
        assert_eq!(art_by_image(&Reader(&m)), Ok(None));
        m.w(globals + 0x108, 0);
        assert_eq!(art_by_image(&Reader(&m)), Err(Gap::class("keyboard_art")));
        // The bar: the scenario's collection names the `wigl`, whose
        // `+0x114` names a bitmap with a sequence.
        m.w(0x004e_0350, 0x3600);
        m.w(0x3610, 0);
        m.w(globals + 0x110, 1);
        m.w(globals + 0x114, 0x3700);
        m.w(0x3700 + 0x8c, 6);
        m.w(table + 6 * 16 + 8, 0x3800);
        m.w(0x3800 + 4, 7);
        m.w(table + 7 * 16 + 8, ui);
        m.w(ui + 0x114, 9);
        m.w(table + 9 * 16 + 8, bitm);
        m.w(bitm + 0x44, 4);
        m.w(bitm + 0x3c, 1);
        m.w(bitm + 0x40, seq);
        // First image 2, then the sequence's count 2.
        m.w(seq + 0x20, 2 << 16 | 2);
        assert_eq!(art_by_sequence(&Reader(&m)), Ok(Some((9, 2))));
        m.w(bitm + 0x3c, 0);
        assert_eq!(art_by_sequence(&Reader(&m)), Ok(None));
    }
}
