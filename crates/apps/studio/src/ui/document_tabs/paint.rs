//! The document strip's own marks, drawn around the tabs `ui::controls`
//! draws: the well the workspace switch sits in, the rule after it, the
//! hairlines between documents and a shared tag's warning chip
//! (docs/apps/studio/studio-redesign.md, "The document strip").
use dear_imgui_rs::Ui;

use crate::theme;

/// The inset of a hairline from the strip's top and bottom.
const HAIR_INSET: f32 = 7.0;
/// The rule's inset after the switch.
const RULE_INSET: f32 = 4.0;
/// The chip's height (`theme::document_tab_marked` draws it 16 pt high).
const CHIP_H: f32 = 16.0;

/// A recessed well behind the switch, `width` wide from `at`: the
/// workspaces read as one control, apart from the documents.
pub(super) fn switch_well(at: [f32; 2], width: f32, height: f32) {
    let dl = theme::paint();
    let (a, b) = ([at[0], at[1]], [at[0] + width, at[1] + height]);
    dl.add_rect(a, b, theme::INPUT).rounding(theme::CONTROL_R).filled(true).build();
    dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::RULE)
        .rounding(theme::CONTROL_R)
        .build();
}

/// The rule between the switch and the documents, at `x` on a strip from
/// `top`, `height` high.
pub(super) fn rule(x: f32, top: f32, height: f32) {
    let x = x.round() + 0.5;
    theme::paint()
        .add_line([x, top + RULE_INSET], [x, top + height - RULE_INSET], theme::RULE_STRONG)
        .build();
}

/// A drawn document tab: its rectangle and whether it is lit.
pub(super) struct Drawn {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub lit: bool,
}

/// Where the hairlines go: between two tabs, neither of them lit (in front,
/// hovered or held), so the lit one's fill is its own edge.
pub(super) fn hairlines(tabs: &[Drawn]) -> Vec<f32> {
    tabs.windows(2)
        .filter(|w| !w[0].lit && !w[1].lit)
        .map(|w| ((w[0].max[0] + w[1].min[0]) * 0.5).round() + 0.5)
        .collect()
}

pub(super) fn draw_hairlines(tabs: &[Drawn]) {
    let Some(first) = tabs.first() else { return };
    let (top, bottom) = (first.min[1] + HAIR_INSET, first.max[1] - HAIR_INSET);
    let dl = theme::paint();
    for x in hairlines(tabs) {
        dl.add_line([x, top], [x, bottom], theme::RULE).build();
    }
}

/// Repaint the chip the last tab drew at its right end in the warning
/// colour: the tag is shared, and an edit reaches every map that uses it.
pub(super) fn shared_chip(ui: &Ui, chip: &str) {
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    let w = theme::caption_width(ui, chip) + 8.0;
    let right = max[0] - theme::space().bar_control_pad;
    let left = right - w;
    let top = min[1] + ((max[1] - min[1] - CHIP_H) * 0.5).round();
    let dl = theme::paint();
    dl.add_rect([left, top], [right, top + CHIP_H], theme::WARN_SOFT).rounding(2.0).filled(true).build();
    dl.add_rect([left, top], [right, top + CHIP_H], theme::WARN).rounding(2.0).build();
    theme::caption_text(ui, &dl, [left + 4.0, top + (CHIP_H - theme::CAPTION_SIZE) * 0.5], theme::WARN, chip);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(x: f32, w: f32, lit: bool) -> Drawn {
        Drawn { min: [x, 0.0], max: [x + w, 26.0], lit }
    }

    #[test]
    fn hairlines_sit_between_unlit_tabs_only() {
        let tabs = [tab(0.0, 50.0, false), tab(58.0, 40.0, false), tab(106.0, 40.0, true), tab(154.0, 30.0, false)];
        assert_eq!(hairlines(&tabs), [54.5]);
        assert!(hairlines(&tabs[..1]).is_empty());
    }
}
