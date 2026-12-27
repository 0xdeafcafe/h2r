//! The op that adds one thing to a Forge document, as the palette places it.

use forge_doc::{BlockKind, Edit, F32, FieldWrite, Placement, TagKey as ForgeTag, Value as FieldValue};

pub(super) fn float(v: f64) -> Result<F32, String> {
    F32::new(v as f32).map_err(|e| e.to_string())
}

pub(super) fn position(at: [f32; 3]) -> Result<FieldValue, String> {
    let mut out = [float(0.0)?; 3];
    for (slot, v) in out.iter_mut().zip(at) {
        *slot = float(f64::from(v))?;
    }
    Ok(FieldValue::Vec3(out))
}

/// Adds a `tag` to `block` at `at`, turned `rotation` when it is given.
pub(super) fn add(
    block: BlockKind,
    tag: ForgeTag,
    at: [f32; 3],
    rotation: Option<[f32; 3]>,
) -> Result<Edit, String> {
    let spawner = block == BlockKind::NetgameEquipment;
    let mut fields = vec![
        FieldWrite {
            field: (if spawner { "item" } else { "palette index" }).into(),
            value: FieldValue::Tag(Some(tag)),
        },
        FieldWrite {
            field: "position".into(),
            value: position(at)?,
        },
    ];
    if let Some(rotation) = rotation {
        fields.push(FieldWrite {
            field: (if spawner { "orientation" } else { "rotation" }).into(),
            value: position(rotation)?,
        });
    }
    if spawner {
        let slots =
            forge_doc::games::encode(forge_doc::games::GameSet::ALL).map_err(|e| e.to_string())?;
        fields.extend(
            forge_doc::games::GAME_SLOTS
                .into_iter()
                .zip(slots)
                .map(|(field, n)| FieldWrite {
                    field: field.into(),
                    value: FieldValue::Int(n.into()),
                }),
        );
    }
    Ok(Edit::Placement(Placement::Add {
        block,
        like: None,
        fields,
    }))
}

/// The op that adds a spawner of `item` at `at` turned `rotation`, as the
/// palette places one ([`add`]): the game setup's supplies
/// (`game_setup::variant_doc`).
pub(crate) fn spawner_add(item: ForgeTag, at: [f32; 3], rotation: [f32; 3]) -> Result<Edit, String> {
    add(BlockKind::NetgameEquipment, item, at, Some(rotation))
}
