//! Scopes for controls that are off, including the reason in their tooltip.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{ItemHoveredFlags, Ui};

thread_local! {
    /// The reasons of the [`Off`] scopes open, innermost last.
    static OFF_WHY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// A reason a shared control inside an [`Off`] scope asked to show:
    /// shown once the scope has ended, so the tooltip is not greyed too.
    static OFF_TIP: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A control or a block of them that cannot be used now, and why
/// (docs/apps/studio/design-standards.md, "Control states"). Greyed and
/// unclickable while `why` is `Some`; the reason is the tooltip of what the
/// scope drew, hovered even while disabled: of each shared control
/// ([`crate::ui::kit::touch::press_box`]), of the last item, and of the block's rows. With `None`
/// it does nothing. Every disabled control in the window goes through
/// here, so a disabled control always says why
/// (`every_disabled_site_says_why` in the source checks).
pub fn off<'ui>(ui: &'ui Ui, why: Option<&str>) -> Off<'ui> {
    let Some(why) = why else {
        return Off { ui, token: None, why: None, start: [0.0; 2] };
    };
    OFF_WHY.with(|w| w.borrow_mut().push(why.to_owned()));
    let start = ui.cursor_screen_pos();
    Off { ui, token: Some(ui.begin_disabled_with_cond(true)), why: Some(why.to_owned()), start }
}

/// [`off`] for a condition with one reason: off with `why` while `cond`.
pub fn off_if<'ui>(ui: &'ui Ui, cond: bool, why: &str) -> Off<'ui> {
    off(ui, cond.then_some(why))
}

/// An open [`off`] scope: ends the disabled block and shows its reason on
/// drop (or [`Off::end`]).
pub struct Off<'ui> {
    ui: &'ui Ui,
    token: Option<dear_imgui_rs::DisabledToken<'ui>>,
    why: Option<String>,
    /// Where the scope began drawing, for the block's hover rect.
    start: [f32; 2],
}

impl Off<'_> {
    /// End the scope here (the same as dropping it).
    pub fn end(self) {}
}

thread_local! {
    /// The kit's own tooltip (`ui::kit::tips`) has the open scope's reason.
    static OFF_TOLD: Cell<bool> = const { Cell::new(false) };
}

/// Inside an [`off`] scope: the control's own tooltip says the reason, so
/// the scope shows none.
pub(crate) fn off_told() {
    OFF_TOLD.set(true);
}

impl Drop for Off<'_> {
    fn drop(&mut self) {
        let Some(why) = self.why.take() else { return };
        OFF_WHY.with(|w| w.borrow_mut().pop());
        // The block ends first: a tooltip begun inside it would be greyed.
        drop(self.token.take());
        let ui = self.ui;
        let asked = OFF_TIP.with(|t| t.borrow_mut().take());
        if OFF_TOLD.take() {
            return;
        }
        if let Some(asked) = asked {
            if !crate::ui::kit::tips::off(ui, &asked) {
                crate::ui::kit::tips::now(ui, asked);
            }
            return;
        }
        if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
            let delayed = || ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED | ItemHoveredFlags::FOR_TOOLTIP);
            if !crate::ui::kit::tips::off(ui, &why) && delayed() {
                crate::ui::kit::tips::now(ui, &why);
            }
            return;
        }
        // A block of rows: the rect from where it began to its last item,
        // the window's width wide once it runs past one line. One item,
        // however tall (a menu row with its explainer), is its own rect:
        // widened, a row in a menu's first column would answer for the
        // columns beside it.
        let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
        let lo = [self.start[0].min(min[0]), self.start[1].min(min[1])];
        let mut hi = max;
        let rows = min[1] > self.start[1] + 0.5;
        if rows && max[1] > self.start[1] + ui.frame_height_with_spacing() {
            hi[0] = hi[0].max(ui.window_pos()[0] + ui.window_size()[0]);
        }
        if ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, hi) {
            crate::ui::kit::tips::now(ui, &why);
        }
    }
}

/// Inside an [`off`] scope, the reason the last item shows when it is
/// hovered: [`crate::ui::kit::touch::press_box`] asks for it, the scope shows it as it ends.
pub(crate) fn off_tip(ui: &Ui) {
    let Some(why) = OFF_WHY.with(|w| w.borrow().last().cloned()) else { return };
    if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        OFF_TIP.with(|t| *t.borrow_mut() = Some(why));
    }
}

/// Check the scope without copying its tooltip for each painted label.
pub(crate) fn active() -> bool {
    OFF_WHY.with_borrow(|why| !why.is_empty())
}

/// The reason of the innermost open [`off`] scope, if any.
pub fn off_now() -> Option<String> {
    OFF_WHY.with(|w| w.borrow().last().cloned())
}
