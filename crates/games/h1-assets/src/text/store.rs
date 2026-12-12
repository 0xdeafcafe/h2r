//! String lists into the tag store (docs/games/h1/asset-store.md, "Assets
//! into the store").
//!
//! A Halo 2 `unic` selects a row range of its map's locale table, which a
//! map builds as it goes. The stored `unic` is the tag with its English
//! range `[0, n)` and, as a resource no field names, the
//! [rows](rows_payload): each string's name (`<tag path>\<index>` for a
//! `ustr`, `<tag path>\<message name>` for an `hmt `) and text. The map
//! build mints the string IDs and appends the rows to its table, moving
//! the range (slice 6). An `hmt ` keeps its text with glyph substitutions
//! dropped: the level's own messages are converted with the scenario, and
//! its lists put with the level as `halo1\h1\<path>` carry the same rows
//! payload ([`crate::text::scenario::LevelText::unic_payloads`]).

use h1_map::Tag;
use h1_store::Refs;

use crate::store::{Ctx, Result, Stored};
use tag_writers::locales::unic_range;
use crate::text::h1::{Hmt, Ustr};

pub use tag_writers::locales::{place, rows_of, rows_payload};

fn put_rows(ctx: &mut Ctx<'_>, tag: &Tag, rows: Vec<(String, String)>) -> Result<Stored> {
    let key = ctx.key(tag, b"unic")?;
    if rows.iter().any(|(_, t)| t.chars().any(|c| c as u32 > 0xffff)) {
        return Err(ctx.fail(
            tag,
            "text has a character outside the Basic Multilingual Plane",
        ));
    }
    let c = unic_range(0, rows.len()).map_err(|e| ctx.fail(tag, e))?;
    let payload = rows_payload(&rows);
    ctx.put_converted(tag, key, &c, &Refs::new(), Some(&payload))
}

/// Converts the `ustr` `tag` and puts it as `halo1\<path>.unic`.
pub fn ustr_to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let list = Ustr::read(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    put_rows(ctx, tag, crate::text::convert::ustr_rows(&tag.name, &list))
}

/// Converts the `hmt ` `tag` and puts it as `halo1\<path>.unic`.
pub fn hmt_to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let list = Hmt::read(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    for (i, m) in list.messages.iter().enumerate() {
        if list.messages[..i].iter().any(|n| n.name == m.name) {
            return Err(ctx.fail(tag, format!("duplicate message name {:?}", m.name)));
        }
    }
    let rows = list
        .messages
        .iter()
        .map(|m| (format!("{}\\{}", tag.name, m.name), m.plain_text()))
        .collect();
    put_rows(ctx, tag, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::tests::{find, hmt_simple, scenario, synth_map, tag, ustr_tag};
    use h1_store::{LevelKind, Outcome, Source, SourceKind, Store};
    use tags::repo::{Body, TagSource, Value};

    fn source(kind: SourceKind, stem: &str) -> Source {
        Source {
            kind,
            stem: stem.into(),
            level: LevelKind::Multiplayer,
            file: None,
        }
    }

    #[test]
    fn a_string_list_is_a_unic_with_its_rows_as_payload() {
        let map = synth_map(vec![
            tag(b"scnr", "fixture", |_| scenario()),
            tag(b"ustr", "ui\\Test\\Words", |at| ustr_tag(&["one", "two"], at)),
            tag(b"hmt ", "ui\\test\\hud", |at| hmt_simple(&["a", "b", "c"], at)),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let src = source(SourceKind::Disc, "synth");
        let mut ctx = Ctx {
            store: &mut store,
            source: &src,
            map: &map,
        };
        let u = ustr_to_store(&mut ctx, find(&map, b"ustr")).unwrap();
        // Lower case, Halo 1's own path, the Halo 2 group of the output.
        assert_eq!(u.key.path, "halo1\\ui\\test\\words");
        assert_eq!(&u.key.group.0, b"unic");
        assert_eq!(u.outcome, Outcome::New);
        let h = hmt_to_store(&mut ctx, find(&map, b"hmt ")).unwrap();
        assert_eq!(h.key.path, "halo1\\ui\\test\\hud");

        let stored = TagSource::read(store.repo(), &u.key).unwrap().unwrap();
        let Body::Tree(t) = &stored.body else { panic!("alias") };
        // No reference at all: nothing outside the store is named.
        assert!(stored.references().is_empty());
        assert!(t.nodes[0].fields.iter().all(|(_, v)| !matches!(v, Value::Ref(_))));
        let payload = store.repo().raw_by_hash(&tags::repo::hex(&t.raws[0].hash)).unwrap();
        assert_eq!(
            rows_of(&payload).unwrap(),
            [
                ("ui\\Test\\Words\\0".to_string(), "one".to_string()),
                ("ui\\Test\\Words\\1".to_string(), "two".to_string()),
            ]
        );

        // The same list met again from another map is not stored twice.
        let src2 = source(SourceKind::Disc, "synth2");
        let mut ctx = Ctx {
            store: &mut store,
            source: &src2,
            map: &map,
        };
        let again = ustr_to_store(&mut ctx, find(&map, b"ustr")).unwrap();
        assert!(matches!(again.outcome, Outcome::Reused { variant: None }));
    }

    #[test]
    fn rows_survive_their_payload() {
        let rows = vec![
            ("a\\0".to_string(), "one".to_string()),
            ("a\\1".to_string(), String::new()),
        ];
        let p = rows_payload(&rows);
        assert_eq!(rows_of(&p), Some(rows));
        assert_eq!(rows_of(&p[..p.len() - 1]), None);
    }
}
