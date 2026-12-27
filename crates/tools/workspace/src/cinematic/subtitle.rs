//! Shows a line's words while the map's own scripts play it: the `subtitle`
//! of a sound's sidecar (docs/apps/studio/voice-cloning.md, "Words on the
//! screen").
//!
//! The game shows a subtitle when a script says so,
//! `(cinematic_subtitle NAME SECONDS)`, and looks the name up in the
//! scenario's list of subtitles. Retail names each after the last part of
//! its sound's path and shows it where the sound is played, which is what
//! this does for a line that has none. A line whose words are shown already
//! has them changed, and timed to the sound as it is now.
use hs::{Datum, Expression};
use map::build::{Block, FixupKind};
use map::{FourCC, TagId};
use tags::repo::TagKey;
use tags::sound::SoundHeader;

use super::install::{
    Place, SUBTITLE_LIST, SUBTITLE_WORDS, Scripts, Table, place, string_names, words,
};
use crate::build::Cx;

const SND: FourCC = FourCC(*b"snd!");

/// The scenario's mission dialogue, and in one of those its lines, each a
/// name and the sounds it may be, one of which is picked.
const MISSION_DIALOGUE: Place = place(0x3b0, 8);
const LINES: Place = place(0, 0x10);
const VARIANTS: usize = 4;

/// The calls that play a sound by its path, the first thing they are given.
const PLAY_SOUND: &str = "sound_impulse_start";
/// The calls that play a line of the mission's dialogue by its name, the last
/// thing they are given.
const PLAY_LINE: [&str; 4] = [
    "ai_play_line",
    "ai_play_line_at_player",
    "ai_play_line_on_object",
    "cs_play_line",
];

/// The map's scripts with the subtitle in them, not written yet.
struct Planned {
    root: Block,
    scripts: Scripts,
    after: hs::Scenario,
    /// A line that may be this sound or another, so it shows no words.
    shared: Option<String>,
}

/// Shows `text` while the map's scripts play the sound at `tag`, which is in
/// the map. What stands in the way is a note of the build, and the map is as
/// it was: the line is heard either way.
pub(crate) fn show(cx: &mut Cx<'_>, tag: &str, text: &str) -> Result<(), String> {
    let key = Cx::key(SND, tag);
    let name = key.path.rsplit('\\').next().unwrap_or(&key.path).to_owned();
    let id = cx.set.scenario;
    let path = cx.set.slots.get(id.index()).and_then(|s| s.name.clone());
    let planned = match path {
        Some(path) => plan(cx, &key, &name).map(|p| (TagKey::new(FourCC(*b"scnr"), path), p)),
        None => Err("the map has no scenario".to_owned()),
    };
    let (scenario, planned) = match planned {
        Ok(planned) => planned,
        Err(why) => {
            note(cx, &format!("{tag} is in the map, without its subtitle: {why}"));
            return Ok(());
        }
    };
    let Planned { mut root, scripts, after, shared } = planned;
    // No script gains a tag it names.
    scripts.write(&after, &|_, _| None, &mut root)?;
    let rows = [(name, text.trim().to_owned())];
    words(cx, &mut root, SUBTITLE_WORDS, SUBTITLE_LIST, &rows)?;
    cx.touch(id)?;
    cx.write_block(id, &scenario, root)?;
    if let Some(line) = shared {
        note(cx, &format!("{tag} has no subtitle where the scripts play {}", either(&line)));
    }
    Ok(())
}

fn note(cx: &mut Cx<'_>, what: &str) {
    let who = format!("package {:?} item {}", cx.package, cx.item);
    cx.note_skipped(format!("{who}: {what}"));
}

fn either(line: &str) -> String {
    format!("the line {line:?}, which is this sound or another")
}

fn plan(cx: &Cx<'_>, key: &TagKey, name: &str) -> Result<Planned, String> {
    let sound = cx.find(key).ok_or("it isn't there")?;
    let header = SoundHeader::decode(&cx.read_block(sound)?.bytes)
        .map_err(|e| format!("how long it is can't be read: {e}"))?;
    let seconds = header.max_play_time as f32 / 1000.0;
    let root = cx.read_owned_block(cx.set.scenario)?;
    let scripts = Scripts::read(&root)?;
    let (after, shown) = scripts
        .all
        .with_subtitle_time(name, seconds)
        .map_err(|e| format!("the map's scripts: {e}"))?;
    if shown > 0 {
        return Ok(Planned { root, scripts, after, shared: None });
    }
    let lines = lines(cx, &root)?;
    let played = played(&scripts.all, key, sound, &lines).map_err(|e| format!("the map's scripts: {e}"))?;
    if played.calls.is_empty() {
        return Err(match played.shared {
            Some(line) => format!("the scripts only play it as {}", either(&line)),
            None => "no script of the map plays it".to_owned(),
        });
    }
    let after = scripts
        .all
        .with_subtitle(&played.calls, name, seconds)
        .map_err(|e| format!("the map's scripts: {e}"))?;
    Ok(Planned { root, scripts, after, shared: played.shared })
}

/// The lines of the mission's dialogue: each one's name, and its sounds.
fn lines(cx: &Cx<'_>, root: &Block) -> Result<Vec<(String, Vec<TagId>)>, String> {
    let mut out = Vec::new();
    for dialogue in &Table::read(root, MISSION_DIALOGUE)?.rows.fixups {
        let FixupKind::TagRef(id) = dialogue.kind else {
            continue;
        };
        if id == TagId::NULL {
            continue;
        }
        let lines = Table::read(&cx.read_block(id)?, LINES)?;
        for (i, name) in string_names(&lines).into_iter().enumerate() {
            let at = (i * 0x10 + VARIANTS) as u32;
            let variants = lines.rows.fixups.iter().find_map(|f| match &f.kind {
                FixupKind::Block { child, .. } if f.offset == at => Some(child),
                _ => None,
            });
            let sounds = variants.into_iter().flat_map(|v| &v.fixups);
            let sounds = sounds.filter_map(|f| match f.kind {
                FixupKind::TagRef(sound) if sound != TagId::NULL => Some(sound),
                _ => None,
            });
            out.push((name, sounds.collect()));
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Played {
    calls: Vec<Datum>,
    shared: Option<String>,
}

/// The calls that play `sound`, whose tag is `key`.
fn played(
    all: &hs::Scenario,
    key: &TagKey,
    sound: TagId,
    lines: &[(String, Vec<TagId>)],
) -> hs::Result<Played> {
    let mut out = Played::default();
    for at in all.reachable(all.roots())? {
        if all.node(at)?.atom() {
            continue;
        }
        let Expression::Call { name, children, .. } = all.expression(at)? else {
            continue;
        };
        let given = children.collect::<hs::Result<Vec<_>>>()?;
        if name.starts_with(PLAY_SOUND) {
            let Some(&path) = given.first() else { continue };
            if all.word_of(path)?.is_some_and(|w| Cx::key(SND, w) == *key) {
                out.calls.push(at);
            }
        } else if PLAY_LINE.contains(&name) {
            let Some(&line) = given.last() else { continue };
            let Some(word) = all.word_of(line)? else { continue };
            let sounds = lines
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case(word))
                .flat_map(|(_, sounds)| sounds.iter().copied());
            let (this, other): (Vec<TagId>, Vec<TagId>) = sounds.partition(|s| *s == sound);
            if this.is_empty() {
                continue;
            }
            match other.is_empty() {
                true => out.calls.push(at),
                false => out.shared = Some(word.to_owned()),
            }
        }
    }
    Ok(out)
}
