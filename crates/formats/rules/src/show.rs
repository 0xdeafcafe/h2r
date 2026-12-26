//! The show channel's cues: one-shot events with a tick that the engine
//! does not replicate (docs/formats/rules/rules-world-api.md, "The show channel").
//! A cue is made by the `Authority` (and identically by every `Replica`),
//! rides the actor channel's `Cue` record in three consecutive packets and
//! is shown by a `Viewer` to its own players in the audience. A cue is not
//! state: a machine that joins later does not get it.
//!
//! The codec is self-contained: encode needs no table, and decode checks
//! every index against the blob's string table, so a record names only
//! what the verified blob holds. No field is an offset, a length the
//! receiver allocates by, or text.

mod objective;
mod state;

pub use objective::ObjectiveCue;
pub use state::{
    MAX_BYTES as MAX_STATE_BYTES, MAX_WAYPOINTS, MAX_WIDGETS, PerViewer, State, StateError, View, Viewer,
    WaypointView, Waypoint, Widget, WidgetView, fill_byte, view,
};

use crate::caps;
use crate::ty::{MAX_PLAYERS, MAX_TEAMS};
use crate::types::{StartLine, Type};

/// The most bytes one cue's payload encodes to: the `Cue` record's bound
/// (the actor channel's `MAX_CUE_BYTES`).
pub const MAX_CUE_BYTES: usize = 24;
/// Pending channel cues kept on a machine with no consumer (a solo game or
/// a synchronous peer): the oldest are dropped past this.
pub const MAX_PENDING: usize = 64;

/// Who a cue is for: a mask of the 16 player slots.
pub type Audience = u16;
/// Every slot, as `message(all, …)` resolves.
pub const EVERYONE: Audience = u16::MAX;

/// The slot's bit of an audience; none for a slot outside the roster.
pub fn player(slot: u8) -> Audience {
    if (slot as usize) < MAX_PLAYERS {
        1 << slot
    } else {
        0
    }
}

/// Who a `message(to, text)` is for, before a roster resolves it to slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Player(u8),
    Team(u8),
    Everyone,
}

/// The value of one message hole, typed as the template's hole is
/// (`caps::Hole`): a player or team by slot (`None` for no player or
/// team), an int, a time in ticks, or an enum variant's name as an index
/// into the blob's string table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoleValue {
    Player(Option<u8>),
    Team(Option<u8>),
    Int(i32),
    Time(i32),
    /// The variant's name, an index into the blob's string table.
    Enum(u16),
}

/// A message cue: a text index into the blob's string table, up to four
/// typed hole values and an audience.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub audience: Audience,
    /// The template, an index into the blob's string table.
    pub text: u16,
    /// The holes' values, in hole order, at most [`caps::MAX_HOLES`].
    pub values: Vec<HoleValue>,
}

/// A sound cue: a sound of the blob's tag table, played at each unit of the
/// audience's players (`sound_to`, `sound_to_team`, `sound_to_all`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundCue {
    pub audience: Audience,
    /// The sound, an index into the blob's tag table; its entry must be of
    /// the sound group ([`SoundCue::check`]).
    pub sound: u16,
}

/// The bytes a sound cue encodes to.
pub const SOUND_BYTES: usize = 4;

impl SoundCue {
    /// The payload: the sound, then the audience.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SOUND_BYTES);
        out.extend(self.sound.to_le_bytes());
        out.extend(self.audience.to_le_bytes());
        out
    }

    /// Reads a payload: exactly the sound and the audience. The sound is
    /// checked against the blob's tag table by [`SoundCue::check`], which
    /// the receiver makes with the table in hand.
    pub fn decode(bytes: &[u8]) -> Result<SoundCue, CueError> {
        let mut r = Reader(bytes);
        let sound = r.u16()?;
        let audience = r.u16()?;
        if !r.0.is_empty() {
            return Err(CueError::TrailingBytes);
        }
        Ok(SoundCue { audience, sound })
    }

    /// Whether the sound is an entry of `tags` of the sound group: a cue
    /// names only a sound the verified blob holds.
    pub fn check(&self, tags: &[crate::ir::TagDef]) -> Result<(), CueError> {
        match tags.get(usize::from(self.sound)) {
            Some(t) if t.group == crate::ir::TagGroup::Sound => Ok(()),
            _ => Err(CueError::BadSound(self.sound)),
        }
    }
}

/// A placed sound's cue: a sound of the blob's tag table, played at a point
/// of the world on every machine (`sound_at`). Who hears it is the game's own
/// falloff from each player's view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedCue {
    /// The sound, an index into the blob's tag table; its entry must be of
    /// the sound group ([`SoundCue::check`]).
    pub sound: u16,
    /// The point, in 16.16 world units.
    pub at: [i32; 3],
}

impl PlacedCue {
    /// The payload: the sound, then the point.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.sound.to_le_bytes().to_vec();
        for v in self.at {
            out.extend(v.to_le_bytes());
        }
        out
    }

    /// Reads a payload: exactly the sound and the point.
    pub fn decode(bytes: &[u8]) -> Result<PlacedCue, CueError> {
        let mut r = Reader(bytes);
        let sound = r.u16()?;
        let at = [r.i32()?, r.i32()?, r.i32()?];
        if !r.0.is_empty() {
            return Err(CueError::TrailingBytes);
        }
        Ok(PlacedCue { sound, at })
    }

    /// As [`SoundCue::check`].
    pub fn check(&self, tags: &[crate::ir::TagDef]) -> Result<(), CueError> {
        let PlacedCue { sound, .. } = *self;
        SoundCue { audience: EVERYONE, sound }.check(tags)
    }
}

/// A one-shot show event. The host names custom round-start audio by script type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cue {
    Message(Message),
    StartClip(Type),
    /// The areas the script shows in play (`show_area`;
    /// `vm::RulesExt::shown`), whole: each zone object and the team of
    /// its wall's colour (`None` for neutral). The authority sends it when
    /// the list changes and every [`WALLS_REPEAT`] ticks from the first one
    /// on, so a machine that joins late or misses one has it within a few
    /// seconds; an empty list takes every wall off.
    Walls(Vec<(u32, Option<u8>)>),
    /// The markers the script shows in play (`show_marker`;
    /// `vm::RulesExt::markers`), as [`Cue::Walls`] carries the areas. The
    /// whole list is over a cue's bound, so it goes in [`MARKER_PARTS`]
    /// cues of [`MARKERS_A_PART`], every part each time; an empty part
    /// takes its markers off.
    Markers {
        part: u8,
        shown: Vec<(u32, Option<u8>)>,
    },
    Sound(SoundCue),
    /// A picker's offer (`offer_pick`, `pick_row`), whole: the picker's
    /// number, its title as an index of the blob's string table and its
    /// rows as indexes of the same. The authority sends it when the
    /// offers change, a picker taken away included as an empty one, and
    /// again every [`PICK_REPEAT`] ticks while any stands, so a machine
    /// that joins late has it; its players pick from it there and their
    /// picks go back up the channel (docs/formats/rules/rules-world-api.md,
    /// "Pickers").
    Pick(crate::vm::PickOffer),
    Placed(PlacedCue),
    /// The music the script plays (`music`; `vm::RulesExt::music`), as an
    /// index of the blob's tag table; none for silence. The authority sends
    /// it when it changes and every [`MUSIC_REPEAT`] ticks from the first
    /// music on, silence included, so a machine that joins late or misses one
    /// has it.
    Music(Option<u16>),
    /// The script's clock (`set_time_of_day`; `vm::RulesExt::sun`): the hour
    /// it reads as the cue is sent and its speed, both 16.16; none when the
    /// script has none, and the game type's settings hold again. Sent when it
    /// changes and every [`SUN_REPEAT`] ticks from the first clock on, as the
    /// music is; the machine told counts it from its own tick.
    Sun(Option<(i32, i32)>),
    /// The script's big text (`title`), an index into the blob's string
    /// table, on the game's timed centred line for everyone.
    Title(u16),
    /// A checkpoint was made (`set_checkpoint`): a line in the feed. The
    /// checkpoint itself is the authority's, which makes every spawn.
    Checkpoint,
    /// One team's objective HUD (`objective`, `objective_mark`, `meter`,
    /// `countdown`; `vm::RulesExt::objectives`), whole. The authority sends a
    /// team's when it changes and every [`OBJECTIVE_REPEAT`] ticks from the
    /// first one on, an emptied one included, as the areas are.
    Objective(ObjectiveCue),
    /// A cinematic of the map starts (`play_cinematic`): its script's name,
    /// an index into the blob's string table. None ends the one that is on,
    /// which needs no blob to read. Said once: a machine that joins while it
    /// plays does not see it.
    Cinematic(Option<u16>),
}

/// The most characters the name of a cinematic's script has.
pub const CINEMATIC_NAME: usize = 31;
/// The most of a cinematic's name that its end script's keeps.
const CINEMATIC_STEM: usize = 27;

/// Why `name` cannot be a cinematic's script, if it cannot: a letter, then
/// letters, digits, `_` and `-`.
pub fn cinematic_fault(name: &str) -> Option<String> {
    let fits = name.len() <= CINEMATIC_NAME
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    (!fits).then(|| {
        format!(
            "a cinematic's name is 1 to {CINEMATIC_NAME} letters, digits, _ and -, and starts with a letter"
        )
    })
}

/// The script that ends the cinematic `name` part of the way: it clears what
/// the cinematic put on the screen and gives the camera back, twice as well
/// as once. The one that makes a cinematic makes this beside it.
pub fn cinematic_end(name: &str) -> String {
    let stem: String = name.chars().take(CINEMATIC_STEM).collect();
    format!("{stem}_end")
}

/// What a player reads when a checkpoint is made.
pub const CHECKPOINT_LINE: &str = "Checkpoint";

/// The most UTF-16 units a title has: the game's own centred line keeps no
/// more (`hud_kit::BANNER_UNITS`).
pub const TITLE_UNITS: usize = 62;

/// Why `text` cannot be a title, if it cannot.
pub fn title_fault(text: &str) -> Option<String> {
    let units = text.encode_utf16().count();
    if text.trim().is_empty() {
        Some("a title needs a text".into())
    } else if units > TITLE_UNITS {
        Some(format!("a title has at most {TITLE_UNITS} characters, and this has {units}"))
    } else if text.contains(['\n', '\r']) {
        Some("a title is one line".into())
    } else {
        None
    }
}

/// Whether `music` is an entry of `tags` of the music group: a cue names
/// only music the verified blob holds.
pub fn check_music(music: u16, tags: &[crate::ir::TagDef]) -> Result<(), CueError> {
    match tags.get(usize::from(music)) {
        Some(t) if t.group == crate::ir::TagGroup::Music => Ok(()),
        _ => Err(CueError::BadSound(music)),
    }
}

/// The kind byte of a message cue in the `Cue` record's payload.
pub const MESSAGE: u8 = 0;
pub const START_CLIP: u8 = 1;
pub const WALLS: u8 = 2;

/// A zone object is a netgame flag's labelled thing: its handle is this
/// base (the handle bit and the flags' block) with the flag's index
/// (`game::rules::census::Thing::handle`). The index is what a walls cue
/// carries.
pub const ZONE_BASE: u32 = 0x4008_0000;
/// The same base for a zone that is a trigger volume of the map: a block
/// number no placement block has.
pub const VOLUME_BASE: u32 = 0x40ff_0000;
/// Where a cue's zone numbers turn from flags to volumes. A map has at most
/// 512 flags and 1,024 volumes read, so both fit twelve bits.
const VOLUMES_FROM: u32 = 0x800;

/// A zone's number in a cue: a flag's index, or a volume's after
/// [`VOLUMES_FROM`]. None for a thing that is neither.
fn zone_number(zone: u32) -> Option<u16> {
    let index = zone & 0xffff;
    let from = match zone & !0xffff {
        ZONE_BASE => 0,
        VOLUME_BASE => VOLUMES_FROM,
        _ => return None,
    };
    (index < VOLUMES_FROM).then_some((from | index) as u16)
}

/// The zone of a number of [`zone_number`]'s.
fn zone_of(number: u16) -> u32 {
    let number = u32::from(number);
    if number < VOLUMES_FROM { ZONE_BASE | number } else { VOLUME_BASE | (number - VOLUMES_FROM) }
}

/// The most walls a cue holds: the VM's shown areas.
pub const MAX_WALLS: usize = crate::vm::MAX_SHOWN_AREAS;
/// How often the authority repeats the walls cue, in ticks.
pub const WALLS_REPEAT: u32 = 90;
/// A wall's team on the wire when it is neutral.
const NEUTRAL: u16 = 0xf;
pub const SOUND: u8 = 3;
/// How often the authority repeats the pickers' offer cues while they
/// stand, in ticks: [`WALLS_REPEAT`], for the same reason.
pub const PICK_REPEAT: u32 = WALLS_REPEAT;
/// The offer cue's kind byte.
pub const PICK: u8 = 4;
/// The shown markers' kind byte.
pub const MARKERS: u8 = 5;
/// The markers one cue holds.
pub const MARKERS_A_PART: usize = 8;
/// The cues that hold every marker the VM may show.
pub const MARKER_PARTS: usize = crate::vm::MAX_SHOWN_MARKERS.div_ceil(MARKERS_A_PART);

/// The markers cues of the whole list `shown`: one a part, in order.
pub fn marker_cues(shown: &[(u32, Option<u8>)]) -> impl Iterator<Item = Cue> + '_ {
    (0..MARKER_PARTS).map(move |part| Cue::Markers {
        part: part as u8,
        shown: shown.iter().skip(part * MARKERS_A_PART).take(MARKERS_A_PART).copied().collect(),
    })
}

/// A placed sound's kind byte.
pub const PLACED: u8 = 6;
/// The music's kind byte.
pub const MUSIC: u8 = 7;
/// How often the authority repeats the music cue, in ticks:
/// [`WALLS_REPEAT`], for the same reason.
pub const MUSIC_REPEAT: u32 = WALLS_REPEAT;
/// The script's clock's kind byte.
pub const SUN: u8 = 8;
/// How often the authority repeats the clock cue, in ticks:
/// [`WALLS_REPEAT`], for the same reason.
pub const SUN_REPEAT: u32 = WALLS_REPEAT;
/// A title's kind byte.
pub const TITLE: u8 = 9;
/// A checkpoint's kind byte.
pub const CHECKPOINT: u8 = 10;
/// A team's objective's kind byte.
pub const OBJECTIVE: u8 = 11;
/// A cinematic's kind byte.
pub const CINEMATIC: u8 = 12;
/// How often the authority repeats each team's objective, in ticks:
/// [`WALLS_REPEAT`], for the same reason.
pub const OBJECTIVE_REPEAT: u32 = WALLS_REPEAT;
/// The ticks between two cues for a team when only its gauge moved, so one a
/// script steps every tick costs a client three cues a second.
pub const METER_STEP: u32 = 10;

impl Cue {
    /// The kind byte of the `Cue` record's payload.
    pub fn kind(&self) -> u8 {
        match self {
            Cue::Message(_) => MESSAGE,
            Cue::StartClip(_) => START_CLIP,
            Cue::Walls(_) => WALLS,
            Cue::Sound(_) => SOUND,
            Cue::Pick(_) => PICK,
            Cue::Markers { .. } => MARKERS,
            Cue::Placed(_) => PLACED,
            Cue::Music(_) => MUSIC,
            Cue::Sun(_) => SUN,
            Cue::Title(_) => TITLE,
            Cue::Checkpoint => CHECKPOINT,
            Cue::Objective(_) => OBJECTIVE,
            Cue::Cinematic(_) => CINEMATIC,
        }
    }

    /// The cue's payload, at most [`MAX_CUE_BYTES`] bytes.
    pub fn encode(&self) -> Result<Vec<u8>, CueError> {
        match self {
            Cue::Message(message) => message.encode(),
            Cue::Sound(sound) => Ok(sound.encode()),
            Cue::StartClip(ty) if ty.row().start == StartLine::Ours => Ok(vec![ty.code()]),
            Cue::StartClip(ty) => Err(CueError::NoStartClip(ty.code())),
            Cue::Walls(walls) => {
                if walls.len() > MAX_WALLS {
                    return Err(CueError::TooManyWalls(walls.len()));
                }
                encode_shown(walls.len() as u8, walls)
            }
            Cue::Markers { part, shown } => {
                if usize::from(*part) >= MARKER_PARTS {
                    return Err(CueError::BadPart(*part));
                }
                if shown.len() > MARKERS_A_PART {
                    return Err(CueError::TooManyMarkers(shown.len()));
                }
                encode_shown((*part << 4) | shown.len() as u8, shown)
            }
            Cue::Pick(offer) => offer.encode(),
            Cue::Placed(sound) => Ok(sound.encode()),
            Cue::Music(music) => Ok(music.map_or(Vec::new(), |m| m.to_le_bytes().to_vec())),
            Cue::Sun(None) => Ok(Vec::new()),
            Cue::Sun(Some((hour, speed))) => {
                if !(crate::sun::Sun { hour: *hour, speed: *speed, since: 0 }).fits() {
                    return Err(CueError::BadSun);
                }
                Ok([hour.to_le_bytes(), speed.to_le_bytes()].concat())
            }
            Cue::Title(text) => Ok(text.to_le_bytes().to_vec()),
            Cue::Checkpoint => Ok(Vec::new()),
            Cue::Objective(objective) => objective.encode(),
            Cue::Cinematic(name) => Ok(name.map_or(Vec::new(), |n| n.to_le_bytes().to_vec())),
        }
    }

    /// Reads a cue's payload, checked against the blob's string table: the
    /// text is in the table, the hole count and each value's type match
    /// the template's holes, and each enum value is in the table.
    pub fn decode(kind: u8, bytes: &[u8], strings: &[String]) -> Result<Cue, CueError> {
        if bytes.len() > MAX_CUE_BYTES {
            return Err(CueError::TooLong(bytes.len()));
        }
        match kind {
            MESSAGE => Message::decode(bytes, strings).map(Cue::Message),
            SOUND => SoundCue::decode(bytes).map(Cue::Sound),
            START_CLIP => match bytes {
                [code] => Type::from_code(*code)
                    .filter(|ty| ty.row().start == StartLine::Ours)
                    .map(Cue::StartClip)
                    .ok_or(CueError::NoStartClip(*code)),
                [] => Err(CueError::Truncated),
                _ => Err(CueError::TrailingBytes),
            },
            WALLS => {
                let mut r = Reader(bytes);
                let count = usize::from(r.u8()?);
                if count > MAX_WALLS {
                    return Err(CueError::TooManyWalls(count));
                }
                decode_shown(r, count).map(Cue::Walls)
            }
            MARKERS => {
                let mut r = Reader(bytes);
                let head = r.u8()?;
                let (part, count) = (head >> 4, usize::from(head & 0xf));
                if usize::from(part) >= MARKER_PARTS {
                    return Err(CueError::BadPart(part));
                }
                if count > MARKERS_A_PART {
                    return Err(CueError::TooManyMarkers(count));
                }
                decode_shown(r, count).map(|shown| Cue::Markers { part, shown })
            }
            PICK => crate::vm::PickOffer::decode(bytes, strings).map(Cue::Pick),
            PLACED => PlacedCue::decode(bytes).map(Cue::Placed),
            MUSIC => match *bytes {
                [] => Ok(Cue::Music(None)),
                [low, high] => Ok(Cue::Music(Some(u16::from_le_bytes([low, high])))),
                [_] => Err(CueError::Truncated),
                _ => Err(CueError::TrailingBytes),
            },
            SUN => match *bytes {
                [] => Ok(Cue::Sun(None)),
                [a, b, c, d, e, f, g, h] => {
                    let (hour, speed) = (i32::from_le_bytes([a, b, c, d]), i32::from_le_bytes([e, f, g, h]));
                    if (crate::sun::Sun { hour, speed, since: 0 }).fits() {
                        Ok(Cue::Sun(Some((hour, speed))))
                    } else {
                        Err(CueError::BadSun)
                    }
                }
                _ if bytes.len() < 8 => Err(CueError::Truncated),
                _ => Err(CueError::TrailingBytes),
            },
            TITLE => {
                let mut r = Reader(bytes);
                let text = r.u16()?;
                if !r.0.is_empty() {
                    return Err(CueError::TrailingBytes);
                }
                if usize::from(text) >= strings.len() {
                    return Err(CueError::BadText(text));
                }
                Ok(Cue::Title(text))
            }
            CHECKPOINT if bytes.is_empty() => Ok(Cue::Checkpoint),
            CHECKPOINT => Err(CueError::TrailingBytes),
            OBJECTIVE => ObjectiveCue::decode(bytes, strings).map(Cue::Objective),
            CINEMATIC => match *bytes {
                [] => Ok(Cue::Cinematic(None)),
                [low, high] => {
                    let name = u16::from_le_bytes([low, high]);
                    match strings.get(usize::from(name)) {
                        Some(s) if cinematic_fault(s).is_none() => Ok(Cue::Cinematic(Some(name))),
                        _ => Err(CueError::BadText(name)),
                    }
                }
                [_] => Err(CueError::Truncated),
                _ => Err(CueError::TrailingBytes),
            },
            kind => Err(CueError::UnknownKind(kind)),
        }
    }
}

/// A walls or markers cue's payload: its head byte (a walls cue's count; a
/// markers cue's part in the high half and count in the low), then a `u16`
/// for each, the zone's number ([`zone_number`]) in the low 12 bits and the
/// team (`0xf` for neutral) above.
fn encode_shown(head: u8, walls: &[(u32, Option<u8>)]) -> Result<Vec<u8>, CueError> {
    let mut out = vec![head];
    for (n, &(zone, team)) in walls.iter().enumerate() {
        let number = zone_number(zone).ok_or(CueError::BadZone(zone))?;
        if walls[..n].iter().any(|(z, _)| *z == zone) {
            return Err(CueError::DuplicateWall(zone));
        }
        let team = match team {
            None => NEUTRAL,
            Some(t) if (t as usize) < MAX_TEAMS => u16::from(t),
            Some(t) => return Err(CueError::BadTeam(t)),
        };
        out.extend((number | team << 12).to_le_bytes());
    }
    Ok(out)
}

/// Reads the `count` rows after the head byte, and nothing past them.
fn decode_shown(mut r: Reader<'_>, count: usize) -> Result<Vec<(u32, Option<u8>)>, CueError> {
    let mut walls: Vec<(u32, Option<u8>)> = Vec::with_capacity(count);
    for _ in 0..count {
        let word = r.u16()?;
        let zone = zone_of(word & 0x0fff);
        let team = match word >> 12 {
            NEUTRAL => None,
            t if (t as usize) < MAX_TEAMS => Some(t as u8),
            t => return Err(CueError::BadTeam(t as u8)),
        };
        if walls.iter().any(|(z, _)| *z == zone) {
            return Err(CueError::DuplicateWall(zone));
        }
        walls.push((zone, team));
    }
    if !r.0.is_empty() {
        return Err(CueError::TrailingBytes);
    }
    Ok(walls)
}

/// Why a cue does not encode or decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueError {
    /// The kind byte is no cue's.
    UnknownKind(u8),
    /// The type byte names no custom round-start clip.
    NoStartClip(u8),
    /// The hour is outside the day, or the speed over the fastest.
    BadSun,
    /// The payload is over [`MAX_CUE_BYTES`].
    TooLong(usize),
    /// The payload ends inside a field.
    Truncated,
    /// Bytes past the last hole value.
    TrailingBytes,
    /// More than [`caps::MAX_HOLES`] values at encode.
    TooManyHoles(usize),
    /// The text index is outside the blob's string table.
    BadText(u16),
    /// The text is no valid template (an unpaired brace, an unknown hole
    /// word, or more than [`caps::MAX_HOLES`] holes).
    BadTemplate,
    /// The payload's hole count is not the template's.
    Holes { got: usize, want: usize },
    /// A player slot outside the roster (`0xff` is no player).
    BadPlayer(u8),
    /// A team outside the eight (`0xff` is no team).
    BadTeam(u8),
    /// An enum value outside the blob's string table.
    BadEnum(u16),
    /// A wall's zone is no netgame flag's object, or its index is past
    /// the 12 bits the wire has.
    BadZone(u32),
    /// More than [`MAX_WALLS`] walls.
    TooManyWalls(usize),
    /// A zone twice in one walls or markers cue.
    DuplicateWall(u32),
    /// A markers cue's part past [`MARKER_PARTS`].
    BadPart(u8),
    /// More than [`MARKERS_A_PART`] markers in one cue.
    TooManyMarkers(usize),
    /// A sound that is no sound-group entry of the blob's tag table.
    BadSound(u16),
    /// An objective with a flag, a mark or a gauge no host sends.
    BadObjective,
    /// A picker number past the two a script may offer.
    BadPicker(u8),
    /// More than [`crate::vm::MAX_PICK_ROWS`] rows in one offer.
    TooManyRows(usize),
}

impl std::fmt::Display for CueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "show cue error: {self:?}")
    }
}

impl std::error::Error for CueError {}

/// No player or team on the wire.
const NONE: u8 = 0xff;

impl Message {
    /// The payload: text, audience, hole count and each value by its type.
    pub fn encode(&self) -> Result<Vec<u8>, CueError> {
        if self.values.len() > caps::MAX_HOLES {
            return Err(CueError::TooManyHoles(self.values.len()));
        }
        let mut out = Vec::with_capacity(MAX_CUE_BYTES);
        out.extend(self.text.to_le_bytes());
        out.extend(self.audience.to_le_bytes());
        out.push(self.values.len() as u8);
        for value in &self.values {
            match *value {
                HoleValue::Player(slot) => out.push(match slot {
                    None => NONE,
                    Some(slot) if (slot as usize) < MAX_PLAYERS => slot,
                    Some(slot) => return Err(CueError::BadPlayer(slot)),
                }),
                HoleValue::Team(team) => out.push(match team {
                    None => NONE,
                    Some(team) if (team as usize) < MAX_TEAMS => team,
                    Some(team) => return Err(CueError::BadTeam(team)),
                }),
                HoleValue::Int(n) | HoleValue::Time(n) => out.extend(n.to_le_bytes()),
                HoleValue::Enum(index) => out.extend(index.to_le_bytes()),
            }
        }
        if out.len() > MAX_CUE_BYTES {
            return Err(CueError::TooLong(out.len()));
        }
        Ok(out)
    }

    /// Reads a payload against the blob's string table. The template's
    /// holes say how many values follow and of what type; anything that
    /// does not line up is refused.
    pub fn decode(bytes: &[u8], strings: &[String]) -> Result<Message, CueError> {
        let mut r = Reader(bytes);
        let text = r.u16()?;
        let audience = r.u16()?;
        let count = usize::from(r.u8()?);
        let template = strings
            .get(usize::from(text))
            .ok_or(CueError::BadText(text))?;
        let holes = caps::holes(template).ok_or(CueError::BadTemplate)?;
        if count != holes.len() {
            return Err(CueError::Holes {
                got: count,
                want: holes.len(),
            });
        }
        let mut values = Vec::with_capacity(count);
        for hole in holes {
            values.push(match hole {
                caps::Hole::Player => {
                    HoleValue::Player(r.slot::<MAX_PLAYERS>(CueError::BadPlayer)?)
                }
                caps::Hole::Team => HoleValue::Team(r.slot::<MAX_TEAMS>(CueError::BadTeam)?),
                caps::Hole::Int => HoleValue::Int(r.i32()?),
                caps::Hole::Time => HoleValue::Time(r.i32()?),
                caps::Hole::Enum => {
                    let index = r.u16()?;
                    if strings.get(usize::from(index)).is_none() {
                        return Err(CueError::BadEnum(index));
                    }
                    HoleValue::Enum(index)
                }
            });
        }
        if !r.0.is_empty() {
            return Err(CueError::TrailingBytes);
        }
        Ok(Message {
            audience,
            text,
            values,
        })
    }
}

impl crate::vm::PickOffer {
    /// The payload: the picker's number, its title's index, the row count
    /// and each row's index. Six rows fill 16 of the [`MAX_CUE_BYTES`] 24.
    pub fn encode(&self) -> Result<Vec<u8>, CueError> {
        if usize::from(self.slot) >= crate::vm::MAX_PICKS {
            return Err(CueError::BadPicker(self.slot));
        }
        if self.rows.len() > crate::vm::MAX_PICK_ROWS {
            return Err(CueError::TooManyRows(self.rows.len()));
        }
        let mut out = Vec::with_capacity(3 + 2 * self.rows.len());
        out.push(self.slot);
        out.extend(self.title.to_le_bytes());
        out.push(self.rows.len() as u8);
        for row in &self.rows {
            out.extend(row.to_le_bytes());
        }
        Ok(out)
    }

    /// Reads a payload against the blob's string table: the picker is one
    /// a script may offer, the row count is within its bound, and the
    /// title and every row are in the table.
    pub fn decode(bytes: &[u8], strings: &[String]) -> Result<crate::vm::PickOffer, CueError> {
        let mut r = Reader(bytes);
        let slot = r.u8()?;
        if usize::from(slot) >= crate::vm::MAX_PICKS {
            return Err(CueError::BadPicker(slot));
        }
        let title = r.u16()?;
        if usize::from(title) >= strings.len() {
            return Err(CueError::BadText(title));
        }
        let count = usize::from(r.u8()?);
        if count > crate::vm::MAX_PICK_ROWS {
            return Err(CueError::TooManyRows(count));
        }
        let mut rows = Vec::with_capacity(count);
        for _ in 0..count {
            let row = r.u16()?;
            if usize::from(row) >= strings.len() {
                return Err(CueError::BadEnum(row));
            }
            rows.push(row);
        }
        if !r.0.is_empty() {
            return Err(CueError::TrailingBytes);
        }
        Ok(crate::vm::PickOffer {
            slot,
            title,
            rows,
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn u8(&mut self) -> Result<u8, CueError> {
        let (byte, rest) = self.0.split_first().ok_or(CueError::Truncated)?;
        self.0 = rest;
        Ok(*byte)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], CueError> {
        let (bytes, rest) = self.0.split_first_chunk().ok_or(CueError::Truncated)?;
        self.0 = rest;
        Ok(*bytes)
    }

    fn u16(&mut self) -> Result<u16, CueError> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    fn i32(&mut self) -> Result<i32, CueError> {
        Ok(i32::from_le_bytes(self.take()?))
    }

    /// A slot or team index, `0xff` for none.
    fn slot<const MAX: usize>(
        &mut self,
        bad: impl Fn(u8) -> CueError,
    ) -> Result<Option<u8>, CueError> {
        match self.u8()? {
            NONE => Ok(None),
            slot if (slot as usize) < MAX => Ok(Some(slot)),
            slot => Err(bad(slot)),
        }
    }
}

/// A message's line: its template filled with its values' words. A player
/// hole shows `player(slot)`, a team's `team N`, a time as `m:ss`, an enum
/// its variant's name from `strings`.
pub fn line(
    strings: &[String],
    template: &str,
    values: &[HoleValue],
    player: &dyn Fn(u8) -> String,
) -> String {
    let holes = caps::holes(template).unwrap_or_default();
    let shown: Vec<String> = values
        .iter()
        .zip(
            holes
                .iter()
                .copied()
                .map(Some)
                .chain(std::iter::repeat(None)),
        )
        .map(|(v, h)| word(strings, v, h, player))
        .collect();
    caps::fill(template, &shown)
}

/// A hole value's word in a shown line.
fn word(
    strings: &[String],
    value: &HoleValue,
    hole: Option<caps::Hole>,
    player: &dyn Fn(u8) -> String,
) -> String {
    match (value, hole) {
        (HoleValue::Int(n), Some(caps::Hole::Time)) | (HoleValue::Time(n), _) => {
            caps::show_time(*n)
        }
        (HoleValue::Int(n), _) => n.to_string(),
        (HoleValue::Player(Some(slot)), _) => player(*slot),
        (HoleValue::Player(None), _) => "none".into(),
        (HoleValue::Team(Some(team)), _) => format!("team {team}"),
        (HoleValue::Team(None), _) => "none".into(),
        (HoleValue::Enum(index), _) => strings
            .get(usize::from(*index))
            .cloned()
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string table the tests' messages name, no disc data.
    fn strings() -> Vec<String> {
        vec![
            "Wave {int} in {time}".into(),
            "{player} scored for {team}".into(),
            "The core is live".into(),
            "{enum}".into(),
            "attack".into(),
        ]
    }

    fn full() -> Message {
        Message {
            audience: player(2) | player(5),
            text: 0,
            values: vec![
                HoleValue::Int(3),
                HoleValue::Time(95 * caps::TICKS_PER_SECOND),
            ],
        }
    }

    #[test]
    fn the_codec_round_trips() {
        let strings = strings();
        let cases = vec![
            full(),
            Message {
                audience: EVERYONE,
                text: 1,
                values: vec![HoleValue::Player(Some(15)), HoleValue::Team(Some(7))],
            },
            Message {
                audience: 0,
                text: 2,
                values: vec![],
            },
            Message {
                audience: player(0),
                text: 3,
                values: vec![HoleValue::Enum(4)],
            },
            Message {
                audience: player(1),
                text: 1,
                values: vec![HoleValue::Player(None), HoleValue::Team(None)],
            },
            Message {
                audience: EVERYONE,
                text: 0,
                values: vec![HoleValue::Int(-2), HoleValue::Time(0)],
            },
        ];
        for message in cases {
            let cue = Cue::Message(message);
            let bytes = cue.encode().unwrap();
            assert!(bytes.len() <= MAX_CUE_BYTES);
            let back = Cue::decode(cue.kind(), &bytes, &strings).unwrap();
            assert_eq!(back, cue);
            // What decodes encodes to the same bytes.
            assert_eq!(back.encode().unwrap(), bytes);
        }
    }

    #[test]
    fn round_start_cues_name_only_types_with_our_audio() {
        for row in crate::types::TABLE {
            let cue = Cue::StartClip(row.ty);
            let code = row.ty.code();
            if row.start == StartLine::Ours {
                let bytes = cue.encode().unwrap();
                assert_eq!(Cue::decode(cue.kind(), &bytes, &[]), Ok(cue));
            } else {
                assert_eq!(cue.encode(), Err(CueError::NoStartClip(code)));
                assert_eq!(Cue::decode(START_CLIP, &[code], &[]), Err(CueError::NoStartClip(code)));
            }
        }
        assert_eq!(Cue::decode(START_CLIP, &[255], &[]), Err(CueError::NoStartClip(255)));
        assert_eq!(Cue::decode(START_CLIP, &[], &[]), Err(CueError::Truncated));
        assert_eq!(Cue::decode(START_CLIP, &[1, 2], &[]), Err(CueError::TrailingBytes));
    }

    /// The largest message, four int holes, fits the record's bound.
    #[test]
    fn the_largest_message_fits_the_bound() {
        let strings = vec!["{int}{int}{int}{int}".into()];
        let message = Message {
            audience: EVERYONE,
            text: 0,
            values: vec![HoleValue::Int(i32::MIN); caps::MAX_HOLES],
        };
        let bytes = Cue::Message(message.clone()).encode().unwrap();
        assert!(bytes.len() <= MAX_CUE_BYTES, "{} bytes", bytes.len());
        assert_eq!(
            Cue::decode(MESSAGE, &bytes, &strings),
            Ok(Cue::Message(message))
        );
    }

    #[test]
    fn the_codec_refuses_each_bad_bound() {
        let strings = strings();
        let bytes = full().encode().unwrap();
        // An unknown kind.
        assert_eq!(
            Cue::decode(200, &bytes, &strings),
            Err(CueError::UnknownKind(200))
        );
        // A payload over the record's bound.
        assert_eq!(
            Cue::decode(MESSAGE, &[0; MAX_CUE_BYTES + 1], &strings),
            Err(CueError::TooLong(MAX_CUE_BYTES + 1))
        );
        // Every truncation.
        for cut in 0..bytes.len() {
            assert!(
                matches!(
                    Cue::decode(MESSAGE, &bytes[..cut], &strings),
                    Err(CueError::Truncated
                        | CueError::BadText(_)
                        | CueError::BadTemplate
                        | CueError::Holes { .. })
                ),
                "cut at {cut} of {bytes:02x?}"
            );
        }
        // Bytes past the last value.
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(
            Cue::decode(MESSAGE, &longer, &strings),
            Err(CueError::TrailingBytes)
        );
        // More values than a message may show, at encode.
        let mut too_many = full();
        too_many.values = vec![HoleValue::Int(0); caps::MAX_HOLES + 1];
        assert_eq!(
            too_many.encode(),
            Err(CueError::TooManyHoles(caps::MAX_HOLES + 1))
        );
        // A text index outside the string table.
        let mut bad_text = bytes.clone();
        bad_text[..2].copy_from_slice(&(strings.len() as u16).to_le_bytes());
        assert_eq!(
            Cue::decode(MESSAGE, &bad_text, &strings),
            Err(CueError::BadText(strings.len() as u16))
        );
        // A text that is no valid template.
        let strings = vec!["{object}".into()];
        assert_eq!(
            Cue::decode(MESSAGE, &[0, 0, 1, 0, 0], &strings),
            Err(CueError::BadTemplate)
        );
        // A hole count that is not the template's.
        let strings = self::strings();
        let mut short = bytes.clone();
        short[4] = 1;
        assert_eq!(
            Cue::decode(MESSAGE, &short, &strings),
            Err(CueError::Holes { got: 1, want: 2 })
        );
        // A player slot outside the roster, in both directions.
        let mut bad_player = full();
        bad_player.values[0] = HoleValue::Player(Some(16));
        assert_eq!(bad_player.encode(), Err(CueError::BadPlayer(16)));
        let strings = vec!["{player}".into()];
        assert_eq!(
            Cue::decode(MESSAGE, &[0, 0, 1, 0, 1, 16], &strings),
            Err(CueError::BadPlayer(16))
        );
        // A team outside the eight, in both directions.
        let mut bad_team = full();
        bad_team.values[0] = HoleValue::Team(Some(8));
        assert_eq!(bad_team.encode(), Err(CueError::BadTeam(8)));
        let strings = vec!["{team}".into()];
        assert_eq!(
            Cue::decode(MESSAGE, &[0, 0, 1, 0, 1, 8], &strings),
            Err(CueError::BadTeam(8))
        );
        // An enum value outside the string table.
        let strings = vec!["{enum}".into()];
        assert_eq!(
            Cue::decode(MESSAGE, &[0, 0, 1, 0, 1, 9, 0], &strings),
            Err(CueError::BadEnum(9))
        );
    }

    #[test]
    fn a_walls_cue_round_trips_and_the_largest_fits_the_bound() {
        let walls: Vec<(u32, Option<u8>)> = (0..MAX_WALLS as u32)
            .map(|n| (ZONE_BASE | (n * 7 + 3), if n % 3 == 0 { None } else { Some(n as u8 % 8) }))
            .collect();
        let cue = Cue::Walls(walls);
        let bytes = cue.encode().unwrap();
        assert!(bytes.len() <= MAX_CUE_BYTES, "{} bytes", bytes.len());
        assert_eq!(cue.kind(), WALLS);
        assert_eq!(Cue::decode(WALLS, &bytes, &[]), Ok(cue));
        // None shown is a cue too: it takes every wall off.
        let none = Cue::Walls(Vec::new());
        assert_eq!(Cue::decode(WALLS, &none.encode().unwrap(), &[]), Ok(none));
    }

    /// A volume's wall and a flag's of one index are two zones.
    #[test]
    fn a_wall_of_a_trigger_volume_goes_beside_a_flags() {
        let walls = vec![(VOLUME_BASE | 5, None), (ZONE_BASE | 5, Some(1)), (VOLUME_BASE | 0x3ff, Some(0))];
        let cue = Cue::Walls(walls);
        assert_eq!(Cue::decode(WALLS, &cue.encode().unwrap(), &[]), Ok(cue));
        let past = VOLUME_BASE | 0x800;
        assert_eq!(Cue::Walls(vec![(past, None)]).encode(), Err(CueError::BadZone(past)));
    }

    #[test]
    fn the_codec_refuses_each_bad_walls_cue() {
        let zone = ZONE_BASE | 5;
        let enc = |w: Vec<(u32, Option<u8>)>| Cue::Walls(w).encode();
        assert_eq!(enc(vec![(7, None)]), Err(CueError::BadZone(7)));
        assert_eq!(enc(vec![(ZONE_BASE | 0x1000, None)]), Err(CueError::BadZone(ZONE_BASE | 0x1000)));
        assert_eq!(enc(vec![(zone, Some(8))]), Err(CueError::BadTeam(8)));
        assert_eq!(enc(vec![(zone, None), (zone, Some(1))]), Err(CueError::DuplicateWall(zone)));
        assert_eq!(enc(vec![(zone, None); 9]), Err(CueError::TooManyWalls(9)));
        let good = enc(vec![(zone, Some(1)), (zone + 1, None)]).unwrap();
        // Cut short, with a byte too many, a count over the bound, a team
        // past the eight, and the same zone twice.
        assert_eq!(Cue::decode(WALLS, &good[..good.len() - 1], &[]), Err(CueError::Truncated));
        let mut more = good.clone();
        more.push(0);
        assert_eq!(Cue::decode(WALLS, &more, &[]), Err(CueError::TrailingBytes));
        assert_eq!(Cue::decode(WALLS, &[9], &[]), Err(CueError::TooManyWalls(9)));
        let mut bad = good.clone();
        bad[2] = 0x8f;
        assert_eq!(Cue::decode(WALLS, &bad, &[]), Err(CueError::BadTeam(8)));
        let mut twice = good.clone();
        twice[3..5].copy_from_slice(&good[1..3]);
        assert_eq!(Cue::decode(WALLS, &twice, &[]), Err(CueError::DuplicateWall(zone)));
    }

    /// Sixteen shown markers are two cues that fit the bound and give the
    /// list back; every part goes each time, so none shown empties both.
    #[test]
    fn the_markers_cues_carry_sixteen_in_two_parts() {
        let shown: Vec<(u32, Option<u8>)> = (0..crate::vm::MAX_SHOWN_MARKERS as u32)
            .map(|n| (ZONE_BASE | (n * 5 + 1), if n % 4 == 0 { None } else { Some(n as u8 % 8) }))
            .collect();
        let mut back = Vec::new();
        for (n, cue) in marker_cues(&shown).enumerate() {
            let bytes = cue.encode().unwrap();
            assert!(bytes.len() <= MAX_CUE_BYTES, "{} bytes", bytes.len());
            assert_eq!(cue.kind(), MARKERS);
            let got = Cue::decode(MARKERS, &bytes, &[]).unwrap();
            assert_eq!(got, cue);
            let Cue::Markers { part, shown } = got else { panic!("a markers cue") };
            assert_eq!(usize::from(part), n);
            back.extend(shown);
        }
        assert_eq!(back, shown);
        let none: Vec<Cue> = marker_cues(&[]).collect();
        assert_eq!(none.len(), MARKER_PARTS);
        assert!(none.iter().all(|c| matches!(c, Cue::Markers { shown, .. } if shown.is_empty())));

        let row = vec![(ZONE_BASE | 5, None)];
        assert_eq!(Cue::Markers { part: 2, shown: row.clone() }.encode(), Err(CueError::BadPart(2)));
        assert_eq!(Cue::Markers { part: 0, shown: vec![row[0]; 9] }.encode(), Err(CueError::TooManyMarkers(9)));
        assert_eq!(Cue::decode(MARKERS, &[0x20], &[]), Err(CueError::BadPart(2)));
        assert_eq!(Cue::decode(MARKERS, &[0x09], &[]), Err(CueError::TooManyMarkers(9)));
        assert_eq!(Cue::decode(MARKERS, &[0x11, 5], &[]), Err(CueError::Truncated));
        assert_eq!(Cue::decode(MARKERS, &[0x10, 5], &[]), Err(CueError::TrailingBytes));
    }

    #[test]
    fn an_offer_cue_round_trips_and_the_fullest_fits_the_bound() {
        let strings = strings();
        let offer = crate::vm::PickOffer {
            slot: 1,
            title: 2,
            rows: vec![4, 3, 2, 1, 0, 2],
        };
        let cue = Cue::Pick(offer.clone());
        assert_eq!(cue.kind(), PICK);
        let bytes = cue.encode().unwrap();
        assert!(bytes.len() <= MAX_CUE_BYTES, "{} bytes", bytes.len());
        assert_eq!(Cue::decode(PICK, &bytes, &strings), Ok(cue));
        // An empty offer is a cue too: it takes the picker's offer away.
        let none = Cue::Pick(crate::vm::PickOffer {
            slot: 0,
            title: 0,
            rows: Vec::new(),
        });
        assert_eq!(Cue::decode(PICK, &none.encode().unwrap(), &strings), Ok(none));
    }

    #[test]
    fn the_codec_refuses_each_bad_offer() {
        let strings = strings();
        let offer = crate::vm::PickOffer {
            slot: 0,
            title: 2,
            rows: vec![0, 4],
        };
        let good = Cue::Pick(offer).encode().unwrap();
        // A picker past the two a script may offer, at encode and decode.
        let past = Cue::Pick(crate::vm::PickOffer {
            slot: crate::vm::MAX_PICKS as u8,
            title: 0,
            rows: vec![],
        });
        assert_eq!(past.encode(), Err(CueError::BadPicker(crate::vm::MAX_PICKS as u8)));
        assert_eq!(
            Cue::decode(PICK, &[crate::vm::MAX_PICKS as u8, 0, 0, 0], &strings),
            Err(CueError::BadPicker(crate::vm::MAX_PICKS as u8))
        );
        // A seventh row at encode, a count over the bound at decode.
        let seven = Cue::Pick(crate::vm::PickOffer {
            slot: 0,
            title: 0,
            rows: vec![0; crate::vm::MAX_PICK_ROWS + 1],
        });
        assert_eq!(seven.encode(), Err(CueError::TooManyRows(crate::vm::MAX_PICK_ROWS + 1)));
        let mut long = vec![0u8, 0, 0, (crate::vm::MAX_PICK_ROWS + 1) as u8];
        long.extend(std::iter::repeat_n(0u16.to_le_bytes(), crate::vm::MAX_PICK_ROWS + 1).flatten());
        assert_eq!(
            Cue::decode(PICK, &long, &strings),
            Err(CueError::TooManyRows(crate::vm::MAX_PICK_ROWS + 1))
        );
        // A title and a row outside the string table.
        let mut bad_title = good.clone();
        bad_title[1..3].copy_from_slice(&(strings.len() as u16).to_le_bytes());
        assert_eq!(
            Cue::decode(PICK, &bad_title, &strings),
            Err(CueError::BadText(strings.len() as u16))
        );
        let mut bad_row = good.clone();
        bad_row[4..6].copy_from_slice(&(strings.len() as u16).to_le_bytes());
        assert_eq!(
            Cue::decode(PICK, &bad_row, &strings),
            Err(CueError::BadEnum(strings.len() as u16))
        );
        // Cut short and a byte too many.
        assert_eq!(Cue::decode(PICK, &good[..good.len() - 1], &strings), Err(CueError::Truncated));
        let mut more = good.clone();
        more.push(0);
        assert_eq!(Cue::decode(PICK, &more, &strings), Err(CueError::TrailingBytes));
    }

    #[test]
    fn a_line_fills_its_holes_words() {
        let strings = strings();
        let name = |slot: u8| format!("player {slot}");
        let message = full();
        let template = &strings[usize::from(message.text)];
        assert_eq!(
            line(&strings, template, &message.values, &name),
            "Wave 3 in 1:35"
        );
        let message = Message {
            audience: EVERYONE,
            text: 1,
            values: vec![HoleValue::Player(Some(2)), HoleValue::Team(Some(1))],
        };
        assert_eq!(
            line(&strings, &strings[1], &message.values, &name),
            "player 2 scored for team 1"
        );
        let message = Message {
            audience: EVERYONE,
            text: 3,
            values: vec![HoleValue::Enum(4)],
        };
        assert_eq!(
            line(&strings, &strings[3], &message.values, &name),
            "attack"
        );
    }

    fn tags() -> Vec<crate::ir::TagDef> {
        use crate::ir::{TagDef, TagGroup};
        vec![
            TagDef::any("objects/x"),
            TagDef {
                path: "sound/stinger".into(),
                group: TagGroup::Sound,
            },
        ]
    }

    #[test]
    fn a_sound_cue_round_trips_and_names_only_a_sound_of_the_blob() {
        let cue = Cue::Sound(SoundCue {
            audience: player(1) | player(14),
            sound: 1,
        });
        let bytes = cue.encode().unwrap();
        assert_eq!(bytes.len(), SOUND_BYTES);
        assert_eq!(Cue::decode(cue.kind(), &bytes, &[]), Ok(cue.clone()));
        let Cue::Sound(sound) = cue else { unreachable!() };
        assert_eq!(sound.check(&tags()), Ok(()));
        // An index outside the table, and an entry of another group.
        assert_eq!(SoundCue { sound: 2, ..sound }.check(&tags()), Err(CueError::BadSound(2)));
        assert_eq!(SoundCue { sound: 0, ..sound }.check(&tags()), Err(CueError::BadSound(0)));
        // Short and long payloads.
        assert_eq!(Cue::decode(SOUND, &bytes[..3], &[]), Err(CueError::Truncated));
        let mut long = bytes.clone();
        long.push(0);
        assert_eq!(Cue::decode(SOUND, &long, &[]), Err(CueError::TrailingBytes));
    }

    #[test]
    fn a_placed_sound_cue_round_trips_and_names_only_a_sound_of_the_blob() {
        let sound = PlacedCue {
            sound: 1,
            at: [i32::MIN, -1, 0x7_8000],
        };
        let cue = Cue::Placed(sound);
        let bytes = cue.encode().unwrap();
        assert!(bytes.len() <= MAX_CUE_BYTES);
        assert_eq!(Cue::decode(cue.kind(), &bytes, &[]), Ok(cue));
        assert_eq!(sound.check(&tags()), Ok(()));
        assert_eq!(PlacedCue { sound: 0, ..sound }.check(&tags()), Err(CueError::BadSound(0)));
        assert_eq!(Cue::decode(PLACED, &bytes[..13], &[]), Err(CueError::Truncated));
        let mut long = bytes.clone();
        long.push(0);
        assert_eq!(Cue::decode(PLACED, &long, &[]), Err(CueError::TrailingBytes));
    }

    #[test]
    fn a_music_cue_round_trips_and_names_only_music_of_the_blob() {
        for music in [Some(2), None] {
            let cue = Cue::Music(music);
            assert_eq!(Cue::decode(cue.kind(), &cue.encode().unwrap(), &[]), Ok(cue));
        }
        assert_eq!(Cue::decode(MUSIC, &[1], &[]), Err(CueError::Truncated));
        assert_eq!(Cue::decode(MUSIC, &[1, 0, 0], &[]), Err(CueError::TrailingBytes));
        let mut tags = tags();
        tags.push(crate::ir::TagDef { path: "sound/fight".into(), group: crate::ir::TagGroup::Music });
        assert_eq!(check_music(2, &tags), Ok(()));
        // A sound is no music, and neither is an index outside the table.
        assert_eq!(check_music(1, &tags), Err(CueError::BadSound(1)));
        assert_eq!(check_music(3, &tags), Err(CueError::BadSound(3)));
    }

    #[test]
    fn a_clock_cue_round_trips_and_holds_the_hour_to_the_day() {
        for sun in [None, Some((0, 0)), Some((19 << 16, -(1 << 16)))] {
            let cue = Cue::Sun(sun);
            assert_eq!(Cue::decode(cue.kind(), &cue.encode().unwrap(), &[]), Ok(cue));
        }
        assert_eq!(Cue::Sun(Some((24 << 16, 0))).encode(), Err(CueError::BadSun));
        assert_eq!(Cue::decode(SUN, &[0xff; 8], &[]), Err(CueError::BadSun));
        assert_eq!(Cue::decode(SUN, &[0; 5], &[]), Err(CueError::Truncated));
        assert_eq!(Cue::decode(SUN, &[0; 9], &[]), Err(CueError::TrailingBytes));
    }

    #[test]
    fn a_title_names_only_a_text_of_the_blob_and_a_checkpoint_says_nothing_more() {
        let strings = strings();
        let last = strings.len() as u16 - 1;
        for cue in [Cue::Title(0), Cue::Title(last), Cue::Checkpoint] {
            assert_eq!(Cue::decode(cue.kind(), &cue.encode().unwrap(), &strings), Ok(cue));
        }
        assert_eq!(Cue::decode(TITLE, &(last + 1).to_le_bytes(), &strings), Err(CueError::BadText(last + 1)));
        assert_eq!(Cue::decode(TITLE, &[0], &strings), Err(CueError::Truncated));
        assert_eq!(Cue::decode(TITLE, &[0; 3], &strings), Err(CueError::TrailingBytes));
        assert_eq!(Cue::decode(CHECKPOINT, &[0], &strings), Err(CueError::TrailingBytes));
        assert_eq!(title_fault(&"x".repeat(TITLE_UNITS)), None);
        assert!(title_fault(&"x".repeat(TITLE_UNITS + 1)).unwrap().contains("62"));
        assert!(title_fault("a\nb").is_some() && title_fault(" ").is_some());
    }

    #[test]
    fn a_cinematic_cue_names_a_script_of_the_blob_or_ends_the_one_that_is_on() {
        let strings = vec!["Wave {n}".to_string(), "c01-intro_2".to_string()];
        for cue in [Cue::Cinematic(None), Cue::Cinematic(Some(1))] {
            assert_eq!(Cue::decode(cue.kind(), &cue.encode().unwrap(), &strings), Ok(cue));
        }
        assert_eq!(Cue::decode(CINEMATIC, &[], &[]), Ok(Cue::Cinematic(None)), "the end needs no blob");
        for n in [0u16, 2] {
            assert_eq!(Cue::decode(CINEMATIC, &n.to_le_bytes(), &strings), Err(CueError::BadText(n)));
        }
        assert_eq!(Cue::decode(CINEMATIC, &[1], &strings), Err(CueError::Truncated));
        assert_eq!(Cue::decode(CINEMATIC, &[1, 0, 0], &strings), Err(CueError::TrailingBytes));
    }

    #[test]
    fn a_cinematics_name_is_a_scripts_and_its_end_has_one_of_its_own() {
        for good in ["intro", "C01_Intro", "a", &"x".repeat(CINEMATIC_NAME)] {
            assert_eq!(cinematic_fault(good), None, "{good}");
        }
        for bad in ["", "1st", "_a", "two words", "caf\u{e9}", &"x".repeat(CINEMATIC_NAME + 1)] {
            assert!(cinematic_fault(bad).is_some(), "{bad}");
        }
        assert_eq!(cinematic_end("intro"), "intro_end");
        assert_eq!(cinematic_end(&"x".repeat(CINEMATIC_NAME)), format!("{}_end", "x".repeat(27)));
    }

    /// The codec on arbitrary bytes: decoding never panics, and what
    /// decodes encodes back to the bytes it came from. A fixed seed makes
    /// the run the same each time.
    #[test]
    fn the_codec_survives_arbitrary_bytes() {
        let strings = strings();
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..4000 {
            let len = (next() % (MAX_CUE_BYTES as u64 + 4)) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            let any = (next() % 256) as u8;
            for kind in
                [MESSAGE, START_CLIP, SOUND, PICK, PLACED, MUSIC, SUN, TITLE, CHECKPOINT, OBJECTIVE, CINEMATIC, any]
            {
                if let Ok(cue) = Cue::decode(kind, &bytes, &strings) {
                    assert_eq!(cue.kind(), kind);
                    assert_eq!(cue.encode().as_deref(), Ok(bytes.as_slice()));
                }
            }
        }
    }
}
