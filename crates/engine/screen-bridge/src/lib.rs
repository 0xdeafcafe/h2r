//! Native screen callbacks. Boot supplies the selected entries and reads
//! their instructions. The screen code owns the calls, returns and targets.

mod browser;
mod callback_abi;
mod destructors;
mod dialogs;
#[cfg(test)]
mod harness;
mod main_menu;
mod messages;
mod panes;
mod pause;

use anyhow::{Result, ensure};
use callback_abi::Site;
use runtime::Dispatch;

/// A set of callbacks selected together by the application profile.
pub struct Family {
    pub feature: &'static str,
    pub name: &'static str,
    table: Table,
}

enum Table {
    Handlers {
        sites: &'static [Site],
        callees: &'static [(u32, u32)],
        references: &'static [u32],
    },
    Destructors,
}

macro_rules! screens {
    ($module:ident, $feature:literal, $name:literal) => {
        Family {
            feature: $feature,
            name: $name,
            table: Table::Handlers {
                sites: &$module::SITES,
                callees: &$module::CALLEES,
                references: &$module::REFERENCES,
            },
        }
    };
}

pub static FAMILIES: &[Family] = &[
    Family {
        feature: "host:ui_destructor",
        name: "UI screen and list destructor",
        table: Table::Destructors,
    },
    screens!(pause, "host:pause_screen_methods", "Pause screen method"),
    screens!(dialogs, "host:screen_dialog_methods", "Screen dialog"),
    screens!(panes, "host:list_panes", "Player list pane"),
    screens!(browser, "host:screen_browser", "Squad and playlist browser"),
    screens!(main_menu, "host:main_menu", "Main menu and settings"),
    screens!(messages, "host:message_screens", "Message screen"),
];

impl Family {
    pub fn entries(&self) -> Box<[u32]> {
        match self.table {
            Table::Handlers { sites, .. } => sites.iter().map(|s| s.entry).collect(),
            Table::Destructors => destructors::entries().collect(),
        }
    }

    /// Keep code reached by calls and by pointers stored for later use.
    pub fn targets(&self) -> Box<[u32]> {
        match self.table {
            Table::Handlers {
                callees,
                references,
                ..
            } => callees
                .iter()
                .map(|&(target, _)| target)
                .chain(references.iter().copied())
                .collect(),
            Table::Destructors => destructors::targets().collect(),
        }
    }

    pub fn install<'a>(
        &self,
        dispatch: &mut Dispatch,
        bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
        selected: impl Iterator<Item = u32>,
    ) -> Result<()> {
        match self.table {
            Table::Handlers { sites, .. } => install(dispatch, self.name, sites, bytes, selected),
            Table::Destructors => destructors::install(dispatch, self.name, bytes, selected),
        }
    }
}

fn install<'a>(
    dispatch: &mut Dispatch,
    name: &'static str,
    sites: &'static [Site],
    bytes: impl Fn(u32, usize) -> Option<&'a [u8]>,
    selected: impl Iterator<Item = u32>,
) -> Result<()> {
    for entry in selected {
        let site = sites
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown {name} at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate {name} or resume at {entry:#x}"
        );
        ensure!(
            bytes(entry, site.len).map(guest_callback::fnv64) == Some(site.hash),
            "unexpected {name} at {entry:#x}"
        );
        dispatch.register_override(entry, name, move |cpu, ctx, _| {
            (site.run)(entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            (site.run)(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
