//! Every colour of a tag or of the open level, and how each is written
//! again.
//!
//! | Where | How it is kept | Written as |
//! |---|---|---|
//! | A colour field of a tag | the screen's numbers, or light where its definition says so | the field's bytes |
//! | A colour stop of a tag's function | the screen's numbers | the function's bytes, once for all its stops |
//! | The level's own sky and fog | linear light, with keys over the day | one op for each dial, with all its keys |
//! | The level's own water | linear light | one op for each look and each water |
//!
//! A colour that is to be what it was is written as the very bytes it had.

use std::collections::BTreeMap;

use map::TagId;
use sky_edit::Worth;
use tags::registry::FieldView;

use crate::app::tag_doc::TagBytes;
use crate::app::{App, TagDoc, tag_api};
use crate::fields::{colour as form, curve, find};
use crate::fields::row::Link;
use crate::play::issues::IssueIndex;
use crate::ui::kit::colour::{Colour, Kept};

/// The tags an effect is drawn with, whose colours are its own.
const OF_EFFECT: [&[u8; 4]; 5] = [b"prt3", b"PRTM", b"cont", b"ligh", b"deca"];
/// The level's tags that colour it: its lights, and with no sky of its own
/// also the sky and the fog it was built with.
const LIGHTS: &[u8; 4] = b"ligh";
const AIR: [&[u8; 4]; 2] = [b"sky ", b"fog "];

/// Where a colour is kept.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    /// The bytes at an address, in a form.
    Field { tag: TagId, at: u32, form: FieldView, kept: Kept },
    /// The `n`th stop of the function whose data reference is at `data`.
    Stop { tag: TagId, data: u32, n: usize },
    /// A dial of the level's sky, the one of the key at an hour.
    Sky { dial: String, key: Option<f64> },
    /// A look of the level's water, by its name.
    Look(String),
    /// Under a water, by its id; the level's own with none.
    Under(Option<String>),
}

/// What was there when it was found.
#[derive(Clone, Debug, PartialEq)]
enum Was {
    Bytes(Vec<u8>),
    Word(u32),
    Light([f32; 3]),
}

/// One colour.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub place: Place,
    pub name: String,
    /// What it is a part of.
    pub group: String,
    pub colour: Colour,
    /// How many times stronger than white it can be.
    pub most: f32,
    was: Was,
}

/// Whether the words over a function say it is a colour's.
fn says_colour<'a>(mut words: impl Iterator<Item = &'a str>) -> bool {
    words.any(|w| {
        let w = w.to_ascii_lowercase();
        ["colour", "color", "tint"].iter().any(|c| w.contains(c))
    })
}

/// The colours of `tag`, in the order its fields are shown, and with an
/// effect's those of the tags it is drawn with.
pub(crate) fn of_tag(doc: &TagDoc, tag: TagId) -> Vec<Found> {
    let mut out = one_tag(doc, tag, None);
    if doc.tag(tag).is_some_and(|t| t.group.0 == *b"effe") {
        let mut drawn: Vec<TagId> = Vec::new();
        for link in doc.tag_refs(tag, None).links {
            let of = doc.tag(link.tag).is_some_and(|t| OF_EFFECT.contains(&&t.group.0));
            if of && !drawn.contains(&link.tag) {
                drawn.push(link.tag);
            }
        }
        for tag in drawn {
            out.extend(one_tag(doc, tag, Some(&tag_api::display_name(doc, tag))));
        }
    }
    out
}

fn one_tag(doc: &TagDoc, tag: TagId, called: Option<&str>) -> Vec<Found> {
    let Ok(found) = find::find(doc, tag, "", Link::Off, IssueIndex::empty(), "", false, true) else { return Vec::new() };
    let mut out = Vec::new();
    for hit in &found.hits {
        let row = &hit.row;
        let words = |key: &str| row[key].as_str().unwrap_or_default();
        if row["colour"].is_null() && row["function"].is_null() {
            continue;
        }
        let Ok((element, _, field)) = tag_api::resolve(doc, tag, words("path")) else { continue };
        let at = element + field.offset;
        let group = called.into_iter().chain(hit.breadcrumbs.iter().map(String::as_str)).collect::<Vec<_>>().join(", ");
        let name = words("label").to_owned();
        if let Some(form) = form::form(&field) {
            let Some(bytes) = doc.read(tag, at, form::width(form) as u32) else { continue };
            let kept = form::kept(&field);
            let colour = form::seen(form, kept, &bytes);
            let most = form::most(form).max(colour.strength);
            out.push(Found { place: Place::Field { tag, at, form, kept }, name, group, colour, most, was: Was::Bytes(bytes) });
        } else if says_colour(std::iter::once(&*name).chain(hit.breadcrumbs.iter().map(String::as_str)))
            && let Ok((_, _, f)) = curve::function(doc, tag, at)
            && !f.is_raw_output()
        {
            let (_, stops) = f.colour_stops();
            let many = stops.len() > 1;
            for (n, word) in stops.into_iter().enumerate() {
                let colour = form::seen(FieldView::Argb8, Kept::Screen, &word.to_le_bytes());
                let name = if many { format!("{name}, stop {}", n + 1) } else { name.clone() };
                let place = Place::Stop { tag, data: at, n };
                out.push(Found { place, name, group: group.clone(), colour, most: 1.0, was: Was::Word(word) });
            }
        }
    }
    out
}

/// `sun.colour` as `Sun`, `sky.top` as `Sky top`.
fn dial_words(dial: &str) -> String {
    let words = dial.strip_suffix(".colour").unwrap_or(dial).replace(['.', '-', '_'], " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn clock(hour: f64) -> String {
    let minutes = (hour * 60.0).round() as u32;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn of_light(place: Place, name: String, group: &str, raw: [f32; 3], most: f32) -> Found {
    let [r, g, b] = raw;
    let colour = Kept::Light.read([r, g, b, 1.0]);
    Found { place, name, group: group.to_owned(), colour, most: most.max(colour.strength), was: Was::Light(raw) }
}

/// The colours of the open level: its own sky, fog and water where it has
/// them, the ones it was built with where it has not, and its lights.
pub(crate) fn of_level(app: &App) -> Vec<Found> {
    const SKY: &str = "Sky and weather";
    const WATER: &str = "Water";
    let mut out = Vec::new();
    if let Some(sky) = app.level_sky() {
        for dial in sky.dials(0.0) {
            if !matches!(dial.worth, Worth::Colour(_)) {
                continue;
            }
            let Some(value) = sky.colour(&dial.name) else { continue };
            let name = dial_words(&dial.name);
            match value.curve() {
                None => out.push(of_light(Place::Sky { dial: dial.name, key: None }, name, SKY, value.at(0.0), form::STRONGEST)),
                Some(curve) => out.extend(curve.keys().iter().map(|key| {
                    let place = Place::Sky { dial: dial.name.clone(), key: Some(key.at) };
                    of_light(place, format!("{name}, {}", clock(key.at)), SKY, key.value, form::STRONGEST)
                })),
            }
        }
    }
    if let Some(water) = app.level_water() {
        let mut looks: Vec<&str> = std::iter::once(&*water.level.look).chain(water.bodies.iter().map(|b| &*b.look)).collect();
        looks.sort_unstable();
        looks.dedup();
        for look in looks.into_iter().filter_map(|name| water.look(name)) {
            out.push(of_light(Place::Look(look.name.clone()), dial_words(&look.name), WATER, look.colour, 1.0));
        }
        out.push(of_light(Place::Under(None), "Under the water level".into(), WATER, water.level.under.colour, 1.0));
        for body in &water.bodies {
            let name = format!("Under {}", body.id);
            out.push(of_light(Place::Under(Some(body.id.clone())), name, WATER, body.under.colour, 1.0));
        }
    }
    let doc = &app.tags;
    let own_sky = app.level_sky().is_some();
    for tag in doc.tags() {
        let air = AIR.contains(&&tag.group.0);
        if !(tag.group.0 == *LIGHTS || air && !own_sky) {
            continue;
        }
        let part = if air { SKY } else { "Lights" };
        let called = tag_api::display_name(doc, tag.id);
        out.extend(one_tag(doc, tag.id, None).into_iter().map(|found| {
            let name = if found.group.is_empty() { format!("{called}, {}", found.name) } else { format!("{called}, {}, {}", found.group, found.name) };
            Found { name, group: part.to_owned(), ..found }
        }));
    }
    out
}

/// What has to be written for colours to be others.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Writes {
    pub sky: Vec<sky_edit::Op>,
    pub water: Vec<water_edit::Op>,
    pub tags: Vec<TagBytes>,
}

impl Found {
    /// Why the field or the function cannot be changed in the open tag document.
    #[cfg(not(feature = "native"))]
    pub(super) fn write_refusal(&self, doc: &TagDoc) -> Option<String> {
        match &self.place {
            Place::Field { tag, at, form, .. } => doc.write_refusal(*tag, *at, form::width(*form) as u32, false),
            Place::Stop { tag, data, .. } => match curve::function(doc, *tag, *data) {
                Ok((len, at, _)) => doc.write_refusal(*tag, at, len, false),
                Err(why) => Some(why),
            },
            _ => None,
        }
    }

    /// The light `c` is kept as here: what was there for the colour it was.
    fn light(&self, was: [f32; 3], c: Colour) -> [f32; 3] {
        let [r, g, b] = was;
        let [r, g, b, _] = Kept::Light.put([r, g, b, 1.0], c);
        [r, g, b]
    }
}

/// The writes that make each of `to` the colour beside it. One place is
/// written once, however many of its colours change.
pub(crate) fn writes(app: &App, doc: &TagDoc, to: &[(&Found, Colour)]) -> Result<Writes, String> {
    const GONE: &str = "what these colours are of was taken away: open them again";
    let mut out = Writes::default();
    let mut functions = BTreeMap::new();
    let mut dials = BTreeMap::new();
    let mut water = app.level_water().cloned();
    let (mut looks, mut level, mut bodies) = (BTreeMap::new(), false, Vec::new());
    for (found, c) in to {
        match (&found.place, &found.was) {
            (Place::Field { tag, at, form, kept }, Was::Bytes(was)) => out.tags.push((*tag, *at, form::stored(*form, *kept, *c, was))),
            (Place::Stop { tag, data, n }, Was::Word(was)) => {
                let key = (tag.0, *data);
                if !functions.contains_key(&key) {
                    let (_, start, f) = curve::function(doc, *tag, *data)?;
                    functions.insert(key, (start, f));
                }
                let (_, f) = functions.get_mut(&key).ok_or(GONE)?;
                let bytes = form::stored(FieldView::Argb8, Kept::Screen, *c, &was.to_le_bytes());
                let word = u32::from_le_bytes(bytes.try_into().map_err(|_| GONE)?);
                f.set_colour_stop(*n, word).map_err(|e| e.to_string())?;
            }
            (Place::Sky { dial, key }, Was::Light(was)) => {
                if !dials.contains_key(dial) {
                    dials.insert(dial.clone(), app.level_sky().and_then(|sky| sky.colour(dial)).ok_or(GONE)?);
                }
                let value = dials.get_mut(dial).ok_or(GONE)?;
                value.set(key.unwrap_or(0.0), found.light(*was, *c)).map_err(|e| e.to_string())?;
            }
            (Place::Look(name), Was::Light(was)) => {
                let mut look = water.as_ref().and_then(|w| w.look(name)).ok_or(GONE)?;
                look.colour = found.light(*was, *c);
                looks.insert(name.clone(), look);
            }
            (Place::Under(id), Was::Light(was)) => {
                let water = water.as_mut().ok_or(GONE)?;
                let under = match id {
                    None => {
                        level = true;
                        &mut water.level.under
                    }
                    Some(id) => {
                        bodies.push(id.clone());
                        &mut water.bodies.iter_mut().find(|b| b.id == *id).ok_or(GONE)?.under
                    }
                };
                under.colour = found.light(*was, *c);
            }
            _ => return Err(GONE.into()),
        }
    }
    out.tags.extend(functions.into_iter().map(|((tag, _), (start, f))| (TagId(tag), start, f.to_bytes())));
    out.sky = dials.into_iter().map(|(name, value)| sky_edit::Op::Colour { name, value }).collect();
    // A look that is a preset's, unchanged, stays the preset's.
    let own = |look: &water_edit::Look| app.level_water().and_then(|w| w.look(&look.name)).as_ref() != Some(look);
    out.water = looks.into_values().filter(own).map(|look| water_edit::Op::PutLook { look, at: None }).collect();
    if let Some(water) = water {
        if level {
            out.water.push(water_edit::Op::Level { level: water.level.clone() });
        }
        out.water.extend(water.bodies.iter().filter(|b| bodies.contains(&b.id)).map(|b| water_edit::Op::Put { body: b.clone(), at: None }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dial_is_called_by_what_it_colours() {
        assert_eq!(dial_words("sun.colour"), "Sun");
        assert_eq!(dial_words("sky.top"), "Sky top");
        assert_eq!(dial_words("clouds-1.tint"), "Clouds 1 tint");
        assert_eq!(clock(6.5), "06:30");
    }

    #[test]
    fn a_function_is_a_colour_s_when_its_words_say_so() {
        assert!(says_colour(["Data", "Tint colour"].into_iter()));
        assert!(says_colour(std::iter::once("color")));
        assert!(!says_colour(["Data", "Scale"].into_iter()));
    }

    #[test]
    fn a_staged_sheet_keeps_only_changed_rows_of_its_own() {
        let source = |name: &str| of_light(Place::Sky { dial: name.into(), key: None }, name.into(), "Sky", [0.5; 3], 1.0);
        let items = [source("sun"), source("fog"), source("clouds")];
        let blue = Colour::plain([0.0, 0.0, 1.0]);
        let to = [("0".to_owned(), items[0].colour), ("1".to_owned(), blue), ("p12".to_owned(), blue), ("10".to_owned(), blue)];
        assert_eq!(super::super::sheet::picked_changes(&items, &to), vec![(&items[1], blue)]);
    }

    #[test]
    fn light_that_is_to_be_what_it_was_is_so_to_the_bit() {
        let raw = [0.123_456_7, 3.7, 0.000_9];
        let found = of_light(Place::Sky { dial: "sky.top".into(), key: None }, String::new(), "", raw, 16.0);
        assert_eq!(found.light(raw, found.colour), raw);
        assert_ne!(found.light(raw, Colour::plain([1.0, 0.0, 0.0])), raw);
    }
}
