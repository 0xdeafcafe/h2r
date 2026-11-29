//! Palette edits validate, enter undo history and reach the own game as one batch.
use super::*;
use forge_doc::{Captured, FieldWrite, Group, Prefab};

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
            forge::props::GAME_SLOTS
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

struct Batch {
    last: u32,
    ops: Vec<Op>,
}

impl Batch {
    fn push(&mut self, edit: Edit) -> Result<Endpoint, String> {
        self.last = self
            .last
            .checked_add(1)
            .ok_or("Forge operation IDs exhausted")?;
        let id = OpId(self.last);
        self.ops.push(Op { id, edit });
        Ok(Endpoint::Added(id))
    }

    fn object(
        &mut self,
        block: BlockKind,
        tag: ForgeTag,
        at: [f32; 3],
        rotation: [f32; 3],
        piece: Option<forge_shapes::PieceDef>,
    ) -> Result<Endpoint, String> {
        let tag = if piece.is_some() {
            forge_doc::piece_tag()
        } else {
            tag
        };
        let target = self.push(add(block, tag, at, Some(rotation))?)?;
        if let Some(def) = piece {
            self.push(Edit::Forge(Forge::Piece { target, def }))?;
        }
        Ok(target)
    }
}

impl App {
    fn forge_batch(
        &mut self,
        build: impl FnOnce(&mut Batch) -> Result<(), String>,
    ) -> Result<Value, String> {
        let driving = self.forge_game();
        let open = self
            .forge_variants
            .open
            .as_mut()
            .ok_or("no Forge variant is open")?;
        let mut batch = Batch {
            last: open.doc.ops.iter().map(|op| op.id.0).max().unwrap_or(0),
            ops: Vec::new(),
        };
        build(&mut batch)?;
        let mut doc = open.doc.clone();
        doc.ops.extend_from_slice(&batch.ops);
        doc.format = doc.format.max(doc.required_format());
        doc.expect = None;
        forge_doc::validate(&doc, &Limits::default()).map_err(|e| e.to_string())?;
        open.undo.push(std::mem::replace(&mut open.doc, doc));
        open.redo.clear();
        if driving {
            self.pairing
                .requests
                .push(crate::play::pair::Request::ForgeProposeBatch(batch.ops));
        }
        Ok(open.json())
    }

    pub fn forge_piece_place(&mut self, name: &str, at: [f32; 3]) -> Result<Value, String> {
        let def = super::super::forge_palette::piece_def(name)?;
        self.forge_batch(|batch| {
            batch.object(
                BlockKind::Crates,
                forge_doc::piece_tag(),
                at,
                [0.; 3],
                Some(def),
            )?;
            Ok(())
        })
    }

    pub fn forge_prefab_place(&mut self, name: &str, at: [f32; 3]) -> Result<Value, String> {
        let (prefabs, skipped) = forge::files::load_prefabs(&self.data_root())?;
        let prefab = prefabs
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| {
                format!(
                    "no prefab {name:?} in forge/prefabs ({})",
                    skipped.join(", ")
                )
            })?;
        self.forge_batch(|batch| {
            let mut members = Vec::new();
            for (part, (pos, rot)) in prefab.pieces.iter().zip(prefab.poses((at, [0.; 3]))) {
                let piece = if part.block == BlockKind::Crates
                    && part.tag.group == forge_doc::PIECE_GROUP
                {
                    part.tag
                        .path
                        .strip_prefix(BLOCKOUT)
                        .and_then(|name| super::super::forge_palette::piece_def(name).ok())
                } else {
                    None
                };
                let target = batch.object(part.block, part.tag.clone(), pos, rot, piece)?;
                members.push(target);
                if let Some(label) = &part.label {
                    batch.push(Edit::Forge(Forge::Label {
                        target,
                        label: Some(label.clone()),
                    }))?;
                }
            }
            if prefab.grouped {
                batch.push(Edit::Forge(Forge::Group(Group {
                    name: prefab.name,
                    members,
                    pivot_first: true,
                    locked: false,
                })))?;
            }
            Ok(())
        })
    }

    pub fn forge_prefab_save(&self, name: &str) -> Result<Value, String> {
        let open = self
            .forge_variants
            .open
            .as_ref()
            .ok_or("no Forge variant is open")?;
        let selected = if open.selection.is_empty() {
            open.selected.as_slice()
        } else {
            &open.selection
        };
        let labels = open
            .doc
            .label_targets(&Limits::default().base_counts)
            .map_err(|e| e.to_string())?;
        let things = things(&open.doc);
        let mut parts = Vec::new();
        for text in selected {
            let target = parse_target(text)?;
            let thing = things
                .iter()
                .find(|t| t.target == target && t.added() && !t.removed)
                .ok_or_else(|| format!("only added objects can be saved in a prefab: {text}"))?;
            let vector = |field: &str| -> Result<[f32; 3], String> {
                match thing
                    .fields
                    .iter()
                    .find(|(name, _)| name == field)
                    .map(|(_, v)| v)
                {
                    Some(FieldValue::Vec3(v)) => Ok(v.map(|f| f.get())),
                    None if matches!(field, "rotation" | "orientation") => Ok([0.; 3]),
                    _ => Err(format!("{text} has no {field} vector")),
                }
            };
            parts.push(Captured {
                block: thing.block,
                tag: thing
                    .item()
                    .ok_or_else(|| format!("{text} has no palette tag"))?,
                pose: (
                    vector("position")?,
                    vector(if thing.block == BlockKind::NetgameEquipment {
                        "orientation"
                    } else {
                        "rotation"
                    })?,
                ),
                label: labels.get(&target).cloned(),
            });
        }
        let prefab = Prefab::capture(name, parts.len() >= forge_doc::MIN_GROUP_MEMBERS, &parts)
            .map_err(|e| e.to_string())?;
        forge::files::save_prefab(&self.data_root(), &prefab)?;
        Ok(json!({"name": prefab.name, "parts": parts.len()}))
    }
}
