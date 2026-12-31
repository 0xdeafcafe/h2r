//! The mission's spoken lines.
//!
//! Halo 3 keeps them as Halo 2 does, in a dialogue tag the scenario names
//! (`mdlg`): a line has a name and its takes, one for each voice that can
//! say it, and a script plays it by the name. The takes are sounds the
//! import has converted already, so the tag written here only names the ones
//! the scripts say.
//!
//! Halo 2's `ai_play_line` is silent for an actor whose voice has no take of
//! the line, and a converted actor has no voice. So every line is
//! `ai_play_line_on_object`: the first take, heard from an object or, on
//! none, by everyone, and the answer is how many ticks it lasts. A take that
//! is not the first of its line is written as a line of its own.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_store::key::Game;
use h1_store::{Built, Refs};
use h3_convert::structure::key;
use h3_map::campaign::Mission;
use h3_map::campaign::scripts::Expr;
use h3_map::locale::Locale;
use h3_map::tag::Struct;
use h3_map::{H3Map, TagId};
use hs::casts::types;
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::blocks::{at, int, put_rows, rows};
use crate::cast::{Cast, Start};
use crate::halo2::ty;
use crate::script::{Frame, Translator, Value};
use crate::text::Node;
use crate::vignettes;
use crate::{Result, invalid};

const CHAR: FourCC = FourCC(*b"char");
const MDLG: FourCC = FourCC(*b"mdlg");
const SND: FourCC = FourCC(*b"snd!");
const UNIC: FourCC = FourCC(*b"unic");

/// The rows of Halo 2's dialogue tag: a line's, and a take's, are of one size.
const ROW: usize = 0x10;
/// English, among the languages of the disc.
const ENGLISH: usize = 0;
/// How far up a character's parents its voices are looked for.
const PARENTS: usize = 8;

const PLAY: &str = "ai_play_line_on_object";
const SUBTITLE: &str = "cinematic_subtitle";
/// The builtins a line needs of Halo 2, with their arguments. Without one of
/// them every line is a stub.
const NEEDS: [(&str, usize); 3] = [(PLAY, 2), ("ai_living_count", 1), ("ai_get_object", 1)];
/// The actor a command script runs on.
const SELF: &str = "ai_current_actor";

/// One recording of a line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Take {
    /// The voice that says it.
    pub voice: String,
    /// Its sound, as Halo 3 names it.
    pub sound: String,
    /// What it is heard through: a radio, or nothing.
    pub effect: String,
    pub seconds: f32,
}

impl Take {
    /// The last part of its sound's path, which its words are named after.
    fn file(&self) -> &str {
        self.sound.rsplit('\\').next().unwrap_or(&self.sound)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub name: String,
    pub takes: Vec<Take>,
}

/// A voice an actor of a character can have.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// The look that has it: a character's variant.
    pub body: String,
    pub name: String,
    pub weight: f32,
}

/// The mission's lines, and the ones its scripts have asked for.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// The dialogue tag, as Halo 3 names it.
    pub path: String,
    pub all: Vec<Line>,
    pub voices: BTreeMap<TagKey, Vec<Voice>>,
    /// The takes the disc has words for, by [`Take::file`], and where those are.
    pub words: BTreeSet<String>,
    pub subtitles: Option<TagKey>,
    pub(crate) said: RefCell<BTreeSet<(usize, usize)>>,
}

fn string<R: Read + Seek>(map: &H3Map<R>, row: &Struct, field: &str) -> String {
    map.string_id(int(row, field) as u32).unwrap_or_default().to_owned()
}

fn named(row: &Struct, field: &str) -> Option<TagId> {
    row.tag_ref(field).map(|r| r.datum).filter(|id| !id.is_none())
}

impl Lines {
    /// Reads the mission's dialogue. A take is one whose sound is in
    /// `written`, the tags the import wrote.
    pub fn read<R: Read + Seek>(
        map: &mut H3Map<R>,
        mission: &Mission,
        written: &BTreeSet<TagKey>,
    ) -> h3_map::Result<Self> {
        let prefix = Game::Halo3.prefix();
        let scenario = &mission.scenario.root;
        let mut lines = Self::default();
        for id in rows(scenario, "mission_dialogue").iter().filter_map(|r| named(r, "mission_dialogue")) {
            let tag = map.read_typed(id)?;
            if lines.path.is_empty() {
                lines.path = map.tag_name(id).unwrap_or_default().to_owned();
            }
            for row in rows(&tag.root, "lines") {
                let usual = string(map, row, "default_sound_effect");
                let mut takes = Vec::new();
                for take in rows(row, "variants") {
                    let Some(id) = named(take, "sound") else { continue };
                    let Some(sound) = map.tag_name(id).map(str::to_owned) else { continue };
                    if !written.contains(&key(prefix, SND, &sound)) {
                        continue;
                    }
                    let own = string(map, take, "sound_effect");
                    let ms = map.read_typed(id)?.root.int("maximum_play_time").unwrap_or(0);
                    takes.push(Take {
                        voice: string(map, take, "designation"),
                        sound,
                        effect: if own.is_empty() { usual.clone() } else { own },
                        seconds: ms.max(0) as f32 / 1000.0,
                    });
                }
                lines.all.push(Line { name: string(map, row, "name"), takes });
            }
        }
        for id in rows(scenario, "character_palette").iter().filter_map(|r| named(r, "character")) {
            let Some(path) = map.tag_name(id).map(str::to_owned) else { continue };
            let voices = voices(map, id)?;
            lines.voices.insert(key(prefix, CHAR, &path), voices);
        }
        if let Some(id) = named(scenario, "subtitle_strings") {
            let list = map.tag_name(id).map(|path| key(prefix, UNIC, path)).filter(|k| written.contains(k));
            if list.is_some() {
                let words = Locale::read(map)?.list(map, id, ENGLISH)?;
                lines.words = words.into_iter().filter(|(_, text)| !text.is_empty()).map(|(name, _)| name).collect();
                lines.subtitles = list;
            }
        }
        Ok(lines)
    }

    /// The line of that name, if anyone can be heard saying it.
    fn find(&self, name: &str) -> Option<usize> {
        self.all.iter().position(|l| l.name.eq_ignore_ascii_case(name) && !l.takes.is_empty())
    }

    /// The take most of `speakers` have the voice for, else the first. In
    /// Halo 3 a scene casts an actor whose voice has takes of his lines, so
    /// one choice for a squad gives him one voice through the scene.
    fn take(&self, line: usize, speakers: &[&Start]) -> usize {
        let takes = &self.all[line].takes;
        let mut shares = vec![0.0; takes.len()];
        for start in speakers {
            let voices = self.voices.get(&start.character).map(Vec::as_slice).unwrap_or_default();
            let his = |v: &&Voice| start.variant.is_empty() || v.body.eq_ignore_ascii_case(&start.variant);
            let all: f32 = voices.iter().filter(his).map(|v| v.weight).sum();
            for voice in voices.iter().filter(his) {
                for (share, _) in shares.iter_mut().zip(takes).filter(|(_, take)| take.voice == voice.name) {
                    *share += voice.weight / all;
                }
            }
        }
        (1..takes.len()).fold(0, |best, i| if shares[i] > shares[best] { i } else { best })
    }

    /// What a take is called here.
    fn label(&self, (line, take): (usize, usize)) -> String {
        let name = &self.all[line].name;
        if take == 0 { name.clone() } else { format!("{name}@{take}") }
    }

    fn ask(&self, take: (usize, usize)) -> String {
        self.said.borrow_mut().insert(take);
        self.label(take)
    }

    /// The name a script keeps a line by in a variable: its first take's.
    pub fn kept(&self, name: &str) -> Option<String> {
        Some(self.ask((self.find(name)?, 0)))
    }

    /// Forgets what was asked for, before the scripts are gone over again.
    pub fn again(&self) {
        self.said.borrow_mut().clear();
    }

    /// The take whose sound's file is `file`.
    fn by_file(&self, file: &str) -> Option<&Take> {
        self.all.iter().flat_map(|l| &l.takes).find(|t| t.file().eq_ignore_ascii_case(file))
    }

    /// How many takes the scripts say, and how long they are together.
    pub fn said(&self) -> (usize, f32) {
        let said = self.said.borrow();
        (said.len(), said.iter().map(|&(line, take)| self.all[line].takes[take].seconds).sum())
    }

    /// The dialogue tag with every take asked for, and `root` naming it.
    /// Halo 2 reads the first tag of the scenario's list and no other.
    pub fn write(&self, root: &mut Block, refs: &mut Refs) -> Result<Option<Built>> {
        if let Some(words) = &self.subtitles {
            root.fixups.retain(|f| f.offset != at::SUBTITLES);
            root.tag_ref(at::SUBTITLES, refs.id(words));
        }
        let said = self.said.borrow();
        if said.is_empty() {
            return Ok(None);
        }
        let prefix = Game::Halo3.prefix();
        let mut sounds = Refs::new();
        let lines = said.iter().map(|&(line, take)| {
            let says = &self.all[line].takes[take];
            let mut heard = Block::zeroed(ROW);
            if !says.voice.is_empty() {
                heard.string_id(0, &says.voice);
            }
            heard.tag_ref(4, sounds.id(&key(prefix, SND, &says.sound)));
            let mut row = Block::zeroed(ROW);
            row.string_id(0, &self.label((line, take)));
            row.block(4, 1, heard);
            if !says.effect.is_empty() {
                row.string_id(0xc, &says.effect);
            }
            row
        });
        let lines = lines.collect();
        let mut dialogue = Block::zeroed(8);
        put_rows(&mut dialogue, (0, ROW), lines);

        let name = key(prefix, MDLG, &self.path);
        let mut row = Block::zeroed(at::DIALOGUE.1);
        row.tag_ref(0, refs.id(&name));
        put_rows(root, at::DIALOGUE, vec![row]);
        let built = Built::new_in(Game::Halo3, name, &dialogue, &[], None, &sounds, None);
        built.map(Some).map_err(|e| invalid(format!("the mission's dialogue: {e}")))
    }
}

/// The voices of a character's looks, or of its nearest parent that has any.
fn voices<R: Read + Seek>(map: &mut H3Map<R>, mut id: TagId) -> h3_map::Result<Vec<Voice>> {
    for _ in 0..PARENTS {
        let tag = map.read_typed(id)?;
        let mut found = Vec::new();
        for look in rows(&tag.root, "variants") {
            let body = string(map, look, "name");
            found.extend(rows(look, "voices").iter().map(|v| Voice {
                body: body.clone(),
                name: string(map, v, "designator"),
                weight: v.float("weight").filter(|w| w.is_finite() && *w > 0.0).unwrap_or(1.0),
            }));
        }
        match named(&tag.root, "parent") {
            Some(parent) if found.is_empty() => id = parent,
            _ => return Ok(found),
        }
    }
    Ok(Vec::new())
}

/// The starts an actor of `from` came by: a squad, a group, or one start.
fn starts<'c>(cast: &'c Cast, from: &str) -> Vec<&'c Start> {
    let (squad, one) = from.split_once('/').map_or((from, None), |(squad, start)| (squad, Some(start)));
    let all: Vec<_> = cast.placed_by(squad).into_iter().flat_map(|s| &s.starts).collect();
    let own: Vec<_> = all.iter().copied().filter(|s| one.is_some_and(|o| s.name.eq_ignore_ascii_case(o))).collect();
    if own.is_empty() { all } else { own }
}

/// Whom a line is heard from.
enum Speaker {
    Everywhere,
    /// Something of the level.
    Thing(Node),
    /// The actor of the command script this is.
    Me,
    /// An actor, and the squad or group he is of.
    Actor(Node, Option<String>),
}

/// A line as a script has it.
struct Said {
    /// Its name here.
    name: Node,
    shown: Node,
    /// Its sound, when it is known which.
    sound: Option<String>,
}

/// A call that says a line in Halo 2's words. `None` leaves it to the other
/// rules.
pub fn rewrite<'a>(
    t: &mut Translator<'a>,
    name: &str,
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Option<Value> {
    if t.in_film || !NEEDS.iter().all(|&(name, n)| t.halo2.taking(name, n).is_some()) {
        return None;
    }
    let statement = |node| Value::of(node, types::VOID);
    Some(match (name, e.args.as_slice()) {
        ("ai_play_line" | "ai_play_line_at_player", [who, line]) => {
            let from = actor(t, who, frame);
            play(t, from, line, e, frame)
        }
        (PLAY, [object, line]) => {
            let from = thing(t, object, frame);
            play(t, from, line, e, frame)
        }
        // Halo 2 has no line from several places at once.
        ("ai_play_line_on_point_set", [line, ..]) => play(t, Speaker::Everywhere, line, e, frame),
        ("vs_play_line", [who, blocks, line]) => {
            let blocks = t.value(blocks, types::BOOLEAN, frame).known != Some(0.0);
            let from = actor(t, who, frame);
            let Some(said) = said(t, &from, line, frame) else { return Some(t.nowhere(e)) };
            if let (Speaker::Actor(who, _), Some(sound)) = (&from, &said.sound) {
                t.vignettes.speaks(who, sound);
            }
            statement(if blocks { wait(ticks(from, said)) } else { once(from, said) })
        }
        ("cs_play_line", [line]) => {
            let Some(said) = said(t, &Speaker::Me, line, frame) else { return Some(t.nowhere(e)) };
            statement(wait(ticks(Speaker::Me, said)))
        }
        ("cs_play_sound", [sound]) => {
            t.halo2.taking("sound_impulse_start", 3)?;
            let sound = t.value(sound, t.type_index("sound"), frame);
            if sound.missing {
                return Some(t.nowhere(e));
            }
            statement(Node::call("sound_impulse_start", [sound.node, me(), Node::atom("1.0")]))
        }
        // This one names a sound by its file alone.
        ("vs_stop_sound", [_, sound]) => {
            t.halo2.taking("sound_impulse_stop", 1)?;
            let names = t.names;
            let take = t.token(sound, frame).and_then(|file| names.lines.by_file(file));
            let Some(take) = take else { return Some(t.nowhere(e)) };
            statement(Node::call("sound_impulse_stop", [Node::name(&take.sound)]))
        }
        ("sound_impulse_start_with_subtitle", [sound, object, gain, words, ..]) => {
            t.halo2.taking("sound_impulse_start", 3)?;
            let names = t.names;
            let shown = shown(t, t.token(words, frame).and_then(|file| names.lines.by_file(file))?);
            let sound = t.value(sound, t.type_index("sound"), frame);
            let object = t.value(object, types::OBJECT, frame);
            let gain = t.value(gain, types::REAL, frame);
            if sound.missing {
                return Some(t.nowhere(e));
            }
            statement(Node::begin([shown, Node::call("sound_impulse_start", [sound.node, object.node, gain.node])]))
        }
        _ => return None,
    })
}

/// What shows the words of a take while it is heard, if the disc has them.
fn shown(t: &Translator<'_>, take: &Take) -> Node {
    let lines = &t.names.lines;
    if lines.subtitles.is_none() || !lines.words.contains(take.file()) || t.halo2.taking(SUBTITLE, 2).is_none() {
        return Node::Nothing;
    }
    Node::call(SUBTITLE, [Node::name(take.file()), Node::atom(format!("{:?}", take.seconds))])
}

/// A call that answers how many ticks its line lasts.
fn play<'a>(
    t: &mut Translator<'a>,
    from: Speaker,
    line: &'a Expr,
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Value {
    let Some(said) = said(t, &from, line, frame) else { return t.nowhere(e) };
    if e.ty == "void" {
        return Value::of(once(from, said), types::VOID);
    }
    Value::of(ticks(from, said), types::REAL)
}

fn me() -> Node {
    Node::call("ai_get_object", [Node::atom(SELF)])
}

fn wait(ticks: Node) -> Node {
    Node::call("sleep", [ticks])
}

/// The line, and the test it is said under: one who is gone says nothing,
/// and on no object everyone would hear it.
fn spoken(from: Speaker, said: Said) -> (Option<Node>, Node) {
    let (test, object) = match from {
        Speaker::Everywhere => (None, Node::name("none")),
        Speaker::Thing(object) => (None, object),
        Speaker::Me => (None, me()),
        Speaker::Actor(who, _) => {
            let alive = Node::call(">", [Node::call("ai_living_count", [who.clone()]), Node::atom("0")]);
            (Some(alive), Node::call("ai_get_object", [who]))
        }
    };
    (test, Node::begin([said.shown, Node::call(PLAY, [object, said.name])]))
}

fn once(from: Speaker, said: Said) -> Node {
    match spoken(from, said) {
        (Some(test), line) => Node::when(test, line),
        (None, line) => line,
    }
}

/// The same, for how long it lasts: no time when it is not said.
fn ticks(from: Speaker, said: Said) -> Node {
    match spoken(from, said) {
        (Some(test), line) => Node::call("if", [test, line, Node::atom("0")]),
        (None, line) => line,
    }
}

/// The actor who says it. One the level does not have is heard everywhere,
/// so that the mission is still told.
fn actor<'a>(t: &mut Translator<'a>, who: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Speaker {
    match vignettes::speaker(t, who, frame) {
        Some((node, _)) if node == Node::atom(SELF) => Speaker::Me,
        Some((node, from)) => Speaker::Actor(node, from),
        None => Speaker::Everywhere,
    }
}

fn thing<'a>(t: &mut Translator<'a>, object: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Speaker {
    let value = t.value(object, types::OBJECT, frame);
    if value.missing || value.unknown || value.node == Node::name("none") {
        return Speaker::Everywhere;
    }
    // An actor, taken for his body.
    if matches!(&value.node, Node::Call(ask, _) if ask == "ai_get_object") {
        return actor(t, object, frame);
    }
    Speaker::Thing(value.node)
}

/// The line an argument names, in the voice of who says it. `None` when the
/// mission has no such line.
fn said<'a>(t: &mut Translator<'a>, from: &Speaker, line: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<Said> {
    let Some(name) = t.token(line, frame).filter(|name| !name.is_empty() && *name != "none") else {
        // A variable: which line it is, is known only as it is said.
        let value = t.value(line, ty::STRING_ID, frame);
        let none = value.missing || value.unknown || value.node == Node::name("");
        return (!none).then_some(Said { name: value.node, shown: Node::Nothing, sound: None });
    };
    let names = t.names;
    let Some(found) = names.lines.find(name) else {
        t.counts.unplaced("a line with no sound, or that the dialogue does not have");
        return None;
    };
    let speakers = match from {
        Speaker::Actor(_, Some(squad)) => starts(&names.cast, squad),
        Speaker::Me => {
            let script = &t.program.scripts[t.vignettes.script()].name;
            let all = names.cast.squads.iter().flat_map(|s| &s.starts);
            all.filter(|s| s.script.as_deref().is_some_and(|own| own.eq_ignore_ascii_case(script))).collect()
        }
        _ => Vec::new(),
    };
    let take = names.lines.take(found, &speakers);
    let heard = &names.lines.all[found].takes[take];
    let name = Node::name(&names.lines.ask((found, take)));
    Some(Said { name, shown: shown(t, heard), sound: Some(heard.sound.clone()) })
}
