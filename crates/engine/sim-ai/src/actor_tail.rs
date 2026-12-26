//! The tail of the actors (lane 7): `1e4c70` to `1e54d0`. The lookups of an actor's character tag: eight blocks
//! picked by the actor's style, the block `1e51a0` picks by the actor's mode, the grenade and weapon
//! blocks by key, and the control link's kind switch (`1e54d0`).
//!
//! Every lookup walks the character's parent chain (`+0x8` of the tag, none at the end) and returns the element of the
//! nearest tag that has the block; retail returns its address in the tag data, here the element's bytes
//! (a `Vec<u8>` the caller reads fields of at the offsets of `crates/formats/tag-defs-data/defs/char.txt`).
//! A pick at or past a block's count is the block's first element, as retail does; a pick below zero reads
//! before the block, a gap that reads what retail reads there from guest memory (`crate::tags::retail`).

use sim_objects::character_physics::{SentinelLink, initialize_ground, initialize_sentinel};
use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::foreign;
use crate::fp;
use crate::tags::{CharBlock3c, CharWeapon};
use crate::tags::retail;
use crate::tags_l2::{CHAR_BLOCKS, CharImage, RawBlock};
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module. `1e53fe` is the walk inside `1e53e0`
/// (`actors::character_grenade_properties_get`), reached only by a jump from it.
pub const PORTS: &[Port] = &[
    (0x1e4c70, "actor_tail::character_definition_evasion_multi_properties_get"),
    (0x1e4d10, "actor_tail::character_definition_cover_multi_properties_get"),
    (0x1e4db0, "actor_tail::character_definition_search_multi_properties_get"),
    (0x1e4e50, "actor_tail::character_definition_presearch_multi_properties_get"),
    (0x1e4ef0, "actor_tail::character_definition_retreat_multi_properties_get"),
    (0x1e4f90, "actor_tail::character_definition_charge_multi_properties_get"),
    (0x1e5030, "actor_tail::character_definition_ready_multi_properties_get"),
    (0x1e50c0, "actor_tail::character_definition_idle_multi_properties_get"),
    (0x1e5160, "actor_tail::character_definition_look_properties_get"),
    (0x1e51a0, "actor_tail::actor_perception_properties_get"),
    (0x1e5240, "actor_tail::actor_weapon_properties_get"),
    (0x1e5300, "actor_tail::character_firing_pattern_properties_get"),
    (0x1e5380, "actor_tail::actor_grenade_properties_get"),
    (0x1e5450, "actor_tail::character_vehicle_properties_get"),
    (0x1e54d0, "actor_tail::f1e54d0"),
];

/// Functions of this module called from outside the AI (the hooks come in a later lane).
pub const ENTRIES: &[Entry] = &[];

/// A tag of a character's parent chain: its datum and its image when the views hold it as a character.
type Link<'a> = (u32, Option<&'a CharImage>);

/// The tags of `character`'s parent chain, nearest first. A tag the views do not hold as a character is
/// read as retail reads it, a character's words from whatever tag it is (its parent at `+8`); a chain
/// that loops ends, where retail walks it for ever. Each is a gap.
fn chain<'a>(cx: &'a AiCx, character: u32, _what: &str, _addr: u32) -> Vec<Link<'a>> {
    let mut out = Vec::new();
    let mut at = character;
    while at != NONE {
        let tag = cx.tags.l2.chars.get(&(at as u16));
        let parent = match tag {
            Some(t) => t.parent,
            None => {
                logging::gap!((), "sim-ai: actor_tail: a tag in a character's chain is no loaded character; read as retail reads it");
                retail::u32(retail::definition(at).wrapping_add(8))
            }
        };
        out.push((at, tag));
        if out.len() > 0x1_0000 {
            logging::gap!((), "sim-ai: actor_tail: a character's parent chain loops; the walk ends");
            break;
        }
        at = parent;
    }
    out
}

/// A tag's block at `off`: its count, and its elements as the views hold them, if they do.
struct Block<'a> {
    tag: u32,
    off: u32,
    count: i32,
    view: Option<&'a RawBlock>,
}

/// `link`'s block at `off` (one of [`CHAR_BLOCKS`]): the view's, else the count retail reads at
/// `[tag + off]`.
fn block_of<'a>(link: Link<'a>, off: u32, _addr: u32) -> Block<'a> {
    let view = link.1.and_then(|t| t.blocks.get(&off));
    let count = match view {
        Some(b) => b.count,
        None => retail::i32(retail::definition(link.0).wrapping_add(off)),
    };
    Block { tag: link.0, off, count, view }
}

/// The element `index` of `block`, the first for an index at or past the count: the view's bytes, else
/// (an index before the block, a block the views hold no bytes of) what retail reads at
/// `[tag + off + 4] + index * stride`.
fn element(block: &Block, index: i32, _addr: u32) -> Vec<u8> {
    let at = if index >= block.count { 0 } else { index };
    if let Some(e) = usize::try_from(at).ok().and_then(|i| block.view?.element(i)) {
        return e.to_vec();
    }
    logging::gap!((), "sim-ai: actor_tail: an element of a character block the views do not hold; read as retail reads it");
    let stride = CHAR_BLOCKS.iter().find(|(o, _)| *o == block.off).map_or(0, |(_, s)| *s);
    let base = retail::u32(retail::definition(block.tag).wrapping_add(block.off + 4));
    let mut out = vec![0; stride as usize];
    crate::guest::guest_bytes(base.wrapping_add((at as u32).wrapping_mul(stride)), &mut out);
    out
}

/// The element `index` picks of the nearest block at `off` with a count above zero, none when no tag has one.
fn nearest(cx: &AiCx, character: u32, off: u32, index: i32, addr: u32) -> Option<Vec<u8>> {
    chain(cx, character, "character", addr)
        .into_iter()
        .map(|tag| block_of(tag, off, addr))
        .find(|b| b.count > 0)
        .map(|b| element(&b, index, addr))
}

/// The pick of an actor's style at the byte `+0x29 + pick`: its signed value less one when set, else the style's
/// word `+0x24`; zero for an actor with no style.
fn style_index(cx: &mut AiCx, actor: Handle, pick: usize) -> i32 {
    match crate::orders::style_of(cx, actor) {
        None => 0,
        Some(style) => {
            let byte = style.picks[pick] as i8;
            if byte != 0 { i32::from(byte) - 1 } else { i32::from(style.word_24 as i16) }
        }
    }
}

/// The element of the actor's character block at `off` its style's `pick` byte picks (none for a character of none
/// and a chain with no such block).
fn by_style(cx: &mut AiCx, actor: Handle, off: u32, pick: usize, addr: u32) -> Option<Vec<u8>> {
    let character = cx.actor(actor).character();
    if character == NONE {
        return None;
    }
    let index = style_index(cx, actor, pick);
    nearest(cx, character, off, index, addr)
}

/// `1e4c70` (`ebx` an actor): the element of the character's block at `+0x84` (stride `0x14`) the style's byte
/// `+0x29` picks.
pub fn character_definition_evasion_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0x84, 0, 0x1e4c70)
}

/// `1e4d10` (`ebx` an actor): the block at `+0x8c` (stride `0x40`), the style's byte `+0x2a`.
pub fn character_definition_cover_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0x8c, 1, 0x1e4d10)
}

/// `1e4db0` (`ebx` an actor): the block at `+0x9c` (stride `0x14`), the style's byte `+0x2b`.
pub fn character_definition_search_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0x9c, 2, 0x1e4db0)
}

/// `1e4e50` (`ebx` an actor): the block at `+0xa4` (stride `0x24`), the style's byte `+0x2c`.
pub fn character_definition_presearch_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0xa4, 3, 0x1e4e50)
}

/// `1e4ef0` (`ebx` an actor): the block at `+0x94` (stride `0x4c`), the style's byte `+0x2d`.
pub fn character_definition_retreat_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0x94, 4, 0x1e4ef0)
}

/// `1e4f90` (`ebx` an actor): the block at `+0x7c` (stride `0x40`), the style's byte `+0x2e`.
pub fn character_definition_charge_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0x7c, 5, 0x1e4f90)
}

/// `1e5030` (`ebx` an actor): the block at `+0x6c` (stride 8), the style's byte `+0x2f`.
pub fn character_definition_ready_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0x6c, 6, 0x1e5030)
}

/// `1e50c0` (`ebx` an actor): the block at `+0xac` (stride `0xc`), the style's byte `+0x30`.
pub fn character_definition_idle_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    by_style(cx, actor, 0xac, 7, 0x1e50c0)
}

/// `1e5160` (`ecx` a character): the first element of the block at `+0x54` (stride `0x50`) of the nearest tag that has
/// one, none for a character of none.
pub fn character_definition_look_properties_get(cx: &mut AiCx, character: u32) -> Option<Vec<u8>> {
    if character == NONE {
        return None;
    }
    nearest(cx, character, 0x54, 0, 0x1e5160)
}

/// `1e51a0` (`eax` an actor): the element of the block at `+0x4c` (stride `0x34`) of the nearest tag that has one, by
/// the actor's state: element 1 for a block of more than one and the actor's `+0x26c` set, else element 2 for more
/// than two and its `+0x86` at 4 or more, else element 3 for more than three and its `+0x86` at 1 or less, else
/// element 0.
pub fn actor_perception_properties_get(cx: &mut AiCx, actor: Handle) -> Option<Vec<u8>> {
    let (character, o26c, level) = {
        let a = cx.actor(actor);
        (a.character(), a.o26c(), a.level2())
    };
    if character == NONE {
        return None;
    }
    chain(cx, character, "character", 0x1e51a0)
        .into_iter()
        .map(|tag| block_of(tag, 0x4c, 0x1e51a0))
        .find(|b| b.count > 0)
        .map(|b| {
            let pick = if b.count > 1 && o26c != NONE {
                1
            } else if b.count > 2 && level >= 4 {
                2
            } else if b.count > 3 && level <= 1 {
                3
            } else {
                0
            };
            element(&b, pick, 0x1e51a0)
        })
}

/// `1e5240` (`esi` an actor): the actor's character's weapon element (`1e5280`) for the weapon it holds (`1e1f20`),
/// none when it holds none.
pub fn actor_weapon_properties_get(cx: &mut AiCx, actor: Handle) -> Option<CharWeapon> {
    let weapon = crate::actors::held_weapon_of_actor(cx, actor);
    if weapon == NONE {
        return None;
    }
    let definition = cx.obj(weapon).field(foreign::OBJECT_DEFINITION);
    crate::actors::character_weapon_properties_get(cx, actor, definition)
}

/// The element of the nearest tag in the chain at `off` whose word at `+4` is `key`: a tag whose block has no
/// such element hands on to its parent.
fn keyed(cx: &AiCx, character: u32, off: u32, key: u32, addr: u32) -> Option<Vec<u8>> {
    for tag in chain(cx, character, "character", addr) {
        let block = block_of(tag, off, addr);
        // The loop's index is a word: `movsx ecx, di`.
        for i in 0..block.count.clamp(0, i32::from(i16::MAX)) as usize {
            let e = element(&block, i as i32, addr);
            if u32::from_le_bytes([e[4], e[5], e[6], e[7]]) == key {
                return Some(e);
            }
        }
    }
    None
}

/// `1e5300` (`ecx` an actor, stack 0 a key, `ret 4`): the element of the character's block at `+0xd4` (stride `0x10`)
/// whose word at `+4` is the key, from the nearest tag in the chain that has one.
pub fn character_firing_pattern_properties_get(cx: &mut AiCx, actor: Handle, key: u32) -> Option<Vec<u8>> {
    let character = cx.actor(actor).character();
    if character == NONE {
        return None;
    }
    keyed(cx, character, 0xd4, key, 0x1e5300)
}

/// `1e5380` (`ecx` an actor): the grenade element (`1e53e0`) of the actor's character keyed by its unit's signed
/// byte `+0x23c`; none for an actor with no unit or a key of -1.
pub fn actor_grenade_properties_get(cx: &mut AiCx, actor: Handle) -> Option<CharBlock3c> {
    let (unit, character) = {
        let a = cx.actor(actor);
        (a.unit(), a.character())
    };
    if unit == NONE {
        return None;
    }
    let key = i16::from(cx.obj(unit).field(foreign::UNIT_23C));
    if key == -1 {
        return None;
    }
    crate::actors::character_grenade_properties_get(cx, character, key)
}

/// `1e5450` (`ecx` an actor, stack 0 a key, `ret 4`): the element of the character's block at `+0xe4` (stride `0xb4`)
/// whose word at `+4` is the key, from the nearest tag in the chain that has one.
pub fn character_vehicle_properties_get(cx: &mut AiCx, actor: Handle, key: u32) -> Option<Vec<u8>> {
    let character = cx.actor(actor).character();
    if character == NONE {
        return None;
    }
    keyed(cx, character, 0xe4, key, 0x1e5450)
}

/// Words of a control link as `1e54d0` sees it: `+0` the kind (a byte), `+4` the object, `+0x10` the payload
/// the kind's init fills (up to `0xb0` bytes).
pub const LINK_WORDS: usize = 48;

/// `1e54d0` (`edi` a control link, stack 0 the new kind, `ret 4`): the link takes the kind. A kind of 4 or 5 lets go
/// of what it held (`1fc350`); the payload is made for the new kind: 1 `1f03e0`, 2 zero (and the zero vector),
/// 3 `1ec570`, 4 and 5 the object's position (`b9dd0`) through `1fc2f0` (5 sets its flag), 6 `1eb640`. A change
/// to or from kind 3, 4 or 5 tells the object (`1c3770`). Retail indexes both jump tables without a bound: an old
/// kind of 7 to 12 runs init row `old - 6` and returns; any other kind outside the tables is a gap.
pub async fn f1e54d0(cx: &mut AiCx<'_>, link: &mut [u32; LINK_WORDS], new: u8) {
    let old = link[0] as u8;
    let object = link[1];
    match old {
        0 | 1 | 2 | 3 | 6 => {}
        4 | 5 => x::ai::f1fc350(cx, object, &mut link[4..]).await,
        7..=12 => {
            // `1e54e1`: `jmp [(old - 1) * 4 + 0x1e559c]` runs past the six release rows into the init
            // table (`0x1e55b4`): the payload is made for kind `old - 6` and the jump lands on the tail
            // with the kind byte still `old`, so nothing more changes. `bl` (the 4/5 flag) is not
            // loaded yet on that path; the port passes 0.
            crate::gap!((), "1e54d0: an old link kind past the release table runs an init row", 0x1e54e1u32);
            init_link(cx, link, old - 6, false).await;
            return;
        }
        _ => {
            // Past both tables retail jumps to whatever word follows them; the port lets nothing go.
            crate::gap!((), "1e54d0: an old link kind past both jump tables", 0x1e54e1u32);
        }
    }
    link[0] = (link[0] & !0xff) | u32::from(new);
    if (1..=6).contains(&new) {
        init_link(cx, link, new, new == 5).await;
    } else {
        // `1e54fe`: kind 0 takes the sixth release row (`0x1e54f4`) and loops there for ever; a kind
        // past six jumps through the word after the init table. The port makes no payload.
        crate::gap!((), "1e54d0: a new link kind outside the init table", 0x1e54feu32);
    }
    if old == new {
        return;
    }
    if matches!(old, 3..=5) || matches!(new, 3..=5) {
        x::ai::havok_object_rebuild(cx, link[1], false).await;
    }
}

/// `1e54d0`'s init table (`0x1e55b4`), row `kind` (1 to 6): the payload `kind` is made with; `five` is the
/// flag rows 4 and 5 pass `1fc2f0` (`bl == 5`).
async fn init_link(cx: &mut AiCx<'_>, link: &mut [u32; LINK_WORDS], kind: u8, five: bool) {
    let object = link[1];
    match kind {
        1 => {
            let Ok(()) = initialize_ground(&mut link[4..]);
        }
        2 => {
            link[4] = 0;
            for i in 0..3 {
                link[5 + i] = fp::ZERO[i].to_bits();
            }
        }
        3 => x::ai::f1ec570(cx, &mut link[4..]).await,
        4 | 5 => {
            let at = x::obj::object_get_origin(cx, object).await;
            let Ok(()) = initialize_sentinel(&mut SentinelLink { payload: &mut link[4..], position: at, mode: five });
        }
        6 => x::ai::f1eb640(cx, &mut link[4..]).await,
        _ => unreachable!("init_link takes a row of the init table, 1 to 6"),
    }
}
