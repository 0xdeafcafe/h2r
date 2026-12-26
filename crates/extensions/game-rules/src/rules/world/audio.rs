//! `sound_to`, `sound_to_team` and `sound_to_all` (docs/formats/rules/rules-world-api.md,
//! "Audio"): a sound of the map, played in the ears of an audience.
//! `sound_at`: one played at a point of the world. `music`: a looping sound
//! every machine plays until another call.
//!
//! On the authority, [`publish`] turns each sound the VM made since the last
//! boundary into a sound cue for the show channel (`super::show`) and a
//! [`Call::Play`] that [`play`] makes for this machine's own players. A
//! `Viewer` plays the cue it receives the same way
//! (`super::show::present`). A sound is started at each audience player's
//! living unit by the game's own sound start at the unit's head marker
//! (`SOUND_START_AT_MARKER`, `0x1891d0`), the call a replicated dialogue line
//! and the agent's `audio.play` make.
//!
//! A placed sound is the same sound on every machine: [`publish_placed`]
//! turns it into a cue that holds the point, and [`play_placed`] starts it
//! there by the game's own start at a point (`SOUND_START_AT_POINT`,
//! `0x1895f0`), the one a breaking pane makes. No machine needs the
//! object the script named.
//!
//! The music is the VM's state (`::rules::vm::Vm::music`). The authority
//! compares it with what it last started at each boundary
//! ([`Call::Music`]) and sends it as a cue when it changes and on a repeat;
//! a `Viewer` compares the cue the same way (`super::show::present`). Both
//! change it by [`change_music`]: the game's own start and stop of a looping
//! sound, with no object, so it is heard everywhere alike.
//!
//! `say` has an AI unit speak a line of its own voice ([`speak`]) as a client
//! plays a replicated one, and sends it to the clients as such a line
//! (`crate::actor_net::dialogue::say`). A line is named as the loaded map's
//! dialogue banks (`udlg`) name it.
//!
//! A script names a sound by its tag path, and the running game holds no
//! tag paths. The loaded map's file does: its tag index names each `snd!`
//! and `lsnd` tag and gives its datum, the datum the game loaded the tag under.
//! [`activate`] reads the loaded map's file at each game start and installs
//! [`set_resolver`]'s lookup from it; a host with no lookup, or a map that
//! does not hold a sound the script plays, refuses the script ([`refusal`]),
//! by the sound's path.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::{Mutex, MutexGuard};

use ::rules::caps::id;
use ::rules::ir::{Ir, Op, TagGroup};
use ::rules::labels::ANNOUNCER;
use ::rules::show::{self as cue, Audience, Cue, PlacedCue, SoundCue, To};
use ::rules::vm::{Arg, Call as VmCall};
use agent::sim::calls::addr;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::{DatumHandle, GuestMemory, MemFault, points};

use super::super::runtime::Call;
use super::show;
use crate::firefight::runtime::read_players;

/// A host's lookup of a sound's or music's tag datum by its path.
pub type Resolver = Box<dyn Fn(TagGroup, &str) -> Option<u32> + Send + Sync>;

pub const GUEST_CALLS: &[u32] = &[
    addr::SOUND_START_AT_MARKER,
    PACK_DIRECTION,
    points::COLLISION_LOCATION.base,
    points::SOUND_START_AT_POINT.base,
    LOOP_START,
    LOOP_STOP,
    points::BIPED_DIALOGUE_LIP_SYNC.base,
];

/// Starts a looping sound: its tag, an object (none is -1) and a scale. The
/// game stops the same tag's sound first.
const LOOP_START: u32 = 0x0018_a430;
/// Stops the looping sound of the tag in EDI.
const LOOP_STOP: u32 = 0x0018_a4d0;

/// Packs a direction vector (EAX its address) into the word a sound's
/// record holds.
const PACK_DIRECTION: u32 = 0x0018_8dd0;
/// Pointers to the direction and the velocity the game gives a sound that
/// has none of its own, as a breaking pane's start reads them.
const NO_DIRECTION: u32 = 0x0046_87a8;
const NO_VELOCITY: u32 = 0x0046_87a4;

static RESOLVER: Mutex<Option<Resolver>> = Mutex::new(None);

fn resolver() -> MutexGuard<'static, Option<Resolver>> {
    RESOLVER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Gives the host its lookup of a sound tag by path, or takes it away.
pub fn set_resolver(lookup: Option<Resolver>) {
    *resolver() = lookup;
}

fn resolve(group: TagGroup, path: &str) -> anyhow::Result<u32> {
    resolver()
        .as_ref()
        .and_then(|lookup| lookup(group, path))
        .ok_or_else(|| anyhow::anyhow!("no sound tag {path} found on this machine"))
}

/// The sounds and music `map` names: each `snd!` and `lsnd` tag's path (with
/// `/`, as the start gate's census spells it) and its datum.
pub fn sounds_of<R: Read + Seek>(map: &map::Map<R>) -> HashMap<(TagGroup, String), u32> {
    map.tags()
        .iter()
        .filter_map(|t| {
            let group = match &t.group.0 {
                b"snd!" => TagGroup::Sound,
                b"lsnd" => TagGroup::Music,
                _ => return None,
            };
            let name = t.name.as_deref().filter(|n| !n.is_empty())?;
            Some(((group, name.replace('\\', "/")), t.id.0))
        })
        .collect()
}

/// The dialogue lines `map` names: each name in a voice bank (`udlg`) with
/// its string id, which the loaded bank's row holds too. A bank whose data is
/// in another map's file adds none.
pub fn lines_of<R: Read + Seek>(map: &mut map::Map<R>) -> HashMap<String, u32> {
    let banks: Vec<_> = map.tags().iter().filter(|t| &t.group.0 == b"udlg").map(|t| t.id).collect();
    let mut lines = HashMap::new();
    for bank in banks {
        for id in line_ids(map, bank).unwrap_or_default() {
            if let Some(Some(name)) = map.strings().get((id & 0xff_ffff) as usize).filter(|_| id != 0) {
                lines.insert(name.clone(), id);
            }
        }
    }
    lines
}

/// The string id of each row of the voice bank `bank`.
fn line_ids<R: Read + Seek>(map: &mut map::Map<R>, bank: map::TagId) -> Option<Vec<u32>> {
    const ROWS: usize = 0xc;
    const ROW: usize = 0x10;
    let word = |bytes: &[u8], at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let head = map.read_tag_bytes(bank).ok()?;
    let size = word(&head, ROWS)?.checked_mul(ROW as u32)?;
    let at = map.file_offset(word(&head, ROWS + 4)?, size).ok()?;
    let rows = map.read_file_range(at, u64::from(size)).ok()?;
    rows.chunks_exact(ROW).map(|row| word(row, 4)).collect()
}

/// The loaded map's dialogue lines by name ([`lines_of`]); none before a map
/// is read.
static LINES: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

fn lines() -> MutexGuard<'static, Option<HashMap<String, u32>>> {
    LINES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Installs the lookup of the sounds and lines in `source`, a map file; none
/// (a map that cannot be read) takes the lookup away, so a script that plays
/// a sound is refused by its path.
pub fn install_map(source: Option<vfs::FileSource>) {
    let mut map = source.and_then(crate::map_override::open_source);
    let table = map.as_ref().map(sounds_of);
    *lines() = map.as_mut().map(lines_of);
    set_resolver(table.map(|t| {
        Box::new(move |group: TagGroup, path: &str| t.get(&(group, path.to_string())).copied()) as Resolver
    }));
}

/// The loaded map's name and the VFS path of its active slot, read from
/// guest memory.
pub fn loaded(guest: &runtime::Guest) -> Option<(String, Option<String>)> {
    let name = crate::telemetry::loaded_map_name(guest).ok().filter(|n| !n.is_empty())?;
    Some((name, crate::map_slots::active_file(guest)))
}

/// A game started: the lookup is of the loaded map's file ([`loaded`]), read
/// through the VFS. Call it with no lock on the guest's memory held.
pub fn activate(vfs: &Mutex<vfs::Vfs>, loaded: Option<(String, Option<String>)>) {
    let source = loaded.and_then(|(name, slot)| {
        let mut v = vfs.lock().unwrap_or_else(|e| e.into_inner());
        crate::map_override::map_source(&mut v, &name, slot.as_deref())
    });
    install_map(source);
}

/// Why this host cannot run `ir`, by the sound's path: the script plays a
/// sound or music and the host has no lookup of sound tags, or the loaded
/// map holds no such tag at a path the script names.
pub fn refusal(ir: &Ir) -> Option<String> {
    // An announcer line is one of ours: the clip is named, or refused by name.
    if let Some(t) = ir.tags.iter().find(|t| {
        t.group == TagGroup::Sound
            && t.path.starts_with(ANNOUNCER)
            && !is_line(&t.path)
    }) {
        return Some(format!(
            "the script plays the announcer line {}, which is not one of ours \
             (content/announcer/, docs/formats/rules/rules-world-api.md, \"Audio\")",
            t.path
        ));
    }
    if let Some(why) = line_refusal(ir) {
        return Some(why);
    }
    let plays = ir.handlers.iter().flat_map(|h| &h.code).any(|op| {
        matches!(op, Op::Call { entry, .. }
            if matches!(*entry, id::SOUND_TO | id::SOUND_TO_TEAM | id::SOUND_TO_ALL | id::SOUND_AT | id::MUSIC))
    });
    if !plays {
        return None;
    }
    let mut heard = ir.tags.iter().filter(|t| match t.group {
        TagGroup::Sound => !t.path.starts_with(ANNOUNCER),
        TagGroup::Music => true,
        TagGroup::Any | TagGroup::Weapon => false,
    });
    let held = resolver();
    let Some(lookup) = held.as_ref() else {
        let sound = heard.next()?;
        return Some(format!(
            "the script plays the sound {}, and this host has not read the loaded map's sound tags \
             (docs/formats/rules/rules-world-api.md, \"Audio\")",
            sound.path
        ));
    };
    let missing = heard.find(|t| lookup(t.group, &t.path).is_none())?;
    let kind = if missing.group == TagGroup::Music { "looping sound" } else { "sound" };
    Some(format!(
        "the script plays the {kind} {}, which the loaded map does not hold",
        missing.path
    ))
}

/// Why this host cannot run `ir`, by the line's name: the script says a line
/// no voice of the loaded map has.
fn line_refusal(ir: &Ir) -> Option<String> {
    let said = ::rules::voice::said(ir);
    let first = said.first()?;
    let held = lines();
    let Some(known) = held.as_ref() else {
        return Some(format!(
            "the script says the line {first}, and this host has not read the loaded map's dialogue \
             (docs/formats/rules/rules-world-api.md, \"Audio\")"
        ));
    };
    let missing = said.iter().find(|line| !known.contains_key(**line))?;
    Some(format!("the script says the line {missing}, which no voice of the loaded map has"))
}

/// The sound of a `sound_to*` call and who it is for. A call through
/// `none` plays nothing.
pub fn outgoing(call: &VmCall) -> Option<(To, String)> {
    let Some(Arg::Tag(Some(path))) = call.args.first() else {
        return None;
    };
    let to = match (call.entry.id, call.args.get(1)) {
        (id::SOUND_TO, Some(Arg::Player(Some(p)))) => To::Player(*p),
        (id::SOUND_TO_TEAM, Some(Arg::Team(Some(t)))) => To::Team(*t),
        (id::SOUND_TO_ALL, _) => To::Everyone,
        _ => return None,
    };
    Some((to, path.clone()))
}

/// The cues and local plays of `sounds`, with `audience` resolving each
/// `to`. A sound with an empty audience, or one the blob's tag table does
/// not hold as a sound, is nothing.
pub fn plan(ir: &Ir, sounds: &[(To, String)], audience: impl Fn(&To) -> Audience) -> (Vec<Cue>, Vec<Call>) {
    let mut cues = Vec::new();
    let mut plays = Vec::new();
    for (to, path) in sounds {
        let audience = audience(to);
        let tag = ir
            .tags
            .iter()
            .position(|t| t.group == TagGroup::Sound && t.path == *path)
            .and_then(|i| u16::try_from(i).ok());
        let Some(sound) = tag.filter(|_| audience != 0) else {
            continue;
        };
        cues.push(Cue::Sound(SoundCue { audience, sound }));
        plays.push(Call::Play {
            audience,
            path: path.clone(),
        });
    }
    (cues, plays)
}

/// The sounds the VM made since the last boundary, at `tick`, on the
/// authority: each queued for the channel, and the plays this machine makes
/// for its own players.
pub fn publish(m: &dyn GuestMemory, ir: &Ir, tick: u32, sounds: Vec<(To, String)>) -> Vec<Call> {
    if sounds.is_empty() {
        return Vec::new();
    }
    let (cues, plays) = plan(ir, &sounds, |to| show::audience(m, to));
    for c in cues {
        show::push(tick, c);
    }
    plays
}

/// The placed sounds the VM made since the last boundary, at `tick`, on the
/// authority: each queued for the channel, and played on this machine. One
/// the blob's tag table does not hold as a sound is nothing.
pub fn publish_placed(ir: &Ir, tick: u32, placed: Vec<([i32; 3], String)>) -> Vec<Call> {
    let (cues, plays) = plan_placed(ir, placed);
    for c in cues {
        show::push(tick, c);
    }
    plays
}

fn plan_placed(ir: &Ir, placed: Vec<([i32; 3], String)>) -> (Vec<Cue>, Vec<Call>) {
    let mut cues = Vec::new();
    let mut plays = Vec::new();
    for (at, path) in placed {
        let tag = ir.tags.iter().position(|t| t.group == TagGroup::Sound && t.path == path);
        let Some(sound) = tag.and_then(|i| u16::try_from(i).ok()) else {
            continue;
        };
        cues.push(Cue::Placed(PlacedCue { sound, at }));
        plays.push(Call::PlayAt { at, path });
    }
    (cues, plays)
}

/// Starts the sound `path` at a point of the world, in 16.16 units. The
/// game starts none for a place nobody on this machine can hear, which is no
/// error.
pub async fn play_placed(cx: &Cx, at: [i32; 3], path: &str) -> anyhow::Result<()> {
    // The point, its packed direction, a velocity and the point's place in
    // the structure BSP (a leaf, then a cluster and BSP), below the tick's
    // frame and above every callee's.
    const RECORD: u32 = 0x24;
    const DIRECTION: u32 = 0x0c;
    const LOCATION: u32 = 0x1c;
    let sound = resolve(TagGroup::Sound, path)?;
    let record = cx
        .entry()
        .esp
        .checked_sub(RECORD)
        .ok_or_else(|| anyhow::anyhow!("no stack space for a placed sound"))?;
    let (direction, velocity) = cx
        .read(|m| {
            let still = m.u32(NO_VELOCITY)?;
            let velocity = [m.u32(still)?, m.u32(still + 4)?, m.u32(still + 8)?];
            Ok::<_, MemFault>((m.u32(NO_DIRECTION)?, velocity))
        })
        .map_err(guest)?;
    let packed = cx
        .call(GuestCall::new(PACK_DIRECTION).eax(direction).reserve(RECORD))
        .await
        .map_err(guest)?
        .eax;
    cx.write(|m| {
        for (k, v) in at.into_iter().enumerate() {
            m.set_f32(record + 4 * k as u32, super::objects::from_fixed(v))?;
        }
        m.set_u32(record + DIRECTION, packed)?;
        for (k, v) in velocity.into_iter().enumerate() {
            m.set_u32(record + DIRECTION + 4 + 4 * k as u32, v)?;
        }
        Ok::<_, MemFault>(())
    })
    .map_err(guest)?;
    cx.call(
        GuestCall::new(points::COLLISION_LOCATION.base)
            .edx(record)
            .esi(record + LOCATION)
            .reserve(RECORD),
    )
    .await
    .map_err(guest)?;
    cx.call(
        GuestCall::new(points::SOUND_START_AT_POINT.base)
            .edx(record)
            .xmm0(u128::from(1.0f32.to_bits()))
            .args([sound])
            .reserve(RECORD),
    )
    .await
    .map_err(guest)?;
    Ok(())
}

/// Has the AI unit `unit` speak `line`, a line of its own voice, here and on
/// every client.
pub async fn speak(cx: &Cx, unit: u32, line: &str) -> anyhow::Result<()> {
    use crate::actor_net::client::guest as voice;
    let name = lines().as_ref().and_then(|l| l.get(line).copied());
    let name = name.ok_or_else(|| anyhow::anyhow!("no voice of the loaded map has the line {line}"))?;
    let speaker = cx
        .read(|m| match DatumHandle::from_raw(unit) {
            Some(unit) => voice::speaker(m, unit),
            None => Ok(None),
        })
        .map_err(guest)?
        .ok_or_else(|| anyhow::anyhow!("object {unit:#010x} is no AI unit in the game"))?;
    let found = cx
        .read(|m| {
            let Some(row) = voice::line_row(m, speaker, name)? else {
                return Ok(None);
            };
            Ok::<_, MemFault>(voice::line_sound(m, speaker, row)?.map(|sound| (row, sound)))
        })
        .map_err(guest)?;
    let (row, sound) = found.ok_or_else(|| anyhow::anyhow!("the unit's voice has no line {line}"))?;
    cx.read(|m| crate::actor_net::dialogue::say(m, unit, row));
    voice::play_line(cx, speaker, sound).await.map_err(guest)
}

/// Changes the music this machine plays: stops the looping sound `from` and
/// starts `to`, each by its tag path. A start is heard from its beginning.
pub async fn change_music(cx: &Cx, from: Option<&str>, to: Option<&str>) -> anyhow::Result<()> {
    if let Some(path) = from {
        let tag = resolve(TagGroup::Music, path)?;
        cx.call(GuestCall::new(LOOP_STOP).edi(tag)).await.map_err(guest)?;
    }
    if let Some(path) = to {
        let tag = resolve(TagGroup::Music, path)?;
        cx.call(GuestCall::new(LOOP_START).args([tag, u32::MAX, 1.0f32.to_bits()]))
            .await
            .map_err(guest)?;
    }
    Ok(())
}

/// The living units of this machine's own players in `audience`.
fn units(m: &dyn GuestMemory, audience: Audience) -> Vec<u32> {
    let local = show::local_slots(m);
    read_players(m)
        .unwrap_or_default()
        .into_iter()
        .filter(|(p, _)| p.alive && local.contains(&p.slot) && audience & cue::player(p.slot) != 0)
        .filter_map(|(_, unit)| unit)
        .collect()
}

/// Starts the sound tag `sound` at `unit`'s head marker. One stack argument
/// points to the four parameter words just above it, as the dialogue line's
/// start passes them.
async fn start(cx: &Cx, unit: u32, sound: u32) -> anyhow::Result<()> {
    let parameters = cx.entry().esp.wrapping_sub(16);
    let instance = cx
        .call(
            GuestCall::new(addr::SOUND_START_AT_MARKER)
                .esi(unit)
                .eax(addr::HEAD_MARKER)
                .args([parameters, u32::MAX, sound, 1.0f32.to_bits(), 0]),
        )
        .await
        .map_err(guest)?
        .eax;
    anyhow::ensure!(
        instance != u32::MAX,
        "the game started no sound from tag {sound:#010x} (a tag with no permutation, or a full sound table)"
    );
    Ok(())
}

/// Plays the sound `path` to this machine's own players in `audience`, each
/// at its living unit. A player with no living unit hears nothing.
pub async fn play(cx: &Cx, audience: Audience, path: &str) -> anyhow::Result<()> {
    if path.starts_with(ANNOUNCER) {
        return say(cx.read(|m| show::local_slots(m)), audience, path);
    }
    let units = cx.read(|m| units(m, audience));
    play_at(cx, &units, path).await
}

/// The announcer line `path` (`announcer/<clip>`): the clip joins the
/// announcer's queue when one of this machine's own players is in
/// `audience`, dead or alive. An unknown clip is an error naming it.
fn say(local: impl IntoIterator<Item = u8>, audience: Audience, path: &str) -> anyhow::Result<()> {
    let id = path.strip_prefix(ANNOUNCER).filter(|id| is_line(path) && !id.is_empty());
    let id = id.ok_or_else(|| anyhow::anyhow!("no announcer line {path}"))?;
    if local.into_iter().any(|s| audience & cue::player(s) != 0) {
        crate::medal_announcer::announce_id(id);
    }
    Ok(())
}

/// Whether `path` (`announcer/<clip>`) names a clip of ours.
fn is_line(path: &str) -> bool {
    path.strip_prefix(ANNOUNCER)
        .is_some_and(|id| crate::medal_announcer::clip_bytes(id).is_some())
}

/// Starts the sound `path` at each of `units`; the first failure is the
/// answer, after every unit has been tried.
async fn play_at(cx: &Cx, units: &[u32], path: &str) -> anyhow::Result<()> {
    let sound = resolve(TagGroup::Sound, path)?;
    let mut failed = None;
    for &unit in units {
        if let Err(e) = start(cx, unit, sound).await {
            failed.get_or_insert(e);
        }
    }
    failed.map_or(Ok(()), Err)
}

fn guest(e: impl Into<EntryError>) -> anyhow::Error {
    anyhow::anyhow!("{}", e.into())
}

/// The lookup is process-wide: a test that sets it holds this for its run.
#[cfg(test)]
pub static SERIAL: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use ::rules::caps;
    use map::build::{Block, TagPayload, TagSet};
    use map::FourCC;

    fn serial() -> MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An invented map: a scenario, a globals tag, one sound and one
    /// looping sound.
    fn invented_map() -> (Vec<u8>, u32) {
        let (matg, scnr, snd) = (FourCC(*b"matg"), FourCC(*b"scnr"), FourCC(*b"snd!"));
        let (lsnd, udlg) = (FourCC(*b"lsnd"), FourCC(*b"udlg"));
        let mut set = TagSet::new(map::CacheType::Multiplayer, "invented", "test");
        for g in [matg, scnr, snd, lsnd, udlg] {
            set.add_group(g, None, None);
        }
        set.globals = set.add_tag(matg, "globals", TagPayload::Built(Block::zeroed(0x284))).unwrap();
        set.scenario = set
            .add_tag(scnr, "levels\\test\\example", TagPayload::Built(Block::zeroed(0x3e0)))
            .unwrap();
        let stinger = set
            .add_tag(snd, "sound\\stinger", TagPayload::Built(Block::zeroed(0x14)))
            .unwrap();
        set.add_tag(lsnd, "sound\\theme", TagPayload::Built(Block::zeroed(0x2c))).unwrap();
        // A voice of two lines.
        let mut rows = Block::zeroed(0x20);
        rows.string_id(0x4, "pain_mjr").string_id(0x14, "seefoe");
        let mut voice = Block::zeroed(0x18);
        voice.block(0xc, 2, rows);
        set.add_tag(udlg, "sound\\elite", TagPayload::Built(voice)).unwrap();
        (set.build().unwrap().0, stinger.0)
    }

    fn install_invented() -> u32 {
        let (bytes, datum) = invented_map();
        install_map(Some(vfs::FileSource::Memory(bytes.into())));
        datum
    }

    const STINGER: &str = "sound/stinger";
    const THEME: &str = "sound/theme";

    fn ir() -> Ir {
        ::rules::compile(&format!(
            "rules \"A\" 1\ntype slayer\nrequires audio.play\n\
             on kill(victim, killer) {{ sound_to_all(\"{STINGER}\") }}\n"
        ))
        .unwrap()
    }

    fn call(entry: u16, args: Vec<Arg>) -> VmCall {
        VmCall {
            entry: caps::entry(entry, caps::API_VERSION).unwrap(),
            args,
        }
    }

    fn tag() -> Arg {
        Arg::Tag(Some(STINGER.into()))
    }

    #[test]
    fn a_sound_call_keeps_its_audience_and_path() {
        assert_eq!(
            outgoing(&call(id::SOUND_TO, vec![tag(), Arg::Player(Some(3))])),
            Some((To::Player(3), STINGER.into()))
        );
        assert_eq!(
            outgoing(&call(id::SOUND_TO_TEAM, vec![tag(), Arg::Team(Some(1))])),
            Some((To::Team(1), STINGER.into()))
        );
        assert_eq!(
            outgoing(&call(id::SOUND_TO_ALL, vec![tag()])),
            Some((To::Everyone, STINGER.into()))
        );
        // A call through none plays nothing.
        assert_eq!(outgoing(&call(id::SOUND_TO, vec![tag(), Arg::Player(None)])), None);
        assert_eq!(outgoing(&call(id::SOUND_TO_TEAM, vec![tag(), Arg::Team(None)])), None);
        assert_eq!(outgoing(&call(id::SOUND_TO_ALL, vec![Arg::Tag(None)])), None);
    }

    #[test]
    fn a_plan_reaches_only_its_audience_and_names_only_the_blobs_sounds() {
        let ir = ir();
        let at = ir.tags.iter().position(|t| t.path == STINGER).unwrap() as u16;
        let roster = |to: &To| match to {
            To::Player(p) => cue::player(*p),
            To::Team(1) => cue::player(1) | cue::player(3),
            To::Team(_) => 0,
            To::Everyone => cue::EVERYONE,
        };
        let sounds = vec![
            (To::Player(2), STINGER.to_string()),
            (To::Team(1), STINGER.to_string()),
            // Nobody on the team: nothing.
            (To::Team(5), STINGER.to_string()),
            // A path the blob does not hold as a sound: nothing.
            (To::Everyone, "sound/other".to_string()),
        ];
        let (cues, plays) = plan(&ir, &sounds, roster);
        assert_eq!(
            cues,
            [
                Cue::Sound(SoundCue { audience: cue::player(2), sound: at }),
                Cue::Sound(SoundCue { audience: cue::player(1) | cue::player(3), sound: at }),
            ]
        );
        assert_eq!(
            plays,
            [
                Call::Play { audience: cue::player(2), path: STINGER.into() },
                Call::Play { audience: cue::player(1) | cue::player(3), path: STINGER.into() },
            ]
        );
        // Each cue is one the wire carries and a viewer's check accepts.
        for c in &cues {
            let bytes = c.encode().unwrap();
            let Cue::Sound(back) = Cue::decode(c.kind(), &bytes, &ir.strings).unwrap() else {
                panic!("a sound cue")
            };
            assert_eq!(back.check(&ir.tags), Ok(()));
        }
    }

    #[test]
    fn a_host_with_no_sound_lookup_refuses_a_script_that_plays_one_by_its_path() {
        let _g = serial();
        set_resolver(None);
        let ir = ir();
        let why = refusal(&ir).unwrap();
        assert!(why.contains(STINGER), "{why}");
        // A script that plays no sound is no concern of the lookup.
        let quiet = ::rules::compile("rules \"Q\" 1\ntype slayer\nglobal var n: int = 0\non tick { n = n + 1 }\n");
        assert_eq!(refusal(&quiet.unwrap()), None);
    }

    #[test]
    fn a_sound_the_loaded_map_names_resolves_to_its_datum_and_runs() {
        let _g = serial();
        let datum = install_invented();
        assert_eq!(resolve(TagGroup::Sound, STINGER).unwrap(), datum);
        assert_eq!(datum & 0xffff, 2, "the third tag's slot");
        assert_eq!(refusal(&ir()), None);
        // The map's other tags are no sounds.
        assert!(resolve(TagGroup::Sound, "globals").is_err());
        assert!(resolve(TagGroup::Sound, THEME).is_err());
        assert_eq!(resolve(TagGroup::Music, THEME).unwrap() & 0xffff, 3, "the fourth tag's slot");
        set_resolver(None);
    }

    #[test]
    fn a_sound_the_loaded_map_lacks_is_refused_by_its_path() {
        let _g = serial();
        install_invented();
        let other = ::rules::compile(
            "rules \"A\" 1\ntype slayer\nrequires audio.play\n\
             on kill(victim, killer) { sound_to_all(\"sound/missing\") }\n",
        )
        .unwrap();
        let why = refusal(&other).unwrap();
        assert!(why.contains("sound/missing"), "{why}");
        // Music is a looping sound: a sound's path is none.
        let music = |path: &str| {
            ::rules::compile(&format!(
                "rules \"A\" 1\ntype slayer\nrequires audio.play\non init {{ music(\"{path}\") }}\n"
            ))
            .unwrap()
        };
        assert_eq!(refusal(&music(THEME)), None);
        let why = refusal(&music(STINGER)).unwrap();
        assert!(why.contains(STINGER), "{why}");
        // A map the host cannot read takes the lookup away.
        install_map(Some(vfs::FileSource::Memory(vec![0u8; 16].into())));
        let why = refusal(&ir()).unwrap();
        assert!(why.contains(STINGER), "{why}");
        set_resolver(None);
    }

    #[test]
    fn a_played_sound_starts_at_each_unit_by_the_maps_datum() {
        use guest_layout::entry::{self, EntryFuture, Regs, Step};
        let _g = serial();
        let datum = install_invented();
        let cx = Cx::new(std::sync::Mutex::new(guest_layout::testing::FakeGuest::new()), Regs::default());
        let units = [0x8001_0003u32, 0x8002_0004];
        let mut f: EntryFuture = {
            let cx = cx.clone();
            Box::pin(async move {
                play_at(&cx, &units, STINGER).await.map_err(|e| EntryError::IsolatedCall(e.to_string()))?;
                Ok(entry::Ret::new(0, 0))
            })
        };
        for unit in units {
            let Step::Call(call) = entry::poll(&mut f, &cx) else {
                panic!("a sound start")
            };
            assert_eq!(call.target, addr::SOUND_START_AT_MARKER);
            assert_eq!(call.esi, Some(unit));
            assert_eq!(call.args[2], datum);
            entry::resume(&cx, Regs { eax: 7, ..Regs::default() });
        }
        assert!(matches!(entry::poll(&mut f, &cx), Step::Done(Ok(_))));
        // A path the map lacks starts nothing and says so.
        let mut f: EntryFuture = {
            let cx = cx.clone();
            Box::pin(async move {
                let e = play_at(&cx, &units, "sound/missing").await.unwrap_err();
                assert!(e.to_string().contains("sound/missing"), "{e}");
                Ok(entry::Ret::new(0, 0))
            })
        };
        assert!(matches!(entry::poll(&mut f, &cx), Step::Done(Ok(_))));
        set_resolver(None);
    }

    /// A placed sound: one record holds the point, the still direction and
    /// velocity and the point's place in the BSP, and the start takes it.
    #[test]
    fn a_placed_sound_starts_at_its_point_by_the_maps_datum() {
        use guest_layout::entry::{EntryFuture, Regs, Ret, testing};
        let _g = serial();
        let datum = install_invented();
        const SP: u32 = 0x3400_0100;
        const VECTORS: u32 = 0x3500_0000;
        let record = SP - 0x24;
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(SP - 0x100, 0x100);
        m.map(VECTORS, 0x20);
        m.put_u32(NO_DIRECTION, VECTORS + 0x10).put_u32(NO_VELOCITY, VECTORS);
        let entry = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                play_placed(&cx, [0x1_8000, -0x2_0000, 0], STINGER)
                    .await
                    .map_err(|e| EntryError::IsolatedCall(e.to_string()))?;
                Ok(Ret::new(0, 0))
            })
        };
        let mut started = [0u32; 9];
        let run = testing::run(&entry, m, Regs { esp: SP, ..Regs::default() }, |c, m| {
            if c.target == PACK_DIRECTION {
                return Regs { eax: 0x7f7f_7f7f, ..Regs::default() };
            }
            if c.target == points::COLLISION_LOCATION.base {
                m.set_u32(record + 0x1c, 7).unwrap();
                m.set_u32(record + 0x20, 3).unwrap();
            } else {
                for (k, word) in started.iter_mut().enumerate() {
                    *word = m.u32(record + 4 * k as u32).unwrap();
                }
            }
            // The game answers none: nobody here is near enough.
            Regs { eax: u32::MAX, ..Regs::default() }
        });
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(
            run.calls,
            [
                GuestCall::new(PACK_DIRECTION).eax(VECTORS + 0x10).reserve(0x24),
                GuestCall::new(points::COLLISION_LOCATION.base).edx(record).esi(record + 0x1c).reserve(0x24),
                GuestCall::new(points::SOUND_START_AT_POINT.base)
                    .edx(record)
                    .xmm0(u128::from(1.0f32.to_bits()))
                    .args([datum])
                    .reserve(0x24),
            ]
        );
        assert_eq!(
            started,
            [1.5f32.to_bits(), (-2.0f32).to_bits(), 0, 0x7f7f_7f7f, 0, 0, 0, 7, 3]
        );
        set_resolver(None);
    }

    /// A line is one the loaded map's voices name; another is refused at the
    /// start by its name, and so is any line on a map the host cannot read.
    #[test]
    fn a_said_line_is_one_a_voice_of_the_loaded_map_has() {
        let _g = serial();
        install_invented();
        let says = |line: &str| {
            ::rules::compile(&format!(
                "rules \"A\" 1\ntype slayer\nrequires audio.play\nlabel elite: object\n\
                 on spawn(p) {{ say(elite, \"{line}\") }}\n"
            ))
            .unwrap()
        };
        assert_eq!(refusal(&says("seefoe")), None);
        assert_eq!(refusal(&says("pain_mjr")), None);
        let why = refusal(&says("see_foe")).unwrap();
        assert!(why.contains("see_foe"), "{why}");
        install_map(None);
        let why = refusal(&says("seefoe")).unwrap();
        assert!(why.contains("seefoe") && why.contains("has not read"), "{why}");
    }

    /// A change of music stops the last looping sound and starts the next by
    /// the map's datum, with no object.
    #[test]
    fn a_change_of_music_stops_the_last_and_starts_the_next() {
        use guest_layout::entry::{EntryFuture, Regs, Ret, testing};
        let _g = serial();
        install_invented();
        let theme = resolve(TagGroup::Music, THEME).unwrap();
        let entry = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                for (from, to) in [(None, Some(THEME)), (Some(THEME), None)] {
                    change_music(&cx, from, to)
                        .await
                        .map_err(|e| EntryError::IsolatedCall(e.to_string()))?;
                }
                assert!(change_music(&cx, None, Some("sound/missing")).await.is_err());
                Ok(Ret::new(0, 0))
            })
        };
        let m = guest_layout::testing::FakeGuest::new();
        let run = testing::run(&entry, m, Regs::default(), |_, _| Regs::default());
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(
            run.calls,
            [
                GuestCall::new(LOOP_START).args([theme, u32::MAX, 1.0f32.to_bits()]),
                GuestCall::new(LOOP_STOP).edi(theme),
            ]
        );
        set_resolver(None);
    }

    /// Each placed sound is played here and sent as a cue every machine
    /// plays; one the blob does not name as a sound is nothing.
    #[test]
    fn a_placed_sound_is_played_here_and_sent_to_every_machine() {
        let ir = ir();
        let at = [0x1_0000, 0, -0x8000];
        let (cues, plays) = plan_placed(&ir, vec![(at, STINGER.into()), (at, "sound/other".into())]);
        assert_eq!(plays, [Call::PlayAt { at, path: STINGER.into() }]);
        let sound = ir.tags.iter().position(|t| t.path == STINGER).unwrap() as u16;
        assert_eq!(cues, [Cue::Placed(PlacedCue { sound, at })]);
    }

    /// A script plays an announcer line by `announcer/<clip>`: one of ours
    /// needs no sound tag of the map, an unknown one is refused by name,
    /// and the start gate's census is not asked about it.
    #[test]
    fn an_announcer_line_is_ours_and_an_unknown_one_is_refused_by_name() {
        let _g = serial();
        set_resolver(None);
        let src = |line: &str| {
            ::rules::compile(&format!(
                "rules \"A\" 1\ntype slayer\nrequires audio.play\n\
                 on kill(victim, killer) {{ sound_to_all(\"{line}\") }}\n"
            ))
            .unwrap()
        };
        assert_eq!(refusal(&src("announcer/attack")), None);
        let why = refusal(&src("announcer/no-such-line")).unwrap();
        assert!(why.contains("announcer/no-such-line"), "{why}");
        let census = ::rules::labels::Census {
            sounds: Some(Default::default()),
            ..Default::default()
        };
        assert!(::rules::labels::check(&src("announcer/attack"), &census, &[0, 1]).is_empty());
        assert!(!::rules::labels::check(&src("sound/stinger"), &census, &[0, 1]).is_empty());
    }

    /// The line joins the announcer's queue for a machine whose own player
    /// is in the audience, and for no other; an unknown clip is an error.
    #[test]
    fn an_announcer_line_queues_for_the_audience_only() {
        let _g = serial();
        crate::medal_announcer::take_waiting();
        let team = cue::player(0) | cue::player(2);
        say([0u8], team, "announcer/attack").unwrap();
        say([1u8], team, "announcer/attack").unwrap();
        say([2u8, 3], team, "announcer/defend").unwrap();
        assert_eq!(crate::medal_announcer::take_waiting(), ["attack", "defend"]);
        let e = say([0u8], team, "announcer/nope").unwrap_err();
        assert!(e.to_string().contains("announcer/nope"), "{e}");
        assert!(crate::medal_announcer::take_waiting().is_empty());
    }
}
