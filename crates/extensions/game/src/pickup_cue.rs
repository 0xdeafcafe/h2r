//! The pickup cue's sim side (docs/extensions/game/vr-head-look.md, "The
//! pickup cue"): the item the retail interaction chose, the one its prompt
//! names, and whether the unit's eye sees it.
//!
//! The interaction code keeps one record per local user in the table
//! `[0x004ed284]` (`0x94` bytes each, the record at `+0x80`): a kind word
//! at `+0`, the object's datum at `+4`. The prompt's picker reads the item
//! from it (`0x00191d9a`, `mov eax,[ebx+4]`, then the string ids at
//! `weap +0xcc..+0xdc` and `0x00191e42` writing the prompt) and the held-X
//! action takes it for kinds 1 and 7 (`0x0015195c`..`0x00151971`). The cue
//! is that object while the user's prompt shows (`+0x444`, set by
//! `0x0024c98c`, `hud_kit::PROMPT_SHOWN`), so the bracket and the prompt
//! name one item.

use guest_layout::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::view::objects;
use serde::{Deserialize, Serialize};

/// The interaction records' table pointer, a user's stride, and where the
/// record stands in it (E `0x001918a8`, `0x001918c0`, `0x001918d7`).
pub const INTERACTIONS: u32 = 0x004e_d284;
pub const STRIDE: u32 = 0x94;
pub const RECORD: u32 = 0x80;
/// The record's kind word and the object's datum.
pub const KIND: u32 = 0;
pub const OBJECT: u32 = 4;
/// The kinds whose held-X action is the primary pickup (E `0x00151961`,
/// `0x00151967`).
pub const WEAPON_KINDS: [u16; 2] = [1, 7];
/// How much nearer than the item a cast may hit and still see it: the
/// item's own box (world units).
pub const OCCLUSION_MARGIN: f32 = 0.4;

/// The item the retail action chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub object: DatumHandle,
    pub kind: u16,
    pub world: [f32; 3],
    /// The prompt's text as retail wrote it.
    pub prompt: String,
}

/// The prompt text at `+0x220` of `user`'s HUD state, to its zero.
fn prompt_text(mem: &dyn GuestMemory, state: u32) -> Result<String, MemFault> {
    let mut units = Vec::new();
    for n in 0..crate::hud_kit::PROMPT_UNITS as u32 {
        let unit = mem.u16(state + crate::hud_kit::PROMPT_TEXT + 2 * n)?;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    Ok(String::from_utf16_lossy(&units))
}

/// `user`'s candidate: the weapon its interaction record names while its
/// prompt shows. `None` with no interaction, another kind, a prompt not
/// shown, or an object that is gone or no weapon.
pub fn candidate(mem: &dyn GuestMemory, user: u32) -> Result<Option<Candidate>, MemFault> {
    let table = mem.u32(INTERACTIONS)?;
    if table == 0 || user >= 4 {
        return Ok(None);
    }
    let record = table.wrapping_add(user * STRIDE + RECORD);
    let kind = mem.u16(record + KIND)?;
    if !WEAPON_KINDS.contains(&kind) {
        return Ok(None);
    }
    let huds = mem.u32(crate::hud_kit::USER_HUDS)?;
    let state = huds.wrapping_add(user * crate::hud_kit::USER_HUD_LEN);
    if mem.u8(state + crate::hud_kit::PROMPT_SHOWN)? == 0 {
        return Ok(None);
    }
    let object = DatumHandle(mem.u32(record + OBJECT)?);
    let Some((object_kind, body)) = objects::get(mem, object)? else {
        return Ok(None);
    };
    if object_kind != objects::WEAPON {
        return Ok(None);
    }
    let Some(world) = crate::h1_hud_text::weapon::origin::position(mem, body)? else {
        return Ok(None);
    };
    Ok(Some(Candidate {
        object,
        kind,
        world,
        prompt: prompt_text(mem, state)?,
    }))
}

/// Whether a cast from the eye toward an item `distance` away, which hit
/// at `hit` (`None`: it did not cast; infinity: it missed), saw a wall
/// first. A cast that did not run leaves the item seen.
pub fn occluded(hit: Option<f32>, distance: f32) -> bool {
    hit.is_some_and(|hit| hit + OCCLUSION_MARGIN < distance)
}

/// How many ticks a different candidate must stand before the focus moves
/// to it (the design's focus hold).
pub const FOCUS_TICKS: u8 = 2;

/// The marked item held steady: the candidate the retail interaction names
/// changes the focus only after it has differed from it for [`FOCUS_TICKS`]
/// ticks in a row, so two items on the edge of a tie do not make the
/// bracket flicker. No candidate ends the focus at once (the prompt is
/// gone, the item invalid). Counted in the sim's ticks (one `step` a tick),
/// no clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Focus<T> {
    held: Option<(u32, T)>,
    /// A different candidate and the ticks it has stood.
    rival: Option<(u32, u8)>,
}

impl<T> Default for Focus<T> {
    fn default() -> Self {
        Self { held: None, rival: None }
    }
}

impl<T: Clone> Focus<T> {
    /// One tick: the retail candidate (its datum and value) now. Gives the
    /// held focus, and whether it is the retail candidate itself (`false`
    /// while a rival has not yet won).
    pub fn step(&mut self, raw: Option<(u32, T)>) -> Option<(T, bool)> {
        let Some((key, value)) = raw else {
            *self = Self::default();
            return None;
        };
        match &mut self.held {
            Some((held, at)) if *held == key => {
                // The item itself: its newest place.
                *at = value;
                self.rival = None;
            }
            Some(_) => {
                let n = match self.rival {
                    Some((k, n)) if k == key => n.saturating_add(1),
                    _ => 1,
                };
                if n >= FOCUS_TICKS {
                    self.held = Some((key, value));
                    self.rival = None;
                } else {
                    self.rival = Some((key, n));
                }
            }
            None => {
                self.held = Some((key, value));
                self.rival = None;
            }
        }
        self.held.as_ref().map(|(k, v)| (v.clone(), *k == key))
    }
}

/// The bracket's label while a hand is near: `Take X`, or `Swap Y for X`
/// when a weapon of the unit's goes (`held` is Y).
pub fn label(take: &str, held: Option<&str>) -> String {
    match held {
        Some(old) => format!("Swap {old} for {take}"),
        None => format!("Take {take}"),
    }
}

/// The weapon tag's name string (`weap +0x28c`, a string id).
pub const WEAPON_NAME: u32 = 0x28c;
/// The marker a hand holds a weapon by.
pub const GRIP_MARKER: &str = "grip";

/// A weapon's name as the player reads it: the string the tag's name id
/// stands for in the map's strings table (`smg`, `battle_rifle`), words
/// capitalised and a word with no vowel (`smg`) in capitals.
pub fn display_name(raw: &str) -> String {
    raw.split(['_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            if !w.chars().any(|c| "aeiouAEIOU".contains(c)) {
                w.to_uppercase()
            } else {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text of string id `id` in a map's strings table: `None` when the
/// index is past the table or the id's length byte is not the string's.
pub fn string_text(strings: &[Option<String>], id: u32) -> Option<&str> {
    let text = strings.get((id & 0x00ff_ffff) as usize)?.as_deref()?;
    (usize::from((id >> 24) as u8) == text.len()).then_some(text)
}

/// The id of the string `text` in a map's strings table, when it is there
/// once.
pub fn string_id_of(strings: &[Option<String>], text: &str) -> Option<u32> {
    let mut hits = strings.iter().enumerate().filter(|(_, s)| s.as_deref() == Some(text));
    let index = hits.next()?.0;
    hits.next().is_none().then(|| map::build::string_id(index, text).ok()).flatten()
}

/// The loaded map's strings, kept for the map named.
#[cfg(feature = "gpu")]
static STRINGS: std::sync::Mutex<Option<(String, std::sync::Arc<Vec<Option<String>>>)>> =
    std::sync::Mutex::new(None);

#[cfg(feature = "gpu")]
fn loaded_strings(mem: &dyn GuestMemory) -> Option<std::sync::Arc<Vec<Option<String>>>> {
    let name = crate::health::loaded_map_name(mem).ok()?;
    let mut cached = STRINGS.lock().unwrap_or_else(|e| e.into_inner());
    if cached.as_ref().is_none_or(|(n, _)| *n != name) {
        let strings = crate::native_map::open(&name)
            .map(|(map, _)| map.strings().to_vec())
            .unwrap_or_default();
        *cached = Some((name, std::sync::Arc::new(strings)));
    }
    cached.as_ref().map(|(_, s)| s.clone())
}

/// A weapon object's name for the label: its tag's name string.
#[cfg(feature = "gpu")]
pub fn weapon_name(mem: &dyn GuestMemory, object: DatumHandle) -> Option<String> {
    let (_, body) = objects::get(mem, object).ok().flatten()?;
    let def = crate::h1_hud_text::weapon::origin::tag(mem, body.addr, *b"weap").ok().flatten()?;
    let id = mem.u32(def + WEAPON_NAME).ok()?;
    let strings = loaded_strings(mem)?;
    string_text(&strings, id).map(display_name)
}

/// Where a weapon object's grip marker stands, world units: `None` when
/// its model has no such marker (the caller reaches for the origin).
#[cfg(feature = "gpu")]
pub fn grip_world(mem: &dyn GuestMemory, object: DatumHandle) -> Option<[f32; 3]> {
    let (_, body) = objects::get(mem, object).ok().flatten()?;
    let def = crate::h1_hud_text::weapon::origin::tag(mem, body.addr, *b"weap").ok().flatten()?;
    let strings = loaded_strings(mem)?;
    let name = string_id_of(&strings, GRIP_MARKER)?;
    crate::h1_hud_text::weapon::origin::named_marker(mem, body, def, name).ok().flatten()
}

/// The bracket's own focus (the hand's is in `hand_interact::State`; both
/// are stepped with the same candidate every tick, so they agree).
#[cfg(feature = "gpu")]
static FOCUS: std::sync::Mutex<Focus<Candidate>> = std::sync::Mutex::new(Focus { held: None, rival: None });

/// One tick: the candidate, and whether the unit's eye is walled off from
/// it, to the headset's draw (`immersive::set_pickup`). Nothing without a
/// headset pose.
#[cfg(feature = "gpu")]
pub fn tick(c: &hooks::TickCtx) {
    use native_render::immersive;
    if !immersive::present() {
        return;
    }
    let mut mem = c.memory();
    let raw = candidate(&*mem, 0);
    // The focus hold: the bracket stays on its item until another has
    // stood for `FOCUS_TICKS` ticks; no candidate ends it at once.
    let held = match raw {
        Ok(found) => FOCUS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .step(found.map(|f| (f.object.0, f)))
            .map(|(f, _)| f),
        Err(why) => {
            *FOCUS.lock().unwrap_or_else(|e| e.into_inner()) = Focus::default();
            logging::error_once!(target: "pickup_cue", "the pickup candidate did not read: {why:?}");
            None
        }
    };
    let cue = match held {
        Some(found) => {
            let hit = eye_cast(&mut mem, found.world);
            Some(immersive::PickupCue {
                object: found.object.0,
                kind: found.kind,
                world: found.world,
                occluded: occluded(hit.map(|(d, _)| d), hit.map_or(0.0, |(_, away)| away)),
                label: crate::hand_interact::label_for(found.object.0),
                prompt: found.prompt,
            })
        }
        None => None,
    };
    immersive::set_pickup(cue);
}

#[cfg(not(feature = "gpu"))]
pub fn tick(_: &hooks::TickCtx) {}

/// The cast from the unit's sight point toward `world`: the hit distance
/// (infinity for a miss) and the distance to `world`; `None` with no unit
/// or a declined cast.
#[cfg(feature = "gpu")]
pub(crate) fn eye_cast(mem: &mut runtime::ffi::MemoryGuard<'_>, world: [f32; 3]) -> Option<(f32, f32)> {
    let origin = crate::aim_hit::shot(&**mem, 0).ok().flatten()?.origin;
    let to = [0, 1, 2].map(|i| world[i] - origin[i]);
    let away = to.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !(away.is_finite() && away > 1e-3) {
        return None;
    }
    let ray = crate::aim_hit::ray_from(&**mem, 0, origin, to)
        .ok()
        .flatten()?;
    // The reach is the distance to the item, not the firing ray's.
    let ray = crate::aim_hit::Ray { delta: to, ..ray };
    Some((crate::aim_hit::cast(mem, &ray)?, away))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TABLE: u32 = 0x1_0000;
    const HUDS: u32 = 0x2_0000;

    /// A table whose user 0 record has `kind`, the object `0x1234` and a
    /// prompt `shown` or not.
    fn world(kind: u16, shown: bool) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(TABLE, 0x400).map(HUDS, 0x400);
        m.put_u32(INTERACTIONS, TABLE)
            .put_u32(crate::hud_kit::USER_HUDS, HUDS);
        m.put_u16(TABLE + RECORD + KIND, kind)
            .put_u32(TABLE + RECORD + OBJECT, 0x1234);
        m.put_u8(HUDS + crate::hud_kit::PROMPT_SHOWN, u8::from(shown));
        m
    }

    /// The cue needs the weapon kinds' record and a prompt up; the object
    /// is then read through the object table (not mapped here: no weapon).
    #[test]
    fn only_a_shown_prompt_on_a_weapon_record_names_a_candidate() {
        assert_eq!(candidate(&world(0, true), 0), Ok(None), "no interaction");
        assert_eq!(candidate(&world(3, true), 0), Ok(None), "another kind");
        assert_eq!(
            candidate(&world(1, false), 0),
            Ok(None),
            "the prompt is not shown"
        );
        assert_eq!(candidate(&world(1, true), 4), Ok(None), "no fifth user");
        let mut none = world(1, true);
        none.put_u32(INTERACTIONS, 0);
        assert_eq!(candidate(&none, 0), Ok(None), "no table yet");
    }

    #[test]
    fn the_prompt_text_reads_to_its_zero() {
        let mut m = world(1, true);
        for (i, u) in "Hold X to pick up SMG".encode_utf16().enumerate() {
            m.put_u16(HUDS + crate::hud_kit::PROMPT_TEXT + 2 * i as u32, u);
        }
        assert_eq!(prompt_text(&m, HUDS).unwrap(), "Hold X to pick up SMG");
    }

    /// A wall nearer than the item (past its own box) hides it; the item's
    /// own hit, a miss and a cast that did not run leave it seen.
    #[test]
    fn a_wall_before_the_item_occludes_it_and_its_own_box_does_not() {
        assert!(occluded(Some(2.0), 5.0));
        assert!(!occluded(Some(4.8), 5.0), "its own box");
        assert!(!occluded(Some(f32::INFINITY), 5.0), "a miss");
        assert!(!occluded(None, 5.0), "no cast");
        assert!(occluded(Some(4.5), 5.0), "past the margin");
    }

    /// The focus holds its item until a different one has stood for two
    /// ticks in a row; no candidate ends it at once.
    #[test]
    fn the_focus_holds_for_two_ticks_against_a_rival() {
        let mut f: Focus<&str> = Focus::default();
        assert_eq!(f.step(Some((1, "a"))), Some(("a", true)));
        assert_eq!(f.step(Some((2, "b"))), Some(("a", false)), "one tick");
        assert_eq!(f.step(Some((1, "a2"))), Some(("a2", true)), "the old one back: the item's newest place");
        assert_eq!(f.step(Some((2, "b"))), Some(("a2", false)), "the count restarted");
        assert_eq!(f.step(Some((3, "c"))), Some(("a2", false)), "a different rival restarts it too");
        assert_eq!(f.step(Some((3, "c"))), Some(("c", true)), "two in a row");
        assert_eq!(f.step(None), None, "gone: at once");
        assert_eq!(f.step(Some((2, "b"))), Some(("b", true)), "nothing held: taken at once");
    }

    #[test]
    fn a_label_takes_or_swaps() {
        assert_eq!(label("Needler", None), "Take Needler");
        assert_eq!(label("Needler", Some("SMG")), "Swap SMG for Needler");
    }

    /// A tag's name string is its entry in the strings table, shown with
    /// words capitalised and vowel-less ones in capitals.
    #[test]
    fn a_weapon_name_is_its_strings_table_entry_as_read() {
        let table = vec![None, Some("smg".to_string()), Some("battle_rifle".to_string()), Some("grip".to_string())];
        let id = |i: usize, t: &str| map::build::string_id(i, t).unwrap();
        assert_eq!(string_text(&table, id(1, "smg")), Some("smg"));
        assert_eq!(string_text(&table, 0x0300_0001), Some("smg"));
        assert_eq!(string_text(&table, 0x0400_0001), None, "the length byte is not the string's");
        assert_eq!(string_text(&table, 0x0300_0000), None, "an empty entry");
        assert_eq!(string_text(&table, 0x0300_0009), None, "past the table");
        assert_eq!(display_name("smg"), "SMG");
        assert_eq!(display_name("battle_rifle"), "Battle Rifle");
        assert_eq!(string_id_of(&table, "grip"), Some(id(3, "grip")));
        assert_eq!(string_id_of(&table, "muzzle"), None, "no such string: no grip marker, the origin");
        let twice = vec![Some("grip".to_string()), Some("grip".to_string())];
        assert_eq!(string_id_of(&twice, "grip"), None, "ambiguous: not guessed");
    }
}
