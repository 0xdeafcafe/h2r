//! A line of the game's log in plain words. The game writes its lines for
//! whoever works on the game, so each kind a level can cause has words here
//! and the rest keep the game's own, as [`Kind::Program`].

use crate::{Kind, Level, Said, Subject};

/// The words before a tag's id in a line, the one the line is about first: a
/// picture that is missing is the fault of the tag that names it.
const NAMED: [&str; 8] = ["tag ", "definition ", "model ", "mode ", "damage ", "shader ", "deca ", "bitmap "];

/// The tag ids `message` names, the one it is about first.
pub fn tag_ids(message: &str) -> Vec<u32> {
    let mut ids = Vec::new();
    for word in NAMED {
        for (at, _) in message.match_indices(word) {
            // `bitmap ` is not the end of `lightbitmap `.
            if message[..at].chars().next_back().is_some_and(char::is_alphanumeric) {
                continue;
            }
            if let Some(id) = hex(&message[at + word.len()..]).filter(|id| !ids.contains(id)) {
                ids.push(id);
            }
        }
    }
    ids
}

/// The id at the start of `text`. A tag's is eight digits with a number of
/// its own in the high half, which an address or a small number has not.
fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("0x")?;
    let end = digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len());
    let id = u32::from_str_radix(&digits[..end], 16).ok()?;
    (end == 8 && id >= 0xe000_0000 && id != u32::MAX).then_some(id)
}

/// The text between `open` and the next `close`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &text[text.find(open)? + open.len()..];
    Some(&rest[..rest.find(close)?])
}

/// What the line `message` at `level` from `target` says is wrong. None for
/// a line that is no complaint.
pub fn heard(target: &str, level: &str, message: &str) -> Option<Said> {
    let level = match level {
        "error" => Level::Error,
        "warn" => Level::Warning,
        _ => return None,
    };
    let found = match target.split("::").next().unwrap_or_default() {
        "pools" | "anim_cache" => room(message),
        "gap" => script(message).or_else(|| people(message)).or_else(|| decal(message)).or_else(|| other_gap(message)),
        "native_objects" | "native_first_person" => model(message),
        "native_world" => structure(message),
        "native_particles" | "native_lights" | "native_decorators" => effect(message),
        _ => None,
    };
    let words = found.unwrap_or_else(|| {
        let subject = tag_ids(message).first().map_or(Subject::Level, |id| Subject::Tag(*id));
        Words { kind: Kind::Program, subject, said: first_part(message), sentence: None, level: None }
    });
    let sentence = words.sentence.unwrap_or_else(|| {
        let who = if words.subject == Subject::Level { "The level" } else { "It" };
        if words.kind == Kind::Program { capital(&words.said) } else { format!("{who} {}", words.said) }
    });
    Some(Said {
        level: words.level.unwrap_or(level),
        kind: words.kind,
        subject: words.subject,
        said: words.said,
        sentence,
        field: None,
        at: None,
        raw: message.to_owned(),
    })
}

struct Words {
    kind: Kind,
    subject: Subject,
    said: String,
    sentence: Option<String>,
    /// How bad it is for the level, where the game's own answer is about
    /// something else.
    level: Option<Level>,
}

fn words(kind: Kind, subject: Subject, said: impl Into<String>) -> Option<Words> {
    Some(Words { kind, subject, said: said.into(), sentence: None, level: None })
}

/// The tag a line is about, or the level where it names none.
fn tag(message: &str) -> Subject {
    tag_ids(message).first().map_or(Subject::Level, |id| Subject::Tag(*id))
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().collect::<String>() + letters.as_str())
}

/// What a long line says first: the rest says what the game did about it.
fn first_part(message: &str) -> String {
    message.split("; ").next().unwrap_or(message).trim_end_matches('.').to_owned()
}

fn room(message: &str) -> Option<Words> {
    if message.contains("animation resource") && message.contains("will not load") {
        return words(Kind::Room, Subject::Level, "has no room left for its largest animation");
    }
    let pool = between(message, "the guest's ", " array is full")?;
    let most = between(message, "array is full (", " elements)")?;
    let of = match pool {
        "effect" => "effects",
        "effect_location" => "places effects come from",
        "light" => "moving lights",
        "particle" => "particles",
        "particle_emitter" => "particle emitters",
        "particle_system" => "particle systems",
        "particle_location" => "places particles come from",
        other => return words(Kind::Room, Subject::Level, format!("ran out of room for {other}: {most} is the most")),
    };
    words(Kind::Room, Subject::Level, format!("ran out of room for {of}: {most} is the most"))
}

fn script(message: &str) -> Option<Words> {
    let name = between(message, "hs builtin gap: `", "`")?;
    let said = "is a function this game cannot run yet";
    let sentence = Some(format!("A script calls {name}, which this game cannot run yet"));
    Some(Words { sentence, ..words(Kind::Script, Subject::Name(name.to_owned()), said)? })
}

fn people(message: &str) -> Option<Words> {
    if message.starts_with("aim candidates") && message.contains("the object list is full") {
        return words(Kind::Room, Subject::Level, "has too much in one place to aim at");
    }
    let ai = message.starts_with("sim-ai: ");
    let about = |said: &str| words(Kind::People, tag(message), said);
    if ai && message.contains("is not a loaded character") {
        return about("is not a character this level loads");
    }
    if ai && message.contains("parent chain loops") {
        return about("has a character that is its own parent");
    }
    if ai && message.contains("a squad outside the views' squad block") {
        return about("was asked for a squad it does not have");
    }
    if ai && let Some(kind) = between(message, "a tag that is no ", ";") {
        let kind = kind.trim_end_matches(" definition").trim_start_matches("loaded ");
        return about(&format!("points its AI at a tag that is no {kind}"));
    }
    None
}

fn decal(message: &str) -> Option<Words> {
    let found = message.starts_with("decal setup: ") || message.starts_with("decal emit: ");
    if found && message.starts_with("decal setup: bitmap ") && message.contains("does not resolve") {
        return words(Kind::Picture, tag(message), "names a picture that is not in the level");
    }
    if found && message.contains("does not resolve") {
        return words(Kind::Picture, tag(message), "is a mark that is not in the level");
    }
    if found && let Some(n) = between(message, "decal setup: image ", " is past bitmap") {
        return words(Kind::Picture, tag(message), format!("has no picture number {n}"));
    }
    None
}

fn other_gap(message: &str) -> Option<Words> {
    if message.contains("is no jpt! tag the store holds") {
        return words(Kind::Effect, tag(message), "is used as damage and is not a damage effect");
    }
    if message.starts_with("object new b7b40: type ") {
        return words(Kind::Model, tag(message), "is a kind of object the game does not know");
    }
    None
}

/// The game's reason, in brackets or after a colon, joined to `said`.
fn because(said: &str, why: Option<&str>) -> String {
    match why.map(str::trim).filter(|why| !why.is_empty() && !why.contains("0x")) {
        Some(why) => format!("{said}: {why}"),
        None => said.to_owned(),
    }
}

/// What stands after the last `mark`, without the note that the game says a
/// thing once.
fn after<'a>(message: &'a str, mark: &str) -> Option<&'a str> {
    let rest = &message[message.find(mark)? + mark.len()..];
    Some(rest.split(" (each ").next().unwrap_or(rest))
}

/// The last bracket that ends the line.
fn bracket(message: &str) -> Option<&str> {
    let inside = message.strip_suffix(')')?;
    Some(&inside[inside.find(" (")? + 2..])
}

fn model(message: &str) -> Option<Words> {
    if let Some(rest) = message.strip_prefix("3D sky: ") {
        let (name, _) = rest.split_once("'s ")?;
        let said = if rest.contains("'s picture does not decode") {
            "has a picture that does not read"
        } else if rest.contains("'s material does not resolve") {
            "has a material that is not in the level"
        } else {
            return None;
        };
        return words(Kind::Picture, Subject::Name(name.to_owned()), said);
    }
    let subject = tag(message);
    if !matches!(subject, Subject::Tag(_)) {
        return None;
    }
    if message.starts_with("sky model ") {
        return words(Kind::Model, subject, "has parts that are not drawn");
    }
    if message.starts_with("model ") && message.contains("parts do not draw") {
        return words(Kind::Model, subject, because("has parts that are not drawn", between(message, "do not draw (", ")")));
    }
    if message.contains("camouflage passes failed to preload") {
        return words(Kind::Picture, subject, because("cannot be drawn in camouflage", after(message, "preload: ")));
    }
    if message.starts_with("shader ") && message.contains("failed to preload") {
        return words(Kind::Picture, subject, because("has a layer that is not drawn", after(message, "preload: ")));
    }
    if message.contains(": definition ") && message.contains("failed to preload") {
        return words(Kind::Model, subject, because("is not drawn", bracket(message)));
    }
    if message.contains(": definition ") && message.contains(" left out (") {
        return words(Kind::Model, subject, because("is not drawn in the player's hands", bracket(message)));
    }
    if message.starts_with("mode ") && message.contains(": material ") {
        let n = between(message, ": material ", ":")?;
        return words(Kind::Model, subject, because(&format!("has a material that does not draw, number {n}"), None));
    }
    None
}

fn structure(message: &str) -> Option<Words> {
    if let Some(rest) = message.strip_prefix("halo 2 water ").or_else(|| message.strip_prefix("water ")) {
        let (name, what) = rest.split_once(": ")?;
        let said = if what.starts_with("its bump map does not decode") {
            "has waves that do not read, so it is flat"
        } else if what.starts_with("its reflection does not decode") {
            "has a reflection that does not read"
        } else if what.starts_with("missing coverage map") {
            "has no picture of where its reflection goes"
        } else {
            return None;
        };
        return words(Kind::Picture, Subject::Name(name.to_owned()), said);
    }
    let (_, rest) = message.split_once(" BSP ")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let n = &rest[..digits];
    if n.is_empty() {
        return None;
    }
    if rest.contains(": not loaded (") {
        let said = because(&format!("has a part that is not drawn, BSP {n}"), bracket(message));
        return Some(Words { level: Some(Level::Error), ..words(Kind::Structure, Subject::Level, said)? });
    }
    if rest.contains("using retail lightmaps, the bundle is refused") {
        let said = because(&format!("keeps its old light in BSP {n}"), between(message, "is refused (", ")"));
        return words(Kind::Structure, Subject::Level, said);
    }
    None
}

fn effect(message: &str) -> Option<Words> {
    if message.starts_with("particle model ") && message.contains(" does not draw: ") {
        return words(Kind::Effect, tag(message), because("has particles that are not drawn", after(message, "draw: ")));
    }
    if let Some(why) = message.strip_prefix("not drawn, lights: ") {
        return words(Kind::Effect, Subject::Level, because("has lights that are not drawn", Some(why)));
    }
    if let Some(why) = message.strip_prefix("a material does not draw: ") {
        return words(Kind::Picture, Subject::Level, because("has ground cover that is not drawn", Some(why)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(target: &str, message: &str) -> (Kind, Subject, String) {
        let said = heard(target, "warn", message).unwrap();
        assert_eq!(said.raw, message);
        (said.kind, said.subject, said.said)
    }

    /// Each line as its site in the game writes it.
    #[test]
    fn what_a_level_can_cause_is_in_plain_words() {
        let tag = Subject::Tag(0xe174_0012);
        let name = |n: &str| Subject::Name(n.to_owned());
        for (target, message, kind, subject, words) in [
            ("pools", "pools: the guest's particle_system array is full (256 elements): one was not made. Later refusals are counted (sim.arms pools.particle_system), not logged", Kind::Room, Subject::Level, "ran out of room for particle systems: 256 is the most"),
            ("gap", "hs builtin gap: `device_set_power` (index 420, evaluator 0x0029f000) has no Rust body; port it in sim_script::natives", Kind::Script, name("device_set_power"), "is a function this game cannot run yet"),
            ("gap", "sim-ai: AiTags::character_style (0x1e4990): tag 0xe1740012 is not a loaded character", Kind::People, tag.clone(), "is not a character this level loads"),
            ("gap", "sim-ai: AiTags::character_chain: a character's parent chain loops; the walk ends", Kind::People, Subject::Level, "has a character that is its own parent"),
            ("gap", "sim-ai: AiTags::unit_definition_words (0x265290): a tag that is no biped or vehicle definition; read as retail reads it", Kind::People, Subject::Level, "points its AI at a tag that is no biped or vehicle"),
            ("gap", "decal setup: bitmap 0xe1990025 of tag 0xe1740012 does not resolve (0x17fa0a reads it)", Kind::Picture, tag.clone(), "names a picture that is not in the level"),
            ("gap", "decal emit: tag 0xe1740012 does not resolve (0x180df7 reads it)", Kind::Picture, tag.clone(), "is a mark that is not in the level"),
            ("native_objects", "coagulation: definition 0xe1740012 failed to preload (no such section)", Kind::Model, tag.clone(), "is not drawn: no such section"),
            ("native_objects", "shader 0xe1740012's layer 3 failed to preload: no pixel program (each shader and layer logged once)", Kind::Picture, tag.clone(), "has a layer that is not drawn: no pixel program"),
            ("native_objects", "3D sky: moon's picture does not decode; its body is not drawn and the sky keeps the part", Kind::Picture, name("moon"), "has a picture that does not read"),
            ("native_world", "coagulation BSP 1 at 0xe1990000: not loaded (no sections)", Kind::Structure, Subject::Level, "has a part that is not drawn, BSP 1: no sections"),
            ("native_world", "halo 2 water river: its bump map does not decode (short read); the water draws flat", Kind::Picture, name("river"), "has waves that do not read, so it is flat"),
            ("native_lights", "not drawn, lights: no gel", Kind::Effect, Subject::Level, "has lights that are not drawn: no gel"),
        ] {
            assert_eq!(self::said(target, message), (kind, subject, words.to_owned()), "{message}");
        }
    }

    #[test]
    fn a_line_about_the_program_keeps_its_own_words() {
        let (kind, subject, words) = said("gap", "vehicle: this host starts no registered step's Skid sound (189060); it is quiet");
        assert_eq!((kind, subject), (Kind::Program, Subject::Level));
        assert_eq!(words, "vehicle: this host starts no registered step's Skid sound (189060)");
        assert!(!kind.of_level());
        assert_eq!(said("theater", "the film stops here").0, Kind::Program);
    }

    #[test]
    fn a_line_that_is_no_complaint_is_left_out() {
        assert!(heard("native_world", "info", "loaded 3").is_none());
        assert!(heard("gap", "debug", "x").is_none());
    }

    #[test]
    fn a_missing_part_of_the_level_is_an_error_whatever_the_line_says() {
        assert_eq!(heard("native_world", "warn", "a BSP 0 at 0x1: not loaded (x)").unwrap().level, Level::Error);
        assert_eq!(heard("gap", "error", "decal emit: tag 0xe1740012 does not resolve").unwrap().level, Level::Error);
    }

    #[test]
    fn the_tag_that_names_a_picture_comes_before_the_picture() {
        assert_eq!(tag_ids("bitmap 0xe1990025 of tag 0xe1740012 (0x17fa0a)"), [0xe174_0012, 0xe199_0025]);
        // An address, no tag and a word that only ends the same.
        assert!(tag_ids("tag 0x17fa0a, tag 0xffffffff, vintage 0xe1740012").is_empty());
    }

    #[test]
    fn a_reason_with_an_address_stays_in_the_games_own_words() {
        let line = "coagulation: definition 0xe1740012 failed to preload (read at 0x80061000)";
        assert_eq!(said("native_objects", line).2, "is not drawn");
    }

    #[test]
    fn a_sentence_stands_without_its_subject() {
        let sentence = |target, message| heard(target, "warn", message).unwrap().sentence;
        assert_eq!(sentence("gap", "decal emit: tag 0xe1740012 does not resolve"), "It is a mark that is not in the level");
        assert_eq!(sentence("native_lights", "not drawn, lights: no gel"), "The level has lights that are not drawn: no gel");
        assert_eq!(sentence("gap", "hs builtin gap: `cinematic_x` (index 1"), "A script calls cinematic_x, which this game cannot run yet");
        assert_eq!(sentence("sim", "slow tick; carried on"), "Slow tick");
    }
}
