//! Saving an individual document field with its map scope.

use std::collections::BTreeSet;

use super::*;

/// Save one named field and its map selection together as a portable edits item.
pub(crate) fn put_field_patch(
    data: &Path,
    id: &str,
    name: Option<&str>,
    edit: ::workspace::TagEdit,
    mut maps: Maps,
) -> Res {
    match &mut maps {
        Maps::Scope(MapScope::All) => {}
        Maps::Names(names) if !names.is_empty() => {
            names.iter_mut().for_each(|n| n.make_ascii_lowercase());
            names.sort();
            names.dedup();
        }
        _ => {
            return Err(Params(
                "maps must be all or a nonempty list of map names".into(),
            ));
        }
    }
    let [line] = edit.set.as_slice() else {
        return Err(Params("a field patch needs exactly one set line".into()));
    };
    let field = &line.path;
    let text = ::workspace::edits_text(std::slice::from_ref(&edit)).map_err(Refused)?;
    let suggested = format!("patches/{}.yaml", crate::app::edit_target::slug_of(field));
    let (source, index) = if let Some(name) = name {
        let item = Item {
            kind: Kind::Edits,
            source: Some(suggested.clone()),
            inputs: Vec::new(),
            tag: Some(edit.tag.clone()),
            maps: maps.clone(),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        };
        new_with_item(data, id, name, Some((item.clone(), text.as_bytes())))?;
        journal_file(id, &local_dir(data, id)?, &suggested, Some(item), None, Some(text.as_bytes()))?;
        (suggested, 0)
    } else {
        let (loaded, dir) = loaded_local(data, id)?;
        // An imported package can use any source filename. Identify the patch
        // by the tag, field and map selection recorded in the item itself.
        let mut origin = None;
        for item in &loaded.package.manifest.items {
            if item.kind != Kind::Edits
                || item.tag.as_deref() != Some(&edit.tag)
                || !same_maps(&item.maps, &maps)
            {
                continue;
            }
            let Some(source) = item.source.as_ref() else {
                continue;
            };
            let bytes = loaded
                .files
                .get(source)
                .ok_or_else(|| Refused(format!("missing {source}")))?;
            let previous = ::workspace::parse_edits(
                std::str::from_utf8(bytes).map_err(|e| Refused(format!("{source}: {e}")))?,
            )
            .map_err(|e| Refused(format!("{source}: {}", e.why)))?;
            if let [(line, _)] = previous.as_slice()
                && line.tag == edit.tag
                && line.was.is_none()
                && line.block.is_empty()
                && matches!(line.set.as_slice(), [set] if set.path == *field)
            {
                origin = Some(dir.join(source));
            }
        }
        let (path, index) = put_source(
            data,
            id,
            Kind::Edits,
            origin.as_deref(),
            &suggested,
            Some((edit.tag.clone(), maps.clone())),
            text.as_bytes(),
        )?;
        (
            path.strip_prefix(&dir)
                .expect("package source")
                .to_string_lossy()
                .into_owned(),
            index,
        )
    };
    Ok(
        json!({"id": id, "item": index, "source": source, "tag": edit.tag, "path": field, "maps": maps}),
    )
}

fn same_maps(a: &Maps, b: &Maps) -> bool {
    match (a, b) {
        (Maps::Names(a), Maps::Names(b)) => {
            let names = |v: &[String]| {
                v.iter()
                    .map(|n| n.to_ascii_lowercase())
                    .collect::<BTreeSet<_>>()
            };
            names(a) == names(b)
        }
        _ => a == b,
    }
}
