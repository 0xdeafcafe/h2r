//! What of a level's weather the original Xbox does not have, a row each
//! (docs/apps/studio/xbox-export.md, "What becomes of each thing"). The level's
//! own Halo 2 weather is in the map already (`crate::weather`): what it could
//! not take over of the document is told from the document beside it.
use std::io::{Read, Seek};

use level_weather::carried::{GROUP, ROOT, some};
use level_weather::{Carried, MOST};
use map::{FourCC, Map};
use tags::geometry::TagView;

use super::{Check, Fate, Place};

/// The weather `map` carries for this build. `None` for a map with none.
pub(crate) fn carried<R: Read + Seek>(map: &mut Map<R>) -> Option<Result<Carried, String>> {
    let tag = map.tags().iter().find(|t| t.group == FourCC(GROUP))?;
    let (id, address) = (tag.id, tag.location.as_ref()?.address);
    let mut read = || {
        let bytes = map.read_tag_bytes(id).map_err(|e| e.to_string())?;
        let view = TagView::new(&bytes, address);
        let root = view.at(0, ROOT).map_err(|e| e.to_string())?;
        let text = view.block(root, 0, 1).map_err(|e| e.to_string())?.concat();
        Carried::read(&text)
    };
    Some(read())
}

/// Says what of it stays behind.
pub(super) fn told<R: Read + Seek>(map: &mut Map<R>, check: &mut Check) {
    match carried(map) {
        None => {}
        Some(Ok(weather)) => rows(&weather, check),
        Some(Err(why)) => check.row(Fate::LeftOut, "Weather", why, Place::Map),
    }
}

fn rows(is: &Carried, check: &mut Check) {
    let mut row = |fate, what: &str, why: String| check.row(fate, what, why, Place::Map);
    let (weather, legacy) = (&is.weather, &is.legacy);
    let falls = legacy.falls.as_deref();
    match (falls, &legacy.why) {
        (Some(what), Some(why)) => row(Fate::LeftOut, &capital(what), why.clone()),
        (Some("ash"), None) => {
            let why = "Halo 2 has none: its sheets of blown specks fall in its place, in the ash's colour";
            row(Fate::Turned, "Ash", why.into());
        }
        (Some(what), None) => row(Fate::Turned, &capital(what), format!("Halo 2's own flat sheets of {what} fall in its place")),
        (None, _) => {}
    }
    for lighter in &legacy.left_out {
        let heavier = falls.unwrap_or("other");
        row(Fate::LeftOut, &capital(lighter), format!("a level has one kind of weather there, and the {heavier} is the heavier"));
    }
    if some(&weather.lightning.often) {
        row(Fate::LeftOut, "Lightning", "the original has none: no flash, and nothing lit by one".into());
        if weather.lightning.thunder {
            row(Fate::LeftOut, "Thunder", "it goes with the lightning".into());
        }
    }
    if weather.sound.is_some() {
        let why = "a part of a level has one sound behind it there, and keeps its own";
        row(Fate::LeftOut, "The sound of the weather", why.into());
    }
    if falls.is_some() && legacy.why.is_none() && some(&is.wind.gusts) {
        let why = "how hard they blow goes across; when they blow is the original's own";
        row(Fate::Turned, "Gusts", why.into());
    }
    let [found, kept] = legacy.dry;
    if found > kept {
        let why = format!("a part of a level has {MOST} at the most there: they are joined into {kept}, so some open ground beside them is dry too");
        row(Fate::Turned, &format!("{found} dry places"), why);
    }
}

/// `ash` as `Ash`.
fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use level_weather::Legacy;
    use map::build::{Block, TagPayload, TagSet};
    use sky_edit::Sky;

    use super::*;

    fn told_of(sky: &Sky, legacy: Legacy) -> Vec<String> {
        let mut check = Check::default();
        rows(&Carried::of(sky, legacy), &mut check);
        check.rows.iter().map(|r| r.line()).collect()
    }

    #[test]
    fn a_storm_of_ash_says_a_row_for_each_thing_that_stays_behind() {
        let mut sky = Sky::default();
        sky.weather.ash.amount = 0.8.into();
        sky.weather.rain.amount = 0.2.into();
        sky.weather.lightning.often = 5.0.into();
        sky.weather.sound = Some("sound\\invented".into());
        let legacy = Legacy { falls: Some("ash".into()), left_out: vec!["rain".into()], dry: [40, 32], why: None };
        let said = told_of(&sky, legacy.clone());
        let begins = [
            "Done another way: Ash. ",
            "Left out: Rain. ",
            "Left out: Lightning. ",
            "Left out: Thunder. ",
            "Left out: The sound of the weather. ",
            "Done another way: Gusts. ",
            "Done another way: 40 dry places. ",
        ];
        assert_eq!(said.len(), begins.len(), "{said:?}");
        for (line, begin) in said.iter().zip(begins) {
            assert!(line.starts_with(begin) && !line.ends_with('.') && line.is_ascii(), "{line}");
        }
        sky.weather.lightning.thunder = false;
        sky.wind.gusts = 0.0.into();
        assert_eq!(told_of(&sky, legacy).len(), begins.len() - 2);
        let none = Legacy { falls: Some("ash".into()), why: Some("the disc has none".into()), ..Legacy::default() };
        assert_eq!(told_of(&sky, none)[0], "Left out: Ash. The disc has none");
    }

    /// The export has none of the document in it, and no row of the tag's own.
    #[test]
    fn the_original_gets_only_its_own_kind() {
        let mut sky = Sky::default();
        sky.weather.lightning.often = 5.0.into();
        sky.weather.lightning.thunder = false;
        let mut set: TagSet = crate::xbox::tests::plain();
        set.add_group(FourCC(GROUP), None, None);
        let mut root = Block::zeroed(ROOT);
        root.data(0, Block::new(Carried::of(&sky, Legacy::default()).write().unwrap()));
        set.add_tag(FourCC(GROUP), level_weather::carried::PATH, TagPayload::Built(root)).unwrap();
        let made = crate::xbox::tests::made(&set);
        assert_eq!(made.check.lines().iter().filter(|l| l.starts_with("Left out")).count(), 1, "{:?}", made.check.lines());
        let map = Map::from_reader(std::io::Cursor::new(made.bytes.unwrap())).unwrap();
        assert!(map.tags().iter().all(|t| t.group != FourCC(GROUP)));
    }
}
