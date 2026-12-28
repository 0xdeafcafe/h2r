//! What was done, in a sentence, from the rows a Save wrote: "Battle rifle
//! hits harder", "4 crates moved", "Menu music added". A row that has no
//! better words is named by its thing and its field.

use std::path::Path;

use ::workspace::journal::{Op, PatchRow, Row};
use serde_yaml_ng::Value;

use super::Kind;
use crate::app::field_addr::FieldPath;
use crate::app::field_says::{self, Angles};
use crate::app::patch_store::{block_words, tag_words, value_words};

/// What a row is of: a tag, one placement of a level, or a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Of {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

/// The sort of thing a tag of `group` is.
pub(super) fn kind_of_group(group: &str) -> Kind {
    match group.trim() {
        "scnr" | "sbsp" | "ltmp" | "matg" => Kind::Level,
        "mode" | "hlmt" | "coll" | "phmo" | "jmad" => Kind::Model,
        "bitm" => Kind::Texture,
        "snd!" | "lsnd" | "snmx" | "ugh!" => Kind::Sound,
        "hsc*" => Kind::Script,
        "wgit" | "wigl" | "nhdt" | "skin" | "mulg" => Kind::Menu,
        "sky" | "clds" | "wrld" | "fog" | "wind" => Kind::Sky,
        "unic" => Kind::Words,
        "scen" | "bloc" | "crat" | "mach" | "ctrl" | "vehi" | "bipd" => Kind::Object,
        _ => Kind::Values,
    }
}

/// The ends of the files that say how a sound is played: its takes, its
/// mouths, its loop and its mix.
const SOUND_SETTINGS: [&str; 4] = [".sound.yaml", ".mouth.yaml", ".lsnd.yaml", ".mix.yaml"];

/// The sort of thing a file is, by its name.
pub(super) fn kind_of_file(file: &str) -> Kind {
    if SOUND_SETTINGS.iter().any(|end| file.ends_with(end)) {
        return Kind::Sound;
    }
    match extension(file).as_str() {
        "png" | "jpg" | "jpeg" | "tga" | "dds" => Kind::Texture,
        "wav" | "flac" | "ogg" | "opus" | "mp3" => Kind::Sound,
        "rules" | "hsc" | "h2script" => Kind::Script,
        "obj" | "glb" | "gltf" => Kind::Model,
        "strings" | "txt" => Kind::Words,
        _ if file.starts_with("ground") || file.starts_with("levels") || file.starts_with("maps") => Kind::Level,
        // A level's own sky, water and lighting: `sources/<map>/sky.json`.
        _ if file.starts_with("sources/") => match file.rsplit('/').next() {
            Some(name) if name.starts_with("sky") || name == "mood.json" => Kind::Sky,
            _ => Kind::Level,
        },
        _ if file.starts_with("sky") => Kind::Sky,
        _ if file.starts_with("ui") || file.starts_with("hud") => Kind::Menu,
        _ => Kind::Package,
    }
}

pub(super) fn extension(file: &str) -> String {
    Path::new(file).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

/// `battle_rifle` as a name: "Battle rifle".
fn name_words(name: &str) -> String {
    let words = name.replace(['_', '-'], " ");
    let mut letters = words.trim().chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The name of tag `key` (`bloc:objects\big_crate`): "Big crate".
pub(super) fn name_of_tag(key: &str) -> String {
    name_words(&tag_words(key).1)
}

/// `lockout.level.toml` is "Lockout".
fn file_name(file: &str) -> String {
    let name = Path::new(file).file_name().and_then(|s| s.to_str()).unwrap_or(file);
    name_words(name.split('.').next().filter(|s| !s.is_empty()).unwrap_or(name))
}

/// A tag, or the one placement of the level that `path` is in.
pub(super) fn of_tag(key: &str, path: &str) -> Of {
    let (group, _) = key.split_once(':').unwrap_or((key, ""));
    let kind = kind_of_group(group);
    if group.trim() == "scnr"
        && let Some((list, rest)) = path.split_once('[')
        && let Some((index, _)) = rest.split_once(']')
    {
        let one = one_of(list);
        let kind = if placed(list) { Kind::Object } else { Kind::Level };
        return Of { id: format!("{key}#{list}[{index}]"), name: format!("{one} {index}"), kind };
    }
    Of { id: key.to_owned(), name: name_of_tag(key), kind }
}

/// The lists of a level whose elements stand in it.
fn placed(list: &str) -> bool {
    ["scenery", "bipeds", "vehicles", "equipment", "weapons", "machines", "controls", "crates", "light", "sound_scenery", "creatures", "decals"]
        .iter()
        .any(|l| list.starts_with(l))
}

/// One of a list by its name: "Crate" of `crates`.
pub(super) fn one_of(list: &str) -> String {
    let list = list.rsplit('.').next().unwrap_or(list);
    let one = match list {
        "scenery" | "equipment" | "sound_scenery" => list.to_owned(),
        _ => match list.strip_suffix("ies") {
            Some(stem) => format!("{stem}y"),
            None => list.strip_suffix('s').unwrap_or(list).to_owned(),
        },
    };
    name_words(&one)
}

/// A file of a package.
pub(super) fn of_file(file: &str) -> Of {
    Of { id: file.to_owned(), name: file_name(file), kind: kind_of_file(file) }
}

/// What `row` is of.
pub(super) fn of_row(row: &Row) -> Of {
    match row {
        Row::Field(f) => of_tag(&f.key, &f.field),
        Row::Patch(p) => of_tag(&p.key, p.after.as_ref().or(p.before.as_ref()).and_then(|p| p.block.first()).map_or("", |b| &b.path)),
        Row::File(f) => of_file(&f.file),
        Row::Item(i) => of_file(i.label()),
        Row::Header(_) => Of { id: "package".into(), name: "The package".into(), kind: Kind::Package },
    }
}

/// How a number that went up, or down, is said, by a word of its field.
const MORE: [(&str, &str, &str); 19] = [
    ("damage", "hits harder", "hits softer"),
    ("rounds_per_second", "fires faster", "fires slower"),
    ("reload", "reloads slower", "reloads faster"),
    ("rounds", "holds more rounds", "holds fewer rounds"),
    ("magazine", "holds more rounds", "holds fewer rounds"),
    ("vitality", "takes more damage", "takes less damage"),
    ("shield", "has a stronger shield", "has a weaker shield"),
    ("spread", "is less accurate", "is more accurate"),
    ("error_angle", "is less accurate", "is more accurate"),
    ("magnification", "zooms further", "zooms less"),
    ("range", "reaches further", "reaches less far"),
    ("scale", "is larger", "is smaller"),
    ("mass", "is heavier", "is lighter"),
    ("gravity", "falls faster", "falls slower"),
    ("speed", "is faster", "is slower"),
    ("velocity", "is faster", "is slower"),
    ("gain", "is louder", "is quieter"),
    ("intensity", "is brighter", "is dimmer"),
    ("brightness", "is brighter", "is dimmer"),
];

/// What a field of its own is said as, whatever it became.
const CAME: [(&str, &str); 6] = [
    ("position", "moved"),
    ("rotation", "turned"),
    ("facing", "turned"),
    ("color", "has another colour"),
    ("colour", "has another colour"),
    ("tint", "has another colour"),
];

/// What changing `field` from `was` to `is` did, where there are words.
fn did(field: &str, was: Option<&Value>, is: Option<&Value>) -> Option<&'static str> {
    let last = field.to_ascii_lowercase();
    // `position.x` is a part of a place; the list it is in is not.
    let steps: Vec<&str> = last.split('.').collect();
    let near = steps[steps.len().saturating_sub(2)..].join(".");
    if let (Some(a), Some(b)) = (was.and_then(Value::as_f64), is.and_then(Value::as_f64))
        && a != b
        && let Some((_, more, less)) = MORE.iter().find(|(word, ..)| near.contains(word))
    {
        return Some(if b > a { *more } else { *less });
    }
    CAME.iter().find(|(word, _)| near.contains(word)).map(|(_, did)| *did)
}

fn patch_did(p: &PatchRow) -> String {
    if let (Some(a), Some(b)) = (&p.before, &p.after)
        && a.on != b.on
    {
        return if b.on { "turned on" } else { "turned off" }.into();
    }
    let patch = p.after.as_ref().or(p.before.as_ref());
    if let Some(line) = patch.and_then(|p| p.block.first()) {
        let (list, what) = block_words(line);
        return format!("{}: {what}", list.to_lowercase());
    }
    let whole = patch.is_some_and(|p| p.new.is_some());
    match p.op {
        Op::Add if whole => "made",
        Op::Add | Op::Replace => "changed",
        Op::Remove => "put back as in the game",
    }
    .into()
}

/// What `row` did, said after the name of its thing.
fn row_did(row: &Row) -> String {
    match row {
        Row::Field(f) => {
            let was = f.before.as_ref().or(f.disc.as_ref());
            if f.after.is_none() {
                return "put back as in the game".into();
            }
            did(&f.field, was, f.after.as_ref()).map_or_else(
                || {
                    let field = FieldPath::new(f.field.as_str());
                    let words = FieldPath::new(field.last()).words().to_lowercase();
                    let said = |v| serde_json::to_value(v).map_or_else(|_| value_words(v), |json| field_says::value(&f.key, &f.field, &json, Angles::Stored));
                    match f.after.as_ref().map(said) {
                        Some(is) if is.chars().count() <= 24 => format!("has {words} {is}"),
                        _ => format!("has another {words}"),
                    }
                },
                str::to_owned,
            )
        }
        Row::Patch(p) => patch_did(p),
        Row::File(f) => match f.op {
            Op::Add => "added",
            Op::Replace => "changed",
            Op::Remove => "removed",
        }
        .into(),
        Row::Item(i) => match i.op {
            Op::Add => "added to the package",
            Op::Replace => "set up in another way",
            Op::Remove => "taken out of the package",
        }
        .into(),
        Row::Header(h) => match &h.after {
            Some(is) => format!("has {} {}", words_of_header(&h.field), value_words(is)),
            None => format!("has no {}", words_of_header(&h.field)),
        },
    }
}

fn words_of_header(field: &str) -> String {
    field.strip_prefix("credit.").unwrap_or(field).replace('_', " ")
}

/// Several of a kind, in the middle of a sentence.
fn many(kind: Kind) -> &'static str {
    match kind {
        Kind::Values => "things",
        Kind::Level => "parts of the level",
        Kind::Object => "objects",
        Kind::Model => "models",
        Kind::Texture => "textures",
        Kind::Sound => "sounds",
        Kind::Script => "scripts",
        Kind::Menu => "menus",
        Kind::Sky => "parts of the sky",
        Kind::Words => "texts",
        Kind::Package => "files",
    }
}

/// Whether `row` is said with another of `rows`: the settings of a sound
/// that is there itself, and the files a sound of the game was replaced with.
fn is_part(row: &Row, rows: &[&Row]) -> bool {
    let file = match row {
        Row::File(f) => f.file.as_str(),
        Row::Item(i) => i.label(),
        _ => return false,
    };
    if kind_of_file(file) != Kind::Sound {
        return false;
    }
    let replaced = |r: &&Row| matches!(r, Row::Patch(p) if kind_of_group(p.key.split(':').next().unwrap_or("")) == Kind::Sound);
    if file.starts_with("sources/") && rows.iter().any(replaced) {
        return true;
    }
    let wav = SOUND_SETTINGS.iter().find_map(|end| file.strip_suffix(end)).map(|stem| format!("{stem}.wav"));
    wav.is_some_and(|wav| rows.iter().any(|r| matches!(r, Row::File(f) if f.file == wav)))
}

/// `rows` in a sentence, and the sort of thing most of them are of.
pub(super) fn of<'a>(rows: impl IntoIterator<Item = &'a Row>) -> (String, Kind) {
    let mut things: Vec<(Of, Vec<String>)> = Vec::new();
    let rows: Vec<&Row> = rows.into_iter().collect();
    for row in rows.iter().copied().filter(|row| !is_part(row, &rows)) {
        let (of, did) = (of_row(row), row_did(row));
        match things.iter_mut().find(|(o, _)| o.id == of.id) {
            Some((_, all)) if all.contains(&did) => {}
            Some((_, all)) => all.push(did),
            None => things.push((of, vec![did])),
        }
    }
    let Some((first, did)) = things.first() else { return ("Nothing changed".into(), Kind::Values) };
    if let [_] = &things[..] {
        let words = match &did[..] {
            [one] => format!("{} {one}", first.name),
            [a, b] => format!("{} {a} and {b}", first.name),
            more => format!("{}: {} changes", first.name, more.len()),
        };
        return (words, first.kind);
    }
    let kind = things.iter().all(|(o, _)| o.kind == first.kind).then_some(first.kind);
    // The same was done to all of them.
    let same = things.iter().all(|(_, d)| d == did) && did.len() == 1;
    let verb = if same && !did[0].starts_with("has ") && !did[0].starts_with("is ") { did[0].as_str() } else { "changed" };
    let words = match (&things[..], kind) {
        ([(a, _), (b, _)], _) => format!("{} and {} {verb}", a.name, b.name),
        (all, Some(kind)) => format!("{} {} {verb}", all.len(), many(kind)),
        (all, None) => format!("{}, {} and {} more changed", first.name, all[1].0.name, all.len() - 2),
    };
    // What a person sees first: the level's own before the values of a tag.
    let most = Kind::ALL.into_iter().max_by_key(|k| things.iter().filter(|(o, _)| o.kind == *k).count());
    (words, kind.or(most).unwrap_or(first.kind))
}

#[cfg(test)]
mod tests {
    use ::workspace::journal::{FieldRow, FileRow};
    use content::package::Maps;

    use super::*;

    fn field(key: &str, field: &str, was: f64, is: f64) -> Row {
        Row::Field(FieldRow {
            patch: "p-0001".into(),
            key: key.into(),
            field: field.into(),
            maps: Maps::default(),
            disc: Some(was.into()),
            before: None,
            after: Some(is.into()),
        })
    }

    fn file(name: &str, op: Op) -> Row {
        Row::File(FileRow { file: name.into(), op, item: None, before: None, after: None, size_before: None, size_after: None })
    }

    const RIFLE: &str = "weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle";
    const LEVEL: &str = "scnr:scenarios\\multi\\lockout\\lockout";

    #[test]
    fn a_number_says_what_it_did() {
        assert_eq!(of(&[field(RIFLE, "barrels[0].damage_upper", 5.0, 9.0)]).0, "Battle rifle hits harder");
        assert_eq!(of(&[field(RIFLE, "barrels[0].rounds_per_second.upper", 5.0, 3.0)]).0, "Battle rifle fires slower");
        let both = [field(RIFLE, "barrels[0].damage", 5.0, 9.0), field(RIFLE, "magazines[0].rounds_loaded_maximum", 36.0, 60.0)];
        assert_eq!(of(&both), ("Battle rifle hits harder and holds more rounds".into(), Kind::Values));
        assert_eq!(of(&[field(RIFLE, "zoom_levels", 2.0, 3.0)]).0, "Battle rifle has zoom levels 3");
    }

    #[test]
    fn things_that_stand_in_a_level_are_things_of_their_own() {
        let moved = |n: usize| field(LEVEL, &format!("crates[{n}].position.x"), 1.0, 2.0);
        assert_eq!(of(&[moved(3), field(LEVEL, "crates[3].position.y", 1.0, 4.0)]), ("Crate 3 moved".into(), Kind::Object));
        assert_eq!(of(&[moved(3), moved(4)]).0, "Crate 3 and Crate 4 moved");
        assert_eq!(of(&[moved(3), moved(4), moved(5)]).0, "3 objects moved");
    }

    #[test]
    fn a_sound_and_what_says_how_it_plays_are_one() {
        let wav = |op| file("sources/sounds/boing/boing.wav", op);
        let settings = file("sources/sounds/boing/boing.sound.yaml", Op::Replace);
        assert_eq!(of(&[wav(Op::Replace), settings.clone()]), ("Boing changed".into(), Kind::Sound));
        assert_eq!(of(std::slice::from_ref(&settings)).0, "Boing changed", "its settings alone");
        let patch = PatchRow { patch: "p-0001".into(), key: "snd!:sound\\pogo".into(), op: Op::Add, before: None, after: None };
        assert_eq!(of(&[Row::Patch(patch), wav(Op::Add), settings]), ("Pogo changed".into(), Kind::Sound));
    }

    #[test]
    fn a_file_and_many_things_are_named() {
        assert_eq!(of(&[file("sounds/menu_music.wav", Op::Add)]), ("Menu music added".into(), Kind::Sound));
        let mixed = [file("sounds/menu_music.wav", Op::Add), file("art/bricks.png", Op::Replace), field(RIFLE, "damage", 1.0, 2.0)];
        assert_eq!(of(&mixed).0, "Menu music, Bricks and 1 more changed");
        assert_eq!(of(&[]).0, "Nothing changed");
    }
}
