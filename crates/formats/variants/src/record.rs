//! The 0x130-byte game variant record (the variant at `G+0x13c` in
//! docs/retail/live-gamestate.md, the payload of a saved variant, the tail of a
//! hopper record slot).
//!
//! The record's bytes are the source of truth: [`GameVariant`] wraps them and
//! reads and writes typed values in place, so bytes nobody models survive
//! every edit and `GameVariant::from_bytes(b).to_bytes() == b`.
//!
//! Where each setting lives was read from the game's setting writer
//! (`0x2373be`, the code the editor and the built-in loader both use): it
//! asks a per-setting descriptor (a function from a 0x70-entry pointer
//! table at `0x470828`) for a storage kind, a record offset and a bit or
//! scale, then stores the value. Every scale in this build is 1. [`field`]
//! is our encoding of those answers; the `#[ignore]` test
//! `descriptors_match_the_xbe` decodes the descriptors from `$H2_XBE` and
//! checks it entry by entry. The limits in [`check`] are what the game's
//! record clean-up (`0x19d650`) leaves alone (docs/formats/variants/variants.md).

use std::fmt;

pub const RECORD_SIZE: usize = 0x130;
/// UTF-16 name at `+4`, 32 units; the clean-up zeroes the last one.
pub const NAME_AT: usize = 0x04;
pub const NAME_UNITS: usize = 32;
pub const MAX_NAME_UNITS: usize = NAME_UNITS - 1;
/// Byte `+0` bit 0: the built-in flag (cleared when the game copies a
/// built-in for editing, `0x212b2c`; inferred).
pub const HEADER_FLAGS_AT: usize = 0x00;
/// Byte `+3`: the built-in description number (0..=100).
pub const DESCRIPTION_AT: usize = 0x03;
/// The game-engine index (`i32`).
pub const ENGINE_AT: usize = 0x44;
/// Engine flags (`u32`), bit 0 team play; settings keep booleans here.
pub const FLAGS_AT: usize = 0x48;
/// The game-type-specific area, `0xf0..0x10c`; its meaning depends on
/// the engine index.
pub const TYPE_AREA: std::ops::Range<usize> = 0xf0..0x10c;

/// A game type by its game-engine index (record `+0x44`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GameType {
    Ctf,
    Slayer,
    Oddball,
    King,
    Juggernaut,
    Territories,
    Assault,
    /// A rules script on the engine object owned by the host.
    Script,
    /// An unsupported engine index, including Race (5).
    Other(i32),
}

impl GameType {
    /// The seven types the variant editor offers, in the game's list order
    /// (the built-in entries' type numbers 0..=6, `0x216ab0`).
    pub const ALL: [GameType; 7] = [
        GameType::Slayer,
        GameType::Oddball,
        GameType::Juggernaut,
        GameType::King,
        GameType::Ctf,
        GameType::Assault,
        GameType::Territories,
    ];

    pub fn from_engine(e: i32) -> Self {
        match e {
            1 => Self::Ctf,
            2 => Self::Slayer,
            3 => Self::Oddball,
            4 => Self::King,
            SCRIPT_INDEX => Self::Script,
            7 => Self::Juggernaut,
            8 => Self::Territories,
            9 => Self::Assault,
            n => Self::Other(n),
        }
    }

    pub fn engine(self) -> i32 {
        match self {
            Self::Ctf => 1,
            Self::Slayer => 2,
            Self::Oddball => 3,
            Self::King => 4,
            Self::Script => SCRIPT_INDEX,
            Self::Juggernaut => 7,
            Self::Territories => 8,
            Self::Assault => 9,
            Self::Other(n) => n,
        }
    }

    /// The type number of a built-in entry in the `goof` tag (0..=6).
    pub fn from_list_index(i: u32) -> Option<Self> {
        Self::ALL.get(i as usize).copied()
    }

    /// The retail template for loading a record through the menu. The script
    /// index uses Slayer's common pages and save file. Its list row comes
    /// from the script header.
    pub fn menu_template(self) -> Self {
        match self {
            Self::Script => Self::Slayer,
            other => other,
        }
    }

    /// The save-content type (`0x216b60`): which file a saved variant of
    /// this type is stored in.
    pub fn content_type(self) -> Option<u32> {
        Some(match self {
            Self::Slayer | Self::Script => 1,
            Self::King => 2,
            Self::Oddball => 4,
            Self::Juggernaut => 5,
            Self::Ctf => 7,
            Self::Assault => 8,
            Self::Territories => 9,
            Self::Other(_) => return None,
        })
    }

    pub fn from_content_type(t: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.content_type() == Some(t))
    }

    /// Our name for the type (the game's own label is read from the disc).
    pub fn label(self) -> String {
        match self {
            Self::Ctf => "Capture the Flag".into(),
            Self::Slayer => "Slayer".into(),
            Self::Oddball => "Oddball".into(),
            Self::King => "King of the Hill".into(),
            Self::Juggernaut => "Juggernaut".into(),
            Self::Territories => "Territories".into(),
            Self::Assault => "Assault".into(),
            Self::Script => "Script".into(),
            Self::Other(n) => format!("Engine {n}"),
        }
    }

    /// The setting that holds this type's score to win (all write `+0x50`).
    pub fn score_setting(self) -> Option<SettingId> {
        Some(SettingId(match self {
            Self::Ctf => 1,
            Self::Slayer | Self::Script => 2,
            Self::Oddball => 3,
            Self::King => 4,
            Self::Juggernaut => 7,
            Self::Territories => 8,
            Self::Assault => 9,
            Self::Other(_) => return None,
        }))
    }
}

impl fmt::Display for GameType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// A setting number, as the `sily` definitions and the built-in entries'
/// `(setting, value)` pairs carry it (0..0x70).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct SettingId(pub u32);

/// How the setting writer stores a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One bit of a `u16`.
    Bit16(u8),
    /// One bit of a `u32`.
    Bit32(u8),
    /// A byte, 0 or 1.
    Bool8,
    U8,
    I16,
    I32,
}

/// Where a setting lives in the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub offset: usize,
    pub kind: Kind,
}

const fn f(offset: usize, kind: Kind) -> Option<Field> {
    Some(Field { offset, kind })
}

/// Where setting `id` is stored, or `None` for numbers the writer ignores.
/// See the module notes for the evidence.
pub fn field(id: SettingId) -> Option<Field> {
    use Kind::*;
    let flag = |bit| f(FLAGS_AT, Bit32(bit));
    let ty = |bit| f(0xf0, Bit32(bit));
    match id.0 {
        0 => f(0x4c, I32),
        1..=9 => f(0x50, I32),
        10 => f(0x54, I32),
        11 => flag(3),
        12 => flag(4),
        13 => flag(5),
        14 => f(0x58, I32),
        15 => f(0x74, I32),
        16 => f(0x7c, I32),
        17 => f(0x80, I32),
        18 => f(0x84, I32),
        19 => f(0x88, I32),
        20 => flag(1),
        21 => flag(2),
        22 => flag(6),
        23 => f(0xa4, I32),
        24 => flag(7),
        25 => f(0xa8, I32),
        26 => f(0xac, I32),
        28 | 38 | 46 | 73 => ty(0),
        29 | 39 | 51 | 60 | 71 | 100 => ty(1),
        30 | 41 | 52 | 72 | 92 | 102 => ty(2),
        42 | 53 | 62 | 68 | 103 => ty(3),
        57 | 66 | 69 | 101 => ty(4),
        70 | 97 => ty(5),
        106 | 108 | 109 => ty(6),
        107 | 110 => ty(7),
        40 | 43 | 96 | 99 => f(0xf4, I16),
        44 => f(0xf6, I16),
        45 => f(0xf8, I16),
        47 => f(0xfa, I16),
        50 | 59 => f(0x104, I32),
        54 | 61 => f(0xf4, I32),
        55 | 64 => f(0xf8, I32),
        56 | 65 => f(0xfc, I32),
        58 | 67 => f(0x100, I32),
        63 => f(0x108, I16),
        95 => f(0x10a, I16),
        74 => f(0xf0, I16),
        98 => f(0xf2, I16),
        75..=83 => f(0xcc + (id.0 as usize - 75), U8),
        84 => flag(8),
        85 => flag(9),
        86 => flag(10),
        87 => f(0xd5, U8),
        88 => flag(11),
        89 => f(0xd6, U8),
        90 => f(0x78, I32),
        91 => flag(0),
        93 => f(0xb4, I32),
        94 => f(0xd7, U8),
        104 => flag(12),
        105 => flag(13),
        111 => flag(14),
        _ => None,
    }
}

/// Every setting number the writer stores.
pub fn all_settings() -> impl Iterator<Item = SettingId> {
    (0..0x70).map(SettingId).filter(|s| field(*s).is_some())
}

/// Our names for the settings we can identify (from the community variant
/// settings table in `crates/formats/rules/src/settings.rs` and the engine fields
/// in docs/retail/live-gamestate.md; the CTF, Assault, Oddball and
/// Territories type-area names are the editor's page labels against
/// [`field`], as `rules::caps::VARIANT_FIELDS` notes them). The editor
/// shows the disc's own labels when it has them; these are the fallback.
/// Every setting a script may name (`rules::settings::TABLE`) has one
/// (docs/formats/variants/rules-variants.md, "Rules and limits").
pub fn symbolic_name(id: SettingId) -> Option<&'static str> {
    Some(match id.0 {
        0 => "Rounds",
        1..=9 => "Score to win",
        10 => "Time limit (seconds)",
        12 => "Setting 12",
        13 => "Setting 13",
        14 => "Join in progress",
        16 => "Lives per round",
        17 => "Respawn time (seconds)",
        18 => "Suicide penalty (seconds)",
        19 => "Shields",
        20 => "Motion sensor",
        21 => "Active camo",
        24 => "Friendly fire",
        25 => "Respawn modifier",
        40 => "Moving hill (seconds)",
        43 => "Ball count",
        45 => "Ball speed",
        50 | 59 => "Flag type",
        52 => "Flag at home to score",
        53 | 62 => "Flag touch return",
        54 | 61 => "Flag reset time (seconds)",
        63 => "Bomb arming time (seconds)",
        71 => "Juggernaut overshield",
        72 => "Juggernaut active camo",
        73 => "Juggernaut motion sensor",
        74 => "Territory count",
        76 => "Light vehicle",
        77 => "Second light vehicle",
        78 => "Heavy vehicle",
        79 => "Flying vehicle",
        80 => "Second heavy vehicle",
        81 => "Primary turret",
        82 => "Secondary turret",
        83 => "Weapons on map",
        84 => "Overshield pickups",
        85 => "Active camo pickups",
        86 => "Grenades on map",
        87 => "Weapon respawn",
        88 => "Starting grenades",
        89 => "Starting weapon",
        90 => "Max players",
        91 => "Team play",
        93 => "Team count",
        94 => "Secondary weapon",
        96 => "Juggernaut movement",
        98 => "Territory contest time (seconds)",
        102 => "Ball toughness",
        104 => "Extra damage",
        105 => "Damage resistance",
        108 => "Juggernaut damage resistance",
        _ => return None,
    })
}

/// The settings stored in the game-type area belong to one game type each:
/// the one whose type page in the `goof` tag lists them (read from the
/// retail tag's pages; the `#[ignore]` disc test checks it). Settings
/// outside the area apply to every type.
pub fn fallback_owner(id: SettingId) -> Option<GameType> {
    let f = field(id)?;
    if !TYPE_AREA.contains(&f.offset) {
        return None;
    }
    Some(match id.0 {
        28..=30 => GameType::Slayer,
        43..=47 | 100 | 102 => GameType::Oddball,
        38..=42 | 101 => GameType::King,
        50..=58 | 106 | 107 => GameType::Ctf,
        59..=67 | 92 | 95 | 97 | 109 | 110 => GameType::Assault,
        68..=73 | 96 | 108 => GameType::Juggernaut,
        74 | 98 | 99 => GameType::Territories,
        // 103 is stored but on no page.
        _ => GameType::Other(-1),
    })
}

/// One game variant: the record bytes plus typed access.
#[derive(Clone, PartialEq, Eq)]
pub struct GameVariant {
    raw: [u8; RECORD_SIZE],
}

impl fmt::Debug for GameVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameVariant")
            .field("name", &self.name())
            .field("game_type", &self.game_type())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RecordError {
    #[error("a game variant record is {RECORD_SIZE:#x} bytes, got {0:#x}")]
    Size(usize),
    #[error("the name is longer than {MAX_NAME_UNITS} UTF-16 units")]
    NameTooLong,
    #[error("setting {0} has no place in the record")]
    UnknownSetting(u32),
    #[error("setting {id} cannot hold {value}")]
    OutOfRange { id: u32, value: i32 },
    #[error("the {0} option is out of range")]
    ExtRange(&'static str),
}

impl GameVariant {
    /// A zeroed record of `ty` (what the game starts from before applying
    /// a type's defaults; see [`crate::schema::Schema::new_variant`]).
    pub fn blank(ty: GameType) -> Self {
        let mut v = Self {
            raw: [0; RECORD_SIZE],
        };
        v.set_game_type(ty);
        v
    }

    /// The stock record of `ty`: what the game's defaults writer
    /// (`0x19d220`) gives a new record before the menu applies anything,
    /// named by our label of the type in place of its localized name.
    /// Every other byte is 0. The disc's per-type defaults (the `goof`
    /// tag's, [`crate::schema::Schema::new_variant`]) play no part, so it
    /// is the same with or without a disc; it is the base of a script's
    /// record (`portable::record_for`). The port of the same writer for
    /// servers is `live_proto::hopper::variant::VariantRecord::stock`.
    /// `None` for an engine the editor does not offer.
    pub fn stock(ty: GameType) -> Option<Self> {
        let team = matches!(
            ty,
            GameType::Ctf | GameType::Assault | GameType::Territories
        );
        let score = match ty {
            GameType::Slayer | GameType::Script => 25,
            GameType::Oddball | GameType::King => 120,
            GameType::Juggernaut => 15,
            GameType::Ctf | GameType::Assault => 3,
            GameType::Territories => 300,
            GameType::Other(_) => return None,
        };
        let mut v = Self::blank(ty);
        v.raw[DESCRIPTION_AT] = 0xff;
        v.set_name(&ty.label())
            .expect("our type labels fit the name field");
        // `& 0xffff8f9b | 0xf9a`, team play by type.
        v.put(FLAGS_AT, &(0xf9a | u32::from(team)).to_le_bytes());
        let respawn: i32 = if team { 10 } else { 5 };
        for (at, value) in [
            (0x4c, 0),     // rounds
            (0x50, score), // score to win
            (0x54, 480),   // time limit
            (0x74, 16),    // setting 15
            (0x78, 16),    // max players
            (0x7c, 0),     // lives
            (0x80, respawn),
            (0x84, respawn), // suicide penalty
            (0xa8, 2),       // respawn modifier: none
            (0xac, 10),      // betrayal penalty
        ] {
            v.put(at, &i32::to_le_bytes(value));
        }
        let area = TYPE_AREA.start;
        match ty {
            GameType::Slayer => v.put(area, &2u32.to_le_bytes()),
            GameType::Oddball => v.put(area + 4, &1i16.to_le_bytes()),
            GameType::Juggernaut => {
                v.put(area, &0x1bu32.to_le_bytes());
                v.put(area + 4, &2i16.to_le_bytes());
            }
            GameType::King => v.put(area + 4, &60i16.to_le_bytes()),
            GameType::Ctf => {
                v.put(area, &2u32.to_le_bytes());
                v.put(area + 4, &30i32.to_le_bytes());
            }
            GameType::Assault => {
                v.put(area, &0x22u32.to_le_bytes());
                v.put(area + 4, &30i32.to_le_bytes());
                v.put(area + 0x10, &1i32.to_le_bytes());
                v.put(area + 0x18, &5i16.to_le_bytes());
                v.put(area + 0x1a, &3i16.to_le_bytes());
            }
            GameType::Territories => {
                v.put(area, &3i16.to_le_bytes());
                v.put(area + 2, &5i16.to_le_bytes());
                v.put(area + 4, &5i16.to_le_bytes());
            }
            GameType::Script => {}
            GameType::Other(_) => unreachable!("refused above"),
        }
        Some(v)
    }

    /// The game record for a Firefight director wave set in a lobby or hopper.
    /// Slayer's score to win (setting 2) and time limit (10) are none, so
    /// the match ends only when the director's own rules end it.
    pub fn firefight(name: &str, teams: u8, prefix: [u8; 8]) -> Result<Self, RecordError> {
        let mut record = Self::stock(GameType::Slayer).expect("Slayer has a stock record");
        record.set_name(name)?;
        for (setting, value) in [(91, i32::from(teams == 2)), (1, 0), (2, 0), (10, 0), (16, 1)] {
            record.set(SettingId(setting), value)?;
        }
        let mut ext = record.ext();
        ext.script = crate::ext::Script { mode: crate::ext::Mode::Firefight, prefix, options: 0 };
        record.set_ext(&ext)?;
        Ok(record)
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, RecordError> {
        let raw: [u8; RECORD_SIZE] = b.try_into().map_err(|_| RecordError::Size(b.len()))?;
        Ok(Self { raw })
    }

    pub fn to_bytes(&self) -> [u8; RECORD_SIZE] {
        self.raw
    }

    pub fn bytes(&self) -> &[u8; RECORD_SIZE] {
        &self.raw
    }

    /// Our extension block's bytes (`+0x10c..+0x12f`; [`crate::ext`]).
    pub fn ext_block(&self) -> &[u8; crate::ext::LEN] {
        self.raw[crate::ext::AT..crate::ext::AT + crate::ext::LEN]
            .try_into()
            .unwrap()
    }

    /// What the extension block holds.
    pub fn ext_state(&self) -> crate::ext::Block {
        crate::ext::Ext::decode(self.ext_block())
    }

    /// The extension options in effect (the game's own when the block is
    /// absent or ignored).
    pub fn ext(&self) -> crate::ext::Ext {
        crate::ext::Ext::in_effect(self.ext_block())
    }

    /// Writes the extension block; the default clears it to zero.
    pub fn set_ext(&mut self, e: &crate::ext::Ext) -> Result<(), RecordError> {
        if let Some(what) = e.out_of_range() {
            return Err(RecordError::ExtRange(what));
        }
        self.put(crate::ext::AT, &e.encode());
        Ok(())
    }

    fn u16_at(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.raw[at], self.raw[at + 1]])
    }

    fn u32_at(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.raw[at..at + 4].try_into().unwrap())
    }

    fn put(&mut self, at: usize, b: &[u8]) {
        self.raw[at..at + b.len()].copy_from_slice(b);
    }

    /// The name up to its first NUL.
    pub fn name(&self) -> String {
        String::from_utf16_lossy(&self.name_units())
    }

    fn name_units(&self) -> Vec<u16> {
        (0..NAME_UNITS)
            .map(|i| self.u16_at(NAME_AT + 2 * i))
            .take_while(|u| *u != 0)
            .collect()
    }

    /// Sets the name, NUL-filling the rest of the field (as the game's
    /// copy does). Unchanged names leave the field's bytes alone.
    pub fn set_name(&mut self, name: &str) -> Result<(), RecordError> {
        let units: Vec<u16> = name.encode_utf16().collect();
        if units == self.name_units() {
            return Ok(());
        }
        if units.len() > MAX_NAME_UNITS {
            return Err(RecordError::NameTooLong);
        }
        for i in 0..NAME_UNITS {
            let u = units.get(i).copied().unwrap_or(0);
            self.put(NAME_AT + 2 * i, &u.to_le_bytes());
        }
        Ok(())
    }

    pub fn game_type(&self) -> GameType {
        GameType::from_engine(self.u32_at(ENGINE_AT) as i32)
    }

    pub fn set_game_type(&mut self, ty: GameType) {
        self.put(ENGINE_AT, &ty.engine().to_le_bytes());
    }

    pub fn description(&self) -> u8 {
        self.raw[DESCRIPTION_AT]
    }

    pub fn set_description(&mut self, n: u8) {
        self.raw[DESCRIPTION_AT] = n;
    }

    /// Byte `+0` bit 0 (inferred: the built-in flag).
    pub fn builtin_flag(&self) -> bool {
        self.raw[HEADER_FLAGS_AT] & 1 != 0
    }

    pub fn set_builtin_flag(&mut self, on: bool) {
        self.raw[HEADER_FLAGS_AT] = (self.raw[HEADER_FLAGS_AT] & !1) | u8::from(on);
    }

    pub fn team_play(&self) -> bool {
        self.u32_at(FLAGS_AT) & 1 != 0
    }

    /// The stored value of setting `id`, as the editor's value numbers.
    pub fn get(&self, id: SettingId) -> Option<i32> {
        let f = field(id)?;
        let at = f.offset;
        Some(match f.kind {
            Kind::Bit16(b) => i32::from(self.u16_at(at) >> b & 1),
            Kind::Bit32(b) => (self.u32_at(at) >> b & 1) as i32,
            Kind::Bool8 | Kind::U8 => i32::from(self.raw[at]),
            Kind::I16 => i32::from(self.u16_at(at) as i16),
            Kind::I32 => self.u32_at(at) as i32,
        })
    }

    /// Stores `value` for setting `id` as the game's writer would (a bit,
    /// a byte or an integer at the setting's place).
    pub fn set(&mut self, id: SettingId, value: i32) -> Result<(), RecordError> {
        let f = field(id).ok_or(RecordError::UnknownSetting(id.0))?;
        let at = f.offset;
        let range = |lo: i32, hi: i32| {
            if (lo..=hi).contains(&value) {
                Ok(())
            } else {
                Err(RecordError::OutOfRange { id: id.0, value })
            }
        };
        match f.kind {
            Kind::Bit16(b) => {
                range(0, 1)?;
                let w = self.u16_at(at) & !(1 << b) | (value as u16) << b;
                self.put(at, &w.to_le_bytes());
            }
            Kind::Bit32(b) => {
                range(0, 1)?;
                let w = self.u32_at(at) & !(1 << b) | (value as u32) << b;
                self.put(at, &w.to_le_bytes());
            }
            Kind::Bool8 => {
                range(0, 1)?;
                self.raw[at] = value as u8;
            }
            Kind::U8 => {
                range(0, 255)?;
                self.raw[at] = value as u8;
            }
            Kind::I16 => {
                range(i16::MIN.into(), i16::MAX.into())?;
                self.put(at, &(value as i16).to_le_bytes());
            }
            Kind::I32 => self.put(at, &value.to_le_bytes()),
        }
        Ok(())
    }

    /// The settings that apply to this variant's game type, with values:
    /// every setting outside the game-type area, the area's settings of
    /// this type (by [`fallback_owner`]) and its own score setting only.
    pub fn known_settings(&self) -> Vec<(SettingId, i32)> {
        let ty = self.game_type();
        all_settings()
            .filter(|s| match fallback_owner(*s) {
                Some(owner) => owner == ty,
                None => !(1..=9).contains(&s.0) || ty.score_setting() == Some(*s),
            })
            .filter_map(|s| Some((s, self.get(s)?)))
            .collect()
    }
}

/// A rule the game's record clean-up enforces; a record that breaks one is
/// replaced by the clean-up's default (so the game would reject the load).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub offset: usize,
    pub what: String,
}

/// The clean-up's limits (`0x19d650`; docs/formats/variants/variants.md lists them with
/// their evidence). Returns every broken rule; empty means the game keeps
/// the record as it is.
pub fn check(v: &GameVariant) -> Vec<Problem> {
    let mut c = Checker { v, out: Vec::new() };
    if v.raw[0] > 1 || v.raw[1] != 0 {
        c.bad(0, "the header word may only have bit 0".into());
    }
    if v.u16_at(NAME_AT + 2 * MAX_NAME_UNITS) != 0 {
        c.bad(
            NAME_AT + 2 * MAX_NAME_UNITS,
            "the name's last unit must be 0".into(),
        );
    }
    let engine = v.u32_at(ENGINE_AT) as i32;
    if !matches!(engine, 1..=4 | 7..=9) && engine != SCRIPT_INDEX {
        c.bad(
            ENGINE_AT,
            format!("engine {engine} is not a playable game type"),
        );
    }
    if v.u32_at(FLAGS_AT) & !0x7fff != 0 {
        c.bad(FLAGS_AT, "flags above bit 14 are set".into());
    }
    c.i32_in(0x4c, 0, 6);
    for at in [0x50, 0x54, 0x7c, 0x80, 0x84, 0xac] {
        c.i32_in(at, 0, 0x7fff);
    }
    for at in [0x58, 0x88, 0xa4, 0xa8] {
        c.i32_in(at, 0, 2);
    }
    for at in [0x74, 0x78] {
        c.i32_in(at, 0, 16);
    }
    if v.u32_at(0xb0) != 0 {
        c.bad(0xb0, "must be 0".into());
    }
    c.i32_in(0xb4, 0, 8);
    for (at, hi) in [
        (0xcc, 3),
        (0xcd, 7),
        (0xce, 7),
        (0xcf, 4),
        (0xd0, 4),
        (0xd1, 4),
        (0xd2, 6),
        (0xd3, 6),
        (0xd4, 0x13),
        (0xd5, 3),
        (0xd6, 0x14),
        (0xd7, 0x14),
    ] {
        if v.raw[at] > hi {
            c.bad(at, format!("{} is above {hi}", v.raw[at]));
        }
    }
    match engine {
        1 => c.ctf(),
        9 => {
            c.i16_in(0x108, 0, 15);
            c.i16_in(0x10a, 0, 15);
            c.ctf();
        }
        2 => c.mask(7),
        3 => {
            c.mask(7);
            c.i16_in(0xf4, 0, 3);
            c.i16_in(0xf6, 0, 1);
            c.i16_in(0xf8, 0, 2);
            c.i16_in(0xfa, 0, 3);
        }
        4 => {
            c.mask(0x1f);
            c.i16_in(0xf4, 0, 0x7fff);
        }
        7 => {
            if v.team_play() {
                c.bad(FLAGS_AT, "Juggernaut is never team play".into());
            }
            c.mask(0x7f);
            c.i16_in(0xf4, 0, 2);
        }
        8 => {
            c.i16_in(0xf0, 1, 8);
            c.i16_in(0xf2, 1, 0x7fff);
            c.i16_in(0xf4, 1, 0x7fff);
        }
        SCRIPT_INDEX
            if v.raw[TYPE_AREA].iter().any(|&b| b != 0) => {
                c.bad(
                    TYPE_AREA.start,
                    "a script game's type area must be zero".into(),
                );
            }
        _ => {}
    }
    c.out
}

/// The script index as the record stores it (`rules::SCRIPT_INDEX`).
pub const SCRIPT_INDEX: i32 = rules::SCRIPT_INDEX as i32;

/// What the record clean-up (`0x19d650`) does with a record, answered
/// natively for the script index (docs/formats/rules/game-types-without-carriers.md,
/// "No retail engine object"). The game's own body clamps every field,
/// clamps the index to 1..9, and when anything changed overwrites the whole
/// record with a default Slayer record and returns AL 0; otherwise AL 1. It
/// knows no type area for index 6 and resets every record of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanUp {
    /// Not a script record: the game's own clean-up runs.
    Retail,
    /// A script record [`check`] keeps: AL 1, nothing written.
    Clean,
    /// A script record whose only fault is a non-zero type area: the area
    /// is zeroed in place and the answer is AL 0 (changed), as the game's
    /// answer for any record it changes. The index, the name, the common
    /// settings and the script reference in the `hx` block stay.
    TypeAreaCleared,
    /// A script record that breaks one of the common rules: its index is
    /// set to Slayer's and the game's own clean-up runs, which resets it to
    /// its default Slayer record (AL 0), as it does any broken record.
    ResetAsSlayer,
}

/// The clean-up's answer for `raw`, applied to it: [`CleanUp`]. Common
/// settings are held to the same rules as every engine's (those of
/// [`check`] outside the engine index and the type area).
pub fn clean_up(raw: &mut [u8; RECORD_SIZE]) -> CleanUp {
    let v = GameVariant { raw: *raw };
    if v.u32_at(ENGINE_AT) as i32 != SCRIPT_INDEX {
        return CleanUp::Retail;
    }
    let problems = check(&v);
    if problems.is_empty() {
        return CleanUp::Clean;
    }
    if problems.iter().all(|p| p.offset == TYPE_AREA.start) {
        raw[TYPE_AREA].fill(0);
        return CleanUp::TypeAreaCleared;
    }
    raw[ENGINE_AT..ENGINE_AT + 4].copy_from_slice(&GameType::Slayer.engine().to_le_bytes());
    CleanUp::ResetAsSlayer
}

/// Moves a record that names a script (mode 2) or a Firefight wave set
/// (mode 1) off a retail index onto the script index, in place; whether it
/// moved. A retail engine's own rules would otherwise score beside the
/// script or the director, and the script index's object has none.
/// Slayer's records saved before scripts that ride Slayer took the script
/// index are the common case, and every Firefight record is a Slayer
/// record ([`GameVariant::firefight`]); a script on CTF, Oddball, King of
/// the Hill, Juggernaut, Territories or Assault moves the same way. No
/// script or director writes a type-area setting, so the area is dropped.
///
/// The index and the type area change; every common setting, the name and
/// the block stay. A record with no script, whose block is ignored, or
/// that is on the script index already is not touched (a record with no
/// script moves by `portable::script_record_of_retail`).
pub fn onto_script_index(raw: &mut [u8; RECORD_SIZE]) -> bool {
    use crate::ext::{AT, Block, Ext, LEN, Mode};
    let engine = i32::from_le_bytes(raw[ENGINE_AT..ENGINE_AT + 4].try_into().unwrap());
    if !matches!(engine, 1 | 2 | 3 | 4 | 7 | 8 | 9) {
        return false;
    }
    let block: [u8; LEN] = raw[AT..AT + LEN].try_into().unwrap();
    match Ext::decode(&block) {
        Block::Ext(e) if matches!(e.script.mode, Mode::Rules | Mode::Firefight) => {}
        _ => return false,
    }
    raw[ENGINE_AT..ENGINE_AT + 4].copy_from_slice(&SCRIPT_INDEX.to_le_bytes());
    raw[TYPE_AREA].fill(0);
    true
}

/// The registers the clean-up leaves when it returns without changing the
/// record (`0x19de4b`): EAX 1, and ECX and EDX 0 from the compare loop and
/// the routine's zero register. A native answer that returns leaves these,
/// with EAX 0 when it changed the record.
pub const CLEAN_UP_EXIT: [u32; 3] = [1, 0, 0];

/// The distributed lobby protocol, which the protocol map (`0x161c90`,
/// docs/live/coop/live-coop.md section 1.1) gives every engine that shipped.
/// The game gives the synchronous one to the two deprecated indexes (5,
/// and 6, the script index) and to anything out of 1..9; the native
/// answer gives the script index distributed.
pub const DISTRIBUTED: u32 = 2;
/// The synchronous protocol (the campaign's).
pub const SYNCHRONOUS: u32 = 1;

/// The protocol map's native answer for engine index `engine`, with the
/// registers the game's body leaves: `(eax, ecx, edx)`. The body loads the
/// index into ECX and decrements it; in 1..9 it loads the byte of its
/// two-entry jump table into EDX (0 distributed, 1 synchronous), and out of
/// range it leaves EDX as it was (`None`).
pub fn protocol(engine: i32) -> (u32, u32, Option<u32>) {
    let ecx = (engine as u32).wrapping_sub(1);
    let answer = if matches!(engine, 1..=4 | 7..=9) || engine == SCRIPT_INDEX {
        DISTRIBUTED
    } else {
        SYNCHRONOUS
    };
    let edx = (1..=9)
        .contains(&engine)
        .then_some(u32::from(answer == SYNCHRONOUS));
    (answer, ecx, edx)
}

/// The content category `0x216a50` files a record of engine index
/// `engine` under (EAX the record; [`GameType::content_type`]): the
/// game's for the seven retail indexes, Slayer's for the script index
/// where the list resolves the script header to choose its visible row.
/// The body leaves ECX the index less one.
pub fn content_category(engine: i32) -> Option<u32> {
    GameType::from_engine(engine).content_type()
}

/// Team count (setting 93, `+0xb4`): how many teams the game makes. The
/// team set builder (`0x157790`) reads it from the active record
/// (`G+0x1f0`), takes 0 as 8, caps it at the teams the map allows
/// (`[[0x4e9ae8]+4]`, a mask) and fills the lowest unused teams up to it.
/// The retail editor has no row for it (docs/extensions/game/game-options.md).
pub const TEAM_COUNT: SettingId = SettingId(93);
/// The team counts our editors offer: 0 (the map's own, up to 8), then 2
/// to 8. One team is storable but not offered.
pub const TEAM_COUNTS: [i32; 8] = [0, 2, 3, 4, 5, 6, 7, 8];

/// Respawn time (setting 17).
pub const RESPAWN: SettingId = SettingId(17);
/// Respawn time modifier (setting 25): 0 inheritance, 1 cycling, 2 none.
pub const RESPAWN_MODIFIER: SettingId = SettingId(25);
/// The modifier's cycling value.
pub const CYCLING: i32 = 1;

/// Our own rules, beyond the game's clean-up: records the clean-up keeps
/// but the game cannot play (docs/extensions/game/game-options.md). Cycling rounds
/// each wait up to a multiple of the respawn time, dividing by it
/// (`0x15d11f`): with a respawn time of 0 the host divides by zero.
pub fn ours(v: &GameVariant) -> Vec<Problem> {
    let mut out = Vec::new();
    if v.get(RESPAWN) == Some(0) && v.get(RESPAWN_MODIFIER) == Some(CYCLING) {
        out.push(Problem {
            offset: field(RESPAWN).unwrap().offset,
            what: "a respawn time of 0 with cycling respawns divides by zero in the game".into(),
        });
    }
    out
}

/// Everything our editors refuse to save or link: the clean-up's rules,
/// then [`ours`].
pub fn refused(v: &GameVariant) -> Vec<Problem> {
    let mut out = check(v);
    out.extend(ours(v));
    out
}

struct Checker<'a> {
    v: &'a GameVariant,
    out: Vec<Problem>,
}

impl Checker<'_> {
    fn bad(&mut self, offset: usize, what: String) {
        self.out.push(Problem { offset, what });
    }

    fn i32_in(&mut self, at: usize, lo: i32, hi: i32) {
        let x = self.v.u32_at(at) as i32;
        if !(lo..=hi).contains(&x) {
            self.bad(at, format!("{x} is outside {lo}..={hi}"));
        }
    }

    fn i16_in(&mut self, at: usize, lo: i16, hi: i16) {
        let x = self.v.u16_at(at) as i16;
        if !(lo..=hi).contains(&x) {
            self.bad(at, format!("{x} is outside {lo}..={hi}"));
        }
    }

    /// The game-type flags at `+0xf0` within `m`.
    fn mask(&mut self, m: u32) {
        if self.v.u32_at(0xf0) & !m != 0 {
            self.bad(0xf0, format!("game-type flags outside {m:#x}"));
        }
    }

    /// CTF's rules, which Assault shares.
    fn ctf(&mut self) {
        if !self.v.team_play() {
            self.bad(FLAGS_AT, "this game type is always team play".into());
        }
        self.mask(0xff);
        self.i32_in(0xf4, 0, 0x7fff);
        self.i32_in(0xf8, 0, 2);
        self.i32_in(0xfc, 0, 1);
        self.i32_in(0x100, 0, 3);
        self.i32_in(0x104, 0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy() -> [u8; RECORD_SIZE] {
        let mut b = [0u8; RECORD_SIZE];
        for (i, x) in b.iter_mut().enumerate() {
            *x = (i as u8).wrapping_mul(37).wrapping_add(11);
        }
        // A valid UTF-16 name of 20 units, then noise after its NUL.
        for i in 0..20 {
            b[NAME_AT + 2 * i..NAME_AT + 2 * i + 2]
                .copy_from_slice(&(u16::from(b'a') + i as u16).to_le_bytes());
        }
        b[NAME_AT + 40..NAME_AT + 42].fill(0);
        b
    }

    #[test]
    fn round_trip_is_exact() {
        let b = noisy();
        let v = GameVariant::from_bytes(&b).unwrap();
        assert_eq!(v.to_bytes(), b);
        assert_eq!(
            GameVariant::from_bytes(&b[..0x12f]),
            Err(RecordError::Size(0x12f))
        );
    }

    #[test]
    fn setting_every_value_back_changes_nothing() {
        let b = noisy();
        let mut v = GameVariant::from_bytes(&b).unwrap();
        for s in all_settings() {
            let x = v.get(s).unwrap();
            // A u8 or bit reads back in range; i16/i32 any value.
            v.set(s, x).unwrap();
        }
        let name = v.name();
        v.set_name(&name).unwrap();
        assert_eq!(v.to_bytes(), b, "rewriting unchanged values is a no-op");
    }

    #[test]
    fn writes_touch_only_their_field() {
        let b = noisy();
        for s in all_settings() {
            let mut v = GameVariant::from_bytes(&b).unwrap();
            let f = field(s).unwrap();
            let x = v.get(s).unwrap();
            let y = match f.kind {
                Kind::Bit16(_) | Kind::Bit32(_) | Kind::Bool8 => 1 - x,
                Kind::U8 => (x + 1) % 256,
                _ => x.wrapping_add(1),
            };
            v.set(s, y).unwrap();
            assert_eq!(v.get(s), Some(y), "setting {}", s.0);
            let width = match f.kind {
                Kind::Bit16(_) | Kind::I16 => 2,
                Kind::Bit32(_) | Kind::I32 => 4,
                _ => 1,
            };
            for (i, (a, c)) in b.iter().zip(v.bytes()).enumerate() {
                if !(f.offset..f.offset + width).contains(&i) {
                    assert_eq!(a, c, "setting {} wrote byte {i:#x}", s.0);
                }
            }
        }
    }

    #[test]
    fn bits_and_bytes_are_where_the_writer_puts_them() {
        let mut v = GameVariant::blank(GameType::Slayer);
        v.set(SettingId(91), 1).unwrap(); // team play: flags bit 0
        assert!(v.team_play());
        v.set(SettingId(24), 1).unwrap(); // flags bit 7
        assert_eq!(v.bytes()[FLAGS_AT], 0x81);
        v.set(SettingId(2), 50).unwrap();
        assert_eq!(&v.bytes()[0x50..0x54], &50i32.to_le_bytes());
        v.set(SettingId(89), 9).unwrap();
        assert_eq!(v.bytes()[0xd6], 9);
        v.set(SettingId(96), 2).unwrap();
        assert_eq!(&v.bytes()[0xf4..0xf6], &2i16.to_le_bytes());
        assert_eq!(
            v.set(SettingId(91), 2),
            Err(RecordError::OutOfRange { id: 91, value: 2 })
        );
        assert_eq!(
            v.set(SettingId(27), 0),
            Err(RecordError::UnknownSetting(27))
        );
        assert_eq!(
            v.set(SettingId(89), 256),
            Err(RecordError::OutOfRange { id: 89, value: 256 })
        );
    }

    #[test]
    fn name_is_utf16_and_bounded() {
        let mut v = GameVariant::blank(GameType::King);
        v.set_name("Sun King \u{e006}").unwrap();
        assert_eq!(v.name(), "Sun King \u{e006}");
        assert_eq!(&v.bytes()[4..6], &[b'S', 0]);
        v.set_name("ab").unwrap();
        assert!(
            v.bytes()[8..0x44].iter().all(|b| *b == 0),
            "the rest is NUL-filled"
        );
        assert_eq!(v.set_name(&"x".repeat(32)), Err(RecordError::NameTooLong));
        v.set_name(&"x".repeat(31)).unwrap();
        assert!(check(&v).is_empty());
    }

    #[test]
    fn game_types_map_engine_and_content() {
        for t in GameType::ALL {
            assert_eq!(GameType::from_engine(t.engine()), t);
            assert_eq!(
                GameType::from_content_type(t.content_type().unwrap()),
                Some(t)
            );
            assert_eq!(field(t.score_setting().unwrap()).unwrap().offset, 0x50);
        }
        assert_eq!(GameType::from_list_index(3), Some(GameType::King));
        assert_eq!(GameType::from_list_index(7), None);
        assert_eq!(GameType::from_engine(5), GameType::Other(5));
    }

    #[test]
    fn the_cleanup_rules() {
        let mut v = GameVariant::blank(GameType::Slayer);
        assert!(check(&v).is_empty(), "{:?}", check(&v));
        v.set(SettingId(19), 3).unwrap(); // shields 0..=2
        v.set(SettingId(89), 0x15).unwrap();
        let p: Vec<usize> = check(&v).iter().map(|p| p.offset).collect();
        assert_eq!(p, vec![0x88, 0xd6]);

        // CTF must be team play; Juggernaut must not.
        let mut c = GameVariant::blank(GameType::Ctf);
        assert_eq!(check(&c).len(), 1);
        c.set(SettingId(91), 1).unwrap();
        assert!(check(&c).is_empty());
        let mut j = GameVariant::blank(GameType::Juggernaut);
        j.set(SettingId(91), 1).unwrap();
        assert_eq!(check(&j).len(), 1);

        // Territories needs 1.. in its three halves.
        let mut t = GameVariant::blank(GameType::Territories);
        assert_eq!(check(&t).len(), 3);
        for s in [74, 98, 99] {
            t.set(SettingId(s), 1).unwrap();
        }
        assert!(check(&t).is_empty());

        let mut r = GameVariant::blank(GameType::Other(5));
        assert_eq!(check(&r).len(), 1);
        r.set_game_type(GameType::Oddball);
        r.raw[1] = 1;
        assert_eq!(check(&r)[0].offset, 0);
    }

    /// docs/extensions/game/game-options.md, "The options to add": values the editor
    /// never offers but the clean-up keeps. They load, save and travel
    /// like any other value; one past each limit is refused.
    #[test]
    fn the_cleanup_keeps_values_the_editor_never_offers() {
        let wider: &[(u32, i32, i32)] = &[
            (89, 1, 0x15),  // starting weapon "None"; 0x15 is past the byte's limit
            (89, 20, 0x15), // a weapon slot the editor does not list
            (94, 15, 0x15), // the same for the secondary weapon
            (17, 0, -1),    // respawn time 0 (instant)
            (17, 0x7fff, 0x8000),
            (2, 0x7fff, 0x8000),  // score to win
            (10, 0x7fff, 0x8000), // time limit, seconds
            (16, 0x7fff, 0x8000), // lives
            (18, 0x7fff, 0x8000), // suicide penalty
            (26, 0x7fff, 0x8000), // betrayal penalty
            (93, 8, 9),           // team count: stored, but no editor row
        ];
        for &(id, ok, bad) in wider {
            let mut v = GameVariant::blank(GameType::Slayer);
            v.set(SettingId(id), ok).unwrap();
            assert!(check(&v).is_empty(), "{id}={ok}: {:?}", check(&v));
            let back = GameVariant::from_bytes(&v.to_bytes()).unwrap();
            assert_eq!(back.get(SettingId(id)), Some(ok));
            if v.set(SettingId(id), bad).is_ok() {
                assert!(!check(&v).is_empty(), "{id}={bad} should be refused");
            }
        }
    }

    #[test]
    fn every_offered_team_count_is_kept() {
        for t in TEAM_COUNTS {
            let mut v = GameVariant::blank(GameType::Slayer);
            v.set(TEAM_COUNT, t).unwrap();
            assert_eq!(v.to_bytes()[0xb4..0xb8], t.to_le_bytes());
            assert!(check(&v).is_empty(), "{t}");
            assert!(refused(&v).is_empty(), "{t}");
            let back = GameVariant::from_bytes(&v.to_bytes()).unwrap();
            assert_eq!(back.get(TEAM_COUNT), Some(t));
        }
        assert_eq!(
            GameVariant::blank(GameType::Slayer).get(TEAM_COUNT),
            Some(0)
        );
    }

    #[test]
    fn respawn_zero_with_cycling_is_refused() {
        let mut v = GameVariant::blank(GameType::Slayer);
        v.set(RESPAWN, 0).unwrap();
        for (modifier, refused_) in [(0, false), (CYCLING, true), (2, false)] {
            v.set(RESPAWN_MODIFIER, modifier).unwrap();
            assert!(check(&v).is_empty(), "the game keeps it");
            assert_eq!(!refused(&v).is_empty(), refused_, "modifier {modifier}");
        }
        v.set(RESPAWN, 1).unwrap();
        assert!(
            refused(&v).is_empty(),
            "1 s with cycling divides by one second"
        );
    }

    /// docs/extensions/game/game-options.md, "Where the extension lives": the bytes
    /// the clean-up never looks at, for every game type. Anything written
    /// there passes the clean-up and survives a byte round trip.
    #[test]
    fn the_cleanup_ignores_the_spare_bytes() {
        const SPARE: [std::ops::Range<usize>; 5] =
            [0x5c..0x74, 0x8c..0xa4, 0xb8..0xcc, 0xd8..0xf0, 0x10c..0x130];
        for ty in GameType::ALL {
            let mut v = GameVariant::blank(ty);
            match ty {
                GameType::Ctf | GameType::Assault => v.set(SettingId(91), 1).unwrap(),
                GameType::Territories => {
                    for s in [74, 98, 99] {
                        v.set(SettingId(s), 1).unwrap();
                    }
                }
                _ => {}
            }
            assert!(check(&v).is_empty(), "{ty}: {:?}", check(&v));
            for r in SPARE.iter().cloned().chain(std::iter::once(2..3)) {
                for i in r {
                    v.raw[i] = 0xa5;
                }
            }
            assert!(check(&v).is_empty(), "{ty}: {:?}", check(&v));
            assert_eq!(GameVariant::from_bytes(&v.to_bytes()).unwrap(), v);
            // No setting the game's writer knows lives there.
            for s in all_settings() {
                let at = field(s).unwrap().offset;
                assert!(!SPARE.iter().any(|r| r.contains(&at)), "setting {}", s.0);
            }
        }
    }

    #[test]
    fn the_extension_block_survives_the_cleanup_and_every_setter() {
        use crate::ext::{Block, Ext};
        let e = Ext {
            gravity: 50,
            unlimited_grenades: true,
            ..Ext::default()
        };
        for ty in GameType::ALL {
            let mut v = GameVariant::blank(ty);
            assert_eq!(v.ext_state(), Block::None, "a retail record has none");
            v.set_ext(&e).unwrap();
            assert_eq!(v.ext(), e);
            v.set_name("Low and loud").unwrap();
            for s in all_settings() {
                if let Some(x) = v.get(s) {
                    v.set(s, x).unwrap();
                }
            }
            let _ = check(&v);
            let w = GameVariant::from_bytes(&v.to_bytes()).unwrap();
            assert_eq!(w.ext_state(), Block::Ext(e), "{ty}");
            v.set_ext(&Ext::default()).unwrap();
            assert!(v.ext_block().iter().all(|&b| b == 0), "default clears");
        }
        let mut v = GameVariant::blank(GameType::Slayer);
        assert_eq!(
            v.set_ext(&Ext {
                gravity: 1,
                ..Ext::default()
            }),
            Err(RecordError::ExtRange("gravity"))
        );
    }

    /// The stock records are what `0x19d220` writes, and the game keeps
    /// every one as it is.
    #[test]
    fn the_stock_records() {
        for ty in GameType::ALL {
            let v = GameVariant::stock(ty).unwrap();
            assert!(refused(&v).is_empty(), "{ty}: {:?}", refused(&v));
            assert_eq!(v.game_type(), ty);
            assert_eq!(v.name(), ty.label());
            assert_eq!(v.description(), 0xff);
            assert_eq!(v.ext_state(), crate::ext::Block::None);
            let team = matches!(
                ty,
                GameType::Ctf | GameType::Assault | GameType::Territories
            );
            assert_eq!(v.team_play(), team, "{ty}");
            let get = |s: u32| v.get(SettingId(s)).unwrap();
            assert_eq!((get(0), get(10), get(16), get(90)), (0, 480, 0, 16), "{ty}");
            let respawn = if team { 10 } else { 5 };
            assert_eq!((get(17), get(18)), (respawn, respawn), "{ty}");
            assert_eq!((get(25), get(26)), (2, 10), "{ty}");
            // Motion sensor, friendly fire, the pickups and starting
            // grenades on; active camo, extra damage and resistance off.
            for (s, on) in [
                (20, 1),
                (24, 1),
                (84, 1),
                (85, 1),
                (86, 1),
                (88, 1),
                (21, 0),
                (104, 0),
                (105, 0),
            ] {
                assert_eq!(get(s), on, "{ty}: setting {s}");
            }
            // Map default weapons, nothing on the map changed.
            for s in [76, 77, 78, 79, 81, 82, 83, 87, 89, 94, 93, 19] {
                assert_eq!(get(s), 0, "{ty}: setting {s}");
            }
        }
        let score = |ty: GameType| {
            GameVariant::stock(ty)
                .unwrap()
                .get(ty.score_setting().unwrap())
                .unwrap()
        };
        assert_eq!(score(GameType::Slayer), 25);
        assert_eq!(score(GameType::King), 120);
        assert_eq!(score(GameType::Territories), 300);
        assert_eq!(score(GameType::Ctf), 3);
        let jugg = GameVariant::stock(GameType::Juggernaut).unwrap();
        assert_eq!(jugg.get(SettingId(96)), Some(2), "fast");
        assert_eq!(jugg.get(SettingId(71)), Some(1), "overshield");
        let king = GameVariant::stock(GameType::King).unwrap();
        assert_eq!(king.get(SettingId(40)), Some(60));
        let terr = GameVariant::stock(GameType::Territories).unwrap();
        assert_eq!(
            (terr.get(SettingId(74)), terr.get(SettingId(98))),
            (Some(3), Some(5))
        );
        let assault = GameVariant::stock(GameType::Assault).unwrap();
        assert_eq!(
            (assault.get(SettingId(61)), assault.get(SettingId(63))),
            (Some(30), Some(5))
        );
        assert_eq!(GameVariant::stock(GameType::Other(5)), None);
    }

    #[test]
    fn known_settings_follow_the_type() {
        let v = GameVariant::blank(GameType::Juggernaut);
        let ids: Vec<u32> = v.known_settings().iter().map(|(s, _)| s.0).collect();
        assert!(
            ids.contains(&7) && !ids.contains(&2),
            "only its own score setting"
        );
        assert!(
            ids.contains(&96) && !ids.contains(&45),
            "its own type-area settings"
        );
        assert!(ids.contains(&89), "common settings");
    }

    /// A script record: Slayer's stock common settings on the script
    /// index, an empty type area and a script reference in the `hx`
    /// block's reserved bytes.
    fn script_record() -> [u8; RECORD_SIZE] {
        let mut b = GameVariant::stock(GameType::Slayer).unwrap().to_bytes();
        b[ENGINE_AT..ENGINE_AT + 4].copy_from_slice(&SCRIPT_INDEX.to_le_bytes());
        b[TYPE_AREA].fill(0);
        for (i, x) in b[0x11f..0x12c].iter_mut().enumerate() {
            *x = 0x40 + i as u8;
        }
        b
    }

    #[test]
    fn the_script_index_is_headhunters_slot() {
        assert_eq!(SCRIPT_INDEX, 6);
        assert_eq!(
            GameType::from_engine(SCRIPT_INDEX),
            GameType::Script
        );
        let ty = GameType::Script;
        assert_eq!(ty.engine(), SCRIPT_INDEX);
        assert_eq!(ty.content_type(), GameType::Slayer.content_type());
        let stock = GameVariant::stock(ty).unwrap();
        assert_eq!(stock.game_type(), ty);
        assert!(stock.bytes()[TYPE_AREA].iter().all(|&b| b == 0));
        assert!(refused(&stock).is_empty());
        assert!(!GameType::ALL.contains(&ty), "goof lists only retail engines");
    }

    fn script_block(mode: crate::ext::Mode) -> [u8; crate::ext::LEN] {
        crate::ext::Ext {
            gravity: 50,
            script: crate::ext::Script { mode, prefix: [7; 8], options: 3 },
            ..crate::ext::Ext::default()
        }
        .encode()
    }

    fn stock_on(ty: GameType, block: [u8; crate::ext::LEN]) -> [u8; RECORD_SIZE] {
        let mut b = GameVariant::stock(ty).unwrap().to_bytes();
        b[crate::ext::AT..crate::ext::AT + crate::ext::LEN].copy_from_slice(&block);
        b
    }

    #[test]
    fn a_slayer_record_that_names_a_script_moves_onto_the_script_index() {
        let was = stock_on(GameType::Slayer, script_block(crate::ext::Mode::Rules));
        assert_ne!(was[TYPE_AREA.start], 0, "Slayer's stock type area is not empty");
        let mut b = was;
        assert!(onto_script_index(&mut b));
        let v = GameVariant::from_bytes(&b).unwrap();
        assert_eq!(v.game_type(), GameType::Script);
        assert!(check(&v).is_empty(), "{:?}", check(&v));
        // Only the index and the type area changed.
        let mut want = was;
        want[ENGINE_AT..ENGINE_AT + 4].copy_from_slice(&SCRIPT_INDEX.to_le_bytes());
        want[TYPE_AREA].fill(0);
        assert_eq!(b, want);
        // It is on the script index, so a second move is a no-op.
        assert!(!onto_script_index(&mut b));
    }

    #[test]
    fn a_script_record_on_any_retail_index_moves_and_keeps_its_block() {
        for ty in GameType::ALL {
            let block = script_block(crate::ext::Mode::Rules);
            let was = stock_on(ty, block);
            let mut b = was;
            assert!(onto_script_index(&mut b), "{ty:?}");
            let v = GameVariant::from_bytes(&b).unwrap();
            assert_eq!(v.game_type(), GameType::Script, "{ty:?}");
            assert!(check(&v).is_empty(), "{ty:?}: {:?}", check(&v));
            assert_eq!(&b[crate::ext::AT..crate::ext::AT + crate::ext::LEN], &block, "{ty:?}");
            assert!(b[TYPE_AREA].iter().all(|&x| x == 0), "{ty:?}");
            assert_eq!(&b[0x4c..0xe0], &was[0x4c..0xe0], "{ty:?}: the common settings stay");
        }
    }

    #[test]
    fn a_firefight_record_has_no_score_to_win_and_no_time_limit() {
        let v = GameVariant::firefight("Firefight", 1, [9; 8]).unwrap();
        let score = GameType::Slayer.score_setting().unwrap();
        assert_eq!(v.get(score), Some(0), "no score to win");
        assert_eq!(v.get(SettingId(10)), Some(0), "no time limit");
        assert_ne!(GameVariant::stock(GameType::Slayer).unwrap().get(score), Some(0), "Slayer's own default has one");
    }

    #[test]
    fn a_firefight_record_moves_onto_the_script_index_with_its_wave_set() {
        let was = GameVariant::firefight("Firefight", 2, [9; 8]).unwrap().to_bytes();
        let mut b = was;
        assert!(onto_script_index(&mut b));
        let v = GameVariant::from_bytes(&b).unwrap();
        assert_eq!(v.game_type(), GameType::Script);
        assert!(check(&v).is_empty(), "{:?}", check(&v));
        let script = v.ext().script;
        assert_eq!((script.mode, script.prefix), (crate::ext::Mode::Firefight, [9; 8]));
        assert_eq!(v.team_play(), GameVariant::from_bytes(&was).unwrap().team_play());
        assert_eq!(&b[0x4c..0xe0], &was[0x4c..0xe0], "the common settings stay");
        assert!(!onto_script_index(&mut b));
    }

    #[test]
    fn a_record_with_no_script_or_an_ignored_block_stays() {
        use crate::ext::Mode;
        for ty in GameType::ALL {
            for block in [[0u8; crate::ext::LEN], script_block(Mode::None)] {
                let was = stock_on(ty, block);
                let mut b = was;
                assert!(!onto_script_index(&mut b), "{ty:?}");
                assert_eq!(b, was);
            }
        }
        let mut broken = script_block(Mode::Rules);
        broken[5] ^= 1;
        let was = stock_on(GameType::Slayer, broken);
        let mut b = was;
        assert!(!onto_script_index(&mut b));
        assert_eq!(b, was);
    }

    #[test]
    fn check_keeps_a_script_record_with_an_empty_type_area() {
        let b = script_record();
        let v = GameVariant::from_bytes(&b).unwrap();
        assert!(check(&v).is_empty(), "{:?}", check(&v));

        let mut noisy = b;
        noisy[TYPE_AREA.start + 5] = 1;
        let p = check(&GameVariant::from_bytes(&noisy).unwrap());
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(p[0].offset, TYPE_AREA.start);

        // The common rules are every engine's.
        let mut shields = b;
        shields[0x88] = 3;
        let p = check(&GameVariant::from_bytes(&shields).unwrap());
        assert_eq!(p.iter().map(|p| p.offset).collect::<Vec<_>>(), [0x88]);

        // Race (5) stays a refused index.
        let mut race = b;
        race[ENGINE_AT] = 5;
        let p = check(&GameVariant::from_bytes(&race).unwrap());
        assert_eq!(p.iter().map(|p| p.offset).collect::<Vec<_>>(), [ENGINE_AT]);
    }

    #[test]
    fn the_clean_up_keeps_cleans_or_resets_a_script_record() {
        let b = script_record();
        let mut r = b;
        assert_eq!(clean_up(&mut r), CleanUp::Clean);
        assert_eq!(r, b, "a clean record is not written");

        let mut r = b;
        r[TYPE_AREA.start] = 7;
        r[TYPE_AREA.end - 1] = 0xff;
        assert_eq!(clean_up(&mut r), CleanUp::TypeAreaCleared);
        assert_eq!(r, b, "only the type area changed, back to zero");
        assert_eq!(r[ENGINE_AT], 6, "the index stays");
        assert_eq!(r[0x11f..0x12c], b[0x11f..0x12c], "the reference stays");

        let mut r = b;
        r[0x4c] = 7; // rounds 0..=6
        r[TYPE_AREA.start] = 1;
        assert_eq!(clean_up(&mut r), CleanUp::ResetAsSlayer);
        let mut want = b;
        want[0x4c] = 7;
        want[TYPE_AREA.start] = 1;
        want[ENGINE_AT] = 2;
        assert_eq!(
            r, want,
            "only the index is written; the game resets the rest"
        );

        for ty in GameType::ALL {
            let mut r = GameVariant::stock(ty).unwrap().to_bytes();
            let was = r;
            assert_eq!(clean_up(&mut r), CleanUp::Retail, "{ty:?}");
            assert_eq!(r, was);
        }
        let mut race = b;
        race[ENGINE_AT] = 5;
        assert_eq!(clean_up(&mut race), CleanUp::Retail);
    }

    #[test]
    fn the_protocol_map_answers_distributed_for_the_script_index() {
        for ty in GameType::ALL {
            let (eax, ecx, edx) = protocol(ty.engine());
            assert_eq!(eax, DISTRIBUTED, "{ty:?}");
            assert_eq!(ecx, ty.engine() as u32 - 1);
            assert_eq!(edx, Some(0));
        }
        assert_eq!(protocol(SCRIPT_INDEX), (DISTRIBUTED, 5, Some(0)));
        assert_eq!(protocol(5), (SYNCHRONOUS, 4, Some(1)));
        assert_eq!(protocol(0), (SYNCHRONOUS, u32::MAX, None));
        assert_eq!(protocol(10), (SYNCHRONOUS, 9, None));
        assert_eq!(protocol(-1), (SYNCHRONOUS, 0xffff_fffe, None));
    }

    #[test]
    fn the_content_category_files_the_script_index_as_slayer() {
        for ty in GameType::ALL {
            assert_eq!(content_category(ty.engine()), ty.content_type(), "{ty:?}");
        }
        assert_eq!(content_category(SCRIPT_INDEX), Some(1));
        for e in [0, 5, 10, -1, 0x102] {
            assert_eq!(content_category(e), None, "{e}");
        }
    }
}
