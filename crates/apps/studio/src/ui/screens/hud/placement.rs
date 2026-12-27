//! The rules the picture is drawn by, and how each is known: read in the
//! game's code, seen in the game, or only assumed.

use dear_imgui_rs::StyleVar;
use hud_edit::place::{Proof, RULES};

use crate::ui::kit::feedback::Level;
use crate::ui::kit::row::Row;
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// How a rule is known, in words, and the mark of it.
fn known(proof: Proof) -> (&'static str, Level) {
    match proof {
        Proof::Engine => ("Read in the game's code", Level::Done),
        Proof::Seen => ("Seen in the game", Level::Info),
        Proof::Assumed => ("Assumed", Level::Warning),
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    scroll(ui, "##hud-placement", cx.room, || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        for (n, rule) in RULES.iter().enumerate() {
            let (words, level) = known(rule.proof);
            let does = format!("{}. {words}: {}", rule.what, rule.cite);
            Row::new(&format!("hud-rule-{n}"), rule.what).icon(level.icon()).list().note(words).does(&does).show(ui);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_only_assumed_is_marked() {
        assert_eq!(known(Proof::Assumed).1, Level::Warning);
        for rule in RULES {
            assert!(!known(rule.proof).0.is_empty() && !rule.cite.is_empty(), "{}", rule.what);
        }
    }
}
