//! Device groups: the named values that switch machines and controls on and
//! move them (docs/tools/scenario-edit/scenario-editor.md, "Device groups").
//!
//! A device names a group by its index, as compiled scripts do, so a group
//! something still names is not removed, and one a removal moves takes its
//! devices along.
use super::*;

/// The fields that name a device group: a device's power and its position.
const GROUP_FIELDS: [&str; 2] = [layout::POWER_GROUP_FIELD, layout::POSITION_GROUP_FIELD];

const GROUPS: BlockKind = BlockKind::DeviceGroups;

/// Whether `field` names a device group.
pub(super) fn is_group_field(field: &FieldDef) -> bool {
    GROUP_FIELDS.contains(&field.name)
}

/// A placement's field that names a device group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupUse {
    pub kind: BlockKind,
    pub index: usize,
    /// [`layout::POWER_GROUP_FIELD`] or [`layout::POSITION_GROUP_FIELD`].
    pub field: &'static str,
}

impl Scenario {
    /// What names device group `group`, in block order.
    pub fn device_group_uses(&self, group: usize) -> Vec<GroupUse> {
        let mut out = Vec::new();
        for block in &self.blocks {
            for field in block.def.fields.iter().filter(|f| is_group_field(f)) {
                for (index, entry) in block.entries.iter().enumerate() {
                    if read_field(entry, field) == Value::Int(group as i64) {
                        out.push(GroupUse {
                            kind: block.def.kind,
                            index,
                            field: field.name,
                        });
                    }
                }
            }
        }
        out
    }

    /// Device group `group`'s name, its bytes up to the first NUL. `None`
    /// past the block, for bytes that are not UTF-8 and for an empty name.
    pub fn device_group_name(&self, group: usize) -> Option<&str> {
        let text = &self.block(GROUPS).entry(group)?[..layout::DEVICE_GROUP_NAME];
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        std::str::from_utf8(&text[..end])
            .ok()
            .filter(|t| !t.is_empty())
    }

    fn device_group_label(&self, group: usize) -> String {
        match self.device_group_name(group) {
            Some(name) => format!("device group {group} ({name})"),
            None => format!("device group {group}"),
        }
    }

    /// Why device group `group` may not be removed: a device names it, a
    /// script compiled here names it or the group its removal would move,
    /// or it came with a map whose scripts can name it by index.
    pub fn device_group_remove_refusal(&self, group: usize) -> Option<String> {
        let block = self.block(GROUPS);
        let last = block.len().checked_sub(1)?;
        if let Some(u) = self.device_group_uses(group).first() {
            return Some(format!(
                "{} is the {} of {} {}: give it another first",
                self.device_group_label(group),
                u.field,
                layout::block(u.kind).label,
                u.index
            ));
        }
        if self.script_groups.contains(&group) {
            return Some(format!(
                "a compiled script names {}",
                self.device_group_label(group)
            ));
        }
        if self.script_groups.contains(&last) {
            return Some(format!(
                "{} would take the slot of {}, and a compiled script names it by its index",
                self.device_group_label(last),
                self.device_group_label(group)
            ));
        }
        (self.scripted && group < block.capacity()).then(|| {
            format!(
                "{} came with the map, whose scripts can name device groups by index; \
                 only one added in this editor can be removed",
                self.device_group_label(group)
            )
        })
    }

    /// Point every device that names group `from` at `to`. Returns them.
    pub(super) fn repoint_groups(&mut self, from: usize, to: usize) -> Result<Vec<GroupUse>> {
        let uses = self.device_group_uses(from);
        self.point_groups(&uses, to)?;
        Ok(uses)
    }

    pub(super) fn point_groups(&mut self, uses: &[GroupUse], to: usize) -> Result<()> {
        for u in uses {
            self.write(u.kind, u.index, u.field, Value::Int(to as i64))?;
        }
        Ok(())
    }

    /// Whether undoing what appended the last `added` device groups would
    /// take one a compiled script names.
    pub(crate) fn script_holds_last_groups(&self, added: usize) -> bool {
        let len = self.block(GROUPS).len();
        let last = len.saturating_sub(added)..len;
        self.script_groups.iter().any(|i| last.contains(i))
    }

    /// Whether a compiled script names the device group in slot `group`.
    pub(crate) fn script_holds_group(&self, group: usize) -> bool {
        self.script_groups.contains(&group)
    }
}
