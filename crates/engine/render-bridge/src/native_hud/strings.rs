//! The string draw `0x0001f070` in Rust (docs/engine/native-render/ui/native-hud-overlay.md,
//! "Strings"). At its entry (`STRING_DRAW`) the string is laid out from
//! the font renderer's state (`0x004e73a0`..) and the call's rectangle
//! through the host's fonts ([`UiText`]): each glyph's quad, its shadow's,
//! and their colours, as the glyph callback `0x0001f490` would push them
//! to the screen quad `0x000363a0`.
//!
//! The draw is Rust's: its early returns (`0x0001f07f`..`0x0001f0c4`)
//! as the guest takes them ([`enter`]), then the host draws the string as
//! text runs over its glyph pages ([`super::Host::rust_string`]). The
//! guest's body, its batch (`0x00035b90`) and its glyph quads
//! (`0x0001f490`, `0x0001f3a0`, `0x000363a0`) never run. What the layout
//! does not read panics by name.

pub(crate) mod progress;

use std::collections::BTreeMap;
use std::sync::Mutex;

use guest_layout::memory::GuestMemory;
use frame_scene::OverlayBlend;
use scene_extract::hud::{self, walk};
use scene_extract::ui::{BUTTON_GLYPHS, Justify, UiText};

pub use walk::GlyphQuad;

/// The string draw's return into `0x0001fa50`, which turns a string's
/// UTF-16 into the units the draw takes, and into the HUD's `0x0001fb10`.
pub const FROM_PLAIN: u32 = 0x0001_faf7;
pub const FROM_HUD: u32 = 0x0001_fb9a;
/// From the draw's entry ESP to `0x0001fa50`'s own return: the call's
/// return and seven arguments, the four registers it saved and its
/// `0x2004` bytes of units.
const PLAIN_RETURN_FROM_ESP: u32 = 4 + 0x1c + 0x10 + 0x2004;
/// The draw's arguments: `ret 0x1c`.
pub const ARGUMENT_BYTES: u32 = 0x1c;

/// The draw's early returns (`0x0001f07f`..`0x0001f0c4`): text off, the
/// screen quads off (`native_render::hud::QUADS_OFF`), and the glyph
/// cache not ready or not made.
const TEXT_OFF: u32 = 0x0051_080c;
const QUADS_OFF: u32 = 0x0048_5602;
const CACHE_READY: u32 = 0x004b_62a0;
const GLYPH_BITMAP: u32 = 0x004b_62ac;
/// The word `0x0001f0a2` adds one to on every draw past the first two
/// returns: a string left out adds it too.
pub const DRAW_COUNT: u32 = 0x0046_70c0;

/// The font renderer's state the layout reads (`0x0013f0e0`, the scanner
/// set up by `0x0013f470`): the engine font (`0x0013ed9c`), the wrap bit,
/// a character limit (`-1`: none, `0x001616c6`), the justification (the
/// scanner's `+0x10`: 0 left, 1 right, 2 centre), the colour and the
/// shadow's (alpha first, `0x0013ec70`, `0x0013ed50`), the tab stops'
/// count and the two indents.
const FONT: u32 = 0x004e_73a0;
const WRAP: u32 = 0x004e_73a4;
const LIMIT: u32 = 0x004e_73a8;
const JUSTIFY: u32 = 0x004e_73ac;
const COLOUR: u32 = 0x004e_73b0;
const SHADOW_ON: u32 = 0x004e_73c0;
const SHADOW: u32 = 0x004e_73c4;
const TABS: u32 = 0x004e_73dc;
const INDENTS: [u32; 2] = [0x004e_73fe, 0x004e_7400];

/// `0x000142f0`'s tables at blend mode 0, the mode the draw's record
/// keeps (`0x0001f1dd` clears it): source, destination and equation.
const BLEND_SOURCE: u32 = 0x0045_0718;
const BLEND_DEST: u32 = 0x0045_06e8;
const BLEND_EQUATION: u32 = 0x0045_06b8;

/// `0x0001fa50`'s units: at most `0x800`, the last 0.
const MAX_UNITS: u32 = 0x800;

/// One call of the string draw, as its entry reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StringCall {
    /// Where the string is drawn from: `0x0001fa50`'s return, or the
    /// draw's own for another caller.
    pub site: u32,
    /// EAX: a clip rectangle (top, left, bottom, right), or 0 for the
    /// window's.
    pub clip: u32,
    /// ECX: the rectangle, or 0 for the frame less the window's corner.
    pub rect: u32,
    /// Where the layout writes its pen at the end, or 0.
    pub end: u32,
    /// Added to each line's height.
    pub leading: u32,
    /// The units, 32 bits each, the last 0.
    pub units: u32,
    pub scale: f32,
    /// The batch record's `+0x58` and `+0x5c`.
    pub extra: [u32; 2],
    /// The batch keeps the caller's shader (the HUD's text widget).
    pub keep: u8,
    /// Who called the plain wrapper `0x0001fa30` that called the draw's
    /// `0x0001fa50` (the word above the wrapper's seven arguments), or 0
    /// for a call that did not come through it.
    pub caller: u32,
}

impl StringCall {
    /// The call at the draw's entry, `esp` its return slot.
    pub fn read(mem: &dyn GuestMemory, esp: u32, eax: u32, ecx: u32) -> Option<StringCall> {
        let arg = |n: u32| mem.u32(esp.checked_add(4 + 4 * n)?).ok();
        let ret = mem.u32(esp).ok()?;
        let site = if ret == FROM_PLAIN { mem.u32(esp.checked_add(PLAIN_RETURN_FROM_ESP)?).ok()? } else { ret };
        let caller = if ret == FROM_PLAIN && site == WRAPPER_RETURN {
            esp.checked_add(PLAIN_RETURN_FROM_ESP + 4 + WRAPPER_ARGUMENTS).and_then(|at| mem.u32(at).ok()).unwrap_or(0)
        } else {
            0
        };
        Some(StringCall {
            site,
            clip: eax,
            rect: ecx,
            end: arg(0)?,
            leading: arg(1)?,
            units: arg(2)?,
            scale: f32::from_bits(arg(3)?),
            extra: [arg(4)?, arg(5)?],
            keep: arg(6)? as u8,
            caller,
        })
    }
}

/// A string laid out in Rust.
#[derive(Clone, Debug, PartialEq)]
pub struct StringRun {
    /// The engine font.
    pub font: u16,
    /// The glyph quads in the guest's order, in the window's pixels: with
    /// [`StringRun::shadowed`], each glyph's shadow then the glyph.
    pub quads: Vec<GlyphQuad>,
    /// The window's left and top in the frame: the quads' origin.
    pub origin: [f32; 2],
    /// The cut (`0x0013f700`): left, top, right, bottom in the window's
    /// pixels. A glyph draws only inside it; its shadow, one pixel right
    /// and down of the cut glyph, inside it moved by one ([`Self::cut_of`]).
    pub clip: [f32; 4],
    /// The quads come in pairs, the shadow first.
    pub shadowed: bool,
    /// The batch's blend.
    pub blend: OverlayBlend,
    /// The line is the user's prompt ("Hold X to pick up ...", [`is_prompt`]):
    /// the headset draw stands it where it is read.
    pub prompt: bool,
    /// The cinematic overlays draw the line ([`is_cinematic`]): it stands
    /// over their letterbox bars.
    pub cinematic: bool,
}

impl StringRun {
    /// The cut quad `n` draws inside, in the window's pixels: the run's
    /// [`clip`](Self::clip), or for a shadow that clip one pixel right and
    /// down (the guest draws the shadow at the cut glyph plus one, so the
    /// shadow of a glyph cut at the clip's right edge reaches one past it).
    pub fn cut_of(&self, n: usize) -> [f32; 4] {
        if self.shadowed && n % 2 == 0 {
            self.clip.map(|v| v + 1.0)
        } else {
            self.clip
        }
    }
}

/// `0x0001f0ca`..`0x0001f1ce`: the cut the draw hands the line renderer,
/// top, left, bottom, right in the window's pixels. With no clip
/// rectangle (EAX 0) the whole window, `(0, 0)` to its height and width;
/// with one, its top and left no less than 0 and its bottom and right no
/// more than the window's height and width.
pub fn cut(window: [i16; 4], clip: Option<[i16; 4]>) -> [i16; 4] {
    let [wt, wl, wb, wr] = window.map(i32::from);
    let (height, width) = (wb - wt, wr - wl);
    match clip {
        None => [0, 0, height as i16, width as i16],
        Some([t, l, b, r]) => {
            let [t, l, b, r] = [t, l, b, r].map(i32::from);
            [t.max(0) as i16, l.max(0) as i16, b.min(height) as i16, r.min(width) as i16]
        }
    }
}

/// Whether `0x0013f700` draws the glyph at `rect` (`[x0, y0, x1, y1]`)
/// inside `clip` (left, top, right, bottom): what is left of it after the
/// cut has a width and a height above 0 (`0x0013f9b3`..`0x0013f9bb`).
pub fn survives(rect: [f32; 4], clip: [f32; 4]) -> bool {
    let width = rect[2].min(clip[2]) - rect[0].max(clip[0]);
    let height = rect[3].min(clip[3]) - rect[1].max(clip[1]);
    width > 0.0 && height > 0.0
}

fn four(mem: &dyn GuestMemory, at: u32) -> Option<[f32; 4]> {
    let mut v = [0.0; 4];
    for (i, value) in v.iter_mut().enumerate() {
        *value = f32::from_bits(mem.u32(at.checked_add(4 * i as u32)?).ok()?);
    }
    Some(v)
}

fn shorts(mem: &dyn GuestMemory, at: u32) -> Option<[i16; 4]> {
    let mut out = [0; 4];
    for (i, v) in out.iter_mut().enumerate() {
        *v = mem.u16(at.checked_add(2 * i as u32)?).ok()? as i16;
    }
    Some(out)
}

/// The string's units, to its 0: `read` when one does not read,
/// `string` when one is past 16 bits.
fn units(mem: &dyn GuestMemory, at: u32) -> Result<Vec<u16>, &'static str> {
    let mut out = Vec::new();
    for n in 0..MAX_UNITS {
        let unit = at.checked_add(4 * n).and_then(|a| mem.u32(a).ok()).ok_or("read")?;
        if unit == 0 {
            return Ok(out);
        }
        out.push(u16::try_from(unit).map_err(|_| "string")?);
    }
    Ok(out)
}

/// The string the draw at `call` makes, laid out in Rust. `Err`: why
/// Rust does not lay it out.
pub fn lay_out(mem: &dyn GuestMemory, call: &StringCall, fonts: &dyn UiText) -> Result<StringRun, &'static str> {
    fn read<T>(v: Option<T>) -> Result<T, &'static str> {
        v.ok_or("read")
    }
    if call.keep != 0 {
        return Err("hud");
    }
    if call.end != 0 {
        return Err("end");
    }
    if call.leading != 0 {
        return Err("leading");
    }
    if call.scale.to_bits() != 1f32.to_bits() {
        return Err("scale");
    }
    if call.extra != [0; 2] {
        return Err("extra");
    }
    let font = u16::try_from(read(mem.u32(FONT).ok())?).map_err(|_| "font")?;
    if read(mem.u16(TABS).ok())? != 0 {
        return Err("tabs");
    }
    for at in INDENTS {
        if read(mem.u16(at).ok())? != 0 {
            return Err("indent");
        }
    }
    if read(mem.u16(LIMIT).ok())? != u16::MAX {
        return Err("limit");
    }
    let justify = match read(mem.u32(JUSTIFY).ok())? {
        1 => Justify::Right,
        2 => Justify::Centre,
        // `0x0013f2d7`: any other starts at the left.
        _ => Justify::Left,
    };
    let wrap = read(mem.u8(WRAP).ok())? & 1 != 0;
    let units = units(mem, call.units)?;
    if units.is_empty() {
        return Err("empty");
    }
    // The scanner's own characters: a tab, the alignment tokens and the
    // private-use glyphs (buttons, whose units another feature swaps at
    // the glyph lookup).
    if units.contains(&0x09) {
        return Err("tab");
    }
    // A button glyph and the font's other pictures (the colour swatches
    // of the Choose Color rows, the medals) are characters of the font,
    // laid out by the host ([`UiText::shape_buttons`]; a font that does not
    // gives "shape"). The rest of the private-use range is not laid out.
    if units.iter().any(|u| (0xe000..=0xe3ff).contains(u) && !BUTTON_GLYPHS.contains(u) && !scene_extract::ui::is_icon(*u)) {
        return Err("icon");
    }
    let screen = read(hud::screen(mem))?;
    let [wt, wl, _, _] = screen.window;
    // `0x0001f0da`: the frame less the window's corner.
    let [top, left, bottom, right] = if call.rect != 0 {
        read(shorts(mem, call.rect))?
    } else {
        let f = screen.frame;
        [f[0].wrapping_sub(wt), f[1].wrapping_sub(wl), f[2].wrapping_sub(wt), f[3].wrapping_sub(wl)]
    };
    let rect = [left, top, right, bottom].map(f32::from);
    // `0x0001f0ca`: the cut, the window's or the clip rectangle's inside it.
    let clip = if call.clip != 0 { Some(read(shorts(mem, call.clip))?) } else { None };
    let [ct, cl, cb, cr] = cut(screen.window, clip).map(f32::from);
    let clip = [cl, ct, cr, cb];
    // With the wrap bit clear the line never breaks (`0x0013f061` skips
    // the break, `0x0013f089` scans on): a glyph past the right edge is
    // drawn where it falls, cut only by the cut.
    let glyphs = if wrap {
        fonts.shape_buttons(font, &units, rect, justify)
    } else {
        fonts.shape_unwrapped(font, &units, rect, justify)
    }
    .ok_or("shape")?;
    let colour = read(four(mem, COLOUR))?;
    let shadow = if read(mem.u8(SHADOW_ON).ok())? != 0 { Some(read(four(mem, SHADOW))?) } else { None };
    let (main, shadow) = walk::text_colours(&colour, shadow.as_ref()).ok_or("colour")?;
    // `0x0013f700` cuts each glyph to the cut and leaves out one with
    // nothing left, its shadow with it; the host scissors the rest
    // (`StringRun::cut_of`), which covers the cut glyph's pixels.
    let glyphs: Vec<(u32, [f32; 4])> = glyphs.iter().filter(|g| survives(g.rect, clip)).map(|g| (g.index, g.rect)).collect();
    // `0x0001f490`: an untinted button glyph is white at the string's alpha.
    let white: Vec<u32> = units.iter().filter(|&&u| walk::untinted(u)).map(|&u| fonts.glyph(font, u).ok_or("shape")).collect::<Result<_, _>>()?;
    let quads = walk::text_quads(&glyphs, &white, main, shadow);
    let blend = OverlayBlend::On {
        source: read(mem.u32(BLEND_SOURCE).ok())?,
        dest: read(mem.u32(BLEND_DEST).ok())?,
        equation: read(mem.u32(BLEND_EQUATION).ok())?,
    };
    Ok(StringRun { font, quads, origin: [f32::from(wl), f32::from(wt)], clip, shadowed: shadow.is_some(), blend, prompt: is_prompt(mem, call), cinematic: is_cinematic(call) })
}

/// The wrapper `0x0001fa30` (a plain string at the default scale) and its
/// return from `0x0001fa50`, `0x0001fa45`, with the seven words it pushes.
const WRAPPER_RETURN: u32 = 0x0001_fa45;
const WRAPPER_ARGUMENTS: u32 = 0x1c;
/// The messages routine `0x0024cf66`'s first-line draw: `0x0024d2f3` calls
/// the wrapper for the objective, the help text or the prompt, whichever
/// the routine picked, and returns to `0x0024d2f8`.
pub const FIRST_LINE: u32 = 0x0024_d2f8;
/// The users' HUD states (`[0x005023f4] + user * 0x4e0`) and the user whose
/// HUD draws; the prompt's text `+0x220`, id `+0x440`, shown `+0x444`; the
/// objective's `+0x1390` and time `+0x1394` and the help text's `+0x138c`
/// (E `0x0024d02c`..`0x0024d0a0`, which pick the first line in that order);
/// the help's flag is the byte at `+1` of the record `[0x00510c98]` names.
const USER_HUDS: u32 = 0x0050_23f4;
const USER_HUD_LEN: u32 = 0x4e0;
const DRAW_USER: u32 = 0x004b_9ed8;
const PROMPT_TEXT: u32 = 0x220;
const PROMPT_ID: u32 = 0x440;
const PROMPT_SHOWN: u32 = 0x444;
const OBJECTIVE: u32 = 0x1390;
const OBJECTIVE_TIME: u32 = 0x1394;
const HELP: u32 = 0x138c;
const HUD_GATE: u32 = 0x0051_0c98;
const HELP_GATE: u32 = 1;

/// Whether the messages routine's first line is the prompt: the draw is
/// its first-line call and the routine's own tests (E `0x0024d085`..
/// `0x0024d0a0`) fall through the objective and the help text to the
/// prompt.
pub fn is_prompt(mem: &dyn GuestMemory, call: &StringCall) -> bool {
    call.caller == FIRST_LINE && prompt_is_first(mem).unwrap_or(false)
}

/// The cinematic overlays `0x0013c780` (the letterbox bars, then the chapter
/// titles) and the subtitles `0x0013cf00` they end with.
const CINEMATIC_OVERLAYS: std::ops::Range<u32> = 0x0013_c780..0x0013_ca80;
const SUBTITLES: std::ops::Range<u32> = 0x0013_cf00..0x0013_d170;

/// Whether the line is a chapter title or a subtitle: the game draws both
/// after the letterbox bars, so they show on them.
pub fn is_cinematic(call: &StringCall) -> bool {
    CINEMATIC_OVERLAYS.contains(&call.site) || SUBTITLES.contains(&call.site)
}

fn prompt_is_first(mem: &dyn GuestMemory) -> Option<bool> {
    let all = mem.u32(USER_HUDS).ok()?;
    let user = mem.u32(DRAW_USER).ok()?;
    let mine = all.checked_add(user.checked_mul(USER_HUD_LEN)?)?;
    let objective = mem.u32(all.checked_add(OBJECTIVE)?).ok()? != 0 && mem.u16(all.checked_add(OBJECTIVE_TIME)?).ok()? != 0;
    let gate = mem.u32(HUD_GATE).ok()?;
    let help = mem.u8(gate.checked_add(HELP_GATE)?).ok()? != 0 && mem.u32(all.checked_add(HELP)?).ok()? != 0;
    let prompt = mem.u8(mine.checked_add(PROMPT_SHOWN)?).ok()? != 0
        && (mem.u32(mine.checked_add(PROMPT_ID)?).ok()? != 0 || mem.u16(mine.checked_add(PROMPT_TEXT)?).ok()? != 0);
    Some(!objective && !help && prompt)
}

/// What the draw's entry does before its layout.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// It returns before it counts the draw: text off (`0x0051080c`), or
    /// the screen quads off (`0x00485602`).
    Off,
    /// It counts the draw ([`DRAW_COUNT`]) and returns: the glyph cache
    /// not ready or not made, or the string empty.
    Nothing,
    /// It counts the draw and lays the string out: the run the host draws.
    Draw(StringRun),
}

/// A chapter title's wait for its letters (`0x0013c8b2`, in the cinematic
/// overlays `0x0013c780`).
const TITLE_WAITS: u32 = 0x0013_c8b7;

/// Whether the call of `HUD_TEXT_MEASURE` whose return slot is `esp` is a
/// chapter title's: the site it returns to. The game draws no title until
/// its own cache holds every letter in the font last drawn with. The letters
/// come from the host's fonts, so a title waits for nothing.
pub fn title_waits(mem: &dyn GuestMemory, esp: u32) -> Option<u32> {
    mem.u32(esp).ok().filter(|&site| site == TITLE_WAITS)
}

/// `STRING_DRAW`'s entry (`esp` its return slot), as `0x0001f07f`..
/// `0x0001f0c4` takes it, then the layout. `Err`: what Rust does not lay
/// out, and the call's site.
pub fn enter(mem: &mut dyn GuestMemory, esp: u32, eax: u32, ecx: u32, fonts: Option<&dyn UiText>) -> Result<Entry, String> {
    enter_call(mem, |m| StringCall::read(m, esp, eax, ecx), fonts)
}

fn enter_call(
    mem: &mut dyn GuestMemory,
    call: impl FnOnce(&dyn GuestMemory) -> Option<StringCall>,
    fonts: Option<&dyn UiText>,
) -> Result<Entry, String> {
    let read = |v: Option<u32>| v.ok_or_else(|| "the draw's state does not read".to_string());
    if read(mem.u8(TEXT_OFF).ok().map(u32::from))? != 0 || read(mem.u16(QUADS_OFF).ok().map(u32::from))? != 0 {
        return Ok(Entry::Off);
    }
    let moved = read(mem.u16(DRAW_COUNT).ok().map(u32::from))?.wrapping_add(1) as u16;
    if mem.write(DRAW_COUNT, &moved.to_le_bytes()).is_err() {
        return Err(format!("the draw counter at {DRAW_COUNT:#x} did not take its word"));
    }
    let Some(call) = call(mem) else {
        return Err("the call does not read".to_string());
    };
    if read(mem.u8(CACHE_READY).ok().map(u32::from))? == 0 || read(mem.u32(GLYPH_BITMAP).ok())? == 0 {
        return Ok(Entry::Nothing);
    }
    if read(mem.u32(call.units).ok())? == 0 {
        return Ok(Entry::Nothing);
    }
    let site = call.site;
    let Some(fonts) = fonts else { return Err(format!("no fonts (from {site:#x})")) };
    match lay_out(&*mem, &call, fonts) {
        Ok(run) => {
            count("drawn");
            if run.prompt {
                count("prompt_drawn");
            }
            Ok(Entry::Draw(run))
        }
        Err(why) => {
            // A prompt the layout refuses is drawn by no one: counted, so
            // `render.stats` shows the refusal beside the gap's log line.
            if is_prompt(&*mem, &call) {
                count("prompt_refused");
            }
            Err(format!("{why} (from {site:#x})"))
        }
    }
}

static COUNTS: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

pub(super) fn count(what: &'static str) {
    *COUNTS.lock().unwrap_or_else(|e| e.into_inner()).entry(what).or_default() += 1;
}

/// `native_ui_overlay_string_<what>` for everything the strings counted.
pub fn counters() -> Vec<(String, u64)> {
    let counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    counts.iter().map(|(what, &n)| (format!("native_ui_overlay_string_{what}"), n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    /// Every glyph 8 by 10, 2 under the line's top, 10 apart, lines 12
    /// apart; its index is its character. A left line ends after a glyph
    /// past the right edge; a right or centred line takes the room left
    /// over, so a wider rectangle moves it.
    struct Cells;

    impl UiText for Cells {
        fn shape(&self, _: u16, text: &[u16], rect: [f32; 4], justify: Justify) -> Option<Vec<frame_scene::OverlayGlyph>> {
            let width = 10.0 * text.len() as f32;
            let start = match justify {
                Justify::Left => rect[0],
                Justify::Right => rect[2] - width,
                Justify::Centre => (rect[0] + rect[2] - width) * 0.5,
            };
            let (mut x, mut y) = (start, rect[1]);
            let mut out = Vec::new();
            for &unit in text {
                if justify == Justify::Left && x > start && x + 8.0 > rect[2] {
                    (x, y) = (start, y + 12.0);
                }
                out.push(frame_scene::OverlayGlyph { index: u32::from(unit), rect: [x, y + 2.0, x + 8.0, y + 12.0] });
                x += 10.0;
            }
            Some(out)
        }

        /// The fonts place every justification with the wrap bit clear, as
        /// the game's do (`MenuText::shape_unwrapped`): these cells break
        /// only a left line, so that one is laid out too wide to break.
        fn shape_unwrapped(&self, font: u16, text: &[u16], rect: [f32; 4], justify: Justify) -> Option<Vec<frame_scene::OverlayGlyph>> {
            let [l, t, r, b] = rect;
            let rect = if justify == Justify::Left { [l, t, r + 16384.0, b] } else { rect };
            self.shape_buttons(font, text, rect, justify)
        }
    }

    const ESP: u32 = 0x8000;
    const UNITS: u32 = 0x3000;
    const RECT: u32 = 0x3800;
    const SITE: u32 = 0x0016_1717;

    #[test]
    fn only_a_chapter_title_is_told_its_letters_are_ready() {
        let mut m = FakeGuest::new();
        m.put_u32(ESP, TITLE_WAITS);
        assert_eq!(title_waits(&m, ESP), Some(TITLE_WAITS));
        // A text widget's own wait (`0x00253ba6`) stays the game's.
        m.put_u32(ESP, 0x0025_3bab);
        assert_eq!(title_waits(&m, ESP), None);
    }

    /// A chapter title and a subtitle are the cinematic overlays'; a line of
    /// the HUD's is not.
    #[test]
    fn titles_and_subtitles_are_the_cinematic_overlays() {
        for (site, cinematic) in [(0x0013_ca30, true), (0x0013_d100, true), (0x0013_c77f, false), (0x0013_ccf0, false), (SITE, false)] {
            let mut m = plain();
            m.put_u32(ESP + PLAIN_RETURN_FROM_ESP, site);
            assert_eq!(lay_out(&m, &call(&m), &Cells).unwrap().cinematic, cinematic, "{site:#x}");
        }
    }

    /// A plain string "hi" from `0x0001fa50`, in white with a black
    /// shadow, left in the rectangle 40, 20 to 300, 60 of a 640 by 480
    /// window at 16, 8.
    fn plain() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(ESP, FROM_PLAIN).put_u32(ESP + PLAIN_RETURN_FROM_ESP, SITE);
        for (n, word) in [0, 0, UNITS, 1f32.to_bits(), 0, 0, 0].into_iter().enumerate() {
            m.put_u32(ESP + 4 + 4 * n as u32, word);
        }
        for (n, unit) in [u32::from(b'h'), u32::from(b'i'), 0].into_iter().enumerate() {
            m.put_u32(UNITS + 4 * n as u32, unit);
        }
        for (i, v) in [20i16, 40, 60, 300].into_iter().enumerate() {
            m.put_u16(RECT + 2 * i as u32, v as u16);
        }
        for (i, v) in [8u16, 16, 488, 656, 32, 48, 464, 624].into_iter().enumerate() {
            m.put_u16(hud::WINDOW + 2 * i as u32, v);
        }
        m.put_u32(0x004e_6948, 0).put_u8(0x0048_5ac2, 0);
        m.put_u8(TEXT_OFF, 0).put_u16(QUADS_OFF, 0).put_u8(CACHE_READY, 1).put_u32(GLYPH_BITMAP, 0x9000).put_u16(DRAW_COUNT, 0);
        m.put_u32(FONT, 6).put_u32(WRAP, 0).put_u16(LIMIT, u16::MAX).put_u32(JUSTIFY, 0);
        m.put_u16(TABS, 0).put_u16(INDENTS[0], 0).put_u16(INDENTS[1], 0);
        for i in 0..4 {
            m.put_f32(COLOUR + 4 * i, 1.0).put_f32(SHADOW + 4 * i, if i == 0 { 1.0 } else { 0.0 });
        }
        m.put_u8(SHADOW_ON, 1);
        m.put_u32(BLEND_SOURCE, 0x302).put_u32(BLEND_DEST, 0x303).put_u32(BLEND_EQUATION, 0x8006);
        m
    }

    fn call(m: &FakeGuest) -> StringCall {
        StringCall::read(m, ESP, 0, RECT).unwrap()
    }

    #[test]
    fn a_plain_string_is_laid_out_with_each_glyphs_shadow_first() {
        let m = plain();
        let call = call(&m);
        assert_eq!(call.site, SITE, "0x0001fa50's caller");
        let run = lay_out(&m, &call, &Cells).unwrap();
        assert_eq!(run.font, 6);
        assert_eq!(run.origin, [16.0, 8.0]);
        assert_eq!(run.blend, OverlayBlend::On { source: 0x302, dest: 0x303, equation: 0x8006 });
        let h = GlyphQuad { index: u32::from(b'h'), rect: [40.0, 22.0, 48.0, 32.0], colour: 0xffff_ffff };
        let i = GlyphQuad { index: u32::from(b'i'), rect: [50.0, 22.0, 58.0, 32.0], colour: 0xffff_ffff };
        let shadow = |q: GlyphQuad| GlyphQuad { rect: q.rect.map(|v| v + 1.0), colour: 0xff00_0000, ..q };
        assert_eq!(run.quads, [shadow(h), h, shadow(i), i]);
        // With no rectangle, the frame less the window's corner.
        let framed = lay_out(&m, &StringCall { rect: 0, ..call }, &Cells).unwrap();
        assert_eq!(framed.quads[1].rect, [32.0, 26.0, 40.0, 36.0]);
    }

    #[test]
    fn cache_progress_reads_the_localized_label_and_draws_at_the_retail_offset() {
        let mut m = plain();
        let put_text = |m: &mut FakeGuest, at, text: &str| {
            for (i, unit) in text.encode_utf16().chain([0]).enumerate() {
                m.put_u16(at + 2 * i as u32, unit);
            }
        };
        m.put_u32(0x0022_3378, 0x3000).put_u32(0x3001, 0x3100);
        put_text(&mut m, 0x3100, "界");
        put_text(&mut m, 0x0045_74fc, " %d%%");
        m.put_f32(0x0044_5420, 100.0).put_f32(0x3400, 0.375);
        m.put_u32(0x0046_86cc, 0x3500).put_f32(0x3500, 1.0);
        m.put_u32(0x0046_86d4, 0x3510).put_f32(0x3510, 0.5);
        m.put_f32(0x0045_df00, 0.75);
        for at in [0x0045_e514, 0x0045_e510, 0x0045_e50c] { m.put_f32(at, 0.0); }
        for (i, n) in [6u16, 12, 478, 628].into_iter().enumerate() { m.put_u16(0x0048_5a92 + 2 * i as u32, n); }
        let call = progress::prepare(&mut m, 1, 0x3400, 0x3600).unwrap().unwrap();
        let run = lay_out(&m, &call, &Cells).unwrap();
        assert_eq!(run.font, 3);
        let foreground: Vec<_> = run.quads.iter().skip(1).step_by(2).map(|q| q.index as u16).collect();
        assert_eq!(String::from_utf16(&foreground).unwrap(), "界 37%");
        assert_eq!(run.quads[0].colour, 0x7f00_0000);
        assert_eq!(run.quads[1].colour, 0xffbf_bfbf);
        assert_eq!(run.quads[1].rect, [295.0, 208.0, 303.0, 218.0]);
    }

    const ALL: u32 = 0x5000;
    const GATE: u32 = 0x5800;

    /// The messages routine's first-line draw with the prompt up: the call
    /// through the wrapper `0x0001fa30` from `0x0024d2f3`, user 0's
    /// prompt shown with its text, no objective and no help.
    fn prompt_up() -> FakeGuest {
        let mut m = plain();
        m.put_u32(ESP + PLAIN_RETURN_FROM_ESP, WRAPPER_RETURN);
        m.put_u32(ESP + PLAIN_RETURN_FROM_ESP + 4 + WRAPPER_ARGUMENTS, FIRST_LINE);
        m.map(ALL, 0x2000);
        m.put_u32(USER_HUDS, ALL).put_u32(DRAW_USER, 0).put_u32(HUD_GATE, GATE).put_u8(GATE + HELP_GATE, 1);
        m.put_u8(ALL + PROMPT_SHOWN, 1).put_u32(ALL + PROMPT_ID, 0).put_u16(ALL + PROMPT_TEXT, u16::from(b'H'));
        m
    }

    /// The first-line draw is the prompt only when the routine fell through
    /// the objective and the help text to it, and only at that call.
    #[test]
    fn the_messages_first_line_is_the_prompt_only_when_the_routine_picked_it() {
        let m = prompt_up();
        let call = call(&m);
        assert_eq!(call.caller, FIRST_LINE);
        assert!(is_prompt(&m, &call));
        assert!(lay_out(&m, &call, &Cells).unwrap().prompt, "the run carries it to the host");
        // Another caller of the wrapper (a notification, a widget) is not.
        assert!(!is_prompt(&m, &StringCall { caller: 0x0024_d4a1, ..call }));
        assert!(!is_prompt(&plain(), &StringCall { caller: FIRST_LINE, ..call }), "no prompt state");
        let mut hidden = prompt_up();
        hidden.put_u8(ALL + PROMPT_SHOWN, 0);
        assert!(!is_prompt(&hidden, &call), "not shown");
        let mut objective = prompt_up();
        objective.put_u32(ALL + OBJECTIVE, 7).put_u16(ALL + OBJECTIVE_TIME, 30);
        assert!(!is_prompt(&objective, &call), "the objective is the first line");
        let mut help = prompt_up();
        help.put_u32(ALL + HELP, 5);
        assert!(!is_prompt(&help, &call), "the help text is the first line");
        let mut off = prompt_up();
        off.put_u8(GATE + HELP_GATE, 0).put_u32(ALL + HELP, 5);
        assert!(is_prompt(&off, &call), "help text is off: the prompt");
        // A plain string from anywhere else is no prompt.
        assert!(!lay_out(&plain(), &StringCall::read(&plain(), ESP, 0, RECT).unwrap(), &Cells).unwrap().prompt);
    }

    #[test]
    fn what_the_layout_does_not_read_is_refused_by_name() {
        let base = plain();
        let call = call(&base);
        let refusal = |change: &dyn Fn(&mut FakeGuest, &mut StringCall)| {
            let mut m = plain();
            let mut c = call;
            change(&mut m, &mut c);
            lay_out(&m, &c, &Cells).unwrap_err()
        };
        assert_eq!(refusal(&|_, c| c.keep = 1), "hud");
        assert_eq!(refusal(&|_, c| c.end = 0x10), "end");
        assert_eq!(refusal(&|_, c| c.leading = 2), "leading");
        assert_eq!(refusal(&|_, c| c.scale = 0.5), "scale");
        assert_eq!(refusal(&|_, c| c.extra = [0, 4]), "extra");
        assert_eq!(refusal(&|m, _| { m.put_u32(FONT, 0x1_0000); }), "font");
        assert_eq!(refusal(&|m, _| { m.put_u16(TABS, 2); }), "tabs");
        assert_eq!(refusal(&|m, _| { m.put_u16(INDENTS[1], 4); }), "indent");
        assert_eq!(refusal(&|m, _| { m.put_u16(LIMIT, 3); }), "limit");
        assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, 0); }), "empty");
        assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, 0x1_0041); }), "string");
        assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, 9); }), "tab");
        assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, 0xe200); }), "icon");
        for icon in (0xe2a0..=0xe2a8).chain(0xe2b0..=0xe2b7).chain(0xe2c0..=0xe2fe) {
            assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, icon); }), "shape");
        }
        for unused in [0xe2af, 0xe2b8, 0xe2bf, 0xe2ff] {
            assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, unused); }), "icon");
        }
        // A button glyph the host's fonts do not lay out.
        assert_eq!(refusal(&|m, _| { m.put_u32(UNITS, 0xe100); }), "shape");
        assert_eq!(refusal(&|m, _| { m.put_f32(COLOUR + 4, 2.0); }), "colour");
        // Past the rectangle with no wrap: the line does not break, the
        // glyphs are drawn where they fall.
        let mut m = plain();
        m.put_u16(RECT + 6, 45);
        assert!(lay_out(&m, &call, &Cells).is_ok());
        // A wrapping string is shaped in its own rectangle.
        let mut m = plain();
        m.put_u32(WRAP, 1).put_u16(RECT + 6, 45);
        assert!(lay_out(&m, &call, &Cells).is_ok());
    }

    /// Fonts that lay a button out as a character, its glyph index its unit.
    struct Buttons;

    impl UiText for Buttons {
        fn shape(&self, font: u16, text: &[u16], rect: [f32; 4], justify: Justify) -> Option<Vec<frame_scene::OverlayGlyph>> {
            Cells.shape(font, text, rect, justify)
        }

        fn shape_buttons(&self, font: u16, text: &[u16], rect: [f32; 4], justify: Justify) -> Option<Vec<frame_scene::OverlayGlyph>> {
            Cells.shape(font, text, rect, justify)
        }

        fn glyph(&self, _: u16, unit: u16) -> Option<u32> {
            Some(u32::from(unit))
        }
    }

    /// A button prompt ("hi" and a button) is laid out, not refused: a
    /// coloured button (0xe100) is white at the string's alpha (its glyph
    /// holds its own colours), a stick (0xe106) takes the string's.
    #[test]
    fn a_button_glyph_is_laid_out_as_a_character() {
        for (button, colour) in [(0xe100u32, 0xffff_ffffu32), (0xe106, 0xffff_0000)] {
            let mut m = plain();
            m.put_u32(UNITS + 8, button).put_u32(UNITS + 12, 0);
            m.put_f32(COLOUR + 8, 0.0).put_f32(COLOUR + 12, 0.0);
            let run = lay_out(&m, &call(&m), &Buttons).unwrap();
            assert_eq!(run.quads.len(), 6);
            // The shadow comes first, the glyph last.
            assert_eq!(run.quads[5].index, button);
            assert_eq!(run.quads[5].colour, colour, "{button:#x}");
        }
        // Without host button glyphs it is a named refusal, not a panic.
        let mut m = plain();
        m.put_u32(UNITS + 8, 0xe100).put_u32(UNITS + 12, 0);
        assert_eq!(lay_out(&m, &call(&m), &Cells).unwrap_err(), "shape");
    }

    #[test]
    fn the_entry_returns_where_the_guest_does_and_counts_as_it_does() {
        let go = |m: &mut FakeGuest| enter(m, ESP, 0, RECT, Some(&Cells));
        let draws = |m: &FakeGuest| m.u16(DRAW_COUNT).unwrap();
        // Text off or the quads off: back before the count.
        let offs: [fn(&mut FakeGuest); 2] = [|m| { m.put_u8(TEXT_OFF, 1); }, |m| { m.put_u16(QUADS_OFF, 1); }];
        for off in offs {
            let mut m = plain();
            off(&mut m);
            assert_eq!(go(&mut m), Ok(Entry::Off));
            assert_eq!(draws(&m), 0);
        }
        // The cache not ready or not made, or no units: counted, nothing drawn.
        let nothings: [fn(&mut FakeGuest); 3] = [
            |m| { m.put_u8(CACHE_READY, 0); },
            |m| { m.put_u32(GLYPH_BITMAP, 0); },
            |m| { m.put_u32(UNITS, 0); },
        ];
        for nothing in nothings {
            let mut m = plain();
            nothing(&mut m);
            assert_eq!(go(&mut m), Ok(Entry::Nothing));
            assert_eq!(draws(&m), 1);
        }
        let mut m = plain();
        let laid = lay_out(&m, &call(&m), &Cells).unwrap();
        assert_eq!(go(&mut m), Ok(Entry::Draw(laid)));
        assert_eq!(go(&mut m).map(|_| draws(&m)), Ok(2));
    }

    /// The cut `0x0001f0ca` hands the line renderer: the window's whole
    /// size, or the clip rectangle with its top and left no less than 0
    /// and its bottom and right no more than the window's.
    #[test]
    fn the_cut_is_the_window_or_the_clip_inside_it() {
        let window = [8, 16, 488, 656];
        assert_eq!(cut(window, None), [0, 0, 480, 640]);
        assert_eq!(cut(window, Some([-3, -9, 700, 900])), [0, 0, 480, 640]);
        assert_eq!(cut(window, Some([21, 45, 100, 300])), [21, 45, 100, 300]);
        assert_eq!(cut([240, 0, 480, 640], Some([10, 10, 400, 400])), [10, 10, 240, 400], "a lower split view");
    }

    /// A glyph past the cut is drawn cut (`0x0013f700`), not refused: one
    /// with something left keeps its quad and the host scissors it to the
    /// cut, its shadow to the cut one pixel right and down; one with
    /// nothing left is left out with its shadow.
    #[test]
    fn a_glyph_past_the_cut_is_cut_and_one_wholly_out_is_left_out() {
        // "hi" from 4 left of the window: the h is cut, the i whole.
        let mut m = plain();
        m.put_u16(RECT + 2, 0xfffc);
        let run = lay_out(&m, &call(&m), &Cells).unwrap();
        assert_eq!(run.quads.len(), 4);
        assert_eq!(run.quads[1].rect, [-4.0, 22.0, 4.0, 32.0]);
        assert_eq!(run.clip, [0.0, 0.0, 640.0, 480.0]);
        assert!(run.shadowed);
        assert_eq!(run.cut_of(0), [1.0, 1.0, 641.0, 481.0], "the shadow's");
        assert_eq!(run.cut_of(1), run.clip, "the glyph's");
        // A clip rectangle (EAX): the h, 40 to 48, has nothing left right of
        // 49, so it and its shadow are left out.
        const CLIP: u32 = 0x3900;
        let mut m = plain();
        for (i, v) in [25i16, 49, 100, 700].into_iter().enumerate() {
            m.put_u16(CLIP + 2 * i as u32, v as u16);
        }
        let c = StringCall { clip: CLIP, ..call(&m) };
        let run = lay_out(&m, &c, &Cells).unwrap();
        assert_eq!(run.clip, [49.0, 25.0, 640.0, 100.0]);
        let indices: Vec<u32> = run.quads.iter().map(|q| q.index).collect();
        assert_eq!(indices, [u32::from(b'i'); 2]);
        // An empty cut draws nothing.
        m.put_u16(CLIP + 6, 30);
        assert!(lay_out(&m, &c, &Cells).unwrap().quads.is_empty());
        // Without a shadow every quad is a glyph and takes the cut itself.
        let mut m = plain();
        m.put_u8(SHADOW_ON, 0);
        let run = lay_out(&m, &call(&m), &Cells).unwrap();
        assert!(!run.shadowed);
        assert_eq!(run.cut_of(0), run.clip);
    }

    #[test]
    fn a_string_the_layout_does_not_read_names_its_cause_and_site() {
        let mut m = plain();
        m.put_u16(TABS, 2);
        assert_eq!(enter(&mut m, ESP, 0, RECT, Some(&Cells)), Err(format!("tabs (from {SITE:#x})")));
        let mut m = plain();
        assert_eq!(enter(&mut m, ESP, 0, RECT, None), Err(format!("no fonts (from {SITE:#x})")));
    }
}
