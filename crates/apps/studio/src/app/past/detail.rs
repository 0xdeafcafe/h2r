//! What a saved entry changed: its rows by the thing they are of, each with
//! what it looked like before and after where the package kept that, and its
//! values.

use std::path::Path;
use std::sync::Arc;

use ::workspace::journal::back::{Holds, State};
use ::workspace::journal::{self, Change, FieldRow, Row};

use super::{level, says};
use super::{Art, KeptFile, Kind, Sides, TextRow, Thing, Value, Wave};
use crate::app::changes_history::line_diff;
use crate::app::field_addr::FieldPath;
use crate::app::field_says::{self, Angles};
use crate::app::frame::plural;
use crate::app::map_pack::Picture;
use crate::app::patch_store::{block_words, value_words};

/// Slices of a wave.
const PEAKS: usize = 600;
/// The longest side a kept picture is held at.
const SIDE: u32 = 2048;
/// What a file's own value is called.
const THE_FILE: &str = "The file";
/// How far to the right of the larger value a bar's end is.
const ROOM: f64 = 1.25;

/// A row's place in an entry: the change's id, and which of its rows.
pub(super) fn row_id(change: &Change, row: usize) -> String {
    format!("{}/{row}", change.id)
}

/// The things `changes` of package `package` did something to, each from how
/// it was before the first of them to how it was after the last. `state` is
/// how the package stands and `sha` reads one of its files, which say what is
/// back already. The files' own sides come later ([`sides_of_file`]).
pub(super) fn things(package: &str, changes: &[Change], state: Option<&State>, sha: &dyn Fn(&str) -> Option<String>) -> Vec<Thing> {
    let mut out: Vec<Thing> = Vec::new();
    // The value of each field, and the row that wrote it first.
    let mut fields: Vec<(&FieldRow, usize, usize)> = Vec::new();
    for change in changes {
        for (n, row) in change.rows.iter().enumerate() {
            let of = says::of_row(row);
            let at = match out.iter().position(|t| t.id == of.id) {
                Some(at) => at,
                None => {
                    out.push(Thing { id: of.id, name: of.name, kind: of.kind, package: package.to_owned(), ..Thing::default() });
                    out.len() - 1
                }
            };
            let thing = &mut out[at];
            let undone = state.is_some_and(|s| s.holds(row, sha) == Holds::Before);
            let id = row_id(change, n);
            match row {
                Row::File(file) => match &mut thing.file {
                    Some(kept) => {
                        kept.sides[1].clone_from(&file.after);
                        if let Some(value) = thing.values.iter_mut().find(|v| v.name == THE_FILE) {
                            value.id = format!("{},{id}", value.id);
                            value.is = size_words(file.size_after);
                            value.undone = undone;
                            continue;
                        }
                    }
                    None => thing.file = Some(KeptFile { name: file.file.clone(), sides: [file.before.clone(), file.after.clone()], read: false }),
                },
                // Changed twice, it is one value.
                Row::Field(field) => {
                    if let Some((first, of, value)) = fields.iter().find(|(f, of, _)| *of == at && f.patch == field.patch && f.field == field.field) {
                        let value = &mut out[*of].values[*value];
                        value.id = format!("{},{id}", value.id);
                        value.is = said(&field.key, &field.field, field.after.as_ref().or(field.disc.as_ref()));
                        value.share = scale(first.before.as_ref().or(first.disc.as_ref()), field.after.as_ref().or(field.disc.as_ref()));
                        value.undone = undone;
                        continue;
                    }
                    fields.push((field, at, thing.values.len()));
                }
                Row::Patch(_) | Row::Header(_) | Row::Item(_) => {}
            }
            thing.values.extend(values(row, &id, undone));
        }
    }
    for thing in &mut out {
        thing.note = note(thing);
    }
    // What can be seen comes first.
    out.sort_by_key(|t| t.file.as_ref().is_none_or(|f| !is_seen(&f.name)));
    out
}

fn note(thing: &Thing) -> String {
    match thing.file.as_ref().map(|f| f.sides.each_ref().map(Option::is_some)) {
        Some([false, true]) => "New".into(),
        Some([true, false]) => "Removed".into(),
        _ if thing.file.is_some() || thing.values.is_empty() => "Changed".into(),
        _ => plural(thing.values.len(), "value", "values"),
    }
}

/// Whether a file can be seen, heard or read by its lines.
fn is_seen(name: &str) -> bool {
    let known = ["png", "jpg", "jpeg", "wav", "flac", "yaml", "yml", "toml", "json"];
    known.contains(&says::extension(name).as_str()) || matches!(says::kind_of_file(name), Kind::Script | Kind::Words)
}

/// Drops what is as it was: changed, and changed back.
pub(super) fn drop_same(things: &mut Vec<Thing>) {
    for thing in things.iter_mut() {
        if thing.file.as_ref().is_none_or(|f| f.sides[0] == f.sides[1]) {
            thing.file = None;
            // Only what was joined of several is known to be so.
            thing.values.retain(|v| !(v.id.contains(',') && v.was == v.is));
        }
        thing.note = note(thing);
    }
    things.retain(|t| t.file.is_some() || !t.values.is_empty());
}

/// Whether value `value` is of the row `row` ([`row_id`]), or has it in it.
pub(super) fn is_of(value: &Value, row: &str) -> bool {
    value.id.split(',').any(|id| id == row)
}

fn size_words(bytes: Option<u64>) -> String {
    bytes.map_or_else(String::new, crate::app::dates::size_line)
}

fn value_words_of(v: Option<&serde_yaml_ng::Value>) -> String {
    v.map_or_else(String::new, value_words)
}

/// Field `path` of tag `key` as `v`, as its form writes it.
pub(super) fn said(key: &str, path: &str, v: Option<&serde_yaml_ng::Value>) -> String {
    let Some(v) = v else { return String::new() };
    serde_json::to_value(v).map_or_else(|_| value_words(v), |json| field_says::value(key, path, &json, Angles::Stored))
}

/// `row` as values: one of a field, one of each line of a whole patch.
fn values(row: &Row, id: &str, undone: bool) -> Vec<Value> {
    let words = value_words_of;
    let one = |name: String, was: String, is: String| Value { id: id.to_owned(), name, was, is, undone, ..Value::default() };
    match row {
        Row::Field(f) => {
            let was = f.before.as_ref().or(f.disc.as_ref());
            let is = f.after.as_ref().or(f.disc.as_ref());
            let share = scale(was, is);
            let [was, is] = [was, is].map(|v| said(&f.key, &f.field, v));
            vec![Value { share, ..one(field_words(&f.key, &f.field), was, is) }]
        }
        Row::Patch(p) => {
            if let (Some(a), Some(b)) = (&p.before, &p.after)
                && a.on != b.on
            {
                let on = |on: bool| if on { "on" } else { "off" }.to_owned();
                return vec![one("All of it".into(), on(a.on), on(b.on))];
            }
            let patch = p.after.as_ref().or(p.before.as_ref());
            let blocks = patch.into_iter().flat_map(|p| &p.block).map(|line| {
                let (list, what) = block_words(line);
                one(list, String::new(), what)
            });
            let held = |path: &str| p.before.as_ref().and_then(|b| b.set.iter().find(|l| l.path == path)).map(|l| &l.value);
            let sets = p.after.iter().flat_map(|a| &a.set).filter(|l| held(&l.path) != Some(&l.value)).map(|l| {
                let was = held(&l.path).or(l.from.as_ref());
                let said = |v| said(&p.key, &l.path, v);
                Value { share: scale(was, Some(&l.value)), ..one(field_words(&p.key, &l.path), said(was), said(Some(&l.value))) }
            });
            let mut out: Vec<Value> = blocks.chain(sets).collect();
            if out.is_empty() {
                let has = |there: bool| if there { "changed" } else { "as in the game" }.to_owned();
                out.push(one("All of it".into(), has(p.before.is_some()), has(p.after.is_some())));
            }
            // One patch goes back whole.
            if out.len() > 1 {
                for value in &mut out[1..] {
                    value.off = Some("It goes back with the first of these: they are one change".into());
                }
            }
            out
        }
        Row::Header(h) => vec![one(FieldPath::new(h.field.as_str()).words(), words(h.before.as_ref()), words(h.after.as_ref()))],
        Row::File(f) => {
            vec![one(THE_FILE.into(), size_words(f.size_before), size_words(f.size_after))]
        }
        Row::Item(i) => {
            let levels = |item: Option<&content::package::Item>| item.map_or_else(String::new, |i| crate::app::changes_history::levels(&i.maps, str::to_owned));
            vec![one("The levels it is in".into(), levels(i.before.as_ref()), levels(i.after.as_ref()))]
        }
    }
}

/// A field's path in words, without the element that is the thing itself.
/// The field has the name its form gives it.
pub(super) fn field_words(key: &str, path: &str) -> String {
    let label = field_says::Says::of(key, path).map(|says| says.label());
    let of = says::of_tag(key, path);
    let path = match of.id.split_once('#') {
        Some((_, element)) => path.strip_prefix(element).unwrap_or(path).trim_start_matches('.'),
        None => path,
    };
    match (label, path.rsplit_once('.')) {
        (Some(label), Some((lists, _))) => format!("{} \u{203a} {label}", FieldPath::new(lists).words()),
        (Some(label), None) => label,
        (None, _) => FieldPath::new(path).words(),
    }
}

/// Both numbers on one scale from nothing to a little past the larger.
pub(super) fn scale(was: Option<&serde_yaml_ng::Value>, is: Option<&serde_yaml_ng::Value>) -> Option<[f32; 2]> {
    let (was, is) = (was?.as_f64()?, is?.as_f64()?);
    let most = was.max(is) * ROOM;
    (was >= 0.0 && is >= 0.0 && most > 0.0).then(|| [was, is].map(|v| (v / most) as f32))
}

/// A file before and after, where it is one that can be seen, heard or
/// read, from what its package in `dir` kept.
pub(super) fn sides_of_file(dir: &Path, file: &KeptFile) -> Sides {
    let read = |sha: &Option<String>| sha.as_deref().map(|sha| journal::blob(dir, sha));
    let [before, after] = &file.sides;
    match (read(before).transpose(), read(after).transpose()) {
        (Ok(before), Ok(after)) => sides_in(&file.name, [before, after]),
        // One side was not kept: the other alone would say it is new.
        _ => Sides::None,
    }
}

/// Reads what changed in the level where `thing` is its document: its places
/// and values. Whether anything that stands in it did.
pub(super) fn read_level(dir: &Path, thing: &mut Thing) -> bool {
    let Some(file) = thing.file.as_ref().filter(|f| level::map_of(&f.name).is_some()) else { return false };
    let read = |sha: &Option<String>| sha.as_deref().map(|sha| journal::blob(dir, sha)).transpose();
    let [Ok(was), Ok(is)] = file.sides.each_ref().map(read) else { return false };
    let Some(changed) = level::changed(was.as_deref(), is.as_deref()) else { return false };
    (thing.places, thing.values, thing.note) = (changed.places, changed.values, changed.note);
    true
}

/// Takes what was read of the files of `things` before, as `was` has them:
/// what a journal kept goes by its hash, and does not change. A level's
/// document is read again, for its values say which of them are undone.
pub(super) fn read_before(things: &mut [Thing], was: &[Thing]) {
    for thing in things {
        let Some(file) = thing.file.as_mut().filter(|f| level::map_of(&f.name).is_none()) else { continue };
        let same = |old: &&Thing| old.id == thing.id && old.package == thing.package && old.file.as_ref().is_some_and(|f| f.read && f.name == file.name && f.sides == file.sides);
        if let Some(old) = was.iter().find(same) {
            thing.sides = old.sides.clone();
            file.read = true;
        }
    }
}

/// The file `name` before and after, by its bytes each time.
pub(super) fn sides_in(name: &str, bytes: [Option<Vec<u8>>; 2]) -> Sides {
    let kind = says::kind_of_file(name);
    let ext = says::extension(name);
    match (kind, ext.as_str()) {
        (_, "png" | "jpg" | "jpeg") => {
            let [before, after] = bytes.map(|b| b.and_then(|b| art(&b)));
            if before.is_none() && after.is_none() { Sides::None } else { Sides::Pictures { before, after, pixels: true, moved: Vec::new() } }
        }
        (Kind::Sound, "wav" | "flac") => {
            let [before, after] = bytes.map(|b| b.and_then(|b| wave(&b)));
            if before.is_none() && after.is_none() { Sides::None } else { Sides::Waves { before, after } }
        }
        (Kind::Script | Kind::Words, _) | (_, "yaml" | "yml" | "toml" | "json") => {
            let [before, after] = bytes.map(|b| b.map_or_else(|| Some(String::new()), |b| String::from_utf8(b).ok()));
            match (before, after) {
                (Some(before), Some(after)) => Sides::Text(text_rows(&line_diff(&before, &after))),
                _ => Sides::None,
            }
        }
        _ => Sides::None,
    }
}

/// A picture file's pixels.
pub(super) fn art(bytes: &[u8]) -> Option<Art> {
    let (width, height, rgba) = content::map_list::decode_image(bytes).ok()?;
    let picture = Picture { width: u32::try_from(width).ok()?, height: u32::try_from(height).ok()?, rgba };
    let large = picture.width.max(picture.height) > SIDE;
    Some(Arc::new(if large { crate::app::flat_picture::shrink(&picture, SIDE) } else { picture }))
}

/// How the place `row` wrote is now, by the last row that wrote it since,
/// and how it was before `row`.
pub(super) fn sides_of(row: &Row, since: Option<&Row>) -> [String; 2] {
    let now = since.and_then(|r| values(r, "", false).into_iter().next()).map(|v| v.is);
    let back = values(row, "", false).into_iter().next().map(|v| v.was).filter(|was| !was.is_empty());
    [now.unwrap_or_else(|| "Something else".into()), back.unwrap_or_else(|| "It was not there".into())]
}

/// The sound of `file` before (`side` 0) or after.
pub(super) fn sound(dir: &Path, file: &KeptFile, side: usize) -> Option<sound_edit::Wave> {
    let sha = file.sides.get(side)?.as_deref()?;
    sound_edit::Wave::import(&journal::blob(dir, sha).ok()?).ok()
}

/// The loudness of a sound file, its channels as one.
fn wave(bytes: &[u8]) -> Option<Wave> {
    let sound = sound_edit::Wave::import(bytes).ok()?;
    let share = |v: i16| f32::from(v) / 32_768.0;
    let peaks = sound.peaks(PEAKS.min(sound.frames())).into_iter().map(|side| side.map(share)).collect();
    Some(Wave { peaks, seconds: sound.duration_ms() as f32 / 1000.0 })
}

/// The lines of a difference (`+`, `-` or a space before each) beside each
/// other: what came stands beside what it came for.
fn text_rows(lines: &[String]) -> Vec<TextRow> {
    let (mut was, mut is) = (0, 0);
    let mut out: Vec<TextRow> = Vec::new();
    // The first row that went and has nothing beside it.
    let mut open = 0;
    for line in lines {
        let words = line.get(2..).unwrap_or_default().to_owned();
        match line.as_bytes().first() {
            Some(b'-') => {
                was += 1;
                out.push(TextRow { was: Some((was, words)), is: None });
            }
            Some(b'+') => {
                is += 1;
                match out.get_mut(open).filter(|row| row.is.is_none()) {
                    Some(row) => {
                        row.is = Some((is, words));
                        open += 1;
                    }
                    None => {
                        out.push(TextRow { was: None, is: Some((is, words)) });
                        open = out.len();
                    }
                }
            }
            _ => {
                (was, is) = (was + 1, is + 1);
                out.push(TextRow { was: Some((was, words.clone())), is: Some((is, words)) });
                open = out.len();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_changed_twice_is_one_value_from_the_first_to_the_last() {
        let change = |id: &str, before: Option<f64>, after: f64| {
            let row = FieldRow {
                patch: "p-0001".into(),
                key: "weap:objects\\rifle".into(),
                field: "damage".into(),
                maps: Default::default(),
                disc: Some(1.0.into()),
                before: before.map(Into::into),
                after: Some(after.into()),
            };
            Change { id: id.into(), name: String::new(), at: String::new(), by: "owner".into(), reverts: None, moved_from: None, moved_to: None, rows: vec![Row::Field(row)] }
        };
        let things = things("br", &[change("c-0001", None, 2.0), change("c-0002", Some(2.0), 4.0)], None, &|_| None);
        assert_eq!((things.len(), things[0].package.as_str(), things[0].note.as_str()), (1, "br", "1 value"));
        let value = &things[0].values[0];
        assert_eq!((value.id.as_str(), value.was.as_str(), value.is.as_str()), ("c-0001/0,c-0002/0", "1", "4"));
        assert!((value.share.unwrap()[0] - 0.2).abs() < 0.001);
        assert!(is_of(value, "c-0002/0") && !is_of(value, "c-0002/1"));

        let mut back = super::things("br", &[change("c-0001", None, 2.0), change("c-0002", Some(2.0), 1.0)], None, &|_| None);
        drop_same(&mut back);
        assert!(back.is_empty(), "it is as it was: {back:?}");
    }

    #[test]
    fn a_line_that_came_stands_beside_the_one_it_came_for() {
        let lines = ["  a", "- b", "- c", "+ B", "  d", "+ e"].map(str::to_owned);
        let rows = text_rows(&lines);
        let sides: Vec<_> = rows.iter().map(|r| (r.was.as_ref().map(|w| (w.0, w.1.as_str())), r.is.as_ref().map(|w| (w.0, w.1.as_str())))).collect();
        let same = [(Some((1, "a")), Some((1, "a"))), (Some((2, "b")), Some((2, "B"))), (Some((3, "c")), None), (Some((4, "d")), Some((3, "d"))), (None, Some((4, "e")))];
        assert_eq!(sides, same);
    }

    #[test]
    fn a_wave_file_is_its_loudness_and_its_length() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        for part in [&1u16.to_le_bytes()[..], &2u16.to_le_bytes(), &100u32.to_le_bytes(), &400u32.to_le_bytes(), &4u16.to_le_bytes(), &16u16.to_le_bytes()] {
            wav.extend(part);
        }
        wav.extend(b"data");
        wav.extend(200u32.to_le_bytes());
        wav.extend((0..100).flat_map(|n| if n % 2 == 0 { 16_384i16 } else { -8_192 }.to_le_bytes()));
        let wave = wave(&wav).unwrap();
        assert_eq!((wave.seconds, wave.peaks.len()), (0.5, 50), "fifty frames, a column each");
        assert_eq!(wave.peaks[0], [-0.25, 0.5]);
        assert!(super::wave(b"OggS").is_none());
    }

    #[test]
    fn a_number_is_drawn_on_a_scale_that_holds_both() {
        let [was, is] = scale(Some(&2.0.into()), Some(&8.0.into())).unwrap();
        assert!((was - 0.2).abs() < 0.001 && (is - 0.8).abs() < 0.001);
        assert!(scale(Some(&(-2.0).into()), Some(&8.0.into())).is_none());
        assert_eq!(field_words("scnr:a\\b", "crates[3].position.x"), "Position \u{203a} X");
    }

    #[test]
    fn a_file_that_is_the_same_is_not_read_again_after_a_save() {
        let file = |name: &str, after: &str, read| Some(KeptFile { name: name.into(), sides: [None, Some(after.into())], read });
        let thing = |file: Option<KeptFile>, sides| Thing { id: "a".into(), file, sides, ..Thing::default() };
        let was = [thing(file("notes.txt", "1", true), Sides::Text(Vec::new()))];
        let mut now = [thing(file("notes.txt", "1", false), Sides::None), thing(file("notes.txt", "2", false), Sides::None)];
        read_before(&mut now, &was);
        assert_eq!([&now[0], &now[1]].map(|t| t.file.as_ref().unwrap().read), [true, false]);
        assert_eq!((&now[0].sides, &now[1].sides), (&Sides::Text(Vec::new()), &Sides::None));
    }
}
