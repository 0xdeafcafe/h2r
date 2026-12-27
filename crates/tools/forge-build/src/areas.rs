//! What the areas and the shown flags of a built map need its flags'
//! labels for: which flags a document shows, and whether a hill with
//! corners has an area. Both are for the areas record
//! Studio saves in a map's tail (`forge_doc::tail`,
//! docs/formats/game-markers/gametype-markers.md, "Areas saved with a map").
//! A netgame flag has no bytes for an area or for being shown, so the
//! record carries them to the game that loads the map: it attaches each row
//! to its flag (`game::map_areas::attach`), so a match on the variant draws
//! the play form of every flag the document shows
//! (docs/formats/game-markers/gametype-marker-forms.md, "When a form shows").
use std::collections::BTreeMap;

use forge_doc::tail::Tail;
use forge_doc::{BlockKind, ForgeDoc, Label, Refusal, Resolved, builtin_label};
use game_markers::{Form, Kind};
use scenario_edit::Scenario;

use crate::Error;

const FLAGS: BlockKind = BlockKind::NetgameFlags;

/// Whether a flag labelled `text` has a play form to show: a flag whose
/// marker draws nothing in play (a drop, a base, a cover mark, a siege
/// line) has no use for the flag.
fn has_play_form(text: &str, area: bool) -> bool {
    let kind = if text == "hill_corner" {
        area.then(|| Kind::Hill(game_markers::Area::default()))
    } else {
        Kind::of_label(text)
    };
    kind.is_some_and(|k| {
        let mesh = k.mesh_in(Form::Play, [1.0; 3]);
        !mesh.lines.is_empty() || !mesh.tris.is_empty()
    })
}

/// The label of every netgame flag of the finished `scenario`: `doc`'s
/// own, or that of the flag's type.
pub(crate) fn labels(
    doc: &ForgeDoc,
    base_counts: &BTreeMap<BlockKind, u32>,
    scenario: &Scenario,
) -> Result<Vec<Option<Label>>, Error> {
    let own = doc.labels(base_counts)?;
    (0..scenario.block(FLAGS).len())
        .map(|index| {
            let mut own = own.active.iter();
            if let Some(l) = own.find(|l| l.block == FLAGS && l.index as usize == index) {
                return Ok(Some(l.label.clone()));
            }
            let flag_type = scenario
                .get(FLAGS, index, "type")
                .ok()
                .and_then(|v| v.as_int())
                .ok_or(scenario_edit::Error::Invalid("a netgame flag has no type"))?;
            Ok(u16::try_from(flag_type).ok().and_then(builtin_label))
        })
        .collect()
}

/// Refuse a hill of three flags or more, which are its corners, with an
/// area on one of them. The document's own areas passed this when it was
/// validated (`forge_doc::validate`), which does not see the base map's.
pub(crate) fn check_hills(labels: &[Option<Label>], tail: &Tail) -> Result<(), Error> {
    let mut hills = BTreeMap::new();
    for (index, label) in labels.iter().enumerate() {
        if let Some(label) = label
            && label.text == "hill_corner"
        {
            let (count, shaped) = hills.entry(label.number).or_insert((0, None));
            *count += 1;
            if tail.area(index as u32).is_some() {
                *shaped = Some(index);
            }
        }
    }
    match hills.into_values().find(|&(count, shaped)| count >= 3 && shaped.is_some()) {
        Some((_, Some(index))) => Err(Error::Document(Refusal::Area(format!(
            "a hill with corners takes no area, and netgame flag {index} of the map has one"
        )))),
        _ => Ok(()),
    }
}

/// Say in `tail`, which has `doc`'s areas over its base map's already, the
/// flags that `doc` shows, each with a play form to show, and those it
/// hides. A flag of the base map it says nothing of stays as the map was
/// saved. `resolved` is where the document's entries are, `labels` the
/// built map's flags ([`labels`]).
pub(crate) fn show(
    doc: &ForgeDoc,
    base_counts: &BTreeMap<BlockKind, u32>,
    resolved: &Resolved,
    labels: &[Option<Label>],
    tail: &mut Tail,
) -> Result<(), Error> {
    for (end, on) in doc.show_targets(base_counts)? {
        if let (false, Some(index)) = (on, resolved.index(end)) {
            tail.show(index, false);
        }
    }
    for index in doc.shown_flags(base_counts)? {
        let Some(label) = labels.get(index as usize) else { continue };
        let on = label.as_ref().is_some_and(|l| has_play_form(&l.text, tail.area(index).is_some()));
        tail.show(index, on);
    }
    Ok(())
}
