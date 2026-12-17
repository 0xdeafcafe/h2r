//! The document strip's own marks, drawn around the tabs `ui::controls`
//! draws: the dividers after the scenario and workspace switch, the
//! hairlines between documents and a shared tag's warning chip
//! (docs/apps/studio/studio-redesign.md, "The document strip").
use dear_imgui_rs::Ui;

use crate::theme;

/// The inset of a hairline from the strip's top and bottom.
const HAIR_INSET: f32 = theme::GAP;
/// The rule's inset after the switch.
const RULE_INSET: f32 = 4.0;
/// The chip's height (`theme::document_tab_marked` draws it 16 pt high).
const CHIP_H: f32 = 16.0;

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
    let w = theme::caption_width(ui, chip) + 2.0 * theme::BADGE_PAD;
    let right = max[0] - theme::space().bar_control_pad;
    let left = right - w;
    let top = min[1] + ((max[1] - min[1] - CHIP_H) * 0.5).round();
    let dl = theme::paint();
    dl.add_rect([left, top], [right, top + CHIP_H], theme::WARN_SOFT).rounding(theme::pill_r(2.0, CHIP_H)).filled(true).build();
    dl.add_rect([left, top], [right, top + CHIP_H], theme::WARN).rounding(theme::pill_r(2.0, CHIP_H)).build();
    theme::caption_text(ui, &dl, [left + theme::BADGE_PAD, top + (CHIP_H - theme::CAPTION_SIZE) * 0.5], theme::WARN, chip);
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
