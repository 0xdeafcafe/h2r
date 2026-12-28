//! Netgame flags the game leaves out (`scenario_edit::scenario::flag_rules`):
//! a flag spawn, bomb spawn or goal whose flags hold none of the bits its
//! kind needs never comes up in a game. Studio warns when a map with one is
//! opened, lists each in Problems (source `check`, area [`AREA`]) and puts
//! them all in play in one undo step ([`Action::FixLeftOutFlags`],
//! `scenario.fix_flags`).
//!
//! [`Action::FixLeftOutFlags`]: super::Action::FixLeftOutFlags
use scenario_edit::BlockKind;

use super::problems::Problem;
use super::{App, props};
use crate::api::checks::Severity;

/// The area of the rows in Problems.
pub const AREA: &str = "flags";
/// Their code.
pub const CODE: &str = "flags.left_out";

/// The flag a row's target names: the index at its end.
fn index_of(target: &str) -> Option<usize> {
    target.rsplit_once('#')?.1.parse().ok()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A row for each flag of the open map the game leaves out.
    pub(super) fn left_out_flag_rows(&self) -> Vec<Problem> {
        let Some(s) = self.session.scenario() else {
            return Vec::new();
        };
        s.left_out_flags()
            .into_iter()
            .map(|index| {
                let title = props::title(s, BlockKind::NetgameFlags, index);
                Problem {
                    source: super::problems::source_of(AREA),
                    area: AREA.to_owned(),
                    code: CODE.to_owned(),
                    severity: Severity::Warning,
                    message: "The game leaves this flag out: it plays with none of the flag or bomb settings its type needs"
                        .to_owned(),
                    target: format!("{} \u{b7} {}", title.name, title.detail),
                    path: None,
                    asset: None,
                    tool: Some(super::ToolKind::Scenario),
                    field: None,
                    at: None,
                }
            })
            .collect()
    }

    /// List the open map's left out flags, and say so when it has any.
    pub(super) fn warn_left_out_flags(&mut self) {
        let rows = self.left_out_flag_rows();
        let n = rows.len();
        self.problems.replace_rows(AREA, rows);
        if n > 0 {
            let (are, them) = if n == 1 { ("netgame flag is", "it") } else { ("netgame flags are", "them") };
            self.notice(format!(
                "{n} {are} left out of every game: the map holds no flag or bomb setting for {them}. \
                 Problems lists {them}, and Fix all there puts {them} in play"
            ));
        }
    }

    /// [`Action::FixLeftOutFlags`](super::Action::FixLeftOutFlags): give
    /// each left out flag the flags its type and team need, in one undo
    /// step.
    pub(super) fn fix_left_out_flags(&mut self) {
        match self.session.fix_left_out_flags() {
            Ok(fixed) => {
                let rows = self.left_out_flag_rows();
                self.problems.replace_rows(AREA, rows);
                self.info(match fixed.len() {
                    0 => "no netgame flag is left out".to_owned(),
                    1 => "put 1 netgame flag in play".to_owned(),
                    n => format!("put {n} netgame flags in play"),
                });
            }
            Err(e) => self.error(format!("netgame flags: {e}")),
        }
    }

    /// Select the flag of a Problems row and frame it.
    pub(super) fn open_left_out_flag(&mut self, target: &str) {
        let flag = index_of(target).filter(|&i| {
            self.session.scenario().is_some_and(|s| i < s.block(BlockKind::NetgameFlags).len())
        });
        let Some(index) = flag else {
            return self.error(format!("{target}: the open map has no such flag. Check again"));
        };
        if let Err(e) = self.go(super::shell::Dest::Level) {
            return self.error(e);
        }
        self.run(super::Action::Select(Some((BlockKind::NetgameFlags, index))));
        self.run(super::Action::FocusSelected);
    }
}

#[cfg(test)]
#[path = "flag_rules_tests.rs"]
mod tests;
