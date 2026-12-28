//! Tab-separated text for copying tables to other applications.

use super::{Clip, entry_position};
use scenario_edit::layout;

pub(super) fn export(clip: &Clip) -> String {
    match clip {
        Clip::Fields(group) => {
            let mut out = String::from("Field\tPath\tValue");
            for field in &group.fields {
                let value = match field.value.as_str() {
                    Some(text) => std::borrow::Cow::Borrowed(text),
                    None => std::borrow::Cow::Owned(field.value.to_string()),
                };
                row(&mut out, [&field.label, &field.path, value.as_ref()]);
            }
            out
        }
        Clip::Objects(objects) => {
            let mut out = String::from("Level\tPlacement\tTag\tX\tY\tZ");
            for object in objects {
                let tag = object
                    .palette
                    .as_ref()
                    .map(|tag| format!("{}:{}", tags::defs::fourcc_text(tag.group), tag.path));
                let [x, y, z] = entry_position(object.block, &object.entry)
                    .map(|p| p.map(coordinate))
                    .unwrap_or_default();
                row(
                    &mut out,
                    [
                        object.map.as_deref().unwrap_or_default(),
                        layout::block(object.block).label,
                        tag.as_deref().unwrap_or_default(),
                        &x,
                        &y,
                        &z,
                    ],
                );
            }
            out
        }
        _ => clip.to_text(),
    }
}

fn coordinate(value: f32) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        String::new()
    }
}

/// Keep each cell on one physical line and preserve readable tag paths.
fn row<const N: usize>(out: &mut String, cells: [&str; N]) {
    out.push('\n');
    append(out, &cells);
}

pub(crate) fn row_text(cells: &[&str]) -> String {
    if let [value] = cells {
        return (*value).to_owned();
    }
    let mut out = String::new();
    append(&mut out, cells);
    out
}

/// A selection can be one column wide. Even then an embedded newline
/// belongs to the cell, so it must not start another row.
pub(crate) fn table_text(rows: impl IntoIterator<Item = Vec<String>>) -> String {
    let mut out = String::new();
    for (index, row) in rows.into_iter().enumerate() {
        if index != 0 {
            out.push('\n');
        }
        append(&mut out, &row.iter().map(String::as_str).collect::<Vec<_>>());
    }
    out
}

fn append(out: &mut String, cells: &[&str]) {
    for (index, cell) in cells.iter().enumerate() {
        if index != 0 {
            out.push('\t');
        }
        for c in cell.chars() {
            match c {
                '\t' => out.push_str("\\t"),
                '\r' => out.push_str("\\r"),
                '\n' => out.push_str("\\n"),
                '\0' => out.push_str("\\0"),
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use map::FourCC;
    use scenario_edit::BlockKind;
    use serde_json::json;
    use tags::repo::TagKey;

    use super::*;

    #[test]
    fn a_grid_keeps_empty_rows_and_escapes_inside_one_column() {
        for (rows, expected) in [
            (vec![vec![""], vec!["a\nb"]], "\na\\nb"),
            (vec![vec!["a", "b"], vec!["c", ""]], "a\tb\nc\t"),
        ] {
            let rows = rows.into_iter().map(|row| row.into_iter().map(str::to_owned).collect());
            assert_eq!(table_text(rows), expected);
        }
    }

    #[test]
    fn a_single_value_is_verbatim_and_tables_keep_their_columns() {
        for (cells, text) in [
            (vec!["Résumé\t字\nline"], "Résumé\t字\nline"),
            (vec!["one", "", "two"], "one\t\ttwo"),
            (vec!["a\tb", "c\r\nd"], "a\\tb\tc\\r\\nd"),
        ] {
            assert_eq!(row_text(&cells), text);
        }
    }
    use crate::app::field_clip::{FieldClip, FieldsClip};
    use crate::app::interact::{Interact, ObjectClip, set_entry_position};

    #[test]
    fn copied_fields_export_one_row_per_field() {
        let clip = Clip::Fields(FieldsClip {
            group: "weap".into(),
            layout: "weapon".into(),
            fields: vec![
                FieldClip {
                    label: "Notes\tfield".into(),
                    path: "notes".into(),
                    kind: "Text/32".into(),
                    value: json!("café\r\n東京\t\0"),
                },
                FieldClip {
                    label: "Speed".into(),
                    path: "speed".into(),
                    kind: "Decimal number/4".into(),
                    value: json!(2.5),
                },
                FieldClip {
                    label: "Flags".into(),
                    path: "flags".into(),
                    kind: "Flags/4".into(),
                    value: json!(["loud", "quiet"]),
                },
            ],
        });
        let mut board = Interact::default();
        board.set(clip.clone());
        let text = board.take_outgoing().unwrap();
        assert_eq!(
            text,
            concat!(
                "Field\tPath\tValue\n",
                "Notes\\tfield\tnotes\tcafé\\r\\n東京\\t\\0\n",
                "Speed\tspeed\t2.5\n",
                "Flags\tflags\t[\"loud\",\"quiet\"]",
            ),
        );
        assert_eq!(board.take_outgoing(), None);
        assert!(board.external_clip(&text).is_none());
        assert_eq!(Clip::from_text(&text), Clip::Text(text.clone()));

        // Applying the review reads the envelope. A later clipboard read
        // still recognises the table that was originally exported.
        let transport = clip.to_text();
        board.sync_system(&transport);
        board.sync_system(&text.replace('\n', "\r\n"));
        assert_eq!(board.clip(), Some(&clip));
        assert_eq!(Clip::from_text(&transport), clip);
        assert_eq!(Clip::from_json(&clip.to_json()), Ok(clip));

        let external = text.replace("2.5", "3.5");
        board.sync_system(&external);
        assert_eq!(board.clip(), Some(&Clip::Text(external)));
    }

    #[test]
    fn placement_export_shows_the_tag_and_coordinates_in_selection_order() {
        let block = BlockKind::Weapons;
        let mut entry = vec![0; layout::block(block).stride as usize];
        set_entry_position(block, &mut entry, [1.0, -2.25, 3.0]);
        let clip = Clip::Objects(vec![
            ObjectClip {
                block,
                entry,
                map: Some("example".into()),
                palette: Some(TagKey::new(FourCC(*b"weap"), "objects\\test\\blaster")),
            },
            ObjectClip {
                block: BlockKind::Decals,
                entry: vec![0; 1],
                map: None,
                palette: None,
            },
        ]);
        let mut board = Interact::default();
        board.set(clip.clone());
        let text = board.take_outgoing().unwrap();
        assert_eq!(
            text,
            concat!(
                "Level\tPlacement\tTag\tX\tY\tZ\n",
                "example\tWeapons\tweap:objects\\test\\blaster\t1\t-2.25\t3\n",
                "\tDecals\t\t\t\t",
            ),
        );
        board.sync_system(&text);
        assert_eq!(board.clip(), Some(&clip));
        assert_eq!(Clip::from_text(&clip.to_text()), clip);
        assert_eq!(Clip::from_json(&clip.to_json()), Ok(clip));
    }

    #[test]
    fn non_finite_coordinates_are_blank() {
        let block = BlockKind::StartingLocations;
        let mut entry = vec![0; layout::block(block).stride as usize];
        set_entry_position(block, &mut entry, [f32::INFINITY, 0.0, f32::NAN]);
        let clip = Clip::Objects(vec![ObjectClip {
            block,
            entry,
            map: None,
            palette: None,
        }]);
        assert_eq!(
            export(&clip),
            "Level\tPlacement\tTag\tX\tY\tZ\n\tPlayer starting locations\t\t\t0\t",
        );
    }
}
