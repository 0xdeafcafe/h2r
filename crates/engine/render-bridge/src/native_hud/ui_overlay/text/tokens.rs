//! The string draw's token handlers (`0x00470204`: a name at `-4`, the
//! unit, the handler), by the body they share. The substitution pass
//! calls one with the unit and a cleared buffer of `0x200` units and
//! replaces the one unit with what it writes (`0x0022d43d`).
//!
//! | Body | Units | Writes |
//! |---|---|---|
//! | `0x0022dcbc` | `0xe446` to `0xe455` (`button_jump` to `button_cancel`), `0xe45e` (`button_dual_fire`) | the glyph of the button the UI user's controller layout binds the action to |
//! | `0x0022df04` | `0xe456`, `0xe457` (`stick_move`, `stick_look`) | the glyph of the stick the layout puts the action on |
//! | `0x0022e1ed` | `0xe459`, `0xe45a` (`animating_left_thumbstick`, `_right_`) | one of the stick's three frames by the UI clock |
//! | `0x0022d82c` | `0xe415`, `0xe40d` (`build_number`, `vehicle_set`) | nothing |
//! | `0x0022d503` | `0xe40a` (`variant`) | the session's game variant's name (`+4`), else the default variant's (`0x0054e4a0`) |
//! | `0x0022d456` | `0xe409` (`gametype`) | the variant's game type name from the UI tag's second `unic` (`+0x14c`), else the static buffer `0x0055c6e4` |
//! | `0x0022d52e`, `0x0022d566` | `0xe43a`, `0xe43b` | the squad hopper's localized title and description |
//! | `0x0022d775` | `0xe45b` (`matchmaking_countdown`) | the target session's remaining seconds |
//! | `0x0022d5a7` | `0xe408` (`mapname`) | a localized name from the UI level lists, or the last name |
//! | `0x0022db96`, `0x0022dbe0` | `0xe426`, `0xe427` (`coop_level_name`, `coop_level_description`) | the campaign level the active session holds, its localized name or description from the UI level list's campaign rows, nothing for a multiplayer map or no row |
//! | `0x0022d93b` | `0xe41f` (`active_multiplayer_protocol`) | the UI string for the protocol and lobby kind, or the last string ID |
//! | `0x0022d62b`, `0x0022d655`, `0x0022d67c` | `0xe40b` (`motion_sensor_enabled`), `0xe40c` (`teams_enabled`), `0xe40e` (`weapon_set`) | a string of the UI tag's `unic` (`+0x11c`), by the variant's flags |
//! | `0x0022d6ee` | `0xe429` to `0xe42c` (`player_gamertag`) | the player's gamertag (`0x0054e8e0`, `0xc70` each) |
//! | `0x0022d68f` | `0xe40f` to `0xe412` (`player_profile_name`), `0xe431` | the player record's profile name (record `0x0054e8e0 + 0xc70 * n`, wide at `+0x20`, empty while bit 7 of its first byte is clear), else the static name `0x0054e5e0` |
//! | `0x0022da65` | `0xe42d` to `0xe430` (`hud_scoreboard`) | a string of the HUD's score record |
//! | `0x0022d7a1` | `0xe45c` (`new-content`) | the new-content glyph `0xe007` while `[0x0051055d]` is set |
//! | `0x0022d99e` | `0xe420` (`live_ui_driver_gamertag`) | the Live driver's gamertag at `0x0054e438` |
//! | `0x0022d9e0` | `0xe422` (`hud_quantity`) | the HUD's quantity (`[[0x00510c4c] + 0x1b0]`) |
//! | `0x0022da0d` | `0xe458` (`hud_betraying_player`) | the betrayer's name (the player datum at `[[0x00510c4c] + 0x1b8]`), else `??` |
//! | `0x0022da75` | `0xe423` (`ge_round_time_left`) | the round's time left as `minutes:seconds` while the state `[0x004e6948] + 8` is 2 |
//! | `0x0022d730` | `0xe413` (`countdown`) | `minutes:seconds` of the squad session's countdown while the start state is 10 or the session type 2 or 3, else `-:--` |
//! | `0x0022d82f` | `0xe416` (`leader`) | the name of the squad session's leader player, else the static buffer `0x0055c8e4` as it stands |
//! | `0x0022d80b` | `0xe414` (`name_of_last_person_to_delay_countdown`) | the name of the player the session's delay record (`+0x49b8`) names |
//! | `0x0022dad1` | `0xe425` (`game_player_count`) | a string of the UI tag's `unic` (`0x0100030a`..), by the larger of the two sessions' player counts |
//! | `0x0022daa5` | `0xe424` (`target_player_gamertag`) | the target player's gamertag (`0x0054dc6c`) |
//! | `0x0022d9b4` | `0xe421` (`live_ui_driver_clan_name`) | the Live driver's clan name (`0x0046e820`) while its record is set (`0x0046eeb6`) |
//! | `0x0022dfa9` | `0xe437` (`target_player_clan_name`) | the target player's clan name (`0x0054dcf8`) |
//! | `0x0022dc2a` | `0xe428` (`coop_difficulty`) | the active session's difficulty (`+0x5dd0`) as a UI string: Easy, Normal, Heroic or Legendary, Normal for any other value |
//! | `0x0022e148`, `0x0022e179`, `0x0022e196`, `0x0022e1b3`, `0x0022e1d0` | `hour_12`, `hour_24`, `minute`, `day`, `month`, `year` | the clock's field (`0x0054e7ce`..) |
//!
//! Any other body draws as nothing and logs its token once (`ui text: token <name> is not ported`).
//! Not ported, each reading a subsystem with no native model: `map_load_percent`
//! (`0x0022d7ce`), `network_quality` (`0x0022d85f`), `storage_blocks`
//! (`0x0022dc68`), the target player's title and level (`0x0022e001`,
//! `0x0022e06c`) and `live_ui_driver_clan_level` (`0x0022e0df`).
use guest_layout::locale::{EMPTY_STRING, LocaleTable, entry_layout, layout};
use guest_layout::memory::GuestMemory;
use scene_extract::GuestRead;
use scene_extract::tags::tag_view;
use scene_extract::ui::Unread;
use sim_tags::generated::layout::{Unic, Wigl};
use tags::ui_levels::{
    CAMPAIGN_DESC, CAMPAIGN_LEVEL_SIZE, CAMPAIGN_NAME, DESC_UNITS, LEVEL_DATA_CAMPAIGN,
    LEVEL_DATA_MP, MATG_LEVELS, MP_LEVEL_SIZE, MP_NAME, NAME_UNITS,
};

use crate::native_hud::{LANGUAGE, RANGE_BYTES};
use super::super::{Gap, shared_globals};
use super::{UI_CLOCK, half, word};

/// The UI's user (`[0x004b9ed8]`), its player through `0x0014de70`: the
/// user table `[0x004e8c20]`, a player at `+0xc` per user.
const UI_USER: u32 = 0x004b_9ed8;
const USERS: u32 = 0x004e_8c20;
/// The player profiles: `[[0x004e8c24] + 0x44]`, `0x21c` bytes each,
/// the controller layout's index at `+0x24` (-1: none).
const PROFILES: u32 = 0x004e_8c24;
const PROFILE_BYTES: u32 = 0x21c;
const PROFILE_LAYOUT: u32 = 0x24;
/// The controller layouts (`0x0051ea18`, `0x1c` bytes each): a byte per
/// action from `+8` (its button), the stick layout `+0x18` (`i16`).
const LAYOUTS: u32 = 0x0051_ea18;
const LAYOUT_BYTES: u32 = 0x1c;
const LAYOUT_BUTTONS: u32 = 8;
const LAYOUT_STICKS: u32 = 0x18;

const BUTTON_FIRST: u16 = 0xe446;
const BUTTON_LAST: u16 = 0xe455;
const DUAL_FIRE: u16 = 0xe45e;
const STICK_MOVE: u16 = 0xe456;
const STICK_LOOK: u16 = 0xe457;
const ANIMATED_LEFT: u16 = 0xe459;
const ANIMATED_RIGHT: u16 = 0xe45a;
/// The session's game variant (`0x000649c0`), or the default one.
const DEFAULT_VARIANT: u32 = 0x0054_e4a0;
const VARIANT_NAME: u32 = 4;
/// `0x000597d0`: the session's state (`[0x00527334]`, read when the byte
/// `[0x00527330]` is set): 1 to 6 the session at `[0x00527364]`, 7 to 9
/// the one at `[0x0052736c]`; it counts when its `+0x741c` is not 0.
const SESSION_ON: u32 = 0x0052_7330;
const SESSION_STATE: u32 = 0x0052_7334;
const SESSIONS: [u32; 2] = [0x0052_7364, 0x0052_736c];
const SESSION_MODE: u32 = 0x741c;
const SESSION_VARIANT: u32 = 0x4db0;
const SESSION_CAMPAIGN_ID: u32 = 0x4d08;
const SESSION_MAP_ID: u32 = 0x4d0c;
const SESSION_MAP_PATH: u32 = 0x4d10;
/// `0x00064a10`: the difficulty the active game session holds, an `i16`
/// (0 Easy, 1 Normal, 2 Heroic, 3 Legendary; -1 with no session).
const SESSION_DIFFICULTY: u32 = 0x5dd0;
const SQUAD_PROTOCOL: u32 = 0x18;
const SQUAD_MODE: u32 = 0x49a4;
const SESSION_HOPPER: u32 = 0x49c8;
const LAST_HOPPER: u32 = 0x0055_c2e0;
const HOPPER_FILES: u32 = 0x0047_d8f8;
const HOPPER_DESCRIPTORS: u32 = 0x0055_1ae8;
const HOPPER_DESCRIPTOR_SIZE: u32 = 0x614;
const SELECTED_CAMPAIGN: u32 = 0x0054_e7c0;
const SELECTED_MAP: u32 = 0x0054_e7c4;
const MAP_NAME_BUFFER: u32 = 0x0055_c2e4;
const PROTOCOL_STRING: u32 = 0x0055_cae8;
pub(super) const MAP_NAME: u16 = 0xe408;
pub(super) const MULTIPLAYER_PROTOCOL: u16 = 0xe41f;
const NEW_CONTENT: u32 = 0x0051_055d;
const LIVE_DRIVER_GAMERTAG: u32 = 0x0054_e438;
/// The HUD's state (`[0x00510c4c]`): the quantity at `+0x1b0`, the
/// betraying player's datum at `+0x1b8`.
const HUD_STATE: u32 = 0x0051_0c4c;
const HUD_QUANTITY: u32 = 0x1b0;
const HUD_BETRAYER: u32 = 0x1b8;
/// The players table (`[0x004e8c24]`, `0x0016bae0`): its count `+0x38`,
/// entry size `+0x24`, entries `+0x44`; a player's name at `+0x44`.
const PLAYERS: u32 = 0x004e_8c24;
const PLAYER_NAME: u32 = 0x44;
/// The clock the time tokens read: year, month, day, hour, minute.
const YEAR: u32 = 0x0054_e7ce;
const MONTH: u32 = 0x0054_e7d0;
const DAY: u32 = 0x0054_e7d4;
const HOUR: u32 = 0x0054_e7d6;
const MINUTE: u32 = 0x0054_e7d8;
/// `ge_round_time_left` (`0x0022da75`): the state `[0x004e6948]` reads 2
/// (`+8`), and the time left is the `i16` at `+0xe0` of `[0x004e9ae8]`.
const ROUND_STATE: u32 = 0x004e_6948;
const ROUND_ACTIVE: u32 = 2;
const ROUND_TIMES: u32 = 0x004e_9ae8;
const ROUND_LEFT: u32 = 0xe0;
/// The session's game variant flags (`+0x48`): bit 0 teams, bit 1 the
/// motion sensor.
const VARIANT_FLAGS: u32 = 0x48;
/// The variant's game type (`+0x44`).
const VARIANT_TYPE: u32 = 0x44;
/// `0x0022d6ee`: the players' records (`0xc70` bytes from `0x0054e8e0`),
/// the gamertag at `+0x470 + 0xc`.
const GAMER_PLAYERS: u32 = 0x0054_e8e0 + 0x470 + 0xc;
const GAMER_STRIDE: u32 = 0xc70;
/// The player records' base (`0x0018f576`), a profile name's offset in one
/// and the name `0x0022d68f` shows for any other unit.
const PROFILE_RECORDS: u32 = 0x0054_e8e0;
const PROFILE_NAME: u32 = 0x20;
const STATIC_PROFILE_NAME: u32 = 0x0054_e5e0;
/// The scoreboard strings of the HUD state's `+0x1bc` record (`0x0013934d`).
const HUD_SCORES: u32 = 0x1bc;
/// The session a lobby or game runs in: the peer the party leads from
/// `+0x50`, the players' count `+0x1118`, mask `+0x111c` and records
/// (`+0x1120`, `0x13c` each: the machine at `+0xc`, the name at `+0xa8`),
/// the delaying player's record `+0x49b0` (1 set) and `+0x49b8`.
const SESSION_LEADER: u32 = 0x50;
const SESSION_PLAYER_COUNT: u32 = 0x1118;
const SESSION_PLAYER_MASK: u32 = 0x111c;
const SESSION_PLAYERS: u32 = 0x1120;
const SESSION_PLAYER_BYTES: u32 = 0x13c;
const SESSION_PLAYER_MACHINE: u32 = 0xc;
const SESSION_PLAYER_NAME: u32 = 0xa8;
const SESSION_DELAY_FLAG: u32 = 0x49a8;
const SESSION_DELAY_SET: u32 = 0x49b0;
const SESSION_DELAY_ID: u32 = 0x49b8;
/// A byte `0x0019a279` tests before the session type: 0 is no lobby.
const LOBBY_ON: u32 = 0x004d_8ba0;
/// `0x0019a279`'s jump table, by the session type: the lobby type.
const LOBBY_TYPES: [u32; 10] = [0, 3, 3, 4, 6, 7, 2, 2, 4, 6];
/// The static buffer `leader` copies the name into and the last player
/// count `game_player_count` keeps, as the image holds them: the stale
/// ones, when no leader or count is read.
const LEADER_BUFFER: u32 = 0x0055_c8e4;
const LAST_PLAYER_COUNT: u32 = 0x0055_cae4;
/// `game_player_count`'s strings in the UI tag's `unic` by the count
/// (0 to 16).
const PLAYER_COUNT_STRINGS: [u32; 17] = [
    0x0100_030a,
    0x0100_030b,
    0x0100_030c,
    0x0100_030d,
    0x0100_030e,
    0x0100_030f,
    0x0100_0310,
    0x0100_0311,
    0x0100_0312,
    0x0100_0313,
    0x0200_0314,
    0x0200_0315,
    0x0200_0316,
    0x0200_0317,
    0x0200_0318,
    0x0200_0319,
    0x0200_031a,
];
/// The target player (`0x0054dc6c`): a kind `+0`, a gamertag at `+4`
/// (kind 3) or `+0x10` (kinds 1 and 2), the clan's id at `+4` and `+8`;
/// the clan record `0x0054dcec` (an id at `+0`, its name at `+0xc`).
const TARGET: u32 = 0x0054_dc6c;
const TARGET_CLAN: u32 = 0x0054_dcec;
/// The Live driver's clan record (`0x0046e814`, its name at `+0xc`),
/// set when the byte `0x0046eeb6` is.
const DRIVER_CLAN: u32 = 0x0046_e814;
const DRIVER_CLAN_SET: u32 = 0x0046_eeb6;
/// The static buffer the game type lookup writes (`0x0055c6e4`), read
/// back whether or not the lookup wrote it.
const GAMETYPE_BUFFER: u32 = 0x0055_c6e4;
const GLOBALS: u32 = guest_layout::global::GLOBALS_TAG.base;
/// A handler writes at most this many units (`0x0008cc20`).
const MAX_UNITS: usize = 0xff;

/// What a handler writes when it does not know (`swprintf` of
/// `0x00450b30`, and the bodies' own `0x3f`).
const UNKNOWN: u16 = 0x3f;

/// The handler at `handler` for `unit`: what it writes, or the gap that
/// keeps the text the game's.
pub(super) fn write(
    mem: &dyn GuestRead,
    unit: u16,
    handler: u32,
    remember: &mut impl FnMut(TokenState),
) -> Result<Vec<u16>, Gap> {
    match try_write_with_state(mem, unit, handler, remember)? {
        Some(text) => Ok(text),
        None => {
            unported(name(unit));
            Ok(Vec::new())
        }
    }
}

/// A token whose body is not ported draws as nothing; its name is logged
/// once a run ([`crate::gap`]). A draw gap never stops the game.
fn unported(token: &'static str) {
    crate::gap::once(format_args!("ui text: token {token} is not ported"));
}

/// [`write`], or `None` for a body not ported, for a caller that names
/// the gap its own way.
pub(in crate::native_hud) fn try_write(mem: &dyn GuestRead, unit: u16, handler: u32) -> Result<Option<Vec<u16>>, Gap> {
    try_write_with_state(mem, unit, handler, &mut |_| {})
}

fn try_write_with_state(
    mem: &dyn GuestRead,
    unit: u16,
    handler: u32,
    remember: &mut impl FnMut(TokenState),
) -> Result<Option<Vec<u16>>, Gap> {
    let text = match handler {
        0x0022_dcbc => button(mem, unit),
        0x0022_df04 => stick(mem, unit),
        0x0022_e1ed => Ok(vec![animated(word(mem, UI_CLOCK, 0)?, unit)]),
        0x0022_d82c => Ok(Vec::new()),
        0x0022_d503 => {
            let variant = session_variant(mem)?.unwrap_or(DEFAULT_VARIANT);
            Ok(wide(mem, variant.wrapping_add(VARIANT_NAME))?)
        }
        0x0022_d456 => gametype(mem),
        0x0022_d52e => hopper_text(mem, false, remember),
        0x0022_d566 => hopper_text(mem, true, remember),
        0x0022_d775 => matchmaking_countdown(mem),
        0x0022_d5a7 => map_name(mem, remember),
        0x0022_d93b => active_protocol(mem, remember),
        0x0022_d62b => {
            let on = session_variant(mem)?.map(|v| word(mem, v, VARIANT_FLAGS)).transpose()?.is_some_and(|f| f >> 1 & 1 != 0);
            Ok(ui_string(mem, if on { 0x0200_0181 } else { 0x0300_0182 })?)
        }
        0x0022_d655 => {
            let on = session_variant(mem)?.map(|v| word(mem, v, VARIANT_FLAGS)).transpose()?.is_some_and(|f| f & 1 != 0);
            Ok(ui_string(mem, if on { 0x0700_0183 } else { 0x0800_0184 })?)
        }
        0x0022_d67c => Ok(ui_string(mem, 0x0600_00b8)?),
        0x0022_d6ee => {
            let player = match unit {
                0xe429 => 0,
                0xe42a => 1,
                0xe42b => 2,
                _ => 3,
            };
            Ok(narrow(mem, GAMER_PLAYERS.wrapping_add(player * GAMER_STRIDE))?)
        }
        0x0022_d68f => profile_name(mem, unit),
        0x0022_da65 => scoreboard(mem, unit),
        0x0022_d7a1 => Ok(if byte(mem, NEW_CONTENT)? != 0 { vec![0xe007] } else { Vec::new() }),
        0x0022_d99e => Ok(narrow(mem, LIVE_DRIVER_GAMERTAG)?),
        0x0022_d9e0 => Ok(decimal(word(mem, word(mem, HUD_STATE, 0)?, HUD_QUANTITY)? as i32)),
        0x0022_da0d => betrayer(mem),
        0x0022_e148 => {
            let hour = half(mem, HOUR, 0)?;
            Ok(decimal(i32::from(if unit == 0xe43e && hour > 12 { hour - 12 } else { hour })))
        }
        0x0022_e179 => Ok(format!("{:02}", half(mem, MINUTE, 0)?).encode_utf16().collect()),
        0x0022_e196 => Ok(decimal(i32::from(half(mem, DAY, 0)?))),
        0x0022_e1b3 => Ok(decimal(i32::from(half(mem, MONTH, 0)?))),
        0x0022_e1d0 => Ok(decimal(i32::from(half(mem, YEAR, 0)?))),
        0x0022_da75 => round_clock(mem),
        0x0022_d730 => countdown(mem),
        0x0022_d82f => leader(mem),
        0x0022_d80b => last_delayer_name(mem),
        0x0022_dad1 => player_count(mem, remember),
        0x0022_daa5 => target_gamertag(mem),
        0x0022_d9b4 => Ok(if byte(mem, DRIVER_CLAN_SET)? != 0 {
            wide(mem, DRIVER_CLAN + 0xc)?
        } else {
            Vec::new()
        }),
        0x0022_dfa9 => target_clan_name(mem),
        0x0022_db96 => coop_level_text(mem, CAMPAIGN_NAME as u32, NAME_UNITS as u32),
        0x0022_dbe0 => coop_level_description(mem),
        0x0022_dc2a => coop_difficulty(mem),
        _ => return Ok(None),
    };
    text.map(Some)
}

/// The lobby handlers' static writes, applied at the skipped draw.
pub(super) enum TokenState {
    MapName(Vec<u16>),
    ProtocolString(u32),
    Hopper(u32),
    PlayerCount(u32),
}

impl TokenState {
    pub(super) fn commit(self, mem: &mut dyn GuestMemory) {
        let result = match self {
            Self::MapName(name) => {
                // `0x0008cc20` pads the whole destination, including its final NUL.
                let mut bytes = [0; (MAX_UNITS + 1) * 2];
                for (dst, unit) in bytes.chunks_exact_mut(2).zip(name) {
                    dst.copy_from_slice(&unit.to_le_bytes());
                }
                mem.write(MAP_NAME_BUFFER, &bytes)
            }
            Self::ProtocolString(id) => mem.write(PROTOCOL_STRING, &id.to_le_bytes()),
            Self::Hopper(slot) => mem.write(LAST_HOPPER, &slot.to_le_bytes()),
            Self::PlayerCount(count) => mem.write(LAST_PLAYER_COUNT, &count.to_le_bytes()),
        };
        if result.is_err() {
            crate::gap::once("menus: lobby text token state does not write");
        }
    }
}

/// `0x0022d68f`: units `0xe40f` to `0xe412` name player records 0 to 3
/// (`0x0018f576`: `0x0054e8e0 + 0xc70 * n`). `0x0018fc44` copies a used
/// record's `+0x18` block (bit 7 of its first byte set) and zeroes the
/// copy of an unused one, and the draw widens the wide string at the
/// copy's `+8`, the record's `+0x20`. Any other unit (`0xe431`) widens
/// the static name at `0x0054e5e0`.
fn profile_name(mem: &dyn GuestRead, unit: u16) -> Result<Vec<u16>, Gap> {
    match unit {
        0xe40f..=0xe412 => {
            let record = PROFILE_RECORDS.wrapping_add(u32::from(unit - 0xe40f) * GAMER_STRIDE);
            if byte(mem, record)? & 0x80 == 0 {
                return Ok(Vec::new());
            }
            Ok(wide(mem, record.wrapping_add(PROFILE_NAME))?)
        }
        _ => Ok(wide(mem, STATIC_PROFILE_NAME)?),
    }
}

/// `0x0022da75` (`0x0015ea80`, `0x00161be0`): nothing unless the round
/// state is 2; else the seconds left (below 0 as 0) as `minutes:seconds`,
/// the minutes `%d` or a space at 0 (`0x0042d494`), the seconds `%02d`.
fn round_clock(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    if word(mem, word(mem, ROUND_STATE, 0)?, 8)? != ROUND_ACTIVE {
        return Ok(Vec::new());
    }
    let left = i32::from(half(mem, word(mem, ROUND_TIMES, 0)?, ROUND_LEFT)? as i16).max(0);
    let (minutes, seconds) = (left / 60, left % 60);
    let minutes = if minutes == 0 { " ".to_string() } else { minutes.to_string() };
    Ok(format!("{minutes}:{seconds:02}").encode_utf16().collect())
}

/// `0x00059670` and `0x000596a0`: the session at `[slot]` while the
/// networking byte is set and its mode (`+0x741c`) is not 0.
fn session_at(mem: &dyn GuestRead, slot: u32) -> Result<Option<u32>, Unread> {
    if byte(mem, SESSION_ON)? == 0 {
        return Ok(None);
    }
    let session = word(mem, slot, 0)?;
    Ok((word(mem, session, SESSION_MODE)? != 0).then_some(session))
}

/// [`session_at`] with the mode of a lobby or a game, 3 to 8 (`0x00058d70`).
fn live_session_at(mem: &dyn GuestRead, slot: u32) -> Result<Option<u32>, Unread> {
    Ok(match session_at(mem, slot)? {
        Some(session) if (3..=8).contains(&word(mem, session, SESSION_MODE)?) => Some(session),
        _ => None,
    })
}

/// `0x000592d0`: the session type, 0 with no networking.
fn session_type(mem: &dyn GuestRead) -> Result<u32, Unread> {
    if byte(mem, SESSION_ON)? == 0 {
        Ok(0)
    } else {
        word(mem, SESSION_STATE, 0)
    }
}

/// `0x0019a2ce` with no progress out: 0 with no lobby, no squad session in
/// a lobby mode, or a lobby type that is none; 1 for a session that is not
/// a pregame one. `None` for a pregame session (type 3): its checks (the
/// map, the co-op and teams rules, the leader, the countdown) are not read.
fn start_state(mem: &dyn GuestRead) -> Result<Option<u32>, Unread> {
    let lobby = if byte(mem, LOBBY_ON)? == 0 {
        0
    } else {
        match LOBBY_TYPES.get(session_type(mem)? as usize) {
            Some(&lobby) => lobby,
            None => return Ok(None),
        }
    };
    if lobby == 0 || live_session_at(mem, SESSIONS[0])?.is_none() {
        return Ok(Some(0));
    }
    Ok(if lobby == 3 { None } else { Some(1) })
}

/// The squad session's countdown flag (`bots::lobby::COUNTDOWN`); its
/// seconds follow at `+4`.
const SESSION_COUNTDOWN: u32 = 0x49a8;

/// The seconds the squad session's countdown has left: `None` while none
/// is set or the session does not read.
fn countdown_seconds(mem: &dyn GuestRead) -> Option<i32> {
    let session = live_session_at(mem, SESSIONS[0]).ok().flatten()?;
    if byte(mem, session.checked_add(SESSION_COUNTDOWN)?).ok()? == 0 {
        return None;
    }
    let seconds = word(mem, session, SESSION_COUNTDOWN + 4).ok()? as i32;
    (seconds >= 0).then_some(seconds)
}

/// `0x00059590`: lifecycle 7 uses the target inside the matchmaking
/// state object. The same value selects pane 3 and shows its timer.
fn matchmaking_countdown(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let seconds = if word(mem, SESSION_STATE, 0)? == 7 {
        let state = word(mem, 0x0052_7fa0, 0)?;
        let target = word(mem, state, 0x38)?;
        if (3..=8).contains(&word(mem, target, SESSION_MODE)?)
            && byte(mem, target + SESSION_COUNTDOWN)? != 0
        {
            word(mem, target, SESSION_COUNTDOWN + 4)? as i32
        } else {
            -1
        }
    } else {
        -1
    };
    if seconds == -1 {
        Ok(":--".encode_utf16().collect())
    } else {
        Ok(format!(":{seconds:02}").encode_utf16().collect())
    }
}

/// `0x000641f0` selects the squad hopper. The two retail handlers keep the
/// last selection and read one fixed-width UTF-8 field for the UI language.
fn hopper_text(
    mem: &dyn GuestRead,
    description: bool,
    remember: &mut impl FnMut(TokenState),
) -> Result<Vec<u16>, Gap> {
    let selected = live_session_at(mem, SESSIONS[0])?
        .map(|session| word(mem, session, SESSION_HOPPER))
        .transpose()?
        .filter(|&slot| slot != u32::MAX);
    let slot = if let Some(slot) = selected {
        remember(TokenState::Hopper(slot));
        slot
    } else {
        word(mem, LAST_HOPPER, 0)?
    };
    if slot >= 16 || byte(mem, HOPPER_FILES)? & 2 == 0 || half(mem, HOPPER_FILES, 4)? == 0 {
        return Ok(Vec::new());
    }
    let descriptor = HOPPER_DESCRIPTORS + slot * HOPPER_DESCRIPTOR_SIZE;
    if !(1..=5).contains(&word(mem, descriptor, 0)?)
        || word(mem, descriptor, 4)? >= 4
        || !(1..=100).contains(&word(mem, descriptor, 8)?)
    {
        return Ok(Vec::new());
    }
    let language = word(mem, LANGUAGE, 0)?;
    let language = if language == u32::MAX { 0 } else { language };
    if language >= 9 {
        return Ok(Vec::new());
    }
    let (offset, width) = if description { (0x9c, 128) } else { (0x0c, 16) };
    let mut bytes = Vec::with_capacity(width as usize);
    for i in 0..width {
        let ch = byte(mem, descriptor + offset + language * width + i)?;
        if ch == 0 {
            break;
        }
        bytes.push(ch);
    }
    Ok(tags::localization::engine_wide(&bytes))
}

/// `0x0022d730` (`0x0019a902`, `0x0019a8d0`): `minutes:seconds` of the
/// squad session's countdown (0 with none) while the start state is 10 or
/// the session type is 2 or 3, else `-:--`. State 10 is the tail of the
/// pregame checks (`0x19a4c5`): a countdown starts only once the map,
/// teams and leader checks passed, so in a pregame session it holds
/// exactly while the countdown is set.
fn countdown(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let pregame = start_state(mem)?.is_none();
    let kind = if byte(mem, LOBBY_ON)? != 0 {
        session_type(mem)?
    } else {
        0
    };
    let left = countdown_seconds(mem);
    let text = if (pregame && left.is_some()) || matches!(kind, 2 | 3) {
        let seconds = left.unwrap_or(0);
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        "-:--".to_owned()
    };
    Ok(text.encode_utf16().collect())
}

/// The address of player `slot`'s record in `session`, when its mask bit
/// (`+0x111c`) is set.
fn session_player(mem: &dyn GuestRead, session: u32, slot: u32) -> Result<Option<u32>, Unread> {
    let mask = word(mem, session, SESSION_PLAYER_MASK)?;
    if slot >= 32 || mask >> slot & 1 == 0 {
        return Ok(None);
    }
    Ok(Some(
        session
            .wrapping_add(SESSION_PLAYERS)
            .wrapping_add(slot * SESSION_PLAYER_BYTES),
    ))
}

/// `0x0019aaa5`: the address of the name of the squad session's player
/// `slot`, `None` with no session or no such player.
fn player_name_at(mem: &dyn GuestRead, slot: u32) -> Result<Option<u32>, Unread> {
    let Some(session) = live_session_at(mem, SESSIONS[0])? else {
        return Ok(None);
    };
    Ok(session_player(mem, session, slot & 0xffff)?
        .map(|player| player.wrapping_add(SESSION_PLAYER_NAME)))
}

/// `0x0022d82f` (`0x0019ac53`, `0x0019aaa5`): the name of the first player
/// whose machine (`+0xc`) is the session's leader peer (`+0x50`); with
/// none, the static buffer the last name was copied into.
fn leader(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let mut name = None;
    if let Some(session) = live_session_at(mem, SESSIONS[0])? {
        let peer = word(mem, session, SESSION_LEADER)?;
        for slot in 0..16 {
            if let Some(player) = session_player(mem, session, slot)? {
                if word(mem, player, SESSION_PLAYER_MACHINE)? == peer {
                    name = player_name_at(mem, slot)?;
                    break;
                }
            }
        }
    }
    Ok(wide(mem, name.unwrap_or(LEADER_BUFFER))?)
}

/// `0x0022d80b` (`0x00064b00`, `0x0019aaa5`): the name of the player whose
/// first three words match the delay record (`+0x49b8`) the session keeps
/// while its flag (`+0x49a8`) and `+0x49b0` (1) are set; nothing else.
fn last_delayer_name(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let Some(session) = live_session_at(mem, SESSIONS[0])? else {
        return Ok(Vec::new());
    };
    if byte(mem, session.wrapping_add(SESSION_DELAY_FLAG))? == 0
        || word(mem, session, SESSION_DELAY_SET)? != 1
    {
        return Ok(Vec::new());
    }
    let mut id = [0; 3];
    for (n, word_of_id) in id.iter_mut().enumerate() {
        *word_of_id = word(mem, session, SESSION_DELAY_ID + 4 * n as u32)?;
    }
    for slot in 0..16 {
        let Some(player) = session_player(mem, session, slot)? else {
            continue;
        };
        let mut same = true;
        for (n, want) in id.iter().enumerate() {
            same &= word(mem, player, 4 * n as u32)? == *want;
        }
        if same {
            return Ok(match player_name_at(mem, slot)? {
                Some(name) => wide(mem, name)?,
                None => Vec::new(),
            });
        }
    }
    Ok(Vec::new())
}

/// `0x00199ef8` and `0x00199ebc`: a session's player count (`+0x1118`),
/// 0 with no lobby or game in it.
fn session_players(mem: &dyn GuestRead, slot: u32) -> Result<i32, Unread> {
    Ok(match live_session_at(mem, slot)? {
        Some(session) => word(mem, session, SESSION_PLAYER_COUNT)? as i32,
        None => 0,
    })
}

/// `0x0022dad1`: the string for the larger of the target session's and the
/// squad session's counts, clamped to 16; with a count of 0 or below, the
/// last one kept (`0x0055cae4`, read as the image holds it).
fn player_count(mem: &dyn GuestRead, remember: &mut impl FnMut(TokenState)) -> Result<Vec<u16>, Gap> {
    let (target, squad) = (
        session_players(mem, SESSIONS[1])?,
        session_players(mem, SESSIONS[0])?,
    );
    let count = if squad > target { squad } else { target };
    let count = if count > 0 {
        let count = count.min(16) as u32;
        remember(TokenState::PlayerCount(count));
        count
    } else {
        word(mem, LAST_PLAYER_COUNT, 0)?
    };
    match PLAYER_COUNT_STRINGS.get(count as usize) {
        Some(&id) => Ok(ui_string(mem, id)?),
        None => Err(Gap::text("game_player_count")),
    }
}

/// `0x0022daa5` (`0x00148956`): the target player's gamertag, a byte
/// string, for the kinds 1 and 2 (`+0x10`) and 3 (`+4`); else nothing.
fn target_gamertag(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    Ok(match word(mem, TARGET, 0)? {
        1 | 2 => narrow(mem, TARGET + 0x10)?,
        3 => narrow(mem, TARGET + 4)?,
        _ => Vec::new(),
    })
}

/// `0x0022dfa9`: the target player's clan name (`0x0054dcf8`) for the
/// kinds 1 and 2 with a clan id (`+4`, `+8`) and a clan record in use.
fn target_clan_name(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let named = matches!(word(mem, TARGET, 0)?, 1 | 2)
        && (word(mem, TARGET, 4)? | word(mem, TARGET, 8)?) != 0
        && (word(mem, TARGET_CLAN, 0)? | word(mem, TARGET_CLAN, 4)?) != 0;
    Ok(if named {
        wide(mem, TARGET_CLAN + 0xc)?
    } else {
        Vec::new()
    })
}

/// The token's name in the string draw's table (`0x00470204`).
pub(in crate::native_hud) fn name(unit: u16) -> &'static str {
    match unit {
        BUTTON_FIRST..=BUTTON_LAST => "button_action",
        DUAL_FIRE => "button_dual_fire",
        STICK_MOVE | STICK_LOOK => "stick_action",
        ANIMATED_LEFT | ANIMATED_RIGHT => "animating_thumbstick",
        MAP_NAME => "mapname",
        0xe409 => "gametype",
        0xe40b => "motion_sensor_enabled",
        0xe40c => "teams_enabled",
        0xe40e => "weapon_set",
        0xe40f..=0xe412 | 0xe431 => "player_profile_name",
        0xe413 => "countdown",
        0xe414 => "name_of_last_person_to_delay_countdown",
        0xe416 => "leader",
        0xe417..=0xe41e | 0xe432 => "network_quality",
        MULTIPLAYER_PROTOCOL => "active_multiplayer_protocol",
        0xe421 => "live_ui_driver_clan_name",
        0xe423 => "ge_round_time_left",
        0xe424 => "target_player_gamertag",
        0xe425 => "game_player_count",
        0xe426 => "coop_level_name",
        0xe427 => "coop_level_description",
        0xe428 => "coop_difficulty",
        0xe429..=0xe42c => "player_gamertag",
        0xe42d..=0xe430 => "hud_scoreboard",
        0xe433..=0xe436 | 0xe444 | 0xe445 => "storage_blocks",
        0xe437 => "target_player_clan_name",
        0xe438 => "target_player_game_title_name",
        0xe43a => "hopper_name",
        0xe43b => "hopper_description",
        0xe43c => "target_player_clan_level",
        0xe43d => "live_ui_driver_clan_level",
        0xe45b => "matchmaking_countdown",
        0xe45d => "map_load_percent",
        _ => "unknown",
    }
}

fn byte(mem: &dyn GuestRead, at: u32) -> Result<u8, Unread> {
    Ok((word(mem, at & !3, 0)? >> ((at & 3) * 8)) as u8)
}

/// `swprintf` of `%d`.
fn decimal(n: i32) -> Vec<u16> {
    n.to_string().encode_utf16().collect()
}

/// A wide string at `at`, cut at [`MAX_UNITS`] (`0x0008cc20`).
fn wide(mem: &dyn GuestRead, at: u32) -> Result<Vec<u16>, Unread> {
    let mut out = Vec::new();
    for i in 0..MAX_UNITS as u32 {
        match half(mem, at, 2 * i)? {
            0 => break,
            u => out.push(u),
        }
    }
    Ok(out)
}

/// `0x0013fc90` with a count of `0x100`: a byte string widened, a byte
/// past `0x7f` written as `0x25a1`, at most `0xff` units.
fn narrow(mem: &dyn GuestRead, at: u32) -> Result<Vec<u16>, Unread> {
    let mut out = Vec::new();
    for i in 0..MAX_UNITS as u32 {
        match byte(mem, at.wrapping_add(i))? {
            0 => break,
            b if b > 0x7f => out.push(0x25a1),
            b => out.push(u16::from(b)),
        }
    }
    Ok(out)
}

/// `0x000597d0`: the session the UI reads, if any.
fn session(mem: &dyn GuestRead) -> Result<Option<u32>, Unread> {
    if byte(mem, SESSION_ON)? == 0 {
        return Ok(None);
    }
    let at = match word(mem, SESSION_STATE, 0)? {
        1..=6 => SESSIONS[0],
        7..=9 => SESSIONS[1],
        _ => return Ok(None),
    };
    let session = word(mem, at, 0)?;
    Ok((word(mem, session, SESSION_MODE)? != 0).then_some(session))
}

/// `0x001a0180` with `0x001a0350`: the string `id` of the `unic` `datum`
/// in the chosen language, as UTF-16 up to `0xff` units. `None` when the
/// lookup writes nothing (no datum, the language's table not loaded).
fn locale_string(mem: &dyn GuestRead, datum: u32, id: u32) -> Result<Option<Vec<u16>>, Unread> {
    if datum == u32::MAX {
        return Ok(None);
    }
    let language = word(mem, LANGUAGE, 0)?;
    if language == u32::MAX {
        // The guest picks one here (`0x0011ca80`).
        return Err(Unread::Unreadable);
    }
    let data = tag_view::<Unic>(|at| mem.read_u32(at), datum).ok_or(Unread::Unreadable)?;
    let range = language.wrapping_mul(RANGE_BYTES);
    let start = i32::from(half(mem, data.addr, Unic::ENGLISH_START.offset.wrapping_add(range))? as i16);
    let count = i32::from(half(mem, data.addr, Unic::ENGLISH_COUNT.offset.wrapping_add(range))? as i16);
    let table = LocaleTable::in_globals(word(mem, GLOBALS, 0)?, language);
    if byte(mem, table.addr.wrapping_add(layout::LOADED))? == 0 {
        return Ok(None);
    }
    let index = word(mem, table.addr, layout::INDEX)?;
    let blob = word(mem, table.addr, layout::BLOB)?;
    let total = word(mem, table.addr, layout::COUNT)? as i32;
    let mut at = EMPTY_STRING;
    let mut i = start;
    let end = start.wrapping_add(count);
    while i < end {
        if i >= 0 && i <= total.wrapping_sub(1) {
            let entry = index.wrapping_add((i as u32).wrapping_mul(entry_layout::STRIDE));
            if word(mem, entry, entry_layout::STRING_ID)? == id {
                at = blob.wrapping_add(word(mem, entry, entry_layout::OFFSET)?);
                break;
            }
        }
        i += 1;
    }
    let mut bytes = Vec::new();
    for n in 0..0x400u32 {
        match byte(mem, at.wrapping_add(n))? {
            0 => break,
            b => bytes.push(b),
        }
    }
    let mut units: Vec<u16> = String::from_utf8_lossy(&bytes).encode_utf16().collect();
    units.truncate(MAX_UNITS);
    Ok(Some(units))
}

/// `0x0023620d`: the string `id` of the UI tag's `unic` (`+0x11c`); empty
/// for no tag or no string.
fn ui_string(mem: &dyn GuestRead, id: u32) -> Result<Vec<u16>, Unread> {
    if id == u32::MAX {
        return Ok(Vec::new());
    }
    let Some(ui) = shared_globals(mem).ok_or(Unread::Unreadable)? else {
        return Ok(Vec::new());
    };
    let datum = word(mem, ui.addr, Wigl::STRINGS.offset)?;
    Ok(locale_string(mem, datum, id)?.unwrap_or_default())
}

/// The session in one of the game modes tested by `0x00064970` and
/// `0x000649c0`.
fn game_session(mem: &dyn GuestRead) -> Result<Option<u32>, Unread> {
    let Some(active) = session(mem)? else { return Ok(None) };
    Ok((3..=8).contains(&word(mem, active, SESSION_MODE)?).then_some(active))
}

/// `0x000649c0`: the active session's variant (`+0x4db0`).
fn session_variant(mem: &dyn GuestRead) -> Result<Option<u32>, Unread> {
    Ok(game_session(mem)?.map(|active| active.wrapping_add(SESSION_VARIANT)))
}

/// `0x0019a84e` and `0x0005b0d0`: the active session supplies a map only
/// when both its map ID and its scenario path are set.
fn session_map(mem: &dyn GuestRead) -> Result<Option<(u32, u32)>, Unread> {
    let Some(active) = game_session(mem)? else {
        return Ok(None);
    };
    map_in(mem, active)
}

fn map_in(mem: &dyn GuestRead, active: u32) -> Result<Option<(u32, u32)>, Unread> {
    let map = word(mem, active, SESSION_MAP_ID)?;
    if map == u32::MAX || byte(mem, active.wrapping_add(SESSION_MAP_PATH))? == 0 {
        return Ok(None);
    }
    Ok(Some((word(mem, active, SESSION_CAMPAIGN_ID)?, map)))
}

/// Look up a map ID in the first UI level-data block. Campaign
/// (`0x0019c1f0`) and multiplayer (`0x0019c5f0`) use distinct lists
/// and field offsets. Both take the first row with the matching map ID.
fn level_row(mem: &dyn GuestRead, map: u32, campaign: bool) -> Result<Option<u32>, Unread> {
    let globals = word(mem, GLOBALS, 0)?;
    if globals == 0 || word(mem, globals, MATG_LEVELS as u32)? == 0 {
        return Ok(None);
    }
    let levels = word(mem, globals, MATG_LEVELS as u32 + 4)?;
    if levels == 0 {
        return Ok(None);
    }
    let (block, stride, id) = if campaign {
        (LEVEL_DATA_CAMPAIGN, CAMPAIGN_LEVEL_SIZE, 4)
    } else {
        (LEVEL_DATA_MP, MP_LEVEL_SIZE, 0)
    };
    let count = word(mem, levels, block as u32)? as i32;
    if count <= 0 {
        return Ok(None);
    }
    let mut row = word(mem, levels, block as u32 + 4)?;
    for _ in 0..count {
        if word(mem, row, id)? == map {
            return Ok(Some(row));
        }
        row = row.checked_add(stride as u32).ok_or(Unread::Unreadable)?;
    }
    Ok(None)
}

/// A level row's localized text at `field`, one slot of `units` UTF-16
/// units per language (`0x002afd10` a name, `0x002afd40` a description),
/// cut at the copy's `0xff` units (`0x0008cc20`).
fn level_text(mem: &dyn GuestRead, row: u32, field: u32, units: u32) -> Result<Vec<u16>, Unread> {
    let language = word(mem, LANGUAGE, 0)?;
    if language >= 9 {
        // The UI initializes its language before drawing menu text.
        return Err(Unread::Unreadable);
    }
    wide(mem, row.wrapping_add(field.wrapping_add(language.wrapping_mul(units * 2))))
}

fn level_name(mem: &dyn GuestRead, map: u32, campaign: bool) -> Result<Option<Vec<u16>>, Unread> {
    let name = if campaign { CAMPAIGN_NAME } else { MP_NAME };
    Ok(match level_row(mem, map, campaign)? {
        Some(row) => Some(level_text(mem, row, name as u32, NAME_UNITS as u32)?),
        None => None,
    })
}

/// `0x0022d5a7`: try the session's map, then the menu's campaign
/// selection. If neither lookup finds a row, copy the name as last set.
fn map_name(mem: &dyn GuestRead, remember: &mut impl FnMut(TokenState)) -> Result<Vec<u16>, Gap> {
    let mut name = match session_map(mem)? {
        Some((campaign, map)) => level_name(mem, map, campaign != u32::MAX)?,
        None => None,
    };
    if name.is_none() && word(mem, SELECTED_CAMPAIGN, 0)? != u32::MAX {
        let map = word(mem, SELECTED_MAP, 0)?;
        if map != u32::MAX {
            name = level_name(mem, map, true)?;
        }
    }
    match name {
        Some(name) => {
            remember(TokenState::MapName(name.clone()));
            Ok(name)
        }
        None => Ok(wide(mem, MAP_NAME_BUFFER)?),
    }
}

/// `0x0022db96` and `0x0022dbe0`: the campaign level the active session
/// holds, named as the level select names it. Both bodies ask the session
/// for its campaign and map (`0x0019a84e`, `0x0005b0d0`: a game session
/// whose map ID and scenario path are set), write nothing while either is
/// -1 (so a multiplayer map draws nothing here, where `mapname` falls back
/// to the multiplayer list), then take the campaign list's first row whose
/// map ID is the session's map (`0x0019c1f0`) and copy its localized field
/// (`0x002afd10` the name at `+0x10`, `0x002afd40` the description at
/// `+0x250`, both of the row of `0xb50`, one language's slot per field). A
/// map no row names writes nothing too.
fn coop_level_text(mem: &dyn GuestRead, field: u32, units: u32) -> Result<Vec<u16>, Gap> {
    let Some((campaign, map)) = session_map(mem)? else {
        return Ok(Vec::new());
    };
    if campaign == u32::MAX {
        return Ok(Vec::new());
    }
    Ok(match level_row(mem, map, true)? {
        Some(row) => level_text(mem, row, field, units)?,
        None => Vec::new(),
    })
}

/// The co-op panel's description of the level the session holds. A later
/// change appends the active skulls to this text.
fn coop_level_description(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    coop_level_text(mem, CAMPAIGN_DESC as u32, DESC_UNITS as u32)
}

/// `0x0022dc2a`: the difficulty the active session holds (`0x00064a10`,
/// the `i16` at `+0x5dd0`) as a UI string (`0x0023620d`): 0 Easy
/// (`0x0400028e`), 1 Normal (`0x060000b8`), 2 Heroic (`0x0600028f`) and 3
/// Legendary (`0x09000290`); any other value, the -1 of no session
/// included, is Normal, as the body's switch falls through to it.
fn coop_difficulty(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let difficulty = match game_session(mem)? {
        Some(session) => half(mem, session, SESSION_DIFFICULTY)? as i16,
        None => -1,
    };
    let id = match difficulty {
        0 => 0x0400_028e,
        2 => 0x0600_028f,
        3 => 0x0900_0290,
        _ => 0x0600_00b8,
    };
    Ok(ui_string(mem, id)?)
}

/// `0x0019989d`: the squad session's protocol (`0x00064c40`), combined
/// with the active session's map and variant and, on Live, the squad's
/// mode (`0x00064160`). The target session can supply the map and variant
/// even when the squad supplies the protocol.
fn protocol_kind(mem: &dyn GuestRead) -> Result<Option<u32>, Unread> {
    let Some(squad) = live_session_at(mem, SESSIONS[0])? else {
        return Ok(None);
    };
    let protocol = word(mem, squad, SQUAD_PROTOCOL)?;
    let active = game_session(mem)?;
    let campaign = match active {
        Some(active) => map_in(mem, active)?.is_some_and(|(campaign, _)| campaign != u32::MAX),
        None => false,
    };
    let is_multiplayer = || -> Result<bool, Unread> {
        match active {
            Some(active) => Ok(matches!(word(mem, active, SESSION_VARIANT + VARIANT_TYPE)?, 1..=4 | 7..=9)),
            None => Ok(false),
        }
    };
    Ok(match protocol {
        0 | 1 if campaign => Some(protocol * 2),
        0 | 1 if is_multiplayer()? => Some(protocol * 2 + 1),
        2 => match word(mem, squad, SQUAD_MODE)? {
            1 if campaign => Some(4),
            1 if is_multiplayer()? => Some(5),
            2 => Some(6),
            _ => None,
        },
        _ => None,
    })
}

/// `0x0022d93b`: update the remembered ID for a recognized kind, then
/// resolve that ID in the current UI locale.
fn active_protocol(mem: &dyn GuestRead, remember: &mut impl FnMut(TokenState)) -> Result<Vec<u16>, Gap> {
    let id = match protocol_kind(mem)? {
        Some(0) => 0x1000_05be,
        Some(1) => 0x1200_05c0,
        Some(2) => 0x1000_05c1,
        Some(3) => 0x1200_05c3,
        Some(4) => 0x0900_05c4,
        Some(5) => 0x0b00_05c6,
        Some(6) => 0x0e00_05c8,
        _ => return Ok(ui_string(mem, word(mem, PROTOCOL_STRING, 0)?)?),
    };
    remember(TokenState::ProtocolString(id));
    Ok(ui_string(mem, id)?)
}

/// `0x0022d456`: the name of the variant's game type from the UI tag's
/// second `unic` (`+0x14c`); the static buffer `0x0055c6e4` as it stands
/// when no string is looked up (no UI tag, a type with no name).
fn gametype(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let stale = || -> Result<Vec<u16>, Unread> {
        let mut out = Vec::new();
        for i in 0..MAX_UNITS as u32 {
            match half(mem, GAMETYPE_BUFFER, 2 * i)? {
                0 => break,
                u => out.push(u),
            }
        }
        Ok(out)
    };
    let Some(ui) = shared_globals(mem).ok_or(Unread::Unreadable)? else {
        return Ok(stale()?);
    };
    let variant = session_variant(mem)?.unwrap_or(DEFAULT_VARIANT);
    let id = match word(mem, variant, VARIANT_TYPE)? {
        0 => 0x0800_010b,
        1 => 0x1000_010d,
        2 => 0x0600_010f,
        3 => 0x0700_0110,
        4 => 0x1000_0111,
        7 => 0x0a00_0113,
        8 => 0x0b00_0115,
        9 => 0x0700_010e,
        _ => return Ok(stale()?),
    };
    match locale_string(mem, word(mem, ui.addr, Wigl::GAME_TYPE_STRINGS.offset)?, id)? {
        Some(text) => Ok(text),
        None => Ok(stale()?),
    }
}

/// `0x0022da65` (`0x0013934d`): the HUD scoreboard's string for the
/// unit, a wide string in the record at `[HUD + 0x1bc]`; nothing with
/// no record.
fn scoreboard(mem: &dyn GuestRead, unit: u16) -> Result<Vec<u16>, Gap> {
    let record = word(mem, word(mem, HUD_STATE, 0)?, HUD_SCORES)?;
    if record == 0 {
        return Ok(Vec::new());
    }
    let at = match unit {
        0xe42d => 0x1bc,
        0xe42e => 0x208,
        0xe42f => 0x134,
        _ => 0x176,
    };
    Ok(wide(mem, record.wrapping_add(at))?)
}

/// `0x0022da0d`: `??`, then the betraying player's name when its datum
/// names a live entry of the players table (`0x0016bae0`: index under
/// the count, the entry's salt its upper half).
fn betrayer(mem: &dyn GuestRead) -> Result<Vec<u16>, Gap> {
    let datum = word(mem, word(mem, HUD_STATE, 0)?, HUD_BETRAYER)?;
    let unknown = vec![UNKNOWN, UNKNOWN];
    if datum == u32::MAX {
        return Ok(unknown);
    }
    let table = word(mem, PLAYERS, 0)?;
    let index = datum & 0xffff;
    if index as i32 >= word(mem, table, 0x38)? as i32 {
        return Ok(unknown);
    }
    let entry = word(mem, table, 0x24)?.wrapping_mul(index).wrapping_add(word(mem, table, 0x44)?);
    let salt = half(mem, entry, 0)?;
    if salt == 0 || i32::from(salt as i16) != (datum as i32) >> 16 {
        return Ok(unknown);
    }
    Ok(wide(mem, entry.wrapping_add(PLAYER_NAME))?)
}

/// `0x0014de70` and the profile the UI user's player holds: its
/// controller layout's address, `None` with no user (`Some(None)` when
/// the profile names no layout).
fn layout(mem: &dyn GuestRead) -> Result<Option<Option<u32>>, Unread> {
    let user = word(mem, UI_USER, 0)?;
    if user == u32::MAX {
        return Ok(None);
    }
    let player = word(mem, word(mem, USERS, 0)?, user.wrapping_mul(4).wrapping_add(0xc))?;
    if player == u32::MAX {
        return Ok(None);
    }
    let profiles = word(mem, word(mem, PROFILES, 0)?, 0x44)?;
    let profile = profiles.wrapping_add((player & 0xffff) * PROFILE_BYTES);
    let index = word(mem, profile, PROFILE_LAYOUT)?;
    if index == u32::MAX {
        return Ok(Some(None));
    }
    Ok(Some(Some(LAYOUTS.wrapping_add(index.wrapping_mul(LAYOUT_BYTES)))))
}

/// `0x0022dcbc`: the action's button in the layout, `0xe100` plus it for
/// 0 to 13, an animated stick for 14 and 15 (its first unit), else `?`.
/// Dual fire is the trigger the layout does not fire with: its byte at
/// `+0xf` 7 gives 6, else 7. No user writes `?`; no layout, nothing.
fn button(mem: &dyn GuestRead, unit: u16) -> Result<Vec<u16>, Gap> {
    let at = match unit {
        BUTTON_FIRST..=BUTTON_LAST => Some(u32::from(unit - BUTTON_FIRST)),
        DUAL_FIRE => None,
        _ => unimplemented!("ui text: button token {unit:#x}"),
    };
    let layout = match layout(mem)? {
        None => return Ok(vec![UNKNOWN]),
        Some(None) => return Ok(Vec::new()),
        Some(Some(layout)) => layout,
    };
    let byte = |n: u32| -> Result<u8, Unread> {
        let a = layout.wrapping_add(n);
        Ok((word(mem, a & !3, 0)? >> ((a & 3) * 8)) as u8)
    };
    let bound = match at {
        Some(n) => byte(LAYOUT_BUTTONS + n)?,
        None if byte(0xf)? == 7 => 6,
        None => 7,
    };
    let clock = || word(mem, UI_CLOCK, 0);
    Ok(vec![match bound {
        0..=13 => 0xe100 + u16::from(bound),
        14 => animated(clock()?, ANIMATED_LEFT),
        15 => animated(clock()?, ANIMATED_RIGHT),
        _ => UNKNOWN,
    }])
}

/// `0x0022df04`: the layout's sticks (`+0x18`): 0 and 2 put moving on
/// the left stick (`0xe110`) and looking on the right (`0xe111`), 1 and
/// 3 the other way round. No user, no layout or another value: nothing.
fn stick(mem: &dyn GuestRead, unit: u16) -> Result<Vec<u16>, Gap> {
    let Some(Some(layout)) = layout(mem)? else { return Ok(Vec::new()) };
    let sticks = half(mem, layout, LAYOUT_STICKS)? as i16;
    let swapped = match sticks {
        0 | 2 => false,
        1 | 3 => true,
        _ => return Ok(Vec::new()),
    };
    Ok(match (unit, swapped) {
        (STICK_MOVE, false) | (STICK_LOOK, true) => vec![0xe110],
        (STICK_MOVE, true) | (STICK_LOOK, false) => vec![0xe111],
        _ => Vec::new(),
    })
}

/// `0x0022e1ed`: the stick's frame by the UI clock modulo 500: under 166
/// the first, under 333 the second, else the third (left `0xe12c` to
/// `0xe12e`, right `0xe12f` to `0xe131`); another unit is `?`.
fn animated(clock: u32, unit: u16) -> u16 {
    let frame = match clock % 500 {
        0..166 => 0,
        166..333 => 1,
        _ => 2,
    };
    match unit {
        ANIMATED_LEFT => 0xe12c + frame,
        ANIMATED_RIGHT => 0xe12f + frame,
        _ => UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    const SCREENS: u32 = 0x004e_0350;
    const TAGS: u32 = 0x004e_3b44;
    const LOCALES: u32 = 0x188;

    use super::*;
    use std::collections::BTreeMap;

    fn write(mem: &dyn GuestRead, unit: u16, handler: u32) -> Result<Vec<u16>, Gap> {
        super::write(mem, unit, handler, &mut |_| {})
    }

    struct Mem(BTreeMap<u32, u32>);
    impl GuestRead for Mem {
        fn read_u32(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    /// User 1 is player 2, whose profile names layout 3: actions 0 to 3
    /// on buttons 5, 14, 15 and 20, dual fire's byte `bytes[7]`, the
    /// sticks `sticks`.
    fn user(fire: u8, sticks: u16) -> Mem {
        let mut m = Mem(BTreeMap::new());
        let layout = LAYOUTS + 3 * LAYOUT_BYTES;
        m.0.insert(UI_USER, 1);
        m.0.insert(USERS, 0x9000);
        m.0.insert(0x9000 + 4 + 0xc, 2);
        m.0.insert(PROFILES, 0xa000);
        m.0.insert(0xa044, 0xb000);
        m.0.insert(0xb000 + 2 * PROFILE_BYTES + PROFILE_LAYOUT, 3);
        m.0.insert(layout + 8, u32::from_le_bytes([5, 14, 15, 20]));
        m.0.insert(layout + 0xc, u32::from(fire) << 24);
        m.0.insert(layout + 0x18, u32::from(sticks));
        m.0.insert(UI_CLOCK, 1200);
        m
    }

    #[test]
    fn a_button_token_is_the_glyph_of_the_button_its_action_is_bound_to() {
        let m = user(0, 0);
        let b = |unit| write(&m, unit, 0x0022_dcbc);
        assert_eq!(b(BUTTON_FIRST), Ok(vec![0xe105]));
        assert_eq!(b(BUTTON_FIRST + 1), Ok(vec![0xe12d]), "14: the left stick's frame at 1200");
        assert_eq!(b(BUTTON_FIRST + 2), Ok(vec![0xe130]));
        assert_eq!(b(BUTTON_FIRST + 3), Ok(vec![UNKNOWN]));
        assert_eq!(b(DUAL_FIRE), Ok(vec![0xe107]));
        assert_eq!(write(&user(7, 0), DUAL_FIRE, 0x0022_dcbc), Ok(vec![0xe106]));
    }

    #[test]
    fn a_button_token_with_no_user_is_a_question_mark_and_with_no_layout_nothing() {
        let mut m = user(0, 0);
        m.0.insert(0xb000 + 2 * PROFILE_BYTES + PROFILE_LAYOUT, u32::MAX);
        assert_eq!(write(&m, BUTTON_FIRST, 0x0022_dcbc), Ok(Vec::new()));
        m.0.insert(UI_USER, u32::MAX);
        assert_eq!(write(&m, BUTTON_FIRST, 0x0022_dcbc), Ok(vec![UNKNOWN]));
    }

    #[test]
    fn the_stick_tokens_follow_the_layouts_sticks() {
        for (sticks, moving, looking) in [(0, 0xe110, 0xe111), (1, 0xe111, 0xe110), (2, 0xe110, 0xe111), (3, 0xe111, 0xe110)] {
            let m = user(0, sticks);
            assert_eq!(write(&m, STICK_MOVE, 0x0022_df04), Ok(vec![moving]));
            assert_eq!(write(&m, STICK_LOOK, 0x0022_df04), Ok(vec![looking]));
        }
        assert_eq!(write(&user(0, 4), STICK_MOVE, 0x0022_df04), Ok(Vec::new()));
    }

    #[test]
    fn an_animated_stick_has_three_frames_a_cycle_of_500_ticks() {
        assert_eq!([0, 165, 166, 332, 333, 499, 500].map(|t| animated(t, ANIMATED_LEFT)), [0xe12c, 0xe12c, 0xe12d, 0xe12d, 0xe12e, 0xe12e, 0xe12c]);
        assert_eq!(animated(400, ANIMATED_RIGHT), 0xe131);
        assert_eq!(animated(0, 0xe000), UNKNOWN);
    }

    #[test]
    fn the_round_clock_is_minutes_and_seconds_while_the_round_is_on() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(ROUND_STATE, 0x9000);
        m.0.insert(0x9008, 2);
        m.0.insert(ROUND_TIMES, 0xa000);
        let left = |m: &mut Mem, secs: i16| m.0.insert(0xa000 + ROUND_LEFT, u32::from(secs as u16));
        left(&mut m, 125);
        assert_eq!(write(&m, 0xe423, 0x0022_da75), Ok(text("2:05")));
        left(&mut m, 59);
        assert_eq!(write(&m, 0xe423, 0x0022_da75), Ok(text(" :59")), "no minutes: a space");
        left(&mut m, -3);
        assert_eq!(write(&m, 0xe423, 0x0022_da75), Ok(text(" :00")), "below 0 is 0");
        left(&mut m, 600);
        assert_eq!(write(&m, 0xe423, 0x0022_da75), Ok(text("10:00")));
        m.0.insert(0x9008, 1);
        assert_eq!(write(&m, 0xe423, 0x0022_da75), Ok(Vec::new()), "the state is not 2");
        assert_eq!(try_write(&m, 0xe43d, 0x0022_e0df), Ok(None));
    }

    #[test]
    fn a_body_not_ported_draws_as_nothing() {
        assert_eq!(write(&user(0, 0), 0xe43d, 0x0022_e0df), Ok(Vec::new()));
    }

    fn put_wide(m: &mut Mem, at: u32, text: &str) {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.push(0);
        units.resize(units.len().next_multiple_of(2), 0);
        for (i, pair) in units.chunks(2).enumerate() {
            m.0.insert(at + 4 * i as u32, u32::from(pair[0]) | u32::from(pair[1]) << 16);
        }
    }

    fn text(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn the_clock_tokens_write_its_fields_twelve_hour_past_noon() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(YEAR & !3, 2026 << 16);
        m.0.insert(MONTH, 11);
        m.0.insert(DAY, 28 | 15 << 16);
        m.0.insert(MINUTE, 7);
        assert_eq!(write(&m, 0xe43e, 0x0022_e148), Ok(text("3")));
        assert_eq!(write(&m, 0xe43f, 0x0022_e148), Ok(text("15")));
        assert_eq!(write(&m, 0xe440, 0x0022_e179), Ok(text("07")));
        assert_eq!(write(&m, 0xe441, 0x0022_e196), Ok(text("28")));
        assert_eq!(write(&m, 0xe442, 0x0022_e1b3), Ok(text("11")));
        assert_eq!(write(&m, 0xe443, 0x0022_e1d0), Ok(text("2026")));
        m.0.insert(DAY, 28 | 12 << 16);
        assert_eq!(write(&m, 0xe43e, 0x0022_e148), Ok(text("12")), "noon stays 12");
    }

    #[test]
    fn the_variant_is_the_sessions_in_a_game_else_the_default() {
        let mut m = Mem(BTreeMap::new());
        put_wide(&mut m, DEFAULT_VARIANT + VARIANT_NAME, "Slayer");
        m.0.insert(SESSION_ON & !3, 0);
        assert_eq!(write(&m, 0xe40a, 0x0022_d503), Ok(text("Slayer")));
        m.0.insert(SESSION_ON & !3, 1);
        m.0.insert(SESSION_STATE, 8);
        m.0.insert(SESSIONS[1], 0x10_0000);
        m.0.insert(0x10_0000 + SESSION_MODE, 4);
        put_wide(&mut m, 0x10_0000 + SESSION_VARIANT + VARIANT_NAME, "Rockets");
        assert_eq!(write(&m, 0xe40a, 0x0022_d503), Ok(text("Rockets")));
        m.0.insert(0x10_0000 + SESSION_MODE, 2);
        assert_eq!(write(&m, 0xe40a, 0x0022_d503), Ok(text("Slayer")), "mode 2 is no game");
    }

    #[test]
    fn the_hud_tokens_write_the_quantity_and_the_betrayer() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(HUD_STATE, 0x2000);
        m.0.insert(0x2000 + HUD_QUANTITY, 3);
        m.0.insert(0x2000 + HUD_BETRAYER, u32::MAX);
        assert_eq!(write(&m, 0xe422, 0x0022_d9e0), Ok(text("3")));
        assert_eq!(write(&m, 0xe458, 0x0022_da0d), Ok(text("??")));
        m.0.insert(PLAYERS, 0x3000);
        m.0.insert(0x3000 + 0x38, 4);
        m.0.insert(0x3000 + 0x24, 0x100);
        m.0.insert(0x3000 + 0x44, 0x4000);
        m.0.insert(0x4200, 0xe0ab);
        put_wide(&mut m, 0x4200 + PLAYER_NAME, "Ash");
        m.0.insert(0x2000 + HUD_BETRAYER, 0xe0ab_0002);
        assert_eq!(write(&m, 0xe458, 0x0022_da0d), Ok(text("Ash")));
        m.0.insert(0x2000 + HUD_BETRAYER, 0xe0ac_0002);
        assert_eq!(write(&m, 0xe458, 0x0022_da0d), Ok(text("??")), "a stale salt");
    }

    #[test]
    fn the_small_tokens_write_their_static_state() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(NEW_CONTENT & !3, 0);
        assert_eq!(write(&m, 0xe45c, 0x0022_d7a1), Ok(Vec::new()));
        m.0.insert(NEW_CONTENT & !3, 1 << 8);
        assert_eq!(write(&m, 0xe45c, 0x0022_d7a1), Ok(vec![0xe007]));
        m.0.insert(LIVE_DRIVER_GAMERTAG, u32::from_le_bytes([b'A', 0xe9, b'z', 0]));
        assert_eq!(write(&m, 0xe420, 0x0022_d99e), Ok(vec![0x41, 0x25a1, 0x7a]));
        assert_eq!(write(&m, 0xe415, 0x0022_d82c), Ok(Vec::new()));
    }

    fn put_bytes(m: &mut Mem, at: u32, bytes: &[u8]) {
        for (i, chunk) in bytes.chunks(4).enumerate() {
            let mut w = [0u8; 4];
            w[..chunk.len()].copy_from_slice(chunk);
            m.0.insert(at + 4 * i as u32, u32::from_le_bytes(w));
        }
    }

    /// A UI tag whose two `unic`s hold one table of strings (`ids`, each
    /// the string after it in `texts`), language 0, loaded.
    fn locale(ids: &[u32], texts: &[&str]) -> Mem {
        let mut m = Mem(BTreeMap::new());
        let (globals, block, tags) = (0x1_0000, 0x1_1000, 0x2_0000);
        m.0.insert(SCREENS, 0x5000);
        m.0.insert(0x5000 + 0x10, 0);
        m.0.insert(GLOBALS, globals);
        m.0.insert(globals + 0x110, 1);
        m.0.insert(globals + 0x114, block);
        m.0.insert(block + 0x8c, 2);
        m.0.insert(TAGS, tags);
        m.0.insert(tags + 2 * 0x10 + 8, 0x2_1000);
        m.0.insert(0x2_1000 + 4, 3);
        m.0.insert(tags + 3 * 0x10 + 8, 0x2_2000);
        m.0.insert(0x2_2000 + 0x11c, 4);
        m.0.insert(0x2_2000 + 0x14c, 5);
        m.0.insert(tags + 4 * 0x10 + 8, 0x2_3000);
        m.0.insert(tags + 5 * 0x10 + 8, 0x2_4000);
        for unic in [0x2_3000, 0x2_4000] {
            m.0.insert(unic + 0x10, ids.len() as u32 * 0x1_0000);
        }
        m.0.insert(LANGUAGE, 0);
        let table = globals + LOCALES;
        m.0.insert(table, 0x3_0000);
        m.0.insert(table + 4, 0x3_1000);
        m.0.insert(table + 8, ids.len() as u32);
        m.0.insert(table + 0x18, 1);
        let mut at = 0;
        for (i, (id, text)) in ids.iter().zip(texts).enumerate() {
            m.0.insert(0x3_0000 + 8 * i as u32, *id);
            m.0.insert(0x3_0000 + 8 * i as u32 + 4, at);
            let mut bytes = text.as_bytes().to_vec();
            bytes.push(0);
            put_bytes(&mut m, 0x3_1000 + at, &bytes);
            at += (bytes.len() as u32).next_multiple_of(4);
        }
        m
    }

    #[test]
    fn ui_strings_use_the_selected_language_range_and_table() {
        let mut m = locale(&[41, 42], &["first", "second"]);
        m.0.insert(LANGUAGE, 1);
        m.0.insert(0x2_3000 + 0x14, 0x0001_0001); // start 1, count 1
        let english = 0x1_0000 + 0x188;
        for off in [0, 4, 8, 0x18] {
            let value = m.0.remove(&(english + off)).unwrap();
            m.0.insert(english + 0x1c + off, value);
        }
        m.0.insert(EMPTY_STRING & !3, 0);
        assert!(ui_string(&m, 41).unwrap().is_empty());
        assert_eq!(ui_string(&m, 42).unwrap(), "second".encode_utf16().collect::<Vec<_>>());
    }

    #[test]
    fn ui_globals_uses_the_scenario_halfword_and_the_low_tag_slot() {
        let mut m = locale(&[42], &["ready"]);
        m.0.remove(&(0x1_1000 + 0x8c));
        for (kind, field) in [(0, 0x8c), (1, 0x94), (2, 0x84)] {
            m.0.insert(0x5000 + 0x10, 0xabcd_0000 | kind);
            m.0.insert(0x1_1000 + field, 0x1234_0002);
            assert_eq!(ui_string(&m, 42), Ok("ready".encode_utf16().collect()), "kind {kind}");
            m.0.remove(&(0x1_1000 + field));
        }
        m.0.insert(0x5000 + 0x10, 3);
        assert_eq!(ui_string(&m, 42), Ok(Vec::new()));
    }

    #[test]
    fn ui_globals_distinguishes_absent_and_unreadable_interfaces() {
        let mut m = locale(&[], &[]);
        m.0.remove(&(0x1_1000 + 0x8c));
        assert_eq!(ui_string(&m, 42), Err(Unread::Unreadable));
        m.0.insert(0x1_1000 + 0x8c, u32::MAX);
        assert_eq!(ui_string(&m, 42), Ok(Vec::new()));

        // The scenario field would wrap to a readable absent datum.
        m.0.insert(0x1_0000 + 0x114, 0xffff_ff80);
        m.0.insert(0x0c, u32::MAX);
        assert_eq!(ui_string(&m, 42), Err(Unread::Unreadable));
        m.0.insert(0x1_0000 + 0x110, 0);
        m.0.remove(&(0x1_0000 + 0x114));
        assert_eq!(ui_string(&m, 42), Ok(Vec::new()));
    }

    fn in_game(m: &mut Mem, flags: u32) {
        m.0.insert(SESSION_ON & !3, 1);
        m.0.insert(SESSION_STATE, 8);
        m.0.insert(SESSIONS[1], 0x4_0000);
        m.0.insert(0x4_0000 + SESSION_MODE, 4);
        m.0.insert(0x4_0000 + SESSION_VARIANT + VARIANT_FLAGS, flags);
    }

    #[test]
    fn map_name_uses_the_session_list_language_then_menu_selection_then_cache() {
        let mut m = Mem(BTreeMap::new());
        let (globals, levels, campaign, multiplayer) = (0x1_0000, 0x1_1000, 0x2_0000, 0x3_0000);
        let active = 0x4_0000;
        m.0.insert(GLOBALS, globals);
        m.0.insert(globals + MATG_LEVELS as u32, 1);
        m.0.insert(globals + MATG_LEVELS as u32 + 4, levels);
        m.0.insert(levels + LEVEL_DATA_CAMPAIGN as u32, 2);
        m.0.insert(levels + LEVEL_DATA_CAMPAIGN as u32 + 4, campaign);
        m.0.insert(levels + LEVEL_DATA_MP as u32, 1);
        m.0.insert(levels + LEVEL_DATA_MP as u32 + 4, multiplayer);
        m.0.insert(LANGUAGE, 2);
        m.0.insert(campaign + 4, 20);
        m.0.insert(campaign + CAMPAIGN_LEVEL_SIZE as u32 + 4, 30);
        m.0.insert(multiplayer, 20);
        put_wide(&mut m, campaign + CAMPAIGN_NAME as u32 + 0x80, "Campaign");
        put_wide(&mut m, campaign + CAMPAIGN_LEVEL_SIZE as u32 + CAMPAIGN_NAME as u32 + 0x80, "Sélection");
        put_wide(&mut m, multiplayer + MP_NAME as u32, "English");
        put_wide(&mut m, multiplayer + MP_NAME as u32 + 0x80, "Multijoueur");
        put_wide(&mut m, MAP_NAME_BUFFER, "Last name");
        m.0.insert(SELECTED_CAMPAIGN, 1);
        m.0.insert(SELECTED_MAP, 30);
        in_game(&mut m, 0);
        m.0.insert(active + SESSION_CAMPAIGN_ID, u32::MAX);
        m.0.insert(active + SESSION_MAP_ID, 20);
        m.0.insert(active + SESSION_MAP_PATH, u32::from(b'm'));

        let resolve = |m: &Mem| write(m, MAP_NAME, 0x0022_d5a7);
        assert_eq!(resolve(&m), Ok(text("Multijoueur")));
        m.0.insert(active + SESSION_CAMPAIGN_ID, 1);
        assert_eq!(resolve(&m), Ok(text("Campaign")));
        m.0.insert(active + SESSION_MAP_PATH, 0);
        assert_eq!(resolve(&m), Ok(text("Sélection")), "session path is empty");
        m.0.insert(active + SESSION_MAP_PATH, u32::from(b'm'));
        m.0.insert(active + SESSION_MAP_ID, 40);
        assert_eq!(resolve(&m), Ok(text("Sélection")), "session map has no row");
        m.0.insert(SELECTED_MAP, u32::MAX);
        assert_eq!(resolve(&m), Ok(text("Last name")));
    }

    /// A globals tag whose campaign list holds the retail rows around Cairo
    /// Station (campaign 1, map 105, `01b_spacestation`): the session holds
    /// `campaign` and `map`.
    fn coop_panel(campaign: u32, map: u32) -> Mem {
        let mut m = Mem(BTreeMap::new());
        let (globals, levels, rows) = (0x1_0000, 0x1_1000, 0x2_0000);
        m.0.insert(GLOBALS, globals);
        m.0.insert(globals + MATG_LEVELS as u32, 1);
        m.0.insert(globals + MATG_LEVELS as u32 + 4, levels);
        m.0.insert(levels + LEVEL_DATA_CAMPAIGN as u32, 2);
        m.0.insert(levels + LEVEL_DATA_CAMPAIGN as u32 + 4, rows);
        m.0.insert(LANGUAGE, 0);
        for (n, (campaign_of_row, map_of_row, name, description)) in [
            (1u32, 101u32, "Armory", "Suit up, prepare for battle."),
            (1, 105, "Cairo Station", "Defend the station's MAC-gun from Covenant boarders."),
        ]
        .iter()
        .enumerate()
        {
            let (campaign_of_row, map_of_row) = (*campaign_of_row, *map_of_row);
            let row = rows + n as u32 * CAMPAIGN_LEVEL_SIZE as u32;
            m.0.insert(row, campaign_of_row);
            m.0.insert(row + 4, map_of_row);
            put_wide(&mut m, row + CAMPAIGN_NAME as u32, name);
            put_wide(&mut m, row + CAMPAIGN_DESC as u32, description);
        }
        in_game(&mut m, 0);
        m.0.insert(0x4_0000 + SESSION_CAMPAIGN_ID, campaign);
        m.0.insert(0x4_0000 + SESSION_MAP_ID, map);
        m.0.insert(0x4_0000 + SESSION_MAP_PATH, u32::from(b'm'));
        m
    }

    #[test]
    fn the_coop_level_tokens_name_the_sessions_campaign_level() {
        let cairo = coop_panel(1, 105);
        assert_eq!(write(&cairo, 0xe426, 0x0022_db96), Ok(text("Cairo Station")));
        assert_eq!(
            write(&cairo, 0xe427, 0x0022_dbe0),
            Ok(text("Defend the station's MAC-gun from Covenant boarders."))
        );
        let armory = coop_panel(1, 101);
        assert_eq!(write(&armory, 0xe426, 0x0022_db96), Ok(text("Armory")));

        // A multiplayer map (no campaign) and a map with no row write nothing,
        // where `mapname` would fall back to the multiplayer list.
        for m in [coop_panel(u32::MAX, 20), coop_panel(1, 40)] {
            assert_eq!(write(&m, 0xe426, 0x0022_db96), Ok(Vec::new()));
            assert_eq!(write(&m, 0xe427, 0x0022_dbe0), Ok(Vec::new()));
        }
        // No session at all, and an unreadable language, draw nothing.
        let mut none = coop_panel(1, 105);
        none.0.insert(SESSION_ON & !3, 0);
        assert_eq!(write(&none, 0xe426, 0x0022_db96), Ok(Vec::new()));
        let mut language = coop_panel(1, 105);
        language.0.insert(LANGUAGE, 9);
        assert!(write(&language, 0xe426, 0x0022_db96).is_err(), "language 9 is not read");
    }

    #[test]
    fn the_coop_difficulty_names_the_sessions_difficulty() {
        let ids = [0x0400_028e, 0x0600_00b8, 0x0600_028f, 0x0900_0290];
        let labels = ["Easy", "Normal", "Heroic", "Legendary"];
        let mut m = locale(&ids, &labels);
        in_game(&mut m, 0);
        for (difficulty, label) in labels.iter().enumerate() {
            m.0.insert(0x4_0000 + SESSION_DIFFICULTY, difficulty as u32);
            assert_eq!(write(&m, 0xe428, 0x0022_dc2a), Ok(text(label)), "difficulty {difficulty}");
        }
        // Any other value, and no session, are Normal.
        for difficulty in [4u32, 0xffff] {
            m.0.insert(0x4_0000 + SESSION_DIFFICULTY, difficulty);
            assert_eq!(write(&m, 0xe428, 0x0022_dc2a), Ok(text("Normal")));
        }
        m.0.insert(SESSION_ON & !3, 0);
        assert_eq!(write(&m, 0xe428, 0x0022_dc2a), Ok(text("Normal")), "no session");
    }

    #[test]
    fn protocol_uses_the_squad_with_the_selected_sessions_map_or_variant() {
        let ids = [
            0x1000_05be, 0x1200_05c0, 0x1000_05c1, 0x1200_05c3,
            0x0900_05c4, 0x0b00_05c6, 0x0e00_05c8,
        ];
        let labels = ["Type 0", "Type 1", "Type 2", "Type 3", "Type 4", "Type 5", "Type 6"];
        let mut m = locale(&ids, &labels);
        in_game(&mut m, 0);
        let (active, squad) = (0x4_0000, 0x5_0000);
        m.0.insert(SESSIONS[0], squad);
        m.0.insert(squad + SESSION_MODE, 3);
        m.0.insert(active + SESSION_MAP_ID, 20);
        m.0.insert(active + SESSION_MAP_PATH, u32::from(b'm'));
        m.0.insert(PROTOCOL_STRING, ids[2]);
        for (protocol, campaign, mode, variant, expected) in [
            (0, 1, 0, 5, 0),
            (0, u32::MAX, 0, 1, 1),
            (1, 1, 0, 5, 2),
            (1, u32::MAX, 0, 4, 3),
            (2, 1, 1, 0, 4),
            (2, u32::MAX, 1, 9, 5),
            (2, u32::MAX, 2, 0, 6),
        ] {
            m.0.insert(squad + SQUAD_PROTOCOL, protocol);
            m.0.insert(active + SESSION_CAMPAIGN_ID, campaign);
            m.0.insert(squad + SQUAD_MODE, mode);
            m.0.insert(active + SESSION_VARIANT + VARIANT_TYPE, variant);
            let mut remembered = None;
            let resolve = try_write_with_state(&m, MULTIPLAYER_PROTOCOL, 0x0022_d93b, &mut |state| {
                if let TokenState::ProtocolString(id) = state {
                    remembered = Some(id);
                }
            });
            assert_eq!(resolve, Ok(Some(text(labels[expected]))));
            assert_eq!(remembered, Some(ids[expected]));
        }
        m.0.insert(squad + SQUAD_PROTOCOL, 2);
        m.0.insert(squad + SQUAD_MODE, 1);
        m.0.insert(active + SESSION_VARIANT + VARIANT_TYPE, 6);
        assert_eq!(
            write(&m, MULTIPLAYER_PROTOCOL, 0x0022_d93b),
            Ok(text(labels[2])),
            "variant 6 has no multiplayer label, so the remembered ID is localized",
        );
    }

    #[test]
    fn the_variant_option_tokens_look_up_their_string_by_the_flags() {
        let mut m = locale(&[0x0200_0181, 0x0300_0182, 0x0700_0183, 0x0800_0184, 0x0600_00b8], &["Sensor on", "Sensor off", "Teams", "Free for all", "Rockets"]);
        m.0.insert(SESSION_ON & !3, 0);
        assert_eq!(write(&m, 0xe40b, 0x0022_d62b), Ok(text("Sensor off")), "no game: no variant");
        assert_eq!(write(&m, 0xe40c, 0x0022_d655), Ok(text("Free for all")));
        in_game(&mut m, 2);
        assert_eq!(write(&m, 0xe40b, 0x0022_d62b), Ok(text("Sensor on")));
        assert_eq!(write(&m, 0xe40c, 0x0022_d655), Ok(text("Free for all")));
        in_game(&mut m, 1);
        assert_eq!(write(&m, 0xe40b, 0x0022_d62b), Ok(text("Sensor off")));
        assert_eq!(write(&m, 0xe40c, 0x0022_d655), Ok(text("Teams")));
        assert_eq!(write(&m, 0xe40e, 0x0022_d67c), Ok(text("Rockets")));
        m.0.insert(LOCALES + 0x1_0000 + 0x18, 0);
        assert_eq!(write(&m, 0xe40e, 0x0022_d67c), Ok(Vec::new()), "table not loaded");
    }

    #[test]
    fn a_string_the_table_lacks_is_the_empty_one_and_no_tag_writes_nothing() {
        let mut m = locale(&[0x0600_00b8], &["Rockets"]);
        m.0.insert(EMPTY_STRING & !3, 0);
        m.0.insert(SESSION_ON & !3, 0);
        assert_eq!(write(&m, 0xe40b, 0x0022_d62b), Ok(Vec::new()));
        m.0.insert(SCREENS, 0);
        assert_eq!(write(&m, 0xe40e, 0x0022_d67c), Ok(Vec::new()));
    }

    #[test]
    fn the_game_type_names_its_type_else_the_static_buffer() {
        let mut m = locale(&[0x0700_0110], &["Oddball"]);
        m.0.insert(SESSION_ON & !3, 0);
        m.0.insert(DEFAULT_VARIANT + VARIANT_TYPE, 3);
        put_bytes(&mut m, GAMETYPE_BUFFER, &[b'o', 0, b'l', 0, 0, 0, 0, 0]);
        assert_eq!(write(&m, 0xe409, 0x0022_d456), Ok(text("Oddball")));
        m.0.insert(DEFAULT_VARIANT + VARIANT_TYPE, 5);
        assert_eq!(write(&m, 0xe409, 0x0022_d456), Ok(text("ol")), "type 5 has no name");
        m.0.insert(DEFAULT_VARIANT + VARIANT_TYPE, 12);
        assert_eq!(write(&m, 0xe409, 0x0022_d456), Ok(text("ol")));
        m.0.insert(DEFAULT_VARIANT + VARIANT_TYPE, 3);
        m.0.insert(SCREENS, 0);
        assert_eq!(write(&m, 0xe409, 0x0022_d456), Ok(text("ol")), "no UI tag");
    }

    #[test]
    fn a_gamertag_token_reads_its_players_record_as_narrow_text() {
        let mut m = Mem(BTreeMap::new());
        put_bytes(&mut m, GAMER_PLAYERS, b"One\0");
        put_bytes(&mut m, GAMER_PLAYERS + 3 * GAMER_STRIDE, b"Four\0");
        assert_eq!(write(&m, 0xe429, 0x0022_d6ee), Ok(text("One")));
        assert_eq!(write(&m, 0xe42c, 0x0022_d6ee), Ok(text("Four")));
    }

    #[test]
    fn a_profile_name_token_reads_a_used_records_wide_name() {
        let mut m = Mem(BTreeMap::new());
        let two = PROFILE_RECORDS + 2 * GAMER_STRIDE;
        put_wide(&mut m, two + PROFILE_NAME, "Two");
        m.0.insert(two, 0);
        assert_eq!(write(&m, 0xe411, 0x0022_d68f), Ok(Vec::new()), "unused: bit 7 clear");
        m.0.insert(two, 0x80);
        assert_eq!(write(&m, 0xe411, 0x0022_d68f), Ok(text("Two")));
        put_wide(&mut m, STATIC_PROFILE_NAME, "Static");
        assert_eq!(write(&m, 0xe431, 0x0022_d68f), Ok(text("Static")));
    }

    #[test]
    fn the_scoreboard_tokens_read_the_records_strings() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(HUD_STATE, 0x2000);
        m.0.insert(0x2000 + HUD_SCORES, 0);
        assert_eq!(write(&m, 0xe42d, 0x0022_da65), Ok(Vec::new()));
        m.0.insert(0x2000 + HUD_SCORES, 0x3000);
        for (unit, at) in [(0xe42d, 0x1bc), (0xe42e, 0x208), (0xe42f, 0x134), (0xe430, 0x176)] {
            // The string and the terminator the record ends it with.
            for (i, u) in format!("s{unit:x}").encode_utf16().chain([0]).enumerate() {
                let a = 0x3000 + at + 2 * i as u32;
                *m.0.entry(a & !3).or_insert(0) |= u32::from(u) << ((a & 2) * 8);
            }
            assert_eq!(write(&m, unit, 0x0022_da65), Ok(text(&format!("s{unit:x}"))));
        }
    }

    /// A lobby or game session at `0x10_0000` in the squad slot, in `mode`,
    /// with the networking byte on.
    fn squad(m: &mut Mem, mode: u32) {
        m.0.insert(SESSION_ON & !3, 1);
        m.0.insert(SESSIONS[0], SESSION_AT);
        m.0.insert(SESSION_AT + SESSION_MODE, mode);
    }

    const SESSION_AT: u32 = 0x10_0000;

    fn player_at(slot: u32) -> u32 {
        SESSION_AT + SESSION_PLAYERS + slot * SESSION_PLAYER_BYTES
    }

    #[test]
    fn hopper_tokens_use_localized_descriptor_fields_and_remember_the_slot() {
        let mut m = Mem(BTreeMap::new());
        squad(&mut m, 5);
        m.0.insert(SESSION_AT + SESSION_HOPPER, 2);
        m.0.insert(HOPPER_FILES, 2);
        m.0.insert(HOPPER_FILES + 4, 1);
        m.0.insert(LANGUAGE, 3);
        let descriptor = HOPPER_DESCRIPTORS + 2 * HOPPER_DESCRIPTOR_SIZE;
        m.0.extend([(descriptor, 1), (descriptor + 4, 1), (descriptor + 8, 9)]);
        put_bytes(&mut m, descriptor + 0x0c + 3 * 16, "Équipe\0".as_bytes());
        put_bytes(&mut m, descriptor + 0x9c + 3 * 128, b"Description\0");
        let mut seen = None;
        let title = try_write_with_state(&m, 0xe43a, 0x0022_d52e, &mut |state| {
            if let TokenState::Hopper(slot) = state {
                seen = Some(slot);
            }
        });
        assert_eq!(title, Ok(Some(text("Équipe"))));
        assert_eq!(seen, Some(2));

        m.0.insert(SESSION_AT + SESSION_HOPPER, u32::MAX);
        m.0.insert(LAST_HOPPER, seen.unwrap());
        assert_eq!(write(&m, 0xe43b, 0x0022_d566), Ok(text("Description")));
    }

    #[test]
    fn matchmaking_countdown_reads_the_target_and_keeps_retail_seconds_format() {
        let mut m = Mem(BTreeMap::from([
            (SESSION_STATE, 7),
            (0x0052_7fa0, 0x2000),
            (0x2038, SESSION_AT),
            (SESSION_AT + SESSION_MODE, 5),
            (SESSION_AT + SESSION_COUNTDOWN, 1),
            (SESSION_AT + SESSION_COUNTDOWN + 4, 8),
        ]));
        assert_eq!(write(&m, 0xe45b, 0x0022_d775), Ok(text(":08")));
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN, 0);
        assert_eq!(write(&m, 0xe45b, 0x0022_d775), Ok(text(":--")));
        m.0.insert(SESSION_STATE, 6);
        assert_eq!(write(&m, 0xe45b, 0x0022_d775), Ok(text(":--")));
    }

    #[test]
    fn the_countdown_is_dashes_unless_the_session_type_counts_down() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(LOBBY_ON, 0);
        m.0.insert(SESSION_ON & !3, 0);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("-:--")), "no lobby");
        m.0.insert(LOBBY_ON, 1);
        squad(&mut m, 4);
        // Type 5 is lobby type 7: not a countdown.
        m.0.insert(SESSION_STATE, 5);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("-:--")));
        // Type 3 is not a pregame lobby (start state 1), and counts down at 0.
        m.0.insert(SESSION_STATE, 3);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("0:00")));
        // Type 2 is the pregame lobby: its countdown, 0:00 with none set.
        m.0.insert(SESSION_STATE, 2);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("0:00")), "no countdown set");
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN, 1);
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN + 4, 65);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("1:05")), "the countdown the status line shows");
        // Type 1 is a pregame lobby too, but only a set countdown (start
        // state 10) shows a time.
        m.0.insert(SESSION_STATE, 1);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("1:05")));
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN, 0);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("-:--")), "no countdown set");
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN, 1);
        m.0.insert(SESSION_STATE, 2);
        // With no session in a lobby mode the start state is 0 whatever the type.
        m.0.insert(SESSION_AT + SESSION_MODE, 2);
        assert_eq!(write(&m, 0xe413, 0x0022_d730), Ok(text("0:00")));
    }

    /// A retail string with each token it holds written by its handler, as
    /// the substitution pass does (`0x0022d2ee`), the handler read from
    /// the unit's own body.
    fn resolved(m: &Mem, template: &str) -> String {
        let units: Vec<u16> = template
            .encode_utf16()
            .flat_map(|u| match u {
                0xe413 => write(m, u, 0x0022_d730).expect("the countdown reads"),
                0xe416 => write(m, u, 0x0022_d82f).expect("the leader reads"),
                _ => vec![u],
            })
            .collect();
        String::from_utf16(&units).unwrap()
    }

    /// The pregame lobby's status line in a custom game (session type 2):
    /// the leader waiting to start has no token to write, the countdown
    /// shows its time, and a member sees the leader's name. The strings
    /// are `mainmenu.map`'s (`h2 strings mainmenu`).
    #[test]
    fn the_pregame_status_rows_resolve_to_their_strings() {
        let waiting = "Waiting for you to start the game";
        let counting = "Game start countdown in progress  \u{e413}\r\nPress \u{e102} to cancel";
        let member = "Waiting for \u{e416} to start the game";
        let mut m = Mem(BTreeMap::new());
        m.0.insert(LOBBY_ON, 1);
        squad(&mut m, 4);
        m.0.insert(SESSION_STATE, 2);
        m.0.insert(SESSION_AT + SESSION_LEADER, 7);
        m.0.insert(SESSION_AT + SESSION_PLAYER_MASK, 0b1);
        m.0.insert(player_at(0) + SESSION_PLAYER_MACHINE, 7);
        put_wide(&mut m, player_at(0) + SESSION_PLAYER_NAME, "Alpha");
        // The leader waiting: the string has no token and is drawn as is.
        assert_eq!(resolved(&m, waiting), waiting);
        // A member waits for the leader by name.
        assert_eq!(resolved(&m, member), "Waiting for Alpha to start the game");
        // The countdown: its time, which no longer drops the whole row.
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN, 1);
        m.0.insert(SESSION_AT + SESSION_COUNTDOWN + 4, 5);
        assert_eq!(
            resolved(&m, counting),
            "Game start countdown in progress  0:05\r\nPress \u{e102} to cancel"
        );
    }

    #[test]
    fn the_leader_is_the_player_of_the_leader_peer_else_the_stale_buffer() {
        let mut m = Mem(BTreeMap::new());
        squad(&mut m, 4);
        put_wide(&mut m, LEADER_BUFFER, "old");
        m.0.insert(SESSION_AT + SESSION_LEADER, 7);
        m.0.insert(SESSION_AT + SESSION_PLAYER_MASK, 0b110);
        m.0.insert(player_at(1) + SESSION_PLAYER_MACHINE, 5);
        m.0.insert(player_at(2) + SESSION_PLAYER_MACHINE, 7);
        put_wide(&mut m, player_at(2) + SESSION_PLAYER_NAME, "Cy");
        assert_eq!(write(&m, 0xe416, 0x0022_d82f), Ok(text("Cy")));
        // Slot 0 holds the machine too, but its mask bit is clear.
        m.0.insert(player_at(2) + SESSION_PLAYER_MACHINE, 8);
        assert_eq!(
            write(&m, 0xe416, 0x0022_d82f),
            Ok(text("old")),
            "no leader in the session"
        );
        m.0.insert(SESSION_AT + SESSION_MODE, 2);
        assert_eq!(
            write(&m, 0xe416, 0x0022_d82f),
            Ok(text("old")),
            "no session in a lobby mode"
        );
    }

    #[test]
    fn the_last_delayer_is_the_player_the_delay_record_names() {
        let mut m = Mem(BTreeMap::new());
        squad(&mut m, 4);
        m.0.insert(SESSION_AT + SESSION_PLAYER_MASK, 0b10);
        for n in 0..3 {
            m.0.insert(SESSION_AT + SESSION_DELAY_ID + 4 * n, 0x10 + n);
            m.0.insert(player_at(1) + 4 * n, 0x10 + n);
        }
        put_wide(&mut m, player_at(1) + SESSION_PLAYER_NAME, "Bo");
        m.0.insert(SESSION_AT + SESSION_DELAY_FLAG, 0);
        assert_eq!(write(&m, 0xe414, 0x0022_d80b), Ok(Vec::new()), "no delay");
        m.0.insert(SESSION_AT + SESSION_DELAY_FLAG, 1);
        m.0.insert(SESSION_AT + SESSION_DELAY_SET, 1);
        assert_eq!(write(&m, 0xe414, 0x0022_d80b), Ok(text("Bo")));
        m.0.insert(player_at(1) + 8, 0x99);
        assert_eq!(
            write(&m, 0xe414, 0x0022_d80b),
            Ok(Vec::new()),
            "no player matches"
        );
    }

    #[test]
    fn the_player_count_names_the_larger_sessions_count_clamped_else_the_last_one() {
        let ids = [0x0100_030b, 0x0100_030c, 0x0200_031a];
        let mut m = locale(&ids, &["One", "Two", "Sixteen"]);
        squad(&mut m, 4);
        m.0.insert(SESSION_AT + SESSION_PLAYER_COUNT, 0);
        m.0.insert(SESSIONS[1], 0x11_0000);
        m.0.insert(0x11_0000 + SESSION_MODE, 4);
        m.0.insert(0x11_0000 + SESSION_PLAYER_COUNT, 2);
        assert_eq!(
            write(&m, 0xe425, 0x0022_dad1),
            Ok(text("Two")),
            "the target session's"
        );
        m.0.insert(SESSION_AT + SESSION_PLAYER_COUNT, 40);
        assert_eq!(
            write(&m, 0xe425, 0x0022_dad1),
            Ok(text("Sixteen")),
            "the squad's, clamped"
        );
        m.0.insert(SESSION_AT + SESSION_PLAYER_COUNT, 0);
        m.0.insert(0x11_0000 + SESSION_PLAYER_COUNT, 0);
        m.0.insert(LAST_PLAYER_COUNT, 1);
        assert_eq!(
            write(&m, 0xe425, 0x0022_dad1),
            Ok(text("One")),
            "none: the last kept"
        );
        m.0.insert(LAST_PLAYER_COUNT, 17);
        assert_eq!(
            write(&m, 0xe425, 0x0022_dad1),
            Err(Gap::text("game_player_count"))
        );
    }

    #[test]
    fn the_target_gamertag_is_by_the_players_kind() {
        let mut m = Mem(BTreeMap::new());
        put_bytes(&mut m, TARGET + 4, b"Three\0");
        put_bytes(&mut m, TARGET + 0x10, b"One\0");
        for (kind, want) in [(1, "One"), (2, "One"), (3, "Three"), (4, ""), (0, "")] {
            m.0.insert(TARGET, kind);
            assert_eq!(
                write(&m, 0xe424, 0x0022_daa5),
                Ok(text(want)),
                "kind {kind}"
            );
        }
    }

    #[test]
    fn the_clan_names_need_their_records() {
        let mut m = Mem(BTreeMap::new());
        m.0.insert(DRIVER_CLAN_SET & !3, 0);
        put_wide(&mut m, DRIVER_CLAN + 0xc, "Mine");
        assert_eq!(write(&m, 0xe421, 0x0022_d9b4), Ok(Vec::new()));
        m.0.insert(DRIVER_CLAN_SET & !3, 1 << 16);
        assert_eq!(write(&m, 0xe421, 0x0022_d9b4), Ok(text("Mine")));

        m.0.insert(TARGET, 2);
        m.0.insert(TARGET + 4, 1);
        m.0.insert(TARGET + 8, 0);
        m.0.insert(TARGET_CLAN, 3);
        m.0.insert(TARGET_CLAN + 4, 0);
        put_wide(&mut m, TARGET_CLAN + 0xc, "Crew");
        assert_eq!(write(&m, 0xe437, 0x0022_dfa9), Ok(text("Crew")));
        m.0.insert(TARGET_CLAN, 0);
        assert_eq!(
            write(&m, 0xe437, 0x0022_dfa9),
            Ok(Vec::new()),
            "no clan record"
        );
        m.0.insert(TARGET_CLAN, 3);
        m.0.insert(TARGET, 3);
        assert_eq!(write(&m, 0xe437, 0x0022_dfa9), Ok(Vec::new()), "kind 3");
    }
}
