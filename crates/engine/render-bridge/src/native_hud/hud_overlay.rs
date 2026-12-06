//! Reads the final widget inputs and image at the shader quad before Begin.

use guest_layout::memory::GuestMemory;
use scene_extract::hud;

use super::ui_overlay::text::tokens;

/// Material inputs at the completed shader quad, after the guest has selected
/// the widget image and evaluated its (possibly animated) shader parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudTagQuad {
    pub bitmap: u32,
    pub image: u16,
    pub shader: u32,
    pub hud_input: [f32; 4],
    /// A HUD item's quad ([`tag_quad`]: a bitmap widget, the training
    /// frame, a navpoint, waypoint or indicator), not a menu shader
    /// bitmap's ([`menu_shader_quad`]) or a text widget's.
    pub widget: bool,
    /// A tracked marker's quad (a navpoint's arrow or outline, a
    /// waypoint, [`super::kept::OverlayKind`]): the game placed it at the
    /// projection of a world point, which the headset draw stands in the
    /// world again (`OverlayItem::marker`).
    pub tracked: bool,
}

pub const MATERIAL_INPUTS: u32 = 0x004e_6980;

/// The values installed by the guest for the current widget layer.
pub fn inputs(mem: &dyn GuestMemory) -> Option<[f32; 4]> {
    four(mem, MATERIAL_INPUTS)
}

/// The menu shader bitmap's quad call returns here: its draw `0x002b11c9`
/// calls `0x0022a664` at `0x002b12ae` with the definition's bitmap
/// (`+0x10`), image (`+0x0a`) and shader (`+0x18`) (Code, `h2 disasm`).
pub const MENU_SHADER_RETURN: u32 = 0x002b_12b3;
/// The UI's globals: before the quad, `0x002b123e` copies the widget's
/// four shader inputs (`+0x74`) through `0x001392f8` to `+0x1c0` of the
/// block this points at.
pub const UI_GLOBALS: u32 = 0x0051_0c4c;
pub const UI_INPUTS: u32 = 0x1c0;

/// The four values at `at`.
fn four(mem: &dyn GuestMemory, at: u32) -> Option<[f32; 4]> {
    let mut v = [0.0; 4];
    for (i, value) in v.iter_mut().enumerate() {
        *value = f32::from_bits(mem.u32(at.checked_add(4 * i as u32)?).ok()?);
    }
    Some(v)
}

/// The UI's shader inputs as the menu shader bitmap's draw left them.
pub fn ui_inputs(mem: &dyn GuestMemory) -> Option<[f32; 4]> {
    let globals = mem.u32(UI_GLOBALS).ok()?;
    if globals == 0 {
        return None;
    }
    four(mem, globals.checked_add(UI_INPUTS)?)
}

/// The quad call's bitmap, image and shader arguments, when it names both.
fn arguments(mem: &dyn GuestMemory, frame: u32) -> Option<(u32, u16, u32)> {
    let bitmap = mem.u32(frame.checked_add(8)?).ok()?;
    let image = u16::try_from(mem.u32(frame.checked_add(12)?).ok()?).ok()?;
    let shader = mem.u32(frame.checked_add(16)?).ok()?;
    (bitmap != u32::MAX && shader != u32::MAX).then_some((bitmap, image, shader))
}

/// The HUD's calls of the shader quad whose kind is known
/// ([`super::kept::quad_kind`]: the bitmap widgets, the training frame,
/// the navpoints' arrows, outlines and markers, the indicator); the menus'
/// is [`menu_shader_quad`], and any other caller keeps the UI fan path.
/// The four `hud_input` values are the widget helper's (`0x0022b380`);
/// another caller's quad reads what they hold, as its shader does.
pub fn tag_quad(mem: &dyn GuestMemory, frame: u32) -> Option<HudTagQuad> {
    let caller = mem.u32(frame.checked_add(4)?).ok()?;
    if super::kept::quad_kind(caller) == super::kept::OverlayKind::Other {
        return None;
    }
    let (bitmap, image, shader) = arguments(mem, frame)?;
    let hud_input = inputs(mem)?;
    let tracked = matches!(super::kept::quad_kind(caller), super::kept::OverlayKind::Navpoint | super::kept::OverlayKind::Waypoint);
    Some(HudTagQuad { bitmap, image, shader, hud_input, widget: true, tracked })
}

/// A menu shader bitmap widget's quad (type 9): its definition's bitmap,
/// image and shader, and the UI's inputs in the `hud_input` slot. Its
/// combiner and constants are taken at the draw as a HUD widget's are.
pub fn menu_shader_quad(mem: &dyn GuestMemory, frame: u32) -> Option<HudTagQuad> {
    if mem.u32(frame.checked_add(4)?).ok()? != MENU_SHADER_RETURN {
        return None;
    }
    let (bitmap, image, shader) = arguments(mem, frame)?;
    let hud_input = ui_inputs(mem)?;
    Some(HudTagQuad { bitmap, image, shader, hud_input, widget: false, tracked: false })
}

/// A pointer to the record whose `+0x3fc` is the datum of the `unic` tag
/// the HUD's strings come from (`0x13925f`).
const STRINGS_OWNER: u32 = 0x0051_0c94;
const OWNER_UNIC: u32 = 0x3fc;
/// The tag instance table (`0x10` bytes each, tag data at `+8`) and the
/// language index (`-1` until the lookup first picks one, `0x1a0188`).
const TAG_TABLE: u32 = 0x004e_3b44;
const TAG_STRIDE: u32 = 0x10;
const TAG_DATA: u32 = 8;
const LANGUAGE: u32 = 0x0047_ff38;
/// The globals tag's data, whose locale records are the string tables.
const GLOBALS: u32 = 0x004e_034c;
/// A `unic`'s `(start, count)` pair of `i16`s per language, from its `+0x10`.
const RANGES: u32 = 0x10;
/// The text widget's string ID (`+0x28`, `0x22a97e`).
pub const WIDGET_STRING: u32 = 0x28;
/// The string draw's replacements (`0x22d2ee`): 18 entries, each a wide
/// pattern pointer and the character that takes its place.
const REPLACEMENTS: u32 = 0x0044_a3f0;
const REPLACEMENT_COUNT: u32 = 18;
const REPLACEMENT_STRIDE: u32 = 8;
/// The characters the draw looks up in its glyph table
/// (`0x22d318`..`0x22d32a`).
const SUBSTITUTED: std::ops::RangeInclusive<u16> = 0xe000..=0xf8ff;
/// The glyph table (`0x22d336`): 131 entries of a character, the handler
/// that writes what takes its place (the player's control for an action,
/// a name) or none, and its name.
const GLYPHS: u32 = 0x0047_0204;
const GLYPH_COUNT: u32 = 131;
const GLYPH_STRIDE: u32 = 12;
/// The handler of the controls bound to an action, and of a stick's frame.
const BOUND_CONTROL: u32 = 0x0022_dcbc;
const STICK_FRAME: u32 = 0x0022_e1ed;
/// The user the view is drawn for, each controller's 0x1c bytes of
/// bindings (its 16 actions' buttons from `+8`) and the clock a stick's
/// frame is taken from.
const VIEW_USER: u32 = 0x004b_9ed8;
const BINDINGS: u32 = 0x0051_ea18;
const BINDING_BYTES: u32 = 0x1c;
const FRAME_CLOCK: u32 = 0x0054_d5b8;

/// `0x0022e1ed`: the frame of the left (`0xe459`) or right (`0xe45a`)
/// stick's press, three to each 500 of the clock.
fn stick_frame(mem: &dyn GuestMemory, token: u16) -> Option<u16> {
    let frame = match mem.u32(FRAME_CLOCK).ok()? % 500 {
        0..=0xa5 => 0,
        0xa6..=0x14c => 1,
        _ => 2,
    };
    Some(match token {
        0xe459 => 0xe12c + frame,
        0xe45a => 0xe12f + frame,
        _ => u16::from(b'?'),
    })
}

/// `0x0022dcbc`: the button the view's player has bound to the action
/// of `token` (`0xe446`..`0xe455`: actions 0 to 15; `0xe45e`: one of two
/// triggers by the binding byte `+0xf`). `?` with no player, nothing with
/// no controller.
fn bound_control(mem: &dyn GuestMemory, token: u16) -> Option<Vec<u16>> {
    let Some(player) = hud::player_record(mem, mem.u32(VIEW_USER).ok()?)? else { return Some(vec![u16::from(b'?')]) };
    let controller = mem.u32(player.checked_add(0x24)?).ok()?;
    if controller == u32::MAX {
        return Some(Vec::new());
    }
    let bindings = mem.bytes(BINDINGS.checked_add(controller.checked_mul(BINDING_BYTES)?)?, BINDING_BYTES as usize).ok()?;
    let button = match token {
        0xe45e if bindings[0xf] == 7 => 6,
        0xe45e => 7,
        _ => bindings[8 + usize::from(token.checked_sub(0xe446).filter(|&action| action < 16)?)],
    };
    Some(vec![match button {
        0..=13 => 0xe100 + u16::from(button),
        14 => stick_frame(mem, 0xe459)?,
        15 => stick_frame(mem, 0xe45a)?,
        _ => u16::from(b'?'),
    }])
}

/// A glyph-table handler no Rust body is ported for: its character and
/// the name the table gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unported {
    pub unit: u16,
    pub name: &'static str,
}

/// What the glyph table's `handler` writes in place of `token`
/// (`0x0022d43b`): the view's controls and stick here, the other bodies
/// the menus' (`ui_overlay::text::tokens`: names, variant, scoreboard,
/// clocks). `Ok(None)`: the body's reads fault. `Err`: no body is ported.
fn handled(mem: &dyn GuestMemory, token: u16, handler: u32) -> Result<Option<Vec<u16>>, Unported> {
    use super::ui_overlay::Ro;

    match handler {
        BOUND_CONTROL => Ok(bound_control(mem, token)),
        STICK_FRAME => Ok(stick_frame(mem, token).map(|frame| vec![frame])),
        _ => match tokens::try_write(&Ro(mem), token, handler) {
            Ok(Some(text)) => Ok(Some(text)),
            Ok(None) => Err(Unported { unit: token, name: tokens::name(token) }),
            Err(_) => Ok(None),
        },
    }
}

/// The lookup's output holds 0xff units (`0x1a0379`).
const MAX_UNITS: usize = 0xff;

/// Why [`localized`] has no string: a read the lookup cannot make, or a
/// token whose body is not ported. The walk panics with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoString {
    /// What was not readable: `language` (none chosen yet), `tables`,
    /// `utf8` or `plane` (a character outside the basic plane).
    Unread(&'static str),
    /// A glyph-table token with no Rust body, or whose reads fault.
    Unported(Unported),
}

impl std::fmt::Display for NoString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoString::Unread(what) => write!(f, "string: {what} not read"),
            NoString::Unported(Unported { unit, name }) => write!(f, "string: token {name} ({unit:#x}) not read"),
        }
    }
}

/// A text widget's localized string as the game's string tables hold it
/// (`0x22a97b`: `0x13925f` finds the string ID `key` in the language's
/// range of the HUD's `unic`, `0x140440` decodes its UTF-8). The string
/// is empty, as in the game, with no string owner or no `unic` (`0x13925f`
/// returns with its buffer cleared), for the ID 0 or one the tables lack,
/// or while the language's table is not loaded. `Err` when the lookup is
/// not ready (no language chosen), for a character outside the basic
/// plane or text that is not UTF-8, and for a token whose body is not
/// ported or reads memory that is not there ([`substituted`]).
pub fn localized(mem: &dyn GuestMemory, key: u32) -> Result<String, NoString> {
    crate::sim_view::with_sim_owned(mem, |mem| localized_over(mem, key))
}

/// [`localized`] over `mem` as it is: the controls tokens read the view's
/// player through it, so `localized` shows the sim's players first.
fn localized_over(mem: &dyn GuestMemory, key: u32) -> Result<String, NoString> {
    let units = looked_up(mem, key)?;
    let units = substituted(mem, units)?;
    Ok(String::from_utf16_lossy(&units))
}

/// The string `key` in the language's table as UTF-16, before the string
/// draw's changes.
fn looked_up(mem: &dyn GuestMemory, key: u32) -> Result<Vec<u16>, NoString> {
    use guest_layout::locale::{LocaleTable, StringId};

    let tables = NoString::Unread("tables");
    let owner = mem.u32(STRINGS_OWNER).map_err(|_| tables)?;
    if owner == 0 || key == 0 {
        return Ok(Vec::new());
    }
    let datum = mem.u32(owner.checked_add(OWNER_UNIC).ok_or(tables)?).map_err(|_| tables)?;
    if datum == u32::MAX {
        return Ok(Vec::new());
    }
    let language = mem.u32(LANGUAGE).map_err(|_| tables)?;
    if language == u32::MAX {
        return Err(NoString::Unread("language"));
    }
    let tags = mem.u32(TAG_TABLE).map_err(|_| tables)?;
    let instance = tags.checked_add((datum & 0xffff).checked_mul(TAG_STRIDE).ok_or(tables)?).ok_or(tables)?;
    let data = mem.u32(instance.checked_add(TAG_DATA).ok_or(tables)?).map_err(|_| tables)?;
    let range = data.checked_add(RANGES).and_then(|r| r.checked_add(language.checked_mul(4)?)).ok_or(tables)?;
    let start = i32::from(mem.u16(range).map_err(|_| tables)? as i16);
    let count = i32::from(mem.u16(range.checked_add(2).ok_or(tables)?).map_err(|_| tables)? as i16);
    let table = LocaleTable::in_globals(mem.u32(GLOBALS).map_err(|_| tables)?, language);
    if !table.is_loaded(mem).map_err(|_| tables)? {
        return Ok(Vec::new());
    }
    let at = table.find(mem, start, count, StringId(key)).map_err(|_| tables)?;
    let mut bytes = Vec::new();
    for offset in 0..4 * MAX_UNITS as u32 {
        match mem.u8(at.checked_add(offset).ok_or(tables)?).map_err(|_| tables)? {
            0 => break,
            b => bytes.push(b),
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| NoString::Unread("utf8"))?;
    let mut units: Vec<u16> = text.chars().map(|c| u16::try_from(u32::from(c)).ok()).collect::<Option<_>>().ok_or(NoString::Unread("plane"))?;
    units.truncate(MAX_UNITS);
    Ok(units)
}

/// The string draw's changes to `units` (`0x22d2ee`, on a buffer of 0x100
/// units). At each unit in turn: a character of the glyph table with a
/// handler is replaced by what the handler writes ([`handled`]; `Err`
/// when that is not read); otherwise the last replacement pattern that
/// starts there is replaced by its character. Either is made only when
/// the result fits. A button glyph with no handler stays a character of
/// the string.
fn substituted(mem: &dyn GuestMemory, mut units: Vec<u16>) -> Result<Vec<u16>, NoString> {
    let tables = NoString::Unread("tables");
    let mut patterns = Vec::new();
    for entry in 0..REPLACEMENT_COUNT {
        let at = REPLACEMENTS + entry * REPLACEMENT_STRIDE;
        let pattern = mem.u32(at).map_err(|_| tables)?;
        let mut wide = Vec::new();
        for unit in 0..16 {
            match mem.u16(pattern.checked_add(2 * unit).ok_or(tables)?).map_err(|_| tables)? {
                0 => break,
                u => wide.push(u),
            }
        }
        // An empty pattern or a null character is not the table's.
        let with = mem.u16(at + 4).ok().filter(|&c| c != 0 && !wide.is_empty() && wide.len() < 16).ok_or(tables)?;
        patterns.push((wide, with));
    }
    let mut at = 0;
    while at < units.len() {
        let unit = units[at];
        let mut handler = 0;
        if SUBSTITUTED.contains(&unit) {
            for entry in 0..GLYPH_COUNT {
                let glyph = GLYPHS + entry * GLYPH_STRIDE;
                if mem.u32(glyph).map_err(|_| tables)? == u32::from(unit) {
                    handler = mem.u32(glyph + 4).map_err(|_| tables)?;
                    break;
                }
            }
        }
        if handler != 0 {
            let not_read = || NoString::Unported(Unported { unit, name: tokens::name(unit) });
            let put = handled(mem, unit, handler).map_err(NoString::Unported)?.ok_or_else(not_read)?;
            // The draw steps one unit on whatever it wrote, over the unit
            // that moved into the token's place; for the last unit that is
            // the terminator the move leaves behind, so the string ends.
            if units.len() - 1 + put.len() <= MAX_UNITS {
                drop(units.splice(at..=at, put));
            }
            at += 1;
            continue;
        }
        let hit = patterns.iter().rev().find(|(wide, _)| units[at..].starts_with(wide));
        if let Some(&(ref wide, with)) = hit {
            if units.len() + 1 - wide.len() <= MAX_UNITS {
                drop(units.splice(at..at + wide.len(), [with]));
            }
        }
        at += 1;
    }
    Ok(units)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn shield_layer_reads_its_image_and_evaluated_inputs() {
        let mut m = FakeGuest::new();
        let frame = 0x2000;
        m.put_u32(frame + 4, 0x22b561).put_u32(frame + 8, 0xaa00_0001)
            .put_u32(frame + 12, 1).put_u32(frame + 16, 0xbb00_0002);
        for (i, value) in [0.25, 0.5, -1.0, 2.0].into_iter().enumerate() {
            m.put_f32(MATERIAL_INPUTS + 4 * i as u32, value);
        }
        let quad = tag_quad(&m, frame).unwrap();
        assert_eq!((quad.bitmap, quad.image, quad.shader), (0xaa00_0001, 1, 0xbb00_0002));
        assert_eq!(quad.hud_input, [0.25, 0.5, -1.0, 2.0]);
        assert!(quad.widget);
        m.put_u32(frame + 12, u32::MAX);
        assert!(tag_quad(&m, frame).is_none());
        m.put_u32(frame + 12, 1).put_u32(frame + 4, 0x1234);
        assert!(tag_quad(&m, frame).is_none());
    }

    /// The navpoint's arrow, the waypoint marker, the training frame and
    /// the indicator are HUD quads too; a menu's shader bitmap is not.
    #[test]
    fn every_hud_caller_of_the_shader_quad_is_a_tag_quad() {
        let mut m = FakeGuest::new();
        let frame = 0x2000;
        m.put_u32(frame + 8, 0xaa00_0001).put_u32(frame + 12, 0).put_u32(frame + 16, 0xbb00_0002);
        for i in 0..4 {
            m.put_f32(MATERIAL_INPUTS + 4 * i, 1.0);
        }
        for caller in [0x24eca5, super::super::kept::WAYPOINT_QUAD_RETURN, 0x1e936f, super::super::kept::INDICATOR_QUAD_RETURN] {
            m.put_u32(frame + 4, caller);
            let quad = tag_quad(&m, frame).unwrap_or_else(|| panic!("{caller:#x}"));
            assert_eq!((quad.bitmap, quad.shader), (0xaa00_0001, 0xbb00_0002));
            assert!(quad.widget);
            // Only the navpoint's and the waypoint's are tracked markers.
            assert_eq!(quad.tracked, matches!(caller, 0x24eca5) || caller == super::super::kept::WAYPOINT_QUAD_RETURN, "{caller:#x}");
        }
        m.put_u32(frame + 4, MENU_SHADER_RETURN);
        assert!(tag_quad(&m, frame).is_none());
    }
    /// The guest's string lookup over invented tables: the language's
    /// range of the HUD's list, the locale record's entry by full string
    /// ID, its UTF-8 blob.
    fn tables() -> FakeGuest {
        let mut m = FakeGuest::new();
        let (owner, tags, unic, globals, blob) = (0x1000, 0x2000, 0x3000, 0x4000, 0x6000);
        m.put_u32(STRINGS_OWNER, owner).put_u32(owner + OWNER_UNIC, 0x8001_0002);
        m.put_u32(LANGUAGE, 1).put_u32(TAG_TABLE, tags).put_u32(GLOBALS, globals);
        m.put_u32(tags + 2 * TAG_STRIDE + TAG_DATA, unic);
        // Language 1 owns entries 1 to 2.
        m.put_u16(unic + RANGES + 4, 1).put_u16(unic + RANGES + 6, 2);
        // The locale record of language 1: three entries.
        let record = globals + 0x188 + 0x1c;
        let index = 0x5000;
        m.put_u32(record, index).put_u32(record + 4, blob).put_u32(record + 8, 3).put_u8(record + 0x18, 1);
        for (n, (id, offset)) in [(0x0300_0001, 0), (0x0500_0abc, 8), (0x0400_0def, 16)].into_iter().enumerate() {
            m.put_u32(index + 8 * n as u32, id).put_u32(index + 8 * n as u32 + 4, offset);
        }
        m.put(blob, b"zero\0").put(blob + 8, b"Ammo\0").put(blob + 16, "Zur\u{fc}ck\0".as_bytes());
        m.put_u8(guest_layout::locale::EMPTY_STRING, 0);
        // A replacement table of "[x]" to '#', then "[x" to '<' and "x]" to '>'.
        m.put(0x7000, &[b'[', 0, b'x', 0, b']', 0, 0, 0]).put(0x7010, &[b'[', 0, b'x', 0, 0, 0]).put(0x7020, &[b'x', 0, b']', 0, 0, 0]);
        for entry in 0..REPLACEMENT_COUNT {
            let (pattern, with) = [(0x7000, b'#'), (0x7010, b'<'), (0x7020, b'>')][entry.min(2) as usize];
            m.put_u32(REPLACEMENTS + entry * REPLACEMENT_STRIDE, pattern).put_u16(REPLACEMENTS + entry * REPLACEMENT_STRIDE + 4, u16::from(with));
        }
        // A glyph table of a button (0xe100, no handler) and a control (0xe409, a handler).
        m.map(GLYPHS, GLYPH_COUNT * GLYPH_STRIDE);
        m.put_u32(GLYPHS, 0xe100).put_u32(GLYPHS + GLYPH_STRIDE, 0xe409).put_u32(GLYPHS + GLYPH_STRIDE + 4, 0x0022_d456);
        m
    }

    #[test]
    fn a_localized_string_is_found_in_the_languages_range_by_its_full_id() {
        let mut m = tables();
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("Ammo".into()));
        assert_eq!(localized_over(&m, 0x0400_0def), Ok("Zur\u{fc}ck".into()));
        // Outside the language's range, or a different length byte, it is the empty string.
        assert_eq!(localized_over(&m, 0x0300_0001), Ok("".into()));
        assert_eq!(localized_over(&m, 0x0600_0abc), Ok("".into()));
        // No string ID, no owner or no list: the buffer `0x13925f` clears stays empty.
        assert_eq!(localized_over(&m, 0), Ok(String::new()));
        m.put_u32(0x1000 + OWNER_UNIC, u32::MAX);
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok(String::new()));
        m.put_u32(0x1000 + OWNER_UNIC, 0x8001_0002).put_u32(STRINGS_OWNER, 0);
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok(String::new()));
        // Not ready: no language yet.
        m.put_u32(STRINGS_OWNER, 0x1000).put_u32(LANGUAGE, u32::MAX);
        assert_eq!(localized_over(&m, 0x0500_0abc), Err(NoString::Unread("language")));
        // A table not loaded draws as the game's empty buffer.
        let mut m = tables();
        m.put_u8(0x4000 + 0x188 + 0x1c + 0x18, 0);
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("".into()));
    }

    #[test]
    fn the_string_draws_replacements_are_made_and_a_button_glyph_stays() {
        let mut m = tables();
        // A button with no handler, and one the table lacks, stay characters.
        m.put(0x6008, "A\u{e100}\u{e001}\0".as_bytes());
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("A\u{e100}\u{e001}".into()));
        // The last pattern that starts at a unit takes its place: "[x" here,
        // then "x]" does not start at the units left.
        m.put(0x6008, b"a[x]b\0");
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("a<]b".into()));
        m.put(0x6008, b"x][x\0");
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("><".into()));
    }

    /// The player's controller is the sim's: the guest's copy of the
    /// players is stale (it names no player for the view's user).
    #[test]
    fn a_controls_token_reads_the_sims_player_not_the_guests() {
        use crate::sim_view::{SimOwned, testing::{one_object, one_player}};
        let mut m = tables();
        let bindings = BINDINGS + 2 * BINDING_BYTES;
        m.map(bindings, BINDING_BYTES).put_u8(bindings + 9, 3);
        m.put_u32(VIEW_USER, 0).put_u32(0x004e_8c20, 0x8000).put_u32(0x8000 + 0xc, u32::MAX);
        assert_eq!(bound_control(&m, 0xe447), Some(vec![u16::from(b'?')]), "the stale copy has no player");
        let (table, _) = one_object(0x1234);
        // The player's controller `+0x24`: 2.
        let state = one_player(|bytes| bytes[0x24 - 2..0x28 - 2].copy_from_slice(&2u32.to_le_bytes()));
        let (pool, seats) = (sim_objects::PoolMem::new(&table), sim_players::PlayersMem::new(&state));
        let sim = SimOwned::over(&m, &pool, &seats);
        assert_eq!(bound_control(&sim, 0xe447), Some(vec![0xe103]), "the sim's player is on controller 2");
    }

    #[test]
    fn a_controls_token_is_the_button_the_views_player_bound() {
        let mut m = tables();
        m.put_u32(GLYPHS + 2 * GLYPH_STRIDE, 0xe447).put_u32(GLYPHS + 2 * GLYPH_STRIDE + 4, BOUND_CONTROL);
        m.put_u32(GLYPHS + 3 * GLYPH_STRIDE, 0xe45a).put_u32(GLYPHS + 3 * GLYPH_STRIDE + 4, STICK_FRAME);
        m.put(0x6008, "A\u{e447}\u{e45a}\0".as_bytes());
        let text = |m: &FakeGuest| localized_over(m, 0x0500_0abc);
        // No player: "?". The right stick's second frame of three.
        m.put_u32(VIEW_USER, u32::MAX).put_u32(FRAME_CLOCK, 500 + 0xa6);
        assert_eq!(text(&m), Ok("A?\u{e130}".into()));
        // User 0's player is slot 1, on controller 2, whose action 1 is button 3.
        m.put_u32(VIEW_USER, 0).put_u32(0x004e_8c20, 0x8000).put_u32(0x8000 + 0xc, 0xec70_0001);
        m.put_u32(0x004e_8c24, 0x8100).put_u32(0x8100 + 0x44, 0x9000);
        let (player, bindings) = (0x9000 + 0x21c, BINDINGS + 2 * BINDING_BYTES);
        m.map(player, 0x30).map(bindings, BINDING_BYTES);
        m.put_u32(player + 0x24, 2).put_u8(bindings + 9, 3);
        assert_eq!(text(&m), Ok("A\u{e103}\u{e130}".into()));
        // Buttons 14 and 15 are the sticks' frames; past 15 is "?".
        m.put_u8(bindings + 9, 15);
        assert_eq!(text(&m), Ok("A\u{e130}\u{e130}".into()));
        m.put_u8(bindings + 9, 16);
        assert_eq!(text(&m), Ok("A?\u{e130}".into()));
        // No controller: nothing takes the token's place, and the draw
        // steps over the unit that moved into it.
        m.put_u32(player + 0x24, u32::MAX);
        assert_eq!(text(&m), Ok("A\u{e45a}".into()));
        // Nothing in place of the string's last unit ends the string there.
        m.put(0x6008, "A\u{e447}\0".as_bytes());
        assert_eq!(text(&m), Ok("A".into()));
    }

    #[test]
    fn a_token_with_no_body_or_with_reads_that_fault_names_itself() {
        let mut m = tables();
        // The gametype's body (a menu's) reads memory this one lacks.
        m.put(0x6008, "A\u{e409}\0".as_bytes());
        assert_eq!(localized_over(&m, 0x0500_0abc), Err(NoString::Unported(Unported { unit: 0xe409, name: "gametype" })));
        // `live_ui_driver_clan_name` has no body in Rust.
        m.put_u32(GLYPHS + 2 * GLYPH_STRIDE, 0xe421).put_u32(GLYPHS + 2 * GLYPH_STRIDE + 4, 0x0022_d9b4);
        m.put(0x6008, "\u{e421}x\0".as_bytes());
        let why = localized_over(&m, 0x0500_0abc).unwrap_err();
        assert_eq!(why, NoString::Unported(Unported { unit: 0xe421, name: "live_ui_driver_clan_name" }));
        assert_eq!(why.to_string(), "string: token live_ui_driver_clan_name (0xe421) not read");
    }

    #[test]
    fn text_a_lookup_cannot_decode_is_named() {
        let mut m = tables();
        // A character past the basic plane, bytes that are not UTF-8.
        m.put(0x6008, "\u{1f600}\0".as_bytes());
        assert_eq!(localized_over(&m, 0x0500_0abc), Err(NoString::Unread("plane")));
        m.put(0x6008, &[0xff, 0]);
        assert_eq!(localized_over(&m, 0x0500_0abc), Err(NoString::Unread("utf8")));
        m.put(0x6008, b"[y\0");
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("[y".into()));
    }

    /// A multiplayer HUD's game timer: its string holds the round clock's
    /// token (`0xe423`, `0x0022da75`), which the menus' bodies write too.
    #[test]
    fn the_round_clock_token_is_the_time_left_while_the_round_is_on() {
        let mut m = tables();
        m.put_u32(GLYPHS + 2 * GLYPH_STRIDE, 0xe423).put_u32(GLYPHS + 2 * GLYPH_STRIDE + 4, 0x0022_da75);
        m.put_u32(0x004e_6948, 0x9000).put_u32(0x9008, 2).put_u32(0x004e_9ae8, 0xa000).put_u16(0xa0e0, 125);
        m.put(0x6008, "T \u{e423}\0".as_bytes());
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("T 2:05".into()));
        m.put_u16(0xa0e0, 9);
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("T  :09".into()), "no minutes: a space, as `0x00161be0` writes");
        // Not in a round it writes nothing, and at the string's end the string is empty.
        m.put_u32(0x9008, 1);
        m.put(0x6008, "\u{e423}\0".as_bytes());
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok(String::new()));
        m.put(0x6008, "\u{e423} s\0".as_bytes());
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok(" s".into()));
    }

    /// A multiplayer HUD's scoreboard line is the token alone (`0xe42f`,
    /// `0x0022da65`): empty with no score record, else the record's string.
    #[test]
    fn the_scoreboard_token_alone_is_the_records_string_or_empty() {
        let mut m = tables();
        m.put_u32(GLYPHS + 2 * GLYPH_STRIDE, 0xe42f).put_u32(GLYPHS + 2 * GLYPH_STRIDE + 4, 0x0022_da65);
        m.put(0x6008, "\u{e42f}\0".as_bytes());
        m.put_u32(0x0051_0c4c, 0x9000).put_u32(0x9000 + 0x1bc, 0);
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok(String::new()));
        m.put_u32(0x9000 + 0x1bc, 0xb000).put(0xb000 + 0x134, &[b'1', 0, b'0', 0, 0, 0]);
        assert_eq!(localized_over(&m, 0x0500_0abc), Ok("10".into()));
    }

    /// A menu shader bitmap's quad names its definition's bitmap, image and
    /// shader, and carries the UI's inputs, not the HUD's.
    #[test]
    fn a_menu_shader_bitmap_reads_its_arguments_and_the_uis_inputs() {
        let mut m = FakeGuest::new();
        let (frame, globals) = (0x2000, 0x7000);
        m.put_u32(frame + 4, MENU_SHADER_RETURN).put_u32(frame + 8, 0xaa00_0003)
            .put_u32(frame + 12, 2).put_u32(frame + 16, 0xbb00_0004)
            .put_u32(UI_GLOBALS, globals);
        for (i, value) in [0.75, 0.0, 1.0, -0.5].into_iter().enumerate() {
            m.put_f32(globals + UI_INPUTS + 4 * i as u32, value);
            m.put_f32(MATERIAL_INPUTS + 4 * i as u32, 9.0);
        }
        let quad = menu_shader_quad(&m, frame).unwrap();
        assert_eq!((quad.bitmap, quad.image, quad.shader), (0xaa00_0003, 2, 0xbb00_0004));
        assert_eq!(quad.hud_input, [0.75, 0.0, 1.0, -0.5]);
        assert!(!quad.widget);
        assert!(tag_quad(&m, frame).is_none(), "not a HUD widget's call");
        m.put_u32(frame + 16, u32::MAX);
        assert!(menu_shader_quad(&m, frame).is_none(), "no shader");
        m.put_u32(frame + 16, 0xbb00_0004).put_u32(UI_GLOBALS, 0);
        assert!(menu_shader_quad(&m, frame).is_none(), "no UI globals");
    }
}
