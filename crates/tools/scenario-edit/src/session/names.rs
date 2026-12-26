//! Naming what scripts name (docs/tools/scenario-edit/scenario-editor.md,
//! "Names"): objects, device groups and trigger volumes, each one undo
//! step. Squads and squad groups are named through [`Session::edit_encounters`].
use super::*;
use crate::edit::Op;
use crate::scenario::names::NameKind;

impl Session {
    fn name_op(&mut self, label: String, op: Op) -> Result<()> {
        self.apply(Command {
            label,
            ops: vec![op],
            merge: None,
        })
    }

    /// Name placement or device group `index` of `kind` for scripts, or
    /// take its name off (`None`), as one undo step. Naming it what it is
    /// called already is no step. Refused when another one has the name,
    /// and for a name the block has no room for while growth is off.
    pub fn name_object(&mut self, kind: BlockKind, index: usize, name: Option<&str>) -> Result<()> {
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        if s.block(kind).entry(index).is_none() {
            return Err(Error::NoEntry(kind, index));
        }
        if s.script_name(kind, index) == name {
            return Ok(());
        }
        // A device group's name is part of its row and needs no room.
        if let Some(text) = name
            && kind != BlockKind::DeviceGroups
            && s.naming_grows(kind, index, text)
            && let Some(why) = self.block_growth_refusal(
                s.names.len() + 1,
                s.names.capacity(),
                crate::layout::OBJECT_NAME_STRIDE as usize,
            )
        {
            return Err(Error::Refused(why));
        }
        let what = crate::layout::block(kind).label;
        self.name_op(
            match name {
                Some(text) => format!("name {what} {index} {text}"),
                None => format!("take the name off {what} {index}"),
            },
            Op::ObjectName {
                block: kind,
                index,
                name: name.map(str::to_owned),
            },
        )
    }

    /// Name trigger volume `index` for scripts, or take its name off
    /// (`None`), as one undo step. Refused when another volume has the
    /// name.
    pub fn name_volume(&mut self, index: usize, name: Option<&str>) -> Result<()> {
        let s = self.scenario().ok_or(Error::Save("no map is open"))?;
        let volume = s
            .volumes
            .triggers
            .get(index)
            .ok_or_else(|| Error::Declined(format!("no trigger volume {index}")))?;
        if volume.name.as_deref() == name {
            return Ok(());
        }
        self.name_op(
            match name {
                Some(text) => format!("name trigger volume {index} {text}"),
                None => format!("take the name off trigger volume {index}"),
            },
            Op::VolumeName {
                index,
                name: name.map(str::to_owned),
            },
        )
    }

    /// The things the map's compiled scripts name, by index: a volume, a
    /// squad or a device group among them is neither removed nor moved to
    /// another index.
    pub fn set_script_uses(&mut self, uses: &[(NameKind, usize)]) {
        if let Some(doc) = self.doc.as_mut() {
            doc.scenario.set_script_uses(uses);
        }
    }
}
