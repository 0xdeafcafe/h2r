//! The file of a looping sound a package adds: a `tag` item's
//! ([`crate::tagitem`]), `<name>.lsnd.yaml`. A sound editor reads it, changes
//! what it knows and writes it back with everything else it says.
//!
//! ```yaml
//! block:
//!   - {path: tracks, op: add}
//! fields:
//!   tracks[0].fade_out: 0.2
//!   tracks[0].sound_in: 'snd!:sounds\hum_start'
//!   tracks[0].sound_loop: 'snd!:sounds\hum_loop'
//! ```
//!
//! The sounds it names are in the map by then: the level's, or `sound` items
//! before it.
use serde_yaml_ng::{Mapping, Value};

/// What a source of one ends with.
pub const EXTENSION: &str = ".lsnd.yaml";
/// The tracks the engine plays of one (`sim_sound::looping::TRACKS`).
pub const MOST_TRACKS: usize = 3;
pub const TRACKS: &str = "tracks";
/// The sounds heard now and then while it plays.
pub const DETAILS: &str = "detail_sounds";
/// The sounds of a track in the order of the engine's segments
/// (`sim_sound::looping::Segment`).
pub const SOUNDS: [&str; 7] = [
    "sound_in",
    "sound_loop",
    "sound_out",
    "sound_alternate_transition_in",
    "sound_alternate_loop",
    "sound_alternate_transition_out",
    "sound_alternate_out",
];

const BLOCK: &str = "block";
const FIELDS: &str = "fields";
const SND: &str = "snd!:";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoopFile(Mapping);

impl LoopFile {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let file: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        let Value::Mapping(file) = file else { return Err("it is not a tag's file".into()) };
        // How many rows it has is then the other's to say.
        if file.get("like").is_some_and(|v| !v.is_null()) {
            return Err("it is made like another looping sound: change it on its tag".into());
        }
        Ok(Self(file))
    }

    pub fn text(&self) -> Result<String, String> {
        serde_yaml_ng::to_string(&self.0).map_err(|e| e.to_string())
    }

    /// How many rows its `list` has.
    pub fn rows(&self, list: &str) -> usize {
        let lines = self.0.get(BLOCK).and_then(Value::as_sequence);
        lines.into_iter().flatten().filter(|l| l.get("path").and_then(Value::as_str) == Some(list)).fold(0usize, |n, l| match l.get("op").and_then(Value::as_str) {
            Some("add") => n + 1,
            Some("remove") => n.saturating_sub(1),
            _ => n,
        })
    }

    /// Gives its `list` rows until it has `rows`.
    pub fn grow(&mut self, list: &str, rows: usize) {
        let more = rows.saturating_sub(self.rows(list));
        if more == 0 {
            return;
        }
        let mut row = Mapping::new();
        row.insert("path".into(), list.into());
        row.insert("op".into(), "add".into());
        let lines = self.0.entry(BLOCK.into()).or_insert_with(|| Value::Sequence(Vec::new()));
        if !lines.is_sequence() {
            *lines = Value::Sequence(Vec::new());
        }
        if let Value::Sequence(lines) = lines {
            lines.extend(std::iter::repeat_n(Value::Mapping(row), more));
        }
    }

    /// Takes row `n` out of its `list`, with all it says of it, and calls
    /// those after it one less. The list has `before` rows without the file,
    /// which are not its to take out.
    pub fn take_row(&mut self, list: &str, before: usize, n: usize) {
        let Some(own) = n.checked_sub(before).filter(|own| *own < self.rows(list)) else { return };
        let adds = |l: &Value| l.get("path").and_then(Value::as_str) == Some(list) && l.get("op").and_then(Value::as_str) == Some("add");
        if let Some(Value::Sequence(lines)) = self.0.get_mut(BLOCK) {
            if let Some(at) = lines.iter().enumerate().filter(|(_, l)| adds(l)).map(|(i, _)| i).nth(own) {
                lines.remove(at);
            }
            lines.retain_mut(|l| {
                let Some(path) = l.get("path").and_then(Value::as_str) else { return true };
                let Some(path) = without_row(path, list, n) else { return false };
                l["path"] = path.into();
                true
            });
            if lines.is_empty() {
                self.0.remove(BLOCK);
            }
        }
        if let Some(Value::Mapping(fields)) = self.0.get_mut(FIELDS) {
            let kept = std::mem::take(fields).into_iter().filter_map(|(path, value)| match path.as_str() {
                Some(field) => Some((without_row(field, list, n)?.into(), value)),
                None => Some((path, value)),
            });
            *fields = kept.collect();
        }
    }

    /// What it sets the field at `path` to.
    pub fn get(&self, path: &str) -> Option<&Value> {
        self.0.get(FIELDS)?.get(path)
    }

    pub fn put(&mut self, path: &str, value: impl Into<Value>) {
        let fields = self.0.entry(FIELDS.into()).or_insert_with(|| Value::Mapping(Mapping::new()));
        if !fields.is_mapping() {
            *fields = Value::Mapping(Mapping::new());
        }
        if let Value::Mapping(fields) = fields {
            fields.insert(path.into(), value.into());
        }
    }

    /// The fields it sets, in their order.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        let fields = self.0.get(FIELDS).and_then(Value::as_mapping);
        fields.into_iter().flatten().filter_map(|(path, value)| Some((path.as_str()?, value)))
    }

    /// The two numbers it sets the field at `path` to.
    pub fn pair(&self, path: &str) -> Option<[f64; 2]> {
        match self.get(path)?.as_sequence()?.as_slice() {
            [a, b] => Some([a.as_f64()?, b.as_f64()?]),
            _ => None,
        }
    }

    /// Has the field at `path` name no tag.
    pub fn put_none(&mut self, path: &str) {
        self.put(path, Value::Null);
    }

    /// Leaves the field at `path` as it is without this file.
    pub fn leave(&mut self, path: &str) {
        if let Some(Value::Mapping(fields)) = self.0.get_mut(FIELDS) {
            fields.remove(path);
        }
    }

    /// The path of the sound that the field at `path` names.
    pub fn sound(&self, path: &str) -> Option<&str> {
        self.get(path)?.as_str()?.strip_prefix(SND)
    }

    pub fn put_sound(&mut self, path: &str, sound: &str) {
        self.put(path, format!("{SND}{sound}"));
    }
}

/// What `path` is once row `n` of `list` is gone; none when it is of that
/// row.
fn without_row(path: &str, list: &str, n: usize) -> Option<String> {
    let of = path.strip_prefix(list).and_then(|p| p.strip_prefix('[')).and_then(|p| p.split_once(']'));
    match of.and_then(|(at, rest)| Some((at.parse::<usize>().ok()?, rest))) {
        Some((at, _)) if at == n => None,
        Some((at, rest)) if at > n => Some(format!("{list}[{}]{rest}", at - 1)),
        _ => Some(path.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_taken_out_moves_those_after_it_up() {
        let mut file = LoopFile::default();
        file.grow(TRACKS, 2);
        file.grow(DETAILS, 1);
        for n in 0..3 {
            file.put(&format!("{TRACKS}[{n}].fade_out"), n as f64);
        }
        file.put_sound("detail_sounds[2].sound", r"sounds\drip");
        let whole = file.clone();
        // The level has one of its own: only the other two are the file's.
        file.take_row(TRACKS, 1, 0);
        file.take_row(TRACKS, 1, 3);
        assert_eq!(file, whole);
        file.take_row(TRACKS, 1, 1);
        assert_eq!((file.rows(TRACKS), file.rows(DETAILS)), (1, 1));
        let fields: Vec<_> = file.fields().map(|(path, value)| (path, value.as_f64())).collect();
        assert_eq!(fields, [("tracks[0].fade_out", Some(0.0)), ("tracks[1].fade_out", Some(2.0)), ("detail_sounds[2].sound", None)]);
        file.take_row(TRACKS, 1, 1);
        file.take_row(DETAILS, 0, 0);
        assert!(file.text().unwrap().starts_with("fields:"), "no list has rows of it");
    }

    #[test]
    fn what_it_does_not_know_stays() {
        let text = "block:\n- {path: tracks, op: add}\nfields:\n  flags: 4\n  tracks[0].gain: -3.0\n";
        let mut file = LoopFile::parse(text).unwrap();
        assert_eq!((file.rows(TRACKS), file.rows("detail_sounds")), (1, 0));
        file.grow(TRACKS, 2);
        file.grow(TRACKS, 1);
        file.put_sound("tracks[1].sound_loop", r"sounds\hum_loop");
        file.put("tracks[1].fade_out", 0.2);
        let back = LoopFile::parse(&file.text().unwrap()).unwrap();
        assert_eq!(back, file);
        assert_eq!((back.rows(TRACKS), back.sound("tracks[1].sound_loop")), (2, Some(r"sounds\hum_loop")));
        assert_eq!(back.get("flags").and_then(Value::as_u64), Some(4));
        assert_eq!(back.get("tracks[0].gain").and_then(Value::as_f64), Some(-3.0));
        file.put_none("tracks[1].sound_loop");
        assert_eq!((file.sound("tracks[1].sound_loop"), file.get("tracks[1].sound_loop").is_some()), (None, true));
        file.leave("tracks[1].sound_loop");
        assert_eq!(file.get("tracks[1].sound_loop"), None);
        file.put("distance_bounds", vec![1.0, 20.0]);
        assert_eq!(file.pair("distance_bounds"), Some([1.0, 20.0]));
        let fields: Vec<&str> = file.fields().map(|f| f.0).collect();
        assert_eq!(fields, ["flags", "tracks[0].gain", "tracks[1].fade_out", "distance_bounds"]);
    }

    #[test]
    fn one_made_like_another_is_not_guessed_at() {
        assert!(LoopFile::parse("like: 'lsnd:sound\\hum'\n").unwrap_err().contains("like another"));
        assert_eq!(LoopFile::parse("").unwrap(), LoopFile::default());
    }
}
